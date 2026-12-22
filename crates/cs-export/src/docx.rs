//! DOCX (Word): testo e struttura con stili con nome, per Word, LibreOffice e InDesign.
//!
//! Il file è scritto direttamente (un archivio zip di XML, WordprocessingML), senza
//! dipendenze. Tutto l'aspetto sta negli stili, così chi impagina li rimappa sui suoi:
//! InDesign, importando, propone di associare ogni stile di Word a uno stile di paragrafo
//! o di carattere del documento.
//!
//! | Scrivistorie | Stile di Word |
//! | --- | --- |
//! | titolo dell'opera (con i metadati) | `Title` (Titolo) |
//! | titoli di sezione e del testo | `Heading1`…`Heading6` (Titolo 1…6), con il livello di struttura |
//! | paragrafi | `Normal` |
//! | citazioni | `Quote` (Citazione) |
//! | elenchi | `ListParagraph` con la numerazione di Word (puntati o numerati, annidati) |
//! | cambio di scena | `SceneBreak` («Cambio di scena»), un paragrafo centrato con `* * *` |
//! | indice (più sezioni con un titolo) | campo sommario di Word, già compilato: `TOCHeading`, `TOC1`… |
//! | codice | stile di carattere `Codice` |
//! | collegamenti | collegamenti veri, stile di carattere `Hyperlink` |
//! | immagini | incorporate (`word/media`), in un paragrafo `Figura` centrato |
//! | didascalie | `Caption` (Didascalia) |
//!
//! Le immagini sono *in linea* nel loro paragrafo, con la larghezza scelta (un terzo, due
//! terzi o tutta la larghezza del testo, mai oltre la dimensione naturale a 150 dpi): InDesign
//! le importa come immagini ancorate al testo. WebP e SVG diventano PNG.
//!
//! Grassetto, corsivo, sottolineato, barrato, apice, pedice ed evidenziato sono
//! formattazione diretta dei caratteri: InDesign la conserva. I riferimenti `[[…]]`
//! diventano il loro testo. Con i metadati, titolo e campi della radice vanno anche nelle
//! proprietà del documento (File → Proprietà).

use std::fmt::Write as _;

use cs_model::{Block, BlockKind, ListItem, Mark, Segment};
use serde_json::Value;

use crate::text::mark_rank;
use crate::zip::{xml_escape as esc, ZipWriter};
use crate::images::{missing_text, output_bytes, width_fraction, Pictures};
use crate::{layouts, toc_entries, ExportDoc, Format, Options, TocEntry};

/// Namespaces of the text (WordprocessingML) and of the relationships.
const W_NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

/// Namespaces of the images (DrawingML).
const DRAWING_NS: &str = r#"xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture""#;

/// Text width: A4 (11906 twips) minus the page margins (1134 + 1134), in twips.
pub(crate) const TEXT_WIDTH_TWIPS: u32 = 11906 - 2 * 1134;

/// Width and height of a PNG (for the images converted without known dimensions).
///
/// Reads the `IHDR` chunk of the buffer: `b` must be at least 24 bytes long and carry the
/// `IHDR` signature at bytes 12..16. Returns `(width, height)` in pixels, each at least 1,
/// or `None` for anything else.
pub(crate) fn png_size(b: &[u8]) -> Option<(f64, f64)> {
    (b.len() >= 24 && &b[12..16] == b"IHDR").then(|| {
        let w = u32::from_be_bytes([b[16], b[17], b[18], b[19]]);
        let h = u32::from_be_bytes([b[20], b[21], b[22], b[23]]);
        (f64::from(w.max(1)), f64::from(h.max(1)))
    })
}

/// The text of the scene break, written centered in its own paragraph.
pub const SCENE_BREAK_TEXT: &str = "* * *";

/// Exports the document as a DOCX.
///
/// Renders `doc` with the export `options` — metadata covers, title, the sections with
/// their headings, layouts and the table of contents — and packages every part into an
/// in-memory zip ([`ZipWriter`]): `[Content_Types].xml`, the media, the relationships, the
/// core/custom properties, `styles.xml`, `numbering.xml`, `settings.xml` and
/// `document.xml`. Returns the complete DOCX as bytes, ready to be written to a file.
pub fn to_docx(doc: &ExportDoc, options: &Options) -> Vec<u8> {
    let mut w = Writer { pictures: Some(&doc.images), ..Writer::default() };
    let root = doc.sections.first();
    if options.metadata {
        if let Some(root) = root {
            // Frontespizio: copertina, titolo, sottotitolo, autore.
            for b in &root.meta.cover {
                w.block(b, 0, Ctx::default());
            }
            w.para("Title", &[], &esc_text(root.title.trim()));
            if let Some(s) = &root.meta.subtitle {
                w.para("Subtitle", &[], &esc_text(s));
            }
            if let Some(a) = &root.meta.author {
                w.para("Author", &[], &esc_text(a));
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
            let runs = if toc.iter().any(|e| e.index == i) {
                format!("<w:bookmarkStart w:id=\"{i}\" w:name=\"_Toc{i}\"/>{}<w:bookmarkEnd w:id=\"{i}\"/>", esc_text(title))
            } else {
                esc_text(title)
            };
            w.para(&format!("Heading{level}"), &[], &runs);
        }
        for b in &s.body {
            w.block(b, layout.shift, Ctx::default());
        }
    }

    let mut z = ZipWriter::new();
    z.add("[Content_Types].xml", CONTENT_TYPES.as_bytes());
    for (path, bytes) in &w.media {
        z.add(&format!("word/{path}"), bytes);
    }
    z.add("_rels/.rels", ROOT_RELS.as_bytes());
    z.add("docProps/app.xml", APP_PROPS.as_bytes());
    z.add(
        "docProps/core.xml",
        core_props(root.map(|r| r.title.as_str()).unwrap_or(""), root.map(|r| r.meta.authors.join("; ")).filter(|a| !a.is_empty()).as_deref(), &crate::lingua::word_tag(&doc.lang)).as_bytes(),
    );
    let custom = root.filter(|_| options.metadata).map(custom_props).unwrap_or_default();
    z.add("docProps/custom.xml", custom_xml(&custom).as_bytes());
    z.add("word/_rels/document.xml.rels", w.rels().as_bytes());
    z.add("word/document.xml", w.document().as_bytes());
    // La lingua del documento (correttore ortografico e sillabazione di Word).
    let word_lang = crate::lingua::word_tag(&doc.lang);
    z.add("word/styles.xml", STYLES.replacen("w:lang w:val=\"it-IT\" w:eastAsia=\"it-IT\"", &format!("w:lang w:val=\"{word_lang}\" w:eastAsia=\"{word_lang}\""), 1).as_bytes());
    z.add("word/numbering.xml", w.numbering().as_bytes());
    z.add("word/settings.xml", SETTINGS.as_bytes());
    z.finish()
}

/// Where a block sits while it is being written: inside a quote, inside a list item.
///
/// Propagated through [`Writer::block`] to choose the paragraph style and the indentation
/// of the output.
#[derive(Clone, Copy, Default)]
struct Ctx {
    /// Whether the block is inside a quote (its paragraphs use the `Quote` style).
    quote: bool,
    /// The list level containing the block (0 = first), if any.
    list_level: Option<u8>,
}

/// The DOCX writer: accumulates the body and the registries of media, links and numberings.
///
/// All the XML is built into `body`; the media, link and numbering registries feed the
/// final parts (`word/_rels/document.xml.rels`, `word/numbering.xml`). Borrows the
/// `Pictures` of the export to convert the images.
#[derive(Default)]
struct Writer<'a> {
    /// The conversion helper for the images, if any.
    pictures: Option<&'a Pictures>,
    /// Embedded images: (path under `word/`, bytes); the relationship is `rImg<n>`.
    media: Vec<(String, Vec<u8>)>,
    /// Export path → number of the embedded image (each image is embedded once).
    media_index: std::collections::HashMap<String, usize>,
    /// Drawings written so far (for the `docPr` ids, unique even for a repeated image).
    drawings: usize,
    /// The accumulated content of the `w:body`.
    body: String,
    /// External links: (id of the relationship, address).
    links: Vec<(String, String)>,
    /// Ordered lists: each one has its own numbering, which restarts from 1.
    ordered_lists: Vec<u8>,
}

impl Writer<'_> {
    /// A paragraph with a style, extra properties (already XML) and its runs.
    ///
    /// Appends a `w:p` to the body with a `w:pPr` that carries the `w:pStyle`, then the
    /// `extra_ppr` snippets verbatim and finally `runs` (the pre-rendered XML content).
    fn para(&mut self, style: &str, extra_ppr: &[String], runs: &str) {
        let _ = write!(self.body, "<w:p><w:pPr><w:pStyle w:val=\"{style}\"/>");
        for p in extra_ppr {
            self.body.push_str(p);
        }
        let _ = write!(self.body, "</w:pPr>{runs}</w:p>");
    }

    /// The Word table of contents: a TOC field already filled with the entries (each a link
    /// to its heading).
    ///
    /// Writes the `title` in the `TOCHeading` style, then one `TOC<level>` paragraph per
    /// entry, hyperlinked to the `_Toc<i>` bookmark of its heading (the bookmark is emitted
    /// on the heading itself). The page numbers are put in by Word when the field is updated
    /// (F9, or right-click → Update field); LibreOffice reads it as an index.
    fn toc(&mut self, entries: &[TocEntry], title: &str) {
        self.para("TOCHeading", &[], &esc_text(title));
        let top = entries.iter().map(|e| e.level).min().unwrap_or(1);
        let deepest = entries.iter().map(|e| e.level).max().unwrap_or(1);
        let last = entries.len() - 1;
        for (n, e) in entries.iter().enumerate() {
            let mut runs = String::new();
            if n == 0 {
                let _ = write!(
                    runs,
                    "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>\
                     <w:r><w:instrText xml:space=\"preserve\"> TOC \\o \"{top}-{deepest}\" \\h \\z \\u </w:instrText></w:r>\
                     <w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>"
                );
            }
            let _ = write!(runs, "<w:hyperlink w:anchor=\"_Toc{}\" w:history=\"1\">{}</w:hyperlink>", e.index, esc_text(&e.title));
            if n == last {
                runs.push_str("<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>");
            }
            let level = (e.level - top + 1).min(6);
            self.para(&format!("TOC{level}"), &[], &runs);
        }
    }

    /// Writes a centered `* * *` scene-break paragraph (the `SceneBreak` style).
    fn scene_break(&mut self) {
        self.para("SceneBreak", &[], &esc_text(SCENE_BREAK_TEXT));
    }

    /// Indentation (in twips) for the text that continues a list item, or a quote inside a
    /// list, at the given level.
    fn indent(level: u8) -> String {
        format!("<w:ind w:left=\"{}\"/>", 720 * (level as u32 + 1))
    }

    /// Writes a block: paragraphs, headings, quotes, lists, scene breaks, images and tables.
    ///
    /// `shift` raises the heading levels (used by the layouts inside a section); `ctx`
    /// carries the quote and list context. Unknown blocks are skipped: they have no
    /// exported equivalent.
    fn block(&mut self, b: &Block, shift: u8, ctx: Ctx) {
        match &b.kind {
            BlockKind::Paragraph { content } => {
                let runs = self.inline(content);
                let style = if ctx.quote { "Quote" } else if ctx.list_level.is_some() { "ListParagraph" } else { "Normal" };
                let extra: Vec<String> = ctx.list_level.map(Self::indent).into_iter().collect();
                self.para(style, &extra, &runs);
            }
            BlockKind::Heading { level, content } => {
                let level = (*level as usize + shift as usize).clamp(1, 6);
                let runs = self.inline(content);
                self.para(&format!("Heading{level}"), &[], &runs);
            }
            BlockKind::Quote { children } => {
                for c in children {
                    self.block(c, shift, Ctx { quote: true, ..ctx });
                }
            }
            BlockKind::List { ordered, items } => {
                let level = ctx.list_level.map_or(0, |l| (l + 1).min(8));
                // Puntati: una numerazione sola (id 1). Numerati: una nuova per elenco.
                let num_id = if *ordered {
                    self.ordered_lists.push(level);
                    self.ordered_lists.len() + 1
                } else {
                    1
                };
                self.list(items, level, num_id, shift, ctx);
            }
            BlockKind::SceneBreak => self.scene_break(),
            BlockKind::Image(img) => self.image(img, ctx),
            BlockKind::Table(t) => self.table(t),
            // Blocchi sconosciuti: non hanno un equivalente esportato.
            BlockKind::Unknown { .. } => {}
        }
    }

    /// A full-width table with equal columns and borders.
    ///
    /// The cells use the «Testo della tabella» and «Intestazione della tabella» styles (to
    /// be remapped like the others, in InDesign) and the header row repeats on every page.
    /// A trailing `Normal` paragraph is added because Word requires one between tables.
    /// Skips a table without rows.
    fn table(&mut self, t: &cs_model::Table) {
        if t.rows.is_empty() {
            return;
        }
        let cols = t.columns().max(1);
        let w = TEXT_WIDTH_TWIPS as usize / cols;
        let border = |side: &str| format!("<w:{side} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"808080\"/>");
        let borders: String = ["top", "left", "bottom", "right", "insideH", "insideV"].iter().map(|s| border(s)).collect();
        let _ = write!(
            self.body,
            "<w:tbl><w:tblPr><w:tblW w:w=\"{}\" w:type=\"dxa\"/><w:tblBorders>{borders}</w:tblBorders><w:tblLayout w:type=\"fixed\"/>\
<w:tblCellMar><w:left w:w=\"80\" w:type=\"dxa\"/><w:right w:w=\"80\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr><w:tblGrid>",
            w * cols
        );
        for _ in 0..cols {
            let _ = write!(self.body, "<w:gridCol w:w=\"{w}\"/>");
        }
        self.body.push_str("</w:tblGrid>");
        for (r, cells) in t.rows.iter().enumerate() {
            let head = t.header && r == 0;
            self.body.push_str(if head { "<w:tr><w:trPr><w:tblHeader/></w:trPr>" } else { "<w:tr>" });
            for i in 0..cols {
                let _ = write!(self.body, "<w:tc><w:tcPr><w:tcW w:w=\"{w}\" w:type=\"dxa\"/></w:tcPr>");
                let runs = cells.get(i).map(|c| self.inline(&c.content)).unwrap_or_default();
                self.para(if head { "TableHeading" } else { "TableText" }, &[], &runs);
                self.body.push_str("</w:tc>");
            }
            self.body.push_str("</w:tr>");
        }
        self.body.push_str("</w:tbl>");
        // Word vuole un paragrafo tra una tabella e quella che segue.
        self.para("Normal", &["<w:spacing w:after=\"0\"/>".to_owned()], "");
    }

    /// An inline image in its `Figura` paragraph, then the caption.
    ///
    /// Embeds the image bytes (converted by [`output_bytes`] for the DOCX format); a
    /// missing or empty image writes the alternative text in italics instead. The drawing is
    /// sized from the text width and the requested width fraction, never exceeding the
    /// natural size; the caption, if any, follows in the `Caption` style with `keepNext`
    /// binding it to the figure.
    fn image(&mut self, img: &cs_model::Image, ctx: Ctx) {
        let extra: Vec<String> = ctx.list_level.map(Self::indent).into_iter().collect();
        let bytes = self.pictures.and_then(|p| output_bytes(p, &img.src, Format::Docx)).map(<[u8]>::to_vec);
        let Some(bytes) = bytes.filter(|_| !img.src.is_empty()) else {
            let style = if ctx.quote { "Quote" } else { "Normal" };
            self.para(style, &extra, &run(&missing_text(img), &[&Mark::Em]));
            return;
        };
        let n = match self.media_index.get(&img.src) {
            Some(n) => *n,
            None => {
                let ext = if bytes.starts_with(&[0xFF, 0xD8]) {
                    "jpeg"
                } else if bytes.starts_with(b"GIF8") {
                    "gif"
                } else {
                    "png"
                };
                self.media.push((format!("media/image{}.{ext}", self.media.len() + 1), bytes.clone()));
                self.media_index.insert(img.src.clone(), self.media.len());
                self.media.len()
            }
        };
        // Misure in EMU (914400 per pollice), dalla larghezza del testo.
        let width_in = TEXT_WIDTH_TWIPS as f64 / 1440.0 * width_fraction(img, TEXT_WIDTH_TWIPS as f64 / 1440.0);
        let (pw, ph) = match (img.width, img.height) {
            // Dimensioni dichiarate a zero (file rovinato): niente divisione per zero, si ripiega.
            (Some(w), Some(h)) if w > 0 && h > 0 => (f64::from(w), f64::from(h)),
            _ => png_size(&bytes).unwrap_or((4.0, 3.0)),
        };
        let cx = (width_in * 914_400.0).round() as u64;
        let cy = (width_in * ph / pw * 914_400.0).round() as u64;
        self.drawings += 1;
        let id = self.drawings; // unico per ogni disegno, anche se l'immagine si ripete
        let alt = esc(img.alt.trim());
        let name = esc(img.src.rsplit('/').next().unwrap_or(""));
        let drawing = format!(
            "<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
             <wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{id}\" name=\"Immagine {n}\" descr=\"{alt}\"/>\
             <wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect=\"1\"/></wp:cNvGraphicFramePr>\
             <a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
             <pic:pic><pic:nvPicPr><pic:cNvPr id=\"{id}\" name=\"{name}\" descr=\"{alt}\"/><pic:cNvPicPr/></pic:nvPicPr>\
             <pic:blipFill><a:blip r:embed=\"rImg{n}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
             <pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr>\
             </pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"
        );
        let has_caption = !cs_model::plain_text(&img.caption).trim().is_empty();
        // L'ordine degli elementi di w:pPr è fisso: keepNext prima del rientro.
        let mut fig_extra: Vec<String> = if has_caption { vec!["<w:keepNext/>".into()] } else { Vec::new() };
        fig_extra.extend(extra.iter().cloned());
        self.para("Figura", &fig_extra, &drawing);
        if has_caption {
            let runs = self.inline(&img.caption);
            self.para("Caption", &extra, &runs);
        }
    }

    /// Writes a list: a numbered or bulleted `w:numPr` paragraph per item, then the children.
    ///
    /// Each item becomes a `ListParagraph` (or `Quote`) with `w:numPr` at `level` under the
    /// numbering `num_id`; the item's child blocks are written beneath it at the next level.
    fn list(&mut self, items: &[ListItem], level: u8, num_id: usize, shift: u8, ctx: Ctx) {
        for item in items {
            let runs = self.inline(&item.content);
            let numpr = format!("<w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"{num_id}\"/></w:numPr>");
            let style = if ctx.quote { "Quote" } else { "ListParagraph" };
            self.para(style, &[numpr], &runs);
            for child in &item.children {
                self.block(child, shift, Ctx { list_level: Some(level), ..ctx });
            }
        }
    }

    /// The runs of an inline content.
    ///
    /// Consecutive segments that carry the same safe link are grouped into a single
    /// `w:hyperlink`; refs and unknown `Other` segments contribute their text without marks
    /// (segments without text are skipped). Returns the XML runs, not yet wrapped in a
    /// paragraph.
    fn inline(&mut self, segments: &[Segment]) -> String {
        let mut out = String::new();
        // Segmenti consecutivi con lo stesso collegamento stanno in un solo `w:hyperlink`.
        let mut open_link: Option<String> = None;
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
                out.push_str("</w:hyperlink>");
                open_link = None;
            }
            if let (Some(h), None) = (&href, &open_link) {
                let id = self.link_id(h);
                let _ = write!(out, "<w:hyperlink r:id=\"{id}\" w:history=\"1\">");
                open_link = href.clone();
            }
            out.push_str(&run(text, &marks));
        }
        if open_link.is_some() {
            out.push_str("</w:hyperlink>");
        }
        out
    }

    /// The id of the `w:hyperlink` relationship for `href`, creating it if missing.
    ///
    /// Reuses the existing `rLink<n>` when the address was already linked, otherwise records
    /// a new one in `self.links` (which [`Writer::rels`] turns into relationship elements).
    fn link_id(&mut self, href: &str) -> String {
        if let Some((id, _)) = self.links.iter().find(|(_, h)| h == href) {
            return id.clone();
        }
        let id = format!("rLink{}", self.links.len() + 1);
        self.links.push((id.clone(), href.to_owned()));
        id
    }

    /// The whole `word/document.xml` around the collected body.
    ///
    /// Wraps `self.body` in the `w:document` root with the main and DrawingML namespaces,
    /// plus a single section with the A4 page size and the standard margins.
    fn document(&self) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:document {W_NS} {DRAWING_NS}><w:body>{}\
             <w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
             <w:pgMar w:top=\"1418\" w:right=\"1134\" w:bottom=\"1418\" w:left=\"1134\" w:header=\"709\" w:footer=\"709\" w:gutter=\"0\"/>\
             </w:sectPr></w:body></w:document>",
            self.body
        )
    }

    /// The `word/_rels/document.xml.rels` with the style, numbering, settings, image and
    /// hyperlink relationships.
    ///
    /// Always declares the styles, numbering and settings parts, then one `rImg<n>` per
    /// embedded image and one external hyperlink per recorded link.
    fn rels(&self) -> String {
        let mut out = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
             <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
             <Relationship Id=\"rStyles\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>\
             <Relationship Id=\"rNumbering\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering\" Target=\"numbering.xml\"/>\
             <Relationship Id=\"rSettings\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings\" Target=\"settings.xml\"/>",
        );
        for (i, (path, _)) in self.media.iter().enumerate() {
            let _ = write!(
                out,
                "<Relationship Id=\"rImg{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"{path}\"/>",
                i + 1
            );
        }
        for (id, href) in &self.links {
            let _ = write!(
                out,
                "<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"{}\" TargetMode=\"External\"/>",
                esc(href)
            );
        }
        out.push_str("</Relationships>");
        out
    }

    /// Numberings: 1 for the bullets; from 2 on, one per numbered list, restarting at 1 at
    /// the level where the list begins.
    ///
    /// Defines two abstract numberings (`0` bullets with three repeated glyphs, `1` decimal)
    /// with nine levels each, plus a `w:num` instance for every ordered list recorded in
    /// `self.ordered_lists`, each restarting where its list begins.
    fn numbering(&self) -> String {
        let mut out = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:numbering {W_NS}>");
        let bullets = ["•", "◦", "▪"];
        for (abs, ordered) in [(0, false), (1, true)] {
            let _ = write!(out, "<w:abstractNum w:abstractNumId=\"{abs}\"><w:multiLevelType w:val=\"hybridMultilevel\"/>");
            for l in 0..9u32 {
                let (fmt, text) = if ordered {
                    ("decimal", format!("%{}.", l + 1))
                } else {
                    ("bullet", bullets[l as usize % 3].to_owned())
                };
                let _ = write!(
                    out,
                    "<w:lvl w:ilvl=\"{l}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"{fmt}\"/><w:lvlText w:val=\"{text}\"/>\
                     <w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"{}\" w:hanging=\"360\"/></w:pPr></w:lvl>",
                    720 * (l + 1)
                );
            }
            out.push_str("</w:abstractNum>");
        }
        out.push_str("<w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>");
        for (i, level) in self.ordered_lists.iter().enumerate() {
            let _ = write!(
                out,
                "<w:num w:numId=\"{}\"><w:abstractNumId w:val=\"1\"/><w:lvlOverride w:ilvl=\"{level}\"><w:startOverride w:val=\"1\"/></w:lvlOverride></w:num>",
                i + 2
            );
        }
        out.push_str("</w:numbering>");
        out
    }
}

/// Text as an unformatted run (XML-escaped, without character properties).
fn esc_text(s: &str) -> String {
    run(s, &[])
}

/// A run: character properties, then the text (line breaks and tabs as elements).
///
/// Applies the marks, sorted in the order the WordprocessingML schema requires, as
/// character properties — the `Codice`/`Hyperlink` character styles, then bold, italic,
/// strikethrough, yellow highlight, underline and super/subscript. Inside the `w:t`, newlines become
/// `w:br` and tabs `w:tab`; empty text yields no run at all.
fn run(text: &str, marks: &[&Mark]) -> String {
    if text.is_empty() {
        return String::new();
    }
    let mut marks: Vec<&Mark> = marks.to_vec();
    marks.sort_by_key(|m| mark_rank(m));
    // Ordine degli elementi imposto dallo schema di WordprocessingML.
    let mut rpr = String::new();
    let has = |m: &Mark| marks.contains(&m);
    if has(&Mark::Code) {
        rpr.push_str("<w:rStyle w:val=\"Codice\"/>");
    } else if marks.iter().any(|m| matches!(m, Mark::Link { .. })) {
        rpr.push_str("<w:rStyle w:val=\"Hyperlink\"/>");
    }
    if has(&Mark::Strong) {
        rpr.push_str("<w:b/><w:bCs/>");
    }
    if has(&Mark::Em) {
        rpr.push_str("<w:i/><w:iCs/>");
    }
    if has(&Mark::Strike) {
        rpr.push_str("<w:strike/>");
    }
    if has(&Mark::Highlight) {
        rpr.push_str("<w:highlight w:val=\"yellow\"/>");
    }
    if has(&Mark::Underline) {
        rpr.push_str("<w:u w:val=\"single\"/>");
    }
    if has(&Mark::Superscript) {
        rpr.push_str("<w:vertAlign w:val=\"superscript\"/>");
    } else if has(&Mark::Subscript) {
        rpr.push_str("<w:vertAlign w:val=\"subscript\"/>");
    }
    let mut out = String::from("<w:r>");
    if !rpr.is_empty() {
        let _ = write!(out, "<w:rPr>{rpr}</w:rPr>");
    }
    let mut first = true;
    for line in text.split('\n') {
        if !first {
            out.push_str("<w:br/>");
        }
        first = false;
        let mut first_part = true;
        for part in line.split('\t') {
            if !first_part {
                out.push_str("<w:tab/>");
            }
            first_part = false;
            if !part.is_empty() {
                let _ = write!(out, "<w:t xml:space=\"preserve\">{}</w:t>", esc(part));
            }
        }
    }
    out.push_str("</w:r>");
    out
}

/// The `docProps/core.xml` with title, author and document language.
///
/// `author` is optional and becomes the `dc:creator`; the title and the author are trimmed
/// and XML-escaped, and `lang` goes in `dc:language`.
fn core_props(title: &str, author: Option<&str>, lang: &str) -> String {
    let creator = author.map(|a| format!("<dc:creator>{}</dc:creator>", esc(a.trim()))).unwrap_or_default();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" \
         xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\
         <dc:title>{}</dc:title>{creator}<dc:language>{lang}</dc:language></cp:coreProperties>",
        esc(title.trim())
    )
}

/// The root's metadata as custom properties, with the schema labels.
///
/// Subtitle first, then the other metadata fields with their labels; the author goes in the
/// core properties instead. Each element is a `(label, text)` pair ready for [`custom_xml`].
pub(crate) fn custom_props(root: &crate::Section) -> Vec<(String, String)> {
    let m = &root.meta;
    m.subtitle
        .iter()
        .map(|s| ("Sottotitolo".to_owned(), s.clone()))
        .chain(m.fields.iter().map(|f| (f.label.clone(), f.text.clone())))
        .collect()
}

/// The `docProps/custom.xml` from the custom properties.
///
/// Each property becomes a `vt:lpwstr` element with the mandatory `fmtid` and a `pid`
/// starting at 2 in order.
fn custom_xml(props: &[(String, String)]) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/custom-properties\" \
         xmlns:vt=\"http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes\">",
    );
    for (i, (k, v)) in props.iter().enumerate() {
        let _ = write!(
            out,
            "<property fmtid=\"{{D5CDD505-2E9C-101B-9397-08002B2CF9AE}}\" pid=\"{}\" name=\"{}\"><vt:lpwstr>{}</vt:lpwstr></property>",
            i + 2,
            esc(k),
            esc(v)
        );
    }
    out.push_str("</Properties>");
    out
}

/// The `[Content_Types].xml` part: the type of every part of the package.
const CONTENT_TYPES: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Default Extension=\"png\" ContentType=\"image/png\"/>\
<Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/>\
<Default Extension=\"gif\" ContentType=\"image/gif\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
<Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/>\
<Override PartName=\"/word/settings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml\"/>\
<Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>\
<Override PartName=\"/docProps/app.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.extended-properties+xml\"/>\
<Override PartName=\"/docProps/custom.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.custom-properties+xml\"/>\
</Types>";

/// The `_rels/.rels` part: where the document and its properties are.
const ROOT_RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/>\
<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/>\
<Relationship Id=\"rId3\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties\" Target=\"docProps/app.xml\"/>\
<Relationship Id=\"rId4\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/custom-properties\" Target=\"docProps/custom.xml\"/>\
</Relationships>";

/// The `docProps/app.xml` part: the name of the program.
const APP_PROPS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\"><Application>Scrivistorie</Application></Properties>";

/// The `word/settings.xml` part.
const SETTINGS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<w:settings xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
<w:defaultTabStop w:val=\"708\"/><w:characterSpacingControl w:val=\"doNotCompress\"/><w:compat/>\
</w:settings>";

/// The `word/styles.xml` part. The built-in style names (`heading 1`, `Title`, `Quote`…)
/// are Word's internal ids: Word shows them translated ("Titolo 1", "Citazione") and
/// recognizes them as an outline structure; the custom ones (`Figura`, `Codice`…) carry
/// display names the page layout can remap (for instance in InDesign).
const STYLES: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Georgia\" w:hAnsi=\"Georgia\" w:eastAsia=\"Georgia\" w:cs=\"Georgia\"/>\
<w:sz w:val=\"24\"/><w:szCs w:val=\"24\"/><w:lang w:val=\"it-IT\" w:eastAsia=\"it-IT\" w:bidi=\"ar-SA\"/></w:rPr></w:rPrDefault>\
<w:pPrDefault><w:pPr><w:spacing w:after=\"120\" w:line=\"300\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults>\
<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Title\"><w:name w:val=\"Title\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>\
<w:pPr><w:spacing w:before=\"480\" w:after=\"480\"/><w:jc w:val=\"center\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"52\"/><w:szCs w:val=\"52\"/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Subtitle\"><w:name w:val=\"Subtitle\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>\
<w:pPr><w:spacing w:before=\"0\" w:after=\"240\"/><w:jc w:val=\"center\"/></w:pPr><w:rPr><w:i/><w:sz w:val=\"32\"/><w:szCs w:val=\"32\"/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Author\"><w:name w:val=\"Autore\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>\
<w:pPr><w:spacing w:before=\"0\" w:after=\"480\"/><w:jc w:val=\"center\"/></w:pPr><w:rPr><w:sz w:val=\"28\"/><w:szCs w:val=\"28\"/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>\
<w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before=\"480\" w:after=\"240\"/><w:outlineLvl w:val=\"0\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"36\"/><w:szCs w:val=\"36\"/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Heading2\"><w:name w:val=\"heading 2\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>\
<w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before=\"360\" w:after=\"180\"/><w:outlineLvl w:val=\"1\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"30\"/><w:szCs w:val=\"30\"/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Heading3\"><w:name w:val=\"heading 3\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>\
<w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before=\"280\" w:after=\"120\"/><w:outlineLvl w:val=\"2\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"26\"/><w:szCs w:val=\"26\"/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Heading4\"><w:name w:val=\"heading 4\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>\
<w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before=\"240\" w:after=\"120\"/><w:outlineLvl w:val=\"3\"/></w:pPr><w:rPr><w:b/><w:i/><w:sz w:val=\"24\"/><w:szCs w:val=\"24\"/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Heading5\"><w:name w:val=\"heading 5\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>\
<w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before=\"200\" w:after=\"100\"/><w:outlineLvl w:val=\"4\"/></w:pPr><w:rPr><w:i/><w:sz w:val=\"24\"/><w:szCs w:val=\"24\"/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Heading6\"><w:name w:val=\"heading 6\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>\
<w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before=\"200\" w:after=\"100\"/><w:outlineLvl w:val=\"5\"/></w:pPr><w:rPr><w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Quote\"><w:name w:val=\"Quote\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>\
<w:pPr><w:ind w:left=\"720\" w:right=\"720\"/></w:pPr><w:rPr><w:i/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"ListParagraph\"><w:name w:val=\"List Paragraph\"/><w:basedOn w:val=\"Normal\"/><w:qFormat/>\
<w:pPr><w:spacing w:after=\"60\"/><w:ind w:left=\"720\"/><w:contextualSpacing/></w:pPr></w:style>\
<w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"TableText\"><w:name w:val=\"Testo della tabella\"/><w:basedOn w:val=\"Normal\"/><w:qFormat/>\
<w:pPr><w:spacing w:before=\"40\" w:after=\"40\" w:line=\"260\" w:lineRule=\"auto\"/></w:pPr><w:rPr><w:sz w:val=\"21\"/><w:szCs w:val=\"21\"/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"TableHeading\"><w:name w:val=\"Intestazione della tabella\"/><w:basedOn w:val=\"TableText\"/><w:qFormat/>\
<w:pPr><w:keepNext/></w:pPr><w:rPr><w:b/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"SceneBreak\"><w:name w:val=\"Cambio di scena\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>\
<w:pPr><w:keepNext/><w:spacing w:before=\"240\" w:after=\"240\"/><w:jc w:val=\"center\"/></w:pPr></w:style>\
<w:style w:type=\"paragraph\" w:customStyle=\"1\" w:styleId=\"Figura\"><w:name w:val=\"Figura\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>\
<w:pPr><w:spacing w:before=\"240\" w:after=\"120\" w:line=\"240\" w:lineRule=\"auto\"/><w:jc w:val=\"center\"/></w:pPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Caption\"><w:name w:val=\"caption\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/>\
<w:pPr><w:spacing w:after=\"240\"/><w:jc w:val=\"center\"/></w:pPr><w:rPr><w:i/><w:sz w:val=\"20\"/><w:szCs w:val=\"20\"/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"TOCHeading\"><w:name w:val=\"TOC Heading\"/><w:basedOn w:val=\"Heading1\"/><w:next w:val=\"Normal\"/><w:qFormat/>\
<w:pPr><w:outlineLvl w:val=\"9\"/></w:pPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"TOC1\"><w:name w:val=\"toc 1\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/>\
<w:pPr><w:spacing w:after=\"60\"/><w:ind w:left=\"0\"/></w:pPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"TOC2\"><w:name w:val=\"toc 2\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/>\
<w:pPr><w:spacing w:after=\"60\"/><w:ind w:left=\"440\"/></w:pPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"TOC3\"><w:name w:val=\"toc 3\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/>\
<w:pPr><w:spacing w:after=\"60\"/><w:ind w:left=\"880\"/></w:pPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"TOC4\"><w:name w:val=\"toc 4\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/>\
<w:pPr><w:spacing w:after=\"60\"/><w:ind w:left=\"1320\"/></w:pPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"TOC5\"><w:name w:val=\"toc 5\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/>\
<w:pPr><w:spacing w:after=\"60\"/><w:ind w:left=\"1760\"/></w:pPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"TOC6\"><w:name w:val=\"toc 6\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/>\
<w:pPr><w:spacing w:after=\"60\"/><w:ind w:left=\"2200\"/></w:pPr></w:style>\
<w:style w:type=\"character\" w:default=\"1\" w:styleId=\"DefaultParagraphFont\"><w:name w:val=\"Default Paragraph Font\"/><w:uiPriority w:val=\"1\"/><w:semiHidden/></w:style>\
<w:style w:type=\"character\" w:customStyle=\"1\" w:styleId=\"Codice\"><w:name w:val=\"Codice\"/><w:basedOn w:val=\"DefaultParagraphFont\"/>\
<w:rPr><w:rFonts w:ascii=\"Courier New\" w:hAnsi=\"Courier New\" w:cs=\"Courier New\"/><w:sz w:val=\"21\"/></w:rPr></w:style>\
<w:style w:type=\"character\" w:styleId=\"Hyperlink\"><w:name w:val=\"Hyperlink\"/><w:basedOn w:val=\"DefaultParagraphFont\"/>\
<w:rPr><w:color w:val=\"0563C1\"/><w:u w:val=\"single\"/></w:rPr></w:style>\
</w:styles>";
