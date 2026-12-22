//! Analizza una cartella di Markdown come farebbe l'importazione, senza scrivere nulla:
//! stampa l'albero (fino a una certa profondità), il resoconto e, se richiesto, un file
//! riconvertito in Markdown per confrontarlo con l'originale.
//!
//! ```sh
//! cargo run -p cs-import --example analizza -- <cartella> [profondità] [chiave-del-file]
//! ```

use std::path::Path;

use cs_import::{plan, Node, SourceFile};

/// Collects the files of a folder as `SourceFile`s, with their relative paths.
///
/// Recursively walks `dir`; for every regular file the path relative to `base` is computed
/// (with `/` separators, even on Windows) and the text is read — files that cannot be read
/// are added with an empty text rather than failing. The result is appended to `out`.
fn walk(dir: &Path, base: &Path, out: &mut Vec<SourceFile>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            walk(&p, base, out);
        } else {
            let rel = p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
            let text = std::fs::read_to_string(&p).unwrap_or_default();
            out.push(SourceFile { path: rel, text });
        }
    }
}

/// Prints the subtree up to the given depth.
fn show(n: &Node, depth: usize, max: usize) {
    if depth > max {
        return;
    }
    let p = n.preview();
    println!(
        "{}{}{} ({} parole, {} figli)",
        "  ".repeat(depth),
        if n.is_folder { "▸ " } else { "· " },
        n.title,
        p.words,
        n.children.len()
    );
    for c in &n.children {
        show(c, depth + 1, max);
    }
}

/// Finds a node by key in the subtree.
fn find<'a>(n: &'a Node, key: &str) -> Option<&'a Node> {
    if n.key == key {
        return Some(n);
    }
    n.children.iter().find_map(|c| find(c, key))
}

/// Parses the arguments, plans the import, and prints the tree, the report and an optional
/// reconverted file for comparison.
///
/// Arguments: the folder to analyze, an optional maximum depth of the printed tree (1 by
/// default) and an optional node key: if given, that node is rebuilt as an object and
/// exported back to Markdown for comparison with the original. Also prints the analysis time
/// and the total object count. Panics on missing folder, unreadable entries and unknown keys
/// (it is a diagnostic example, not a library).
fn main() {
    let mut args = std::env::args().skip(1);
    let dir = std::path::PathBuf::from(args.next().expect("cartella"));
    let depth: usize = args.next().and_then(|d| d.parse().ok()).unwrap_or(1);
    let key = args.next();
    let parent = dir.parent().unwrap_or(Path::new(""));
    let mut files = Vec::new();
    walk(&dir, parent, &mut files);
    let started = std::time::Instant::now();
    let p = plan(files);
    println!("analisi in {} ms, {} oggetti", started.elapsed().as_millis(), p.root.count());
    show(&p.root, 0, depth);
    println!("{:#?}", p.report);
    if let Some(key) = key {
        let n = find(&p.root, &key).expect("chiave non trovata");
        let mut o = cs_model::Object::with_body("appunto");
        o.fields.insert("titolo".into(), serde_json::json!(n.title));
        o.body = n.body.clone();
        o.normalize();
        let doc = cs_export::ExportDoc::new(vec![(0, o)]);
        println!("----- {key} riconvertito -----\n{}", cs_export::to_markdown(&doc, &Default::default()));
    }
}
