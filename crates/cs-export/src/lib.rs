//! Export of notes and projects to the common document formats.
//!
//! The pipeline is the same for every format: the objects to export — a single note, or an
//! object together with all its descendants in tree order — are turned into an [`ExportDoc`]:
//! a flat list of [`Section`]s in reading order, each carrying its depth (0 for the root).
//! Every format is then a function that converts the `ExportDoc` into bytes, so adding a
//! format never touches how the data is gathered nor the other formats.
//!
//! The crate depends on `cs-model` (blocks, objects), `cs-schema` (the title-page metadata
//! labels) and `cs-i18n` (the messages), and is used by the `cs-web` server to produce the downloadable files. Available
//! formats: Markdown, DOCX (Word, handy for laying out the text in InDesign), ODT
//! (OpenDocument, for LibreOffice), HTML, EPUB,
//! LaTeX, Typst and — through the `pdf` function — PDF (Typst compiled by the embedded
//! library). Typst and PDF share a layout template ([`template`]).
//!
//! Images are handled once: they are resolved during the construction of the `ExportDoc`
//! ([`images`]) and then either linked as separate files (HTML, Markdown, LaTeX, Typst) or
//! embedded (DOCX, ODT, EPUB, PDF). The `lingua` module drives the
//! language-dependent pieces. The entry point for the web server is [`export`], and
//! [`zip_files`], [`index_doc`] and [`ExportDoc::split`] build the multi-file exports.

mod docx;
mod epub;
mod html;
mod images;
mod latex;
mod markdown;
mod meta;
mod odt;
pub mod lingua;
#[cfg(feature = "pdf")]
pub mod pdf;
pub mod report;
pub mod template;
mod text;
mod typst;
mod zip;

use std::collections::BTreeMap;

use cs_model::{Block, BlockKind, Object, Uuid};
use cs_schema::Schema;
pub use meta::{MetaField, SectionMeta};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use docx::to_docx;
pub use epub::to_epub;
pub use html::to_html;
pub use images::{links_images, screen_copy, ImageData, Picture, Pictures, IMAGES_DIR};
pub use latex::to_latex;
pub use markdown::to_markdown;
pub use typst::to_typst;

/// The export format. Each variant maps to one of the format functions, a file `extension`
/// and a `mime` type; `Typst` and `Pdf` additionally use the layout template.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    /// CommonMark with the GFM extensions (strikethrough) and HTML for underline, highlight,
    /// superscript and subscript. The images are separate files in an `images/` folder.
    #[serde(rename = "md")]
    Markdown,
    /// Word (WordprocessingML): text and outline with named styles, to be remapped in
    /// InDesign or in a Word template. The images are embedded (WebP and SVG become PNG).
    Docx,
    /// OpenDocument Text (LibreOffice, and Word too): the same named styles and contents as
    /// the DOCX, the table of contents already filled in. The images are embedded (WebP and
    /// SVG become PNG).
    Odt,
    /// A self-contained HTML page, with the CSS embedded. The images are separate files.
    Html,
    /// EPUB 3: one file per chapter, a table of contents and metadata. The images are embedded.
    Epub,
    /// A self-contained LaTeX source (pdfLaTeX, XeLaTeX or LuaLaTeX), with the images as
    /// separate files (WebP, SVG and GIF are converted to PNG).
    Latex,
    /// A self-contained Typst source: the layout template plus the content. The images are
    /// separate files in the `images/` folder.
    #[serde(rename = "typ")]
    Typst,
    /// A PDF compiled from Typst by the embedded library (see [`crate::pdf`]).
    Pdf,
}

impl Format {
    /// The format for a key (extension or alias), if any. Recognized keys: `"md"`/`"markdown"`,
    /// `"docx"`/`"word"`, `"odt"`, `"html"`/`"htm"`, `"epub"`, `"tex"`/`"latex"`,
    /// `"typ"`/`"typst"` and `"pdf"`. Comparisons are case-sensitive; any other key returns
    /// `None`. Used to pick the format from a file name or a route parameter.
    pub fn from_key(key: &str) -> Option<Format> {
        match key {
            "md" | "markdown" => Some(Format::Markdown),
            "docx" | "word" => Some(Format::Docx),
            "odt" => Some(Format::Odt),
            "html" | "htm" => Some(Format::Html),
            "epub" => Some(Format::Epub),
            "tex" | "latex" => Some(Format::Latex),
            "typ" | "typst" => Some(Format::Typst),
            "pdf" => Some(Format::Pdf),
            _ => None,
        }
    }

    /// The file extension of the format, without the dot: `"md"`, `"docx"`, `"odt"`, `"html"`,
    /// `"epub"`, `"tex"`, `"typ"` or `"pdf"`. Used in file names (see [`ExportDoc::file_name`])
    /// and in the multi-file exports.
    pub fn extension(self) -> &'static str {
        match self {
            Format::Markdown => "md",
            Format::Docx => "docx",
            Format::Odt => "odt",
            Format::Html => "html",
            Format::Epub => "epub",
            Format::Latex => "tex",
            Format::Typst => "typ",
            Format::Pdf => "pdf",
        }
    }

    /// The MIME type of the format, with the charset where applicable.
    pub fn mime(self) -> &'static str {
        match self {
            Format::Markdown => "text/markdown; charset=utf-8",
            Format::Docx => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            Format::Odt => "application/vnd.oasis.opendocument.text",
            Format::Html => "text/html; charset=utf-8",
            Format::Epub => "application/epub+zip",
            Format::Latex => "application/x-tex; charset=utf-8",
            Format::Typst => "text/vnd.typst; charset=utf-8",
            Format::Pdf => "application/pdf",
        }
    }

    /// `true` for the formats that render through a layout template ([`Format::Typst`] and
    /// [`Format::Pdf`]). For these, the `template` argument of [`export`] is meaningful.
    pub fn uses_template(self) -> bool {
        matches!(self, Format::Typst | Format::Pdf)
    }
}

/// The user's choices for an export: metadata in front, section headings, the types that get
/// no heading, and a table of contents. Shared by every format; the `layouts` and
/// `toc_entries` functions derive the presentation from them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Write the document metadata at the top of the file (title, type, root fields). With
    /// the metadata on, the root title is not repeated as a heading and the child sections
    /// start at the first level, as Pandoc and the book-production tools expect.
    pub metadata: bool,
    /// Write a heading with the title for every child section.
    pub section_titles: bool,
    /// The type keys that get no heading: their sections are separated by a scene break
    /// instead (see [`Layout::scene_break_before`]).
    pub untitled_types: Vec<String>,
    /// Write a table of contents (where the format allows it), when at least two sections
    /// have a title. It goes after the root's title and text, before the first child section.
    pub toc: bool,
}

/// Default export options: metadata off, section titles on, `"scena"` with no heading, no TOC.
impl Default for Options {
    /// Returns the default options: `metadata` off, `section_titles` on,
    /// `untitled_types: ["scena"]`, no table of contents.
    fn default() -> Self {
        Options { metadata: false, section_titles: true, untitled_types: vec!["scena".into()], toc: false }
    }
}

/// One exported section: a single object with its id, depth, title, fields, title-page
/// metadata and body blocks, ready to be written by a format function.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    /// The id of the source object, preserved as-is.
    pub id: Uuid,
    /// 0 for the root, 1 for its children, and so on (the depth in the document tree).
    pub depth: usize,
    /// The section's title (may be empty or whitespace).
    pub title: String,
    /// The type key of the object (for example `"scena"`).
    pub type_key: String,
    /// The object's fields, indexed by field key (they may be empty).
    pub fields: BTreeMap<String, Value>,
    /// The title-page metadata: fields with the schema's labels, subtitle, author and cover
    /// (see the `meta` module).
    pub meta: SectionMeta,
    /// The content blocks of the section, in order.
    pub body: Vec<Block>,
}

impl Section {
    /// The path of the section's cover image in the export, if it has one and it resolved.
    pub(crate) fn cover_src(&self) -> Option<String> {
        match self.meta.cover.first().map(|b| &b.kind) {
            Some(BlockKind::Image(img)) if !img.src.is_empty() => Some(img.src.clone()),
            _ => None,
        }
    }

    /// The cover of an inner section (a chapter, a story in a book), written before its title;
    /// `None` for the root, whose cover belongs to the title page, and for a section without one.
    pub(crate) fn inner_cover(&self) -> Option<&Block> {
        self.meta.cover.first().filter(|_| self.depth > 0)
    }
}

/// The document to export: the root section followed by its descendants in reading order,
/// together with the resolved images, the cover and the document language.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportDoc {
    /// The sections in reading order; the first one is the root (depth 0).
    pub sections: Vec<Section>,
    /// The images present, indexed by their path in the `images/` folder (see the `images`
    /// module).
    pub images: Pictures,
    /// The path of the root's cover image, if there is one (used by the EPUB and Typst exports).
    pub cover: Option<String>,
    /// The language of the document (a BCP 47 tag): the root's own, or inherited from its
    /// ancestors (provided with [`ExportDoc::with_lang`]), or Italian.
    pub lang: String,
}

impl ExportDoc {
    /// Builds the [`ExportDoc`] from the objects already in reading order, each paired with
    /// its depth in the tree (the root at 0). The objects must be normalized (see `cs-model`).
    /// Since no image loader is given, every image resolves as missing: the image blocks keep
    /// the original path in `source` and an empty `src`, and the formats write the alt text
    /// instead. Use [`ExportDoc::with_images`] (or [`ExportDoc::with_schema`]) when the caller
    /// can load the images.
    pub fn new(objects: Vec<(usize, Object)>) -> Self {
        Self::with_images(objects, |_| None)
    }

    /// Like [`ExportDoc::new`], with images: `load` receives the `src` of an image block (for
    /// example `media/<hash>.jpg`) and returns the file, or `None` if it is missing. Each
    /// image is loaded once even if referenced several times, and becomes an entry of
    /// [`ExportDoc::images`] under its new `images/…` path.
    pub fn with_images(objects: Vec<(usize, Object)>, load: impl FnMut(&str) -> Option<ImageData>) -> Self {
        Self::build(objects, None, load)
    }

    /// Like [`ExportDoc::with_images`], with the schema: the title-page metadata takes the
    /// field and option labels, and the order of the type's fields. Without a schema the
    /// metadata is still built, only without those labels.
    pub fn with_schema(objects: Vec<(usize, Object)>, schema: &Schema, load: impl FnMut(&str) -> Option<ImageData>) -> Self {
        Self::build(objects, Some(schema), load)
    }

    /// Shared implementation of the constructors: turns the objects into [`Section`]s (title,
    /// fields, title-page metadata and body), resolves the images (including the cover and
    /// the images inside the blocks), detects the cover image and picks the document language
    /// from the root's `lingua` field, falling back to the default Italian. `schema` is
    /// `None` for [`ExportDoc::new`] and [`ExportDoc::with_images`].
    fn build(objects: Vec<(usize, Object)>, schema: Option<&Schema>, load: impl FnMut(&str) -> Option<ImageData>) -> Self {
        let mut sections: Vec<Section> = objects
            .into_iter()
            .map(|(depth, o)| {
                let title = o.title();
                let fields: BTreeMap<String, Value> = o.fields.into_iter().collect();
                // La copertina della radice va nel frontespizio; quella di una sezione interna
                // (un capitolo, un racconto) prima del suo titolo (`Section::inner_cover`).
                let meta = meta::section_meta(schema, &o.type_key, &fields);
                Section { id: o.id, depth, title, type_key: o.type_key.clone(), fields, meta, body: o.body.unwrap_or_default() }
            })
            .collect();
        let images = images::resolve(sections.iter_mut().flat_map(|s| [&mut s.meta.cover, &mut s.body]), load);
        let cover = sections.first().and_then(Section::cover_src);
        // La lingua scritta nella radice; quella ereditata la aggiunge chi esporta.
        let lang = sections
            .first()
            .and_then(|r| r.fields.get("lingua"))
            .and_then(Value::as_str)
            .filter(|l| !l.trim().is_empty())
            .unwrap_or(lingua::DEFAULT_LANG)
            .to_owned();
        ExportDoc { sections, images, cover, lang }
    }

    /// Sets the document language from an inherited value: when the root section has no
    /// `lingua` field of its own (and the inherited value isn't blank), `lang` becomes the
    /// trimmed `inherited`. Used by the caller that knows the language inherited from the
    /// space or its ancestors. Returns `self` for chaining.
    pub fn with_lang(mut self, inherited: &str) -> Self {
        let own = self.sections.first().and_then(|r| r.fields.get("lingua")).and_then(Value::as_str).is_some_and(|l| !l.trim().is_empty());
        if !own && !inherited.trim().is_empty() {
            self.lang = inherited.trim().to_owned();
        }
        self
    }

    /// The language of each section, one per section in reading order: a section uses its own
    /// `lingua` field, or the nearest enclosing section's (the closest preceding section with
    /// a smaller depth), or the document's `lang` for the root. Used by the formats that set
    /// per-language rules (hyphenation, quotation marks) as the document is written.
    pub fn section_langs(&self) -> Vec<String> {
        let mut stack: Vec<(usize, String)> = Vec::new();
        let mut out = Vec::with_capacity(self.sections.len());
        for s in &self.sections {
            while stack.last().is_some_and(|(d, _)| *d >= s.depth) {
                stack.pop();
            }
            let own = s.fields.get("lingua").and_then(Value::as_str).filter(|l| !l.trim().is_empty()).map(str::to_owned);
            let lang = own.unwrap_or_else(|| stack.last().map(|(_, l)| l.clone()).unwrap_or_else(|| self.lang.clone()));
            stack.push((s.depth, lang.clone()));
            out.push(lang);
        }
        out
    }

    /// `true` if the document contains at least one image that actually resolved to picture
    /// data (covers and images in the body count).
    pub fn has_images(&self) -> bool {
        let blocks: Vec<&Block> = self.sections.iter().flat_map(|s| s.meta.cover.iter().chain(&s.body)).collect();
        !images::used_srcs(&blocks).is_empty()
    }

    /// The files of the `images/` folder, for the formats that link the images
    /// ([`links_images`]) and for the EPUB: a list of (path inside the archive/folder, bytes) in order of
    /// appearance in the blocks, already converted for the format when needed (for example
    /// WebP or SVG to PNG for LaTeX). The format only decides the conversion: whether the files
    /// are needed is up to the caller.
    pub fn linked_images(&self, format: Format) -> Vec<(String, Vec<u8>)> {
        let blocks: Vec<&Block> = self.sections.iter().flat_map(|s| s.meta.cover.iter().chain(&s.body)).collect();
        images::linked_files(&self.images, &blocks, format)
    }

    /// The title of the root section, or `""` when the document has no sections.
    pub fn title(&self) -> &str {
        self.sections.first().map_or("", |s| s.title.as_str())
    }

    /// The proposed file name for the export: [`ExportDoc::file_stem`] plus the format's
    /// extension (for example `Capitolo uno.md`).
    pub fn file_name(&self, format: Format) -> String {
        format!("{}.{}", self.file_stem(), format.extension())
    }

    /// The file name without the extension: the root title with filesystem-hostile
    /// characters (control characters and `/\:*?"<>|`) replaced by `_`, then trimmed and
    /// without leading or trailing dots; `"senza titolo"` (untranslated) when nothing is
    /// left.
    pub fn file_stem(&self) -> String {
        let base: String = self
            .title()
            .chars()
            .map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { '_' } else { c })
            .collect();
        let base = base.trim().trim_matches('.');
        if base.is_empty() { "senza titolo".to_owned() } else { base.to_owned() }
    }

    /// The document split into parts, one per direct child of the root (with its descendants,
    /// which rise one level); first, if the root has text, a part with the root alone. With
    /// no children, the whole document. Each part keeps the pictures, and gets the language
    /// of its (new) root, or the document's. Used by the exports that produce several files.
    pub fn split(&self) -> Vec<ExportDoc> {
        let Some(root) = self.sections.first() else { return vec![self.clone()] };
        if !self.sections.iter().any(|s| s.depth == 1) {
            return vec![self.clone()];
        }
        let mut parts = Vec::new();
        let has_text = root.body.iter().any(|b| {
            let mut text = false;
            b.walk(&mut |_, c| text |= !cs_model::plain_text(c.unwrap_or_default()).trim().is_empty());
            text || !matches!(b.kind, BlockKind::Paragraph { .. })
        });
        if has_text {
            parts.push(ExportDoc { sections: vec![root.clone()], images: self.images.clone(), cover: self.cover.clone(), lang: self.lang.clone() });
        }
        for s in &self.sections[1..] {
            let mut s = s.clone();
            s.depth -= 1;
            if s.depth == 0 {
                // Una parte nella sua lingua, se ne indica una; altrimenti in quella del documento.
                let lang = s.fields.get("lingua").and_then(Value::as_str).filter(|l| !l.trim().is_empty()).unwrap_or(&self.lang).to_owned();
                // La copertina della sezione diventa quella della parte.
                let cover = s.cover_src();
                parts.push(ExportDoc { sections: vec![s], images: self.images.clone(), cover, lang });
            } else if let Some(part) = parts.last_mut() {
                part.sections.push(s);
            }
        }
        parts
    }
}

/// Removes the objects of the excluded types, with all their descendants; the root always
/// stays. The objects are in reading order with their depth, as for [`ExportDoc::new`]. If
/// `exclude` is empty the input is returned unchanged; otherwise a (possibly shorter) new
/// vec is built.
pub fn exclude_types(objects: Vec<(usize, Object)>, exclude: &[String]) -> Vec<(usize, Object)> {
    if exclude.is_empty() {
        return objects;
    }
    let mut out = Vec::with_capacity(objects.len());
    // Profondità dell'oggetto escluso di cui si stanno saltando i discendenti.
    let mut skipping: Option<usize> = None;
    for (depth, o) in objects {
        if skipping.is_some_and(|d| depth > d) {
            continue;
        }
        skipping = None;
        if depth > 0 && exclude.contains(&o.type_key) {
            skipping = Some(depth);
            continue;
        }
        out.push((depth, o));
    }
    out
}

/// The index document of the separate files: the work's title and the list of parts, each
/// with a link to its file (relative address, in the same folder). The section's type key is
/// `"indice"`; the paragraph is the "files index" message in `lang`, followed by the list of
/// parts. Used at the start of the multi-file exports.
pub fn index_doc(title: &str, parts: &[(String, String)], lang: &str) -> ExportDoc {
    use cs_model::{ListItem, Mark, Segment};
    let items = parts
        .iter()
        .map(|(t, file)| ListItem {
            id: cs_model::new_id(),
            content: vec![Segment::marked(t.clone(), vec![Mark::Link { href: relative_href(file) }])],
            children: vec![],
        })
        .collect();
    ExportDoc {
        sections: vec![Section {
            id: cs_model::new_id(),
            depth: 0,
            title: title.to_owned(),
            type_key: "indice".into(),
            fields: BTreeMap::new(),
            meta: SectionMeta::default(),
            body: vec![
                Block::paragraph(vec![Segment::text(lingua::files_index(lang))]),
                Block::new(BlockKind::List { ordered: false, items }),
            ],
        }],
        images: Pictures::new(),
        cover: None,
        lang: lang.to_owned(),
    }
}

/// Sanitizes a link so that it can be written into an exported file: web, mail, phone, or a
/// relative address (`#anchor`, `capitolo.html`). The other schemes (`javascript:`, `data:`,
/// `file:`, `vbscript:`…) are refused: opened from an exported or printed HTML, an EPUB, a
/// DOCX or a PDF, they would run code or open files on the computer. `None`: the text stays,
/// without a link. Whitespace and control characters inside the scheme are ignored (as
/// browsers do), so `java\tscript:` does not slip through. Every format uses it.
pub(crate) fn safe_href(href: &str) -> Option<&str> {
    let href = href.trim();
    // I browser ignorano spazi e caratteri di controllo dentro lo schema (`java\tscript:`).
    let compact: String = href.chars().filter(|c| !c.is_whitespace() && !c.is_control()).collect();
    match compact.find([':', '/', '?', '#']) {
        Some(i) if compact[i..].starts_with(':') => {
            let scheme = compact[..i].to_ascii_lowercase();
            ["http", "https", "mailto", "tel"].contains(&scheme.as_str()).then_some(href)
        }
        _ => Some(href),
    }
}

/// Percent-encodes a file name for use in a relative href: ASCII alphanumerics and `-_.~`
/// are kept, every other byte is written as `%XX`. Used for the part links of [`index_doc`].
fn relative_href(file: &str) -> String {
    let mut out = String::new();
    for b in file.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Builds a zip archive with the given files (name, content), in the given order. Repeated
/// names get a number: `"Nome (2).md"` (the comparison ignores case). Used by the exports
/// that produce several files.
pub fn zip_files(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new();
    let mut used = std::collections::HashSet::new();
    for (name, data) in files {
        let mut unique = name.clone();
        let (stem, ext) = name.rsplit_once('.').map_or((name.as_str(), ""), |(a, b)| (a, b));
        let mut n = 2;
        while !used.insert(unique.to_lowercase()) {
            unique = if ext.is_empty() { format!("{stem} ({n})") } else { format!("{stem} ({n}).{ext}") };
            n += 1;
        }
        z.add(&unique, data);
    }
    z.finish()
}

/// One entry of the table of contents: a child section that has a heading, with its title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TocEntry {
    /// The position of the section in [`ExportDoc::sections`].
    pub index: usize,
    /// The level of the heading (1–6).
    pub level: u8,
    /// The title text to show, already trimmed, with newlines replaced by spaces.
    pub title: String,
}

/// The TOC entries: the child sections that have a title. Empty without the option, or if the
/// entries would be fewer than two (a one-line TOC is useless). Sections without a title of
/// their own get the "untitled" placeholder in the document's language.
pub(crate) fn toc_entries(doc: &ExportDoc, options: &Options, lays: &[Layout]) -> Vec<TocEntry> {
    if !options.toc {
        return Vec::new();
    }
    let entries: Vec<TocEntry> = doc
        .sections
        .iter()
        .zip(lays)
        .enumerate()
        .skip(1)
        .filter_map(|(index, (s, l))| {
            l.heading.map(|level| TocEntry {
                index,
                level,
                title: if s.title.trim().is_empty() { crate::lingua::untitled(&doc.lang).into() } else { s.title.trim().replace('\n', " ") },
            })
        })
        .collect();
    if entries.len() < 2 { Vec::new() } else { entries }
}

/// The heading text of the table of contents, in the document's language.
pub(crate) fn toc_title(doc: &ExportDoc) -> &'static str {
    lingua::toc_title(&doc.lang)
}

/// Exports the document into bytes. Typst needs the template text (`template`); the PDF is
/// obtained by compiling the Typst output with `pdf::Engine`, so here it returns `None` (see
/// `crate::pdf`). Every other format never fails and returns `Some`. `template` is only
/// meaningful for [`Format::Typst`] (and, through it, the PDF).
pub fn export(doc: &ExportDoc, format: Format, options: &Options, template: &str) -> Option<Vec<u8>> {
    match format {
        Format::Markdown => Some(to_markdown(doc, options).into_bytes()),
        Format::Docx => Some(to_docx(doc, options)),
        Format::Odt => Some(odt::to_odt(doc, options)),
        Format::Html => Some(to_html(doc, options).into_bytes()),
        Format::Epub => Some(to_epub(doc, options)),
        Format::Latex => Some(to_latex(doc, options).into_bytes()),
        Format::Typst => Some(to_typst(doc, options, template).into_bytes()),
        Format::Pdf => None,
    }
}

/// How a section is presented — with a heading of a given level, or without one — plus the
/// shift applied to the headings written inside its text and whether a scene break is emitted
/// before it. The rules apply to every format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Layout {
    /// The level of the section's heading (1–6), if it has one.
    pub heading: Option<u8>,
    /// The level to add to the headings written inside the section's own text.
    pub shift: u8,
    /// A scene break before the section.
    pub scene_break_before: bool,
}

/// The layout of each section (heading level, shift and scene breaks) for the given options:
/// the heading levels grow with the depth (starting at 1, or 0 with `options.metadata`,
/// capped at 6); a type in `options.untitled_types` gets no heading; a scene break precedes
/// an untitled section that follows a sibling (or a sibling's text), but not one that
/// directly follows its parent's heading.
pub(crate) fn layouts(doc: &ExportDoc, options: &Options) -> Vec<Layout> {
    let base = if options.metadata { 0 } else { 1 };
    let mut out = Vec::with_capacity(doc.sections.len());
    let mut prev_depth: Option<usize> = None;
    for s in &doc.sections {
        let level = (s.depth + base).min(6) as u8;
        let untitled_type = options.untitled_types.contains(&s.type_key);
        let heading = if s.depth == 0 {
            (!options.metadata).then_some(level)
        } else {
            (options.section_titles && !untitled_type).then_some(level)
        };
        // Una scena senza titolo che segue una sorella (o il testo di una sorella) è separata
        // da un cambio di scena; quella che segue subito l'intestazione del genitore no.
        let scene_break_before =
            s.depth > 0 && heading.is_none() && untitled_type && prev_depth.is_some_and(|p| p >= s.depth);
        out.push(Layout { heading, shift: level, scene_break_before });
        prev_depth = Some(s.depth);
    }
    out
}

#[cfg(test)]
mod tests;
