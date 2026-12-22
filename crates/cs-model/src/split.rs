//! Dividing a text into pieces at a chosen break (6 dicembre 2026): a heading of one level, or
//! the scene break. Used by «Dividi…» in the app (`cs-core`) and by the import (`cs-import`),
//! so the rules live in one place.

use crate::{plain_text, Block, BlockKind};

/// The block that starts a new piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Marker {
    /// A heading of exactly this level (1–6).
    Heading(u8),
    /// The scene break.
    Scene,
}

impl Marker {
    /// `"titolo:2"` → `Heading(2)` (levels 1–6), `"scena"` → `Scene`; anything else `None`.
    pub fn parse(s: &str) -> Option<Marker> {
        if s == "scena" {
            return Some(Marker::Scene);
        }
        let l: u8 = s.strip_prefix("titolo:")?.parse().ok()?;
        (1..=6).contains(&l).then_some(Marker::Heading(l))
    }

    /// The inverse of [`Marker::parse`].
    pub fn as_str(&self) -> String {
        match self {
            Marker::Heading(l) => format!("titolo:{l}"),
            Marker::Scene => "scena".into(),
        }
    }

    /// Whether `b` is a break of this kind.
    fn matches(&self, b: &Block) -> bool {
        match (self, &b.kind) {
            (Marker::Heading(l), BlockKind::Heading { level, .. }) => level == l,
            (Marker::Scene, BlockKind::SceneBreak) => true,
            _ => false,
        }
    }

    /// The breaks present in the text, with how many there are: headings from level 1 to 6,
    /// then the scene break. Only the top-level blocks count.
    pub fn found(body: &[Block]) -> Vec<(Marker, usize)> {
        (1..=6)
            .map(Marker::Heading)
            .chain([Marker::Scene])
            .map(|m| (m, body.iter().filter(|b| m.matches(b)).count()))
            .filter(|(_, n)| *n > 0)
            .collect()
    }
}

/// One piece: what becomes a child.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    /// The plain text of the heading that starts it (trimmed); `None` for a scene break.
    pub title: Option<String>,
    /// The break block itself: part of the range to delete, not of the child's text.
    pub marker: Block,
    /// The blocks after the break, up to the next one.
    pub blocks: Vec<Block>,
}

/// A text divided at a break.
#[derive(Debug, Clone, PartialEq)]
pub struct Split {
    /// The blocks before the first break: they stay where they are.
    pub before: Vec<Block>,
    /// The pieces, in the order of the text.
    pub pieces: Vec<Piece>,
}

/// Divides the top-level blocks of `body` at every `marker`; `None` when there is none.
///
/// Headings of other levels are not breaks: they stay inside the pieces.
pub fn split_body(body: &[Block], marker: Marker) -> Option<Split> {
    let first = body.iter().position(|b| marker.matches(b))?;
    let mut pieces: Vec<Piece> = Vec::new();
    for b in &body[first..] {
        if marker.matches(b) {
            let title = match &b.kind {
                BlockKind::Heading { content, .. } => Some(plain_text(content).trim().to_owned()),
                _ => None,
            };
            pieces.push(Piece { title, marker: b.clone(), blocks: Vec::new() });
        } else if let Some(last) = pieces.last_mut() {
            last.blocks.push(b.clone());
        }
    }
    Some(Split { before: body[..first].to_vec(), pieces })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Segment;

    fn p(t: &str) -> Block {
        Block::paragraph(vec![Segment::text(t)])
    }
    fn h(l: u8, t: &str) -> Block {
        Block::heading(l, vec![Segment::text(t)])
    }
    fn scene() -> Block {
        Block::new(BlockKind::SceneBreak)
    }

    #[test]
    fn divide_ai_titoli_di_livello_due() {
        let body = vec![p("intro"), h(1, "Parte"), h(2, "Uno"), p("a"), h(3, "sotto"), h(2, "Due"), p("b")];
        let s = split_body(&body, Marker::Heading(2)).unwrap();
        assert_eq!(s.before, body[..2].to_vec());
        assert_eq!(s.pieces.len(), 2);
        assert_eq!(s.pieces[0].title.as_deref(), Some("Uno"));
        assert_eq!(s.pieces[0].marker, body[2]);
        assert_eq!(s.pieces[0].blocks, body[3..5].to_vec());
        assert_eq!(s.pieces[1].title.as_deref(), Some("Due"));
        assert_eq!(s.pieces[1].blocks, body[6..].to_vec());
    }

    #[test]
    fn due_titoli_di_fila_danno_un_pezzo_vuoto() {
        let body = vec![h(2, "A"), h(2, " B "), p("x")];
        let s = split_body(&body, Marker::Heading(2)).unwrap();
        assert!(s.before.is_empty());
        assert_eq!(s.pieces.len(), 2);
        assert!(s.pieces[0].blocks.is_empty());
        assert_eq!(s.pieces[1].title.as_deref(), Some("B"));
        assert_eq!(s.pieces[1].blocks, vec![body[2].clone()]);
    }

    #[test]
    fn nessuno_stacco() {
        assert_eq!(split_body(&[p("x"), h(2, "y")], Marker::Heading(1)), None);
    }

    #[test]
    fn cambio_di_scena() {
        let body = vec![p("a"), scene(), p("b"), scene(), p("c")];
        let s = split_body(&body, Marker::Scene).unwrap();
        assert_eq!(s.before, vec![body[0].clone()]);
        assert_eq!(s.pieces.len(), 2);
        assert!(s.pieces.iter().all(|x| x.title.is_none()));
        assert_eq!(s.pieces[1].blocks, vec![body[4].clone()]);
    }

    #[test]
    fn marcatori_presenti() {
        let body = vec![p("intro"), h(1, "Parte"), h(2, "Uno"), p("a"), h(3, "sotto"), h(2, "Due"), p("b")];
        assert_eq!(Marker::found(&body), vec![(Marker::Heading(1), 1), (Marker::Heading(2), 2), (Marker::Heading(3), 1)]);
        assert_eq!(Marker::found(&[p("a"), scene()]), vec![(Marker::Scene, 1)]);
    }

    #[test]
    fn parse_e_as_str() {
        for s in ["titolo:1", "titolo:6", "scena"] {
            assert_eq!(Marker::parse(s).unwrap().as_str(), s);
        }
        for s in ["titolo:0", "titolo:7", "titolo:", "x", ""] {
            assert_eq!(Marker::parse(s), None, "{s}");
        }
    }
}
