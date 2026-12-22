//! The trash: a system space (`kind: trash`), never deletable; the local one is created at
//! startup, those of the accounts at the first use.
//!
//! Moving an object to the trash moves its files and those of all its descendants into the
//! trash's folder, and the trash remembers where they came from ([`TrashEntry`]). From there
//! they are restored (into the same space, under the same parent when it still exists, in the
//! same position) or deleted for good: by hand, by emptying the trash, or after [`TRASH_DAYS`]
//! days. Nothing is created or modified in the trash.
//!
//! Each user has their own trash: deleted objects end up in the trash of the space's owner,
//! even when an editor deleted them, and only the owner restores or permanently deletes them.
//! Locally (in the app) the trash is a **single** one, whatever the owner written in the
//! spaces (a folder previously used with accounts has several): at startup the extra trashes
//! are merged into it ([`merge_trashes`]). In the trash the entries are shown grouped by
//! their space of origin, and the trash can also be emptied one space at a time
//! ([`Core::empty_trash_from`]).
//!
//! Deleting a space moves all its first-level objects to the trash (each one an entry, with
//! its descendants) and then removes the space's folder. Restoring one of those objects makes
//! the space come back with the same id and the same name.

use std::time::{SystemTime, UNIX_EPOCH};

use cs_model::{Object, RelTarget, Uuid, CURRENT_FORMAT, REL_CHILDREN};
use cs_store::{SpaceKind, SpaceMeta, TrashEntry};

use crate::{lock, Actor, Core, CoreError, Event, Permission, Result};

/// Days after which an object in the trash is deleted for good.
pub const TRASH_DAYS: u64 = 30;

/// The display name of the trash space.
pub const TRASH_NAME: &str = "Cestino";

/// Seconds since the Unix epoch, used for `trashed_at` and the expiry check; `0` when the
/// clock is before the epoch.
fn now_unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Locally, merges all the trashes into one (the local user's trash, or the first found one),
/// moving the files as they are (even encrypted: no keys are needed, the bytes are just
/// relocated). Run at startup, before the cache is aligned. Returns how many trashes
/// disappeared (the entries, media and objects of each extra trash are appended to the main
/// one).
pub(crate) fn merge_trashes(store: &cs_store::Store) -> Result<usize> {
    let mut trashes = Vec::new();
    for id in store.list_spaces()? {
        if let Some(meta) = store.read_space_meta(id)? {
            if meta.kind == SpaceKind::Trash {
                trashes.push(meta);
            }
        }
    }
    if trashes.is_empty() || (trashes.len() == 1 && trashes[0].owner.is_nil()) {
        return Ok(0);
    }
    let keep = trashes.iter().position(|t| t.owner.is_nil()).unwrap_or(0);
    let mut main = trashes.remove(keep);
    main.owner = Uuid::nil();
    store.write_space_meta(&main)?;
    let gone = trashes.len();
    for t in trashes {
        for name in store.list_media(t.id)? {
            store.copy_media_raw(t.id, main.id, &name)?;
        }
        for id in store.list_objects(t.id)? {
            store.move_object_raw(t.id, main.id, id)?;
            store.move_history(t.id, main.id, id)?;
        }
        for e in t.trash {
            if !main.trash.iter().any(|x| x.id == e.id) {
                main.trash.push(e);
            }
        }
        for r in t.root_order {
            if !main.root_order.contains(&r) {
                main.root_order.push(r);
            }
        }
        // Prima le voci al sicuro nel cestino che resta, poi via l'altro.
        store.write_space_meta(&main)?;
        store.delete_space(t.id)?;
    }
    tracing::info!(uniti = gone, voci = main.trash.len(), "cestini uniti in uno");
    Ok(gone)
}

impl Core {
    /// The trash a deletion in the spaces of `owner` lands in: the owner themself when roles
    /// are in use, the local `Uuid::nil` trash otherwise (locally there is a single trash).
    fn trash_owner(&self, owner: Uuid) -> Uuid {
        if self.auth.uses_roles() {
            owner
        } else {
            Uuid::nil()
        }
    }

    /// The trash for the given owner, creating it (as a [`SpaceKind::Trash`] space named
    /// [`TRASH_NAME`]) when it does not exist yet.
    pub(crate) fn ensure_trash(&self, owner: Uuid) -> Result<SpaceMeta> {
        let owner = self.trash_owner(owner);
        let _w = lock(&self.writer);
        if let Some(meta) = self.find_trash(owner)? {
            return Ok(meta);
        }
        let meta = SpaceMeta {
            format: CURRENT_FORMAT,
            id: cs_model::new_id(),
            name: TRASH_NAME.into(),
            owner,
            root_order: Vec::new(),
            kind: SpaceKind::Trash,
            trash: Vec::new(),
            members: Vec::new(),
            grants: Vec::new(),
            ai: Default::default(),
            cifratura: None,
        };
        self.store.write_space_meta(&meta)?;
        self.remember_access(&meta);
        Ok(meta)
    }

    /// The trash spaces of all users (their metadata).
    pub(crate) fn trashes(&self) -> Result<Vec<SpaceMeta>> {
        let mut out = Vec::new();
        for id in self.store.list_spaces()? {
            if let Some(meta) = self.store.read_space_meta(id)? {
                if meta.kind == SpaceKind::Trash {
                    out.push(meta);
                }
            }
        }
        Ok(out)
    }

    /// The trash of `owner`, if one exists; none when that owner never deleted anything.
    pub(crate) fn find_trash(&self, owner: Uuid) -> Result<Option<SpaceMeta>> {
        let owner = self.trash_owner(owner);
        Ok(self.trashes()?.into_iter().find(|m| m.owner == owner))
    }

    /// The current actor's trash: created if missing, then authorized for reading.
    pub fn trash(&self, actor: &Actor) -> Result<SpaceMeta> {
        let meta = self.ensure_trash(actor.user)?;
        self.authorize(actor, Some(meta.id), Permission::SpaceRead)?;
        Ok(meta)
    }

    /// Loads `space` and errors `Invalid` when it is the trash, where nothing is created or
    /// modified (restore instead); used by every mutation of a space.
    pub(crate) fn require_writable(&self, space: Uuid) -> Result<SpaceMeta> {
        let meta = self.require_space(space)?;
        if meta.kind == SpaceKind::Trash {
            return Err(CoreError::Invalid(
                cs_i18n::tr!("core-cestino-non-modifica-nulla-ripristina"),
            ));
        }
        Ok(meta)
    }

    /// The object and all its descendants in traversal order, parents before children, each
    /// followed by its comments (even detached ones): comments move and restore with their
    /// object. Cyclic links are guarded by a `seen` set.
    pub(crate) fn subtree(&self, space: Uuid, id: Uuid) -> Result<Vec<Object>> {
        let mut out = Vec::new();
        let mut stack = vec![id];
        let mut seen = std::collections::HashSet::new();
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            out.push(self.load(space, id)?);
            let (children, comments) = {
                let index = lock(&self.index);
                (index.children(space, Some(id))?, index.comments_for_object(space, id)?)
            };
            for c in comments {
                if seen.insert(c.id) {
                    out.push(self.load(space, c.id)?);
                }
            }
            stack.extend(children.iter().rev().map(|c| c.info.id));
        }
        Ok(out)
    }

    /// Moves the objects' files from one space to another (history kept as is) and updates
    /// the cache; see [`relocate_with`](Self::relocate_with).
    fn relocate(&self, from: Uuid, to: Uuid, objects: &mut [Object]) -> Result<()> {
        self.relocate_with(from, to, objects, false)
    }

    /// Like [`relocate`](Self::relocate), but with `reseal` the history is rewritten with the
    /// keys of the destination space — used when moving between two real spaces and one is
    /// encrypted (the trash instead keeps it as is, with the source space's keys). Images are
    /// copied, never moved: the source space stays coherent for other objects using them.
    fn relocate_with(&self, from: Uuid, to: Uuid, objects: &mut [Object], reseal: bool) -> Result<()> {
        // Le immagini si copiano (non si spostano): un file non cambia mai, e lo spazio di
        // partenza resta coerente anche se altri oggetti le usano.
        self.copy_media_of(from, to, objects)?;
        let mut written = Vec::with_capacity(objects.len());
        for o in objects.iter_mut() {
            let outcome = self.store.write_object_deferred(to, o)?;
            lock(&self.index).index_object(to, o, outcome.file_hash, outcome.sealed)?;
            written.push(o.id);
        }
        // Prima i file nuovi al sicuro, poi si tolgono i vecchi: un'interruzione lascia doppioni,
        // mai oggetti persi.
        self.store.sync_objects(to, &written)?;
        for id in written {
            self.store.delete_object(from, id)?;
            // La cronologia segue l'oggetto (nel cestino e di ritorno, in un altro spazio).
            if reseal {
                self.reseal_history(from, to, id)?;
            } else {
                self.store.move_history(from, to, id)?;
            }
        }
        Ok(())
    }

    /// Rewrites an object's history into another space, opening the revisions with the source
    /// keys and sealing them with the destination's (or in clear); the source history is
    /// deleted at the end.
    fn reseal_history(&self, from: Uuid, to: Uuid, id: Uuid) -> Result<()> {
        let revs = self.store.read_revisions(from, id)?;
        if !revs.is_empty() {
            let wanted: std::collections::HashSet<_> = revs.iter().flat_map(|r| r.blocks.iter().copied()).collect();
            let blocks = self.store.read_history_blocks(from, id, &wanted)?;
            self.store.replace_history(to, id, &revs, &blocks)?;
        }
        let state = self.store.read_history_state(from, id)?;
        if state != Default::default() {
            self.store.write_history_state(to, id, &state)?;
        }
        self.store.delete_history(from, id)?;
        Ok(())
    }

    /// Moves an object, with its descendants and their comments, to a different space: under
    /// `new_parent` (of that space) or at the top level, at the given position or at the end.
    /// The images used are copied; the history goes with the object (re-encrypted when one of
    /// the two spaces is encrypted, so both must be open). Within the same space use
    /// [`move_object`](Self::move_object).
    ///
    /// Requires `ObjectDelete` on the source and `ObjectCreate` on the destination. Taking
    /// something away from a space received without the permission to export is refused, like
    /// a copy ([`CoreError::NotExportable`]). Errors `Locked` when an encrypted space is not
    /// open.
    pub fn move_to_space(
        &self,
        actor: &Actor,
        from: Uuid,
        id: Uuid,
        to: Uuid,
        new_parent: Option<Uuid>,
        position: Option<usize>,
    ) -> Result<()> {
        if from == to {
            return self.move_object(actor, from, id, new_parent, position);
        }
        // Portare via da uno spazio ricevuto senza il permesso di esportare è una copia.
        self.require_exportable(from)?;
        self.move_between(actor, from, id, to, new_parent, position)
    }

    /// Like [`move_to_space`](Self::move_to_space), at the end of the first level of `to`, for
    /// a received document that its owner is handing over to us: the export permission is not
    /// needed, because the owner offered this very document. The caller must have checked that
    /// the offer exists.
    pub fn move_handed_over(&self, actor: &Actor, from: Uuid, id: Uuid, to: Uuid) -> Result<()> {
        self.move_between(actor, from, id, to, None, None)
    }

    /// The move between two different spaces, shared by [`move_to_space`](Self::move_to_space)
    /// and [`move_handed_over`](Self::move_handed_over): everything but the check on the export
    /// permission.
    fn move_between(
        &self,
        actor: &Actor,
        from: Uuid,
        id: Uuid,
        to: Uuid,
        new_parent: Option<Uuid>,
        position: Option<usize>,
    ) -> Result<()> {
        // Via da dove sta, e dove arriva si deve poter creare.
        self.authorize_on(actor, from, Some(id), Permission::ObjectDelete)?;
        self.authorize_on(actor, to, new_parent, Permission::ObjectCreate)?;
        for s in [from, to] {
            if self.store.is_encrypted(s) && !self.store.is_unlocked(s) {
                return Err(CoreError::Locked(s));
            }
        }
        let _w = lock(&self.writer);
        let mut from_meta = self.require_writable(from)?;
        let mut to_meta = self.require_writable(to)?;
        self.load(from, id)?;
        if let Some(np) = new_parent {
            if lock(&self.index).space_of(np)? != Some(to) {
                return Err(CoreError::NotFound(cs_i18n::tr!("core-oggetto-nello-spazio-arrivo", np = np)));
            }
        }
        let mut objects = self.subtree(from, id)?;
        // Si toglie dal genitore (o dal primo livello).
        let parent = lock(&self.index).parent_of(id)?;
        match parent {
            Some(pid) => {
                let mut p = self.load(from, pid)?;
                crate::remove_child(&mut p, id);
                self.persist(actor, from, &mut p)?;
            }
            None => {
                if from_meta.root_order.contains(&id) {
                    from_meta.root_order.retain(|r| *r != id);
                    self.store.write_space_meta(&from_meta)?;
                }
            }
        }
        let reseal = self.store.is_encrypted(from) || self.store.is_encrypted(to);
        self.relocate_with(from, to, &mut objects, reseal)?;
        match new_parent {
            Some(np) => {
                let mut p = self.load(to, np)?;
                let children = p.rel.entry(REL_CHILDREN.into()).or_default();
                let at = position.unwrap_or(children.len()).min(children.len());
                children.insert(at, RelTarget::Id(id));
                self.persist(actor, to, &mut p)?;
            }
            None => {
                let mut roots = lock(&self.index).children(to, None)?;
                crate::order_roots(&mut roots, &to_meta.root_order);
                let mut order: Vec<Uuid> = roots.iter().map(|r| r.info.id).filter(|r| *r != id).collect();
                let at = position.unwrap_or(order.len()).min(order.len());
                order.insert(at, id);
                to_meta.root_order = order;
                self.store.write_space_meta(&to_meta)?;
            }
        }
        // Arrivato in uno spazio cifrato: il testo che stava nella cache in chiaro si toglie anche
        // dalle pagine libere del database (come cifrando uno spazio esistente).
        if self.store.is_encrypted(to) && !self.store.is_encrypted(from) {
            lock(&self.index).scrub()?;
        }
        drop(_w);
        let _ = self.save_snapshot(from);
        let _ = self.save_snapshot(to);
        for o in &objects {
            self.emit(Event::ObjectDeleted { space: from, id: o.id, parent: if o.id == id { parent } else { None } });
        }
        self.emit(Event::TreeChanged { space: from, parent });
        self.emit(Event::TreeChanged { space: to, parent: new_parent });
        tracing::info!(%from, %to, %id, oggetti = objects.len(), "spostato in un altro spazio");
        Ok(())
    }

    /// Moves an object, with all its descendants and comments, to the trash of its space's
    /// owner, recording a [`TrashEntry`] with the origin, the parent and the position so the
    /// object can be restored exactly. Requires `ObjectDelete`, checked again under the writer
    /// lock (F10): a permission taken away while waiting for the lock counts.
    pub fn trash_object(&self, actor: &Actor, space: Uuid, id: Uuid) -> Result<TrashEntry> {
        self.trash_object_with(actor, space, id, false)
    }

    /// The body of [`Core::trash_object`]. With `ignore_remote_caps` (an object deleted on
    /// another computer, [`Core::apply_synced_deletion`]) the reader/commenter limits of a
    /// received space or document don't apply: the deletion comes from someone who could. The
    /// limits are not lifted for that, so other calls never see the space writable.
    pub(crate) fn trash_object_with(&self, actor: &Actor, space: Uuid, id: Uuid, ignore_remote_caps: bool) -> Result<TrashEntry> {
        let check = || {
            let ok = if ignore_remote_caps && !self.auth.uses_roles() {
                self.auth.allows(actor, Some(space), None, Permission::ObjectDelete)
            } else {
                self.allows_on(actor, space, Some(id), Permission::ObjectDelete)
            };
            if ok { Ok(()) } else { Err(CoreError::Forbidden) }
        };
        // Un primo controllo prima di creare il cestino; quello che conta è sotto il blocco.
        check()?;
        let owner = self.require_writable(space)?.owner;
        let trash = self.ensure_trash(owner)?;
        let _w = lock(&self.writer);
        check()?;
        let mut meta = self.require_writable(space)?;
        let mut objects = self.subtree(space, id)?;
        let parent = lock(&self.index).parent_of(id)?;
        // Si toglie dal genitore (o dal primo livello), ricordando la posizione.
        let position = match parent {
            Some(pid) => {
                let mut p = self.load(space, pid)?;
                let pos = p.rel.get(REL_CHILDREN).and_then(|c| c.iter().position(|t| t.id() == id));
                crate::remove_child(&mut p, id);
                self.persist(actor, space, &mut p)?;
                pos
            }
            None => {
                let mut roots = lock(&self.index).children(space, None)?;
                crate::order_roots(&mut roots, &meta.root_order);
                let pos = roots.iter().position(|r| r.info.id == id);
                if meta.root_order.contains(&id) {
                    meta.root_order.retain(|r| *r != id);
                    self.store.write_space_meta(&meta)?;
                }
                pos
            }
        };
        self.relocate(space, trash.id, &mut objects)?;
        let entry = TrashEntry {
            id,
            from_space: space,
            from_space_name: meta.name.clone(),
            from_parent: parent,
            position,
            trashed_at: now_unix(),
            count: objects.iter().filter(|o| !o.is_comment()).count(),
            cifratura: None,
        };
        let mut trash = self.require_space(trash.id)?;
        trash.trash.push(entry.clone());
        self.store.write_space_meta(&trash)?;
        for o in &objects {
            self.emit(Event::ObjectDeleted {
                space,
                id: o.id,
                parent: if o.id == id { parent } else { None },
            });
        }
        self.emit(Event::TreeChanged { space, parent });
        self.emit(Event::TreeChanged { space: trash.id, parent: None });
        Ok(entry)
    }

    /// Deletes a space: all its first-level objects go to the trash (one entry per root, with
    /// its descendants), then the space folder is removed. The trash itself is never deleted.
    /// Returns how many objects moved to the trash.
    ///
    /// Trash entries coming from an encrypted space keep that space's keys in `cifratura`, so
    /// their contents can be restored (still encrypted) even after a restart.
    pub fn delete_space(&self, actor: &Actor, space: Uuid) -> Result<usize> {
        self.authorize(actor, Some(space), Permission::SpaceManage)?;
        let meta = self.require_space(space)?;
        if meta.kind == SpaceKind::Trash {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-cestino-non-puo-eliminare")));
        }
        let mut roots = lock(&self.index).children(space, None)?;
        crate::order_roots(&mut roots, &meta.root_order);
        // Dall'ultimo al primo: ognuno ricorda la sua posizione, così ripristinandoli tornano
        // nell'ordine di prima.
        let mut moved = 0;
        for r in roots.iter().rev() {
            moved += self.trash_object(actor, space, r.info.id)?.count;
        }
        {
            let _w = lock(&self.writer);
            // Oggetti rimasti fuori dall'albero (file orfani): via anche loro dalla cache.
            let orphans = lock(&self.index).objects_in_space(space)?;
            for o in orphans {
                lock(&self.index).remove_object(o.id)?;
            }
            // Uno spazio cifrato: le sue chiavi stanno solo in `space.json`, che sta per sparire.
            // Le voci del cestino che vengono da lì se le tengono (chiuse come prima), così ciò
            // che contengono si ripristina, cifrato, anche dopo un riavvio.
            // (Uno spazio in chiaro toglie quelle di un'eliminazione di prima, ormai superate.)
            for mut t in self.trashes()? {
                let mut changed = false;
                for e in t.trash.iter_mut().filter(|e| e.from_space == space && e.cifratura != meta.cifratura) {
                    e.cifratura = meta.cifratura.clone();
                    changed = true;
                }
                if changed {
                    self.store.write_space_meta(&t)?;
                }
            }
            self.store.delete_space(space)?;
        }
        self.emit(Event::SpaceDeleted { space });
        Ok(moved)
    }

    /// Brings a trash object back where it was: into the same space, under the same parent
    /// when it still exists (otherwise at the top level), in the same position. When the
    /// space was deleted in the meantime it is recreated with the same id and name. Returns
    /// the destination space id.
    ///
    /// Errors `NotFound` when the entry is not in the trash, and `Locked` when a recreated
    /// encrypted space cannot be opened right away.
    pub fn restore_object(&self, actor: &Actor, id: Uuid) -> Result<Uuid> {
        let trash = self.ensure_trash(actor.user)?;
        let _w = lock(&self.writer);
        let mut trash = self.require_space(trash.id)?;
        let Some(at) = trash.trash.iter().position(|e| e.id == id) else {
            return Err(CoreError::NotFound(cs_i18n::tr!("core-oggetto-cestino", id = id)));
        };
        let entry = trash.trash[at].clone();
        let space = entry.from_space;
        // Lo spazio è stato eliminato nel frattempo: rinasce con lo stesso id e nome, di chi
        // ripristina (il cestino è suo, e lo spazio era suo).
        let recreated = self.store.read_space_meta(space)?.is_none();
        if !recreated {
            self.authorize(actor, Some(space), Permission::ObjectCreate)?;
        }
        if recreated {
            let meta = SpaceMeta {
                format: CURRENT_FORMAT,
                id: space,
                name: entry.from_space_name.clone(),
                owner: actor.user,
                root_order: Vec::new(),
                kind: SpaceKind::Normal,
                trash: Vec::new(),
                members: Vec::new(),
                grants: Vec::new(),
                ai: Default::default(),
                cifratura: entry.cifratura.clone(),
            };
            // Uno spazio cifrato rinasce con le sue chiavi (e il suo nome, nella busta).
            self.store.recreate_sealed_space_meta(&meta)?;
            let meta = self.require_space(space)?;
            self.remember_access(&meta);
            if meta.cifratura.is_some() && !self.store.is_unlocked(space) {
                // Le chiavi non sono in memoria (per esempio dopo un riavvio): lo spazio torna
                // chiuso; aperto, il ripristino si rifà.
                self.emit(Event::SpaceCreated { space });
                return Err(CoreError::Locked(space));
            }
        }
        let mut meta = self.require_writable(space)?;
        let mut objects = self.subtree(trash.id, id)?;
        self.relocate(trash.id, space, &mut objects)?;
        // Il genitore c'è ancora, nello stesso spazio?
        let parent =
            entry.from_parent.filter(|p| lock(&self.index).space_of(*p).ok().flatten() == Some(space));
        match parent {
            Some(pid) => {
                let mut p = self.load(space, pid)?;
                let children = p.rel.entry(REL_CHILDREN.into()).or_default();
                let pos = entry.position.unwrap_or(children.len()).min(children.len());
                children.insert(pos, RelTarget::Id(id));
                self.persist(actor, space, &mut p)?;
            }
            None => {
                let mut roots = lock(&self.index).children(space, None)?;
                crate::order_roots(&mut roots, &meta.root_order);
                let mut order: Vec<Uuid> = roots.iter().map(|r| r.info.id).filter(|r| *r != id).collect();
                // Era al primo livello: torna al suo posto; il genitore non c'è più: in fondo.
                let pos = match entry.from_parent {
                    None => entry.position.unwrap_or(order.len()).min(order.len()),
                    Some(_) => order.len(),
                };
                order.insert(pos, id);
                meta.root_order = order;
                self.store.write_space_meta(&meta)?;
            }
        }
        trash.trash.remove(at);
        self.store.write_space_meta(&trash)?;
        if recreated {
            self.emit(Event::SpaceCreated { space });
        }
        // Per chi li ha aperti dal cestino, lì non ci sono più.
        for o in &objects {
            self.emit(Event::ObjectDeleted { space: trash.id, id: o.id, parent: None });
        }
        self.emit(Event::TreeChanged { space, parent });
        self.emit(Event::TreeChanged { space: trash.id, parent: None });
        Ok(space)
    }

    /// Permanently deletes a trash object with its descendants and comments. Requires
    /// `ObjectDelete` on the trash; returns how many objects were removed.
    pub fn purge_object(&self, actor: &Actor, id: Uuid) -> Result<usize> {
        let trash = self.ensure_trash(actor.user)?;
        self.authorize(actor, Some(trash.id), Permission::ObjectDelete)?;
        let _w = lock(&self.writer);
        self.purge_locked(trash.id, id)
    }

    /// Permanently deletes a trash object with its descendants, deleting the files and the
    /// history and removing the cache entries; the writer lock is assumed held. Returns how
    /// many objects were removed (comments excluded from the count).
    fn purge_locked(&self, trash_id: Uuid, id: Uuid) -> Result<usize> {
        let mut trash = self.require_space(trash_id)?;
        let objects = self.subtree(trash_id, id)?;
        for o in &objects {
            self.store.delete_object(trash_id, o.id)?;
            self.store.delete_history(trash_id, o.id)?;
            lock(&self.index).remove_object(o.id)?;
            self.emit(Event::ObjectDeleted { space: trash_id, id: o.id, parent: None });
        }
        trash.trash.retain(|e| e.id != id);
        trash.root_order.retain(|r| *r != id);
        self.store.write_space_meta(&trash)?;
        self.emit(Event::TreeChanged { space: trash_id, parent: None });
        Ok(objects.iter().filter(|o| !o.is_comment()).count())
    }

    /// Empties the trash, also deleting stray files that ended up there without an entry.
    /// Returns how many objects were deleted. Requires `ObjectDelete` on the trash.
    pub fn empty_trash(&self, actor: &Actor) -> Result<usize> {
        let trash = self.ensure_trash(actor.user)?;
        self.authorize(actor, Some(trash.id), Permission::ObjectDelete)?;
        let _w = lock(&self.writer);
        // Anche eventuali file finiti nel cestino senza passare da qui.
        let all = lock(&self.index).objects_in_space(trash.id)?;
        let count = all.iter().filter(|o| o.type_key != cs_model::COMMENT_TYPE).count();
        for o in &all {
            self.store.delete_object(trash.id, o.id)?;
            self.store.delete_history(trash.id, o.id)?;
            lock(&self.index).remove_object(o.id)?;
            self.emit(Event::ObjectDeleted { space: trash.id, id: o.id, parent: None });
        }
        let mut meta = self.require_space(trash.id)?;
        meta.trash.clear();
        meta.root_order.clear();
        self.store.write_space_meta(&meta)?;
        self.emit(Event::TreeChanged { space: trash.id, parent: None });
        Ok(count)
    }

    /// Empties the part of the trash coming from a space (even a deleted one), by purging each
    /// of its entries. Returns how many objects were deleted. Requires `ObjectDelete`.
    pub fn empty_trash_from(&self, actor: &Actor, from_space: Uuid) -> Result<usize> {
        let trash = self.ensure_trash(actor.user)?;
        self.authorize(actor, Some(trash.id), Permission::ObjectDelete)?;
        let _w = lock(&self.writer);
        let ids: Vec<Uuid> = trash.trash.iter().filter(|e| e.from_space == from_space).map(|e| e.id).collect();
        let mut n = 0;
        for id in ids {
            n += self.purge_locked(trash.id, id)?;
        }
        Ok(n)
    }

    /// Deletes the objects that have been in the trash for more than [`TRASH_DAYS`] days.
    /// Returns how many objects were deleted.
    pub fn purge_expired_trash(&self) -> Result<usize> {
        self.purge_older_than(now_unix().saturating_sub(TRASH_DAYS * 86_400))
    }

    /// Deletes the trash objects whose `trashed_at` is older than `limit` (Unix seconds),
    /// across all trashes. Returns how many objects were deleted.
    pub(crate) fn purge_older_than(&self, limit: u64) -> Result<usize> {
        let _w = lock(&self.writer);
        let mut n = 0;
        for trash in self.trashes()? {
            let expired: Vec<Uuid> = trash.trash.iter().filter(|e| e.trashed_at < limit).map(|e| e.id).collect();
            for id in expired {
                n += self.purge_locked(trash.id, id)?;
            }
        }
        Ok(n)
    }
}
