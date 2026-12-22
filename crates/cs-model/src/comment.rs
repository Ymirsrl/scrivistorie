//! Comments: core types anchored to a block (see `docs/scrivistorie-formato.md`,
//! "Revisione e commenti").
//!
//! A comment is an object of type [`COMMENT_TYPE`] in the same space as the block it points
//! to. The link to the block lives only in the comment's file: the "comments on this block"
//! view is computed from the cache. The comment's text is its `body`.

use uuid::Uuid;

use crate::object::Object;

/// The type of comment objects.
pub const COMMENT_TYPE: &str = "commento";

/// Field with the id of the block the comment is anchored to.
pub const COMMENT_BLOCK: &str = "blocco";

/// Object that held the block when the comment was written. Serves to find the comment again
/// if the block disappears (the comment stays, "detached") and to move it with the object to
/// the trash. The real reference is the block.
pub const COMMENT_OBJECT: &str = "oggetto";

/// Start of the commented text range, in Unicode code points (the first character is 0; a
/// reference counts as 1). Optional: without a range the comment is on the whole block.
pub const COMMENT_FROM: &str = "da";

/// End (excluded) of the commented text range.
pub const COMMENT_TO: &str = "a";

/// The quote of the original text: allows finding the point again when the block changes,
/// or reporting the comment as "detached".
pub const COMMENT_QUOTE: &str = "citazione";

/// Status of the thread: [`STATUS_OPEN`] or [`STATUS_RESOLVED`].
pub const COMMENT_STATUS: &str = "stato";
/// A thread still to be handled.
pub const STATUS_OPEN: &str = "aperto";
/// A closed thread.
pub const STATUS_RESOLVED: &str = "risolto";

/// Author of the comment (UUID of the user).
pub const COMMENT_AUTHOR: &str = "autore";

/// Comment this replies to, for the reply thread.
pub const COMMENT_PARENT: &str = "in_risposta_a";

/// A suggestion is a comment with a proposed edit of the text (see `docs/revisione.md`):
/// the field holds action, starting block and proposed block.
pub const COMMENT_PROPOSAL: &str = "proposta";
/// Statuses of a decided suggestion.
pub const STATUS_ACCEPTED: &str = "accettato";
/// See [`STATUS_ACCEPTED`].
pub const STATUS_REJECTED: &str = "rifiutato";
/// Who accepted or rejected a suggestion, and when.
pub const COMMENT_DECIDED_BY: &str = "deciso_da";
/// When it was decided (see [`COMMENT_DECIDED_BY`]).
pub const COMMENT_DECIDED_AT: &str = "deciso_il";
/// Comment or suggestion written by the AI on behalf of the author: the model ("Claude Sonnet
/// (OpenRouter)").
pub const COMMENT_VIA_AI: &str = "via_ai";
/// The dialog with the AI it comes from.
pub const COMMENT_AI_DIALOG: &str = "dialogo_ai";
/// A reply that says «I resolved» or «I reopened» the comment it replies to (November 29,
/// 2026): written by whoever comments on spaces of others, who on the server can only write
/// their own comments. The apps of those who can edit apply it to the comment.
pub const COMMENT_SETS_STATUS: &str = "imposta_stato";

impl Object {
    /// Whether this object is a comment.
    ///
    /// True when the object's type key equals [`COMMENT_TYPE`].
    pub fn is_comment(&self) -> bool {
        self.type_key == COMMENT_TYPE
    }

    /// The block this comment is anchored to, if the field is a valid UUID.
    pub fn comment_block(&self) -> Option<Uuid> {
        self.fields.get(COMMENT_BLOCK)?.as_str()?.parse().ok()
    }

    /// The object that held the block when the comment was written.
    pub fn comment_object(&self) -> Option<Uuid> {
        self.fields.get(COMMENT_OBJECT)?.as_str()?.parse().ok()
    }

    /// The comment this replies to, if any.
    pub fn comment_parent(&self) -> Option<Uuid> {
        self.fields.get(COMMENT_PARENT)?.as_str()?.parse().ok()
    }

    /// The thread status (`aperto` when the field is missing).
    pub fn comment_status(&self) -> &str {
        self.fields.get(COMMENT_STATUS).and_then(|v| v.as_str()).unwrap_or(STATUS_OPEN)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The comment fields are read back from an object: block, parent, status, range.
    #[test]
    fn campi_del_commento() {
        let block = crate::new_id();
        let parent = crate::new_id();
        let mut o = Object::with_body(COMMENT_TYPE);
        o.fields.insert(COMMENT_BLOCK.into(), json!(block.to_string()));
        o.fields.insert(COMMENT_STATUS.into(), json!(STATUS_RESOLVED));
        o.fields.insert(COMMENT_PARENT.into(), json!(parent.to_string()));
        o.fields.insert(COMMENT_FROM.into(), json!(3));
        assert!(o.is_comment());
        assert_eq!(o.comment_block(), Some(block));
        assert_eq!(o.comment_parent(), Some(parent));
        assert_eq!(o.comment_status(), STATUS_RESOLVED);
        assert_eq!(o.fields[COMMENT_FROM], json!(3));
    }

    /// The default thread status is open, and non-comment types are not comments.
    #[test]
    fn stato_predefinito_aperto() {
        let o = Object::with_body(COMMENT_TYPE);
        assert_eq!(o.comment_status(), STATUS_OPEN);
        assert_eq!(o.comment_block(), None);
        assert!(!Object::with_body("scena").is_comment());
    }
}
