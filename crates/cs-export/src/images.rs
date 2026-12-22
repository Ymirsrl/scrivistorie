//! Images in the export.
//!
//! When the [`ExportDoc`](crate::ExportDoc) is built with [`ExportDoc::with_images`](crate::ExportDoc::with_images),
//! every image block is resolved once and for all:
//! - if the file exists, `src` becomes the path in the export's `images/` folder
//!   (`images/mappa-valle.jpg`, a readable name taken from `name`, unique in the document) and
//!   the bytes go into [`ExportDoc::images`](crate::ExportDoc::images);
//! - if it is missing, `src` becomes empty (the original path stays in `source`) and the
//!   formats write the alternative text in place of the image.
//!
//! The formats that link the images (HTML, Markdown, LaTeX, Typst source) use `src` as it is;
//! those that embed them (DOCX, ODT, EPUB, PDF) take the bytes from `images`.
//! DOCX, ODT and LaTeX do not accept every type: WebP and SVG (and GIF for LaTeX) are converted to
//! PNG, when the program is compiled with the `pdf` feature (the libraries come with Typst).

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, OnceLock};

use cs_model::{Block, BlockKind, Image};

use crate::Format;

/// The folder name for the images inside the exports (`images/`).
pub const IMAGES_DIR: &str = "images";

/// An image as read from the space, in the shape the exporter provides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageData {
    /// The extension that matches the content: `jpg`, `png`, `gif`, `webp` or `svg`.
    pub ext: String,
    /// The image bytes.
    pub bytes: Vec<u8>,
    /// The width in pixels, if known.
    pub width: Option<u32>,
    /// The height in pixels, if known.
    pub height: Option<u32>,
}

/// An image of the document being exported: the image data plus a lazily computed PNG
/// conversion for the formats that cannot use the original format.
pub struct Picture {
    /// The image data of the picture.
    pub data: ImageData,
    /// The conversion to PNG, computed at first use.
    png: OnceLock<Option<Vec<u8>>>,
}

/// A short debug representation of a picture: extension and number of bytes (the bytes
/// themselves are not printed).
impl std::fmt::Debug for Picture {
    /// Writes `Picture(<ext>, <N> byte)`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}, {} byte)", self.data.ext, self.data.bytes.len())
    }
}

/// Pictures are equal when their image data is equal (the cached PNG conversion is ignored).
impl PartialEq for Picture {
    /// Returns whether the two pictures carry the same image data; the cached PNG conversion
    /// is ignored.
    fn eq(&self, other: &Self) -> bool {
        self.data == other.data
    }
}

impl Picture {
    /// Creates a [`Picture`] from image data, with the PNG conversion deferred to the first
    /// [`Picture::png`] call (images already in PNG are never converted).
    pub fn new(data: ImageData) -> Self {
        Picture { data, png: OnceLock::new() }
    }

    /// The MIME type of the picture's format, from its extension (see [`mime_of`]).
    pub fn mime(&self) -> &'static str {
        mime_of(&self.data.ext)
    }

    /// The image as PNG (converted on first use): the original bytes for PNG files, otherwise
    /// the cached conversion. `None` if the conversion fails or is unavailable (the `pdf`
    /// feature is off).
    pub fn png(&self) -> Option<&[u8]> {
        if self.data.ext == "png" {
            return Some(&self.data.bytes);
        }
        self.png.get_or_init(|| convert::to_png(&self.data)).as_deref()
    }
}

/// The MIME type for an image file extension: `jpg`/`jpeg`, `png`, `gif`, `webp` and `svg`;
/// anything else is `application/octet-stream`.
pub(crate) fn mime_of(ext: &str) -> &'static str {
    match ext {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

/// The images of a document, indexed by their path in the `images/` folder: each path maps to
/// a picture shared through an [`Arc`].
pub type Pictures = BTreeMap<String, Arc<Picture>>;

/// The image extensions a format accepts as they are; anything else must be converted to PNG
/// before the format can use it. DOCX and ODT accept `jpg`, `png` and `gif`; LaTeX `jpg` and `png`;
/// all the other formats accept the full set (`jpg`, `png`, `gif`, `webp`, `svg`).
fn accepted(format: Format) -> &'static [&'static str] {
    match format {
        Format::Docx | Format::Odt => &["jpg", "png", "gif"],
        Format::Latex => &["jpg", "png"],
        _ => &["jpg", "png", "gif", "webp", "svg"],
    }
}

/// The extension of a path, without the dot (`"x.jpg"` → `"jpg"`); `""` when the path has no
/// dot.
fn ext_of(path: &str) -> &str {
    path.rsplit_once('.').map_or("", |(_, e)| e)
}

/// The path a format writes an image to: `src` itself when the format accepts the extension,
/// otherwise the same path with a `.png` extension (the path of the conversion).
pub(crate) fn output_path(src: &str, format: Format) -> String {
    if accepted(format).contains(&ext_of(src)) {
        src.to_owned()
    } else {
        match src.rsplit_once('.') {
            Some((stem, _)) => format!("{stem}.png"),
            None => format!("{src}.png"),
        }
    }
}

/// The bytes of the image at `src` ready for a format: the original bytes when the format
/// accepts the extension, otherwise the PNG conversion. `None` if the image is not in
/// `pictures` or the conversion fails.
pub(crate) fn output_bytes<'a>(pictures: &'a Pictures, src: &str, format: Format) -> Option<&'a [u8]> {
    let pic = pictures.get(src)?;
    if accepted(format).contains(&pic.data.ext.as_str()) {
        Some(&pic.data.bytes)
    } else {
        pic.png()
    }
}

/// `true` for the formats that link the images as separate files in the `images/` folder
/// (HTML, Markdown, LaTeX, Typst). When such an export has images, the exported file becomes
/// a zip containing the document plus that folder.
pub fn links_images(format: Format) -> bool {
    matches!(format, Format::Html | Format::Markdown | Format::Latex | Format::Typst)
}

/// The image `src`s that appear in the blocks and are not empty, in order of first
/// appearance and without duplicates. Missing images (empty `src`) are skipped.
pub(crate) fn used_srcs(blocks: &[&Block]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for b in blocks {
        visit_images(b, &mut |img| {
            if !img.src.is_empty() && seen.insert(img.src.clone()) {
                out.push(img.src.clone());
            }
        });
    }
    out
}

/// Calls `f` for every image block in `b`, walking into the blocks that can contain others
/// (quotes and list items).
pub(crate) fn visit_images(b: &Block, f: &mut impl FnMut(&Image)) {
    match &b.kind {
        BlockKind::Image(img) => f(img),
        BlockKind::Quote { children } => children.iter().for_each(|c| visit_images(c, f)),
        BlockKind::List { items, .. } => {
            items.iter().flat_map(|i| &i.children).for_each(|c| visit_images(c, f));
        }
        _ => {}
    }
}

/// Calls `f` for every image block in `b`, mutably, walking into quotes and list items — the
/// mutable counterpart of [`visit_images`].
fn visit_images_mut(b: &mut Block, f: &mut impl FnMut(&mut Image)) {
    match &mut b.kind {
        BlockKind::Image(img) => f(img),
        BlockKind::Quote { children } => children.iter_mut().for_each(|c| visit_images_mut(c, f)),
        BlockKind::List { items, .. } => {
            items.iter_mut().flat_map(|i| &mut i.children).for_each(|c| visit_images_mut(c, f));
        }
        _ => {}
    }
}

/// Resolves the images of the given block bodies once and for all (see the module doc):
/// `load` is called with the original `src` of each image; when it returns data, the image
/// gets a unique readable path in the `images/` folder and the bytes are stored in the
/// returned [`Pictures`]; when it returns `None` (or the `src` is empty), the `src` becomes
/// empty and the original path is kept in `source`. An image without a width or height falls
/// back to the picture's. The same original `src` in different blocks resolves to the same
/// path and data.
pub(crate) fn resolve<'a>(
    bodies: impl Iterator<Item = &'a mut Vec<Block>>,
    mut load: impl FnMut(&str) -> Option<ImageData>,
) -> Pictures {
    let mut pictures = Pictures::new();
    // src originale → percorso nell'esportazione (o vuoto se manca).
    let mut resolved: BTreeMap<String, String> = BTreeMap::new();
    let mut stems: HashSet<String> = HashSet::new();
    for body in bodies {
        for b in body.iter_mut() {
            visit_images_mut(b, &mut |img| {
                let original = std::mem::take(&mut img.src);
                let path = resolved
                    .entry(original.clone())
                    .or_insert_with(|| match (!original.is_empty()).then(|| load(&original)).flatten() {
                        Some(data) => {
                            let stem = unique_stem(&mut stems, img.name.as_deref(), &original);
                            let path = format!("{IMAGES_DIR}/{stem}.{}", data.ext);
                            pictures.insert(path.clone(), Arc::new(Picture::new(data)));
                            path
                        }
                        None => String::new(),
                    })
                    .clone();
                if path.is_empty() {
                    if img.source.is_none() && !original.is_empty() {
                        img.source = Some(original);
                    }
                } else {
                    let pic = &pictures[&path];
                    img.width = img.width.or(pic.data.width);
                    img.height = img.height.or(pic.data.height);
                    img.src = path;
                }
            });
        }
    }
    pictures
}

/// A readable, unique (ignoring case) name for the `images/` folder: from `name` (or the last
/// path segment of `src`), kept ASCII-only (accented letters lose the accent through NFD
/// decomposition), with whitespace and dots replaced by `-` and the other characters dropped, trimmed, at most 60 characters,
/// and `"immagine"` when nothing usable remains. If the stem is already in `used`, a `-2`,
/// `-3`, … suffix is appended.
fn unique_stem(used: &mut HashSet<String>, name: Option<&str>, src: &str) -> String {
    let raw = name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| src.rsplit('/').next().unwrap_or(src));
    let raw = raw.rsplit_once('.').map_or(raw, |(s, _)| s);
    // Solo ASCII (le lettere accentate perdono l'accento): nomi sicuri anche per LaTeX e per
    // gli zip aperti su sistemi diversi.
    use unicode_normalization::UnicodeNormalization;
    let mut stem = String::new();
    for c in raw.nfd() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
            stem.push(c);
        } else if (c.is_whitespace() || c == '.') && !stem.ends_with('-') {
            stem.push('-');
        }
    }
    let mut stem: String = stem.trim_matches('-').chars().take(60).collect();
    if stem.is_empty() {
        stem = "immagine".into();
    }
    let mut candidate = stem.clone();
    let mut n = 2;
    while !used.insert(candidate.to_lowercase()) {
        candidate = format!("{stem}-{n}");
        n += 1;
    }
    candidate
}

/// How much of the text width an image occupies, as a fraction: the fraction chosen by the
/// user (`img.size`), but never more than the natural width at 150 dpi when the image has a
/// known pixel width, so small images are not enlarged. `text_width_in` is the text width in
/// inches. SVG images are unconstrained: they scale without losing quality, so the fraction
/// alone applies.
pub(crate) fn width_fraction(img: &Image, text_width_in: f64) -> f64 {
    let f = img.size.fraction();
    match img.width {
        // Gli SVG si scalano senza perdere qualità: vale solo la frazione.
        Some(w) if w > 0 && ext_of(&img.src) != "svg" => f.min(f64::from(w) / 150.0 / text_width_in),
        _ => f,
    }
}

/// The width of an image in CSS pixels (96 per inch) at 150 dpi — the pixel width that the
/// CSS of an export should cap the image at. `None` for SVG (infinitely scalable) or when the
/// width is unknown.
pub(crate) fn css_max_width(img: &Image) -> Option<u32> {
    (ext_of(&img.src) != "svg").then_some(img.width?).filter(|w| *w > 0).map(|w| (f64::from(w) * 96.0 / 150.0).round() as u32)
}

/// The text that a format writes in place of a missing image: the alternative text in square
/// brackets; without alt text, `immagine mancante: <name>` or just `immagine mancante`.
pub(crate) fn missing_text(img: &Image) -> String {
    let what = if !img.alt.trim().is_empty() {
        img.alt.trim().to_owned()
    } else if let Some(n) = img.name.as_deref().filter(|n| !n.trim().is_empty()) {
        format!("immagine mancante: {}", n.trim())
    } else {
        "immagine mancante".to_owned()
    };
    format!("[{what}]")
}

/// The files (path in the `images/` folder, bytes) to put next to the text, for the formats
/// that link the images ([`links_images`]) and for the EPUB: the used sources in order of appearance, converted for the
/// format when needed (see [`output_path`] and [`output_bytes`]).
pub(crate) fn linked_files(pictures: &Pictures, blocks: &[&Block], format: Format) -> Vec<(String, Vec<u8>)> {
    used_srcs(blocks)
        .into_iter()
        .filter_map(|src| output_bytes(pictures, &src, format).map(|b| (output_path(&src, format), b.to_vec())))
        .collect()
}

/// The conversion to PNG, with the libraries that come with Typst.
#[cfg(feature = "pdf")]
mod convert {
    use super::ImageData;

    /// The image converted to PNG: SVG through `resvg` (rasterized large enough for print: the
    /// long side at least 2000 px), the other formats through the `image` crate (any size, as
    /// they are). `None` when the input is not a decodable image, or the conversion fails.
    pub(super) fn to_png(data: &ImageData) -> Option<Vec<u8>> {
        if data.ext == "svg" {
            let opt = resvg::usvg::Options::default();
            let tree = resvg::usvg::Tree::from_data(&data.bytes, &opt).ok()?;
            let size = tree.size();
            // Abbastanza pixel per la stampa: il lato lungo almeno 2000 px.
            let scale = (2000.0 / size.width().max(size.height())).max(1.0);
            let w = (size.width() * scale).ceil() as u32;
            let h = (size.height() * scale).ceil() as u32;
            let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)?;
            resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
            pixmap.encode_png().ok()
        } else {
            let img = image::load_from_memory(&data.bytes).ok()?;
            let mut out = std::io::Cursor::new(Vec::new());
            img.write_to(&mut out, image::ImageFormat::Png).ok()?;
            Some(out.into_inner())
        }
    }
}

/// The same conversion in a build without image libraries: it never succeeds.
#[cfg(not(feature = "pdf"))]
mod convert {
    use super::ImageData;

    /// Without the `pdf` feature there are no image libraries: no conversion is available and
    /// every call returns `None` (a format that needs the PNG then treats the image as
    /// missing).
    pub(super) fn to_png(_data: &ImageData) -> Option<Vec<u8>> {
        None
    }
}

/// A reduced copy of an image for the screen, as a `(bytes, extension)` pair: the long side
/// at most `max` pixels, with the EXIF orientation already applied. JPEG (quality 82) when the
/// image has no transparency, otherwise PNG (lossless, for the alpha channel). Only `jpg`,
/// `png` and `webp` are processed: GIF (which can be animated), SVG and images already at or
/// under `max` pixels are returned as `None`, as is any failure; the original is shown then.
#[cfg(feature = "pdf")]
pub fn screen_copy(bytes: &[u8], ext: &str, max: u32) -> Option<(Vec<u8>, &'static str)> {
    use image::{DynamicImage, ImageDecoder, ImageReader};
    if !matches!(ext, "jpg" | "png" | "webp") {
        return None;
    }
    let mut decoder = ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_decoder().ok()?;
    let (w, h) = decoder.dimensions();
    if w.max(h) <= max {
        return None;
    }
    let orientation = decoder.orientation().ok();
    let mut img = DynamicImage::from_decoder(decoder).ok()?;
    if let Some(o) = orientation {
        img.apply_orientation(o);
    }
    let img = img.resize(max, max, image::imageops::FilterType::Lanczos3);
    let mut out = std::io::Cursor::new(Vec::new());
    if img.color().has_alpha() {
        img.write_to(&mut out, image::ImageFormat::Png).ok()?;
        Some((out.into_inner(), "png"))
    } else {
        let rgb = img.to_rgb8();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82).encode_image(&rgb).ok()?;
        Some((out.into_inner(), "jpg"))
    }
}

/// Without the `pdf` feature there are no image libraries: always `None`, so the original
/// image is always shown.
#[cfg(not(feature = "pdf"))]
pub fn screen_copy(_bytes: &[u8], _ext: &str, _max: u32) -> Option<(Vec<u8>, &'static str)> {
    None
}
