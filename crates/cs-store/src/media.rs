//! Images of a space: stored as `spaces/<id>/media/<fingerprint>.<ext>`.
//!
//! The file name comes from the content (the first 32 hex digits of the BLAKE3 hash of the
//! bytes), so a file never changes: uploading the same image twice yields one file, and
//! copying between spaces overwrites nothing. The type is recognized from the first bytes of
//! the content, never from the original file name, which the app does not trust.
//!
//! Encrypted spaces write their images sealed with the space keys (via `crate::sigillo`);
//! every read transparently opens them again, and the reduced copies of an encrypted image
//! are never left on disk. See also the reduced-copies cache in
//! `cache-immagini/` (data directory, shared by all spaces).

use std::fs;
use std::io;
use std::path::PathBuf;

use uuid::Uuid;

use crate::{atomic_write, io_err, Result, Store};

/// The images folder inside a space.
pub const MEDIA_DIR: &str = "media";

/// The folder of the reduced copies of the images, in the app's data directory.
pub const MEDIA_CACHE_DIR: &str = "cache-immagini";

/// The kind of an image, recognized from its content.
///
/// Each variant maps to a canonical file extension and media type; the accepted set is what
/// the app can display, resize and embed in exports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    /// A JPEG image (`image/jpeg`).
    Jpeg,
    /// A PNG image (`image/png`).
    Png,
    /// A GIF image (`image/gif`).
    Gif,
    /// A WebP image (`image/webp`).
    Webp,
    /// An SVG image (`image/svg+xml`).
    Svg,
}

impl MediaKind {
    /// The file extension for this kind.
    pub fn extension(self) -> &'static str {
        match self {
            MediaKind::Jpeg => "jpg",
            MediaKind::Png => "png",
            MediaKind::Gif => "gif",
            MediaKind::Webp => "webp",
            MediaKind::Svg => "svg",
        }
    }

    /// The media type (MIME) sent to the browser for this kind.
    pub fn mime(self) -> &'static str {
        match self {
            MediaKind::Jpeg => "image/jpeg",
            MediaKind::Png => "image/png",
            MediaKind::Gif => "image/gif",
            MediaKind::Webp => "image/webp",
            MediaKind::Svg => "image/svg+xml",
        }
    }

    /// The kind matching a file extension, if the extension is one of the accepted ones
    /// (case-insensitive: `.jpg` and `.jpeg` both map to [`MediaKind::Jpeg`]).
    pub fn from_extension(ext: &str) -> Option<Self> {
        Some(match ext.to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" => MediaKind::Jpeg,
            "png" => MediaKind::Png,
            "gif" => MediaKind::Gif,
            "webp" => MediaKind::Webp,
            "svg" => MediaKind::Svg,
            _ => return None,
        })
    }

    /// Recognizes the kind from the first bytes of the content. Returns `None` for formats
    /// that are not accepted; JPEG, PNG, GIF, WebP and SVG have their own signatures, SVG
    /// additionally looks like XML text starting with an `<svg` element (after a possible BOM
    /// and comments).
    pub fn sniff(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            return Some(MediaKind::Jpeg);
        }
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Some(MediaKind::Png);
        }
        if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
            return Some(MediaKind::Gif);
        }
        if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            return Some(MediaKind::Webp);
        }
        // SVG: testo XML con un elemento <svg> all'inizio (dopo eventuali dichiarazioni e commenti).
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]);
        let head = head.trim_start_matches('\u{feff}').trim_start();
        if (head.starts_with('<')) && head.contains("<svg") {
            return Some(MediaKind::Svg);
        }
        None
    }

    /// If the content is a format we know but do not accept, the human-readable name of that
    /// format (HEIC/HEIF, AVIF, TIFF, BMP, PDF); `None` when it is not such a format.
    pub fn unsupported_name(bytes: &[u8]) -> Option<&'static str> {
        if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
            let brand = &bytes[8..12];
            if [b"heic", b"heix", b"hevc", b"heim", b"heis", b"mif1", b"msf1"].iter().any(|b| brand == *b) {
                return Some("HEIC/HEIF");
            }
            if brand == b"avif" || brand == b"avis" {
                return Some("AVIF");
            }
        }
        if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
            return Some("TIFF");
        }
        if bytes.starts_with(b"BM") {
            return Some("BMP");
        }
        if bytes.starts_with(b"%PDF") {
            return Some("PDF");
        }
        None
    }
}

/// A saved image: where it lives and what the store knows about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaInfo {
    /// Path relative to the space: `media/<fingerprint>.<ext>`.
    pub src: String,
    /// The kind, recognized from the content.
    pub kind: MediaKind,
    /// Width in pixels, when the header could be read.
    pub width: Option<u32>,
    /// Height in pixels, when the header could be read.
    pub height: Option<u32>,
    /// Size of the original bytes.
    pub bytes: u64,
}

/// The error of an upload: the content is not an accepted image.
#[derive(Debug, PartialEq, Eq)]
pub enum MediaRejected {
    /// A format we know but do not accept (HEIC, TIFF, ...), with its name.
    Unsupported(&'static str),
    /// The content is not an image at all.
    NotAnImage,
}

/// File name of an image, derived from its content: the first 16 bytes (32 hex digits) of the
/// BLAKE3 hash plus the kind's extension. Equal content → equal name.
pub fn media_name(bytes: &[u8], kind: MediaKind) -> String {
    let hash = blake3::hash(bytes);
    let hex: String = hash.as_bytes()[..16].iter().map(|b| format!("{b:02x}")).collect();
    format!("{hex}.{}", kind.extension())
}

/// Validates a `media/` file name: exactly 32 lowercase hex digits and one of the accepted
/// extensions; returns the kind. This is what prevents escaping the folder with `..` or `/`.
pub fn parse_media_name(name: &str) -> Option<MediaKind> {
    let (stem, ext) = name.split_once('.')?;
    if stem.len() != 32 || !stem.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) {
        return None;
    }
    let kind = MediaKind::from_extension(ext)?;
    (kind.extension() == ext).then_some(kind)
}

/// The file name from a block `src` (`media/<name>`), if it is a valid image of the media
/// folder; `None` for external `https://` sources or other `images/` paths.
pub fn media_file_of_src(src: &str) -> Option<&str> {
    let name = src.strip_prefix("media/")?;
    parse_media_name(name).map(|_| name)
}

impl Store {
    /// The media folder of a space (`spaces/<id>/media`).
    pub fn media_dir(&self, space: Uuid) -> PathBuf {
        self.space_dir(space).join(MEDIA_DIR)
    }

    /// Path of an image inside a space, if the name is valid (the file itself may not exist).
    pub fn media_path(&self, space: Uuid, name: &str) -> Option<PathBuf> {
        parse_media_name(name).map(|_| self.media_dir(space).join(name))
    }

    /// Saves an image in the space; when one with the same content already exists, nothing is
    /// written. Images are stored encrypted when the space is encrypted.
    ///
    /// Returns `Err(MediaRejected)` (wrapped in `Ok`) when the bytes are not an accepted
    /// image, otherwise the [`MediaInfo`] with dimensions read from the header.
    pub fn put_media(&self, space: Uuid, bytes: &[u8]) -> Result<std::result::Result<MediaInfo, MediaRejected>> {
        let Some(kind) = MediaKind::sniff(bytes) else {
            return Ok(Err(match MediaKind::unsupported_name(bytes) {
                Some(n) => MediaRejected::Unsupported(n),
                None => MediaRejected::NotAnImage,
            }));
        };
        let name = media_name(bytes, kind);
        let path = self.media_dir(space).join(&name);
        if !path.exists() {
            match self.origin_for_media(space) {
                Some(origin) => {
                    let k = self.keys_of(origin)?;
                    atomic_write(&path, &crate::sigillo::seal_media(&k, origin, &name, bytes))?;
                }
                None => atomic_write(&path, bytes)?,
            }
        }
        let (width, height) = dimensions(bytes, kind).map_or((None, None), |(w, h)| (Some(w), Some(h)));
        Ok(Ok(MediaInfo { src: format!("{MEDIA_DIR}/{name}"), kind, width, height, bytes: bytes.len() as u64 }))
    }

    /// Reads an image, decrypting it when the space is encrypted; `None` when the name is
    /// invalid or the file is missing. Errors when an encrypted image cannot be opened.
    pub fn read_media(&self, space: Uuid, name: &str) -> Result<Option<(MediaKind, Vec<u8>)>> {
        let Some(kind) = parse_media_name(name) else { return Ok(None) };
        let path = self.media_dir(space).join(name);
        let raw = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(io_err(&path)(e)),
        };
        match crate::sigillo::sealed_media_origin(&raw) {
            Some(origin) => {
                let k = self.keys_of(origin)?;
                let plain = crate::sigillo::open_media(&k, origin, name, &raw)
                    .ok_or_else(|| crate::StoreError::Sealed { path, message: cs_i18n::tr!("store-media-sealed") })?;
                Ok(Some((kind, plain)))
            }
            None => Ok(Some((kind, raw))),
        }
    }

    /// Rewrites an image (same plain bytes) encrypted or in clear as the space now wants:
    /// used to encrypt or decrypt an existing space. A no-op for invalid names.
    pub fn rewrite_media(&self, space: Uuid, name: &str, plain: &[u8]) -> Result<()> {
        let Some(path) = self.media_path(space, name) else { return Ok(()) };
        match self.origin_for_media(space) {
            Some(origin) => {
                let k = self.keys_of(origin)?;
                atomic_write(&path, &crate::sigillo::seal_media(&k, origin, name, plain))
            }
            None => atomic_write(&path, plain),
        }
    }

    /// Rewrites an image in the folder of `space` (for example the trash), encrypted with the
    /// keys of `origin` or in clear when `origin` is `None`: the images in the trash of a
    /// space being encrypted, decrypted or key-changed. A no-op when the name is invalid or
    /// the file is not there.
    pub fn rewrite_media_as(&self, space: Uuid, name: &str, plain: &[u8], origin: Option<Uuid>) -> Result<()> {
        let Some(path) = self.media_path(space, name) else { return Ok(()) };
        if !path.exists() {
            return Ok(());
        }
        match origin {
            Some(origin) => {
                let k = self.keys_of(origin)?;
                atomic_write(&path, &crate::sigillo::seal_media(&k, origin, name, plain))
            }
            None => atomic_write(&path, plain),
        }
    }

    /// Removes from the cache the reduced copies of an image: a space becoming encrypted must
    /// not leave clear copies on disk (they are rebuilt when served). A no-op for invalid
    /// names or an empty cache.
    pub fn drop_media_variants(&self, name: &str) -> Result<()> {
        let Some(_) = parse_media_name(name) else { return Ok(()) };
        let stem = name.split('.').next().unwrap_or(name);
        let dir = self.media_cache_dir();
        let Ok(entries) = fs::read_dir(&dir) else { return Ok(()) };
        for entry in entries.flatten() {
            let file = entry.file_name();
            if file.to_str().and_then(|f| f.split(['-', '.']).next()) == Some(stem) {
                fs::remove_file(entry.path()).map_err(io_err(&entry.path()))?;
            }
        }
        Ok(())
    }

    /// Whether images written in the folder of `space` must be encrypted, and with whose keys:
    /// the space itself when it is encrypted, `None` when it is not.
    fn origin_for_media(&self, space: Uuid) -> Option<Uuid> {
        self.flags(space).encrypted.then_some(space)
    }

    /// Copies an image file as it is (encrypted bytes included) from one space to another,
    /// when it is not already there: used to merge two trashes, where the keys stay the source
    /// space's. A no-op for invalid names.
    pub fn copy_media_raw(&self, from: Uuid, to: Uuid, name: &str) -> Result<()> {
        let (Some(src), Some(dst)) = (self.media_path(from, name), self.media_path(to, name)) else { return Ok(()) };
        if dst.exists() || !src.exists() {
            return Ok(());
        }
        let dir = self.media_dir(to);
        fs::create_dir_all(&dir).map_err(io_err(&dir))?;
        fs::copy(&src, &dst).map_err(io_err(&dst))?;
        Ok(())
    }

    /// Copies an image from one space to another (when not already there), re-encrypting or
    /// decrypting it as the destination wants; `false` when the original is missing. When the
    /// destination is the trash the file is copied as it is, keeping the source space's keys.
    pub fn copy_media(&self, from: Uuid, to: Uuid, name: &str) -> Result<bool> {
        if from == to {
            return Ok(self.media_path(from, name).is_some_and(|p| p.exists()));
        }
        let Some(dest) = self.media_path(to, name) else { return Ok(false) };
        if dest.exists() {
            return Ok(true);
        }
        let Some(src) = self.media_path(from, name) else { return Ok(false) };
        let raw = match fs::read(&src) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(io_err(&src)(e)),
        };
        // Nel cestino si copia così com'è (un'immagine cifrata resta cifrata con le chiavi
        // del suo spazio); altrove si apre e si scrive come vuole la destinazione.
        if self.flags(to).trash {
            atomic_write(&dest, &raw)?;
            return Ok(true);
        }
        let plain = match crate::sigillo::sealed_media_origin(&raw) {
            Some(_) => match self.read_media(from, name)? {
                Some((_, b)) => b,
                None => return Ok(false),
            },
            None => raw,
        };
        match self.origin_for_media(to) {
            Some(origin) => {
                let k = self.keys_of(origin)?;
                atomic_write(&dest, &crate::sigillo::seal_media(&k, origin, name, &plain))?;
            }
            None => atomic_write(&dest, &plain)?,
        }
        Ok(true)
    }

    /// The images of a space (names with valid shapes), sorted; an empty list when the folder
    /// does not exist yet.
    pub fn list_media(&self, space: Uuid) -> Result<Vec<String>> {
        let dir = self.media_dir(space);
        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(io_err(&dir)(e)),
        };
        let mut out = Vec::new();
        for entry in entries {
            let entry = entry.map_err(io_err(&dir))?;
            if let Some(name) = entry.file_name().to_str() {
                if parse_media_name(name).is_some() {
                    out.push(name.to_owned());
                }
            }
        }
        out.sort();
        Ok(out)
    }

    /// Deletes an image (cleanup of unused files); returns whether a file was removed.
    pub fn delete_media(&self, space: Uuid, name: &str) -> Result<bool> {
        let Some(path) = self.media_path(space, name) else { return Ok(false) };
        match fs::remove_file(&path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(io_err(&path)(e)),
        }
    }

    /// The reduced-copies folder in the data directory: safe to delete, it is rebuilt.
    pub fn media_cache_dir(&self) -> PathBuf {
        self.root().join(MEDIA_CACHE_DIR)
    }

    /// A reduced copy of an image (variant, for example `1600`), made by `make` (plain bytes
    /// and original kind → bytes and kind of the copy; `None` means use the original). The
    /// variant is cached in `cache-immagini/` under `<stem>-<variant>.<ext>`, or `.orig` when
    /// the original is used. Encrypted images leave no copies on disk: they are reduced every
    /// time and the browser caches them. `None` when the image is missing.
    pub fn media_variant(
        &self,
        space: Uuid,
        name: &str,
        variant: &str,
        make: impl FnOnce(&[u8], MediaKind) -> Option<(Vec<u8>, MediaKind)>,
    ) -> Result<Option<(MediaKind, Vec<u8>)>> {
        let Some(kind) = parse_media_name(name) else { return Ok(None) };
        // Cifrata o no: bastano i primi byte.
        let sealed = self.media_path(space, name).and_then(|p| fs::File::open(p).ok()).is_some_and(|f| {
            let mut head = Vec::with_capacity(21);
            io::Read::read_to_end(&mut io::Read::take(f, 21), &mut head).is_ok() && crate::sigillo::sealed_media_origin(&head).is_some()
        });
        let stem = name.split('.').next().unwrap_or(name);
        let dir = self.media_cache_dir();
        if !sealed {
            // `<impronta>-<variante>.jpg|png`, oppure `.orig`: non serve una copia.
            for k in [MediaKind::Jpeg, MediaKind::Png] {
                if let Ok(b) = fs::read(dir.join(format!("{stem}-{variant}.{}", k.extension()))) {
                    return Ok(Some((k, b)));
                }
            }
            if dir.join(format!("{stem}-{variant}.orig")).exists() {
                return self.read_media(space, name);
            }
        }
        let Some((_, plain)) = self.read_media(space, name)? else { return Ok(None) };
        match make(&plain, kind) {
            Some((bytes, k)) => {
                if !sealed {
                    fs::create_dir_all(&dir).map_err(io_err(&dir))?;
                    atomic_write(&dir.join(format!("{stem}-{variant}.{}", k.extension())), &bytes)?;
                }
                Ok(Some((k, bytes)))
            }
            None => {
                if !sealed {
                    fs::create_dir_all(&dir).map_err(io_err(&dir))?;
                    atomic_write(&dir.join(format!("{stem}-{variant}.orig")), b"")?;
                }
                Ok(Some((kind, plain)))
            }
        }
    }

    /// Removes from the cache the copies of images that are no longer in any space; returns
    /// how many files were deleted.
    pub fn prune_media_cache(&self, existing: &std::collections::HashSet<String>) -> Result<usize> {
        let dir = self.media_cache_dir();
        let Ok(entries) = fs::read_dir(&dir) else { return Ok(0) };
        let stems: std::collections::HashSet<&str> = existing.iter().map(|n| n.split('.').next().unwrap_or(n)).collect();
        let mut n = 0;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let stem = name.split(['-', '.']).next().unwrap_or("");
            if !stems.contains(stem) && fs::remove_file(entry.path()).is_ok() {
                n += 1;
            }
        }
        Ok(n)
    }

    /// Modification time of an image, `None` when the name is invalid or the file is missing;
    /// used by the cleanup to leave freshly uploaded files alone.
    pub fn media_modified(&self, space: Uuid, name: &str) -> Option<std::time::SystemTime> {
        self.media_path(space, name).and_then(|p| fs::metadata(p).ok()).and_then(|m| m.modified().ok())
    }
}

/// Width and height in pixels, read from the file header of the given kind; `None` when the
/// header does not carry them or is truncated. Zero values are treated as missing.
pub fn dimensions(bytes: &[u8], kind: MediaKind) -> Option<(u32, u32)> {
    match kind {
        MediaKind::Png => {
            // Firma (8), lunghezza (4), "IHDR" (4), larghezza, altezza.
            (bytes.len() >= 24 && &bytes[12..16] == b"IHDR").then(|| (be32(&bytes[16..20]), be32(&bytes[20..24])))
        }
        MediaKind::Gif => (bytes.len() >= 10).then(|| (le16(&bytes[6..8]), le16(&bytes[8..10]))),
        MediaKind::Jpeg => jpeg_dimensions(bytes),
        MediaKind::Webp => webp_dimensions(bytes),
        MediaKind::Svg => svg_dimensions(bytes),
    }
    .filter(|(w, h)| *w > 0 && *h > 0)
}

/// Reads a big-endian 32-bit number from `b` (the first four bytes).
fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}
/// Reads a big-endian 16-bit number from `b` (the first two bytes).
fn be16(b: &[u8]) -> u32 {
    u32::from(u16::from_be_bytes([b[0], b[1]]))
}
/// Reads a little-endian 16-bit number from `b` (the first two bytes).
fn le16(b: &[u8]) -> u32 {
    u32::from(u16::from_le_bytes([b[0], b[1]]))
}
/// Reads a little-endian 24-bit number from `b` (the first three bytes).
fn le24(b: &[u8]) -> u32 {
    u32::from(b[0]) | u32::from(b[1]) << 8 | u32::from(b[2]) << 16
}

/// JPEG: the first SOFn segment carries the dimensions. Takes the EXIF orientation into
/// account (values 5 to 8 swap width and height, as browsers and Typst do).
fn jpeg_dimensions(b: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2;
    let mut rotated = false;
    while i + 4 <= b.len() {
        if b[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = b[i + 1];
        if marker == 0xFF {
            i += 1;
            continue;
        }
        if marker == 0xD8 || (0xD0..=0xD7).contains(&marker) || marker == 0x01 {
            i += 2;
            continue;
        }
        let len = be16(&b[i + 2..i + 4]) as usize;
        let seg = b.get(i + 4..i + 2 + len)?;
        if marker == 0xE1 && seg.starts_with(b"Exif\0\0") {
            rotated = matches!(exif_orientation(&seg[6..]), Some(5..=8));
        }
        let sof = matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
        if sof && seg.len() >= 5 {
            let (h, w) = (be16(&seg[1..3]), be16(&seg[3..5]));
            return Some(if rotated { (h, w) } else { (w, h) });
        }
        i += 2 + len;
    }
    None
}

/// The value of the Orientation tag (0x0112) in the first IFD of a TIFF/EXIF block; `None`
/// when the block does not contain it or is too short.
fn exif_orientation(t: &[u8]) -> Option<u16> {
    let little = match t.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |o: usize| -> Option<u16> {
        let s = t.get(o..o + 2)?;
        Some(if little { u16::from_le_bytes([s[0], s[1]]) } else { u16::from_be_bytes([s[0], s[1]]) })
    };
    let u32_at = |o: usize| -> Option<u32> {
        let s = t.get(o..o + 4)?;
        let a = [s[0], s[1], s[2], s[3]];
        Some(if little { u32::from_le_bytes(a) } else { u32::from_be_bytes(a) })
    };
    let ifd = u32_at(4)? as usize;
    let n = u16_at(ifd)? as usize;
    (0..n).find_map(|k| {
        let e = ifd + 2 + k * 12;
        (u16_at(e)? == 0x0112).then(|| u16_at(e + 8)).flatten()
    })
}

/// WebP: reads the dimensions from the VP8X, VP8 or VP8L chunk after the RIFF header; `None`
/// for other chunk types or truncated files.
fn webp_dimensions(b: &[u8]) -> Option<(u32, u32)> {
    let chunk = b.get(12..16)?;
    match chunk {
        b"VP8X" => {
            let d = b.get(24..30)?;
            Some((le24(&d[0..3]) + 1, le24(&d[3..6]) + 1))
        }
        b"VP8 " => {
            let d = b.get(26..30)?;
            Some((le16(&d[0..2]) & 0x3FFF, le16(&d[2..4]) & 0x3FFF))
        }
        b"VP8L" => {
            let d = b.get(21..25)?;
            let v = u32::from_le_bytes([d[0], d[1], d[2], d[3]]);
            Some(((v & 0x3FFF) + 1, ((v >> 14) & 0x3FFF) + 1))
        }
        _ => None,
    }
}

/// SVG: the `width`/`height` attributes of the `<svg>` element (px or unitless, rounded),
/// otherwise dimensions from the `viewBox`.
fn svg_dimensions(b: &[u8]) -> Option<(u32, u32)> {
    let text = String::from_utf8_lossy(&b[..b.len().min(8192)]);
    let start = text.find("<svg")?;
    let tag = &text[start..start + text[start..].find('>')?];
    let attr = |name: &str| -> Option<&str> {
        let mut rest = tag;
        loop {
            let i = rest.find(name)?;
            let before = rest[..i].chars().last();
            let after = &rest[i + name.len()..];
            if before.is_some_and(char::is_whitespace) && after.trim_start().starts_with('=') {
                let v = after.trim_start()[1..].trim_start();
                let q = v.chars().next()?;
                if q == '"' || q == '\'' {
                    return v[1..].split(q).next();
                }
            }
            rest = &rest[i + name.len()..];
        }
    };
    let px = |v: &str| -> Option<u32> {
        let v = v.trim();
        let num = v.strip_suffix("px").unwrap_or(v);
        num.parse::<f64>().ok().filter(|n| *n > 0.0).map(|n| n.round() as u32)
    };
    if let (Some(w), Some(h)) = (attr("width").and_then(px), attr("height").and_then(px)) {
        return Some((w, h));
    }
    let vb: Vec<f64> = attr("viewBox")?.split([' ', ',']).filter(|s| !s.is_empty()).filter_map(|s| s.parse().ok()).collect();
    (vb.len() == 4 && vb[2] > 0.0 && vb[3] > 0.0).then(|| (vb[2].round() as u32, vb[3].round() as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal PNG `w`×`h`, only the signature and the `IHDR` header (enough for `sniff`
    /// and `dimensions`).
    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut v = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        v.extend(w.to_be_bytes());
        v.extend(h.to_be_bytes());
        v.extend([8, 2, 0, 0, 0]);
        v
    }

    /// `sniff` recognises the accepted types (PNG, GIF, JPEG, SVG with px or viewBox
    /// dimensions) and `dimensions` reads them from the headers; HEIC is not accepted and
    /// `unsupported_name` names it.
    #[test]
    fn riconosce_tipi_e_dimensioni() {
        assert_eq!(MediaKind::sniff(&png(3, 2)), Some(MediaKind::Png));
        assert_eq!(dimensions(&png(3, 2), MediaKind::Png), Some((3, 2)));
        let gif = b"GIF89a\x05\x00\x07\x00".to_vec();
        assert_eq!(dimensions(&gif, MediaKind::sniff(&gif).unwrap()), Some((5, 7)));
        // JPEG: SOI, APP0 vuoto, SOF0 con altezza 20 e larghezza 30.
        let jpg = [
            &[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00][..],
            &[0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x14, 0x00, 0x1E, 0x01, 0x01, 0x11, 0x00],
        ]
        .concat();
        assert_eq!(MediaKind::sniff(&jpg), Some(MediaKind::Jpeg));
        assert_eq!(dimensions(&jpg, MediaKind::Jpeg), Some((30, 20)));
        let svg = br#"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 80"><rect/></svg>"#;
        assert_eq!(MediaKind::sniff(svg), Some(MediaKind::Svg));
        assert_eq!(dimensions(svg, MediaKind::Svg), Some((120, 80)));
        let svg2 = br#"<svg width="40px" height='10' xmlns="http://www.w3.org/2000/svg"></svg>"#;
        assert_eq!(dimensions(svg2, MediaKind::Svg), Some((40, 10)));
        let heic = b"\0\0\0\x18ftypheic\0\0\0\0";
        assert_eq!(MediaKind::sniff(heic), None);
        assert_eq!(MediaKind::unsupported_name(heic), Some("HEIC/HEIF"));
    }

    /// Valid names parse to their kind (also from a `media/` `src`), while path traversal,
    /// wrong extensions, uppercase hex and extra path components are all rejected.
    #[test]
    fn nomi_validi_e_percorsi_sicuri() {
        let name = media_name(b"x", MediaKind::Png);
        assert_eq!(parse_media_name(&name), Some(MediaKind::Png));
        assert_eq!(parse_media_name("../../etc/passwd"), None);
        assert_eq!(parse_media_name(&name.replace(".png", ".exe")), None);
        assert_eq!(parse_media_name(&name.to_uppercase()), None);
        assert_eq!(parse_media_name(&format!("{name}/x")), None);
        assert_eq!(media_file_of_src(&format!("media/{name}")), Some(name.as_str()));
        assert_eq!(media_file_of_src("Pictures/a.png"), None);
    }

    /// `put_media` writes once for equal content (the same `src` and a single file in the
    /// list), `copy_media` copies between spaces, non-images are rejected, and `delete_media`
    /// makes reads return `None`.
    #[test]
    fn salva_una_volta_e_copia() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let (a, b) = (cs_model::new_id(), cs_model::new_id());
        store.create_space(a).unwrap();
        store.create_space(b).unwrap();
        let info = store.put_media(a, &png(4, 4)).unwrap().unwrap();
        assert!(info.src.starts_with("media/") && info.src.ends_with(".png"));
        assert_eq!((info.width, info.height), (Some(4), Some(4)));
        let again = store.put_media(a, &png(4, 4)).unwrap().unwrap();
        assert_eq!(info.src, again.src);
        assert_eq!(store.list_media(a).unwrap().len(), 1);
        let name = info.src.strip_prefix("media/").unwrap();
        assert!(store.copy_media(a, b, name).unwrap());
        assert_eq!(store.read_media(b, name).unwrap().unwrap().1, png(4, 4));
        assert_eq!(store.put_media(a, b"ciao").unwrap(), Err(MediaRejected::NotAnImage));
        assert!(store.delete_media(a, name).unwrap());
        assert!(store.read_media(a, name).unwrap().is_none());
    }
}
