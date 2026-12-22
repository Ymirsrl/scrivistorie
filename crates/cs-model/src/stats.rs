//! Conteggi del testo di un oggetto: caratteri con e senza spazi, parole.
//!
//! Si calcolano sul testo del corpo (paragrafi, titoli, voci di elenco, citazioni, celle delle tabelle, didascalie
//! delle immagini; un riferimento conta con il suo testo), non sul titolo né sui campi. Ogni
//! scrittura li ricalcola (si veda `Object::normalize`), così nel file sono sempre giusti.
//!
//! - **Caratteri con spazi**: i caratteri Unicode del testo, spazi compresi; tra un blocco e
//!   l'altro non si aggiunge niente (come in Word e LibreOffice, che non contano gli a capo).
//! - **Caratteri senza spazi**: gli stessi, senza spazi, tabulazioni e a capo.
//! - **Parole**: le sequenze separate da spazi che contengono almeno una lettera o una cifra
//!   ("dell'anima" è una parola; un trattino lungo o "* * *" da soli non sono parole).

use serde::{Deserialize, Serialize};

use crate::block::Block;
use crate::inline::plain_text;

/// Counts of a text, written in the file as `"stats": {"chars": …, "chars_no_spaces": …, "words": …}`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextStats {
    /// Characters, spaces included.
    pub chars: u64,
    /// Characters, spaces excluded (tabs and newlines too).
    pub chars_no_spaces: u64,
    /// Words.
    pub words: u64,
}

impl TextStats {
    /// The counts of a text.
    pub fn of_text(text: &str) -> TextStats {
        let mut s = TextStats::default();
        s.add_text(text);
        s
    }

    /// Adds the counts of a text to this one.
    fn add_text(&mut self, text: &str) {
        for c in text.chars() {
            self.chars += 1;
            if !c.is_whitespace() {
                self.chars_no_spaces += 1;
            }
        }
        self.words += text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count() as u64;
    }

    /// The counts of a body (paragraphs, headings, list items, quotes, table cells, captions;
    /// a reference counts with its text).
    ///
    /// Walks every block of the body and adds the counts of the plain text of each content
    /// (a reference with the text it displays, an image with its caption). The title and the
    /// fields are not counted. See the module documentation for the exact definition of the
    /// three counters. Returns a fresh [`TextStats`] and is infallible.
    pub fn of_body(body: &[Block]) -> TextStats {
        let mut s = TextStats::default();
        for b in body {
            b.walk(&mut |_, content| {
                if let Some(c) = content {
                    s.add_text(&plain_text(c));
                }
            });
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::BlockKind;
    use crate::inline::{RefDisplay, RefSegment, Segment};
    use crate::{Image, Mark};

    /// Texts and bodies count characters (with and without spaces) and words as expected.
    #[test]
    fn conteggi() {
        assert_eq!(TextStats::of_text("Dell'anima, non  so."), TextStats { chars: 20, chars_no_spaces: 17, words: 3 });
        assert_eq!(TextStats::of_text("— * * * —").words, 0);
        assert_eq!(TextStats::of_text("perché è così").chars, 13, "le lettere accentate sono un carattere");
        let body = vec![
            Block::heading(1, vec![Segment::text("Il rifugio")]),
            Block::paragraph(vec![
                Segment::text("Quando "),
                Segment::Ref(RefSegment { target: crate::new_id(), anchor: "Anna".into(), display: RefDisplay::Static }),
                Segment::marked(" entrò.", vec![Mark::Em]),
            ]),
            Block::new(BlockKind::SceneBreak),
            Block::new(BlockKind::Image(Image { src: "media/x.png".into(), alt: "non conta".into(), caption: vec![Segment::text("La valle")], ..Default::default() })),
        ];
        // "Il rifugio" (10) + "Quando Anna entrò." (18) + "La valle" (8).
        assert_eq!(TextStats::of_body(&body), TextStats { chars: 36, chars_no_spaces: 32, words: 7 });
    }
}
