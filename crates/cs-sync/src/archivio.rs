//! L'archivio del server: `sync.db` (SQLite) con versioni, ruoli, portachiavi e chiavi
//! pubbliche; i contenuti dei file in `blob/`, per impronta BLAKE3.
//!
//! Tutte le scritture passano da un solo lucchetto (la connessione): file dei contenuti e
//! righe del database cambiano insieme, e un contenuto si cancella solo quando nessuna riga
//! lo usa più.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::Serialize;
use tokio::sync::watch;
use uuid::Uuid;

use crate::controlli::{leggi_condivisione, verifica, Chiave};
use crate::{Result, Ruolo, SyncError};

/// The database schema, created at open: the `stato`, `spazi`, `membri`, `file`,
/// `portachiavi`, `chiavi`, `condivisi`, `visibili`, `cessioni`, `cessioni_doc`,
/// `chiavi_firma` and `quote` tables.
const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS stato (nome TEXT PRIMARY KEY, valore INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS spazi (
    id BLOB PRIMARY KEY,
    proprietario BLOB NOT NULL,
    creato INTEGER NOT NULL,
    seq INTEGER NOT NULL DEFAULT 0,
    orizzonte INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS spazi_proprietario ON spazi(proprietario);
CREATE TABLE IF NOT EXISTS membri (
    spazio BLOB NOT NULL,
    utente BLOB NOT NULL,
    ruolo TEXT NOT NULL,
    PRIMARY KEY (spazio, utente)
);
CREATE INDEX IF NOT EXISTS membri_utente ON membri(utente);
CREATE TABLE IF NOT EXISTS file (
    spazio BLOB NOT NULL,
    chiave TEXT NOT NULL,
    rev INTEGER NOT NULL,
    impronta TEXT,
    dimensione INTEGER NOT NULL DEFAULT 0,
    eliminato INTEGER NOT NULL DEFAULT 0,
    autore BLOB NOT NULL,
    creatore BLOB NOT NULL,
    quando INTEGER NOT NULL,
    PRIMARY KEY (spazio, chiave)
);
CREATE INDEX IF NOT EXISTS file_rev ON file(spazio, rev);
CREATE INDEX IF NOT EXISTS file_impronta ON file(impronta);
CREATE TABLE IF NOT EXISTS portachiavi (
    utente BLOB PRIMARY KEY,
    rev INTEGER NOT NULL,
    dati BLOB NOT NULL,
    quando INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS chiavi (
    utente BLOB PRIMARY KEY,
    alg TEXT NOT NULL,
    chiave BLOB NOT NULL,
    quando INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS condivisi (
    spazio BLOB NOT NULL,
    utente BLOB NOT NULL,
    ruolo TEXT NOT NULL,
    PRIMARY KEY (spazio, utente)
);
CREATE INDEX IF NOT EXISTS condivisi_utente ON condivisi(utente);
CREATE TABLE IF NOT EXISTS visibili (
    spazio BLOB NOT NULL,
    utente BLOB NOT NULL,
    chiave TEXT NOT NULL,
    ruolo TEXT,
    PRIMARY KEY (spazio, utente, chiave)
);
CREATE TABLE IF NOT EXISTS cessioni (
    spazio BLOB PRIMARY KEY,
    da BLOB NOT NULL,
    a BLOB NOT NULL,
    resta TEXT NOT NULL,
    quando INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS cessioni_doc (
    spazio BLOB NOT NULL,
    oggetto BLOB NOT NULL,
    da BLOB NOT NULL,
    a BLOB NOT NULL,
    resta TEXT NOT NULL,
    quando INTEGER NOT NULL,
    spazio_nuovo BLOB,
    PRIMARY KEY (spazio, oggetto)
);
CREATE TABLE IF NOT EXISTS chiavi_firma (
    utente BLOB PRIMARY KEY,
    alg TEXT NOT NULL,
    chiave BLOB NOT NULL,
    quando INTEGER NOT NULL
);
-- La quota di una persona scelta dall'amministratore (byte, 0 = senza limite); chi non c'è
-- ha quella del server (`Limiti::quota`).
CREATE TABLE IF NOT EXISTS quote (
    utente BLOB PRIMARY KEY,
    byte INTEGER NOT NULL
);
";

/// Columns added later to the `file` table: the signature of whoever wrote the version
/// (`firma`, a BLOB kept without checking — the apps verify it) and who they are
/// (`firmatario`).
const COLONNE_FIRMA: [(&str, &str); 2] = [("firma", "BLOB"), ("firmatario", "BLOB")];

/// The server's limits, read from the `[sincronizzazione]` section of the configuration
/// file: the quota per person, the maximum size of a single file and how long the deletion
/// tombstones are kept.
#[derive(Debug, Clone, Copy)]
pub struct Limiti {
    /// Bytes per person (the spaces they own); 0 = no limit. Applies to those without a
    /// personal quota ([`SyncStore::imposta_quota`]).
    pub quota: u64,
    /// Maximum bytes allowed for a single file.
    pub max_file: u64,
    /// How many days the tombstones are kept before they are deleted.
    pub tombstone_giorni: u32,
}

/// Default server limits: 1 GiB quota per person, 50 MiB per file, 180 days of tombstones.
impl Default for Limiti {
    /// Returns the default server limits: 1 GiB quota per person, 50 MiB per file,
    /// 180 days of tombstones.
    fn default() -> Self {
        Limiti { quota: 1024 * 1024 * 1024, max_file: 50 * 1024 * 1024, tombstone_giorni: 180 }
    }
}

/// The localized error message for a keyring (or a public key) that already belongs to
/// another account: a keyring is per person, so the same id or public key found on a second
/// account means an app configured with someone else's settings.
pub fn portachiavi_altrui() -> String {
    cs_i18n::tr!("sync-keyring-other-account")
}

/// The maximum size of a keyring: it is a small JSON (encrypted keys and parameters).
pub const MAX_PORTACHIAVI: usize = 64 * 1024;
/// The X-Wing public key: 1216 bytes.
pub const XWING_PUBLIC_LEN: usize = 1216;
/// The signing public key (Ed25519 + ML-DSA-65): 1984 bytes.
pub const FIRMA_PUBLIC_LEN: usize = 1984;
/// The algorithm of the signing key.
pub const FIRMA_ALG: &str = "ml-dsa-65+ed25519";
/// A signature (Ed25519 + ML-DSA-65) is 3373 bytes: the server does not check it (the apps
/// do), it only limits its size.
pub const MAX_FIRMA: usize = 4096;

/// A space in the list of [`SyncStore::stato`]: the asking user's role, the highest version
/// of its files and what the user may do in it.
#[derive(Debug, Clone, Serialize)]
pub struct SpazioInfo {
    /// The space's id.
    pub id: Uuid,
    /// The asking user's role in the space.
    pub ruolo: Ruolo,
    /// The space's owner.
    pub proprietario: Uuid,
    /// Only some documents of the space (phase 10.8b), not the whole space.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub documenti: bool,
    /// The highest version of its files: if it changed, there are modifications.
    pub seq: u64,
    /// May export, copy and duplicate (the owner always).
    pub esporta: bool,
    /// May share the received documents onward (phase 10.8b).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub condivide: bool,
    /// The pending offer to hand the whole space over: only the owner who made it and the
    /// member who receives it see it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cessione: Option<Cessione>,
    /// The pending offers to hand over documents of this space: only the two parties see
    /// them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cessioni_documenti: Vec<CessioneDoc>,
}

/// The owner hands over a document (with everything it contains) to someone with whom the
/// space is shared (November 29, 2026): the recipient carries it into a space of their own
/// (`spazio_nuovo`, once accepted) and shares it back with whoever handed it over, under
/// the role `resta`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CessioneDoc {
    /// The document being handed over.
    pub oggetto: Uuid,
    /// Who hands it over (the owner).
    pub da: Uuid,
    /// Who receives it.
    pub a: Uuid,
    /// What the hander-over becomes: `editor`, `commentatore` or `lettore`.
    pub resta: String,
    /// When the offer was made (unix seconds).
    pub quando: i64,
    /// The recipient's own space, set once they have accepted the document.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spazio_nuovo: Option<Uuid>,
}

/// The owner offers the whole space to a member (November 29, 2026); whoever receives the
/// offer accepts it from their app. `resta` is what whoever hands the space over becomes
/// (`editor`, `commentatore`, `lettore`) or `esce` (they leave).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Cessione {
    /// Who offers the space (its owner).
    pub da: Uuid,
    /// Who receives the offer (a member of the space).
    pub a: Uuid,
    /// The role the hander-over keeps after the handover, or `esce` to leave.
    pub resta: String,
    /// When the offer was made (unix seconds).
    pub quando: i64,
}

/// The overall synchronization status of a user: the total sequence, their quota and
/// usage, and the list of their spaces.
#[derive(Debug, Clone, Serialize)]
pub struct Stato {
    /// The last sequence number given to any write (global to the archive).
    pub seq: u64,
    /// The quota that applies to the user, in bytes; 0 = no limit.
    pub quota: u64,
    /// The live bytes used by the spaces the user owns.
    pub usato: u64,
    /// The user's spaces (owned, member, or holding shared documents).
    pub spazi: Vec<SpazioInfo>,
}

/// One entry of a space's changelog: a file key with its current revision, content and
/// authorship, as returned by [`SyncStore::modifiche`].
#[derive(Debug, Clone, Serialize)]
pub struct Voce {
    /// The file key (e.g. `objects/<id>.json`).
    pub chiave: String,
    /// The revision number of this version.
    pub rev: u64,
    /// The BLAKE3 hash of the content; `None` while the entry is a tombstone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub impronta: Option<String>,
    /// The size of the content, in bytes (0 for a tombstone).
    pub dimensione: u64,
    /// Whether this entry is a deletion tombstone.
    pub eliminato: bool,
    /// Who wrote this version.
    pub autore: Uuid,
    /// When it was written (unix seconds).
    pub quando: i64,
}

/// The changes of a space after a cursor: the entries added since `da`, with the cursor to
/// use next time.
#[derive(Debug, Clone, Serialize)]
pub struct Modifiche {
    /// The cursor to use next time (the last revision read, or the global sequence).
    pub seq: u64,
    /// The tombstones up to this revision have been cleaned away: a cursor older than it
    /// starts over.
    pub orizzonte: u64,
    /// The cursor was older than the kept tombstones: these are all the entries, and
    /// whatever is not here must be removed by the client.
    pub ricomincia: bool,
    /// There are more entries: ask again from `seq`.
    pub altre: bool,
    /// The changed entries, newest last.
    pub voci: Vec<Voce>,
}

/// The content of a file as read back: the revision, the bytes, and — when the writer sent
/// a signature — the signature and who sent it.
#[derive(Debug, Clone, Default)]
pub struct VoceLetta {
    /// The revision of the returned version.
    pub rev: u64,
    /// The content bytes.
    pub dati: Vec<u8>,
    /// The signature of the person who wrote this version, if there is one.
    pub firma: Option<Vec<u8>>,
    /// Who sent the version (who signed it), if known.
    pub firmatario: Option<Uuid>,
}

/// The result of a successful write: the new revision of the file and the sequence number
/// the write was given.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Scritto {
    /// The revision the file now has (equal to the sequence of the write).
    pub rev: u64,
    /// The sequence number assigned to this write.
    pub seq: u64,
}

/// How a person enters a space: as owner or member (the whole space) or with only some
/// documents shared with them (phase 10.8b); `documenti` tells the two apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Accesso {
    /// The role the person has (owner, editor, commenter or reader).
    ruolo: Ruolo,
    /// Whether the access is only over the documents shared with the person
    /// (phase 10.8b).
    documenti: bool,
}

/// A member (or a shared-documents holder) of a space, as listed by
/// [`SyncStore::membri`] and [`SyncStore::condivisi`].
#[derive(Debug, Clone, Serialize)]
pub struct Membro {
    /// The user's id.
    pub utente: Uuid,
    /// The user's role in the space.
    pub ruolo: Ruolo,
    /// Whether they may export, copy and duplicate (the owner always).
    pub esporta: bool,
}

/// A public key a user published (for encryption or signing), with its algorithm and
/// publication time; the key bytes serialize as a base64 string.
#[derive(Debug, Clone, Serialize)]
pub struct ChiavePubblica {
    /// The algorithm identifier (for example `x-wing`, or [`FIRMA_ALG`]).
    pub alg: String,
    /// The key bytes, serialized as a base64 string.
    #[serde(serialize_with = "ser_b64")]
    pub chiave: Vec<u8>,
    /// When it was published (unix seconds).
    pub quando: i64,
}

/// Serializes bytes as a standard-base64 string, for `#[serde(serialize_with)]` on the key
/// fields; forwards the serializer's error unchanged.
fn ser_b64<S: serde::Serializer>(v: &[u8], s: S) -> std::result::Result<S::Ok, S::Error> {
    use base64::Engine as _;
    s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(v))
}

/// The server's archive: a SQLite database (`sync.db`) holding spaces, versions, roles,
/// keyrings and public keys, with the file contents in `blob/` keyed by their BLAKE3 hash.
/// All writes pass through the single connection (in a mutex), so content files and
/// database rows change together, and a content is deleted only when no row uses it anymore.
pub struct SyncStore {
    /// The archive folder, containing `sync.db` and the `blob/` directory.
    dir: PathBuf,
    /// The single SQLite connection: every access locks it (see `SyncStore::lock`).
    conn: Mutex<Connection>,
    /// The channel that notifies the last sequence number to the sync watchers.
    seq: watch::Sender<u64>,
    /// The server's limits (quota, max file size, tombstone days).
    pub limiti: Limiti,
}

/// Formats the store for debugging (its directory and current sequence).
impl std::fmt::Debug for SyncStore {
    /// Formats the store for debugging.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncStore").field("dir", &self.dir).field("seq", &*self.seq.borrow()).finish()
    }
}

/// The current unix time in seconds. Falls back to 0 when the system clock is before the
/// epoch (that only matters for comparisons between timestamps).
pub(crate) fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Converts an `i64` to `u64`, clamping negative values to zero (used when reading the
/// database's signed columns).
fn to_u64(v: i64) -> u64 {
    u64::try_from(v).unwrap_or(0)
}

/// Restricts `path` to 0600 (owner only), and the SQLite `-wal` and `-shm` files when they
/// already exist (new ones are created by SQLite with the database's permissions, so they
/// inherit them). Runs at every open, even for an existing file, as a re-check of the
/// fixes of 30 November 2026 (3.2). Errors are ignored: this is best-effort hardening.
fn restrict_db(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut all = vec![path.to_path_buf()];
        for ext in ["-wal", "-shm"] {
            let mut p = path.as_os_str().to_owned();
            p.push(ext);
            all.push(p.into());
        }
        for p in all.iter().filter(|p| p.exists()) {
            let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600));
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

impl SyncStore {
    /// Opens (or creates) the archive in the `dir` folder (usually `<dati>/sync`): creates
    /// the `blob/` subfolder, opens `sync.db` in WAL mode with foreign keys on, creates or
    /// migrates the schema (adding the columns of later versions) and reads the last
    /// sequence number. The folder is restricted to the owner (0700) and the database
    /// files to 0600.
    ///
    /// Returns a ready `SyncStore`, or a [`SyncError`] when the folder cannot be created,
    /// the database cannot be opened or the schema migration fails.
    pub fn open(dir: &Path, limiti: Limiti) -> Result<SyncStore> {
        std::fs::create_dir_all(dir.join("blob"))?;
        // La cartella dell'archivio solo per il proprietario (i contenuti sono cifrati, ma chi è
        // membro di cosa, nomi e dimensioni no; verifica delle correzioni del 30 novembre 2026).
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
        let conn = Connection::open(dir.join("sync.db"))?;
        restrict_db(&dir.join("sync.db"));
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.execute_batch(SCHEMA)?;
        let have: Vec<String> = conn
            .prepare("SELECT name FROM pragma_table_info('file')")?
            .query_map([], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        let vis: Vec<String> = conn
            .prepare("SELECT name FROM pragma_table_info('visibili')")?
            .query_map([], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        if !vis.iter().any(|c| c == "ruolo") {
            conn.execute_batch("ALTER TABLE visibili ADD COLUMN ruolo TEXT")?;
        }
        // I permessi in più (28 novembre 2026): esportare, copiare e duplicare; ricondividere.
        for (table, cols) in [("membri", &["esporta"][..]), ("condivisi", &["esporta", "condivide"][..])] {
            let have: Vec<String> = conn
                .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))?
                .query_map([], |r| r.get(0))?
                .collect::<std::result::Result<_, _>>()?;
            for col in cols {
                if !have.iter().any(|c| c == col) {
                    conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {col} INTEGER NOT NULL DEFAULT 0"))?;
                }
            }
        }
        for (col, ty) in COLONNE_FIRMA {
            if !have.iter().any(|c| c == col) {
                conn.execute_batch(&format!("ALTER TABLE file ADD COLUMN {col} {ty}"))?;
            }
        }
        let seq: i64 = conn.query_row("SELECT COALESCE((SELECT valore FROM stato WHERE nome = 'seq'), 0)", [], |r| r.get(0))?;
        let (tx, _) = watch::channel(to_u64(seq));
        Ok(SyncStore { dir: dir.to_owned(), conn: Mutex::new(conn), seq: tx, limiti })
    }

    /// Locks the database connection, recovering from a poisoned lock (the data may be in a
    /// broken state, but the archive keeps working rather than failing forever).
    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The last sequence number given to a write (the current value of the sequence
    /// watchers).
    pub fn seq(&self) -> u64 {
        *self.seq.borrow()
    }

    /// A watch on the sequence number, for waiting until `seq` grows: the long wait of the
    /// sync APIs (they poll until a new write arrives).
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.seq.subscribe()
    }

    /// The on-disk path of a content blob for a hash: `blob/<first two hex>/<hash>` (the
    /// two-letter prefix keeps the folder from growing too large).
    fn blob_path(&self, hash: &str) -> PathBuf {
        self.dir.join("blob").join(&hash[..2]).join(hash)
    }

    /// Writes a content blob atomically — to a temp file that is then renamed — skipping
    /// the write when the blob already exists (content is content-addressed, so identical
    /// data is stored only once). Errors come from the filesystem.
    fn write_blob(&self, hash: &str, dati: &[u8]) -> Result<()> {
        let path = self.blob_path(hash);
        if path.exists() {
            return Ok(());
        }
        let dir = path.parent().expect("cartella del blob");
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join(format!(".{hash}.tmp"));
        std::fs::write(&tmp, dati)?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }

    /// Deletes the blobs no `file` row uses anymore; to be called after the transaction
    /// that freed them committed. A hash still used by another row is skipped; a missing
    /// file is fine, and any other removal error is logged without failing the caller.
    fn gc(&self, conn: &Connection, hashes: impl IntoIterator<Item = String>) -> Result<()> {
        for h in hashes {
            let used: bool =
                conn.query_row("SELECT EXISTS(SELECT 1 FROM file WHERE impronta = ?1)", [&h], |r| r.get(0))?;
            if !used {
                match std::fs::remove_file(self.blob_path(&h)) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => tracing::warn!(impronta = %h, "contenuto non cancellato: {e}"),
                }
            }
        }
        Ok(())
    }

    /// Assigns the next global sequence number by incrementing the `seq` row of the
    /// `stato` table and reading it back; must run inside the write transaction, whose
    /// `Connection` is passed as `tx`. Never returns 0.
    fn next_seq(tx: &Connection) -> Result<u64> {
        tx.execute(
            "INSERT INTO stato (nome, valore) VALUES ('seq', 1) ON CONFLICT(nome) DO UPDATE SET valore = valore + 1",
            [],
        )?;
        let v: i64 = tx.query_row("SELECT valore FROM stato WHERE nome = 'seq'", [], |r| r.get(0))?;
        Ok(to_u64(v))
    }

    /// Notifies the sequence watchers that a write happened (monotone: only a bigger
    /// sequence moves the watched value).
    fn notify(&self, seq: u64) {
        self.seq.send_modify(|s| *s = (*s).max(seq));
    }

    /// The role of `user` in the whole space (owner or member), `None` when they have no
    /// whole-space access or the space does not exist. Document-only access (phase 10.8b)
    /// is deliberately not visible here: see `Self::accesso`.
    fn ruolo(conn: &Connection, user: Uuid, spazio: Uuid) -> Result<Option<Ruolo>> {
        Ok(Self::accesso(conn, user, spazio)?.filter(|a| !a.documenti).map(|a| a.ruolo))
    }

    /// How `user` enters the space: as owner or member (the whole space, `documenti`
    /// false) or with some documents shared with them (phase 10.8b, `documenti` true).
    /// Shared access counts only when the user is not already a member. `None` when the
    /// space does not exist or the user has no access.
    fn accesso(conn: &Connection, user: Uuid, spazio: Uuid) -> Result<Option<Accesso>> {
        let owner: Option<Uuid> =
            conn.query_row("SELECT proprietario FROM spazi WHERE id = ?1", [spazio], |r| r.get(0)).optional()?;
        let Some(owner) = owner else { return Ok(None) };
        if owner == user {
            return Ok(Some(Accesso { ruolo: Ruolo::Proprietario, documenti: false }));
        }
        let r: Option<String> = conn
            .query_row("SELECT ruolo FROM membri WHERE spazio = ?1 AND utente = ?2", params![spazio, user], |r| r.get(0))
            .optional()?;
        if let Some(ruolo) = r.as_deref().and_then(Ruolo::parse) {
            return Ok(Some(Accesso { ruolo, documenti: false }));
        }
        let r: Option<String> = conn
            .query_row("SELECT ruolo FROM condivisi WHERE spazio = ?1 AND utente = ?2", params![spazio, user], |r| r.get(0))
            .optional()?;
        Ok(r.as_deref().and_then(Ruolo::parse).map(|ruolo| Accesso { ruolo, documenti: true }))
    }

    /// The whole-space role of `user`, or `Err(SyncError::NonTrovato)` (with the space's
    /// id in the message) when they have none or the space does not exist.
    fn require(conn: &Connection, user: Uuid, spazio: Uuid) -> Result<Ruolo> {
        Self::ruolo(conn, user, spazio)?.ok_or_else(|| SyncError::NonTrovato(cs_i18n::tr!("sync-spazio", spazio = spazio)))
    }

    /// The access of `user` in the space (whole space or documents only), or
    /// `Err(SyncError::NonTrovato)` when they have none or the space does not exist.
    fn require_accesso(conn: &Connection, user: Uuid, spazio: Uuid) -> Result<Accesso> {
        Self::accesso(conn, user, spazio)?.ok_or_else(|| SyncError::NonTrovato(cs_i18n::tr!("sync-spazio", spazio = spazio)))
    }

    /// Whether `user`, holding shared documents, may see a file (phase 10.8b): their own
    /// share file and requests, the objects and images of their share file, what they
    /// created, and the history only of objects they can see. Queries the `visibili` table;
    /// a SQL error is returned.
    fn visibile(conn: &Connection, user: Uuid, spazio: Uuid, chiave: &Chiave) -> Result<bool> {
        let k = chiave.as_string();
        let listed = || -> Result<bool> {
            Ok(conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM visibili WHERE spazio = ?1 AND utente = ?2 AND chiave = ?3)",
                params![spazio, user, k],
                |r| r.get(0),
            )?)
        };
        let created = || -> Result<bool> {
            Ok(conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM file WHERE spazio = ?1 AND chiave = ?2 AND creatore = ?3)",
                params![spazio, k, user],
                |r| r.get(0),
            )?)
        };
        // La cronologia di un oggetto che vede (29 novembre 2026): si legge, chiusa con chiavi
        // che il file di condivisione le dà.
        let object_listed = |o: &Uuid| -> Result<bool> {
            Ok(conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM visibili WHERE spazio = ?1 AND utente = ?2 AND chiave = ?3)",
                params![spazio, user, Chiave::Oggetto(*o).as_string()],
                |r| r.get(0),
            )?)
        };
        Ok(match chiave {
            Chiave::Condivisione(u) | Chiave::Richiesta(u) => *u == user,
            Chiave::Oggetto(_) | Chiave::Immagine(_) => listed()? || created()?,
            Chiave::Storia(o, _) => object_listed(o)?,
            Chiave::Spazio | Chiave::Registro => false,
        })
    }

    /// The role a shared-documents holder has on a file they can see (the role of the
    /// document containing it, which may differ from the role of the whole share); `None` when
    /// the file is not in their share file or declares no role.
    fn ruolo_visibile(conn: &Connection, user: Uuid, spazio: Uuid, chiave: &Chiave) -> Result<Option<Ruolo>> {
        let r: Option<Option<String>> = conn
            .query_row(
                "SELECT ruolo FROM visibili WHERE spazio = ?1 AND utente = ?2 AND chiave = ?3",
                params![spazio, user, chiave.as_string()],
                |r| r.get(0),
            )
            .optional()?;
        Ok(r.flatten().as_deref().and_then(Ruolo::parse))
    }

    /// Rewrites what the person of a share file may see, after the share file changed:
    /// `None` revokes everything (the file was deleted, the documents are no longer shared
    /// with them); otherwise the `condivisi` row and the `visibili` entries (objects with
    /// their per-document role, images with the share role) are updated. To be called in
    /// the transaction that wrote the new share file.
    fn applica_condivisione(tx: &Connection, spazio: Uuid, utente: Uuid, c: Option<&crate::controlli::Condivisione>) -> Result<()> {
        tx.execute("DELETE FROM visibili WHERE spazio = ?1 AND utente = ?2", params![spazio, utente])?;
        let Some(c) = c else {
            tx.execute("DELETE FROM condivisi WHERE spazio = ?1 AND utente = ?2", params![spazio, utente])?;
            return Ok(());
        };
        tx.execute(
            "INSERT INTO condivisi (spazio, utente, ruolo, esporta, condivide) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(spazio, utente) DO UPDATE SET ruolo = excluded.ruolo, esporta = excluded.esporta,
             condivide = excluded.condivide",
            params![spazio, utente, c.ruolo.as_str(), c.esporta, c.condivide],
        )?;
        let mut ins = tx.prepare("INSERT OR IGNORE INTO visibili (spazio, utente, chiave, ruolo) VALUES (?1, ?2, ?3, ?4)")?;
        for (id, ruolo) in &c.oggetti {
            ins.execute(params![spazio, utente, Chiave::Oggetto(*id).as_string(), ruolo.unwrap_or(c.ruolo).as_str()])?;
        }
        for name in &c.immagini {
            ins.execute(params![spazio, utente, Chiave::Immagine(name.clone()).as_string(), c.ruolo.as_str()])?;
        }
        Ok(())
    }

    /// The live bytes of the spaces owned by `owner` — the sum of the sizes of their
    /// non-tombstone files — which is what counts against their quota.
    fn usato(conn: &Connection, owner: Uuid) -> Result<u64> {
        let v: i64 = conn.query_row(
            "SELECT COALESCE(SUM(f.dimensione), 0) FROM file f JOIN spazi s ON f.spazio = s.id
             WHERE s.proprietario = ?1 AND f.eliminato = 0",
            [owner],
            |r| r.get(0),
        )?;
        Ok(to_u64(v))
    }

    /// The quota that applies to `user`: their personal one, if the administrator chose it,
    /// otherwise the server's default. Bytes, 0 = no limit.
    fn quota_di(&self, conn: &Connection, user: Uuid) -> Result<u64> {
        let own: Option<i64> = conn
            .query_row("SELECT byte FROM quote WHERE utente = ?1", [user], |r| r.get(0))
            .optional()?;
        Ok(own.map_or(self.limiti.quota, to_u64))
    }

    /// The quota the administrator chose for `user`, if any (`None`: the server's default
    /// applies). A personal quota of 0 means no limit.
    pub fn quota_personale(&self, user: Uuid) -> Result<Option<u64>> {
        let conn = self.lock();
        let own: Option<i64> = conn
            .query_row("SELECT byte FROM quote WHERE utente = ?1", [user], |r| r.get(0))
            .optional()?;
        Ok(own.map(to_u64))
    }

    /// Sets the quota of `user` (bytes, 0 = no limit); `None` removes the personal quota,
    /// restoring the server's default. Existing files are not touched: a space above the
    /// new quota can no longer grow, but can always shrink and delete. Errors come from
    /// the database.
    pub fn imposta_quota(&self, user: Uuid, byte: Option<u64>) -> Result<()> {
        let conn = self.lock();
        match byte {
            Some(b) => conn.execute(
                "INSERT INTO quote (utente, byte) VALUES (?1, ?2) ON CONFLICT(utente) DO UPDATE SET byte = excluded.byte",
                params![user, i64::try_from(b).unwrap_or(i64::MAX)],
            )?,
            None => conn.execute("DELETE FROM quote WHERE utente = ?1", [user])?,
        };
        Ok(())
    }

    /// The quota that applies to `user` and the live bytes they use (quota 0 = no limit),
    /// as `(quota, usato)`. Errors come from the database reads.
    pub fn occupazione(&self, user: Uuid) -> Result<(u64, u64)> {
        let conn = self.lock();
        Ok((self.quota_di(&conn, user)?, Self::usato(&conn, user)?))
    }

    // --- spazi -------------------------------------------------------------------------

    /// The overall status for `user`: the total sequence, their quota and usage, and their
    /// spaces (owned, member, or shared documents), each with role and permissions, plus
    /// the handovers that involve them. Errors come from the database reads.
    pub fn stato(&self, user: Uuid) -> Result<Stato> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT id, proprietario, seq, NULL, 1, 0 FROM spazi WHERE proprietario = ?1
             UNION ALL
             SELECT s.id, s.proprietario, s.seq, m.ruolo, m.esporta, 0 FROM membri m JOIN spazi s ON s.id = m.spazio
             WHERE m.utente = ?1 AND s.proprietario <> ?1
             UNION ALL
             SELECT s.id, s.proprietario, s.seq, 'documenti:' || c.ruolo, c.esporta, c.condivide FROM condivisi c JOIN spazi s ON s.id = c.spazio
             WHERE c.utente = ?1 AND s.proprietario <> ?1
               AND NOT EXISTS (SELECT 1 FROM membri m WHERE m.spazio = c.spazio AND m.utente = ?1)
             ORDER BY 1",
        )?;
        let spazi = stmt
            .query_map([user], |r| {
                let ruolo: Option<String> = r.get(3)?;
                let (documenti, ruolo) = match ruolo.as_deref().and_then(|x| x.strip_prefix("documenti:")) {
                    Some(x) => (true, Some(x.to_owned())),
                    None => (false, ruolo),
                };
                Ok(SpazioInfo {
                    id: r.get(0)?,
                    proprietario: r.get(1)?,
                    seq: to_u64(r.get(2)?),
                    ruolo: ruolo.as_deref().and_then(Ruolo::parse).unwrap_or(Ruolo::Proprietario),
                    documenti,
                    esporta: r.get::<_, i64>(4)? != 0,
                    condivide: r.get::<_, i64>(5)? != 0,
                    cessione: None,
                    cessioni_documenti: Vec::new(),
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut spazi = spazi;
        for sp in spazi.iter_mut() {
            if !sp.documenti {
                sp.cessione = Self::cessione_di(&conn, sp.id)?.filter(|c| c.da == user || c.a == user);
            }
            sp.cessioni_documenti = Self::cessioni_doc_di(&conn, sp.id)?.into_iter().filter(|c| c.da == user || c.a == user).collect();
        }
        let seq: i64 = conn.query_row("SELECT COALESCE((SELECT valore FROM stato WHERE nome = 'seq'), 0)", [], |r| r.get(0))?;
        Ok(Stato { seq: to_u64(seq), quota: self.quota_di(&conn, user)?, usato: Self::usato(&conn, user)?, spazi })
    }

    /// Creates a space with `user` as owner. Creating the same space again is harmless (it
    /// keeps its owner); if the id already belongs to another user, `SyncError::Vietato`
    /// is returned. Assigns a sequence number and notifies the watchers.
    pub fn crea_spazio(&self, user: Uuid, id: Uuid) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let owner: Option<Uuid> =
            tx.query_row("SELECT proprietario FROM spazi WHERE id = ?1", [id], |r| r.get(0)).optional()?;
        match owner {
            Some(o) if o == user => return Ok(()),
            Some(_) => return Err(SyncError::Vietato(cs_i18n::tr!("sync-spazio-esiste-gia-ed-altra"))),
            None => {}
        }
        let seq = Self::next_seq(&tx)?;
        tx.execute(
            "INSERT INTO spazi (id, proprietario, creato, seq) VALUES (?1, ?2, ?3, ?4)",
            params![id, user, now(), seq as i64],
        )?;
        tx.commit()?;
        drop(conn);
        self.notify(seq);
        Ok(())
    }

    /// Deletes a space with all its files and shares — only the owner may. Runs in one
    /// transaction, garbage-collects the orphaned blobs afterwards and notifies the
    /// watchers with a new sequence number.
    pub fn elimina_spazio(&self, user: Uuid, id: Uuid) -> Result<()> {
        let mut conn = self.lock();
        if Self::require(&conn, user, id)? != Ruolo::Proprietario {
            return Err(SyncError::Vietato(cs_i18n::tr!("sync-solo-proprietario-elimina-spazio")));
        }
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let hashes = Self::drop_space(&tx, id)?;
        let seq = Self::next_seq(&tx)?;
        tx.commit()?;
        self.gc(&conn, hashes)?;
        drop(conn);
        self.notify(seq);
        Ok(())
    }

    /// Removes every row of a space (files, members, shares, visible documents, handovers
    /// and the space itself) inside the caller's transaction, returning the distinct
    /// content hashes to garbage-collect once it commits. Also used when deleting a user.
    fn drop_space(tx: &Connection, id: Uuid) -> Result<Vec<String>> {
        let hashes: Vec<String> = tx
            .prepare("SELECT DISTINCT impronta FROM file WHERE spazio = ?1 AND impronta IS NOT NULL")?
            .query_map([id], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        tx.execute("DELETE FROM file WHERE spazio = ?1", [id])?;
        tx.execute("DELETE FROM membri WHERE spazio = ?1", [id])?;
        tx.execute("DELETE FROM condivisi WHERE spazio = ?1", [id])?;
        tx.execute("DELETE FROM visibili WHERE spazio = ?1", [id])?;
        tx.execute("DELETE FROM cessioni WHERE spazio = ?1", [id])?;
        tx.execute("DELETE FROM cessioni_doc WHERE spazio = ?1", [id])?;
        tx.execute("DELETE FROM spazi WHERE id = ?1", [id])?;
        Ok(hashes)
    }

    // --- membri ------------------------------------------------------------------------

    /// The members of a space with their roles: the owner first, then the others in id order. A holder of only shared
    /// documents sees just the owner and themselves (with their shared-documents export
    /// flag); anyone else sees the full member list. Requires access to the space.
    pub fn membri(&self, user: Uuid, spazio: Uuid) -> Result<Vec<Membro>> {
        let conn = self.lock();
        let accesso = Self::require_accesso(&conn, user, spazio)?;
        let owner: Uuid = conn.query_row("SELECT proprietario FROM spazi WHERE id = ?1", [spazio], |r| r.get(0))?;
        let mut out = vec![Membro { utente: owner, ruolo: Ruolo::Proprietario, esporta: true }];
        if accesso.documenti {
            // Chi ha solo dei documenti vede il proprietario e sé stesso.
            let esporta: bool = conn
                .query_row("SELECT esporta FROM condivisi WHERE spazio = ?1 AND utente = ?2", params![spazio, user], |r| r.get(0))
                .optional()?
                .unwrap_or(false);
            out.push(Membro { utente: user, ruolo: accesso.ruolo, esporta });
            return Ok(out);
        }
        let mut stmt = conn.prepare("SELECT utente, ruolo, esporta FROM membri WHERE spazio = ?1 ORDER BY utente")?;
        for row in stmt.query_map([spazio], |r| Ok((r.get::<_, Uuid>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?)))? {
            let (utente, ruolo, esporta) = row?;
            if let Some(ruolo) = Ruolo::parse(&ruolo) {
                out.push(Membro { utente, ruolo, esporta });
            }
        }
        Ok(out)
    }

    /// The people who hold only shared documents of the space (phase 10.8b), with their
    /// role and export flag, in id order. Someone who themselves holds only documents gets
    /// an empty list. Requires access to the space.
    pub fn condivisi(&self, user: Uuid, spazio: Uuid) -> Result<Vec<Membro>> {
        let conn = self.lock();
        if Self::require_accesso(&conn, user, spazio)?.documenti {
            return Ok(Vec::new());
        }
        let mut stmt = conn.prepare("SELECT utente, ruolo, esporta FROM condivisi WHERE spazio = ?1 ORDER BY utente")?;
        let rows = stmt.query_map([spazio], |r| Ok((r.get::<_, Uuid>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?)))?;
        let mut out = Vec::new();
        for row in rows {
            let (utente, ruolo, esporta) = row?;
            if let Some(ruolo) = Ruolo::parse(&ruolo) {
                out.push(Membro { utente, ruolo, esporta });
            }
        }
        Ok(out)
    }

    /// Adds a member or changes their role — only the owner may, and `Ruolo::Proprietario`
    /// or the owner themself can never be assigned. An existing member's export flag is
    /// kept. Notifies the watchers with a new sequence number.
    pub fn imposta_membro(&self, user: Uuid, spazio: Uuid, altro: Uuid, ruolo: Ruolo) -> Result<()> {
        self.imposta_membro_con(user, spazio, altro, ruolo, None)
    }

    /// Like [`imposta_membro`](Self::imposta_membro), with the permission to export, copy
    /// and duplicate made explicit: `Some` sets the flag (for a new member the default is
    /// `false`), `None` keeps whatever the member already had. Notifies the watchers.
    pub fn imposta_membro_con(&self, user: Uuid, spazio: Uuid, altro: Uuid, ruolo: Ruolo, esporta: Option<bool>) -> Result<()> {
        let conn = self.lock();
        if Self::require(&conn, user, spazio)? != Ruolo::Proprietario {
            return Err(SyncError::Vietato(cs_i18n::tr!("sync-solo-proprietario-sceglie-chi-entra")));
        }
        if ruolo == Ruolo::Proprietario || altro == user {
            return Err(SyncError::Rifiutato(cs_i18n::tr!("sync-proprietario-non-cambia-cosi")));
        }
        conn.execute(
            "INSERT INTO membri (spazio, utente, ruolo, esporta) VALUES (?1, ?2, ?3, COALESCE(?4, 0))
             ON CONFLICT(spazio, utente) DO UPDATE SET ruolo = excluded.ruolo,
             esporta = COALESCE(?4, membri.esporta)",
            params![spazio, altro, ruolo.as_str(), esporta],
        )?;
        let seq = Self::next_seq(&conn)?;
        drop(conn);
        self.notify(seq);
        Ok(())
    }

    /// Removes a member: the owner removes anyone, a member removes themselves (leaving the
    /// space). Their shared-documents state, visible entries and pending handovers (as
    /// recipient) are cleaned too, so their documents do not outlive the membership.
    /// Notifies the watchers.
    pub fn togli_membro(&self, user: Uuid, spazio: Uuid, altro: Uuid) -> Result<()> {
        let conn = self.lock();
        let ruolo = Self::require(&conn, user, spazio)?;
        if ruolo != Ruolo::Proprietario && altro != user {
            return Err(SyncError::Vietato(cs_i18n::tr!("sync-solo-proprietario-toglie-altri")));
        }
        conn.execute("DELETE FROM membri WHERE spazio = ?1 AND utente = ?2", params![spazio, altro])?;
        conn.execute("DELETE FROM cessioni WHERE spazio = ?1 AND a = ?2", params![spazio, altro])?;
        // Anche i documenti che aveva ricevuti prima di diventare membro (30 novembre 2026):
        // senza, `accesso` passava a `condivisi` e gli lasciava i documenti.
        conn.execute("DELETE FROM condivisi WHERE spazio = ?1 AND utente = ?2", params![spazio, altro])?;
        conn.execute("DELETE FROM visibili WHERE spazio = ?1 AND utente = ?2", params![spazio, altro])?;
        conn.execute("DELETE FROM cessioni_doc WHERE spazio = ?1 AND a = ?2", params![spazio, altro])?;
        let seq = Self::next_seq(&conn)?;
        drop(conn);
        self.notify(seq);
        Ok(())
    }

    // --- cedere lo spazio (29 novembre 2026) ---------------------------------------------

    /// The pending handover offer for a space, if any (a space has at most one).
    fn cessione_di(conn: &Connection, spazio: Uuid) -> Result<Option<Cessione>> {
        Ok(conn
            .query_row("SELECT da, a, resta, quando FROM cessioni WHERE spazio = ?1", [spazio], |r| {
                Ok(Cessione { da: r.get(0)?, a: r.get(1)?, resta: r.get(2)?, quando: r.get(3)? })
            })
            .optional()?)
    }

    /// The owner offers the space to one of the members (who must already see it all,
    /// since they hold the key). `resta` must be `editor`, `commentatore`, `lettore` or
    /// `esce`, and the recipient must be a member other than the owner; a new offer
    /// replaces the previous one. Notifies the watchers.
    pub fn offri_cessione(&self, user: Uuid, spazio: Uuid, a: Uuid, resta: &str) -> Result<()> {
        let conn = self.lock();
        if Self::require(&conn, user, spazio)? != Ruolo::Proprietario {
            return Err(SyncError::Vietato(cs_i18n::tr!("sync-solo-proprietario-cede")));
        }
        if !matches!(resta, "editor" | "commentatore" | "lettore" | "esce") || a == user {
            return Err(SyncError::Rifiutato(cs_i18n::tr!("sync-cessione-non-valida")));
        }
        let member: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM membri WHERE spazio = ?1 AND utente = ?2)",
            params![spazio, a],
            |r| r.get(0),
        )?;
        if !member {
            return Err(SyncError::Rifiutato(cs_i18n::tr!("sync-cessione-solo-membri")));
        }
        conn.execute(
            "INSERT INTO cessioni (spazio, da, a, resta, quando) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(spazio) DO UPDATE SET da = excluded.da, a = excluded.a, resta = excluded.resta, quando = excluded.quando",
            params![spazio, user, a, resta, now()],
        )?;
        let seq = Self::next_seq(&conn)?;
        drop(conn);
        self.notify(seq);
        Ok(())
    }

    /// The owner withdraws the offer, or the recipient refuses it (either party of the
    /// pending offer may call this). With no pending offer, returns `Ok(())` without doing
    /// anything. Notifies the watchers.
    pub fn annulla_cessione(&self, user: Uuid, spazio: Uuid) -> Result<()> {
        let conn = self.lock();
        Self::require(&conn, user, spazio)?;
        let Some(c) = Self::cessione_di(&conn, spazio)? else { return Ok(()) };
        if c.da != user && c.a != user {
            return Err(SyncError::Vietato(cs_i18n::tr!("sync-solo-proprietario-cede")));
        }
        conn.execute("DELETE FROM cessioni WHERE spazio = ?1", [spazio])?;
        let seq = Self::next_seq(&conn)?;
        drop(conn);
        self.notify(seq);
        Ok(())
    }

    /// The recipient accepts the offer: they become the owner (the space starts counting
    /// toward their quota, checked first) and whoever handed it over keeps the chosen role
    /// or leaves (`esce`). Errors: `NonTrovato` when there is no offer for them,
    /// `Quota` when their quota would be exceeded. Returns the accepted offer and notifies
    /// the watchers.
    pub fn accetta_cessione(&self, user: Uuid, spazio: Uuid) -> Result<Cessione> {
        let mut conn = self.lock();
        Self::require(&conn, user, spazio)?;
        let owner: Uuid = conn.query_row("SELECT proprietario FROM spazi WHERE id = ?1", [spazio], |r| r.get(0))?;
        let c = Self::cessione_di(&conn, spazio)?
            .filter(|c| c.a == user && c.da == owner)
            .ok_or_else(|| SyncError::NonTrovato(cs_i18n::tr!("sync-cessione-nessuna")))?;
        let quota = self.quota_di(&conn, user)?;
        if quota > 0 {
            let size: i64 = conn.query_row(
                "SELECT COALESCE(SUM(dimensione), 0) FROM file WHERE spazio = ?1 AND eliminato = 0",
                [spazio],
                |r| r.get(0),
            )?;
            let usato = Self::usato(&conn, user)?;
            if usato + to_u64(size) > quota {
                return Err(SyncError::Quota { usato, quota });
            }
        }
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("UPDATE spazi SET proprietario = ?2 WHERE id = ?1", params![spazio, user])?;
        tx.execute("DELETE FROM membri WHERE spazio = ?1 AND utente = ?2", params![spazio, user])?;
        tx.execute("DELETE FROM condivisi WHERE spazio = ?1 AND utente = ?2", params![spazio, user])?;
        tx.execute("DELETE FROM visibili WHERE spazio = ?1 AND utente = ?2", params![spazio, user])?;
        if c.resta != "esce" {
            tx.execute(
                "INSERT INTO membri (spazio, utente, ruolo, esporta) VALUES (?1, ?2, ?3, 1)
                 ON CONFLICT(spazio, utente) DO UPDATE SET ruolo = excluded.ruolo, esporta = 1",
                params![spazio, c.da, c.resta],
            )?;
        }
        tx.execute("DELETE FROM cessioni WHERE spazio = ?1", [spazio])?;
        let seq = Self::next_seq(&tx)?;
        tx.execute("UPDATE spazi SET seq = ?2 WHERE id = ?1", params![spazio, seq as i64])?;
        tx.commit()?;
        drop(conn);
        self.notify(seq);
        Ok(c)
    }

    // --- cedere un documento (29 novembre 2026) ------------------------------------------

    /// The document handover offers of a space, ordered by the time they were made (an
    /// object can have at most one).
    fn cessioni_doc_di(conn: &Connection, spazio: Uuid) -> Result<Vec<CessioneDoc>> {
        let mut stmt = conn.prepare("SELECT oggetto, da, a, resta, quando, spazio_nuovo FROM cessioni_doc WHERE spazio = ?1 ORDER BY quando")?;
        let rows = stmt.query_map([spazio], |r| {
            Ok(CessioneDoc { oggetto: r.get(0)?, da: r.get(1)?, a: r.get(2)?, resta: r.get(3)?, quando: r.get(4)?, spazio_nuovo: r.get(5)? })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// The owner offers a document to a person with whom it is already shared. `resta` must
    /// be `editor`, `commentatore` or `lettore` and the recipient a current holder of
    /// shared documents; a new offer replaces the previous one for the same document.
    /// Notifies the watchers.
    pub fn offri_cessione_doc(&self, user: Uuid, spazio: Uuid, oggetto: Uuid, a: Uuid, resta: &str) -> Result<()> {
        let conn = self.lock();
        if Self::require(&conn, user, spazio)? != Ruolo::Proprietario {
            return Err(SyncError::Vietato(cs_i18n::tr!("sync-solo-proprietario-cede")));
        }
        if !matches!(resta, "editor" | "commentatore" | "lettore") || a == user {
            return Err(SyncError::Rifiutato(cs_i18n::tr!("sync-cessione-non-valida")));
        }
        let shared: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM condivisi WHERE spazio = ?1 AND utente = ?2)",
            params![spazio, a],
            |r| r.get(0),
        )?;
        if !shared {
            return Err(SyncError::Rifiutato(cs_i18n::tr!("sync-cessione-doc-solo-condivisi")));
        }
        conn.execute(
            "INSERT INTO cessioni_doc (spazio, oggetto, da, a, resta, quando) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(spazio, oggetto) DO UPDATE SET da = excluded.da, a = excluded.a, resta = excluded.resta,
               quando = excluded.quando, spazio_nuovo = NULL",
            params![spazio, oggetto, user, a, resta, now()],
        )?;
        let seq = Self::next_seq(&conn)?;
        drop(conn);
        self.notify(seq);
        Ok(())
    }

    /// Withdraws a document handover — by the owner (also after the handover itself, to
    /// close the entry) or by the recipient (before accepting). With no such offer, returns
    /// `Ok(())`. Notifies the watchers.
    pub fn annulla_cessione_doc(&self, user: Uuid, spazio: Uuid, oggetto: Uuid) -> Result<()> {
        let conn = self.lock();
        let Some(c) = Self::cessioni_doc_di(&conn, spazio)?.into_iter().find(|c| c.oggetto == oggetto) else { return Ok(()) };
        if c.da != user && !(c.a == user && c.spazio_nuovo.is_none()) {
            return Err(SyncError::Vietato(cs_i18n::tr!("sync-solo-proprietario-cede")));
        }
        conn.execute("DELETE FROM cessioni_doc WHERE spazio = ?1 AND oggetto = ?2", params![spazio, oggetto])?;
        let seq = Self::next_seq(&conn)?;
        drop(conn);
        self.notify(seq);
        Ok(())
    }

    /// The recipient has brought the document into their own space `nuovo` and records it:
    /// `nuovo` must be a space they own (and not the same space). The offer's `spazio_nuovo`
    /// is set so the owner, in their round, removes the document from their space. Returns
    /// the accepted offer and notifies the watchers.
    pub fn accetta_cessione_doc(&self, user: Uuid, spazio: Uuid, oggetto: Uuid, nuovo: Uuid) -> Result<CessioneDoc> {
        let conn = self.lock();
        let c = Self::cessioni_doc_di(&conn, spazio)?
            .into_iter()
            .find(|c| c.oggetto == oggetto && c.a == user)
            .ok_or_else(|| SyncError::NonTrovato(cs_i18n::tr!("sync-cessione-nessuna")))?;
        if Self::require(&conn, user, nuovo)? != Ruolo::Proprietario || nuovo == spazio {
            return Err(SyncError::Rifiutato(cs_i18n::tr!("sync-cessione-non-valida")));
        }
        conn.execute("UPDATE cessioni_doc SET spazio_nuovo = ?3 WHERE spazio = ?1 AND oggetto = ?2", params![spazio, oggetto, nuovo])?;
        let seq = Self::next_seq(&conn)?;
        drop(conn);
        self.notify(seq);
        Ok(CessioneDoc { spazio_nuovo: Some(nuovo), ..c })
    }

    // --- file ----------------------------------------------------------------------------

    /// The space entries changed after the cursor `da`, at most `max` (clamped to
    /// 1..=10_000). When `da` is older than the kept tombstones (`orizzonte`), the client
    /// must restart from scratch (`ricomincia`). A holder of shared documents sees only
    /// what `Self::visibile` shows. When more entries exist, the returned `seq` is the
    /// last revision read (a continuation cursor).
    pub fn modifiche(&self, user: Uuid, spazio: Uuid, da: u64, max: usize) -> Result<Modifiche> {
        let conn = self.lock();
        let accesso = Self::require_accesso(&conn, user, spazio)?;
        let orizzonte: i64 = conn.query_row("SELECT orizzonte FROM spazi WHERE id = ?1", [spazio], |r| r.get(0))?;
        let orizzonte = to_u64(orizzonte);
        let ricomincia = da > 0 && da < orizzonte;
        let from = if ricomincia { 0 } else { da };
        let max = max.clamp(1, 10_000);
        // Con dei documenti condivisi: solo ciò che `visibile` lascia vedere.
        let mut stmt = conn.prepare(
            "SELECT chiave, rev, impronta, dimensione, eliminato, autore, quando FROM file
             WHERE spazio = ?1 AND rev > ?2
               AND (?4 = 0
                    OR chiave = ?5
                    OR chiave = ?7
                    OR ((chiave LIKE 'objects/%' OR chiave LIKE 'media/%')
                        AND (creatore = ?6
                             OR EXISTS (SELECT 1 FROM visibili v WHERE v.spazio = file.spazio AND v.utente = ?6 AND v.chiave = file.chiave)))
                    OR (chiave LIKE 'history/%'
                        AND EXISTS (SELECT 1 FROM visibili v WHERE v.spazio = file.spazio AND v.utente = ?6
                                    AND v.chiave = 'objects/' || substr(file.chiave, 9, 36) || '.json')))
             ORDER BY rev LIMIT ?3",
        )?;
        let mine = Chiave::Condivisione(user).as_string();
        let request = Chiave::Richiesta(user).as_string();
        let mut voci = stmt
            .query_map(params![spazio, from as i64, (max + 1) as i64, i64::from(accesso.documenti), mine, user, request], |r| {
                Ok(Voce {
                    chiave: r.get(0)?,
                    rev: to_u64(r.get(1)?),
                    impronta: r.get(2)?,
                    dimensione: to_u64(r.get(3)?),
                    eliminato: r.get::<_, i64>(4)? != 0,
                    autore: r.get(5)?,
                    quando: r.get(6)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let altre = voci.len() > max;
        voci.truncate(max);
        let seq = if altre {
            voci.last().map_or(from, |v| v.rev)
        } else {
            let s: i64 = conn.query_row("SELECT COALESCE((SELECT valore FROM stato WHERE nome = 'seq'), 0)", [], |r| r.get(0))?;
            to_u64(s)
        };
        Ok(Modifiche { seq, orizzonte, ricomincia, altre, voci })
    }

    /// The current content of a file, with its revision and — when present — the signature
    /// and signer of the version. Returns `NonTrovato` when the file does not exist, is a
    /// tombstone (`eliminato`), has no content hash, or is not visible to a documents-only
    /// holder. Filesystem errors from reading the blob are returned.
    pub fn leggi(&self, user: Uuid, spazio: Uuid, chiave: &str) -> Result<VoceLetta> {
        let parsed = Chiave::parse(chiave)?;
        let chiave = parsed.as_string();
        let conn = self.lock();
        let accesso = Self::require_accesso(&conn, user, spazio)?;
        if accesso.documenti && !Self::visibile(&conn, user, spazio, &parsed)? {
            return Err(SyncError::NonTrovato(chiave));
        }
        /// The columns read: revision, hash, deleted, signature, signer.
        type Row = (i64, Option<String>, i64, Option<Vec<u8>>, Option<Uuid>);
        let row: Option<Row> = conn
            .query_row(
                "SELECT rev, impronta, eliminato, firma, firmatario FROM file WHERE spazio = ?1 AND chiave = ?2",
                params![spazio, chiave],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?;
        match row {
            Some((rev, Some(h), 0, firma, firmatario)) => {
                let dati = std::fs::read(self.blob_path(&h))?;
                Ok(VoceLetta { rev: to_u64(rev), dati, firma, firmatario })
            }
            _ => Err(SyncError::NonTrovato(chiave)),
        }
    }

    /// Writes a file (`dati`) or deletes it (`None`), provided `base` is its current
    /// revision (0 when the file does not exist). Enforces the space's role rules, the file
    /// size limit, the owner's quota and — for a share file — re-derives who sees what.
    /// Returns the new revision and sequence. See [`SyncStore::scrivi_firmato`] for the
    /// details of the version checks.
    pub fn scrivi(&self, user: Uuid, spazio: Uuid, chiave: &str, base: u64, dati: Option<&[u8]>) -> Result<Scritto> {
        self.scrivi_firmato(user, spazio, chiave, base, dati, None)
    }

    /// Like [`SyncStore::scrivi`], with the writer's signature: the apps verify it; the
    /// server keeps it with the version, under the name of whoever sent it. `firma` must be
    /// non-empty and at most [`MAX_FIRMA`] bytes. The role rules (including the
    /// shared-documents case via `Self::permesso_documenti`) apply on the metadata; a
    /// revision mismatch returns `Conflitto` with the current revision, a too-big file
    /// `TroppoGrande`, a quota overflow `Quota`. Rewriting the same content with a
    /// signature still updates the stored signature, so earlier unsigned versions can be
    /// signed in retrospect. Notifies the watchers.
    pub fn scrivi_firmato(&self, user: Uuid, spazio: Uuid, chiave: &str, base: u64, dati: Option<&[u8]>, firma: Option<&[u8]>) -> Result<Scritto> {
        if firma.is_some_and(|f| f.is_empty() || f.len() > MAX_FIRMA) {
            return Err(SyncError::Rifiutato(cs_i18n::tr!("sync-firma-non-valida")));
        }
        let parsed = Chiave::parse(chiave)?;
        let chiave = parsed.as_string();
        if let Some(d) = dati {
            if d.len() as u64 > self.limiti.max_file {
                return Err(SyncError::TroppoGrande(self.limiti.max_file));
            }
            verifica(spazio, &parsed, d)?;
        }
        let condivisione = match (&parsed, dati) {
            (Chiave::Condivisione(u), Some(d)) => Some(leggi_condivisione(*u, d)?),
            _ => None,
        };
        let mut conn = self.lock();
        let accesso = Self::require_accesso(&conn, user, spazio)?;
        let ruolo = accesso.ruolo;
        let current: Option<(i64, Option<String>, i64, i64, Uuid)> = conn
            .query_row(
                "SELECT rev, impronta, eliminato, dimensione, creatore FROM file WHERE spazio = ?1 AND chiave = ?2",
                params![spazio, chiave],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?;
        let (cur_rev, cur_hash, cur_deleted, cur_size, creator) = match &current {
            Some((rev, h, del, size, c)) => (to_u64(*rev), h.clone(), *del != 0, to_u64(*size), Some(*c)),
            None => (0, None, true, 0, None),
        };
        // I permessi, sui metadati.
        let live = current.is_some() && !cur_deleted;
        if accesso.documenti {
            Self::permesso_documenti(&conn, user, spazio, ruolo, &parsed, current.is_some(), live, creator, dati.is_some())?;
        } else {
        match ruolo {
            // I file di condivisione li scrive solo il proprietario.
            _ if matches!(parsed, Chiave::Condivisione(_)) && ruolo != Ruolo::Proprietario => {
                return Err(SyncError::Vietato(cs_i18n::tr!("sync-solo-proprietario-sceglie-chi-entra")))
            }
            // Le richieste le scrive chi ha dei documenti condivisi (sotto) e il proprietario
            // le elimina.
            _ if matches!(parsed, Chiave::Richiesta(_)) && ruolo != Ruolo::Proprietario => {
                return Err(SyncError::Vietato(cs_i18n::tr!("sync-documenti-condivisi-non-permesso")))
            }
            Ruolo::Proprietario => {}
            Ruolo::Editor if parsed != Chiave::Spazio && parsed != Chiave::Registro => {}
            Ruolo::Commentatore if matches!(parsed, Chiave::Oggetto(_)) && (!live || creator == Some(user)) => {}
            // Il registro lo aggiorna chiunque scrive (anche un commentatore, per i suoi
            // commenti); eliminarlo può solo il proprietario.
            Ruolo::Editor | Ruolo::Commentatore if parsed == Chiave::Registro && dati.is_some() => {}
            Ruolo::Lettore => return Err(SyncError::Vietato(cs_i18n::tr!("sync-lettore-non-modifica-spazio"))),
            _ => {
                return Err(SyncError::Vietato(match parsed {
                    Chiave::Spazio => cs_i18n::tr!("sync-solo-proprietario-cambia-space-json"),
                    _ => cs_i18n::tr!("sync-commentatore-scrivono-solo-commenti-proposte"),
                }))
            }
        }
        }
        if base != cur_rev {
            return Err(SyncError::Conflitto(cur_rev));
        }
        if dati.is_none() && !live {
            // Eliminare ciò che non c'è: niente da fare.
            return Ok(Scritto { rev: cur_rev, seq: self.seq() });
        }
        let new_hash = dati.map(|d| blake3::hash(d).to_hex().to_string());
        if live && new_hash.is_some() && new_hash == cur_hash {
            // Stesso contenuto: nessuna versione nuova. Ma chi la manda firmata se ne fa
            // carico: la firma (e chi l'ha mandata) si aggiornano, così il registro che l'app
            // scrive dopo («firmata da me») torna con ciò che il server ridà. Serve per le
            // versioni mandate senza firma prima che le firme ci fossero.
            if let Some(f) = firma {
                conn.execute(
                    "UPDATE file SET firma = ?3, firmatario = ?4 WHERE spazio = ?1 AND chiave = ?2",
                    params![spazio, chiave, f, user],
                )?;
            }
            return Ok(Scritto { rev: cur_rev, seq: self.seq() });
        }
        let size = dati.map_or(0, |d| d.len() as u64);
        if let Some(d) = dati {
            let owner: Uuid = conn.query_row("SELECT proprietario FROM spazi WHERE id = ?1", [spazio], |r| r.get(0))?;
            let quota = self.quota_di(&conn, owner)?;
            if quota > 0 {
                let usato = Self::usato(&conn, owner)?;
                let after = usato.saturating_sub(if live { cur_size } else { 0 }) + size;
                if after > quota && size > if live { cur_size } else { 0 } {
                    return Err(SyncError::Quota { usato, quota });
                }
            }
            self.write_blob(new_hash.as_deref().expect("impronta"), d)?;
        }
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let seq = Self::next_seq(&tx)?;
        let creatore = if live { creator.unwrap_or(user) } else { user };
        tx.execute(
            "INSERT INTO file (spazio, chiave, rev, impronta, dimensione, eliminato, autore, creatore, quando, firma, firmatario)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(spazio, chiave) DO UPDATE SET rev = excluded.rev, impronta = excluded.impronta,
               dimensione = excluded.dimensione, eliminato = excluded.eliminato, autore = excluded.autore,
               creatore = excluded.creatore, quando = excluded.quando, firma = excluded.firma,
               firmatario = excluded.firmatario",
            params![
                spazio,
                chiave,
                seq as i64,
                new_hash,
                size as i64,
                i64::from(dati.is_none()),
                user,
                creatore,
                now(),
                firma,
                firma.map(|_| user)
            ],
        )?;
        tx.execute("UPDATE spazi SET seq = ?2 WHERE id = ?1", params![spazio, seq as i64])?;
        if let Chiave::Condivisione(u) = parsed {
            Self::applica_condivisione(&tx, spazio, u, condivisione.as_ref())?;
        }
        tx.commit()?;
        if let Some(old) = cur_hash.filter(|h| Some(h) != new_hash.as_ref()) {
            self.gc(&conn, [old])?;
        }
        drop(conn);
        self.notify(seq);
        Ok(Scritto { rev: seq, seq })
    }

    /// What a holder of shared documents may write (phase 10.8b): as editor, the objects
    /// they see and new objects and images; as commenter, only new objects (comments) and
    /// their own; as reader, nothing. Anyone may delete their own share file (leaving the
    /// space) and their own requests, which can be written only with the permission to share.
    /// The per-document role decides for live objects. Returns
    /// `SyncError::Vietato` for anything else.
    #[allow(clippy::too_many_arguments)]
    fn permesso_documenti(
        conn: &Connection,
        user: Uuid,
        spazio: Uuid,
        ruolo: Ruolo,
        chiave: &Chiave,
        exists: bool,
        live: bool,
        creator: Option<Uuid>,
        writing: bool,
    ) -> Result<()> {
        let no = || Err(SyncError::Vietato(cs_i18n::tr!("sync-documenti-condivisi-non-permesso")));
        let mine = creator == Some(user);
        match chiave {
            Chiave::Condivisione(u) if *u == user && !writing => Ok(()),
            // Le proprie richieste di condivisione, con il permesso di condividere (anche da
            // lettore: chiede, non scrive i documenti).
            Chiave::Richiesta(u) if *u == user => {
                let condivide: bool = conn
                    .query_row("SELECT condivide FROM condivisi WHERE spazio = ?1 AND utente = ?2", params![spazio, user], |r| r.get::<_, i64>(0))
                    .optional()?
                    .is_some_and(|c| c != 0);
                if condivide || !writing { Ok(()) } else { no() }
            }
            _ if ruolo == Ruolo::Lettore => Err(SyncError::Vietato(cs_i18n::tr!("sync-lettore-non-modifica-spazio"))),
            // Un oggetto nuovo (mai esistito: niente da indovinare sotto un id altrui) o suo.
            Chiave::Oggetto(_) if !exists || mine => Ok(()),
            // Un oggetto che vede: lo scrive se su quel documento è editor (il ruolo può essere
            // diverso da un documento all'altro).
            Chiave::Oggetto(_) if live && Self::ruolo_visibile(conn, user, spazio, chiave)?.unwrap_or(ruolo) == Ruolo::Editor && Self::visibile(conn, user, spazio, chiave)? => Ok(()),
            Chiave::Immagine(_) if ruolo == Ruolo::Editor && writing && (!exists || mine) => Ok(()),
            _ => no(),
        }
    }

    /// Deletes the tombstones (`eliminato = 1`) older than `tombstone_giorni` days, as of
    /// `adesso` (unix seconds), and raises each space's `orizzonte` to the highest deleted
    /// revision, so older cursors are told to restart. Returns how many tombstones were
    /// deleted. Errors come from the transaction.
    pub fn pulisci_tombstone(&self, adesso: i64) -> Result<usize> {
        let limit = adesso - i64::from(self.limiti.tombstone_giorni) * 86_400;
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "UPDATE spazi SET orizzonte = MAX(orizzonte, (SELECT MAX(rev) FROM file
               WHERE file.spazio = spazi.id AND eliminato = 1 AND quando < ?1))
             WHERE EXISTS (SELECT 1 FROM file WHERE file.spazio = spazi.id AND eliminato = 1 AND quando < ?1)",
            [limit],
        )?;
        let n = tx.execute("DELETE FROM file WHERE eliminato = 1 AND quando < ?1", [limit])?;
        tx.commit()?;
        Ok(n)
    }

    // --- portachiavi e chiavi pubbliche ------------------------------------------------

    /// The saved keyring of `user` (a JSON the server does not open), with its revision,
    /// as a [`VoceLetta`]; `None` when there is none.
    pub fn portachiavi(&self, user: Uuid) -> Result<Option<VoceLetta>> {
        let conn = self.lock();
        Ok(conn
            .query_row("SELECT rev, dati FROM portachiavi WHERE utente = ?1", [user], |r| {
                Ok(VoceLetta { rev: to_u64(r.get(0)?), dati: r.get(1)?, ..Default::default() })
            })
            .optional()?)
    }

    /// Saves the keyring (a JSON object of encrypted keys the server does not open), if
    /// `base` is the current revision (0 when none). Rejects data larger than
    /// [`MAX_PORTACHIAVI`], non-object JSON, a revision mismatch (`Conflitto`) and — since
    /// a keyring is per person — the same keyring id or public key already saved under
    /// another account (`portachiavi_altrui`). Returns the new revision, used as the next
    /// `base`, and notifies the watchers.
    pub fn scrivi_portachiavi(&self, user: Uuid, base: u64, dati: &[u8]) -> Result<u64> {
        if dati.len() > MAX_PORTACHIAVI {
            return Err(SyncError::TroppoGrande(MAX_PORTACHIAVI as u64));
        }
        let Ok(v @ serde_json::Value::Object(_)) = serde_json::from_slice::<serde_json::Value>(dati) else {
            return Err(SyncError::Rifiutato(cs_i18n::tr!("sync-portachiavi-non-oggetto-json")));
        };
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Un portachiavi è di una persona sola: lo stesso (stesso id, o stessa chiave pubblica)
        // su un altro account vuol dire un'app che usa la configurazione di un'altra persona.
        let id_of = |v: &serde_json::Value| v["id"].as_str().map(str::to_owned);
        let pub_of = |v: &serde_json::Value| v["coppia"]["pubblica"].as_str().map(str::to_owned);
        let (mine_id, mine_pub) = (id_of(&v), pub_of(&v));
        {
            let mut stmt = tx.prepare("SELECT dati FROM portachiavi WHERE utente != ?1")?;
            let others = stmt.query_map([user], |r| r.get::<_, Vec<u8>>(0))?;
            for o in others {
                let Ok(o) = serde_json::from_slice::<serde_json::Value>(&o?) else { continue };
                let same_id = mine_id.is_some() && id_of(&o) == mine_id;
                let same_pub = mine_pub.is_some() && pub_of(&o) == mine_pub;
                if same_id || same_pub {
                    return Err(SyncError::Rifiutato(portachiavi_altrui()));
                }
            }
        }
        let cur: u64 = tx
            .query_row("SELECT rev FROM portachiavi WHERE utente = ?1", [user], |r| r.get::<_, i64>(0))
            .optional()?
            .map_or(0, to_u64);
        if cur != base {
            return Err(SyncError::Conflitto(cur));
        }
        let seq = Self::next_seq(&tx)?;
        tx.execute(
            "INSERT INTO portachiavi (utente, rev, dati, quando) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(utente) DO UPDATE SET rev = excluded.rev, dati = excluded.dati, quando = excluded.quando",
            params![user, seq as i64, dati, now()],
        )?;
        tx.commit()?;
        drop(conn);
        self.notify(seq);
        Ok(seq)
    }

    /// The published X-Wing public key of `user` (with its algorithm and publication time),
    /// or `None` when they have not published one.
    pub fn chiave_pubblica(&self, user: Uuid) -> Result<Option<ChiavePubblica>> {
        let conn = self.lock();
        Ok(conn
            .query_row("SELECT alg, chiave, quando FROM chiavi WHERE utente = ?1", [user], |r| {
                Ok(ChiavePubblica { alg: r.get(0)?, chiave: r.get(1)?, quando: r.get(2)? })
            })
            .optional()?)
    }

    /// Publishes (or replaces) the public key of `user` — for now, only X-Wing keys of
    /// [`XWING_PUBLIC_LEN`] bytes. A key already published by another account is rejected
    /// with `portachiavi_altrui`. Other errors come from the database.
    pub fn pubblica_chiave(&self, user: Uuid, alg: &str, chiave: &[u8]) -> Result<()> {
        if alg != "x-wing" || chiave.len() != XWING_PUBLIC_LEN {
            return Err(SyncError::Rifiutato(cs_i18n::tr!("sync-chiave-pubblica-non-valida-serve", XWING_PUBLIC_LEN = XWING_PUBLIC_LEN)));
        }
        let conn = self.lock();
        let taken: bool = conn
            .query_row("SELECT 1 FROM chiavi WHERE chiave = ?1 AND utente != ?2", params![chiave, user], |_| Ok(()))
            .optional()?
            .is_some();
        if taken {
            return Err(SyncError::Rifiutato(portachiavi_altrui()));
        }
        conn.execute(
            "INSERT INTO chiavi (utente, alg, chiave, quando) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(utente) DO UPDATE SET alg = excluded.alg, chiave = excluded.chiave, quando = excluded.quando",
            params![user, alg, chiave, now()],
        )?;
        Ok(())
    }

    /// The published signing public key of `user` (ML-DSA-65 + Ed25519), with its algorithm
    /// and publication time, or `None` when they have not published one.
    pub fn chiave_firma(&self, user: Uuid) -> Result<Option<ChiavePubblica>> {
        let conn = self.lock();
        Ok(conn
            .query_row("SELECT alg, chiave, quando FROM chiavi_firma WHERE utente = ?1", [user], |r| {
                Ok(ChiavePubblica { alg: r.get(0)?, chiave: r.get(1)?, quando: r.get(2)? })
            })
            .optional()?)
    }

    /// Publishes (or replaces) the signing public key of `user` — only keys of algorithm
    /// [`FIRMA_ALG`] and size [`FIRMA_PUBLIC_LEN`]. A key already published by another
    /// account is rejected with `portachiavi_altrui`.
    pub fn pubblica_chiave_firma(&self, user: Uuid, alg: &str, chiave: &[u8]) -> Result<()> {
        if alg != FIRMA_ALG || chiave.len() != FIRMA_PUBLIC_LEN {
            return Err(SyncError::Rifiutato(cs_i18n::tr!("sync-chiave-firma-non-valida-serve", FIRMA_ALG = FIRMA_ALG, FIRMA_PUBLIC_LEN = FIRMA_PUBLIC_LEN)));
        }
        let conn = self.lock();
        let taken: bool = conn
            .query_row("SELECT 1 FROM chiavi_firma WHERE chiave = ?1 AND utente != ?2", params![chiave, user], |_| Ok(()))
            .optional()?
            .is_some();
        if taken {
            return Err(SyncError::Rifiutato(portachiavi_altrui()));
        }
        conn.execute(
            "INSERT INTO chiavi_firma (utente, alg, chiave, quando) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(utente) DO UPDATE SET alg = excluded.alg, chiave = excluded.chiave, quando = excluded.quando",
            params![user, alg, chiave, now()],
        )?;
        Ok(())
    }

    /// Removes everything of a deleted account: its spaces (with their files), its
    /// memberships, the handovers where it was the recipient, its shared-documents state,
    /// its keyring and its public keys (encryption and signing), plus its personal quota.
    /// Runs in one transaction, garbage-collects the orphaned blobs and notifies the
    /// watchers. Returns `Ok(())` even when the account had nothing.
    pub fn elimina_utente(&self, user: Uuid) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let spazi: Vec<Uuid> = tx
            .prepare("SELECT id FROM spazi WHERE proprietario = ?1")?
            .query_map([user], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        let mut hashes = Vec::new();
        for s in spazi {
            hashes.extend(Self::drop_space(&tx, s)?);
        }
        tx.execute("DELETE FROM membri WHERE utente = ?1", [user])?;
        tx.execute("DELETE FROM cessioni WHERE a = ?1", [user])?;
        tx.execute("DELETE FROM cessioni_doc WHERE a = ?1", [user])?;
        tx.execute("DELETE FROM condivisi WHERE utente = ?1", [user])?;
        tx.execute("DELETE FROM visibili WHERE utente = ?1", [user])?;
        tx.execute("DELETE FROM portachiavi WHERE utente = ?1", [user])?;
        tx.execute("DELETE FROM chiavi WHERE utente = ?1", [user])?;
        tx.execute("DELETE FROM chiavi_firma WHERE utente = ?1", [user])?;
        tx.execute("DELETE FROM quote WHERE utente = ?1", [user])?;
        let seq = Self::next_seq(&tx)?;
        tx.commit()?;
        self.gc(&conn, hashes)?;
        drop(conn);
        self.notify(seq);
        Ok(())
    }
}
