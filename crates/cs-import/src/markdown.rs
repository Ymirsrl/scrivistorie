//! Markdown → Scrivistorie blocks, with pulldown-cmark (CommonMark plus tables, strikethrough,
//! task lists and `[[wikilinks]]`).
//!
//! Correspondences:
//! - paragraphs, headings, quotes and nested lists: the homonymous blocks;
//! - `***`/`---`: a scene break;
//! - a forced line break (two spaces, `\`, `<br>`) splits the paragraph: the editor has no
//!   line break inside a paragraph, and so the lines of a poem stay lines;
//! - bold, italic, strikethrough, code, links; `<u>`, `<mark>`, `<sup>`, `<sub>`, `<s>` and
//!   `==highlighted==`;
//! - `[[Title]]`, `[[Title|text]]` and links to another imported `.md` file: references;
//! - fenced code blocks: one paragraph per line, in the code format; empty ones are dropped,
//!   and a never-closed fence (which for CommonMark would make the rest of the file code, as in
//!   SiYuan exports with unmatched "```") is removed;
//! - lines indented with 4 spaces or a tab: prose, not code;
//! - tables: a table block (an empty header row is dropped);
//! - images: an image block with `src` as written, the alt text and the file name; inside a
//!   heading or a cell the alt text is kept instead. The path is resolved against the file in
//!   the import plan (see `tree`);
//! - block HTML: its text.

use cs_model::{
    normalize_inline, Block, BlockKind, ListItem, Mark, RefDisplay, RefSegment, Segment, TextSegment, Uuid,
};
use pulldown_cmark::{Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd};

use crate::Report;

/// Resolves the imported objects that links point to.
///
/// The converter consults this trait for every outgoing link: `[[name]]` matches an object by
/// title or alias, a relative `href` is resolved from the file being converted. A resolver
/// that finds no object leaves `[[name]]` as plain text and any other link as a link mark.
pub trait Resolver {
    /// `[[name]]`: by title or alias. Returns the id of the target object, or `None`.
    fn wiki(&self, name: &str) -> Option<Uuid>;
    /// A link relative to a file (`../Chapter%201.md`), resolved from the file being converted.
    /// Returns the id of the target object, or `None` when the file is not part of the import.
    fn path(&self, href: &str) -> Option<Uuid>;
}

/// A resolver that finds nothing.
///
/// For tests or conversions without an import plan: every link is left as plain text or a
/// plain link mark, never a reference.
pub struct NoLinks;

impl Resolver for NoLinks {
    /// `NoLinks` never resolves a `[[name]]`: returns `None`.
    fn wiki(&self, _: &str) -> Option<Uuid> {
        None
    }
    /// `NoLinks` never resolves a relative path: returns `None`.
    fn path(&self, _: &str) -> Option<Uuid> {
        None
    }
}

/// Inline text under construction.
///
/// Collects the segments and the open marks of the current paragraph-like frame; when a link
/// resolves, the text that follows is captured as the reference's anchor instead.
#[derive(Default)]
struct Inline {
    /// The finished segments, in order.
    segs: Vec<Segment>,
    /// The marks currently open (bold, italic, …).
    marks: Vec<Mark>,
    /// A reference being collected: its target and the anchor text gathered so far.
    capture: Option<(Uuid, String)>,
}

impl Inline {
    /// An `Inline` continuing with the given marks (used after splitting a paragraph).
    ///
    /// Starts empty but keeps the marks that were open at the split point.
    fn continuing(marks: &[Mark]) -> Inline {
        Inline { marks: marks.to_vec(), ..Inline::default() }
    }

    /// Appends text (with a deduplicated, sorted copy of the current marks), or to the anchor being captured.
    ///
    /// While a link capture is open the text goes to its anchor instead of becoming a segment.
    /// Segments keep a sorted, deduplicated copy of the marks, so the mark order in the model
    /// is stable.
    fn text(&mut self, t: &str) {
        if let Some((_, anchor)) = &mut self.capture {
            anchor.push_str(t);
            return;
        }
        let mut marks = self.marks.clone();
        marks.sort_by_key(|m| m.name().to_owned());
        marks.dedup();
        self.segs.push(Segment::Text(TextSegment { text: t.to_owned(), marks }));
    }

    /// Appends `t` surrounded by the code mark.
    fn code(&mut self, t: &str) {
        self.marks.push(Mark::Code);
        self.text(t);
        self.marks.pop();
    }

    /// Removes the last mark matching `f`.
    ///
    /// Marks nest, so an end event removes the most recent open mark of that kind. Does nothing
    /// when no mark matches.
    fn remove_mark(&mut self, f: impl Fn(&Mark) -> bool) {
        if let Some(i) = self.marks.iter().rposition(f) {
            self.marks.remove(i);
        }
    }
}

/// How a link was classified when it opened, so its end event knows what to emit.
enum LinkKind {
    /// A resolved link: its inline text is captured as a reference.
    Ref,
    /// Any other link (web address, anchor, file not imported): emitted as a `Mark::Link` on the surrounding text.
    Mark,
    /// A `[[name]]` that resolved to nothing: kept as plain text.
    Plain,
}

/// One frame of the converter's stack, one per open Markdown construct.
///
/// The stack mirrors the nesting of the parsed document; closing a frame emits the
/// corresponding blocks into the innermost container.
enum Frame {
    /// The root of the current chunk.
    Container(Vec<Block>),
    /// An open block quote.
    Quote(Vec<Block>),
    /// An open list.
    List {
        ordered: bool,
        items: Vec<ListItem>,
    },
    /// An open list item: its content, the inline text still being built, and its nested blocks.
    Item {
        content: Option<Vec<Segment>>,
        inline: Inline,
        children: Vec<Block>,
    },
    /// An open paragraph.
    Para(Inline),
    /// An open heading with its level (1–6).
    Heading(u8, Inline),
    /// The text of a code block; `true` if indented (not fenced).
    Code(String, bool),
    /// An open table: the rows finished so far, the current row and its cell.
    Table {
        rows: Vec<Vec<Vec<Segment>>>,
        row: Vec<Vec<Segment>>,
        cell: Inline,
    },
    /// The text of a block of HTML.
    Html(String),
    /// An image being read: `block` means it stands alone (not in a heading or a cell).
    Image {
        src: String,
        alt: String,
        block: bool,
    },
}

/// The result of converting a file.
pub struct Converted {
    /// The blocks produced, in document order.
    pub blocks: Vec<Block>,
    /// The counts of what the conversion resolved, fixed or skipped.
    pub report: Report,
}

/// Cleans the text of a paragraph's segments: trims the leading and trailing whitespace of
/// the first and last text segment and drops empty text segments (used for table cells).
pub(crate) fn trim_segments(segs: &mut Vec<Segment>) {
    if let Some(Segment::Text(t)) = segs.first_mut() {
        t.text = t.text.trim_start().to_owned();
    }
    if let Some(Segment::Text(t)) = segs.last_mut() {
        t.text = t.text.trim_end().to_owned();
    }
    segs.retain(|s| !matches!(s, Segment::Text(t) if t.text.is_empty()));
}

/// Finalizes a list of segments: strips invisible placeholder characters, converts `==x==`
/// pairs into the highlight mark (only within a single segment), then normalizes and removes
/// Pandoc attributes.
///
/// The `==` conversion happens on one segment at a time and only when the marker pairs are
/// closed in it (an even number of `==`, i.e. odd parts after splitting): anything unbalanced
/// stays as text. After the segments are joined back, [`normalize_inline`] merges adjacent
/// runs and the Pandoc attributes are stripped from plain text segments (never from code).
fn finish(segs: Vec<Segment>) -> Vec<Segment> {
    let mut out = Vec::new();
    for seg in segs {
        match seg {
            Segment::Text(mut t) => {
                t.text = t.text.replace(['\u{200d}', '\u{200b}', '\u{feff}'], "");
                if t.marks.contains(&Mark::Code) || !t.text.contains("==") {
                    out.push(Segment::Text(t));
                    continue;
                }
                // `==x==` → evidenziato, solo se le coppie si chiudono nello stesso segmento.
                let parts: Vec<&str> = t.text.split("==").collect();
                if parts.len().is_multiple_of(2) {
                    out.push(Segment::Text(t));
                    continue;
                }
                for (i, part) in parts.into_iter().enumerate() {
                    let mut marks = t.marks.clone();
                    if i % 2 == 1 {
                        marks.push(Mark::Highlight);
                    }
                    out.push(Segment::Text(TextSegment { text: part.to_owned(), marks }));
                }
            }
            other => out.push(other),
        }
    }
    // Gli attributi di Pandoc possono essere spezzati su più segmenti: si tolgono dopo l'unione.
    normalize_inline(out)
        .into_iter()
        .map(|seg| match seg {
            Segment::Text(mut t) if t.text.contains('{') && !t.marks.contains(&Mark::Code) => {
                t.text = strip_pandoc_attrs(&t.text);
                Segment::Text(t)
            }
            other => other,
        })
        .collect()
}

/// Removes the attributes Pandoc leaves in the Markdown converted from Word or web pages:
/// `[]{#anchor}`, `{#id}`, `{.classe}`. Braces with `#` or `.` right after do not appear in
/// narrative text.
///
/// A `{...}` with `#` or `.` as its first character is treated as an attribute and removed,
/// dropping a preceding empty `[]` if present; a leading `[]` that does not precede such a
/// brace stays. Attribute braces containing `{`, `\n` or no closing `}` are left untouched.
fn strip_pandoc_attrs(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        let after = &rest[i + 1..];
        let is_attr = after.starts_with('#') || after.starts_with('.');
        match (is_attr, after.find('}')) {
            (true, Some(j)) if !after[..j].contains(['{', '\n']) => {
                let before = &rest[..i];
                out.push_str(before.strip_suffix("[]").unwrap_or(before));
                rest = &after[j + 1..];
            }
            _ => {
                out.push_str(&rest[..=i]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Trims the whitespace at the start and end of a paragraph and normalizes its segments.
///
/// The final segment-level cleanup for paragraphs and headings; merging and deduplication are
/// left to [`normalize_inline`].
fn trim(mut segs: Vec<Segment>) -> Vec<Segment> {
    if let Some(Segment::Text(t)) = segs.first_mut() {
        t.text = t.text.trim_start().to_owned();
    }
    if let Some(Segment::Text(t)) = segs.last_mut() {
        t.text = t.text.trim_end().to_owned();
    }
    normalize_inline(segs)
}

/// Whether all the segments are text that is empty or whitespace-only.
fn is_blank(segs: &[Segment]) -> bool {
    segs.iter().all(|s| matches!(s, Segment::Text(t) if t.text.trim().is_empty()))
}

/// A recognized inline HTML tag: `(name, is a closing tag)`.
///
/// Parses a raw fragment like `<br>` or `</i>` (surrounding whitespace tolerated), lowercases
/// the name and reports whether it is a closing tag. Comments (`<!…>`) parse to `None`.
fn html_tag(raw: &str) -> Option<(String, bool)> {
    let t = raw.trim();
    let inner = t.strip_prefix('<')?.strip_suffix('>')?;
    if inner.starts_with('!') {
        return None; // commento
    }
    let (closing, inner) = match inner.strip_prefix('/') {
        Some(rest) => (true, rest),
        None => (false, inner),
    };
    let name: String = inner.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
    Some((name.to_ascii_lowercase(), closing))
}

/// The inline mark for an HTML tag name, if it is one of the supported formatting tags.
///
/// Maps `<b>`/`<strong>`, `<i>`/`<em>`, `<s>`/`<del>`/`<strike>`, `<u>`/`<ins>`, `<mark>`,
/// `<sup>`, `<sub>` and `<code>`/`<kbd>` to the corresponding [`Mark`]; any other tag yields
/// `None`, so unrecognized inline formatting is ignored.
fn html_mark(name: &str) -> Option<Mark> {
    Some(match name {
        "u" | "ins" => Mark::Underline,
        "mark" => Mark::Highlight,
        "sup" => Mark::Superscript,
        "sub" => Mark::Subscript,
        "s" | "del" | "strike" => Mark::Strike,
        "b" | "strong" => Mark::Strong,
        "i" | "em" => Mark::Em,
        "code" | "kbd" => Mark::Code,
        _ => return None,
    })
}

/// The text of an HTML fragment: tags stripped, common entities decoded, block tags (and
/// `<br>`) as newlines, table cells separated by spaces.
///
/// Walks the fragment looking for `<…>`: recognized tags are dropped, emitting a newline for
/// block-level and break tags and a space for `<td>`/`<th>`, unrecognized ones add nothing.
/// A tag opened but never closed leaves the rest as text. Entities like `&nbsp;`, `&lt;`,
/// `&amp;` are decoded at the end. Returns the plain text.
fn html_text(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let Some(j) = rest[i..].find('>') else {
            out.push_str(&rest[i..]);
            rest = "";
            break;
        };
        if let Some((name, _)) = html_tag(&rest[i..i + j + 1]) {
            if matches!(
                name.as_str(),
                "br" | "p" | "div" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
            ) {
                out.push('\n');
            } else if matches!(name.as_str(), "td" | "th") {
                out.push(' ');
            }
        }
        rest = &rest[i + j + 1..];
    }
    out.push_str(rest);
    out.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// The numeric heading level of a `HeadingLevel`.
///
/// Converts pulldown-cmark's `H1`–`H6` to the model's `1`–`6`.
fn level(l: HeadingLevel) -> u8 {
    match l {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// `true` for a link pointing to a local file (not a site or an anchor).
fn is_local(href: &str) -> bool {
    !(href.is_empty() || href.starts_with('#') || href.contains("://") || href.starts_with("mailto:"))
}

/// Stateful Markdown → blocks converter.
///
/// Keeps the frame stack (see [`Frame`]), the way each open link was classified (see
/// [`LinkKind`]) and the conversion counts; walks the whole document in one pass over the
/// pulldown-cmark events.
struct Converter<'r> {
    /// The open containers, innermost last.
    stack: Vec<Frame>,
    /// The classification of each open link, in opening order.
    links: Vec<LinkKind>,
    /// The counts of resolved links, code blocks, tables, images and fixes.
    report: Report,
    /// Where `[[name]]` and relative links are resolved.
    resolver: &'r dyn Resolver,
}

impl Converter<'_> {
    /// Adds a block to the innermost container (root, quote or list item).
    ///
    /// Walks the stack from the top down and stops at the first container-like frame. For a
    /// list item whose inline text has already been written (a "lazy" list), that text becomes
    /// the item's content first, then the block is added to its children.
    fn push_block(&mut self, block: Block) {
        for frame in self.stack.iter_mut().rev() {
            match frame {
                Frame::Container(v) | Frame::Quote(v) => return v.push(block),
                Frame::Item { content, inline, children } => {
                    // Testo già scritto nella voce (elenco "stretto"): diventa il suo contenuto.
                    if content.is_none() && !inline.segs.is_empty() {
                        *content = Some(finish(std::mem::take(&mut inline.segs)));
                    }
                    return children.push(block);
                }
                _ => {}
            }
        }
    }

    /// Closes a paragraph: it becomes the item's content if it is the first one, otherwise it
    /// goes among the blocks.
    ///
    /// Blank paragraphs are dropped entirely.
    fn end_paragraph(&mut self, inline: Inline) {
        let segs = trim(finish(inline.segs));
        if is_blank(&segs) {
            return;
        }
        if let Some(Frame::Item { content, inline, children }) = self.stack.last_mut() {
            if content.is_none() && inline.segs.is_empty() && children.is_empty() {
                *content = Some(segs);
                return;
            }
        }
        self.push_block(Block::paragraph(segs));
    }

    /// The inline text being built, if the current frame has one.
    ///
    /// Frames that carry inline content are paragraphs, headings, list items and table cells;
    /// code blocks, HTML blocks and images collect raw text differently.
    fn inline(&mut self) -> Option<&mut Inline> {
        match self.stack.last_mut()? {
            Frame::Para(i) | Frame::Heading(_, i) | Frame::Item { inline: i, .. } => Some(i),
            Frame::Table { cell, .. } => Some(cell),
            _ => None,
        }
    }

    /// Appends raw text according to the current frame (code block, HTML, image alt or inline).
    ///
    /// Text events land in the innermost frame: accumulated for code and HTML blocks, appended
    /// to the image's alt while an image is being read, otherwise routed to the inline builder.
    fn text(&mut self, t: &str) {
        match self.stack.last_mut() {
            Some(Frame::Code(s, _)) | Some(Frame::Html(s)) => s.push_str(t),
            Some(Frame::Image { alt, .. }) => alt.push_str(t),
            _ => {
                if let Some(i) = self.inline() {
                    i.text(t);
                }
            }
        }
    }

    /// A forced line break: inside a paragraph it splits it, elsewhere it becomes a space.
    ///
    /// Splitting the paragraph keeps the open marks, so the two halves continue with the same
    /// formatting; outside a paragraph a hard break is just a space in the current text.
    fn hard_break(&mut self) {
        if let Some(Frame::Para(_)) = self.stack.last() {
            let Some(Frame::Para(inline)) = self.stack.pop() else { unreachable!() };
            let marks = inline.marks.clone();
            self.end_paragraph(inline);
            self.stack.push(Frame::Para(Inline::continuing(&marks)));
        } else {
            self.text(" ");
        }
    }

    /// Pushes the frame opened by a start event.
    ///
    /// Handles every construct that opens a [`Frame`], initializing its state; formatting and
    /// emphasis events push the corresponding [`Mark`] onto the current inline text, links are
    /// classified via the resolver (a resolved `[[name]]` starts capturing its text, any
    /// other link pushes a `Mark::Link`, an unresolved `[[name]]` stays plain), and an
    /// image splits the paragraph that would contain it so it stands alone as a block.
    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph => self.stack.push(Frame::Para(Inline::default())),
            Tag::Heading { level: l, .. } => self.stack.push(Frame::Heading(level(l), Inline::default())),
            Tag::BlockQuote(_) => self.stack.push(Frame::Quote(Vec::new())),
            Tag::CodeBlock(kind) => {
                let indented = matches!(kind, pulldown_cmark::CodeBlockKind::Indented);
                self.stack.push(Frame::Code(String::new(), indented))
            }
            Tag::HtmlBlock => self.stack.push(Frame::Html(String::new())),
            Tag::List(start) => self.stack.push(Frame::List { ordered: start.is_some(), items: Vec::new() }),
            Tag::Item => self.stack.push(Frame::Item {
                content: None,
                inline: Inline::default(),
                children: Vec::new(),
            }),
            Tag::Table(_) => {
                self.stack.push(Frame::Table { rows: Vec::new(), row: Vec::new(), cell: Inline::default() })
            }
            Tag::TableCell => {
                if let Some(Frame::Table { cell, .. }) = self.stack.last_mut() {
                    *cell = Inline::default();
                }
            }
            Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Superscript | Tag::Subscript => {
                let m = match tag {
                    Tag::Emphasis => Mark::Em,
                    Tag::Strong => Mark::Strong,
                    Tag::Strikethrough => Mark::Strike,
                    Tag::Superscript => Mark::Superscript,
                    _ => Mark::Subscript,
                };
                if let Some(i) = self.inline() {
                    i.marks.push(m);
                }
            }
            Tag::Link { link_type, dest_url, .. } => {
                let href = dest_url.to_string();
                let target = match link_type {
                    LinkType::WikiLink { .. } => {
                        let found = self.resolver.wiki(&href);
                        if found.is_none() {
                            self.report.links_unresolved += 1;
                        }
                        found
                    }
                    _ if is_local(&href) => self.resolver.path(&href),
                    _ => None,
                };
                let kind = match (target, link_type) {
                    (Some(id), _) => {
                        self.report.links_resolved += 1;
                        if let Some(i) = self.inline() {
                            i.capture = Some((id, String::new()));
                        }
                        LinkKind::Ref
                    }
                    (None, LinkType::WikiLink { .. }) => LinkKind::Plain,
                    (None, _) => {
                        if let Some(i) = self.inline() {
                            i.marks.push(Mark::Link { href });
                        }
                        LinkKind::Mark
                    }
                };
                self.links.push(kind);
            }
            Tag::Image { dest_url, .. } => {
                // L'immagine sta da sola: il paragrafo che la contiene si divide.
                let block = if let Some(Frame::Para(_)) = self.stack.last() {
                    let Some(Frame::Para(inline)) = self.stack.pop() else { unreachable!() };
                    let marks = inline.marks.clone();
                    self.end_paragraph(inline);
                    self.stack.push(Frame::Para(Inline::continuing(&marks)));
                    true
                } else {
                    self.inline().is_none()
                };
                self.stack.push(Frame::Image { src: dest_url.to_string(), alt: String::new(), block });
            }
            _ => {}
        }
    }

    /// Closes the frame of an end event, emitting the corresponding blocks.
    ///
    /// For each construct pops its frame and turns it into blocks (or counts it): paragraphs
    /// and headings after trimming, quotes and lists when non-empty, code blocks as one
    /// paragraph per non-empty line (indented code is re-converted as prose), HTML blocks as
    /// text lines, list items as [`ListItem`], tables with their header handling, an image as
    /// an [`Image`](cs_model::Image) block (or its alt text when inline), and closing a link emits the captured
    /// reference or removes the link mark.
    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => {
                if let Some(Frame::Para(inline)) = self.stack.pop() {
                    self.end_paragraph(inline);
                }
            }
            TagEnd::Heading(_) => {
                if let Some(Frame::Heading(l, inline)) = self.stack.pop() {
                    let segs = trim(finish(inline.segs));
                    if !is_blank(&segs) {
                        self.push_block(Block::heading(l, segs));
                    }
                }
            }
            TagEnd::BlockQuote(_) => {
                if let Some(Frame::Quote(children)) = self.stack.pop() {
                    if !children.is_empty() {
                        self.push_block(Block::new(BlockKind::Quote { children }));
                    }
                }
            }
            TagEnd::CodeBlock => {
                if let Some(Frame::Code(text, indented)) = self.stack.pop() {
                    if indented {
                        // Righe rientrate di un testo (spesso incollato da PDF o Word): per
                        // CommonMark è codice, ma in un testo narrativo è prosa.
                        self.report.indented_as_text += 1;
                        let converted = convert_markdown(&text, self.resolver);
                        self.report.add(&converted.report);
                        for b in converted.blocks {
                            self.push_block(b);
                        }
                        return;
                    }
                    if text.trim().is_empty() {
                        return;
                    }
                    self.report.code_blocks += 1;
                    for line in text.lines().filter(|l| !l.trim().is_empty()) {
                        self.push_block(Block::paragraph(vec![Segment::marked(line, vec![Mark::Code])]));
                    }
                }
            }
            TagEnd::HtmlBlock => {
                if let Some(Frame::Html(html)) = self.stack.pop() {
                    let text = html_text(&html);
                    let mut any = false;
                    for line in text.split('\n').map(str::trim).filter(|l| !l.is_empty()) {
                        any = true;
                        self.push_block(Block::paragraph(vec![Segment::text(line)]));
                    }
                    if any {
                        self.report.html_blocks += 1;
                    }
                }
            }
            TagEnd::Item => {
                if let Some(Frame::Item { content, inline, children }) = self.stack.pop() {
                    let content = trim(content.unwrap_or_else(|| finish(inline.segs)));
                    if let Some(Frame::List { items, .. }) = self.stack.last_mut() {
                        items.push(ListItem { id: cs_model::new_id(), content, children });
                    }
                }
            }
            TagEnd::List(_) => {
                if let Some(Frame::List { ordered, items }) = self.stack.pop() {
                    if !items.is_empty() {
                        self.push_block(Block::new(BlockKind::List { ordered, items }));
                    }
                }
            }
            TagEnd::TableCell => {
                if let Some(Frame::Table { row, cell, .. }) = self.stack.last_mut() {
                    let mut segs = finish(std::mem::take(&mut cell.segs));
                    trim_segments(&mut segs);
                    row.push(segs);
                }
            }
            TagEnd::TableHead | TagEnd::TableRow => {
                if let Some(Frame::Table { rows, row, .. }) = self.stack.last_mut() {
                    rows.push(std::mem::take(row));
                }
            }
            TagEnd::Table => {
                if let Some(Frame::Table { rows, .. }) = self.stack.pop() {
                    self.report.tables += 1;
                    // In GFM la prima riga è sempre d'intestazione; vuota, si toglie.
                    let header = rows.first().is_some_and(|r| r.iter().any(|c| !c.is_empty()));
                    let rows: Vec<Vec<cs_model::TableCell>> = rows
                        .into_iter()
                        .enumerate()
                        .filter(|(i, r)| *i > 0 || header || r.iter().any(|c| !c.is_empty()))
                        .map(|(_, r)| r.into_iter().map(cs_model::TableCell::new).collect())
                        .collect();
                    self.push_block(Block::new(BlockKind::Table(cs_model::Table { header, rows })));
                }
            }
            TagEnd::Emphasis
            | TagEnd::Strong
            | TagEnd::Strikethrough
            | TagEnd::Superscript
            | TagEnd::Subscript => {
                let want = match tag {
                    TagEnd::Emphasis => Mark::Em,
                    TagEnd::Strong => Mark::Strong,
                    TagEnd::Strikethrough => Mark::Strike,
                    TagEnd::Superscript => Mark::Superscript,
                    _ => Mark::Subscript,
                };
                if let Some(i) = self.inline() {
                    i.remove_mark(|m| *m == want);
                }
            }
            TagEnd::Link => match self.links.pop() {
                Some(LinkKind::Ref) => {
                    if let Some(i) = self.inline() {
                        if let Some((target, anchor)) = i.capture.take() {
                            let anchor = anchor.trim().to_owned();
                            i.segs.push(Segment::Ref(RefSegment {
                                target,
                                anchor,
                                display: RefDisplay::Static,
                            }));
                        }
                    }
                }
                Some(LinkKind::Mark) => {
                    if let Some(i) = self.inline() {
                        i.remove_mark(|m| matches!(m, Mark::Link { .. }));
                    }
                }
                _ => {}
            },
            TagEnd::Image => {
                if let Some(Frame::Image { src, alt, block }) = self.stack.pop() {
                    self.report.images += 1;
                    if !block {
                        // Dentro un titolo o una cella: resta il testo alternativo.
                        if let Some(i) = self.inline() {
                            i.text(&alt);
                        }
                    } else {
                        let name = image_name(&src);
                        self.push_block(Block::new(BlockKind::Image(cs_model::Image {
                            src,
                            alt: alt.trim().to_owned(),
                            name,
                            ..Default::default()
                        })));
                    }
                }
            }
            _ => {}
        }
    }

    /// Handles an inline HTML tag: `<br>` as a hard break, the recognized formats as inline marks.
    ///
    /// Unknown tags are ignored. Opening tags push the mark, closing tags remove the most
    /// recent one of that kind.
    fn inline_html(&mut self, raw: &str) {
        let Some((name, closing)) = html_tag(raw) else { return };
        if name == "br" {
            return self.hard_break();
        }
        let Some(mark) = html_mark(&name) else { return };
        if let Some(i) = self.inline() {
            if closing {
                i.remove_mark(|m| *m == mark);
            } else {
                i.marks.push(mark);
            }
        }
    }
}

/// `true` for a web address or a `data:` URI, not a file path.
///
/// A scheme is recognized when it is a `:`-separated prefix of more than one character made of
/// letters, digits, `+`, `-` and `.` (per RFC 3986). `C:\...` on Windows has a one-character
/// scheme and is treated as a path.
pub(crate) fn is_remote(src: &str) -> bool {
    let scheme = src.split_once(':').map(|(s, _)| s);
    scheme.is_some_and(|s| s.len() > 1 && s.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)))
}

/// Decodes the `%xx` escapes of a path.
///
/// Every `%` followed by two hex digits is replaced with the byte they encode; a `%` that does
/// not start a valid escape is kept literally. The result is re-interpreted as UTF-8, falling
/// back to the (percent-encoded) original string when it is not valid UTF-8.
pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            if let Some(v) = s.get(i + 1..i + 3).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit())).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_owned())
}

/// The file name of an image (`src`): the last path segment without `?…` and `#…`; `None` for a `data:` URI.
///
/// Splits the URL on `?`/`#`, takes the last `/`-separated segment, percent-decodes it and
/// trims it; an empty or whitespace-only result (like a pure query or fragment) yields `None`.
fn image_name(src: &str) -> Option<String> {
    if src.starts_with("data:") {
        return None;
    }
    let path = src.split(['?', '#']).next().unwrap_or(src);
    let name = percent_decode(path.rsplit('/').next().unwrap_or(""));
    (!name.trim().is_empty()).then(|| name.trim().to_owned())
}

/// Converts Markdown text (without a YAML header) into blocks.
///
/// Repairs the code fences first ([`repair_fences`]), splits the text into Markdown runs and
/// Pandoc grid tables ([`crate::grid::split`]), and converts each chunk with
/// [`convert_markdown`] or [`crate::grid::convert`], merging the blocks and the reports.
/// Returns the converted blocks and the counts of everything the conversion fixed or resolved.
pub fn convert(md: &str, resolver: &dyn Resolver) -> Converted {
    // Le tabelle a griglia di Pandoc non sono Markdown standard: si tolgono dal testo e si
    // convertono a parte; il resto passa da pulldown-cmark.
    let mut blocks = Vec::new();
    let mut report = Report::default();
    let (md, fixed) = repair_fences(md);
    report.fences_repaired = fixed;
    for chunk in crate::grid::split(&md) {
        let converted = match chunk {
            crate::grid::Chunk::Markdown(text) => convert_markdown(&text, resolver),
            crate::grid::Chunk::Table(table) => crate::grid::convert(&table, resolver),
        };
        blocks.extend(converted.blocks);
        report.add(&converted.report);
    }
    Converted { blocks, report }
}

/// Converts a Markdown chunk with pulldown-cmark into blocks, closing any containers left open
/// by malformed input.
///
/// Creates a [`Converter`] rooted at a [`Frame::Container`], walks the events of a
/// [`Parser::new_ext`] run (tables, strikethrough, task lists, wikilinks and footnotes
/// enabled), and finally unwinds whatever the stream left open — paragraphs and headings are
/// flushed, other stray frames are dropped. Constructs Markdown does not carry over (math,
/// footnote references) are kept as literal text.
fn convert_markdown(md: &str, resolver: &dyn Resolver) -> Converted {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_WIKILINKS
        | Options::ENABLE_FOOTNOTES;
    let mut c = Converter {
        stack: vec![Frame::Container(Vec::new())],
        links: Vec::new(),
        report: Report::default(),
        resolver,
    };
    for event in Parser::new_ext(md, options) {
        match event {
            Event::Start(tag) => c.start(tag),
            Event::End(tag) => c.end(tag),
            Event::Text(t) => c.text(&t),
            Event::Code(t) => {
                if let Some(i) = c.inline() {
                    i.code(&t);
                }
            }
            Event::InlineMath(t) => c.text(&format!("${t}$")),
            Event::DisplayMath(t) => c.text(&format!("$${t}$$")),
            Event::Html(t) => c.text(&t),
            Event::InlineHtml(t) => c.inline_html(&t),
            Event::FootnoteReference(t) => c.text(&format!("[^{t}]")),
            Event::SoftBreak => c.text(" "),
            Event::HardBreak => c.hard_break(),
            Event::Rule => c.push_block(Block::new(BlockKind::SceneBreak)),
            Event::TaskListMarker(done) => c.text(if done { "☑ " } else { "☐ " }),
        }
    }
    // Eventuali contenitori rimasti aperti (Markdown malformato) si chiudono qui.
    while c.stack.len() > 1 {
        match c.stack.pop() {
            Some(Frame::Para(i)) => c.end_paragraph(i),
            Some(Frame::Heading(l, i)) => c.push_block(Block::heading(l, finish(i.segs))),
            _ => {}
        }
    }
    let Some(Frame::Container(blocks)) = c.stack.pop() else { unreachable!() };
    Converted { blocks, report: c.report }
}

/// A code fence (```` ``` ```` or `~~~`) at the start of a line: character, length, and whether
/// something follows (the info string: only an opening fence can have one).
///
/// The fence must start after at most three spaces of indentation, be at least three backticks
/// or tildes long, and — for backticks — have no backtick in what follows it. Returns `None`
/// for anything else.
fn fence(line: &str) -> Option<(char, usize, bool)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let c = rest.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let n = rest.chars().take_while(|x| *x == c).count();
    if n < 3 {
        return None;
    }
    let after = rest[n..].trim();
    // L'info string di un recinto di backtick non può contenere backtick.
    if c == '`' && after.contains('`') {
        return None;
    }
    Some((c, n, !after.is_empty()))
}

/// Removes empty and never-closed code fences. Returns the text and how many fence lines
/// were removed.
///
/// An opening fence never closed makes CommonMark treat the rest of the file as code. SiYuan
/// exports sometimes leave an unmatched one (for instance three "```" lines in a row under
/// the title), which would turn the whole story into code.
///
/// A fence pair whose content is all blank lines is removed together; a fence that opens but
/// is never closed (no later fence of the same character and sufficient length without an info
/// string) has just its opening line removed. The input is split on `\n`, so CRLF line
/// endings leave a trailing `\r` on each line; the join still uses `\n`.
pub(crate) fn repair_fences(md: &str) -> (String, usize) {
    let mut lines: Vec<&str> = md.split('\n').collect();
    let mut removed = 0;
    let mut i = 0;
    'scan: while i < lines.len() {
        let Some((c, n, _)) = fence(lines[i]) else {
            i += 1;
            continue;
        };
        let open = i;
        let mut j = open + 1;
        while j < lines.len() {
            if let Some((c2, n2, info)) = fence(lines[j]) {
                if c2 == c && n2 >= n && !info {
                    if lines[open + 1..j].iter().all(|l| l.trim().is_empty()) {
                        // Vuoto: via entrambi i recinti.
                        lines.drain(open..=j);
                        removed += 2;
                        i = open;
                    } else {
                        i = j + 1;
                    }
                    continue 'scan;
                }
            }
            j += 1;
        }
        // Mai chiuso: si toglie l'apertura e si riprende da lì.
        lines.remove(open);
        removed += 1;
        i = open;
    }
    (lines.join("\n"), removed)
}
