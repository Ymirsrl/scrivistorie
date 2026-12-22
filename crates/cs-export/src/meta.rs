//! I metadati di una sezione per il frontespizio: con lo schema, le etichette dei campi e delle
//! opzioni, date e numeri all'italiana, nell'ordine dei campi del tipo; senza schema, le chiavi
//! dei campi come prima.
//!
//! Tre campi hanno un posto loro nel frontespizio invece che nell'elenco dei metadati:
//! `sottotitolo` (sotto il titolo), `autore` (o `autrice`, `author`) e `copertina` (prima del
//! titolo, come immagine).

use std::collections::BTreeMap;

use cs_model::{Block, BlockKind, Image, ImageSize};
use cs_schema::{display_value, FieldKind, Schema};
use serde_json::Value;

/// One metadata to show: the name (the schema label, or the key) and the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetaField {
    /// The field key in the file.
    pub key: String,
    /// The label to show: the schema field label, or the key with `_` replaced by spaces.
    pub label: String,
    /// The formatted text of the value.
    pub text: String,
}

/// The metadata of a section, already prepared for the title page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SectionMeta {
    /// The fields in display order (declared fields first, then free ones by key).
    pub fields: Vec<MetaField>,
    /// The subtitle, shown under the title.
    pub subtitle: Option<String>,
    /// The authors, from `autore`, `autrice` or `author`: a list of names (an old single
    /// text counts as a list, separated by commas like the panel does).
    pub authors: Vec<String>,
    /// The authors as one line for the title page (`Anna Rossi, Bruno Bianchi`), when present.
    pub author: Option<String>,
    /// The cover image, as a block (resolved with the images of the text).
    pub cover: Vec<Block>,
}

/// Field key that holds the subtitle, with its own place on the title page.
const SUBTITLE: &str = "sottotitolo";
/// Field keys accepted for the author, in order of preference.
const AUTHORS: [&str; 3] = ["autore", "autrice", "author"];
/// Field key that holds the cover image.
const COVER: &str = "copertina";

/// Plain text of a value without a schema: strings, numbers, yes/no, lists of strings.
///
/// Trimmed non-empty strings, `sì`/`no` for booleans, the serialized numbers, and string
/// arrays joined with `", "` are returned; any other value (nested structures, images, empty
/// or mixed arrays) gives `None`.
pub(crate) fn plain(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
        Value::Bool(b) => Some(if *b { "sì".into() } else { "no".into() }),
        Value::Number(n) => Some(n.to_string()),
        Value::Array(a) if !a.is_empty() && a.iter().all(Value::is_string) => {
            Some(a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "))
        }
        _ => None,
    }
}

/// The names in an author field: an array of names, or a text with names separated by commas
/// (the field was a single text before it became a list); trimmed, without empty ones or
/// repetitions.
pub(crate) fn names(v: &Value) -> Vec<String> {
    let raw: Vec<&str> = match v {
        Value::String(s) => s.split(',').collect(),
        Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    let mut out: Vec<String> = Vec::new();
    for n in raw {
        let n = n.split_whitespace().collect::<Vec<_>>().join(" ");
        if !n.is_empty() && !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

/// The metadata of a section for the title page: with a schema, labelled fields in the order of
/// the type; without a schema, the field keys as before.
///
/// The subtitle, the author (first of `autore`, `autrice`, `author`) and the cover keep their
/// dedicated members; everything else becomes a [`MetaField`]. With a schema, the values are
/// rendered with [`display_value`] and the declared fields come first in the type order
/// (skipping title fields, the dedicated three, aliases and the field kinds that do not fit a
/// text line like images); image and alias kind fields are skipped. Without a schema, the
/// values use [`plain`] and the remaining fields follow in key order with the key as label.
/// The title and [alias](cs_model::ALIAS_FIELD) fields are always skipped.
pub(crate) fn section_meta(schema: Option<&Schema>, type_key: &str, fields: &BTreeMap<String, Value>) -> SectionMeta {
    let def = schema.and_then(|s| s.type_def(type_key));
    let title_key = schema.map_or("titolo", |s| s.title_field(type_key));
    let kind_of = |k: &str| def.and_then(|d| d.field(k)).map(|f| &f.kind);
    let text = |k: &str, v: &Value| match kind_of(k) {
        Some(kind) => display_value(kind, v),
        None => plain(v),
    };
    let authors = AUTHORS.iter().map(|k| fields.get(*k).map(names).unwrap_or_default()).find(|a| !a.is_empty()).unwrap_or_default();
    let mut meta = SectionMeta {
        subtitle: fields.get(SUBTITLE).and_then(|v| text(SUBTITLE, v)),
        author: (!authors.is_empty()).then(|| authors.join(", ")),
        authors,
        ..SectionMeta::default()
    };
    if let Some(src) = fields.get(COVER).and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        meta.cover.push(Block::new(BlockKind::Image(Image {
            src: src.to_owned(),
            alt: "Copertina".into(),
            caption: Vec::new(),
            size: ImageSize::Full,
            width: None,
            height: None,
            name: Some(COVER.into()),
            source: None,
        })));
    }
    let skip = |k: &str| {
        k == title_key
            || cs_model::TITLE_FIELDS.contains(&k)
            || k == SUBTITLE
            || k == COVER
            || (AUTHORS.contains(&k) && meta.author.is_some())
            || k == cs_model::ALIAS_FIELD
    };
    // Prima i campi dichiarati, nell'ordine del tipo (le immagini restano fuori dal frontespizio).
    if let Some(def) = def {
        for f in &def.fields {
            if skip(&f.key) || matches!(f.kind, FieldKind::Image | FieldKind::Aliases) {
                continue;
            }
            if let Some(t) = fields.get(&f.key).and_then(|v| display_value(&f.kind, v)) {
                meta.fields.push(MetaField { key: f.key.clone(), label: f.label.clone(), text: t });
            }
        }
    }
    // Poi quelli liberi, in ordine di chiave, con la chiave come nome.
    for (k, v) in fields {
        if skip(k) || def.is_some_and(|d| d.field(k).is_some()) {
            continue;
        }
        if let Some(t) = plain(v) {
            meta.fields.push(MetaField { key: k.clone(), label: k.replace('_', " "), text: t });
        }
    }
    meta
}
