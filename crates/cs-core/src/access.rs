//! Who can do what: roles in the space and roles on the documents.
//!
//! The role of a user on a document is the strongest among:
//! - the role in the space (owner or member, in `space.json` → `members`);
//! - the roles on the document or on one of its ancestors in the tree (`space.json` →
//!   `grants`): a role given to a document applies to all its descendants.
//!
//! The document roles add, never subtract: a space editor stays an editor where they have a
//! weaker role too. Whoever only has roles on documents sees the space, but only those
//! documents with their descendants.

use std::collections::{HashMap, HashSet, VecDeque};

use cs_model::Uuid;
use cs_store::{Grant, Member, Role, SpaceMeta};

use crate::{lock, Actor, Core, CoreError, Event, Permission, Result};

/// Owner, members and document roles of a space, remembered in memory.
///
/// This is the in-memory cache of the `space.json` data; it is refreshed by
/// [`Core::remember_access`] after every write to that file and lazily on first access.
#[derive(Debug, Clone)]
pub(crate) struct SpaceAccess {
    /// The id of the space owner.
    pub owner: Uuid,
    /// The space members (owner excluded), with their role.
    pub members: Vec<Member>,
    /// The roles granted on single documents, which cascade to the descendants.
    pub grants: Vec<Grant>,
}

/// The strongest of the two roles (in `Role` order, the strongest is the lesser).
fn strongest(a: Option<Role>, b: Role) -> Role {
    match a {
        Some(x) if x <= b => x,
        _ => b,
    }
}

/// Who has access to a document, and where it comes from.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ObjectAccess {
    /// The owner of the space.
    pub owner: Uuid,
    /// The space members: they apply to all the documents.
    pub space_members: Vec<Member>,
    /// The roles granted to the ancestors, from the closest: (ancestor, user, role).
    pub inherited: Vec<Grant>,
    /// The roles granted to this document itself.
    pub direct: Vec<Member>,
}

impl Core {
    /// Owner, members and document roles (from memory, or from `space.json`).
    ///
    /// Returns the in-memory [`SpaceAccess`] when cached; otherwise reads and stores the
    /// space metadata from disk. `None` when the space does not exist.
    pub(crate) fn access_of(&self, space: Uuid) -> Option<SpaceAccess> {
        if let Some(a) = self.access.read().unwrap_or_else(|e| e.into_inner()).get(&space) {
            return Some(a.clone());
        }
        let meta = self.store.read_space_meta(space).ok().flatten()?;
        self.remember_access(&meta);
        Some(SpaceAccess { owner: meta.owner, members: meta.members, grants: meta.grants })
    }

    /// Updates what is remembered, after writing `space.json`.
    ///
    /// Stashes the fresh metadata in the in-memory cache so the following reads don't hit
    /// the disk. Call this after every modification of the space metadata.
    pub(crate) fn remember_access(&self, meta: &SpaceMeta) {
        self.access.write().unwrap_or_else(|e| e.into_inner()).insert(
            meta.id,
            SpaceAccess { owner: meta.owner, members: meta.members.clone(), grants: meta.grants.clone() },
        );
    }

    /// In the app (local mode), the role held on the server in a space shared by someone else
    /// (phase 10.8): `None` removes it. It counts only when it limits, i.e. for «reader» and
    /// «commenter»: as editor in the app one writes as always (changes merge with others').
    /// `true` if it changed.
    ///
    /// Non-reader/commenter roles are filtered out: they can never limit locally. Returns
    /// whether the stored role actually changed (which callers use to emit an event).
    pub fn set_remote_role(&self, space: Uuid, role: Option<Role>) -> bool {
        let role = role.filter(|r| matches!(r, Role::Reader | Role::Commenter));
        let mut caps = self.remote_caps.write().unwrap_or_else(|e| e.into_inner());
        let before = caps.get(&space).copied();
        match role {
            Some(r) => caps.insert(space, r),
            None => caps.remove(&space),
        };
        before != role
    }

    /// In the app: does whoever shared the space (or some of its documents) allow exporting,
    /// copying and duplicating? Without it, export, packages, copies and moves to another
    /// space are refused (the editor also blocks copy and cut). `true` if it changed.
    ///
    /// `allowed = false` records the space in the `no_export` set; `true` removes it. Returns
    /// whether the set actually changed.
    pub fn set_remote_export(&self, space: Uuid, allowed: bool) -> bool {
        let mut set = self.no_export.write().unwrap_or_else(|e| e.into_inner());
        if allowed { set.remove(&space) } else { set.insert(space) }
    }

    /// Whether you can export (copy, duplicate, take elsewhere) from the space.
    ///
    /// On the server `no_export` is always empty, so this is `true`; in the app it mirrors
    /// the sharing permission set with [`set_remote_export`](Self::set_remote_export).
    pub fn can_export(&self, space: Uuid) -> bool {
        !self.no_export.read().unwrap_or_else(|e| e.into_inner()).contains(&space)
    }

    /// Like [`can_export`](Self::can_export), as an error.
    ///
    /// Returns [`CoreError::NotExportable`] when exporting is disallowed for the space.
    pub fn require_exportable(&self, space: Uuid) -> Result<()> {
        if self.can_export(space) { Ok(()) } else { Err(CoreError::NotExportable(space)) }
    }

    /// In the app, for received documents (phase 10.8b): the role on each one (the objects of
    /// the shared branch, as the sharing file gives them). An object that is not there takes
    /// the role of the first ancestor that is (a child created here). Empty: no per-document
    /// limit. `true` if it changed.
    ///
    /// Stores a whole per-space map; an empty map clears the per-document roles for the
    /// space. Returns whether the stored map changed.
    pub fn set_remote_object_roles(&self, space: Uuid, roles: HashMap<Uuid, Role>) -> bool {
        let mut caps = self.remote_object_caps.write().unwrap_or_else(|e| e.into_inner());
        let before = caps.get(&space).cloned().unwrap_or_default();
        if roles.is_empty() {
            caps.remove(&space);
        } else {
            caps.insert(space, roles.clone());
        }
        before != roles
    }

    /// The role on a received document, if any (only in the app): the object's role or the
    /// first ancestor's.
    ///
    /// Walks up the tree (guarding against cycles in the files) until it finds an entry in
    /// the per-object map of the space; `None` when no ancestor has a role.
    pub(crate) fn local_object_cap(&self, space: Uuid, object: Uuid) -> Option<Role> {
        let caps = self.remote_object_caps.read().unwrap_or_else(|e| e.into_inner());
        let map = caps.get(&space)?;
        let mut current = Some(object);
        let mut seen = HashSet::new();
        while let Some(id) = current {
            if !seen.insert(id) {
                break;
            }
            if let Some(r) = map.get(&id) {
                return Some(*r);
            }
            current = lock(&self.index).parent_of(id).ok().flatten();
        }
        None
    }

    /// The limit on the local role in a space (only in the app).
    ///
    /// Returns the per-space remote role set with [`set_remote_role`](Self::set_remote_role);
    /// on the server (roles enabled) it is always `None`.
    pub(crate) fn local_cap(&self, space: Uuid) -> Option<Role> {
        if self.auth.uses_roles() {
            return None;
        }
        self.remote_caps.read().unwrap_or_else(|e| e.into_inner()).get(&space).copied()
    }

    /// The user's role in the whole space (owner or member). In local mode the user owns
    /// everything (except in received read-only spaces).
    ///
    /// On the server looks at the remembered [`SpaceAccess`]: owner first, then the matching
    /// member. In local mode returns the remote limit (if any) or `Owner`.
    pub fn role(&self, actor: &Actor, space: Uuid) -> Option<Role> {
        if !self.auth.uses_roles() {
            return Some(self.local_cap(space).unwrap_or(Role::Owner));
        }
        let a = self.access_of(space)?;
        if a.owner == actor.user {
            return Some(Role::Owner);
        }
        a.members.iter().find(|m| m.user == actor.user).map(|m| m.role)
    }

    /// The user's role on a document: the space role, or a stronger one given to the document
    /// or one of its ancestors.
    ///
    /// When the space role is already `Editor` or better (the strongest a document can
    /// grant), it is returned immediately. Otherwise the grants of the user are walked from
    /// the object up the tree (guarding against cycles), keeping the strongest role found. In
    /// local mode the remote per-object roles apply instead.
    pub fn role_on(&self, actor: &Actor, space: Uuid, object: Uuid) -> Option<Role> {
        let base = self.role(actor, space);
        if !self.auth.uses_roles() {
            // Nell'app: da editor si scrive come il proprietario (le modifiche si uniscono);
            // lettore e commentatore limitano.
            return match self.local_object_cap(space, object) {
                Some(Role::Reader | Role::Commenter) => self.local_object_cap(space, object),
                Some(_) => Some(Role::Owner),
                None => base,
            };
        }
        if base.is_some_and(|r| r <= Role::Editor) {
            return base; // niente di più forte da trovare: i documenti danno al massimo editor
        }
        let Some(a) = self.access_of(space) else { return base };
        let mine: Vec<&Grant> = a.grants.iter().filter(|g| g.user == actor.user).collect();
        if mine.is_empty() {
            return base;
        }
        let mut best = base;
        let mut current = Some(object);
        let mut seen = HashSet::new();
        while let Some(id) = current {
            if !seen.insert(id) {
                break; // un ciclo nei file: si smette di risalire
            }
            for g in mine.iter().filter(|g| g.object == id) {
                best = Some(strongest(best, g.role));
            }
            current = lock(&self.index).parent_of(id).ok().flatten();
        }
        best
    }

    /// Whether the user can see the space (in full, or only some documents).
    ///
    /// True when roles are disabled, when the user has a space role, or when they have at
    /// least one grant on a document of the space.
    pub fn can_read(&self, actor: &Actor, space: Uuid) -> bool {
        if !self.auth.uses_roles() || self.role(actor, space).is_some() {
            return true;
        }
        self.access_of(space).is_some_and(|a| a.grants.iter().any(|g| g.user == actor.user))
    }

    /// Whether the user has the permission (in the space, or system-wide with `None`). For a
    /// space, the role in the whole space counts.
    ///
    /// In local mode a remote limit caps the permission check; otherwise delegates to
    /// `self.auth.allows` with the space-level role.
    pub fn allows(&self, actor: &Actor, space: Option<Uuid>, p: Permission) -> bool {
        if let Some(cap) = space.and_then(|s| self.local_cap(s)) {
            return p.min_role().is_some_and(|min| cap.at_least(min));
        }
        let role = match space {
            Some(s) if self.auth.uses_roles() => self.role(actor, s),
            _ => None,
        };
        self.auth.allows(actor, space, role, p)
    }

    /// Whether the user has the permission on a document? With `object = None`, the role in
    /// the space applies (for example to create a first-level document).
    ///
    /// In local mode the remote per-object or per-space roles cap the check (editor and up
    /// behave like the owner). On the server the role used is [`role_on`](Self::role_on) for
    /// the single object, or the space role when `object` is `None`.
    pub fn allows_on(&self, actor: &Actor, space: Uuid, object: Option<Uuid>, p: Permission) -> bool {
        // Nell'app, il ruolo su un documento ricevuto (fase 10.8b): lettore e commentatore
        // limitano; da editor si fa come il proprietario.
        if let Some(cap) = object.filter(|_| !self.auth.uses_roles()).and_then(|o| self.local_object_cap(space, o)) {
            return match cap {
                Role::Reader | Role::Commenter => p.min_role().is_some_and(|min| cap.at_least(min)),
                _ => self.auth.allows(actor, Some(space), None, p),
            };
        }
        if let Some(cap) = self.local_cap(space) {
            return p.min_role().is_some_and(|min| cap.at_least(min));
        }
        let Some(object) = object else { return self.allows(actor, Some(space), p) };
        let role = if self.auth.uses_roles() { self.role_on(actor, space, object) } else { None };
        self.auth.allows(actor, Some(space), role, p)
    }

    /// Whether the user can change the document's text (and decide on suggestions)? The
    /// author: the owner, or the editor who created the document. Others propose.
    ///
    /// Grants `TextEdit`, or `ObjectEdit` combined with being the creator of the object, so
    /// that the creator keeps editing rights even under suggestion-mode rules.
    pub fn can_edit_text(&self, actor: &Actor, space: Uuid, id: Uuid) -> bool {
        self.allows_on(actor, space, Some(id), Permission::TextEdit)
            || (self.allows_on(actor, space, Some(id), Permission::ObjectEdit)
                && self.load(space, id).is_ok_and(|o| o.created_by.is_some_and(|c| actor.is(c))))
    }

    /// Errors with `Forbidden` unless the user can edit the document's text.
    ///
    /// Used by the edit endpoints before applying text changes; see [`can_edit_text`](Self::can_edit_text).
    pub(crate) fn authorize_text(&self, actor: &Actor, space: Uuid, id: Uuid) -> Result<()> {
        if self.can_edit_text(actor, space, id) {
            Ok(())
        } else {
            Err(CoreError::Forbidden)
        }
    }

    /// Who creates an object, to record (not in local mode).
    ///
    /// Returns the author id, unless it is nil (no server account), in which case the object
    /// is recorded without a creator.
    pub(crate) fn creator(actor: &Actor) -> Option<Uuid> {
        (!actor.author.is_nil()).then_some(actor.author)
    }

    /// Errors with `Forbidden` unless the user has the permission on the object.
    ///
    /// The gate used by most mutating operations; `object = None` means the space itself.
    pub(crate) fn authorize_on(&self, actor: &Actor, space: Uuid, object: Option<Uuid>, p: Permission) -> Result<()> {
        if self.allows_on(actor, space, object, p) {
            Ok(())
        } else {
            Err(CoreError::Forbidden)
        }
    }

    /// Errors with `Forbidden` unless the user can read the space (seeing part of it is enough).
    ///
    /// The gate to open a space in the UI; partial visibility (only some documents) passes.
    pub(crate) fn authorize_enter(&self, actor: &Actor, space: Uuid) -> Result<()> {
        if self.can_read(actor, space) {
            Ok(())
        } else {
            Err(CoreError::Forbidden)
        }
    }

    /// Images belong to the space: whoever edits the space or at least one document may add
    /// them. Errors with `Forbidden` otherwise.
    ///
    /// Passes when the space-level role allows `ObjectEdit`, or (with roles) when the user
    /// holds at least a `Editor` grant on some document, so document-sharers can attach
    /// images to the documents they edit.
    pub(crate) fn authorize_edit_somewhere(&self, actor: &Actor, space: Uuid) -> Result<()> {
        if self.allows(actor, Some(space), Permission::ObjectEdit) {
            return Ok(());
        }
        let editor = self.auth.uses_roles()
            && self
                .access_of(space)
                .is_some_and(|a| a.grants.iter().any(|g| g.user == actor.user && g.role <= Role::Editor));
        if editor {
            Ok(())
        } else {
            Err(CoreError::Forbidden)
        }
    }

    /// Users who see only some documents: the documents they can read (those with a role and
    /// their descendants). `None`: the whole space.
    ///
    /// `None` means the user sees the entire space (full role, or roles disabled); otherwise
    /// a breadth-first closure over the shared roots, only walking children of documents the
    /// user can read.
    pub fn readable_set(&self, actor: &Actor, space: Uuid) -> Result<Option<HashSet<Uuid>>> {
        if !self.auth.uses_roles() || self.role(actor, space).is_some() {
            return Ok(None);
        }
        let roots = self.shared_roots(actor, space);
        let index = lock(&self.index);
        let mut out = HashSet::new();
        let mut queue: VecDeque<Uuid> = roots.into_iter().collect();
        while let Some(id) = queue.pop_front() {
            if !out.insert(id) {
                continue;
            }
            for child in index.children(space, Some(id))? {
                queue.push_back(child.info.id);
            }
        }
        Ok(Some(out))
    }

    /// The documents on which the user has a role, without those that already sit under
    /// another one in the list: for those who see only part of the space, the first levels of
    /// the tree.
    ///
    /// A granted document is a root only when it exists in this space and none of its
    /// ancestors is itself granted (so one shared branch is reported once, at its top).
    pub(crate) fn shared_roots(&self, actor: &Actor, space: Uuid) -> Vec<Uuid> {
        let Some(a) = self.access_of(space) else { return Vec::new() };
        let granted: HashSet<Uuid> = a.grants.iter().filter(|g| g.user == actor.user).map(|g| g.object).collect();
        let index = lock(&self.index);
        let mut roots: Vec<Uuid> = granted
            .iter()
            .copied()
            .filter(|&id| {
                // Esiste ancora, in questo spazio, e nessun antenato è già nella lista.
                if index.space_of(id).ok().flatten() != Some(space) {
                    return false;
                }
                let mut cur = index.parent_of(id).ok().flatten();
                let mut seen = HashSet::new();
                while let Some(p) = cur {
                    if granted.contains(&p) || !seen.insert(p) {
                        return !granted.contains(&p);
                    }
                    cur = index.parent_of(p).ok().flatten();
                }
                true
            })
            .collect();
        roots.sort();
        roots
    }

    /// Whether the event concerns something the user sees? (For the WebSockets.)
    ///
    /// Events outside any space are always visible. Membership events that mention the user
    /// are visible even before the space is readable, and a user who cannot read the space
    /// sees no event of it. For users who see only part of a space, only the events touching
    /// a readable document pass (`LangChanged` always does, and changes to the language flow
    /// down to every descendant); a deleted document's event passes too, and so do the events
    /// about the space or its tree, which carry only ids.
    pub fn event_visible(&self, actor: &Actor, ev: &Event) -> bool {
        let Some(space) = ev.space() else { return true };
        if let Event::SpaceMembersChanged { users, .. } = ev {
            if users.contains(&actor.user) {
                return true;
            }
        }
        if !self.can_read(actor, space) {
            return false;
        }
        if !self.auth.uses_roles() || self.role(actor, space).is_some() {
            return true;
        }
        // Chi vede solo una parte: gli eventi dei documenti che può leggere. Un documento
        // eliminato non ha più antenati: il suo evento arriva comunque (porta solo l'id).
        let readable = |id: Uuid| self.role_on(actor, space, id).is_some();
        match ev {
            Event::ObjectChanged { id, .. } => readable(*id),
            // Anche chi vede solo un discendente: la lingua arriva fino a lui.
            Event::LangChanged { .. } => true,
            Event::ObjectCreated { id, parent, .. } => readable(*id) || parent.is_some_and(readable),
            Event::CommentsChanged { object, .. } => readable(*object),
            Event::RelationsChanged { ids, .. } => ids.iter().any(|i| readable(*i)),
            _ => true,
        }
    }

    // --- condivisione ----------------------------------------------------------

    /// Changes who shares the space and with which role (only the owner). The owner is not
    /// among the members; each user appears once. Who the users are is checked by the caller
    /// (the service doesn't know the accounts).
    ///
    /// Requires `SpaceManage`, validates the list with [`check_members`], refuses to put the
    /// owner among the members and emits a `SpaceMembersChanged` event for the affected users
    /// (including those removed — their copy of the space disappears). Returns the updated
    /// space metadata.
    pub fn set_members(&self, actor: &Actor, space: Uuid, members: Vec<Member>) -> Result<SpaceMeta> {
        self.authorize(actor, Some(space), Permission::SpaceManage)?;
        check_members(&members)?;
        let (meta, users) = {
            let _w = lock(&self.writer);
            let mut meta = self.require_writable(space)?;
            if members.iter().any(|m| m.user == meta.owner) {
                return Err(CoreError::Invalid(cs_i18n::tr!("core-proprietario-non-va-tra-membri")));
            }
            // Avvisati anche quelli tolti: lo spazio sparisce dal loro elenco.
            let mut users: Vec<Uuid> = meta.members.iter().chain(&members).map(|m| m.user).collect();
            users.sort();
            users.dedup();
            meta.members = members;
            self.store.write_space_meta(&meta)?;
            self.remember_access(&meta);
            (meta, users)
        };
        self.emit(Event::SpaceMembersChanged { space, users });
        Ok(meta)
    }

    /// Who has access to a document: owner, space members, roles inherited from the ancestors
    /// and roles given to the document.
    ///
    /// Requires `SpaceRead` on the object. The `inherited` grants are listed from the closest
    /// ancestor upward (cycle-guarded); `direct` are the grants on the object itself as
    /// members.
    pub fn object_access(&self, actor: &Actor, space: Uuid, object: Uuid) -> Result<ObjectAccess> {
        self.authorize_on(actor, space, Some(object), Permission::SpaceRead)?;
        let a = self.access_of(space).ok_or_else(|| CoreError::NotFound(cs_i18n::tr!("core-spazio", space = space)))?;
        let mut inherited = Vec::new();
        let mut current = lock(&self.index).parent_of(object)?;
        let mut seen = HashSet::new();
        while let Some(id) = current {
            if !seen.insert(id) {
                break;
            }
            inherited.extend(a.grants.iter().filter(|g| g.object == id).cloned());
            current = lock(&self.index).parent_of(id)?;
        }
        let direct =
            a.grants.iter().filter(|g| g.object == object).map(|g| Member { user: g.user, role: g.role }).collect();
        Ok(ObjectAccess { owner: a.owner, space_members: a.members, inherited, direct })
    }

    /// Changes the roles given to a document (only the space owner). They also apply to the
    /// descendants.
    ///
    /// Requires `SpaceManage`, validates the list with [`check_members`] and that the object
    /// belongs to the space, refuses the owner, then rewrites the grants for that object and
    /// emits a `SpaceMembersChanged` event for every user touched. Returns the updated space
    /// metadata.
    pub fn set_object_members(&self, actor: &Actor, space: Uuid, object: Uuid, members: Vec<Member>) -> Result<SpaceMeta> {
        self.authorize(actor, Some(space), Permission::SpaceManage)?;
        check_members(&members)?;
        if lock(&self.index).space_of(object)? != Some(space) {
            return Err(CoreError::NotFound(cs_i18n::tr!("core-oggetto", object = object)));
        }
        let (meta, users) = {
            let _w = lock(&self.writer);
            let mut meta = self.require_writable(space)?;
            if members.iter().any(|m| m.user == meta.owner) {
                return Err(CoreError::Invalid(cs_i18n::tr!("core-proprietario-puo-gia-tutto")));
            }
            let mut users: Vec<Uuid> =
                meta.grants.iter().filter(|g| g.object == object).map(|g| g.user).chain(members.iter().map(|m| m.user)).collect();
            users.sort();
            users.dedup();
            meta.grants.retain(|g| g.object != object);
            meta.grants.extend(members.into_iter().map(|m| Grant { object, user: m.user, role: m.role }));
            self.store.write_space_meta(&meta)?;
            self.remember_access(&meta);
            (meta, users)
        };
        self.emit(Event::SpaceMembersChanged { space, users });
        Ok(meta)
    }
}

/// Validates a member list: no owner role, no duplicated users.
///
/// Returns a `CoreError::Invalid` message when the list contains the owner role or the same
/// user twice; otherwise `Ok(())`.
fn check_members(members: &[Member]) -> Result<()> {
    let mut seen = HashSet::new();
    for m in members {
        if m.role == Role::Owner {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-spazio-ha-gia-proprietario")));
        }
        if !seen.insert(m.user) {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-utente-compare-due-volte")));
        }
    }
    Ok(())
}
