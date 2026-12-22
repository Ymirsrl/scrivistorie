//! The object: the unit saved in a file.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

use crate::block::{Block, BlockKind};
use crate::error::ModelError;
use crate::hash::BlockHash;
use crate::inline::Segment;
use crate::migrate::{migrate, CURRENT_FORMAT, FORMAT_ANCORE};
use crate::stats::TextStats;

/// The ordered relation of the nucleus that forms the left-column tree.
/// The parent keeps it: moving an object changes only the parent's file.
pub const REL_CHILDREN: &str = "figli";

/// Fields that, in this order, act as the title where the schema is not at hand
/// ([`Object::title`]).
pub const TITLE_FIELDS: &[&str] = &["titolo", "nome", "title"];

/// Field with the alternative names of an object ("John, Smith, the Mr Smith"): the references
/// menu finds them and uses them as link text.
pub const ALIAS_FIELD: &str = "alias";

/// The aliases contained in the value of [`ALIAS_FIELD`]: a comma- or semicolon-separated
/// string, or a list of strings. Empty entries and duplicates are dropped.
///
/// Returns the trimmed aliases in the order they appeared; a missing or malformed field value
/// yields an empty list.
pub fn aliases_from_value(v: &Value) -> Vec<String> {
    let raw: Vec<String> = match v {
        Value::String(s) => s.split([',', ';']).map(str::to_owned).collect(),
        Value::Array(items) => items.iter().filter_map(|i| i.as_str().map(str::to_owned)).collect(),
        _ => Vec::new(),
    };
    let mut out: Vec<String> = Vec::new();
    for a in raw {
        let a = a.trim();
        if !a.is_empty() && !out.iter().any(|o| o == a) {
            out.push(a.to_owned());
        }
    }
    out
}

/// The maximum length of a tag, in characters.
pub const TAG_MAX: usize = 60;

/// A tag (personal, see `cs_core`) as it is saved: leading and trailing spaces trimmed, inner
/// whitespace reduced to one, no leading `#` nor commas (they separate tags in text fields);
/// `None` if nothing remains. Two tags that differ only in case are the same tag ([`tag_key`]).
pub fn normalize_tag(t: &str) -> Option<String> {
    let t = t.trim().trim_start_matches('#').replace(',', " ");
    let t: String = t.split_whitespace().collect::<Vec<_>>().join(" ");
    let t: String = t.chars().take(TAG_MAX).collect();
    let t = t.trim().to_string();
    (!t.is_empty()).then_some(t)
}

/// The comparison key of a tag: lowercase.
///
/// Two tags that differ only in case must be treated as one; this is the key used for that.
pub fn tag_key(t: &str) -> String {
    t.to_lowercase()
}

/// An object of Scrivistorie: a file `objects/<id>.json`.
///
/// The fields appear in the file in the order they are declared here. The keys of `fields` and
/// `rel` are stable schema keys: readable names for the nucleus, UUIDs for standard and user
/// levels.
///
/// This is the serializable root type of the model; its JSON is the on-disk format, versioned
/// by `format` and migrated on read ([`Object::from_json_slice`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Object {
    /// The file format version, kept current by [`Object::prepare`].
    pub format: u64,
    /// The object's id.
    pub id: Uuid,
    /// The type key (`scena`, `personaggio`, `appunto`, …); stored as `type` in JSON.
    #[serde(rename = "type")]
    pub type_key: String,
    /// Last modification, RFC 3339 in UTC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated: Option<String>,
    /// The account that last modified it, when known (the app is linked to a server).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_by: Option<Uuid>,
    /// The account that created it, when known: the text's author along with the owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_by: Option<Uuid>,
    /// Characters and words of the body, recomputed at every write (only with a body).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<TextStats>,
    /// The typed fields of the object (title, aliases, …).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, Value>,
    /// The categories (system, public or personal) it belongs to: ids from the folder's
    /// `categorie.json` file or from the system categories.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categorie: Vec<Uuid>,
    /// The typed relations kept by this object (the owning side).
    /// The target order is significant.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rel: BTreeMap<String, Vec<RelTarget>>,
    /// Body, present only for the types that have one. `Some(vec![])` is an empty body,
    /// distinct from the absence of a body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<Vec<Block>>,
}

/// Target of a relation: an id, or an id with relation attributes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RelTarget {
    Id(Uuid),
    WithAttrs(RelWithAttrs),
}

/// I due capi di un legame: segnalibri nel testo dei due oggetti.
///
/// `da` è un segnalibro nel testo dell'oggetto che tiene il legame, `a` nel testo del target
/// (anche per le relazioni simmetriche: visto dall'altro capo i due si scambiano).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Anchors {
    pub da: Option<String>,
    pub a: Option<String>,
}

impl Anchors {
    /// Nessun capo.
    pub fn is_empty(&self) -> bool {
        self.da.is_none() && self.a.is_none()
    }

    /// I capi visti dall'altra parte: `da` e `a` scambiati.
    pub fn swapped(&self) -> Anchors {
        Anchors { da: self.a.clone(), a: self.da.clone() }
    }
}

/// A relation target with its attributes and, optionally, its bookmark ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelWithAttrs {
    /// The id of the target object.
    pub id: Uuid,
    /// Segnalibro nel testo dell'oggetto che tiene il legame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub da: Option<String>,
    /// Segnalibro nel testo del target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub a: Option<String>,
    /// The relation-specific attributes of this target.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attrs: BTreeMap<String, Value>,
}

impl RelTarget {
    /// The id of the target, with or without relation attributes.
    pub fn id(&self) -> Uuid {
        match self {
            RelTarget::Id(id) => *id,
            RelTarget::WithAttrs(r) => r.id,
        }
    }

    /// I capi (segnalibri) del legame; vuoti per un legame semplice.
    pub fn anchors(&self) -> Anchors {
        match self {
            RelTarget::Id(_) => Anchors::default(),
            RelTarget::WithAttrs(r) => Anchors { da: r.da.clone(), a: r.a.clone() },
        }
    }

    /// Se è il legame con questo target e questi capi (l'identità di un legame).
    pub fn is(&self, id: Uuid, ends: &Anchors) -> bool {
        self.id() == id && self.anchors() == *ends
    }

    /// Costruisce un legame: la forma corta `Id` se non ci sono né capi né attributi.
    pub fn build(id: Uuid, ends: Anchors, attrs: BTreeMap<String, Value>) -> RelTarget {
        if ends.is_empty() && attrs.is_empty() {
            RelTarget::Id(id)
        } else {
            RelTarget::WithAttrs(RelWithAttrs { id, da: ends.da, a: ends.a, attrs })
        }
    }
}

/// An inline reference found in the body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefOccurrence {
    /// The block (or list item) containing the reference.
    pub block: Uuid,
    /// The id of the referenced object.
    pub target: Uuid,
    /// The anchor text, as shown.
    pub anchor: String,
}

impl Object {
    /// A new object without a body, with a freshly generated id.
    ///
    /// Initialized at the current format with empty fields, categories and relations, no
    /// timestamps and no stats. Call [`Object::prepare`] before writing.
    pub fn new(type_key: impl Into<String>) -> Self {
        Object {
            format: CURRENT_FORMAT,
            id: crate::new_id(),
            type_key: type_key.into(),
            updated: None,
            updated_by: None,
            created_by: None,
            stats: None,
            fields: BTreeMap::new(),
            categorie: Vec::new(),
            rel: BTreeMap::new(),
            body: None,
        }
    }

    /// A new object with an empty body.
    ///
    /// Like [`Object::new`], but with `body` set to `Some(vec![])` — the distinct "empty body"
    /// state (as opposed to "no body").
    pub fn with_body(type_key: impl Into<String>) -> Self {
        Object { body: Some(Vec::new()), ..Object::new(type_key) }
    }

    /// Reads an object from JSON, applying the format migrations.
    ///
    /// Also returns the file's original format: if it is older than [`CURRENT_FORMAT`], the
    /// file will need to be rewritten. Invalid JSON and unknown fields are errors; the rules
    /// of [`Object::validate`] are not checked here, but before a write.
    pub fn from_json_slice(bytes: &[u8]) -> Result<(Object, u64), ModelError> {
        Object::from_json_value(serde_json::from_slice(bytes)?)
    }

    /// Like [`Object::from_json_slice`], from an already-read JSON value (an encrypted file,
    /// reassembled after being opened).
    pub fn from_json_value(raw: Value) -> Result<(Object, u64), ModelError> {
        let (migrated, from) = migrate(raw)?;
        let object: Object = serde_json::from_value(migrated)?;
        Ok((object, from))
    }

    /// Normalizes, validates and brings `format` to the current version: call before every
    /// write.
    pub fn prepare(&mut self) -> Result<(), ModelError> {
        self.format = self.needed_format();
        self.normalize();
        self.validate()
    }

    /// Il formato da scrivere: [`FORMAT_ANCORE`] se un legame ha i capi, altrimenti
    /// [`CURRENT_FORMAT`].
    pub fn needed_format(&self) -> u64 {
        if self.rel.values().flatten().any(|t| !t.anchors().is_empty()) {
            FORMAT_ANCORE
        } else {
            CURRENT_FORMAT
        }
    }

    /// Applies the canonical normalization to the whole object.
    ///
    /// Deduplicates `categorie`, NFC-normalizes every string in `fields`, in the relation
    /// attributes and in the relation ends, turns a long-form relation target without ends nor attributes back into the
    /// short form, normalizes the body's blocks, and recomputes `stats` from the body (or
    /// `None` without one). Invariants enforced so re-normalizing is idempotent.
    pub fn normalize(&mut self) {
        // Categorie senza doppioni.
        let mut cat = std::collections::HashSet::new();
        self.categorie.retain(|c| cat.insert(*c));
        for v in self.fields.values_mut() {
            nfc_value(v);
        }
        for targets in self.rel.values_mut() {
            for t in targets {
                if let RelTarget::WithAttrs(r) = t {
                    r.attrs.values_mut().for_each(nfc_value);
                    for capo in [&mut r.da, &mut r.a].into_iter().flatten() {
                        *capo = capo.nfc().collect();
                    }
                    // Senza capi né attributi: la forma corta, che leggono anche le app vecchie.
                    if r.da.is_none() && r.a.is_none() && r.attrs.is_empty() {
                        *t = RelTarget::Id(r.id);
                    }
                }
            }
        }
        if let Some(body) = &mut self.body {
            body.iter_mut().for_each(Block::normalize);
        }
        self.stats = self.body.as_deref().map(TextStats::of_body);
    }

    /// Checks the rules that deserialization alone cannot verify.
    ///
    /// The ends of a relation, when present, must not be empty; heading levels must be within
    /// `1..=6`; every block id in the body must be unique across the whole tree (quotes, list
    /// items and table cells included). Fails with the corresponding [`ModelError`] variant.
    pub fn validate(&self) -> Result<(), ModelError> {
        for t in self.rel.values().flatten() {
            let ends = t.anchors();
            if ends.da.as_deref() == Some("") || ends.a.as_deref() == Some("") {
                return Err(ModelError::EmptyAnchor { target: t.id() });
            }
        }
        let mut seen = HashSet::new();
        let mut duplicate = None;
        let mut bad_heading = None;
        for block in self.body.iter().flatten() {
            check_headings(block, &mut bad_heading);
            block.walk(&mut |id, _| {
                if !seen.insert(id) && duplicate.is_none() {
                    duplicate = Some(id);
                }
            });
        }
        if let Some((block, level)) = bad_heading {
            return Err(ModelError::InvalidHeadingLevel { block, level });
        }
        if let Some(id) = duplicate {
            return Err(ModelError::DuplicateBlockId(id));
        }
        Ok(())
    }

    /// File content: JSON indented with two spaces and a trailing newline.
    ///
    /// It is canonical only if the object was prepared with [`Object::prepare`]. Serialization
    /// never fails for the types used here.
    pub fn to_file_bytes(&self) -> Vec<u8> {
        let mut out = serde_json::to_vec_pretty(self).expect("la serializzazione di un oggetto non fallisce");
        out.push(b'\n');
        out
    }

    /// Hashes of the top-level blocks, in the order of the body.
    ///
    /// Used by the storage to detect changes and by history to store block references.
    pub fn block_hashes(&self) -> Vec<(Uuid, BlockHash)> {
        self.body.iter().flatten().map(|b| (b.id, b.hash())).collect()
    }

    /// Title to show: the first textual field among [`TITLE_FIELDS`], otherwise the start of the
    /// first block with text (at most 80 characters).
    ///
    /// It does not look at the schema, which can name another field (`title_field`).
    pub fn title(&self) -> String {
        for key in TITLE_FIELDS {
            if let Some(Value::String(s)) = self.fields.get(*key) {
                if !s.trim().is_empty() {
                    return s.trim().to_owned();
                }
            }
        }
        let mut first = None;
        for block in self.body.iter().flatten() {
            block.walk(&mut |_, content| {
                if first.is_none() {
                    let text = crate::inline::plain_text(content.unwrap_or_default());
                    if !text.trim().is_empty() {
                        first = Some(text.trim().chars().take(80).collect::<String>());
                    }
                }
            });
            if first.is_some() {
                break;
            }
        }
        first.unwrap_or_default()
    }

    /// The object's alternative names, from the [`ALIAS_FIELD`] field.
    ///
    /// Returns an empty list when the field is absent or holds no parseable aliases.
    pub fn aliases(&self) -> Vec<String> {
        self.fields.get(ALIAS_FIELD).map(aliases_from_value).unwrap_or_default()
    }

    /// All the inline references of the body, in document order.
    ///
    /// Walks the block tree (quotes and list items included) and lists every reference segment
    /// with the id of the block (or list item) that contains it, the target object and the
    /// anchor text.
    pub fn refs(&self) -> Vec<RefOccurrence> {
        let mut out = Vec::new();
        for block in self.body.iter().flatten() {
            block.walk(&mut |id, content| {
                for seg in content.unwrap_or_default() {
                    if let Segment::Ref(r) = seg {
                        out.push(RefOccurrence { block: id, target: r.target, anchor: r.anchor.clone() });
                    }
                }
            });
        }
        out
    }
}

impl Object {
    /// Visits all the inline references of the body to modify them (for example to put the
    /// current title of the target in dynamic references).
    ///
    /// `f` receives each reference segment in document order, across paragraphs, headings,
    /// image captions, table cells, quotes and list items. Use it to refresh dynamic anchors
    /// after a rename, or to rewrite targets.
    pub fn refs_mut(&mut self, f: &mut impl FnMut(&mut crate::RefSegment)) {
        /// Applies `f` to the reference segments of a slice.
        fn content(segs: &mut [Segment], f: &mut impl FnMut(&mut crate::RefSegment)) {
            for seg in segs {
                if let Segment::Ref(r) = seg {
                    f(r);
                }
            }
        }
        /// Applies `f` to the references of a block, recursing into quotes and list items.
        fn block(b: &mut Block, f: &mut impl FnMut(&mut crate::RefSegment)) {
            match &mut b.kind {
                BlockKind::Paragraph { content: c } | BlockKind::Heading { content: c, .. } => content(c, f),
                BlockKind::Image(img) => content(&mut img.caption, f),
                BlockKind::Table(t) => t.rows.iter_mut().flatten().for_each(|c| content(&mut c.content, f)),
                BlockKind::Quote { children } => children.iter_mut().for_each(|c| block(c, f)),
                BlockKind::List { items, .. } => {
                    for item in items {
                        content(&mut item.content, f);
                        item.children.iter_mut().for_each(|c| block(c, f));
                    }
                }
                BlockKind::SceneBreak | BlockKind::Unknown { .. } => {}
            }
        }
        for b in self.body.iter_mut().flatten() {
            block(b, f);
        }
    }
}

/// Records the first invalid heading level found in a block tree, recursing into quotes and lists.
fn check_headings(block: &Block, bad: &mut Option<(Uuid, u8)>) {
    match &block.kind {
        BlockKind::Heading { level, .. } if !(1..=6).contains(level) && bad.is_none() => {
            *bad = Some((block.id, *level));
        }
        BlockKind::Quote { children } => children.iter().for_each(|c| check_headings(c, bad)),
        BlockKind::List { items, .. } => {
            for item in items {
                item.children.iter().for_each(|c| check_headings(c, bad));
            }
        }
        _ => {}
    }
}

/// Normalizes every string of a JSON value to NFC, recursively.
fn nfc_value(v: &mut Value) {
    match v {
        Value::String(s) => *s = s.nfc().collect(),
        Value::Array(a) => a.iter_mut().for_each(nfc_value),
        Value::Object(m) => m.values_mut().for_each(nfc_value),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inline::Mark;
    use crate::ListItem;
    use serde_json::json;

    #[test]
    fn legame_con_capi_va_e_torna() {
        let t = crate::new_id();
        let v = json!({"id": t, "da": "bm1", "a": "bm2"});
        let r: RelTarget = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(r.anchors(), Anchors { da: Some("bm1".into()), a: Some("bm2".into()) });
        assert_eq!(serde_json::to_value(&r).unwrap(), v); // niente "attrs": {}
        assert_eq!(RelTarget::build(t, Anchors::default(), BTreeMap::new()), RelTarget::Id(t));
        assert!(r.is(t, &Anchors { da: Some("bm1".into()), a: Some("bm2".into()) }));
        assert!(!r.is(t, &Anchors::default()));
        let a = r.anchors();
        assert_eq!(a.swapped(), Anchors { da: Some("bm2".into()), a: Some("bm1".into()) });
        assert!(!a.is_empty() && Anchors::default().is_empty());
    }

    /// Un legame in forma lunga senza capi né attributi torna alla forma corta: un'app
    /// vecchia, che vuole `attrs` nella forma lunga, legge ancora il file (formato 2).
    #[test]
    fn legame_senza_capi_ne_attributi_torna_corto() {
        let t = crate::new_id();
        let mut o = Object::with_body("testo");
        let lungo: RelTarget = serde_json::from_value(json!({"id": t})).unwrap();
        assert!(matches!(lungo, RelTarget::WithAttrs(_)));
        o.rel.insert("cita".into(), vec![lungo]);
        o.prepare().unwrap();
        assert_eq!(o.format, 2);
        assert_eq!(o.rel["cita"], [RelTarget::Id(t)]);
        assert_eq!(serde_json::to_value(&o.rel["cita"]).unwrap(), json!([t]));
    }

    #[test]
    fn formato_tre_solo_con_capi() {
        let mut o = Object::with_body("testo");
        o.prepare().unwrap();
        assert_eq!(o.format, 2);
        o.rel.insert(
            "cita".into(),
            vec![RelTarget::build(crate::new_id(), Anchors { da: Some("bm1".into()), a: None }, BTreeMap::new())],
        );
        o.prepare().unwrap();
        assert_eq!(o.format, 3);
    }

    #[test]
    fn formato_torna_a_due_senza_capi() {
        let mut o = Object::with_body("testo");
        o.rel.insert(
            "cita".into(),
            vec![RelTarget::build(crate::new_id(), Anchors { da: None, a: Some("bm1".into()) }, BTreeMap::new())],
        );
        o.prepare().unwrap();
        assert_eq!(o.format, 3);
        o.rel.clear();
        o.prepare().unwrap();
        assert_eq!(o.format, 2);
    }

    #[test]
    fn capi_vuoti_rifiutati_e_normalizzati() {
        let mut o = Object::with_body("testo");
        o.rel.insert(
            "cita".into(),
            vec![RelTarget::build(crate::new_id(), Anchors { da: Some("".into()), a: None }, BTreeMap::new())],
        );
        assert!(o.prepare().is_err());
        let mut o = Object::with_body("testo");
        o.rel.insert(
            "cita".into(),
            vec![RelTarget::build(crate::new_id(), Anchors { da: Some("e\u{301}".into()), a: None }, BTreeMap::new())],
        );
        o.prepare().unwrap();
        assert_eq!(o.rel["cita"][0].anchors().da.as_deref(), Some("\u{e9}"));
    }

    /// A sample scene object: a heading and a paragraph referencing a character.
    fn scena() -> Object {
        let anna = crate::new_id();
        let mut o = Object::with_body("scena");
        o.fields.insert("titolo".into(), json!("L'arrivo al rifugio"));
        o.rel.insert("personaggi".into(), vec![RelTarget::Id(anna)]);
        o.body = Some(vec![
            Block::heading(2, vec![Segment::text("Il rifugio")]),
            Block::paragraph(vec![
                Segment::text("Quando "),
                Segment::reference(anna, "Anna"),
                Segment::text(" entrò, il fuoco era "),
                Segment::marked("già spento", vec![Mark::Em]),
                Segment::text("."),
            ]),
        ]);
        o
    }

    /// An object round-trips through its file bytes unchanged.
    #[test]
    fn round_trip_da_file() {
        let mut o = scena();
        o.prepare().unwrap();
        let bytes = o.to_file_bytes();
        let (back, from) = Object::from_json_slice(&bytes).unwrap();
        assert_eq!(from, CURRENT_FORMAT);
        assert_eq!(back, o);
        assert_eq!(back.to_file_bytes(), bytes);
    }

    /// The same text, split differently or with decomposed accents, produces identical JSON and hashes.
    #[test]
    fn testi_uguali_producono_json_identico() {
        let mut a = scena();
        let mut b = a.clone();
        // Stesso testo, spezzato diversamente e con l'accento scomposto.
        if let Some(body) = &mut b.body {
            body[0].kind = BlockKind::Heading {
                level: 2,
                content: vec![Segment::text("Il "), Segment::text(""), Segment::text("rifugio")],
            };
        }
        b.fields.insert("titolo".into(), json!("L'arrivo al rifugio"));
        a.prepare().unwrap();
        b.prepare().unwrap();
        assert_eq!(a.to_file_bytes(), b.to_file_bytes());
        assert_eq!(a.block_hashes(), b.block_hashes());
    }

    /// Preparing an object twice is idempotent.
    #[test]
    fn normalizzazione_idempotente() {
        let mut o = scena();
        o.prepare().unwrap();
        let once = o.to_file_bytes();
        o.prepare().unwrap();
        assert_eq!(once, o.to_file_bytes());
    }

    /// The fields appear in the file in declaration order.
    #[test]
    fn ordine_dei_campi_nel_file() {
        let mut o = scena();
        o.prepare().unwrap();
        let text = String::from_utf8(o.to_file_bytes()).unwrap();
        let pos = |k: &str| text.find(&format!("\"{k}\"")).unwrap();
        assert!(pos("format") < pos("id"));
        assert!(pos("id") < pos("type"));
        assert!(pos("type") < pos("fields"));
        assert!(pos("fields") < pos("rel"));
        assert!(pos("rel") < pos("body"));
    }

    /// An empty body (`Some(vec![])`) is distinct from an absent one.
    #[test]
    fn corpo_vuoto_distinto_da_corpo_assente() {
        let mut senza = Object::new("fazione");
        let mut vuoto = Object::with_body("appunto");
        senza.prepare().unwrap();
        vuoto.prepare().unwrap();
        assert!(!String::from_utf8(senza.to_file_bytes()).unwrap().contains("body"));
        assert!(String::from_utf8(vuoto.to_file_bytes()).unwrap().contains("\"body\": []"));
        let (back, _) = Object::from_json_slice(&vuoto.to_file_bytes()).unwrap();
        assert_eq!(back.body, Some(vec![]));
    }

    /// References are found inside list items too.
    #[test]
    fn riferimenti_trovati_anche_nelle_liste() {
        let target = crate::new_id();
        let item = ListItem {
            id: crate::new_id(),
            content: vec![Segment::reference(target, "Marco")],
            children: vec![],
        };
        let mut o = Object::with_body("appunto");
        o.body = Some(vec![Block::new(BlockKind::List { ordered: false, items: vec![item.clone()] })]);
        let refs = o.refs();
        assert_eq!(refs, vec![RefOccurrence { block: item.id, target, anchor: "Marco".into() }]);
    }

    /// An object with a duplicated block id is rejected.
    #[test]
    fn id_di_blocco_duplicato_rifiutato() {
        let mut o = Object::with_body("appunto");
        let p = Block::paragraph(vec![Segment::text("a")]);
        o.body = Some(vec![p.clone(), p]);
        assert!(matches!(o.prepare(), Err(ModelError::DuplicateBlockId(_))));
    }

    /// An invalid heading level is rejected.
    #[test]
    fn livello_di_titolo_non_valido_rifiutato() {
        let mut o = Object::with_body("appunto");
        o.body = Some(vec![Block::heading(9, vec![Segment::text("x")])]);
        assert!(matches!(o.prepare(), Err(ModelError::InvalidHeadingLevel { level: 9, .. })));
    }

    /// An unknown top-level field is rejected.
    #[test]
    fn campo_sconosciuto_in_cima_rifiutato() {
        let json = format!(r#"{{"format":1,"id":"{}","type":"scena","colore":"rosso"}}"#, crate::new_id());
        assert!(Object::from_json_slice(json.as_bytes()).is_err());
    }

    /// A relation target with attributes is deserialized and read back.
    #[test]
    fn relazione_con_attributi() {
        let json = format!(
            r#"{{"format":1,"id":"{}","type":"personaggio","rel":{{"padre_di":[{{"id":"{}","attrs":{{"nota":"adottivo"}}}}]}}}}"#,
            crate::new_id(),
            crate::new_id()
        );
        let (o, _) = Object::from_json_slice(json.as_bytes()).unwrap();
        assert!(
            matches!(&o.rel["padre_di"][0], RelTarget::WithAttrs(r) if r.attrs["nota"] == json!("adottivo"))
        );
    }
}
