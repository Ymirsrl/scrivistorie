//! The server's users (`scrivistorie-server`): accounts, passwords, browser sessions, API
//! keys, invites and links to choose a new password. The desktop app (`scrivistorie`) does
//! not need any of this: there is a single implicit user.
//!
//! Everything lives in `<data folder>/system.db` (SQLite, see [`db`]) — the only data file
//! that is not rebuilt from the spaces, so it must be backed up together with them. Accounts
//! created before phase 10.1 lived in `users/*.json` and are migrated into the database the
//! first time it is opened ([`migrate`]).
//!
//! No secret is stored in the clear: passwords use Argon2id, and tokens (sessions, keys,
//! invites: 256 random bits) use BLAKE3, which is enough for such long random secrets.
//!
//! The public surface is [`Users`] (the store) with its records ([`User`], [`ApiKey`],
//! [`Invite`], [`AuditEntry`]) and the [`Status`] enum; the `collega`, `iscrizione`,
//! `outbox`, `password` and `profilo` modules implement the link flow, sign-up, outbox,
//! password rules and the profile handling on top of it.

mod db;
pub mod collega;
pub mod iscrizione;
mod migrate;
pub mod outbox;
pub mod password;
pub mod profilo;

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use argon2::Argon2;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Serialize;
use uuid::Uuid;

pub use password::MIN_PASSWORD;

/// How long a browser session lasts.
pub const SESSION_DAYS: u64 = 30;
/// How long an invite or a new-password link stays valid.
pub const INVITE_DAYS: u64 = 7;
/// Prefix of the API keys, so they are recognizable at a glance.
pub const KEY_PREFIX: &str = "csk_";
/// The database file, inside the data folder.
pub const DB_FILE: &str = "system.db";

/// The errors of the users store: validation problems, wrong credentials, missing records,
/// I/O and database failures, or an account that is not active yet.
#[derive(Debug, thiserror::Error)]
pub enum UsersError {
    /// An invalid argument or state, with a localized message.
    #[error("{0}")]
    Invalid(String),
    /// Wrong username/password, or a disabled account.
    #[error("{}", cs_i18n::tr!("users-nome-utente-password-non-validi"))]
    BadCredentials,
    /// The requested account (or key/invite) was not found.
    #[error("{}", cs_i18n::tr!("users-non-trovato", v0 = .0))]
    NotFound(String),
    /// An I/O failure on `path`.
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
    /// A database failure, with the account database's message.
    #[error("{}", cs_i18n::tr!("users-database-degli-account", v0 = .0))]
    Db(String),
    /// The password is right, but the account is not active yet. Only said after the
    /// password has been checked, so it does not reveal who is registered.
    #[error("{}", .0.message())]
    NotActive(Status),
}

/// The status of an account (from phase 10.2), serialized as snake_case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// The account can log in and use its keys. Also the fallback for unknown stored values.
    Attivo,
    /// Registered, but has not confirmed its email yet.
    InAttesa,
    /// Email confirmed, waiting for an administrator to approve it.
    DaApprovare,
    /// Asked to be deleted: it will be at `delete_at`, unless it cancels.
    InEliminazione,
}

impl Status {
    /// Parses a status from its stored string form: the snake_case values map to their
    /// variants, and anything unknown becomes `Attivo` (forward-compatible with future
    /// values).
    fn parse(s: &str) -> Status {
        match s {
            "in_attesa" => Status::InAttesa,
            "da_approvare" => Status::DaApprovare,
            "in_eliminazione" => Status::InEliminazione,
            _ => Status::Attivo,
        }
    }

    /// Returns the status as its stored snake_case string form, the inverse of
    /// [`parse`](Status::parse): `"attivo"`, `"in_attesa"`, `"da_approvare"`,
    /// `"in_eliminazione"`.
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Attivo => "attivo",
            Status::InAttesa => "in_attesa",
            Status::DaApprovare => "da_approvare",
            Status::InEliminazione => "in_eliminazione",
        }
    }

    /// Returns a localized message describing this status, for the UI (for example why the
    /// account cannot log in).
    pub fn message(self) -> String {
        match self {
            Status::Attivo => cs_i18n::tr!("users-account-attivo"),
            Status::InAttesa => cs_i18n::tr!("users-manca-conferma-mail-apri-link"),
            Status::DaApprovare => cs_i18n::tr!("users-account-aspetta-approvazione-amministratore"),
            Status::InEliminazione => cs_i18n::tr!("users-account-sta-essere-eliminato"),
        }
    }
}

/// The crate's result type, using [`UsersError`] as the error.
pub type Result<T> = std::result::Result<T, UsersError>;

/// Builds an [`UsersError::Invalid`] from a message: the generic "bad argument or state"
/// error used by the validation checks.
pub(crate) fn invalid(msg: impl Into<String>) -> UsersError {
    UsersError::Invalid(msg.into())
}

/// Converts a rusqlite error into a [`UsersError`] so `?` works directly in the database
/// code; the error message is preserved in the `Db` variant.
impl From<rusqlite::Error> for UsersError {
    /// Wraps the rusqlite error message in the database error variant.
    fn from(e: rusqlite::Error) -> Self {
        UsersError::Db(e.to_string())
    }
}

/// An account of the server: identity plus the state that governs access. The list of API
/// keys is filled when an account is read from the store (and is skipped in serialization).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct User {
    /// The account's unique id.
    pub id: Uuid,
    /// What one types to log in: lowercase letters, digits, `.`, `_`, `-`.
    pub username: String,
    /// The email (lowercased). Accounts born before phase 10.1 may not have one.
    pub email: Option<String>,
    /// Whether the email was confirmed with the link sent there (from phase 10.2).
    pub email_confirmed: bool,
    /// How the user appears to others (comments, sharing).
    pub name: String,
    /// Whether the user is an administrator.
    pub admin: bool,
    /// A disabled account cannot log in and its keys do not work; its spaces remain.
    pub disabled: bool,
    /// The state: active, email to confirm, to approve, being deleted.
    pub status: Status,
    /// Unix seconds.
    pub created: u64,
    /// Unix seconds of the last login, if any.
    pub last_login: Option<u64>,
    /// When the account will be deleted (state `in_eliminazione`).
    pub delete_at: Option<u64>,
    /// Their API keys (empty in [`Users::list`]).
    #[serde(skip)]
    pub api_keys: Vec<ApiKey>,
}

/// An API key (for programs and synchronization). The secret is seen only once, at creation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ApiKey {
    /// The key's unique id.
    pub id: Uuid,
    /// A name chosen by the owner, for recognizing it.
    pub name: String,
    /// Unix seconds of creation.
    pub created: u64,
    /// Unix seconds of the last use, if any.
    pub last_used: Option<u64>,
    /// Created by linking the app (`collega`), not by hand.
    pub device: bool,
}

/// An invite: creates an account, or (with `reset`) lets one that already exists choose a
/// new password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invite {
    /// For a password reset: the account it concerns; `None` for an account-creating invite.
    pub reset: Option<Uuid>,
    /// Whether the account created from this invite is an administrator.
    pub admin: bool,
    /// Who created it (`None`: the server, for the first administrator, or the command line).
    pub by: Option<Uuid>,
    /// Unix seconds of creation.
    pub created: u64,
    /// Unix seconds of expiry.
    pub expires: u64,
}

/// A row of the account audit log.
#[derive(Debug, Clone, Serialize)]
pub struct AuditEntry {
    /// Unix seconds of the event.
    pub at: u64,
    /// The account the event concerns, if any.
    pub user: Option<Uuid>,
    /// Who did it, if any (`None`: the system or the command line).
    pub by: Option<Uuid>,
    /// The action performed (a short code such as "account creato").
    pub action: String,
    /// Extra details, if any (for example "amministratore").
    pub details: Option<String>,
}

/// The data for a new account (from an invite).
#[derive(Debug, Default, Clone)]
pub struct NewAccount<'a> {
    /// The username, normalized when the account is created.
    pub username: &'a str,
    /// The display name.
    pub name: &'a str,
    /// Optional with invites; required with sign-up from phase 10.2.
    pub email: &'a str,
    /// The password, checked against the password rules before storing the hash.
    pub password: &'a str,
}

/// The accounts of a data folder: opens the shared `system.db` database and runs all
/// account, session, key and invite operations on it. One instance per server process.
pub struct Users {
    /// The database file path.
    path: PathBuf,
    /// A single connection: operations are short; the slow parts (Argon2) stay outside the
    /// lock. The command line opens the same file from another process (WAL).
    conn: Mutex<Connection>,
}

/// Current time as Unix seconds (0 if the clock is before the epoch).
pub(crate) fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// A random 256-bit secret, as lowercase hexadecimal. Enough entropy for tokens.
pub(crate) fn secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

/// The BLAKE3 digest of a token, as hexadecimal: what is stored instead of the token itself.
pub(crate) fn digest(token: &str) -> String {
    blake3::hash(token.as_bytes()).to_hex().to_string()
}

/// Hashes a password with Argon2id using a fresh random salt, returning the PHC string
/// (which embeds the salt and the parameters).
fn hash_password(password: &str) -> Result<String> {
    let h: PasswordHash = Argon2::default()
        .hash_password_with_salt(password.as_bytes(), Uuid::new_v4().as_bytes())
        .map_err(|e| invalid(e.to_string()))?;
    Ok(h.to_string())
}

/// Checks a password against a PHC Argon2id hash; `false` also for a malformed hash.
pub(crate) fn verify_password(hash: &str, password: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
}

/// A reference hash, so probing a non-existent account takes as long as a real one.
fn dummy_hash() -> &'static str {
    static H: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    H.get_or_init(|| hash_password("password-che-non-esiste").unwrap_or_default())
}

/// Checks and normalizes a username: trims it, lowercases it, and requires 2–32 characters
/// of letters, digits, `.`, `_`, `-`. Returns an `Invalid` error with a localized message
/// otherwise.
pub fn normalize_username(name: &str) -> Result<String> {
    let u = name.trim().to_lowercase();
    if !(2..=32).contains(&u.chars().count()) {
        return Err(invalid(cs_i18n::tr!("users-nome-utente-va-2-32")));
    }
    if !u.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-')) {
        return Err(invalid(cs_i18n::tr!("users-nome-utente-ammette-solo-lettere")));
    }
    Ok(u)
}

/// Checks and normalizes an email: trims and lowercases it, requires a single `@` with a
/// non-empty local part of at most 64 characters and a domain that contains a dot and has no
/// spaces or empty labels, and at most 254 characters in total. Does not verify the mailbox
/// exists: the confirmation step does that. Returns an `Invalid` error otherwise.
pub fn normalize_email(email: &str) -> Result<String> {
    let e = email.trim().to_lowercase();
    let bad = || invalid(cs_i18n::tr!("users-mail-non-sembra-valida"));
    if e.len() > 254 || e.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(bad());
    }
    let (local, domain) = e.split_once('@').ok_or_else(bad)?;
    let domain_ok = domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains("..")
        && !domain.contains('@')
        && domain.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '-'));
    if local.is_empty() || local.len() > 64 || !domain_ok {
        return Err(bad());
    }
    Ok(e)
}

/// The columns of the `users` table in the fixed order read by [`user_row`]; always select in
/// this order so `user_row` matches.
const USER_COLUMNS: &str = "id, username, email, email_confirmed, name, admin, disabled, created, last_login, status, delete_at";

/// Builds a [`User`] from a database row in [`USER_COLUMNS`] order (without its API keys,
/// which are loaded separately).
fn user_row(r: &Row) -> rusqlite::Result<User> {
    Ok(User {
        id: r.get(0)?,
        username: r.get(1)?,
        email: r.get(2)?,
        email_confirmed: r.get(3)?,
        name: r.get(4)?,
        admin: r.get(5)?,
        disabled: r.get(6)?,
        created: r.get(7)?,
        last_login: r.get(8)?,
        status: Status::parse(&r.get::<_, String>(9)?),
        delete_at: r.get(10)?,
        api_keys: Vec::new(),
    })
}

impl Users {
    /// Opens (or creates) `<data>/system.db`, creating the data folder if needed. On the
    /// first open it migrates the accounts that were stored in `users/*.json` (before phase 10.1)
    /// into the database, leaving the old files in `users.bak/`. Can fail with an I/O or
    /// database error.
    pub fn open(data_dir: &Path) -> Result<Users> {
        std::fs::create_dir_all(data_dir).map_err(|source| UsersError::Io { path: data_dir.to_path_buf(), source })?;
        let path = data_dir.join(DB_FILE);
        let mut conn = db::open(&path)?;
        let n = migrate::from_files(&mut conn, data_dir)?;
        if n > 0 {
            tracing::info!(account = n, "account passati da users/ a {DB_FILE} (i file vecchi sono in users.bak/)");
        }
        Ok(Users { path, conn: Mutex::new(conn) })
    }

    /// The database file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Writes a consistent copy of the database to `dest` (which must not exist), even while
    /// the server is running: copying `system.db` by hand while the server writes can
    /// truncate it. Uses `VACUUM INTO`, then makes the copy readable only by the owner on
    /// Unix. Errors if `dest` already exists.
    pub fn backup(&self, dest: &Path) -> Result<()> {
        if dest.exists() {
            return Err(invalid(cs_i18n::tr!("users-c-gia", v0 = dest.display())));
        }
        let d = dest.to_str().ok_or_else(|| invalid(cs_i18n::tr!("users-percorso-non-valido")))?;
        self.conn().execute("VACUUM INTO ?1", [d])?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dest, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    /// Locks and returns the connection guard, recovering a poisoned mutex.
    pub(crate) fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Returns the user matching `condition` (a SQL condition string with `?1` bound to
    /// `param`) with its API keys filled in, if any. `None` if no row matches or the query
    /// fails.
    fn user_where(&self, condition: &str, param: &dyn rusqlite::ToSql) -> Option<User> {
        let conn = self.conn();
        let mut user = conn
            .query_row(&format!("SELECT {USER_COLUMNS} FROM users WHERE {condition}"), [param], user_row)
            .optional()
            .ok()
            .flatten()?;
        user.api_keys = keys_of(&conn, user.id).unwrap_or_default();
        Some(user)
    }

    /// Adds a row to the audit log (at the current time): the `action`, the account it
    /// concerns (`user`), who did it (`by`), plus optional details.
    pub(crate) fn audit(conn: &Connection, user: Option<Uuid>, by: Option<Uuid>, action: &str, details: Option<&str>) -> rusqlite::Result<()> {
        conn.execute(
            "INSERT INTO audit (at, user, by, action, details) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![now(), user, by, action, details],
        )
        .map(|_| ())
    }

    // --- account ------------------------------------------------------------------

    /// Whether there is no account at all yet (then a first administrator is needed).
    pub fn is_empty(&self) -> bool {
        self.conn().query_row("SELECT NOT EXISTS (SELECT 1 FROM users)", [], |r| r.get(0)).unwrap_or(true)
    }

    /// All accounts ordered by username (without their API keys); an empty list if the query
    /// fails.
    pub fn list(&self) -> Vec<User> {
        let conn = self.conn();
        let Ok(mut st) = conn.prepare(&format!("SELECT {USER_COLUMNS} FROM users ORDER BY username")) else {
            return Vec::new();
        };
        st.query_map([], user_row).map(|rows| rows.filter_map(|r| r.ok()).collect()).unwrap_or_default()
    }

    /// The account with this id, if any (with its API keys).
    pub fn get(&self, id: Uuid) -> Option<User> {
        self.user_where("id = ?1", &id)
    }

    /// The account with this username, if any (trimmed and lowercased first).
    pub fn find(&self, username: &str) -> Option<User> {
        self.user_where("username = ?1", &username.trim().to_lowercase())
    }

    /// The account with this email, if any (trimmed and lowercased first).
    pub fn find_by_email(&self, email: &str) -> Option<User> {
        self.user_where("email = ?1", &email.trim().to_lowercase())
    }

    /// The account for a username, or by email when it contains an `@`: what one writes to
    /// log in.
    pub fn find_login(&self, login: &str) -> Option<User> {
        if login.contains('@') {
            self.find_by_email(login)
        } else {
            self.find(login)
        }
    }

    /// Whether the email is already used by another account (`except` is excluded).
    pub(crate) fn email_taken(conn: &Connection, email: &str, except: Option<Uuid>) -> rusqlite::Result<bool> {
        conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM users WHERE email = ?1 AND id IS NOT ?2)",
            params![email, except],
            |r| r.get(0),
        )
    }

    /// Creates an active account (with an audit entry) from the given data; see
    /// [`insert_user`](Self::insert_user) for the validation performed.
    fn create_user(&self, new: &NewAccount, admin: bool, by: Option<Uuid>) -> Result<User> {
        self.insert_user(new, admin, by, Status::Attivo, "account creato")
    }

    /// Validates and inserts an account with the given status, recording `action` in the
    /// audit log: normalizes username and email, checks the password rules against them,
    /// hashes the password with Argon2id, rejects a duplicate username or email, and returns
    /// the stored account (or a `NotFound` error if the read-back fails).
    pub(crate) fn insert_user(&self, new: &NewAccount, admin: bool, by: Option<Uuid>, status: Status, action: &str) -> Result<User> {
        let username = normalize_username(new.username)?;
        let email = match new.email.trim() {
            "" => None,
            e => Some(normalize_email(e)?),
        };
        let name = match new.name.trim() {
            "" => username.clone(),
            n => n.to_owned(),
        };
        password::check(new.password, &[&username, email.as_deref().unwrap_or(""), &name])?;
        let hash = hash_password(new.password)?;
        let conn = self.conn();
        let taken: bool = conn.query_row("SELECT EXISTS (SELECT 1 FROM users WHERE username = ?1)", [&username], |r| r.get(0))?;
        if taken {
            return Err(invalid(cs_i18n::tr!("users-nome-utente-gia-usato", username = username)));
        }
        if let Some(e) = &email {
            if Self::email_taken(&conn, e, None)? {
                return Err(invalid(cs_i18n::tr!("users-questa-mail-gia-usata-altro")));
            }
        }
        let id = Uuid::now_v7();
        conn.execute(
            "INSERT INTO users (id, username, email, name, password, admin, created, status) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![id, username, email, name, hash, admin, now(), status.as_str()],
        )?;
        Self::audit(&conn, Some(id), by, action, admin.then_some("amministratore"))?;
        drop(conn);
        self.get(id).ok_or_else(|| UsersError::NotFound(cs_i18n::tr!("users-utente-2", id = id)))
    }

    /// Runs a single-column `UPDATE users SET <column> = ?1 WHERE id = ?2` for an account
    /// and returns it; errors with `NotFound` if the account does not exist.
    fn update(&self, id: Uuid, sql: &str, value: &dyn rusqlite::ToSql) -> Result<User> {
        let n = self.conn().execute(sql, params![value, id])?;
        if n == 0 {
            return Err(UsersError::NotFound(cs_i18n::tr!("users-utente-2", id = id)));
        }
        self.get(id).ok_or_else(|| UsersError::NotFound(cs_i18n::tr!("users-utente-2", id = id)))
    }

    /// Sets the display name of an account (must not be empty after trimming).
    pub fn set_name(&self, id: Uuid, name: &str) -> Result<User> {
        let name = name.trim().to_owned();
        if name.is_empty() {
            return Err(invalid(cs_i18n::tr!("users-nome-vuoto")));
        }
        self.update(id, "UPDATE users SET name = ?1 WHERE id = ?2", &name)
    }

    /// Changes the email (empty: removes it). A new email starts unconfirmed; if the email is
    /// already used by another account the change fails. Returns the updated account.
    pub fn set_email(&self, id: Uuid, email: &str) -> Result<User> {
        let email = match email.trim() {
            "" => None,
            e => Some(normalize_email(e)?),
        };
        {
            let conn = self.conn();
            if let Some(e) = &email {
                if Self::email_taken(&conn, e, Some(id))? {
                    return Err(invalid(cs_i18n::tr!("users-questa-mail-gia-usata-altro")));
                }
            }
            let current: Option<Option<String>> =
                conn.query_row("SELECT email FROM users WHERE id = ?1", [id], |r| r.get(0)).optional()?;
            match current {
                None => return Err(UsersError::NotFound(cs_i18n::tr!("users-utente-2", id = id))),
                Some(c) if c == email => {}
                Some(_) => {
                    conn.execute("UPDATE users SET email = ?1, email_confirmed = 0 WHERE id = ?2", params![email, id])?;
                    Self::audit(&conn, Some(id), Some(id), "mail cambiata", None)?;
                }
            }
        }
        self.get(id).ok_or_else(|| UsersError::NotFound(cs_i18n::tr!("users-utente-2", id = id)))
    }

    /// The stored password hash of an account, if any.
    fn password_hash(&self, id: Uuid) -> Option<String> {
        self.conn().query_row("SELECT password FROM users WHERE id = ?1", [id], |r| r.get(0)).optional().ok().flatten()
    }

    /// Sets a new password for an account, invalidating outstanding reset links and writing
    /// `action` to the audit log. Validates the password against the account's username,
    /// email and name, and stores a fresh Argon2id hash.
    pub(crate) fn set_password(&self, id: Uuid, password: &str, by: Option<Uuid>, action: &str) -> Result<()> {
        let u = self.get(id).ok_or_else(|| UsersError::NotFound(cs_i18n::tr!("users-utente-2", id = id)))?;
        password::check(password, &[&u.username, u.email.as_deref().unwrap_or(""), &u.name])?;
        let hash = hash_password(password)?;
        let conn = self.conn();
        conn.execute("UPDATE users SET password = ?1 WHERE id = ?2", params![hash, id])?;
        // I link per scegliere una password nuova mandati prima non valgono più: chi ne avesse
        // uno non cambia la password appena scelta.
        conn.execute("DELETE FROM tokens WHERE kind = 'password' AND user = ?1", [id])?;
        Self::audit(&conn, Some(id), by, action, None)?;
        Ok(())
    }

    /// Verifies an account's current password (for changes that require it, like the email);
    /// errors with `NotFound` if the account does not exist and with `Invalid` if the
    /// password does not match.
    pub fn check_password(&self, id: Uuid, password: &str) -> Result<()> {
        let hash = self.password_hash(id).ok_or_else(|| UsersError::NotFound(cs_i18n::tr!("users-utente-2", id = id)))?;
        if !verify_password(&hash, password) {
            return Err(invalid(cs_i18n::tr!("users-password-attuale-non-giusta")));
        }
        Ok(())
    }

    /// Changes the password knowing the current one (verified first). Other sessions are
    /// closed, except the one in `keep_session` when given.
    pub fn change_password(&self, id: Uuid, old: &str, new: &str, keep_session: Option<&str>) -> Result<()> {
        let hash = self.password_hash(id).ok_or_else(|| UsersError::NotFound(cs_i18n::tr!("users-utente-2", id = id)))?;
        if !verify_password(&hash, old) {
            return Err(invalid(cs_i18n::tr!("users-password-attuale-non-giusta")));
        }
        self.set_password(id, new, Some(id), "password cambiata")?;
        self.close_sessions(id, keep_session)
    }

    /// Grants or revokes administrator on an account. The last active administrator cannot be
    /// removed (that would leave no one in charge). `by`: who decided, recorded in the audit
    /// log. Returns the updated account.
    pub fn set_admin(&self, id: Uuid, admin: bool, by: Option<Uuid>) -> Result<User> {
        if !admin && self.is_last_admin(id) {
            return Err(invalid(cs_i18n::tr!("users-serve-almeno-amministratore")));
        }
        let u = self.update(id, "UPDATE users SET admin = ?1 WHERE id = ?2", &admin)?;
        let _ = Self::audit(&self.conn(), Some(id), by, if admin { "amministratore" } else { "non più amministratore" }, None);
        Ok(u)
    }

    /// Disables or re-enables an account. Disabling closes its sessions (the last active
    /// administrator cannot be disabled). `by`: who decided (recorded in the audit log).
    pub fn set_disabled(&self, id: Uuid, disabled: bool, by: Option<Uuid>) -> Result<User> {
        if disabled && self.is_last_admin(id) {
            return Err(invalid(cs_i18n::tr!("users-ultimo-amministratore-non-disattiva")));
        }
        let u = self.update(id, "UPDATE users SET disabled = ?1 WHERE id = ?2", &disabled)?;
        let _ = Self::audit(&self.conn(), Some(id), by, if disabled { "disattivato" } else { "riattivato" }, None);
        if disabled {
            self.close_sessions(id, None)?;
        }
        Ok(u)
    }

    /// Whether `id` is the last active administrator and would leave none. Used to protect
    /// the last admin from being demoted or disabled.
    pub(crate) fn is_last_admin(&self, id: Uuid) -> bool {
        self.conn()
            .query_row(
                "SELECT (SELECT admin AND NOT disabled AND status = 'attivo' FROM users WHERE id = ?1)
                    AND (SELECT COUNT(*) FROM users WHERE admin AND NOT disabled AND status = 'attivo') = 1",
                [id],
                |r| r.get::<_, Option<bool>>(0),
            )
            .ok()
            .flatten()
            .unwrap_or(false)
    }

    /// The latest audit entries (most recent first), at most `limit`.
    pub fn audit_log(&self, limit: usize) -> Vec<AuditEntry> {
        let conn = self.conn();
        let Ok(mut st) = conn.prepare("SELECT at, user, by, action, details FROM audit ORDER BY id DESC LIMIT ?1") else {
            return Vec::new();
        };
        st.query_map([limit as i64], |r| {
            Ok(AuditEntry { at: r.get(0)?, user: r.get(1)?, by: r.get(2)?, action: r.get(3)?, details: r.get(4)? })
        })
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
    }

    // --- sessioni -----------------------------------------------------------------

    /// Logs in with username (or email) and password: returns the account and the session
    /// token. The password is always verified (with a dummy hash when the account does not
    /// exist, so probing is not faster) before any account-dependent error is returned;
    /// disabled accounts get `BadCredentials`, non-active ones `NotActive`. Updates
    /// `last_login`.
    pub fn login(&self, login: &str, password: &str) -> Result<(User, String)> {
        let user = self.find_login(login);
        let hash = user.as_ref().and_then(|u| self.password_hash(u.id)).unwrap_or_else(|| dummy_hash().to_owned());
        if !verify_password(&hash, password) {
            return Err(UsersError::BadCredentials);
        }
        let user = user.ok_or(UsersError::BadCredentials)?;
        if user.disabled {
            return Err(UsersError::BadCredentials);
        }
        if user.status != Status::Attivo {
            return Err(UsersError::NotActive(user.status));
        }
        let token = self.open_session(user.id)?;
        let _ = self.conn().execute("UPDATE users SET last_login = ?1 WHERE id = ?2", params![now(), user.id]);
        Ok((user, token))
    }

    /// Opens a new session for the user and returns its raw token (only the digest is stored).
    /// Also prunes sessions that have expired.
    pub(crate) fn open_session(&self, user: Uuid) -> Result<String> {
        let token = secret();
        let t = now();
        let conn = self.conn();
        conn.execute("DELETE FROM sessions WHERE expires <= ?1", [t])?;
        conn.execute(
            "INSERT INTO sessions (hash, user, created, expires) VALUES (?1, ?2, ?3, ?4)",
            params![digest(&token), user, t, t + SESSION_DAYS * 86_400],
        )?;
        Ok(token)
    }

    /// The account of a valid session (not expired, account active): checks the token's
    /// digest, loads the account and refuses disabled or non-active accounts. Marks the
    /// session as seen.
    pub fn session_user(&self, token: &str) -> Option<User> {
        let hash = digest(token);
        let id: Uuid = self
            .conn()
            .query_row("SELECT user FROM sessions WHERE hash = ?1 AND expires > ?2", params![hash, now()], |r| r.get(0))
            .optional()
            .ok()
            .flatten()?;
        let user = self.get(id).filter(|u| !u.disabled && u.status == Status::Attivo)?;
        self.seen(&hash);
        Some(user)
    }

    /// Logs out: the session with this token no longer counts.
    pub fn logout(&self, token: &str) -> Result<()> {
        self.conn().execute("DELETE FROM sessions WHERE hash = ?1", [digest(token)])?;
        Ok(())
    }

    /// Closes all the user's sessions except the one in `keep`, if any.
    pub fn close_sessions(&self, user: Uuid, keep: Option<&str>) -> Result<()> {
        let keep = keep.map(digest);
        self.conn().execute("DELETE FROM sessions WHERE user = ?1 AND hash IS NOT ?2", params![user, keep])?;
        Ok(())
    }

    // --- chiavi API -----------------------------------------------------------------

    /// Creates an API key for the user; returns the key (description) and its secret, which
    /// is shown only once (the database stores the digest). The name is trimmed, with
    /// "chiave" as the default when empty.
    pub fn create_api_key(&self, user: Uuid, name: &str) -> Result<(ApiKey, String)> {
        let name = match name.trim() {
            "" => "chiave".to_owned(),
            n => n.to_owned(),
        };
        if self.get(user).is_none() {
            return Err(UsersError::NotFound(cs_i18n::tr!("users-utente", user = user)));
        }
        let token = format!("{KEY_PREFIX}{}", secret());
        let key = ApiKey { id: Uuid::now_v7(), name, created: now(), last_used: None, device: false };
        self.conn().execute(
            "INSERT INTO api_keys (id, user, name, hash, created) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![key.id, user, key.name, digest(&token), key.created],
        )?;
        Ok((key, token))
    }

    /// Revokes an API key belonging to the user; errors with `NotFound` if the key is not
    /// found (or belongs to someone else).
    pub fn revoke_api_key(&self, user: Uuid, key: Uuid) -> Result<()> {
        let n = self.conn().execute("DELETE FROM api_keys WHERE id = ?1 AND user = ?2", params![key, user])?;
        if n == 0 {
            return Err(UsersError::NotFound(cs_i18n::tr!("users-chiave", key = key)));
        }
        Ok(())
    }

    /// The account of a valid API key: the token must start with the [`KEY_PREFIX`], match a
    /// stored digest and belong to an active, non-disabled account. Last use is updated at
    /// most once an hour.
    pub fn api_key_user(&self, token: &str) -> Option<User> {
        if !token.starts_with(KEY_PREFIX) {
            return None;
        }
        let (key, user, last): (Uuid, Uuid, Option<u64>) = self
            .conn()
            .query_row("SELECT id, user, last_used FROM api_keys WHERE hash = ?1", [digest(token)], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()
            .ok()
            .flatten()?;
        let user = self.get(user).filter(|u| !u.disabled && u.status == Status::Attivo)?;
        if last.is_none_or(|t| now().saturating_sub(t) > 3600) {
            let _ = self.conn().execute("UPDATE api_keys SET last_used = ?1 WHERE id = ?2", params![now(), key]);
        }
        Some(user)
    }

    // --- inviti ---------------------------------------------------------------------

    /// Creates a token in the `tokens` table (invite, password reset, …) and returns its raw
    /// value (only the digest is stored). Prunes expired tokens along the way.
    pub(crate) fn add_token(&self, kind: &str, user: Option<Uuid>, admin: bool, by: Option<Uuid>, secs: u64, data: Option<&str>) -> Result<String> {
        let token = secret();
        let t = now();
        let conn = self.conn();
        conn.execute("DELETE FROM tokens WHERE expires <= ?1", [t])?;
        conn.execute(
            "INSERT INTO tokens (hash, kind, user, admin, by, created, expires, data) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![digest(&token), kind, user, admin, by, t, t + secs, data],
        )?;
        Ok(token)
    }

    /// An invite to create an account (administrator or not), valid [`INVITE_DAYS`] days. The
    /// token goes in the link `/invito/<token>`.
    pub fn create_invite(&self, by: Option<Uuid>, admin: bool) -> Result<String> {
        self.add_token("invito", None, admin, by, INVITE_DAYS * 86_400, None)
    }

    /// A link to choose a new password (forgotten password), valid [`INVITE_DAYS`] days.
    pub fn create_reset(&self, by: Option<Uuid>, user: Uuid) -> Result<String> {
        if self.get(user).is_none() {
            return Err(UsersError::NotFound(cs_i18n::tr!("users-utente", user = user)));
        }
        self.add_token("password", Some(user), false, by, INVITE_DAYS * 86_400, None)
    }

    /// The invite described by a token, if it is still valid (not expired, and of kind
    /// `invito` or `password`). `reset` is set for password resets.
    pub fn invite(&self, token: &str) -> Option<Invite> {
        self.conn()
            .query_row(
                "SELECT kind, user, admin, by, created, expires FROM tokens
                 WHERE hash = ?1 AND expires > ?2 AND kind IN ('invito', 'password')",
                params![digest(token), now()],
                |r| {
                    let kind: String = r.get(0)?;
                    let user: Option<Uuid> = r.get(1)?;
                    Ok(Invite {
                        reset: if kind == "password" { user } else { None },
                        admin: r.get(2)?,
                        by: r.get(3)?,
                        created: r.get(4)?,
                        expires: r.get(5)?,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Uses an invite: creates the account (or sets a new password for the invited account)
    /// and opens a session. The invite is consumed. For a password reset only `password`
    /// counts and other sessions are closed. Returns the account and a session token.
    pub fn accept_invite(&self, token: &str, account: &NewAccount) -> Result<(User, String)> {
        let invite = self.invite(token).ok_or_else(|| invalid(cs_i18n::tr!("users-invito-non-valido-scaduto")))?;
        let user = match invite.reset {
            Some(id) => {
                self.set_password(id, account.password, invite.by, "password nuova da un link")?;
                self.close_sessions(id, None)?;
                self.get(id).ok_or_else(|| UsersError::NotFound(cs_i18n::tr!("users-utente-2", id = id)))?
            }
            None => self.create_user(account, invite.admin, invite.by)?,
        };
        self.conn().execute("DELETE FROM tokens WHERE hash = ?1", [digest(token)])?;
        let session = self.open_session(user.id)?;
        Ok((user, session))
    }

    /// How many invites are still valid (not expired).
    pub fn pending_invites(&self) -> usize {
        self.conn()
            .query_row("SELECT COUNT(*) FROM tokens WHERE kind = 'invito' AND expires > ?1", [now()], |r| r.get::<_, i64>(0))
            .map(|n| n as usize)
            .unwrap_or(0)
    }
}

/// The API keys of a user, oldest first.
fn keys_of(conn: &Connection, user: Uuid) -> rusqlite::Result<Vec<ApiKey>> {
    let mut st =
        conn.prepare("SELECT id, name, created, last_used, device FROM api_keys WHERE user = ?1 ORDER BY created")?;
    let rows = st.query_map([user], |r| {
        Ok(ApiKey { id: r.get(0)?, name: r.get(1)?, created: r.get(2)?, last_used: r.get(3)?, device: r.get::<_, i64>(4)? != 0 })
    })?;
    rows.collect()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod hash_compatibili {
    // Un hash fatto con argon2 0.5 (30 novembre 2026, passaggio ad argon2 0.6): si verifica ancora.
    /// A hash made with argon2 0.5 (30 November 2026, the move to argon2 0.6) still verifies:
    /// passwords hashed before the dependency upgrade keep working, and new hashes use the
    /// current parameters.
    #[test]
    fn hash_di_prima() {
        let h = "$argon2id$v=19$m=19456,t=2,p=1$6m/yBQZrJgqe3pOPSYsQ3g$KAyFBTzxtGzMotMPe+C8bd6AisdF7JFps2SkTWIbJKg";
        assert!(super::verify_password(h, "montagna-123"));
        assert!(!super::verify_password(h, "montagna-124"));
        let n = super::hash_password("montagna-123").unwrap();
        assert!(n.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"), "{n}");
        assert!(super::verify_password(&n, "montagna-123"));
    }
}
