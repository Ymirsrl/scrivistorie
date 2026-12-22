//! Viste per campo: la tabella degli elementi di un tipo, con una colonna per campo, e i
//! valori dei campi per raggruppare la vista Tipi per opzione.
//!
//! Ordinamento e filtri li fa l'interfaccia: qui ci sono, per ogni cella, il testo da mostrare
//! e una chiave d'ordine (un numero o un testo) secondo il genere del campo.

use std::collections::{BTreeMap, HashMap};

use cs_model::{Uuid, ALIAS_FIELD, COMMENT_TYPE};
use cs_schema::{FieldDef, FieldKind};
use serde::Serialize;
use serde_json::Value;

use crate::{lock, Actor, Core, Result};

/// A column of the table.
#[derive(Clone, Debug, Serialize)]
pub struct TableColumn {
    /// The field key (or the free-field key) this column shows.
    pub key: String,
    /// The label shown in the header: the schema field label, or the key.
    pub label: String,
    /// The field kind, as in the files (`text`, `select`…); `free` for a field the type does
    /// not declare.
    pub kind: &'static str,
    /// For `select` and `multi_select`: the (key, label) options, in the schema order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<(String, String)>,
}

/// A cell: the text to show and the key to sort by.
#[derive(Clone, Debug, Serialize)]
pub struct TableCell {
    /// The text shown in the cell, already formatted (dates and numbers localized).
    pub text: String,
    /// A number (numbers, story dates, option position) or a text used to order the rows.
    pub sort: Value,
    /// For choices: the keys of the chosen options (for the filters).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<String>,
}

/// One row of the table: an element of the type.
#[derive(Clone, Debug, Serialize)]
pub struct TableRow {
    /// The id of the element.
    pub id: Uuid,
    /// The title of the element.
    pub title: String,
    /// The modification date of the element file, if known.
    pub updated: Option<String>,
    /// The cells, keyed by column key (empty cells are omitted).
    pub cells: BTreeMap<String, TableCell>,
}

/// The table of the elements of a type in a space.
#[derive(Clone, Debug, Serialize)]
pub struct TypeTable {
    /// The type key, as in the files.
    #[serde(rename = "type")]
    pub type_key: String,
    /// The label of the type.
    pub label: String,
    /// The plural label of the type.
    pub plural: String,
    /// The title column (the field that acts as title), if the type has one.
    pub title_field: Option<String>,
    /// The columns in display order.
    pub columns: Vec<TableColumn>,
    /// The rows, one per element of the type.
    pub rows: Vec<TableRow>,
}

impl Core {
    /// The field values of the elements of a space (of a type, if given), from the cache.
    ///
    /// Requires entering the space and that the space exists. Only the elements readable by
    /// `actor` are kept. Returns a map from element id to the map of its field values, as
    /// stored in the files (not formatted). Can fail with an authorization, space or index
    /// error.
    pub fn field_values(&self, actor: &Actor, space: Uuid, type_key: Option<&str>) -> Result<HashMap<Uuid, BTreeMap<String, Value>>> {
        self.authorize_enter(actor, space)?;
        self.require_space(space)?;
        let readable = self.readable_set(actor, space)?;
        let rows = lock(&self.index).field_values_in_space(space, type_key)?;
        let mut out: HashMap<Uuid, BTreeMap<String, Value>> = HashMap::new();
        for (o, f, v) in rows {
            if readable.as_ref().is_none_or(|r| r.contains(&o)) {
                out.entry(o).or_default().insert(f, v);
            }
        }
        Ok(out)
    }

    /// The table of a type: one row per element, one column per declared field (stored ones
    /// only if someone has a value), then the free fields that appear in the files.
    ///
    /// Builds the columns from the schema of the space: the declared fields of the type (the
    /// alias and title fields excluded, deprecated ones only when used, and none at all for
    /// the comment type), followed by the alphabetically sorted free fields found in the
    /// files but not declared by the type (with special labels for the story date and
    /// language fields). For every element of the type a row is built whose cells come from
    /// [`Self::cell`]; empty cells are omitted. Fails with the same errors as
    /// [`Self::field_values`] plus object loading errors.
    pub fn type_table(&self, actor: &Actor, space: Uuid, type_key: &str) -> Result<TypeTable> {
        let objects: Vec<_> = self.list_objects(actor, space)?.into_iter().filter(|o| o.type_key == type_key).collect();
        let values = self.field_values(actor, space, Some(type_key))?;
        let schema = self.schema_for(space);
        let ty = schema.type_def(type_key);
        let calendars = self.calendars(space).unwrap_or_default();
        let used = |k: &str| values.values().any(|m| m.contains_key(k));
        let title_field = ty.map(|t| t.title_field.clone()).filter(|t| !t.is_empty());
        let mut defs: Vec<&FieldDef> = ty
            .map(|t| {
                t.fields
                    .iter()
                    .filter(|f| f.key != ALIAS_FIELD && Some(&f.key) != title_field.as_ref() && (!f.deprecated || used(&f.key)))
                    .collect()
            })
            .unwrap_or_default();
        if type_key == COMMENT_TYPE {
            defs.clear();
        }
        let mut columns: Vec<TableColumn> = defs
            .iter()
            .map(|f| TableColumn {
                key: f.key.clone(),
                label: f.label.clone(),
                kind: f.kind.name(),
                options: f.kind.options().iter().filter(|o| !o.deprecated || used(&f.key)).map(|o| (o.key.clone(), o.label.clone())).collect(),
            })
            .collect();
        // Campi liberi: quelli nei file che il tipo non dichiara.
        let mut free: Vec<String> = values
            .values()
            .flat_map(|m| m.keys())
            .filter(|k| {
                k.as_str() != ALIAS_FIELD
                    && Some(*k) != title_field.as_ref()
                    && ty.is_none_or(|t| t.field(k).is_none())
                    && !crate::calendario::is_internal_field(k)
            })
            .cloned()
            .collect();
        free.sort();
        free.dedup();
        columns.extend(free.iter().map(|k| {
            if k == crate::OBJECT_DATE_FIELD {
                TableColumn { key: k.clone(), label: cs_i18n::tr!("field-when"), kind: "story_date", options: Vec::new() }
            } else if k == crate::OBJECT_LANG_FIELD {
                TableColumn { key: k.clone(), label: cs_i18n::tr!("field-lang"), kind: "free", options: Vec::new() }
            } else {
                TableColumn { key: k.clone(), label: k.clone(), kind: "free", options: Vec::new() }
            }
        }));

        let rows = objects
            .into_iter()
            .map(|o| {
                let vals = values.get(&o.id);
                let fam = self.default_family(&calendars, o.id);
                let mut cells = BTreeMap::new();
                for c in &columns {
                    let Some(v) = vals.and_then(|m| m.get(&c.key)) else { continue };
                    let def = defs.iter().find(|d| d.key == c.key);
                    let cell = match def {
                        Some(d) => self.cell(&d.kind, v, &calendars, fam),
                        // «Quando» anche dove il tipo non lo dichiara.
                        None if c.key == crate::OBJECT_DATE_FIELD && crate::StoryDate::from_value(v).is_some() => {
                            self.cell(&FieldKind::StoryDate, v, &calendars, fam)
                        }
                        None => {
                            let text = match v {
                                Value::String(s) if c.key == crate::OBJECT_LANG_FIELD => crate::language_name(s),
                                Value::String(s) => s.clone(),
                                other => other.to_string(),
                            };
                            TableCell { sort: Value::from(text.to_lowercase()), text, keys: Vec::new() }
                        }
                    };
                    if !cell.text.is_empty() {
                        cells.insert(c.key.clone(), cell);
                    }
                }
                TableRow { id: o.id, title: o.title, updated: o.updated, cells }
            })
            .collect();
        Ok(TypeTable {
            type_key: type_key.to_owned(),
            label: ty.map_or_else(|| type_key.to_owned(), |t| t.label.clone()),
            plural: ty.map_or_else(|| type_key.to_owned(), |t| t.plural.clone()),
            title_field,
            columns,
            rows,
        })
    }

    /// The cell for a field value: text, sort key and option keys, according to the field kind.
    ///
    /// The value is first normalized for the field kind. The option keys are the ones chosen
    /// for selects and multi-selects; the text is localized (story dates through the space
    /// calendars, other kinds through [`cs_schema::display_value`]); the sort key is a number
    /// for numeric, selection-position, boolean and story-date kinds, the raw date string for
    /// dates, and the lowercased text otherwise. Never fails: normalization and display
    /// problems fall back to empty or default values.
    fn cell(&self, kind: &FieldKind, v: &Value, calendars: &crate::SpaceCalendars, fam: Option<&crate::Family>) -> TableCell {
        let normalized = cs_schema::normalize_value(kind, v).ok().flatten();
        let keys: Vec<String> = match (kind, &normalized) {
            (FieldKind::Select { .. }, Some(Value::String(s))) => vec![s.clone()],
            (FieldKind::MultiSelect { .. }, Some(Value::Array(a))) => a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect(),
            _ => Vec::new(),
        };
        let text = match (kind, &normalized) {
            (FieldKind::StoryDate, Some(n)) => calendars.show_value(n, fam).unwrap_or_else(|| cs_schema::display_value(kind, v).unwrap_or_default()),
            _ => cs_schema::display_value(kind, v).unwrap_or_default(),
        };
        let sort = match (kind, &normalized) {
            (FieldKind::Number { .. }, Some(Value::Number(n))) => Value::from(n.as_f64().unwrap_or(0.0)),
            (FieldKind::Select { .. } | FieldKind::MultiSelect { .. }, _) => {
                let pos = keys.first().and_then(|k| kind.options().iter().position(|o| &o.key == k));
                Value::from(pos.unwrap_or(usize::MAX) as f64)
            }
            (FieldKind::Boolean, Some(Value::Bool(true))) => Value::from(1.0),
            (FieldKind::StoryDate, Some(n)) => calendars.sort_key(n, fam).map_or(Value::from(f64::MAX), Value::from),
            (FieldKind::Date, Some(Value::String(s))) => Value::from(s.clone()),
            _ => Value::from(text.to_lowercase()),
        };
        TableCell { text, sort, keys }
    }
}
