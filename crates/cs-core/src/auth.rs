//! Who acts and what they can do.
//!
//! Every [`crate::Core`] call receives an [`Actor`] and checks a [`Permission`] before
//! acting. In local mode there is one implicit user with all permissions ([`AllowAll`]); in
//! server mode the user's role in the space decides ([`Roles`]).

use cs_model::Uuid;
use cs_store::Role;
use serde::Serialize;

/// The user performing an action. Every core call is ascribed to an actor, which is also who
/// the permission checks are made against.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Actor {
    /// The acting user's id.
    pub user: Uuid,
    /// The user's display name.
    pub name: String,
    /// Server administrator: manages users and the standard package. It does not, by itself,
    /// grant seeing other people's spaces.
    #[serde(default)]
    pub admin: bool,
    /// Who signs the changes (`created_by`, `updated_by`, history, comments): usually `user`.
    /// In the app linked to a server it is the linking account, while `user` stays the
    /// implicit local-mode user (the schema, tags and trash stay theirs): so in shared spaces
    /// everyone sees who changed what.
    #[serde(default)]
    pub author: Uuid,
}

impl Actor {
    /// The implicit local-mode user: a nil id, name "locale", admin, signing as itself.
    pub fn local() -> Self {
        Actor { user: Uuid::nil(), name: "locale".into(), admin: true, author: Uuid::nil() }
    }

    /// The same user, signing changes as the given `author` (used by a linked app whose
    /// local actor signs with the account of the link).
    pub fn signing_as(mut self, author: Uuid) -> Self {
        self.author = author;
        self
    }

    /// Whether this actor is `id`, either as the acting user or as the signing author.
    pub fn is(&self, id: Uuid) -> bool {
        id == self.user || id == self.author
    }

    /// A registered (server-mode) user, signing changes as themselves.
    pub fn user(user: Uuid, name: impl Into<String>, admin: bool) -> Self {
        Actor { user, name: name.into(), admin, author: user }
    }
}

/// The permissions the service checks. The role → permission table is in `docs/utenti.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    /// Read a space's content.
    SpaceRead,
    /// Create a new space.
    SpaceCreate,
    /// Rename, delete and share a space.
    SpaceManage,
    /// Create an object (a document or another element).
    ObjectCreate,
    /// Edit the fields of an object.
    ObjectEdit,
    /// Change the text of a document (and accept or reject suggestions): it belongs to the
    /// author, i.e. the owner, or the editor who created the document (see
    /// `Core::can_edit_text`). Other editors propose (see `docs/revisione.md`).
    TextEdit,
    /// Delete an object entirely.
    ObjectDelete,
    /// Write and resolve comments and replies.
    Comment,
    /// Change one's own schema (types and fields).
    SchemaEdit,
    /// Replace the standard package, which applies to all users.
    SchemaAdmin,
    /// Use the AI in a space: dialogues and quick actions (from editor up; see
    /// docs/ai-piano.md, D9).
    AiUse,
    /// Configure the AI on the server: providers, agents, shared keys (administrator).
    AiConfigure,
}

impl Permission {
    /// The minimum role that grants this permission in a space; `None` for the system
    /// permissions, which no space role grants (see [`Roles`] for who has them).
    pub fn min_role(self) -> Option<Role> {
        match self {
            Permission::SpaceRead => Some(Role::Reader),
            Permission::Comment => Some(Role::Commenter),
            Permission::ObjectCreate | Permission::ObjectEdit | Permission::AiUse => Some(Role::Editor),
            // Eliminare documenti interi è del proprietario.
            Permission::SpaceManage | Permission::TextEdit | Permission::ObjectDelete => Some(Role::Owner),
            Permission::SpaceCreate | Permission::SchemaEdit | Permission::SchemaAdmin | Permission::AiConfigure => None,
        }
    }
}

/// Decides whether a user has a permission. `space` is `None` for system permissions; `role`
/// is the user's role in the space (`None` when they have none, or for system permissions).
pub trait Authorizer: Send + Sync {
    /// Whether roles are needed; if not, the service does not read `space.json` for them.
    fn uses_roles(&self) -> bool {
        true
    }
    /// Whether `actor` may exercise `permission` in `space` with `role` (both `None` for
    /// system permissions).
    fn allows(&self, actor: &Actor, space: Option<Uuid>, role: Option<Role>, permission: Permission) -> bool;
}

/// Grants everything: the local-mode behavior.
pub struct AllowAll;

impl Authorizer for AllowAll {
    /// Roles are never needed here.
    fn uses_roles(&self) -> bool {
        false
    }
    /// Allows everything: local-mode behavior.
    fn allows(&self, _: &Actor, _: Option<Uuid>, _: Option<Role>, _: Permission) -> bool {
        true
    }
}

/// The per-space roles of server mode: among the system permissions, the standard package and
/// the AI configuration are for administrators, creating spaces and changing one's own schema
/// for every registered user; the minimum role in the space decides the rest.
pub struct Roles;

impl Authorizer for Roles {
    /// Server-mode checks: see [`Roles`]. An administrator never gains the space permissions of other people.
    fn allows(&self, actor: &Actor, space: Option<Uuid>, role: Option<Role>, p: Permission) -> bool {
        match (space, p) {
            (_, Permission::SchemaAdmin | Permission::AiConfigure) => actor.admin,
            (None, Permission::SpaceCreate | Permission::SchemaEdit) => !actor.user.is_nil(),
            (None, _) => false,
            (Some(_), p) => match (role, p.min_role()) {
                (Some(r), Some(min)) => r.at_least(min),
                _ => false,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The role → permission table: what each role may and may not do in a space.
    #[test]
    fn tabella_dei_ruoli() {
        let a = Actor::user(Uuid::now_v7(), "anna", false);
        let s = Some(Uuid::now_v7());
        let can = |r: Option<Role>, p| Roles.allows(&a, s, r, p);
        assert!(can(Some(Role::Reader), Permission::SpaceRead));
        assert!(!can(Some(Role::Reader), Permission::Comment));
        assert!(can(Some(Role::Commenter), Permission::Comment));
        assert!(!can(Some(Role::Commenter), Permission::ObjectEdit));
        assert!(!can(Some(Role::Editor), Permission::ObjectDelete));
        assert!(!can(Some(Role::Editor), Permission::TextEdit));
        assert!(can(Some(Role::Editor), Permission::AiUse));
        assert!(!can(Some(Role::Commenter), Permission::AiUse));
        assert!(!can(Some(Role::Owner), Permission::AiConfigure), "configurare l'AI è dell'amministratore");
        assert!(Roles.allows(&Actor::user(Uuid::now_v7(), "admin", true), None, None, Permission::AiConfigure));
        assert!(!can(Some(Role::Editor), Permission::SpaceManage));
        assert!(can(Some(Role::Owner), Permission::SpaceManage));
        assert!(!can(None, Permission::SpaceRead));
        assert!(Roles.allows(&a, None, None, Permission::SpaceCreate));
        assert!(!Roles.allows(&a, None, None, Permission::SchemaAdmin));
        let admin = Actor::user(Uuid::now_v7(), "root", true);
        assert!(Roles.allows(&admin, None, None, Permission::SchemaAdmin));
        // L'amministratore non legge gli spazi degli altri.
        assert!(!Roles.allows(&admin, s, None, Permission::SpaceRead));
    }
}
