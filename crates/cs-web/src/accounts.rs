//! Account in modalità server: accesso, inviti, il proprio account e gli utenti (per gli
//! amministratori).
//!
//! In modalità locale queste route rispondono 404 (pagine) o 409 (API): c'è un solo utente.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use askama::Template;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Extension, Form, Json, Router};
use cs_core::Actor;
use cs_users::{User, Users, UsersError};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::iscrizione::ClientIp;
use crate::pagine::render;
use crate::{ApiError, AppState};
#[allow(unused_imports)] // i filtri dei modelli (`t`, `ui_lang`…)
use crate::i18n::filters;

/// The name of the session cookie.
pub const SESSION_COOKIE: &str = "cs_session";

/// Builds the account routes of server mode: login page and form, logout, the invite page,
/// the caller's account API (profile, name, email, consents, password, API keys) and the
/// administrator endpoints for users, invites, resets and sync quotas.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/login", get(login_page).post(login))
        .route("/logout", post(logout))
        .route("/invito/{token}", get(invite_page).post(accept_invite))
        .route("/api/account", get(account))
        .route("/api/account/name", post(set_name))
        .route("/api/account/email", post(set_email))
        .route("/api/account/consensi", post(set_consents))
        .route("/api/account/password", post(change_password))
        .route("/api/account/keys/{id}", axum::routing::delete(revoke_key))
        .route("/api/users", get(list_users))
        .route("/api/users/invites", post(create_invite))
        .route("/api/users/{id}", post(update_user))
        .route("/api/users/{id}/reset", post(reset_link))
        .route("/api/users/{id}/quota", post(set_quota))
}

/// The [`Users`] service behind `st`, or an error when the app runs in local mode.
///
/// In local/standalone mode there is only one user and no account service, so it answers 409
/// `local_mode`; in server mode it returns the configured [`Users`] instance.
fn users(st: &AppState) -> Result<Arc<Users>, ApiError> {
    st.users.clone().ok_or_else(|| {
        ApiError::new(StatusCode::CONFLICT, "local_mode", cs_i18n::tr!("web-modalita-locale-c-solo-utente"))
    })
}

impl From<UsersError> for ApiError {
    /// Maps a [`UsersError`] to the corresponding [`ApiError`] with status and message.
    ///
    /// Invalid input becomes a 400 with the given message; bad credentials 401
    /// `unauthorized`; missing users 404 `not_found`; inactive (e.g. disabled) accounts 403
    /// `not_active`; I/O and database failures 500 `internal`. This powers the `?` operator on
    /// every users-service call in the handlers.
    fn from(e: UsersError) -> Self {
        match e {
            UsersError::Invalid(m) => ApiError::bad_request(m),
            UsersError::BadCredentials => ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized", e.to_string()),
            UsersError::NotFound(m) => ApiError::new(StatusCode::NOT_FOUND, "not_found", m),
            UsersError::NotActive(_) => ApiError::new(StatusCode::FORBIDDEN, "not_active", e.to_string()),
            UsersError::Io { .. } | UsersError::Db(_) => ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()),
        }
    }
}

/// Builds the session cookie value for `token` with the given `max_age` (seconds).
///
/// The cookie is `HttpOnly`, `SameSite=Lax`, scoped to the server root. The `Secure`
/// attribute is added only when the server has a public `https` URL (`--url`) or when a proxy
/// reports the request arrived over HTTPS (`X-Forwarded-Proto`). An empty token with max-age 0
/// expires the cookie (used by [`logout`]).
pub(crate) fn session_cookie(st: &AppState, headers: &HeaderMap, token: &str, max_age: u64) -> String {
    let https_url = st.server.url.as_deref().is_some_and(|u| u.to_ascii_lowercase().starts_with("https://"));
    let secure = https_url
        || headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|p| p.eq_ignore_ascii_case("https"));
    format!(
        "{SESSION_COOKIE}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={max_age}{}",
        if secure { "; Secure" } else { "" }
    )
}

/// The session token read from the `cs_session` cookie, if present.
///
/// Scans all `Cookie` headers for the `cs_session=…` pair and returns its value; `None` when
/// the cookie is absent. Unparsable header values are skipped, so one bad header does not
/// discard a valid cookie elsewhere.
pub(crate) fn session_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|c| c.split(';'))
        .find_map(|p| p.trim().strip_prefix(&format!("{SESSION_COOKIE}=")).map(str::to_owned))
}

/// The user as seen by the service: an [`Actor`] with id, name and admin flag.
///
/// Builds the [`Actor`] the rest of the app takes from an authenticated session. Used to look
/// users up by id, for example when an administrator acts on another account.
pub(crate) fn actor_of(u: &User) -> Actor {
    Actor::user(u.id, u.name.clone(), u.admin)
}

/// Uppercases the first character of `s`, leaving the rest unchanged.
///
/// The first *character* (not byte) is uppercased with Unicode rules, so accented inputs
/// work; an empty string stays empty. Used to turn lower-case status messages into
/// sentence-initial capitals.
fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// Keeps `next` only when it is an internal path: it must start with `/` (but not
/// `//`), contain no backslashes and no control characters; otherwise returns `/`.
///
/// Protects the redirect targets used after login/logout against open-redirect tricks:
/// absolute URLs (`https://…`), protocol-relative (`//`), backslashed and control-character
/// paths are all replaced with `/`.
fn safe_next(next: &str) -> &str {
    if next.starts_with('/') && !next.starts_with("//") && !next.contains('\\') && !next.chars().any(char::is_control) {
        next
    } else {
        "/"
    }
}


// --- tentativi di accesso ---------------------------------------------------------

/// Brake on failed login attempts (`docs/utenti.md`, “Captcha”), on two counters within a
/// quarter of an hour:
///
/// - **address and username together**: after [`MAX_PAIR`] errors from that address for that
///   account, further attempts must wait. The account is not locked for everyone: anyone
///   could lock someone else out by deliberately mistyping their password;
/// - **username, from any address**: after [`UNDER_ATTACK`] errors the account is “under
///   attack” and the login asks for an automatic verification [`HARDER`] times longer.
///
/// In addition every address has a request limit on the form (`IpLimiter`). The entries are
/// keyed by [`Throttle::pair`] and [`Throttle::user`] and expire after [`LOCKOUT`].
#[derive(Default)]
pub struct Throttle(Mutex<HashMap<String, (u32, Instant)>>);

/// Failed attempts (address + username) before that address is told to wait.
const MAX_PAIR: u32 = 5;
/// The login form per-address limit: 10 requests in a row, then one every 10 seconds.
const LOGIN_BURST: f64 = 10.0;
/// How quickly the per-address budget refills (1 token per 10 seconds).
const LOGIN_REFILL_SECS: f64 = 10.0;
/// Failed attempts on an account, from any address, before it counts as «under attack».
const UNDER_ATTACK: u32 = 10;
/// How long a failed-attempt counter stays in memory (15 minutes).
const LOCKOUT: Duration = Duration::from_secs(15 * 60);
/// How much longer the automatic verification is for an account under attack (×16).
pub(crate) const HARDER: u64 = 16;

impl Throttle {
    /// The number of failures recorded for `key`, if still within the lockout window.
    ///
    /// Returns 0 when `key` is absent or its last failure is older than [`LOCKOUT`]; entries
    /// are never deleted here — that happens in [`Throttle::failed`] (pruning) and
    /// [`Throttle::succeeded`].
    fn count(&self, key: &str) -> u32 {
        let map = self.0.lock().unwrap_or_else(|e| e.into_inner());
        map.get(key).filter(|(_, at)| at.elapsed() < LOCKOUT).map_or(0, |(n, _)| *n)
    }
    /// Map key for the (address, username) pair.
    ///
    /// The address is bucketed through [`crate::indirizzo::chiave_limite`] so the same address
    /// written in different forms counts once.
    fn pair(ip: &str, username: &str) -> String {
        format!("p {} {username}", crate::indirizzo::chiave_limite(ip))
    }
    /// Map key for a username, whatever address it comes from.
    ///
    /// Counts failed attempts against one account from every address at once; feeds the
    /// «under attack» decision in [`Throttle::under_attack`].
    fn user(username: &str) -> String {
        format!("u {username}")
    }
    /// Whether this address has failed too many times for this account.
    ///
    /// True when the (address, username) pair has reached [`MAX_PAIR`] failures inside the
    /// lockout window; the login handler then refuses without even checking the captcha.
    fn blocked(&self, ip: &str, username: &str) -> bool {
        self.count(&Self::pair(ip, username)) >= MAX_PAIR
    }
    /// Whether the account has accumulated too many failures from any address, so
    /// a longer verification is required.
    ///
    /// Used to raise the captcha difficulty (via [`HARDER`]) and the minimum verification for
    /// this account, while the per-address pair counter is left untouched.
    pub(crate) fn under_attack(&self, username: &str) -> bool {
        self.count(&Self::user(username)) >= UNDER_ATTACK
    }
    /// Records one failed login for the pair and for the username.
    ///
    /// Increments both counters and refreshes their timestamps; when the map grows beyond
    /// 50 000 entries the expired ones are pruned first, keeping the memory bounded.
    fn failed(&self, ip: &str, username: &str) {
        let mut map = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > 50_000 {
            map.retain(|_, (_, at)| at.elapsed() < LOCKOUT);
        }
        for key in [Self::pair(ip, username), Self::user(username)] {
            let e = map.entry(key).or_insert((0, Instant::now()));
            if e.1.elapsed() >= LOCKOUT {
                *e = (0, Instant::now());
            }
            e.0 += 1;
            e.1 = Instant::now();
        }
    }
    /// A successful login clears the counter for that address (not the account one,
    /// so an attacker elsewhere gets no benefit).
    ///
    /// Removes only the (address, username) entry; the username-wide counter stays, so a
    /// continuing attack from another address keeps being throttled.
    fn succeeded(&self, ip: &str, username: &str) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).remove(&Self::pair(ip, username));
    }
}

// --- pagine -------------------------------------------------------------------------

/// The `login.html` template data: the form fields and the contextual links.
#[derive(Template)]
#[template(path = "login.html")]
struct LoginPage {
    /// The error to show above the form (empty on a fresh page).
    error: String,
    /// The username prefilled after a failed attempt.
    username: String,
    /// Where to go after a successful login.
    next: String,
    /// The «Iscriviti» link (registration open).
    iscrizione: bool,
    /// The «Password dimenticata» link (the server sends mail).
    recupero: bool,
    /// The automatic verification (captcha) for this form.
    captcha: crate::captcha::CaptchaView,
    /// Logging in to link an app: the note explaining why the login is asked again.
    link: bool,
}

/// The app code from a `next` path like `/collega?codice=…`, if present.
///
/// Only an exact `/collega?codice=…` path yields a code; it is normalized through
/// [`cs_users::collega::normalize_code`] and empty results are dropped. The code is then
/// bound to the new session (see [`login`]).
fn link_code(next: &str) -> Option<String> {
    let q = next.strip_prefix("/collega?")?;
    q.split('&').find_map(|p| p.strip_prefix("codice=")).map(cs_users::collega::normalize_code).filter(|c| !c.is_empty())
}

/// The login-form captcha for `ip`, made longer when the account `username` is under attack.
///
/// When `username` is not empty and the account is under attack (see [`Throttle::under_attack`]),
/// the captcha difficulty is multiplied by [`HARDER`]; otherwise the normal difficulty applies.
fn login_captcha(st: &AppState, ip: &str, username: &str) -> crate::captcha::CaptchaView {
    let harder = if !username.is_empty() && st.throttle.under_attack(username) { HARDER } else { 1 };
    st.captcha.view(&st.server.captcha, "accesso", ip, harder)
}

/// The query of a login-page request.
#[derive(Deserialize)]
struct LoginQuery {
    /// Where to redirect after the login.
    #[serde(default)]
    next: String,
}

/// Renders the login page (or redirects to `next` when already logged in).
///
/// In local mode the page does not exist (404). An authenticated caller is redirected to
/// [`safe_next`]; otherwise the page is rendered with the registration/recovery links
/// (from [`crate::iscrizione::login_links`]), the captcha and — when `next` carries an app
/// code — the linking note.
async fn login_page(
    State(st): State<AppState>,
    ClientIp(ip): ClientIp,
    actor: Option<Extension<Actor>>,
    axum::extract::Query(q): axum::extract::Query<LoginQuery>,
) -> Result<Response, ApiError> {
    users(&st).map_err(|_| ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-pagina-non-trovata")))?;
    if actor.is_some() {
        return Ok(Redirect::to(safe_next(&q.next)).into_response());
    }
    let (iscrizione, recupero) = crate::iscrizione::login_links(&st);
    let captcha = login_captcha(&st, &ip, "");
    let link = link_code(&q.next).is_some();
    render(LoginPage { error: String::new(), username: String::new(), next: q.next, iscrizione, recupero, captcha, link })
}

/// The fields of the login form.
#[derive(Deserialize)]
struct LoginForm {
    /// The username or the email entered.
    username: String,
    /// The password entered.
    password: String,
    /// Where to go after a successful login.
    #[serde(default)]
    next: String,
    /// The captcha answer fields (flattened from the form).
    #[serde(flatten)]
    captcha: crate::captcha::CampiCaptcha,
}

/// Handles the login form: throttle, captcha and credentials check, then sets the
/// session cookie (and confirms an app link code when present).
///
/// The per-address rate limit and the failed-attempt brake run first; then the captcha is
/// checked (harder when the account is under attack). On success the session token becomes a
/// cookie, the session is described for the audit, and an app `codice` in `next` is bound to
/// the session. Every failure re-renders the page with the right status; an account being
/// deleted gets the cancellation page instead.
async fn login(State(st): State<AppState>, ClientIp(ip): ClientIp, headers: HeaderMap, Form(f): Form<LoginForm>) -> Result<Response, ApiError> {
    let users = users(&st)?;
    let name = f.username.trim().to_lowercase();
    let (iscrizione, recupero) = crate::iscrizione::login_links(&st);
    let page_with = |error: &str, status: StatusCode| {
        let captcha = login_captcha(&st, &ip, &name);
        let link = link_code(&f.next).is_some();
        let mut r = render(LoginPage { error: error.into(), username: f.username.clone(), next: f.next.clone(), iscrizione, recupero, captcha, link })?;
        *r.status_mut() = status;
        Ok::<_, ApiError>(r)
    };
    let page = |error: &str| page_with(error, StatusCode::UNAUTHORIZED);
    if !st.limiter.allow_n("accesso", &ip, LOGIN_BURST, LOGIN_REFILL_SECS) {
        tracing::warn!(%ip, utente = %name, "accesso: troppe richieste da questo indirizzo");
        return page_with(&cs_i18n::tr!("web-troppi-tentativi-questo-indirizzo-riprova"), StatusCode::TOO_MANY_REQUESTS);
    }
    if st.throttle.blocked(&ip, &name) {
        tracing::warn!(%ip, utente = %name, "accesso: indirizzo fermo per troppi errori su questo account");
        return page_with(&cs_i18n::tr!("web-troppi-tentativi-sbagliati-riprova-tra"), StatusCode::TOO_MANY_REQUESTS);
    }
    // La verifica automatica: più lunga per un account sotto attacco.
    let min = if st.throttle.under_attack(&name) { st.server.captcha.difficolta.saturating_mul(HARDER) } else { 0 };
    if let Err(e) = st.captcha.controlla(&st.server.captcha, "accesso", &f.captcha, &ip, crate::captcha::Requisiti { min_max: min, eta_minima: 0, apri_se_esterno_giu: true }).await {
        let msg = match e {
            crate::captcha::Errore::TroppoFacile => cs_i18n::tr!("web-questo-account-serve-verifica-automatica"),
            crate::captcha::Errore::Esterno => cs_i18n::tr!("web-verifica-anti-robot-non-riuscita"),
            _ => cs_i18n::tr!("web-verifica-automatica-non-riuscita-riprova"),
        };
        return page_with(&msg, StatusCode::BAD_REQUEST);
    }
    let (u2, n2, p2) = (Arc::clone(&users), name.clone(), f.password.clone());
    match cs_i18n::spawn_blocking(move || u2.login(&n2, &p2)).await {
        Ok(Ok((user, token))) => {
            st.throttle.succeeded(&ip, &name);
            tracing::info!(utente = %user.username, "accesso");
            let agent = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok());
            users.describe_session(&token, agent, Some(&ip));
            // Si entra per collegare un'app: il codice si conferma solo da questa sessione.
            if let Some(code) = link_code(safe_next(&f.next)) {
                users.bind_link(&code, &token)?;
            }
            let mut resp = Redirect::to(safe_next(&f.next)).into_response();
            let cookie = session_cookie(&st, &headers, &token, cs_users::SESSION_DAYS * 86_400);
            resp.headers_mut().append(header::SET_COOKIE, cookie.parse().expect("cookie valido"));
            Ok(resp)
        }
        Ok(Err(UsersError::BadCredentials)) => {
            st.throttle.failed(&ip, &name);
            tracing::warn!(%ip, utente = %name, "accesso non riuscito");
            page(&cs_i18n::tr!("web-nome-utente-mail-password-non"))
        }
        // Password giusta, account in eliminazione: si propone di annullare.
        Ok(Err(UsersError::NotActive(cs_users::Status::InEliminazione))) => {
            st.throttle.succeeded(&ip, &name);
            match users.find_login(&name) {
                Some(user) => crate::profilo::deleting_page(&users, &user),
                None => page(&cs_i18n::tr!("web-nome-utente-mail-password-non")),
            }
        }
        Ok(Err(e @ UsersError::NotActive(_))) => page(&format!("{}.", capitalize(&e.to_string()))),
        Ok(Err(e)) => Err(e.into()),
        Err(e) => Err(ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string())),
    }
}

/// The form of a logout request.
#[derive(Deserialize, Default)]
struct LogoutForm {
    /// Where to go after the next login (for example the app-code page, to enter with
    /// another account).
    #[serde(default)]
    next: String,
}

/// Logs out the current session and redirects to the login page (keeping `next`).
///
/// The session token is deleted from the users service when present, the `cs_session` cookie
/// is expired (empty token, max-age 0), and the `next` field — parsed from the raw request
/// body, which may be empty — is carried into the login URL after being checked with
/// [`safe_next`].
async fn logout(State(st): State<AppState>, headers: HeaderMap, body: axum::body::Bytes) -> Result<Response, ApiError> {
    let users = users(&st)?;
    if let Some(t) = session_token(&headers) {
        users.logout(&t)?;
    }
    // Il modulo, se c'è (anche senza, si esce).
    let next = axum::extract::Query::<LogoutForm>::try_from_uri(
        &format!("/?{}", String::from_utf8_lossy(&body)).parse().unwrap_or_default(),
    )
    .map(|q| q.0.next)
    .unwrap_or_default();
    let to = if next.is_empty() { "/login".to_owned() } else { format!("/login?next={}", crate::auth::encode_query(safe_next(&next))) };
    let mut resp = Redirect::to(&to).into_response();
    resp.headers_mut().append(header::SET_COOKIE, session_cookie(&st, &headers, "", 0).parse().expect("cookie valido"));
    Ok(resp)
}

/// The `invite.html` template data: token validity and the account-creation fields.
#[derive(Template)]
#[template(path = "invite.html")]
struct InvitePage {
    /// Whether the token names an existing invite or reset.
    valid: bool,
    /// Whether the invite grants an administrator account.
    admin: bool,
    /// For a password reset: the username of the person it belongs to.
    reset: Option<String>,
    /// The error to show (empty on a fresh page).
    error: String,
    /// The chosen username (prefilled after an error).
    username: String,
    /// The chosen display name.
    name: String,
    /// The chosen email (optional).
    email: String,
    /// The minimum password length the server accepts.
    min_password: usize,
}

/// Builds the invite/reset page for a token.
///
/// Looks the token up ([`Users::invite`]) and fills the template data: whether the token is
/// valid, the administrator flag, the reset target username (for a reset link) and the
/// minimum password length. The form fields start empty.
fn invite_view(users: &Users, token: &str) -> InvitePage {
    let invite = users.invite(token);
    InvitePage {
        valid: invite.is_some(),
        admin: invite.as_ref().is_some_and(|i| i.admin),
        reset: invite.and_then(|i| i.reset).map(|id| users.get(id).map(|u| u.username).unwrap_or_default()),
        error: String::new(),
        username: String::new(),
        name: String::new(),
        email: String::new(),
        min_password: cs_users::MIN_PASSWORD,
    }
}

/// Renders the invite page for a token (404 when the app is not in server mode).
///
/// Answers 404 in local mode; otherwise renders the [`InvitePage`] built by [`invite_view`]
/// for the token in the URL path.
async fn invite_page(State(st): State<AppState>, Path(token): Path<String>) -> Result<Response, ApiError> {
    let users = users(&st).map_err(|_| ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-pagina-non-trovata")))?;
    render(invite_view(&users, &token))
}

/// The fields of the invite/reset form.
#[derive(Deserialize)]
struct InviteForm {
    /// The chosen username.
    #[serde(default)]
    username: String,
    /// The chosen display name.
    #[serde(default)]
    name: String,
    /// The chosen email (optional).
    #[serde(default)]
    email: String,
    /// The new password.
    password: String,
    /// The password repeated, to catch typos.
    password2: String,
}

/// Accepts an invite (or completes a password reset) and starts a session; sends the
/// confirmation/welcome mail when the server sends mail.
///
/// The two passwords must match, or the page is re-rendered with the error. The account is
/// created (or the password reimposted) on the blocking pool; a reset link skips the welcome
/// mail. On success a session starts (cookie set), and — when the server sends mail — a new
/// unconfirmed email is confirmed via a mailed link. Returns the redirect to `/`.
async fn accept_invite(
    State(st): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Path(token): Path<String>,
    Form(f): Form<InviteForm>,
) -> Result<Response, ApiError> {
    let users = users(&st)?;
    let again = |error: String| {
        let mut page = invite_view(&users, &token);
        page.error = error;
        page.username = f.username.clone();
        page.name = f.name.clone();
        page.email = f.email.clone();
        let mut r = render(page)?;
        *r.status_mut() = StatusCode::BAD_REQUEST;
        Ok::<_, ApiError>(r)
    };
    if f.password != f.password2 {
        return again(cs_i18n::tr!("web-due-password-non-coincidono"));
    }
    // Un link per una password nuova passa da qui come gli inviti: il benvenuto no.
    let is_reset = users.invite(&token).is_some_and(|i| i.reset.is_some());
    let (u2, t2, f2) = (Arc::clone(&users), token.clone(), (f.username.clone(), f.name.clone(), f.email.clone(), f.password.clone()));
    let result = cs_i18n::spawn_blocking(move || {
        u2.accept_invite(&t2, &cs_users::NewAccount { username: &f2.0, name: &f2.1, email: &f2.2, password: &f2.3 })
    })
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?;
    let (user, session) = match result {
        Ok(ok) => ok,
        Err(UsersError::Invalid(m)) => return again(m),
        Err(e) => return Err(e.into()),
    };
    tracing::info!(utente = %user.username, admin = user.admin, "account creato o password reimpostata");
    users.describe_session(&session, headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()), Some(&ip));
    // La mail data con l'invito si conferma con un link (se il server spedisce mail).
    if st.server.mail && user.email.is_some() && !user.email_confirmed {
        if let Ok(t) = users.email_change_token(user.id) {
            crate::mail::conferma_cambio(&users, &crate::mail::base_url(&st, &headers), &user, &t);
        }
    }
    if st.server.mail && !is_reset {
        crate::mail::benvenuto(&users, &crate::mail::base_url(&st, &headers), &user);
    }
    let mut resp = Redirect::to("/").into_response();
    let cookie = session_cookie(&st, &headers, &session, cs_users::SESSION_DAYS * 86_400);
    resp.headers_mut().append(header::SET_COOKIE, cookie.parse().expect("cookie valido"));
    Ok(resp)
}

// --- pagina iniziale ---------------------------------------------------------------

/// The server home page (`account.html`): who is logged in, the profile, the users (for
/// administrators) and how to link the app — where spaces and the editor live.
#[derive(Template)]
#[template(path = "account.html")]
struct ServerHome {
    /// The name of the logged-in user.
    user: String,
    /// Whether the user is an administrator.
    admin: bool,
    /// The address of this server, to type into the app to link it.
    server_url: String,
    /// The installed languages (tag, name), shown to administrators.
    lingue: Vec<(&'static str, String)>,
}

/// Renders the server home page: who is logged in, the profile, the users (admin) and
/// how to link the app.
///
/// The server URL shown in the linking instructions is built from the request headers by
/// [`crate::mail::base_url`].
pub(crate) async fn server_home(State(st): State<AppState>, Extension(actor): Extension<Actor>, headers: HeaderMap) -> Result<Response, ApiError> {
    let lingue = if actor.admin { cs_i18n::lingue().into_iter().map(|l| (l.tag, l.nome)).collect() } else { Vec::new() };
    render(ServerHome { user: actor.name.clone(), admin: actor.admin, server_url: crate::mail::base_url(&st, &headers), lingue })
}

// --- il proprio account -----------------------------------------------------------

/// An API key of the caller, as shown in the account.
#[derive(Serialize)]
struct KeyView {
    /// The key id.
    id: Uuid,
    /// The name of the key.
    name: String,
    /// When it was created (seconds since 1970).
    created: u64,
    /// When it was last used (seconds since 1970), if ever.
    last_used: Option<u64>,
    /// A computer with the linked app (not a hand-made key).
    device: bool,
}

/// A user as shown in the account and in the admin listings.
#[derive(Serialize)]
struct UserView {
    /// The user id.
    id: Uuid,
    /// The login name.
    username: String,
    /// The display name.
    name: String,
    /// Whether the user is an administrator.
    admin: bool,
    /// Whether the account is disabled.
    disabled: bool,
    /// When the account was created (seconds since 1970).
    created: u64,
}

impl From<&User> for UserView {
    /// Converts a [`User`] into the public [`UserView`] (id, names, flags and creation time).
    fn from(u: &User) -> Self {
        UserView { id: u.id, username: u.username.clone(), name: u.name.clone(), admin: u.admin, disabled: u.disabled, created: u.created }
    }
}

/// An account with the email and the last login: for oneself and for administrators, not for
/// the people listing visible to everyone.
#[derive(Serialize)]
struct FullUserView {
    /// The public [`UserView`] fields of the account (flattened into the JSON).
    #[serde(flatten)]
    user: UserView,
    /// The email of the account, when set.
    email: Option<String>,
    /// Whether the address has been confirmed.
    email_confirmed: bool,
    /// When the account last logged in (seconds since 1970), if ever.
    last_login: Option<u64>,
    /// The account status.
    status: cs_users::Status,
    /// When it will be deleted (account in deletion).
    delete_at: Option<u64>,
}

impl From<&User> for FullUserView {
    /// Converts a [`User`] into the detailed [`FullUserView`] (email and last login).
    ///
    /// Extends [`UserView`] with the email, its confirmation, the last login, the status and
    /// the deletion time of the account.
    fn from(u: &User) -> Self {
        FullUserView { user: UserView::from(u), email: u.email.clone(), email_confirmed: u.email_confirmed, last_login: u.last_login, status: u.status, delete_at: u.delete_at }
    }
}

/// The account view returned by `/api/account`: the user plus its keys and consents.
#[derive(Serialize)]
struct AccountView {
    /// The user details (flattened into the JSON).
    #[serde(flatten)]
    user: FullUserView,
    /// The API keys of the account.
    keys: Vec<KeyView>,
    /// The minimum length of a new password.
    min_password: usize,
    /// Whether commercial mail is consented (revocable).
    mail_commerciali: bool,
    /// The consents given, in order of time.
    consensi: Vec<ConsentView>,
}

/// A consent recorded for the account.
#[derive(Serialize)]
struct ConsentView {
    /// The kind of consent (e.g. `mail_commerciali`).
    tipo: String,
    /// The version of the consent text, when recorded.
    versione: Option<String>,
    /// When it was given or revoked (seconds since 1970).
    quando: u64,
}

/// Assembles the account view for a user: keys, consents and minimum password length.
///
/// Collects the API keys, the current `mail_commerciali` consent, the whole consent history
/// ([`Users::consents`]) and the [`cs_users::MIN_PASSWORD`] hint into one [`AccountView`].
fn account_view(users: &Users, u: &User) -> AccountView {
    let keys = u.api_keys.iter().map(|k| KeyView { id: k.id, name: k.name.clone(), created: k.created, last_used: k.last_used, device: k.device }).collect();
    AccountView {
        user: FullUserView::from(u),
        keys,
        min_password: cs_users::MIN_PASSWORD,
        mail_commerciali: users.consent_given(u.id, "mail_commerciali"),
        consensi: users.consents(u.id).into_iter().map(|(tipo, versione, quando)| ConsentView { tipo, versione, quando }).collect(),
    }
}

/// The [`User`] behind `actor`, or a 404 error when it no longer exists.
///
/// Looks the user up by id ([`Users::get`]); a missing account answers 404 `not_found` with a
/// translated message.
fn me(users: &Users, actor: &Actor) -> Result<User, ApiError> {
    users.get(actor.user).ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-account-non-trovato")))
}

/// GET `/api/account`: the caller's account view.
///
/// Requires server mode (the [`Users`] service) and returns the [`AccountView`] assembled by
/// [`account_view`] for the authenticated user.
async fn account(State(st): State<AppState>, Extension(actor): Extension<Actor>) -> Result<Json<AccountView>, ApiError> {
    let users = users(&st)?;
    let u = me(&users, &actor)?;
    Ok(Json(account_view(&users, &u)))
}

/// The body of a set-consents request.
#[derive(Deserialize)]
struct ConsentsBody {
    /// The new consent value for commercial mail.
    mail_commerciali: bool,
}

/// Grants or revokes consent to commercial mail (every change is recorded).
///
/// When the requested value differs from the current one, the change is recorded as a consent
/// with version `sì`/`no` (tagged with the caller's ip via
/// [`cs_users::iscrizione::Consent`]) and the updated [`AccountView`] is returned.
async fn set_consents(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    ClientIp(ip): ClientIp,
    Json(b): Json<ConsentsBody>,
) -> Result<Json<AccountView>, ApiError> {
    let users = users(&st)?;
    let u = me(&users, &actor)?;
    if users.consent_given(u.id, "mail_commerciali") != b.mail_commerciali {
        let c = cs_users::iscrizione::Consent { kind: "mail_commerciali".into(), version: Some(if b.mail_commerciali { "sì" } else { "no" }.into()) };
        users.record_consent(u.id, &c, Some(&ip))?;
    }
    Ok(Json(account_view(&users, &u)))
}

/// The body of a set-email request: the new address and the password, which proves that the
/// request comes from the account holder.
#[derive(Deserialize)]
struct EmailBody {
    /// The new email of the account (empty removes it).
    email: String,
    /// The account password: someone who stole a session cannot change the email (and with it
    /// the password recovery) without knowing it — verification of the fixes of 30 November
    /// 2026, 3.5.
    #[serde(default)]
    password: zeroize::Zeroizing<String>,
}

/// Changes the caller's email (empty removes it); a new address needs confirmation
/// and the old one is notified.
///
/// The password from the body is checked first; then the email is set on the blocking pool.
/// When the server sends mail, a new address receives a confirmation link and a confirmed old
/// address receives an alert (protecting against a stolen session). Returns the updated
/// [`FullUserView`].
async fn set_email(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    headers: HeaderMap,
    Json(b): Json<EmailBody>,
) -> Result<Json<FullUserView>, ApiError> {
    let users = users(&st)?;
    let (before, before_confirmed) = users.get(actor.user).map(|u| (u.email, u.email_confirmed)).unwrap_or_default();
    let u2 = Arc::clone(&users);
    let u = blocking_users(move || {
        u2.check_password(actor.user, &b.password)?;
        u2.set_email(actor.user, &b.email)
    })
    .await?;
    // Una mail nuova si conferma con un link mandato lì.
    if st.server.mail && u.email != before {
        let base = crate::mail::base_url(&st, &headers);
        if u.email.is_some() {
            let token = users.email_change_token(u.id)?;
            crate::mail::conferma_cambio(&users, &base, &u, &token);
        }
        // Al vecchio indirizzo, se era confermato: un avviso (protegge da chi ruba la sessione).
        if let Some(old) = before.filter(|_| before_confirmed) {
            crate::mail::mail_cambiata(&users, &base, &old, &u);
        }
    }
    Ok(Json(FullUserView::from(&u)))
}

/// Runs a closure against [`Users`] on the blocking pool.
///
/// Off-loads the (possibly fallible) users-service call; a join error becomes a 500
/// `internal` [`ApiError`], and a [`UsersError`] inside propagates through its [`From`]
/// implementation into the same type.
async fn blocking_users<T: Send + 'static>(f: impl FnOnce() -> cs_users::Result<T> + Send + 'static) -> Result<T, ApiError> {
    Ok(cs_i18n::spawn_blocking(f)
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))??)
}

/// The body of a set-name request.
#[derive(Deserialize)]
struct NameBody {
    /// The new display name.
    name: String,
}

/// Changes the caller's display name.
///
/// Stores the new name ([`Users::set_name`]) and returns the updated [`UserView`]; the name is
/// what appears in authorship and in the logs.
async fn set_name(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Json(b): Json<NameBody>,
) -> Result<Json<UserView>, ApiError> {
    let u = users(&st)?.set_name(actor.user, &b.name)?;
    Ok(Json(UserView::from(&u)))
}

/// The body of a change-password request.
#[derive(Deserialize)]
struct PasswordBody {
    /// The current password.
    old: String,
    /// The new password.
    new: String,
}

/// Changes the caller's password, keeping the current session alive.
///
/// The change runs on the blocking pool; the current session token (from the `cs_session`
/// cookie) is kept valid. Answers `204 No Content` on success.
async fn change_password(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    headers: HeaderMap,
    Json(b): Json<PasswordBody>,
) -> Result<StatusCode, ApiError> {
    let users = users(&st)?;
    let keep = session_token(&headers);
    cs_i18n::spawn_blocking(move || users.change_password(actor.user, &b.old, &b.new, keep.as_deref()))
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))??;
    Ok(StatusCode::NO_CONTENT)
}

/// Revokes one of the caller's API keys.
///
/// Deletes the key by id ([`Users::revoke_api_key`]) and answers `204 No Content`; the key
/// stops working immediately (for a linked app this severs the link on the next request).
async fn revoke_key(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    users(&st)?.revoke_api_key(actor.user, id)?;
    Ok(StatusCode::NO_CONTENT)
}

// --- utenti (amministratori) ----------------------------------------------------------

/// Returns an error unless `actor` is an administrator.
///
/// Answers 403 `forbidden` with a translated message when the caller is not an admin;
/// otherwise `Ok(())`. Used as the door of every admin-only endpoint.
fn require_admin(actor: &Actor) -> Result<(), ApiError> {
    if actor.admin {
        Ok(())
    } else {
        Err(ApiError::new(StatusCode::FORBIDDEN, "forbidden", cs_i18n::tr!("web-serve-amministratore")))
    }
}

/// The answer of `/api/users` (admin): every account plus the pending invites.
#[derive(Serialize)]
struct UsersList {
    /// Who asks (their own account is deleted from the profile, not here).
    me: Uuid,
    /// The accounts with their sync usage.
    users: Vec<AdminUserView>,
    /// How many invites are still pending.
    pending_invites: usize,
    /// The server quota in bytes (`[sincronizzazione] quota_mb`; 0 = no limit), when the
    /// server syncs.
    quota_server: Option<u64>,
}

/// An account in the administrators' listing: with its space on the sync server.
#[derive(Serialize)]
struct AdminUserView {
    /// The details of the account (flattened into the JSON).
    #[serde(flatten)]
    user: FullUserView,
    /// The sync usage of the account, when the server syncs.
    quota: Option<QuotaView>,
}

/// The space of a person on the sync server (bytes).
#[derive(Serialize)]
struct QuotaView {
    /// The effective quota (0 = no limit).
    quota: u64,
    /// The one chosen by the administrator; `None`: the server's applies.
    personale: Option<u64>,
    /// The space they own.
    usato: u64,
}

/// The quota of a person on the sync server: effective, personal and used space.
///
/// Asks the sync store for the occupation and the personal quota
/// ([`cs_sync::SyncStore::occupazione`], [`cs_sync::SyncStore::quota_personale`]) and packs
/// them into a [`QuotaView`].
fn quota_view(sync: &cs_sync::SyncStore, user: Uuid) -> Result<QuotaView, ApiError> {
    let (quota, usato) = sync.occupazione(user)?;
    Ok(QuotaView { quota, personale: sync.quota_personale(user)?, usato })
}

/// GET `/api/users` (admin): every account with its space usage and the pending invites.
///
/// Administrators only (403 otherwise). Each account gets its quota view when the server
/// syncs, and the response also carries the caller's id and the server quota limit.
async fn list_users(State(st): State<AppState>, Extension(actor): Extension<Actor>) -> Result<Json<UsersList>, ApiError> {
    require_admin(&actor)?;
    let users = users(&st)?;
    let list = users
        .list()
        .iter()
        .map(|u| {
            let quota = st.sync.as_deref().map(|s| quota_view(s, u.id)).transpose()?;
            Ok(AdminUserView { user: FullUserView::from(u), quota })
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    Ok(Json(UsersList {
        me: actor.user,
        users: list,
        pending_invites: users.pending_invites(),
        quota_server: st.sync.as_ref().map(|s| s.limiti.quota),
    }))
}

/// The body of a set-quota request.
#[derive(Deserialize)]
struct QuotaChange {
    /// MB, 0 = no limit; `null`: back to the server's quota.
    mb: Option<u64>,
}

/// Sets the sync-server quota of a person (admin only).
///
/// Administrators only; the target user must exist and the server must sync (409 `no_sync`
/// otherwise). Values above 1 PiB (2^30 MiB) are rejected as too large; the new quota is stored on the
/// sync store and the updated [`QuotaView`] returned.
async fn set_quota(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<Uuid>,
    Json(c): Json<QuotaChange>,
) -> Result<Json<QuotaView>, ApiError> {
    require_admin(&actor)?;
    let users = users(&st)?;
    let u = me(&users, &Actor::user(id, "", false))?;
    let Some(sync) = st.sync.as_deref() else {
        return Err(ApiError::new(StatusCode::CONFLICT, "no_sync", cs_i18n::tr!("web-server-non-sincronizza")));
    };
    /// Bytes in a MiB, the unit of the request.
    const MB: u64 = 1024 * 1024;
    let byte = match c.mb {
        Some(mb) if mb > 1 << 30 => {
            return Err(ApiError::new(StatusCode::BAD_REQUEST, "bad_request", cs_i18n::tr!("web-quota-troppo-grande")));
        }
        mb => mb.map(|mb| mb * MB),
    };
    sync.imposta_quota(id, byte)?;
    tracing::info!(utente = %u.username, da = %actor.name, quota_mb = ?c.mb, "quota di sincronizzazione cambiata");
    Ok(Json(quota_view(sync, id)?))
}

/// The body of a create-invite request.
#[derive(Deserialize)]
struct InviteBody {
    /// Whether the invited person becomes an administrator.
    #[serde(default)]
    admin: bool,
    /// When set (and the server sends mail), the invite goes by mail.
    #[serde(default)]
    email: String,
}

/// A shareable invite or reset link returned by the admin API.
#[derive(Serialize)]
struct Link {
    /// The path of the link, to append to the server address.
    path: String,
    /// How many days the link stays valid.
    expires_days: u64,
    /// The invite was sent by mail.
    #[serde(default)]
    sent_to: Option<String>,
}

/// Creates an invite (admin only) and mails it when a recipient is given.
///
/// Administrators only. The email (when given) is normalized; mailing it requires the server
/// to send mail (409 `no_mail` otherwise). The invite token is created and — with a recipient
/// — the invite mail is queued. Returns the [`Link`] with its validity.
async fn create_invite(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    headers: HeaderMap,
    Json(b): Json<InviteBody>,
) -> Result<Json<Link>, ApiError> {
    require_admin(&actor)?;
    let users = users(&st)?;
    let to = match b.email.trim() {
        "" => None,
        e => Some(cs_users::normalize_email(e)?),
    };
    if to.is_some() && !st.server.mail {
        return Err(ApiError::new(StatusCode::CONFLICT, "no_mail", cs_i18n::tr!("web-server-non-spedisce-mail-copia")));
    }
    let token = users.create_invite(Some(actor.user), b.admin)?;
    if let Some(to) = &to {
        crate::mail::invito(&users, &crate::mail::base_url(&st, &headers), to, &actor.name, &token, b.admin, cs_users::INVITE_DAYS);
    }
    Ok(Json(Link { path: format!("/invito/{token}"), expires_days: cs_users::INVITE_DAYS, sent_to: to }))
}

/// The body of an update-user request: the flags to change.
#[derive(Deserialize)]
struct UserChange {
    /// New admin flag, when changing it.
    #[serde(default)]
    admin: Option<bool>,
    /// New disabled flag, when changing it.
    #[serde(default)]
    disabled: Option<bool>,
}

/// Changes whether a user is an admin or is disabled (admin only).
///
/// Administrators only; the target must exist. Each flag present in the body is applied (the
/// acting admin recorded) and the updated [`UserView`] is returned.
async fn update_user(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<Uuid>,
    Json(c): Json<UserChange>,
) -> Result<Json<UserView>, ApiError> {
    require_admin(&actor)?;
    let users = users(&st)?;
    let mut u = me(&users, &Actor::user(id, "", false))?;
    if let Some(a) = c.admin {
        u = users.set_admin(id, a, Some(actor.user))?;
    }
    if let Some(d) = c.disabled {
        u = users.set_disabled(id, d, Some(actor.user))?;
    }
    Ok(Json(UserView::from(&u)))
}

/// Creates a password-reset link for a user (admin only).
///
/// Administrators only; creates a reset token for the target user and returns the shareable
/// [`Link`]. The path goes on the invite page, which doubles as the reset page.
async fn reset_link(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<Uuid>,
) -> Result<Json<Link>, ApiError> {
    require_admin(&actor)?;
    let token = users(&st)?.create_reset(Some(actor.user), id)?;
    Ok(Json(Link { path: format!("/invito/{token}"), expires_days: cs_users::INVITE_DAYS, sent_to: None }))
}

#[cfg(test)]
mod tests {
    /// [`super::safe_next`] keeps internal paths and rejects absolute or malformed ones.
    ///
    /// Acceptable inputs: single-slash paths starting at `/`, including an encoded slash
    /// (`%2F`). Rejected: protocol-relative (`//…`), backslashes, control characters and
    /// absolute URLs, which all fall back to `/`.
    #[test]
    fn next_solo_interni() {
        for ok in ["/", "/profilo", "/collega?codice=ABCD-1234", "/%2F%2Faltro.sito"] {
            assert_eq!(super::safe_next(ok), ok);
        }
        for no in ["//altro.sito", "/\\altro.sito", "/\t/altro.sito", "/\n/altro.sito", "https://altro.sito", "/a\\b"] {
            assert_eq!(super::safe_next(no), "/", "{no:?}");
        }
    }
}
