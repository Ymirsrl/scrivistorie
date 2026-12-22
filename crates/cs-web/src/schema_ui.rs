//! The «Types and fields» dialogue: the list of the effective schema's types, the definition
//! of the chosen type, the creation and editing of the user's types and fields. Plus the
//! corresponding JSON API.
//!
//! Every request of the dialogue answers with the dialogue redesigned (`#schema-editor`).

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Extension, Form, Json, Router};
use cs_core::{Actor, FieldChange, NewField, NewRelation, RelationChange, TypeChange, USER_KINDS};
use cs_schema::{Cardinality, FieldKind, Level, Schema};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::routes::blocking;
use crate::{ApiError, AppState};
#[allow(unused_imports)] // i filtri dei modelli (`t`, `ui_lang`…)
use crate::i18n::filters;

/// The result type of the dialogue handlers: a rendered [`Response`], or an [`ApiError`].
type UiResult = Result<Response, ApiError>;

/// Builds the routes for the schema editor UI and its JSON API.
///
/// The UI routes (`/ui/schema/**`) answer with the redesigned editor page; the API routes
/// (`/api/schema/**`) answer with JSON, and also cover the standard package (`/api/schema/
/// standard`, `/file`), the space usage (`/api/schema/usage`) and adopting a free field
/// (`/ui/spaces/.../objects/.../adopt`).
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/ui/schema", get(editor))
        .route("/ui/schema/types", post(ui_create_type))
        .route("/ui/schema/types/{key}", post(ui_update_type))
        .route("/ui/schema/types/{key}/fields", post(ui_add_field))
        .route("/ui/schema/types/{key}/fields/{field}", post(ui_update_field))
        .route("/ui/schema/relations", post(ui_create_relation))
        .route("/ui/schema/relations/{key}", post(ui_update_relation))
        .route("/ui/spaces/{space}/objects/{id}/adopt", post(ui_adopt))
        .route("/api/schema/types", post(api_create_type))
        .route("/api/schema/types/{key}", post(api_update_type))
        .route("/api/schema/types/{key}/fields", post(api_add_field))
        .route("/api/schema/types/{key}/fields/{field}", post(api_update_field))
        .route("/api/schema/standard", get(api_standard).put(api_replace_standard))
        .route("/api/schema/usage", get(api_usage))
        .route("/api/schema/standard/file", get(api_standard_file))
        .route("/api/schema/relations", post(api_create_relation))
        .route("/api/schema/relations/{key}", post(api_update_relation))
}

/// One row of the type list in the editor.
struct TypeRow {
    /// The type key.
    key: String,
    /// The type label.
    label: String,
    /// The level key (`nucleo`, `standard`, `tuo`), also used as a CSS class.
    level: &'static str,
    /// Whether the type is deprecated.
    deprecated: bool,
    /// Elements of this type across the spaces (the trash excluded).
    uses: usize,
}

/// One row of a type's field list in the editor.
struct FieldRow {
    /// The field key.
    key: String,
    /// The field label.
    label: String,
    /// The field kind name (e.g. `text`, `number`).
    kind: &'static str,
    /// The localized name of the kind.
    kind_label: String,
    /// The level key (`nucleo`, `standard`, `tuo`), also used as a CSS class.
    level: &'static str,
    /// Whether the field is at the user level (editable).
    editable: bool,
    /// Whether the field is deprecated.
    deprecated: bool,
    /// The help text of the field, if any.
    help: String,
    /// The options of a select field: (key, label, archived).
    options: Vec<(String, String, bool)>,
    /// Whether the field is a single or multiple select.
    has_options: bool,
    /// The kind the field can be widened to, if any (key, name).
    widen: Option<(&'static str, String)>,
    /// Details: decimals and unit for numbers.
    detail: String,
    /// Whether this is the title field of the type.
    is_title: bool,
    /// Elements of the type that have the field filled.
    uses: usize,
}

/// One row of the relation list in the editor.
struct RelRow {
    /// The relation key.
    key: String,
    /// The relation label.
    label: String,
    /// The starting types, to tell apart same-named tree relations.
    context: String,
    /// The level key (`nucleo`, `standard`, `tuo`), also used as a CSS class.
    level: &'static str,
    /// Whether the relation is deprecated.
    deprecated: bool,
    /// Whether it is a structural (tree) relation.
    structural: bool,
}

/// The relation chosen in the dialogue: everything the right panel shows about it.
struct RelSelected {
    /// The relation key.
    key: String,
    /// The relation label.
    label: String,
    /// The inverse label.
    inverse_label: String,
    /// The level key (`nucleo`, `standard`, `tuo`), also used as a CSS class.
    level: &'static str,
    /// Whether the relation is at the user level (editable).
    editable: bool,
    /// Links written in the files, across the spaces.
    uses: usize,
    /// Whether the relation is symmetric.
    symmetric: bool,
    /// Whether it is a structural (tree) relation.
    structural: bool,
    /// Whether the links are ordered.
    ordered: bool,
    /// Whether the relation is deprecated.
    deprecated: bool,
    /// The names of the starting types ("qualsiasi tipo" when empty).
    from: String,
    /// The names of the target types ("qualsiasi tipo" when empty).
    to: String,
    /// The localized cardinality of the outbound side.
    card: String,
    /// The localized cardinality of the inbound side.
    inverse_card: String,
    /// Whether the outbound cardinality can be widened from `one` to `many`.
    can_widen: bool,
    /// Whether the inbound cardinality can be widened (not for symmetric relations).
    can_widen_inverse: bool,
    /// The types that can be added as starting types: (key, name).
    add_from: Vec<(String, String)>,
    /// The types that can be added as targets (none for a symmetric relation): (key, name).
    add_to: Vec<(String, String)>,
    /// The attributes of each link: (name, kind, options).
    attributes: Vec<(String, String, String)>,
}

/// The editor page model: the lists of types and relations plus the current selection.
#[derive(Template)]
#[template(path = "schema.html")]
struct Editor {
    /// The type rows, in schema order (hidden types excluded).
    types: Vec<TypeRow>,
    /// The relation rows, in schema order.
    relations: Vec<RelRow>,
    /// The chosen type's definition, if a type is selected.
    selected: Option<Selected>,
    /// The chosen relation's details, if a relation is selected.
    rel_selected: Option<RelSelected>,
    /// Show the form for a new relation (instead of the one for a new type).
    new_relation: bool,
    /// The standard package page.
    standard: Option<cs_core::StandardInfo>,
    /// All the types that can be chosen: (key, name).
    type_options: Vec<(String, String)>,
    /// The field kinds the user can create: (key, localized name).
    kinds: Vec<(&'static str, String)>,
    /// The load warnings as (source, message).
    warnings: Vec<(String, String)>,
}

/// What the right part of the dialogue shows.
#[derive(Clone, Copy)]
enum Sel<'a> {
    /// The form for a new type.
    NewType,
    /// The definition of the type with this key.
    Type(&'a str),
    /// The form for a new relation.
    NewRelation,
    /// The details of the relation with this key.
    Relation(&'a str),
    /// The standard package page.
    Standard,
}

/// The localized label of a cardinality (`one` → «solo», `many` → «molti»).
///
/// Used to render the cardinality selectors in the relation panel.
fn card_name(c: Cardinality) -> String {
    match c {
        Cardinality::One => cs_i18n::tr!("web-solo"),
        Cardinality::Many => cs_i18n::tr!("web-molti"),
    }
}

/// The type names of a list, joined with commas; «qualsiasi tipo» when empty.
///
/// Renders a relation's `from`/`to` type lists via [`Schema::type_label`]; an empty list
/// means "any type", shown with the `web-qualsiasi-tipo` message.
fn types_names(schema: &Schema, types: &[String]) -> String {
    if types.is_empty() {
        return cs_i18n::tr!("web-qualsiasi-tipo");
    }
    types.iter().map(|t| schema.type_label(t)).collect::<Vec<_>>().join(", ")
}

/// The chosen type's definition, for the right panel of the editor.
struct Selected {
    /// The type key.
    key: String,
    /// The type label.
    label: String,
    /// The plural name.
    plural: String,
    /// The level key (`nucleo`, `standard`, `tuo`), also used as a CSS class.
    level: &'static str,
    /// Whether the type is at the user level (editable).
    editable: bool,
    /// Whether the type has a body text.
    body: bool,
    /// Whether the type is deprecated.
    deprecated: bool,
    /// Elements of this type across the spaces (the trash excluded).
    uses: usize,
    /// The type's fields, in definition order.
    fields: Vec<FieldRow>,
}

/// The key of a level (also for CSS): the name is read with `web-level-<key>`.
///
/// Maps a schema [`Level`] to the identifier used by the templates both to print the
/// localized level name and as a CSS class: `nucleo`, `standard` or `tuo`.
fn level_name(l: Level) -> &'static str {
    match l {
        Level::Core => "nucleo",
        Level::Standard => "standard",
        Level::User => "tuo",
    }
}

/// The localized name of a field kind.
///
/// Looks the kind up in `USER_KINDS`, falls back to the `aliases` message for the core-only
/// kind, and to "?" for anything unknown.
fn kind_label(kind: &str) -> String {
    match USER_KINDS.iter().find(|(k, _)| *k == kind) {
        Some((_, id)) => cs_i18n::tr(id),
        None if kind == "aliases" => cs_i18n::tr!("kind-aliases"),
        None => "?".to_owned(),
    }
}

/// Renders the editor for the given selected type (or the default selection).
///
/// Maps `None` to [`Sel::NewType`], a keyed value to [`Sel::Type`], then delegates to
/// [`render_sel`].
fn render_editor(st: &AppState, actor: &Actor, selected: Option<&str>) -> UiResult {
    render_sel(st, actor, selected.map_or(Sel::NewType, Sel::Type))
}

/// The user's schema editor: their schema and how much their spaces use it.
///
/// Builds the full [`Editor`] model: the type rows, the selected type (with its fields and
/// their usage), the selected relation, the standard package info and the load warnings.
/// Every post handler of the dialogue returns this page rewritten.
fn render_sel(st: &AppState, actor: &Actor, sel: Sel) -> UiResult {
    let selected = match sel {
        Sel::Type(k) => Some(k),
        _ => None,
    };
    let schema = st.core().schema_of(actor.user);
    let usage = st.core().schema_usage(actor).unwrap_or_default();
    let types = schema
        .types()
        .iter()
        .filter(|t| !t.hidden)
        .map(|t| TypeRow {
            key: t.key.clone(),
            label: t.label.clone(),
            level: level_name(t.level),
            deprecated: t.deprecated,
            uses: usage.types.get(&t.key).copied().unwrap_or(0),
        })
        .collect();
    let selected = selected.and_then(|k| schema.type_def(k)).map(|t| Selected {
        key: t.key.clone(),
        label: t.label.clone(),
        plural: t.plural.clone(),
        level: level_name(t.level),
        editable: t.level == Level::User,
        body: t.body,
        deprecated: t.deprecated,
        uses: usage.types.get(&t.key).copied().unwrap_or(0),
        fields: t
            .fields
            .iter()
            .map(|f| FieldRow {
                uses: usage.fields.get(&(t.key.clone(), f.key.clone())).copied().unwrap_or(0),
                key: f.key.clone(),
                label: f.label.clone(),
                kind: f.kind.name(),
                kind_label: kind_label(f.kind.name()),
                level: level_name(f.level),
                editable: f.level == Level::User,
                deprecated: f.deprecated,
                help: f.help.clone().unwrap_or_default(),
                options: f.kind.options().iter().map(|o| (o.key.clone(), o.label.clone(), o.deprecated)).collect(),
                has_options: matches!(f.kind, FieldKind::Select { .. } | FieldKind::MultiSelect { .. }),
                widen: match f.kind {
                    FieldKind::Text => Some(("long_text", cs_i18n::tr!("web-testo-lungo"))),
                    FieldKind::Select { .. } => Some(("multi_select", cs_i18n::tr!("web-scelta-multipla"))),
                    _ => None,
                },
                detail: match &f.kind {
                    FieldKind::Number { decimals, unit, .. } => {
                        let mut d = match decimals {
                            Some(0) => cs_i18n::tr!("web-campo-intero"),
                            Some(n) => cs_i18n::tr!("web-campo-decimali", n = n),
                            None => String::new(),
                        };
                        if let Some(u) = unit.as_deref().filter(|u| !u.is_empty()) {
                            d = if d.is_empty() { u.to_owned() } else { format!("{d}, {u}") };
                        }
                        d
                    }
                    _ => String::new(),
                },
                is_title: f.key == t.title_field,
            })
            .collect(),
    });
    let warnings = schema.warnings().iter().map(|w| (w.source.clone(), w.message.clone())).collect();
    let relations = schema
        .relations()
        .iter()
        .map(|r| RelRow {
            key: r.key.clone(),
            label: r.label.clone(),
            context: if r.structural { types_names(&schema, &r.from) } else { String::new() },
            level: level_name(r.level),
            deprecated: r.deprecated,
            structural: r.structural,
        })
        .collect();
    let type_options: Vec<(String, String)> =
        schema.types().iter().filter(|t| !t.hidden).map(|t| (t.key.clone(), t.label.clone())).collect();
    let rel_selected = match sel {
        Sel::Relation(k) => schema.relation(k).map(|r| {
            let missing = |list: &[String]| -> Vec<(String, String)> {
                if list.is_empty() {
                    return Vec::new();
                }
                type_options.iter().filter(|(k, _)| !list.contains(k)).cloned().collect()
            };
            RelSelected {
                key: r.key.clone(),
                label: r.label.clone(),
                inverse_label: r.inverse_label.clone(),
                level: level_name(r.level),
                editable: r.level == Level::User,
                uses: usage.relations.get(if r.structural { cs_model::REL_CHILDREN } else { r.key.as_str() }).copied().unwrap_or(0),
                symmetric: r.symmetric,
                structural: r.structural,
                ordered: r.ordered,
                deprecated: r.deprecated,
                from: types_names(&schema, &r.from),
                to: types_names(&schema, &r.to),
                card: card_name(r.cardinality),
                inverse_card: card_name(r.inverse_cardinality),
                can_widen: r.cardinality == Cardinality::One,
                can_widen_inverse: r.inverse_cardinality == Cardinality::One && !r.symmetric,
                add_from: missing(&r.from),
                add_to: if r.symmetric { Vec::new() } else { missing(&r.to) },
                attributes: r
                    .attributes
                    .iter()
                    .map(|a| {
                        let opts: Vec<&str> = a.kind.options().iter().filter(|o| !o.deprecated).map(|o| o.label.as_str()).collect();
                        (a.label.clone(), kind_label(a.kind.name()), opts.join(", "))
                    })
                    .collect(),
            }
        }),
        _ => None,
    };
    crate::ui::render(Editor {
        types,
        relations,
        selected,
        rel_selected,
        new_relation: matches!(sel, Sel::NewRelation),
        standard: matches!(sel, Sel::Standard).then(|| st.core().standard_info()),
        type_options,
        kinds: USER_KINDS.iter().map(|(k, id)| (*k, cs_i18n::tr(id))).collect(),
        warnings,
    })
}

/// The query of `GET /ui/schema`: which selection the editor opens on.
#[derive(Deserialize)]
struct EditorQuery {
    /// The key of the type to select.
    #[serde(default)]
    r#type: Option<String>,
    /// The key of the relation to select.
    #[serde(default)]
    rel: Option<String>,
    /// `relation` to open the form for a new relation.
    #[serde(default)]
    new: Option<String>,
    /// Present to open the standard package page.
    #[serde(default)]
    standard: Option<String>,
}

/// Serves the schema editor page, choosing the visible selection from the query.
///
/// `GET /ui/schema`. The type key wins over the relation key; `new=relation` and
/// `standard` open their own panels; anything else defaults to the new-type form.
async fn editor(State(st): State<AppState>, Extension(actor): Extension<Actor>, Query(q): Query<EditorQuery>) -> UiResult {
    let sel = match (q.r#type.as_deref().filter(|t| !t.is_empty()), q.rel.as_deref().filter(|r| !r.is_empty())) {
        (Some(t), _) => Sel::Type(t),
        (None, Some(r)) => Sel::Relation(r),
        (None, None) if q.new.as_deref() == Some("relation") => Sel::NewRelation,
        (None, None) if q.standard.is_some() => Sel::Standard,
        _ => Sel::NewType,
    };
    render_sel(&st, &actor, sel)
}

/// The value of a key in a form with repeated keys.
///
/// Returns the first value whose key matches (a form may contain several `from` or `to`
/// entries); `None` when the key is absent.
fn form_value<'a>(form: &'a [(String, String)], key: &str) -> Option<&'a str> {
    form.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// A new-field request parsed from a form.
///
/// Reads the `label`, `kind`, `decimals`, `unit`, `options` (one per line), `help` and
/// `adopt` keys; the kind defaults to `text`.
fn new_field_from_form(form: &[(String, String)]) -> NewField {
    NewField {
        label: form_value(form, "label").unwrap_or_default().to_owned(),
        kind: form_value(form, "kind").unwrap_or("text").to_owned(),
        decimals: form_value(form, "decimals").and_then(|d| d.trim().parse().ok()),
        unit: form_value(form, "unit").map(str::to_owned),
        options: form_value(form, "options").unwrap_or_default().lines().map(str::to_owned).collect(),
        help: form_value(form, "help").map(str::to_owned),
        adopt: form_value(form, "adopt").map(str::to_owned).filter(|a| !a.is_empty()),
    }
}

/// Creates a type from the form and re-renders the editor.
///
/// `POST /ui/schema/types`. Runs the core's `create_type` on a blocking thread (no fields
/// are created here — only the label, plural, title and body flag) and re-renders the
/// editor selected on the new type.
async fn ui_create_type(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Form(form): Form<Vec<(String, String)>>,
) -> UiResult {
    let me = actor.clone();
    let label = form_value(&form, "label").unwrap_or_default().to_owned();
    let plural = form_value(&form, "plural").map(str::to_owned);
    let title = form_value(&form, "title_label").map(str::to_owned);
    let body = form_value(&form, "body").is_some();
    let st2 = st.clone();
    let t = blocking(move || st2.core().create_type(&actor, &label, plural.as_deref(), body, title.as_deref(), vec![])).await?;
    render_editor(&st, &me, Some(&t.key))
}

/// Updates a type from the form and re-renders the editor.
///
/// `POST /ui/schema/types/{key}`. Builds a [`TypeChange`] from the form — checkboxes are
/// read via their `present_*` companion keys so that an unchecked box is distinguishable
/// from an absent one — and re-renders the editor on the same type.
async fn ui_update_type(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(key): Path<String>,
    Form(form): Form<Vec<(String, String)>>,
) -> UiResult {
    let me = actor.clone();
    let change = TypeChange {
        label: form_value(&form, "label").map(str::to_owned),
        plural: form_value(&form, "plural").map(str::to_owned),
        // Le caselle: presenti solo se il modulo le contiene (`present_*`).
        body: form_value(&form, "present_body").map(|_| form_value(&form, "body").is_some()),
        deprecated: form_value(&form, "deprecated").map(|v| v == "1"),
        children: None,
    };
    let (st2, k) = (st.clone(), key.clone());
    blocking(move || st2.core().update_type(&actor, &k, change)).await?;
    render_editor(&st, &me, Some(&key))
}

/// Adds a field to a type from the form and re-renders the editor.
///
/// `POST /ui/schema/types/{key}/fields`. Parses a [`NewField`] from the form via
/// [`new_field_from_form`] and re-renders the editor on the type.
async fn ui_add_field(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(key): Path<String>,
    Form(form): Form<Vec<(String, String)>>,
) -> UiResult {
    let me = actor.clone();
    let field = new_field_from_form(&form);
    let (st2, k) = (st.clone(), key.clone());
    blocking(move || st2.core().add_field(&actor, &k, field)).await?;
    render_editor(&st, &me, Some(&key))
}

/// Updates a field of a type from the form and re-renders the editor.
///
/// `POST /ui/schema/types/{key}/fields/{field}`. Builds a [`FieldChange`] covering the
/// label, help, deprecation, added/renamed/deprecated options, the move offset and the
/// widening to another kind; re-renders the editor on the type.
async fn ui_update_field(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((key, field)): Path<(String, String)>,
    Form(form): Form<Vec<(String, String)>>,
) -> UiResult {
    let me = actor.clone();
    let opt_key = form_value(&form, "option").map(str::to_owned);
    let change = FieldChange {
        label: form_value(&form, "label").map(str::to_owned),
        help: form_value(&form, "help").map(str::to_owned),
        deprecated: form_value(&form, "deprecated").map(|v| v == "1"),
        add_options: form_value(&form, "add_option").map(|o| vec![o.to_owned()]).unwrap_or_default(),
        rename_options: match (&opt_key, form_value(&form, "option_label")) {
            (Some(k), Some(l)) => vec![(k.clone(), l.to_owned())],
            _ => Vec::new(),
        },
        deprecate_options: match (&opt_key, form_value(&form, "option_deprecated")) {
            (Some(k), Some(d)) => vec![(k.clone(), d == "1")],
            _ => Vec::new(),
        },
        move_by: form_value(&form, "move").and_then(|m| m.parse().ok()),
        widen_to: form_value(&form, "widen").map(str::to_owned),
    };
    let (st2, k) = (st.clone(), key.clone());
    blocking(move || st2.core().update_field(&actor, &k, &field, change)).await?;
    render_editor(&st, &me, Some(&key))
}

/// Parses a cardinality from a form value: `one` or `many`.
///
/// Anything that is not exactly `one`, or a missing value, becomes `many` (the form only sends
/// the two alternatives).
fn cardinality(v: Option<&str>) -> Cardinality {
    if v == Some("one") {
        Cardinality::One
    } else {
        Cardinality::Many
    }
}

/// Creates a relation from the form and re-renders the editor on it.
///
/// `POST /ui/schema/relations`. Collects the repeated `from`/`to` keys, parses the
/// cardinalities and the ordered/symmetric flags into a [`NewRelation`], and re-renders the
/// editor selected on the created relation.
async fn ui_create_relation(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Form(form): Form<Vec<(String, String)>>,
) -> UiResult {
    let me = actor.clone();
    let all = |k: &str| form.iter().filter(|(x, _)| x == k).map(|(_, v)| v.clone()).filter(|v| !v.is_empty()).collect::<Vec<_>>();
    let new = NewRelation {
        label: form_value(&form, "label").unwrap_or_default().to_owned(),
        inverse_label: form_value(&form, "inverse_label").map(str::to_owned),
        from: all("from"),
        to: all("to"),
        cardinality: cardinality(form_value(&form, "cardinality")),
        inverse_cardinality: cardinality(form_value(&form, "inverse_cardinality")),
        ordered: form_value(&form, "ordered").is_some(),
        symmetric: form_value(&form, "symmetric").is_some(),
    };
    let st2 = st.clone();
    let r = blocking(move || st2.core().create_relation(&actor, new)).await?;
    render_sel(&st, &me, Sel::Relation(&r.key))
}

/// Updates a relation from the form and re-renders the editor on it.
///
/// `POST /ui/schema/relations/{key}`. Builds a [`RelationChange`] with the relabels, the
/// added endpoint types, the cardinality widenings, the ordered/deprecated flags and an
/// optional attribute to add; re-renders the editor on the same relation.
async fn ui_update_relation(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(key): Path<String>,
    Form(form): Form<Vec<(String, String)>>,
) -> UiResult {
    let me = actor.clone();
    let one = |k: &str| form_value(&form, k).filter(|v| !v.is_empty()).map(|v| vec![v.to_owned()]).unwrap_or_default();
    let change = RelationChange {
        label: form_value(&form, "label").map(str::to_owned),
        inverse_label: form_value(&form, "inverse_label").map(str::to_owned),
        add_from: one("add_from"),
        add_to: one("add_to"),
        widen: form_value(&form, "widen") == Some("1"),
        widen_inverse: form_value(&form, "widen_inverse") == Some("1"),
        ordered: form_value(&form, "present_ordered").map(|_| form_value(&form, "ordered").is_some()),
        deprecated: form_value(&form, "deprecated").map(|v| v == "1"),
        add_attribute: form_value(&form, "attr_label").filter(|l| !l.trim().is_empty()).map(|l| NewField {
            label: l.to_owned(),
            ..new_field_from_form(&form)
        }),
    };
    let (st2, k) = (st.clone(), key.clone());
    blocking(move || st2.core().update_relation(&actor, &k, change)).await?;
    render_sel(&st, &me, Sel::Relation(&key))
}

/// «Add to type» on a free field of the panel: it becomes a text field of the schema with the
/// same key (the files don't change).
///
/// `POST /ui/spaces/{space}/objects/{id}/adopt`. Only the space owner can do it; the label
/// is derived from the field key, and the existing values are adopted into the new field.
/// Renders the details panel of the object afterwards.
async fn ui_adopt(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
    Form(form): Form<Vec<(String, String)>>,
) -> UiResult {
    let field = form_value(&form, "field").unwrap_or_default().trim().to_owned();
    let label = {
        let l = field.replace('_', " ");
        let mut c = l.chars();
        c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
    };
    let (st2, a2) = (st.clone(), actor.clone());
    blocking(move || {
        let core = st2.core();
        // Lo spazio usa lo schema del proprietario: solo lui lo cambia da qui.
        if core.role(&a2, space) != Some(cs_core::Role::Owner) {
            return Err(cs_core::CoreError::Invalid(cs_i18n::tr!("web-solo-proprietario-dello-spazio-aggiunge-2")));
        }
        let object = core.get_object(&a2, space, id)?.object;
        core.add_field(&a2, &object.type_key, NewField { label, kind: "text".into(), adopt: Some(field), ..Default::default() })
    })
    .await?;
    crate::ui::render_details_pub(st, actor, space, id).await
}

// --- API JSON --------------------------------------------------------------------

/// The body of `POST /api/schema/types`.
#[derive(Deserialize)]
struct NewTypeReq {
    /// The label of the new type.
    label: String,
    /// The plural name, defaults to the label.
    #[serde(default)]
    plural: Option<String>,
    /// Whether the type has a body text (defaults to true).
    #[serde(default = "yes")]
    body: bool,
    /// The label of the title field («Titolo» when omitted); its key is always `titolo`.
    #[serde(default)]
    title_label: Option<String>,
    /// The initial fields of the type.
    #[serde(default)]
    fields: Vec<NewField>,
}

/// Default for serde: the `body` field is true.
fn yes() -> bool {
    true
}

/// `POST /api/schema/types`: creates a type and returns it.
///
/// Runs [`cs_core::Core::create_type`] with the label, plural, body flag, title label and
/// initial fields; returns the created `cs_schema::TypeDef` as JSON.
async fn api_create_type(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Json(req): Json<NewTypeReq>,
) -> Result<Json<cs_schema::TypeDef>, ApiError> {
    let t = blocking(move || {
        st.core().create_type(&actor, &req.label, req.plural.as_deref(), req.body, req.title_label.as_deref(), req.fields)
    })
    .await?;
    Ok(Json(t))
}

/// `POST /api/schema/types/{key}`: updates a type and returns it.
///
/// Applies the given [`TypeChange`] and returns the updated `cs_schema::TypeDef` as JSON.
async fn api_update_type(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(key): Path<String>,
    Json(change): Json<TypeChange>,
) -> Result<Json<cs_schema::TypeDef>, ApiError> {
    Ok(Json(blocking(move || st.core().update_type(&actor, &key, change)).await?))
}

/// `POST /api/schema/types/{key}/fields`: adds a field and returns it.
///
/// Creates the [`NewField`] on the type and returns the added [`cs_schema::FieldDef`] as JSON.
async fn api_add_field(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(key): Path<String>,
    Json(field): Json<NewField>,
) -> Result<Json<cs_schema::FieldDef>, ApiError> {
    Ok(Json(blocking(move || st.core().add_field(&actor, &key, field)).await?))
}

/// `POST /api/schema/types/{key}/fields/{field}`: updates a field.
///
/// Applies the given [`FieldChange`]; answers `{"ok": true}` on success.
async fn api_update_field(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((key, field)): Path<(String, String)>,
    Json(change): Json<FieldChange>,
) -> Result<Json<serde_json::Value>, ApiError> {
    blocking(move || st.core().update_field(&actor, &key, &field, change)).await?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// `POST /api/schema/relations`: creates a relation and returns it.
///
/// Runs [`cs_core::Core::create_relation`] and returns the created `cs_schema::RelationDef`
/// as JSON.
async fn api_create_relation(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Json(new): Json<NewRelation>,
) -> Result<Json<cs_schema::RelationDef>, ApiError> {
    Ok(Json(blocking(move || st.core().create_relation(&actor, new)).await?))
}

/// `POST /api/schema/relations/{key}`: updates a relation and returns it.
///
/// Applies the given [`RelationChange`] and returns the updated `cs_schema::RelationDef` as
/// JSON.
async fn api_update_relation(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(key): Path<String>,
    Json(change): Json<RelationChange>,
) -> Result<Json<cs_schema::RelationDef>, ApiError> {
    Ok(Json(blocking(move || st.core().update_relation(&actor, &key, change)).await?))
}

/// The response of `GET /api/schema/standard`: the package state and the package in use.
#[derive(Serialize)]
struct StandardResponse {
    /// The standard package state (flattened from `cs_core::StandardInfo`).
    #[serde(flatten)]
    info: cs_core::StandardInfo,
    /// The package in use, if there is one.
    package: Option<serde_json::Value>,
}

/// `GET /api/schema/standard`: the standard package state and the package in use.
///
/// The `package` field carries the current `pacchetto.json` parsed as JSON, when present.
async fn api_standard(State(st): State<AppState>) -> Json<StandardResponse> {
    let package = st.core().standard_text().and_then(|t| serde_json::from_str(&t).ok());
    Json(StandardResponse { info: st.core().standard_info(), package })
}

/// `GET /api/schema/standard/file`: the package file in use, for download.
///
/// Answers `application/json` with a `Content-Disposition: attachment` header so the browser
/// downloads `pacchetto.json`; `404` when no standard package is in use.
async fn api_standard_file(State(st): State<AppState>) -> Result<axum::response::Response, ApiError> {
    use axum::response::IntoResponse;
    let text = st.core().standard_text().ok_or_else(|| ApiError::new(axum::http::StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-nessun-pacchetto-standard")))?;
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, "application/json; charset=utf-8"),
            (axum::http::header::CONTENT_DISPOSITION, "attachment; filename=\"pacchetto.json\""),
        ],
        text,
    )
        .into_response())
}

/// `PUT /api/schema/standard`: replaces the package (the body is the JSON file). If it is
/// rejected, responds 422 with the reasons in `details`.
///
/// Also removes the old `pacchetto.firma.json`, the note about the package's signature that the
/// server kept until 3 December 2026: the package is no longer signed (`docs/schema.md`).
async fn api_replace_standard(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    body: String,
) -> Result<Json<cs_core::StandardInfo>, ApiError> {
    let st2 = st.clone();
    let info = blocking(move || st2.core().replace_standard(&actor, &body)).await?;
    // La nota della firma che teneva il server (fino al 3 dicembre 2026): non vale più.
    let _ = std::fs::remove_file(st.core().schema_dir().join("standard").join("pacchetto.firma.json"));
    Ok(Json(info))
}

/// `GET /api/schema/usage`: how many elements use each type and field, and how many links each
/// relation has, across spaces (excluding the trash).
///
/// Computed on a blocking thread via `cs_core::Core::schema_usage`; used by the editor to
/// show whether a type or relation is in use.
async fn api_usage(State(st): State<AppState>, Extension(actor): Extension<Actor>) -> Result<Json<cs_core::Usage>, ApiError> {
    Ok(Json(blocking(move || st.core().schema_usage(&actor)).await?))
}
