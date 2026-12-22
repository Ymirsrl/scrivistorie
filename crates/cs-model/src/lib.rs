//! Types of the on-disk format of Scrivistorie.
//!
//! This crate is the heart of the data model, shared by every other crate of the workspace:
//! `cs-store` reads and writes the files, `cs-core` implements the operations on them,
//! `cs-export` renders them to HTML/PDF/EPUB/DOCX, and the web app and the server both build
//! on top. It has no I/O and, of the other crates, it only uses `cs-i18n` for the
//! messages: it only defines the format and its guarantees.
//!
//! An object (chapter, scene, character, note...) is a JSON file with fields, typed
//! relations and an optional body made of blocks. Every block has a stable UUIDv7; the
//! inline text is a flat list of segments.
//!
//! Rules this crate guarantees:
//! - **canonical normalization**: the same content always produces the same JSON
//!   ([`Object::normalize`]);
//! - **block hashes**: BLAKE3 of a block's canonical JSON, used as its version in the
//!   operations ([`BlockHash`]);
//! - **format evolution**: every file carries `format`, the migrations are applied on
//!   reading ([`migrate()`]).
//!
//! No I/O: reading and writing the files lives in `cs-store`.
//!
//! Main modules: [`Object`] and the block types ([`Block`], [`Image`], [`Table`]…), the
//! inline-text segmentation ([`Segment`], [`plain_text`]), comments and suggestions
//! (`comment`), bookmarks (`segnalibri`) and the text statistics (`stats`).

mod block;
mod comment;
mod error;
mod hash;
mod inline;
mod migrate;
mod object;
mod segnalibri;
mod split;
mod stats;

pub use block::{Block, BlockKind, Image, ImageSize, ListItem, Table, TableCell};
pub use comment::{
    COMMENT_AI_DIALOG, COMMENT_SETS_STATUS, COMMENT_AUTHOR, COMMENT_BLOCK, COMMENT_DECIDED_AT, COMMENT_DECIDED_BY, COMMENT_VIA_AI, COMMENT_FROM, COMMENT_OBJECT, COMMENT_PARENT,
    COMMENT_PROPOSAL, COMMENT_QUOTE, COMMENT_STATUS, COMMENT_TO, COMMENT_TYPE, STATUS_ACCEPTED, STATUS_OPEN,
    STATUS_REJECTED, STATUS_RESOLVED,
};
pub use error::ModelError;
pub use hash::BlockHash;
pub use inline::{
    inline_len, normalize_inline, plain_text, Mark, RefDisplay, RefSegment, Segment, TextSegment,
};
pub use migrate::{migrate, CURRENT_FORMAT, FORMAT_ANCORE, MAX_FORMAT};
pub use segnalibri::{Bookmark, BOOKMARK_COLORS, BOOKMARK_TYPE};
pub use split::{split_body, Marker, Piece, Split};
pub use stats::TextStats;
pub use object::{
    aliases_from_value, normalize_tag, tag_key, Anchors, Object, RefOccurrence, RelTarget, RelWithAttrs, ALIAS_FIELD,
    REL_CHILDREN, TAG_MAX, TITLE_FIELDS,
};

pub use uuid::Uuid;

/// Profondità massima di un albero che arriva da fuori (un pacchetto, un'importazione di cartelle):
/// oltre, si rifiuta con un errore invece di scendere con la ricorsione (F8, 14 dicembre 2026).
pub const PROFONDITA_MASSIMA: usize = 64;

/// Generates a new time-ordered UUIDv7 identifier.
///
/// Ids generated in sequence by the same process are strictly increasing even within the same
/// millisecond.
pub fn new_id() -> Uuid {
    Uuid::now_v7()
}
