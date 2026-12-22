//! Writing zip archives, enough for DOCX, ODT and EPUB: compressed files (deflate) or stored as
//! they are, in the order they are added. The EPUB wants the first file (`mimetype`) stored
//! without compression.

use std::io::Write as _;

/// An in-memory ZIP writer: local entries plus the central directory, both as byte buffers.
///
/// Files are written in the order they are added; the archive bytes are produced by
/// [`ZipWriter::finish`]. All dates are fixed so the same document gives the same file.
pub(crate) struct ZipWriter {
    /// The local headers and file bodies, in order.
    out: Vec<u8>,
    /// The central directory entries.
    central: Vec<u8>,
    /// The number of entries written so far.
    count: u16,
}

/// A length that fits the 32-bit fields of the format (no ZIP64).
///
/// # Panics
/// Beyond 4 GB: the export fails instead of producing a corrupt archive.
fn len32(n: usize) -> u32 {
    u32::try_from(n).expect("archivio oltre 4 GB: servirebbe ZIP64")
}

impl ZipWriter {
    /// Creates an empty ZIP writer.
    pub fn new() -> Self {
        ZipWriter { out: Vec::new(), central: Vec::new(), count: 0 }
    }

    /// Adds a file, deflate-compressed.
    pub fn add(&mut self, name: &str, data: &[u8]) {
        self.add_with(name, data, true);
    }

    /// Adds a file stored without compression.
    pub fn add_stored(&mut self, name: &str, data: &[u8]) {
        self.add_with(name, data, false);
    }

    /// Adds a file with or without compression; shared by `add` and `add_stored`.
    ///
    /// Computes the CRC-32, writes the local header and body, and appends the matching
    /// central-directory entry with a fixed DOS date (January 1, 1980). The name is stored
    /// in UTF-8.
    fn add_with(&mut self, name: &str, data: &[u8], compress: bool) {
        let crc = crc32fast::hash(data);
        let (method, body): (u16, Vec<u8>) = if compress {
            let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            enc.write_all(data).expect("scrittura in memoria");
            (8, enc.finish().expect("scrittura in memoria"))
        } else {
            (0, data.to_vec())
        };
        let offset = len32(self.out.len());
        let name_bytes = name.as_bytes();
        // Data fissa (1 gennaio 1980, la prima ammessa): lo stesso documento dà lo stesso file.
        let (time, date) = (0u16, (1u16 << 5) | 1);
        // Intestazione locale.
        let header = |buf: &mut Vec<u8>, central: bool| {
            buf.extend_from_slice(if central { &[0x50, 0x4b, 0x01, 0x02] } else { &[0x50, 0x4b, 0x03, 0x04] });
            if central {
                buf.extend_from_slice(&20u16.to_le_bytes()); // creato da
            }
            buf.extend_from_slice(&20u16.to_le_bytes()); // versione necessaria
            buf.extend_from_slice(&0x0800u16.to_le_bytes()); // nomi in UTF-8
            buf.extend_from_slice(&method.to_le_bytes());
            buf.extend_from_slice(&time.to_le_bytes());
            buf.extend_from_slice(&date.to_le_bytes());
            buf.extend_from_slice(&crc.to_le_bytes());
            buf.extend_from_slice(&len32(body.len()).to_le_bytes());
            buf.extend_from_slice(&len32(data.len()).to_le_bytes());
            buf.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes()); // campo extra
            if central {
                buf.extend_from_slice(&0u16.to_le_bytes()); // commento
                buf.extend_from_slice(&0u16.to_le_bytes()); // disco
                buf.extend_from_slice(&0u16.to_le_bytes()); // attributi interni
                buf.extend_from_slice(&0u32.to_le_bytes()); // attributi esterni
                buf.extend_from_slice(&offset.to_le_bytes());
            }
            buf.extend_from_slice(name_bytes);
        };
        header(&mut self.out, false);
        self.out.extend_from_slice(&body);
        header(&mut self.central, true);
        self.count = self.count.checked_add(1).expect("archivio con più di 65535 file: servirebbe ZIP64");
    }

    /// Writes the central directory and returns the complete ZIP archive bytes.
    ///
    /// Appends the central directory and the end-of-central-directory record, then returns
    /// the full archive. No ZIP64: the archive must have at most 65,535 entries and stay
    /// under 4 GB; beyond that it panics, rather than writing a file that does not open.
    pub fn finish(mut self) -> Vec<u8> {
        let start = len32(self.out.len());
        let size = len32(self.central.len());
        self.out.extend_from_slice(&self.central);
        self.out.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
        self.out.extend_from_slice(&0u16.to_le_bytes());
        self.out.extend_from_slice(&0u16.to_le_bytes());
        self.out.extend_from_slice(&self.count.to_le_bytes());
        self.out.extend_from_slice(&self.count.to_le_bytes());
        self.out.extend_from_slice(&size.to_le_bytes());
        self.out.extend_from_slice(&start.to_le_bytes());
        self.out.extend_from_slice(&0u16.to_le_bytes());
        self.out
    }
}

/// Text for XML: `&`, `<`, `>`, quotes escaped; control characters that XML does not allow
/// (except tab and newline) are dropped.
///
/// The apostrophe is left as it is: the attributes are always in double quotes. Keeps tab, newline and carriage return, and removes every
/// other control character plus `U+FFFE`/`U+FFFF` (invalid in XML 1.0).
pub(crate) fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if (c as u32) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}
