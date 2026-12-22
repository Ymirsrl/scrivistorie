//! Scrivistorie files on disk: this crate reads and writes the data folder of the app.
//!
//! **Layout of the data folder** (`<dati>`):
//!
//! ```text
//! <data folder>/
//!   spaces/<space-id>/
//!     space.json               name, owner, members, encryption slots (see `space`)
//!     objects/<uuid>.json      one file per object
//!     media/<fingerprint>.<ext>  images, named after their content
//!     history/<uuid>/          the history of an object (see `history`)
//!   cache-immagini/            reduced copies of the images, rebuilt when missing
//! ```
//!
//! **The files are the source of truth**: every write is atomic (a temporary file in the same
//! folder, `fsync`, `rename`, `fsync` of the folder), so a file always holds either the old
//! version or the new one, never a mix of the two. Encrypted spaces seal their object files
//! in envelopes (see `sigillo`) and the folder can be watched for changes coming from outside
//! (see `watch`).
//!
//! This crate decides neither what to write nor who may: that is up to `cs-core`. The main
//! entry point is [`Store`] (opened with [`Store::open`]); objects are read and written as
//! [`StoredObject`] (with [`WriteOutcome`]) and the main error type is [`StoreError`].

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use cs_model::{ModelError, Object, CURRENT_FORMAT};
use uuid::Uuid;

mod history;
mod media;
mod sigillo;
mod space;
mod watch;
pub use sigillo::{display_space_name, is_locked_name, locked_name, object_header, Sealer, SpaceCrypt, LOCKED_NAME};
pub use media::{
    dimensions, media_file_of_src, media_name, parse_media_name, MediaInfo, MediaKind, MediaRejected, MEDIA_CACHE_DIR, MEDIA_DIR,
};
pub use history::{BlockAuthor, HistoryState, Revision, RevisionKind, HISTORY_DIR};
pub use space::{Grant, Member, Role, SpaceAi, SpaceKind, SpaceMeta, TrashEntry};
pub use watch::{watch_dir, FileChange, Watcher};

/// Errors of the file access: reading, writing or listing the files of the data folder.
///
/// Each variant carries what failed and why — the path for the file errors, the space and
/// the id for the missing objects. The displayed messages are localized (see `cs_i18n`).
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// An input/output error on a file or a folder (the path and the I/O cause).
    #[error("{}", cs_i18n::tr!("store-errore", path = .path.display(), source = .source))]
    Io { path: PathBuf, source: io::Error },

    /// An object file that is not valid (the path and the model cause).
    #[error("{}", cs_i18n::tr!("store-file-non-valido", path = .path.display(), source = .source))]
    Model { path: PathBuf, source: ModelError },

    /// An object file whose object has a different id from the file name.
    #[error("{}", cs_i18n::tr!("store-file-contiene-oggetto-non", path = .path.display(), found = .found, expected = .expected))]
    IdMismatch { path: PathBuf, expected: Uuid, found: Uuid },

    /// The object is not in the space (its file is missing).
    #[error("{}", cs_i18n::tr!("store-oggetto-non-trovato-nello-spazio", id = .id, space = .space))]
    NotFound { space: Uuid, id: Uuid },

    /// The data folder could not be watched for changes.
    #[error("{}", cs_i18n::tr!("store-impossibile-osservare-cartella-dati", v0 = .0))]
    Watch(String),

    /// The encrypted space is locked: its key is needed (see `Store::unlock_space`).
    #[error("{}", cs_i18n::tr!("store-spazio-cifrato-bloccato", space = .space))]
    Locked { space: Uuid },

    /// A sealed file that does not open: wrong key, or the file was tampered with or
    /// damaged.
    #[error("{path}: {message}")]
    Sealed { path: PathBuf, message: String },
}

/// The result of the store operations, with [`StoreError`] as the error type.
pub type Result<T> = std::result::Result<T, StoreError>;

/// Returns a closure that wraps an I/O error into a `StoreError::Io` for the given `path`.
///
/// The path is attached verbatim (with the lifetime of `path`) so each call site reports the
/// file it was working on. Used to keep the construction of `StoreError::Io` in one place.
fn io_err(path: &Path) -> impl FnOnce(io::Error) -> StoreError + '_ {
    move |source| StoreError::Io { path: path.to_owned(), source }
}

/// The BLAKE3 hash of the bytes of a file, to recognize files that have not changed.
///
/// Two writes of the same content give the same hash, so a write can leave a file untouched
/// (see [`Store::write_object`]). The bytes are the raw 32-byte digest; display formats them
/// as lowercase hex.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileHash(pub [u8; 32]);

impl FileHash {
    /// The BLAKE3 hash of the given bytes.
    ///
    /// Deterministic: equal input, equal output. This is what is stored in `StoredObject`
    /// and `WriteOutcome` to compare files.
    pub fn of(bytes: &[u8]) -> Self {
        FileHash(*blake3::hash(bytes).as_bytes())
    }
}

/// Formats the value for display: the 64 lowercase hex digits of the digest.
impl fmt::Display for FileHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

/// Formats the value for debugging: `FileHash(<hex>)`, reusing the display formatting.
impl fmt::Debug for FileHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FileHash({self})")
    }
}

/// An object read from disk.
///
/// The object itself, plus the metadata of its file: the hash of the bytes read, the format
/// it was written in, and whether the file must be rewritten on the next write.
#[derive(Debug)]
pub struct StoredObject {
    /// The object, after the format migrations have been applied.
    pub object: Object,
    /// The hash of the bytes read.
    pub file_hash: FileHash,
    /// The original format of the file, before the migrations.
    pub from_format: u64,
    /// The file is not in the canonical form (an old format, or modified outside the app):
    /// it will change on the next write even without edits. For a sealed file only an old
    /// format counts.
    pub needs_rewrite: bool,
    /// The file is sealed: the space of the keys (usually the space it is in; in the trash,
    /// the one it comes from).
    pub sealed: Option<Uuid>,
}

/// The outcome of a write: the hash of the bytes written and whether the file was touched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriteOutcome {
    /// The hash of the bytes of the file (written or already present).
    pub file_hash: FileHash,
    /// `false` if the file already held exactly these bytes and was left untouched.
    pub written: bool,
    /// The file is sealed with the keys of this space (for the cache: lines in memory).
    pub sealed: Option<Uuid>,
}

/// Access to the data folder: opening it, and listing, reading and writing the files it
/// holds.
///
/// The `Store` is cheap to clone: the state of the encrypted spaces (keys in memory, seals,
/// flags) lives in a shared `Crypt`, and `root` points to the same folder. The folder is
/// shared across clones (the same data folder).
#[derive(Debug, Clone)]
pub struct Store {
    /// The data folder root (the folder of the spaces is `root/spaces`).
    root: PathBuf,
    /// The shared state of the encrypted spaces: keys in memory, seals, flags.
    crypt: std::sync::Arc<sigillo::Crypt>,
}

impl Store {
    /// Opens (and if needed creates) the data folder, creating the `spaces/` subfolder.
    ///
    /// It returns a `StoreError::Io` when the folder cannot be created. Nothing is read from
    /// disk: the spaces are explored with the listing methods.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        let spaces = root.join("spaces");
        fs::create_dir_all(&spaces).map_err(io_err(&spaces))?;
        Ok(Store { root, crypt: Default::default() })
    }

    // --- spazi cifrati (vedi `sigillo`) --------------------------------------------------

    /// Opens an encrypted space: from now on the store reads and writes its files.
    ///
    /// `dek` is the space key (from the slot the user has picked). It does not touch the
    /// disk: the keys are kept in memory in `crypt`, so the sealed files become readable.
    pub fn unlock_space(&self, space: Uuid, dek: cs_crypto::SpaceKey) {
        self.crypt.unlock(space, dek);
    }

    /// Locks a space: the in-memory keys and the seals of its objects are dropped, so its
    /// files are no longer readable or writable until `unlock_space`.
    pub fn lock_space(&self, space: Uuid) {
        self.crypt.lock(space);
    }

    /// Whether the space has its keys in memory, that is whether it is open.
    pub fn is_unlocked(&self, space: Uuid) -> bool {
        self.crypt.keys(space).is_some()
    }

    /// The encrypted spaces that are open (their keys are in memory).
    pub fn unlocked_spaces(&self) -> Vec<Uuid> {
        self.crypt.unlocked()
    }

    /// Whether the space is encrypted, as `space.json` declares (the `cifratura` field).
    ///
    /// The flags are read from `space.json` once and cached in `crypt`.
    pub fn is_encrypted(&self, space: Uuid) -> bool {
        self.flags(space).encrypted
    }

    /// A trash object coming from an encrypted space: from now on it is written sealed with
    /// the keys of `origin` (also used to encrypt an existing space, with what it has in the
    /// trash).
    ///
    /// `origin` is remembered even before the object is in the trash, so a moved object
    /// stays sealed.
    pub fn mark_sealed(&self, id: Uuid, origin: Uuid) {
        self.crypt.remember_sealed(id, origin);
    }

    /// Begins the decryption of a space: from now on, in memory, its files are read and
    /// written in clear (accepting also those already in clear), while `space.json` keeps the
    /// slots until everything is rewritten.
    ///
    /// Must be paired with [`Store::end_decrypt`] when done (successfully or not): until
    /// then, what `space.json` says about encryption is ignored.
    pub fn begin_decrypt(&self, space: Uuid) {
        let f = self.flags(space);
        self.crypt.set_flags(space, f);
        self.crypt.set_decrypting(space, true);
    }

    /// Ends the decryption (successfully or not): from now on what `space.json` says about
    /// the encryption of the space holds again.
    pub fn end_decrypt(&self, space: Uuid) {
        self.crypt.set_decrypting(space, false);
    }

    /// A trash object goes back to clear: used when the space it comes from has been
    /// decrypted, so its objects no longer need their origin to be remembered.
    pub fn forget_sealed(&self, id: Uuid) {
        self.crypt.forget_sealed(id);
    }

    /// The key of an open space, to add a slot: `Err(Locked)` when the space is not open.
    pub fn space_key(&self, space: Uuid) -> Result<cs_crypto::SpaceKey> {
        Ok(self.keys_of(space)?.dek.clone())
    }

    /// The space of the keys with which object `id` is written in the folder of `space`: the
    /// space itself when it is encrypted, its origin when it is in a trash folder.
    pub fn origin_of(&self, space: Uuid, id: Uuid) -> Option<Uuid> {
        self.origin_for(space, id)
    }

    /// Runs `f` with the sub-keys of an open space (for the cache snapshot, the export…).
    ///
    /// `Err(Locked)` when the space is not open; the closure runs with a borrow of the
    /// shared keys.
    pub fn with_space_keys<T>(&self, space: Uuid, f: impl FnOnce(&cs_crypto::SpaceKeys) -> T) -> Result<T> {
        let k = self.crypt.keys(space).ok_or(StoreError::Locked { space })?;
        Ok(f(&k.keys))
    }

    /// The encryption flags of a space, read from `space.json` and cached (internal helper).
    ///
    /// The first call reads `space.json` and remembers the result; a missing or unreadable
    /// file means no flags (not encrypted, not trash).
    pub(crate) fn flags(&self, space: Uuid) -> sigillo::Flags {
        if let Some(f) = self.crypt.flags(space) {
            return f;
        }
        /// Minimal header used to read the kind of a stored space.
        #[derive(serde::Deserialize)]
        struct Head {
            #[serde(default)]
            kind: SpaceKind,
            #[serde(default)]
            cifratura: Option<serde::de::IgnoredAny>,
        }
        let f = fs::read(self.space_dir(space).join("space.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Head>(&b).ok())
            .map(|h| sigillo::Flags { encrypted: h.cifratura.is_some(), trash: h.kind == SpaceKind::Trash })
            .unwrap_or_default();
        self.crypt.set_flags(space, f);
        f
    }

    /// The in-memory keys of an encrypted space, or `Locked` when it is not open (internal
    /// helper returning the shared `Unlocked` state).
    pub(crate) fn keys_of(&self, origin: Uuid) -> Result<std::sync::Arc<sigillo::Unlocked>> {
        self.crypt.keys(origin).ok_or(StoreError::Locked { space: origin })
    }

    /// With the keys of which space object `id`, written in the folder of `space`, must be
    /// sealed: the space itself if it is encrypted; in a trash folder, the space it comes
    /// from; otherwise none (in clear).
    pub(crate) fn origin_for(&self, space: Uuid, id: Uuid) -> Option<Uuid> {
        let f = self.flags(space);
        if f.encrypted {
            Some(space)
        } else if f.trash {
            self.crypt.sealed_origin(id)
        } else {
            None
        }
    }

    /// The bytes to write for a (prepared) object in the folder of `space`, and the space of
    /// the keys when it must be sealed.
    ///
    /// The object is written in clear when its origin decides so; otherwise it is sealed with
    /// the keys of the origin, carrying the seal generation of the existing file (or 0) so a
    /// re-key can be detected. The origin is also remembered (see `mark_sealed`).
    fn object_bytes(&self, space: Uuid, object: &Object, path: &Path) -> Result<(Vec<u8>, Option<Uuid>)> {
        let Some(origin) = self.origin_for(space, object.id) else {
            self.crypt.forget_sealed(object.id);
            return Ok((object.to_file_bytes(), None));
        };
        let k = self.keys_of(origin)?;
        let generation = fs::read(path)
            .ok()
            .filter(|b| sigillo::is_sealed(b))
            .and_then(|b| sigillo::seal_info(&b))
            .filter(|i| i.spazio == origin)
            .map_or(0, |i| i.generazione);
        // Si ricorda sempre (anche a casa): se poi l'oggetto va nel cestino, resta cifrato.
        self.crypt.remember_sealed(object.id, origin);
        Ok((self.crypt.seal_object(origin, &k, object, generation), Some(origin)))
    }

    /// The data folder root.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The folder of a space.
    pub fn space_dir(&self, space: Uuid) -> PathBuf {
        self.root.join("spaces").join(space.to_string())
    }

    /// The objects folder of a space.
    pub fn objects_dir(&self, space: Uuid) -> PathBuf {
        self.space_dir(space).join("objects")
    }

    /// The file path of an object.
    pub fn object_path(&self, space: Uuid, id: Uuid) -> PathBuf {
        self.objects_dir(space).join(format!("{id}.json"))
    }

    /// Moves an object's file as it is (sealed or not) into the folder of another space.
    ///
    /// Used to merge two trash folders, without needing the keys: a sealed file says by
    /// itself which space it belongs to. A missing source file is not an error; the
    /// destination folder is created if needed.
    pub fn move_object_raw(&self, from: Uuid, to: Uuid, id: Uuid) -> Result<()> {
        let src = self.object_path(from, id);
        if !src.exists() {
            return Ok(());
        }
        let dir = self.objects_dir(to);
        fs::create_dir_all(&dir).map_err(io_err(&dir))?;
        let dst = self.object_path(to, id);
        fs::rename(&src, &dst).map_err(io_err(&dst))
    }

    /// Creates the folders of a space (objects and assets). Does nothing if they already
    /// exist.
    pub fn create_space(&self, space: Uuid) -> Result<()> {
        for dir in [self.objects_dir(space), self.space_dir(space).join("assets")] {
            fs::create_dir_all(&dir).map_err(io_err(&dir))?;
        }
        Ok(())
    }

    /// Removes the whole folder of a space, with everything in it.
    ///
    /// A folder that is already missing is not an error: returns `Ok(())`.
    pub fn delete_space(&self, space: Uuid) -> Result<()> {
        let dir = self.space_dir(space);
        match fs::remove_dir_all(&dir) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(io_err(&dir)(e)),
        }
    }

    /// Lists the spaces present, in order of id (that is, of creation). A missing folder
    /// gives an empty list.
    pub fn list_spaces(&self) -> Result<Vec<Uuid>> {
        list_uuid_entries(&self.root.join("spaces"), None)
    }

    /// Lists the objects of a space, in order of id (that is, of creation). Files that are
    /// not named after a UUID (temporary files and the like) are ignored.
    pub fn list_objects(&self, space: Uuid) -> Result<Vec<Uuid>> {
        list_uuid_entries(&self.objects_dir(space), Some("json"))
    }

    /// Reads an object, applying the format migrations, and returns it with the metadata of
    /// its file (see `StoredObject`).
    ///
    /// It fails with `NotFound` when the file is missing, `Model` when it is not valid (a too
    /// new format included), `IdMismatch` when the object in the file has another id, and
    /// `Sealed` when the file does not open (wrong key, tampered file) or is in clear inside an
    /// encrypted space, and `Locked` when the space of its keys is not open.
    pub fn read_object(&self, space: Uuid, id: Uuid) -> Result<StoredObject> {
        let path = self.object_path(space, id);
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(StoreError::NotFound { space, id }),
            Err(e) => return Err(io_err(&path)(e)),
        };
        let file_hash = FileHash::of(&bytes);
        if sigillo::is_sealed(&bytes) {
            let info = sigillo::seal_info(&bytes)
                .ok_or_else(|| StoreError::Sealed { path: path.clone(), message: cs_i18n::tr!("store-sealed-header-invalid") })?;
            let k = self.keys_of(info.spazio)?;
            let (value, _) = self.crypt.open_object(&k, &bytes).map_err(|message| StoreError::Sealed { path: path.clone(), message })?;
            let (object, from_format) =
                Object::from_json_value(value).map_err(|source| StoreError::Model { path: path.clone(), source })?;
            if object.id != id {
                return Err(StoreError::IdMismatch { path, expected: id, found: object.id });
            }
            self.crypt.remember_sealed(id, info.spazio);
            return Ok(StoredObject { object, file_hash, from_format, needs_rewrite: from_format < CURRENT_FORMAT, sealed: Some(info.spazio) });
        }
        // In uno spazio cifrato un file in chiaro non si accetta: potrebbe averlo messo lì
        // chiunque. (Mentre lo si decifra vale «in chiaro»: `begin_decrypt`.)
        if self.flags(space).encrypted {
            return Err(StoreError::Sealed { path, message: cs_i18n::tr!("store-plain-in-encrypted") });
        }
        let (object, from_format) = Object::from_json_slice(&bytes)
            .map_err(|source| StoreError::Model { path: path.clone(), source })?;
        if object.id != id {
            return Err(StoreError::IdMismatch { path, expected: id, found: object.id });
        }
        let needs_rewrite = from_format < CURRENT_FORMAT || {
            let mut canonical = object.clone();
            canonical.prepare().is_err() || canonical.to_file_bytes() != bytes
        };
        Ok(StoredObject { object, file_hash, from_format, needs_rewrite, sealed: None })
    }

    /// Prepares (normalizes and validates) the object and writes it atomically.
    ///
    /// If the file already contains exactly the same bytes it is left untouched (`written`
    /// false in the outcome). Everything reaches the disk (`fsync`) before returning.
    pub fn write_object(&self, space: Uuid, object: &mut Object) -> Result<WriteOutcome> {
        let path = self.object_path(space, object.id);
        object.prepare().map_err(|source| StoreError::Model { path: path.clone(), source })?;
        let (bytes, sealed) = self.object_bytes(space, object, &path)?;
        let file_hash = FileHash::of(&bytes);
        if let Ok(existing) = fs::read(&path) {
            if existing == bytes {
                return Ok(WriteOutcome { file_hash, written: false, sealed });
            }
        }
        atomic_write(&path, &bytes)?;
        Ok(WriteOutcome { file_hash, written: true, sealed })
    }

    /// Like [`Store::write_object`], but without waiting for the disk to confirm each file:
    /// it serves bulk writes (the import), which call [`Store::sync_objects`] once at the
    /// end.
    ///
    /// The write still goes through a temporary file and a rename, so stopping the app leaves
    /// no truncated file; a power cut before the sync still can. The outcome always reports `written: true`; the
    /// data is durable only after [`Store::sync_objects`].
    pub fn write_object_deferred(&self, space: Uuid, object: &mut Object) -> Result<WriteOutcome> {
        let path = self.object_path(space, object.id);
        object.prepare().map_err(|source| StoreError::Model { path: path.clone(), source })?;
        let (bytes, sealed) = self.object_bytes(space, object, &path)?;
        let file_hash = FileHash::of(&bytes);
        write_then_rename(&path, &bytes, false)?;
        Ok(WriteOutcome { file_hash, written: true, sealed })
    }

    /// Makes the files written with [`Store::write_object_deferred`] persistent.
    ///
    /// Waiting for the disk after each write is slow; here the files are already all written,
    /// and the system has mostly sent them to the disk. Each file is synced in turn, then the objects folder is synced so the renames are
    /// durable too. A file that no longer exists is an error.
    pub fn sync_objects(&self, space: Uuid, ids: &[Uuid]) -> Result<()> {
        for id in ids {
            let path = self.object_path(space, *id);
            File::open(&path).and_then(|f| f.sync_data()).map_err(io_err(&path))?;
        }
        sync_dir(&self.objects_dir(space))
    }

    /// Deletes an object's file. Returns `false` if it did not exist.
    ///
    /// In a trash folder the sealed origin of the object is forgotten too; after a
    /// successful removal the objects folder is synced to make the removal durable.
    pub fn delete_object(&self, space: Uuid, id: Uuid) -> Result<bool> {
        let path = self.object_path(space, id);
        if self.flags(space).trash {
            self.crypt.forget_sealed(id);
        }
        match fs::remove_file(&path) {
            Ok(()) => {
                sync_dir(path.parent().expect("un file oggetto ha sempre una cartella"))?;
                Ok(true)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(io_err(&path)(e)),
        }
    }
}

/// Writes `bytes` to `path` atomically: an interruption leaves the old content or the new one,
/// never a truncated file.
///
/// It writes to a temporary file in the same folder, `fsync`s it, renames it over `path` and
/// syncs the folder. This is what every object write ultimately uses.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    write_then_rename(path, bytes, true)
}

/// Writes to a temporary file in the same folder and renames it over `path`; `sync` controls
/// the `fsync` calls.
///
/// The temporary file shares the folder so the rename is atomic (same filesystem); `sync`
/// makes the write (and the folder, after the rename) durable. On any error the temporary
/// file is removed before returning.
fn write_then_rename(path: &Path, bytes: &[u8], sync: bool) -> Result<()> {
    let dir = path.parent().expect("il percorso di destinazione ha una cartella");
    fs::create_dir_all(dir).map_err(io_err(dir))?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    // Il temporaneo sta nella stessa cartella: rename è atomico solo nello stesso filesystem.
    let tmp = dir.join(format!(".{name}.{}.tmp", Uuid::now_v7()));
    let result = (|| {
        let mut f = File::create(&tmp).map_err(io_err(&tmp))?;
        f.write_all(bytes).map_err(io_err(&tmp))?;
        if sync {
            f.sync_all().map_err(io_err(&tmp))?;
        }
        drop(f);
        fs::rename(&tmp, path).map_err(io_err(path))?;
        if sync {
            sync_dir(dir)?;
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Makes the file list of a folder persistent, after a rename or a removal.
///
/// On Unix a folder is opened as a file and `fsync`-ed; on Windows it cannot (see the other
/// `sync_dir`).
#[cfg(unix)]
fn sync_dir(dir: &Path) -> Result<()> {
    File::open(dir).and_then(|d| d.sync_all()).map_err(io_err(dir))
}

/// On Windows a folder cannot be opened as a file; NTFS records the rename in the journal anyway.
#[cfg(not(unix))]
fn sync_dir(_dir: &Path) -> Result<()> {
    Ok(())
}

/// Lists the entries of a folder whose name (without extension) is a UUID, sorted by id.
///
/// When `extension` is given only the files with that extension are considered (a dot-file
/// like `.json.tmp` never matches); any other name is ignored. A missing folder gives an
/// empty list.
fn list_uuid_entries(dir: &Path, extension: Option<&str>) -> Result<Vec<Uuid>> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(io_err(dir)(e)),
    };
    let mut ids = Vec::new();
    for entry in entries {
        let entry = entry.map_err(io_err(dir))?;
        let path = entry.path();
        let stem = match extension {
            Some(ext) if path.extension().and_then(|e| e.to_str()) != Some(ext) => continue,
            Some(_) => path.file_stem(),
            None => path.file_name(),
        };
        if let Some(id) = stem.and_then(|s| s.to_str()).and_then(|s| Uuid::parse_str(s).ok()) {
            ids.push(id);
        }
    }
    ids.sort();
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_model::{Block, Segment};

    /// Sets up a temporary data folder, a store and a space for tests.
    fn setup() -> (tempfile::TempDir, Store, Uuid) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let space = cs_model::new_id();
        store.create_space(space).unwrap();
        (dir, store, space)
    }

    /// Builds an `appunto` object with the given text for tests.
    fn appunto(text: &str) -> Object {
        let mut o = Object::with_body("appunto");
        o.body = Some(vec![Block::paragraph(vec![Segment::text(text)])]);
        o
    }

    /// Test: writing an object and reading it back returns the same object and hash.
    #[test]
    fn scrive_e_rilegge() {
        let (_d, store, space) = setup();
        let mut o = appunto("ciao");
        let out = store.write_object(space, &mut o).unwrap();
        assert!(out.written);
        let read = store.read_object(space, o.id).unwrap();
        assert_eq!(read.object, o);
        assert_eq!(read.file_hash, out.file_hash);
        assert!(!read.needs_rewrite);
    }

    /// Test: an identical file is not rewritten (its modification time is unchanged).
    #[test]
    fn non_riscrive_un_file_identico() {
        let (_d, store, space) = setup();
        let mut o = appunto("ciao");
        store.write_object(space, &mut o).unwrap();
        let path = store.object_path(space, o.id);
        let before = fs::metadata(&path).unwrap().modified().unwrap();
        let out = store.write_object(space, &mut o).unwrap();
        assert!(!out.written);
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
    }

    /// Test: no temporary files are left after several writes.
    #[test]
    fn nessun_file_temporaneo_rimasto() {
        let (_d, store, space) = setup();
        for i in 0..5 {
            let mut o = appunto(&format!("testo {i}"));
            store.write_object(space, &mut o).unwrap();
        }
        let names: Vec<_> = fs::read_dir(store.objects_dir(space))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names.len(), 5);
        assert!(names.iter().all(|n| n.ends_with(".json") && !n.starts_with('.')));
    }

    /// Test: objects are listed in creation order and foreign files are ignored.
    #[test]
    fn elenca_in_ordine_di_creazione_e_ignora_estranei() {
        let (_d, store, space) = setup();
        let mut ids = Vec::new();
        for i in 0..3 {
            let mut o = appunto(&i.to_string());
            store.write_object(space, &mut o).unwrap();
            ids.push(o.id);
        }
        fs::write(store.objects_dir(space).join("note.txt"), "x").unwrap();
        fs::write(store.objects_dir(space).join(".abc.json.tmp"), "x").unwrap();
        assert_eq!(store.list_objects(space).unwrap(), ids);
        assert_eq!(store.list_spaces().unwrap(), vec![space]);
    }

    /// Test: a file modified outside the app is flagged as needing a rewrite.
    #[test]
    fn file_modificato_fuori_dall_app_va_riscritto() {
        let (_d, store, space) = setup();
        let mut o = appunto("ciao");
        store.write_object(space, &mut o).unwrap();
        // Stesso contenuto, ma JSON compatto invece che indentato.
        let compact = serde_json::to_vec(&o).unwrap();
        fs::write(store.object_path(space, o.id), compact).unwrap();
        let read = store.read_object(space, o.id).unwrap();
        assert_eq!(read.object, o);
        assert!(read.needs_rewrite);
    }

    /// Test: a file whose object id differs from the file name is rejected.
    #[test]
    fn id_diverso_dal_nome_del_file_rifiutato() {
        let (_d, store, space) = setup();
        let mut o = appunto("ciao");
        store.write_object(space, &mut o).unwrap();
        let other = cs_model::new_id();
        fs::copy(store.object_path(space, o.id), store.object_path(space, other)).unwrap();
        assert!(matches!(store.read_object(space, other), Err(StoreError::IdMismatch { .. })));
    }

    /// Test: a missing object is reported as `NotFound` and deletion returns `false`.
    #[test]
    fn oggetto_mancante() {
        let (_d, store, space) = setup();
        let id = cs_model::new_id();
        assert!(matches!(store.read_object(space, id), Err(StoreError::NotFound { .. })));
        assert!(!store.delete_object(space, id).unwrap());
    }

    /// Test: deleting an object removes it from the space.
    #[test]
    fn elimina() {
        let (_d, store, space) = setup();
        let mut o = appunto("ciao");
        store.write_object(space, &mut o).unwrap();
        assert!(store.delete_object(space, o.id).unwrap());
        assert!(store.list_objects(space).unwrap().is_empty());
    }

    /// Test: a file with a too-new format does not open.
    #[test]
    fn formato_troppo_nuovo_non_si_apre() {
        let (_d, store, space) = setup();
        let id = cs_model::new_id();
        let json = format!(r#"{{"format":999,"id":"{id}","type":"appunto"}}"#);
        fs::write(store.object_path(space, id), json).unwrap();
        assert!(matches!(
            store.read_object(space, id),
            Err(StoreError::Model { source: ModelError::FormatTooNew { .. }, .. })
        ));
    }
}
