//! The SQLite cache of Scrivistorie.
//!
//! Every row of this database is derived from the files on disk: it can be
//! deleted and rebuilt at any moment with [`Index::sync_all`]. When the schema
//! version of the cache does not match [`CACHE_VERSION`], the database is
//! emptied and rebuilt instead of being migrated.
//!
//! There is a single writer (the application service); the queries are `&self`
//! methods.
//!
//! In the workspace this crate sits between `cs-store` (the files) and the
//! interface needs (the tree, the search, the backlinks): it indexes objects,
//! blocks, field values, typed relations, comments and categories, and serves
//! them back. Clear-text spaces share the on-disk `cache.db`; each open
//! encrypted space gets its own in-memory database, so nothing of an encrypted
//! space is ever written to disk in clear text (phase 10.5). The key public
//! types are [`Index`] (the cache), [`ObjectInfo`]/[`TreeNode`] (the tree),
//! [`SearchHit`] (full-text search), [`CommentInfo`] (comment metadata),
//! [`Backlinks`] and the [`SyncReport`]/[`ObjectSync`] results of the
//! index/remove operations.

use std::collections::HashSet;
use std::path::Path;

use cs_model::{
    plain_text, Anchors, BlockHash, Object, Uuid, COMMENT_AUTHOR, COMMENT_BLOCK, COMMENT_FROM, COMMENT_OBJECT,
    COMMENT_PARENT, COMMENT_QUOTE, COMMENT_STATUS, COMMENT_TO, COMMENT_TYPE, REL_CHILDREN, STATUS_OPEN,
};
use cs_store::{FileHash, Store, StoreError};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::Serialize;

/// The version of the cache schema. Changing it forces a full rebuild.
pub const CACHE_VERSION: i64 = 8;

/// The tables of the cache, created by [`reset`].
const SCHEMA: &str = r#"
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE objects (
  id BLOB PRIMARY KEY, space BLOB NOT NULL, type TEXT NOT NULL, title TEXT NOT NULL,
  updated TEXT, updated_by BLOB, file_hash BLOB NOT NULL
);
CREATE INDEX objects_space ON objects (space);
-- Tutti i blocchi, voci di lista comprese. `top` è il blocco di primo livello che li contiene;
-- `hash` e `type` ci sono solo per i blocchi di primo livello.
CREATE TABLE blocks (
  object BLOB NOT NULL, id BLOB NOT NULL, top BLOB NOT NULL, pos INTEGER NOT NULL,
  type TEXT, hash BLOB, PRIMARY KEY (object, id)
);
CREATE INDEX blocks_id ON blocks (id);
-- `num` e `date` servono a ordinare e filtrare: il valore se è un numero, la data ISO
-- (`AAAA`, `AAAA-MM`, `AAAA-MM-GG`) se è una data.
CREATE TABLE field_values (
  object BLOB NOT NULL, field TEXT NOT NULL, value TEXT NOT NULL, num REAL, date TEXT,
  PRIMARY KEY (object, field)
);
-- Relazioni tipizzate, scritte dal lato proprietario (`src`).
CREATE TABLE relations (
  src BLOB NOT NULL, rel TEXT NOT NULL, dst BLOB NOT NULL, pos INTEGER NOT NULL,
  da TEXT, a TEXT,
  PRIMARY KEY (src, rel, pos)
);
CREATE INDEX relations_inverse ON relations (dst, rel);
-- Menzioni inline.
CREATE TABLE refs (src_object BLOB NOT NULL, src_block BLOB NOT NULL, dst BLOB NOT NULL, anchor TEXT NOT NULL);
CREATE INDEX refs_dst ON refs (dst);
CREATE INDEX refs_src ON refs (src_object);
-- Blocchi uniti: i riferimenti a `old` si risolvono su `new`.
CREATE TABLE block_aliases (old BLOB PRIMARY KEY, new BLOB NOT NULL);
-- Commenti (oggetti di tipo `commento`): l'ancoraggio al blocco vive solo nel file del
-- commento; qui la vista per blocco e per thread. I commenti non entrano in FTS né nell'albero.
CREATE TABLE comments (
  id BLOB PRIMARY KEY, space BLOB NOT NULL, block BLOB, parent BLOB,
  status TEXT NOT NULL, quote TEXT, from_pos INTEGER, to_pos INTEGER, author BLOB,
  -- L'oggetto che conteneva il blocco alla creazione: ritrova i commenti staccati.
  object BLOB
);
CREATE INDEX comments_object ON comments (object);
CREATE INDEX comments_block ON comments (block);
CREATE INDEX comments_space ON comments (space);
CREATE INDEX comments_parent ON comments (parent);
-- Categorie degli oggetti (non dei commenti), per i raggruppamenti. I tag sono personali e
-- non stanno qui (vedi cs_core::categories).
CREATE TABLE object_categories (object BLOB NOT NULL, space BLOB NOT NULL, category BLOB NOT NULL);
CREATE INDEX object_categories_category ON object_categories (category);
CREATE INDEX object_categories_object ON object_categories (object);
CREATE INDEX object_categories_space ON object_categories (space);
-- Righe di `fts` per oggetto: FTS5 non ha indici sulle colonne UNINDEXED, e cancellare per
-- `object` scorrerebbe tutta la tabella a ogni salvataggio.
CREATE TABLE search_rows (object BLOB NOT NULL, row INTEGER NOT NULL);
CREATE INDEX search_rows_object ON search_rows (object);
CREATE VIRTUAL TABLE fts USING fts5 (
  text, object UNINDEXED, block UNINDEXED, space UNINDEXED,
  tokenize = 'unicode61 remove_diacritics 2'
);
"#;

/// How much the types, fields and relations are used (see [`Index::usage`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Usage {
    /// How many objects per type.
    pub types: std::collections::HashMap<String, usize>,
    /// How many objects have each field, keyed by (type, field).
    #[serde(skip)]
    pub fields: std::collections::HashMap<(String, String), usize>,
    /// How many links per relation (`figli` for the tree).
    pub relations: std::collections::HashMap<String, usize>,
}

/// Errors of the cache.
///
/// Wraps either a [`rusqlite::Error`] (from the underlying SQLite access) or a
/// [`StoreError`] (from the file store, when reading the objects to index).
#[derive(Debug, thiserror::Error)]
pub enum IndexError {
    /// An error of SQLite.
    #[error("{}", cs_i18n::tr!("index-errore-sqlite", v0 = .0))]
    Sql(#[from] rusqlite::Error),
    /// An error of the file store.
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// The result type of the cache operations.
pub type Result<T> = std::result::Result<T, IndexError>;

/// The data of an object known to the cache.
///
/// A light projection of an [`Object`] into the `objects` table: the identity,
/// the space, the type, the title and the last update time. It is what the tree
/// and the listing queries return.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ObjectInfo {
    /// The id of the object.
    pub id: Uuid,
    /// The space the object belongs to.
    pub space: Uuid,
    /// The type key of the object (`serde`-renamed to "type" in JSON).
    #[serde(rename = "type")]
    pub type_key: String,
    /// The title of the object ([`Object::title`]).
    pub title: String,
    /// The `updated` field of the object, as stored.
    pub updated: Option<String>,
}

/// A node of the tree.
///
/// An [`ObjectInfo`] with the precomputed "has children" flag used by the tree
/// rendering.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TreeNode {
    /// The data of the object.
    #[serde(flatten)]
    pub info: ObjectInfo,
    /// Whether the object has children in the tree (`figli` relations).
    pub has_children: bool,
}

/// An inline mention of an object (or of one of its blocks).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Mention {
    /// The object that contains the mention.
    pub src_object: Uuid,
    /// The title of that object (for the display).
    pub src_title: String,
    /// The block that contains the mention.
    pub src_block: Uuid,
    /// The exact target: the object itself or one of its blocks.
    pub target: Uuid,
    /// The anchor text of the reference, as written.
    pub anchor: String,
}

/// A typed incoming relation: the inverse side, computed from the owner records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IncomingRelation {
    /// The object that owns the relation (the source of the link).
    pub src: Uuid,
    /// The title of that object (for the display).
    pub src_title: String,
    /// The relation name.
    pub rel: String,
}

/// A typed outgoing relation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OutgoingRelation {
    /// The relation name.
    pub rel: String,
    /// The target of the relation.
    pub dst: Uuid,
    /// The title of the target; `None` when the target does not exist (a broken
    /// reference).
    pub dst_title: Option<String>,
    /// The position of the target within the relation (file order).
    pub pos: i64,
}

/// Everything that points to an object.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Backlinks {
    /// The inline mentions of the object.
    pub mentions: Vec<Mention>,
    /// The typed incoming relations of the object.
    pub relations: Vec<IncomingRelation>,
}

/// A search result (one per object).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SearchHit {
    /// The object that matched.
    pub object: Uuid,
    /// The title of the object.
    pub title: String,
    /// The block where the text appears; `None` when the match is in the title
    /// or in an alias.
    pub block: Option<Uuid>,
    /// The alternative names of the object (the `alias` field), for the
    /// reference menu.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    /// The type of the object, to limit the choice to the allowed types
    /// (relations).
    #[serde(rename = "type")]
    pub type_key: String,
    /// The excerpt with the found words between `**`.
    pub snippet: String,
    /// In how many blocks of the text the words appear (one result per document).
    #[serde(default)]
    pub occorrenze: usize,
    /// The other places of the text where they appear, after the first (at most
    /// [`MAX_ESTRATTI`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub altri: Vec<SearchMatch>,
}

/// A place of the text where the searched words appear.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SearchMatch {
    /// The block that matches.
    pub block: Uuid,
    /// The excerpt of that block with the words between `**`.
    pub snippet: String,
}

/// How many extra excerpts per document.
pub const MAX_ESTRATTI: usize = 4;

/// A reference whose target does not exist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BrokenRef {
    /// The object that contains the reference.
    pub src_object: Uuid,
    /// The block that contains the reference.
    pub src_block: Uuid,
    /// The missing target.
    pub dst: Uuid,
    /// The anchor text of the reference.
    pub anchor: String,
}

/// The metadata of a comment (the text is in the object's file).
///
/// A projection of a `commento` object into the `comments` table, used for the
/// per-block and per-thread views; the body of the comment stays in the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommentInfo {
    /// The id of the comment.
    pub id: Uuid,
    /// The space the comment belongs to.
    pub space: Uuid,
    /// The block the comment is anchored to; `None` when the field is missing
    /// or not valid.
    pub block: Option<Uuid>,
    /// The comment it answers (thread), if any.
    pub parent: Option<Uuid>,
    /// The status of the comment (`aperto`, `risolto`, and for a proposal `accettato` or
    /// `rifiutato`).
    pub status: String,
    /// The quoted text the comment refers to, if any.
    pub quote: Option<String>,
    /// The commented text range, in Unicode code points (a reference counts 1).
    pub from: Option<i64>,
    /// The end of the commented text range (see `from`).
    pub to: Option<i64>,
    /// Who wrote the comment, when known.
    pub author: Option<Uuid>,
    /// The object that contained the block when the comment was written.
    pub object: Option<Uuid>,
    /// The block no longer exists (the commented text was deleted): the comment
    /// stays, "detached", and is still shown in the object.
    pub detached: bool,
}

/// The result of a synchronization between the files and the cache.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SyncReport {
    /// The objects indexed in this run (new or changed files).
    pub indexed: Vec<Uuid>,
    /// The objects removed from the cache in this run (gone files).
    pub removed: Vec<Uuid>,
    /// How many objects were already up to date.
    pub unchanged: usize,
    /// The files that could not be read, with the reason. They are removed from
    /// the cache.
    pub errors: Vec<(Uuid, String)>,
}

impl SyncReport {
    /// Merges another report into this one (indexed, removed, unchanged, errors).
    fn merge(&mut self, other: SyncReport) {
        self.indexed.extend(other.indexed);
        self.removed.extend(other.removed);
        self.unchanged += other.unchanged;
        self.errors.extend(other.errors);
    }
}

/// The result of synchronizing a single object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObjectSync {
    /// The object was (re)indexed.
    Indexed,
    /// The object was removed from the cache (its file is gone).
    Removed,
    /// The object was already up to date.
    Unchanged,
    /// The file could not be read; the object was removed from the cache.
    Error(String),
}

/// The cache: `cache.db` for the clear-text spaces and, for every open
/// encrypted space, an in-memory database (phase 10.5: nothing of an encrypted
/// space ends up on disk in clear text). The queries ask all the databases and
/// merge the results.
///
/// Invariant: `conn` (on disk) never holds rows of an encrypted space; every
/// query that spans spaces works over [`Index::all`], i.e. the on-disk cache
/// plus the in-memory caches of the open encrypted spaces.
pub struct Index {
    /// The on-disk cache shared by the clear-text spaces.
    conn: Connection,
    /// Encrypted-space origin → its in-memory cache.
    sealed: std::collections::BTreeMap<Uuid, Connection>,
}

/// Restricts `path` to the owner (0600), and likewise any existing SQLite `-wal`
/// and `-shm` files (new ones are created with the database's permissions). Done
/// at every open, also for files that already existed.
///
/// On non-Unix platforms this is a no-op. Failure to set the permissions is
/// ignored (the call never fails).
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

impl Index {
    /// Opens the cache on disk. Returns `true` when it was (re)created empty and
    /// must be populated with [`Index::sync_all`].
    ///
    /// Turns on WAL journaling, `secure_delete` (so removed rows are zeroed: an
    /// encrypted space leaves no traces in the file) and `synchronous = NORMAL`,
    /// and restricts the file (and its `-wal`/`-shm`) to 0600. Errors of the
    /// SQLite layer are returned as [`IndexError`].
    pub fn open(path: impl AsRef<Path>) -> Result<(Self, bool)> {
        let conn = Connection::open(path.as_ref())?;
        // La cache ha il testo degli spazi in chiaro (la ricerca): solo per il proprietario.
        restrict_db(path.as_ref());
        conn.pragma_update(None, "journal_mode", "WAL")?;
        // Le righe tolte si azzerano nel file (uno spazio appena cifrato non lascia tracce).
        conn.pragma_update(None, "secure_delete", "ON")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        Self::init(conn)
    }

    /// Opens the cache in memory, for tests.
    pub fn open_in_memory() -> Result<Self> {
        Ok(Self::init(Connection::open_in_memory()?)?.0)
    }

    /// Sets up a connection: resets the schema when the stored version is not the
    /// current one, and returns the index together with whether it was fresh.
    ///
    /// Reads the `version` row of the `meta` table; when it is missing or not
    /// [`CACHE_VERSION`], the schema is rebuilt from scratch ([`reset`]) and
    /// `fresh` is `true`.
    fn init(conn: Connection) -> Result<(Self, bool)> {
        let version: Option<i64> = conn
            .query_row("SELECT value FROM meta WHERE key = 'version'", [], |r| r.get::<_, String>(0))
            .optional()
            .unwrap_or(None)
            .and_then(|v| v.parse().ok());
        let fresh = version != Some(CACHE_VERSION);
        if fresh {
            reset(&conn)?;
        }
        Ok((Index { conn, sealed: Default::default() }, fresh))
    }

    // --- scrittura ---------------------------------------------------------

    /// Indexes an object, replacing all its previous rows. `sealed`: the origin
    /// space of the keys when the file is encrypted (see `StoredObject::sealed`);
    /// then the rows go into that space's in-memory cache, never on disk.
    ///
    /// The previous rows are dropped first ([`Index::remove_object`]), then all
    /// the object's rows are inserted in a single transaction
    /// ([`insert_rows`]). Returns the SQLite error when the transaction fails.
    pub fn index_object(&mut self, space: Uuid, object: &Object, file_hash: FileHash, sealed: Option<Uuid>) -> Result<()> {
        self.remove_object(object.id)?;
        let conn = match sealed {
            Some(origin) => self.sealed_conn(origin)?,
            None => &mut self.conn,
        };
        let tx = conn.transaction()?;
        insert_rows(&tx, space, object, file_hash)?;
        tx.commit()?;
        Ok(())
    }

    /// Removes an object from the cache, across all databases. Returns `false` if
    /// it was not there.
    ///
    /// Runs the deletion ([`delete_rows`]) on the on-disk cache and on every
    /// open in-memory cache, each in its own transaction, so all the object's
    /// rows (blocks, fields, relations, refs, comments, FTS) disappear.
    pub fn remove_object(&mut self, id: Uuid) -> Result<bool> {
        let mut existed = false;
        for conn in std::iter::once(&mut self.conn).chain(self.sealed.values_mut()) {
            let tx = conn.transaction()?;
            existed |= delete_rows(&tx, id)?;
            tx.commit()?;
        }
        Ok(existed)
    }

    // --- spazi cifrati ---------------------------------------------------------------

    /// The in-memory cache of an encrypted space (empty when it did not exist).
    ///
    /// Creates the in-memory database with a fresh schema the first time the
    /// origin space is seen; `expect` cannot fail because the entry was just
    /// inserted.
    fn sealed_conn(&mut self, origin: Uuid) -> Result<&mut Connection> {
        if let std::collections::btree_map::Entry::Vacant(e) = self.sealed.entry(origin) {
            let conn = Connection::open_in_memory()?;
            reset(&conn)?;
            e.insert(conn);
        }
        Ok(self.sealed.get_mut(&origin).expect("appena inserita"))
    }

    /// Opens the in-memory cache of an encrypted space, from a snapshot (the
    /// already-decrypted database bytes) when present and of the right version;
    /// otherwise empty. Afterwards it must be aligned to the files with
    /// [`Index::sync_space`] (fast: only changed files). Returns whether the snapshot
    /// was used.
    pub fn attach_sealed(&mut self, origin: Uuid, snapshot: Option<&[u8]>) -> Result<bool> {
        let mut conn = Connection::open_in_memory()?;
        let mut restored = false;
        if let Some(bytes) = snapshot {
            let ok = conn
                .deserialize_read_exact(rusqlite::MAIN_DB, bytes, bytes.len(), false)
                .is_ok()
                && conn
                    .query_row("SELECT value FROM meta WHERE key = 'version'", [], |r| r.get::<_, String>(0))
                    .ok()
                    .and_then(|v| v.parse::<i64>().ok())
                    == Some(CACHE_VERSION);
            if ok {
                restored = true;
            } else {
                conn = Connection::open_in_memory()?;
            }
        }
        if !restored {
            reset(&conn)?;
        }
        self.sealed.insert(origin, conn);
        Ok(restored)
    }

    /// The bytes of an encrypted space's in-memory cache, to encrypt and save.
    ///
    /// Serializes the database image; `None` when the space has no in-memory
    /// cache opened in this session.
    pub fn sealed_snapshot(&mut self, origin: Uuid) -> Result<Option<Vec<u8>>> {
        match self.sealed.get_mut(&origin) {
            Some(conn) => Ok(Some(conn.serialize(rusqlite::MAIN_DB)?.to_vec())),
            None => Ok(None),
        }
    }

    /// Closes an encrypted space's in-memory cache (at lock): the rows disappear.
    ///
    /// Returns `true` when an in-memory cache was actually present and removed.
    pub fn detach_sealed(&mut self, origin: Uuid) -> bool {
        self.sealed.remove(&origin).is_some()
    }

    /// Cleans `cache.db` of free pages and empties the WAL: after encrypting a
    /// space, its old clear-text rows must not remain in the file.
    pub fn scrub(&mut self) -> Result<()> {
        // FTS5 tiene le parole delle righe tolte nei suoi segmenti finché non li unisce:
        // `optimize` li riscrive senza, poi VACUUM ricopia il file senza le pagine libere.
        self.conn.execute_batch(
            "INSERT INTO fts(fts) VALUES('optimize'); PRAGMA wal_checkpoint(TRUNCATE); VACUUM; PRAGMA wal_checkpoint(TRUNCATE);",
        )?;
        Ok(())
    }

    /// The encrypted spaces that have an in-memory cache.
    pub fn sealed_spaces(&self) -> Vec<Uuid> {
        self.sealed.keys().copied().collect()
    }

    /// The ids of the objects of a space, across all databases.
    fn ids_in_space(&self, space: Uuid) -> Result<Vec<Uuid>> {
        self.concat(|q| {
            let mut stmt = q.conn.prepare("SELECT id FROM objects WHERE space = ?1")?;
            let rows = stmt.query_map([space], |r| r.get(0))?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })
    }

    /// Records that block `old` was absorbed by `new` (paragraph merging).
    ///
    /// Stored in `block_aliases` so that later references to `old` (e.g. in
    /// comments or mentions) resolve to `new`.
    pub fn add_block_alias(&mut self, old: Uuid, new: Uuid) -> Result<()> {
        self.conn
            .execute("INSERT OR REPLACE INTO block_aliases (old, new) VALUES (?1, ?2)", params![old, new])?;
        Ok(())
    }

    /// Aligns the cache to a space's files: indexes new or changed files (by
    /// comparing the file hash) and removes objects that no longer exist. An encrypted
    /// space that is locked is left alone.
    pub fn sync_space(&mut self, store: &Store, space: Uuid) -> Result<SyncReport> {
        let mut report = SyncReport::default();
        // Uno spazio cifrato bloccato non si legge: la cache resta com'è (senza le sue righe).
        if store.is_encrypted(space) && !store.is_unlocked(space) {
            return Ok(report);
        }
        let on_disk = store.list_objects(space)?;
        let on_disk_set: HashSet<Uuid> = on_disk.iter().copied().collect();

        for id in on_disk {
            let path = store.object_path(space, id);
            let bytes = match std::fs::read(&path) {
                Ok(b) => b,
                Err(e) => {
                    report.errors.push((id, e.to_string()));
                    self.remove_object(id)?;
                    continue;
                }
            };
            let hash = FileHash::of(&bytes);
            if self.file_hash(id)? == Some(hash) {
                report.unchanged += 1;
                continue;
            }
            match store.read_object(space, id) {
                Ok(stored) => {
                    self.index_object(space, &stored.object, stored.file_hash, stored.sealed)?;
                    report.indexed.push(id);
                }
                // Nel cestino, un oggetto di uno spazio cifrato bloccato: si lascia stare.
                Err(StoreError::Locked { .. }) => report.unchanged += 1,
                Err(e) => {
                    report.errors.push((id, e.to_string()));
                    self.remove_object(id)?;
                }
            }
        }

        for id in self.ids_in_space(space)? {
            if !on_disk_set.contains(&id) {
                self.remove_object(id)?;
                report.removed.push(id);
            }
        }
        Ok(report)
    }

    /// Aligns the cache to a single object file, for example after a watcher event.
    pub fn sync_object(&mut self, store: &Store, space: Uuid, id: Uuid) -> Result<ObjectSync> {
        let path = store.object_path(space, id);
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // Se nel frattempo l'oggetto è passato a un altro spazio (il cestino), il file
                // sparito è quello vecchio: la cache è già giusta.
                if self.space_of(id)? != Some(space) {
                    return Ok(ObjectSync::Unchanged);
                }
                return Ok(if self.remove_object(id)? { ObjectSync::Removed } else { ObjectSync::Unchanged });
            }
            Err(e) => return Ok(ObjectSync::Error(e.to_string())),
        };
        if self.file_hash(id)? == Some(FileHash::of(&bytes)) {
            return Ok(ObjectSync::Unchanged);
        }
        match store.read_object(space, id) {
            Ok(stored) => {
                self.index_object(space, &stored.object, stored.file_hash, stored.sealed)?;
                Ok(ObjectSync::Indexed)
            }
            Err(StoreError::Locked { .. }) => Ok(ObjectSync::Unchanged),
            Err(e) => {
                self.remove_object(id)?;
                Ok(ObjectSync::Error(e.to_string()))
            }
        }
    }

    /// Aligns the cache to all spaces, also removing gone spaces.
    pub fn sync_all(&mut self, store: &Store) -> Result<SyncReport> {
        let mut report = SyncReport::default();
        let spaces = store.list_spaces()?;
        for &space in &spaces {
            report.merge(self.sync_space(store, space)?);
        }
        let mut known: Vec<Uuid> = self.concat(|q| {
            let mut stmt = q.conn.prepare("SELECT DISTINCT space FROM objects")?;
            let rows = stmt.query_map([], |r| r.get(0))?;
            Ok(rows.collect::<std::result::Result<_, _>>()?)
        })?;
        known.sort();
        known.dedup();
        for space in known.into_iter().filter(|s| !spaces.contains(s)) {
            for id in self.ids_in_space(space)? {
                self.remove_object(id)?;
                report.removed.push(id);
            }
        }
        Ok(report)
    }

    // --- lettura: su tutti i database, risultati uniti -------------------------

    /// The on-disk cache and the in-memory caches of the open encrypted spaces.
    fn all(&self) -> impl Iterator<Item = Q<'_>> {
        std::iter::once(&self.conn).chain(self.sealed.values()).map(|conn| Q { conn })
    }

    /// Runs `f` on each database, returning the first `Some` value found.
    ///
    /// Used by the lookups that produce at most one row: the databases are
    /// visited in order (disk first) and the first match wins; an error stops
    /// the iteration.
    fn first<T>(&self, f: impl Fn(&Q<'_>) -> Result<Option<T>>) -> Result<Option<T>> {
        for q in self.all() {
            if let Some(v) = f(&q)? {
                return Ok(Some(v));
            }
        }
        Ok(None)
    }

    /// Runs `f` on each database and concatenates all the results.
    ///
    /// The results are joined in visit order (disk first): each database's part is
    /// sorted by its SQL `ORDER BY`, the whole is not, and the callers that need it
    /// sort again.
    fn concat<T>(&self, f: impl Fn(&Q<'_>) -> Result<Vec<T>>) -> Result<Vec<T>> {
        let mut out = Vec::new();
        for q in self.all() {
            out.extend(f(&q)?);
        }
        Ok(out)
    }

    /// The hash of the file the object was indexed from.
    ///
    /// Used to skip re-indexing when the file is unchanged. `None` when the
    /// object is not in any database.
    pub fn file_hash(&self, id: Uuid) -> Result<Option<FileHash>> {
        self.first(|q| q.file_hash(id))
    }

    /// The cached data of an object, if indexed.
    pub fn object(&self, id: Uuid) -> Result<Option<ObjectInfo>> {
        self.first(|q| q.object(id))
    }

    /// The categories of a space's objects: (category, object).
    pub fn categories_in_space(&self, space: Uuid) -> Result<Vec<(Uuid, Uuid)>> {
        self.concat(|q| q.categories_in_space(space))
    }

    /// All the objects of a space, ordered by type and title.
    pub fn objects_in_space(&self, space: Uuid) -> Result<Vec<ObjectInfo>> {
        let mut v = self.concat(|q| q.objects_in_space(space))?;
        if !self.sealed.is_empty() {
            v.sort_by(|a, b| (&a.type_key, a.title.to_lowercase(), a.id).cmp(&(&b.type_key, b.title.to_lowercase(), b.id)));
        }
        Ok(v)
    }

    /// The field values of a space's objects (of one type, if given): (object,
    /// field, value as in the file).
    pub fn field_values_in_space(&self, space: Uuid, type_key: Option<&str>) -> Result<Vec<(Uuid, String, serde_json::Value)>> {
        self.concat(|q| q.field_values_in_space(space, type_key))
    }

    /// The object that contains a block.
    pub fn block_object(&self, block: Uuid) -> Result<Option<Uuid>> {
        self.first(|q| q.block_object(block))
    }

    /// The metadata of a comment.
    pub fn comment_info(&self, id: Uuid) -> Result<Option<CommentInfo>> {
        self.first(|q| q.comment_info(id))
    }

    /// The comments anchored to a block, in document order.
    pub fn comments_for_block(&self, block: Uuid) -> Result<Vec<CommentInfo>> {
        self.concat(|q| q.comments_for_block(block))
    }

    /// All the comments of an object (see `Q::comments_for_object`).
    pub fn comments_for_object(&self, space: Uuid, object: Uuid) -> Result<Vec<CommentInfo>> {
        self.concat(|q| q.comments_for_object(space, object))
    }

    /// The comments that reply to `parent`.
    pub fn comment_children(&self, space: Uuid, parent: Uuid) -> Result<Vec<Uuid>> {
        self.concat(|q| q.comment_children(space, parent))
    }

    /// Resolves an id that may be an object, a block, or an absorbed block.
    pub fn resolve(&self, id: Uuid) -> Result<Option<(Uuid, Option<Uuid>)>> {
        self.first(|q| q.resolve(id))
    }

    /// The space that contains an object.
    pub fn space_of(&self, id: Uuid) -> Result<Option<Uuid>> {
        self.first(|q| q.space_of(id))
    }

    /// Children of a tree node, in order; with `parent = None` the space's roots.
    pub fn children(&self, space: Uuid, parent: Option<Uuid>) -> Result<Vec<TreeNode>> {
        let mut v = self.concat(|q| q.children(space, parent))?;
        if parent.is_none() && !self.sealed.is_empty() {
            v.sort_by_key(|n| n.info.id);
        }
        Ok(v)
    }

    /// An object as a tree node.
    pub fn node(&self, id: Uuid) -> Result<Option<TreeNode>> {
        self.first(|q| q.node(id))
    }

    /// Parent of an object in the tree, if it has one.
    pub fn parent_of(&self, id: Uuid) -> Result<Option<Uuid>> {
        self.first(|q| q.parent_of(id))
    }

    /// The objects with a `[[…]]` reference pointing exactly to `dst` (an object or a block).
    pub fn ref_sources(&self, dst: Uuid) -> Result<Vec<Uuid>> {
        let mut v = self.concat(|q| q.ref_sources(dst))?;
        v.sort();
        v.dedup();
        Ok(v)
    }

    /// Mentions and incoming relations.
    pub fn backlinks(&self, target: Uuid) -> Result<Backlinks> {
        let mut out = Backlinks { mentions: Vec::new(), relations: Vec::new() };
        for q in self.all() {
            let b = q.backlinks(target)?;
            out.mentions.extend(b.mentions);
            out.relations.extend(b.relations);
        }
        Ok(out)
    }

    /// The typed relation names used in the space, in alphabetical order.
    pub fn relation_names(&self, space: Uuid) -> Result<Vec<String>> {
        let mut v = self.concat(|q| q.relation_names(space))?;
        v.sort();
        v.dedup();
        Ok(v)
    }

    /// How many objects use each type and field, and how many links each relation has.
    pub fn usage(&self, spaces: &[Uuid]) -> Result<Usage> {
        let mut u = Usage::default();
        for q in self.all() {
            let part = q.usage(spaces)?;
            for (k, n) in part.types {
                *u.types.entry(k).or_default() += n;
            }
            for (k, n) in part.fields {
                *u.fields.entry(k).or_default() += n;
            }
            for (k, n) in part.relations {
                *u.relations.entry(k).or_default() += n;
            }
        }
        Ok(u)
    }

    /// All the links starting from objects of the space.
    pub fn relations_in_space(&self, space: Uuid) -> Result<Vec<(Uuid, String, Uuid)>> {
        self.concat(|q| q.relations_in_space(space))
    }

    /// The links starting from an object or arriving at it.
    pub fn relations_of(&self, id: Uuid) -> Result<Vec<(Uuid, String, Uuid)>> {
        self.concat(|q| q.relations_of(id))
    }

    /// The objects that link `dst` with the relation `rel`.
    pub fn owners_of(&self, dst: Uuid, rel: &str) -> Result<Vec<Uuid>> {
        let mut v = self.concat(|q| q.owners_of(dst, rel))?;
        v.sort();
        Ok(v)
    }

    /// I legami `rel` verso `dst`, uno per legame: (proprietario, capi come stanno nel suo file),
    /// ordinati per proprietario e posizione.
    pub fn incoming(&self, dst: Uuid, rel: &str) -> Result<Vec<(Uuid, Anchors)>> {
        let mut v = self.concat(|q| q.incoming(dst, rel))?;
        v.sort_by_key(|(src, _)| *src); // stabile: la posizione resta quella del file
        Ok(v)
    }

    /// The outgoing relations of an object, in order.
    pub fn outgoing(&self, src: Uuid) -> Result<Vec<OutgoingRelation>> {
        self.concat(|q| q.outgoing(src))
    }

    /// The hashes of an object's top-level blocks, in order.
    pub fn block_hashes(&self, object: Uuid) -> Result<Vec<(Uuid, BlockHash)>> {
        self.concat(|q| q.block_hashes(object))
    }

    /// Full-text search in a space: one result per document (documents with many
    /// matches do not crowd out others), ordered by best match, with the count of
    /// occurrences and a few extra snippets.
    pub fn search(&self, space: Uuid, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
        let rows = self.concat(|q| q.search(space, query, 5000))?;
        let mut out: Vec<SearchHit> = Vec::new();
        let mut at: std::collections::HashMap<Uuid, usize> = std::collections::HashMap::new();
        for h in rows {
            match at.get(&h.object) {
                Some(&i) => {
                    let first = &mut out[i];
                    if let Some(b) = h.block {
                        first.occorrenze += 1;
                        if first.block.is_none() {
                            // Il primo era nel titolo: il primo punto del testo diventa questo.
                            first.block = Some(b);
                            first.snippet = h.snippet;
                        } else if first.altri.len() < MAX_ESTRATTI {
                            first.altri.push(SearchMatch { block: b, snippet: h.snippet });
                        }
                    }
                }
                None => {
                    at.insert(h.object, out.len());
                    let occorrenze = usize::from(h.block.is_some());
                    out.push(SearchHit { occorrenze, ..h });
                }
            }
        }
        out.truncate(limit);
        Ok(out)
    }

    /// Inline references whose target is neither an object nor a block, in any database.
    pub fn broken_refs(&self, space: Uuid) -> Result<Vec<BrokenRef>> {
        let v = self.concat(|q| q.broken_refs(space))?;
        if self.sealed.is_empty() {
            return Ok(v);
        }
        let mut out = Vec::with_capacity(v.len());
        for r in v {
            if self.resolve(r.dst)?.is_none() {
                out.push(r);
            }
        }
        Ok(out)
    }
}

/// The queries over a single cache database (the on-disk one or an in-memory
/// one).
///
/// Wraps one [`Connection`] so the read methods can be written once and run by
/// [`Index::first`] / [`Index::concat`] over every database. Nothing here knows
/// whether the connection is on disk or in memory.
struct Q<'a> {
    /// The database asked.
    conn: &'a Connection,
}

impl Q<'_> {
    // --- lettura -----------------------------------------------------------

    /// The hash of the file the object was indexed from (single database).
    fn file_hash(&self, id: Uuid) -> Result<Option<FileHash>> {
        let blob: Option<Vec<u8>> = self
            .conn
            .query_row("SELECT file_hash FROM objects WHERE id = ?1", [id], |r| r.get(0))
            .optional()?;
        Ok(blob.and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok()).map(FileHash))
    }

    /// The cached data of an object, if indexed (single database).
    fn object(&self, id: Uuid) -> Result<Option<ObjectInfo>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, space, type, title, updated FROM objects WHERE id = ?1",
                [id],
                object_info_row,
            )
            .optional()?)
    }

    /// The categories of a space's objects: (category, object) (single database).
    fn categories_in_space(&self, space: Uuid) -> Result<Vec<(Uuid, Uuid)>> {
        let mut stmt = self.conn.prepare_cached("SELECT category, object FROM object_categories WHERE space = ?1")?;
        let rows = stmt.query_map([space], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// The field values of a space's objects (of one type, if given), as JSON values.
    fn field_values_in_space(&self, space: Uuid, type_key: Option<&str>) -> Result<Vec<(Uuid, String, serde_json::Value)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT f.object, f.field, f.value FROM field_values f JOIN objects o ON o.id = f.object
             WHERE o.space = ?1 AND (?2 IS NULL OR o.type = ?2)",
        )?;
        let rows = stmt.query_map(params![space, type_key], |r| Ok((r.get::<_, Uuid>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
        let mut out = Vec::new();
        for row in rows {
            let (o, f, v) = row?;
            if let Ok(v) = serde_json::from_str(&v) {
                out.push((o, f, v));
            }
        }
        Ok(out)
    }

    /// All the objects of a space, ordered by type and title (single database).
    fn objects_in_space(&self, space: Uuid) -> Result<Vec<ObjectInfo>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, space, type, title, updated FROM objects WHERE space = ?1
             ORDER BY type, title COLLATE NOCASE, id",
        )?;
        let rows = stmt.query_map([space], object_info_row)?.collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// The object that contains a block (single database).
    fn block_object(&self, block: Uuid) -> Result<Option<Uuid>> {
        Ok(self
            .conn
            .query_row("SELECT object FROM blocks WHERE id = ?1 LIMIT 1", [block], |r| r.get(0))
            .optional()?)
    }

    /// The metadata of a comment (single database).
    fn comment_info(&self, id: Uuid) -> Result<Option<CommentInfo>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, space, block, parent, status, quote, from_pos, to_pos, author, object,
                        NOT EXISTS (SELECT 1 FROM blocks b WHERE b.id = comments.block)
                 FROM comments WHERE id = ?1",
                [id],
                comment_row,
            )
            .optional()?)
    }

    /// The comments anchored to a block, in document order (single database).
    fn comments_for_block(&self, block: Uuid) -> Result<Vec<CommentInfo>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, space, block, parent, status, quote, from_pos, to_pos, author, object, 0
             FROM comments WHERE block = ?1 ORDER BY from_pos IS NULL, from_pos, id",
        )?;
        let rows = stmt.query_map([block], comment_row)?.collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// All the comments of an object, grouped per block in document order; at the
    /// end the detached ones (their block is gone), found through the `object` field.
    fn comments_for_object(&self, space: Uuid, object: Uuid) -> Result<Vec<CommentInfo>> {
        let mut stmt = self.conn.prepare(
            "SELECT c.id, c.space, c.block, c.parent, c.status, c.quote, c.from_pos, c.to_pos, c.author,
                    c.object, b.id IS NULL AND c.block IS NOT NULL
             FROM comments c LEFT JOIN blocks b ON b.id = c.block AND b.object = ?2
             WHERE c.space = ?1
               AND (b.id IS NOT NULL
                    OR (c.object = ?2 AND NOT EXISTS (SELECT 1 FROM blocks x WHERE x.id = c.block)))
             ORDER BY b.pos IS NULL, b.pos, c.from_pos IS NULL, c.from_pos, c.id",
        )?;
        let rows =
            stmt.query_map(params![space, object], comment_row)?.collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// The comments that reply to `parent` (the thread's direct answers).
    fn comment_children(&self, space: Uuid, parent: Uuid) -> Result<Vec<Uuid>> {
        let mut stmt =
            self.conn.prepare("SELECT id FROM comments WHERE space = ?1 AND parent = ?2 ORDER BY id")?;
        let rows = stmt.query_map(params![space, parent], |r| r.get(0))?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Resolves an id that may be an object, a block, or an absorbed block:
    /// returns the object and, when the id was a block, the current block.
    fn resolve(&self, id: Uuid) -> Result<Option<(Uuid, Option<Uuid>)>> {
        if self.conn.query_row("SELECT 1 FROM objects WHERE id = ?1", [id], |_| Ok(())).optional()?.is_some()
        {
            return Ok(Some((id, None)));
        }
        let direct: Option<Uuid> = self
            .conn
            .query_row("SELECT object FROM blocks WHERE id = ?1 LIMIT 1", [id], |r| r.get(0))
            .optional()?;
        if let Some(object) = direct {
            return Ok(Some((object, Some(id))));
        }
        let aliased: Option<(Uuid, Uuid)> = self
            .conn
            .query_row(
                "SELECT b.object, a.new FROM block_aliases a JOIN blocks b ON b.id = a.new WHERE a.old = ?1 LIMIT 1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(aliased.map(|(object, block)| (object, Some(block))))
    }

    /// The space that contains an object (single database).
    fn space_of(&self, id: Uuid) -> Result<Option<Uuid>> {
        Ok(self.conn.query_row("SELECT space FROM objects WHERE id = ?1", [id], |r| r.get(0)).optional()?)
    }

    /// Children of a tree node, in order. With `parent = None` returns the space's
    /// roots: the objects that are nobody's children, in creation order.
    fn children(&self, space: Uuid, parent: Option<Uuid>) -> Result<Vec<TreeNode>> {
        let has_children =
            "EXISTS (SELECT 1 FROM relations c JOIN objects co ON co.id = c.dst WHERE c.src = o.id AND c.rel = ?2)";
        let rows = match parent {
            Some(parent) => {
                let sql = format!(
                    "SELECT o.id, o.space, o.type, o.title, o.updated, {has_children}
                     FROM relations r JOIN objects o ON o.id = r.dst
                     WHERE r.src = ?1 AND r.rel = ?2 AND o.space = ?3 AND o.type <> ?4
                     ORDER BY r.pos"
                );
                let mut stmt = self.conn.prepare(&sql)?;
                let rows = stmt.query_map(params![parent, REL_CHILDREN, space, COMMENT_TYPE], tree_node_row)?;
                rows.collect::<std::result::Result<Vec<_>, _>>()?
            }
            None => {
                let sql = format!(
                    "SELECT o.id, o.space, o.type, o.title, o.updated, {has_children}
                     FROM objects o
                     WHERE o.space = ?1 AND o.type <> ?3 AND NOT EXISTS (
                       SELECT 1 FROM relations r JOIN objects p ON p.id = r.src
                       WHERE r.dst = o.id AND r.rel = ?2 AND p.space = ?1)
                     ORDER BY o.id"
                );
                let mut stmt = self.conn.prepare(&sql)?;
                // I commenti non sono nell'albero: sono ancorati ai blocchi, non ai genitori.
                let rows = stmt.query_map(params![space, REL_CHILDREN, COMMENT_TYPE], tree_node_row)?;
                rows.collect::<std::result::Result<Vec<_>, _>>()?
            }
        };
        Ok(rows)
    }

    /// An object as a tree node (with whether it has children).
    fn node(&self, id: Uuid) -> Result<Option<TreeNode>> {
        Ok(self
            .conn
            .query_row(
                "SELECT o.id, o.space, o.type, o.title, o.updated,
                   EXISTS (SELECT 1 FROM relations c JOIN objects co ON co.id = c.dst WHERE c.src = o.id AND c.rel = ?2)
                 FROM objects o WHERE o.id = ?1",
                params![id, REL_CHILDREN],
                tree_node_row,
            )
            .optional()?)
    }

    /// Parent of an object in the tree, if it has one.
    fn parent_of(&self, id: Uuid) -> Result<Option<Uuid>> {
        Ok(self
            .conn
            .query_row(
                "SELECT src FROM relations WHERE dst = ?1 AND rel = ?2 ORDER BY src LIMIT 1",
                params![id, REL_CHILDREN],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// The objects with a direct `[[…]]` reference to `dst` (single database).
    fn ref_sources(&self, dst: Uuid) -> Result<Vec<Uuid>> {
        let mut stmt = self.conn.prepare("SELECT DISTINCT src_object FROM refs WHERE dst = ?1")?;
        let rows = stmt.query_map([dst], |r| r.get(0))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Mentions and incoming relations. Mentions include those pointing to a block
    /// of the object, even through an alias.
    fn backlinks(&self, target: Uuid) -> Result<Backlinks> {
        let mut stmt = self.conn.prepare(
            "SELECT r.src_object, COALESCE(s.title, ''), r.src_block, r.dst, r.anchor
             FROM refs r LEFT JOIN objects s ON s.id = r.src_object
             WHERE r.dst = ?1
                OR r.dst IN (SELECT id FROM blocks WHERE object = ?1)
                OR r.dst IN (SELECT a.old FROM block_aliases a JOIN blocks b ON b.id = a.new WHERE b.object = ?1)
             ORDER BY r.src_object, r.src_block",
        )?;
        let mentions = stmt
            .query_map([target], |r| {
                Ok(Mention {
                    src_object: r.get(0)?,
                    src_title: r.get(1)?,
                    src_block: r.get(2)?,
                    target: r.get(3)?,
                    anchor: r.get(4)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let mut stmt = self.conn.prepare(
            // Una riga per (oggetto, relazione): più legami con capi diversi non si ripetono.
            "SELECT DISTINCT r.src, COALESCE(s.title, ''), r.rel
             FROM relations r LEFT JOIN objects s ON s.id = r.src
             WHERE r.dst = ?1 ORDER BY r.rel, r.src",
        )?;
        let relations = stmt
            .query_map([target], |r| {
                Ok(IncomingRelation { src: r.get(0)?, src_title: r.get(1)?, rel: r.get(2)? })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(Backlinks { mentions, relations })
    }

    /// The typed relation names used in the space (the tree excluded), in alphabetical order.
    fn relation_names(&self, space: Uuid) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT r.rel FROM relations r JOIN objects o ON o.id = r.src
             WHERE o.space = ?1 AND r.rel <> ?2 ORDER BY r.rel",
        )?;
        let rows = stmt
            .query_map(rusqlite::params![space, cs_model::REL_CHILDREN], |r| r.get(0))?
            .collect::<std::result::Result<Vec<String>, _>>()?;
        Ok(rows)
    }

    /// How many objects use each type and each field (per type), and how many
    /// links each relation has, in the given spaces. Comments are left out of the types,
    /// not of the fields.
    fn usage(&self, spaces: &[Uuid]) -> Result<Usage> {
        let mut u = Usage::default();
        for space in spaces {
            let mut stmt = self.conn.prepare_cached(
                "SELECT type, COUNT(*) FROM objects WHERE space = ?1 AND type != 'commento' GROUP BY type",
            )?;
            for row in stmt.query_map([space], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize)))? {
                let (k, n) = row?;
                *u.types.entry(k).or_default() += n;
            }
            let mut stmt = self.conn.prepare_cached(
                "SELECT o.type, f.field, COUNT(*) FROM field_values f JOIN objects o ON o.id = f.object
                 WHERE o.space = ?1 GROUP BY o.type, f.field",
            )?;
            for row in stmt.query_map([space], |r| Ok(((r.get::<_, String>(0)?, r.get::<_, String>(1)?), r.get::<_, i64>(2)? as usize)))? {
                let (k, n) = row?;
                *u.fields.entry(k).or_default() += n;
            }
            let mut stmt = self.conn.prepare_cached(
                "SELECT r.rel, COUNT(*) FROM relations r JOIN objects o ON o.id = r.src
                 WHERE o.space = ?1 GROUP BY r.rel",
            )?;
            for row in stmt.query_map([space], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize)))? {
                let (k, n) = row?;
                *u.relations.entry(k).or_default() += n;
            }
        }
        Ok(u)
    }

    /// All the links starting from objects of the space: (owner, relation, target),
    /// in file order. Includes the tree (`figli`).
    fn relations_in_space(&self, space: Uuid) -> Result<Vec<(Uuid, String, Uuid)>> {
        let mut stmt = self.conn.prepare(
            "SELECT r.src, r.rel, r.dst FROM relations r JOIN objects s ON s.id = r.src
             WHERE s.space = ?1 ORDER BY r.src, r.rel, r.pos",
        )?;
        let rows = stmt
            .query_map([space], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// The links starting from an object or arriving at it: (owner, relation, target).
    fn relations_of(&self, id: Uuid) -> Result<Vec<(Uuid, String, Uuid)>> {
        let mut stmt = self.conn.prepare(
            "SELECT src, rel, dst FROM relations WHERE src = ?1
             UNION SELECT src, rel, dst FROM relations WHERE dst = ?1",
        )?;
        let rows = stmt
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// The objects that link `dst` with the relation `rel` (the link's owners).
    fn owners_of(&self, dst: Uuid, rel: &str) -> Result<Vec<Uuid>> {
        let mut stmt = self.conn.prepare("SELECT src FROM relations WHERE dst = ?1 AND rel = ?2 ORDER BY src")?;
        let rows = stmt.query_map(params![dst, rel], |r| r.get(0))?.collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// I legami `rel` verso `dst`: (proprietario, capi), per proprietario e posizione.
    fn incoming(&self, dst: Uuid, rel: &str) -> Result<Vec<(Uuid, Anchors)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT src, da, a FROM relations WHERE dst = ?1 AND rel = ?2 ORDER BY src, pos")?;
        let rows = stmt
            .query_map(params![dst, rel], |r| Ok((r.get(0)?, Anchors { da: r.get(1)?, a: r.get(2)? })))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// The outgoing relations of an object, in order (single database).
    fn outgoing(&self, src: Uuid) -> Result<Vec<OutgoingRelation>> {
        let mut stmt = self.conn.prepare(
            "SELECT r.rel, r.dst, d.title, r.pos FROM relations r LEFT JOIN objects d ON d.id = r.dst
             WHERE r.src = ?1 ORDER BY r.rel, r.pos",
        )?;
        let rows = stmt
            .query_map([src], |r| {
                Ok(OutgoingRelation { rel: r.get(0)?, dst: r.get(1)?, dst_title: r.get(2)?, pos: r.get(3)? })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// The hashes of an object's top-level blocks, in order (single database).
    fn block_hashes(&self, object: Uuid) -> Result<Vec<(Uuid, BlockHash)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, hash FROM blocks WHERE object = ?1 AND hash IS NOT NULL ORDER BY pos")?;
        let rows = stmt
            .query_map([object], |r| Ok((r.get::<_, Uuid>(0)?, r.get::<_, Vec<u8>>(1)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows
            .into_iter()
            .filter_map(|(id, h)| <[u8; 16]>::try_from(h.as_slice()).ok().map(|h| (id, BlockHash(h))))
            .collect())
    }

    /// Full-text search in one database. Each searched word also counts as a
    /// prefix; accents and case are ignored.
    fn search(&self, space: Uuid, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
        let Some(fts_query) = fts_query(query) else { return Ok(Vec::new()) };
        // FTS5 conserva gli id come testo: il titolo si rilegge da `objects` per ogni risultato.
        let mut stmt = self.conn.prepare(
            "SELECT f.object, f.block, snippet(fts, 0, '**', '**', '…', 12)
             FROM fts f WHERE fts MATCH ?1 AND f.space = ?2 ORDER BY rank LIMIT ?3",
        )?;
        let rows = stmt
            .query_map(params![fts_query, space.to_string(), limit as i64], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, String>(2)?))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut hits = Vec::with_capacity(rows.len());
        // Titolo, tipo e alias si leggono una volta per documento.
        let mut known: std::collections::HashMap<Uuid, (String, String, Vec<String>)> = std::collections::HashMap::new();
        for (object, block, snippet) in rows {
            let (Ok(object), block) =
                (Uuid::parse_str(&object), block.and_then(|b| Uuid::parse_str(&b).ok()))
            else {
                continue;
            };
            if let Some((title, type_key, aliases)) = known.get(&object) {
                let (title, type_key, aliases) = (title.clone(), type_key.clone(), aliases.clone());
                hits.push(SearchHit { object, title, block, snippet, aliases, type_key, occorrenze: 0, altri: Vec::new() });
                continue;
            }
            let (title, type_key) = self.object(object)?.map(|o| (o.title, o.type_key)).unwrap_or_default();
            let aliases = self
                .conn
                .query_row(
                    "SELECT value FROM field_values WHERE object = ?1 AND field = ?2",
                    params![object, cs_model::ALIAS_FIELD],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
                .and_then(|v| serde_json::from_str::<serde_json::Value>(&v).ok())
                .map(|v| cs_model::aliases_from_value(&v))
                .unwrap_or_default();
            known.insert(object, (title.clone(), type_key.clone(), aliases.clone()));
            hits.push(SearchHit { object, title, block, snippet, aliases, type_key, occorrenze: 0, altri: Vec::new() });
        }
        Ok(hits)
    }

    /// Inline references whose target is neither an object nor a block (aliases
    /// included), in this database.
    fn broken_refs(&self, space: Uuid) -> Result<Vec<BrokenRef>> {
        let mut stmt = self.conn.prepare(
            "SELECT r.src_object, r.src_block, r.dst, r.anchor
             FROM refs r JOIN objects s ON s.id = r.src_object
             WHERE s.space = ?1
               AND NOT EXISTS (SELECT 1 FROM objects o WHERE o.id = r.dst)
               AND NOT EXISTS (SELECT 1 FROM blocks b WHERE b.id = r.dst)
               AND NOT EXISTS (SELECT 1 FROM block_aliases a JOIN blocks b ON b.id = a.new WHERE a.old = r.dst)
             ORDER BY r.src_object, r.src_block",
        )?;
        let rows = stmt
            .query_map([space], |r| {
                Ok(BrokenRef {
                    src_object: r.get(0)?,
                    src_block: r.get(1)?,
                    dst: r.get(2)?,
                    anchor: r.get(3)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

/// Drops every table and rebuilds the schema from scratch, with the current version.
///
/// Deletes every table except SQLite's own and the internal ones of FTS5 (which go away
/// with `fts`), re-runs [`SCHEMA`] and stores
/// [`CACHE_VERSION`] in the `meta` table. Used at creation (and on schema
/// version mismatch) for the on-disk cache and the in-memory caches alike.
fn reset(conn: &Connection) -> rusqlite::Result<()> {
    let tables: Vec<String> = {
        let mut stmt = conn.prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'fts_%'",
        )?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for t in tables {
        conn.execute_batch(&format!("DROP TABLE IF EXISTS \"{t}\";"))?;
    }
    conn.execute_batch(SCHEMA)?;
    conn.execute("INSERT INTO meta (key, value) VALUES ('version', ?1)", [CACHE_VERSION.to_string()])?;
    Ok(())
}

/// Deletes all the rows of an object, across every table. Returns whether the object existed.
///
/// Removes the `objects` row plus the rows of `blocks`, `field_values`,
/// `relations`, `refs`, `comments`, `object_categories`, the object's FTS rows
/// (through `search_rows`) and `search_rows` itself, in one transaction.
fn delete_rows(tx: &Transaction<'_>, id: Uuid) -> rusqlite::Result<bool> {
    let existed = tx.execute("DELETE FROM objects WHERE id = ?1", [id])? > 0;
    tx.execute("DELETE FROM blocks WHERE object = ?1", [id])?;
    tx.execute("DELETE FROM field_values WHERE object = ?1", [id])?;
    tx.execute("DELETE FROM relations WHERE src = ?1", [id])?;
    tx.execute("DELETE FROM refs WHERE src_object = ?1", [id])?;
    tx.execute("DELETE FROM comments WHERE id = ?1", [id])?;
    tx.execute("DELETE FROM object_categories WHERE object = ?1", [id])?;
    tx.execute("DELETE FROM fts WHERE rowid IN (SELECT row FROM search_rows WHERE object = ?1)", [id])?;
    tx.execute("DELETE FROM search_rows WHERE object = ?1", [id])?;
    Ok(existed)
}

/// Inserts all the rows for an object: title, comments, FTS rows, categories,
/// fields, relations and blocks.
fn insert_rows(tx: &Transaction<'_>, space: Uuid, o: &Object, file_hash: FileHash) -> rusqlite::Result<()> {
    let title = o.title();
    tx.execute(
        "INSERT INTO objects (id, space, type, title, updated, updated_by, file_hash)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![o.id, space, o.type_key, title, o.updated, o.updated_by, file_hash.0.as_slice()],
    )?;

    // I commenti sono indicizzati per blocco e thread, ma non nell'albero né nella ricerca:
    // la vista "commenti su questo blocco" passa da qui, il testo resta solo nel file.
    let is_comment = o.type_key == COMMENT_TYPE;
    if is_comment {
        let uuid_field = |k: &str| o.fields.get(k).and_then(|v| v.as_str()).and_then(|s| Uuid::parse_str(s).ok());
        let str_field = |k: &str| o.fields.get(k).and_then(|v| v.as_str()).map(str::to_owned);
        let num_field = |k: &str| o.fields.get(k).and_then(|v| v.as_i64());
        tx.execute(
            "INSERT INTO comments (id, space, block, parent, status, quote, from_pos, to_pos, author, object)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                o.id,
                space,
                uuid_field(COMMENT_BLOCK),
                uuid_field(COMMENT_PARENT),
                str_field(COMMENT_STATUS).unwrap_or_else(|| STATUS_OPEN.to_owned()),
                str_field(COMMENT_QUOTE),
                num_field(COMMENT_FROM),
                num_field(COMMENT_TO),
                uuid_field(COMMENT_AUTHOR),
                uuid_field(COMMENT_OBJECT),
            ],
        )?;
    }

    let (space_s, object_s) = (space.to_string(), o.id.to_string());
    let mut fts =
        tx.prepare_cached("INSERT INTO fts (text, object, block, space) VALUES (?1, ?2, ?3, ?4)")?;
    let mut search_row = tx.prepare_cached("INSERT INTO search_rows (object, row) VALUES (?1, ?2)")?;
    if !is_comment {
        let mut cat = tx.prepare_cached("INSERT INTO object_categories (object, space, category) VALUES (?1, ?2, ?3)")?;
        for c in &o.categorie {
            cat.execute(params![o.id, space, c])?;
        }
    }

    // Titolo e alias nella stessa riga: una corrispondenza qui è "nel nome" dell'oggetto.
    let names =
        std::iter::once(title.clone()).chain(o.aliases()).filter(|t| !t.is_empty()).collect::<Vec<_>>();
    if !names.is_empty() && !is_comment {
        fts.execute(params![names.join("\n"), object_s, Option::<String>::None, space_s])?;
        search_row.execute(params![o.id, tx.last_insert_rowid()])?;
    }

    let mut field = tx
        .prepare_cached("INSERT INTO field_values (object, field, value, num, date) VALUES (?1, ?2, ?3, ?4, ?5)")?;
    for (k, v) in &o.fields {
        let date = v.as_str().filter(|s| is_iso_date(s));
        field.execute(params![o.id, k, v.to_string(), v.as_f64(), date])?;
    }

    let mut rel = tx.prepare_cached("INSERT INTO relations (src, rel, dst, pos, da, a) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
    for (k, targets) in &o.rel {
        for (pos, t) in targets.iter().enumerate() {
            let ends = t.anchors();
            rel.execute(params![o.id, k, t.id(), pos as i64, ends.da, ends.a])?;
        }
    }

    let mut block = tx.prepare_cached(
        "INSERT OR IGNORE INTO blocks (object, id, top, pos, type, hash) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    let mut pos: i64 = 0;
    for top in o.body.iter().flatten() {
        let hash = top.hash();
        let mut rows: Vec<(Uuid, String)> = Vec::new();
        top.walk(&mut |id, content| rows.push((id, content.map(plain_text).unwrap_or_default())));
        // Un'immagine si trova anche per il testo alternativo, oltre che per la didascalia.
        if let cs_model::BlockKind::Image(img) = &top.kind {
            if let Some(row) = rows.iter_mut().find(|(id, _)| *id == top.id) {
                if !img.alt.trim().is_empty() {
                    row.1 = format!("{} {}", row.1, img.alt.trim()).trim().to_owned();
                }
            }
        }
        for (id, text) in rows {
            let is_top = id == top.id;
            block.execute(params![
                o.id,
                id,
                top.id,
                pos,
                is_top.then(|| top.type_name().to_owned()),
                is_top.then(|| hash.0.to_vec()),
            ])?;
            pos += 1;
            if !text.trim().is_empty() && !is_comment {
                fts.execute(params![text, object_s, id.to_string(), space_s])?;
                search_row.execute(params![o.id, tx.last_insert_rowid()])?;
            }
        }
    }

    let mut r =
        tx.prepare_cached("INSERT INTO refs (src_object, src_block, dst, anchor) VALUES (?1, ?2, ?3, ?4)")?;
    for occ in o.refs() {
        r.execute(params![o.id, occ.block, occ.target, occ.anchor])?;
    }
    Ok(())
}

/// Maps a `comments` query row into a [`CommentInfo`].
///
/// The columns are the fixed order produced by the comments queries: id, space,
/// block, parent, status, quote, from, to, author, object, detached.
fn comment_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<CommentInfo> {
    Ok(CommentInfo {
        id: r.get(0)?,
        space: r.get(1)?,
        block: r.get(2)?,
        parent: r.get(3)?,
        status: r.get(4)?,
        quote: r.get(5)?,
        from: r.get(6)?,
        to: r.get(7)?,
        author: r.get(8)?,
        object: r.get(9)?,
        detached: r.get(10)?,
    })
}

/// Maps an `objects` query row into an [`ObjectInfo`].
///
/// The columns are the fixed order of the object queries: id, space, type,
/// title, updated.
fn object_info_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ObjectInfo> {
    Ok(ObjectInfo {
        id: r.get(0)?,
        space: r.get(1)?,
        type_key: r.get(2)?,
        title: r.get(3)?,
        updated: r.get(4)?,
    })
}

/// Maps a tree query row into a [`TreeNode`] (info plus whether it has children).
///
/// The columns are the fixed order produced by the tree queries: the five
/// `objects` columns followed by the boolean `has_children`.
fn tree_node_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<TreeNode> {
    Ok(TreeNode { info: object_info_row(r)?, has_children: r.get(5)? })
}

/// Turns the user's text into a safe FTS5 query: every word quoted with a
/// trailing `*` (prefix), so no character is read as an operator.
fn fts_query(input: &str) -> Option<String> {
    let terms: Vec<String> =
        input.split_whitespace().map(|t| format!("\"{}\"*", t.replace('"', "\"\""))).collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

#[cfg(test)]
mod tests;

/// `true` for a date `AAAA`, `AAAA-MM` or `AAAA-MM-GG` (the form of date fields).
///
/// Only the shape counts (digits and `-` in the right places, 4, 7 or 10 bytes), not
/// whether the date exists; anything else (a time, a story date) is `false`.
fn is_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    let digits = |r: std::ops::Range<usize>| b.get(r).is_some_and(|x| x.iter().all(u8::is_ascii_digit));
    match b.len() {
        4 => digits(0..4),
        7 => digits(0..4) && b[4] == b'-' && digits(5..7),
        10 => digits(0..4) && b[4] == b'-' && digits(5..7) && b[7] == b'-' && digits(8..10),
        _ => false,
    }
}
