//! The spelling checker of Scrivistorie (docs/ortografia.md).
//!
//! Dictionaries are Hunspell's, the same as LibreOffice's (`<name>.aff` and
//! `<name>.dic`, e.g. `it_IT`), read through [`spellbook`]. They are searched for:
//!
//! 1. in the app's dictionary folder ([`Speller::dir`]), where the app downloads them
//!    from the LibreOffice catalogue ([`LIBREOFFICE`]) or the user puts them;
//! 2. in the system folders where packages install them (`/usr/share/hunspell`…).
//!
//! Dictionaries are not bundled inside the program: LibreOffice's ones have different
//! licences (Italian is GPL 3), so each user gets the dictionaries of their languages.
//!
//! The words each writer adds («Aggiungi al dizionario») live in
//! `<folder>/parole/<user>.txt`, one per line.
//!
//! The crate's entry point is [`Speller`], shared by the whole app and the web layer
//! (it is built once and shared in an `Arc`; the caches are behind mutexes). `cs-web` depends on this crate to power `/api/spell` endpoints.

mod parole;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use uuid::Uuid;

pub use parole::{is_apostrophe, words, Word};

/// A dictionary in LibreOffice's catalogue
/// (<https://github.com/LibreOffice/dictionaries>).
///
/// Compiled-in (static strings), each entry describes where to download the
/// `.aff`/`.dic` pair from the repository.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct LoDict {
    /// The name it is saved (and searched) under: `it_IT`, `de_DE`.
    pub name: &'static str,
    /// The language name, in the language itself.
    pub label: &'static str,
    /// The path in the repository, without `.aff`/`.dic`.
    pub path: &'static str,
}

/// The LibreOffice dictionaries this app knows how to download.
pub const LIBREOFFICE: &[LoDict] = &[
    LoDict { name: "it_IT", label: "Italiano", path: "it_IT/it_IT" },
    LoDict { name: "en_US", label: "English (US)", path: "en/en_US" },
    LoDict { name: "en_GB", label: "English (UK)", path: "en/en_GB" },
    LoDict { name: "en_AU", label: "English (Australia)", path: "en/en_AU" },
    LoDict { name: "en_CA", label: "English (Canada)", path: "en/en_CA" },
    LoDict { name: "fr_FR", label: "Français", path: "fr_FR/dictionaries/fr" },
    LoDict { name: "de_DE", label: "Deutsch (Deutschland)", path: "de/de_DE_frami" },
    LoDict { name: "de_AT", label: "Deutsch (Österreich)", path: "de/de_AT_frami" },
    LoDict { name: "de_CH", label: "Deutsch (Schweiz)", path: "de/de_CH_frami" },
    LoDict { name: "es_ES", label: "Español (España)", path: "es/es_ES" },
    LoDict { name: "es_MX", label: "Español (México)", path: "es/es_MX" },
    LoDict { name: "es_AR", label: "Español (Argentina)", path: "es/es_AR" },
    LoDict { name: "pt_PT", label: "Português (Portugal)", path: "pt_PT/pt_PT" },
    LoDict { name: "pt_BR", label: "Português (Brasil)", path: "pt_BR/pt_BR" },
    LoDict { name: "ca", label: "Català", path: "ca/dictionaries/ca" },
    LoDict { name: "gl_ES", label: "Galego", path: "gl/gl_ES" },
    LoDict { name: "oc_FR", label: "Occitan", path: "oc_FR/oc_FR" },
    LoDict { name: "lij_IT", label: "Ligure", path: "lij_IT/lij_IT" },
    LoDict { name: "nl_NL", label: "Nederlands", path: "nl_NL/nl_NL" },
    LoDict { name: "da_DK", label: "Dansk", path: "da_DK/da_DK" },
    LoDict { name: "sv_SE", label: "Svenska", path: "sv_SE/dictionaries/sv_SE" },
    LoDict { name: "nb_NO", label: "Norsk bokmål", path: "no/nb_NO" },
    LoDict { name: "nn_NO", label: "Norsk nynorsk", path: "no/nn_NO" },
    LoDict { name: "is", label: "Íslenska", path: "is/is" },
    LoDict { name: "pl_PL", label: "Polski", path: "pl_PL/pl_PL" },
    LoDict { name: "cs_CZ", label: "Čeština", path: "cs_CZ/cs_CZ" },
    LoDict { name: "sk_SK", label: "Slovenčina", path: "sk_SK/sk_SK" },
    LoDict { name: "sl_SI", label: "Slovenščina", path: "sl_SI/sl_SI" },
    LoDict { name: "hr_HR", label: "Hrvatski", path: "hr_HR/hr_HR" },
    LoDict { name: "ro_RO", label: "Română", path: "ro/ro_RO" },
    LoDict { name: "hu_HU", label: "Magyar", path: "hu_HU/hu_HU" },
    LoDict { name: "el_GR", label: "Ελληνικά", path: "el_GR/el_GR" },
    LoDict { name: "bg_BG", label: "Български", path: "bg_BG/bg_BG" },
    LoDict { name: "ru_RU", label: "Русский", path: "ru_RU/ru_RU" },
    LoDict { name: "uk_UA", label: "Українська", path: "uk_UA/uk_UA" },
    LoDict { name: "et_EE", label: "Eesti", path: "et_EE/et_EE" },
    LoDict { name: "lt_LT", label: "Lietuvių", path: "lt_LT/lt" },
    LoDict { name: "lv_LV", label: "Latviešu", path: "lv_LV/lv_LV" },
    LoDict { name: "tr_TR", label: "Türkçe", path: "tr_TR/tr_TR" },
    LoDict { name: "eo", label: "Esperanto", path: "eo/eo" },
];

/// The address dictionaries are downloaded from: `<base><path>.aff`, `.dic`.
pub const LIBREOFFICE_BASE: &str = "https://raw.githubusercontent.com/LibreOffice/dictionaries/master/";

/// The regions proposed for a language written without one (dictionaries are named
/// `it_IT`…): used by [`candidates`] to guess the region of a bare language tag.
const REGIONI: &[(&str, &[&str])] = &[
    ("it", &["IT"]),
    ("en", &["US", "GB"]),
    ("fr", &["FR"]),
    ("de", &["DE"]),
    ("es", &["ES"]),
    ("pt", &["PT", "BR"]),
    ("nl", &["NL"]),
    ("ca", &["ES"]),
    ("gl", &["ES"]),
    ("oc", &["FR"]),
    ("lij", &["IT"]),
    ("da", &["DK"]),
    ("sv", &["SE"]),
    ("nb", &["NO"]),
    ("nn", &["NO"]),
    ("no", &["NO"]),
    ("pl", &["PL"]),
    ("cs", &["CZ"]),
    ("sk", &["SK"]),
    ("sl", &["SI"]),
    ("hr", &["HR"]),
    ("ro", &["RO"]),
    ("hu", &["HU"]),
    ("el", &["GR"]),
    ("bg", &["BG"]),
    ("ru", &["RU"]),
    ("uk", &["UA"]),
    ("et", &["EE"]),
    ("lt", &["LT"]),
    ("lv", &["LV"]),
    ("tr", &["TR"]),
    ("fur", &["IT"]),
    ("sc", &["IT"]),
];

/// The dictionary names to look for a language (BCP 47 tag), in order:
/// `en-GB` → `en_GB`, `en`; `it` → `it_IT`, `it`; `en` → `en_US`, `en_GB`, `en`. Empty
/// for an invalid tag.
///
/// A region written in the tag (`en-GB`, `sr-Latn-RS`) comes first, followed by the
/// other regions of the same language (so `en-AU` without a dictionary falls back to
/// `en_US`), then the bare language. A language part of anything but 2–3 ASCII letters
/// returns nothing.
pub fn candidates(tag: &str) -> Vec<String> {
    let parts: Vec<&str> = tag.split(['-', '_']).collect();
    let lang = parts[0].to_ascii_lowercase();
    if !(2..=3).contains(&lang.len()) || !lang.chars().all(|c| c.is_ascii_alphabetic()) {
        return Vec::new();
    }
    // La regione: due lettere o tre cifre, dopo l'eventuale scrittura (`sr-Latn-RS`).
    let region = parts[1..]
        .iter()
        .find(|p| (p.len() == 2 && p.chars().all(|c| c.is_ascii_alphabetic())) || (p.len() == 3 && p.chars().all(|c| c.is_ascii_digit())))
        .map(|r| r.to_ascii_uppercase());
    let mut out = Vec::new();
    match region {
        Some(r) => out.push(format!("{lang}_{r}")),
        None => {
            for r in REGIONI.iter().find(|(l, _)| *l == lang).map_or(&[][..], |(_, r)| *r) {
                out.push(format!("{lang}_{r}"));
            }
        }
    }
    // Con la regione scritta, poi le altre della stessa lingua (en-AU senza dizionario: en_US).
    if let Some((_, rs)) = REGIONI.iter().find(|(l, _)| *l == lang) {
        for r in *rs {
            let n = format!("{lang}_{r}");
            if !out.contains(&n) {
                out.push(n);
            }
        }
    }
    out.push(lang);
    out
}

/// Whether a dictionary name is acceptable: letters, digits, `_` and `-` (no folders),
/// at most 40 characters. Guard used before listing, installing or uninstalling.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 40 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Where a dictionary lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// In the app's folder.
    App,
    /// In a system folder.
    System,
}

/// A dictionary loaded into memory.
///
/// The parsed `spellbook::Dictionary` is private; [`Dict`] only exposes the name and
/// source, so callers treat it as an opaque handle they can share (`Arc<Dict>`).
pub struct Dict {
    /// The dictionary name (`it_IT`…), as found on disk.
    pub name: String,
    /// Where the files were found.
    pub source: Source,
    /// The parsed Hunspell dictionary.
    dict: spellbook::Dictionary,
}

/// Formats the dictionary briefly (name and source) for debugging.
impl std::fmt::Debug for Dict {
    /// Writes the dictionary's name and source.
    ///
    /// Does not print the parsed dictionary contents, which can be large.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Dict").field("name", &self.name).field("source", &self.source).finish()
    }
}

/// A dictionary available on disk (listed, not loaded).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Available {
    /// The dictionary name (`it_IT`…).
    pub name: String,
    /// Where it was found.
    pub source: Source,
}

/// The text of a `.aff` or `.dic` file, in the encoding declared by `SET` in the `.aff`.
///
/// UTF-8 (or an absent/empty declaration) is decoded as UTF-8, stripping a leading
/// BOM; other labels go through `encoding_rs`, with `ISO8859-*` and `microsoft-cp*`
/// names normalized to the labels `encoding_rs` understands. Falls back to Windows-1252
/// for an unknown label, or for an undeclared encoding that is not UTF-8. It never fails:
/// bytes that do not fit the encoding become replacement characters.
fn decode(bytes: &[u8], set: Option<&str>) -> Result<String, String> {
    let label = set.map(|s| s.trim().to_ascii_lowercase()).unwrap_or_default();
    if label.is_empty() || label == "utf-8" || label == "utf8" {
        if let Ok(s) = std::str::from_utf8(bytes) {
            return Ok(s.trim_start_matches('\u{feff}').to_owned());
        }
    }
    // `ISO8859-1` è il nome di Hunspell; encoding_rs vuole `iso-8859-1`.
    let norm = label.replace("iso8859", "iso-8859").replace("microsoft-cp", "windows-");
    let enc = encoding_rs::Encoding::for_label(norm.as_bytes()).unwrap_or(encoding_rs::WINDOWS_1252);
    let (text, _, _) = enc.decode(bytes);
    Ok(text.into_owned())
}

/// The encoding declared in a `.aff` (`SET UTF-8`), if any.
///
/// Only the first 400 lines are examined (the declaration sits at the head of the
/// file) and the keyword must be exactly `SET` followed by the value on the same line.
fn declared_set(aff: &[u8]) -> Option<String> {
    aff.split(|b| *b == b'\n').take(400).find_map(|line| {
        let line = std::str::from_utf8(line).ok()?.trim();
        line.strip_prefix("SET").filter(|r| r.starts_with([' ', '\t'])).map(|r| r.trim().to_owned())
    })
}

/// A dictionary from the bytes of its two files.
///
/// Decodes both files in the encoding declared by the `.aff`, rewrites every `SET` line
/// to `SET UTF-8` (spellbook only reads UTF-8) and hands the result to
/// [`spellbook::Dictionary::new`]. Returns a string error when parsing fails.
fn parse(aff: &[u8], dic: &[u8]) -> Result<spellbook::Dictionary, String> {
    let set = declared_set(aff);
    let aff = decode(aff, set.as_deref())?;
    let dic = decode(dic, set.as_deref())?;
    // Spellbook legge solo UTF-8: la riga SET dice già il vero.
    let aff = aff.lines().map(|l| if l.trim_start().starts_with("SET ") { "SET UTF-8" } else { l }).collect::<Vec<_>>().join("\n");
    spellbook::Dictionary::new(&aff, &dic).map_err(|e| e.to_string())
}

/// The folders where systems install Hunspell dictionaries.
///
/// On macOS: `/Library/Spelling` and `~/Library/Spelling`; on other Unixes the usual
/// `/usr/share/hunspell`, `/usr/share/myspell`, `/usr/share/myspell/dicts` and the
/// `/usr/local/share` variants. Empty on unsupported systems.
pub fn system_dirs() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    if cfg!(target_os = "macos") {
        out.push("/Library/Spelling".into());
        if let Some(h) = std::env::var_os("HOME") {
            out.push(Path::new(&h).join("Library/Spelling"));
        }
    } else if cfg!(unix) {
        for d in ["/usr/share/hunspell", "/usr/share/myspell", "/usr/share/myspell/dicts", "/usr/local/share/hunspell", "/usr/local/share/myspell"] {
            out.push(d.into());
        }
    }
    out
}

/// A word with typographic apostrophes replaced by `'` (dictionaries use `'`).
///
/// [`is_apostrophe`] decides what counts as an apostrophe (`'`, `’`, `ʼ`).
fn plain_apostrophes(w: &str) -> String {
    w.chars().map(|c| if is_apostrophe(c) { '\'' } else { c }).collect()
}

/// The spelling checker: the dictionaries found (already loaded) and the personal words.
///
/// Dictionaries are loaded lazily on first use and cached by name (with `None` for a
/// lookup that came up empty); personal word lists are cached per user too. Meant
/// to be shared in an `Arc`; the caches are mutated behind mutexes.
pub struct Speller {
    /// The app's dictionary folder.
    dir: PathBuf,
    /// The system folders searched after the app's one.
    system: Vec<PathBuf>,
    /// Dictionaries by name (`None`: searched and not found).
    cache: Mutex<HashMap<String, Option<Arc<Dict>>>>,
    /// Personal word lists by user.
    personal: Mutex<HashMap<Uuid, Arc<BTreeSet<String>>>>,
}

/// A misspelled word in a text, with its position in UTF-16 code units.
///
/// The spans refer to the *original* text passed to [`Speller::check`] (the checker
/// splits words at word boundaries), so editors can highlight them in place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Miss {
    /// The offset of the first character (UTF-16 units).
    pub start: usize,
    /// The offset one past the last character (UTF-16 units).
    pub end: usize,
}

/// The result of a check: the dictionary used (`None`: none for that language) and, for
/// each text, its misspelled words.
///
/// `misses` always has one entry per input text, in the same order.
#[derive(Debug, Clone, Serialize)]
pub struct Checked {
    /// The name of the dictionary used, if one was found.
    pub dictionary: Option<String>,
    /// The misspelled words of each text, in order.
    pub misses: Vec<Vec<Miss>>,
}

impl Speller {
    /// The speller with the dictionaries in `dir` and in the system folders.
    ///
    /// Nothing is read yet: dictionaries and personal word lists are loaded on first
    /// use and cached.
    pub fn new(dir: impl Into<PathBuf>) -> Speller {
        Speller { dir: dir.into(), system: system_dirs(), cache: Mutex::default(), personal: Mutex::default() }
    }

    /// The system folders to search (none in tests).
    ///
    /// Builder-style: replaces the default [`system_dirs`] result.
    pub fn with_system_dirs(mut self, dirs: Vec<PathBuf>) -> Speller {
        self.system = dirs;
        self
    }

    /// The app's dictionary folder.
    ///
    /// Where downloaded dictionaries are installed and the personal word lists live.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The files of a dictionary: first in the app's folder, then in the system folders.
    ///
    /// Returns `(aff path, dic path, source)`; both files must exist. The app's folder
    /// wins over the system ones.
    fn locate(&self, name: &str) -> Option<(PathBuf, PathBuf, Source)> {
        let here = |d: &Path, src: Source| {
            let (aff, dic) = (d.join(format!("{name}.aff")), d.join(format!("{name}.dic")));
            (aff.is_file() && dic.is_file()).then_some((aff, dic, src))
        };
        here(&self.dir, Source::App).or_else(|| self.system.iter().find_map(|d| here(d, Source::System)))
    }

    /// The dictionary `name`, loaded once and cached.
    ///
    /// A failed lookup is also cached (as `None`) so it is not retried on every call.
    /// Successful loads log timing (`tracing`); parse failures log a warning and
    /// return `None`.
    fn load(&self, name: &str) -> Option<Arc<Dict>> {
        if let Some(d) = self.cache.lock().unwrap().get(name) {
            return d.clone();
        }
        let loaded = self.locate(name).and_then(|(aff, dic, source)| {
            let t = std::time::Instant::now();
            let res = std::fs::read(&aff).and_then(|a| std::fs::read(&dic).map(|d| (a, d))).map_err(|e| e.to_string()).and_then(|(a, d)| parse(&a, &d));
            match res {
                Ok(dict) => {
                    tracing::info!(dizionario = name, file = %aff.display(), ms = t.elapsed().as_millis() as u64, "dizionario caricato");
                    Some(Arc::new(Dict { name: name.to_owned(), source, dict }))
                }
                Err(e) => {
                    tracing::warn!(dizionario = name, file = %aff.display(), "dizionario non leggibile: {e}");
                    None
                }
            }
        });
        self.cache.lock().unwrap().insert(name.to_owned(), loaded.clone());
        loaded
    }

    /// The dictionary for a language (BCP 47 tag), if there is one.
    ///
    /// Tries the names from [`candidates`] in order and returns the first that loads.
    pub fn dictionary(&self, tag: &str) -> Option<Arc<Dict>> {
        candidates(tag).iter().find_map(|n| self.load(n))
    }

    /// The words added by `user`, loaded once and cached.
    ///
    /// Read from `parole/<user>.txt` (a missing file: the empty set); each line is
    /// trimmed, empty lines dropped, apostrophes normalized. Infallible.
    pub fn personal(&self, user: Uuid) -> Arc<BTreeSet<String>> {
        if let Some(p) = self.personal.lock().unwrap().get(&user) {
            return p.clone();
        }
        let set: BTreeSet<String> = std::fs::read_to_string(self.personal_path(user))
            .map(|s| s.lines().map(str::trim).filter(|l| !l.is_empty()).map(plain_apostrophes).collect())
            .unwrap_or_default();
        let set = Arc::new(set);
        self.personal.lock().unwrap().insert(user, set.clone());
        set
    }

    /// The path of a user's personal-word list.
    ///
    /// `<app folder>/parole/<user>.txt`.
    fn personal_path(&self, user: Uuid) -> PathBuf {
        self.dir.join("parole").join(format!("{user}.txt"))
    }

    /// Adds (or removes, with `add` false) a word to `user`'s dictionary.
    ///
    /// The word is trimmed and apostrophe-normalized first; empty words, words longer
    /// than 100 bytes or containing whitespace are rejected with `InvalidInput`.
    /// The file is rewritten atomically (write to a `.tmp` then rename) and only when
    /// the set actually changed. Returns `Ok` with no change if the word was already
    /// present (or already absent).
    pub fn set_word(&self, user: Uuid, word: &str, add: bool) -> std::io::Result<()> {
        let word = plain_apostrophes(word.trim());
        if word.is_empty() || word.len() > 100 || word.contains(char::is_whitespace) {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "parola non valida"));
        }
        let mut set = (*self.personal(user)).clone();
        let changed = if add { set.insert(word) } else { set.remove(&word) };
        if changed {
            let path = self.personal_path(user);
            if let Some(d) = path.parent() {
                std::fs::create_dir_all(d)?;
            }
            let text: String = set.iter().map(|w| format!("{w}\n")).collect();
            let tmp = path.with_extension("txt.tmp");
            std::fs::write(&tmp, text)?;
            std::fs::rename(&tmp, &path)?;
            self.personal.lock().unwrap().insert(user, Arc::new(set));
        }
        Ok(())
    }

    /// `true` if the word is fine: in the dictionary or among the user's own words.
    ///
    /// Looks up the word (as written and lowercased) in the personal set, then
    /// spellchecks it in the dictionary. A trailing apostrophe that may be a closing
    /// quote («'Sera'») is retried stripped, and a hyphenated word is fine when every
    /// part is. Recursive on those two cases.
    pub fn word_ok(dict: &Dict, personal: &BTreeSet<String>, word: &str) -> bool {
        let w = plain_apostrophes(word);
        if personal.contains(&w) || personal.contains(&w.to_lowercase()) || dict.dict.check(&w) {
            return true;
        }
        // L'apostrofo in fondo può essere una virgoletta: «'Sera'».
        if let Some(stripped) = w.strip_suffix('\'') {
            if !stripped.is_empty() && Self::word_ok(dict, personal, stripped) {
                return true;
            }
        }
        // Una parola con il trattino va bene se vanno bene i pezzi.
        if w.contains('-') {
            let parts: Vec<&str> = w.split('-').filter(|p| !p.is_empty()).collect();
            return parts.len() > 1 && parts.iter().all(|p| Self::word_ok(dict, personal, p));
        }
        false
    }

    /// Checks the `texts` in the language `tag`, with the words of `user`.
    ///
    /// Without a dictionary for `tag` the result has `dictionary: None` and empty
    /// `misses` per text. The return spans are UTF-16 offsets into the original texts.
    pub fn check(&self, user: Uuid, tag: &str, texts: &[String]) -> Checked {
        let Some(dict) = self.dictionary(tag) else {
            return Checked { dictionary: None, misses: texts.iter().map(|_| Vec::new()).collect() };
        };
        let personal = self.personal(user);
        let misses = texts
            .iter()
            .map(|t| {
                words(t)
                    .into_iter()
                    .filter(|w| !Self::word_ok(&dict, &personal, &w.text))
                    .map(|w| Miss { start: w.start, end: w.end })
                    .collect()
            })
            .collect();
        Checked { dictionary: Some(dict.name.clone()), misses }
    }

    /// Up to `max` suggestions for a misspelled word (with the apostrophe as written).
    ///
    /// Returns an empty list without a dictionary. Typographic apostrophes in the
    /// input are restored in the suggestions (the lookup itself uses `'`).
    pub fn suggest(&self, tag: &str, word: &str, max: usize) -> Vec<String> {
        let Some(dict) = self.dictionary(tag) else { return Vec::new() };
        let typographic = word.contains('’');
        let mut out = Vec::new();
        dict.dict.suggest(&plain_apostrophes(word), &mut out);
        out.truncate(max);
        if typographic {
            for s in &mut out {
                *s = s.replace('\'', "’");
            }
        }
        out
    }

    /// The dictionaries available: in the app's folder and in the system folders (without
    /// duplicates: the app's one wins).
    ///
    /// Lists every `<name>.dic` with a matching `<name>.aff`, name-checked with
    /// [`valid_name`] and sorted; folders that cannot be read are skipped.
    pub fn available(&self) -> Vec<Available> {
        let mut out: Vec<Available> = Vec::new();
        let dirs = std::iter::once((self.dir.as_path(), Source::App)).chain(self.system.iter().map(|d| (d.as_path(), Source::System)));
        for (d, source) in dirs {
            let Ok(rd) = std::fs::read_dir(d) else { continue };
            let mut names: Vec<String> = rd
                .flatten()
                .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".dic")).map(str::to_owned))
                .filter(|n| valid_name(n) && d.join(format!("{n}.aff")).is_file())
                .collect();
            names.sort();
            for name in names {
                if !out.iter().any(|a| a.name == name) {
                    out.push(Available { name, source });
                }
            }
        }
        out
    }

    /// Saves a dictionary in the app's folder (after checking it can be read). A dictionary
    /// with the same name is replaced.
    ///
    /// The name must pass [`valid_name`] and the bytes must parse with [`parse`]. Files
    /// are written atomically (`.tmp` then rename) and the load cache is cleared so the
    /// new dictionary is picked up by later lookups.
    pub fn install(&self, name: &str, aff: &[u8], dic: &[u8]) -> Result<(), String> {
        if !valid_name(name) {
            return Err(format!("nome non valido: {name}"));
        }
        parse(aff, dic)?;
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        for (ext, bytes) in [("aff", aff), ("dic", dic)] {
            let path = self.dir.join(format!("{name}.{ext}"));
            let tmp = self.dir.join(format!("{name}.{ext}.tmp"));
            std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
            std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
        }
        // Le lingue cercate prima (e non trovate) si ricercano.
        self.cache.lock().unwrap().clear();
        tracing::info!(dizionario = name, cartella = %self.dir.display(), "dizionario installato");
        Ok(())
    }

    /// Removes a dictionary from the app's folder.
    ///
    /// Deletes both the `.aff` and `.dic` files (missing ones are acceptable: their
    /// absence is not an error) and clears the load cache. Other I/O errors are
    /// returned as strings.
    pub fn uninstall(&self, name: &str) -> Result<(), String> {
        if !valid_name(name) {
            return Err(format!("nome non valido: {name}"));
        }
        for ext in ["aff", "dic"] {
            match std::fs::remove_file(self.dir.join(format!("{name}.{ext}"))) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        self.cache.lock().unwrap().clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests;
