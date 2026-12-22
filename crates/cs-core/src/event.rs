//! Events published after every applied change.
//!
//! The [`Event`] enum is emitted by [`Core`](crate::Core) whenever a change has
//! been applied (an edit, a creation, a deletion, a sync update): it lets the
//! open windows, the search index and the background sync round react.
//!
//! Events carry the ids, not the contents: whoever receives one re-reads what
//! it needs through the APIs, so the permission checks stay in the reads.

use cs_model::Uuid;
use serde::Serialize;

/// A change applied in the app, published to the interested listeners.
///
/// The variants carry ids only (never the changed content), so a listener reads
/// the new state through the `Core` APIs. Events serialize with the `event` tag
/// (snake_case variant names), which is how the client dispatches on them. This
/// set is the stable interface between the core and the UI and sync engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    /// A space was created on this computer (or downloaded from the server).
    SpaceCreated {
        /// The space that was created.
        space: Uuid,
    },
    /// The name of the space changed.
    SpaceRenamed {
        /// The space whose name changed.
        space: Uuid,
    },
    /// An encrypted space was opened here: name and contents become visible.
    SpaceUnlocked {
        /// The space that was opened.
        space: Uuid,
    },
    /// An encrypted space was locked: the tabs open on it close.
    SpaceLocked {
        /// The space that was locked.
        space: Uuid,
    },
    /// A space was deleted (its contents went to the trash).
    SpaceDeleted {
        /// The space that was deleted.
        space: Uuid,
    },
    /// The synchronization state of a space changed (the mark in the panel).
    SyncStatus {
        /// The space whose sync state changed.
        space: Uuid,
    },
    /// An object changed. `blocks` empty means "re-read the whole object" (for
    /// example after a change made outside the app, when `by` is `None`).
    ObjectChanged {
        /// The space of the object.
        space: Uuid,
        /// The object that changed.
        id: Uuid,
        /// The top-level blocks that changed; empty means "re-read everything".
        blocks: Vec<Uuid>,
        /// Who made the change, when it was made locally.
        by: Option<Uuid>,
    },
    /// An object was created.
    ObjectCreated {
        /// The space of the new object.
        space: Uuid,
        /// The new object.
        id: Uuid,
        /// Its parent in the tree, if any.
        parent: Option<Uuid>,
    },
    /// An object was deleted (its contents went to the trash).
    ObjectDeleted {
        /// The space of the deleted object.
        space: Uuid,
        /// The deleted object.
        id: Uuid,
        /// Its former parent in the tree, if any.
        parent: Option<Uuid>,
    },
    /// The language of the texts of `id` (the `lingua` field) changed: it also
    /// changes for the descendants that inherit it (`docs/lingua.md`).
    LangChanged {
        /// The space whose language setting changed.
        space: Uuid,
        /// The object whose language changed.
        id: Uuid,
    },
    /// The children of `parent` (or the roots, when `None`) changed.
    TreeChanged {
        /// The space whose tree changed.
        space: Uuid,
        /// The parent whose children changed; `None` for the space roots.
        parent: Option<Uuid>,
    },
    /// The typed relations of an object changed; `ids` are that object and the
    /// objects linked before or after, which see their incoming relations change.
    RelationsChanged {
        /// The space where the relations changed.
        space: Uuid,
        /// The objects affected by the change (the source and the targets).
        ids: Vec<Uuid>,
    },
    /// The comments anchored to the blocks of `object` changed (created,
    /// answered, resolved, deleted).
    CommentsChanged {
        /// The space of the object.
        space: Uuid,
        /// The object whose comments changed.
        object: Uuid,
    },
    /// Who shares the space changed. `users` are the members of before and now:
    /// even those who were removed receive the event and refresh the space list.
    SpaceMembersChanged {
        /// The space whose members changed.
        space: Uuid,
        /// The members of the space, before and after the change.
        users: Vec<Uuid>,
    },
    /// Whoever had shared with us the space (`whole`) or some documents (`ids`,
    /// the documents removed) took the access away. `deleted`: the copy here is
    /// eliminated (right after the event). Those who have them open are warned.
    AccessRevoked {
        /// The space access to which was revoked.
        space: Uuid,
        /// The name of the space (for the message).
        name: String,
        /// The name of whoever revoked the access, when known.
        owner: Option<String>,
        /// The received documents that were taken away (when `whole` is false).
        ids: Vec<Uuid>,
        /// Whether the whole space was revoked (not just some documents).
        whole: bool,
        /// Whether the local copy is deleted right after this event.
        deleted: bool,
    },
    /// A space handed over on exit went to whoever accepted it (`to`, the
    /// recipient's name): the copy here is eliminated (right after the event).
    SpaceHandedOver {
        /// The space that was handed over.
        space: Uuid,
        /// The name of the space (for the message).
        name: String,
        /// The name of the person who received it, when known.
        to: Option<String>,
    },
    /// The offers for the app user changed (spaces or documents shared with them
    /// to download, spaces or documents being handed over): the window re-reads
    /// `/api/sincro` and shows them.
    SyncOffers,
    /// The schema (types, fields, relations) changed: menus and panels are
    /// redrawn.
    SchemaChanged,
    /// The categories (the tree) changed: for everyone.
    CategoriesChanged,
}

impl Event {
    /// The space the event concerns; `None` for those that concern no single space (the schema,
    /// the categories, the offers).
    pub fn space(&self) -> Option<Uuid> {
        Some(match self {
            Event::SpaceCreated { space }
            | Event::SpaceRenamed { space }
            | Event::SpaceUnlocked { space }
            | Event::SpaceLocked { space }
            | Event::SpaceDeleted { space }
            | Event::SyncStatus { space }
            | Event::ObjectChanged { space, .. }
            | Event::ObjectCreated { space, .. }
            | Event::ObjectDeleted { space, .. }
            | Event::TreeChanged { space, .. }
            | Event::LangChanged { space, .. }
            | Event::RelationsChanged { space, .. }
            | Event::CommentsChanged { space, .. }
            | Event::SpaceMembersChanged { space, .. }
            | Event::AccessRevoked { space, .. }
            | Event::SpaceHandedOver { space, .. } => *space,
            Event::SchemaChanged | Event::CategoriesChanged | Event::SyncOffers => return None,
        })
    }
}
