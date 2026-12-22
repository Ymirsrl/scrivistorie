//! L'iscrizione (fase 10.2): come nasce un account su un server aperto.
//!
//! - **Modalità** ([`Mode`]): solo su invito, iscrizione libera, iscrizione con approvazione.
//!   La sceglie l'amministratore (si salva in `settings`); se il file del server la fissa, vale
//!   quella e non si cambia dall'interfaccia.
//! - **Iscrizione** ([`Users::register`]): l'account nasce `in_attesa` con un link di conferma
//!   valido 24 ore mandato alla mail. Chi si iscrive con una mail già usata non lo scopre dalla
//!   pagina: riceve una mail che glielo dice.
//! - **Conferma** ([`Users::confirm_email`]): con la modalità libera l'account diventa attivo,
//!   con l'approvazione `da_approvare` finché un amministratore non decide.
//! - **Password dimenticata** ([`Users::forgot_password`]): un link valido un'ora.
//! - Gli account mai confermati si eliminano dopo [`UNCONFIRMED_DAYS`] giorni.

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{digest, invalid, normalize_email, now, NewAccount, Result, Status, User, Users, UsersError};

/// How long the email-confirmation link stays valid, in hours.
pub const CONFIRM_HOURS: u64 = 24;
/// How long a self-requested new-password link stays valid, in hours.
pub const FORGOT_HOURS: u64 = 1;
/// After how many days an account never confirmed is deleted.
pub const UNCONFIRMED_DAYS: u64 = 7;

/// How the accounts are born.
///
/// The mode is chosen by the admin and saved in the settings; the server file can fix one so
/// the interface cannot change it ([`Mode::open`] tells whether people sign themselves up).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Only with an invitation from the admin.
    #[default]
    Invito,
    /// Anyone signs up, with the email confirmation.
    Libera,
    /// Anyone signs up; after the email confirmation an admin approves.
    Approvazione,
}

impl Mode {
    /// The mode name used in settings and the API (`invito`, `libera`, `approvazione`).
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Invito => "invito",
            Mode::Libera => "libera",
            Mode::Approvazione => "approvazione",
        }
    }

    /// Parses a mode from its name (whitespace-trimmed), or `None` for an unknown value.
    pub fn parse(s: &str) -> Option<Mode> {
        match s.trim() {
            "invito" => Some(Mode::Invito),
            "libera" => Some(Mode::Libera),
            "approvazione" => Some(Mode::Approvazione),
            _ => None,
        }
    }

    /// Whether one signs themselves up: true for the free and approval modes, false for
    /// invite-only.
    pub fn open(self) -> bool {
        self != Mode::Invito
    }
}

/// A consent given at (or after) the registration.
///
/// `kind` is one of `termini`, `privacy`, `clausole`, `mail_servizio`, `mail_commerciali`;
/// `version` is the version of the text that was approved (its address, or the approved
/// text). For the revocable ones (`mail_commerciali`) the version is «sì» or «no», and the
/// latest row decides ([`Users::consent_given`]).
#[derive(Debug, Clone)]
pub struct Consent {
    /// The kind of consent (`termini`, `privacy`, `clausole`, …).
    pub kind: String,
    /// The version of the approved text, or the revocation («no»).
    pub version: Option<String>,
}

/// What happened with a registration.
///
/// The registration page always answers the same way; the mail tells the rest, so a person
/// cannot learn from the page whether an address is already in use.
#[derive(Debug)]
pub enum Registered {
    /// A new account, waiting for the confirmation: the token goes in the mail link.
    New { user: User, token: String },
    /// The email was already there: that address is written to that it already has an
    /// account (the user is the pre-existing one, not touched).
    EmailTaken { user: User },
}

impl Users {
    // --- impostazioni -----------------------------------------------------------------

    /// Reads a single setting value, if it exists.
    ///
    /// Looks `key` up in the `settings` table; `None` when it is absent or unreadable.
    pub fn setting(&self, key: &str) -> Option<String> {
        self.conn().query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional().ok().flatten()
    }

    /// Sets a setting value, recording an audit entry.
    ///
    /// Upserts `key` (insert or replace) in the `settings` table and appends an
    /// `impostazione` audit entry authored by `by`. Errors with the database.
    pub fn set_setting(&self, key: &str, value: &str, by: Option<Uuid>) -> Result<()> {
        let conn = self.conn();
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Self::audit(&conn, None, by, "impostazione", Some(&format!("{key} = {value}")))?;
        Ok(())
    }

    /// The mode chosen by the admin (invite-only if never chosen).
    ///
    /// Reads the `iscrizioni` setting; an empty or unparsable value falls back to the
    /// default (invite-only).
    pub fn mode(&self) -> Mode {
        self.setting("iscrizioni").and_then(|m| Mode::parse(&m)).unwrap_or_default()
    }

    /// Sets the registration mode, recording an audit entry.
    ///
    /// Delegates to [`Users::set_setting`] with the `iscrizioni` key and the mode name.
    pub fn set_mode(&self, mode: Mode, by: Option<Uuid>) -> Result<()> {
        self.set_setting("iscrizioni", mode.as_str(), by)
    }

    // --- iscrizione -------------------------------------------------------------------

    /// Registers a new account (email required), waiting for email confirmation.
    ///
    /// `approval`: after the confirmation, the approval of an admin is required; `consents`
    /// are recorded against the new account; `address` is the source IP stored with each
    /// consent. When the email is already in use only the form of the username is still
    /// checked, not the password nor whether the username is taken, and the caller only
    /// gets [`Registered::EmailTaken`]. Returns the created user and its confirmation token.
    pub fn register(&self, new: &NewAccount, approval: bool, consents: &[Consent], address: Option<&str>) -> Result<Registered> {
        let email = normalize_email(new.email)?;
        if let Some(user) = self.find_by_email(&email) {
            // La forma del nome utente si controlla comunque, per non rispondere in modo
            // diverso a chi prova mail a caso.
            crate::normalize_username(new.username)?;
            return Ok(Registered::EmailTaken { user });
        }
        let new = NewAccount { email: &email, ..new.clone() };
        let user = self.insert_user(&new, false, None, Status::InAttesa, "iscrizione")?;
        {
            let conn = self.conn();
            for c in consents {
                conn.execute(
                    "INSERT INTO consents (user, kind, version, at, address) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![user.id, c.kind, c.version, now(), address],
                )?;
            }
        }
        let flow = if approval { "approvazione" } else { "libera" };
        let token = self.add_token("conferma", Some(user.id), false, None, CONFIRM_HOURS * 3600, Some(&format!("{flow} {email}")))?;
        Ok(Registered::New { user, token })
    }

    /// A new confirmation link (for someone who did not receive the email), if the account is
    /// still waiting for confirmation.
    ///
    /// The new token keeps the flow (free or approval) of the last sign-up token still in the
    /// table. Expired tokens are removed, so there may be none: then `approval` decides (the
    /// caller passes `true` unless sign-up is free now), because an account that had to be
    /// approved must not become active just by asking for the link again. The returned flag is
    /// the flow actually used. Returns `None` in the other cases, without saying why, so the
    /// page cannot tell an unknown address from a confirmed one.
    pub fn resend_confirmation(&self, email: &str, approval: bool) -> Option<(User, String, bool)> {
        let user = self.find_by_email(email)?;
        if user.status != Status::InAttesa {
            return None;
        }
        let flow: Option<String> = self
            .conn()
            .query_row(
                "SELECT data FROM tokens WHERE kind = 'conferma' AND user = ?1
                   AND (data LIKE 'approvazione %' OR data LIKE 'libera %')
                 ORDER BY created DESC LIMIT 1",
                [user.id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
            .flatten();
        let approval = flow.map_or(approval, |d| d.starts_with("approvazione "));
        let data = format!("{} {}", if approval { "approvazione" } else { "libera" }, user.email.as_deref().unwrap_or_default());
        let token = self.add_token("conferma", Some(user.id), false, None, CONFIRM_HOURS * 3600, Some(&data)).ok()?;
        Some((user, token, approval))
    }

    /// A link to confirm the email after the user changed it.
    ///
    /// The token carries the new address (`cambio <email>`), so [`Users::confirm_email`] can
    /// verify it against the stored one. Errors when the account or its email is missing.
    pub fn email_change_token(&self, user: Uuid) -> Result<String> {
        let u = self.get(user).ok_or_else(|| UsersError::NotFound(cs_i18n::tr!("users-utente", user = user)))?;
        let email = u.email.ok_or_else(|| invalid(cs_i18n::tr!("users-account-non-ha-mail")))?;
        self.add_token("conferma", Some(user), false, None, CONFIRM_HOURS * 3600, Some(&format!("cambio {email}")))
    }

    /// Confirms the email with the link. Returns the account and, if now active, a session.
    ///
    /// The simple form of [`Users::confirm_email_activated`], dropping the "activated" flag.
    pub fn confirm_email(&self, token: &str) -> Result<(User, Option<String>)> {
        self.confirm_email_activated(token).map(|(u, s, _)| (u, s))
    }

    /// Like [`Users::confirm_email`]; additionally tells whether the confirmation activated a
    /// just-registered account (for the welcome email).
    ///
    /// Validates the token (kind `conferma`, not expired) and that it was issued for the
    /// account's current email; an approval flow leads to [`Status::DaApprovare`] instead of
    /// [`Status::Attivo`]. The token is consumed and an audit entry written; a session is
    /// opened when the account becomes active and is not disabled. Returns `(user, session,
    /// activated)`, or an error for an invalid/expired token or the flow/email mismatch.
    pub fn confirm_email_activated(&self, token: &str) -> Result<(User, Option<String>, bool)> {
        let h = digest(token);
        let row: Option<(Uuid, Option<String>)> = self
            .conn()
            .query_row(
                "SELECT user, data FROM tokens WHERE hash = ?1 AND kind = 'conferma' AND expires > ?2",
                params![h, now()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (id, data) = row.ok_or_else(|| invalid(cs_i18n::tr!("users-link-non-valido-scaduto")))?;
        let data = data.unwrap_or_default();
        let (flow, email) = data.split_once(' ').unwrap_or((data.as_str(), ""));
        let user = self.get(id).ok_or_else(|| invalid(cs_i18n::tr!("users-link-non-valido-scaduto")))?;
        // Il link vale per la mail a cui è stato mandato: se nel frattempo è cambiata, no.
        if user.email.as_deref() != Some(email) {
            return Err(invalid(cs_i18n::tr!("users-link-mail-account-non-ha")));
        }
        let status = match (user.status, flow) {
            (Status::InAttesa, "approvazione") => Status::DaApprovare,
            (Status::InAttesa, _) => Status::Attivo,
            (s, _) => s,
        };
        {
            let conn = self.conn();
            conn.execute("UPDATE users SET email_confirmed = 1, status = ?1 WHERE id = ?2", params![status.as_str(), id])?;
            conn.execute("DELETE FROM tokens WHERE hash = ?1", [&h])?;
            Self::audit(&conn, Some(id), Some(id), "mail confermata", None)?;
        }
        let activated = user.status == Status::InAttesa && status == Status::Attivo;
        let user = self.get(id).ok_or_else(|| UsersError::NotFound(cs_i18n::tr!("users-utente-2", id = id)))?;
        let session = if user.status == Status::Attivo && !user.disabled { Some(self.open_session(id)?) } else { None };
        Ok((user, session, activated))
    }

    /// The accounts waiting for an admin.
    ///
    /// Lists the users whose status is [`Status::DaApprovare`], in list order.
    pub fn pending_approval(&self) -> Vec<User> {
        self.list().into_iter().filter(|u| u.status == Status::DaApprovare).collect()
    }

    /// Approves an account that was waiting.
    ///
    /// Changes the status of a `da_approvare` account to `attivo` and records an audit entry
    /// authored by `by`; errors when the account is not waiting for an approval.
    pub fn approve(&self, id: Uuid, by: Uuid) -> Result<User> {
        let n = self.conn().execute(
            "UPDATE users SET status = 'attivo' WHERE id = ?1 AND status = 'da_approvare'",
            [id],
        )?;
        if n == 0 {
            return Err(invalid(cs_i18n::tr!("users-account-non-aspetta-approvazione")));
        }
        Self::audit(&self.conn(), Some(id), Some(by), "approvato", None)?;
        self.get(id).ok_or_else(|| UsersError::NotFound(cs_i18n::tr!("users-utente-2", id = id)))
    }

    /// Rejects a registration (unconfirmed email or pending approval): the account disappears,
    /// and with it the email and username, which become free.
    ///
    /// Only applies to [`Status::InAttesa`] and [`Status::DaApprovare`] accounts; an active
    /// account errors. `by` is recorded in the audit log. Returns the removed user.
    pub fn reject(&self, id: Uuid, by: Uuid) -> Result<User> {
        let user = self.get(id).ok_or_else(|| UsersError::NotFound(cs_i18n::tr!("users-utente-2", id = id)))?;
        if !matches!(user.status, Status::InAttesa | Status::DaApprovare) {
            return Err(invalid(cs_i18n::tr!("users-rifiuta-solo-iscrizione-attesa-account")));
        }
        let conn = self.conn();
        conn.execute("DELETE FROM users WHERE id = ?1", [id])?;
        Self::audit(&conn, Some(id), Some(by), "iscrizione rifiutata", Some(&user.username))?;
        Ok(user)
    }

    /// Deletes the accounts never confirmed after [`UNCONFIRMED_DAYS`] days.
    ///
    /// Removes the `in_attesa` accounts created before the deadline and records one audit
    /// entry with the count when any were removed. Returns how many were deleted.
    pub fn purge_unconfirmed(&self) -> Result<usize> {
        let limit = now().saturating_sub(UNCONFIRMED_DAYS * 86_400);
        let conn = self.conn();
        let n = conn.execute("DELETE FROM users WHERE status = 'in_attesa' AND created < ?1", [limit])?;
        if n > 0 {
            Self::audit(&conn, None, None, "iscrizioni mai confermate eliminate", Some(&n.to_string()))?;
        }
        Ok(n)
    }

    // --- password dimenticata ---------------------------------------------------------------

    /// A link for a new password, if there is an account with this email (or username).
    ///
    /// `None` for an unknown login, a disabled account or one without an email: the page
    /// answers the same way in every case. The status is not looked at. The token lives one hour
    /// ([`FORGOT_HOURS`]).
    pub fn forgot_password(&self, login: &str) -> Option<(User, String)> {
        let user = self.find_login(login)?;
        if user.disabled || user.email.is_none() {
            return None;
        }
        let token = self.add_token("password", Some(user.id), false, None, FORGOT_HOURS * 3600, None).ok()?;
        Some((user, token))
    }

    /// Records a consent (or its revocation: version «no») without touching the earlier ones.
    ///
    /// Appends a row — the history is kept, and [`Users::consent_given`] only looks at the
    /// latest one. `address` is the source IP, stored with the row.
    pub fn record_consent(&self, user: Uuid, consent: &Consent, address: Option<&str>) -> Result<()> {
        self.conn().execute(
            "INSERT INTO consents (user, kind, version, at, address) VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![user, consent.kind, consent.version, crate::now(), address],
        )?;
        Ok(())
    }

    /// Is a revocable consent currently given?
    ///
    /// `true` when the latest row for `kind` has a version other than «no»; `false` if it is
    /// «no», or when there is no row at all.
    pub fn consent_given(&self, user: Uuid, kind: &str) -> bool {
        self.conn()
            .query_row(
                "SELECT version FROM consents WHERE user = ?1 AND kind = ?2 ORDER BY at DESC, rowid DESC LIMIT 1",
                rusqlite::params![user, kind],
                |r| r.get::<_, Option<String>>(0),
            )
            .map(|v| v.as_deref() != Some("no"))
            .unwrap_or(false)
    }

    /// The consents of an account.
    ///
    /// All the rows as `(kind, version, at)` in chronological order; a failure to prepare or
    /// read the rows yields an empty list.
    pub fn consents(&self, user: Uuid) -> Vec<(String, Option<String>, u64)> {
        let conn = self.conn();
        let Ok(mut st) = conn.prepare("SELECT kind, version, at FROM consents WHERE user = ?1 ORDER BY at") else {
            return Vec::new();
        };
        st.query_map([user], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map(|rows| rows.filter_map(|r| r.ok()).collect())
            .unwrap_or_default()
    }
}
