//! Markdown: CommonMark with GFM strikethrough.
//!
//! Choices:
//! - bold `**`, italic `*`, strikethrough `~~`, backtick code;
//! - underline, highlight, superscript and subscript do not exist in CommonMark: they
//!   become `<u>`, `<mark>`, `<sup>`, `<sub>`, which Markdown readers and Pandoc
//!   understand;
//! - references to other objects become their text;
//! - a scene break is a horizontal rule `* * *`;
//! - where a Markdown delimiter would not be recognized (e.g. `**` between a letter and
//!   a quote) the corresponding HTML tag is used instead.

use cs_model::{Block, BlockKind, ListItem, Mark, Segment};
use serde_json::Value;

use crate::text::{mark_rank, split_ws};
use crate::{layouts, toc_entries, ExportDoc, Options, TocEntry};

/// Exports the document to Markdown.
///
/// Concatenates the optional YAML front matter, the table of contents (inserted after
/// the first section when enabled by `options`), and per section the scene break,
/// heading and rendered blocks. The result always ends with a single newline.
pub fn to_markdown(doc: &ExportDoc, options: &Options) -> String {
    let mut parts: Vec<String> = Vec::new();
    if options.metadata {
        if let Some(root) = doc.sections.first() {
            parts.push(front_matter(&root.title, &root.type_key, &root.fields));
        }
    }
    let lays = layouts(doc, options);
    let toc = toc_entries(doc, options, &lays);
    for (i, (s, layout)) in doc.sections.iter().zip(lays).enumerate() {
        if i == 1 && !toc.is_empty() {
            parts.push(toc_list(&toc, crate::toc_title(doc)));
        }
        if layout.scene_break_before {
            parts.push("* * *".into());
        }
        // La copertina di un capitolo o di un racconto, prima del titolo.
        if let Some(md) = s.inner_cover().and_then(|b| block(b, 0)) {
            parts.push(md);
        }
        if let Some(level) = layout.heading {
            let title = if s.title.trim().is_empty() { crate::lingua::untitled(&doc.lang).to_owned() } else { escape(&s.title) };
            parts.push(format!("{} {}", "#".repeat(level as usize), title));
        }
        for b in &s.body {
            if let Some(md) = block(b, layout.shift) {
                parts.push(md);
            }
        }
    }
    let mut out = parts.join("\n\n");
    out.push('\n');
    out
}

/// The table of contents: a list of links to the headings, indented by level. The anchors
/// are the ones GitHub and most viewers generate (see [`slug`]).
///
/// Duplicate titles get `-1`, `-2`, … suffixes; the indentation is two spaces per level
/// below the shallowest heading present.
fn toc_list(entries: &[TocEntry], toc_title: &str) -> String {
    let top = entries.iter().map(|e| e.level).min().unwrap_or(1);
    let mut seen = std::collections::HashMap::new();
    let mut out = format!("**{toc_title}**\n");
    for e in entries {
        let base = slug(&e.title);
        let n = seen.entry(base.clone()).or_insert(0usize);
        let anchor = if *n == 0 { base.clone() } else { format!("{base}-{n}") };
        *n += 1;
        let indent = "  ".repeat((e.level - top) as usize);
        out.push_str(&format!("\n{indent}- [{}](#{anchor})", escape(&e.title)));
    }
    out
}

/// A heading anchor the GitHub way: lowercase, spaces to dashes, punctuation removed
/// (letters, digits, `-` and `_` remain, accented letters too).
///
/// The output is already safe to embed: it only ever contains lowercase letters,
/// digits, `-` and `_`.
pub(crate) fn slug(title: &str) -> String {
    title
        .trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}

/// YAML metadata. Strings are written as JSON strings, which YAML accepts as-is.
///
/// Always writes `title` and `type`; then the remaining string/number/bool fields and lists
/// of strings (as `["a", "b"]`), with
/// keys quoted when they are not alphanumeric/`_`/`-`. Title-like fields (per
/// [`cs_model::TITLE_FIELDS`]) and the two already-written fields are skipped.
fn front_matter(title: &str, type_key: &str, fields: &std::collections::BTreeMap<String, Value>) -> String {
    let mut out = String::from("---\n");
    let mut line = |k: &str, v: &Value| {
        let key = if k.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-') && !k.is_empty() {
            k.to_owned()
        } else {
            Value::from(k).to_string()
        };
        out.push_str(&format!("{key}: {v}\n"));
    };
    line("title", &Value::from(title));
    line("type", &Value::from(type_key));
    for (k, v) in fields {
        if cs_model::TITLE_FIELDS.contains(&k.as_str()) || k == "title" || k == "type" {
            continue;
        }
        // Anche gli elenchi di testi (autori, alias), come `["Anna Rossi", "Bruno Bianchi"]`:
        // l'importazione Markdown li rilegge come elenchi.
        let text_list = matches!(v, Value::Array(a) if !a.is_empty() && a.iter().all(Value::is_string));
        if text_list || matches!(v, Value::String(_) | Value::Number(_) | Value::Bool(_)) {
            line(k, v);
        }
    }
    out.push_str("---");
    out
}

/// A block in Markdown, or `None` if it produces nothing (empty paragraph).
///
/// Headings shift their level by `shift` (clamped to 1–6); unknown block types become
/// an HTML comment naming the unexported block.
fn block(b: &Block, shift: u8) -> Option<String> {
    match &b.kind {
        BlockKind::Paragraph { content } => {
            let text = inline(content);
            (!text.trim().is_empty()).then(|| escape_line_start(&text))
        }
        BlockKind::Heading { level, content } => {
            let text = inline(content);
            let level = (*level as usize + shift as usize).clamp(1, 6);
            (!text.trim().is_empty()).then(|| format!("{} {}", "#".repeat(level), text.trim()))
        }
        BlockKind::Quote { children } => {
            let inner = blocks(children, shift);
            (!inner.is_empty()).then(|| prefix_lines(&inner, "> ", "> ", ">"))
        }
        BlockKind::List { ordered, items } => Some(list(*ordered, items, shift)),
        BlockKind::SceneBreak => Some("* * *".into()),
        BlockKind::Image(img) => Some(image(img)),
        BlockKind::Table(t) => (!t.rows.is_empty()).then(|| table(t)),
        BlockKind::Unknown { type_name, .. } => {
            Some(format!("<!-- blocco di tipo \"{}\" non esportato -->", type_name.replace("--", "- -")))
        }
    }
}

/// An image: `![alt](images/nome.jpg)`, with the caption in italics on the line below
/// (same paragraph); if missing, the alt text in italics.
///
/// The alt text is escaped for `[`/`]`/backslash. With no `src` the image is missing
/// and renders as its missing-image text in italics; an already-italic caption is not
/// wrapped in emphasis again.
fn image(img: &cs_model::Image) -> String {
    if img.src.is_empty() {
        return format!("*{}*", escape(&crate::images::missing_text(img)));
    }
    let alt = img.alt.replace('\n', " ").replace('\\', "\\\\").replace('[', "\\[").replace(']', "\\]");
    let mut out = format!("![{alt}]({})", link_target(&img.src));
    let caption = inline(&img.caption);
    if !caption.trim().is_empty() {
        let has_em = img.caption.iter().any(|s| matches!(s, Segment::Text(t) if t.marks.contains(&Mark::Em)));
        let caption = caption.trim().replace('\n', " ");
        // Riga nuova nello stesso paragrafo (a capo forzato), in corsivo se la didascalia non
        // ne ha già.
        out.push_str("\\\n");
        out.push_str(&if has_em { caption } else { format!("*{caption}*") });
    }
    out
}

/// A GFM table. Without a header row the first row is empty (GFM always needs one);
/// `|` is escaped and line breaks inside cells become `<br>`.
///
/// Cells missing from short rows are rendered empty; the separator line always has one
/// `---` cell per column.
fn table(t: &cs_model::Table) -> String {
    let cols = t.columns().max(1);
    let cell = |c: Option<&cs_model::TableCell>| {
        c.map(|c| inline(&c.content).trim().replace('|', "\\|").replace('\n', "<br>")).unwrap_or_default()
    };
    let line = |cells: &[cs_model::TableCell]| {
        let parts: Vec<String> = (0..cols).map(|i| cell(cells.get(i))).collect();
        format!("| {} |", parts.join(" | "))
    };
    let mut out = Vec::new();
    let mut rows = t.rows.iter();
    match (t.header, rows.clone().next()) {
        (true, Some(h)) => {
            out.push(line(h));
            rows.next();
        }
        _ => out.push(format!("|{}", " |".repeat(cols))),
    }
    out.push(format!("|{}", " --- |".repeat(cols)));
    out.extend(rows.map(|r| line(r)));
    out.join("\n")
}

/// A list of blocks rendered by `block`, joined with blank lines.
///
/// Blocks that render to `None` are dropped from the result.
fn blocks(list: &[Block], shift: u8) -> String {
    list.iter().filter_map(|b| block(b, shift)).collect::<Vec<_>>().join("\n\n")
}

/// A list: markers, padding for nested items, and child blocks on their own lines.
///
/// Ordered lists are numbered 1..; nested lists can sit on the next line, other child
/// blocks need a blank line. Every produced line is prefixed with the marker or with
/// matching padding.
fn list(ordered: bool, items: &[ListItem], shift: u8) -> String {
    let mut out = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let marker = if ordered { format!("{}. ", i + 1) } else { "- ".to_owned() };
        let pad = " ".repeat(marker.len());
        let mut text = escape_line_start(&inline(&item.content));
        for child in &item.children {
            let Some(md) = block(child, shift) else { continue };
            // Una lista annidata può stare sulla riga successiva; gli altri blocchi
            // hanno bisogno di una riga vuota.
            let sep = if matches!(child.kind, BlockKind::List { .. }) { "\n" } else { "\n\n" };
            text.push_str(sep);
            text.push_str(&md);
        }
        out.push(prefix_lines(&text, &marker, &pad, ""));
    }
    out.join("\n")
}

/// Puts `first` in front of the first line, `rest` in front of the others, and `empty` on
/// empty lines.
///
/// Used for blockquotes (`> ` prefixes) and lists; empty lines keep the caller's
/// `empty` marker so the construct does not break mid-way.
fn prefix_lines(text: &str, first: &str, rest: &str, empty: &str) -> String {
    let mut out = String::new();
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        if line.is_empty() && i > 0 {
            out.push_str(empty);
        } else {
            out.push_str(if i == 0 { first } else { rest });
            out.push_str(line);
        }
    }
    out
}

// --- testo -----------------------------------------------------------------------

/// Characters with a meaning in Markdown anywhere in the line are backslash-escaped.
///
/// Backslash, backtick, `*`, `_`, `[`, `]`, `<`, `>`, `~`, and newlines within a
/// paragraph (which become a forced line break: backslash + newline).
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '~' => {
                out.push('\\');
                out.push(c);
            }
            // Un a capo dentro un paragrafo resta un a capo.
            '\n' => out.push_str("\\\n"),
            _ => out.push(c),
        }
    }
    out
}

/// A line start that would be read as a heading, quote, list or horizontal rule.
///
/// Escapes the first meaningful character when the trimmed start is `#`, `+`, `-`,
/// `=`, `|`, or an ordered-list prefix like `1. ` / `1)`. Leading whitespace is kept
/// intact.
fn escape_line_start(s: &str) -> String {
    let t = s.trim_start();
    let lead = &s[..s.len() - t.len()];
    if t.starts_with('#')
        || t.starts_with('+')
        || t.starts_with('-')
        || t.starts_with('=')
        || t.starts_with('|')
    {
        return format!("{lead}\\{t}");
    }
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && digits <= 9 {
        let after = &t[digits..];
        if after.starts_with(". ") || after.starts_with(") ") || after == "." || after == ")" {
            return format!("{lead}{}\\{after}", &t[..digits]);
        }
    }
    s.to_owned()
}

/// `true` for a punctuation character (neither alphanumeric nor whitespace).
///
/// The punctuation check CommonMark applies around emphasis delimiters.
fn is_punct(c: char) -> bool {
    !c.is_alphanumeric() && !c.is_whitespace()
}

/// An open mark: where its delimiter sits in the produced text and whether it was
/// written as Markdown or HTML.
///
/// The stack records these so a closing delimiter can be placed exactly after the last
/// affected character and so an opener written as Markdown can be upgraded to HTML on
/// the fly when the surroundings would make it ambiguous.
struct Open {
    /// The mark being opened.
    mark: Mark,
    /// Position of the (already written) opening delimiter in `Inline::out`.
    pos: usize,
    /// Whether the opening delimiter is HTML rather than Markdown.
    html: bool,
}

/// The inline renderer state: the output produced so far and the stack of open marks.
struct Inline {
    /// The output text accumulated so far.
    out: String,
    /// The marks currently open.
    stack: Vec<Open>,
    /// Length of `out` right after the last closing delimiter.
    closed_at: usize,
}

/// The last character before the run of `*`/`~` delimiters ending `s`: CommonMark judges the
/// whole run, looking at the characters on either side.
///
/// Walks back over the trailing `*`/`~` run (a delimiter escaped as text after a
/// backslash counts as that delimiter) and returns the character before it, if any.
fn before_delims(s: &str) -> Option<char> {
    let mut chars = s.chars().rev().peekable();
    while let Some(&c) = chars.peek() {
        if c != '*' && c != '~' {
            break;
        }
        chars.next();
        if chars.peek() == Some(&'\\') {
            return Some(c); // delimitatore scritto come testo: "\*"
        }
    }
    chars.next()
}

/// The Markdown delimiter pair for a mark, if it has one.
///
/// Only `Strong`, `Em` and `Strike` have native Markdown delimiters; every other mark
/// is rendered in HTML ([`html_delims`]).
fn md_delims(m: &Mark) -> Option<(&'static str, &'static str)> {
    match m {
        Mark::Strong => Some(("**", "**")),
        Mark::Em => Some(("*", "*")),
        Mark::Strike => Some(("~~", "~~")),
        _ => None,
    }
}

/// The HTML tag (or link) delimiters for a mark.
///
/// Maps to `<strong>`, `<em>`, `<del>`, `<u>`, `<mark>`, `<sup>`, `<sub>`; links are
/// `[` and `](href)`; code, unknown marks and links with an unsafe address
/// ([`crate::safe_href`]) have no delimiters at all: the text stays.
fn html_delims(m: &Mark) -> (String, String) {
    let tag = match m {
        Mark::Strong => "strong",
        Mark::Em => "em",
        Mark::Strike => "del",
        Mark::Underline => "u",
        Mark::Highlight => "mark",
        Mark::Superscript => "sup",
        Mark::Subscript => "sub",
        Mark::Link { href } => match crate::safe_href(href) {
            Some(href) => return ("[".into(), format!("]({})", link_target(href))),
            None => return (String::new(), String::new()),
        },
        Mark::Code | Mark::Other(_) => return (String::new(), String::new()),
    };
    (format!("<{tag}>"), format!("</{tag}>"))
}

/// The link target, wrapped in angle brackets when it contains spaces or parentheses.
///
/// `<` and `>` inside are percent-encoded so the target stays parseable. The scheme is checked
/// by the caller ([`html_delims`]).
fn link_target(href: &str) -> String {
    if href.contains([' ', '(', ')', '<', '>']) {
        format!("<{}>", href.replace('<', "%3C").replace('>', "%3E"))
    } else {
        href.to_owned()
    }
}

impl Inline {
    /// Closes the open marks not in `keep` (and those opened after them). `next` is the first
    /// character that will follow.
    ///
    /// Trailing whitespace is moved outside the delimiters (`**word** `, not
    /// `**word **`). A closing delimiter that would land between a punctuation character
    /// and a letter is written as the HTML closing tag, and the matching opener is
    /// retroactively upgraded, because CommonMark would not read it as a close.
    fn close_to(&mut self, keep: &[Mark], next: Option<char>) {
        let Some(i) = self.stack.iter().position(|o| !keep.contains(&o.mark)) else { return };
        // Gli spazi finali vanno fuori dai delimitatori: "**parola** " e non "**parola **".
        let trimmed_len = self.out.trim_end().len();
        let ws = self.out.split_off(trimmed_len);
        while self.stack.len() > i {
            let open = self.stack.pop().expect("la pila ha almeno i+1 elementi");
            let mut html = open.html;
            if let (false, Some((md_open, _))) = (html, md_delims(&open.mark)) {
                // "**«ciao»**parola": un delimitatore dopo una punteggiatura e prima di una
                // lettera non chiude. Si passa ai tag HTML, anche per l'apertura.
                let last = before_delims(&self.out);
                let next = if ws.is_empty() { next } else { Some(' ') };
                if last.is_some_and(is_punct) && next.is_some_and(char::is_alphanumeric) {
                    let (h_open, _) = html_delims(&open.mark);
                    self.out.replace_range(open.pos..open.pos + md_open.len(), &h_open);
                    html = true;
                }
            }
            let close = match (html, md_delims(&open.mark)) {
                (false, Some((_, c))) => c.to_owned(),
                _ => html_delims(&open.mark).1,
            };
            self.out.push_str(&close);
        }
        self.closed_at = self.out.len();
        self.out.push_str(&ws);
    }

    /// Opens a mark, using HTML delimiters when Markdown ones would be ambiguous.
    ///
    /// Decided by: whether the mark has no Markdown delimiters at all, whether a close
    /// right before with the same delimiter character would confuse the parser
    /// (`***a****b*`), or whether an opener between a letter and a punctuation
    /// character would not open.
    fn open(&mut self, mark: Mark, first: Option<char>) {
        let pos = self.out.len();
        let html = match md_delims(&mark) {
            None => true,
            Some((d, _)) => {
                let d0 = d.chars().next();
                // "***a****b*": una chiusura seguita da un'apertura con lo stesso carattere si confonde.
                (self.closed_at == pos && self.out.chars().last() == d0)
                    // "parola**«ciao»**": dopo una lettera e prima di una punteggiatura non apre.
                    || (before_delims(&self.out).is_some_and(char::is_alphanumeric) && first.is_some_and(is_punct))
            }
        };
        let text = match (html, md_delims(&mark)) {
            (false, Some((o, _))) => o.to_owned(),
            _ => html_delims(&mark).0,
        };
        self.out.push_str(&text);
        self.stack.push(Open { mark, pos, html });
    }

    /// Appends a text run with its marks, handling whitespace around the delimiters and code.
    ///
    /// Whitespace-only runs are passed through untouched (they never interrupt open
    /// formatting). Marks are sorted by rank, opened in order when not already open,
    /// and runs marked as code are wrapped with [`code_span`]; `Mark::Other` is dropped.
    fn text(&mut self, text: &str, marks: &[Mark]) {
        let mut marks: Vec<Mark> = marks.iter().filter(|m| !matches!(m, Mark::Other(_))).cloned().collect();
        marks.sort_by_key(mark_rank);
        let code = marks.contains(&Mark::Code);
        let (lead, core, trail) = split_ws(text);
        if core.is_empty() {
            // Solo spazi: non cambiano la formattazione aperta.
            self.out.push_str(text);
            return;
        }
        self.close_to(&marks, text.chars().next());
        self.out.push_str(lead);
        let first = core.chars().next();
        for m in marks.iter().filter(|m| **m != Mark::Code) {
            if !self.stack.iter().any(|o| o.mark == *m) {
                self.open(m.clone(), first);
            }
        }
        if code {
            self.out.push_str(&code_span(core));
        } else {
            self.out.push_str(&escape(core));
        }
        self.out.push_str(trail);
    }
}

/// Inline code: as many backticks as needed not to clash with the ones in the text.
///
/// Pads with single spaces when the content starts or ends with a backtick, so the
/// span stays unambiguous.
fn code_span(s: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in s.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let ticks = "`".repeat(longest + 1);
    let pad = if s.starts_with('`') || s.ends_with('`') { " " } else { "" };
    format!("{ticks}{pad}{s}{pad}{ticks}")
}

/// Inline content rendered to Markdown.
///
/// Feeds text, references and other segments to the [`Inline`] state machine and
/// closes every remaining open mark at the end. References render as their anchor
/// text, escaped.
fn inline(segments: &[Segment]) -> String {
    let mut st = Inline { out: String::new(), stack: Vec::new(), closed_at: usize::MAX };
    for seg in segments {
        match seg {
            Segment::Text(t) => st.text(&t.text, &t.marks),
            Segment::Ref(r) => {
                st.close_to(&[], r.anchor.chars().next());
                st.out.push_str(&escape(&r.anchor));
            }
            Segment::Other(map) => {
                if let Some(Value::String(text)) = map.get("text") {
                    st.close_to(&[], text.chars().next());
                    st.out.push_str(&escape(text));
                }
            }
        }
    }
    st.close_to(&[], None);
    st.out
}

/// The `inline` renderer, exposed for use in tests.
///
/// Test builds only; production code uses [`inline`] directly.
#[cfg(test)]
pub(crate) fn inline_for_tests(segments: &[Segment]) -> String {
    inline(segments)
}
