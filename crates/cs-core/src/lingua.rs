//! The language of an element (`docs/lingua.md`): the `lingua` field, which every element
//! can have even if its type does not declare it (like «Quando»). It applies to the element
//! and to its descendants, until one of them sets another: an Italian book with an English
//! chapter. It serves the editor (spell checking, hyphenation) and the exports (file
//! language, hyphenation, quotes, the title of the table of contents).
//!
//! The value is a BCP 47 language tag (`it`, `en`, `en-GB`, `pt-BR`). Writing the field also
//! accepts the names («inglese», «English», «français»).

use cs_model::{Object, Uuid};
use serde_json::Value;

use crate::{lock, Core, CoreError, Result};

/// The language field.
pub const OBJECT_LANG_FIELD: &str = "lingua";

/// The languages proposed in the panel: tag, Italian name, native name.
pub const LANGUAGES: &[(&str, &str, &str)] = &[
    ("it", "Italiano", "Italiano"),
    ("en", "Inglese", "English"),
    ("en-GB", "Inglese (Regno Unito)", "English (UK)"),
    ("en-US", "Inglese (Stati Uniti)", "English (US)"),
    ("fr", "Francese", "Français"),
    ("de", "Tedesco", "Deutsch"),
    ("es", "Spagnolo", "Español"),
    ("pt", "Portoghese", "Português"),
    ("pt-BR", "Portoghese (Brasile)", "Português (Brasil)"),
    ("nl", "Olandese", "Nederlands"),
    ("ca", "Catalano", "Català"),
    ("la", "Latino", "Latina"),
    ("el", "Greco", "Ελληνικά"),
    ("ru", "Russo", "Русский"),
    ("pl", "Polacco", "Polski"),
    ("sv", "Svedese", "Svenska"),
    ("da", "Danese", "Dansk"),
    ("no", "Norvegese", "Norsk"),
    ("fi", "Finlandese", "Suomi"),
    ("cs", "Ceco", "Čeština"),
    ("hu", "Ungherese", "Magyar"),
    ("ro", "Rumeno", "Română"),
    ("sl", "Sloveno", "Slovenščina"),
    ("hr", "Croato", "Hrvatski"),
    ("tr", "Turco", "Türkçe"),
    ("ja", "Giapponese", "日本語"),
    ("zh", "Cinese", "中文"),
    ("ar", "Arabo", "العربية"),
    ("he", "Ebraico", "עברית"),
    ("lld", "Ladino", "Ladin"),
    ("fur", "Friulano", "Furlan"),
    ("sc", "Sardo", "Sardu"),
];

/// The name of a language in the interface language: the Italian name in Italian, the native
/// name in the others (or the tag, if not listed).
///
/// Matches the tag case-insensitively, also against the language part alone (so `en-AU`
/// shows "English (en-AU)"); unknown tags are returned as-is.
pub fn language_name(tag: &str) -> String {
    let italian = cs_i18n::current() == "it";
    let name = |(_, it, native): &(&str, &str, &str)| if italian { (*it).to_owned() } else { (*native).to_owned() };
    LANGUAGES
        .iter()
        .find(|(t, _, _)| t.eq_ignore_ascii_case(tag))
        .map(name)
        .or_else(|| {
            let base = tag.split('-').next()?;
            LANGUAGES.iter().find(|(t, _, _)| t.eq_ignore_ascii_case(base)).map(|l| format!("{} ({tag})", name(l)))
        })
        .unwrap_or_else(|| tag.to_owned())
}

/// A canonical language tag from a tag (`en_gb`, `EN-gb`) or a name («inglese», «English»).
/// `None` if it is not a language.
///
/// First matches the list of known languages (by tag, Italian name or native name,
/// case-insensitive); otherwise parses a simple BCP 47 tag: a 2–3 letter language component,
/// then optionally a 4-letter script and/or a 2-letter or 3-digit region, normalized in
/// lowercase/Titlecase/UPPERCASE as the standard requires.
pub fn normalize_language(input: &str) -> Option<String> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    let low = s.to_lowercase();
    if let Some((t, _, _)) = LANGUAGES.iter().find(|(t, it, native)| t.eq_ignore_ascii_case(s) || it.to_lowercase() == low || native.to_lowercase() == low) {
        return Some((*t).to_owned());
    }
    // Un'etichetta BCP 47 semplice: lingua (2-3 lettere), poi scrittura (4) o regione (2 lettere
    // o 3 cifre).
    let parts: Vec<&str> = s.split(['-', '_']).collect();
    let lang = parts[0];
    if !(2..=3).contains(&lang.len()) || !lang.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let mut out = lang.to_ascii_lowercase();
    for p in &parts[1..] {
        if p.len() == 4 && p.chars().all(|c| c.is_ascii_alphabetic()) {
            let mut c = p.chars();
            let first = c.next()?.to_ascii_uppercase();
            out.push('-');
            out.push(first);
            out.push_str(&c.as_str().to_ascii_lowercase());
        } else if (p.len() == 2 && p.chars().all(|c| c.is_ascii_alphabetic())) || (p.len() == 3 && p.chars().all(|c| c.is_ascii_digit())) {
            out.push('-');
            out.push_str(&p.to_ascii_uppercase());
        } else {
            return None;
        }
    }
    Some(out)
}

/// The language written in an element (not the inherited one).
pub fn own_language(o: &Object) -> Option<String> {
    o.fields.get(OBJECT_LANG_FIELD).and_then(Value::as_str).and_then(normalize_language)
}

/// The value to save for the language field: the canonical tag, or nothing (inherited).
///
/// `None`/`null`/empty strings mean "no own language". Fails with `Invalid` when the value
/// is a string that is not a language, or is not a string at all.
pub(crate) fn normalize_field(value: Option<Value>) -> Result<Option<Value>> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(Value::String(s)) => normalize_language(&s)
            .map(|t| Some(Value::from(t)))
            .ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-non-lingua-esempio-it-en", v0 = s.trim()))),
        Some(_) => Err(CoreError::Invalid(cs_i18n::tr!("core-lingua-testo-esempio-it-en"))),
    }
}

/// The language of an element: its own, or that of the first ancestor that has one.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Language {
    /// The canonical BCP 47 tag.
    pub tag: String,
    /// The element it comes from (itself when it is its own).
    pub from: Uuid,
}

impl Core {
    /// The language of an element, climbing up to its ancestors; `None` if none has one.
    ///
    /// Walks the ancestor chain (at most 64 levels, as a guard against cycles) and returns
    /// the first language found together with the element that declares it. Returns `None`
    /// for a missing object; other load errors are propagated.
    pub fn language_of(&self, space: Uuid, id: Uuid) -> Result<Option<Language>> {
        let mut current = Some(id);
        let mut seen = 0;
        while let Some(at) = current {
            seen += 1;
            if seen > 64 {
                break;
            }
            let o = match self.load(space, at) {
                Ok(o) => o,
                Err(CoreError::NotFound(_)) => return Ok(None),
                Err(e) => return Err(e),
            };
            if let Some(tag) = own_language(&o) {
                return Ok(Some(Language { tag, from: at }));
            }
            current = lock(&self.index).parent_of(at)?;
        }
        Ok(None)
    }
}
