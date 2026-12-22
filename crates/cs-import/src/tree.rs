//! Dall'elenco dei file all'albero degli oggetti.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use cs_model::{Block, BlockKind, Uuid};
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

use crate::markdown::{convert, Resolver};
use crate::yaml::split_front_matter;
use crate::{Node, Plan, Report, SourceFile};

/// File names that hold the text of their folder (used as the container's body).
const INDEX_FILES: &[&str] = &["index.md", "readme.md", "_index.md"];
/// Folder names that are attachments, not notes.
const ASSET_DIRS: &[&str] = &["assets", "attachments", "_assets", "_attachments"];
/// How many skipped files to list in the report.
const SKIPPED_SHOWN: usize = 20;

/// Lowercase, with accents removed and duplicate spaces collapsed: for comparing names and titles.
///
/// Normalizes `s` with NFD (dropping combining marks), lowercases it and joins every run of
/// whitespace with a single space, so "Città"/"citta" and "Anna  Rossi"/"Anna Rossi" compare
/// equal. Returns the folded string.
pub(crate) fn fold(s: &str) -> String {
    s.nfd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .collect::<String>()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Natural order: runs of digits compare as numbers ("2" before "10").
///
/// Compares the folded forms chunk by chunk — runs of digits numerically, other runs
/// lexically — then by number of chunks, then by the original strings. This is the order used
/// for the entries under a folder.
fn natural_cmp(a: &str, b: &str) -> Ordering {
    /// Splits `s` into runs of digits and non-digits.
    ///
    /// The boolean is `true` for a run of ASCII digits; the characters are folded first (see
    /// [`fold`]), so the comparison ignores case and accents.
    fn chunks(s: &str) -> Vec<(bool, String)> {
        let mut out: Vec<(bool, String)> = Vec::new();
        for c in fold(s).chars() {
            let digit = c.is_ascii_digit();
            match out.last_mut() {
                Some((d, buf)) if *d == digit => buf.push(c),
                _ => out.push((digit, c.to_string())),
            }
        }
        out
    }
    let (ca, cb) = (chunks(a), chunks(b));
    for ((da, sa), (db, sb)) in ca.iter().zip(cb.iter()) {
        let ord = if *da && *db {
            let (ta, tb) = (sa.trim_start_matches('0'), sb.trim_start_matches('0'));
            ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb))
        } else {
            sa.cmp(sb)
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    ca.len().cmp(&cb.len()).then_with(|| a.cmp(b))
}

/// The file name without the `.md` / `.markdown` suffix.
///
/// The suffix check is case-insensitive; a name without a Markdown suffix is returned
/// unchanged.
fn stem(name: &str) -> &str {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".markdown") {
        &name[..name.len() - 9]
    } else if lower.ends_with(".md") {
        &name[..name.len() - 3]
    } else {
        name
    }
}

/// Whether `name` has a Markdown suffix (`.md` or `.markdown`).
///
/// Case-insensitive, so `README.MD` counts as Markdown too.
fn is_markdown(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown")
}

/// Joins a directory path and a file name with `/`.
///
/// An empty `dir` yields the bare `name` (used for the root folder).
fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_owned()
    } else {
        format!("{dir}/{name}")
    }
}

/// Decodes `%20` and similar percent escapes.
///
/// A `%XX` triple whose two hex digits are valid becomes the byte; anything else stays literal.
/// The result is lossy UTF-8 (invalid bytes become U+FFFD).
fn percent_decode(s: &str) -> String {
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A normalized path: no `.`, `..` segments resolved.
///
/// Splits on `/`, drops empty and `.` segments, pops the last one for `..`, and joins with `/`.
/// Relative paths are not made absolute.
fn normalize_path(p: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for seg in p.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

/// A directory of the import: its immediate subdirectories and the files in it.
///
/// Built by [`plan`] while walking the input, then consumed bottom-up by [`Builder::children`].
#[derive(Default)]
struct Dir {
    /// The names of the immediate subdirectories.
    subdirs: BTreeSet<String>,
    /// File name → text of the files directly in this directory.
    files: BTreeMap<String, String>, // nome → contenuto
}

/// A file to convert, waiting until all ids are known.
///
/// The first pass only assigns ids to every object; the actual Markdown conversion (which has
/// to resolve links to those ids) happens in a second pass, using these queued entries.
struct Pending {
    /// The id assigned to the object this file becomes.
    id: Uuid,
    /// The directory of the file, to resolve relative links.
    dir: String,
    /// The file text without the front matter.
    text: String,
}

/// Collects the import as it is built: the directory tree, the objects and the report.
struct Builder {
    /// Directory path (with `/`) → its contents.
    dirs: HashMap<String, Dir>,
    /// Files queued for the second (conversion) pass.
    pending: Vec<Pending>,
    /// The nodes whose title came from the first `#`, with the name they would have without.
    heading_names: HashMap<Uuid, String>,
    /// File path → id of the object it became (used to resolve relative links).
    paths: HashMap<String, Uuid>,
    /// Folded title/alias/stem → id, to resolve `[[wiki links]]`.
    names: HashMap<String, Uuid>,
    /// The report being filled in as the import proceeds.
    report: Report,
}

impl Builder {
    /// An object for a file (`file_path`), with the given children.
    ///
    /// Reads the front matter (`title`, aliases, other fields) into the node's `fields`, queues
    /// the body text for the conversion pass, and records the id under the title, the aliases
    /// and `fallback_title` (the file or folder name) so links resolve; for names used twice the
    /// first one wins. A folder without a file uses only `fallback_title`.
    fn node(
        &mut self,
        key: String,
        file: Option<(String, String)>,
        fallback_title: &str,
        is_folder: bool,
        children: Vec<Node>,
    ) -> Node {
        let id = cs_model::new_id();
        let mut fields = BTreeMap::new();
        let mut title = None;
        let mut body = None;
        let mut from_heading = false;
        if let Some((file_path, text)) = file {
            self.report.notes += 1;
            let (front, rest) = split_front_matter(&text);
            for (k, v) in front {
                match k.as_str() {
                    "title" => title = v.as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned),
                    "alias" | "aliases" => {
                        let list = cs_model::aliases_from_value(&v);
                        if !list.is_empty() {
                            *self.report.fields.entry(cs_model::ALIAS_FIELD.to_owned()).or_default() += 1;
                            fields.insert(cs_model::ALIAS_FIELD.to_owned(), Value::String(list.join(", ")));
                        }
                    }
                    _ => {
                        *self.report.fields.entry(k.clone()).or_default() += 1;
                        fields.insert(k, v);
                    }
                }
            }
            // Senza `title`, il titolo è il primo `#` (se viene prima di qualunque altro testo).
            from_heading = title.is_none();
            if title.is_none() {
                let first = rest.lines().map(str::trim).find(|l| !l.is_empty() && *l != "\u{200d}");
                title = first
                    .and_then(|l| l.strip_prefix("# "))
                    .map(|t| t.trim().to_owned())
                    .filter(|t| !t.is_empty());
            }
            let dir = file_path.rsplit_once('/').map_or(String::new(), |(d, _)| d.to_owned());
            self.paths.insert(file_path.clone(), id);
            self.pending.push(Pending { id, dir, text: rest.to_owned() });
            body = Some(Vec::new());
        }
        // Titolo dal primo `#`: il nome che il file avrebbe senza, per dividere ai titoli 1.
        if from_heading && title.is_some() {
            self.heading_names.insert(id, fallback_title.trim().to_owned());
        }
        let title = title.unwrap_or_else(|| fallback_title.trim().to_owned());
        self.names.entry(fold(&title)).or_insert(id);
        self.names.entry(fold(fallback_title)).or_insert(id);
        if let Some(Value::String(a)) = fields.get(cs_model::ALIAS_FIELD) {
            for alias in a.split(',') {
                self.names.entry(fold(alias)).or_insert(id);
            }
        }
        if is_folder {
            self.report.folders += 1;
        }
        Node { key, id, title, is_folder, fields, body, children, type_key: None, title_heading: None }
    }

    /// The children of the `dir` folder, in natural order.
    ///
    /// Removes and consumes the folder's [`Dir`]; each subdirectory becomes a folder node (its
    /// text taken from a sibling file `Nome.md` or an `index.md` inside), the other files become
    /// note nodes, and everything is ordered with [`natural_cmp`].
    fn children(&mut self, dir: &str) -> Vec<Node> {
        let Some(d) = self.dirs.remove(dir) else { return Vec::new() };
        let mut files = d.files;
        // (nome per l'ordine, nodo)
        let mut entries: Vec<(String, Node)> = Vec::new();
        for sub in d.subdirs {
            let path = join(dir, &sub);
            // `Nome.md` accanto a `Nome/`, oppure `Nome/index.md`.
            let sibling = files.keys().find(|f| is_markdown(f) && stem(f) == sub).cloned();
            let mut file = sibling.and_then(|f| files.remove(&f).map(|t| (join(dir, &f), t)));
            if file.is_none() {
                if let Some(inner) = self.dirs.get_mut(&path) {
                    let idx = inner
                        .files
                        .keys()
                        .find(|f| INDEX_FILES.contains(&f.to_lowercase().as_str()))
                        .cloned();
                    file = idx.and_then(|f| inner.files.remove(&f).map(|t| (join(&path, &f), t)));
                }
            }
            let kids = self.children(&path);
            let node = self.node(path, file, &sub, true, kids);
            entries.push((sub, node));
        }
        for (name, text) in files {
            let path = join(dir, &name);
            let node = self.node(path.clone(), Some((path, text)), stem(&name), false, Vec::new());
            entries.push((stem(&name).to_owned(), node));
        }
        entries.sort_by(|a, b| natural_cmp(&a.0, &b.0));
        entries.into_iter().map(|(_, n)| n).collect()
    }
}

/// Resolves links while converting a file: `[[wiki links]]` by name, paths relatively.
///
/// Passed as the [`Resolver`] to `convert` for the second pass; the borrowed maps are the ones
/// built in the first pass, so every link resolves against all the objects that will exist.
struct Links<'a> {
    /// The directory of the file being converted.
    dir: &'a str,
    /// File path → object id (for relative links).
    paths: &'a HashMap<String, Uuid>,
    /// Folded name → object id (for wiki links).
    names: &'a HashMap<String, Uuid>,
}

impl Resolver for Links<'_> {
    /// Resolves a `[[wiki link]]` name to an object id.
    ///
    /// Ignores a `#anchor` (and any directory segments), strips a Markdown suffix, folds the
    /// result and looks it up in `names`. `None` for an unknown name (the converter reports it).
    fn wiki(&self, name: &str) -> Option<Uuid> {
        let name = name.split('#').next().unwrap_or(name);
        let last = name.rsplit('/').next().unwrap_or(name);
        self.names.get(&fold(stem(last))).copied()
    }

    /// Resolves a relative file path to an object id.
    ///
    /// Percent-decodes the href, drops a `#fragment`, joins it to the file's directory and
    /// normalizes it; tries the exact path, then with `.md` appended, then the bare href.
    fn path(&self, href: &str) -> Option<Uuid> {
        let href = percent_decode(href.split('#').next().unwrap_or(href));
        let joined = normalize_path(&join(self.dir, &href));
        self.paths
            .get(&joined)
            .or_else(|| self.paths.get(&format!("{joined}.md")))
            .or_else(|| self.paths.get(&normalize_path(&href)))
            .copied()
    }
}

/// Removes a leading `#` heading that repeats the title (SiYuan and Obsidian always write it).
///
/// Compares the folded heading text with the folded `title` and, when they match and the
/// heading is the very first block, removes it so the title is shown only once. Returns the
/// heading taken out of `blocks`, if any.
fn drop_title_heading(blocks: &mut Vec<Block>, title: &str) -> Option<Block> {
    if let Some(BlockKind::Heading { level: 1, content }) = blocks.first().map(|b| &b.kind) {
        if fold(&cs_model::plain_text(content)) == fold(title) {
            return Some(blocks.remove(0));
        }
    }
    None
}

/// Analyzes the files and prepares the tree to import.
///
/// Normalizes the paths and detects a common root folder, builds the directory tree (without
/// hidden files, asset folders and files that are not Markdown: they are reported as skipped,
/// except the images the texts refer to), then converts
/// every queued body and attaches it to the nodes. Returns the [`Plan`] with the root [`Node`],
/// the [`Report`] and the image files the texts refer to.
pub fn plan(files: Vec<SourceFile>) -> Plan {
    let report = Report::default();
    // Percorsi con `/`, senza `./` iniziale.
    let files: Vec<(String, String)> = files
        .into_iter()
        .map(|f| (normalize_path(&f.path.replace('\\', "/")), f.text))
        .filter(|(p, _)| !p.is_empty())
        .collect();
    // La cartella radice: il primo segmento comune a tutti i percorsi.
    let first: Option<String> = files.first().and_then(|(p, _)| p.split_once('/').map(|(a, _)| a.to_owned()));
    let common = first.filter(|r| files.iter().all(|(p, _)| p.starts_with(&format!("{r}/"))));
    let root_name = common.clone().unwrap_or_else(|| "Importazione".to_owned());

    let mut dirs: HashMap<String, Dir> = HashMap::new();
    dirs.insert(String::new(), Dir::default());
    // File non Markdown (o nascosti): ignorati, tranne le immagini citate dai testi.
    let mut skipped: Vec<String> = Vec::new();
    for (path, text) in files {
        let rel = match &common {
            Some(r) => path[r.len() + 1..].to_owned(),
            None => path,
        };
        let segs: Vec<&str> = rel.split('/').collect();
        let (name, parents) = segs.split_last().expect("percorso non vuoto");
        let hidden = segs.iter().any(|s| s.starts_with('.'))
            || parents.iter().any(|s| ASSET_DIRS.contains(&s.to_lowercase().as_str()));
        if hidden || !is_markdown(name) {
            skipped.push(rel.clone());
            continue;
        }
        // Tutte le cartelle intermedie.
        let mut dir = String::new();
        for p in parents {
            let child = join(&dir, p);
            dirs.entry(dir.clone()).or_default().subdirs.insert((*p).to_owned());
            dirs.entry(child.clone()).or_default();
            dir = child;
        }
        dirs.entry(dir).or_default().files.insert((*name).to_owned(), text);
    }

    let mut b = Builder { dirs, pending: Vec::new(), heading_names: HashMap::new(), paths: HashMap::new(), names: HashMap::new(), report };
    // Testo della radice: un suo index.md.
    let root_file = b.dirs.get_mut("").and_then(|d| {
        let idx = d.files.keys().find(|f| INDEX_FILES.contains(&f.to_lowercase().as_str())).cloned();
        idx.and_then(|f| d.files.remove(&f).map(|t| (f, t)))
    });
    let children = b.children("");
    let mut root = b.node(String::new(), root_file, &root_name, true, children);
    b.report.folders -= 1; // la radice non conta tra le cartelle importate

    // Seconda passata: il testo, ora che tutti gli id sono noti.
    let mut bodies: HashMap<Uuid, Vec<Block>> = HashMap::new();
    let mut images = BTreeSet::new();
    let prefix = common.as_deref().map(|c| format!("{c}/")).unwrap_or_default();
    for p in std::mem::take(&mut b.pending) {
        let links = Links { dir: &p.dir, paths: &b.paths, names: &b.names };
        let mut converted = convert(&p.text, &links);
        // Le immagini: il percorso, risolto rispetto al file, va in `source`.
        for block in &mut converted.blocks {
            visit_images(block, &mut |img| {
                if crate::markdown::is_remote(&img.src) {
                    converted.report.images_remote += 1;
                    return;
                }
                let decoded = crate::markdown::percent_decode(img.src.split(['?', '#']).next().unwrap_or(""));
                let path = if decoded.starts_with('/') { normalize_path(&decoded) } else { normalize_path(&join(&p.dir, &decoded)) };
                if !path.is_empty() {
                    let full = format!("{prefix}{path}");
                    images.insert(full.clone());
                    img.source = Some(full);
                }
            });
        }
        b.report.add(&converted.report);
        bodies.insert(p.id, converted.blocks);
    }
    /// Attaches the converted blocks to each node, dropping a repeated title heading.
    fn fill(node: &mut Node, bodies: &mut HashMap<Uuid, Vec<Block>>, names: &HashMap<Uuid, String>) {
        if let Some(mut blocks) = bodies.remove(&node.id) {
            let dropped = drop_title_heading(&mut blocks, &node.title);
            // Il titolo veniva da quel `#`: si ricorda, per dividere ai titoli 1 (`Node::split`).
            node.title_heading = dropped.zip(names.get(&node.id).cloned());
            node.body = Some(blocks);
        }
        node.children.iter_mut().for_each(|c| fill(c, bodies, names));
    }
    let names = std::mem::take(&mut b.heading_names);
    fill(&mut root, &mut bodies, &names);
    let mut report = b.report;
    for rel in skipped {
        if !images.contains(&format!("{prefix}{rel}")) {
            report.skipped_count += 1;
            if report.skipped.len() < SKIPPED_SHOWN {
                report.skipped.push(rel);
            }
        }
    }
    report.field_guess = crate::guess::guess_fields(&root);
    Plan { root, report, images }
}

/// Visits the images of a block and its descendants.
///
/// Calls `f` on the image itself, and recurses into blockquotes and list items; the other
/// block kinds are left alone.
pub fn visit_images(b: &mut Block, f: &mut impl FnMut(&mut cs_model::Image)) {
    match &mut b.kind {
        BlockKind::Image(img) => f(img),
        BlockKind::Quote { children } => children.iter_mut().for_each(|c| visit_images(c, f)),
        BlockKind::List { items, .. } => items.iter_mut().flat_map(|i| &mut i.children).for_each(|c| visit_images(c, f)),
        _ => {}
    }
}

/// Exposes `natural_cmp` to the integration tests.
#[cfg(test)]
pub(crate) fn natural_for_tests(a: &str, b: &str) -> Ordering {
    natural_cmp(a, b)
}
