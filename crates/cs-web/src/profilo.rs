//! Il proprio account (fase 10.3): la pagina `/profilo`, le sessioni aperte, «Scarica i miei
//! dati», l'eliminazione con 30 giorni per ripensarci e il suo annullamento.

use std::sync::Arc;

use askama::Template;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{delete, get, post};
use axum::{Extension, Json, Router};
use cs_core::Actor;
use cs_users::{Status, User, Users, UsersError};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::accounts::{session_cookie, session_token};
use crate::iscrizione::{capitalize, message, ClientIp, MessagePage};
use crate::pagine::render;
use crate::{mail, ApiError, AppState};
#[allow(unused_imports)] // i filtri dei modelli (`t`, `ui_lang`…)
use crate::i18n::filters;

/// Builds the `/profilo` routes and the account-management API routes.
///
/// Registers the account page, the session endpoints, the data download, the deletion flow
/// (including the cancellation page) and the admin-only immediate-deletion endpoints.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/profilo", get(profile_page))
        .route("/api/account/sessioni", get(sessions))
        .route("/api/account/sessioni/altre", post(close_others))
        .route("/api/account/sessioni/{id}", delete(close_session))
        .route("/api/account/dati", get(download))
        .route("/api/account/eliminazione", get(deletion_summary))
        .route("/api/account/elimina", post(request_deletion))
        .route("/annulla-eliminazione/{token}", get(cancel_page).post(cancel))
        .route("/api/users/{id}/elimina-subito", post(delete_now))
        .route("/api/users/{id}/elimina", post(delete_user))
}

/// Runs a slow call (file I/O, Argon2) off the async thread.
///
/// Schedules `f` on the blocking pool ([`cs_i18n::spawn_blocking`]); a join error becomes a
/// generic `500` with the `internal` code.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, ApiError> {
    cs_i18n::spawn_blocking(f).await.map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))
}

/// The `Users` store, or a not-found error when not running in server mode.
///
/// `st.users` is `None` in the single-person app; those routes answer `404`.
fn users(st: &AppState) -> Result<Arc<Users>, ApiError> {
    st.users.clone().ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-solo-modalita-server")))
}

/// A date written out in the interface language, e.g. «14 dicembre 2026».
///
/// Formats a Unix timestamp through [`cs_core::format_unix`] and [`cs_i18n::long_date`]; a
/// malformed ISO prefix falls back to January 1st of the extracted year.
pub(crate) fn italian_date(secs: u64) -> String {
    let iso = cs_core::format_unix(secs);
    let (y, m, d) = (&iso[0..4], iso[5..7].parse::<u32>().unwrap_or(1), iso[8..10].parse::<u32>().unwrap_or(1));
    cs_i18n::long_date(y, Some(m), Some(d))
}

/// A space of the account on the sync server, and how many other people receive it.
///
/// The content is encrypted, so the server does not know the space name and it cannot appear
/// here. `persone` counts the other members plus the people who receive only document
/// shares, each counted per space.
#[derive(Serialize, Clone)]
struct SyncedSpace {
    /// The id of the space on the sync server.
    id: Uuid,
    /// How many other people receive it, whole or in part.
    persone: usize,
}

/// The spaces the account owns on the sync server.
///
/// Lists the owned, non-document spaces ([`cs_sync::Ruolo::Proprietario`]) and, for each
/// one, counts the other members plus the people who receive document shares. Empty when
/// there is no sync server (`st.sync` is `None`); the sync store's errors propagate.
fn owned_synced(st: &AppState, user: Uuid) -> Result<Vec<SyncedSpace>, ApiError> {
    let Some(sync) = &st.sync else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    for sp in sync.stato(user)?.spazi.into_iter().filter(|s| s.ruolo == cs_sync::Ruolo::Proprietario && !s.documenti) {
        let membri = sync.membri(user, sp.id)?.into_iter().filter(|m| m.utente != user).count();
        let documenti = sync.condivisi(user, sp.id)?.len();
        out.push(SyncedSpace { id: sp.id, persone: membri + documenti });
    }
    Ok(out)
}

/// Permanently deletes an account: first its spaces on the sync server (with memberships,
/// keyring and keys), then the account.
///
/// `by` is who asked (an admin; `None` for the expired deletions); a sync error aborts the whole purge
/// before the account is touched. When the account has an address, an «account deleted»
/// mail is sent after the purge. Returns the number of spaces removed.
pub(crate) fn purge_account(st: &AppState, users: &Users, user: &User, by: Option<Uuid>) -> Result<usize, ApiError> {
    let spaces = owned_synced(st, user.id)?.len();
    if let Some(sync) = &st.sync {
        sync.elimina_utente(user.id)?;
    }
    users.purge_user(user.id, by)?;
    if let Some(to) = &user.email {
        mail::eliminato(users, to, &user.username);
    }
    tracing::info!(utente = %user.username, spazi = spaces, "account eliminato");
    Ok(spaces)
}

/// The periodic task: deletes the accounts whose reconsideration period is over.
///
/// Iterates [`Users::due_deletions`] and purges each account; a failed purge is only logged
/// (the account is retried next time the task runs).
pub(crate) fn purge_due(st: &AppState) {
    let Some(users) = st.users.clone() else { return };
    for user in users.due_deletions() {
        if let Err(e) = purge_account(st, &users, &user, None) {
            tracing::warn!(utente = %user.username, "eliminazione dell'account non riuscita: {}", e.message);
        }
    }
}

// --- pagina ---------------------------------------------------------------------------

/// The template of the `/profilo` page.
#[derive(Template)]
#[template(path = "profilo.html")]
struct ProfilePage;

/// The `/profilo` page for the logged-in user.
///
/// Renders the `ProfilePage` template; like all the routes of this module it requires
/// server mode (the accounts).
async fn profile_page(State(st): State<AppState>, Extension(_): Extension<Actor>) -> Result<Response, ApiError> {
    users(&st)?;
    render(ProfilePage)
}

// --- sessioni -------------------------------------------------------------------------

/// The open sessions of the current user.
///
/// `GET /api/account/sessioni`: lists the actor's sessions as [`cs_users::profilo::SessionInfo`], marking the
/// caller's session (its token is read from the request headers).
async fn sessions(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    headers: HeaderMap,
) -> Result<Json<Vec<cs_users::profilo::SessionInfo>>, ApiError> {
    let users = users(&st)?;
    Ok(Json(users.sessions(actor.user, session_token(&headers).as_deref())))
}

/// Closes a specific session of the current user.
///
/// `DELETE /api/account/sessioni/{id}`: answers `204` when done, or the users' error for an
/// unknown or foreign session.
async fn close_session(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    users(&st)?.close_session(actor.user, &id)?;
    Ok(StatusCode::NO_CONTENT)
}

/// «Sign out of all the other devices»: only the caller's session remains.
///
/// `POST /api/account/sessioni/altre`: needs the caller's session token from the cookie, or
/// answers `400` (without it there is nothing to keep).
async fn close_others(State(st): State<AppState>, Extension(actor): Extension<Actor>, headers: HeaderMap) -> Result<StatusCode, ApiError> {
    let users = users(&st)?;
    let current = session_token(&headers);
    if current.is_none() {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "invalid", cs_i18n::tr!("web-serve-sessione-browser")));
    }
    users.close_sessions(actor.user, current.as_deref())?;
    Ok(StatusCode::NO_CONTENT)
}

// --- scarica i miei dati --------------------------------------------------------------

/// The whole data archive of an account, serialized as `account.json` in the download.
///
/// Self-contained: opening it does not require the server it came from.
#[derive(Serialize)]
struct AccountExport {
    /// The format identifier (`scrivistorie-account-1`).
    formato: &'static str,
    /// When the archive was made, RFC 3339.
    esportato: String,
    /// The account itself (profile, permissions, state).
    account: User,
    /// The consents given at the registration and later.
    consensi: Vec<Consenso>,
    /// The API keys of the account.
    chiavi_api: Vec<cs_users::ApiKey>,
    /// The open sessions, with the caller's one marked.
    sessioni: Vec<cs_users::profilo::SessionInfo>,
    /// The spaces on the sync server; the content, encrypted, stays in the app.
    spazi: Vec<SyncedSpace>,
    /// The audit entries of the account.
    registro: Vec<cs_users::AuditEntry>,
}

/// A consent recorded for the account, for the data download.
#[derive(Serialize)]
struct Consenso {
    /// The kind: `termini`, `privacy`, `clausole`, `mail_servizio`, `mail_commerciali`.
    tipo: String,
    /// The version of the text that was approved, or the revocation («no»).
    versione: Option<String>,
    /// When it was given, as Unix seconds.
    quando: u64,
}

/// The file that explains the data archive, in the interface language.
///
/// The translated text becomes the `LEGGIMI.txt` entry of the download zip.
fn leggimi() -> String {
    cs_i18n::tr!("web-tuoi-dati-scrivistorie-account-json")
}

/// Builds and returns a zip archive of the user's data («Download my data»).
///
/// `GET /api/account/dati`: gathers the export off the async thread, zips `LEGGIMI.txt` and
/// `account.json` with [`cs_export::zip_files`], and serves it as an attachment named
/// `scrivistorie-<username>-<date>.zip` with `Cache-Control: no-store`.
async fn download(State(st): State<AppState>, Extension(actor): Extension<Actor>, headers: HeaderMap) -> Result<Response, ApiError> {
    let users = users(&st)?;
    let token = session_token(&headers);
    let user = users.get(actor.user).ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-account-non-trovato")))?;
    let zip = blocking(move || {
        let spazi = owned_synced(&st, user.id)?;
        let export = AccountExport {
            formato: "scrivistorie-account-1",
            esportato: cs_core::now_rfc3339(),
            consensi: users.consents(user.id).into_iter().map(|(tipo, versione, quando)| Consenso { tipo, versione, quando }).collect(),
            chiavi_api: user.api_keys.clone(),
            sessioni: users.sessions(user.id, token.as_deref()),
            registro: users.audit_of(user.id),
            spazi,
            account: user.clone(),
        };
        let files = vec![
            ("LEGGIMI.txt".to_owned(), leggimi().into_bytes()),
            ("account.json".to_owned(), serde_json::to_vec_pretty(&export).unwrap_or_default()),
        ];
        Ok::<_, ApiError>((user.username.clone(), cs_export::zip_files(&files)))
    })
    .await??;
    let (username, bytes) = zip;
    let date = &cs_core::now_rfc3339()[..10];
    Ok((
        [
            (header::CONTENT_TYPE, "application/zip".to_owned()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"scrivistorie-{username}-{date}.zip\"")),
            (header::CACHE_CONTROL, "no-store".to_owned()),
        ],
        bytes,
    )
        .into_response())
}

// --- eliminazione ---------------------------------------------------------------------

/// What deleting the account will remove, shown before the request is confirmed.
#[derive(Serialize)]
struct DeletionSummary {
    /// The username of the account.
    username: String,
    /// The grace period before the deletion, in days ([`DELETE_DAYS`](cs_users::profilo::DELETE_DAYS)).
    giorni: u64,
    /// The spaces on the sync server that would be deleted.
    spazi: usize,
    /// The people who received them (counted per space) and lose access.
    persone: usize,
    /// The caller is the last admin: the deletion is not possible.
    ultimo_admin: bool,
}

/// The summary shown before requesting account deletion.
///
/// `GET /api/account/eliminazione`: counts the owned, non-document spaces (off the async
/// thread) and the active admins, and flags whether the caller is the last one.
async fn deletion_summary(State(st): State<AppState>, Extension(actor): Extension<Actor>) -> Result<Json<DeletionSummary>, ApiError> {
    let users = users(&st)?;
    let user = users.get(actor.user).ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-account-non-trovato")))?;
    let st2 = st.clone();
    let spazi = blocking(move || owned_synced(&st2, actor.user)).await??;
    let admins = users.list().iter().filter(|u| u.admin && !u.disabled && u.status == Status::Attivo).count();
    Ok(Json(DeletionSummary {
        username: user.username,
        giorni: cs_users::profilo::DELETE_DAYS,
        persone: spazi.iter().map(|s| s.persone).sum(),
        spazi: spazi.len(),
        ultimo_admin: user.admin && admins <= 1,
    }))
}

/// The body of a deletion request: the password and the username of the account.
#[derive(Deserialize)]
struct DeleteBody {
    /// The password, to make sure it is really the account owner asking.
    password: String,
    /// The username, typed again as an extra confirmation.
    username: String,
}

/// What a deletion request answers: when the account will be gone, raw and written out.
#[derive(Serialize)]
struct DeleteAnswer {
    /// When it will be deleted (Unix seconds).
    delete_at: u64,
    /// The deletion date in the interface language.
    data: String,
}

/// Requests the deletion of the account with a 30-day grace period and emails the link.
///
/// `POST /api/account/elimina`: validates the password and username
/// ([`Users::request_deletion`]), clears the session cookie, and sends the cancellation
/// mail when the server sends mail. Answers [`DeleteAnswer`].
async fn request_deletion(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    headers: HeaderMap,
    Json(b): Json<DeleteBody>,
) -> Result<Response, ApiError> {
    let users = users(&st)?;
    let u2 = Arc::clone(&users);
    let (user, token) = blocking(move || u2.request_deletion(actor.user, &b.password, &b.username)).await??;
    let at = user.delete_at.unwrap_or_default();
    tracing::info!(utente = %user.username, "eliminazione dell'account richiesta");
    if st.server.mail {
        mail::eliminazione(&users, &mail::base_url(&st, &headers), &user, &token, &italian_date(at));
    }
    let mut resp = Json(DeleteAnswer { delete_at: at, data: italian_date(at) }).into_response();
    resp.headers_mut().append(header::SET_COOKIE, session_cookie(&st, &headers, "", 0).parse().expect("cookie valido"));
    Ok(resp)
}

/// The page for someone who signs in with the right password while the account is being
/// deleted.
///
/// Builds the message page with a fresh cancellation link and the deletion date, so the
/// person can still change their mind.
pub(crate) fn deleting_page(users: &Users, user: &User) -> Result<Response, ApiError> {
    let token = users.cancel_token(user.id)?;
    let date = italian_date(user.delete_at.unwrap_or_default());
    render(MessagePage {
        confirm: Some(format!("/annulla-eliminazione/{token}")),
        button: cs_i18n::tr!("web-annulla-eliminazione"),
        ..message(
            &cs_i18n::tr!("web-account-eliminazione"),
            cs_i18n::tr!("web-hai-chiesto-eliminare-account-sara", v0 = user.username, date = date),
            Some((&cs_i18n::tr!("web-torna-all-accesso"), "/login")),
        )
    })
}

/// The confirmation page for the cancellation link, or `400` if the link is invalid.
///
/// `GET /annulla-eliminazione/{token}`: with a valid token it shows the account to keep and
/// a confirm button; an unknown or expired token renders a `400` page with a link back to
/// the login.
async fn cancel_page(State(st): State<AppState>, Path(token): Path<String>) -> Result<Response, ApiError> {
    let users = users(&st)?;
    match users.cancel_target(&token) {
        Some(user) => render(MessagePage {
            confirm: Some(format!("/annulla-eliminazione/{token}")),
            button: cs_i18n::tr!("web-annulla-eliminazione"),
            ..message(
                &cs_i18n::tr!("web-annulla-eliminazione"),
                cs_i18n::tr!("web-account-sara-eliminato-vuoi-tenerlo", v0 = user.username, v1 = italian_date(user.delete_at.unwrap_or_default())),
                None,
            )
        }),
        None => {
            let mut r = render(message(&cs_i18n::tr!("web-link-non-valido"), cs_i18n::tr!("web-link-non-valido-scaduto"), Some((&cs_i18n::tr!("web-vai-all-accesso"), "/login"))))?;
            *r.status_mut() = StatusCode::BAD_REQUEST;
            Ok(r)
        }
    }
}

/// Cancels the deletion using the token and starts a new session.
///
/// `POST /annulla-eliminazione/{token}`: on success the new session is described (agent and
/// IP) and a fresh session cookie is set, redirecting to `/profilo`; an invalid token
/// renders a `400` page.
async fn cancel(State(st): State<AppState>, ClientIp(ip): ClientIp, headers: HeaderMap, Path(token): Path<String>) -> Result<Response, ApiError> {
    let users = users(&st)?;
    let u2 = Arc::clone(&users);
    match blocking(move || u2.cancel_deletion(&token)).await? {
        Ok((user, session)) => {
                    let agent = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok());
            users.describe_session(&session, agent, Some(&ip));
            tracing::info!(utente = %user.username, "eliminazione dell'account annullata");
            let mut resp = Redirect::to("/profilo").into_response();
            let cookie = session_cookie(&st, &headers, &session, cs_users::SESSION_DAYS * 86_400);
            resp.headers_mut().append(header::SET_COOKIE, cookie.parse().expect("cookie valido"));
            Ok(resp)
        }
        Err(UsersError::Invalid(m)) => {
            let mut r = render(message(&cs_i18n::tr!("web-link-non-valido"), format!("{}.", capitalize(&m)), Some((&cs_i18n::tr!("web-vai-all-accesso"), "/login"))))?;
            *r.status_mut() = StatusCode::BAD_REQUEST;
            Ok(r)
        }
        Err(e) => Err(e.into()),
    }
}

/// An admin immediately deletes an account that already asked for deletion.
///
/// `POST /api/users/{id}/elimina-subito`: requires an admin (else `403`); the account must
/// be [`Status::InEliminazione`] (else `409`), and is purged with the admin as the author.
/// Answers `{"spazi": n}` with the number of spaces removed.
async fn delete_now(State(st): State<AppState>, Extension(actor): Extension<Actor>, Path(id): Path<Uuid>) -> Result<Json<serde_json::Value>, ApiError> {
    if !actor.admin {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "forbidden", cs_i18n::tr!("web-serve-amministratore")));
    }
    let users = users(&st)?;
    let user = users.get(id).ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-account-non-trovato")))?;
    if user.status != Status::InEliminazione {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "not_deleting",
            cs_i18n::tr!("web-elimina-subito-solo-account-ha"),
        ));
    }
    let st2 = st.clone();
    let spazi = blocking(move || purge_account(&st2, &users, &user, Some(actor.user))).await??;
    Ok(Json(serde_json::json!({ "spazi": spazi })))
}

/// An admin deletes an account in any state, immediately and completely.
///
/// `POST /api/users/{id}/elimina`: spaces (even on the sync server), sessions, keys and
/// mail are purged; username and mail become free again and the person can register (or be
/// invited) again. The admin cannot delete themselves
/// ([`Users::check_admin_delete`]); non-admins get `403`. Answers `{"spazi": n}`.
async fn delete_user(State(st): State<AppState>, Extension(actor): Extension<Actor>, Path(id): Path<Uuid>) -> Result<Json<serde_json::Value>, ApiError> {
    if !actor.admin {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "forbidden", cs_i18n::tr!("web-serve-amministratore")));
    }
    let users = users(&st)?;
    let user = users.check_admin_delete(id, actor.user)?;
    let st2 = st.clone();
    let spazi = blocking(move || purge_account(&st2, &users, &user, Some(actor.user))).await??;
    Ok(Json(serde_json::json!({ "spazi": spazi })))
}
