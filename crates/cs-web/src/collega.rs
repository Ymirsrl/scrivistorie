//! Linking the app to the server, server side (phase 10.7, `docs/fase10-piano.md` §7; the app
//! side is in `collegamento.rs`).
//!
//! - `POST /api/collega/inizia` (no access): the app asks for a code.
//! - `GET /collega?codice=…` (with access): the person sees the device and confirms. Only
//!   from the session opened for that code: whoever was already in exits and re-enters with
//!   the password ([`relogin`]), so another person's browser on the same computer does not
//!   link the app to themselves.
//! - `POST /api/collega/attendi` (no access, with the secret): the app picks up the key.

use std::sync::Arc;

use askama::Template;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Form, Json, Router};
use cs_core::Actor;
use cs_users::collega::{LinkInfo, LinkPoll, LINK_INTERVAL};
use cs_users::{Users, UsersError};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::iscrizione::message;
use crate::pagine::render;
use crate::{ApiError, AppState};
#[allow(unused_imports)] // i filtri dei modelli (`t`, `ui_lang`…)
use crate::i18n::filters;

/// Builds the router for the device-link API and its page.
///
/// Serves the confirmation page (`GET` and `POST /collega`) and the two unauthenticated
/// endpoints `POST /api/collega/inizia` and `POST /api/collega/attendi`.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/collega", get(page).post(confirm))
        .route("/api/collega/inizia", post(start))
        .route("/api/collega/attendi", post(poll))
}

/// The users store, or a `not_found` error when this app has no accounts.
fn users(st: &AppState) -> Result<Arc<Users>, ApiError> {
    st.users
        .clone()
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-questa-app-sul-computer-collega")))
}
/// Body of `POST /api/collega/inizia`: asks a device to be linked.
#[derive(Deserialize)]
struct StartBody {
    /// The device name the person will see on the confirmation page.
    #[serde(default)]
    dispositivo: String,
}

/// New links per address: 5 in a row, then one per minute. `/api/collega/inizia` is
/// public, and pending links are at most 500 for the whole server: without a limit anyone
/// could fill them and nobody could link a computer anymore (verification of the fixes of
/// November 30, 2026, 3.3).
const START_BURST: f64 = 5.0;
/// Seconds to get back one start of [`START_BURST`].
const START_REFILL_SECS: f64 = 60.0;

/// Starts a device link, rate-limited by address; returns the code, the secret, the
/// confirmation URL and the expiry, plus the polling interval for the app.
///
/// Returns `too_many` (429) when the address exceeds the burst limit, `internal` if the
/// users store fails, and `not_found` if this app has no accounts.
async fn start(
    State(st): State<AppState>,
    crate::iscrizione::ClientIp(ip): crate::iscrizione::ClientIp,
    headers: HeaderMap,
    Json(b): Json<StartBody>,
) -> Result<Json<Value>, ApiError> {
    let users = users(&st)?;
    if !st.limiter.allow_n("collega", &ip, START_BURST, START_REFILL_SECS) {
        tracing::warn!(%ip, "collegamento: troppe richieste da questo indirizzo");
        return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "too_many", cs_i18n::tr!("web-troppi-tentativi-questo-indirizzo-riprova")));
    }
    let link = cs_i18n::spawn_blocking(move || users.start_link(&b.dispositivo))
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))??;
    let base = crate::mail::base_url(&st, &headers);
    Ok(Json(json!({
        "codice": link.code,
        "segreto": link.secret,
        "url": format!("{base}/collega?codice={}", link.code),
        "scade": link.expires,
        "intervallo": LINK_INTERVAL,
    })))
}
/// Body of the poll request that checks whether a link request was confirmed.
#[derive(Deserialize)]
struct PollBody {
    /// The secret the app received at `inizia`, kept by the app only.
    segreto: String,
}

/// Always 200, with `stato`: `attesa`, `rifiutato`, `scaduto` or `collegato` (with the key).
///
/// The app polls with its secret; a successful poll answers `collegato` with the API key
/// token, its id and the linked user. Errors with `not_found` if this app has no accounts.
async fn poll(State(st): State<AppState>, Json(b): Json<PollBody>) -> Result<Json<Value>, ApiError> {
    let users = users(&st)?;
    let r = cs_i18n::spawn_blocking(move || users.poll_link(&b.segreto))
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))??;
    Ok(Json(match r {
        LinkPoll::Pending => json!({ "stato": "attesa" }),
        LinkPoll::Denied => json!({ "stato": "rifiutato" }),
        LinkPoll::Expired => json!({ "stato": "scaduto" }),
        LinkPoll::Done { key, token, user } => {
            tracing::info!(utente = %user.username, dispositivo = %key.name, "dispositivo collegato");
            json!({
                "stato": "collegato",
                "chiave": token,
                "chiave_id": key.id,
                "utente": { "id": user.id, "username": user.username, "name": user.name },
            })
        }
    }))
}

/// The confirmation page for a code.
#[derive(Template)]
#[template(path = "collega.html")]
struct LinkPage {
    /// Error message to show, if any.
    error: String,
    /// The code, in its normalized form.
    code: String,
    /// The device name to confirm.
    device: String,
    /// The logged-in user's username.
    username: String,
}
/// Query parameters of the page that confirms a link.
#[derive(Deserialize, Default)]
struct PageQuery {
    /// The code from the URL's `codice` query parameter.
    #[serde(default)]
    codice: String,
}

/// Whether the browser session is the one opened for this code.
fn opened_for(headers: &HeaderMap, info: &LinkInfo) -> bool {
    crate::accounts::session_token(headers).is_some_and(|t| info.opened_by(&t))
}

/// Logs out of the previous session and re-enters with the password; after login, back on
/// the code page (which the login binds to the new session).
///
/// Clears the current session cookie and redirects to `/login?next=/collega?codice=…`.
fn relogin(st: &AppState, users: &Users, headers: &HeaderMap, code: &str) -> Response {
    if let Some(t) = crate::accounts::session_token(headers) {
        let _ = users.logout(&t);
    }
    let next = format!("/collega?codice={code}");
    let mut resp = axum::response::Redirect::to(&format!("/login?next={}", crate::auth::encode_query(&next))).into_response();
    resp.headers_mut().append(
        axum::http::header::SET_COOKIE,
        crate::accounts::session_cookie(st, headers, "", 0).parse().expect("cookie valido"),
    );
    resp
}

/// The confirmation page for the code: shows the device, or asks for the password when
/// this session did not open the code.
///
/// With a still-pending code opened by this session the device is shown; a pending code not
/// opened here redirects through [`relogin`]; an already-used or unknown code sets the page
/// error. Requires a logged-in user (`unauthorized` otherwise).
async fn page(
    State(st): State<AppState>,
    headers: HeaderMap,
    Extension(actor): Extension<Actor>,
    Query(q): Query<PageQuery>,
) -> Result<Response, ApiError> {
    let users = users(&st)?;
    let me = users.get(actor.user).ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized", cs_i18n::tr!("web-serve-accesso")))?;
    let code = cs_users::collega::normalize_code(&q.codice);
    let mut page = LinkPage { error: String::new(), code: code.clone(), device: String::new(), username: me.username };
    if !code.is_empty() {
        match users.link_info(&code)? {
            Some(info) if info.status == "attesa" && !opened_for(&headers, &info) => return Ok(relogin(&st, &users, &headers, &info.code)),
            Some(info) if info.status == "attesa" => page.device = info.device,
            Some(_) => page.error = cs_i18n::tr!("web-questo-codice-gia-stato-usato"),
            None => page.error = cs_i18n::tr!("web-codice-sconosciuto-scaduto-vale-dieci"),
        }
    }
    render(page)
}
/// Form submitted on the page that confirms a link.
#[derive(Deserialize)]
struct ConfirmForm {
    /// The code being confirmed, as typed.
    codice: String,
    /// `si` to accept the link, anything else to refuse it.
    scelta: String,
}

/// Confirms or refuses a device link from the confirmation form.
///
/// Signs out and sends back to the login when the session was not opened for this code (via
/// [`relogin`]); otherwise returns a success or refusal message otherwise, and a `bad_request` page when the
/// users store rejects the code. A database or I/O failure is an internal [`ApiError`] (500).
async fn confirm(
    State(st): State<AppState>,
    headers: HeaderMap,
    Extension(actor): Extension<Actor>,
    Form(f): Form<ConfirmForm>,
) -> Result<Response, ApiError> {
    let users = users(&st)?;
    if let Some(info) = users.link_info(&f.codice)?.filter(|i| i.status == "attesa" && !opened_for(&headers, i)) {
        return Ok(relogin(&st, &users, &headers, &info.code));
    }
    let accept = f.scelta == "si";
    match users.confirm_link(&f.codice, actor.user, accept) {
        Ok(info) if accept => render(message(
            &cs_i18n::tr!("web-app-collegata"),
            cs_i18n::tr!("web-collegata-tuo-account-torna-all", v0 = info.device),
            Some((&cs_i18n::tr!("web-tuo-profilo"), "/profilo")),
        )),
        Ok(_) => render(message(&cs_i18n::tr!("web-collegamento-rifiutato"), cs_i18n::tr!("web-app-non-stata-collegata"), Some((&cs_i18n::tr!("web-tuo-profilo"), "/profilo")))),
        // Un guasto del database o del disco non è un errore di chi conferma: niente testo di
        // SQLite o percorsi nella pagina, un 500 (generico sul server, revisione EN 1.6).
        Err(e @ (UsersError::Db(_) | UsersError::Io { .. })) => Err(e.into()),
        Err(e) => {
            let me = users.get(actor.user).map(|u| u.username).unwrap_or_default();
            let page = LinkPage { error: e.to_string(), code: cs_users::collega::normalize_code(&f.codice), device: String::new(), username: me };
            Ok((StatusCode::BAD_REQUEST, render(page)?).into_response())
        }
    }
}
