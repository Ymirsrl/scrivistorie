//! Synchronization, server side (phase 10.6): an archive of **encrypted** files with
//! versions, a cursor to know what changed, the tombstones of deletions, the roles on
//! spaces, the keyring and the people's public keys.
//!
//! The server never reads contents: it only checks that they are envelopes
//! ([`controlli`] performs those checks). The main type is [`SyncStore`]
//! (in [`archivio`]), re-exported here together with its supporting types;
//! [`Ruolo`] models the per-space roles and [`SyncError`] the possible failures.
//! The design lives in `docs/sincronizzazione.md`. The crate is used by `cs-web` in
//! server mode (the `/api/sync` endpoints) and by the app's sync engine.

pub mod archivio;
pub mod controlli;

#[cfg(test)]
mod tests;

pub use archivio::{
    ChiavePubblica, Limiti, Membro, Modifiche, SpazioInfo, Stato, SyncStore, Voce, VoceLetta, Scritto,
};
pub use controlli::Chiave;

use serde::{Deserialize, Serialize};

/// The errors the sync store can return.
///
/// The variants mirror the API outcomes — not found, forbidden, concurrent write
/// ([`Conflitto`](SyncError::Conflitto)), quota, oversize — plus the backing-store
/// failures (`Db`, `Io`).
#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    /// The file, space or handover offer asked for does not exist, or the user may not see it.
    #[error("{}", cs_i18n::tr!("sync-non-trovato", v0 = .0))]
    NonTrovato(String),
    /// The actor is not allowed to do that here.
    #[error("{0}")]
    Vietato(String),
    /// The write base is not the current version (which is this one).
    #[error("{}", cs_i18n::tr!("sync-file-cambiato-sul-server-versione", v0 = .0))]
    Conflitto(u64),
    /// The payload was rejected by the envelope checks.
    #[error("{0}")]
    Rifiutato(String),
    /// The quota of the space's owner would be exceeded: the bytes used and the quota.
    #[error("{}", cs_i18n::tr!("sync-spazio-esaurito-byte-usati", usato = .usato, quota = .quota))]
    Quota { usato: u64, quota: u64 },
    /// The file is larger than the server accepts.
    #[error("{}", cs_i18n::tr!("sync-file-troppo-grande-piu-byte", v0 = .0))]
    TroppoGrande(u64),
    /// A failure of the underlying SQLite database.
    #[error("{}", cs_i18n::tr!("sync-archivio-sincronizzazione", v0 = .0))]
    Db(#[from] rusqlite::Error),
    /// An I/O failure of the underlying store.
    #[error("{}", cs_i18n::tr!("sync-archivio-sincronizzazione-2", v0 = .0))]
    Io(#[from] std::io::Error),
}

/// The crate's result type, with [`SyncError`] as its error.
pub type Result<T> = std::result::Result<T, SyncError>;

/// The role of a person in a space on the server (see the table in
/// `docs/sincronizzazione.md`).
///
/// Ordered by increasing power (`Lettore < Commentatore < Editor < Proprietario`),
/// which [`Ruolo::parse`] / [`Ruolo::as_str`] map to their snake_case wire strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ruolo {
    /// Can read the space.
    Lettore,
    /// Can read and comment.
    Commentatore,
    /// Can read, comment and edit.
    Editor,
    /// Full control over the space.
    Proprietario,
}

impl Ruolo {
    /// The role as its snake_case wire string.
    ///
    /// The inverse of [`Ruolo::parse`]; serialization uses the same strings.
    pub fn as_str(self) -> &'static str {
        match self {
            Ruolo::Lettore => "lettore",
            Ruolo::Commentatore => "commentatore",
            Ruolo::Editor => "editor",
            Ruolo::Proprietario => "proprietario",
        }
    }

    /// Parses the wire string into a role; `None` if unknown.
    ///
    /// Case-sensitive; unknown (or mistyped) strings yield `None`.
    pub fn parse(s: &str) -> Option<Ruolo> {
        Some(match s {
            "lettore" => Ruolo::Lettore,
            "commentatore" => Ruolo::Commentatore,
            "editor" => Ruolo::Editor,
            "proprietario" => Ruolo::Proprietario,
            _ => return None,
        })
    }
}
