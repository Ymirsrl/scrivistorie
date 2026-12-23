//! Server registration (phase 10.2): the public pages `/iscrizione`, `/conferma/…`,
//! `/password-dimenticata` and, for administrators, the registration mode, the
//! approvals and the most recent mails.
//!
//! Registration is only possible when the server sends mail (a confirmation is needed) and
//! when the mode is `free` or `approval`. The pages respond the same way whether the
//! address is already registered or not: who is registered finds it out from their mailbox.

use std::collections::HashMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use askama::Template;
use axum::extract::{ConnectInfo, FromRequestParts, Path, State};
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Extension, Form, Json, Router};
use cs_core::Actor;
use cs_users::iscrizione::{Consent, Mode, Registered};
use cs_users::{NewAccount, Status, Users, UsersError};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::pagine::render;
use crate::{mail, ApiError, AppState};
#[allow(unused_imports)] // i filtri dei modelli (`t`, `ui_lang`…)
use crate::i18n::filters;

/// Builds the routes for registration, confirmation, password reset and the admin API.
///
/// Registers the public page routes (`/iscrizione`, `/conferma/{token}`,
/// `/conferma-di-nuovo`, `/password-dimenticata`, `/pagina/{nome}`) and the
/// administrator-only JSON API (`/api/server/iscrizioni`, `/api/server/mail`,
/// `/api/users/{id}/approva` and `/rifiuta`).
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/iscrizione", get(register_page).post(register))
        .route("/conferma/{token}", get(confirm_page).post(confirm))
        .route("/conferma-di-nuovo", post(resend))
        .route("/password-dimenticata", get(forgot_page).post(forgot))
        .route("/pagina/{nome}", get(legal_page))
        .route("/api/server/iscrizioni", get(settings).put(set_settings))
        .route("/api/server/mail", get(recent_mail))
        .route("/api/users/{id}/approva", post(approve))
        .route("/api/users/{id}/rifiuta", post(reject))
}

// --- termini e privacy ------------------------------------------------------------------

/// The clauses to approve explicitly when the config file lists none of its own.
///
/// Returns the four default clauses — unilateral service changes, limitation of
/// liability, account suspension and exclusive jurisdiction — as the localized texts used
/// in the registration form and recorded with each consent.
pub fn clausole_predefinite() -> [String; 4] {
    [cs_i18n::tr!("web-modifica-unilaterale-servizio"), cs_i18n::tr!("web-limitazione-responsabilita"), cs_i18n::tr!("web-sospensione-account"), cs_i18n::tr!("web-deroga-foro-competente")]
}

/// A legal text (terms of service or privacy policy): where it is read and which version is
/// recorded with the consent.
pub(crate) struct Legal {
    /// The URL where the text is read (external site or local page).
    pub href: String,
    /// The version recorded with each consent: the URL itself, or the page URL with a content
    /// hash, or the "not published" notice.
    pub version: String,
}

/// The local file of a legal text (`termini` or `privacy`), when the server serves them
/// itself.
///
/// Returns `<name>.md` in the pages' folder (`st.server.pagine`) when there is one, `None`
/// otherwise.
fn legal_file(st: &AppState, name: &str) -> Option<std::path::PathBuf> {
    st.server.pagine.as_ref().map(|d| d.join(format!("{name}.md")))
}

/// Terms (`termini`) or privacy policy (`privacy`): the URL from the config file, or the
/// server page with a version based on the content hash (it changes when the text changes).
///
/// When the config file gives an explicit URL for the text, both the link and the version
/// are that URL. Otherwise the server page `/pagina/{name}` is used: the version is the
/// page URL plus the first 12 hex digits of the BLAKE3 hash of the file when it exists, or
/// a "not published" notice when the file is missing or unreadable.
pub(crate) fn legal(st: &AppState, name: &str) -> Legal {
    let url = if name == "termini" { &st.server.termini } else { &st.server.privacy };
    if let Some(u) = url {
        return Legal { href: u.clone(), version: u.clone() };
    }
    let text = legal_file(st, name).and_then(|f| std::fs::read(f).ok());
    let href = format!("/pagina/{name}");
    let version = match text {
        Some(t) => format!("{href}?v={}", &blake3::hash(&t).to_hex()[..12]),
        None => cs_i18n::tr!("web-non-pubblicato", href = href),
    };
    Legal { href, version }
}

/// The clauses to require approval for: the configured list, or the defaults when it is
/// empty.
///
/// Returns the clauses joined with ", " for the registration page, the consent records and
/// the admin settings.
pub(crate) fn clausole(st: &AppState) -> String {
    if st.server.clausole.is_empty() {
        clausole_predefinite().join(", ")
    } else {
        st.server.clausole.join(", ")
    }
}

/// The page of a legal text served by the server itself.
#[derive(Template)]
#[template(path = "pagina.html")]
struct LegalPage {
    /// The translated title.
    title: String,
    /// The text as HTML (empty when the file is missing).
    body: String,
    /// `termini` or `privacy`: the page names the file to write as `pagine/<nome>.md`, never
    /// with its path on the server (revisione EN 1.6).
    nome: String,
}

/// Serves a legal page (`termini`/`privacy`): redirects to the configured URL, or renders
/// the local file.
///
/// For an unknown `nome` responds `404`; for a configured URL redirects to it; otherwise
/// renders the `<nome>.md` file as Markdown via the standard `pagina.html` template (an
/// empty page when the file is missing).
async fn legal_page(State(st): State<AppState>, Path(nome): Path<String>) -> Result<Response, ApiError> {
    let title = match nome.as_str() {
        "termini" => cs_i18n::tr!("web-termini-condizioni-d-uso"),
        "privacy" => cs_i18n::tr!("web-privacy-policy"),
        _ => return Err(ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-pagina-non-trovata"))),
    };
    let url = if nome == "termini" { &st.server.termini } else { &st.server.privacy };
    if let Some(u) = url {
        return Ok(axum::response::Redirect::to(u).into_response());
    }
    let file = legal_file(&st, &nome);
    let body = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).map(|md| {
        let mut html = String::new();
        pulldown_cmark::html::push_html(&mut html, pulldown_cmark::Parser::new_ext(&md, pulldown_cmark::Options::all()));
        html
    });
    render(LegalPage {
        title,
        body: body.unwrap_or_default(),
        nome,
    })
}

// --- chi chiede -----------------------------------------------------------------------

/// The address of whoever makes the request, used for the rate limits on the public forms
/// and the consents: the connection address, or, behind a trusted proxy, the address the
/// proxy reports (`indirizzo::client_ip`).
pub(crate) struct ClientIp(pub String);

impl FromRequestParts<AppState> for ClientIp {
    type Rejection = Infallible;

    /// Extracts the client IP: the connection address, or the trusted proxy's reported address.
    ///
    /// Uses axum's own `ConnectInfo` extractor (rather than reading the extension by hand)
    /// so that the simulated connections of the tests (`MockConnectInfo`) also count, then
    /// lets `indirizzo::client_ip` decide between the peer address and the headers of the
    /// trusted proxies. Never fails.
    async fn from_request_parts(parts: &mut Parts, st: &AppState) -> Result<Self, Self::Rejection> {
        // L'estrattore di axum, non l'estensione letta a mano: così vale anche la connessione
        // simulata delle prove (`MockConnectInfo`).
        let peer = ConnectInfo::<SocketAddr>::from_request_parts(parts, st).await.ok().map(|c| c.0.ip());
        Ok(ClientIp(crate::indirizzo::client_ip(peer, &parts.headers, &st.server.proxy_fidati)))
    }
}

/// Rate limit on the public forms: a burst of 3 requests per form and address, then one
/// every 30 seconds.
///
/// Holds a token bucket per `form + address` key behind a mutex; it is interior-mutable and
/// meant to be shared inside `AppState`.
#[derive(Default)]
pub struct IpLimiter(Mutex<HashMap<String, (f64, Instant)>>);

/// How many requests in a row a form accepts from an address.
const BURST: f64 = 3.0;
/// Seconds to get back one request.
const REFILL_SECS: f64 = 30.0;

impl IpLimiter {
    /// Whether the form is allowed for this IP: burst of 3 requests, then one every 30 seconds.
    ///
    /// Equivalent to [`allow_n`](Self::allow_n) with the default burst and refill.
    pub(crate) fn allow(&self, form: &str, ip: &str) -> bool {
        self.allow_n(form, ip, BURST, REFILL_SECS)
    }

    /// Like [`allow`](Self::allow), with `burst` requests allowed in a row and then one every
    /// `refill` seconds.
    ///
    /// Refills the bucket proportionally to the time elapsed since the last call (capped at
    /// `burst`), consumes a token and returns `true` when at least one is left. When the map
    /// grows past 10 000 keys it prunes the entries idle for more than 5 minutes. The mutex
    /// is handled poisoned-safe.
    pub(crate) fn allow_n(&self, form: &str, ip: &str, burst: f64, refill: f64) -> bool {
        let key = format!("{form} {}", crate::indirizzo::chiave_limite(ip));
        let mut map = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > 10_000 {
            map.retain(|_, (_, at)| at.elapsed().as_secs_f64() < 300.0);
        }
        let (tokens, at) = map.entry(key).or_insert((burst, Instant::now()));
        *tokens = (*tokens + at.elapsed().as_secs_f64() / refill).min(burst);
        *at = Instant::now();
        if *tokens >= 1.0 {
            *tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

// --- modalità -----------------------------------------------------------------------------

/// The user store, or a not-found error when accounts are not enabled.
///
/// Returns `st.users` when the server has account support configured, otherwise an
/// [`ApiError`] with status 404 and the "page not found" message.
fn users(st: &AppState) -> Result<Arc<Users>, ApiError> {
    st.users.clone().ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-pagina-non-trovata")))
}

/// The mode in effect now: the one fixed in the config file, or the administrator's choice;
/// without mail, registration is invitation-only.
///
/// When the server sends no mail the mode is always `invitation` (nobody could ever be
/// confirmed); otherwise the mode locked in the config file wins, falling back to the
/// current `users.mode()`.
pub(crate) fn effective_mode(st: &AppState, users: &Users) -> Mode {
    if !st.server.mail {
        return Mode::Invito;
    }
    st.server.mode_locked.unwrap_or_else(|| users.mode())
}

/// For the login page: whether to show the «Sign up» link and the «Forgot password» link.
///
/// Both links appear only when accounts exist; the sign-up one only when the effective mode
/// is open and the forgot-password one only when the server sends mail.
pub(crate) fn login_links(st: &AppState) -> (bool, bool) {
    match &st.users {
        Some(u) => (effective_mode(st, u).open(), st.server.mail),
        None => (false, false),
    }
}

/// Runs `f` on a blocking thread and maps join errors to an internal server error.
///
/// Wraps `cs_i18n::spawn_blocking`, converting a panicked or cancelled task into an
/// [`ApiError`] with status 500 and the join error's message as detail.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, ApiError> {
    cs_i18n::spawn_blocking(f).await.map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))
}


// --- pagina generica ------------------------------------------------------------------------

/// A simple message page: a heading and a lead, plus the optional interactive elements
/// (a forward link, a captcha-guarded resend form, a confirm button).
#[derive(Template)]
#[template(path = "message.html")]
pub(crate) struct MessagePage {
    /// The page heading, rendered by the template.
    pub title: String,
    /// The lead paragraph under the heading.
    pub lead: String,
    /// A link to go on: (text, address).
    pub link: Option<(String, String)>,
    /// For the «Check your mail» pages: the address, to resend the confirmation.
    pub resend: Option<String>,
    /// For the confirmation: the button that performs it (POST).
    pub confirm: Option<String>,
    /// The text of the `confirm` button.
    pub button: String,
    /// The captcha of the `resend` form.
    pub captcha: crate::captcha::CaptchaView,
}

/// Builds a simple message page with an optional forward link.
///
/// Fills the confirm button with the "confirm mail" localization and leaves the resend and
/// confirm elements empty.
pub(crate) fn message(title: &str, lead: impl Into<String>, link: Option<(&str, &str)>) -> MessagePage {
    MessagePage {
        title: title.into(),
        lead: lead.into(),
        link: link.map(|(t, h)| (t.to_owned(), h.to_owned())),
        resend: None,
        confirm: None,
        button: cs_i18n::tr!("web-conferma-mail"),
        captcha: Default::default(),
    }
}

/// A «check your mail» page to the given address, with a captcha to resend the confirmation.
///
/// The captcha is minted for the `conferma` form, this `ip` and a minimal difficulty of 1.
fn check_mail(st: &AppState, ip: &str, email: &str) -> MessagePage {
    MessagePage {
        resend: Some(email.to_owned()),
        captcha: st.captcha.view(&st.server.captcha, "conferma", ip, 1),
        ..message(
            &cs_i18n::tr!("web-controlla-posta"),
            cs_i18n::tr!("web-abbiamo-scritto-apri-link-mail", email = email),
            None,
        )
    }
}

// --- iscrizione ---------------------------------------------------------------------------

/// The registration form: fields, the legal texts and the captcha, pre-filled for a mode.
#[derive(Template)]
#[template(path = "register.html")]
struct RegisterPage {
    /// An error message to show above the form, empty on a fresh page.
    error: String,
    /// The email address as submitted (re-shown on error).
    email: String,
    /// The username as submitted.
    username: String,
    /// The display name as submitted.
    name: String,
    /// Whether a new registration goes through administrator approval.
    approval: bool,
    /// The URL of the terms of service.
    termini: String,
    /// The URL of the privacy policy.
    privacy: String,
    /// The clauses to approve specifically, joined with commas.
    clausole: String,
    /// The minimum password length required by the user store.
    min_password: usize,
    /// The captcha; it also carries the time the page was served (resubmitting it in less
    /// than 2 seconds marks a program).
    captcha: crate::captcha::CaptchaView,
}

/// The registration form, pre-filled for the given mode and with a captcha for this IP.
///
/// Fills in the legal references ([`legal`]), the clauses and the minimum password length
/// from the current configuration; the captcha is minted for the `iscrizione` form and this
/// address.
fn register_view(st: &AppState, mode: Mode, ip: &str) -> RegisterPage {
    RegisterPage {
        error: String::new(),
        email: String::new(),
        username: String::new(),
        name: String::new(),
        approval: mode == Mode::Approvazione,
        termini: legal(st, "termini").href,
        privacy: legal(st, "privacy").href,
        clausole: clausole(st),
        min_password: cs_users::MIN_PASSWORD,
        captcha: st.captcha.view(&st.server.captcha, "iscrizione", ip, 1),
    }
}

/// Serves the registration page, or an invitation-only notice when that mode is in effect.
///
/// `GET /iscrizione`. When the effective mode is not open, renders a message page pointing
/// to `/login` instead; otherwise renders the registration form for this client address.
async fn register_page(State(st): State<AppState>, ClientIp(ip): ClientIp) -> Result<Response, ApiError> {
    let users = users(&st)?;
    let mode = effective_mode(&st, &users);
    if !mode.open() {
        return render(message(&cs_i18n::tr!("web-iscrizione-invito"), cs_i18n::tr!("web-questo-server-entra-solo-invito"), Some((&cs_i18n::tr!("web-vai-all-accesso"), "/login"))));
    }
    render(register_view(&st, mode, &ip))
}

/// A registration submission from the `register.html` form.
#[derive(Deserialize)]
struct RegisterForm {
    /// The email address (trimmed and lowercased by the handler).
    #[serde(default)]
    email: String,
    /// The username.
    #[serde(default)]
    username: String,
    /// The display name.
    #[serde(default)]
    name: String,
    /// The chosen password.
    #[serde(default)]
    password: String,
    /// The password repeated, to catch typos.
    #[serde(default)]
    password2: String,
    /// Checkbox for accepting the terms of use and the privacy policy.
    #[serde(default)]
    accetto: Option<String>,
    /// Checkbox for approving the terms' clauses separately (artt. 1341-1342 c.c.).
    #[serde(default)]
    clausole: Option<String>,
    /// Checkbox for consenting to service emails.
    #[serde(default)]
    mail_servizio: Option<String>,
    /// Checkbox for consenting to commercial emails.
    #[serde(default)]
    mail_commerciali: Option<String>,
    /// The trap field: invisible, only programs fill it.
    #[serde(default)]
    sito: String,
    /// The captcha answer fields.
    #[serde(flatten)]
    captcha: crate::captcha::CampiCaptcha,
}

/// Handles a registration submission: validates the form, records consents and sends the
/// confirmation mail (or an approval request).
///
/// `POST /iscrizione`. Rate-limits the address, rejects submissions that fill the trap
/// field or pass the captcha too quickly (replying as if the mail had been sent), and
/// validates passwords, consents and the allowed domains. With a valid submission it stores
/// the consents and registers the account on a blocking thread, then sends the
/// confirmation (or "already-registered") mail. Returns the form again with status 400 on
/// validation errors (except for bots, which get the success page).
async fn register(State(st): State<AppState>, ClientIp(ip): ClientIp, headers: HeaderMap, Form(f): Form<RegisterForm>) -> Result<Response, ApiError> {
    let users = users(&st)?;
    let mode = effective_mode(&st, &users);
    if !mode.open() {
        return register_page(State(st), ClientIp(ip)).await;
    }
    let again = |error: &str| {
        let mut p = register_view(&st, mode, &ip);
        p.error = error.into();
        p.email = f.email.clone();
        p.username = f.username.clone();
        p.name = f.name.clone();
        let mut r = render(p)?;
        *r.status_mut() = StatusCode::BAD_REQUEST;
        Ok::<_, ApiError>(r)
    };
    if !st.limiter.allow("iscrizione", &ip) {
        return again(&cs_i18n::tr!("web-troppi-tentativi-questo-indirizzo-riprova"));
    }
    // Un programma: si risponde come se fosse andata bene, senza fare nulla.
    if !f.sito.is_empty() {
        tracing::info!(%ip, "iscrizione scartata (campo trappola)");
        return render(check_mail(&st, &ip, f.email.trim()));
    }
    // La verifica automatica, spedita almeno 2 secondi dopo la pagina.
    match st.captcha.controlla(&st.server.captcha, "iscrizione", &f.captcha, &ip, crate::captcha::Requisiti { eta_minima: 2, ..Default::default() }).await {
        Ok(()) => {}
        Err(crate::captcha::Errore::TroppoPresto) => {
            tracing::info!(%ip, "iscrizione scartata (troppo veloce)");
            return render(check_mail(&st, &ip, f.email.trim()));
        }
        Err(crate::captcha::Errore::Esterno) => return again(&cs_i18n::tr!("web-verifica-anti-robot-non-riuscita")),
        Err(_) => return again(&cs_i18n::tr!("web-verifica-automatica-non-riuscita-riprova")),
    }
    if f.password != f.password2 {
        return again(&cs_i18n::tr!("web-due-password-non-coincidono"));
    }
    if f.accetto.is_none() {
        return again(&cs_i18n::tr!("web-iscriverti-vanno-accettati-termini-condizioni"));
    }
    if f.clausole.is_none() {
        return again(&cs_i18n::tr!("web-iscriverti-vanno-approvate-specificamente-clausole"));
    }
    if f.mail_servizio.is_none() {
        return again(&cs_i18n::tr!("web-serve-consenso-alle-comunicazioni-tecniche"));
    }
    let email = f.email.trim().to_lowercase();
    if !st.server.domini.is_empty() {
        let domain = email.rsplit_once('@').map(|(_, d)| d).unwrap_or_default();
        if !st.server.domini.iter().any(|d| d.eq_ignore_ascii_case(domain)) {
            return again(&cs_i18n::tr!("web-questo-server-ci-iscrive-solo", v0 = st.server.domini.join(", ")));
        }
    }
    // Ogni consenso è una riga a sé, con la versione del testo accettato, l'ora e l'indirizzo.
    let mut consents = vec![
        Consent { kind: "termini".into(), version: Some(legal(&st, "termini").version) },
        Consent { kind: "privacy".into(), version: Some(legal(&st, "privacy").version) },
        Consent { kind: "clausole".into(), version: Some(clausole(&st)) },
    ];
    consents.push(Consent { kind: "mail_servizio".into(), version: None });
    let commerciali = if f.mail_commerciali.is_some() { "sì" } else { "no" };
    consents.push(Consent { kind: "mail_commerciali".into(), version: Some(commerciali.into()) });
    let approval = mode == Mode::Approvazione;
    let (u2, f2, ip2) = (Arc::clone(&users), (f.username.clone(), f.name.clone(), email.clone(), f.password.clone()), ip.clone());
    let result = blocking(move || {
        u2.register(&NewAccount { username: &f2.0, name: &f2.1, email: &f2.2, password: &f2.3 }, approval, &consents, Some(&ip2))
    })
    .await?;
    let base = mail::base_url(&st, &headers);
    match result {
        Ok(Registered::New { user, token }) => {
            tracing::info!(utente = %user.username, %ip, "iscrizione, in attesa della conferma");
            mail::conferma(&users, &base, &user, &token, approval);
        }
        Ok(Registered::EmailTaken { user }) => mail::gia_iscritto(&users, &base, &user),
        Err(UsersError::Invalid(m)) => return again(&m),
        Err(e) => return Err(e.into()),
    }
    render(check_mail(&st, &ip, &email))
}

/// The «resend confirmation» form: the address and the captcha answer.
#[derive(Deserialize)]
struct ResendForm {
    /// The email address the confirmation mail should be resent to.
    #[serde(default)]
    email: String,
    /// The captcha answer fields.
    #[serde(flatten)]
    captcha: crate::captcha::CampiCaptcha,
}

/// Resends the confirmation mail for the given address, after the captcha passes.
///
/// `POST /conferma-di-nuovo`. Checks the captcha first (a failing one re-renders the page
/// with status 400), then, when mail is enabled and the rate limit allows it, looks up the
/// account and mails the confirmation again; whoever is not registered gets the same page.
async fn resend(State(st): State<AppState>, ClientIp(ip): ClientIp, headers: HeaderMap, Form(f): Form<ResendForm>) -> Result<Response, ApiError> {
    let users = users(&st)?;
    let email = f.email.trim().to_lowercase();
    if let Err(e) = st.captcha.controlla(&st.server.captcha, "conferma", &f.captcha, &ip, Default::default()).await {
        let mut page = check_mail(&st, &ip, &email);
        page.lead = if e == crate::captcha::Errore::Esterno {
            cs_i18n::tr!("web-verifica-anti-robot-non-riuscita")
        } else {
            cs_i18n::tr!("web-verifica-automatica-non-riuscita-riprova")
        };
        let mut r = render(page)?;
        *r.status_mut() = StatusCode::BAD_REQUEST;
        return Ok(r);
    }
    if st.server.mail && st.limiter.allow("conferma", &ip) {
        let u2 = Arc::clone(&users);
        let e2 = email.clone();
        // Se il link di prima non c'è più: senza approvazione solo se ora l'iscrizione è libera.
        let fallback = effective_mode(&st, &users) != Mode::Libera;
        if let Some((user, token, approval)) = blocking(move || u2.resend_confirmation(&e2, fallback)).await? {
            mail::conferma(&users, &mail::base_url(&st, &headers), &user, &token, approval);
        }
    }
    let mut page = check_mail(&st, &ip, &email);
    page.lead = cs_i18n::tr!("web-se-aspetta-ancora-conferma-ti", email = email);
    render(page)
}

// --- conferma -----------------------------------------------------------------------------

/// The page behind the link in the mail: a button that confirms. Confirmation never happens
/// on a plain GET, because some mail clients open links to check them.
///
/// `GET /conferma/{token}`. Renders a confirmation message page with a POST button pointing
/// at `/conferma/{token}`; a `404` when accounts are not enabled.
async fn confirm_page(State(st): State<AppState>, Path(token): Path<String>) -> Result<Response, ApiError> {
    users(&st)?;
    render(MessagePage {
        confirm: Some(format!("/conferma/{token}")),
        ..message(&cs_i18n::tr!("web-conferma-mail"), cs_i18n::tr!("web-ultimo-passo-conferma-questa-mail"), None)
    })
}

/// Confirms the email with the token: activates the account, starts a session, or requests
/// administrator approval when required.
///
/// `POST /conferma/{token}`. On success sets the session cookie (valid `SESSION_DAYS` days),
/// describes the session with the request's user agent and address, and sends the welcome
/// mail when the account was just activated. An account pending approval mails the
/// administrator instead; an unknown token renders the "link not valid" page with status
/// 400.
async fn confirm(State(st): State<AppState>, ClientIp(ip): ClientIp, headers: HeaderMap, Path(token): Path<String>) -> Result<Response, ApiError> {
    let users = users(&st)?;
    let u2 = Arc::clone(&users);
    match blocking(move || u2.confirm_email_activated(&token)).await? {
        Ok((user, Some(session), activated)) => {
            tracing::info!(utente = %user.username, "mail confermata");
            if activated {
                mail::benvenuto(&users, &mail::base_url(&st, &headers), &user);
            }
            users.describe_session(&session, headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()), Some(&ip));
            let mut resp = Redirect::to("/").into_response();
            let cookie = crate::accounts::session_cookie(&st, &headers, &session, cs_users::SESSION_DAYS * 86_400);
            resp.headers_mut().append(header::SET_COOKIE, cookie.parse().expect("cookie valido"));
            Ok(resp)
        }
        Ok((user, None, _)) if user.status == Status::DaApprovare => {
            mail::da_approvare(&users, &mail::base_url(&st, &headers), &user);
            render(message(
                &cs_i18n::tr!("web-mail-confermata"),
                cs_i18n::tr!("web-grazie-ora-amministratore-deve-approvare"),
                None,
            ))
        }
        Ok(_) => render(message(&cs_i18n::tr!("web-mail-confermata"), cs_i18n::tr!("web-mail-confermata-2"), Some((&cs_i18n::tr!("web-vai-scrivistorie"), "/")))),
        Err(UsersError::Invalid(m)) => {
            let mut r = render(message(&cs_i18n::tr!("web-link-non-valido"), format!("{}.", capitalize(&m)), Some((&cs_i18n::tr!("web-vai-all-accesso"), "/login"))))?;
            *r.status_mut() = StatusCode::BAD_REQUEST;
            Ok(r)
        }
        Err(e) => Err(e.into()),
    }
}

/// Capitalizes the first character of `s`.
///
/// Upper-cases the first character (accented letters too), leaving the rest untouched; returns empty for an empty string.
pub(crate) fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

// --- password dimenticata ------------------------------------------------------------------

/// The «forgot password» form: a login field, an error slot and a captcha.
#[derive(Template)]
#[template(path = "forgot.html")]
struct ForgotPage {
    /// An error message to show, empty on a fresh page.
    error: String,
    /// The submitted login, to re-show on error.
    login: String,
    /// The captcha of the `password` form.
    captcha: crate::captcha::CaptchaView,
}

/// Serves the «forgot password» form, or a notice when the server sends no mail.
///
/// `GET /password-dimenticata`. Requires account support; without mail, renders a message
/// page with a link back to `/login` instead of the form.
async fn forgot_page(State(st): State<AppState>, ClientIp(ip): ClientIp) -> Result<Response, ApiError> {
    users(&st)?;
    if !st.server.mail {
        return render(message(
            &cs_i18n::tr!("web-password-dimenticata"),
            cs_i18n::tr!("web-questo-server-non-spedisce-mail"),
            Some((&cs_i18n::tr!("web-vai-all-accesso"), "/login")),
        ));
    }
    let captcha = st.captcha.view(&st.server.captcha, "password", &ip, 1);
    render(ForgotPage { error: String::new(), login: String::new(), captcha })
}

/// The «forgot password» submission: the login and the captcha answer.
#[derive(Deserialize)]
struct ForgotForm {
    /// The username or email of the account.
    #[serde(default)]
    login: String,
    /// The captcha answer fields.
    #[serde(flatten)]
    captcha: crate::captcha::CampiCaptcha,
}

/// Handles a password reset request: checks the captcha and mails a reset link if the
/// account exists.
///
/// `POST /password-dimenticata`. Rate-limits the address, checks the captcha, then on a
/// blocking thread looks up the account and mails the reset link when it exists. Always
/// ends with the same "check your mail" page so existing accounts cannot be enumerated.
async fn forgot(State(st): State<AppState>, ClientIp(ip): ClientIp, headers: HeaderMap, Form(f): Form<ForgotForm>) -> Result<Response, ApiError> {
    let users = users(&st)?;
    if !st.server.mail {
        return forgot_page(State(st), ClientIp(ip)).await;
    }
    let again = |error: &str, status: StatusCode| {
        let captcha = st.captcha.view(&st.server.captcha, "password", &ip, 1);
        let mut r = render(ForgotPage { error: error.into(), login: f.login.clone(), captcha })?;
        *r.status_mut() = status;
        Ok::<_, ApiError>(r)
    };
    if !st.limiter.allow("password", &ip) {
        return again(&cs_i18n::tr!("web-troppi-tentativi-questo-indirizzo-riprova"), StatusCode::TOO_MANY_REQUESTS);
    }
    if let Err(e) = st.captcha.controlla(&st.server.captcha, "password", &f.captcha, &ip, Default::default()).await {
        let msg = if e == crate::captcha::Errore::Esterno {
            cs_i18n::tr!("web-verifica-anti-robot-non-riuscita")
        } else {
            cs_i18n::tr!("web-verifica-automatica-non-riuscita-riprova")
        };
        return again(&msg, StatusCode::BAD_REQUEST);
    }
    let u2 = Arc::clone(&users);
    let login = f.login.trim().to_owned();
    if let Some((user, token)) = blocking(move || u2.forgot_password(&login)).await? {
        mail::password(&users, &mail::base_url(&st, &headers), &user, &token);
    }
    render(message(
        &cs_i18n::tr!("web-controlla-posta"),
        cs_i18n::tr!("web-se-c-account-quei-dati"),
        Some((&cs_i18n::tr!("web-torna-all-accesso"), "/login")),
    ))
}

// --- amministratori -----------------------------------------------------------------------

/// Errors with 403 unless `actor` is an administrator.
///
/// Returns `Ok(())` when `actor.admin` is set, otherwise an [`ApiError`] with status 403
/// and the "administrator required" message.
fn require_admin(actor: &Actor) -> Result<(), ApiError> {
    if actor.admin {
        Ok(())
    } else {
        Err(ApiError::new(StatusCode::FORBIDDEN, "forbidden", cs_i18n::tr!("web-serve-amministratore")))
    }
}

/// The registration settings as JSON for the administrator panel.
#[derive(Serialize)]
struct Settings {
    /// The chosen mode (or the one fixed in the file).
    modalita: Mode,
    /// The mode that really applies (without mail: invitation).
    effettiva: Mode,
    /// Whether the mode is fixed in the server file (not changeable from here).
    bloccata: bool,
    /// Whether the server sends mail.
    mail: bool,
    /// The configured URL of the terms of service, if any.
    termini: Option<String>,
    /// The configured URL of the privacy policy, if any.
    privacy: Option<String>,
    /// The clauses to approve, joined with commas.
    clausole: String,
    /// The domains allowed to register (empty: any).
    domini: Vec<String>,
    /// How many registrations wait for approval.
    da_approvare: usize,
}

/// `GET /api/server/iscrizioni`: the registration settings, for administrators.
///
/// Requires an administrator ([`require_admin`]); a `404` when accounts are not enabled.
async fn settings(State(st): State<AppState>, Extension(actor): Extension<Actor>) -> Result<Json<Settings>, ApiError> {
    require_admin(&actor)?;
    let users = users(&st)?;
    Ok(Json(Settings {
        modalita: st.server.mode_locked.unwrap_or_else(|| users.mode()),
        effettiva: effective_mode(&st, &users),
        bloccata: st.server.mode_locked.is_some(),
        mail: st.server.mail,
        termini: st.server.termini.clone(),
        privacy: st.server.privacy.clone(),
        clausole: clausole(&st),
        domini: st.server.domini.clone(),
        da_approvare: users.pending_approval().len(),
    }))
}

/// The body of `PUT /api/server/iscrizioni`: the requested registration mode.
#[derive(Deserialize)]
struct SetSettings {
    /// The mode to switch to.
    modalita: Mode,
}

/// `PUT /api/server/iscrizioni`: changes the registration mode, for administrators.
///
/// Refuses with status 409 when the mode is locked in the config file or when an open mode
/// is requested without mail support; otherwise stores the new mode and returns the
/// updated settings.
async fn set_settings(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Json(b): Json<SetSettings>,
) -> Result<Json<Settings>, ApiError> {
    require_admin(&actor)?;
    let users = users(&st)?;
    if st.server.mode_locked.is_some() {
        return Err(ApiError::new(StatusCode::CONFLICT, "locked", cs_i18n::tr!("web-modalita-fissata-file-configurazione-server")));
    }
    if b.modalita.open() && !st.server.mail {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "no_mail",
            cs_i18n::tr!("web-senza-mail-non-ci-puo"),
        ));
    }
    users.set_mode(b.modalita, Some(actor.user))?;
    tracing::info!(modalita = b.modalita.as_str(), da = %actor.name, "modalità d'iscrizione cambiata");
    settings(State(st), Extension(actor)).await
}

/// One outgoing mail as shown to the administrators (without the body, which contains links).
#[derive(Serialize)]
struct MailView {
    /// The recipient address.
    recipient: String,
    /// The mail subject.
    subject: String,
    /// When the mail was created (Unix timestamp).
    created: u64,
    /// When it was sent, if it has been.
    sent_at: Option<u64>,
    /// How many sending attempts were made.
    attempts: u32,
    /// The last sending error, if any.
    error: Option<String>,
}

/// The most recent mails (without their bodies, which contain the links).
///
/// `GET /api/server/mail`, admin-only: the last 30 mails from the outbox, mapped to
/// [`MailView`].
async fn recent_mail(State(st): State<AppState>, Extension(actor): Extension<Actor>) -> Result<Json<Vec<MailView>>, ApiError> {
    require_admin(&actor)?;
    let users = users(&st)?;
    Ok(Json(
        users
            .recent_mail(30)
            .into_iter()
            .map(|m| MailView { recipient: m.recipient, subject: m.subject, created: m.created, sent_at: m.sent_at, attempts: m.attempts, error: m.error })
            .collect(),
    ))
}

/// Approves a pending registration and notifies the user by mail.
///
/// `POST /api/users/{id}/approva`, admin-only. Approves the user, sends the approval mail
/// and answers `204 No Content`.
async fn approve(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    require_admin(&actor)?;
    let users = users(&st)?;
    let user = users.approve(id, actor.user)?;
    mail::approvato(&users, &mail::base_url(&st, &headers), &user);
    tracing::info!(utente = %user.username, da = %actor.name, "iscrizione approvata");
    Ok(StatusCode::NO_CONTENT)
}

/// Rejects a pending registration.
///
/// `POST /api/users/{id}/rifiuta`, admin-only. Rejects the user and answers `204 No
/// Content`; no mail is sent.
async fn reject(State(st): State<AppState>, Extension(actor): Extension<Actor>, Path(id): Path<Uuid>) -> Result<StatusCode, ApiError> {
    require_admin(&actor)?;
    let user = users(&st)?.reject(id, actor.user)?;
    tracing::info!(utente = %user.username, da = %actor.name, "iscrizione rifiutata");
    Ok(StatusCode::NO_CONTENT)
}
