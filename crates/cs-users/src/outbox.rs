//! The mail queue (`outbox`): those who compose them (the pages) queue them, the server
//! sends them and retries. A mail that does not go out does not block the registration and
//! is visible in *Utenti…*.

use rusqlite::params;
use serde::Serialize;

use crate::{now, Result, Users};

/// Attempts before giving up.
pub const MAX_ATTEMPTS: u32 = 8;

/// A mail to send.
#[derive(Debug, Clone, Serialize)]
pub struct Mail {
    /// The row id in the `outbox` table.
    pub id: i64,
    /// The recipient's address.
    pub recipient: String,
    /// The subject line.
    pub subject: String,
    /// Plain text.
    pub body: String,
    /// Unix seconds of enqueueing.
    pub created: u64,
    /// How many attempts were made so far.
    pub attempts: u32,
    /// Unix seconds when it was sent, if it was.
    pub sent_at: Option<u64>,
    /// The last error, if a send failed.
    pub error: Option<String>,
}

/// Reads a `Mail` from the current SQLite row.
///
/// Reads the eight columns in [`COLUMNS`] order; fails if any column is of the wrong type.
fn mail_row(r: &rusqlite::Row) -> rusqlite::Result<Mail> {
    Ok(Mail {
        id: r.get(0)?,
        recipient: r.get(1)?,
        subject: r.get(2)?,
        body: r.get(3)?,
        created: r.get(4)?,
        attempts: r.get(5)?,
        sent_at: r.get(6)?,
        error: r.get(7)?,
    })
}

/// The `outbox` columns, in the order [`mail_row`] reads them.
const COLUMNS: &str = "id, recipient, subject, body, created, attempts, sent_at, error";

impl Users {
    /// Queues a mail.
    ///
    /// Inserts a new row with `next_at` equal to now; returns the new row id.
    pub fn enqueue_mail(&self, recipient: &str, subject: &str, body: &str) -> Result<i64> {
        let conn = self.conn();
        let t = now();
        conn.execute(
            "INSERT INTO outbox (recipient, subject, body, created, next_at) VALUES (?1, ?2, ?3, ?4, ?4)",
            params![recipient, subject, body, t],
        )?;
        Ok(conn.last_insert_rowid())
    }

    /// The mails due to be sent now.
    ///
    /// Returns at most `limit` mails whose send time has come, ordered by id, excluding
    /// already-sent ones and those past [`MAX_ATTEMPTS`]. Returns an empty vector on any
    /// query failure instead of panicking.
    pub fn due_mail(&self, limit: usize) -> Vec<Mail> {
        let conn = self.conn();
        let Ok(mut st) = conn.prepare(&format!(
            "SELECT {COLUMNS} FROM outbox WHERE sent_at IS NULL AND attempts < ?1 AND next_at <= ?2 ORDER BY id LIMIT ?3"
        )) else {
            return Vec::new();
        };
        st.query_map(params![MAX_ATTEMPTS, now(), limit as i64], mail_row)
            .map(|rows| rows.filter_map(|r| r.ok()).collect())
            .unwrap_or_default()
    }

    /// Marks a mail as sent: its body is cleared (it holds secret links), the row remains.
    pub fn mail_sent(&self, id: i64) -> Result<()> {
        self.conn().execute("UPDATE outbox SET sent_at = ?1, error = NULL, body = '' WHERE id = ?2", params![now(), id])?;
        Ok(())
    }

    /// A failed attempt: retried after 1, 2, 4… minutes (at most an hour).
    ///
    /// Increments the attempt counter and schedules the next attempt at an exponential
    /// backoff (`60 << min(attempts, 6)` seconds, capped at 3600), recording the error.
    pub fn mail_failed(&self, id: i64, error: &str) -> Result<()> {
        let conn = self.conn();
        let attempts: u32 = conn.query_row("SELECT attempts FROM outbox WHERE id = ?1", [id], |r| r.get(0))?;
        let wait = (60u64 << attempts.min(6)).min(3600);
        conn.execute(
            "UPDATE outbox SET attempts = attempts + 1, next_at = ?1, error = ?2 WHERE id = ?3",
            params![now() + wait, error, id],
        )?;
        Ok(())
    }

    /// The most recent mails (sent or not), for the admins.
    ///
    /// Returns up to `limit` mails, newest first, or an empty vector on any query failure.
    pub fn recent_mail(&self, limit: usize) -> Vec<Mail> {
        let conn = self.conn();
        let Ok(mut st) = conn.prepare(&format!("SELECT {COLUMNS} FROM outbox ORDER BY id DESC LIMIT ?1")) else {
            return Vec::new();
        };
        st.query_map([limit as i64], mail_row).map(|rows| rows.filter_map(|r| r.ok()).collect()).unwrap_or_default()
    }

    /// Removes from the queue the mails sent more than 30 days ago (they hold links and
    /// addresses).
    ///
    /// Also removes unsent mails older than 30 days; returns the number of rows deleted.
    pub fn purge_sent_mail(&self) -> Result<usize> {
        let limit = now().saturating_sub(30 * 86_400);
        Ok(self.conn().execute("DELETE FROM outbox WHERE (sent_at IS NOT NULL AND sent_at < ?1) OR created < ?1", [limit])?)
    }
}
