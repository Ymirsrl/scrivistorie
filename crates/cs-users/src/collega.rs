//! Linking the app to the server (phase 10.7, `docs/fase10-piano.md` §7): the "device
//! authorization" scheme of OAuth, homemade.
//!
//! 1. The app asks for a link ([`Users::start_link`]): it receives a **code** to show
//!    (`ABCD-1234`) and a **secret** it keeps for itself.
//! 2. The person enters the server from the browser **again, with the password**: the
//!    session thus opened is bound to the code ([`Users::bind_link`]); only from it can the
//!    device name be seen and the link confirmed (or refused) ([`Users::confirm_link`]). A
//!    session opened earlier is not enough: on the same computer it could belong to someone
//!    else.
//! 3. The app, with the secret, picks up the API key ([`Users::poll_link`]): only once; the
//!    key is marked as "device" and can be revoked from the profile.
//!
//! The code is valid for [`LINK_TTL`] seconds. Of the secret the server keeps only its
//! digest.

use rusqlite::{params, OptionalExtension};
use uuid::Uuid;

use crate::{digest, now, secret, ApiKey, Result, User, Users, UsersError, KEY_PREFIX};

/// How long a code is valid: ten minutes.
pub const LINK_TTL: u64 = 600;
/// How often the app asks whether it has been confirmed (seconds).
pub const LINK_INTERVAL: u64 = 2;
/// Pending links at most: whoever asks for too many waits for them to expire.
const MAX_PENDING: i64 = 500;

/// Letters and digits that do not get confused (no I, L, O, U, 0, 1).
const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTVWXYZ23456789";

/// A link just asked: the code for the person, the secret for the app.
#[derive(Debug, Clone)]
pub struct NewLink {
    /// The code to show (`XXXX-XXXX`); the person types it in the server.
    pub code: String,
    /// The secret kept by the app, to poll and collect the key.
    pub secret: String,
    /// Unix seconds when the link expires.
    pub expires: u64,
}

/// What the server knows about a code (for the confirmation page).
#[derive(Debug, Clone)]
pub struct LinkInfo {
    /// The code, normalized.
    pub code: String,
    /// The device name the person will see.
    pub device: String,
    /// Unix seconds when the link expires.
    pub expires: u64,
    /// `attesa`, `confermato` or `rifiutato`.
    pub status: String,
    /// The digest of the session opened to confirm it ([`Users::bind_link`]).
    session: Option<String>,
}

impl LinkInfo {
    /// Whether the link can be confirmed from this session (the cookie token).
    ///
    /// Compares the digest of the given token with the session bound to the code.
    pub fn opened_by(&self, session_token: &str) -> bool {
        self.session.as_deref() == Some(digest(session_token).as_str())
    }
}

/// The answer to the app that asks.
#[derive(Debug, Clone)]
pub enum LinkPoll {
    /// Still waiting for the person to confirm.
    Pending,
    /// The person refused.
    Denied,
    /// The link expired (or the secret is unknown).
    Expired,
    /// Confirmed: the key (to show only once) and who confirmed it.
    Done { key: ApiKey, token: String, user: Box<User> },
}

/// A fresh link code: eight unambiguous letters and digits, with a hyphen in the middle.
///
/// The first eight bytes of a random UUID are mapped over [`ALPHABET`]; collisions are rejected
/// by `INSERT OR IGNORE` at the caller.
fn new_code() -> String {
    let bytes = *Uuid::new_v4().as_bytes();
    let c: String = bytes.iter().take(8).map(|b| ALPHABET[usize::from(*b) % ALPHABET.len()] as char).collect();
    format!("{}-{}", &c[..4], &c[4..])
}

/// The code as a person writes it: uppercase, no spaces, the hyphen in its place.
///
/// Keeps only alphanumeric ASCII characters, uppercases them, and inserts the hyphen after
/// the fourth character when the result has eight.
pub fn normalize_code(input: &str) -> String {
    let c: String = input.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect();
    if c.len() == 8 { format!("{}-{}", &c[..4], &c[4..]) } else { c }
}

impl Users {
    /// Starts a link for the device `device` (the name the person will see).
    ///
    /// Sanitizes the name (trimmed, no control characters, at most 80 chars, "Scrivistorie"
    /// when empty), expires old pending links, and fails with `Invalid` when
    /// [`MAX_PENDING`] links are already pending or no free code is found within eight attempts.
    /// The secret starts with `cslink_`; only its digest is stored.
    pub fn start_link(&self, device: &str) -> Result<NewLink> {
        let device: String = device.trim().chars().filter(|c| !c.is_control()).take(80).collect();
        let device = if device.is_empty() { "Scrivistorie".to_owned() } else { device };
        let conn = self.conn();
        let t = now();
        conn.execute("DELETE FROM device_links WHERE expires < ?1", [t])?;
        let pending: i64 = conn.query_row("SELECT COUNT(*) FROM device_links", [], |r| r.get(0))?;
        if pending >= MAX_PENDING {
            return Err(UsersError::Invalid(cs_i18n::tr!("users-troppi-collegamenti-attesa-riprova-tra")));
        }
        let secret = format!("cslink_{}", secret());
        let expires = t + LINK_TTL;
        // Un codice libero (le collisioni sono rarissime: si riprova).
        for _ in 0..8 {
            let code = new_code();
            let n = conn.execute(
                "INSERT OR IGNORE INTO device_links (code, secret, device, created, expires) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![code, digest(&secret), device, t, expires],
            )?;
            if n == 1 {
                return Ok(NewLink { code, secret, expires });
            }
        }
        Err(UsersError::Invalid(cs_i18n::tr!("users-nessun-codice-libero-riprova")))
    }

    /// The link of a code, if it is still valid.
    ///
    /// Returns `None` when the code is unknown or expired. The code is normalized before
    /// the lookup.
    pub fn link_info(&self, code: &str) -> Result<Option<LinkInfo>> {
        let code = normalize_code(code);
        Ok(self
            .conn()
            .query_row(
                "SELECT code, device, expires, status, session FROM device_links WHERE code = ?1 AND expires >= ?2",
                params![code, now()],
                |r| Ok(LinkInfo { code: r.get(0)?, device: r.get(1)?, expires: r.get(2)?, status: r.get(3)?, session: r.get(4)? }),
            )
            .optional()?)
    }

    /// Binds the code to the session just opened with the password (`session_token`):
    /// only from there can it be confirmed. Only a still-pending code; returns whether
    /// it bound.
    ///
    /// Stores the digest of the session token; returns `false` whenever the code is not a
    /// still-valid pending one.
    pub fn bind_link(&self, code: &str, session_token: &str) -> Result<bool> {
        let n = self.conn().execute(
            "UPDATE device_links SET session = ?2 WHERE code = ?1 AND status = 'attesa' AND expires >= ?3",
            params![normalize_code(code), digest(session_token), now()],
        )?;
        Ok(n == 1)
    }

    /// The person `user` confirms (or refuses) the link of the code.
    ///
    /// Fails with `NotFound` if the user does not exist or the code is unknown or expired,
    /// `NotActive` if the user's status forbids it, and `Invalid` if the code was already
    /// decided. Writes an audit entry with the device name.
    pub fn confirm_link(&self, code: &str, user: Uuid, accept: bool) -> Result<LinkInfo> {
        let u = self.get(user).ok_or_else(|| UsersError::NotFound(cs_i18n::tr!("users-utente", user = user)))?;
        if u.status != crate::Status::Attivo {
            return Err(UsersError::NotActive(u.status));
        }
        let info = self
            .link_info(code)?
            .ok_or_else(|| UsersError::NotFound(cs_i18n::tr!("users-codice-sconosciuto-scaduto-chiedine-nuovo")))?;
        if info.status != "attesa" {
            return Err(UsersError::Invalid(cs_i18n::tr!("users-questo-codice-gia-stato-usato")));
        }
        self.conn().execute(
            "UPDATE device_links SET user = ?2, status = ?3 WHERE code = ?1 AND status = 'attesa'",
            params![info.code, user, if accept { "confermato" } else { "rifiutato" }],
        )?;
        Self::audit(
            &self.conn(),
            Some(user),
            Some(user),
            if accept { "dispositivo collegato" } else { "dispositivo rifiutato" },
            Some(&info.device),
        )?;
        Ok(info)
    }

    /// The app asks whether its link was confirmed. When it was, it receives the API key
    /// (once: the link is deleted).
    ///
    /// A confirmed link creates a device API key named after the device (marked `device=1`);
    /// an unknown secret is reported as [`LinkPoll::Expired`]. The answer is given only once,
    /// because the link row is deleted on collection.
    pub fn poll_link(&self, secret: &str) -> Result<LinkPoll> {
        let hash = digest(secret);
        let row: Option<(String, String, u64, Option<Uuid>, String)> = self
            .conn()
            .query_row(
                "SELECT code, device, expires, user, status FROM device_links WHERE secret = ?1",
                [&hash],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?;
        let Some((code, device, expires, user, status)) = row else { return Ok(LinkPoll::Expired) };
        if expires < now() {
            self.conn().execute("DELETE FROM device_links WHERE code = ?1", [&code])?;
            return Ok(LinkPoll::Expired);
        }
        match (status.as_str(), user) {
            ("attesa", _) => Ok(LinkPoll::Pending),
            ("confermato", Some(user)) => {
                self.conn().execute("DELETE FROM device_links WHERE code = ?1", [&code])?;
                let u = self.get(user).ok_or_else(|| UsersError::NotFound(cs_i18n::tr!("users-utente", user = user)))?;
                let (mut key, token) = self.create_api_key(user, &device)?;
                self.conn().execute("UPDATE api_keys SET device = 1 WHERE id = ?1", [key.id])?;
                key.device = true;
                debug_assert!(token.starts_with(KEY_PREFIX));
                Ok(LinkPoll::Done { key, token, user: Box::new(u) })
            }
            _ => {
                self.conn().execute("DELETE FROM device_links WHERE code = ?1", [&code])?;
                Ok(LinkPoll::Denied)
            }
        }
    }
}
