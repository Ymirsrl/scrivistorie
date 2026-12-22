//! Layout templates: Typst files in a folder on the server.
//!
//! The default templates are embedded in the program and copied into the templates folder
//! the first time ([`seed`]); from then on the folder's files are the source of truth and
//! can be edited or added without recompiling. The contract a template must honor is
//! described in `modelli/README.md`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;

/// The templates shipped with the app: (key, source text).
pub const DEFAULTS: &[(&str, &str)] = &[
    ("romanzo-a5", include_str!("../modelli/romanzo-a5.typ")),
    ("tascabile", include_str!("../modelli/tascabile.typ")),
    ("trade-6x9", include_str!("../modelli/trade-6x9.typ")),
    ("manoscritto-a4", include_str!("../modelli/manoscritto-a4.typ")),
];

/// The template used when none is chosen.
pub const DEFAULT_KEY: &str = "romanzo-a5";

/// The README copied into the templates folder: the contract of a template.
const README: &str = include_str!("../modelli/README.md");

/// Subfolder with the extra fonts.
pub const FONTS_DIR: &str = "caratteri";

/// A template: key (the file's name without `.typ`), and name and description read from the
/// header. The `source` is never serialized.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Template {
    /// The key, i.e. the file name without the `.typ` extension.
    pub key: String,
    /// The name from the `// nome:` header line (falls back to the key).
    pub name: String,
    /// The description from the `// descrizione:` header line (may be empty).
    pub description: String,
    /// The template's source Typst text.
    #[serde(skip)]
    pub source: String,
    /// One of the templates shipped with the app (it's restored, not deleted).
    pub builtin: bool,
    /// A template shipped with the app that has been changed.
    pub modified: bool,
}

impl Template {
    /// Reads name and description from the leading `// nome:` and `// descrizione:` lines.
    ///
    /// The header ends at the first non-comment line; the name falls back to the key and
    /// the description may stay empty. Whether it is `builtin`, and whether its source was
    /// changed from the shipped text, is also recorded.
    pub fn parse(key: &str, source: String) -> Template {
        let mut name = None;
        let mut description = String::new();
        for line in source.lines() {
            let Some(comment) = line.trim().strip_prefix("//") else {
                if line.trim().is_empty() {
                    continue;
                }
                break; // l'intestazione finisce alla prima riga di codice
            };
            let comment = comment.trim();
            if let Some(v) = comment.strip_prefix("nome:") {
                name = Some(v.trim().to_owned());
            } else if let Some(v) = comment.strip_prefix("descrizione:") {
                description = v.trim().to_owned();
            }
        }
        let original = builtin(key);
        Template {
            key: key.to_owned(),
            name: name.unwrap_or_else(|| key.to_owned()),
            description,
            builtin: original.is_some(),
            modified: original.is_some_and(|o| o.trim_end() != source.trim_end()),
            source,
        }
    }
}

/// The original text of a template shipped with the app, or `None` for other keys.
pub fn builtin(key: &str) -> Option<&'static str> {
    DEFAULTS.iter().find(|(k, _)| *k == key).map(|(_, s)| *s)
}

/// The source with name and description in the leading `// nome:` and `// descrizione:`
/// lines: the ones present are replaced, the missing ones are added at the top.
///
/// Both values are collapsed to one line; a missing `// descrizione:` is added only when
/// the description isn't empty.
pub fn with_header(source: &str, name: &str, description: &str) -> String {
    let one_line = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let (name, description) = (one_line(name), one_line(description));
    let mut lines: Vec<String> = source.lines().map(str::to_owned).collect();
    let mut seen = (false, false);
    for line in lines.iter_mut() {
        let t = line.trim();
        let Some(comment) = t.strip_prefix("//") else {
            if t.is_empty() {
                continue;
            }
            break;
        };
        let comment = comment.trim();
        if comment.starts_with("nome:") {
            *line = format!("// nome: {name}");
            seen.0 = true;
        } else if comment.starts_with("descrizione:") {
            *line = format!("// descrizione: {description}");
            seen.1 = true;
        }
    }
    let mut head = Vec::new();
    if !seen.0 {
        head.push(format!("// nome: {name}"));
    }
    if !seen.1 && !description.is_empty() {
        head.push(format!("// descrizione: {description}"));
    }
    head.extend(lines);
    let mut out = head.join("\n");
    out.push('\n');
    out
}

/// A new key, derived from the name and free in the folder: `Il mio A5` → `il-mio-a5`
/// (`il-mio-a5-2` if it's taken, even among the templates shipped with the app).
///
/// Lowercases the NFD-normalized name, keeps ASCII letters, digits and underscores, turns
/// spaces, dashes and dots into single dashes, drops the rest, trims and caps it at 48 characters; a nameless result is
/// `"modello"`. Suffixes `-2`, `-3`, … until the key is free.
pub fn new_key(dir: &Path, name: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let mut stem = String::new();
    for c in name.nfd() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' {
            stem.push(c);
        } else if (c.is_whitespace() || c == '-' || c == '.') && !stem.ends_with('-') {
            stem.push('-');
        }
    }
    let mut stem: String = stem.trim_matches('-').chars().take(48).collect();
    if stem.is_empty() {
        stem = "modello".into();
    }
    let taken = |k: &str| builtin(k).is_some() || dir.join(format!("{k}.typ")).exists();
    let mut key = stem.clone();
    let mut n = 2;
    while taken(&key) {
        key = format!("{stem}-{n}");
        n += 1;
    }
    key
}

/// Writes a template (creating or replacing it), via a temporary file.
///
/// Rejects a key that isn't valid ([`io::ErrorKind::InvalidInput`]); creates the folder if
/// needed and renames a `.tmp` file over the target, so a crash can't leave a half-written
/// template.
pub fn save(dir: &Path, key: &str, source: &str) -> io::Result<()> {
    if !valid_key(key) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, cs_i18n::tr!("export-nome-modello-non-valido")));
    }
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".{key}.typ.tmp"));
    fs::write(&tmp, source)?;
    fs::rename(&tmp, dir.join(format!("{key}.typ")))
}

/// Deletes a template. Those shipped with the app can't be deleted (they'd come back at the
/// next start): they're restored with [`restore`].
///
/// A missing file, an invalid key or a built-in key is an error ([`io::ErrorKind::NotFound`]
/// or `PermissionDenied`).
pub fn delete(dir: &Path, key: &str) -> io::Result<()> {
    if !valid_key(key) || builtin(key).is_some() {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, cs_i18n::tr!("export-modello-fornito-app-non-elimina")));
    }
    fs::remove_file(dir.join(format!("{key}.typ")))
}

/// Restores a template shipped with the app to its original state.
///
/// [`io::ErrorKind::NotFound`] for keys that aren't shipped. Returns the restored
/// template.
pub fn restore(dir: &Path, key: &str) -> io::Result<Template> {
    let original = builtin(key).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, cs_i18n::tr!("export-non-modello-fornito-app")))?;
    save(dir, key, original)?;
    Ok(Template::parse(key, original.to_owned()))
}

/// Accepted font file extensions.
pub const FONT_EXTS: &[&str] = &["ttf", "otf", "ttc", "otc"];

/// An acceptable font file name: no folders, a known extension.
///
/// The name must be non-empty, at most 120 chars, not start with a dot, contain no `/`,
/// `\` or `\0`, and end with a known font extension (case-insensitive).
pub fn valid_font_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 120
        && !name.starts_with('.')
        && !name.contains(['/', '\\', '\0'])
        && name.rsplit_once('.').is_some_and(|(_, e)| FONT_EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

/// The font files in the `caratteri/` folder, sorted by name, with their sizes. A missing
/// folder means no fonts, not an error.
pub fn font_files(dir: &Path) -> io::Result<Vec<(String, u64)>> {
    let mut out = Vec::new();
    let entries = match fs::read_dir(dir.join(FONTS_DIR)) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else { continue };
        if valid_font_name(&name) {
            out.push((name, entry.metadata().map(|m| m.len()).unwrap_or(0)));
        }
    }
    out.sort_by_key(|(n, _)| n.to_lowercase());
    Ok(out)
}

/// A sample document for template previews: a short novel with a title page, two chapters,
/// scenes, a quote, a list and a heading inside the text.
///
/// Returns (depth, object) pairs in tree order; the objects are normalized with fresh ids.
pub fn sample_objects() -> Vec<(usize, cs_model::Object)> {
    use cs_model::{Block, BlockKind, ListItem, Mark, Object, Segment};
    let p = |t: &str| Block::paragraph(vec![Segment::text(t)]);
    let obj = |ty: &str, fields: &[(&str, &str)], body: Vec<Block>| {
        let mut o = Object::with_body(ty);
        for (k, v) in fields {
            o.fields.insert((*k).into(), serde_json::Value::from(*v));
        }
        o.body = Some(body);
        o.normalize();
        o
    };
    vec![
        (
            0,
            obj(
                "romanzo",
                &[("titolo", "La valle delle nebbie"), ("sottotitolo", "Un esempio per provare il modello"), ("autore", "Anna Rossi")],
                vec![Block::paragraph(vec![Segment::marked("A chi aspetta il sole.", vec![Mark::Em])])],
            ),
        ),
        (
            1,
            obj(
                "capitolo",
                &[("titolo", "Il ritorno")],
                vec![
                    p("La corriera si fermò davanti alla fontana quando il campanile batteva le sei. Marta scese per ultima, con la valigia di cartone che le aveva prestato la zia, e restò un momento a guardare la piazza: le stesse panchine, la stessa insegna sbiadita della farmacia, la nebbia che saliva dal fiume come ogni sera d'ottobre."),
                    Block::paragraph(vec![
                        Segment::text("«Sei tornata davvero» disse una voce alle sue spalle. Era "),
                        Segment::marked("Giulio", vec![Mark::Strong]),
                        Segment::text(", più alto di come lo ricordava, con le mani affondate nelle tasche del cappotto."),
                    ]),
                    p("Lei non rispose subito. Aveva preparato molte frasi durante il viaggio, e adesso non gliene veniva in mente nessuna."),
                ],
            ),
        ),
        (
            2,
            obj(
                "scena",
                &[("titolo", "Alla locanda")],
                vec![
                    p("La locanda era ancora aperta. Il padrone le diede la stanza in fondo al corridoio, quella con la finestra sul fiume, e non le fece domande."),
                    p("Quella notte Marta dormì poco. Ascoltava l'acqua e contava i rintocchi, come quando era bambina."),
                ],
            ),
        ),
        (
            2,
            obj(
                "scena",
                &[("titolo", "Il mattino")],
                vec![p("Al mattino la nebbia si era alzata. Dalla finestra si vedeva tutta la valle, fino al passo, e per la prima volta dopo tanti anni le sembrò che il paese la stesse aspettando.")],
            ),
        ),
        (
            1,
            obj(
                "capitolo",
                &[("titolo", "Le lettere")],
                vec![
                    p("Nel cassetto della scrivania c'erano ancora le lettere. Marta le dispose sul letto in ordine di data e ne lesse una a voce alta:"),
                    Block::new(BlockKind::Quote {
                        children: vec![p("Qui non cambia niente, e forse è questo che mi spaventa. Scrivimi quando puoi, anche solo due righe.")],
                    }),
                    Block::heading(2, vec![Segment::text("Ciò che restava")]),
                    p("Sotto le lettere c'era un foglio piegato in quattro, con un elenco scritto a matita:"),
                    Block::new(BlockKind::List {
                        ordered: false,
                        items: ["la chiave del fienile", "il quaderno rosso", "la fotografia del ponte"]
                            .iter()
                            .map(|t| ListItem { id: cs_model::new_id(), content: vec![Segment::text(*t)], children: Vec::new() })
                            .collect(),
                    }),
                    p("Non sapeva ancora che cosa avrebbe aperto quella chiave. Ma sapeva da dove cominciare."),
                ],
            ),
        ),
    ]
}

/// A valid key: lowercase letters, digits, `-` and `_`. Prevents leaving the folder.
///
/// At least one character, at most 64, and only `a-z`, `0-9`, `-`, `_`.
pub fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 64
        && key.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// Copies the missing built-in templates, the README and the fonts folder into `dir`.
/// Never overwrites an existing file: the user's changes stay.
///
/// Creates `dir/caratteri` and writes the four built-in templates and the README only when
/// the file doesn't exist yet (already-existing files are left untouched).
pub fn seed(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir.join(FONTS_DIR))?;
    let write_new = |path: PathBuf, text: &str| -> io::Result<()> {
        match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => io::Write::write_all(&mut f, text.as_bytes()),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            Err(e) => Err(e),
        }
    };
    for (key, text) in DEFAULTS {
        write_new(dir.join(format!("{key}.typ")), text)?;
    }
    write_new(dir.join("README.md"), README)
}

/// The templates in the folder, sorted by name; if the folder doesn't exist, the built-ins.
///
/// Files that don't end in `.typ` or have an invalid key are skipped; unreadable files are
/// skipped too.
pub fn list(dir: &Path) -> io::Result<Vec<Template>> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok(DEFAULTS.iter().map(|(k, s)| Template::parse(k, (*s).to_owned())).collect());
        }
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    for entry in entries {
        let path = entry?.path();
        let Some(key) = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".typ")) else {
            continue;
        };
        if !valid_key(key) {
            continue;
        }
        if let Ok(source) = fs::read_to_string(&path) {
            out.push(Template::parse(key, source));
        }
    }
    out.sort_by_key(|t| t.name.to_lowercase());
    Ok(out)
}

/// A template by key: from the folder, or among the built-ins if the folder doesn't have it.
pub fn load(dir: &Path, key: &str) -> Option<Template> {
    if !valid_key(key) {
        return None;
    }
    match fs::read_to_string(dir.join(format!("{key}.typ"))) {
        Ok(source) => Some(Template::parse(key, source)),
        Err(_) => DEFAULTS.iter().find(|(k, _)| *k == key).map(|(k, s)| Template::parse(k, (*s).to_owned())),
    }
}
