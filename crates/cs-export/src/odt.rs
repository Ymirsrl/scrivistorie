//! ODT (OpenDocument Text): gli stessi contenuti del DOCX, con stili con nome, per
//! LibreOffice (e Word, che lo apre).
//!
//! Il file è scritto direttamente (un archivio zip di XML, OpenDocument 1.3), senza
//! dipendenze: `mimetype` per primo e non compresso, poi `content.xml`, `styles.xml`,
//! `meta.xml`, le immagini in `Pictures/` e `META-INF/manifest.xml`. L'aspetto sta tutto
//! negli stili con nome di `styles.xml`; dove LibreOffice ha uno stile predefinito con lo
//! stesso ruolo si usa quello (lo mostra tradotto, «Titolo 1», «Citazioni», e lo riconosce
//! come struttura), altrimenti uno stile nuovo con il nome del DOCX.
//!
//! | Scrivistorie | DOCX | ODT (nome interno → nome mostrato) |
//! | --- | --- | --- |
//! | titolo dell'opera (con i metadati) | `Title` | `Title` (Titolo) |
//! | sottotitolo, autore | `Subtitle`, `Author` | `Subtitle` (Sottotitolo), `Autore` |
//! | titoli | `Heading1`…`Heading6` | `Heading_20_1`…`Heading_20_6` (Titolo 1…6), `text:h` con il livello |
//! | paragrafi | `Normal` | `Standard` (Stile di paragrafo predefinito) |
//! | citazioni | `Quote` | `Quotations` (Citazioni) |
//! | elenchi | `ListParagraph` e numerazione di Word | `List_20_Paragraph` dentro `text:list`, stili di elenco `List_20_1` (puntato) e `Numbering_20_123` (numerato) |
//! | cambio di scena | `SceneBreak` («Cambio di scena») | `Cambio_20_di_20_scena` («Cambio di scena») |
//! | indice | campo sommario già compilato | `text:table-of-content` già compilato: `Contents_20_Heading`, `Contents_20_1`… |
//! | tabelle | `TableHeading`, `TableText` | `Table_20_Heading`, `Table_20_Contents` (Intestazione tabella, Contenuto tabella) |
//! | codice | carattere `Codice` | carattere `Source_20_Text` (Testo sorgente) |
//! | collegamenti | carattere `Hyperlink` | `text:a` con `Internet_20_link` (Collegamento Internet) |
//! | immagini | paragrafo `Figura` | paragrafo `Figure` (Illustrazione), immagine in `Pictures/` |
//! | didascalie | `Caption` | `Caption` (Didascalia) |
//!
//! Le immagini sono *come carattere* nel loro paragrafo, larghe quanto nel DOCX (un terzo,
//! due terzi o tutta la larghezza del testo, mai oltre la dimensione naturale a 150 dpi);
//! WebP e SVG diventano PNG (con la feature `pdf`, come nel DOCX). Grassetto, corsivo,
//! sottolineato, barrato, evidenziato, apice e pedice sono stili automatici dei caratteri
//! (formattazione diretta). L'indice ha già le voci, ognuna un collegamento al segnalibro
//! del suo titolo; i numeri di pagina li mette LibreOffice aggiornando l'indice. Una tabella
//! dentro una voce d'elenco (che OpenDocument non ammette) diventa una riga di testo per
//! riga, con le celle separate da tabulazioni. Le note a piè di pagina non ci sono: il
//! modello non le ha (né il DOCX).

use std::fmt::Write as _;

use cs_model::{Block, BlockKind, ListItem, Mark, Segment};
use serde_json::Value;

use crate::docx::{custom_props, png_size, SCENE_BREAK_TEXT, TEXT_WIDTH_TWIPS};
use crate::images::{missing_text, output_bytes, width_fraction, Pictures};
use crate::zip::{xml_escape as esc, ZipWriter};
use crate::{layouts, toc_entries, ExportDoc, Format, Options, TocEntry};

/// The MIME type of an ODT, also the content of the `mimetype` entry.
const MIME: &str = "application/vnd.oasis.opendocument.text";

/// The namespaces of `content.xml` and `styles.xml`.
const NS: &str = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" \
xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" \
xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" \
xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" \
xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
xmlns:meta=\"urn:oasis:names:tc:opendocument:xmlns:meta:1.0\" \
xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" \
office:version=\"1.3\"";

/// Text width in inches (A4 minus the margins), the same as the DOCX.
fn text_width_in() -> f64 {
    f64::from(TEXT_WIDTH_TWIPS) / 1440.0
}

/// Exports the document as an ODT.
///
/// Renders `doc` with the export `options` exactly as [`crate::to_docx`] does — metadata
/// front matter, section headings, layouts and table of contents — and packages the parts
/// into an in-memory zip whose first entry is `mimetype`, stored without compression.
/// Returns the complete ODT as bytes; the same input always gives the same bytes.
pub(crate) fn to_odt(doc: &ExportDoc, options: &Options) -> Vec<u8> {
    let mut w = Writer { pictures: Some(&doc.images), ..Writer::default() };
    let root = doc.sections.first();
    if options.metadata {
        if let Some(root) = root {
            // Frontespizio: copertina, titolo, sottotitolo, autore.
            for b in &root.meta.cover {
                w.block(b, 0, Ctx::default());
            }
            w.para("Title", &plain(root.title.trim()));
            if let Some(s) = &root.meta.subtitle {
                w.para("Subtitle", &plain(s));
            }
            if let Some(a) = &root.meta.author {
                w.para("Autore", &plain(a));
            }
        }
    }
    let lays = layouts(doc, options);
    let toc = toc_entries(doc, options, &lays);
    for (i, (s, layout)) in doc.sections.iter().zip(lays).enumerate() {
        if i == 1 && !toc.is_empty() {
            w.toc(&toc, crate::toc_title(doc));
        }
        if layout.scene_break_before {
            w.scene_break();
        }
        // La copertina di un capitolo o di un racconto, prima del titolo.
        if let Some(b) = s.inner_cover() {
            w.block(b, 0, Ctx::default());
        }
        if let Some(level) = layout.heading {
            let title = if s.title.trim().is_empty() { crate::lingua::untitled(&doc.lang) } else { s.title.trim() };
            // Segnalibro per l'indice: la voce porta qui.
            let text = if toc.iter().any(|e| e.index == i) { format!("<text:bookmark text:name=\"_Toc{i}\"/>{}", plain(title)) } else { plain(title) };
            w.heading(level, &text);
        }
        for b in &s.body {
            w.block(b, layout.shift, Ctx::default());
        }
    }

    let tag = crate::lingua::word_tag(&doc.lang);
    let mut z = ZipWriter::new();
    z.add_stored("mimetype", MIME.as_bytes());
    z.add("content.xml", w.content().as_bytes());
    z.add("styles.xml", styles(&tag).as_bytes());
    let custom = root.filter(|_| options.metadata).map(custom_props).unwrap_or_default();
    z.add("meta.xml", meta(root.map(|r| r.title.as_str()).unwrap_or(""), root.map(|r| r.meta.authors.join("; ")).filter(|a| !a.is_empty()).as_deref(), &tag, &custom).as_bytes());
    for (path, bytes, _) in &w.media {
        z.add(path, bytes);
    }
    z.add("META-INF/manifest.xml", manifest(&w.media).as_bytes());
    z.finish()
}

/// Where a block sits while it is being written: inside a quote, inside a list item.
#[derive(Clone, Copy, Default)]
struct Ctx {
    /// Whether the block is inside a quote (its paragraphs use the `Quotations` style).
    quote: bool,
    /// Whether the block is inside a list item (its paragraphs use `List_20_Paragraph`, and
    /// tables become text: OpenDocument allows no table in a list item).
    in_list: bool,
}

/// The ODT writer: accumulates the body of `office:text` and the registries of media,
/// automatic text styles, tables and frames.
#[derive(Default)]
struct Writer<'a> {
    /// The conversion helper for the images, if any.
    pictures: Option<&'a Pictures>,
    /// Embedded images: (path in the zip, bytes, MIME type), each image once.
    media: Vec<(String, Vec<u8>, &'static str)>,
    /// Export path → position in `media` of the embedded image.
    media_index: std::collections::HashMap<String, usize>,
    /// Frames written so far (for the unique `draw:name`).
    frames: usize,
    /// Tables written so far (for the unique `table:name`).
    tables: usize,
    /// The column counts of the tables, each with its column style `Colonne<n>`.
    column_counts: std::collections::BTreeSet<usize>,
    /// The automatic text styles: the text properties of each, named `T<position + 1>`.
    text_styles: Vec<String>,
    /// The accumulated content of `office:text`.
    body: String,
}

impl Writer<'_> {
    /// A paragraph with a named style and its content (already XML).
    fn para(&mut self, style: &str, content: &str) {
        let _ = write!(self.body, "<text:p text:style-name=\"{style}\">{content}</text:p>");
    }

    /// A heading of `level` (1–6) with its content (already XML).
    fn heading(&mut self, level: u8, content: &str) {
        let _ = write!(self.body, "<text:h text:style-name=\"Heading_20_{level}\" text:outline-level=\"{level}\">{content}</text:h>");
    }

    /// Writes a centered `* * *` scene-break paragraph.
    fn scene_break(&mut self) {
        self.para("Cambio_20_di_20_scena", &plain(SCENE_BREAK_TEXT));
    }

    /// The table of contents, already filled in: a `text:table-of-content` whose source takes
    /// the heading levels of the entries (the topmost one is the first level of the index)
    /// and whose body has the title and one paragraph per entry, linked to the `_Toc<i>`
    /// bookmark of its heading. LibreOffice adds the page numbers when the index is updated.
    fn toc(&mut self, entries: &[TocEntry], title: &str) {
        let top = entries.iter().map(|e| e.level).min().unwrap_or(1);
        let deepest = entries.iter().map(|e| e.level).max().unwrap_or(1);
        let levels = (deepest - top + 1).min(6);
        let title = esc(title);
        let _ = write!(
            self.body,
            "<text:table-of-content text:protected=\"true\" text:name=\"Indice\">\
             <text:table-of-content-source text:outline-level=\"{levels}\" text:use-outline-level=\"false\" text:use-index-source-styles=\"true\" text:use-index-marks=\"false\">\
             <text:index-title-template text:style-name=\"Contents_20_Heading\">{title}</text:index-title-template>"
        );
        for l in 1..=levels {
            let _ = write!(
                self.body,
                "<text:table-of-content-entry-template text:outline-level=\"{l}\" text:style-name=\"Contents_20_{l}\">\
                 <text:index-entry-link-start/><text:index-entry-text/><text:index-entry-tab-stop style:type=\"right\" style:leader-char=\".\"/>\
                 <text:index-entry-page-number/><text:index-entry-link-end/></text:table-of-content-entry-template>"
            );
        }
        for l in 1..=levels {
            let _ = write!(
                self.body,
                "<text:index-source-styles text:outline-level=\"{l}\"><text:index-source-style text:style-name=\"Heading_20_{}\"/></text:index-source-styles>",
                top + l - 1
            );
        }
        let _ = write!(
            self.body,
            "</text:table-of-content-source><text:index-body><text:index-title text:name=\"Indice_titolo\">\
             <text:p text:style-name=\"Contents_20_Heading\">{title}</text:p></text:index-title>"
        );
        for e in entries {
            let level = (e.level - top + 1).min(6);
            let _ = write!(
                self.body,
                "<text:p text:style-name=\"Contents_20_{level}\"><text:a xlink:type=\"simple\" xlink:href=\"#_Toc{}\">{}</text:a></text:p>",
                e.index,
                plain(&e.title)
            );
        }
        self.body.push_str("</text:index-body></text:table-of-content>");
    }

    /// The paragraph style for text in this context.
    fn text_style(ctx: Ctx) -> &'static str {
        if ctx.quote {
            "Quotations"
        } else if ctx.in_list {
            "List_20_Paragraph"
        } else {
            "Standard"
        }
    }

    /// Writes a block: paragraphs, headings, quotes, lists, scene breaks, images and tables.
    ///
    /// `shift` raises the heading levels written inside a section; `ctx` carries the quote
    /// and list context. Unknown blocks are skipped: they have no exported equivalent.
    fn block(&mut self, b: &Block, shift: u8, ctx: Ctx) {
        match &b.kind {
            BlockKind::Paragraph { content } => {
                let text = self.inline(content);
                self.para(Self::text_style(ctx), &text);
            }
            BlockKind::Heading { level, content } => {
                let level = (*level as usize + shift as usize).clamp(1, 6) as u8;
                let text = self.inline(content);
                self.heading(level, &text);
            }
            BlockKind::Quote { children } => {
                for c in children {
                    self.block(c, shift, Ctx { quote: true, ..ctx });
                }
            }
            BlockKind::List { ordered, items } => self.list(items, *ordered, shift, ctx),
            BlockKind::SceneBreak => self.scene_break(),
            BlockKind::Image(img) => self.image(img, ctx),
            BlockKind::Table(t) => self.table(t, ctx),
            // Blocchi sconosciuti: non hanno un equivalente esportato.
            BlockKind::Unknown { .. } => {}
        }
    }

    /// A list: a `text:list` with the bulleted or numbered list style, one `text:list-item`
    /// per item with its paragraph, then the item's child blocks (nested lists included)
    /// inside the same item. Every list restarts its numbering.
    fn list(&mut self, items: &[ListItem], ordered: bool, shift: u8, ctx: Ctx) {
        let style = if ordered { "Numbering_20_123" } else { "List_20_1" };
        let _ = write!(self.body, "<text:list text:style-name=\"{style}\">");
        let inner = Ctx { in_list: true, ..ctx };
        for item in items {
            self.body.push_str("<text:list-item>");
            let text = self.inline(&item.content);
            self.para(Self::text_style(inner), &text);
            for child in &item.children {
                self.block(child, shift, inner);
            }
            self.body.push_str("</text:list-item>");
        }
        self.body.push_str("</text:list>");
    }

    /// A full-width table with equal columns and borders; the header row is a
    /// `table:table-header-rows` (repeated on every page). Inside a list item, where
    /// OpenDocument allows no table, each row becomes a paragraph with the cells separated by
    /// tabs. Skips a table without rows.
    fn table(&mut self, t: &cs_model::Table, ctx: Ctx) {
        if t.rows.is_empty() {
            return;
        }
        let cols = t.columns().max(1);
        if ctx.in_list {
            for cells in &t.rows {
                let mut text = String::new();
                for (i, c) in cells.iter().enumerate() {
                    if i > 0 {
                        text.push_str("<text:tab/>");
                    }
                    text.push_str(&self.inline(&c.content));
                }
                self.para(Self::text_style(ctx), &text);
            }
            return;
        }
        self.tables += 1;
        self.column_counts.insert(cols);
        let _ = write!(
            self.body,
            "<table:table table:name=\"Tabella{}\" table:style-name=\"Tabella\"><table:table-column table:style-name=\"Colonne{cols}\" table:number-columns-repeated=\"{cols}\"/>",
            self.tables
        );
        for (r, cells) in t.rows.iter().enumerate() {
            let head = t.header && r == 0;
            self.body.push_str(if head { "<table:table-header-rows><table:table-row>" } else { "<table:table-row>" });
            for i in 0..cols {
                self.body.push_str("<table:table-cell table:style-name=\"Cella\" office:value-type=\"string\">");
                let text = cells.get(i).map(|c| self.inline(&c.content)).unwrap_or_default();
                self.para(if head { "Table_20_Heading" } else { "Table_20_Contents" }, &text);
                self.body.push_str("</table:table-cell>");
            }
            self.body.push_str(if head { "</table:table-row></table:table-header-rows>" } else { "</table:table-row>" });
        }
        self.body.push_str("</table:table>");
    }

    /// An image *as character* in its `Figure` paragraph, then the caption.
    ///
    /// Embeds the image bytes (converted by [`output_bytes`] for the ODT format, each image
    /// once); a missing or empty image writes the alternative text in italics instead. The
    /// frame is as large as in the DOCX; with a caption, the figure paragraph is kept with
    /// the next one.
    fn image(&mut self, img: &cs_model::Image, ctx: Ctx) {
        let bytes = self.pictures.and_then(|p| output_bytes(p, &img.src, Format::Odt)).map(<[u8]>::to_vec);
        let Some(bytes) = bytes.filter(|_| !img.src.is_empty()) else {
            let text = self.run(&missing_text(img), &[&Mark::Em], &mut true);
            self.para(Self::text_style(ctx), &text);
            return;
        };
        let n = match self.media_index.get(&img.src) {
            Some(n) => *n,
            None => {
                let (ext, mime) = if bytes.starts_with(&[0xFF, 0xD8]) {
                    ("jpeg", "image/jpeg")
                } else if bytes.starts_with(b"GIF8") {
                    ("gif", "image/gif")
                } else {
                    ("png", "image/png")
                };
                self.media.push((format!("Pictures/image{}.{ext}", self.media.len() + 1), bytes.clone(), mime));
                self.media_index.insert(img.src.clone(), self.media.len() - 1);
                self.media.len() - 1
            }
        };
        let width_in = text_width_in() * width_fraction(img, text_width_in());
        let (pw, ph) = match (img.width, img.height) {
            // Dimensioni dichiarate a zero (file rovinato): niente divisione per zero, si ripiega.
            (Some(w), Some(h)) if w > 0 && h > 0 => (f64::from(w), f64::from(h)),
            _ => png_size(&bytes).unwrap_or((4.0, 3.0)),
        };
        let height_in = width_in * ph / pw;
        self.frames += 1;
        let alt = img.alt.trim();
        let desc = if alt.is_empty() { String::new() } else { format!("<svg:desc>{}</svg:desc>", esc(alt)) };
        let frame = format!(
            "<draw:frame draw:style-name=\"Cornice\" draw:name=\"Immagine{}\" text:anchor-type=\"as-char\" svg:width=\"{width_in:.4}in\" svg:height=\"{height_in:.4}in\" draw:z-index=\"0\">\
             <draw:image xlink:href=\"{}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>{desc}</draw:frame>",
            self.frames,
            self.media[n].0
        );
        let has_caption = !cs_model::plain_text(&img.caption).trim().is_empty();
        self.para(if has_caption { "Figura_con_didascalia" } else { "Figure" }, &frame);
        if has_caption {
            let text = self.inline(&img.caption);
            self.para("Caption", &text);
        }
    }

    /// The content of an inline text, as the inside of a paragraph.
    ///
    /// Consecutive segments that carry the same safe link are grouped into a single `text:a`;
    /// refs and unknown `Other` segments contribute their text without marks.
    fn inline(&mut self, segments: &[Segment]) -> String {
        let mut out = String::new();
        let mut open_link: Option<String> = None;
        // Uno spazio all'inizio del paragrafo o dopo un altro spazio va scritto come `text:s`.
        let mut after_space = true;
        for seg in segments {
            let (text, marks): (&str, Vec<&Mark>) = match seg {
                Segment::Text(t) => (&t.text, t.marks.iter().collect()),
                Segment::Ref(r) => (&r.anchor, Vec::new()),
                Segment::Other(map) => match map.get("text") {
                    Some(Value::String(s)) => (s.as_str(), Vec::new()),
                    _ => continue,
                },
            };
            let href = marks.iter().find_map(|m| match m {
                Mark::Link { href } => crate::safe_href(href).map(str::to_owned),
                _ => None,
            });
            if open_link.is_some() && open_link != href {
                out.push_str("</text:a>");
                open_link = None;
            }
            if let (Some(h), None) = (&href, &open_link) {
                let _ = write!(
                    out,
                    "<text:a xlink:type=\"simple\" xlink:href=\"{}\" text:style-name=\"Internet_20_link\" text:visited-style-name=\"Visited_20_Internet_20_Link\">",
                    esc(h)
                );
                open_link = href.clone();
            }
            out.push_str(&self.run(text, &marks, &mut after_space));
        }
        if open_link.is_some() {
            out.push_str("</text:a>");
        }
        out
    }

    /// A piece of text with its marks: an automatic text style for the direct formatting
    /// (bold, italic, underline, strikethrough, highlight, superscript/subscript) and, inside
    /// it, the `Source_20_Text` character style for code. `after_space` carries across the
    /// pieces of a paragraph whether the last character written was a space.
    fn run(&mut self, text: &str, marks: &[&Mark], after_space: &mut bool) -> String {
        if text.is_empty() {
            return String::new();
        }
        let has = |m: &Mark| marks.contains(&m);
        let mut props = String::new();
        if has(&Mark::Strong) {
            props.push_str(" fo:font-weight=\"bold\" style:font-weight-asian=\"bold\" style:font-weight-complex=\"bold\"");
        }
        if has(&Mark::Em) {
            props.push_str(" fo:font-style=\"italic\" style:font-style-asian=\"italic\" style:font-style-complex=\"italic\"");
        }
        if has(&Mark::Underline) {
            props.push_str(" style:text-underline-style=\"solid\" style:text-underline-width=\"auto\" style:text-underline-color=\"font-color\"");
        }
        if has(&Mark::Strike) {
            props.push_str(" style:text-line-through-style=\"solid\" style:text-line-through-type=\"single\"");
        }
        if has(&Mark::Highlight) {
            props.push_str(" fo:background-color=\"#ffff00\"");
        }
        if has(&Mark::Superscript) {
            props.push_str(" style:text-position=\"super 58%\"");
        } else if has(&Mark::Subscript) {
            props.push_str(" style:text-position=\"sub 58%\"");
        }
        let mut inner = text_xml(text, after_space);
        if has(&Mark::Code) {
            inner = format!("<text:span text:style-name=\"Source_20_Text\">{inner}</text:span>");
        }
        if props.is_empty() {
            return inner;
        }
        let n = match self.text_styles.iter().position(|p| *p == props) {
            Some(n) => n,
            None => {
                self.text_styles.push(props);
                self.text_styles.len() - 1
            }
        };
        format!("<text:span text:style-name=\"T{}\">{inner}</text:span>", n + 1)
    }

    /// The whole `content.xml`: the automatic styles (frames, figure with caption, tables,
    /// text formatting) and the body.
    fn content(&self) -> String {
        let mut out = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-content {NS}><office:automatic-styles>\
             <style:style style:name=\"Cornice\" style:family=\"graphic\"><style:graphic-properties style:vertical-pos=\"top\" style:vertical-rel=\"baseline\" \
             style:horizontal-pos=\"center\" style:horizontal-rel=\"paragraph\" fo:border=\"none\" fo:padding=\"0cm\"/></style:style>\
             <style:style style:name=\"Figura_con_didascalia\" style:family=\"paragraph\" style:parent-style-name=\"Figure\">\
             <style:paragraph-properties fo:keep-with-next=\"always\"/></style:style>\
             <style:style style:name=\"Tabella\" style:family=\"table\"><style:table-properties style:width=\"{:.3}cm\" table:align=\"margins\" \
             fo:margin-top=\"0.212cm\" fo:margin-bottom=\"0.212cm\"/></style:style>\
             <style:style style:name=\"Cella\" style:family=\"table-cell\"><style:table-cell-properties fo:padding-top=\"0.05cm\" fo:padding-bottom=\"0.05cm\" \
             fo:padding-left=\"0.141cm\" fo:padding-right=\"0.141cm\" fo:border=\"0.5pt solid #808080\"/></style:style>",
            text_width_in() * 2.54
        );
        for cols in &self.column_counts {
            let _ = write!(
                out,
                "<style:style style:name=\"Colonne{cols}\" style:family=\"table-column\"><style:table-column-properties style:column-width=\"{:.3}cm\"/></style:style>",
                text_width_in() * 2.54 / *cols as f64
            );
        }
        for (i, props) in self.text_styles.iter().enumerate() {
            let _ = write!(out, "<style:style style:name=\"T{}\" style:family=\"text\"><style:text-properties{props}/></style:style>", i + 1);
        }
        out.push_str("</office:automatic-styles><office:body><office:text>");
        if self.body.is_empty() {
            out.push_str("<text:p text:style-name=\"Standard\"/>");
        }
        out.push_str(&self.body);
        out.push_str("</office:text></office:body></office:document-content>");
        out
    }
}

/// Text without marks, as the content of a paragraph (spaces, tabs and line breaks kept).
fn plain(s: &str) -> String {
    text_xml(s, &mut true)
}

/// Text as OpenDocument content: XML-escaped, newlines as `text:line-break`, tabs as
/// `text:tab`, and every space that follows another space (or opens the paragraph) as
/// `text:s`, because OpenDocument collapses runs of spaces. `after_space` is whether the
/// text written before this one ended with a space; updated for the next piece.
fn text_xml(s: &str, after_space: &mut bool) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\n' => {
                out.push_str("<text:line-break/>");
                *after_space = true;
            }
            '\t' => {
                out.push_str("<text:tab/>");
                *after_space = true;
            }
            ' ' if *after_space => out.push_str("<text:s/>"),
            ' ' => {
                out.push(' ');
                *after_space = true;
            }
            // Caratteri che XML 1.0 non ammette: tolti, come fa `xml_escape`.
            c if (c as u32) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            c => {
                match c {
                    '&' => out.push_str("&amp;"),
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    '"' => out.push_str("&quot;"),
                    c => out.push(c),
                }
                *after_space = false;
            }
        }
    }
    out
}

/// The `meta.xml`: generator, title, author (as initial creator and creator), language and
/// the root's other metadata as user-defined properties (File → Properties → Custom
/// properties in LibreOffice).
fn meta(title: &str, author: Option<&str>, lang: &str, custom: &[(String, String)]) -> String {
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-meta xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
         xmlns:meta=\"urn:oasis:names:tc:opendocument:xmlns:meta:1.0\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:xlink=\"http://www.w3.org/1999/xlink\" office:version=\"1.3\"><office:meta>\
         <meta:generator>Scrivistorie</meta:generator><dc:title>{}</dc:title>",
        esc(title.trim())
    );
    if let Some(a) = author {
        let a = esc(a.trim());
        let _ = write!(out, "<meta:initial-creator>{a}</meta:initial-creator><dc:creator>{a}</dc:creator>");
    }
    let _ = write!(out, "<dc:language>{}</dc:language>", esc(lang));
    for (k, v) in custom {
        let _ = write!(out, "<meta:user-defined meta:name=\"{}\" meta:value-type=\"string\">{}</meta:user-defined>", esc(k), esc(v));
    }
    out.push_str("</office:meta></office:document-meta>");
    out
}

/// The `META-INF/manifest.xml`: the package itself, the XML parts and every image.
fn manifest(media: &[(String, Vec<u8>, &'static str)]) -> String {
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.3\">\
         <manifest:file-entry manifest:full-path=\"/\" manifest:version=\"1.3\" manifest:media-type=\"{MIME}\"/>\
         <manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/>\
         <manifest:file-entry manifest:full-path=\"styles.xml\" manifest:media-type=\"text/xml\"/>\
         <manifest:file-entry manifest:full-path=\"meta.xml\" manifest:media-type=\"text/xml\"/>"
    );
    for (path, _, mime) in media {
        let _ = write!(out, "<manifest:file-entry manifest:full-path=\"{path}\" manifest:media-type=\"{mime}\"/>");
    }
    out.push_str("</manifest:manifest>");
    out
}

/// A named paragraph style of `styles.xml`: internal name, shown name, parent, then the
/// paragraph and text properties (already XML attributes, possibly empty).
fn pstyle(out: &mut String, name: &str, display: &str, parent: &str, extra: &str, para: &str, text: &str) {
    let _ = write!(out, "<style:style style:name=\"{name}\" style:display-name=\"{display}\" style:family=\"paragraph\"");
    if !parent.is_empty() {
        let _ = write!(out, " style:parent-style-name=\"{parent}\"");
    }
    let _ = write!(out, "{extra}>");
    if !para.is_empty() {
        let _ = write!(out, "<style:paragraph-properties{para}/>");
    }
    if !text.is_empty() {
        let _ = write!(out, "<style:text-properties{text}/>");
    }
    out.push_str("</style:style>");
}

/// The `styles.xml`: fonts, the default style with the document language (`lang` as a
/// language-region tag, for example `it-IT`), the named paragraph, character and list
/// styles, the heading outline and the A4 page with the same margins as the DOCX.
fn styles(lang: &str) -> String {
    let mut parts = lang.split('-');
    let language = parts.next().unwrap_or("it").to_ascii_lowercase();
    let country = parts.rfind(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_alphabetic()));
    let mut lang_attrs = format!(" fo:language=\"{}\"", esc(&language));
    if let Some(c) = country {
        let _ = write!(lang_attrs, " fo:country=\"{}\"", esc(&c.to_ascii_uppercase()));
    }
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-styles {NS}><office:font-face-decls>\
         <style:font-face style:name=\"Georgia\" svg:font-family=\"Georgia\" style:font-family-generic=\"roman\" style:font-pitch=\"variable\"/>\
         <style:font-face style:name=\"Courier New\" svg:font-family=\"&apos;Courier New&apos;\" style:font-family-generic=\"modern\" style:font-pitch=\"fixed\"/>\
         </office:font-face-decls><office:styles>\
         <style:default-style style:family=\"paragraph\"><style:paragraph-properties style:tab-stop-distance=\"1.25cm\" style:writing-mode=\"page\"/>\
         <style:text-properties style:font-name=\"Georgia\" fo:font-size=\"12pt\"{lang_attrs} style:font-name-asian=\"Georgia\" style:font-name-complex=\"Georgia\"/></style:default-style>"
    );
    /// The attributes shared by the styles followed by a normal paragraph.
    const NEXT: &str = " style:next-style-name=\"Standard\" style:class=\"text\"";
    let center = " fo:text-align=\"center\"";
    let bold = " fo:font-weight=\"bold\" style:font-weight-asian=\"bold\" style:font-weight-complex=\"bold\"";
    let italic = " fo:font-style=\"italic\" style:font-style-asian=\"italic\" style:font-style-complex=\"italic\"";
    let size = |pt: &str| format!(" fo:font-size=\"{pt}\" style:font-size-asian=\"{pt}\" style:font-size-complex=\"{pt}\"");
    let space = |before: &str, after: &str| format!(" fo:margin-top=\"{before}\" fo:margin-bottom=\"{after}\"");
    pstyle(&mut out, "Standard", "Standard", "", " style:class=\"text\"", " fo:margin-top=\"0cm\" fo:margin-bottom=\"0.212cm\" fo:line-height=\"125%\"", "");
    pstyle(&mut out, "Title", "Title", "Standard", NEXT, &format!("{}{center}", space("0.847cm", "0.847cm")), &format!("{bold}{}", size("26pt")));
    pstyle(&mut out, "Subtitle", "Subtitle", "Standard", NEXT, &format!("{}{center}", space("0cm", "0.423cm")), &format!("{italic}{}", size("16pt")));
    pstyle(&mut out, "Autore", "Autore", "Standard", NEXT, &format!("{}{center}", space("0cm", "0.847cm")), &size("14pt"));
    // Titoli: le stesse misure del DOCX.
    let headings = [
        ("0.847cm", "0.423cm", "18pt", bold.to_owned()),
        ("0.635cm", "0.318cm", "15pt", bold.to_owned()),
        ("0.494cm", "0.212cm", "13pt", bold.to_owned()),
        ("0.423cm", "0.212cm", "12pt", format!("{bold}{italic}")),
        ("0.353cm", "0.176cm", "12pt", italic.to_owned()),
        ("0.353cm", "0.176cm", "11pt", String::new()),
    ];
    for (i, (before, after, pt, weight)) in headings.iter().enumerate() {
        let l = i + 1;
        pstyle(
            &mut out,
            &format!("Heading_20_{l}"),
            &format!("Heading {l}"),
            "Standard",
            &format!(" style:next-style-name=\"Standard\" style:default-outline-level=\"{l}\" style:class=\"text\""),
            &format!("{} fo:keep-with-next=\"always\" fo:keep-together=\"always\"", space(before, after)),
            &format!("{weight}{}", size(pt)),
        );
    }
    pstyle(&mut out, "Quotations", "Quotations", "Standard", " style:class=\"html\"", " fo:margin-left=\"1.27cm\" fo:margin-right=\"1.27cm\"", italic);
    pstyle(&mut out, "List_20_Paragraph", "List Paragraph", "Standard", " style:class=\"list\"", " fo:margin-bottom=\"0.106cm\"", "");
    pstyle(&mut out, "Table_20_Contents", "Table Contents", "Standard", " style:class=\"extra\"", &format!("{} fo:line-height=\"108%\"", space("0.071cm", "0.071cm")), &size("10.5pt"));
    pstyle(&mut out, "Table_20_Heading", "Table Heading", "Table_20_Contents", " style:class=\"extra\"", " fo:keep-with-next=\"always\"", bold);
    pstyle(&mut out, "Cambio_20_di_20_scena", "Cambio di scena", "Standard", NEXT, &format!("{}{center} fo:keep-with-next=\"always\"", space("0.423cm", "0.423cm")), "");
    pstyle(&mut out, "Figure", "Figure", "Standard", " style:next-style-name=\"Standard\" style:class=\"extra\"", &format!("{}{center} fo:line-height=\"100%\"", space("0.423cm", "0.212cm")), "");
    pstyle(&mut out, "Caption", "Caption", "Standard", " style:next-style-name=\"Standard\" style:class=\"extra\"", &format!("{}{center}", space("0cm", "0.423cm")), &format!("{italic}{}", size("10pt")));
    pstyle(&mut out, "Contents_20_Heading", "Contents Heading", "Standard", " style:next-style-name=\"Standard\" style:class=\"index\"", &space("0.847cm", "0.423cm"), &format!("{bold}{}", size("18pt")));
    for l in 1..=6u32 {
        let indent = 0.776 * f64::from(l - 1);
        // Il punto di tabulazione a destra, per i numeri di pagina che aggiunge LibreOffice.
        let _ = write!(
            out,
            "<style:style style:name=\"Contents_20_{l}\" style:display-name=\"Contents {l}\" style:family=\"paragraph\" style:parent-style-name=\"Standard\" style:class=\"index\">\
             <style:paragraph-properties fo:margin-left=\"{indent:.3}cm\" fo:margin-bottom=\"0.106cm\"><style:tab-stops>\
             <style:tab-stop style:position=\"{:.3}cm\" style:type=\"right\" style:leader-style=\"dotted\" style:leader-text=\".\"/>\
             </style:tab-stops></style:paragraph-properties></style:style>",
            text_width_in() * 2.54 - indent
        );
    }
    // Stili di carattere.
    out.push_str(
        "<style:style style:name=\"Source_20_Text\" style:display-name=\"Source Text\" style:family=\"text\">\
         <style:text-properties style:font-name=\"Courier New\" fo:font-size=\"10.5pt\" style:font-name-asian=\"Courier New\" style:font-name-complex=\"Courier New\"/></style:style>\
         <style:style style:name=\"Internet_20_link\" style:display-name=\"Internet link\" style:family=\"text\">\
         <style:text-properties fo:color=\"#0563c1\" style:text-underline-style=\"solid\" style:text-underline-width=\"auto\" style:text-underline-color=\"font-color\"/></style:style>\
         <style:style style:name=\"Visited_20_Internet_20_Link\" style:display-name=\"Visited Internet Link\" style:family=\"text\">\
         <style:text-properties fo:color=\"#954f72\" style:text-underline-style=\"solid\" style:text-underline-width=\"auto\" style:text-underline-color=\"font-color\"/></style:style>",
    );
    // Stili di elenco: puntato e numerato, con i rientri del DOCX (1,27 cm per livello).
    let bullets = ["•", "◦", "▪"];
    for (name, display, ordered) in [("List_20_1", "List 1", false), ("Numbering_20_123", "Numbering 123", true)] {
        let _ = write!(out, "<text:list-style style:name=\"{name}\" style:display-name=\"{display}\">");
        for l in 1..=10usize {
            let pos = 1.27 * l as f64;
            let props = format!(
                "<style:list-level-properties text:list-level-position-and-space-mode=\"label-alignment\">\
                 <style:list-level-label-alignment text:label-followed-by=\"listtab\" text:list-tab-stop-position=\"{pos:.2}cm\" fo:text-indent=\"-0.635cm\" fo:margin-left=\"{pos:.2}cm\"/>\
                 </style:list-level-properties>"
            );
            if ordered {
                let _ = write!(out, "<text:list-level-style-number text:level=\"{l}\" style:num-suffix=\".\" style:num-format=\"1\">{props}</text:list-level-style-number>");
            } else {
                let _ = write!(out, "<text:list-level-style-bullet text:level=\"{l}\" text:bullet-char=\"{}\">{props}</text:list-level-style-bullet>", bullets[(l - 1) % 3]);
            }
        }
        out.push_str("</text:list-style>");
    }
    // I titoli senza numeri.
    out.push_str("<text:outline-style style:name=\"Outline\">");
    for l in 1..=10 {
        let _ = write!(out, "<text:outline-level-style text:level=\"{l}\" style:num-format=\"\"/>");
    }
    out.push_str(
        "</text:outline-style></office:styles><office:automatic-styles>\
         <style:page-layout style:name=\"Pagina\"><style:page-layout-properties fo:page-width=\"21.001cm\" fo:page-height=\"29.7cm\" \
         style:print-orientation=\"portrait\" fo:margin-top=\"2.501cm\" fo:margin-bottom=\"2.501cm\" fo:margin-left=\"2cm\" fo:margin-right=\"2cm\"/>\
         </style:page-layout></office:automatic-styles><office:master-styles>\
         <style:master-page style:name=\"Standard\" style:page-layout-name=\"Pagina\"/></office:master-styles></office:document-styles>",
    );
    out
}
