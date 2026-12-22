//! Dagli account in file JSON (fase 8, cartella `users/`) a `system.db`.
//!
//! Si fa una volta, all'apertura, se il database non ha account e la cartella `users/` sì:
//! account (con hash delle password e delle chiavi API), sessioni e inviti ancora validi.
//! Poi `users/` diventa `users.bak/`, da tenere finché non si è sicuri.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use rusqlite::{params, Connection};
use serde::Deserialize;
use uuid::Uuid;

use crate::{now, Result, UsersError};

/// An account as stored in the old JSON files of `users/`.
#[derive(Deserialize)]
struct OldUser {
    /// The account id, also used as the file name.
    id: Uuid,
    /// The username used to log in.
    username: String,
    /// The display name.
    name: String,
    /// Whether the account is an administrator.
    #[serde(default)]
    admin: bool,
    /// Whether the account is disabled.
    #[serde(default)]
    disabled: bool,
    /// Creation timestamp (unix seconds).
    created: u64,
    /// The password hash.
    password: String,
    /// The API keys of the account.
    #[serde(default)]
    api_keys: Vec<OldKey>,
}

/// An API key of an old account.
#[derive(Deserialize)]
struct OldKey {
    /// The id of the key.
    id: Uuid,
    /// The name of the key.
    name: String,
    /// Creation timestamp (unix seconds).
    created: u64,
    /// Last use timestamp, if ever used.
    #[serde(default)]
    last_used: Option<u64>,
    /// The hash of the key.
    hash: String,
}

/// A login session in the old `sessions.json` file.
#[derive(Deserialize)]
struct OldSession {
    /// The account the session belongs to.
    user: Uuid,
    /// Creation timestamp (unix seconds).
    created: u64,
    /// Expiration timestamp (unix seconds).
    expires: u64,
}

/// An invite or reset token in the old `invites.json` file.
#[derive(Deserialize)]
struct OldInvite {
    /// For a password-reset token, the id of the target user; an invite otherwise.
    #[serde(default)]
    reset: Option<Uuid>,
    /// Whether the invite grants administrator rights.
    #[serde(default)]
    admin: bool,
    /// Who sent the invite, when known.
    #[serde(default)]
    by: Option<Uuid>,
    /// Creation timestamp (unix seconds).
    created: u64,
    /// Expiration timestamp (unix seconds).
    expires: u64,
}

/// Reads and deserializes a JSON file, or returns the default value on any error.
fn read<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> T {
    fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// How many accounts moved from the files to the database (0: nothing to do).
///
/// Runs the one-time migration of phase 8: when the database has no account yet and the old
/// `users/` folder exists, it reads every `*.json` account file (files not named after
/// a uuid are ignored, those that do not parse are logged and skipped), the sessions and the invites still
/// valid at the current time, and inserts them — with the password and API-key hashes — plus
/// an audit entry, in a single transaction. On success the `users/` folder is renamed to
/// `users.bak/` (kept until the migration is known to be good). Returns the number of
/// migrated accounts, 0 when the folder is absent or the database already has users; a folder
/// that cannot be read is an error.
pub(crate) fn from_files(conn: &mut Connection, data_dir: &Path) -> Result<usize> {
    let dir = data_dir.join("users");
    if !dir.is_dir() {
        return Ok(0);
    }
    let has_users: bool = conn.query_row("SELECT EXISTS (SELECT 1 FROM users)", [], |r| r.get(0)).map_err(db)?;
    if has_users {
        return Ok(0);
    }
    let mut users = Vec::new();
    for entry in fs::read_dir(&dir).map_err(|source| UsersError::Io { path: dir.clone(), source })?.flatten() {
        let path = entry.path();
        let is_account = path.extension().is_some_and(|x| x == "json")
            && path.file_stem().and_then(|s| s.to_str()).is_some_and(|s| s.parse::<Uuid>().is_ok());
        if !is_account {
            continue;
        }
        match fs::read(&path).map_err(|e| e.to_string()).and_then(|b| serde_json::from_slice::<OldUser>(&b).map_err(|e| e.to_string())) {
            Ok(u) => users.push(u),
            Err(e) => tracing::warn!(file = %path.display(), "account non leggibile, non migrato: {e}"),
        }
    }
    let sessions: HashMap<String, OldSession> = read(&dir.join("sessions.json"));
    let invites: HashMap<String, OldInvite> = read(&dir.join("invites.json"));
    let t = now();
    let tx = conn.transaction().map_err(db)?;
    for u in &users {
        tx.execute(
            "INSERT INTO users (id, username, name, password, admin, disabled, created) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![u.id, u.username, u.name, u.password, u.admin, u.disabled, u.created],
        )
        .map_err(db)?;
        for k in &u.api_keys {
            tx.execute(
                "INSERT INTO api_keys (id, user, name, hash, created, last_used) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![k.id, u.id, k.name, k.hash, k.created, k.last_used],
            )
            .map_err(db)?;
        }
    }
    let known: std::collections::HashSet<Uuid> = users.iter().map(|u| u.id).collect();
    for (hash, s) in sessions.iter().filter(|(_, s)| s.expires > t && known.contains(&s.user)) {
        tx.execute("INSERT INTO sessions (hash, user, created, expires) VALUES (?1, ?2, ?3, ?4)", params![hash, s.user, s.created, s.expires])
            .map_err(db)?;
    }
    for (hash, i) in invites.iter().filter(|(_, i)| i.expires > t && i.reset.is_none_or(|u| known.contains(&u))) {
        let kind = if i.reset.is_some() { "password" } else { "invito" };
        tx.execute(
            "INSERT INTO tokens (hash, kind, user, admin, by, created, expires) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![hash, kind, i.reset, i.admin, i.by, i.created, i.expires],
        )
        .map_err(db)?;
    }
    tx.execute(
        "INSERT INTO audit (at, action, details) VALUES (?1, 'migrazione', ?2)",
        params![t, format!("{} account dai file di users/", users.len())],
    )
    .map_err(db)?;
    tx.commit().map_err(db)?;
    // I file vecchi restano, con un altro nome: il database è ormai la fonte.
    let bak = data_dir.join("users.bak");
    if !bak.exists() {
        if let Err(e) = fs::rename(&dir, &bak) {
            tracing::warn!("users/ non rinominata in users.bak/: {e}");
        }
    }
    Ok(users.len())
}

/// Wraps a `rusqlite` error as a database error.
///
/// Turns any [`rusqlite::Error`] into [`UsersError::Db`] with its message, for the callers
/// that work on the connection inside this module.
fn db(e: rusqlite::Error) -> UsersError {
    UsersError::Db(e.to_string())
}
