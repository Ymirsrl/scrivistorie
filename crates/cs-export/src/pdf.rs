//! PDF: compiles the Typst source with the embedded Typst library.
//!
//! The engine ([`Engine`]) is created once: it loads Typst's standard library and the
//! fonts (the embedded ones, the system ones and those in the folders indicated).
//! Every compilation sees the source produced by [`crate::to_typst`] and the images of
//! the document (`images/…`): no access to other files nor to the network.

use std::path::PathBuf;
use std::sync::Mutex;

use typst::diag::{FileError, FileResult, Severity, SourceDiagnostic};
use typst::foundations::{Bytes, Datetime};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World, WorldExt};
use typst_kit::fonts::FontStore;
use typst_layout::PagedDocument;

/// A compilation error, with Typst's messages and the line they are on.
///
/// The messages are already formatted for the user (`riga 12: messaggio`); see
/// [`SingleFile::describe`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileError {
    /// One line per error: `riga 12: messaggio`.
    pub messages: Vec<String>,
}

/// Formats the value for display.
impl std::fmt::Display for CompileError {
    /// Writes all the error messages joined with `;`.
    ///
    /// Used when the error surfaces in user-facing text.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.messages.join("; "))
    }
}

/// Error type for PDF compilation failures.
impl std::error::Error for CompileError {}

/// The standard library and the fonts, shared by every compilation.
///
/// Created once per process (it embeds the full Typst stdlib and scans the font
/// folders) and reused across exports; an internal lock runs one compilation at a time, to
/// keep the memory used by Typst's global caches under control.
pub struct Engine {
    /// Typst's standard library, lazily hashed as `World` requires.
    library: LazyHash<Library>,
    /// The fonts from the embedded set, the given folders and (optionally) the system.
    fonts: FontStore,
    /// The file id of the single project source (`/main.typ`).
    main: FileId,
    /// Typst uses global caches: one compilation at a time keeps memory under control.
    lock: Mutex<()>,
}

impl Engine {
    /// Prepares the engine with the embedded fonts, the system fonts (if `system_fonts`)
    /// and the fonts from the `font_dirs` folders.
    ///
    /// The heavy part (font scanning) happens here; call it once at startup.
    pub fn new(font_dirs: &[PathBuf], system_fonts: bool) -> Engine {
        let mut fonts = FontStore::new();
        fonts.extend(typst_kit::fonts::embedded());
        for dir in font_dirs {
            fonts.extend(typst_kit::fonts::scan(dir));
        }
        if system_fonts {
            fonts.extend(typst_kit::fonts::system());
        }
        let main = FileId::new(RootedPath::new(
            VirtualRoot::Project,
            VirtualPath::new("/main.typ").expect("percorso valido"),
        ));
        Engine { library: LazyHash::new(Library::default()), fonts, main, lock: Mutex::new(()) }
    }

    /// The names of the available font families, in alphabetical order.
    ///
    /// The order ignores the case; repeated names are dropped.
    pub fn families(&self) -> Vec<String> {
        let mut v: Vec<String> = self.fonts.book().families().map(|(name, _)| name.to_owned()).collect();
        v.sort_by_key(|n| n.to_lowercase());
        v.dedup();
        v
    }

    /// The number of available font families (not of single faces: a family usually has
    /// several weights).
    pub fn font_count(&self) -> usize {
        self.fonts.book().families().count()
    }

    /// Compiles `source` into a PDF.
    ///
    /// Convenience wrapper with no images (a document without pictures). Errors are
    /// [`CompileError`] carrying the formatted Typst diagnostics.
    pub fn compile(&self, source: &str) -> Result<Vec<u8>, CompileError> {
        self.compile_with(source, &crate::Pictures::new())
    }

    /// Compiles `source` into a PDF; the `images/…` files are read from `images`.
    ///
    /// Discards the warnings and the placed-image report; see
    /// [`compile_full`](Self::compile_full) for those.
    pub fn compile_with(&self, source: &str, images: &crate::Pictures) -> Result<Vec<u8>, CompileError> {
        self.compile_full(source, images).map(|c| c.pdf)
    }

    /// Compiles `source` into a PDF and also reports Typst's warnings and where the images
    /// ended up, with their size on the page (to check the resolution).
    ///
    /// Takes the internal lock for the whole compile; Typst's cache is also pruned
    /// (`evict`) afterwards to bound memory.
    pub fn compile_full(&self, source: &str, images: &crate::Pictures) -> Result<Compiled, CompileError> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let world = SingleFile { engine: self, source: Source::new(self.main, source.to_owned()), images };
        let warned = typst::compile::<PagedDocument>(&world);
        let warnings = warned.warnings.iter().map(|d| world.describe(d)).collect();
        let result = warned.output.and_then(|doc| {
            let placed = placed_images(&doc, images);
            typst_pdf::pdf(&doc, &typst_pdf::PdfOptions::default()).map(|pdf| Compiled { pdf, warnings, placed })
        });
        let out = result.map_err(|errors| CompileError { messages: errors.iter().map(|d| world.describe(d)).collect() });
        // Libera le voci di cache non usate nelle ultime compilazioni.
        typst::comemo::evict(10);
        out
    }

    /// The first `max_pages` pages as SVG, for a template preview, with the total number of
    /// pages and the warnings.
    ///
    /// Shares the same lock and cache pruning as [`compile_full`](Self::compile_full).
    pub fn preview(&self, source: &str, images: &crate::Pictures, max_pages: usize) -> Result<Preview, CompileError> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let world = SingleFile { engine: self, source: Source::new(self.main, source.to_owned()), images };
        let warned = typst::compile::<PagedDocument>(&world);
        let warnings = warned.warnings.iter().map(|d| world.describe(d)).collect();
        let out = warned
            .output
            .map(|doc| Preview {
                total: doc.pages().len(),
                pages: doc.pages().iter().take(max_pages).map(|p| typst_svg::svg(p, &typst_svg::SvgOptions::default())).collect(),
                warnings,
            })
            .map_err(|errors| CompileError { messages: errors.iter().map(|d| world.describe(d)).collect() });
        typst::comemo::evict(10);
        out
    }
}

/// The font families contained in a file (empty if it is not a font file).
///
/// Parses every font face inside the bytes and returns the deduplicated family names.
pub fn font_names(data: &[u8]) -> Vec<String> {
    let mut v: Vec<String> = Font::iter(Bytes::new(data.to_vec())).map(|f| f.info().family.clone()).collect();
    v.dedup();
    v
}

/// A compiled PDF, with what the export report needs.
#[derive(Debug, Clone)]
pub struct Compiled {
    /// The PDF bytes.
    pub pdf: Vec<u8>,
    /// Typst's warnings (`riga 12: avviso: …`).
    pub warnings: Vec<String>,
    /// The raster images on the pages, in the order they appear.
    pub placed: Vec<Placed>,
}

/// A raster image placed on a page.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    /// The path in the document (`images/…`).
    pub path: String,
    /// The page, from 1.
    pub page: usize,
    /// The printed width, in inches.
    pub width_in: f64,
    /// The printed height, in inches.
    pub height_in: f64,
    /// The image's pixel width.
    pub px_width: u32,
    /// The image's pixel height.
    pub px_height: u32,
}

impl Placed {
    /// The effective resolution: the lower of the horizontal and vertical ones.
    ///
    /// `INFINITY` when there is no printed size (a dimension is zero).
    pub fn dpi(&self) -> f64 {
        let x = if self.width_in > 0.0 { f64::from(self.px_width) / self.width_in } else { f64::INFINITY };
        let y = if self.height_in > 0.0 { f64::from(self.px_height) / self.height_in } else { f64::INFINITY };
        x.min(y)
    }
}

/// The preview of a template: the first pages as SVG.
#[derive(Debug, Clone)]
pub struct Preview {
    /// The rendered pages as SVG.
    pub pages: Vec<String>,
    /// The total number of pages in the document.
    pub total: usize,
    /// Typst's warnings.
    pub warnings: Vec<String>,
}

/// The raster images of the composed document, recognized by their bytes.
///
/// Walks the frame tree of every page; an image matches a document picture when its
/// bytes hash the same. Returns them in page order. See the inner `walk` for the
/// transformation math.
fn placed_images(doc: &PagedDocument, images: &crate::Pictures) -> Vec<Placed> {
    use std::collections::HashMap;
    use std::hash::{DefaultHasher, Hash, Hasher};
    use typst::layout::{Frame, FrameItem};
    use typst::visualize::ImageKind;
    let digest = |b: &[u8]| {
        let mut h = DefaultHasher::new();
        b.hash(&mut h);
        h.finish()
    };
    let by_hash: HashMap<u64, &str> = images.iter().map(|(path, p)| (digest(&p.data.bytes), path.as_str())).collect();
    /// Recursively collects the raster images found in a frame tree, with their position.
    ///
    /// `scale` accumulates the current transform; printed sizes are the laid-out size
    /// times that scale, so images inside nested groups report real inches.
    fn walk(frame: &Frame, scale: (f64, f64), page: usize, by_hash: &HashMap<u64, &str>, digest: &dyn Fn(&[u8]) -> u64, out: &mut Vec<Placed>) {
        for (_, item) in frame.items() {
            match item {
                FrameItem::Group(g) => {
                    let t = g.transform;
                    let sx = (t.sx.get().powi(2) + t.ky.get().powi(2)).sqrt();
                    let sy = (t.kx.get().powi(2) + t.sy.get().powi(2)).sqrt();
                    walk(&g.frame, (scale.0 * sx, scale.1 * sy), page, by_hash, digest, out);
                }
                FrameItem::Image(image, size, _) => {
                    let ImageKind::Raster(r) = image.kind() else { continue };
                    let Some(path) = by_hash.get(&digest(r.data())) else { continue };
                    out.push(Placed {
                        path: (*path).to_owned(),
                        page,
                        width_in: size.x.to_inches() * scale.0,
                        height_in: size.y.to_inches() * scale.1,
                        px_width: r.width(),
                        px_height: r.height(),
                    });
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for (i, p) in doc.pages().iter().enumerate() {
        walk(&p.frame, (1.0, 1.0), i + 1, &by_hash, &digest, &mut out);
    }
    out
}

#[cfg(test)]
impl Engine {
    /// The laid-out text, page by page and line by line as Typst arranged it: used by the
    /// tests to check that the markup produces exactly the expected text.
    ///
    /// Compiles `source` without images; the visible text of every page is concatenated
    /// in frame order (see the inner `walk`). Fails with [`CompileError`] on any
    /// compilation error.
    pub(crate) fn layout_text(&self, source: &str) -> Result<Vec<String>, CompileError> {
        use typst::layout::{Frame, FrameItem};
        /// Appends all the text of a frame tree to `out`.
        ///
        /// Recurses into groups and collects `FrameItem::Text` runs in frame order.
        fn walk(frame: &Frame, out: &mut String) {
            for (_, item) in frame.items() {
                match item {
                    FrameItem::Group(g) => walk(&g.frame, out),
                    FrameItem::Text(t) => out.push_str(&t.text),
                    _ => {}
                }
            }
        }
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let none = crate::Pictures::new();
        let world = SingleFile { engine: self, source: Source::new(self.main, source.to_owned()), images: &none };
        let doc = typst::compile::<PagedDocument>(&world).output.map_err(|errors| CompileError {
            messages: errors.iter().map(|d| world.describe(d)).collect(),
        })?;
        Ok(doc
            .pages()
            .iter()
            .map(|p| {
                let mut s = String::new();
                walk(&p.frame, &mut s);
                s
            })
            .collect())
    }
}

/// The `World` a single compilation sees: the engine's library and fonts, one source,
/// and the document's pictures.
struct SingleFile<'a> {
    /// The engine granting the library, the fonts and the main file id.
    engine: &'a Engine,
    /// The compiled Typst source (`/main.typ`).
    source: Source,
    /// The pictures available to `images/…` file lookups.
    images: &'a crate::Pictures,
}

impl SingleFile<'_> {
    /// Formats a Typst diagnostic with its line number and, for warnings, the severity.
    ///
    /// Produces `riga N: message`, prefixed with `avviso: ` for warnings, plus any
    /// hints in parentheses; no line prefix when the diagnostic has no span.
    fn describe(&self, d: &SourceDiagnostic) -> String {
        let line = self
            .range(d.span)
            .and_then(|r| self.source.lines().byte_to_line(r.start))
            .map(|l| format!("riga {}: ", l + 1))
            .unwrap_or_default();
        let kind = if d.severity == Severity::Warning { "avviso: " } else { "" };
        let mut s = format!("{line}{kind}{}", d.message);
        for hint in &d.hints {
            s.push_str(&format!(" ({})", hint.v));
        }
        s
    }
}

impl World for SingleFile<'_> {
    /// The shared Typst library of the engine.
    fn library(&self) -> &LazyHash<Library> {
        &self.engine.library
    }

    /// The font book of the engine.
    fn book(&self) -> &LazyHash<FontBook> {
        self.engine.fonts.book()
    }

    /// The main Typst file id.
    fn main(&self) -> FileId {
        self.engine.main
    }

    /// The main source, or an `AccessDenied` error for any other file.
    ///
    /// The sandbox: only `/main.typ` exists, whatever the compilation asks for.
    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.engine.main {
            Ok(self.source.clone())
        } else {
            Err(FileError::AccessDenied)
        }
    }

    /// The image file with the given path from the document's pictures, if any.
    ///
    /// A path no picture provides yields `NotFound`. Like [`Self::source`], this is the
    /// boundary that keeps the compilation away from the real filesystem.
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        let path = id.get().vpath().get_without_slash();
        match self.images.get(path) {
            Some(pic) => Ok(Bytes::new(pic.data.bytes.clone())),
            None => Err(FileError::NotFound(path.into())),
        }
    }

    /// The font at the given index in the engine's font book.
    fn font(&self, index: usize) -> Option<Font> {
        self.engine.fonts.font(index)
    }

    /// No fixed date: the compilation date is not pinned.
    fn today(&self, _offset: Option<typst::foundations::Duration>) -> Option<Datetime> {
        None
    }
}
