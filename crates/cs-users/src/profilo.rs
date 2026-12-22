//! Your own account (phase 10.3): open sessions, deletion with 30 days to change your mind,
//! and the data for «Download my data».
//!
//! Deleting the account doesn't erase it right away: the status becomes `in_eliminazione`,
//! sessions and keys are revoked, and for [`DELETE_DAYS`] days anyone who signs in with the
//! password (or opens the email link) can cancel it. Then the periodic task removes the
//! spaces and the account ([`Users::due_deletions`], [`Users::purge_user`]); the email and
//! the username become free again.

use std::collections::HashSet;

use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use uuid::Uuid;

use crate::{digest, invalid, now, verify_password, AuditEntry, Result, Status, User, Users, UsersError};

/// Days between the deletion request and the real deletion.
pub const DELETE_DAYS: u64 = 30;

/// How often «last used» is updated for a session (seconds).
const SEEN_EVERY: u64 = 300;

/// An open session, as listed in the profile. `id` is the start of the token's fingerprint:
/// enough to close the session, not enough to use it.
#[derive(Debug, Clone, Serialize)]
pub struct SessionInfo {
    /// The session's list id (the first 16 hex chars of the token's hash).
    pub id: String,
    /// When it was opened (Unix seconds).
    pub created: u64,
    /// When it was last used (Unix seconds), if ever.
    pub last_seen: Option<u64>,
    /// When it expires (Unix seconds).
    pub expires: u64,
    /// The program (User-Agent), shortened.
    pub agent: Option<String>,
    /// The address it was opened from.
    pub address: Option<String>,
    /// It is the caller's own session.
    pub current: bool,
}

/// Length of a session's id in the list.
const SESSION_ID_LEN: usize = 16;

impl Users {
    // --- sessioni ----------------------------------------------------------------------

    /// Remembers where a session was opened (program and address), for the list.
    ///
    /// Stores the agent (capped at 200 chars) and the address for the session whose token
    /// matches, and refreshes `last_seen`. Silently ignores unknown tokens.
    pub fn describe_session(&self, token: &str, agent: Option<&str>, address: Option<&str>) {
        let agent = agent.map(|a| a.chars().take(200).collect::<String>());
        let _ = self.conn().execute(
            "UPDATE sessions SET agent = ?1, address = ?2, last_seen = ?3 WHERE hash = ?4",
            params![agent, address, now(), digest(token)],
        );
    }

    /// Marks a session as used (at most every five minutes).
    ///
    /// Sets `last_seen` to now unless it was updated within `SEEN_EVERY` seconds, so
    /// ordinary requests don't write to the database every time.
    pub(crate) fn seen(&self, hash: &str) {
        let t = now();
        let _ = self.conn().execute(
            "UPDATE sessions SET last_seen = ?1 WHERE hash = ?2 AND (last_seen IS NULL OR last_seen < ?3)",
            params![t, hash, t.saturating_sub(SEEN_EVERY)],
        );
    }

    /// The open sessions of an account; `current` is the caller's token.
    ///
    /// Returns only the sessions that haven't expired, most recent use first; the row whose
    /// full hash matches `current` is flagged as `current`.
    pub fn sessions(&self, user: Uuid, current: Option<&str>) -> Vec<SessionInfo> {
        let mine = current.map(digest);
        let conn = self.conn();
        let Ok(mut st) = conn.prepare(
            "SELECT hash, created, last_seen, expires, agent, address FROM sessions
             WHERE user = ?1 AND expires > ?2 ORDER BY COALESCE(last_seen, created) DESC",
        ) else {
            return Vec::new();
        };
        st.query_map(params![user, now()], |r| {
            let hash: String = r.get(0)?;
            Ok(SessionInfo {
                id: hash[..SESSION_ID_LEN].to_owned(),
                created: r.get(1)?,
                last_seen: r.get(2)?,
                expires: r.get(3)?,
                agent: r.get(4)?,
                address: r.get(5)?,
                current: mine.as_deref() == Some(hash.as_str()),
            })
        })
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
    }

    /// Closes an account's session, given its list id.
    ///
    /// `id` must be exactly [`SESSION_ID_LEN`] hex characters; the matching session (by the
    /// hash prefix) in the account's `user` is deleted. A malformed or unknown id is
    /// [`UsersError::NotFound`].
    pub fn close_session(&self, user: Uuid, id: &str) -> Result<()> {
        if id.len() != SESSION_ID_LEN || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(UsersError::NotFound(cs_i18n::tr!("users-sessione", id = id)));
        }
        let n = self.conn().execute("DELETE FROM sessions WHERE user = ?1 AND substr(hash, 1, 16) = ?2", params![user, id])?;
        if n == 0 {
            return Err(UsersError::NotFound(cs_i18n::tr!("users-sessione", id = id)));
        }
        Ok(())
    }

    // --- eliminazione --------------------------------------------------------------------

    /// Asks to delete the account: the password and the username written in full are needed.
    /// Sessions and keys are revoked right away. Returns the account and the token to cancel
    /// (it goes in the email link).
    ///
    /// Requires the right password, the username typed in full, and not being the last
    /// administrator ([`UsersError::Invalid`] otherwise). Sets `in_eliminazione` and
    /// `delete_at` = now + [`DELETE_DAYS`] days, deletes sessions and API/token rows, and
    /// audits the request.
    pub fn request_deletion(&self, id: Uuid, password: &str, username: &str) -> Result<(User, String)> {
        let user = self.get(id).ok_or_else(|| UsersError::NotFound(cs_i18n::tr!("users-utente-2", id = id)))?;
        let hash = self.password_hash(id).unwrap_or_default();
        if !verify_password(&hash, password) {
            return Err(invalid(cs_i18n::tr!("users-password-non-giusta")));
        }
        if username.trim().to_lowercase() != user.username {
            return Err(invalid(cs_i18n::tr!("users-confermare-scrivi-tuo-nome-utente", v0 = user.username)));
        }
        if self.is_last_admin(id) {
            return Err(invalid(cs_i18n::tr!("users-sei-ultimo-amministratore-prima-rendi")));
        }
        let at = now() + DELETE_DAYS * 86_400;
        {
            let conn = self.conn();
            conn.execute(
                "UPDATE users SET status = 'in_eliminazione', delete_at = ?1 WHERE id = ?2",
                params![at, id],
            )?;
            conn.execute("DELETE FROM sessions WHERE user = ?1", [id])?;
            conn.execute("DELETE FROM api_keys WHERE user = ?1", [id])?;
            conn.execute("DELETE FROM tokens WHERE user = ?1", [id])?;
            Self::audit(&conn, Some(id), Some(id), "eliminazione richiesta", None)?;
        }
        let token = self.cancel_token(id)?;
        Ok((self.get(id).ok_or_else(|| UsersError::NotFound(cs_i18n::tr!("users-utente-2", id = id)))?, token))
    }

    /// A link to cancel the deletion (valid until the deletion day).
    ///
    /// Only for an account currently in `in_eliminazione` ([`UsersError::Invalid`]
    /// otherwise); the token lives at least one hour (or until `delete_at`, whichever is
    /// later).
    pub fn cancel_token(&self, id: Uuid) -> Result<String> {
        let user = self.get(id).filter(|u| u.status == Status::InEliminazione).ok_or_else(|| invalid(cs_i18n::tr!("users-account-non-eliminazione")))?;
        let secs = user.delete_at.unwrap_or(0).saturating_sub(now()).max(3600);
        self.add_token("annulla", Some(id), false, None, secs, None)
    }

    /// The account of a cancellation link, if it's still valid.
    ///
    /// Looks up the `annulla`-kind token's account and returns it only when still in
    /// `in_eliminazione`; otherwise `None`.
    pub fn cancel_target(&self, token: &str) -> Option<User> {
        let id: Uuid = self
            .conn()
            .query_row(
                "SELECT user FROM tokens WHERE hash = ?1 AND kind = 'annulla' AND expires > ?2",
                params![digest(token), now()],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()?;
        self.get(id).filter(|u| u.status == Status::InEliminazione)
    }

    /// Cancels the deletion: the account becomes active again and a session opens.
    ///
    /// Backs `in_eliminazione` out to `attivo`, clears `delete_at` and the cancel tokens,
    /// audits the cancellation, and opens a fresh session for the account.
    pub fn cancel_deletion(&self, token: &str) -> Result<(User, String)> {
        let user = self.cancel_target(token).ok_or_else(|| invalid(cs_i18n::tr!("users-link-non-valido-scaduto")))?;
        {
            let conn = self.conn();
            conn.execute("UPDATE users SET status = 'attivo', delete_at = NULL WHERE id = ?1", [user.id])?;
            conn.execute("DELETE FROM tokens WHERE user = ?1 AND kind = 'annulla'", [user.id])?;
            Self::audit(&conn, Some(user.id), Some(user.id), "eliminazione annullata", None)?;
        }
        let session = self.open_session(user.id)?;
        Ok((self.get(user.id).ok_or_else(|| UsersError::NotFound(format!("utente {}", user.id)))?, session))
    }

    /// The accounts being deleted (their spaces aren't visible).
    pub fn deleting(&self) -> HashSet<Uuid> {
        self.list().into_iter().filter(|u| u.status == Status::InEliminazione).map(|u| u.id).collect()
    }

    /// The accounts whose second-thought time is over.
    ///
    /// Those still `in_eliminazione` whose `delete_at` has passed; the periodic deletion
    /// task works from this list.
    pub fn due_deletions(&self) -> Vec<User> {
        let t = now();
        self.list().into_iter().filter(|u| u.status == Status::InEliminazione && u.delete_at.is_some_and(|d| d <= t)).collect()
    }

    /// May an administrator (`by`) delete the account `id` right away? Not their own (that
    /// goes through the profile, with the 30 days) and not the last administrator.
    ///
    /// Returns the user when allowed, or [`UsersError::Invalid`] for its own account or the
    /// last administrator, [`UsersError::NotFound`] for an unknown id.
    pub fn check_admin_delete(&self, id: Uuid, by: Uuid) -> Result<User> {
        let user = self.get(id).ok_or_else(|| UsersError::NotFound(cs_i18n::tr!("users-utente-2", id = id)))?;
        if id == by {
            return Err(UsersError::Invalid(cs_i18n::tr!("users-proprio-account-dal-profilo")));
        }
        if self.is_last_admin(id) {
            return Err(UsersError::Invalid(cs_i18n::tr!("users-serve-almeno-amministratore")));
        }
        Ok(user)
    }

    /// Removes the account (with sessions, keys, links, consents, pending connections and
    /// the queued mail for its address). A row stays in the audit log, with the username and
    /// without the email. The spaces are removed by the caller, first. Username and email
    /// become free.
    ///
    /// [`UsersError::NotFound`] for an unknown id. Cascades are handled by the database
    /// foreign keys (sessions, keys, links, consents, pending connections); the outbox rows
    /// for the account's email are deleted here; the spaces must already be gone.
    pub fn purge_user(&self, id: Uuid, by: Option<Uuid>) -> Result<()> {
        let user = self.get(id).ok_or_else(|| UsersError::NotFound(cs_i18n::tr!("users-utente-2", id = id)))?;
        let conn = self.conn();
        conn.execute("DELETE FROM users WHERE id = ?1", [id])?;
        if let Some(email) = &user.email {
            conn.execute("DELETE FROM outbox WHERE recipient = ?1", [email])?;
        }
        Self::audit(&conn, Some(id), by, "account eliminato", Some(&user.username))?;
        Ok(())
    }

    /// The audit entries that concern an account (for "Download my data").
    ///
    /// Returns every audit row where the account is either the subject (`user`) or the one
    /// who acted (`by`), in id order.
    pub fn audit_of(&self, user: Uuid) -> Vec<AuditEntry> {
        let conn = self.conn();
        let Ok(mut st) = conn.prepare("SELECT at, user, by, action, details FROM audit WHERE user = ?1 OR by = ?1 ORDER BY id") else {
            return Vec::new();
        };
        st.query_map([user], |r| Ok(AuditEntry { at: r.get(0)?, user: r.get(1)?, by: r.get(2)?, action: r.get(3)?, details: r.get(4)? }))
            .map(|rows| rows.filter_map(|r| r.ok()).collect())
            .unwrap_or_default()
    }
}
