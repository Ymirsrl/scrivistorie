//! Typst: the content as Typst markup, preceded by the layout template.
//!
//! The produced file is self-contained: the template text comes first, then
//! `#show: documento.with(...)` with the title and metadata of the root, then the content.
//! It compiles as is with `typst compile`, and the very same text is what the app
//! turns into the PDF.
//!
//! The content uses only standard Typst elements (headings, paragraphs, lists,
//! `quote`, `strong`, `emph`, `figure` and `image` for the images of the `images/` folder…)
//! plus `cambio-scena()`, which the template must define.
//! The look of everything (page, fonts, chapter titles, scene change) lives in the template:
//! see [`crate::template`]. The document language (also per section) drives the
//! `#set text(...)` hyphenation and quote rules through [`crate::lingua`].

use std::fmt::Write as _;

use cs_model::{Block, BlockKind, ListItem, Mark, Segment};
use serde_json::Value;

use crate::text::mark_rank;
use crate::{layouts, toc_entries, ExportDoc, Options};

/// Exports the document as Typst, with the template text `template` in front. The root title,
/// type and fields go to the `#show: documento.with(...)` call (the template decides how to
/// show them); the content follows with the headings, table of contents and language changes
/// derived from `options`, the layouts and the document's languages. Never fails.
pub fn to_typst(doc: &ExportDoc, options: &Options, template: &str) -> String {
    // Il titolo della radice va sempre al modello, che decide come mostrarlo.
    let options = Options { metadata: true, ..options.clone() };
    let mut out = String::new();
    out.push_str(template.trim_end());
    out.push_str("\n\n// --- Contenuto esportato da Scrivistorie ---\n\n");
    if let Some(root) = doc.sections.first() {
        let _ = writeln!(out, "#show: documento.with(");
        let _ = writeln!(out, "  titolo: {},", string(&root.title));
        let _ = writeln!(out, "  tipo: {},", string(&root.type_key));
        let mut meta = Vec::new();
        // La lingua del documento (anche ereditata), per i modelli che la vogliono usare.
        meta.push(format!("\"lingua\": {}", string(&doc.lang)));
        for (k, v) in &root.fields {
            if cs_model::TITLE_FIELDS.contains(&k.as_str()) || k == "lingua" || k == "autore" {
                continue;
            }
            // La copertina: il percorso dell'immagine nel documento esportato, se c'è.
            if k == "copertina" {
                if let Some(c) = &doc.cover {
                    meta.push(format!("{}: {}", string(k), string(&crate::images::output_path(c, crate::Format::Typst))));
                }
                continue;
            }
            if let Some(v) = value(v) {
                meta.push(format!("{}: {v}", string(k)));
            }
        }
        // Gli autori: `autore` in una riga (i modelli scritti quando era un testo solo
        // continuano a funzionare) e `autori` come elenco.
        if !root.meta.authors.is_empty() {
            let list: Vec<String> = root.meta.authors.iter().map(|a| string(a)).collect();
            meta.push(format!("\"autore\": {}", string(&root.meta.authors.join(", "))));
            meta.push(format!("\"autori\": ({},)", list.join(", ")));
        }
        // `(:)` è il dizionario vuoto; `(a: 1,)` con la virgola resta un dizionario.
        let meta = if meta.is_empty() { "(:)".to_owned() } else { format!("({},)", meta.join(", ")) };
        let _ = writeln!(out, "  metadati: {meta},");
        out.push_str(")\n");
        // Sillabazione e virgolette nella lingua del documento, anche se il modello ne indica
        // un'altra (le regole dentro il corpo vincono su quelle del modello).
        let _ = writeln!(out, "#set text({})", crate::lingua::typst_text(&doc.lang));
    }
    let mut parts: Vec<String> = Vec::new();
    let lays = layouts(doc, &options);
    let toc = toc_entries(doc, &options, &lays);
    let langs = doc.section_langs();
    let mut current_lang = doc.lang.clone();
    for (i, (s, layout)) in doc.sections.iter().zip(lays).enumerate() {
        // Una sezione in un'altra lingua: da qui in poi vale la sua.
        if langs[i] != current_lang {
            current_lang = langs[i].clone();
            parts.push(format!("#set text({})", crate::lingua::typst_text(&current_lang)));
        }
        // L'indice di Typst, con i numeri di pagina, su una pagina sua.
        if i == 1 && !toc.is_empty() {
            let depth = toc.iter().map(|e| e.level).max().unwrap_or(1);
            let toc_title = crate::toc_title(doc);
            parts.push(format!(
                "#pagebreak(weak: true)\n#outline(title: [{toc_title}], depth: {depth})\n#pagebreak(weak: true)"
            ));
        }
        if layout.scene_break_before {
            parts.push("#cambio-scena()".into());
        }
        // La copertina di un capitolo o di un racconto, prima del titolo.
        if let Some(BlockKind::Image(img)) = s.inner_cover().map(|b| &b.kind) {
            parts.push(section_cover(img));
        }
        if let Some(level) = layout.heading {
            let title = if s.title.trim().is_empty() { crate::lingua::untitled(&doc.lang).to_owned() } else { escape(&s.title) };
            parts.push(format!("{} {}", "=".repeat(level as usize), title.replace('\n', " ")));
        }
        for b in &s.body {
            if let Some(t) = block(b, layout.shift) {
                parts.push(t);
            }
        }
    }
    if !parts.is_empty() {
        out.push('\n');
        out.push_str(&parts.join("\n\n"));
    }
    out.push('\n');
    out
}

/// A Typst string in quotes: `"` and `\` are escaped, newlines, carriage returns and tabs
/// become `\n`, `\r`, `\t`, and control characters become `\u{…}`. Used for the metadata
/// strings and the image paths.
pub(crate) fn string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{{{:x}}}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A simple field value as a Typst literal: strings (through [`string`]), booleans and
/// numbers; `None` for lists and objects, which cannot be written as literals and are skipped
/// by the caller.
fn value(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(string(s)),
        Value::Bool(b) => Some(b.to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// The Typst markup of a block, or `None` for a block that produces no output (an empty
/// paragraph, heading or quote, or a table without rows). Headings inside the text are raised
/// by `shift`; unknown block types become a comment with their type name.
fn block(b: &Block, shift: u8) -> Option<String> {
    match &b.kind {
        BlockKind::Paragraph { content } => {
            let text = inline(content);
            (!text.trim().is_empty()).then(|| escape_line_start(&text))
        }
        BlockKind::Heading { level, content } => {
            let text = inline(content);
            let level = (*level as usize + shift as usize).clamp(1, 6);
            (!text.trim().is_empty()).then(|| format!("{} {}", "=".repeat(level), text.trim()))
        }
        BlockKind::Quote { children } => {
            let inner = blocks(children, shift);
            (!inner.is_empty()).then(|| format!("#quote(block: true)[\n{inner}\n]"))
        }
        BlockKind::List { ordered, items } => Some(list(*ordered, items, shift)),
        BlockKind::SceneBreak => Some("#cambio-scena()".into()),
        BlockKind::Image(img) => Some(image(img)),
        BlockKind::Table(t) => (!t.rows.is_empty()).then(|| table(t)),
        BlockKind::Unknown { type_name, .. } => {
            Some(format!("// blocco di tipo {} non esportato", string(type_name)))
        }
    }
}

/// A table as Typst markup: columns of equal width (`1fr` repeated), cells aligned top-left,
/// and the header row, when there is one, wrapped in `table.header` and bold (it repeats if
/// the table flows onto a new page). Missing cells become empty blocks.
fn table(t: &cs_model::Table) -> String {
    let cols = t.columns().max(1);
    let cell = |c: Option<&cs_model::TableCell>| format!("[{}]", c.map(|c| inline(&c.content).trim().to_owned()).unwrap_or_default());
    let mut out = format!("#table(\n  columns: (1fr,) * {cols},\n  inset: 6pt,\n  align: left + top,\n");
    let mut rows = t.rows.iter();
    if t.header {
        if let Some(h) = rows.next() {
            let parts: Vec<String> = (0..cols).map(|i| format!("strong{}", cell(h.get(i)))).collect();
            let _ = writeln!(out, "  table.header({}),", parts.join(", "));
        }
    }
    for r in rows {
        let parts: Vec<String> = (0..cols).map(|i| cell(r.get(i))).collect();
        let _ = writeln!(out, "  {},", parts.join(", "));
    }
    out.push(')');
    out
}

/// An image as a `figure` without a number, with the caption. The width is the chosen
/// fraction of the text, but no more than the natural size at 150 dpi (`layout` gives the
/// available width); SVG images have no natural-size cap. If the image is missing, the
/// alternative text is written in italics instead.
fn image(img: &cs_model::Image) -> String {
    if img.src.is_empty() {
        return format!("#align(center, emph({}))", string(&crate::images::missing_text(img)));
    }
    let fraction = img.size.fraction();
    let natural = img.width.filter(|_| !img.src.ends_with(".svg")).map(|w| f64::from(w) / 150.0);
    let width = match natural {
        Some(inches) => format!("calc.min(size.width * {fraction:.4}, {inches:.3}in)"),
        None => format!("size.width * {fraction:.4}"),
    };
    let alt = if img.alt.trim().is_empty() { String::new() } else { format!(", alt: {}", string(img.alt.trim())) };
    let caption = inline(&img.caption);
    let caption = if caption.trim().is_empty() { String::new() } else { format!(",\n  caption: [{}]", caption.trim()) };
    format!(
        "#figure(\n  layout(size => image({}, width: {width}{alt})),\n  numbering: none{caption},\n)",
        string(&img.src)
    )
}

/// The cover of an inner section: a page break, then a `figure` of kind `"copertina"` with the
/// image as large as the page allows. The templates choose how to show it with
/// `#show figure.where(kind: "copertina"): …` (or leave it out with `none`). If the image is
/// missing, the alternative text is written in italics instead.
fn section_cover(img: &cs_model::Image) -> String {
    let body = if img.src.is_empty() {
        format!("emph({})", string(&crate::images::missing_text(img)))
    } else {
        let alt = if img.alt.trim().is_empty() { String::new() } else { format!(", alt: {}", string(img.alt.trim())) };
        format!("layout(size => image({}, width: size.width, height: size.height * 0.9, fit: \"contain\"{alt}))", string(&img.src))
    };
    format!("#pagebreak(weak: true)\n#figure(kind: \"copertina\", supplement: none, numbering: none, outlined: false, {body})")
}

/// The joined markup of a list of blocks, separated by blank lines; blocks that produce no
/// output (see [`block`]) are skipped.
fn blocks(list: &[Block], shift: u8) -> String {
    list.iter().filter_map(|b| block(b, shift)).collect::<Vec<_>>().join("\n\n")
}

/// The markup of a list, ordered (`+`) or not (`-`), with its children indented two spaces
/// under the marker. Nested lists follow their item directly; the other child blocks are
/// separated by a blank line.
fn list(ordered: bool, items: &[ListItem], shift: u8) -> String {
    let marker = if ordered { "+ " } else { "- " };
    let mut out = Vec::new();
    for item in items {
        let mut text = escape_line_start(&inline(&item.content));
        for child in &item.children {
            let Some(t) = block(child, shift) else { continue };
            let sep = if matches!(child.kind, BlockKind::List { .. }) { "\n" } else { "\n\n" };
            text.push_str(sep);
            text.push_str(&t);
        }
        // Il contenuto della voce è rientrato di due spazi rispetto al segno.
        let mut lines = text.split('\n');
        let mut s = format!("{marker}{}", lines.next().unwrap_or(""));
        for l in lines {
            s.push('\n');
            if !l.is_empty() {
                s.push_str("  ");
                s.push_str(l);
            }
        }
        out.push(s);
    }
    out.join("\n")
}

/// Escapes the characters that have a meaning in the Typst markup (`\`, `#`, `*`, `_`, `` ` ``,
/// `$`, `<`, `>`, `@`, `[`, `]`, `~`, `/`), writing a backslash in front of each; newlines
/// become `#linebreak()`. Used for all the text except code, which goes into `#raw(…)`.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' | '#' | '*' | '_' | '`' | '$' | '<' | '>' | '@' | '[' | ']' | '~' | '/' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str("#linebreak()"),
            _ => out.push(c),
        }
    }
    out
}

/// Frees a paragraph start that Typst would otherwise read as syntax: a leading `=`, `-` or
/// `+` (heading, list, glossary) and a leading "number." (ordered list) get a backslash,
/// with the leading whitespace kept. Every other start is returned unchanged.
fn escape_line_start(s: &str) -> String {
    let t = s.trim_start();
    let lead = &s[..s.len() - t.len()];
    if t.starts_with('=') || t.starts_with('-') || t.starts_with('+') {
        return format!("{lead}\\{t}");
    }
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && t[digits..].starts_with('.') {
        return format!("{lead}{}\\{}", &t[..digits], &t[digits..]);
    }
    s.to_owned()
}

/// The opening call for a mark (`#strong[`, `#emph[`, …), or `None` for code and unknown
/// marks, which are handled differently (see [`inline`]). Links write the sanitized href
/// (see [`crate::safe_href`]).
fn opener(m: &Mark) -> Option<String> {
    Some(match m {
        Mark::Strong => "#strong[".into(),
        Mark::Em => "#emph[".into(),
        Mark::Strike => "#strike[".into(),
        Mark::Underline => "#underline[".into(),
        Mark::Highlight => "#highlight[".into(),
        Mark::Superscript => "#super[".into(),
        Mark::Subscript => "#sub[".into(),
        Mark::Link { href } => format!("#link({})[", string(crate::safe_href(href)?)),
        Mark::Code | Mark::Other(_) => return None,
    })
}

/// The inline content as Typst markup: marks become nested calls (e.g.
/// `#strong[#emph[…]]`), sorted by [`mark_rank`] and without
/// duplicates; code becomes `#raw("…")`; references and unknown segments contribute their
/// text (escaped), and the marks are closed across the segment boundaries. A `;` is inserted
/// after a closing `]` when a `.`, `(` or `[` would otherwise be read as the continuation of
/// the call.
fn inline(segments: &[Segment]) -> String {
    let mut out = String::new();
    let mut stack: Vec<Mark> = Vec::new();
    // Chiude i mark che non sono in `keep`. Dopo `]` un punto o una parentesi verrebbero
    // letti come seguito dell'espressione (`#strong[a].b`): il punto e virgola la chiude.
    let close_to = |out: &mut String, stack: &mut Vec<Mark>, keep: &[Mark], next: Option<char>| {
        let Some(i) = stack.iter().position(|m| !keep.contains(m)) else { return };
        while stack.len() > i {
            stack.pop();
            out.push(']');
        }
        if matches!(next, Some('.' | '(' | '[')) {
            out.push(';');
        }
    };
    for seg in segments {
        match seg {
            Segment::Text(t) => {
                let mut marks: Vec<Mark> =
                    t.marks.iter().filter(|m| opener(m).is_some() || **m == Mark::Code).cloned().collect();
                marks.sort_by_key(mark_rank);
                let code = marks.contains(&Mark::Code);
                let first = if code { Some('#') } else { t.text.chars().next() };
                close_to(&mut out, &mut stack, &marks, first);
                for m in marks.iter().filter(|m| **m != Mark::Code) {
                    if !stack.contains(m) {
                        out.push_str(&opener(m).expect("filtrati sopra"));
                        stack.push(m.clone());
                    }
                }
                if code {
                    let _ = write!(out, "#raw({})", string(&t.text));
                    // `#raw("x")` seguito da testo che inizia con `.`, `(` o `[`.
                    out.push(';');
                } else {
                    out.push_str(&escape(&t.text));
                }
            }
            Segment::Ref(r) => {
                close_to(&mut out, &mut stack, &[], r.anchor.chars().next());
                out.push_str(&escape(&r.anchor));
            }
            Segment::Other(map) => {
                if let Some(Value::String(text)) = map.get("text") {
                    close_to(&mut out, &mut stack, &[], text.chars().next());
                    out.push_str(&escape(text));
                }
            }
        }
    }
    close_to(&mut out, &mut stack, &[], None);
    out
}

/// [`inline`], exposed to the tests (the function itself is private).
#[cfg(test)]
pub(crate) fn inline_for_tests(segments: &[Segment]) -> String {
    inline(segments)
}
