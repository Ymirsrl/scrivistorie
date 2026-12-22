//! Editing the user's schema: new types, fields (also on the core and standard types, via
//! an extension file), labels, options, ordering and archiving.
//!
//! The files live in `<data>/schema/users/<user>/types/<id>.json`, one per new type and one
//! per extended type, and in `…/relations/<id>.json`, one per relation. You can only add: nothing is deleted, things are archived. After
//! every write the schema reloads; if the new file isn't accepted, the change is undone.

use std::fs;
use std::path::{Path, PathBuf};

use cs_model::Uuid;
use cs_schema::{Cardinality, FieldDef, FieldKind, Level, OptionDef, RelationDef, TypeDef, TypeFile, SCHEMA_FORMAT};
use serde::Serialize;

use crate::{lock, Actor, Core, CoreError, Event, Permission, Result};

/// A new field, as it comes from the interface or the API.
#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct NewField {
    /// The field's label (shown to users).
    pub label: String,
    /// The kind (`text`, `long_text`, `number`, `boolean`, `date`, `story_date`,
    /// `select`, `multi_select`, `tags`, `url`, `image`; see [`USER_KINDS`]).
    pub kind: String,
    /// For `number`: how many decimals.
    #[serde(default)]
    pub decimals: Option<u8>,
    /// For `number`: a unit (`cm`, `pagine`…).
    #[serde(default)]
    pub unit: Option<String>,
    /// For `select` and `multi_select`: the option labels.
    #[serde(default)]
    pub options: Vec<String>,
    /// An explanation shown next to the field.
    #[serde(default)]
    pub help: Option<String>,
    /// An existing key in the objects' files to adopt (a free field to promote).
    #[serde(default)]
    pub adopt: Option<String>,
}

/// A change to a user field. Fields that are absent don't change.
#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct FieldChange {
    /// A new label.
    #[serde(default)]
    pub label: Option<String>,
    /// New help text.
    #[serde(default)]
    pub help: Option<String>,
    /// Archive the field, or restore it.
    #[serde(default)]
    pub deprecated: Option<bool>,
    /// New options (labels), for `select` and `multi_select`.
    #[serde(default)]
    pub add_options: Vec<String>,
    /// Options to rename: (key, new label).
    #[serde(default)]
    pub rename_options: Vec<(String, String)>,
    /// Options to archive or restore: (key, archived).
    #[serde(default)]
    pub deprecate_options: Vec<(String, bool)>,
    /// A move in the field order: -1 up, +1 down.
    #[serde(default)]
    pub move_by: Option<i32>,
    /// A widening of the kind (`text` → `long_text`, `select` → `multi_select`).
    #[serde(default)]
    pub widen_to: Option<String>,
}

/// A change to a user type.
#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct TypeChange {
    /// A new label.
    #[serde(default)]
    pub label: Option<String>,
    /// A new plural label.
    #[serde(default)]
    pub plural: Option<String>,
    /// Whether the type has a body (a text).
    #[serde(default)]
    pub body: Option<bool>,
    /// Archive the type, or restore it (existing elements stay).
    #[serde(default)]
    pub deprecated: Option<bool>,
    /// Which child types it proposes in the tree.
    #[serde(default)]
    pub children: Option<Vec<String>>,
}

/// A new user relation.
#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct NewRelation {
    /// The name, seen from the owner's side.
    pub label: String,
    /// The name seen from the other side (the same name for symmetric relations).
    #[serde(default)]
    pub inverse_label: Option<String>,
    /// The owner's types; empty: any type.
    #[serde(default)]
    pub from: Vec<String>,
    /// The far-end types; empty: any type. For symmetric relations `from` is used.
    #[serde(default)]
    pub to: Vec<String>,
    /// How many links the owner may hold.
    #[serde(default)]
    pub cardinality: Cardinality,
    /// How many links each far-end element may have back.
    #[serde(default)]
    pub inverse_cardinality: Cardinality,
    /// Whether the order of the links can be changed.
    #[serde(default)]
    pub ordered: bool,
    /// A symmetric relation (both directions at once).
    #[serde(default)]
    pub symmetric: bool,
}

/// A change to a user relation: only what can't make the data wrong.
#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct RelationChange {
    /// A new label.
    #[serde(default)]
    pub label: Option<String>,
    /// A new name seen from the other side.
    #[serde(default)]
    pub inverse_label: Option<String>,
    /// Types to add to the owner's side (not when it already covers any type).
    #[serde(default)]
    pub add_from: Vec<String>,
    /// Types to add to the far-end side.
    #[serde(default)]
    pub add_to: Vec<String>,
    /// From `one` to `many` on the owner's side (the reverse isn't allowed).
    #[serde(default)]
    pub widen: bool,
    /// From `one` to `many` on the inverse side.
    #[serde(default)]
    pub widen_inverse: bool,
    /// Whether the order can be changed.
    #[serde(default)]
    pub ordered: Option<bool>,
    /// Archive the relation, or restore it (existing links stay).
    #[serde(default)]
    pub deprecated: Option<bool>,
    /// A new attribute for each link (a character's `ruolo` in a scene).
    #[serde(default)]
    pub add_attribute: Option<NewField>,
}

/// The kinds users can choose (`aliases` is core-only): key and name message (`kind-…` in
/// `locales/*/server.ftl`).
pub const USER_KINDS: &[(&str, &str)] = &[
    ("text", "kind-text"),
    ("long_text", "kind-long-text"),
    ("number", "kind-number"),
    ("boolean", "kind-boolean"),
    ("date", "kind-date"),
    ("story_date", "kind-story-date"),
    ("select", "kind-select"),
    ("multi_select", "kind-multi-select"),
    ("tags", "kind-tags"),
    ("url", "kind-url"),
    ("image", "kind-image"),
];

impl Core {
    /// The directory of the user's type files
    /// (`<data>/schema/users/<user>/types`), where both new and extended types are stored.
    pub(crate) fn schema_user_dir(&self, user: Uuid) -> PathBuf {
        self.schema_user_root(user).join("types")
    }

    /// The root directory of a user's schema (`<data>/schema/users/<user>`), under which
    /// the `types/` and `relations/` folders live.
    fn schema_user_root(&self, user: Uuid) -> PathBuf {
        self.store.root().join("schema").join("users").join(user.to_string())
    }

    /// The schema folder (for the watcher), where changes to any user's schema are noticed.
    pub fn schema_dir(&self) -> PathBuf {
        self.store.root().join("schema")
    }

    /// The user's type files: (path, parsed content), sorted by path. Files that can't be
    /// read or parsed are skipped silently.
    fn user_type_files(&self, user: Uuid) -> Vec<(PathBuf, TypeFile)> {
        let dir = self.schema_user_dir(user);
        let Ok(entries) = fs::read_dir(&dir) else { return Vec::new() };
        let mut out: Vec<(PathBuf, TypeFile)> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .filter_map(|p| {
                let t: TypeFile = serde_json::from_str(&fs::read_to_string(&p).ok()?).ok()?;
                Some((p, t))
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Writes a schema file and reloads; if the schema rejects it, restores the previous
    /// content (or removes the file) and returns the reason.
    ///
    /// The `level` field is computed at load time and left out of the file. Both the write and
    /// the restore go through [`cs_store::atomic_write`] (temporary file, `fsync`, rename,
    /// `fsync` of the folder), so a crash can't leave a half-written schema and a failed write
    /// leaves no temporary file. If the restore itself fails the error says so, with the
    /// reason of the rejection (14 dicembre 2026, F11). Called with the writer lock held.
    /// Emits [`Event::SchemaChanged`] when accepted.
    pub(crate) fn write_schema_file(&self, user: Uuid, path: &Path, file: &impl Serialize) -> Result<()> {
        let before = fs::read(path).ok();
        let mut value = serde_json::to_value(file).map_err(|e| CoreError::Invalid(e.to_string()))?;
        // Il livello si calcola al caricamento: nei file non sta.
        if let Some(o) = value.as_object_mut() {
            o.remove("level");
        }
        let json = serde_json::to_string_pretty(&value).map_err(|e| CoreError::Invalid(e.to_string()))? + "\n";
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| CoreError::Invalid(cs_i18n::tr!("core-cartella-dello-schema", e = e)))?;
        }
        cs_store::atomic_write(path, json.as_bytes()).map_err(|e| CoreError::Invalid(cs_i18n::tr!("core-scrittura-dello-schema", e = e)))?;
        self.reload_schema();
        let sub = path.parent().and_then(|d| d.file_name()).and_then(|n| n.to_str()).unwrap_or("types");
        let name = format!("{sub}/{}", path.file_name().and_then(|n| n.to_str()).unwrap_or(""));
        let problem = self.schema_of(user).warnings().iter().find(|w| w.source == name).map(|w| w.message.clone());
        if let Some(msg) = problem {
            // Il file rifiutato non resta: torna com'era (o sparisce, se è nuovo). Se non si
            // riesce, lo si dice: chi chiama deve sapere che sul disco c'è il file rifiutato.
            let restored = match before {
                Some(b) => cs_store::atomic_write(path, &b).map_err(|e| e.to_string()),
                None => match fs::remove_file(path) {
                    Ok(()) => Ok(()),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(e) => Err(format!("{}: {e}", path.display())),
                },
            };
            self.reload_schema();
            return Err(CoreError::Invalid(match restored {
                Ok(()) => msg,
                Err(e) => cs_i18n::tr!("core-schema-non-ripristinato", motivo = msg, e = e),
            }));
        }
        self.emit(Event::SchemaChanged);
        Ok(())
    }

    /// Checks that the actor may edit the schema ([`Permission::SchemaEdit`]); errors when
    /// the actor isn't allowed.
    fn check_schema_edit(&self, actor: &Actor) -> Result<()> {
        self.authorize(actor, None, Permission::SchemaEdit)
    }

    /// Creates a type in the user's schema, with the title field (`titolo`, "Titolo" in the current language unless
    /// told otherwise) and the given data fields.
    ///
    /// The label may not be empty nor duplicate an existing (visible) type's label. Fields
    /// are converted with `new_field_def`, adopting an existing key when `adopt` is given.
    /// Returns the created [`TypeDef`] read back from the reloaded schema
    /// ([`CoreError::Invalid`] if the schema rejected the file).
    pub fn create_type(
        &self,
        actor: &Actor,
        label: &str,
        plural: Option<&str>,
        body: bool,
        title_label: Option<&str>,
        fields: Vec<NewField>,
    ) -> Result<TypeDef> {
        self.check_schema_edit(actor)?;
        let _w = lock(&self.writer);
        let label = label.trim();
        if label.is_empty() {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-manca-nome-tipo")));
        }
        let schema = self.schema_of(actor.user);
        if schema.types().iter().any(|t| t.label.to_lowercase() == label.to_lowercase() && !t.hidden) {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-c-gia-tipo", label = label)));
        }
        let key = schema.new_type_key(label);
        let title_label = title_label.map(str::trim).filter(|t| !t.is_empty()).map_or_else(|| cs_i18n::tr!("schema-field-titolo"), str::to_owned);
        let mut defs = vec![field_def("titolo", &title_label, FieldKind::Text, None)];
        for f in fields {
            let key = f.adopt.clone().unwrap_or_else(|| cs_schema::key_from_label(&f.label, |k| defs.iter().any(|d| d.key == k)));
            defs.push(new_field_def(&key, &f)?);
        }
        let id = Uuid::now_v7();
        let file = TypeFile {
            format: SCHEMA_FORMAT,
            id,
            key: key.clone(),
            extends: None,
            label: Some(label.to_owned()),
            plural: plural.map(str::trim).filter(|p| !p.is_empty()).map(str::to_owned),
            body: Some(body),
            title_field: Some("titolo".into()),
            children: Vec::new(),
            fields: defs,
            field_labels: Default::default(),
            deprecated: false,
            hidden: false,
        };
        self.write_schema_file(actor.user, &self.schema_user_dir(actor.user).join(format!("{id}.json")), &file)?;
        self.schema_of(actor.user).type_def(&key).cloned().ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-tipo-non-creato")))
    }

    /// Updates a user type (name, plural, body, proposed children, archival).
    ///
    /// The change is applied to the type's own file (user types only: core and standard
    /// types can't be renamed here). An empty label is ignored; an empty plural removes it.
    /// Returns the updated [`TypeDef`], or [`CoreError::Invalid`] if no such user type
    /// exists.
    pub fn update_type(&self, actor: &Actor, type_key: &str, change: TypeChange) -> Result<TypeDef> {
        self.check_schema_edit(actor)?;
        let _w = lock(&self.writer);
        let (path, mut file) = self
            .user_type_files(actor.user)
            .into_iter()
            .find(|(_, f)| f.extends.is_none() && f.key == type_key)
            .ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-non-tipo-tuo-schema-puo", type_key = type_key)))?;
        if let Some(l) = change.label.map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()) {
            file.label = Some(l);
        }
        if let Some(p) = change.plural {
            file.plural = Some(p.trim().to_owned()).filter(|p| !p.is_empty());
        }
        if let Some(b) = change.body {
            file.body = Some(b);
        }
        if let Some(d) = change.deprecated {
            file.deprecated = d;
        }
        if let Some(c) = change.children {
            file.children = c;
        }
        self.write_schema_file(actor.user, &path, &file)?;
        self.schema_of(actor.user).type_def(type_key).cloned().ok_or_else(|| CoreError::NotFound(type_key.into()))
    }

    /// Adds a field to a type: in the type's own file for user types, otherwise in the user's
    /// extension file for it (created on the first field).
    ///
    /// The label may not be empty nor duplicate an existing field's, and an `adopt` key must
    /// be free. Returns the created [`FieldDef`], or [`CoreError::Invalid`] on the checks.
    pub fn add_field(&self, actor: &Actor, type_key: &str, field: NewField) -> Result<FieldDef> {
        self.check_schema_edit(actor)?;
        let _w = lock(&self.writer);
        let schema = self.schema_of(actor.user);
        let ty = schema.type_def(type_key).ok_or_else(|| CoreError::NotFound(cs_i18n::tr!("core-tipo", type_key = type_key)))?;
        if field.label.trim().is_empty() {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-manca-nome-campo")));
        }
        if ty.fields.iter().any(|f| f.label.to_lowercase() == field.label.trim().to_lowercase()) {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-tipo-ha-gia-campo", v0 = field.label.trim())));
        }
        let key = match &field.adopt {
            Some(k) => {
                if ty.field(k).is_some() {
                    return Err(CoreError::Invalid(cs_i18n::tr!("core-campo-c-gia", k = k)));
                }
                k.clone()
            }
            None => schema.new_field_key(type_key, &field.label),
        };
        let def = new_field_def(&key, &field)?;
        let files = self.user_type_files(actor.user);
        let (path, mut file) = match ty.level {
            Level::User => files
                .into_iter()
                .find(|(_, f)| f.extends.is_none() && f.key == type_key)
                .ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-file-tipo-non-trovato", type_key = type_key)))?,
            _ => match files.into_iter().find(|(_, f)| f.extends.as_deref() == Some(type_key)) {
                Some(found) => found,
                None => {
                    let id = Uuid::now_v7();
                    (
                        self.schema_user_dir(actor.user).join(format!("{id}.json")),
                        TypeFile {
                            format: SCHEMA_FORMAT,
                            id,
                            key: String::new(),
                            extends: Some(type_key.to_owned()),
                            label: None,
                            plural: None,
                            body: None,
                            title_field: None,
                            children: Vec::new(),
                            fields: Vec::new(),
                            field_labels: Default::default(),
                            deprecated: false,
                            hidden: false,
                        },
                    )
                }
            },
        };
        file.fields.push(def.clone());
        self.write_schema_file(actor.user, &path, &file)?;
        Ok(def)
    }

    /// Updates a user field: label, help, options, order, archival, kind (only widenings that
    /// lose no data).
    ///
    /// Only fields in the user's own files can be changed. The title field can't be
    /// archived; widening is allowed only from `text` to `long_text` and from `select` to
    /// `multi_select`, otherwise [`CoreError::Invalid`]. Returns `()` or the error.
    pub fn update_field(&self, actor: &Actor, type_key: &str, field_key: &str, change: FieldChange) -> Result<()> {
        self.check_schema_edit(actor)?;
        let _w = lock(&self.writer);
        let (path, mut file) = self
            .user_type_files(actor.user)
            .into_iter()
            .find(|(_, f)| {
                (f.extends.as_deref() == Some(type_key) || (f.extends.is_none() && f.key == type_key))
                    && f.fields.iter().any(|x| x.key == field_key)
            })
            .ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-non-campo-tuo-schema-campi", field_key = field_key)))?;
        let pos = file.fields.iter().position(|x| x.key == field_key).expect("trovato sopra");
        {
            let f = &mut file.fields[pos];
            if let Some(l) = change.label.map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()) {
                f.label = l;
            }
            if let Some(h) = change.help {
                f.help = Some(h.trim().to_owned()).filter(|h| !h.is_empty());
            }
            if let Some(d) = change.deprecated {
                if d && file.extends.is_none() && file.title_field.as_deref() == Some(field_key) {
                    return Err(CoreError::Invalid(cs_i18n::tr!("core-campo-titolo-non-archivia")));
                }
                f.deprecated = d;
            }
            if let Some(to) = change.widen_to.as_deref() {
                f.kind = match (&f.kind, to) {
                    (FieldKind::Text, "long_text") => FieldKind::LongText,
                    (FieldKind::Select { options }, "multi_select") => FieldKind::MultiSelect { options: options.clone() },
                    (k, t) if k.name() == t => k.clone(),
                    (k, t) => {
                        return Err(CoreError::Invalid(cs_i18n::tr!("core-perderebbero-dati-crea-campo-nuovo", v0 = k.name(), t = t)))
                    }
                };
            }
            let options = match &mut f.kind {
                FieldKind::Select { options } | FieldKind::MultiSelect { options } => Some(options),
                _ => None,
            };
            if let Some(options) = options {
                for label in change.add_options.iter().map(|l| l.trim()).filter(|l| !l.is_empty()) {
                    if options.iter().any(|o| o.label.to_lowercase() == label.to_lowercase()) {
                        continue;
                    }
                    let key = cs_schema::key_from_label(label, |k| options.iter().any(|o| o.key == k));
                    options.push(OptionDef { id: Uuid::now_v7(), key, label: label.to_owned(), color: None, deprecated: false });
                }
                for (key, label) in &change.rename_options {
                    if let Some(o) = options.iter_mut().find(|o| &o.key == key) {
                        if !label.trim().is_empty() {
                            o.label = label.trim().to_owned();
                        }
                    }
                }
                for (key, dep) in &change.deprecate_options {
                    if let Some(o) = options.iter_mut().find(|o| &o.key == key) {
                        o.deprecated = *dep;
                    }
                }
            } else if !change.add_options.is_empty() {
                return Err(CoreError::Invalid(cs_i18n::tr!("core-solo-campi-scelta-hanno-opzioni")));
            }
        }
        if let Some(d) = change.move_by {
            let to = (pos as i64 + i64::from(d)).clamp(0, file.fields.len() as i64 - 1) as usize;
            let f = file.fields.remove(pos);
            file.fields.insert(to, f);
        }
        self.write_schema_file(actor.user, &path, &file)
    }

    /// The user's relation files: (path, parsed content), sorted by path. Files that can't
    /// be read or parsed are skipped silently.
    fn user_relation_files(&self, user: Uuid) -> Vec<(PathBuf, RelationDef)> {
        let dir = self.schema_user_root(user).join("relations");
        let Ok(entries) = fs::read_dir(&dir) else { return Vec::new() };
        let mut out: Vec<(PathBuf, RelationDef)> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .filter_map(|p| {
                let r: RelationDef = serde_json::from_str(&fs::read_to_string(&p).ok()?).ok()?;
                Some((p, r))
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Creates a relation in the user's schema. The key comes from the name and never changes.
    ///
    /// The label may not be empty nor duplicate an existing (non-structural) relation's; a
    /// symmetric relation must have the same types on both sides, and a non-symmetric one
    /// needs an inverse name. Returns the created [`RelationDef`] read back from the
    /// reloaded schema.
    pub fn create_relation(&self, actor: &Actor, new: NewRelation) -> Result<RelationDef> {
        self.check_schema_edit(actor)?;
        let _w = lock(&self.writer);
        let label = new.label.trim();
        if label.is_empty() {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-manca-nome-relazione")));
        }
        let schema = self.schema_of(actor.user);
        if schema.relations().iter().any(|r| !r.structural && r.label.to_lowercase() == label.to_lowercase()) {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-c-gia-relazione", label = label)));
        }
        let mut from = new.from.clone();
        let mut to = new.to.clone();
        from.dedup();
        to.dedup();
        let (inverse_label, inverse_cardinality) = if new.symmetric {
            if !to.is_empty() && {
                let (mut a, mut b) = (from.clone(), to.clone());
                a.sort();
                b.sort();
                a != b
            } {
                return Err(CoreError::Invalid(cs_i18n::tr!("core-relazione-simmetrica-ha-stessi-tipi")));
            }
            to = from.clone();
            (label.to_owned(), new.cardinality)
        } else {
            let inverse = new.inverse_label.as_deref().map(str::trim).filter(|l| !l.is_empty());
            let Some(inverse) = inverse else {
                return Err(CoreError::Invalid(cs_i18n::tr!("core-manca-nome-visto-dall-altro")));
            };
            (inverse.to_owned(), new.inverse_cardinality)
        };
        let key = schema.new_relation_key(label);
        let id = Uuid::now_v7();
        let def = RelationDef {
            format: SCHEMA_FORMAT,
            id,
            key: key.clone(),
            label: label.to_owned(),
            inverse_label,
            from,
            to,
            cardinality: new.cardinality,
            inverse_cardinality,
            ordered: new.ordered,
            symmetric: new.symmetric,
            structural: false,
            attributes: Vec::new(),
            deprecated: false,
            level: Level::User,
        };
        self.write_schema_file(actor.user, &self.schema_user_root(actor.user).join("relations").join(format!("{id}.json")), &def)?;
        self.schema_of(actor.user).relation(&key).cloned().ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-relazione-non-creata")))
    }

    /// Updates a user relation: names, added types, widening `one` to `many`, ordering and
    /// archival; nothing that would break connections already written.
    ///
    /// Only the user's own relations can be changed ([`CoreError::Invalid`] for relations of
    /// other levels, [`CoreError::NotFound`] for unknown keys). New attributes can't be
    /// `image` nor `aliases`. Returns the updated [`RelationDef`].
    pub fn update_relation(&self, actor: &Actor, key: &str, change: RelationChange) -> Result<RelationDef> {
        self.check_schema_edit(actor)?;
        let _w = lock(&self.writer);
        let Some((path, mut def)) = self.user_relation_files(actor.user).into_iter().find(|(_, r)| r.key == key) else {
            return Err(match self.schema_of(actor.user).relation(key) {
                Some(_) => CoreError::Invalid(cs_i18n::tr!("core-solo-relazioni-tue-modificano")),
                None => CoreError::NotFound(cs_i18n::tr!("core-relazione", key = key)),
            });
        };
        if let Some(l) = change.label.as_deref().map(str::trim) {
            if l.is_empty() {
                return Err(CoreError::Invalid(cs_i18n::tr!("core-nome-non-puo-essere-vuoto")));
            }
            def.label = l.to_owned();
            if def.symmetric {
                def.inverse_label = l.to_owned();
            }
        }
        if let Some(l) = change.inverse_label.as_deref().map(str::trim).filter(|_| !def.symmetric) {
            if l.is_empty() {
                return Err(CoreError::Invalid(cs_i18n::tr!("core-nome-visto-dall-altro-lato")));
            }
            def.inverse_label = l.to_owned();
        }
        let add = |list: &mut Vec<String>, extra: &[String]| -> Result<()> {
            if extra.is_empty() {
                return Ok(());
            }
            if list.is_empty() {
                return Err(CoreError::Invalid(cs_i18n::tr!("core-relazione-vale-gia-qualsiasi-tipo")));
            }
            for t in extra {
                if !list.contains(t) {
                    list.push(t.clone());
                }
            }
            Ok(())
        };
        if def.symmetric {
            let extra: Vec<String> = change.add_from.iter().chain(&change.add_to).cloned().collect();
            add(&mut def.from, &extra)?;
            def.to = def.from.clone();
        } else {
            add(&mut def.from, &change.add_from)?;
            add(&mut def.to, &change.add_to)?;
        }
        if change.widen || (def.symmetric && change.widen_inverse) {
            def.cardinality = Cardinality::Many;
            if def.symmetric {
                def.inverse_cardinality = Cardinality::Many;
            }
        }
        if change.widen_inverse {
            def.inverse_cardinality = Cardinality::Many;
        }
        if let Some(o) = change.ordered {
            def.ordered = o;
        }
        if let Some(d) = change.deprecated {
            def.deprecated = d;
        }
        if let Some(f) = &change.add_attribute {
            let label = f.label.trim();
            if label.is_empty() {
                return Err(CoreError::Invalid(cs_i18n::tr!("core-manca-nome-dell-attributo")));
            }
            if def.attributes.iter().any(|a| a.label.to_lowercase() == label.to_lowercase()) {
                return Err(CoreError::Invalid(cs_i18n::tr!("core-relazione-ha-gia-attributo", label = label)));
            }
            if matches!(f.kind.as_str(), "image" | "aliases") {
                return Err(CoreError::Invalid(cs_i18n::tr!("core-attributo-non-puo-essere-immagine")));
            }
            let key = cs_schema::key_from_label(label, |k| def.attributes.iter().any(|a| a.key == k));
            def.attributes.push(new_field_def(&key, f)?);
        }
        self.write_schema_file(actor.user, &path, &def)?;
        self.schema_of(actor.user).relation(key).cloned().ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-relazione-non-trovata")))
    }
}

/// A field definition with a fresh id, user level and no default. The label is used as
/// given; the key is passed in by the caller (adopted or derived from the label).
fn field_def(key: &str, label: &str, kind: FieldKind, help: Option<String>) -> FieldDef {
    FieldDef {
        id: Uuid::now_v7(),
        key: key.to_owned(),
        label: label.to_owned(),
        kind,
        help,
        default: None,
        deprecated: false,
        level: Level::User,
    }
}

/// Builds a field definition from a `NewField`, mapping its kind string (and building options).
///
/// Each option gets a fresh id and a key derived from its label; duplicate labels are
/// skipped; empty labels are ignored. An unknown kind string errors with
/// [`CoreError::Invalid`]. The `help` is trimmed and kept only if non-empty.
fn new_field_def(key: &str, f: &NewField) -> Result<FieldDef> {
    let options = || -> Vec<OptionDef> {
        let mut out: Vec<OptionDef> = Vec::new();
        for label in f.options.iter().map(|l| l.trim()).filter(|l| !l.is_empty()) {
            if out.iter().any(|o| o.label.to_lowercase() == label.to_lowercase()) {
                continue;
            }
            let key = cs_schema::key_from_label(label, |k| out.iter().any(|o| o.key == k));
            out.push(OptionDef { id: Uuid::now_v7(), key, label: label.to_owned(), color: None, deprecated: false });
        }
        out
    };
    let kind = match f.kind.as_str() {
        "text" => FieldKind::Text,
        "long_text" => FieldKind::LongText,
        "number" => FieldKind::Number {
            decimals: f.decimals,
            unit: f.unit.clone().map(|u| u.trim().to_owned()).filter(|u| !u.is_empty()),
            min: None,
            max: None,
        },
        "boolean" => FieldKind::Boolean,
        "date" => FieldKind::Date,
        "story_date" => FieldKind::StoryDate,
        "select" => FieldKind::Select { options: options() },
        "multi_select" => FieldKind::MultiSelect { options: options() },
        "tags" => FieldKind::Tags,
        "url" => FieldKind::Url,
        "image" => FieldKind::Image,
        other => return Err(CoreError::Invalid(cs_i18n::tr!("core-genere-campo-sconosciuto", other = other))),
    };
    Ok(field_def(key, f.label.trim(), kind, f.help.clone().map(|h| h.trim().to_owned()).filter(|h| !h.is_empty())))
}
