//! Bookmarks: points of a document that the writer wants to find again (docs/segnalibri.md).
//!
//! They live in the text, so they follow edits, copies and synchronization:
//!
//! - on a word (or a piece of text): a mark on the text,
//!   `{"type": "segnalibro", "id": "…", "colore": "verde", "titolo": "…"}`;
//! - on a point (the cursor position): a segment with the same shape, without text.
//!
//! The title is optional. The exports, the search and the counts ignore them (they are a mark
//! and a segment they do not know).

use serde::Serialize;
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::{Mark, Object, Segment};

/// The `type` value of the bookmark mark and segment.
pub const BOOKMARK_TYPE: &str = "segnalibro";

/// The bookmark colors, in the order they are assigned.
pub const BOOKMARK_COLORS: &[&str] = &["giallo", "verde", "azzurro", "viola", "rosa", "arancio"];

/// A bookmark of the document: a marked piece of text or a cursor point.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Bookmark {
    /// The bookmark's own id.
    pub id: String,
    /// The block (or cell, or list item) where it stays.
    pub block: Uuid,
    /// The display title, when there is one.
    pub title: String,
    /// The color key (one of [`BOOKMARK_COLORS`]).
    pub color: String,
    /// `true` for a point (no text), `false` for a piece of text.
    pub point: bool,
    /// The marked text, or for a point some words before and after.
    pub text: String,
}

impl Bookmark {
    /// The color to show: the stored one when it is one of the known colors, otherwise the
    /// first.
    pub fn color_key(&self) -> &str {
        BOOKMARK_COLORS.iter().find(|c| **c == self.color).copied().unwrap_or(BOOKMARK_COLORS[0])
    }
}

/// The bookmark attributes (id, title, color) when `v` is a bookmark mark or segment (its
/// `type` is [`BOOKMARK_TYPE`] and it has a non-empty id); `None` otherwise.
fn attrs(v: &Map<String, Value>) -> Option<(String, String, String)> {
    if v.get("type").and_then(Value::as_str) != Some(BOOKMARK_TYPE) {
        return None;
    }
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
    let id = s("id");
    (!id.is_empty()).then(|| (id, s("titolo"), s("colore")))
}

/// The bookmark attributes among the marks of a text segment, if any mark carries them.
fn mark_attrs(marks: &[Mark]) -> Option<(String, String, String)> {
    marks.iter().find_map(|m| match m {
        Mark::Other(Value::Object(v)) => attrs(v),
        _ => None,
    })
}

/// The last `n` words of `s`, prefixed with an ellipsis when words were cut.
fn tail_words(s: &str, n: usize) -> String {
    let words: Vec<&str> = s.split_whitespace().collect();
    let start = words.len().saturating_sub(n);
    let mut out = words[start..].join(" ");
    if start > 0 {
        out.insert(0, '…');
    }
    out
}

/// The first `n` words of `s`, suffixed with an ellipsis when words were cut.
fn head_words(s: &str, n: usize) -> String {
    let words: Vec<&str> = s.split_whitespace().collect();
    let mut out = words[..words.len().min(n)].join(" ");
    if words.len() > n {
        out.push('…');
    }
    out
}

/// Collects the bookmarks of an inline content in text order: a point bookmark gets the four
/// words before and after it (joined with `⚑`), a text bookmark joins the consecutive
/// segments carrying the same bookmark.
fn in_content(block: Uuid, content: &[Segment], out: &mut Vec<Bookmark>) {
    let text_of = |segs: &[Segment]| crate::plain_text(segs);
    let mut i = 0;
    while i < content.len() {
        match &content[i] {
            Segment::Other(v) => {
                if let Some((id, title, color)) = attrs(v) {
                    let before = tail_words(&text_of(&content[..i]), 4);
                    let after = head_words(&text_of(&content[i + 1..]), 4);
                    let text = match (before.is_empty(), after.is_empty()) {
                        (true, true) => String::new(),
                        _ => format!("{before} ⚑ {after}").trim().to_owned(),
                    };
                    out.push(Bookmark { id, block, title, color, point: true, text });
                }
                i += 1;
            }
            Segment::Text(t) => {
                if let Some((id, title, color)) = mark_attrs(&t.marks) {
                    // I segmenti di fila con lo stesso segnalibro (con altri mark diversi).
                    let mut text = t.text.clone();
                    let mut j = i + 1;
                    while let Some(Segment::Text(n)) = content.get(j) {
                        match mark_attrs(&n.marks) {
                            Some((nid, ..)) if nid == id => {
                                text.push_str(&n.text);
                                j += 1;
                            }
                            _ => break,
                        }
                    }
                    out.push(Bookmark { id, block, title, color, point: false, text });
                    i = j;
                } else {
                    i += 1;
                }
            }
            Segment::Ref(_) => i += 1,
        }
    }
}

impl Object {
    /// The bookmarks of the body, in text order, walking every level of the blocks. The same
    /// bookmark split across pieces (a marked text between two paragraphs) appears once, at
    /// its first piece, with the pieces' joined text.
    pub fn bookmarks(&self) -> Vec<Bookmark> {
        let mut out = Vec::new();
        for block in self.body.iter().flatten() {
            block.walk(&mut |id, content| {
                if let Some(c) = content {
                    in_content(id, c, &mut out);
                }
            });
        }
        let mut seen = std::collections::HashSet::new();
        let mut merged: Vec<Bookmark> = Vec::with_capacity(out.len());
        for b in out {
            if seen.insert(b.id.clone()) {
                merged.push(b);
            } else if let Some(first) = merged.iter_mut().find(|m| m.id == b.id) {
                if !first.point && !b.point {
                    first.text.push(' ');
                    first.text.push_str(&b.text);
                }
            }
        }
        merged
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Block;
    use serde_json::json;

    /// A bookmark `Mark` with the given id, color and title.
    fn mark(id: &str, colore: &str, titolo: &str) -> Mark {
        Mark::Other(json!({ "type": "segnalibro", "id": id, "colore": colore, "titolo": titolo }))
    }

    /// Bookmarks on marked words and on cursor points are found in text order, with
    /// surrounding words for points and the first color for unknown ones.
    #[test]
    fn segnalibri_su_parole_e_punti() {
        let point: Map<String, Value> =
            serde_json::from_value(json!({ "type": "segnalibro", "id": "p1", "colore": "verde" })).unwrap();
        let par = Block::paragraph(vec![
            Segment::text("Il ghiaione si mosse "),
            Segment::marked("di", vec![mark("m1", "rosa", "La frana")]),
            Segment::marked(" notte", vec![mark("m1", "rosa", "La frana"), Mark::Em]),
            Segment::text(", senza rumore. Poi "),
            Segment::Other(point),
            Segment::text("tutti uscirono dal rifugio."),
        ]);
        let mut o = Object::new("capitolo");
        o.body = Some(vec![par.clone()]);
        let b = o.bookmarks();
        assert_eq!(b.len(), 2);
        assert_eq!((b[0].id.as_str(), b[0].title.as_str(), b[0].color_key(), b[0].point), ("m1", "La frana", "rosa", false));
        assert_eq!(b[0].text, "di notte");
        assert_eq!(b[0].block, par.id);
        assert_eq!((b[1].id.as_str(), b[1].title.as_str(), b[1].point), ("p1", "", true));
        assert_eq!(b[1].text, "…notte, senza rumore. Poi ⚑ tutti uscirono dal rifugio.");
        // Un colore sconosciuto si mostra con il primo.
        let mut strano = b[0].clone();
        strano.color = "fucsia".into();
        assert_eq!(strano.color_key(), "giallo");
    }
}
