//! The words of a text to check.
//!
//! A word is a sequence of letters (with the combining marks that follow them), which may
//! contain apostrophes and hyphens between two letters («l'albero», «ben-essere») and end
//! with an apostrophe («po'»). Not checked:
//!
//! - words glued to digits («3D», «h24»);
//! - web and mail addresses (a piece of text without spaces with `://`, `www.` or `@`);
//! - all-uppercase acronyms («ONU», «RAI», also «l'ONU»), as word processors do.
//!
//! The positions are in UTF-16 units, as JavaScript counts them in the browser.

/// A word of a text, with its positions (UTF-16, `end` excluded).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    /// The UTF-16 index of the first character.
    pub start: usize,
    /// The UTF-16 index just after the last character (excluded).
    pub end: usize,
    /// The word's text, with any internal apostrophes and hyphens.
    pub text: String,
}

/// The apostrophes found in texts: `'`, `’` (typographic), `ʼ`.
pub fn is_apostrophe(c: char) -> bool {
    matches!(c, '\'' | '’' | 'ʼ')
}

/// Whether `c` is a letter or a combining mark.
fn is_letter(c: char) -> bool {
    c.is_alphabetic() || is_mark(c)
}

/// Combining diacritic marks (accents written separately).
fn is_mark(c: char) -> bool {
    matches!(c, '\u{0300}'..='\u{036F}' | '\u{1AB0}'..='\u{1AFF}' | '\u{1DC0}'..='\u{1DFF}' | '\u{20D0}'..='\u{20FF}')
}

/// The words of `text` to check, with their UTF-16 positions (`end` excluded).
///
/// Skips words attached to digits, all-uppercase acronyms (looking at the letters after the
/// last apostrophe) and the chunks that look like URLs or addresses. The positions follow
/// the UTF-16 encoding, as in JavaScript.
pub fn words(text: &str) -> Vec<Word> {
    let chars: Vec<char> = text.chars().collect();
    // Le posizioni UTF-16 di ogni carattere (più la fine).
    let mut pos = Vec::with_capacity(chars.len() + 1);
    let mut p = 0;
    for c in &chars {
        pos.push(p);
        p += c.len_utf16();
    }
    pos.push(p);
    // I pezzi senza spazi che sono indirizzi: le parole lì dentro non si controllano.
    let mut skip = vec![false; chars.len()];
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && !chars[i].is_whitespace() {
            i += 1;
        }
        let chunk: String = chars[start..i].iter().collect::<String>().to_lowercase();
        if chunk.contains("://") || chunk.contains("www.") || chunk.contains('@') {
            skip[start..i].iter_mut().for_each(|s| *s = true);
        }
    }

    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !is_letter(chars[i]) || is_mark(chars[i]) {
            i += 1;
            continue;
        }
        let start = i;
        let mut end = i + 1;
        loop {
            while end < chars.len() && is_letter(chars[end]) {
                end += 1;
            }
            // Un apostrofo o un trattino tra due lettere resta nella parola.
            if end + 1 < chars.len() && (is_apostrophe(chars[end]) || chars[end] == '-') && is_letter(chars[end + 1]) && !is_mark(chars[end + 1]) {
                end += 1;
                continue;
            }
            break;
        }
        // Un apostrofo in fondo («po'»): nella parola, se dopo non c'è una lettera.
        if end < chars.len() && is_apostrophe(chars[end]) && chars.get(end + 1).is_none_or(|c| !is_letter(*c)) {
            end += 1;
        }
        let near_digit = (start > 0 && chars[start - 1].is_numeric()) || chars.get(end).is_some_and(|c| c.is_numeric());
        let text: String = chars[start..end].iter().collect();
        // Sigla: le lettere dopo l'ultimo apostrofo («l'ONU») tutte maiuscole.
        let tail = text.rsplit(is_apostrophe).find(|t| !t.is_empty()).unwrap_or(&text);
        let letters: Vec<char> = tail.chars().filter(|c| c.is_alphabetic()).collect();
        let acronym = letters.len() > 1 && letters.iter().all(|c| c.is_uppercase());
        if !near_digit && !acronym && !skip[start] {
            out.push(Word { start: pos[start], end: pos[end], text });
        }
        i = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The word texts of `s` (test helper).
    fn texts(s: &str) -> Vec<String> {
        words(s).into_iter().map(|w| w.text).collect()
    }

    /// Words split correctly across apostrophes, hyphens, digits-adjacent text, URLs,
    /// acronyms and combining marks.
    #[test]
    fn parole_di_un_testo() {
        assert_eq!(texts("Il ghiaione si mosse, di notte."), ["Il", "ghiaione", "si", "mosse", "di", "notte"]);
        assert_eq!(texts("l'albero e dell’erba, un po' di più"), ["l'albero", "e", "dell’erba", "un", "po'", "di", "più"]);
        assert_eq!(texts("«'Sera' disse» ben-essere -- poi"), ["Sera'", "disse", "ben-essere", "poi"]);
        assert_eq!(texts("3D h24 l'ONU e la RAI, 2024a ok"), ["e", "la", "ok"]);
        assert_eq!(texts("vedi https://esempio.it/pagina e anna@posta.it o www.sito.it qui"), ["vedi", "e", "o", "qui"]);
        assert_eq!(texts("città perché È"), ["città", "perché", "È"]);
        // Accento scritto a parte (e + ◌̀).
        assert_eq!(texts("perche\u{0300} si"), ["perche\u{0300}", "si"]);
    }

    /// Positions are counted in UTF-16 units, as JavaScript does in the browser.
    #[test]
    fn posizioni_in_utf16() {
        // «𝒜» vale due unità UTF-16, come in JavaScript.
        let w = words("𝒜 tè e\u{FFFC}poi");
        assert_eq!(w.iter().map(|w| (w.start, w.end)).collect::<Vec<_>>(), [(0, 2), (3, 5), (6, 7), (8, 11)]);
        assert_eq!(w[0].text, "𝒜");
    }
}
