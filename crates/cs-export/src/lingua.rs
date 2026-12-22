//! The language of the exported document (`docs/lingua.md`): the exported element's, or
//! inherited from its ancestors, or the interface's language. It decides the declared language
//! in the file (HTML, EPUB, DOCX), the hyphenation and the quotation marks (Typst, LaTeX), and
//! the few words the export writes itself: the table-of-contents title, "Untitled".

/// The default language, used when nothing inheritable is found.
pub const DEFAULT_LANG: &str = "it";

/// The base language of a tag: `en-GB` → `en`.
pub fn base(tag: &str) -> &str {
    tag.split('-').next().unwrap_or(tag)
}

/// The region of a tag, if any: `en-GB` → `GB`.
///
/// A region is a two-letter code, or a three-letter numeric one (like 419). Only the first
/// such segment is returned.
pub fn region(tag: &str) -> Option<&str> {
    tag.split('-').skip(1).find(|p| p.len() == 2 || (p.len() == 3 && p.chars().all(|c| c.is_ascii_digit())))
}

/// The export words: (table-of-contents title, "Contents of the files:", "Untitled").
///
/// Selects the localized strings by the tag's base language; any language without an entry
/// (and the fallback) gets the English words.
fn words(tag: &str) -> (&'static str, &'static str, &'static str) {
    match base(tag) {
        "it" => ("Indice", "Indice dei file:", "Senza titolo"),
        "fr" => ("Table des matières", "Sommaire des fichiers :", "Sans titre"),
        "de" => ("Inhalt", "Inhalt der Dateien:", "Ohne Titel"),
        "es" => ("Índice", "Índice de archivos:", "Sin título"),
        "pt" => ("Sumário", "Índice dos arquivos:", "Sem título"),
        "nl" => ("Inhoud", "Inhoud van de bestanden:", "Zonder titel"),
        "ca" => ("Índex", "Índex dels fitxers:", "Sense títol"),
        "la" => ("Index", "Index documentorum:", "Sine titulo"),
        "pl" => ("Spis treści", "Spis plików:", "Bez tytułu"),
        "sv" => ("Innehåll", "Filernas innehåll:", "Utan titel"),
        "da" => ("Indhold", "Filernes indhold:", "Uden titel"),
        "no" | "nb" | "nn" => ("Innhold", "Filenes innhold:", "Uten tittel"),
        "ro" => ("Cuprins", "Cuprinsul fișierelor:", "Fără titlu"),
        "lld" => ("Indesc", "Indesc di file:", "Zënza titul"),
        "fur" => ("Indiç", "Indiç dai files:", "Cence titul"),
        "sc" => ("Ìnditze", "Ìnditze de sos files:", "Chene tìtulu"),
        _ => ("Contents", "Contents of the files:", "Untitled"),
    }
}

/// The table-of-contents title.
pub fn toc_title(tag: &str) -> &'static str {
    words(tag).0
}

/// The line that opens the index of separate files.
pub fn files_index(tag: &str) -> &'static str {
    words(tag).1
}

/// The title of a section without a title.
pub fn untitled(tag: &str) -> &'static str {
    words(tag).2
}

/// The `babel` option for LaTeX, if `babel` knows the language.
///
/// Maps the tag's base language (and, where `babel` spells them differently, its region — for
/// example `en-GB` → `british`, `en-US` → `american`, `pt-BR` → `brazilian`) to `babel`'s
/// option name. Returns `None` for languages `babel` does not support or that are not covered
/// here.
pub fn babel(tag: &str) -> Option<&'static str> {
    Some(match (base(tag), region(tag)) {
        ("en", Some("GB")) => "british",
        ("en", Some("US")) => "american",
        ("en", _) => "english",
        ("pt", Some("BR")) => "brazilian",
        ("pt", _) => "portuguese",
        ("de", Some("CH")) => "nswissgerman",
        ("de", _) => "ngerman",
        ("it", _) => "italian",
        ("fr", _) => "french",
        ("es", _) => "spanish",
        ("nl", _) => "dutch",
        ("ca", _) => "catalan",
        ("la", _) => "latin",
        ("el", _) => "greek",
        ("ru", _) => "russian",
        ("pl", _) => "polish",
        ("sv", _) => "swedish",
        ("da", _) => "danish",
        ("no" | "nb", _) => "norsk",
        ("nn", _) => "nynorsk",
        ("fi", _) => "finnish",
        ("cs", _) => "czech",
        ("hu", _) => "magyar",
        ("ro", _) => "romanian",
        ("sl", _) => "slovene",
        ("hr", _) => "croatian",
        ("tr", _) => "turkish",
        _ => return None,
    })
}

/// `lang: "en", region: "gb"` for Typst's `set text(...)`.
///
/// Uses the lowercase base language, and appends the region (also lowercase) only when the tag
/// has a two-letter one; numeric or three-letter regions are dropped. The result slots into
/// Typst's `set text({...})` argument.
pub fn typst_text(tag: &str) -> String {
    let lang = base(tag).to_ascii_lowercase();
    match region(tag) {
        Some(r) if r.len() == 2 => format!("lang: \"{lang}\", region: \"{}\"", r.to_ascii_lowercase()),
        _ => format!("lang: \"{lang}\""),
    }
}

/// The label for Word (`w:lang`, `dc:language`): with the region, as Word wants it
/// (`it` → `it-IT`, `en` → `en-US`).
///
/// Keeps the tag as-is when it already has a region; otherwise picks the customary default
/// region for en/da/sv/el/cs/sl/ja/zh/he/ar/ca and the Nordic languages, leaves the minority
/// languages (lld, fur, sc) and Latin without a region — Word does not know them — and otherwise appends the
/// uppercase base language itself (`de` → `de-DE`).
pub fn word_tag(tag: &str) -> String {
    if region(tag).is_some() {
        return tag.to_owned();
    }
    let region = match base(tag) {
        "en" => "US",
        "da" => "DK",
        "sv" => "SE",
        "el" => "GR",
        "cs" => "CZ",
        "sl" => "SI",
        "ja" => "JP",
        "zh" => "CN",
        "he" => "IL",
        "ar" => "SA",
        "ca" => "ES",
        "nb" | "no" => "NO",
        "la" | "lld" | "fur" | "sc" => return tag.to_owned(),
        b => return format!("{b}-{}", b.to_ascii_uppercase()),
    };
    format!("{}-{region}", base(tag))
}
