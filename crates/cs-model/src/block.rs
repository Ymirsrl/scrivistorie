//! Blocks of an object's body.
//!
//! Every block has a stable UUIDv7 and a type. On disk a block is a JSON object with
//! `id` and `type` first, then the type's fields.
//!
//! Evolution rule: adding a **new block type** does not change `format`, because older
//! versions keep it as [`BlockKind::Unknown`] without losing it. Changing the fields of
//! an existing type requires a new `format` and a migration: that is why known types
//! reject unknown fields instead of ignoring them.

use std::collections::BTreeMap;

use serde::de::Error as _;
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::hash::BlockHash;
use crate::inline::{normalize_inline, Segment};

/// A block of a body.
///
/// A block is a stable id plus a kind carrying the type's data. Blocks nest (quotes,
/// list items), and the `id` is the anchor for comments, references and search.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    /// The stable block id (UUIDv7), unique within the object.
    pub id: Uuid,
    /// The block's type and data.
    pub kind: BlockKind,
}

/// The type of a block and its data.
///
/// Each variant matches a `type` string on disk (see [`Block::type_name`]); `Unknown`
/// preserves any type this version does not know.
#[derive(Clone, Debug, PartialEq)]
pub enum BlockKind {
    /// A plain paragraph of inline text.
    Paragraph {
        content: Vec<Segment>,
    },
    /// A heading: a level (1–6) and inline text.
    Heading {
        level: u8,
        content: Vec<Segment>,
    },
    /// Quote: contains other blocks.
    Quote {
        children: Vec<Block>,
    },
    /// Bulleted or numbered list; every item may have child blocks (structured notes).
    List {
        ordered: bool,
        items: Vec<ListItem>,
    },
    /// A scene separator.
    SceneBreak,
    /// A block image, with an optional caption.
    Image(Image),
    /// A table: rows of text cells (inline, line breaks with `\n`), optionally with the
    /// first row as header.
    Table(Table),
    /// Unknown type, written by a newer version: preserved unchanged.
    Unknown {
        type_name: String,
        fields: BTreeMap<String, Value>,
    },
}

/// Size of an image relative to the text width.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageSize {
    /// One third.
    Small,
    /// Two thirds.
    #[default]
    Medium,
    /// The full width.
    Full,
}

impl ImageSize {
    /// The fraction of the text width.
    ///
    /// `Small` = 1/3, `Medium` = 2/3, `Full` = 1.
    pub fn fraction(self) -> f64 {
        match self {
            ImageSize::Small => 1.0 / 3.0,
            ImageSize::Medium => 2.0 / 3.0,
            ImageSize::Full => 1.0,
        }
    }

    /// Whether this is the default size (`Medium`).
    ///
    /// Used by the serializer to omit the field when it is not worth writing.
    fn is_default(&self) -> bool {
        *self == ImageSize::Medium
    }
}

/// Data of an image block.
///
/// `src` is a path relative to the space (`media/<fingerprint>.<ext>`); if the file is
/// missing the image is *missing* and shown with a placeholder. Empty fields are not
/// written to disk; `deny_unknown_fields` rejects unknown ones.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Image {
    /// The space-relative path of the image file.
    #[serde(default)]
    pub src: String,
    /// Alternative text.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub alt: String,
    /// The optional caption (inline text).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub caption: Vec<Segment>,
    /// Display size relative to the text width.
    #[serde(default, skip_serializing_if = "ImageSize::is_default")]
    pub size: ImageSize,
    /// Width of the original, in pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// Height of the original, in pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// The original file name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Where it comes from (URL or import path).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// Data of a table.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Table {
    /// Whether the first row is a header row.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub header: bool,
    /// The rows of cells; after normalization every row has the same number of cells.
    #[serde(default)]
    pub rows: Vec<Vec<TableCell>>,
}

/// A table cell: a stable id (for comments and search) and inline text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableCell {
    /// The stable cell id (UUIDv7).
    pub id: Uuid,
    /// The cell's inline text.
    #[serde(default)]
    pub content: Vec<Segment>,
}

impl TableCell {
    /// A new cell with the given content and a fresh id.
    ///
    /// The id is created with [`crate::new_id`] and stays stable once written.
    pub fn new(content: Vec<Segment>) -> Self {
        TableCell { id: crate::new_id(), content }
    }
}

impl Table {
    /// The number of columns (the longest row).
    ///
    /// `0` for an empty table (no rows).
    pub fn columns(&self) -> usize {
        self.rows.iter().map(Vec::len).max().unwrap_or(0)
    }
}

/// An item of a list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListItem {
    /// The stable item id (UUIDv7).
    pub id: Uuid,
    /// The item's own inline text.
    #[serde(default)]
    pub content: Vec<Segment>,
    /// The child blocks (for structured, nested notes).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Block>,
}

impl Block {
    /// A new block with the given kind and a fresh id.
    ///
    /// The id is created with [`crate::new_id`].
    pub fn new(kind: BlockKind) -> Self {
        Block { id: crate::new_id(), kind }
    }

    /// A new paragraph block with the given content.
    pub fn paragraph(content: Vec<Segment>) -> Self {
        Block::new(BlockKind::Paragraph { content })
    }

    /// A new heading block with the given level and content.
    pub fn heading(level: u8, content: Vec<Segment>) -> Self {
        Block::new(BlockKind::Heading { level, content })
    }

    /// The type name as it appears in the JSON.
    ///
    /// Maps each kind to its `type` string; `Unknown` returns its own stored
    /// `type_name`.
    pub fn type_name(&self) -> &str {
        match &self.kind {
            BlockKind::Paragraph { .. } => "paragraph",
            BlockKind::Heading { .. } => "heading",
            BlockKind::Quote { .. } => "quote",
            BlockKind::List { .. } => "list",
            BlockKind::SceneBreak => "scene_break",
            BlockKind::Image(_) => "image",
            BlockKind::Table(_) => "table",
            BlockKind::Unknown { type_name, .. } => type_name,
        }
    }

    /// Normalizes the inline content of this block and all its descendants.
    ///
    /// Merges adjacent segments into the canonical form (see [`normalize_inline`]) for
    /// paragraphs, headings, image captions, table cells and list items, and pads short
    /// table rows to the full number of columns. Scene breaks and unknown blocks are
    /// left untouched. Must be called before hashing.
    pub fn normalize(&mut self) {
        match &mut self.kind {
            BlockKind::Paragraph { content } | BlockKind::Heading { content, .. } => {
                *content = normalize_inline(std::mem::take(content));
            }
            BlockKind::Image(img) => img.caption = normalize_inline(std::mem::take(&mut img.caption)),
            BlockKind::Table(t) => {
                // Tutte le righe con lo stesso numero di celle: le corte si completano.
                let cols = t.columns();
                for row in &mut t.rows {
                    while row.len() < cols {
                        row.push(TableCell::new(Vec::new()));
                    }
                }
                for cell in t.rows.iter_mut().flatten() {
                    cell.content = normalize_inline(std::mem::take(&mut cell.content));
                }
            }
            BlockKind::Quote { children } => children.iter_mut().for_each(Block::normalize),
            BlockKind::List { items, .. } => {
                for item in items {
                    item.content = normalize_inline(std::mem::take(&mut item.content));
                    item.children.iter_mut().for_each(Block::normalize);
                }
            }
            BlockKind::SceneBreak | BlockKind::Unknown { .. } => {}
        }
    }

    /// The compact JSON of the block as it is. Canonical if the block is normalized.
    ///
    /// Serialization of a `Block` never fails; these are the bytes used for hashing.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("la serializzazione di un blocco non fallisce")
    }

    /// The version of the block: hash of its canonical JSON, children included.
    ///
    /// Must be computed on a normalized block (see [`Block::normalize`]), or equal
    /// content written differently would hash differently.
    pub fn hash(&self) -> BlockHash {
        BlockHash::of(&self.canonical_bytes())
    }

    /// Visits this block and all its descendants (list items included, as
    /// `(id, inline content)`), in document order.
    ///
    /// The callback receives every addressable id — the block itself, its list items
    /// and table cells — with the inline content when the node has it, and `None` for
    /// the others (quotes, lists, tables, scene breaks, unknown blocks). Image captions and
    /// table cells count as paragraph-like content.
    pub fn walk<'a>(&'a self, f: &mut impl FnMut(Uuid, Option<&'a [Segment]>)) {
        match &self.kind {
            BlockKind::Paragraph { content } | BlockKind::Heading { content, .. } => {
                f(self.id, Some(content))
            }
            // La didascalia si commenta e si cerca come un paragrafo.
            BlockKind::Image(img) => f(self.id, Some(&img.caption)),
            // Ogni cella si commenta e si cerca come un paragrafo.
            BlockKind::Table(t) => {
                f(self.id, None);
                for cell in t.rows.iter().flatten() {
                    f(cell.id, Some(&cell.content));
                }
            }
            BlockKind::Quote { children } => {
                f(self.id, None);
                children.iter().for_each(|c| c.walk(f));
            }
            BlockKind::List { items, .. } => {
                f(self.id, None);
                for item in items {
                    f(item.id, Some(&item.content));
                    item.children.iter().for_each(|c| c.walk(f));
                }
            }
            BlockKind::SceneBreak | BlockKind::Unknown { .. } => f(self.id, None),
        }
    }
}

// --- serializzazione -------------------------------------------------------

/// Writes the block with `id` and `type` first, then the fields of its kind.
impl Serialize for Block {
    /// Writes the block as a JSON map: `id` and `type` first, then the kind's fields.
    ///
    /// The field order is deterministic: image keys follow [`IMAGE_KEYS`], `header` is
    /// only written when true, and unknown blocks write their fields as stored.
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("id", &self.id)?;
        m.serialize_entry("type", self.type_name())?;
        match &self.kind {
            BlockKind::Paragraph { content } => m.serialize_entry("content", content)?,
            BlockKind::Heading { level, content } => {
                m.serialize_entry("level", level)?;
                m.serialize_entry("content", content)?;
            }
            BlockKind::Quote { children } => m.serialize_entry("children", children)?,
            BlockKind::List { ordered, items } => {
                m.serialize_entry("ordered", ordered)?;
                m.serialize_entry("items", items)?;
            }
            BlockKind::SceneBreak => {}
            BlockKind::Image(img) => {
                let Value::Object(fields) = serde_json::to_value(img).map_err(serde::ser::Error::custom)? else {
                    unreachable!("un'immagine è un oggetto JSON")
                };
                // serde_json senza `preserve_order` ordina le chiavi: le scriviamo nell'ordine dei campi.
                for k in IMAGE_KEYS {
                    if let Some(v) = fields.get(*k) {
                        m.serialize_entry(k, v)?;
                    }
                }
            }
            BlockKind::Table(t) => {
                if t.header {
                    m.serialize_entry("header", &true)?;
                }
                m.serialize_entry("rows", &t.rows)?;
            }
            BlockKind::Unknown { fields, .. } => {
                for (k, v) in fields {
                    m.serialize_entry(k, v)?;
                }
            }
        }
        m.end()
    }
}

/// The `content` of a paragraph block, for deserialization.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ParagraphData {
    #[serde(default)]
    content: Vec<Segment>,
}

/// The `level` and `content` of a heading block, for deserialization.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HeadingData {
    level: u8,
    #[serde(default)]
    content: Vec<Segment>,
}

/// The `children` of a quote block, for deserialization.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QuoteData {
    #[serde(default)]
    children: Vec<Block>,
}

/// The `ordered` flag and `items` of a list block, for deserialization.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListData {
    #[serde(default)]
    ordered: bool,
    #[serde(default)]
    items: Vec<ListItem>,
}

/// An empty body: `scene_break` blocks carry no fields.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EmptyData {}

/// The fields of an image, in the order they are written.
const IMAGE_KEYS: &[&str] = &["src", "alt", "caption", "size", "width", "height", "name", "source"];

/// Reads a block from its JSON object.
impl<'de> Deserialize<'de> for Block {
    /// Reads the `id` and `type` fields and then the kind-specific data.
    ///
    /// Known types parse into their variant and reject unknown fields; anything else
    /// becomes [`BlockKind::Unknown`] keeping all its fields, so blocks written by
    /// newer versions survive a round trip untouched. Errors carry the block id and a
    /// localized message.
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let mut map = Map::<String, Value>::deserialize(d)?;
        let id: Uuid = match map.remove("id") {
            Some(v) => serde_json::from_value(v).map_err(D::Error::custom)?,
            None => return Err(D::Error::missing_field("id")),
        };
        let type_name = match map.remove("type") {
            Some(Value::String(s)) => s,
            Some(_) => return Err(D::Error::custom(cs_i18n::tr!("model-block-type-string"))),
            None => return Err(D::Error::missing_field("type")),
        };
        let rest = Value::Object(map);
        let parse = |what: &str, e: serde_json::Error| D::Error::custom(cs_i18n::tr!("model-block-invalid", what = what, id = id, e = e));
        let kind = match type_name.as_str() {
            "paragraph" => {
                let d: ParagraphData = serde_json::from_value(rest).map_err(|e| parse("paragraph", e))?;
                BlockKind::Paragraph { content: d.content }
            }
            "heading" => {
                let d: HeadingData = serde_json::from_value(rest).map_err(|e| parse("heading", e))?;
                BlockKind::Heading { level: d.level, content: d.content }
            }
            "quote" => {
                let d: QuoteData = serde_json::from_value(rest).map_err(|e| parse("quote", e))?;
                BlockKind::Quote { children: d.children }
            }
            "list" => {
                let d: ListData = serde_json::from_value(rest).map_err(|e| parse("list", e))?;
                BlockKind::List { ordered: d.ordered, items: d.items }
            }
            "scene_break" => {
                let _: EmptyData = serde_json::from_value(rest).map_err(|e| parse("scene_break", e))?;
                BlockKind::SceneBreak
            }
            "image" => BlockKind::Image(serde_json::from_value(rest).map_err(|e| parse("image", e))?),
            "table" => BlockKind::Table(serde_json::from_value(rest).map_err(|e| parse("table", e))?),
            _ => {
                let Value::Object(fields) = rest else { unreachable!() };
                BlockKind::Unknown { type_name, fields: fields.into_iter().collect() }
            }
        };
        Ok(Block { id, kind })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inline::Mark;

    /// The JSON starts with `id` and `type` before the type-specific fields.
    #[test]
    fn id_e_type_in_testa() {
        let b = Block::heading(2, vec![Segment::text("Il rifugio")]);
        let json = serde_json::to_string(&b).unwrap();
        assert!(json.starts_with(&format!(r#"{{"id":"{}","type":"heading","level":2"#, b.id)));
    }

    /// A JSON round trip of every block type preserves the blocks unchanged.
    #[test]
    fn round_trip_di_tutti_i_tipi() {
        let blocks = vec![
            Block::paragraph(vec![Segment::text("a"), Segment::marked("b", vec![Mark::Em])]),
            Block::heading(1, vec![Segment::text("Titolo")]),
            Block::new(BlockKind::Quote { children: vec![Block::paragraph(vec![Segment::text("c")])] }),
            Block::new(BlockKind::List {
                ordered: true,
                items: vec![ListItem {
                    id: crate::new_id(),
                    content: vec![Segment::text("voce")],
                    children: vec![Block::paragraph(vec![Segment::text("figlio")])],
                }],
            }),
            Block::new(BlockKind::SceneBreak),
            Block::new(BlockKind::Table(Table {
                header: true,
                rows: vec![
                    vec![TableCell::new(vec![Segment::text("Nome")]), TableCell::new(vec![Segment::text("Ruolo")])],
                    vec![TableCell::new(vec![Segment::text("Anna")]), TableCell::new(vec![])],
                ],
            })),
        ];
        let json = serde_json::to_string(&blocks).unwrap();
        let back: Vec<Block> = serde_json::from_str(&json).unwrap();
        assert_eq!(blocks, back);
    }

    /// Normalization pads short table rows up to the full number of columns.
    #[test]
    fn tabella_righe_corte_completate() {
        let mut b = Block::new(BlockKind::Table(Table {
            header: false,
            rows: vec![vec![TableCell::new(vec![Segment::text("a")]), TableCell::new(vec![])], vec![TableCell::new(vec![])]],
        }));
        b.normalize();
        let BlockKind::Table(t) = &b.kind else { unreachable!() };
        assert_eq!(t.rows.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2]);
    }

    /// An unknown block type is preserved byte for byte.
    #[test]
    fn tipo_sconosciuto_conservato_byte_per_byte() {
        let json =
            r#"{"id":"01a19e06-26cd-708d-9cc6-700617cd735b","type":"video","alt":"x","src":"assets/a.mp4"}"#;
        let b: Block = serde_json::from_str(json).unwrap();
        assert!(matches!(&b.kind, BlockKind::Unknown { type_name, .. } if type_name == "video"));
        assert_eq!(serde_json::to_string(&b).unwrap(), json);
    }

    /// An image written before images became a known type is read as an image.
    #[test]
    fn immagine_importata_letta_come_immagine() {
        // I blocchi scritti dall'importazione prima che le immagini fossero un tipo noto.
        let json = r#"{"id":"01a19e06-26cd-708d-9cc6-700617cd735b","type":"image","alt":"x","src":"Pictures/a.png"}"#;
        let b: Block = serde_json::from_str(json).unwrap();
        let BlockKind::Image(img) = &b.kind else { panic!("non è un'immagine") };
        assert_eq!((img.src.as_str(), img.alt.as_str(), img.size), ("Pictures/a.png", "x", ImageSize::Medium));
        assert_eq!(
            serde_json::to_string(&b).unwrap(),
            r#"{"id":"01a19e06-26cd-708d-9cc6-700617cd735b","type":"image","src":"Pictures/a.png","alt":"x"}"#
        );
    }

    /// A complete image block round-trips and rejects unknown fields.
    #[test]
    fn immagine_completa_round_trip() {
        let mut b = Block::new(BlockKind::Image(Image {
            src: "media/ab.jpg".into(),
            alt: "Mappa".into(),
            caption: vec![Segment::text("La "), Segment::text("valle")],
            size: ImageSize::Full,
            width: Some(2400),
            height: Some(1600),
            name: Some("mappa.jpg".into()),
            source: None,
        }));
        b.normalize();
        let json = serde_json::to_string(&b).unwrap();
        assert!(json.contains(r#""type":"image","src":"media/ab.jpg","alt":"Mappa","caption":[{"text":"La valle"}],"size":"full","width":2400"#), "{json}");
        assert_eq!(serde_json::from_str::<Block>(&json).unwrap(), b);
        let bad = json.replace(r#""size":"full""#, r#""size":"full","colore":"rosso""#);
        assert!(serde_json::from_str::<Block>(&bad).is_err());
    }

    /// A known type with an unknown field is rejected.
    #[test]
    fn tipo_noto_con_campo_sconosciuto_rifiutato() {
        let json = r#"{"id":"01a19e06-26cd-708d-9cc6-700617cd735b","type":"paragraph","content":[],"colore":"rosso"}"#;
        assert!(serde_json::from_str::<Block>(json).is_err());
    }

    /// Equal content written differently hashes the same; different content does not.
    #[test]
    fn hash_uguale_per_contenuto_uguale_scritto_in_modo_diverso() {
        let id = crate::new_id();
        let mut a = Block {
            id,
            kind: BlockKind::Paragraph {
                content: vec![Segment::text("il fuoco "), Segment::text("era spento")],
            },
        };
        let mut b =
            Block { id, kind: BlockKind::Paragraph { content: vec![Segment::text("il fuoco era spento")] } };
        a.normalize();
        b.normalize();
        assert_eq!(a.hash(), b.hash());
        let mut c = b.clone();
        if let BlockKind::Paragraph { content } = &mut c.kind {
            content.push(Segment::text("."));
        }
        assert_ne!(b.hash(), c.hash());
    }
}
