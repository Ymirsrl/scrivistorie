//! Encrypted spaces in the core (phase 10.5; the why in `docs/fase10-piano.md` §6, the format in
//! `docs/cifratura.md`).
//!
//! The core sees no keys or keyrings: it receives the already-opened master key (MK) from its
//! user (`cs-web`) and with it opens the spaces' slots. The store encrypts and decrypts the
//! files; the cache keeps the rows of the encrypted spaces in memory; here is decided **when**:
//!
//! - **open** a space: key to the store, in-memory cache from the encrypted snapshot
//!   (`cache.cifrata`), then only the changed files;
//! - **lock**: encrypted snapshot on disk, in-memory cache dropped, keys zeroed;
//! - **encrypt** an existing space (and the opposite): everything rewritten, history, images
//!   and what it has in the trash included; `cache.db` cleaned of its old rows.

use std::collections::{HashMap, HashSet};

use cs_crypto::{MasterKey, SpaceKey, SpaceSlots};
use cs_model::{Block, BlockHash, Object, Uuid, CURRENT_FORMAT};
use cs_store::{Revision, SpaceCrypt, SpaceKind, SpaceMeta};

use crate::{lock, Actor, Core, CoreError, Event, Permission, Result};

/// The file with the encrypted snapshot of a space's cache.
const SNAPSHOT_FILE: &str = "cache.cifrata";

/// A space as it appears in the list: encrypted? open?
///
/// `cifrato` says whether the space is encrypted at all; `aperto` whether its key is currently
/// in memory (so its files can be read without a password prompt).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct SealState {
    /// The space is encrypted.
    pub cifrato: bool,
    /// The space is currently open (its key is in memory).
    pub aperto: bool,
}

/// Everything there is of an object, read before rewriting it in another form.
///
/// Used by the encrypt/decrypt/rekey passes, which must hold an object's full state (object,
/// revisions and history blocks) in memory while the space's encryption changes.
struct Loaded {
    object: Object,
    revisions: Vec<Revision>,
    blocks: HashMap<BlockHash, Block>,
}

/// Maps a crypto error: a wrong password to the user-facing error, the rest as generic `Invalid`.
///
/// `CryptoError::WrongPassword` is reported as `Invalid` with the `core-password-sbagliata`
/// message so the user can retry; every other crypto failure is a generic `Invalid` with the
/// error's own description.
fn crypt_err(e: cs_crypto::CryptoError) -> CoreError {
    match e {
        cs_crypto::CryptoError::WrongPassword => CoreError::Invalid(cs_i18n::tr!("core-password-sbagliata")),
        other => CoreError::Invalid(other.to_string()),
    }
}

impl Core {
    /// Is the space encrypted? Is it open?
    ///
    /// Reads the store directly (no authorization): used for UI state and lock-all iterating.
    pub fn seal_state(&self, space: Uuid) -> SealState {
        SealState { cifrato: self.store.is_encrypted(space), aperto: self.store.is_unlocked(space) }
    }

    /// The encrypted spaces that are currently open.
    pub fn unlocked_spaces(&self) -> Vec<Uuid> {
        self.store.unlocked_spaces()
    }

    /// The key slots of an encrypted space (errors if the space is missing or not encrypted).
    ///
    /// Returns `NotFound` when the space does not exist, `Invalid` when it is not encrypted.
    fn slots_of(&self, space: Uuid) -> Result<SpaceSlots> {
        let meta = self.store.read_space_meta(space)?.ok_or_else(|| CoreError::NotFound(cs_i18n::tr!("core-spazio", space = space)))?;
        meta.cifratura.map(|c| c.slots).ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-spazio-non-cifrato")))
    }

    /// Opens an encrypted space with the keyring (the MK is already open).
    ///
    /// Whoever can enter the space may open it. If the space is already open, returns immediately; otherwise
    /// the key slots are opened with the given master key and keyring and the space is unlocked.
    pub fn unlock_space(&self, actor: &Actor, space: Uuid, mk: &MasterKey, keyring: Uuid) -> Result<()> {
        self.authorize_enter(actor, space)?;
        if self.store.is_unlocked(space) {
            return Ok(());
        }
        let dek = self.slots_of(space)?.open_with_keyring(space, mk, keyring).map_err(crypt_err)?;
        self.open_with_dek(space, dek)
    }

    /// Opens an encrypted space with its password (the "password" slot, if there is one).
    ///
    /// Whoever can enter the space may open it; no-op when already open. Fails with `Invalid`
    /// (`core-password-sbagliata`) when the password is wrong or the space has no password slot.
    pub fn unlock_space_with_password(&self, actor: &Actor, space: Uuid, password: &str) -> Result<()> {
        self.authorize_enter(actor, space)?;
        if self.store.is_unlocked(space) {
            return Ok(());
        }
        let dek = self.slots_of(space)?.open_with_password(space, password).map_err(crypt_err)?;
        self.open_with_dek(space, dek)
    }

    /// Does the space open with this keyring? (`false`: for example a space copied from another
    /// computer, which opens with its password.)
    ///
    /// True when the space has a `portachiavi` slot naming the given keyring.
    pub fn in_keyring(&self, space: Uuid, keyring: Uuid) -> Result<bool> {
        Ok(self.slots_of(space)?.slot.iter().any(|s| s.tipo == "portachiavi" && s.portachiavi == Some(keyring)))
    }

    /// Does the space have a password of its own?
    pub fn has_space_password(&self, space: Uuid) -> Result<bool> {
        Ok(self.slots_of(space)?.has_password())
    }

    /// Puts an **open** space into the keyring (one more slot): afterwards it opens without its
    /// password.
    ///
    /// Requires `SpaceManage` and takes the write lock. Takes the space's key from the store
    /// and adds a `portachiavi` slot for the given keyring to the space's metadata.
    pub fn adopt_space(&self, actor: &Actor, space: Uuid, mk: &MasterKey, keyring: Uuid) -> Result<()> {
        self.authorize(actor, Some(space), Permission::SpaceManage)?;
        let _w = lock(&self.writer);
        let mut meta = self.store.read_space_meta(space)?.ok_or_else(|| CoreError::NotFound(cs_i18n::tr!("core-spazio", space = space)))?;
        let c = meta.cifratura.as_mut().ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-spazio-non-cifrato")))?;
        let dek = self.store.space_key(space)?;
        c.slots.add_keyring(space, &dek, mk, keyring);
        self.store.write_space_meta(&meta)?;
        Ok(())
    }

    /// Adds another keyring's slot to an encrypted space, open or not (using the space key,
    /// derived from the old keyring): to move to the server's keyring
    /// (`docs/sincronizzazione.md`). A closed space stays closed.
    ///
    /// If closed, the space is temporarily opened with the given key to derive the new slot and
    /// locked again afterwards, leaving no key material in memory.
    pub fn add_keyring_slot(&self, space: Uuid, dek: SpaceKey, mk: &MasterKey, keyring: Uuid) -> Result<()> {
        let was_open = self.store.is_unlocked(space);
        if !was_open {
            self.open_with_dek(space, dek.clone())?;
        }
        let r = (|| {
            let _w = lock(&self.writer);
            let mut meta = self.store.read_space_meta(space)?.ok_or_else(|| CoreError::NotFound(cs_i18n::tr!("core-spazio", space = space)))?;
            let c = meta.cifratura.as_mut().ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-spazio-non-cifrato")))?;
            if !c.slots.slot.iter().any(|s| s.tipo == "portachiavi" && s.portachiavi == Some(keyring)) {
                c.slots.add_keyring(space, &dek, mk, keyring);
                self.store.write_space_meta(&meta)?;
            }
            Ok(())
        })();
        if !was_open {
            self.lock_space(space)?;
        }
        r
    }

    /// Opens an encrypted space with its already-derived key: for a space shared by another
    /// person, which opens with the "user" slot (the private key is in the keyring, which the
    /// core does not see).
    pub fn unlock_space_with_key(&self, actor: &Actor, space: Uuid, dek: SpaceKey) -> Result<()> {
        self.authorize_enter(actor, space)?;
        if self.store.is_unlocked(space) {
            return Ok(());
        }
        self.open_with_dek(space, dek)
    }

    /// The key slots of an encrypted space.
    pub fn space_slots(&self, space: Uuid) -> Result<SpaceSlots> {
        self.slots_of(space)
    }

    /// Replaces the slots of an encrypted space (a person enters or leaves; the key is the same).
    ///
    /// Validates the slots' invariants first; the space must already be encrypted. Takes the
    /// write lock and rewrites the space metadata only. No permission is checked here.
    pub fn set_space_slots(&self, space: Uuid, slots: SpaceSlots) -> Result<()> {
        slots.check().map_err(crypt_err)?;
        let _w = lock(&self.writer);
        let mut meta = self.require_space(space)?;
        let c = meta.cifratura.as_mut().ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-spazio-non-cifrato")))?;
        c.slots = slots;
        self.store.write_space_meta(&meta)?;
        Ok(())
    }

    /// Re-encrypts an **open** encrypted space with a new key and its slots: objects, history,
    /// images, what it has in the trash, tags. Used when someone's access is removed
    /// (phase 10.8): whoever had the old key cannot open what is written afterwards.
    ///
    /// The space must be open and encrypted. Everything is loaded in memory under the old key,
    /// the space is switched to the new key (the old one is dropped), and all files are
    /// rewritten; the snapshot is saved and the tree notified. Returns the number of the space's
    /// objects.
    pub fn rekey_space(&self, space: Uuid, slots: SpaceSlots, dek: SpaceKey) -> Result<usize> {
        slots.check().map_err(crypt_err)?;
        if !self.store.is_unlocked(space) {
            return Err(CoreError::Locked(space));
        }
        let _w = lock(&self.writer);
        let mut meta = self.require_space(space)?;
        if meta.cifratura.is_none() {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-spazio-non-cifrato")));
        }
        // 1. Tutto in memoria, aperto con la chiave vecchia.
        let ids = self.store.list_objects(space)?;
        let mut loaded = self.load_all(space, &ids)?;
        let trashed = self.trashed_from(space)?;
        let mut trashed_loaded = Vec::new();
        for (t, tids) in &trashed {
            trashed_loaded.push((*t, self.load_all(*t, tids)?));
        }
        let mut media = Vec::new();
        for name in self.store.list_media(space)? {
            if let Some((_, bytes)) = self.store.read_media(space, &name)? {
                media.push((name, bytes));
            }
        }
        let trashed_media = self.read_trashed_media(&trashed_loaded)?;
        let tags = self.read_all_tags()?;
        // 2. La chiave nuova (le buste in memoria della vecchia si buttano).
        self.store.lock_space(space);
        self.store.unlock_space(space, dek);
        meta.cifratura = Some(SpaceCrypt { slots, nome: None, ai: None });
        self.store.write_space_meta(&meta)?;
        {
            let mut index = lock(&self.index);
            index.detach_sealed(space);
            index.attach_sealed(space, None)?;
        }
        // 3. Tutto riscritto.
        self.write_all(space, &mut loaded)?;
        for (t, mut l) in trashed_loaded {
            self.write_all(t, &mut l)?;
        }
        for t in self.trashes()? {
            if t.trash.iter().any(|e| e.from_space == space) {
                self.store.write_space_meta(&t)?;
            }
        }
        for (name, bytes) in &media {
            self.store.rewrite_media(space, name, bytes)?;
        }
        for (t, name, bytes) in &trashed_media {
            self.store.rewrite_media_as(*t, name, bytes, Some(space))?;
        }
        self.write_all_tags(tags)?;
        drop(_w);
        self.save_snapshot(space)?;
        self.emit(Event::TreeChanged { space, parent: None });
        tracing::info!(%space, oggetti = loaded.len(), "spazio cifrato con una chiave nuova");
        Ok(loaded.len())
    }

    /// The AAD of the encrypted cache-snapshot file of a space.
    ///
    /// Binds the snapshot blob to the space and the current cache version, so a snapshot cannot
    /// be replayed against another space or version.
    fn snapshot_aad(space: Uuid) -> Vec<u8> {
        cs_crypto::aad(space, None, &format!("indice/{}", cs_index::CACHE_VERSION))
    }

    /// Opens a space with its key: cache from the snapshot if there is one and it opens, then
    /// only the changed files.
    ///
    /// Hands the derived key to the store, tries to restore the in-memory cache from the
    /// encrypted snapshot (`cache.cifrata`, ignored when it cannot be opened — for instance an
    /// old version), then syncs the space and its trash rows from the files. Remembers
    /// the owner and the members, and emits `SpaceUnlocked`.
    fn open_with_dek(&self, space: Uuid, dek: SpaceKey) -> Result<()> {
        self.store.unlock_space(space, dek);
        // La cache: dall'istantanea se c'è e si apre, poi solo i file cambiati.
        let path = self.store.space_dir(space).join(SNAPSHOT_FILE);
        let snapshot = std::fs::read(&path).ok().and_then(|blob| {
            self.store
                .with_space_keys(space, |k| cs_crypto::open_blob(&k.indice, &Self::snapshot_aad(space), &blob).ok())
                .ok()
                .flatten()
        });
        {
            let mut index = lock(&self.index);
            let restored = index.attach_sealed(space, snapshot.as_deref().map(|z| &z[..]))?;
            let report = index.sync_space(&self.store, space)?;
            // Anche quello che lo spazio ha nel cestino.
            for t in self.trashes()? {
                index.sync_space(&self.store, t.id)?;
            }
            tracing::info!(%space, istantanea = restored, riletti = report.indexed.len(), "spazio cifrato aperto");
        }
        if let Some(meta) = self.store.read_space_meta(space)? {
            self.remember_access(&meta);
        }
        self.emit(Event::SpaceUnlocked { space });
        Ok(())
    }

    /// Saves the encrypted snapshot of an open space's cache (at lock, and from time to time).
    ///
    /// Asks the index for the sealed cache bytes; when the space has nothing to snapshot yet
    /// `None` is returned and nothing is written. The blob is sealed under the space's index key
    /// with the [`Self::snapshot_aad`] AAD and written atomically to `cache.cifrata`.
    pub fn save_snapshot(&self, space: Uuid) -> Result<()> {
        let Some(bytes) = lock(&self.index).sealed_snapshot(space)? else { return Ok(()) };
        let blob = self.store.with_space_keys(space, |k| cs_crypto::seal_blob(&k.indice, &Self::snapshot_aad(space), &bytes))?;
        cs_store::atomic_write(&self.store.space_dir(space).join(SNAPSHOT_FILE), &blob)?;
        Ok(())
    }

    /// Locks a space: encrypted snapshot, in-memory cache and keys dropped.
    ///
    /// No-op when the space is already locked. The snapshot save failure is logged, not fatal
    /// (the space still locks; the cache is rebuilt from files at next open).
    pub fn lock_space(&self, space: Uuid) -> Result<()> {
        if !self.store.is_unlocked(space) {
            return Ok(());
        }
        if let Err(e) = self.save_snapshot(space) {
            tracing::warn!(%space, "istantanea della cache non salvata: {e}");
        }
        lock(&self.index).detach_sealed(space);
        self.store.lock_space(space);
        self.emit(Event::SpaceLocked { space });
        Ok(())
    }

    /// Locks every open encrypted space.
    pub fn lock_all(&self) {
        for space in self.store.unlocked_spaces() {
            if let Err(e) = self.lock_space(space) {
                tracing::warn!(%space, "blocco non riuscito: {e}");
            }
        }
    }

    /// A new encrypted space, already open.
    ///
    /// Requires `SpaceCreate`. Trims the name (empty is `Invalid`), creates the key slots and
    /// a fresh space key, writes the `SpaceMeta` under the write lock, attaches an empty sealed
    /// index, and emits `SpaceCreated`. Returns the new space's metadata.
    pub fn create_encrypted_space(&self, actor: &Actor, name: &str, mk: &MasterKey, keyring: Uuid) -> Result<SpaceMeta> {
        self.authorize(actor, None, Permission::SpaceCreate)?;
        let name = name.trim();
        if name.is_empty() {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-nome-dello-spazio-vuoto")));
        }
        let id = cs_model::new_id();
        let (slots, dek) = SpaceSlots::create(id, mk, keyring);
        let meta = SpaceMeta {
            format: CURRENT_FORMAT,
            id,
            name: name.into(),
            owner: actor.user,
            root_order: Vec::new(),
            kind: SpaceKind::Normal,
            trash: Vec::new(),
            members: Vec::new(),
            grants: Vec::new(),
            ai: Default::default(),
            cifratura: Some(SpaceCrypt { slots, nome: None, ai: None }),
        };
        {
            let _w = lock(&self.writer);
            self.store.unlock_space(id, dek);
            self.store.write_space_meta(&meta)?;
            lock(&self.index).attach_sealed(id, None)?;
            self.remember_access(&meta);
        }
        self.emit(Event::SpaceCreated { space: id });
        Ok(meta)
    }

    /// Common checks for encrypting or decrypting: owned by the caller, not the trash, not shared.
    ///
    /// Requires `SpaceManage`, loads the metadata, and rejects spaces in the trash or with
    /// members or grants (a shared space cannot be encrypted/decrypted directly).
    fn check_convertible(&self, actor: &Actor, space: Uuid) -> Result<SpaceMeta> {
        self.authorize(actor, Some(space), Permission::SpaceManage)?;
        let meta = self.store.read_space_meta(space)?.ok_or_else(|| CoreError::NotFound(cs_i18n::tr!("core-spazio", space = space)))?;
        if meta.kind == SpaceKind::Trash {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-cestino-non-cifra-parte")));
        }
        if !meta.members.is_empty() || !meta.grants.is_empty() {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-spazio-condiviso-non-cifra-prima")));
        }
        Ok(meta)
    }

    /// The images
    /// used by the objects of a space that ended up in the trash, read now (with today's
    /// keys): `(trash, name, clear bytes)`.
    ///
    /// Loads the media referenced by each trashed object exactly once per trash space and name,
    /// reading the bytes with the trash's current keys; images that are
    /// no longer there are skipped.
    fn read_trashed_media(&self, trashed: &[(Uuid, Vec<Loaded>)]) -> Result<Vec<(Uuid, String, Vec<u8>)>> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for (t, loaded) in trashed {
            for name in loaded.iter().flat_map(|l| crate::media_refs(&l.object)) {
                if seen.insert((*t, name.clone())) {
                    if let Some((_, bytes)) = self.store.read_media(*t, &name)? {
                        out.push((*t, name, bytes));
                    }
                }
            }
        }
        Ok(out)
    }

    /// Loads the object, its revisions and the history blocks of the given ids.
    fn load_all(&self, space: Uuid, ids: &[Uuid]) -> Result<Vec<Loaded>> {
        let mut out = Vec::with_capacity(ids.len());
        for &id in ids {
            let object = self.store.read_object(space, id)?.object;
            let revisions = self.store.read_revisions(space, id)?;
            let wanted: HashSet<BlockHash> = revisions.iter().flat_map(|r| r.blocks.iter().copied()).collect();
            let blocks = self.store.read_history_blocks(space, id, &wanted)?;
            out.push(Loaded { object, revisions, blocks });
        }
        Ok(out)
    }

    /// Rewrites objects and histories in the form the space wants now (encrypted or not).
    fn write_all(&self, space: Uuid, loaded: &mut [Loaded]) -> Result<()> {
        let mut ids = Vec::with_capacity(loaded.len());
        for l in loaded.iter_mut() {
            let outcome = self.store.write_object_deferred(space, &mut l.object)?;
            lock(&self.index).index_object(space, &l.object, outcome.file_hash, outcome.sealed)?;
            self.store.replace_history(space, l.object.id, &l.revisions, &l.blocks)?;
            ids.push(l.object.id);
        }
        self.store.sync_objects(space, &ids)?;
        Ok(())
    }

    /// The objects of this space that are in the trash: (trash, ids).
    ///
    /// Walks each trash space, collecting the whole subtree of every entry whose
    /// `from_space` is this space; only non-empty trash spaces are returned.
    fn trashed_from(&self, space: Uuid) -> Result<Vec<(Uuid, Vec<Uuid>)>> {
        let mut out = Vec::new();
        for t in self.trashes()? {
            let mut ids = Vec::new();
            for e in t.trash.iter().filter(|e| e.from_space == space) {
                ids.extend(self.subtree(t.id, e.id)?.into_iter().map(|o| o.id));
            }
            if !ids.is_empty() {
                out.push((t.id, ids));
            }
        }
        Ok(out)
    }

    /// Encrypts an existing space (owned, not shared): objects, history, images, name and
    /// instructions, and what it has in the trash. Plain copies that exist elsewhere (backups,
    /// the system trash) remain: the interface says so.
    ///
    /// Rejects a space that is already encrypted. Returns the number of the space's objects.
    pub fn encrypt_space(&self, actor: &Actor, space: Uuid, mk: &MasterKey, keyring: Uuid) -> Result<usize> {
        let meta = self.check_convertible(actor, space)?;
        if meta.cifratura.is_some() {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-spazio-gia-cifrato")));
        }
        let (slots, dek) = SpaceSlots::create(space, mk, keyring);
        self.encrypt_with(meta, slots, dek)
    }

    /// In the app: encrypts on disk the copy of a received space (phase 10.8), with the given
    /// slots and key (the server's for a whole space, a key of this computer for some
    /// documents). Used when whoever shared it does not allow exporting: the files stay
    /// unreadable by other programs. Asks no permission (sync does it, even in a read-only
    /// space).
    ///
    /// Unlike [`Self::encrypt_space`], requires no ownership and does not touch the space's
    /// membership; the space must not be encrypted yet.
    pub fn encrypt_received_space(&self, space: Uuid, slots: SpaceSlots, dek: SpaceKey) -> Result<usize> {
        slots.check().map_err(crypt_err)?;
        let meta = self.require_space(space)?;
        if meta.cifratura.is_some() {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-spazio-gia-cifrato")));
        }
        self.encrypt_with(meta, slots, dek)
    }

    /// Encrypts a space's files with the new slots and key: everything is rewritten as envelopes.
    ///
    /// Loads every object (with history and media, including the space's items in the trash and
    /// their media) in the clear, marks the space as encrypted in its metadata, and rewrites
    /// everything sealed. Tags become envelopes, the common cache is scrubbed of the plain rows
    /// and the reduced media copies are dropped. Emits `SpaceRenamed` and `TreeChanged`, saves
    /// the snapshot, and returns the number of the space's objects.
    fn encrypt_with(&self, mut meta: SpaceMeta, slots: SpaceSlots, dek: SpaceKey) -> Result<usize> {
        let space = meta.id;
        let _w = lock(&self.writer);
        // 1. Tutto in memoria, in chiaro.
        let ids = self.store.list_objects(space)?;
        let mut loaded = self.load_all(space, &ids)?;
        let trashed = self.trashed_from(space)?;
        let mut trashed_loaded = Vec::new();
        for (t, tids) in &trashed {
            trashed_loaded.push((*t, self.load_all(*t, tids)?));
        }
        let mut media = Vec::new();
        for name in self.store.list_media(space)? {
            if let Some((_, bytes)) = self.store.read_media(space, &name)? {
                media.push((name, bytes));
            }
        }
        let trashed_media = self.read_trashed_media(&trashed_loaded)?;
        // 2. Lo spazio diventa cifrato (nome e istruzioni in buste).
        self.store.unlock_space(space, dek);
        meta.cifratura = Some(SpaceCrypt { slots, nome: None, ai: None });
        self.store.write_space_meta(&meta)?;
        lock(&self.index).attach_sealed(space, None)?;
        // 3. Tutto riscritto cifrato.
        self.write_all(space, &mut loaded)?;
        for (t, mut l) in trashed_loaded {
            for x in &l {
                self.store.mark_sealed(x.object.id, space);
            }
            self.write_all(t, &mut l)?;
        }
        // Il cestino ricorda il nome dello spazio da cui viene ogni voce: riscritto, il nome
        // di uno spazio cifrato non resta in chiaro.
        for t in self.trashes()? {
            if t.trash.iter().any(|e| e.from_space == space) {
                self.store.write_space_meta(&t)?;
            }
        }
        for (name, bytes) in &media {
            self.store.rewrite_media(space, name, bytes)?;
        }
        for (t, name, bytes) in &trashed_media {
            self.store.rewrite_media_as(*t, name, bytes, Some(space))?;
        }
        // Le copie ridotte in chiaro nella cache comune non restano.
        for name in media.iter().map(|(n, _)| n).chain(trashed_media.iter().map(|(_, n, _)| n)) {
            self.store.drop_media_variants(name)?;
        }
        // 4. I tag personali dei suoi oggetti in busta; le righe vecchie, in chiaro, non devono
        // restare in cache.db.
        let tags = self.read_all_tags()?;
        self.write_all_tags(tags)?;
        lock(&self.index).scrub()?;
        self.remember_access(&meta);
        drop(_w);
        self.save_snapshot(space)?;
        self.emit(Event::SpaceRenamed { space });
        self.emit(Event::TreeChanged { space, parent: None });
        Ok(loaded.len())
    }

    /// The files of a space being decrypted, rewritten in the clear: objects, history, what it
    /// has in the trash, images, tags. Returns the number of the space's objects.
    ///
    /// The store must already be told with `begin_decrypt` that the space is written in the
    /// clear. An interrupted run leaves encrypted and plain files side by side, all still
    /// readable with the keys: running it again finishes the work.
    fn decrypt_files(&self, space: Uuid) -> Result<usize> {
        let ids = self.store.list_objects(space)?;
        let mut loaded = self.load_all(space, &ids)?;
        let trashed = self.trashed_from(space)?;
        let mut trashed_loaded = Vec::new();
        for (t, tids) in &trashed {
            trashed_loaded.push((*t, self.load_all(*t, tids)?));
        }
        let mut media = Vec::new();
        for name in self.store.list_media(space)? {
            if let Some((_, bytes)) = self.store.read_media(space, &name)? {
                media.push((name, bytes));
            }
        }
        let trashed_media = self.read_trashed_media(&trashed_loaded)?;
        // I tag personali, aperti finché ci sono le chiavi: si riscrivono in chiaro dopo.
        let tags = self.read_all_tags()?;
        self.write_all(space, &mut loaded)?;
        for (t, mut l) in trashed_loaded {
            for x in &l {
                self.store.forget_sealed(x.object.id);
            }
            self.write_all(t, &mut l)?;
        }
        for (name, bytes) in &media {
            self.store.rewrite_media(space, name, bytes)?;
        }
        for (t, name, bytes) in &trashed_media {
            self.store.rewrite_media_as(*t, name, bytes, None)?;
        }
        self.write_all_tags(tags)?;
        Ok(loaded.len())
    }

    /// Decrypts a space (open): everything returns to the clear, including what it has in the trash.
    pub fn decrypt_space(&self, actor: &Actor, space: Uuid) -> Result<usize> {
        let mut meta = self.check_convertible(actor, space)?;
        if meta.cifratura.is_none() {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-spazio-non-cifrato")));
        }
        if !self.store.is_unlocked(space) {
            return Err(CoreError::Locked(space));
        }
        let _w = lock(&self.writer);
        // Gli slot restano in `space.json` fino alla fine: un'interruzione a metà lascia uno
        // spazio che si riapre, con file cifrati e in chiaro, e «Decifra» lo finisce.
        self.store.begin_decrypt(space);
        lock(&self.index).detach_sealed(space);
        let count = match self.decrypt_files(space) {
            Ok(n) => n,
            Err(e) => {
                // Torna a quello che dice `space.json` (cifrato, ancora aperto), con la cache
                // in memoria riletta dai file.
                self.store.end_decrypt(space);
                let _ = self.store.read_space_meta(space);
                let mut index = lock(&self.index);
                if index.attach_sealed(space, None).is_ok() {
                    let _ = index.sync_space(&self.store, space);
                }
                return Err(e);
            }
        };
        meta.cifratura = None;
        let written = self.store.write_space_meta(&meta);
        self.store.end_decrypt(space);
        written?;
        self.store.lock_space(space);
        let _ = std::fs::remove_file(self.store.space_dir(space).join(SNAPSHOT_FILE));
        self.remember_access(&meta);
        drop(_w);
        self.emit(Event::SpaceRenamed { space });
        self.emit(Event::TreeChanged { space, parent: None });
        Ok(count)
    }

    /// A password for the space (in addition to the keyring), or `None` to remove it. To
    /// set one the space must be open.
    pub fn set_space_password(&self, actor: &Actor, space: Uuid, password: Option<&str>) -> Result<()> {
        self.authorize(actor, Some(space), Permission::SpaceManage)?;
        let _w = lock(&self.writer);
        let mut meta = self.store.read_space_meta(space)?.ok_or_else(|| CoreError::NotFound(cs_i18n::tr!("core-spazio", space = space)))?;
        let c = meta.cifratura.as_mut().ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-spazio-non-cifrato")))?;
        match password {
            Some(pw) => {
                let dek = self.store.space_key(space)?;
                c.slots.set_password(space, &dek, pw).map_err(crypt_err)?;
            }
            None => c.slots.remove_password(),
        }
        self.store.write_space_meta(&meta)?;
        Ok(())
    }
}
