//! EPUB 3: the same content as the HTML, divided into chapters, with a table of contents
//! and metadata.
//!
//! - The title page has the title of the work, its fields and the root's text (for example
//!   a dedication).
//! - Each section with a highest-level title (usually the chapters) opens a new XHTML
//!   file; everything that follows, up to the next chapter, stays in the same file.
//! - The table of contents (`nav.xhtml`) lists chapters and subsections; with the `toc`
//!   option it is also a page of the book, after the title page.
//! - Images in the `images/` folder, declared in the manifest.
//! - Metadata: title, language, author (the `autore` field, if any), identifier (the root's
//!   id) and modification date, as EPUB 3 requires.

use std::fmt::Write as _;

use crate::html::{anchor, nested_list, section, title_block, CSS};
use crate::zip::{xml_escape as esc, ZipWriter};
use crate::{layouts, toc_entries, ExportDoc, Options};

/// One exported chapter: its title and the accumulated XHTML body.
struct Chapter {
    /// The title, for the page and the table of contents.
    title: String,
    /// The content of the page's `<body>`.
    body: String,
}

/// Exports the document as EPUB 3.
///
/// Returns the complete EPUB archive bytes, using the current UTC time as the modification
/// date. It cannot fail: a missing image becomes its alternative text.
pub fn to_epub(doc: &ExportDoc, options: &Options) -> Vec<u8> {
    to_epub_at(doc, options, &utc_now())
}

/// Like [`to_epub`], with the modification date given (for tests: same document, same file).
///
/// `modified` must be an RFC 3339 timestamp as it lands in `dcterms:modified`.
pub(crate) fn to_epub_at(doc: &ExportDoc, options: &Options, modified: &str) -> Vec<u8> {
    // Come nel PDF, il titolo dell'opera va nei metadati e nel frontespizio.
    let options = Options { metadata: true, ..options.clone() };
    let root = doc.sections.first();
    let title = root.map(|r| r.title.trim()).filter(|t| !t.is_empty()).unwrap_or(crate::lingua::untitled(&doc.lang)).to_owned();
    let lays = layouts(doc, &options);
    // Il livello dei capitoli: il titolo di sezione più alto.
    let top = lays.iter().skip(1).filter_map(|l| l.heading).min();
    let mut chapters = vec![Chapter {
        title: title.clone(),
        body: root.map(title_block).unwrap_or_default(),
    }];
    // In quale file finisce ogni sezione, per i collegamenti dell'indice.
    let mut file_of = vec![0usize; doc.sections.len()];
    for (i, (s, layout)) in doc.sections.iter().zip(&lays).enumerate() {
        if i > 0 && layout.heading.is_some() && layout.heading == top {
            let t = if s.title.trim().is_empty() { crate::lingua::untitled(&doc.lang) } else { s.title.trim() };
            chapters.push(Chapter { title: t.to_owned(), body: String::new() });
        }
        file_of[i] = chapters.len() - 1;
        chapters.last_mut().expect("almeno il frontespizio").body.push_str(&section(s, *layout, crate::lingua::untitled(&doc.lang)));
    }
    // L'indice del lettore elenca sempre capitoli e sottosezioni; con l'opzione è anche una
    // pagina del libro, dopo il frontespizio.
    let entries: Vec<(u8, String, String)> = {
        let all = toc_entries(doc, &Options { toc: true, ..options.clone() }, &lays);
        if all.is_empty() {
            // Meno di due titoli: l'indice elenca i file che ci sono (almeno il frontespizio:
            // l'indice di un EPUB non può essere vuoto).
            let files: Vec<(u8, String, String)> =
                chapters.iter().enumerate().skip(1).map(|(i, c)| (1, c.title.clone(), file_name(i))).collect();
            if files.is_empty() { vec![(1, title.clone(), file_name(0))] } else { files }
        } else {
            all.iter()
                .map(|e| {
                    let file = file_name(file_of[e.index]);
                    // Il titolo di un capitolo apre il suo file: basta il file.
                    let href = if lays[e.index].heading == top {
                        file
                    } else {
                        format!("{file}#{}", anchor(&doc.sections[e.index]))
                    };
                    (e.level, e.title.clone(), href)
                })
                .collect()
        }
    };
    let toc_page = options.toc && !toc_entries(doc, &options, &lays).is_empty();

    let authors = root.map(|r| r.meta.authors.clone()).unwrap_or_default();
    let id = root.map(|r| r.id.to_string()).unwrap_or_else(|| "scrivistorie".into());

    // Le immagini usate, nella cartella `images/` accanto ai capitoli.
    let images = doc.linked_images(crate::Format::Epub);
    let mut z = ZipWriter::new();
    // Il primo file, non compresso: così il tipo si riconosce leggendo l'inizio dell'archivio.
    z.add_stored("mimetype", b"application/epub+zip");
    z.add("META-INF/container.xml", CONTAINER.as_bytes());
    // La copertina, segnata nel manifest perché le librerie la mostrino come tale.
    let cover = doc.cover.as_deref().map(|c| crate::images::output_path(c, crate::Format::Epub));
    z.add(
        "OEBPS/content.opf",
        opf(&id, &title, &authors, modified, chapters.len(), toc_page, &images, cover.as_deref(), &doc.lang).as_bytes(),
    );
    z.add("OEBPS/nav.xhtml", nav(&title, &entries, toc_page, crate::toc_title(doc), &doc.lang).as_bytes());
    z.add("OEBPS/stile.css", CSS.as_bytes());
    for (i, c) in chapters.iter().enumerate() {
        z.add(&format!("OEBPS/{}", file_name(i)), page(&c.title, &c.body, &doc.lang).as_bytes());
    }
    for (path, bytes) in &images {
        z.add(&format!("OEBPS/{path}"), bytes);
    }
    z.finish()
}

/// The file name of a chapter: `frontespizio.xhtml` for the front matter,
/// `capitolo-NNN.xhtml` otherwise.
///
/// Chapter 0 is always the front matter; later chapters get a zero-padded, three-digit
/// number so the files sort in order.
fn file_name(i: usize) -> String {
    if i == 0 {
        "frontespizio.xhtml".into()
    } else {
        format!("capitolo-{i:03}.xhtml")
    }
}

/// One XHTML page with the given title, body and language.
///
/// Wraps `body` in an XHTML document with the UTF-8 charset, the shared `stile.css`
/// stylesheet and the given `lang` (doubled as `xml:lang`). The title is escaped.
fn page(title: &str, body: &str, lang: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n\
         <html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"{lang}\" xml:lang=\"{lang}\">\n\
         <head>\n<meta charset=\"utf-8\"/>\n<title>{}</title>\n<link rel=\"stylesheet\" type=\"text/css\" href=\"stile.css\"/>\n</head>\n\
         <body>\n{body}</body>\n</html>\n",
        esc(title)
    )
}

/// The table of contents: with `visible` it is also a book page, with the title in the
/// book's language; otherwise only the reader's nav (hidden in the text).
///
/// Builds the `toc` navigation (nested list) plus a `landmarks` navigation pointing at the
/// title page and, when visible, at the table of contents itself.
fn nav(title: &str, entries: &[(u8, String, String)], visible: bool, toc_title: &str, lang: &str) -> String {
    let list = nested_list(entries);
    let hidden = if visible { "" } else { " hidden=\"hidden\"" };
    // La voce dell'indice tra i punti di riferimento solo se l'indice è una pagina del libro.
    let toc_landmark =
        if visible { format!("<li><a epub:type=\"toc\" href=\"#toc\">{toc_title}</a></li>\n") } else { String::new() };
    let body = format!(
        "<nav epub:type=\"toc\" id=\"toc\"{hidden}>\n<h1>{toc_title}</h1>\n{list}</nav>\n\
         <nav epub:type=\"landmarks\" id=\"landmarks\" hidden=\"hidden\">\n<ol>\n\
         <li><a epub:type=\"titlepage\" href=\"{}\">{}</a></li>\n{toc_landmark}</ol>\n</nav>\n",
        file_name(0),
        esc(title)
    );
    page(toc_title, &body, lang).replacen("<body>", "<body class=\"indice\">", 1)
}

/// The `content.opf` package file: metadata, manifest and spine.
///
/// Declares `nav.xhtml` and `stile.css`, an item per image (marking the cover image as
/// such, plus an EPUB-2 `meta name="cover"` fallback), an item per chapter and the spine
/// order with the table-of-contents page right after the front matter when enabled.
#[allow(clippy::too_many_arguments)]
fn opf(
    id: &str,
    title: &str,
    authors: &[String],
    modified: &str,
    chapters: usize,
    toc_page: bool,
    images: &[(String, Vec<u8>)],
    cover: Option<&str>,
    lang: &str,
) -> String {
    let mut manifest = String::from(
        "<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n\
         <item id=\"stile\" href=\"stile.css\" media-type=\"text/css\"/>\n",
    );
    let mut cover_id = None;
    for (i, (path, _)) in images.iter().enumerate() {
        let ext = path.rsplit_once('.').map_or("", |(_, e)| e);
        let props = if cover == Some(path.as_str()) {
            cover_id = Some(format!("img{i}"));
            " properties=\"cover-image\""
        } else {
            ""
        };
        let _ = writeln!(manifest, "<item id=\"img{i}\" href=\"{}\" media-type=\"{}\"{props}/>", esc(path), crate::images::mime_of(ext));
    }
    let mut spine = String::new();
    for i in 0..chapters {
        let _ = writeln!(manifest, "<item id=\"c{i}\" href=\"{}\" media-type=\"application/xhtml+xml\"/>", file_name(i));
        let _ = writeln!(spine, "<itemref idref=\"c{i}\"/>");
        // L'indice come pagina, subito dopo il frontespizio.
        if i == 0 && toc_page {
            spine.push_str("<itemref idref=\"nav\"/>\n");
        }
    }
    // Un `dc:creator` per ogni autore.
    let mut creator: String = authors.iter().map(|a| format!("<dc:creator>{}</dc:creator>\n", esc(a))).collect();
    // Anche nella forma di EPUB 2, che alcuni lettori guardano ancora.
    if let Some(c) = cover_id {
        creator.push_str(&format!("<meta name=\"cover\" content=\"{c}\"/>\n"));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"uid\" xml:lang=\"{lang}\">\n\
         <metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n\
         <dc:identifier id=\"uid\">urn:uuid:{id}</dc:identifier>\n<dc:title>{}</dc:title>\n<dc:language>{lang}</dc:language>\n{creator}\
         <meta property=\"dcterms:modified\">{modified}</meta>\n<meta name=\"generator\" content=\"Scrivistorie\"/>\n</metadata>\n\
         <manifest>\n{manifest}</manifest>\n<spine>\n{spine}</spine>\n</package>\n",
        esc(title)
    )
}

/// The `META-INF/container.xml`: where the package file is.
const CONTAINER: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\n\
<rootfiles><rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles>\n\
</container>\n";

/// The current UTC date and time, in `YYYY-MM-DDThh:mm:ssZ` format.
///
/// Always valid, without external crates: seconds since the epoch (0 when the clock is
/// before the epoch) are converted with Hinnant's civil-date algorithm and formatted
/// zero-padded.
fn utc_now() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (days, rem) = (secs / 86_400, secs % 86_400);
    // Da giorni dal 1970 a data civile (algoritmo di Howard Hinnant).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
/// The current UTC timestamp, for tests.
pub(crate) fn utc_now_for_tests() -> String {
    utc_now()
}
