//! Merging the schema levels and the loading rules.
//!
//! Loads a user's effective schema by merging the core level, the standard package (or the
//! previous one when the current is rejected) and the user's own files; validates every
//! definition against its level and collects the problems in [`Warning`]s instead of
//! failing the whole load.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use serde::Serialize;
use uuid::Uuid;

use crate::def::{FieldDef, FieldKind, Level, Package, RelationDef, TypeDef, TypeFile, SCHEMA_FORMAT};
use crate::keys::{is_valid_user_key, key_from_label};
use crate::CORE_JSON;

/// The standard package, relative to the data directory.
pub const STANDARD_FILE: &str = "schema/standard/pacchetto.json";
/// The last valid standard package, used when the current one is rejected.
pub const STANDARD_PREVIOUS_FILE: &str = "schema/standard/pacchetto.precedente.json";

/// A problem found while loading the schema: a skipped file or a rejected package.
///
/// Loads never fail on a bad user file or standard package: they record a [`Warning`] and
/// keep going.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Warning {
    /// The name of the file (or "pacchetto standard") the problem refers to.
    pub source: String,
    /// The localized problem description.
    pub message: String,
}

/// The effective schema: the three levels merged (core, standard, user).
///
/// All the definitions come with their [`Level`], so the extensions and restrictions can be
/// told apart when editing. Invalid user files or packages do not fail the load: they leave
/// a [`Warning`] in the schema.
#[derive(Clone, Debug, Serialize)]
pub struct Schema {
    /// All the types, in definition order.
    types: Vec<TypeDef>,
    /// All the relations, in definition order.
    relations: Vec<RelationDef>,
    /// The keys reserved to the core, kept sorted for binary search.
    reserved: Vec<String>,
    /// The version of the accepted standard package, if any.
    standard_version: Option<u64>,
    /// The problems collected while loading.
    warnings: Vec<Warning>,
    /// The ids of every definition already in the schema, to reject duplicates.
    #[serde(skip)]
    ids: HashSet<Uuid>,
}

/// Default value: the core schema with no user files.
impl Default for Schema {
    /// The core schema only (see [`Schema::core`]).
    fn default() -> Self {
        Schema::core()
    }
}

/// Loads the schema for a user from the data directory: the core, the standard package (or
/// the previous one, when the current is rejected) and the user's files. If the current
/// package is valid, a copy is kept as the "previous" one.
///
/// The current package is tried before `STANDARD_PREVIOUS_FILE`; the first one that applies
/// cleanly wins. When the current package is accepted and differs from the stored previous
/// one, the file is rewritten atomically (`.json.tmp` + rename), and a failing copy only
/// logs. All the collected warnings are also logged here.
pub fn load_dir(data_dir: &Path, user: Uuid) -> Schema {
    let read = |rel: &str| fs::read_to_string(data_dir.join(rel)).ok();
    let current = read(STANDARD_FILE);
    let previous = read(STANDARD_PREVIOUS_FILE);
    let mut standards: Vec<(&str, &str)> = Vec::new();
    if let Some(c) = current.as_deref() {
        standards.push((STANDARD_FILE, c));
    }
    if let Some(p) = previous.as_deref() {
        standards.push((STANDARD_PREVIOUS_FILE, p));
    }
    let user_files = read_user_files(data_dir, user);
    let files: Vec<(&str, &str)> = user_files.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
    let schema = Schema::load(&standards, &files);
    // Il pacchetto attuale, se accettato, diventa il "precedente" per la prossima volta.
    if let Some(c) = current.as_deref() {
        let accepted = schema.warnings.iter().all(|w| w.source != STANDARD_FILE);
        if accepted && previous.as_deref() != Some(c) {
            let dest = data_dir.join(STANDARD_PREVIOUS_FILE);
            let tmp = dest.with_extension("json.tmp");
            if fs::write(&tmp, c).and_then(|()| fs::rename(&tmp, &dest)).is_err() {
                tracing::warn!("schema: copia del pacchetto standard non riuscita");
            }
        }
    }
    for w in &schema.warnings {
        tracing::warn!(file = %w.source, "schema: {}", w.message);
    }
    schema
}

/// A user's schema files as (relative name, text): `types/<id>.json`, `relations/<id>.json`,
/// in name order.
///
/// Reads `<data_dir>/schema/users/<user>/types` and `/relations`, taking the `.json` files
/// sorted by path. Missing directories and unreadable files are skipped (the latter
/// logged); the returned names are like `types/<file>.json`.
pub fn read_user_files(data_dir: &Path, user: Uuid) -> Vec<(String, String)> {
    let user_dir = data_dir.join("schema").join("users").join(user.to_string());
    let mut user_files = Vec::new();
    for sub in ["types", "relations"] {
        let dir = user_dir.join(sub);
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        let mut paths: Vec<_> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        paths.sort();
        for p in paths {
            let name = format!("{sub}/{}", p.file_name().and_then(|n| n.to_str()).unwrap_or(""));
            match fs::read_to_string(&p) {
                Ok(text) => user_files.push((name, text)),
                Err(e) => tracing::warn!(file = %p.display(), "schema: file non leggibile: {e}"),
            }
        }
    }
    user_files
}

/// Checks a standard package against the core, without keeping it: the errors, if any.
///
/// Parses `text` as a [`Package`] and applies it to a fresh [`Schema::core`] at the
/// `Standard` level; returns the parsed package on success or all the rejection reasons as
/// strings on failure.
pub fn check_standard(text: &str) -> Result<Package, Vec<String>> {
    let pkg: Package = serde_json::from_str(text).map_err(|e| vec![cs_i18n::tr!("schema-json-non-valido", e = e)])?;
    let mut s = Schema::core();
    s.apply_package(&pkg, Level::Standard)?;
    Ok(pkg)
}

impl Schema {
    /// The core schema only.
    ///
    /// Parses the embedded `CORE_JSON` package and applies it at the `Core` level — panicking
    /// if the embedded JSON is not valid (the tests verify it) — then collects the reserved
    /// keys: those listed by the package plus the keys of every core type and relation.
    pub fn core() -> Schema {
        let pkg: Package = serde_json::from_str(CORE_JSON).expect("nucleo.json è valido (lo verificano i test)");
        let mut s = Schema {
            types: Vec::new(),
            relations: Vec::new(),
            reserved: Vec::new(),
            standard_version: None,
            warnings: Vec::new(),
            ids: HashSet::new(),
        };
        if let Err(errors) = s.apply_package(&pkg, Level::Core) {
            panic!("nucleo.json non valido: {errors:?}");
        }
        // Le chiavi del nucleo sono riservate, più quelle elencate per il futuro.
        let mut reserved = pkg.reserved;
        reserved.extend(s.types.iter().map(|t| t.key.clone()));
        reserved.extend(s.relations.iter().map(|r| r.key.clone()));
        reserved.sort();
        reserved.dedup();
        s.reserved = reserved;
        s
    }

    /// Merges the core, the first acceptable standard package of `standards` (in preference
    /// order) and the user's files (name, content).
    ///
    /// Each standard package is validated against a clone of the current schema; the first
    /// one that applies cleanly is kept and the rejected ones become warnings. The user
    /// files are grouped as new types, extensions and relations so that the order of the
    /// files does not matter, and each is applied (or warned) one by one.
    pub fn load(standards: &[(&str, &str)], user_files: &[(&str, &str)]) -> Schema {
        let mut s = Schema::core();
        for (source, text) in standards {
            let result = serde_json::from_str::<Package>(text)
                .map_err(|e| vec![cs_i18n::tr!("schema-json-non-valido", e = e)])
                .and_then(|pkg| {
                    let mut candidate = s.clone();
                    candidate.apply_package(&pkg, Level::Standard)?;
                    candidate.standard_version = Some(pkg.version);
                    Ok(candidate)
                });
            match result {
                Ok(candidate) => {
                    s = candidate;
                    break;
                }
                Err(errors) => s.warnings.push(Warning {
                    source: (*source).to_owned(),
                    message: cs_i18n::tr!("schema-pacchetto-standard-rifiutato", v0 = errors.join("; ")),
                }),
            }
        }
        // I file dell'utente, uno per uno: prima i tipi nuovi, poi le estensioni, poi le relazioni,
        // così l'ordine dei file non conta.
        let mut types = Vec::new();
        let mut extensions = Vec::new();
        let mut relations = Vec::new();
        for (name, text) in user_files {
            let warn = |s: &mut Schema, m: String| s.warnings.push(Warning { source: (*name).to_owned(), message: m });
            if name.starts_with("relations/") {
                match serde_json::from_str::<RelationDef>(text) {
                    Ok(r) => relations.push((name, r)),
                    Err(e) => warn(&mut s, cs_i18n::tr!("schema-json-non-valido", e = e)),
                }
            } else {
                match serde_json::from_str::<TypeFile>(text) {
                    Ok(t) if t.extends.is_some() => extensions.push((name, t)),
                    Ok(t) => types.push((name, t)),
                    Err(e) => warn(&mut s, cs_i18n::tr!("schema-json-non-valido", e = e)),
                }
            }
        }
        for (name, t) in types.iter().chain(&extensions) {
            if let Err(m) = s.apply_type_file(t, Level::User) {
                s.warnings.push(Warning { source: (**name).to_owned(), message: m });
            } else if !name.ends_with(&format!("/{}.json", t.id)) {
                s.warnings.push(Warning {
                    source: (**name).to_owned(),
                    message: cs_i18n::tr!("schema-file-dovrebbe-chiamarsi-json", v0 = t.id),
                });
            }
        }
        for (name, r) in &relations {
            if let Err(m) = s.apply_relation(r, Level::User) {
                s.warnings.push(Warning { source: (**name).to_owned(), message: m });
            }
        }
        s
    }

    /// Applies a whole package (core or standard): all or nothing.
    ///
    /// Checks the format and, for non-core packages, that no keys are reserved; then applies
    /// every type (extensions after new types) and relation to a clone, committing the clone
    /// only when there were no errors.
    fn apply_package(&mut self, pkg: &Package, level: Level) -> Result<(), Vec<String>> {
        if pkg.format != SCHEMA_FORMAT {
            return Err(vec![cs_i18n::tr!("schema-formato-non-supportato", v0 = pkg.format)]);
        }
        if level != Level::Core && !pkg.reserved.is_empty() {
            return Err(vec![cs_i18n::tr!("schema-solo-nucleo-puo-riservare-chiavi")]);
        }
        let mut next = self.clone();
        let mut errors = Vec::new();
        let (exts, news): (Vec<&TypeFile>, Vec<&TypeFile>) = pkg.types.iter().partition(|t| t.extends.is_some());
        for t in news.into_iter().chain(exts) {
            if let Err(e) = next.apply_type_file(t, level) {
                errors.push(format!("tipo {}: {e}", t.extends.as_deref().unwrap_or(if t.key.is_empty() { "?" } else { &t.key })));
            }
        }
        for r in &pkg.relations {
            if let Err(e) = next.apply_relation(r, level) {
                errors.push(format!("relazione {}: {e}", if r.key.is_empty() { r.id.to_string() } else { r.key.clone() }));
            }
        }
        if errors.is_empty() {
            *self = next;
            Ok(())
        } else {
            Err(errors)
        }
    }

    /// The definitive key of a new definition, validated for its level.
    ///
    /// For the standard level an empty key becomes the definition id; the user level
    /// requires a valid lowercase user key ([`is_valid_user_key`]); reserved core keys are
    /// refused at every level except the core itself.
    fn resolve_key(&self, key: &str, id: Uuid, level: Level) -> Result<String, String> {
        let key = if key.is_empty() && level == Level::Standard { id.to_string() } else { key.to_owned() };
        if key.is_empty() {
            return Err(cs_i18n::tr!("schema-manca-chiave"));
        }
        match level {
            Level::User if !is_valid_user_key(&key) => {
                return Err(cs_i18n::tr!("schema-chiave-non-valida-solo-minuscole", key = key))
            }
            Level::Core => {}
            _ if self.is_reserved(&key) => return Err(cs_i18n::tr!("schema-chiave-riservata-nucleo", key = key)),
            _ => {}
        }
        Ok(key)
    }

    /// Claims the id for a new definition, rejecting nil and duplicate ids.
    ///
    /// Inserts `id` into the schema's id set, returning an error for a nil id or for one
    /// that is already used by another definition.
    fn claim_id(&mut self, id: Uuid) -> Result<(), String> {
        if id.is_nil() {
            return Err(cs_i18n::tr!("schema-manca-id"));
        }
        if !self.ids.insert(id) {
            return Err(cs_i18n::tr!("schema-id-gia-usato-altra-definizione", id = id));
        }
        Ok(())
    }

    /// Validates and completes a type's new fields; `existing` are the ones it already has.
    ///
    /// For each field validates the id, the key (per level), the label, the number of
    /// decimals (limited to 6) and the `Aliases` kind (core only), and checks the option
    /// keys for emptiness and duplicates. The fields carry their resolved `level`, so an
    /// extension can later tell its own fields apart from the inherited ones.
    fn prepare_fields(&mut self, fields: &[FieldDef], existing: &[FieldDef], level: Level) -> Result<Vec<FieldDef>, String> {
        let mut out: Vec<FieldDef> = Vec::new();
        for f in fields {
            self.claim_id(f.id).map_err(|e| format!("campo {}: {e}", f.label))?;
            let key = if f.key.is_empty() && level == Level::Standard { f.id.to_string() } else { f.key.clone() };
            if key.is_empty() {
                return Err(cs_i18n::tr!("schema-campo-manca-chiave", v0 = f.label));
            }
            if level == Level::User && !is_valid_user_key(&key) {
                return Err(cs_i18n::tr!("schema-campo-chiave-non-valida", v0 = f.label, key = key));
            }
            if existing.iter().chain(&out).any(|e| e.key == key) {
                return Err(cs_i18n::tr!("schema-campo-c-gia", key = key));
            }
            if f.label.trim().is_empty() {
                return Err(cs_i18n::tr!("schema-campo-manca-nome", key = key));
            }
            if let FieldKind::Number { decimals: Some(d), .. } = &f.kind {
                if *d > 6 {
                    return Err(cs_i18n::tr!("schema-campo-massimo-6-decimali", key = key));
                }
            }
            if matches!(f.kind, FieldKind::Aliases) && level != Level::Core {
                return Err(cs_i18n::tr!("schema-campo-genere-aliases-solo-nucleo", key = key));
            }
            let mut option_keys = HashSet::new();
            for o in f.kind.options() {
                self.claim_id(o.id).map_err(|e| format!("opzione {}: {e}", o.label))?;
                if o.key.is_empty() || !option_keys.insert(o.key.as_str()) {
                    return Err(cs_i18n::tr!("schema-campo-opzione-senza-chiave-ripetuta", key = key, v1 = o.label));
                }
            }
            out.push(FieldDef { key, level, ..f.clone() });
        }
        Ok(out)
    }

    /// Applies one type file (a new type or an extension of a lower-level type).
    ///
    /// For an extension: the target must exist at a lower level and the file may only add
    /// fields and (at the standard level) relabel; the new labels are applied first and the
    /// per-field labels checked. For a new type: the key must be free and valid, the label
    /// non-empty, the title field a text-like field (chosen explicitly, or the first `Text`
    /// field), and no per-field label map is allowed. Either way a fresh clone is committed
    /// only on success.
    fn apply_type_file(&mut self, t: &TypeFile, level: Level) -> Result<(), String> {
        if t.format != SCHEMA_FORMAT {
            return Err(cs_i18n::tr!("schema-formato-non-supportato", v0 = t.format));
        }
        let mut next = self.clone();
        next.claim_id(t.id)?;
        if let Some(target) = &t.extends {
            let Some(pos) = next.types.iter().position(|x| &x.key == target) else {
                return Err(cs_i18n::tr!("schema-estende-tipo-non-c", target = target));
            };
            if next.types[pos].level >= level {
                return Err(cs_i18n::tr!("schema-estendono-solo-tipi-livelli-inferiori", target = target));
            }
            if !t.key.is_empty() || t.body.is_some() || t.title_field.is_some() || !t.children.is_empty() || t.deprecated || t.hidden {
                return Err(cs_i18n::tr!("schema-estensione-aggiunge-solo-campi-key"));
            }
            let relabel = t.label.is_some() || t.plural.is_some() || !t.field_labels.is_empty();
            if relabel && level != Level::Standard {
                return Err(cs_i18n::tr!("schema-solo-pacchetto-standard-puo-cambiare"));
            }
            let existing = next.types[pos].fields.clone();
            let fields = next.prepare_fields(&t.fields, &existing, level)?;
            let ty = &mut next.types[pos];
            if let Some(l) = &t.label {
                ty.label = l.clone();
            }
            if let Some(p) = &t.plural {
                ty.plural = p.clone();
            }
            for (k, l) in &t.field_labels {
                let Some(f) = ty.fields.iter_mut().find(|f| &f.key == k) else {
                    return Err(cs_i18n::tr!("schema-nuova-etichetta-campo-non-c", k = k));
                };
                f.label = l.clone();
            }
            ty.fields.extend(fields);
        } else {
            let key = next.resolve_key(&t.key, t.id, level)?;
            if next.types.iter().any(|x| x.key == key) {
                return Err(cs_i18n::tr!("schema-tipo-c-gia", key = key));
            }
            if !t.field_labels.is_empty() {
                return Err(cs_i18n::tr!("schema-field-labels-vale-solo-nelle"));
            }
            let label = t.label.clone().filter(|l| !l.trim().is_empty()).ok_or(cs_i18n::tr!("schema-manca-nome-tipo"))?;
            let fields = next.prepare_fields(&t.fields, &[], level)?;
            let title_field = match &t.title_field {
                Some(k) => match fields.iter().find(|f| &f.key == k) {
                    Some(f) if matches!(f.kind, FieldKind::Text | FieldKind::LongText) => k.clone(),
                    Some(_) => return Err(cs_i18n::tr!("schema-campo-titolo-deve-essere-testo", k = k)),
                    None => return Err(cs_i18n::tr!("schema-campo-titolo-non-c", k = k)),
                },
                None => fields
                    .iter()
                    .find(|f| matches!(f.kind, FieldKind::Text))
                    .map(|f| f.key.clone())
                    .ok_or(cs_i18n::tr!("schema-serve-campo-testo-titolo"))?,
            };
            next.types.push(TypeDef {
                id: t.id,
                key,
                plural: t.plural.clone().unwrap_or_else(|| label.clone()),
                label,
                level,
                body: t.body.unwrap_or(true),
                title_field,
                children: t.children.clone(),
                fields,
                deprecated: t.deprecated,
                hidden: t.hidden,
            });
        }
        *self = next;
        Ok(())
    }

    /// Applies one relation definition, validating its types, cardinality and attributes.
    ///
    /// Checks the format, id and key, that both labels are non-empty, that the involved
    /// types exist, and the structural and symmetric constraints (structural relations
    /// name the types on both sides, have no attributes and are not symmetric; symmetric ones have the same type sets and
    /// matching cardinalities). The attributes are prepared like fields.
    fn apply_relation(&mut self, r: &RelationDef, level: Level) -> Result<(), String> {
        if r.format != SCHEMA_FORMAT {
            return Err(cs_i18n::tr!("schema-formato-non-supportato", v0 = r.format));
        }
        let mut next = self.clone();
        next.claim_id(r.id)?;
        let key = next.resolve_key(&r.key, r.id, level)?;
        if next.relations.iter().any(|x| x.key == key) {
            return Err(cs_i18n::tr!("schema-relazione-c-gia", key = key));
        }
        if r.label.trim().is_empty() || r.inverse_label.trim().is_empty() {
            return Err(cs_i18n::tr!("schema-servono-nome-nome-inverso"));
        }
        for t in r.from.iter().chain(&r.to) {
            if !next.types.iter().any(|x| &x.key == t) {
                return Err(cs_i18n::tr!("schema-tipo-non-c", t = t));
            }
        }
        if r.structural {
            if r.from.is_empty() || r.to.is_empty() {
                return Err(cs_i18n::tr!("schema-relazione-strutturale-indica-tipi-ai"));
            }
            if r.symmetric || !r.attributes.is_empty() {
                return Err(cs_i18n::tr!("schema-relazione-strutturale-non-simmetrica-non"));
            }
        }
        if r.symmetric {
            let (mut a, mut b) = (r.from.clone(), r.to.clone());
            a.sort();
            b.sort();
            if a != b {
                return Err(cs_i18n::tr!("schema-relazione-simmetrica-ha-stessi-tipi"));
            }
            if r.cardinality != r.inverse_cardinality {
                return Err(cs_i18n::tr!("schema-relazione-simmetrica-ha-stessa-cardinalita"));
            }
        }
        let attributes = next.prepare_fields(&r.attributes, &[], level)?;
        next.relations.push(RelationDef { key, attributes, level, ..r.clone() });
        *self = next;
        Ok(())
    }

    // --- consultazione ---------------------------------------------------------

    /// All the types, in definition order.
    ///
    /// The returned slice is the merged result of the three levels, exactly as loaded.
    pub fn types(&self) -> &[TypeDef] {
        &self.types
    }

    /// The type with the given key, if any.
    ///
    /// Performs a linear scan over the (few) types; used by most of the schema queries
    /// below.
    pub fn type_def(&self, key: &str) -> Option<&TypeDef> {
        self.types.iter().find(|t| t.key == key)
    }

    /// The types offered for a new element (neither hidden nor deprecated).
    ///
    /// Used by the "new element" menus; the core types that the UI hides are excluded.
    pub fn creatable(&self) -> impl Iterator<Item = &TypeDef> {
        self.types.iter().filter(|t| !t.hidden && !t.deprecated)
    }

    /// The display name of a type: the schema label, or the key itself.
    ///
    /// When the type is not in the schema, the key is returned unchanged (useful to render
    /// unknown or broken references).
    pub fn type_label<'a>(&'a self, key: &'a str) -> &'a str {
        self.type_def(key).map_or(key, |t| t.label.as_str())
    }

    /// The title field of a type; for an unknown type, `titolo`.
    ///
    /// Returns the type's `title_field`, or the fallback `titolo` key when the type is not
    /// in the schema, so a broken reference still renders.
    pub fn title_field<'a>(&'a self, key: &str) -> &'a str {
        self.type_def(key).map_or("titolo", |t| t.title_field.as_str())
    }

    /// The types offered for children: those of structural relations, then `children`; only
    /// types that exist and can be created.
    ///
    /// Deduplicates the results, in relation-definition order first and in the `children`
    /// listing order afterwards, and skips hidden or deprecated types.
    pub fn children_of(&self, key: &str) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        let structural = self.relations.iter().filter(|r| r.structural && !r.deprecated && r.allows_from(key));
        let listed = self.type_def(key).map(|t| t.children.as_slice()).unwrap_or_default();
        for k in structural.flat_map(|r| r.to.iter()).chain(listed) {
            if !out.contains(&k.as_str()) && self.type_def(k).is_some_and(|t| !t.hidden && !t.deprecated) {
                out.push(k);
            }
        }
        out
    }

    /// All the relations, in definition order.
    ///
    /// Like [`types`](Self::types), this is the merged result of the three levels.
    pub fn relations(&self) -> &[RelationDef] {
        &self.relations
    }

    /// The relation with the given key, if any.
    ///
    /// Linear scan over the (few) relations; returns `None` for unknown or broken keys.
    pub fn relation(&self, key: &str) -> Option<&RelationDef> {
        self.relations.iter().find(|r| r.key == key)
    }

    /// The transversal relations (not structural, not deprecated) that start from a type.
    ///
    /// Used to render the "linked elements" choices for the outbound side of a relation.
    pub fn relations_from<'a>(&'a self, type_key: &'a str) -> impl Iterator<Item = &'a RelationDef> + 'a {
        self.relations.iter().filter(move |r| !r.structural && !r.deprecated && r.allows_from(type_key))
    }

    /// The transversal relations that arrive at a type (their inverse side).
    ///
    /// Used to render the "linked elements" choices for the inbound side of a relation.
    pub fn relations_to<'a>(&'a self, type_key: &'a str) -> impl Iterator<Item = &'a RelationDef> + 'a {
        self.relations.iter().filter(move |r| !r.structural && !r.deprecated && r.allows_to(type_key))
    }

    /// The structural relation between a parent and a child of the given types, if any.
    ///
    /// Returns the first non-deprecated structural relation whose `from` set contains
    /// `parent_type` and whose `to` set contains `child_type`.
    pub fn structural_between(&self, parent_type: &str, child_type: &str) -> Option<&RelationDef> {
        self.relations.iter().find(|r| {
            r.structural && !r.deprecated && r.from.iter().any(|t| t == parent_type) && r.to.iter().any(|t| t == child_type)
        })
    }

    /// `true` if the key is reserved to the core (types and relations).
    ///
    /// Binary search over the sorted `reserved` list; used to refuse user keys that would
    /// clash with the core.
    pub fn is_reserved(&self, key: &str) -> bool {
        self.reserved.binary_search_by(|k| k.as_str().cmp(key)).is_ok()
    }

    /// The version of the standard package in use, if any.
    ///
    /// `None` when only the core and the user files are in effect.
    pub fn standard_version(&self) -> Option<u64> {
        self.standard_version
    }

    /// The warnings collected while loading.
    ///
    /// Sorted roughly in load order; the UI shows them in the schema editor.
    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }

    /// A key for a new user type, derived from its label.
    ///
    /// See [`key_from_label`]; `label` is normalized and made unique against the reserved
    /// keys and the existing types.
    pub fn new_type_key(&self, label: &str) -> String {
        key_from_label(label, |k| self.is_reserved(k) || self.type_def(k).is_some())
    }

    /// A key for a new user relation, derived from its label.
    ///
    /// See [`key_from_label`]; `label` is normalized and made unique against the reserved
    /// keys and the existing relations.
    pub fn new_relation_key(&self, label: &str) -> String {
        key_from_label(label, |k| self.is_reserved(k) || self.relation(k).is_some())
    }

    /// A key for a new field of a type, derived from its label.
    ///
    /// See [`key_from_label`]; `label` is normalized and made unique against the fields the
    /// type already has.
    pub fn new_field_key(&self, type_key: &str, label: &str) -> String {
        let ty = self.type_def(type_key);
        key_from_label(label, |k| ty.is_some_and(|t| t.field(k).is_some()))
    }
}

impl Schema {
    /// The schema with the core and standard package names in the language `lang`
    /// (`locales/*/schema.ftl`: `schema-type-<key>`, `schema-type-<key>-plural`,
    /// `schema-field-<field>`, `schema-option-<field>-<option>`, `schema-rel-<key>`,
    /// `schema-rel-<key>-inverse`). A name is translated only when it is still the Italian
    /// text of the message: a label changed by the standard package or the user stays as is.
    ///
    /// Produces a deep clone with labels swapped in place (types, relations and their
    /// attributes); user-defined definitions (level `User`) are never translated. For the
    /// default language the schema is returned unchanged.
    pub fn localized(&self, lang: &str) -> Schema {
        let mut out = self.clone();
        if lang == cs_i18n::DEFAULT_LANG {
            return out;
        }
        // Il confronto è con l'italiano incorporato (quello scritto nei file), non con quello di
        // un eventuale pacchetto `it`, che altrimenti fermerebbe la traduzione nelle altre lingue.
        let swap = |label: &mut String, id: &str| {
            if let (Some(it), Some(tr)) = (cs_i18n::lookup_incorporato(cs_i18n::DEFAULT_LANG, id, None), cs_i18n::lookup(lang, id, None)) {
                if *label == it {
                    *label = tr;
                }
            }
        };
        let fields = |fs: &mut Vec<crate::FieldDef>| {
            for f in fs.iter_mut().filter(|f| f.level != crate::Level::User) {
                swap(&mut f.label, &format!("schema-field-{}", f.key));
                let key = f.key.clone();
                match &mut f.kind {
                    crate::FieldKind::Select { options } | crate::FieldKind::MultiSelect { options } => {
                        for o in options.iter_mut() {
                            swap(&mut o.label, &format!("schema-option-{key}-{}", o.key));
                        }
                    }
                    _ => {}
                }
            }
        };
        for t in out.types.iter_mut() {
            fields(&mut t.fields);
            if t.level == crate::Level::User {
                continue;
            }
            swap(&mut t.label, &format!("schema-type-{}", t.key));
            swap(&mut t.plural, &format!("schema-type-{}-plural", t.key));
        }
        for r in out.relations.iter_mut().filter(|r| r.level != crate::Level::User) {
            swap(&mut r.label, &format!("schema-rel-{}", r.key));
            swap(&mut r.inverse_label, &format!("schema-rel-{}-inverse", r.key));
            fields(&mut r.attributes);
        }
        out
    }
}
