//! Pagine e frammenti HTML per htmx.
//!
//! Chiamano le stesse funzioni di `cs-core` delle API JSON, quindi i permessi
//! restano in un punto solo. L'editor invece parla solo JSON.

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Extension, Form, Router};
use cs_core::SpaceKind;
use cs_core::{
    Actor, CommentView, Core, Mention, NewObject, ObjectInfo, Op, RelSection, Side, SpaceMeta,
    TreeNode,
};
use cs_model::{plain_text, Anchors, BlockKind};
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

use crate::routes::blocking;
use crate::{ApiError, AppState};
#[allow(unused_imports)] // i filtri dei modelli (`t`, `ui_lang`…)
use crate::i18n::filters;

/// The result type of the UI handlers: an HTTP response, or an [`ApiError`] already
/// rendered (its `link` field carries a pending link confirmation for the details panel).
pub(crate) type UiResult = Result<Response, ApiError>;

/// The name of a role as the pages and JavaScript use it (`data-role`, the Italian keys of
/// the UI): `proprietario`, `editor`, `commentatore`, `lettore`; empty when there is no
/// role (`None`).
pub(crate) fn role_name(role: Option<cs_core::Role>) -> &'static str {
    match role {
        Some(cs_core::Role::Owner) => "proprietario",
        Some(cs_core::Role::Editor) => "editor",
        Some(cs_core::Role::Commenter) => "commentatore",
        Some(cs_core::Role::Reader) => "lettore",
        None => "",
    }
}

/// The name of a comment's author, for the details panel: the display name from
/// `crate::persone`, or an empty string when the author is the current app user (the panel
/// knows it is «me»).
fn user_name(st: &AppState, id: Uuid) -> String {
    crate::persone::nome(st, id).unwrap_or_default()
}

/// A space in the lists of the pages: its metadata plus the UI state derived from it — the
/// user's role, the seal and sync badges, and the extra permissions of a received space.
pub(crate) struct SpaceUi {
    /// The space's metadata (name, id, kind, trash…).
    pub meta: SpaceMeta,
    /// The user's role in the space, as the templates and JavaScript use it.
    pub role: &'static str,
    /// Encrypted? Open? (`sealed_attr`: `""`, `"open"` or `"locked"`).
    pub sealed: &'static str,
    /// Synchronized with the server: `""` (no), `"ok"`, `"attenzione"` (error, offline,
    /// missing key), `"in_corso"` (the first round has not finished yet), with the note text
    /// for the suggestion.
    pub sync: &'static str,
    /// The note under the sync badge.
    pub sync_note: String,
    /// Received without the permission to export, copy and duplicate (phase 10.8).
    pub no_export: bool,
    /// Received documents with the permission to share them onward («may share»).
    pub can_share: bool,
}

/// Builds the [`SpaceUi`] row for a space, reading the role, the seal state, the sync
/// badge, the export permission and the received-documents share flag from the core.
fn space_ui(st: &AppState, actor: &Actor, meta: SpaceMeta) -> SpaceUi {
    let role = role_name(st.core().role(actor, meta.id));
    let s = st.core().seal_state(meta.id);
    let sealed = match (s.cifrato, s.aperto) {
        (false, _) => "",
        (true, true) => "open",
        (true, false) => "locked",
    };
    let (sync, sync_note) = sync_badge(st, meta.id);
    let no_export = !st.core().can_export(meta.id);
    let can_share = crate::documenti::received_can_share(st, meta.id);
    SpaceUi { meta, role, sealed, sync, sync_note, no_export, can_share }
}

/// The synchronization mark next to the space name: `("", …)` when the app is not linked
/// to a server or the space was not synced; `"ok"` with a note when it is in sync (or
/// locked, to be synced on open); `"attenzione"` when there are security alarms, sync
/// errors (offline, missing key) or conflicts; `"in_corso"` until the first round of the
/// space has finished (a space just downloaded still has its provisional name).
fn sync_badge(st: &AppState, space: cs_model::Uuid) -> (&'static str, String) {
    let Some(link) = st.link.link() else { return ("", String::new()) };
    let Some(state) = crate::sincro::linked_state(&st.core(), space, &link)
    else {
        return ("", String::new());
    };
    let status = st.sincro.status(space);
    let host = link.server.split("://").nth(1).unwrap_or(&link.server).to_owned();
    if let Some(a) = state.allarmi.last() {
        return ("attenzione", cs_i18n::tr!("web-sincronizzazione-controllo-sicurezza-sincronizzazione-dettagli", host = host, v1 = a.messaggio));
    }
    match status.as_ref().map(|s| s.stato.as_str()) {
        Some("errore" | "offline" | "chiave") => {
            let msg = status.and_then(|s| s.messaggio).unwrap_or_default();
            ("attenzione", cs_i18n::tr!("web-sincronizzazione", host = host, msg = msg))
        }
        Some("bloccato") => ("ok", cs_i18n::tr!("web-sincronizzato-sincronizza-quando-apri", host = host)),
        // Il primo giro non è ancora finito (21 dicembre 2026): uno spazio appena scaricato ha
        // ancora il nome provvisorio, e va detto che sta arrivando.
        _ if state.ultimo == 0 => ("in_corso", cs_i18n::tr!("web-sincronizzazione-primo-giro", host = host)),
        _ if state.conflitti > 0 => ("attenzione", cs_i18n::tr!("web-sincronizzato-conflitti-cerca-conflitto-testo", host = host, v1 = state.conflitti)),
        _ => ("ok", cs_i18n::tr!("web-sincronizzato", host = host)),
    }
}

/// The types proposed in the menus (new element, type change, import) as `(key, name)`:
/// the schema's creatable types — those that are not hidden or archived — in schema order.
pub(crate) fn creatable_types(schema: &cs_core::Schema) -> Vec<(String, String)> {
    schema.creatable().map(|t| (t.key.clone(), t.label.clone())).collect()
}

/// What JavaScript needs to know about the schema, as JSON for a `<script>` tag: for every
/// type, the proposed children (for the `+` on the tree rows) and the title field. `<` is
/// escaped as `\u003c` so a `</script>` inside a label cannot close the tag early.
fn schema_json(schema: &cs_core::Schema) -> String {
    let children: serde_json::Map<String, Value> =
        schema.creatable().map(|t| (t.key.clone(), Value::from(schema.children_of(&t.key)))).collect();
    let titles: serde_json::Map<String, Value> =
        schema.types().iter().map(|t| (t.key.clone(), Value::from(t.title_field.as_str()))).collect();
    // `<` come escape Unicode: dentro `<script>` un `</script>` in un'etichetta non chiude il tag.
    serde_json::json!({ "children": children, "title": titles }).to_string().replace('<', "\\u003c")
}

/// The htmx page routes: the `/` and `/s/{space}` pages, plus the `/ui/...` fragments the
/// pages and the browser fetch and swap. The handlers live in this module and share the
/// app state.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(home))
        .route("/setup", get(setup))
        .route("/s/{space}", get(app_page))
        .route("/ui/spaces", post(create_space))
        .route("/ui/nav", get(nav))
        .route("/ui/search", get(search_all))
        .route("/ui/types", get(types_all))
        .route("/ui/spaces/{space}/tree", get(tree))
        .route("/ui/spaces/{space}/types", get(types))
        .route("/ui/spaces/{space}/search", get(search))
        .route("/ui/spaces/{space}/objects", post(create_object))
        .route("/ui/spaces/{space}/objects/{id}/details", get(details))
        .route("/ui/spaces/{space}/objects/{id}/fields", post(set_field))
        .route("/ui/spaces/{space}/objects/{id}/fields/proponi", post(propose_field))
        .route("/ui/spaces/{space}/objects/{id}/type", post(set_type))
        .route("/ui/spaces/{space}/objects/{id}/labels", post(set_labels))
        .route("/ui/spaces/{space}/objects/{id}/link", post(link))
        .route("/ui/spaces/{space}/objects/{id}/unlink", post(unlink))
        .route("/ui/spaces/{space}/objects/{id}/reorder", post(reorder))
        .route("/ui/spaces/{space}/objects/{id}/rel-attr", post(set_rel_attr))
        .route("/ui/spaces/{space}/objects/{id}/comments/{cid}/status", post(comment_status))
        .route("/ui/spaces/{space}/objects/{id}/comments/{cid}", delete(comment_delete))
}

/// Renders a template into an HTML response, converting a template failure into a 500
/// `ApiError` labeled `"template"`.
pub(crate) fn render(t: impl Template) -> UiResult {
    let html = t
        .render()
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "template", e.to_string()))?;
    Ok(Html(html).into_response())
}

// --- pagine ------------------------------------------------------------------

/// The home page: the list of spaces, the title of the working folder and a trash summary.
#[derive(Template)]
#[template(path = "home.html")]
struct HomePage {
    /// The open working folder: its full path and name.
    folder: (String, String),
    /// The folder can be switched from the app (not started with `--data`).
    can_switch: bool,
    /// The spaces, each ready for the list row.
    spaces: Vec<SpaceUi>,
    /// The trash (space id, entry count), when it is not empty.
    trash: Option<(Uuid, usize)>,
}

/// The open working folder as `(full path, folder name)` for the page title; `("", "")`
/// when no folder is open.
fn folder_of(st: &AppState) -> (String, String) {
    match st.workspace() {
        Some(w) => (
            w.path.display().to_string(),
            w.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| w.path.display().to_string()),
        ),
        None => (String::new(), String::new()),
    }
}

/// The first-run page: choose (or confirm) the working folder.
#[derive(Template)]
#[template(path = "setup.html")]
struct SetupPage {
    /// The suggested default folder path, pre-filled in the input.
    suggested: String,
    /// The folder can be chosen from the app (not started with `--data`).
    can_switch: bool,
}

/// The first-launch handler (or no valid folder): renders the `SetupPage` to choose the
/// working folder; redirects to `/` when a folder is already open.
async fn setup(State(st): State<AppState>) -> Response {
    if st.workspace().is_some() {
        return axum::response::Redirect::to("/").into_response();
    }
    match render(SetupPage {
        suggested: crate::config::suggested_folder().display().to_string(),
        can_switch: st.folders.is_some(),
    }) {
        Ok(r) => r.into_response(),
        Err(e) => e.into_response(),
    }
}

/// The home page: the list of spaces (the trash appears only when it holds something) and
/// the title of the working folder. The trash space is created here on first visit.
async fn home(State(st): State<AppState>, Extension(actor): Extension<Actor>) -> UiResult {
    let (st2, a2) = (st.clone(), actor.clone());
    let mut spaces = blocking(move || {
        st.core().trash(&actor)?; // il cestino nasce qui
        st.core().list_spaces(&actor)
    })
    .await?;
    // Il cestino compare solo se contiene qualcosa: per esempio dopo aver eliminato l'ultimo
    // spazio, è l'unico modo per ripristinarlo.
    let trash = spaces.iter().find(|s| s.kind == SpaceKind::Trash && !s.trash.is_empty()).map(|s| (s.id, s.trash.len()));
    spaces.retain(|s| s.kind != SpaceKind::Trash);
    let spaces = spaces.into_iter().map(|m| space_ui(&st2, &a2, m)).collect();
    render(HomePage {
        folder: folder_of(&st2),
        can_switch: st2.folders.is_some(),
        spaces,
        trash,
    })
}

/// The main page of a space: the app shell with its schema information and the ids of the
/// folder's spaces (for the tab bar).
#[derive(Template)]
#[template(path = "app.html")]
struct AppPage {
    /// The space's metadata (its name shows in the header).
    space: SpaceMeta,
    /// The open working folder: full path and name.
    folder: (String, String),
    /// The user's name, for the header.
    user: String,
    /// The creatable types `(key, name)` for the «New object» menu.
    types: Vec<(String, String)>,
    /// The proposed children and title field per type (JSON), for the «New object» dialog.
    schema_info: String,
    /// The space is encrypted and locked: the app asks to open it.
    locked: bool,
    /// The spaces the user sees in this folder (space-separated ids): remembered tabs of
    /// spaces that are gone (deleted, or from another folder) are discarded.
    spaces: String,
    /// The interface languages, for the View menu (docs/lingua.md).
    lingue: Vec<cs_i18n::Lingua>,
}

/// Whether the package of language `l` is not official (the menu says so next to the name).
fn non_ufficiale(l: &cs_i18n::Lingua) -> bool {
    l.pacchetto.as_ref().is_some_and(|p| !p.ufficiale)
}

/// The app page for a space: schema info for the menus, the seal state (locked when the
/// space is encrypted and closed) and the list of visible space ids for the tab bar.
async fn app_page(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
) -> UiResult {
    let user = actor.name.clone();
    let folder = folder_of(&st);
    let schema = st.core().schema_for(space);
    let core = st.core();
    let s = core.seal_state(space);
    let (space, spaces) = blocking(move || {
        let list = st.core().list_spaces(&actor)?;
        Ok((st.core().space(&actor, space)?, list))
    })
    .await?;
    let spaces = spaces.iter().map(|s| s.id.to_string()).collect::<Vec<_>>().join(" ");
    let _ = core;
    let lingue = cs_i18n::lingue();
    render(AppPage {
        space,
        folder,
        user,
        types: creatable_types(&schema),
        schema_info: schema_json(&schema),
        locked: s.cifrato && !s.aperto,
        spaces,
        lingue,
    })
}

/// The form data of the «create space» dialog.
#[derive(Deserialize)]
struct SpaceForm {
    /// The name of the new space.
    name: String,
}

/// Creates a space from the form and redirects the browser to it, via the `HX-Redirect`
/// header. The core call runs in a blocking task, so it never blocks the async runtime.
async fn create_space(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Form(form): Form<SpaceForm>,
) -> UiResult {
    let meta = blocking(move || st.core().create_space(&actor, &form.name)).await?;
    let mut headers = HeaderMap::new();
    headers.insert("HX-Redirect", HeaderValue::from_str(&format!("/s/{}", meta.id)).expect("id ascii"));
    Ok((StatusCode::NO_CONTENT, headers).into_response())
}

// --- colonna sinistra --------------------------------------------------------

/// The left-column tree fragment of a space (or of the trash): the nodes with their trash
/// notes and roles.
#[derive(Template)]
#[template(path = "tree.html")]
struct TreeFragment {
    /// The space the tree belongs to.
    space: Uuid,
    /// Each node with the trash note («from Romanzi · deleted in 29 days», only for objects
    /// moved to the trash, not their descendants) and the user's role on the row.
    nodes: Vec<(TreeNode, Option<String>, &'static str)>,
    /// Whether this is the top level of the tree (the rows get the root commands).
    is_root: bool,
    /// The trash tree: no arrows and no `+`, and the menu offers Restore and Delete.
    trash: bool,
    /// At the top level of the trash, the elements grouped by their source space.
    groups: Vec<TrashGroup>,
    /// The types of the space with a text (`data-has-text` on the rows: «Dividi…» only there).
    text_types: Vec<String>,
}

impl TreeFragment {
    /// Whether objects of `type_key` have a text.
    fn has_text(&self, type_key: &str) -> bool {
        self.text_types.iter().any(|t| t == type_key)
    }
}

/// The trash elements that come from one space, grouped under its name in the tree.
struct TrashGroup {
    /// The source space's id.
    space: Uuid,
    /// Its current name, or the one it had if the space was deleted.
    name: String,
    /// Whether the source space no longer exists.
    deleted: bool,
    /// The trashed nodes of this group.
    nodes: Vec<(TreeNode, Option<String>, &'static str)>,
}

/// The note of a trashed object: which space it comes from and how long before it is
/// deleted for good (rounded to whole days).
fn trash_note(e: &cs_core::TrashEntry) -> String {
    let now =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let left = (e.trashed_at + cs_core::TRASH_DAYS * 86_400).saturating_sub(now);
    let days = left.div_ceil(86_400);
    let when = match days {
        0 | 1 => cs_i18n::tr!("web-elimina-entro-giorno"),
        d => cs_i18n::tr!("web-elimina-tra-giorni", d = d),
    };
    let more = if e.count > 1 { cs_i18n::tr!("web-figli", v0 = e.count - 1) } else { String::new() };
    cs_i18n::tr!("web-testo-2", v0 = cs_store::display_space_name(&e.from_space_name), more = more, when = when)
}

/// The trash note without its «from space» prefix, for a node inside its space's group
/// (the group header already names the space).
fn trash_note_short(e: &cs_core::TrashEntry) -> String {
    let full = trash_note(e);
    full.split_once(" · ").map_or(full.clone(), |(_, rest)| rest.to_owned())
}

/// The query of the tree fragment: the parent node to expand (none for the top level).
#[derive(Deserialize)]
struct TreeQuery {
    /// The node whose children to show; `None` for the top level.
    parent: Option<Uuid>,
}

/// The left-column tree fragment of a space, or of the trash: fetches the nodes, adds each
/// row's role (only the permitted commands are shown) and, for the trash at the top level,
/// groups the nodes by their source space (with its current name, or the one it had when it is
/// gone).
/// Re-renders the fragment for htmx.
async fn tree(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
    Query(q): Query<TreeQuery>,
) -> UiResult {
    let parent = q.parent;
    let (nodes, meta, names, text_types) = blocking(move || {
        let core = st.core();
        let nodes = core.tree(&actor, space, parent)?;
        // I nomi degli spazi che esistono ancora (per i gruppi del cestino).
        let names: std::collections::HashMap<Uuid, String> = core.list_spaces(&actor)?.into_iter().map(|m| (m.id, m.name)).collect();
        // Il ruolo su ogni riga: la colonna sinistra mostra solo i comandi permessi.
        let nodes: Vec<_> = nodes.into_iter().map(|n| {
            let role = role_name(core.role_on(&actor, space, n.info.id));
            (n, role)
        }).collect();
        let text_types: Vec<String> = core.schema_for(space).types().iter().filter(|t| t.body).map(|t| t.key.clone()).collect();
        Ok((nodes, core.space(&actor, space)?, names, text_types))
    })
    .await?;
    let trash = meta.kind == SpaceKind::Trash;
    let grouped = trash && parent.is_none();
    let nodes: Vec<_> = nodes
        .into_iter()
        .map(|(n, role)| {
            let e = meta.trash.iter().find(|e| e.id == n.info.id);
            let note = e.map(if grouped { trash_note_short } else { trash_note });
            (n, note, role)
        })
        .collect();
    let mut groups: Vec<TrashGroup> = Vec::new();
    if grouped {
        for node in nodes {
            let from = meta.trash.iter().find(|e| e.id == node.0.info.id);
            let (sid, stored) = from.map_or((Uuid::nil(), String::new()), |e| (e.from_space, cs_store::display_space_name(&e.from_space_name)));
            match groups.iter_mut().find(|g| g.space == sid) {
                Some(g) => g.nodes.push(node),
                None => {
                    let current = names.get(&sid).filter(|n| !n.is_empty()).cloned();
                    groups.push(TrashGroup {
                        space: sid,
                        deleted: current.is_none(),
                        name: current.unwrap_or(if stored.is_empty() { cs_i18n::tr!("web-spazio-senza-nome") } else { stored }),
                        nodes: vec![node],
                    });
                }
            }
        }
        return render(TreeFragment { space, nodes: Vec::new(), is_root: true, trash, groups, text_types });
    }
    render(TreeFragment { space, nodes, is_root: parent.is_none(), trash, groups, text_types })
}

/// The «Types» fragment of a space: the objects grouped by type.
#[derive(Template)]
#[template(path = "types.html")]
struct TypesFragment {
    /// The groups, in schema type order.
    groups: TypeGroups,
}

/// The «Types» fragment of a space: lists the objects and their select-field values, then
/// renders the groups by type.
async fn types(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
) -> UiResult {
    let schema = st.core().schema_for(space);
    let (objects, values) =
        blocking(move || Ok((st.core().list_objects(&actor, space)?, st.core().field_values(&actor, space, None)?))).await?;
    render(TypesFragment { groups: group_by_type(&schema, space, objects, &values) })
}

/// The left-column navigation: every readable space, each expandable with its tree.
#[derive(Template)]
#[template(path = "nav.html")]
struct NavFragment {
    /// The spaces, in the order of the list, each with its badge state.
    spaces: Vec<SpaceUi>,
}

/// The left-column navigation handler: every readable space, each expandable with its tree.
/// The trash space is created here on first visit.
async fn nav(State(st): State<AppState>, Extension(actor): Extension<Actor>) -> UiResult {
    let spaces = blocking(move || {
        st.core().trash(&actor)?; // in modalità server il cestino di ognuno nasce qui
        let list = st.core().list_spaces(&actor)?;
        Ok(list.into_iter().map(|m| space_ui(&st, &actor, m)).collect())
    })
    .await?;
    render(NavFragment { spaces })
}

/// The objects grouped by type, one [`TypeGroup`] per type.
type TypeGroups = Vec<TypeGroup>;

/// The «Types» view across every readable space.
#[derive(Template)]
#[template(path = "types_all.html")]
struct TypesAllFragment {
    /// For every space, its objects grouped by type.
    spaces: Vec<(SpaceMeta, TypeGroups)>,
}

/// A group of the Types view: the elements of one type, with the select fields to group
/// them by option.
struct TypeGroup {
    /// The plural name of the type (e.g. «Personaggi»).
    plural: String,
    /// The type's key.
    key: String,
    /// The space the objects come from.
    space: Uuid,
    /// The elements, each with the options chosen in the select fields
    /// (`campo=opzione campo=opzione`, for the browser to group them).
    objects: Vec<(ObjectInfo, String)>,
    /// The select fields as `(key, name, options)`, with the options as `key=label`, one
    /// per line.
    selects: Vec<(String, String, String)>,
}

impl TypeGroup {
    /// How many objects the group holds (used by the template for the counts).
    fn len(&self) -> usize {
        self.objects.len()
    }
}

/// Groups the objects by type key, in schema type order with the plural name
/// («Personaggi»); types the schema does not know come after, sorted by key and named by
/// their key, without select fields. The select fields of each known type are attached for the
/// grouping controls.
fn group_by_type(
    schema: &cs_core::Schema,
    space: Uuid,
    objects: Vec<ObjectInfo>,
    values: &std::collections::HashMap<Uuid, std::collections::BTreeMap<String, Value>>,
) -> TypeGroups {
    let mut by_type: std::collections::BTreeMap<String, Vec<ObjectInfo>> = std::collections::BTreeMap::new();
    for o in objects {
        by_type.entry(o.type_key.clone()).or_default().push(o);
    }
    let make = |plural: String, key: String, list: Vec<ObjectInfo>| {
        let defs: Vec<&cs_schema::FieldDef> = schema
            .type_def(&key)
            .map(|t| t.fields.iter().filter(|f| matches!(f.kind, cs_schema::FieldKind::Select { .. } | cs_schema::FieldKind::MultiSelect { .. })).collect())
            .unwrap_or_default();
        let objects = list
            .into_iter()
            .map(|o| {
                let mut tags = Vec::new();
                for d in &defs {
                    match values.get(&o.id).and_then(|m| m.get(&d.key)) {
                        Some(Value::String(k)) => tags.push(format!("{}={k}", d.key)),
                        Some(Value::Array(a)) => tags.extend(a.iter().filter_map(Value::as_str).map(|k| format!("{}={k}", d.key))),
                        _ => {}
                    }
                }
                (o, tags.join(" "))
            })
            .collect();
        let selects = defs
            .iter()
            .map(|d| {
                let opts: Vec<String> = d.kind.options().iter().map(|o| format!("{}={}", o.key, o.label)).collect();
                (d.key.clone(), d.label.clone(), opts.join("\n"))
            })
            .collect();
        TypeGroup { plural, key, space, objects, selects }
    };
    let mut groups: TypeGroups = Vec::new();
    for t in schema.types() {
        if let Some(list) = by_type.remove(&t.key) {
            groups.push(make(t.plural.clone(), t.key.clone(), list));
        }
    }
    groups.extend(by_type.into_iter().map(|(k, list)| make(k.clone(), k, list)));
    groups
}

/// The «Types» view across every readable (non-trash) space, each with its objects grouped
/// by type.
async fn types_all(State(st): State<AppState>, Extension(actor): Extension<Actor>) -> UiResult {
    let spaces = blocking(move || {
        let mut out = Vec::new();
        for meta in st.core().list_spaces(&actor)?.into_iter().filter(|m| m.kind != SpaceKind::Trash) {
            let objects = st.core().list_objects(&actor, meta.id)?;
            let values = st.core().field_values(&actor, meta.id, None)?;
            let schema = st.core().schema_for(meta.id);
            let space = meta.id;
            out.push((meta, group_by_type(&schema, space, objects, &values)));
        }
        Ok(out)
    })
    .await?;
    render(TypesAllFragment { spaces })
}

/// How many documents per space the search shows: a word can live in hundreds of documents
/// (old versions of a book, for example), and past hits beyond the 30th used to be hidden.
const SEARCH_LIMIT: usize = 300;

/// Searches in every readable (non-trash) space and renders the shared results fragment;
/// with an empty query it renders an empty page. Space names and the extra excerpts are
/// shown.
async fn search_all(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Query(q): Query<SearchQuery>,
) -> UiResult {
    let query = q.q.trim().to_owned();
    let hits = if query.is_empty() {
        Vec::new()
    } else {
        let q2 = query.clone();
        blocking(move || {
            let mut out = Vec::new();
            for meta in st.core().list_spaces(&actor)?.into_iter().filter(|m| m.kind != SpaceKind::Trash) {
                for h in st.core().search(&actor, meta.id, &q2, SEARCH_LIMIT)? {
                    out.push(HitView {
                        space: meta.id,
                        space_name: meta.name.clone(),
                        object: h.object,
                        block: h.block,
                        title: h.title,
                        parts: snippet_parts(&h.snippet),
                        occorrenze: h.occorrenze,
                        altri: h.altri.iter().map(|m| (m.block, snippet_parts(&m.snippet))).collect(),
                    });
                }
            }
            Ok(out)
        })
        .await?
    };
    render(SearchFragment { query, hits, show_space: true })
}

/// A search result ready for the panel: where it was found, the title and the highlighted
/// excerpts.
struct HitView {
    /// The space the hit is in.
    space: Uuid,
    /// The space's name (cross-space search).
    space_name: String,
    /// The matched object.
    object: Uuid,
    /// The matched block, when the hit is in a specific block.
    block: Option<Uuid>,
    /// The object's title.
    title: String,
    /// The excerpt split into parts; `true` for the words that were found.
    parts: Vec<(String, bool)>,
    /// In how many blocks the word appears.
    occorrenze: usize,
    /// Other matches: block and excerpt.
    altri: Vec<(Uuid, Vec<(String, bool)>)>,
}

/// The search results page, shared by the per-space and the cross-space search.
#[derive(Template)]
#[template(path = "search.html")]
struct SearchFragment {
    /// The query that was searched.
    query: String,
    /// The hits, in search order.
    hits: Vec<HitView>,
    /// Whether to show the space of each hit (cross-space search).
    show_space: bool,
}

impl SearchFragment {
    /// With more than ten documents, the extra excerpts are gathered under «altri punti».
    fn compact(&self) -> bool {
        self.hits.len() > 10
    }

    /// At least one space hit the per-space limit: there may be more documents to show on
    /// request.
    fn capped(&self) -> bool {
        let mut per_space: std::collections::HashMap<Uuid, usize> = std::collections::HashMap::new();
        for h in &self.hits {
            *per_space.entry(h.space).or_default() += 1;
        }
        per_space.values().any(|n| *n >= SEARCH_LIMIT)
    }
}

/// The query of the search pages: the text to look for (`q`).
#[derive(Deserialize)]
struct SearchQuery {
    /// The search text, empty for a blank page.
    #[serde(default)]
    q: String,
}

/// Splits an excerpt whose found words are marked between `**` into highlightable parts:
/// each part with `false`, the `**…**` spans with `true`.
fn snippet_parts(snippet: &str) -> Vec<(String, bool)> {
    snippet
        .split("**")
        .enumerate()
        .filter(|(_, s)| !s.is_empty())
        .map(|(i, s)| (s.to_owned(), i % 2 == 1))
        .collect()
}

/// Searches within one space and renders the results fragment without space names.
async fn search(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
    Query(q): Query<SearchQuery>,
) -> UiResult {
    let query = q.q.trim().to_owned();
    let hits = if query.is_empty() {
        Vec::new()
    } else {
        let q2 = query.clone();
        blocking(move || st.core().search(&actor, space, &q2, SEARCH_LIMIT)).await?
    };
    let hits = hits
        .into_iter()
        .map(|h| HitView {
            space,
            space_name: String::new(),
            object: h.object,
            block: h.block,
            title: h.title,
            parts: snippet_parts(&h.snippet),
            occorrenze: h.occorrenze,
            altri: h.altri.iter().map(|m| (m.block, snippet_parts(&m.snippet))).collect(),
        })
        .collect();
    render(SearchFragment { query, hits, show_space: false })
}

/// The form data of a new object: a proposed type or a custom one, a title and an optional
/// parent.
#[derive(Deserialize)]
struct NewObjectForm {
    /// The chosen proposed type key, if any.
    #[serde(rename = "type", default)]
    type_key: String,
    /// A type key typed by hand («Altro…»).
    #[serde(default)]
    custom_type: String,
    /// The title of the new object.
    title: String,
    /// The parent id (empty for a top-level object).
    #[serde(default)]
    parent: String,
}

/// Creates an object (with a type from the menu or a custom one typed by hand) inside a
/// space, with the title as its title field, then tells the interface to open it via the
/// `HX-Trigger` header. The tree updates through the WebSocket event.
async fn create_object(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
    Form(form): Form<NewObjectForm>,
) -> UiResult {
    let type_key =
        if form.type_key.trim().is_empty() { form.custom_type.trim() } else { form.type_key.trim() };
    if type_key.is_empty() {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-scegli-scrivi-tipo")));
    }
    let parent = match form.parent.trim() {
        "" => None,
        p => Some(Uuid::parse_str(p).map_err(|_| ApiError::bad_request(cs_i18n::tr!("web-genitore-non-valido")))?),
    };
    let req = NewObject {
        type_key: type_key.to_owned(),
        parent,
        position: None,
        fields: [(st.core().schema_for(space).title_field(type_key).to_owned(), Value::from(form.title.trim()))]
            .into_iter()
            .collect(),
        body: None,
        has_body: true,
    };
    let view = blocking(move || st.core().create_object(&actor, space, req)).await?;
    // L'interfaccia apre subito il nuovo oggetto; l'albero si aggiorna con l'evento WebSocket.
    let trigger = serde_json::json!({ "cs:open": { "id": view.object.id } }).to_string();
    let mut headers = HeaderMap::new();
    headers.insert("HX-Trigger", HeaderValue::from_str(&trigger).expect("json ascii"));
    Ok((StatusCode::NO_CONTENT, headers).into_response())
}

// --- colonna destra ----------------------------------------------------------

/// The details panel of an object: everything the right column shows — fields, relations,
/// comments, images, categories, bookmarks — ready for the template.
#[derive(Template)]
#[template(path = "details.html")]
struct DetailsFragment {
    /// The space of the object.
    space: Uuid,
    /// The object's id.
    id: Uuid,
    /// The object's title.
    title: String,
    /// The type key of the object.
    type_key: String,
    /// The type name to show: of the proposed types, or the key.
    type_label: String,
    /// The proposed types for the type-change menu.
    types: Vec<(String, String)>,
    /// `true` when the current type is not among the proposed ones (it is added to the
    /// menu).
    type_custom: bool,
    /// When the object was last updated (RFC 3339).
    updated: Option<String>,
    /// Who made the last change, when it was another person of a shared space (only for those
    /// who may edit; empty otherwise).
    updated_by: String,
    /// The last change came from another person: signed by them (verified signature) or not.
    /// `None`: not from synchronization, or a change of my own.
    updated_signed: Option<bool>,
    /// Whether to show «History…» (there is a text, and the user may edit it).
    has_history: bool,
    /// Characters (with and without spaces) and words of the text, already formatted, when
    /// it has a body; then the character count as a plain number, for the editorial
    /// folders (computed in the app, which knows how many characters a folder is worth).
    stats: Option<(String, String, String, u64)>,
    /// The fields the schema declares for the type, in the schema's order.
    fields: Vec<FieldUi>,
    /// The fields without a schema definition («Altri campi»): key and value as text.
    free_fields: Vec<(String, String)>,
    /// For a calendar: how it is made and the problems of its definition.
    calendar_warnings: Vec<String>,
    /// Suggestions for the name of a free relation (those already used in the space).
    rel_names: Vec<String>,
    /// The `alias` field (empty when the object does not have it yet): it goes after the
    /// id, outside `fields`.
    alias: String,
    /// The viewer's personal tags on this object.
    tags: Vec<String>,
    /// Their tags already used elsewhere (as suggestions), without the object's own.
    tag_suggestions: Vec<String>,
    /// The object's categories the viewer sees: id and path («Luoghi › Montagna»).
    categories: Vec<(Uuid, String)>,
    /// The categories it can be put in: id, path and depth.
    category_options: Vec<(Uuid, String, usize)>,
    /// In the trash: everything is read-only.
    in_trash: bool,
    /// Cannot be edited: in the trash, or as reader or commenter of the space.
    readonly: bool,
    /// The role in the space, for the read-only note.
    role: &'static str,
    /// Whether comments and replies may be written and resolved.
    can_comment: bool,
    /// The relations, one section per relation and side (see `cs_core::relations`).
    sections: Vec<RelSectionUi>,
    /// A confirmation question for a link that would remove links from other objects'
    /// files.
    confirm: Option<ConfirmUi>,
    /// The mentions of the object (backlinks that cite it).
    mentions: Vec<Mention>,
    /// The headings of the document as (block id, level, text).
    outline: Vec<(Uuid, u8, String)>,
    /// The text's bookmarks (docs/segnalibri.md).
    bookmarks: Vec<(cs_model::Bookmark, Vec<BookmarkLink>)>,
    /// In the app, a synced space: the «Shared with» section, filled later by the browser
    /// (it asks the server who is there).
    shared_box: bool,
    /// The images of the text.
    images: Vec<ImageUi>,
    /// How many missing images can be downloaded from the internet.
    external_images: usize,
    /// The comments of the document, in block order; `depth` is the thread level.
    comments: Vec<CommentUi>,
    /// Suggestions still to decide.
    open_suggestions: usize,
    /// Whether suggestions can be accepted and rejected: the author (the owner).
    can_decide: bool,
}

/// A comment in the details panel, with its thread depth.
struct CommentUi {
    /// The comment's id.
    id: Uuid,
    /// The block it is anchored to, when it is.
    block: Option<Uuid>,
    /// The quoted text, when the comment quotes one.
    quote: Option<String>,
    /// The comment's status (`aperto`, `risolto`…).
    status: String,
    /// The comment's text.
    testo: String,
    /// The thread depth (capped for the layout).
    depth: usize,
    /// The commented text is gone.
    detached: bool,
    /// Who wrote it (empty: the app user, see [`user_name`]).
    author: String,
    /// Whether it can be deleted: it is mine, or the user may delete everyone's.
    can_delete: bool,
    /// For a suggestion: what it proposes («modificare», …) and the words added and
    /// removed.
    proposal: Option<ProposalUi>,
    /// Who accepted or refused the suggestion (empty: nobody yet, or the app user).
    decided_by: String,
    /// Whether it is the viewer's own (to withdraw their own suggestion).
    mine: bool,
    /// Written by the AI on the author's behalf: the model.
    via_ai: String,
    /// The AI dialog it comes from (private to the author).
    dialogo_ai: Option<Uuid>,
    /// A «resolved» / «reopened» note of a commenter (not a text): the status it set.
    sets_status: String,
}

/// A suggestion in the panel: the action and the per-word comparison.
struct ProposalUi {
    /// The action text («modificare», «creare elemento nuovo»…).
    action: String,
    /// The per-word segments as (`eq` | `ins` | `del`, text).
    segments: Vec<(&'static str, String)>,
    /// For an object proposal: the fields of the new element (label, value).
    fields: Vec<(String, String)>,
    /// The element created when the proposal was accepted.
    created: Option<Uuid>,
    /// The text of the link to `created` (`None`: «Apri l'elemento creato»).
    open_label: Option<String>,
}

/// A field value rendered as plain text for a row: strings as-is, arrays joined with
/// commas, and any other JSON value as its textual form.
fn value_text(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::Null => String::new(),
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(a) => a.iter().map(value_text).collect::<Vec<_>>().join(", "),
        v => v.to_string(),
    }
}

/// Builds the panel-ready [`ProposalUi`] from a core proposal: computes the action label
/// per suggestion kind, plus the per-word diff segments for edits/deletions/insertions and
/// object proposals, the old→new segments for a field proposal, and the new element's
/// fields for an object proposal. A move only carries its action label; so does the deletion
/// of a range («Dividi…»), with the link to the element the text was copied into.
fn proposal_ui(p: &cs_core::Proposal, schema: &cs_core::Schema, type_key: &str) -> ProposalUi {
    use cs_core::ProposalKind;
    let blocks = |b: &Option<cs_model::Block>| b.iter().cloned().collect::<Vec<_>>();
    let field_label = |t: &str, k: &str| {
        schema.type_def(t).and_then(|t| t.field(k)).map(|f| f.label.clone()).unwrap_or_else(|| k.to_string())
    };
    let (action, old, new) = match p.azione {
        ProposalKind::Modifica => (cs_i18n::tr!("web-proposal-edit"), blocks(&p.prima), blocks(&p.dopo)),
        // Un intervallo (da «Dividi…»): quanti blocchi e dove sono copiati, senza tutto il testo.
        ProposalKind::Eliminazione if !p.blocchi.is_empty() => {
            let n = p.blocchi.len();
            let action = match p.etichetta.as_deref().filter(|_| p.copiati_in.is_some()) {
                Some(e) => cs_i18n::tr!("web-proposal-delete-range-copied", n = n, title = e),
                None => cs_i18n::tr!("web-proposal-delete-range", n = n),
            };
            // Il collegamento alla copia porta il nome del figlio, come nel riquadro del margine.
            let open_label = Some(match p.etichetta.as_deref() {
                Some(e) => cs_i18n::tr!("sugg-open-copy", title = e),
                None => cs_i18n::tr!("sugg-open-copy-untitled"),
            });
            return ProposalUi { action, segments: Vec::new(), fields: Vec::new(), created: p.copiati_in, open_label };
        }
        ProposalKind::Eliminazione => (cs_i18n::tr!("web-proposal-delete"), blocks(&p.prima), vec![]),
        ProposalKind::Inserimento => (cs_i18n::tr!("web-proposal-add"), vec![], p.nuovi.clone()),
        ProposalKind::Spostamento => {
            let what = p.etichetta.as_deref().filter(|e| !e.is_empty()).map(|e| cs_i18n::tr!("web-proposal-quoted", label = e)).unwrap_or_else(|| cs_i18n::tr!("web-blocchi"));
            let what = match p.blocchi.len() {
                0 | 1 => what,
                2 => cs_i18n::tr!("web-blocco-segue", what = what),
                n => cs_i18n::tr!("web-blocchi-seguono", what = what, v1 = n - 1),
            };
            let dove = match (&p.dopo_il_blocco, p.etichetta_dove.as_deref()) {
                (None, _) => cs_i18n::tr!("web-all-inizio-testo"),
                (Some(_), Some(e)) if !e.is_empty() => cs_i18n::tr!("web-proposal-after", label = e),
                (Some(_), _) => cs_i18n::tr!("web-piu-avanti-testo"),
            };
            return ProposalUi { action: cs_i18n::tr!("web-spostare", what = what, dove = dove), segments: Vec::new(), fields: Vec::new(), created: None, open_label: None };
        }
        ProposalKind::Campo => {
            let campo = p.campo.as_deref().unwrap_or_default();
            let prima = p.valore_prima.as_ref().map(value_text).unwrap_or_default();
            let dopo = p.valore.as_ref().map(value_text).unwrap_or_default();
            let both = !prima.is_empty() && !dopo.is_empty();
            let mut segments = Vec::new();
            if !prima.is_empty() {
                segments.push(("del", prima));
            }
            if both {
                segments.push(("eq", " → ".to_string()));
            }
            if !dopo.is_empty() {
                segments.push(("ins", dopo));
            }
            let label = field_label(type_key, campo);
            let action = if p.valore.as_ref().is_none_or(|v| v.is_null()) {
                cs_i18n::tr!("web-campo-svuotare", v1 = label)
            } else {
                cs_i18n::tr!("web-campo", v1 = label)
            };
            return ProposalUi {
                action,
                segments,
                fields: Vec::new(),
                created: None,
                open_label: None,
            };
        }
        ProposalKind::Oggetto => {
            let tipo = p.tipo.as_deref().unwrap_or_default();
            let label = schema.type_def(tipo).map(|t| t.label.to_lowercase()).unwrap_or_else(|| tipo.to_string());
            let fields = p.campi.iter().map(|(k, v)| (field_label(tipo, k), value_text(v))).collect();
            let diff = cs_core::diff_bodies(&[], &p.nuovi);
            let segments = diff.blocks.into_iter().flat_map(|b| b.segments).map(|s| (s.op, s.text)).collect();
            return ProposalUi { action: cs_i18n::tr!("web-creare-elemento-nuovo", label = label), segments, fields, created: p.creato, open_label: None };
        }
    };
    let diff = cs_core::diff_bodies(&old, &new);
    let segments = diff.blocks.into_iter().flat_map(|b| b.segments).map(|s| (s.op, s.text)).collect();
    ProposalUi { action, segments, fields: Vec::new(), created: None, open_label: None }
}

/// The comments in thread order: each comment followed by its replies (sorted by creation,
/// since the ids are UUIDv7), with the thread depth. A reply whose parent comment is not in
/// the list (for example because it is on another object) starts at depth 0. Iterative, so
/// arbitrarily deep threads cannot overflow the stack.
fn thread_order(comments: Vec<CommentView>) -> Vec<(CommentView, usize)> {
    use std::collections::HashMap;
    let ids: std::collections::HashSet<Uuid> = comments.iter().map(|c| c.info.id).collect();
    let mut replies: HashMap<Uuid, Vec<CommentView>> = HashMap::new();
    let mut roots = Vec::new();
    for c in comments {
        match c.info.parent.filter(|p| ids.contains(p)) {
            Some(p) => replies.entry(p).or_default().push(c),
            None => roots.push(c),
        }
    }
    for list in replies.values_mut() {
        // Gli id sono UUIDv7: in ordine di creazione.
        list.sort_by_key(|c| c.info.id);
    }
    let mut out = Vec::new();
    let mut stack: Vec<(CommentView, usize)> = roots.into_iter().rev().map(|c| (c, 0)).collect();
    while let Some((c, depth)) = stack.pop() {
        if let Some(children) = replies.remove(&c.info.id) {
            stack.extend(children.into_iter().rev().map(|r| (r, depth + 1)));
        }
        out.push((c, depth));
    }
    out
}

/// A section of the relations panel, ready for the template: a relation seen from one side,
/// with the buttons and hints it needs.
struct RelSectionUi {
    /// The relation's key.
    key: String,
    /// The side (`out`, `in`, `sym`, `children`, `parent`), as the templates use it.
    side: &'static str,
    /// The relation's label.
    label: String,
    /// Whether the relation is declared in the schema.
    declared: bool,
    /// Whether the relation holds at most one item.
    one: bool,
    /// Whether the items can be reordered.
    reorder: bool,
    /// The types allowed for the other element, space-separated (for the search).
    types: String,
    /// The allowed types' names, for the hint in the search box.
    hint: String,
    /// The items of the section.
    items: Vec<RelItemUi>,
    /// A warning about the section, if any.
    warning: Option<String>,
    /// Whether new items can be added.
    can_add: bool,
    /// For the tree's children: the type proposed with «Nuovo…».
    new_type: Option<String>,
}

/// One item of a relations section: the linked object with the state of the link.
struct RelItemUi {
    /// The linked object's id.
    id: Uuid,
    /// Its title (empty when it cannot be read).
    title: String,
    /// The object is missing (broken link).
    broken: bool,
    /// The object is in the trash.
    trashed: bool,
    /// The object's type is no longer allowed by the relation.
    wrong_type: bool,
    /// Whether the link can be removed from this side.
    removable: bool,
    /// Who keeps the link in their file (to change its attributes).
    owner: Uuid,
    /// The attributes declared by the relation, with the values of this link.
    attrs: Vec<FieldUi>,
    /// The bookmark in the open object's text where the link has an end, if any.
    qui: Option<cs_core::BookmarkRef>,
    /// The bookmark in the other object's text where the link has an end, if any.
    altro: Option<cs_core::BookmarkRef>,
    /// The `da` end as stored in the holder's file (`""`: none), for the forms.
    da: String,
    /// The `a` end as stored in the holder's file (`""`: none), for the forms.
    a: String,
}

/// A link that starts from a bookmark of the open object, listed under that bookmark.
struct BookmarkLink {
    /// The label of the relation section the link is in.
    label: String,
    /// The linked object.
    other: Uuid,
    /// Its title (empty when it cannot be read).
    other_title: String,
    /// The object is missing (broken link).
    broken: bool,
    /// The bookmark at the other end, if the link has one.
    altro: Option<cs_core::BookmarkRef>,
}

impl RelSectionUi {
    /// Builds the panel-ready section from a core section: resolves the side, the search
    /// hint from the allowed types, the removable flag and the per-item attributes.
    fn new(s: RelSection, schema: &cs_core::Schema, space: Uuid) -> Self {
        let removable = matches!(s.side, Side::Out | Side::In | Side::Sym);
        let attr_defs: Vec<cs_schema::FieldDef> = if matches!(s.side, Side::Out | Side::In | Side::Sym) {
            schema.relation(&s.key).map(|r| r.attributes.clone()).unwrap_or_default()
        } else {
            Vec::new()
        };
        let hint = if s.types.is_empty() {
            cs_i18n::tr!("web-cerca-elemento-collegare")
        } else {
            let names: Vec<String> = s.types.iter().map(|t| schema.type_label(t).to_lowercase()).collect();
            cs_i18n::tr!("web-cerca-tipi", tipi = names.join(", "))
        };
        RelSectionUi {
            side: s.side.as_str(),
            types: s.types.join(" "),
            hint,
            new_type: (s.side == Side::Children).then(|| s.types.first().cloned()).flatten(),
            items: s
                .items
                .into_iter()
                .map(|i| {
                    let (da, a) = (i.da().to_owned(), i.a().to_owned());
                    RelItemUi {
                        id: i.id,
                        broken: i.title.is_none(),
                        title: i.title.unwrap_or_default(),
                        trashed: i.trashed,
                        wrong_type: i.wrong_type,
                        removable,
                        owner: i.owner,
                        attrs: attr_defs.iter().map(|d| FieldUi::new(d, i.attrs.get(&d.key), space)).collect(),
                        da,
                        a,
                        qui: i.qui,
                        altro: i.altro,
                    }
                })
                .collect(),
            key: s.key,
            label: s.label,
            declared: s.declared,
            one: s.one,
            reorder: s.reorder,
            warning: s.warning,
            can_add: s.can_add,
        }
    }
}

/// A pending confirmation: the data to repeat the link with the replacement, shown when
/// linking would remove links from other objects' files.
struct ConfirmUi {
    /// The relation's key.
    rel: String,
    /// The side of the panel (`out`, `in`, `sym`, `children`, `parent`).
    side: String,
    /// The id of the object being linked.
    target: Uuid,
    /// The bookmark in the open object's text, at the end of the link (empty: none).
    qui: String,
    /// The bookmark in the other object's text, at the end of the link (empty: none).
    altro: String,
    /// The lines describing the links that would be removed.
    lines: Vec<String>,
    /// The relation's label, for the question.
    relation: String,
}

/// The route handler of the details panel: renders it without a pending confirmation.
async fn details(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
) -> UiResult {
    render_details(st, actor, space, id).await
}

/// The categories, in tree order, each with its path («Luoghi › Montagna») and depth; the
/// recursion stops deeper than 12 levels, so a cycle in the files cannot hang the page.
pub(crate) fn category_paths(cats: &[cs_core::Category]) -> Vec<(Uuid, String, usize)> {
    /// Recursively collects the categories under `parent`, appending each with its path
    /// (prefixed with `prefix`) and depth, into `out`.
    fn walk(cats: &[cs_core::Category], parent: Option<Uuid>, prefix: &str, depth: usize, out: &mut Vec<(Uuid, String, usize)>) {
        for c in cats.iter().filter(|c| c.genitore == parent) {
            let path = if prefix.is_empty() { c.nome.clone() } else { format!("{prefix} › {}", c.nome) };
            out.push((c.id, path.clone(), depth));
            if depth < 12 {
                walk(cats, Some(c.id), &path, depth + 1, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(cats, None, "", 0, &mut out);
    out
}

/// The form of the tags/categories controls of the details panel: `azione` is `aggiungi`
/// or `togli`, with a `tag` or a `categoria`.
#[derive(Deserialize)]
struct LabelForm {
    /// The action: `aggiungi` or `togli`.
    azione: String,
    /// The tag to add or remove (several, comma-separated).
    #[serde(default)]
    tag: Option<String>,
    /// The category id to add or remove.
    #[serde(default)]
    categoria: Option<String>,
}

/// Adds or removes tags (personal: they change just by reading the object) and categories
/// of an object, then redraws the details panel.
async fn set_labels(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
    Form(f): Form<LabelForm>,
) -> UiResult {
    let mut ops = Vec::new();
    let add = f.azione == "aggiungi";
    if let Some(t) = f.tag.filter(|t| !t.trim().is_empty()) {
        // I tag sono personali: si cambiano anche solo leggendo l'oggetto. Più tag insieme,
        // separati da virgole.
        let tags: Vec<String> = t.split(',').filter(|t| !t.trim().is_empty()).map(str::to_string).collect();
        let (st2, actor2) = (st.clone(), actor.clone());
        blocking(move || {
            let (a, r) = if add { (tags, Vec::new()) } else { (Vec::new(), tags) };
            st2.core().change_tags(&actor2, space, id, &a, &r)
        })
        .await?;
    }
    if let Some(c) = f.categoria.filter(|c| !c.is_empty()) {
        let category = Uuid::parse_str(&c).map_err(|_| ApiError::bad_request(cs_i18n::tr!("web-categoria-non-valida")))?;
        ops.push(if add { Op::AddCategory { category } } else { Op::RemoveCategory { category } });
    }
    if !ops.is_empty() {
        let (st2, actor2) = (st.clone(), actor.clone());
        blocking(move || st2.core().apply_ops(&actor2, space, id, ops)).await?;
    }
    render_details(st, actor, space, id).await
}

/// The details panel for other UI modules: [`render_details`] without a pending
/// confirmation, exposed across the crate.
pub(crate) async fn render_details_pub(st: AppState, actor: Actor, space: Uuid, id: Uuid) -> UiResult {
    render_details(st, actor, space, id).await
}

/// Renders the details panel without a pending confirmation (the common case).
async fn render_details(st: AppState, actor: Actor, space: Uuid, id: Uuid) -> UiResult {
    render_details_with(st, actor, space, id, None).await
}

/// The full details panel — object, fields, relations, comments, images, stats — with an
/// optional pending link confirmation. Collects everything in one blocking call, then
/// builds each UI structure (fields, calendar rows, images, threaded comments) and renders
/// the template.
async fn render_details_with(st: AppState, actor: Actor, space: Uuid, id: Uuid, confirm: Option<ConfirmUi>) -> UiResult {
    let schema = st.core().schema_for(space);
    let (st0, a0) = (st.clone(), actor.clone());
    let (view, rels, back, used, in_trash, comments, cats, all_tags) = blocking(move || {
        let readonly = st.core().space(&actor, space)?.kind == SpaceKind::Trash;
        let view = st.core().get_object(&actor, space, id)?;
        let rels = st.core().relation_view(&actor, space, id)?;
        let back = st.core().backlinks(&actor, space, id)?;
        let used = st.core().relation_names(&actor, space)?;
        let comments = st.core().comments_for_object(&actor, space, id)?;
        let cats = st.core().visible_categories(&actor)?;
        let tags = (st.core().tags(&actor)?, st.core().object_tags(&actor, space, id)?);
        Ok((view, rels, back, used, readonly, comments, cats, tags))
    })
    .await?;
    let (all_tags, my_tags) = all_tags;
    let paths = category_paths(&cats);
    let core = st0.core();
    let on = |p| core.allows_on(&a0, space, Some(id), p);
    let can_edit = on(cs_core::Permission::ObjectEdit);
    let can_delete_any = on(cs_core::Permission::ObjectDelete);
    let can_comment = !in_trash && on(cs_core::Permission::Comment);
    let readonly = in_trash || !can_edit;
    let role = role_name(core.role_on(&a0, space, id));
    let o = view.object;
    let type_custom = !schema.creatable().any(|t| t.key == o.type_key);
    // Per le relazioni libere: i nomi già usati che lo schema non dichiara.
    let rel_names: Vec<String> = used.into_iter().filter(|n| schema.relation(n).is_none()).collect();

    // L'alias ha un posto suo, dopo l'id.
    let alias = o.fields.get(cs_model::ALIAS_FIELD).map(|v| v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string()));
    let type_def = schema.type_def(&o.type_key);
    let fields: Vec<FieldUi> = type_def
        .map(|t| {
            t.fields
                .iter()
                .filter(|f| f.key != cs_model::ALIAS_FIELD)
                // Un campo archiviato si vede solo se ha un valore.
                .filter(|f| !f.deprecated || o.fields.contains_key(&f.key))
                .map(|f| FieldUi::new(f, o.fields.get(&f.key), space))
                .collect()
        })
        .unwrap_or_default();
    // «Quando», la data dell'elemento intero, c'è per tutti i tipi (tranne commenti e
    // calendari): anche per quelli dell'utente che non lo dichiarano.
    let mut fields = fields;
    if o.type_key != cs_core::CALENDAR_TYPE
        && o.type_key != cs_model::COMMENT_TYPE
        && !type_def.is_some_and(|t| t.field(cs_core::OBJECT_DATE_FIELD).is_some())
    {
        if let Ok(def) = serde_json::from_value::<cs_schema::FieldDef>(serde_json::json!({
            "id": "00000000-0000-0000-0000-000000000000",
            "key": cs_core::OBJECT_DATE_FIELD,
            "label": cs_i18n::tr!("field-when"),
            "kind": "story_date",
            "help": cs_i18n::tr!("field-when-help"),
        })) {
            fields.push(FieldUi::new(&def, o.fields.get(cs_core::OBJECT_DATE_FIELD), space));
        }
    }
    // «Lingua», come «Quando», c'è per tutti i tipi che non la dichiarano: vale per l'elemento e
    // i discendenti che non ne indicano un'altra (`docs/lingua.md`).
    if o.type_key != cs_core::CALENDAR_TYPE
        && o.type_key != cs_model::COMMENT_TYPE
        && !type_def.is_some_and(|t| t.field(cs_core::OBJECT_LANG_FIELD).is_some())
    {
        fields.push(language_field(&core, &a0, space, id, &o, &schema));
    }
    // Le date della storia si leggono con i calendari che valgono qui: quelli del progetto (o
    // del romanzo…) che contiene l'elemento, poi quelli in cima allo spazio.
    let mut calendar_warnings: Vec<String> = Vec::new();
    if fields.iter().any(|f| f.kind == "story_date") || o.type_key == cs_core::CALENDAR_TYPE {
        let cals = core.calendars(space).unwrap_or_default();
        let families = core.families_for(&cals, Some(id));
        let default = families.first().copied();
        for f in fields.iter_mut().filter(|f| f.kind == "story_date") {
            let v = o.fields.get(&f.key);
            let d = v.and_then(cs_core::StoryDate::from_value);
            if let (Some(v), Some(text)) = (v, v.and_then(|v| cals.show_value(v, default))) {
                f.text = text;
                if let Err(e) = cals.check_value(v, default) {
                    f.help = cs_i18n::tr!("web-fuori-dalla-linea-tempo", e = e);
                }
            }
            let chosen = d.as_ref().and_then(|d| d.calendar).or(default.map(|f| f.fundamental));
            let mut opts: Vec<(String, String, bool)> = Vec::new();
            let many = families.len() > 1;
            for fam in &families {
                for c in &fam.calendars.list {
                    let label = if many && c.fundamental && !fam.scope_title.is_empty() { format!("{} ({})", c.name, fam.scope_title) } else { c.name.clone() };
                    opts.push((c.id.to_string(), label, Some(c.id) == chosen));
                }
            }
            // Una data in un calendario di un altro progetto (l'elemento è stato spostato).
            if let Some(c) = chosen.filter(|c| !opts.iter().any(|o| o.0 == c.to_string())).and_then(|c| cals.calendar(c)) {
                opts.push((c.id.to_string(), c.name.clone(), true));
            }
            f.options = opts;
            f.placeholder = if families.is_empty() { cs_i18n::tr!("web-prima-crea-calendario-nuovo-calendario") } else { cs_i18n::tr!("web-3-brumaio-312-brumaio-312") };
        }
        if o.type_key == cs_core::CALENDAR_TYPE {
            if let (Some(c), Some(fam)) = (cals.calendar(id), cals.family_of(id)) {
                calendar_warnings = c.warnings.clone();
                let len: u32 = c.months.iter().map(|m| m.days).sum();
                let role = if c.fundamental {
                    if fam.scope_title.is_empty() {
                        cs_i18n::tr!("web-calendario-fondamentale-dello-spazio")
                    } else {
                        cs_i18n::tr!("web-calendario-fondamentale", v0 = fam.scope_title)
                    }
                } else {
                    cs_i18n::tr!("web-calendario-aggiuntivo", v0 = fam.name())
                };
                calendar_warnings.insert(
                    0,
                    cs_i18n::tr!("web-mesi-giorni-anno", role = role, v1 = c.months.len(), len = len, v3 = if c.eras.is_empty() { String::new() } else { cs_i18n::tr!("web-calendar-eras", n = c.eras.len()) }),
                );
            }
        }
    }
    let free_fields = o
        .fields
        .iter()
        .filter(|(k, _)| k.as_str() != cs_model::ALIAS_FIELD && !cs_core::calendario::is_internal_field(k) && !type_def.is_some_and(|t| t.field(k).is_some()))
        // La lingua ha la sua riga (sopra), anche se il tipo non la dichiara.
        .filter(|(k, _)| k.as_str() != cs_core::OBJECT_LANG_FIELD || o.type_key == cs_core::CALENDAR_TYPE || o.type_key == cs_model::COMMENT_TYPE)
        .map(|(k, v)| (k.clone(), v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string())))
        .collect();

    // I legami che partono da un segnalibro di questo testo, sotto il segnalibro.
    let mut links_by_bookmark: std::collections::HashMap<String, Vec<BookmarkLink>> = std::collections::HashMap::new();
    for sec in &rels.sections {
        for it in &sec.items {
            if let Some(q) = &it.qui {
                links_by_bookmark.entry(q.id.clone()).or_default().push(BookmarkLink {
                    label: sec.label.clone(),
                    other: it.id,
                    other_title: it.title.clone().unwrap_or_default(),
                    broken: it.title.is_none(),
                    altro: it.altro.clone(),
                });
            }
        }
    }
    let sections = rels.sections.into_iter().map(|sec| RelSectionUi::new(sec, &schema, space)).collect();

    let bookmarks: Vec<(cs_model::Bookmark, Vec<BookmarkLink>)> =
        o.bookmarks()
            .into_iter()
            .map(|b| {
                let links = links_by_bookmark.remove(&b.id).unwrap_or_default();
                (b, links)
            })
            .collect();
    let shared_box = st0.users.is_none() && !in_trash && crate::sincro::load_state(&st0.core(), space).is_some();
    let outline = o
        .body
        .iter()
        .flatten()
        .filter_map(|b| match &b.kind {
            BlockKind::Heading { level, content } => Some((b.id, *level, plain_text(content))),
            _ => None,
        })
        .collect();

    // Le immagini del testo, nell'ordine: con la miniatura, o mancanti.
    let mut images = Vec::new();
    /// Collects the images of a block tree (images, and the images inside quotes and list
    /// items), in order, with the id of the block that holds each.
    fn visit(b: &cs_model::Block, out: &mut Vec<(Uuid, cs_model::Image)>) {
        match &b.kind {
            BlockKind::Image(img) => out.push((b.id, img.clone())),
            BlockKind::Quote { children } => children.iter().for_each(|c| visit(c, out)),
            BlockKind::List { items, .. } => items.iter().flat_map(|i| &i.children).for_each(|c| visit(c, out)),
            _ => {}
        }
    }
    for b in o.body.iter().flatten() {
        visit(b, &mut images);
    }
    let images: Vec<ImageUi> = images
        .into_iter()
        .map(|(block, img)| {
            let file = cs_store::media_file_of_src(&img.src).filter(|f| core.media_file(&a0, space, f).is_ok());
            let caption = plain_text(&img.caption);
            let label = [caption.trim(), img.alt.trim(), img.name.as_deref().unwrap_or("").trim()]
                .into_iter()
                .find(|t| !t.is_empty())
                .unwrap_or(&cs_i18n::tr!("web-senza-nome"))
                .to_owned();
            ImageUi {
                block,
                label,
                thumb: file.map(|f| format!("/api/spaces/{space}/media/{f}?w=240")),
                missing_from: if file.is_some() { None } else { Some(img.source.clone().unwrap_or(img.src.clone())) },
                external: file.is_none()
                    && [img.source.as_deref().unwrap_or(""), img.src.as_str()]
                        .iter()
                        .any(|u| u.starts_with("http://") || u.starts_with("https://")),
            }
        })
        .collect();

    // L'ultima modifica arrivata con la sincronizzazione: chi l'ha firmata conta più di ciò che
    // dice il file (`updated_by`), che chiunque abbia la chiave dello spazio può scrivere.
    let signed = if st0.users.is_none() { crate::sincro::last_signer(&core, space, id) } else { None };
    let last_by = match signed {
        Some(Some(s)) => Some(s),
        _ => o.updated_by,
    };

    let raw_comments = comments.clone();
    let comments: Vec<CommentUi> = thread_order(comments)
        .into_iter()
        .map(|(c, depth)| CommentUi {
            id: c.info.id,
            block: c.info.block,
            quote: c.info.quote,
            status: c.info.status,
            testo: c.testo,
            // Oltre qualche livello il rientro non aiuta più e ruba spazio al testo.
            depth: depth.min(4),
            detached: c.info.detached,
            author: c.info.author.map(|a| user_name(&st0, a)).unwrap_or_default(),
            can_delete: can_comment && (can_delete_any || c.info.author.is_some_and(|x| a0.is(x))),
            proposal: c.proposta.as_ref().map(|p| proposal_ui(p, &schema, &o.type_key)),
            decided_by: c.deciso_da.map(|a| user_name(&st0, a)).unwrap_or_default(),
            mine: c.info.author.is_some_and(|x| a0.is(x)),
            via_ai: c.via_ai.clone().unwrap_or_default(),
            dialogo_ai: c.dialogo_ai,
            sets_status: c.imposta_stato.clone().unwrap_or_default(),
        })
        .collect();
    let open_suggestions = comments.iter().filter(|c| c.proposal.is_some() && c.status == "aperto").count();
    // Le proposte aperte sui campi, sotto il loro campo.
    let cals = core.calendars(space).unwrap_or_default();
    let fam = core.default_family(&cals, id);
    for c in &raw_comments {
        let Some(p) = c.proposta.as_ref().filter(|p| p.azione == cs_core::ProposalKind::Campo) else { continue };
        if c.info.status != "aperto" || c.info.parent.is_some() {
            continue;
        }
        let Some(f) = fields.iter_mut().find(|f| Some(f.key.as_str()) == p.campo.as_deref()) else { continue };
        let v = p.valore.clone().unwrap_or(Value::Null);
        let text = match &v {
            Value::String(tag) if f.key == cs_core::OBJECT_LANG_FIELD && f.kind == "select" => language_label(tag),
            Value::Bool(b) => if *b { cs_i18n::tr!("web-si") } else { cs_i18n::tr!("web-no") },
            Value::Object(_) => cals.show_value(&v, fam).unwrap_or_else(|| value_text(&v)),
            other => schema
                .type_def(&o.type_key)
                .and_then(|t| t.field(&f.key))
                .map(|d| cs_schema::show_value(&d.kind, other).text)
                .unwrap_or_else(|| value_text(other)),
        };
        f.proposals.push(FieldProposalUi {
            id: c.info.id,
            author: c.info.author.map(|a| user_name(&st0, a)).unwrap_or_default(),
            text,
            mine: c.info.author.is_some_and(|x| a0.is(x)),
            via_ai: c.via_ai.clone().unwrap_or_default(),
        });
    }

    render(DetailsFragment {
        space,
        id,
        title: o.title(),
        type_label: schema.type_label(&o.type_key).to_owned(),
        type_custom,
        types: creatable_types(&schema),
        type_key: o.type_key.clone(),
        updated: o.updated.clone(),
        updated_by: match last_by {
            // Solo se è stato qualcun altro (uno spazio condiviso).
            Some(by) if can_edit && !crate::persone::sono_io(&st0, by) => {
                crate::history::display_name(&st0, by)
            }
            _ => String::new(),
        },
        updated_signed: match (signed, last_by) {
            (Some(Some(_)), Some(by)) if !crate::persone::sono_io(&st0, by) => Some(true),
            (Some(None), Some(by)) if !crate::persone::sono_io(&st0, by) => Some(false),
            _ => None,
        },
        has_history: can_edit && !in_trash && o.body.is_some(),
        stats: o.body.as_deref().map(|body| {
            // Dal file; per un file scritto da una versione precedente, dal corpo.
            let st = o.stats.unwrap_or_else(|| cs_model::TextStats::of_body(body));
            (thousands(st.chars), thousands(st.chars_no_spaces), thousands(st.words), st.chars)
        }),
        fields,
        free_fields,
        calendar_warnings,
        rel_names,
        alias: alias.unwrap_or_default(),
        tag_suggestions: all_tags
            .into_iter()
            .map(|t| t.tag)
            .filter(|t| !my_tags.iter().any(|x| cs_model::tag_key(x) == cs_model::tag_key(t)))
            .take(300)
            .collect(),
        tags: my_tags,
        categories: o.categorie.iter().filter_map(|c| paths.iter().find(|p| p.0 == *c).map(|p| (p.0, p.1.clone()))).collect(),
        category_options: paths.iter().filter(|p| !o.categorie.contains(&p.0)).cloned().collect(),
        in_trash,
        readonly,
        role,
        can_comment,
        open_suggestions,
        can_decide: core.can_edit_text(&a0, space, id),
        sections,
        confirm,
        mentions: back.mentions,
        outline,
        bookmarks,
        shared_box,
        external_images: images.iter().filter(|i| i.external).count(),
        images,
        comments,
    })
}

/// An image of the text in the details panel.
struct ImageUi {
    /// The block that holds the image.
    block: Uuid,
    /// The caption, the alt text or the file name.
    label: String,
    /// The thumbnail URL; `None`: the image is missing.
    thumb: Option<String>,
    /// Missing: where it came from (path or address).
    missing_from: Option<String>,
    /// Missing, from a web address: it can be downloaded.
    external: bool,
}

/// A declared field, ready for the panel: the control depends on the field's kind.
struct FieldUi {
    /// The field's key.
    key: String,
    /// The field's label.
    label: String,
    /// The kind, as in the files (`text`, `date`, `select`…).
    kind: &'static str,
    /// The help text of the field.
    help: String,
    /// The value as it is written in the input box.
    text: String,
    /// `false` when the value stored in the file does not follow the field's kind.
    valid: bool,
    /// For `select` and `multi_select`: (key, label, chosen).
    options: Vec<(String, String, bool)>,
    /// The unit of a `number` field, if any.
    unit: String,
    /// For `boolean`: whether the box is checked.
    checked: bool,
    /// For `image`: the image address; for `url`: the link.
    link: Option<String>,
    /// The input box placeholder.
    placeholder: String,
    /// For `select`: the empty option's label («—», or the inherited language).
    empty_label: String,
    /// The open proposals on this field (review mode).
    proposals: Vec<FieldProposalUi>,
}

/// A proposed value for a field, shown under the field in the panel.
struct FieldProposalUi {
    /// The proposal comment's id.
    id: Uuid,
    /// Who proposed it (empty: the app user, see [`user_name`]).
    author: String,
    /// The proposed value, as read (empty: clear the field).
    text: String,
    /// Whether it is the viewer's own proposal.
    mine: bool,
    /// The AI model, when the proposal was written by the AI on the author's behalf.
    via_ai: String,
}

impl FieldUi {
    /// Builds a panel-ready field from its schema definition and current value: computes
    /// the shown text, the chosen options, the link (image or url), the unit and the
    /// placeholder for the kind.
    fn new(def: &cs_schema::FieldDef, value: Option<&Value>, space: Uuid) -> FieldUi {
        use cs_schema::FieldKind;
        let shown = value.map(|v| cs_schema::show_value(&def.kind, v)).unwrap_or(cs_schema::Shown { text: String::new(), valid: true });
        let normalized = value.and_then(|v| cs_schema::normalize_value(&def.kind, v).ok().flatten());
        let chosen: Vec<String> = match &normalized {
            Some(Value::String(s)) => vec![s.clone()],
            Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect(),
            _ => Vec::new(),
        };
        let options = def
            .kind
            .options()
            .iter()
            .filter(|o| !o.deprecated || chosen.contains(&o.key))
            .map(|o| (o.key.clone(), o.label.clone(), chosen.contains(&o.key)))
            .collect();
        let link = match (&def.kind, &normalized) {
            (FieldKind::Image, Some(Value::String(src))) => {
                Some(format!("/api/spaces/{space}/media/{}", src.trim_start_matches("media/")))
            }
            (FieldKind::Url, Some(Value::String(u))) => Some(u.clone()),
            _ => None,
        };
        let (unit, placeholder) = match &def.kind {
            FieldKind::Number { unit, .. } => (unit.clone().unwrap_or_default(), String::new()),
            FieldKind::Date => (String::new(), cs_i18n::tr!("web-date-placeholder")),
            FieldKind::Tags => (String::new(), cs_i18n::tr!("web-separate-virgole")),
            FieldKind::Url => (String::new(), "https://…".to_owned()),
            _ => (String::new(), String::new()),
        };
        FieldUi {
            key: def.key.clone(),
            label: def.label.clone(),
            kind: def.kind.name(),
            help: def.help.clone().unwrap_or_default(),
            text: shown.text,
            valid: shown.valid,
            options,
            unit,
            checked: matches!(normalized, Some(Value::Bool(true))),
            link,
            placeholder,
            empty_label: "—".to_owned(),
            proposals: Vec::new(),
        }
    }
}

/// The name of a text language in the interface language: Italian uses the Italian name
/// (with the native name when they differ), every other interface language uses the native
/// name. Unknown tags fall back to [`cs_core::language_name`].
fn language_label(tag: &str) -> String {
    match cs_core::LANGUAGES.iter().find(|(t, _, _)| *t == tag) {
        Some((_, it, native)) if crate::i18n::current() == "it" => {
            if it == native { (*it).to_owned() } else { format!("{it} — {native}") }
        }
        Some((_, _, native)) => (*native).to_owned(),
        None => cs_core::language_name(tag),
    }
}

/// The «Lingua» row of the details panel: the known languages as options (plus a
/// hand-written one the list does not have), the object's own language as the chosen
/// value and, when empty, the language inherited from the nearest ancestor as the empty
/// label.
fn language_field(core: &Core, actor: &Actor, space: Uuid, id: Uuid, o: &cs_model::Object, schema: &cs_schema::Schema) -> FieldUi {
    let own = cs_core::own_language(o);
    let mut options: Vec<(String, String, bool)> = cs_core::LANGUAGES
        .iter()
        .map(|(tag, _, _)| ((*tag).to_owned(), language_label(tag), own.as_deref() == Some(*tag)))
        .collect();
    // Una lingua scritta a mano che l'elenco non ha.
    if let Some(tag) = own.as_deref().filter(|t| !cs_core::LANGUAGES.iter().any(|(x, _, _)| x == t)) {
        options.push((tag.to_owned(), language_label(tag), true));
    }
    let inherited = core
        .parent_of(actor, space, id)
        .ok()
        .flatten()
        .and_then(|p| core.language_of(space, p).ok().flatten())
        .map(|l| {
            let from = core
                .get_object(actor, space, l.from)
                .ok()
                .and_then(|v| v.object.fields.get(schema.title_field(&v.object.type_key)).and_then(Value::as_str).map(str::to_owned))
                .unwrap_or_default();
            (language_label(&l.tag), from)
        });
    let empty_label = match inherited {
        Some((lang, from)) if !from.trim().is_empty() => cs_i18n::tr!("field-lang-inherit-from", lang = lang, from = from.trim()),
        Some((lang, _)) => cs_i18n::tr!("field-lang-inherit", lang = lang),
        None => cs_i18n::tr!("field-lang-none"),
    };
    FieldUi {
        key: cs_core::OBJECT_LANG_FIELD.to_owned(),
        label: cs_i18n::tr!("field-lang"),
        kind: "select",
        help: cs_i18n::tr!("field-lang-help"),
        text: own.as_deref().map(language_label).unwrap_or_default(),
        valid: true,
        options,
        unit: String::new(),
        checked: false,
        link: None,
        placeholder: String::new(),
        empty_label,
        proposals: Vec::new(),
    }
}

/// Reads the field and value of a panel form. The form sends `field` and one or more
/// `value` entries (several for multi-select, none for an unchecked box), plus
/// `calendario` for story dates. Schema-declared fields are read according to their kind
/// (numbers with a comma, Italian dates…, story dates with the space's calendars); free
/// fields stay as text. Returns `(field, value)`, with `None` meaning «remove the field».
fn field_from_form(core: &Core, actor: &Actor, space: Uuid, id: Uuid, form: Vec<(String, String)>) -> cs_core::Result<(String, Option<Value>)> {
    let field = form.iter().find(|(k, _)| k == "field").map(|(_, v)| v.trim().to_owned()).unwrap_or_default();
    if field.is_empty() {
        return Err(cs_core::CoreError::Invalid(cs_i18n::tr!("web-nome-campo-vuoto")));
    }
    let calendar = form.iter().find(|(k, _)| k == "calendario").map(|(_, v)| v.clone());
    let values: Vec<String> = form.into_iter().filter(|(k, _)| k == "value").map(|(_, v)| v).collect();
    let object = core.get_object(actor, space, id)?.object;
    let schema = core.schema_for(space);
    let declared = schema.type_def(&object.type_key).and_then(|t| t.field(&field));
    let story_label = cs_core::calendario::story_date_label(schema.type_def(&object.type_key), &field);
    let value = match declared {
        _ if story_label.is_some() => {
            let cal = calendar.as_deref().and_then(|c| c.parse::<Uuid>().ok());
            let label = story_label.unwrap_or_default();
            core.parse_story_date(space, Some(id), cal, values.first().map(String::as_str).unwrap_or("")).map_err(|e| match e {
                cs_core::CoreError::Invalid(m) => cs_core::CoreError::Invalid(format!("«{label}»: {m}")),
                other => other,
            })?
        }
        Some(def) => cs_schema::parse_input(&def.kind, &values).map_err(|e| cs_core::CoreError::Invalid(format!("«{}»: {e}", def.label)))?,
        None => values.first().map(|v| v.trim()).filter(|v| !v.is_empty()).map(Value::from),
    };
    Ok((field, value))
}

/// Sets a field value from the panel form and redraws the details panel.
async fn set_field(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
    Form(form): Form<Vec<(String, String)>>,
) -> UiResult {
    let (st2, actor2) = (st.clone(), actor.clone());
    blocking(move || {
        let core = st2.core();
        let (field, value) = field_from_form(&core, &actor2, space, id, form)?;
        core.apply_ops(&actor2, space, id, vec![Op::SetField { field, value }])
    })
    .await?;
    render_details(st, actor, space, id).await
}

/// Like `set_field`, but the value becomes a proposal (review mode): the document's author
/// decides, and the proposal is shown under the field.
async fn propose_field(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
    Form(form): Form<Vec<(String, String)>>,
) -> UiResult {
    let (st2, actor2) = (st.clone(), actor.clone());
    blocking(move || {
        let core = st2.core();
        let (field, value) = field_from_form(&core, &actor2, space, id, form)?;
        let p = cs_core::NewProposal { azione: cs_core::ProposalKind::Campo, campo: Some(field), valore: Some(value.unwrap_or(Value::Null)), ..Default::default() };
        core.suggest(&actor2, space, id, vec![p])
    })
    .await?;
    render_details(st, actor, space, id).await
}

/// The form of the relations panel: the relation, the side, the target, an optional
/// already-given confirmation and a reorder delta.
#[derive(Deserialize)]
struct LinkForm {
    /// The relation's key.
    rel: String,
    /// From which side of the panel (`out`, `in`, `sym`, `children`, `parent`); `out`
    /// when missing.
    #[serde(default)]
    side: String,
    /// The id of the target object.
    #[serde(default)]
    target: String,
    /// `"1"`: the confirmation (that links are removed) was already given.
    #[serde(default)]
    replace: String,
    /// For reordering: `-1` or `1`.
    #[serde(default)]
    delta: i32,
    /// The bookmark in the open object's text at the end of the link (empty: none).
    #[serde(default)]
    qui: String,
    /// The bookmark in the other object's text at the end of the link (empty: none).
    #[serde(default)]
    altro: String,
}

impl LinkForm {
    /// The target id, parsed from the form's `target` field; a bad request when it is not
    /// a valid id.
    fn target(&self) -> Result<Uuid, ApiError> {
        self.target.trim().parse().map_err(|_| ApiError::bad_request(cs_i18n::tr!("web-scegli-elemento-collegare")))
    }

    /// The link's ends as stored in the holder's file: for `out` and `sym` the holder is the
    /// open object (`da` = `qui`), for `in` it is the other one (`da` = `altro`). A bad
    /// request for the tree sides, which take no ends.
    fn ends(&self) -> Result<Anchors, ApiError> {
        let some = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_owned());
        let (qui, altro) = (some(&self.qui), some(&self.altro));
        match self.side() {
            Side::Children | Side::Parent if qui.is_some() || altro.is_some() => {
                Err(ApiError::bad_request(cs_i18n::tr!("web-capi-nell-albero")))
            }
            Side::In => Ok(Anchors { da: altro, a: qui }),
            _ => Ok(Anchors { da: qui, a: altro }),
        }
    }

    /// The link side of this form, defaulting to `out` when the field is absent or invalid.
    fn side(&self) -> Side {
        Side::parse(&self.side).unwrap_or(Side::Out)
    }
}

/// Links the open object (`id`) to another, from the section side: the owner is the open
/// object for `out` and `sym`, the other object for `in`; for the tree side it is a move.
/// When the link would remove links from other objects' files, the panel comes back asking
/// for confirmation ([`ConfirmUi`]).
async fn link(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
    Form(form): Form<LinkForm>,
) -> UiResult {
    let target = form.target()?;
    let side = form.side();
    let rel = form.rel.trim().to_owned();
    let replace = form.replace == "1";
    let ends = form.ends()?;
    let (qui, altro) = (form.qui.trim().to_owned(), form.altro.trim().to_owned());
    let (owner, other) = match side {
        Side::In | Side::Parent => (target, id),
        Side::Out | Side::Sym | Side::Children => (id, target),
    };
    let (st2, actor2, rel2) = (st.clone(), actor.clone(), rel.clone());
    let result = blocking(move || st2.core().link_ends(&actor2, space, owner, &rel2, other, &ends, Some(id), replace)).await;
    match result {
        Ok(()) => render_details(st, actor, space, id).await,
        Err(ApiError { link: Some(c), .. }) => {
            let label = st.core().schema_for(space).relation(&rel).map(|r| r.label.clone()).unwrap_or_else(|| rel.clone());
            let confirm = ConfirmUi {
                rel,
                side: side.as_str().to_owned(),
                target,
                qui,
                altro,
                lines: c.removals.iter().map(|r| r.text.clone()).collect(),
                relation: label,
            };
            render_details_with(st, actor, space, id, Some(confirm)).await
        }
        Err(e) => Err(e),
    }
}

/// Removes a link, as seen from `id`'s panel, then redraws the details.
async fn unlink(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
    Form(form): Form<LinkForm>,
) -> UiResult {
    let target = form.target()?;
    let (a, b) = match form.side() {
        Side::In => (target, id),
        _ => (id, target),
    };
    let rel = form.rel.clone();
    let ends = form.ends()?;
    let (st2, actor2) = (st.clone(), actor.clone());
    blocking(move || st2.core().unlink_ends(&actor2, space, a, &rel, b, &ends)).await?;
    render_details(st, actor, space, id).await
}

/// Sets an attribute of a link, as seen from `id`'s panel: the form sends `rel`, `owner`
/// (who holds the link), `other` (the other end), `attr` (the attribute key) and one or
/// more `value` entries, parsed according to the attribute's kind.
async fn set_rel_attr(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
    Form(form): Form<Vec<(String, String)>>,
) -> UiResult {
    let get = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.trim().to_owned()).unwrap_or_default();
    let (rel, attr) = (get("rel"), get("attr"));
    let parse = |k: &str| get(k).parse::<Uuid>().map_err(|_| ApiError::bad_request(cs_i18n::tr!("web-collegamento-non-valido")));
    let (owner, other) = (parse("owner")?, parse("other")?);
    // I capi come stanno nel file di chi tiene il legame (`da` nel suo testo, `a` nel target).
    let some = |k: &str| Some(get(k)).filter(|v| !v.is_empty());
    let ends = Anchors { da: some("da"), a: some("a") };
    let values: Vec<String> = form.iter().filter(|(k, _)| k == "value").map(|(_, v)| v.clone()).collect();
    let (st2, actor2) = (st.clone(), actor.clone());
    blocking(move || {
        let core = st2.core();
        let schema = core.schema_for(space);
        let def = schema
            .relation(&rel)
            .and_then(|r| r.attributes.iter().find(|a| a.key == attr))
            .cloned()
            .ok_or_else(|| cs_core::CoreError::Invalid(cs_i18n::tr!("web-attributo-sconosciuto", attr = attr)))?;
        let value = cs_schema::parse_input(&def.kind, &values)
            .map_err(|e| cs_core::CoreError::Invalid(format!("«{}»: {e}", def.label)))?;
        core.set_relation_attr_ends(&actor2, space, owner, &rel, other, &ends, &attr, value)
    })
    .await?;
    render_details(st, actor, space, id).await
}

/// Moves a link up or down in its owner's list — the sign of the form's `delta` — then
/// redraws the details.
async fn reorder(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
    Form(form): Form<LinkForm>,
) -> UiResult {
    let target = form.target()?;
    let (rel, delta) = (form.rel.clone(), form.delta.signum());
    let ends = form.ends()?;
    let (st2, actor2) = (st.clone(), actor.clone());
    blocking(move || st2.core().reorder_relation_ends(&actor2, space, id, &rel, target, &ends, delta)).await?;
    render_details(st, actor, space, id).await
}

/// The form of the type-change control: a proposed type or a custom one.
#[derive(Deserialize)]
struct TypeForm {
    /// The chosen proposed type key.
    #[serde(default, rename = "type")]
    type_key: String,
    /// A type key typed by hand («Altro…»).
    #[serde(default)]
    custom_type: String,
}

/// Changes the type from the details panel: a proposed type or, with «Altro…», a free
/// name, then redraws the details.
async fn set_type(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
    Form(form): Form<TypeForm>,
) -> UiResult {
    let type_key = if form.type_key.trim().is_empty() { form.custom_type } else { form.type_key };
    let type_key = type_key.trim().to_owned();
    if type_key.is_empty() {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-tipo-dell-oggetto-vuoto")));
    }
    let (st2, actor2) = (st.clone(), actor.clone());
    blocking(move || st2.core().apply_ops(&actor2, space, id, vec![Op::SetType { type_key }])).await?;
    render_details(st, actor, space, id).await
}

/// The form of the comment status buttons: the status to set.
#[derive(Deserialize)]
struct CommentStatusForm {
    /// The new status (`risolto`, `aperto`…).
    stato: String,
}

/// Changes a comment's status (the `stato` of the form) and redraws the details panel.
async fn comment_status(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id, cid)): Path<(Uuid, Uuid, Uuid)>,
    Form(form): Form<CommentStatusForm>,
) -> UiResult {
    let (st2, actor2) = (st.clone(), actor.clone());
    blocking(move || st2.core().set_comment_status(&actor2, space, cid, &form.stato)).await?;
    render_details(st, actor, space, id).await
}

/// Deletes a comment (and its replies) and redraws the details panel.
async fn comment_delete(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id, cid)): Path<(Uuid, Uuid, Uuid)>,
) -> UiResult {
    let (st2, actor2) = (st.clone(), actor.clone());
    blocking(move || st2.core().delete_comment(&actor2, space, cid)).await?;
    render_details(st, actor, space, id).await
}

#[cfg(test)]
mod tests {
    use super::snippet_parts;

    /// An excerpt with `**…**` marks around the found words splits into highlightable
    /// parts, with the marked spans flagged `true`.
    #[test]
    fn estratto_diviso_in_parti() {
        assert_eq!(
            snippet_parts("Quando Anna **entrò**, il **fuoco**"),
            vec![
                ("Quando Anna ".to_owned(), false),
                ("entrò".to_owned(), true),
                (", il ".to_owned(), false),
                ("fuoco".to_owned(), true)
            ]
        );
    }
}

/// Formats a whole number with dots as thousands separators, as written in Italian
/// (`12.345`; numbers below 1000 unchanged).
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod thousands_tests {
    /// Numbers are formatted with the Italian thousands separator, and numbers below 1000
    /// are unchanged.
    #[test]
    fn punto_delle_migliaia() {
        assert_eq!(super::thousands(0), "0");
        assert_eq!(super::thousands(999), "999");
        assert_eq!(super::thousands(1000), "1.000");
        assert_eq!(super::thousands(1234567), "1.234.567");
    }
}
