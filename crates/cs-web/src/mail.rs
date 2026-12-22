//! I testi delle mail del server, in testo semplice, tradotti (nella lingua della richiesta che
//! le fa partire). Si mettono in coda in
//! `system.db` ([`cs_users::Users::enqueue_mail`]); le spedisce `scrivistorie-server`.

use axum::http::HeaderMap;
use cs_users::{User, Users};

use crate::AppState;

/// The address to put in links (in emails, on the linking page): the server's public one
/// (`--url`), if set.
///
/// Delegates to [`link_base`] with the server's configured URL, the allowed origins and the
/// request headers; see there for the fallback rules.
pub(crate) fn base_url(st: &AppState, headers: &HeaderMap) -> String {
    link_base(st.server.url.as_deref(), &st.auth.allowed_origins, headers)
}

/// Without `--url`, the request's address, but **only if it is an origin the server allows**
/// (local addresses, `--allow-origin`). `Host` is otherwise untrusted: without this check
/// anyone asking for a lost password for someone else with `Host: their-site` would make the
/// real server send a mail with a reset link to that site, handing the token over
/// (fixes verification of 30 November 2026, 3.1). A disallowed `Host` falls back to the
/// first allowed origin (or `http://localhost`), with a warning in the log.
///
/// Always returns the chosen base URL without a trailing `/`.
fn link_base(url: Option<&str>, allowed: &[String], headers: &HeaderMap) -> String {
    if let Some(u) = url {
        return u.trim_end_matches('/').to_owned();
    }
    let host = headers.get(axum::http::header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("localhost");
    let proto = headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok()).unwrap_or("http");
    let candidate = format!("{proto}://{host}");
    if allowed.iter().any(|o| o.trim_end_matches('/') == candidate) {
        return candidate;
    }
    let fallback = allowed.first().map_or("http://localhost", |o| o.trim_end_matches('/')).to_owned();
    if host != "localhost" {
        tracing::warn!(%candidate, %fallback, "link con un indirizzo non ammesso: si usa quello del server (imposta --url)");
    }
    fallback
}


/// The mail signature line, saying the mail was sent by Scrivistorie.
///
/// Localized via `cs_i18n::tr!`; `base` is the link base shown in the line. Returns the text.
fn firma(base: &str) -> String {
    cs_i18n::tr!("web-scrivistorie-questa-mail-stata-mandata", base = base)
}

/// Puts a mail in the queue, warning in the log if it fails.
///
/// Calls [`cs_users::Users::enqueue_mail`]; failures are logged (`tracing::warn!`) and never
/// returned, so a broken queue never breaks the request that triggers the mail.
fn queue(users: &Users, to: &str, subject: &str, body: String) {
    if let Err(e) = users.enqueue_mail(to, subject, &body) {
        tracing::warn!("mail non messa in coda: {e}");
    }
}

/// Sends the confirmation mail for a new account (with or without admin approval pending).
///
/// `base` is the link base and `token` goes in the confirmation link; with `approval` the mail says an
/// administrator will approve the account, otherwise that registration completes immediately.
/// Does nothing when the account has no email address; queues one mail.
pub(crate) fn conferma(users: &Users, base: &str, user: &User, token: &str, approval: bool) {
    let Some(to) = &user.email else { return };
    let dopo = if approval {
        cs_i18n::tr!("web-dopo-conferma-amministratore-approvera-account")
    } else {
        cs_i18n::tr!("web-dopo-conferma-entri-subito")
    };
    let body = cs_i18n::tr!("web-ciao-completare-iscrizione-scrivistorie-nome", v0 = user.name, v1 = user.username, base = base, token = token, dopo = dopo, v5 = firma(base));
    queue(users, to, &cs_i18n::tr!("web-conferma-tua-iscrizione-scrivistorie"), body);
}

/// Sends the "someone tried to register with your address" mail.
///
/// A later attempt with the same address reaches the existing account: this mail tells them,
/// without hinting whether the attempt was theirs. Does nothing when there is no email address.
pub(crate) fn gia_iscritto(users: &Users, base: &str, user: &User) {
    let Some(to) = &user.email else { return };
    let body = cs_i18n::tr!("web-ciao-qualcuno-forse-tu-ha", v0 = user.name, v1 = user.username, base = base, v3 = firma(base));
    queue(users, to, &cs_i18n::tr!("web-hai-gia-account-scrivistorie"), body);
}

/// Sends the confirmation mail for a new email address.
///
/// `token` goes in the link that completes the change of address; `base` is the link base.
/// Does nothing when the account has no email address; queues one mail.
pub(crate) fn conferma_cambio(users: &Users, base: &str, user: &User, token: &str) {
    let Some(to) = &user.email else { return };
    let body = cs_i18n::tr!("web-ciao-hai-indicato-questa-mail", v0 = user.name, v1 = user.username, base = base, token = token, v4 = firma(base));
    queue(users, to, &cs_i18n::tr!("web-conferma-nuova-mail-scrivistorie"), body);
}

/// Sends the "choose a new password" mail with the reset link.
///
/// `token` goes in the one-time reset link (it expires like the other `users` links); `base` is the
/// link base. Does nothing when the account has no email address.
pub(crate) fn password(users: &Users, base: &str, user: &User, token: &str) {
    let Some(to) = &user.email else { return };
    let body = cs_i18n::tr!("web-ciao-scegliere-password-nuova-account", v0 = user.name, v1 = user.username, base = base, token = token, v4 = firma(base));
    queue(users, to, &cs_i18n::tr!("web-password-nuova-scrivistorie"), body);
}

/// Sends an invitation mail, with or without the admin role and how long it stays valid.
///
/// `to` is the invited address, `from` the inviting person's name, `token` the invite link and
/// `days` its validity; `admin` adds "as an administrator" to the text.
pub(crate) fn invito(users: &Users, base: &str, to: &str, from: &str, token: &str, admin: bool, days: u64) {
    let come = if admin { cs_i18n::tr!("web-come-amministratore") } else { String::new() };
    let body = cs_i18n::tr!("web-ciao-ti-invita-scrivistorie-app", from = from, come = come, days = days, base = base, token = token, v5 = firma(base));
    queue(users, to, &cs_i18n::tr!("web-invito-scrivistorie"), body);
}

/// Notifies the active admins that a newly confirmed registration is waiting for approval.
///
/// Sends one mail to every enabled (`!disabled`) admin with an email address; admins without
/// one are silently skipped.
pub(crate) fn da_approvare(users: &Users, base: &str, new: &User) {
    for admin in users.list().into_iter().filter(|u| u.admin && !u.disabled) {
        let Some(to) = &admin.email else { continue };
        let body = cs_i18n::tr!("web-ciao-iscritto-ha-confermato-mail", v0 = admin.name, v1 = new.name, v2 = new.username, v3 = new.email.as_deref().unwrap_or(""), base = base, v5 = firma(base));
        queue(users, to, &cs_i18n::tr!("web-iscrizione-approvare-scrivistorie"), body);
    }
}

/// The "how to start" steps: the app on your computer, linked to this server.
///
/// Localized; `base` is the link base shown to the reader. Returns the steps paragraph.
fn primi_passi(base: &str) -> String {
    cs_i18n::tr!("web-questo-server-non-scrive-browser", base = base)
}

/// Account ready (invite accepted, or registration confirmed): the first steps.
///
/// `base` is the link base; `user` is the account to welcome. Does nothing without an email.
pub(crate) fn benvenuto(users: &Users, base: &str, user: &User) {
    let Some(to) = &user.email else { return };
    let body = cs_i18n::tr!("web-ciao-tuo-account-scrivistorie-pronto", v0 = user.name, v1 = user.username, v2 = primi_passi(base), base = base, v4 = firma(base));
    queue(users, to, &cs_i18n::tr!("web-benvenuto-scrivistorie-come-cominciare"), body);
}

/// Tells the user their account is now active (after admin approval).
///
/// `base` is the link base; `user` is the account just approved. Does nothing without an email.
pub(crate) fn approvato(users: &Users, base: &str, user: &User) {
    let Some(to) = &user.email else { return };
    let body = cs_i18n::tr!("web-ciao-tuo-account-scrivistorie-stato", v0 = user.name, v1 = user.username, base = base, v3 = primi_passi(base), v4 = firma(base));
    queue(users, to, &cs_i18n::tr!("web-tuo-account-scrivistorie-attivo"), body);
}

/// Deletion requested: the date and the link to cancel it.
///
/// `date` is shown in the mail and `token` opens the cancellation page; `base` is the link base.
pub(crate) fn eliminazione(users: &Users, base: &str, user: &User, token: &str, date: &str) {
    let Some(to) = &user.email else { return };
    let body = cs_i18n::tr!("web-ciao-abbiamo-ricevuto-richiesta-eliminare", v0 = user.name, v1 = user.username, date = date, base = base, token = token, v5 = firma(base));
    queue(users, to, &cs_i18n::tr!("web-tuo-account-scrivistorie-sara-eliminato"), body);
}

/// Tells the user their account is gone.
///
/// Sent to the given `to` address; only the `username` is used, since the account no longer
/// exists. No signature line here (there is no server link base to show).
pub(crate) fn eliminato(users: &Users, to: &str, username: &str) {
    let body = cs_i18n::tr!("web-ciao-tuo-account-scrivistorie-tuoi", username = username);
    queue(users, to, &cs_i18n::tr!("web-tuo-account-scrivistorie-stato-eliminato"), body);
}

/// Notifies the old address when the email changes.
///
/// Sent to the previous address `old`; the new address is read from `user`, if there is one
/// (shown as «(none)», translated, otherwise). `base` is the link base for the signature.
pub(crate) fn mail_cambiata(users: &Users, base: &str, old: &str, user: &User) {
    let new = user.email.clone().unwrap_or_else(|| cs_i18n::tr!("web-mail-nessuna"));
    let body = cs_i18n::tr!("web-ciao-mail-tuo-account-scrivistorie", v0 = user.name, v1 = user.username, new = new, v3 = firma(base));
    queue(users, old, &cs_i18n::tr!("web-mail-tuo-account-scrivistorie-cambiata"), body);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a `HeaderMap` with the given `Host` and optional `x-forwarded-proto`.
    fn headers(host: &str, proto: Option<&str>) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(axum::http::header::HOST, host.parse().unwrap());
        if let Some(p) = proto {
            h.insert("x-forwarded-proto", p.parse().unwrap());
        }
        h
    }

    /// Links do not follow an arbitrary `Host` header.
    #[test]
    fn i_link_non_seguono_un_host_qualunque() {
        let allowed = vec!["http://127.0.0.1:4321".to_owned(), "https://storie.esempio.it".to_owned()];
        // Con --url vale sempre quello.
        assert_eq!(link_base(Some("https://storie.esempio.it/"), &allowed, &headers("cattivo.example", None)), "https://storie.esempio.it");
        // Senza: un Host ammesso sì, uno qualunque no (anche con lo schema del proxy).
        assert_eq!(link_base(None, &allowed, &headers("127.0.0.1:4321", None)), "http://127.0.0.1:4321");
        assert_eq!(link_base(None, &allowed, &headers("storie.esempio.it", Some("https"))), "https://storie.esempio.it");
        assert_eq!(link_base(None, &allowed, &headers("cattivo.example", Some("https"))), "http://127.0.0.1:4321");
        assert_eq!(link_base(None, &[], &headers("cattivo.example", None)), "http://localhost");
    }
}
