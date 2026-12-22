//! Space metadata: `spaces/<id>/space.json`.
//!
//! This module defines the on-disk metadata of a space — who owns it, who else can use
//! it and with which role, the manual order of its top-level objects, the trash records
//! and the encryption state — and the [`Store`] methods that read and write that file,
//! sealing or opening the name and AI instructions of encrypted spaces as required.

use std::fs;
use std::io;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::sigillo::{is_locked_name, locked_name, name_aad, Flags, SpaceCrypt, LOCKED_NAME};
use crate::{atomic_write, Result, Store, StoreError};

/// Contents of `space.json`: the identity, the owner and the sharing of a space,
/// the manual order of its objects, the trash entries and the encryption state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceMeta {
    pub format: u64,
    /// The unique identifier of the space, also the name of its folder under `spaces/`.
    pub id: Uuid,
    /// The name shown in the app; when the space is encrypted and locked this holds
    /// [`LOCKED_NAME`] in memory.
    pub name: String,
    /// The UUID of the user who created the space: they hold every right over it.
    pub owner: Uuid,
    /// Manual order of the top-level objects. Objects that do not appear go last, in
    /// creation order; ids that no longer exist are ignored. Empty until the user reorders.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub root_order: Vec<Uuid>,
    /// `trash` for the trash, the system space that holds the deleted objects.
    #[serde(default, skip_serializing_if = "SpaceKind::is_normal")]
    pub kind: SpaceKind,
    /// Only in the trash: where each object moved here comes from (the root of what was
    /// deleted; its children follow it) and when, to restore it and to delete it on expiry.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trash: Vec<TrashEntry>,
    /// Who else can use the space, and with which role (the owner is not listed: they are `owner`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<Member>,
    /// Roles given on single documents: they apply to the document and to all its
    /// descendants in the tree, on top of the role in the space.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub grants: Vec<Grant>,
    /// The AI settings for the space (see docs/ai.md).
    #[serde(default, skip_serializing_if = "SpaceAi::is_empty")]
    pub ai: SpaceAi,
    /// The space is encrypted: the key slots, with its name and instructions kept in
    /// envelopes. In memory `name` and `ai` are clear when the space is open; when it is
    /// locked `name` is [`LOCKED_NAME`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cifratura: Option<SpaceCrypt>,
}

/// The AI settings of a space.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceAi {
    /// Instructions appended to the system prompt ("romanzo in prima persona, passato remoto").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub istruzioni: String,
}

impl SpaceAi {
    /// Whether the space has no AI instructions.
    ///
    /// An empty instruction string means the AI keeps its default behavior only.
    pub fn is_empty(&self) -> bool {
        self.istruzioni.is_empty()
    }
}

/// A role given to a user on a single document, and therefore on all of its descendants.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    /// The document the role applies to.
    pub object: Uuid,
    /// The user the role is given to.
    pub user: Uuid,
    /// The role granted on the document.
    pub role: Role,
}

/// A user with whom the space is shared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    /// The user the space is shared with.
    pub user: Uuid,
    /// Their role in the space.
    pub role: Role,
}

/// The role of a user in a space, from the strongest to the weakest.
///
/// The declared order (owner < editor < commenter < reader) makes `PartialOrd`
/// comparisons meaningful: `at_least` reduces to `self <= other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Role {
    /// The one who created it: everything, including sharing, renaming and deleting the space.
    #[serde(rename = "proprietario")]
    Owner,
    /// Creates, modifies, moves and deletes objects.
    #[serde(rename = "editor")]
    Editor,
    /// Reads and comments.
    #[serde(rename = "commentatore")]
    Commenter,
    /// Reads only.
    #[serde(rename = "lettore")]
    Reader,
}

impl Role {
    /// Whether this role covers the given one (an editor is also a commenter and a reader).
    ///
    /// Relies on the enum order: a stronger role compares as "less" than a weaker one.
    pub fn at_least(self, other: Role) -> bool {
        self <= other
    }
}

impl SpaceMeta {
    /// The role of a user in the space, if they have one.
    ///
    /// The owner always has [`Role::Owner`]; everyone else is looked up among the
    /// [`Member`]s. Returns `None` for unknown users.
    pub fn role_of(&self, user: Uuid) -> Option<Role> {
        if self.owner == user {
            return Some(Role::Owner);
        }
        self.members.iter().find(|m| m.user == user).map(|m| m.role)
    }
}

/// The kind of a space.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpaceKind {
    /// An ordinary space.
    #[default]
    Normal,
    /// The system space holding deleted objects before they are purged.
    Trash,
}

impl SpaceKind {
    /// Whether this is a normal space (not the trash).
    pub fn is_normal(&self) -> bool {
        *self == SpaceKind::Normal
    }
}

/// An object in the trash, with its whole subtree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrashEntry {
    /// The deleted object.
    pub id: Uuid,
    /// The space the object was deleted from.
    pub from_space: Uuid,
    /// The name of the space at deletion time, to show even if it changes later.
    pub from_space_name: String,
    /// The former parent, to restore the object to the same place.
    #[serde(default)]
    pub from_parent: Option<Uuid>,
    /// The position among its siblings, to come back to the same place.
    #[serde(default)]
    pub position: Option<usize>,
    /// Unix seconds of the deletion.
    pub trashed_at: u64,
    /// Objects in total (the root and its descendants).
    pub count: usize,
    /// The encrypted space it was deleted from: its slots (the keys, closed as in
    /// `space.json`), the only copy left. Restoring revives the space with these.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cifratura: Option<crate::SpaceCrypt>,
}

impl Store {
    /// Reads `space.json`, returning `None` if the space has no metadata. For encrypted
    /// spaces it also opens the name and AI instructions from their envelopes when the
    /// keys are in memory.
    ///
    /// Sets the encryption and trash flags of the space from the metadata. Errors:
    /// `Model` if the JSON is invalid, `Sealed` if an envelope cannot be opened, `Io`
    /// for other I/O failures.
    pub fn read_space_meta(&self, space: Uuid) -> Result<Option<SpaceMeta>> {
        let path = self.space_dir(space).join("space.json");
        let mut meta: SpaceMeta = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| StoreError::Model { path: path.clone(), source: e.into() })?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(StoreError::Io { path, source }),
        };
        self.crypt.set_flags(space, Flags { encrypted: meta.cifratura.is_some(), trash: meta.kind == SpaceKind::Trash });
        if let Some(c) = &meta.cifratura {
            match self.crypt.keys(space) {
                Some(k) => {
                    let open = |e: &Option<cs_crypto::Envelope>, what: &str| -> Result<String> {
                        match e {
                            Some(e) => e.open_string(&k.keys.testo, &name_aad(space, what)).map(|s| s.to_string()).map_err(|_| {
                                StoreError::Sealed { path: path.clone(), message: cs_i18n::tr!("store-space-part-sealed", what = what) }
                            }),
                            None => Ok(String::new()),
                        }
                    };
                    meta.name = open(&c.nome, "nome")?;
                    meta.ai.istruzioni = open(&c.ai, "ai")?;
                }
                None => {
                    meta.name = locked_name();
                    meta.ai.istruzioni.clear();
                }
            }
        }
        Ok(Some(meta))
    }

    /// Recreates `space.json` of a deleted encrypted space, keeping the envelopes of
    /// `cifratura` exactly as they are (even without the keys in memory): the name stays
    /// what its envelope holds.
    ///
    /// For non-encrypted spaces this falls back to [`Store::write_space_meta`].
    pub fn recreate_sealed_space_meta(&self, meta: &SpaceMeta) -> Result<()> {
        if meta.cifratura.is_none() {
            return self.write_space_meta(meta);
        }
        self.create_space(meta.id)?;
        let mut meta = meta.clone();
        meta.name.clear();
        meta.ai.istruzioni.clear();
        self.write_meta_file(&meta)
    }

    /// Writes `space.json` atomically, creating the space folders if needed. For encrypted
    /// spaces it seals the name and AI instructions (or keeps the envelopes when locked).
    ///
    /// Reuses an existing envelope when its plaintext is unchanged, so that rewriting is
    /// idempotent. Errors with `Locked` when the space is encrypted and locked and the
    /// caller tries to change its name or AI instructions; in the trash, the name of an
    /// encrypted source space is not written in clear.
    pub fn write_space_meta(&self, meta: &SpaceMeta) -> Result<()> {
        self.create_space(meta.id)?;
        let mut meta = meta.clone();
        if let Some(c) = &mut meta.cifratura {
            match self.crypt.keys(meta.id) {
                Some(k) => {
                    // Si riusa la busta se il testo non è cambiato (niente byte nuovi).
                    let seal = |old: &Option<cs_crypto::Envelope>, text: &str, what: &str| -> Option<cs_crypto::Envelope> {
                        if text.is_empty() {
                            return None;
                        }
                        let at = name_aad(meta.id, what);
                        match old {
                            Some(e) if e.open_string(&k.keys.testo, &at).is_ok_and(|s| *s == *text) => Some(e.clone()),
                            _ => Some(cs_crypto::Envelope::seal(&k.keys.testo, &at, text.as_bytes())),
                        }
                    };
                    c.nome = seal(&c.nome, &meta.name, "nome");
                    c.ai = seal(&c.ai, &meta.ai.istruzioni, "ai");
                }
                None => {
                    // Bloccato: le buste restano come sono; nome e istruzioni non si cambiano.
                    if !(meta.name.is_empty() || is_locked_name(&meta.name)) || !meta.ai.istruzioni.is_empty() {
                        return Err(StoreError::Locked { space: meta.id });
                    }
                }
            }
            meta.name.clear();
            meta.ai.istruzioni.clear();
        }
        // Nel cestino il nome di uno spazio cifrato non si scrive in chiaro.
        for t in &mut meta.trash {
            if self.flags(t.from_space).encrypted {
                t.from_space_name = LOCKED_NAME.into();
            }
        }
        self.write_meta_file(&meta)
    }

    /// Serializes the metadata to pretty JSON and atomically writes `space.json`,
    /// recording encryption and trash flags for the space.
    ///
    /// A trailing newline is appended to the pretty JSON. Does not touch the envelopes:
    /// `name` and `ai` must already be in their sealed (or empty) form.
    fn write_meta_file(&self, meta: &SpaceMeta) -> Result<()> {
        self.crypt.set_flags(meta.id, Flags { encrypted: meta.cifratura.is_some(), trash: meta.kind == SpaceKind::Trash });
        let mut bytes =
            serde_json::to_vec_pretty(meta).expect("la serializzazione dei metadati non fallisce");
        bytes.push(b'\n');
        atomic_write(&self.space_dir(meta.id).join("space.json"), &bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Space metadata written and read back unchanged, with the space listed once.
    #[test]
    fn scrive_e_rilegge_i_metadati() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let meta = SpaceMeta {
            format: 1,
            id: Uuid::now_v7(),
            name: "Il rifugio".into(),
            owner: Uuid::nil(),
            root_order: vec![],
            kind: SpaceKind::Normal,
            trash: vec![],
            members: vec![],
            grants: vec![],
            ai: Default::default(),
            cifratura: None,
        };
        assert_eq!(store.read_space_meta(meta.id).unwrap(), None);
        store.write_space_meta(&meta).unwrap();
        assert_eq!(store.read_space_meta(meta.id).unwrap(), Some(meta.clone()));
        assert_eq!(store.list_spaces().unwrap(), vec![meta.id]);
    }
}
