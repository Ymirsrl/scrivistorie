//! Inline content of a block: a flat list of segments.
//!
//! A segment is text with a set of marks, or an atomic reference to an
//! object or to a block. Overlapping formatting does not create nesting:
//! `"spento"` in bold and italic is a single segment with two marks.
//! [`normalize_inline`] brings any inline content to its canonical form:
//! NFC text, sorted and deduplicated marks, no empty segments and adjacent
//! text merged when it shares the same marks.

use std::cmp::Ordering;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

/// Formatting applied to a text segment.
///
/// On disk the simple marks are strings (`"strong"`), the ones with attributes are objects
/// (`{"type":"link","href":"…"}`). An unknown mark, written by a newer version, is preserved
/// as it is in [`Mark::Other`]. Marks order canonically by name (see [`Mark::sort_key`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mark {
    /// Bold.
    Strong,
    /// Emphasis (italic).
    Em,
    /// Underline.
    Underline,
    /// Strikethrough.
    Strike,
    /// Inline code (monospace).
    Code,
    /// Superscript.
    Superscript,
    /// Subscript.
    Subscript,
    /// Highlighted text.
    Highlight,
    /// A hyperlink to `href`.
    Link { href: String },
    /// An unknown mark, preserved verbatim (for example one written by a newer version).
    Other(Value),
}

impl Mark {
    /// The mark's name as it appears in JSON (`"strong"`, `"em"`, `"link"`, …), and its first
    /// sort key. Unknown string marks report their own text; unknown object marks their
    /// `type` (or `""` when there is none).
    pub fn name(&self) -> &str {
        match self {
            Mark::Strong => "strong",
            Mark::Em => "em",
            Mark::Underline => "underline",
            Mark::Strike => "strike",
            Mark::Code => "code",
            Mark::Superscript => "sup",
            Mark::Subscript => "sub",
            Mark::Highlight => "highlight",
            Mark::Link { .. } => "link",
            Mark::Other(Value::String(s)) => s,
            Mark::Other(Value::Object(m)) => m.get("type").and_then(Value::as_str).unwrap_or(""),
            Mark::Other(_) => "",
        }
    }

    /// The JSON value of the mark: a string for simple marks (`"strong"`), an object with
    /// `type` and `href` for a link, and the original value for unknown marks.
    fn to_value(&self) -> Value {
        match self {
            Mark::Link { href } => {
                let mut m = Map::new();
                m.insert("type".into(), Value::String("link".into()));
                m.insert("href".into(), Value::String(href.clone()));
                Value::Object(m)
            }
            Mark::Other(v) => v.clone(),
            simple => Value::String(simple.name().to_owned()),
        }
    }

    /// Parses a mark from its JSON value: the known simple names map to the corresponding
    /// variants, an object with just `type: "link"` and `href` becomes [`Mark::Link`], and any
    /// other string, object or value is kept verbatim as [`Mark::Other`].
    fn from_value(v: Value) -> Mark {
        match &v {
            Value::String(s) => match s.as_str() {
                "strong" => Mark::Strong,
                "em" => Mark::Em,
                "underline" => Mark::Underline,
                "strike" => Mark::Strike,
                "code" => Mark::Code,
                "sup" => Mark::Superscript,
                "sub" => Mark::Subscript,
                "highlight" => Mark::Highlight,
                _ => Mark::Other(v),
            },
            Value::Object(m) => {
                let is_link = m.get("type").and_then(Value::as_str) == Some("link") && m.len() == 2;
                match (is_link, m.get("href").and_then(Value::as_str)) {
                    (true, Some(href)) => Mark::Link { href: href.to_owned() },
                    _ => Mark::Other(v),
                }
            }
            _ => Mark::Other(v),
        }
    }

    /// The canonical sort key of the mark: its name, then the compact JSON of its value, so
    /// that marks with attributes (links, other marks) order deterministically after their
    /// names.
    fn sort_key(&self) -> (String, String) {
        let json = serde_json::to_string(&self.to_value()).unwrap_or_default();
        (self.name().to_owned(), json)
    }
}

/// Orders marks by their canonical sort key (name, then compact JSON), so that equal marks
/// are adjacent and the normalization can deduplicate them.
impl Ord for Mark {
    /// Compares two marks by their canonical sort key.
    fn cmp(&self, other: &Self) -> Ordering {
        self.sort_key().cmp(&other.sort_key())
    }
}

/// Partial ordering derived from the total order on marks (always `Some`).
impl PartialOrd for Mark {
    /// Compares two marks, delegating to their total order.
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Serializes a mark as its JSON value, keeping the format used on disk.
impl Serialize for Mark {
    /// Serializes the mark's JSON value into `s`.
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.to_value().serialize(s)
    }
}

/// Deserializes a mark from its JSON value, keeping unknown marks as-is.
impl<'de> Deserialize<'de> for Mark {
    /// Deserializes the value into a `Mark`, keeping unknown forms as [`Mark::Other`].
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Mark::from_value(Value::deserialize(d)?))
    }
}

/// Text with the set of marks that apply to the whole segment. On disk it is an object with
/// `text` and (when not empty) `marks`; unknown fields are refused at deserialization.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextSegment {
    /// The text of the segment.
    pub text: String,
    /// The marks applying to the whole text, in no particular order (normalization sorts them).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<Mark>,
}

/// How the anchor of a reference is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RefDisplay {
    /// The text stays as written.
    #[default]
    Static,
    /// The text follows the title of the target.
    Dynamic,
}

/// An atomic reference to an object or to a block.
///
/// It has no marks, never merges with the nearby text and cannot be split.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefSegment {
    /// The id of the referenced object or block.
    #[serde(rename = "ref")]
    pub target: Uuid,
    /// The anchor text (what is shown, and where a comment or note attaches).
    pub anchor: String,
    /// How the anchor is displayed ([`RefDisplay::Static`] by default).
    #[serde(default)]
    pub display: RefDisplay,
}

/// A segment of the inline content: a reference, a text run, or an unknown segment preserved
/// without modification.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Segment {
    /// An atomic reference to an object or block.
    Ref(RefSegment),
    /// A text run with its marks.
    Text(TextSegment),
    /// A segment of an unknown type, preserved without changes (e.g. written by a newer
    /// version).
    Other(Map<String, Value>),
}

impl Segment {
    /// A text segment without marks.
    pub fn text(text: impl Into<String>) -> Self {
        Segment::Text(TextSegment { text: text.into(), marks: Vec::new() })
    }

    /// A text segment with the given marks.
    pub fn marked(text: impl Into<String>, marks: Vec<Mark>) -> Self {
        Segment::Text(TextSegment { text: text.into(), marks })
    }

    /// A reference with a static anchor.
    pub fn reference(target: Uuid, anchor: impl Into<String>) -> Self {
        Segment::Ref(RefSegment { target, anchor: anchor.into(), display: RefDisplay::Static })
    }

    /// Length in Unicode code points; a reference or an unknown segment counts as 1. This is
    /// the unit used by the comment and suggestion offsets.
    pub fn len(&self) -> usize {
        match self {
            Segment::Text(t) => t.text.chars().count(),
            Segment::Ref(_) | Segment::Other(_) => 1,
        }
    }

    /// `true` for an empty text segment (references and unknown segments are never empty).
    pub fn is_empty(&self) -> bool {
        matches!(self, Segment::Text(t) if t.text.is_empty())
    }
}

/// Length of the inline content, in the unit used by comment and suggestion offsets — the
/// sum of the [`Segment::len`] of each segment.
pub fn inline_len(content: &[Segment]) -> usize {
    content.iter().map(Segment::len).sum()
}

/// Plain text of the inline content: the segments' text and the references' anchors (unknown
/// segments contribute nothing). Used for search, comments and the exports that need raw text.
pub fn plain_text(content: &[Segment]) -> String {
    let mut out = String::new();
    for seg in content {
        match seg {
            Segment::Text(t) => out.push_str(&t.text),
            Segment::Ref(r) => out.push_str(&r.anchor),
            Segment::Other(_) => {}
        }
    }
    out
}

/// Applies the canonical normalization rules to the inline content, returning a new vec:
///
/// 1. text and anchors in Unicode NFC;
/// 2. marks sorted and without duplicates;
/// 3. no empty text segments;
/// 4. adjacent text segments with the same set of marks merged;
/// 5. references and unknown segments left intact and never merged.
///
/// The result is the canonical form on disk and of the exports: equal contents compare equal
/// and serialize identically regardless of how they were authored.
pub fn normalize_inline(content: Vec<Segment>) -> Vec<Segment> {
    let mut out: Vec<Segment> = Vec::with_capacity(content.len());
    for seg in content {
        match seg {
            Segment::Text(mut t) => {
                t.text = t.text.nfc().collect();
                if t.text.is_empty() {
                    continue;
                }
                t.marks.sort();
                t.marks.dedup();
                if let Some(Segment::Text(prev)) = out.last_mut() {
                    if prev.marks == t.marks {
                        prev.text.push_str(&t.text);
                        continue;
                    }
                }
                out.push(Segment::Text(t));
            }
            Segment::Ref(mut r) => {
                r.anchor = r.anchor.nfc().collect();
                out.push(Segment::Ref(r));
            }
            other @ Segment::Other(_) => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Adjacent text segments with the same marks are merged into one, with normalized marks.
    #[test]
    fn unisce_testo_adiacente_con_gli_stessi_mark() {
        let out = normalize_inline(vec![
            Segment::text("il fuoco "),
            Segment::text("era "),
            Segment::marked("già ", vec![Mark::Strong]),
            Segment::marked("spento", vec![Mark::Strong, Mark::Em]),
        ]);
        assert_eq!(
            out,
            vec![
                Segment::text("il fuoco era "),
                Segment::marked("già ", vec![Mark::Strong]),
                Segment::marked("spento", vec![Mark::Em, Mark::Strong]),
            ]
        );
    }

    /// Marks are sorted by their canonical key and duplicates are removed by normalization.
    #[test]
    fn ordina_e_deduplica_i_mark() {
        let out = normalize_inline(vec![Segment::marked("x", vec![Mark::Strong, Mark::Em, Mark::Strong])]);
        assert_eq!(out, vec![Segment::marked("x", vec![Mark::Em, Mark::Strong])]);
    }

    /// Empty segments are dropped, and the merging of the neighbours happens across them.
    #[test]
    fn toglie_i_segmenti_vuoti_e_unisce_attraverso_di_essi() {
        let out = normalize_inline(vec![Segment::text("a"), Segment::text(""), Segment::text("b")]);
        assert_eq!(out, vec![Segment::text("ab")]);
    }

    /// References (and unknown segments) are never merged with adjacent text.
    #[test]
    fn non_unisce_i_riferimenti() {
        let id = Uuid::now_v7();
        let out = normalize_inline(vec![
            Segment::text("Quando "),
            Segment::reference(id, "Anna"),
            Segment::text(" entrò"),
        ]);
        assert_eq!(out.len(), 3);
        assert_eq!(inline_len(&out), 7 + 1 + 6);
    }

    /// Text is normalized to NFC (composed form), e.g. decomposed `e` + combining accent
    /// becomes precomposed `è`.
    #[test]
    fn porta_il_testo_in_nfc() {
        // "è" come "e" + accento grave combinante
        let out = normalize_inline(vec![Segment::text("e\u{0300}")]);
        assert_eq!(out, vec![Segment::text("\u{00e8}")]);
    }

    /// Unknown marks are preserved verbatim and sorted with the known ones.
    #[test]
    fn mark_sconosciuti_conservati_e_ordinati() {
        let json = r#"[{"text":"x","marks":["strong",{"type":"comment","id":"c1"},"em","blink"]}]"#;
        let segs: Vec<Segment> = serde_json::from_str(json).unwrap();
        let out = normalize_inline(segs);
        let back = serde_json::to_string(&out).unwrap();
        assert_eq!(back, r#"[{"text":"x","marks":["blink",{"id":"c1","type":"comment"},"em","strong"]}]"#);
    }

    /// A link mark is written and read back as an object with `type` and `href`.
    #[test]
    fn link_come_oggetto() {
        let json = r#"[{"text":"sito","marks":[{"type":"link","href":"https://example.com"}]}]"#;
        let segs: Vec<Segment> = serde_json::from_str(json).unwrap();
        assert!(
            matches!(&segs[0], Segment::Text(t) if t.marks == vec![Mark::Link { href: "https://example.com".into() }])
        );
        assert_eq!(
            serde_json::to_string(&segs).unwrap(),
            r#"[{"text":"sito","marks":[{"href":"https://example.com","type":"link"}]}]"#
        );
    }

    /// An unknown segment survives a JSON round-trip unchanged.
    #[test]
    fn segmento_sconosciuto_conservato() {
        let json = r#"[{"math":"a^2"},{"text":"x"}]"#;
        let segs: Vec<Segment> = serde_json::from_str(json).unwrap();
        assert!(matches!(segs[0], Segment::Other(_)));
        assert_eq!(serde_json::to_string(&segs).unwrap(), json);
    }
}
