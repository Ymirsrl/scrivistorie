//! What the synchronization (phase 10.7, `docs/sincronizzazione.md`) asks of the
//! core: write here what arrives from the server, with cache, history and
//! events exactly as for a change made outside the app (the open tabs update by
//! themselves). The part that talks to the server lives in the app (`cs-web`).
//!
//! These methods are the narrow sync interface of [`Core`]: creating a space
//! that exists on the server, applying received objects, deletions, media and
//! revisions, exposing the local files and history to send, and notifying the
//! UI of sync-level events (status changes, access revocations, handovers). Only
//! `cs-web` calls them. They check no permission unless they take an [`Actor`].

use cs_crypto::SpaceKey;
use cs_model::{Object, Uuid};
use cs_store::{FileChange, SpaceCrypt, SpaceKind, SpaceMeta};

use crate::{lock, Actor, Core, CoreError, Event, Result, CURRENT_FORMAT};

impl Core {
    /// Creates here a space that exists on the server (empty: the files arrive later). For an
    /// encrypted space the slots (from the server's `space.json`) and its key, already
    /// unlocked, are needed.
    ///
    /// Fails with [`CoreError::Invalid`] when a space with that id already
    /// exists on this computer. For an encrypted space the space is created
    /// unlocked with the given key, and an empty in-memory cache is attached. An
    /// empty or blank name is replaced by the default name, in the current language.
    /// Emits [`Event::SpaceCreated`].
    pub fn create_synced_space(
        &self,
        actor: &Actor,
        id: Uuid,
        name: &str,
        encrypted: Option<(cs_crypto::SpaceSlots, SpaceKey)>,
    ) -> Result<SpaceMeta> {
        let (cifratura, dek) = match encrypted {
            Some((slots, dek)) => (Some(SpaceCrypt { slots, nome: None, ai: None }), Some(dek)),
            None => (None, None),
        };
        let meta = SpaceMeta {
            format: CURRENT_FORMAT,
            id,
            name: if name.trim().is_empty() { cs_i18n::tr!("core-spazio-sincronizzato") } else { name.trim().into() },
            owner: actor.user,
            root_order: Vec::new(),
            kind: SpaceKind::Normal,
            trash: Vec::new(),
            members: Vec::new(),
            grants: Vec::new(),
            ai: Default::default(),
            cifratura,
        };
        {
            let _w = lock(&self.writer);
            // Si guarda sotto il blocco (F10): due giri che creano lo stesso spazio non si
            // sovrascrivono, e una chiave non si apre per uno spazio che c'è già.
            if self.store.read_space_meta(id)?.is_some() {
                return Err(CoreError::Invalid(cs_i18n::tr!("core-spazio-c-gia-questo-computer")));
            }
            if let Some(dek) = dek {
                self.store.unlock_space(id, dek);
                self.store.write_space_meta(&meta)?;
                lock(&self.index).attach_sealed(id, None)?;
            } else {
                self.store.write_space_meta(&meta)?;
            }
            self.remember_access(&meta);
        }
        self.emit(Event::SpaceCreated { space: id });
        Ok(meta)
    }

    /// An object that arrived (already decrypted): it is written like the others (encrypted if
    /// the space is), then cached, with events. No revision is written (they come from the other computer):
    /// only the authors of the changed blocks are updated.
    ///
    /// Delegates to [`Core::apply_synced_object_signed`] without knowing the
    /// signer (the blocks are attributed by what the file says).
    pub fn apply_synced_object(&self, space: Uuid, object: Object) -> Result<()> {
        self.apply_synced_object_signed(space, object, None)
    }

    /// Like [`Core::apply_synced_object`], knowing who signed the version that arrived (the
    /// signature was checked by the app): the changed blocks are theirs, whatever the file says.
    pub fn apply_synced_object_signed(&self, space: Uuid, mut object: Object, signer: Option<Uuid>) -> Result<()> {
        object.prepare().map_err(|e| CoreError::Invalid(e.to_string()))?;
        let id = object.id;
        {
            let _w = lock(&self.writer);
            let prev = self
                .store
                .read_object(space, id)
                .ok()
                .map(|o| crate::history::texts(o.object.body.as_deref().unwrap_or(&[])))
                .unwrap_or_default();
            self.store.write_object(space, &mut object)?;
            // Il segno si mette solo a scrittura riuscita (con il blocco ancora preso, così
            // l'osservatore non vede il file prima del segno): se restasse dopo un errore, la
            // prossima modifica esterna passerebbe per sincronizzata.
            lock(&self.synced_writes).insert(id, (prev, signer));
        }
        self.handle_file_change(FileChange { space, id });
        // Una nota «risolto da…» di chi commenta: vale per il commento a cui risponde.
        if object.type_key == cs_model::COMMENT_TYPE && object.fields.contains_key(cs_model::COMMENT_SETS_STATUS) {
            if let Err(e) = self.apply_status_note(space, &object) {
                tracing::warn!(%space, %id, "nota sullo stato di un commento non applicata: {e}");
            }
        }
        Ok(())
    }

    /// An object deleted on another computer: here it goes to the trash (with its
    /// descendants), so it can be recovered. `false` if it was no longer here.
    pub fn apply_synced_deletion(&self, actor: &Actor, space: Uuid, id: Uuid) -> Result<bool> {
        if lock(&self.index).space_of(id)? != Some(space) {
            return Ok(false);
        }
        // Arriva da chi può: anche in uno spazio ricevuto in sola lettura si applica. I limiti
        // di lettore e commentatore non si tolgono e rimettono (F10: nel frattempo una modifica
        // da qui sarebbe passata, e un ruolo cambiato da un altro giro sarebbe stato riscritto
        // con quello di prima): l'eliminazione semplicemente non li guarda.
        self.trash_object_with(actor, space, id, true)?;
        Ok(true)
    }

    /// An image that arrived, written to disk as it goes there (encrypted for encrypted spaces).
    pub fn apply_synced_media(&self, space: Uuid, name: &str, disk_bytes: &[u8]) -> Result<()> {
        let path = self.store.media_path(space, name).ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-nome-d-immagine-non-valido", name = name)))?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| CoreError::Invalid(e.to_string()))?;
        }
        cs_store::atomic_write(&path, disk_bytes)?;
        Ok(())
    }

    /// Removes a synced image from disk, if it exists (an error is ignored).
    pub fn remove_synced_media(&self, space: Uuid, name: &str) -> Result<()> {
        if let Some(path) = self.store.media_path(space, name) {
            let _ = std::fs::remove_file(path);
        }
        Ok(())
    }

    /// The name of this computer (the one given when linking to the server): it goes into the
    /// new revisions, which with the synced history also reach the other computers.
    pub fn set_device_name(&self, name: Option<String>) {
        *self.device.write().unwrap_or_else(|e| e.into_inner()) = name.filter(|n| !n.trim().is_empty());
    }

    /// The name of this computer, if set.
    pub fn device_name(&self) -> Option<String> {
        self.device.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The objects with a history in this space.
    ///
    /// Returns the ids of the objects that have a revisions file, i.e. that are
    /// part of the synced history (phase 10.9).
    pub fn history_ids_for_sync(&self, space: Uuid) -> Result<Vec<Uuid>> {
        Ok(self.store.history_ids(space)?)
    }

    /// Date and size of the revisions file (when they don't change, the revisions are the
    /// same).
    ///
    /// `None` when the object has no revisions file; the caller uses the two
    /// values as a cheap stamp to skip re-reading the history.
    pub fn revisions_stamp(&self, space: Uuid, id: Uuid) -> Option<(u64, u64)> {
        self.store.revisions_stamp(space, id)
    }

    /// The revisions of an object, in date order, to send to the server.
    pub fn revisions_for_sync(&self, space: Uuid, id: Uuid) -> Result<Vec<cs_store::Revision>> {
        Ok(self.store.read_revisions(space, id)?)
    }

    /// The history blocks with these hashes.
    pub fn history_blocks_for_sync(
        &self,
        space: Uuid,
        id: Uuid,
        wanted: &std::collections::HashSet<cs_model::BlockHash>,
    ) -> Result<std::collections::HashMap<cs_model::BlockHash, cs_model::Block>> {
        Ok(self.store.read_history_blocks(space, id, wanted)?)
    }

    /// Revisions that arrived from another computer (added or changed), and revisions removed
    /// there.
    ///
    /// Merges the incoming revisions into the local revisions file and removes
    /// the given ids; returns whether anything changed. When a change happened,
    /// the cached "last revision" of the object is dropped so it is re-read at
    /// the next occasion.
    pub fn apply_synced_revisions(
        &self,
        space: Uuid,
        id: Uuid,
        incoming: Vec<(cs_store::Revision, Vec<cs_model::Block>)>,
        remove: &[Uuid],
    ) -> Result<bool> {
        let _w = lock(&self.writer);
        let changed = self.store.merge_revisions(space, id, incoming, remove)?;
        if changed {
            // L'ultima revisione può essere cambiata: si rilegge alla prossima occasione.
            lock(&self.history_last).remove(&id);
        }
        Ok(changed)
    }

    /// Name, AI instructions, first-level order and key slots that arrived (`None`: unchanged).
    ///
    /// The slots are written as they are, only for an encrypted space: that they open the same
    /// key is checked by the caller.
    pub fn apply_synced_space_meta(
        &self,
        space: Uuid,
        name: Option<String>,
        ai: Option<String>,
        root_order: Option<Vec<Uuid>>,
        slots: Option<cs_crypto::SpaceSlots>,
    ) -> Result<()> {
        let (renamed, reordered) = {
            let _w = lock(&self.writer);
            let mut meta = self.require_space(space)?;
            let renamed = name.as_ref().is_some_and(|n| !n.trim().is_empty() && *n != meta.name);
            let reordered = root_order.as_ref().is_some_and(|o| *o != meta.root_order);
            let ai_changed = ai.as_ref().is_some_and(|a| *a != meta.ai.istruzioni);
            // Gli slot di uno spazio cifrato (password dello spazio cambiata su un altro
            // computer): quelli del server, se aprono la stessa chiave (lo spazio è aperto).
            let mut slots_changed = false;
            if let (Some(new), Some(c)) = (slots, meta.cifratura.as_mut()) {
                let same = serde_json::to_value(&new).ok() == serde_json::to_value(&c.slots).ok();
                if !same {
                    c.slots = new;
                    slots_changed = true;
                }
            }
            if !(renamed || reordered || ai_changed || slots_changed) {
                return Ok(());
            }
            if let Some(n) = name.filter(|n| !n.trim().is_empty()) {
                meta.name = n;
            }
            if let Some(a) = ai {
                meta.ai.istruzioni = a;
            }
            if let Some(o) = root_order {
                meta.root_order = o;
            }
            self.store.write_space_meta(&meta)?;
            (renamed, reordered)
        };
        if renamed {
            self.emit(Event::SpaceRenamed { space });
        }
        if reordered {
            self.emit(Event::TreeChanged { space, parent: None });
        }
        Ok(())
    }

    /// The space's `space.json` as it is (name and instructions in clear text if the space is
    /// open): to send to the server.
    ///
    /// Fails with [`CoreError::NotFound`] when the space does not exist.
    pub fn space_meta_for_sync(&self, space: Uuid) -> Result<SpaceMeta> {
        self.require_space(space)
    }

    /// The ids of the objects of a space, from the files on disk.
    ///
    /// It reflects the files that exist right now; what was moved to the trash is in
    /// another space and is not listed. Errors from the store propagate.
    pub fn object_ids_on_disk(&self, space: Uuid) -> Result<Vec<Uuid>> {
        Ok(self.store.list_objects(space)?)
    }

    /// The path of an object's file (whether it exists or not).
    pub fn object_path_for_sync(&self, space: Uuid, id: Uuid) -> std::path::PathBuf {
        self.store.object_path(space, id)
    }

    /// The media folder of a space.
    pub fn media_dir(&self, space: Uuid) -> std::path::PathBuf {
        self.store.media_dir(space)
    }

    /// An object read from disk (in clear text even if the space is encrypted but open).
    pub fn read_object_for_sync(&self, space: Uuid, id: Uuid) -> Result<Object> {
        Ok(self.store.read_object(space, id)?.object)
    }

    /// An image in clear text (an encrypted space must be open).
    pub fn read_media_for_sync(&self, space: Uuid, name: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.store.read_media(space, name)?.map(|(_, b)| b))
    }

    /// Notifies the open windows that the sync state of a space changed.
    pub fn notify_sync_status(&self, space: Uuid) {
        self.emit(Event::SyncStatus { space });
    }

    /// Notifies the open windows that access to a received space (or to some of its documents)
    /// was revoked: before deleting the copy, so those who have it open know why it closes.
    pub fn notify_access_revoked(&self, space: Uuid, name: String, owner: Option<String>, ids: Vec<Uuid>, whole: bool, deleted: bool) {
        self.emit(Event::AccessRevoked { space, name, owner, ids, whole, deleted });
    }

    /// Notifies the open windows that a space handed over on exit now belongs to whoever
    /// accepted it: before deleting the copy.
    pub fn notify_space_handed_over(&self, space: Uuid, name: String, to: Option<String>) {
        self.emit(Event::SpaceHandedOver { space, name, to });
    }

    /// Notifies the open windows that the sync offers changed.
    pub fn notify_sync_offers(&self) {
        self.emit(Event::SyncOffers);
    }

    /// Permanently deletes, without the trash, the copy of a space whose access was revoked.
    ///
    /// First removes every cached object of the space from the index, then
    /// deletes the whole space from the store; afterwards a
    /// [`Event::SpaceDeleted`] is emitted. The writer lock is held for the whole
    /// deletion, the index lock only for each single call.
    pub fn purge_received_space(&self, space: Uuid) -> Result<()> {
        {
            let _w = lock(&self.writer);
            // L'elenco prima: il lucchetto dell'indice non resta preso nel ciclo.
            let objects = lock(&self.index).objects_in_space(space)?;
            for o in objects {
                lock(&self.index).remove_object(o.id)?;
            }
            self.store.delete_space(space)?;
        }
        self.emit(Event::SpaceDeleted { space });
        Ok(())
    }

    /// Permanently deletes, without the trash, received documents (with their descendants)
    /// that can no longer be read. Returns the deleted ones (the others were already gone).
    pub fn purge_received_objects(&self, space: Uuid, ids: &[Uuid]) -> Result<Vec<Uuid>> {
        let actor = Actor::local();
        let mut out = Vec::new();
        for id in ids {
            if self.apply_synced_deletion(&actor, space, *id)? {
                out.push(*id);
            }
        }
        for id in &out {
            self.purge_object(&actor, *id)?;
        }
        Ok(out)
    }

    /// The key of an open encrypted space.
    ///
    /// Fails when the space is not encrypted, locked, or its key is not
    /// available to this process.
    pub fn space_key(&self, space: Uuid) -> Result<SpaceKey> {
        Ok(self.store.space_key(space)?)
    }

    /// Whether the space is encrypted.
    ///
    /// Always `false` for clear-text spaces; independent of whether the
    /// encrypted space is currently unlocked.
    pub fn is_encrypted_space(&self, space: Uuid) -> bool {
        self.store.is_encrypted(space)
    }

    /// Whether the space is currently unlocked.
    ///
    /// The sync engine uses this to decide whether a synced encrypted space can
    /// be read and written now (a locked space waits until it is opened).
    pub fn is_space_unlocked(&self, space: Uuid) -> bool {
        self.store.is_unlocked(space)
    }
}
