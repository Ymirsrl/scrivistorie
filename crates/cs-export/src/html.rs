//! HTML: una pagina sola con il CSS incorporato, e lo stesso contenuto per l'EPUB.
//!
//! Il markup è HTML5 scritto in forma XML (tag vuoti chiusi, solo le entità `&amp;`,
//! `&lt;`, `&gt;`, `&quot;`), quindi vale anche come XHTML: l'EPUB usa le stesse funzioni.
//!
//! - Titoli `h1`…`h6`, paragrafi, `blockquote`, elenchi `ul`/`ol` annidati.
//! - Cambio di scena: `<p class="cambio-scena">* * *</p>`.
//! - Immagini: `<figure>` con `<img src="images/…">` e `<figcaption>`; la larghezza è la
//!   frazione scelta, al massimo la dimensione naturale a 150 dpi.
//! - Grassetto, corsivo, sottolineato, barrato, evidenziato, apice, pedice, codice e
//!   collegamenti con i tag HTML corrispondenti; i riferimenti `[[…]]` diventano il loro testo.
//! - Con i metadati: il titolo dell'opera in `<header>` e i campi della radice in un `<dl>`.

use std::fmt::Write as _;

use cs_model::{Block, BlockKind, Image, ListItem, Mark, Segment};
use serde_json::Value;

use crate::text::mark_rank;
use crate::zip::xml_escape as esc;
use crate::{layouts, toc_entries, ExportDoc, Layout, Options, Section};

/// The stylesheet of the exported page and of the EPUB: a single CSS block embedded in the
/// HTML, covering headings, paragraphs, quotes, the scene break, the table of contents, the
/// title page, images, tables, marks and a dark-mode variant via `prefers-color-scheme`.
pub(crate) const CSS: &str = "\
body { margin: 0 auto; max-width: 38em; padding: 2em 1.2em; font-family: Georgia, 'Times New Roman', serif; line-height: 1.55; color: #1d1d1d; background: #fff; }
h1, h2, h3, h4, h5, h6 { line-height: 1.25; margin: 1.6em 0 .6em; page-break-after: avoid; }
h1 { font-size: 1.8em; } h2 { font-size: 1.45em; } h3 { font-size: 1.2em; }
p { margin: 0 0 .7em; }
blockquote { margin: 1em 2em; font-style: italic; }
.cambio-scena { text-align: center; margin: 1.4em 0; letter-spacing: .3em; }
nav.indice { margin: 2em 0 3em; } nav.indice ol { list-style: none; padding-left: 1.2em; } nav.indice > ol { padding-left: 0; }
nav.indice li { margin: .25em 0; } nav.indice a { text-decoration: none; }
header.opera { text-align: center; margin: 2em 0 3em; }
header.opera h1 { font-size: 2.2em; }
dl.metadati { display: grid; grid-template-columns: auto 1fr; gap: .2em 1em; font-size: .9em; color: #555; text-align: left; max-width: 26em; margin: 1em auto; }
dl.metadati dt { font-weight: bold; } dl.metadati dd { margin: 0; }
code { font-family: 'Courier New', monospace; font-size: .92em; }
mark { background: #fff2a8; }
figure.immagine { margin: 1.4em 0; text-align: center; page-break-inside: avoid; }
figure.immagine img { height: auto; }
header.opera .sottotitolo { font-size: 1.3em; font-style: italic; margin: -.4em 0 .6em; }
header.opera .autore { font-size: 1.15em; margin: 0 0 1.2em; }
figure.copertina img { max-height: 70vh; width: auto; }
figure.immagine figcaption { font-size: .9em; font-style: italic; margin-top: .4em; }
table.tabella { border-collapse: collapse; margin: 1.2em 0; font-size: .95em; page-break-inside: avoid; }
table.tabella th, table.tabella td { border: 1px solid #999; padding: .3em .6em; vertical-align: top; text-align: left; }
table.tabella th { font-weight: bold; background: #f0f0f0; }
.immagine-mancante { text-align: center; color: #777; }
a { color: #0b57d0; }
@media (prefers-color-scheme: dark) { body { color: #e6e2da; background: #1b1a18; } a { color: #8ab4f8; } mark { background: #6b5a14; color: inherit; } dl.metadati { color: #aaa; } }
";

/// Exports the document as a self-contained HTML page: the whole `<!DOCTYPE html>` document
/// with the CSS embedded and, according to `options`, the metadata title block (in a
/// `<header>`) and the table of contents (after the first section).
///
/// The markup is HTML5 written in XML form (closed void tags, only the `&amp;`, `&lt;`,
/// `&gt;`, `&quot;` entities), so it also counts as XHTML and the same functions are reused
/// for the EPUB. Sections in a language different from the document's own are wrapped in a
/// `<div lang>` for screen readers and hyphenation.
pub fn to_html(doc: &ExportDoc, options: &Options) -> String {
    let title = doc.title().trim();
    let mut out = format!(
        "<!DOCTYPE html>\n<html lang=\"{}\">\n<head>\n<meta charset=\"utf-8\"/>\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"/>\n\
         <meta name=\"generator\" content=\"Scrivistorie\"/>\n<title>{}</title>\n<style>\n{CSS}</style>\n</head>\n<body>\n",
        esc(&doc.lang),
        esc(if title.is_empty() { crate::lingua::untitled(&doc.lang) } else { title })
    );
    if options.metadata {
        if let Some(root) = doc.sections.first() {
            out.push_str(&title_block(root));
        }
    }
    let lays = layouts(doc, options);
    let toc = toc_entries(doc, options, &lays);
    let langs = doc.section_langs();
    for (i, (s, layout)) in doc.sections.iter().zip(lays).enumerate() {
        if i == 1 && !toc.is_empty() {
            let items: Vec<(u8, String, String)> =
                toc.iter().map(|e| (e.level, e.title.clone(), format!("#{}", anchor(&doc.sections[e.index])))).collect();
            let items = nested_list(&items);
            let toc_title = crate::toc_title(doc);
            let _ = write!(out, "<nav class=\"indice\" aria-label=\"{toc_title}\">\n<h2>{toc_title}</h2>\n{items}</nav>\n");
        }
        // Una sezione in un'altra lingua la dichiara (lettori di schermo, sillabazione).
        if langs[i] != doc.lang {
            let _ = write!(out, "<div lang=\"{}\">\n{}</div>\n", esc(&langs[i]), section(s, layout, crate::lingua::untitled(&doc.lang)));
        } else {
            out.push_str(&section(s, layout, crate::lingua::untitled(&doc.lang)));
        }
    }
    out.push_str("</body>\n</html>\n");
    out
}

/// The anchor of a section's title (`s-<id>`), used both for the table-of-contents links and
/// for the headings' `id` attributes.
pub(crate) fn anchor(s: &Section) -> String {
    format!("s-{}", s.id)
}

/// Nested `<ol>` list of entries `(level, title, href)` for the table of contents.
///
/// Each level nests as its own `<ol>` inside the previous `<li>`; a level that jumps (from 1
/// to 3) nests by only one step. `href` and `title` are XML-escaped.
pub(crate) fn nested_list(entries: &[(u8, String, String)]) -> String {
    let mut out = String::from("<ol>\n");
    // Livelli aperti; per ognuno, se c'è una voce `<li>` ancora da chiudere.
    let mut stack: Vec<u8> = Vec::new();
    for (level, title, href) in entries {
        let level = *level;
        while stack.last().is_some_and(|l| *l > level) {
            stack.pop();
            out.push_str("</li>\n</ol>\n");
        }
        match stack.last() {
            Some(l) if *l == level => out.push_str("</li>\n"),
            Some(_) => out.push_str("\n<ol>\n"),
            None => {}
        }
        if stack.last() != Some(&level) {
            stack.push(level);
        }
        let _ = write!(out, "<li><a href=\"{}\">{}</a>", esc(href), esc(title));
    }
    for _ in 1..stack.len() {
        out.push_str("</li>\n</ol>\n");
    }
    if !stack.is_empty() {
        out.push_str("</li>\n");
    }
    out.push_str("</ol>\n");
    out
}

/// The title page: the cover image (restyled as `copertina`), the work title, the subtitle,
/// the author and the remaining metadata fields as a definition list, using the schema's
/// labels when the export knows them.
pub(crate) fn title_block(root: &Section) -> String {
    let mut out = String::from("<header class=\"opera\">\n");
    for b in &root.meta.cover {
        out.push_str(&cover(b));
    }
    let _ = writeln!(out, "<h1>{}</h1>", esc(root.title.trim()));
    if let Some(s) = &root.meta.subtitle {
        let _ = writeln!(out, "<p class=\"sottotitolo\">{}</p>", esc(s));
    }
    if let Some(a) = &root.meta.author {
        let _ = writeln!(out, "<p class=\"autore\">{}</p>", esc(a));
    }
    if !root.meta.fields.is_empty() {
        out.push_str("<dl class=\"metadati\">\n");
        for f in &root.meta.fields {
            let _ = writeln!(out, "<dt>{}</dt><dd>{}</dd>", esc(&f.label), esc(&f.text));
        }
        out.push_str("</dl>\n");
    }
    out.push_str("</header>\n");
    out
}

/// A cover image as HTML: the figure with the `copertina` class too.
fn cover(b: &Block) -> String {
    block(b, 0).replacen("<figure class=\"immagine", "<figure class=\"immagine copertina", 1)
}

/// One section as HTML: the optional scene break before, the cover of an inner section, the
/// title at the layout's heading level (anchored, `untitled` when the section has no title),
/// and the section's blocks with the layout's heading shift.
pub(crate) fn section(s: &Section, layout: Layout, untitled: &str) -> String {
    let mut out = String::new();
    if layout.scene_break_before {
        out.push_str(SCENE_BREAK);
    }
    if let Some(b) = s.inner_cover() {
        out.push_str(&cover(b));
    }
    if let Some(level) = layout.heading {
        let title = if s.title.trim().is_empty() { untitled } else { s.title.trim() };
        let _ = writeln!(out, "<h{level} id=\"{}\">{}</h{level}>", anchor(s), esc(title));
    }
    for b in &s.body {
        out.push_str(&block(b, layout.shift));
    }
    out
}

/// The HTML of a scene break: a centered paragraph with three spaced asterisks.
const SCENE_BREAK: &str = "<p class=\"cambio-scena\">* * *</p>\n";

/// One block as HTML (headings shifted by `shift`): paragraphs (empty ones dropped), quotes,
/// lists, scene breaks, images and tables.
///
/// Nested blocks (quote children, list items) are rendered recursively with the same shift;
/// unknown block kinds produce no output.
fn block(b: &Block, shift: u8) -> String {
    match &b.kind {
        BlockKind::Paragraph { content } => {
            let text = inline(content);
            if text.trim().is_empty() {
                String::new()
            } else {
                format!("<p>{text}</p>\n")
            }
        }
        BlockKind::Heading { level, content } => {
            let level = (*level as usize + shift as usize).clamp(1, 6);
            format!("<h{level}>{}</h{level}>\n", inline(content))
        }
        BlockKind::Quote { children } => {
            let inner: String = children.iter().map(|c| block(c, shift)).collect();
            if inner.is_empty() {
                String::new()
            } else {
                format!("<blockquote>\n{inner}</blockquote>\n")
            }
        }
        BlockKind::List { ordered, items } => list(*ordered, items, shift),
        BlockKind::SceneBreak => SCENE_BREAK.into(),
        BlockKind::Image(img) => figure(img),
        BlockKind::Table(t) => table(t),
        BlockKind::Unknown { .. } => String::new(),
    }
}

/// A table as HTML: the header row (when the table declares one) goes into `<thead>` with
/// `<th>` cells, the rest into `<tbody>`; rows shorter than the column count are padded with
/// empty cells.
fn table(t: &cs_model::Table) -> String {
    if t.rows.is_empty() {
        return String::new();
    }
    let cols = t.columns();
    let row = |cells: &[cs_model::TableCell], tag: &str| {
        let mut r = String::from("<tr>");
        for i in 0..cols {
            let text = cells.get(i).map(|c| inline(&c.content)).unwrap_or_default();
            let _ = write!(r, "<{tag}>{text}</{tag}>");
        }
        r.push_str("</tr>\n");
        r
    };
    let mut out = String::from("<table class=\"tabella\">\n");
    let mut rows = t.rows.iter();
    if t.header {
        if let Some(h) = rows.next() {
            let _ = write!(out, "<thead>\n{}</thead>\n", row(h, "th"));
        }
    }
    out.push_str("<tbody>\n");
    for r in rows {
        out.push_str(&row(r, "td"));
    }
    out.push_str("</tbody>\n</table>\n");
    out
}

/// An image as a `<figure>` with its caption; the width is the chosen fraction, capped at
/// the natural size at 150 dpi, and when the source is empty a "missing image" note with the
/// alternative text is emitted instead.
fn figure(img: &Image) -> String {
    if img.src.is_empty() {
        return format!("<p class=\"immagine-mancante\"><em>{}</em></p>\n", esc(&crate::images::missing_text(img)));
    }
    let percent = (img.size.fraction() * 100.0).round();
    let style = match crate::images::css_max_width(img) {
        Some(px) => format!("width: {percent}%; max-width: {px}px"),
        None => format!("width: {percent}%"),
    };
    let caption = inline(&img.caption);
    let caption =
        if caption.trim().is_empty() { String::new() } else { format!("<figcaption>{}</figcaption>\n", caption.trim()) };
    format!(
        "<figure class=\"immagine\">\n<img src=\"{}\" alt=\"{}\" style=\"{style}\"/>\n{caption}</figure>\n",
        esc(&img.src),
        esc(&img.alt)
    )
}

/// An ordered (`<ol>`) or unordered (`<ul>`) list as HTML: each item's inline content, then
/// its nested child blocks rendered recursively with the same heading shift.
fn list(ordered: bool, items: &[ListItem], shift: u8) -> String {
    let tag = if ordered { "ol" } else { "ul" };
    let mut out = format!("<{tag}>\n");
    for item in items {
        out.push_str("<li>");
        out.push_str(&inline(&item.content));
        if !item.children.is_empty() {
            out.push('\n');
            for c in &item.children {
                out.push_str(&block(c, shift));
            }
        }
        out.push_str("</li>\n");
    }
    let _ = writeln!(out, "</{tag}>");
    out
}

/// The opening and closing tags of a mark, or `None` for marks without a tag of their own
/// (`Mark::Other`) and for links whose `href` the exporter does not consider safe.
fn tags(m: &Mark) -> Option<(String, &'static str)> {
    Some(match m {
        Mark::Link { href } => (format!("<a href=\"{}\">", esc(crate::safe_href(href)?)), "</a>"),
        Mark::Strong => ("<strong>".into(), "</strong>"),
        Mark::Em => ("<em>".into(), "</em>"),
        Mark::Strike => ("<s>".into(), "</s>"),
        Mark::Underline => ("<u>".into(), "</u>"),
        Mark::Highlight => ("<mark>".into(), "</mark>"),
        Mark::Superscript => ("<sup>".into(), "</sup>"),
        Mark::Subscript => ("<sub>".into(), "</sub>"),
        Mark::Code => ("<code>".into(), "</code>"),
        Mark::Other(_) => return None,
    })
}

/// Inline content as HTML: marks become nested tags, closed and reopened across segment
/// boundaries where the next segment does not carry them (so emphasis/strong nesting stays
/// valid), and the text itself is XML-escaped with newlines turned into `<br/>`.
///
/// Reference segments render their anchor text; marks are ordered by [`mark_rank`] before
/// being opened.
fn inline(segments: &[Segment]) -> String {
    let mut out = String::new();
    let mut stack: Vec<Mark> = Vec::new();
    let close_to = |out: &mut String, stack: &mut Vec<Mark>, keep: &[Mark]| {
        let Some(i) = stack.iter().position(|m| !keep.contains(m)) else { return };
        while stack.len() > i {
            let m = stack.pop().expect("non vuoto");
            out.push_str(tags(&m).expect("solo mark con tag").1);
        }
    };
    for seg in segments {
        let (text, mut marks): (&str, Vec<Mark>) = match seg {
            Segment::Text(t) => (&t.text, t.marks.iter().filter(|m| tags(m).is_some()).cloned().collect()),
            Segment::Ref(r) => (&r.anchor, Vec::new()),
            Segment::Other(map) => match map.get("text") {
                Some(Value::String(s)) => (s.as_str(), Vec::new()),
                _ => continue,
            },
        };
        marks.sort_by_key(mark_rank);
        // Si chiude dal primo mark dello stack che non continua (o che è un altro link).
        let keep: Vec<Mark> = stack.iter().take_while(|m| marks.contains(m)).cloned().collect();
        close_to(&mut out, &mut stack, &keep);
        for m in &marks {
            if !stack.contains(m) {
                out.push_str(&tags(m).expect("filtrati").0);
                stack.push(m.clone());
            }
        }
        out.push_str(&esc(text).replace('\n', "<br/>"));
    }
    close_to(&mut out, &mut stack, &[]);
    out
}
