//! Who makes the request: in local mode the startup token, in server mode an account (a
//! session cookie or an API key). In both modes, the `Origin` check.

use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::Next;
#[cfg(feature = "app")]
use axum::response::Html;
use axum::response::{IntoResponse, Response};
use cs_core::Actor;

use crate::{ApiError, AppState};

/// The name of the cookie that carries the token after the first access.
pub const TOKEN_COOKIE: &str = "cs_token";

/// How requests are authenticated: in local mode the startup token expected on every request
/// (or `None` to skip the check, development only); in server mode the accounts, plus the
/// accepted browser `Origin`s in both modes.
#[derive(Debug, Clone)]
pub struct AuthConfig {
    /// The token required on every request; `None` disables the check (development only).
    pub token: Option<String>,
    /// Accepted `Origin` values, e.g. `http://127.0.0.1:4321`.
    pub allowed_origins: Vec<String>,
}

impl AuthConfig {
    /// Allowed `Origin` values for a server listening on the given port: the loopback
    /// addresses (IPv4, local name and IPv6) on that port.
    pub fn local_origins(port: u16) -> Vec<String> {
        vec![
            format!("http://127.0.0.1:{port}"),
            format!("http://localhost:{port}"),
            format!("http://[::1]:{port}"),
        ]
    }
}

/// Constant-time comparison of two strings, so the token isn't revealed one character at a
/// time through a timing side channel. Short-circuits on differing lengths.
#[cfg(feature = "app")]
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Where a token presented with the request came from.
#[cfg(feature = "app")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    /// The `Authorization: Bearer` header.
    Header,
    /// The [`TOKEN_COOKIE`] cookie.
    Cookie,
    /// The `token` query parameter.
    Query,
}

/// All the tokens presented with the request: the `Authorization: Bearer` header, cookies,
/// and the `token` query parameter (used by the WebSocket and by the first access to a
/// window).
///
/// They're all checked, not just the first: after a restart with a new token the browser
/// still sends the old cookie with the new link, and the link must win.
///
/// Returns them in presentation order (header first, then each cookie, then the query).
#[cfg(feature = "app")]
fn presented_tokens(headers: &HeaderMap, query: Option<&str>) -> Vec<(Source, String)> {
    let mut out = Vec::new();
    if let Some(v) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(t) = v.strip_prefix("Bearer ") {
            out.push((Source::Header, t.trim().to_owned()));
        }
    }
    for cookie in headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()) {
        for part in cookie.split(';') {
            if let Some(t) = part.trim().strip_prefix(&format!("{TOKEN_COOKIE}=")) {
                out.push((Source::Cookie, t.to_owned()));
            }
        }
    }
    if let Some(q) = query {
        out.extend(
            q.split('&').filter_map(|kv| kv.strip_prefix("token=")).map(|t| (Source::Query, t.to_owned())),
        );
    }
    out
}

/// The `Origin` is allowed if it's in the configured list or matches the host the request is
/// addressed to (the page talks to the server that served it, whatever name is used to reach
/// it). A page from another site has a different `Origin` than the host and stays out; the
/// token is still required.
///
/// The host comparison is case-insensitive and scheme-aware (only `http`/`https` origins can
/// match the `Host` header).
fn origin_allowed(cfg: &AuthConfig, origin: &str, headers: &HeaderMap) -> bool {
    if cfg.allowed_origins.iter().any(|o| o == origin) {
        return true;
    }
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok());
    let authority = origin.strip_prefix("http://").or_else(|| origin.strip_prefix("https://"));
    matches!((host, authority), (Some(h), Some(a)) if h.eq_ignore_ascii_case(a))
}

/// Whether the `Host` of the request is a loopback address: `localhost` or a literal loopback
/// IP (`127.0.0.1`, any `127.x.y.z`, `[::1]` in any spelling), with or without a port (any
/// port). A missing or unreadable `Host` is not.
///
/// Used when the local app runs without a token (`--no-token`, revisione EN F7): a page of
/// another site that its DNS points to `127.0.0.1` (DNS rebinding) sends its own name in
/// `Host`, and stays out. The same loopback addresses are the ones `cs-desktop` accepts for
/// `--no-token`, so the app can be reached from its own link.
///
/// Fails closed on purpose: no `Host`, a `Host` that isn't ASCII, `localhost.` (with the final
/// dot), any name other than `localhost` (DNS rebinding uses names), non-loopback addresses
/// (`0.0.0.0`), short forms that are not an IP literal (`127.1`) or an empty port are refused.
#[cfg(feature = "app")]
fn host_locale(headers: &HeaderMap) -> bool {
    let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let porta_ok = |p: &str| p.is_empty() || p.strip_prefix(':').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    // IPv6 tra parentesi quadre: «[indirizzo]» con la porta dopo la chiusura.
    if let Some(dentro) = host.strip_prefix('[') {
        let Some((ip, resto)) = dentro.split_once(']') else { return false };
        return ip.parse::<std::net::Ipv6Addr>().is_ok_and(|a| a.is_loopback()) && porta_ok(resto);
    }
    let (nome, porta) = host.find(':').map_or((host, ""), |i| host.split_at(i));
    let nome_ok = nome.eq_ignore_ascii_case("localhost") || nome.parse::<std::net::Ipv4Addr>().is_ok_and(|a| a.is_loopback());
    nome_ok && porta_ok(porta)
}

/// Whether the request asks for a page rather than JSON: the `Accept` header contains
/// `text/html`.
fn wants_html(headers: &HeaderMap) -> bool {
    headers.get(header::ACCEPT).and_then(|v| v.to_str().ok()).is_some_and(|a| a.contains("text/html"))
}

/// The HTML page shown to the browser instead of the JSON error when it arrives without a
/// valid token, in the interface's language.
#[cfg(feature = "app")]
fn unauthorized_page() -> String {
    // Il testo tradotto è solo testo: l'HTML sta qui, e il testo passa per l'escape.
    let esc = |id: &str| cs_i18n::html::escape(&cs_i18n::tr(id));
    format!(
        "<!doctype html><html lang='{lang}' dir='{dir}'><meta charset='utf-8'><title>Scrivistorie</title>\
         <body style='font-family:system-ui;max-width:36rem;margin:12vh auto;padding:0 16px;line-height:1.5'>\
         <h1 style='font-weight:600'>{title}</h1><p>{p1}</p><p>{p2}</p><p>{p3}</p></body></html>",
        lang = cs_i18n::current(),
        dir = crate::i18n::dir_attr(cs_i18n::current()),
        title = esc("web-accesso-non-autorizzato-titolo"),
        p1 = esc("web-accesso-non-autorizzato-1"),
        p2 = esc("web-accesso-non-autorizzato-2"),
        p3 = esc("web-accesso-non-autorizzato-3"),
    )
}

/// Whether the path is reachable without signing in (server mode).
///
/// The login page, invites, static files, the version endpoint, sign-up and its
/// confirmations, the recovery and legal pages, deletion-cancellation links — and the two
/// endpoints the linking app itself uses to ask for a code and wait for the key.
fn public_path(path: &str) -> bool {
    path == "/login"
        || path.starts_with("/invito/")
        || path.starts_with("/static/")
        || path == "/api/version"
        || path == "/iscrizione"
        || path.starts_with("/conferma/")
        || path == "/conferma-di-nuovo"
        || path == "/password-dimenticata"
        || path == "/pagina/termini"
        || path == "/pagina/privacy"
        || path.starts_with("/annulla-eliminazione/")
        // L'app che si collega: chiede il codice e ritira la chiave con il suo segreto.
        || path == "/api/collega/inizia"
        || path == "/api/collega/attendi"
}

/// Server mode: resolves the actor from the `Authorization: Bearer csk_…` API key, or failing
/// that from the session cookie. Returns `None` when neither yields a user.
fn server_actor(users: &cs_users::Users, headers: &HeaderMap) -> Option<Actor> {
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim);
    let user = match bearer {
        Some(key) => users.api_key_user(key),
        None => crate::accounts::session_token(headers).and_then(|t| users.session_user(&t)),
    }?;
    Some(crate::accounts::actor_of(&user))
}

/// Middleware for server mode: resolves the account from the request and inserts it in the
/// extensions; without an account, pages (HTML) are redirected to `/login?next=…` and every
/// other request refused with `401 unauthorized`. Public paths pass through, and a non-admin
/// hitting `/api/shutdown` is refused.
async fn require_account(users: &cs_users::Users, mut req: Request, next: Next) -> Response {
    let path = req.uri().path().to_owned();
    let actor = server_actor(users, req.headers());
    match actor {
        Some(actor) => {
            if path == "/api/shutdown" && !actor.admin {
                return ApiError::new(StatusCode::FORBIDDEN, "forbidden", cs_i18n::tr!("web-solo-amministratore-spegne-server"))
                    .into_response();
            }
            req.extensions_mut().insert(actor);
        }
        None if public_path(&path) => {}
        None if wants_html(req.headers()) => {
            let target = match req.uri().path_and_query().map(|p| p.as_str()) {
                Some("/") | None => "/login".to_owned(),
                Some(p) => format!("/login?next={}", encode_query(p)),
            };
            return axum::response::Redirect::to(&target).into_response();
        }
        None => {
            return ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized", cs_i18n::tr!("web-serve-accesso-sessione-scaduta-chiave"))
                .into_response()
        }
    }
    next.run(req).await
}

/// Minimal percent-encoding for a query value (the `next=` redirect target): the unreserved
/// characters plus `/` pass through, everything else becomes `%XX`.
pub(crate) fn encode_query(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Authentication middleware: checks the `Origin` against the allowed list and refuses
/// cross-site state-changing requests (extra CSRF defense beside `SameSite=Lax` and the
/// `Origin` check), then authenticates — in server mode resolving the account through
/// [`require_account`], in local mode checking every presented token (header, cookie, query)
/// against the configured one and refreshing the `HttpOnly` cookie when a valid link token
/// arrives. Injects the [`Actor`] into the request extensions before running the handler.
pub(crate) async fn require_auth(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let cfg = &state.auth;

    if let Some(origin) = req.headers().get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if !origin_allowed(cfg, origin, req.headers()) {
            tracing::warn!(%origin, "richiesta da un'origine non ammessa");
            return ApiError::new(
                StatusCode::FORBIDDEN,
                "forbidden_origin",
                cs_i18n::tr!("web-richiesta-origine-non-ammessa", origin = origin),
            )
            .into_response();
        }
    }

    // Una richiesta che cambia qualcosa, partita da un altro sito: il browser lo dice in
    // `Sec-Fetch-Site` anche quando non manda `Origin` (difesa in più contro il CSRF, oltre a
    // `SameSite=Lax` e al controllo dell'`Origin`; verifica delle correzioni del 30 novembre
    // 2026, 3.4). Le app e i programmi non lo mandano, e passano.
    let unsafe_method = !matches!(*req.method(), axum::http::Method::GET | axum::http::Method::HEAD | axum::http::Method::OPTIONS);
    let cross_site = req.headers().get("sec-fetch-site").and_then(|v| v.to_str().ok()).is_some_and(|v| v.eq_ignore_ascii_case("cross-site"));
    if unsafe_method && cross_site {
        tracing::warn!(path = %req.uri().path(), "richiesta da un altro sito rifiutata");
        return ApiError::new(StatusCode::FORBIDDEN, "forbidden_origin", cs_i18n::tr!("web-richiesta-origine-non-ammessa", origin = "cross-site")).into_response();
    }

    if let Some(users) = state.users.clone() {
        return require_account(&users, req, next).await;
    }

    #[cfg(feature = "app")]
    return require_token(&state, req, next).await;
    // Compilato senza l'app e senza account non si entra.
    #[cfg(not(feature = "app"))]
    ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized", cs_i18n::tr!("web-serve-accesso-sessione-scaduta-chiave")).into_response()
}

/// Local mode: checks every presented token (header, cookie, query) against the configured one
/// — or, without a token, the loopback `Host` — and refreshes the `HttpOnly` cookie when a valid
/// link token arrives. Injects the local [`Actor`] into the request extensions.
#[cfg(feature = "app")]
async fn require_token(state: &AppState, mut req: Request, next: Next) -> Response {
    let cfg = &state.auth;
    // Senza token (`--no-token`, solo su loopback) l'`Origin` uguale all'`Host` non basta: una
    // pagina di un altro sito ricollegata a 127.0.0.1 dal suo DNS manda il suo nome in tutti e
    // due. Passa solo un `Host` di loopback (revisione EN F7).
    if cfg.token.is_none() && !host_locale(req.headers()) {
        let host = req.headers().get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("").to_owned();
        tracing::warn!(%host, "senza token: richiesta per un host non locale rifiutata");
        return ApiError::new(StatusCode::FORBIDDEN, "forbidden_host", cs_i18n::tr!("web-host-non-locale", host = host)).into_response();
    }

    // Il token del link (`?token=`) va nel cookie se è valido e il cookie non lo ha già.
    let mut refresh_cookie = None;
    if let Some(expected) = &cfg.token {
        let presented = presented_tokens(req.headers(), req.uri().query());
        let valid: Vec<Source> =
            presented.iter().filter(|(_, t)| same(t, expected)).map(|(s, _)| *s).collect();
        if valid.is_empty() {
            if wants_html(req.headers()) {
                return (StatusCode::UNAUTHORIZED, Html(unauthorized_page())).into_response();
            }
            return ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized", cs_i18n::tr!("web-token-mancante-non-valido"))
                .into_response();
        }
        let cookie_ok = valid.contains(&Source::Cookie);
        let cookie_stale = presented.iter().any(|(s, t)| *s == Source::Cookie && !same(t, expected));
        if valid.contains(&Source::Query) && (!cookie_ok || cookie_stale) {
            refresh_cookie = Some(expected.clone());
        }
    }

    // Modalità locale: un solo utente implicito. Se l'app è collegata a un server, le
    // modifiche le firma l'account del collegamento (negli spazi condivisi si vede chi è stato).
    let actor = match state.link.person() {
        Some(p) => Actor::local().signing_as(p.id),
        None => Actor::local(),
    };
    req.extensions_mut().insert(actor);

    let mut resp = next.run(req).await;
    // Il cookie è HttpOnly: il JavaScript della pagina non vede il token e non deve portarlo.
    if let Some(t) = refresh_cookie {
        let cookie = format!("{TOKEN_COOKIE}={t}; HttpOnly; SameSite=Strict; Path=/");
        if let Ok(v) = cookie.parse() {
            resp.headers_mut().append(header::SET_COOKIE, v);
        }
    }
    resp
}

#[cfg(all(test, feature = "app"))]
mod tests {
    use super::*;

    /// La pagina 401 ha l'HTML del codice, e il testo tradotto passa per l'escape.
    #[test]
    fn la_pagina_401_e_html_del_codice_con_testi_semplici() {
        let pagina = unauthorized_page();
        assert!(pagina.starts_with("<!doctype html><html lang='it' dir='ltr'>"), "{pagina}");
        assert!(pagina.contains("<h1 style='font-weight:600'>Accesso non autorizzato</h1>"), "{pagina}");
        assert!(pagina.contains("?token=…"), "{pagina}");
        assert!(!pagina.contains("<strong>"), "{pagina}");
    }

    /// Tokens are read from header, cookie and query (all checked); origins and the
    /// constant-time compare behave as expected.
    #[test]
    fn token_da_header_cookie_e_query() {
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, "x=1; cs_token=vecchio".parse().unwrap());
        h.insert(header::AUTHORIZATION, "Bearer ghi".parse().unwrap());
        let tokens: Vec<_> =
            presented_tokens(&h, Some("a=1&token=nuovo")).into_iter().map(|(_, t)| t).collect();
        assert_eq!(tokens, vec!["ghi", "vecchio", "nuovo"]);
        let cfg = AuthConfig { token: None, allowed_origins: AuthConfig::local_origins(4321) };
        let mut h = HeaderMap::new();
        assert!(origin_allowed(&cfg, "http://localhost:4321", &h));
        h.insert(header::HOST, "mio-pc.local:4321".parse().unwrap());
        assert!(origin_allowed(&cfg, "http://mio-pc.local:4321", &h));
        assert!(!origin_allowed(&cfg, "https://sito-qualsiasi.example", &h));
        assert!(same("abc", "abc"));
        assert!(!same("abc", "abd"));
        assert!(!same("abc", "abcd"));
    }

    /// Solo i nomi di loopback, con o senza porta; non i nomi che ne cominciano uno.
    #[test]
    fn host_locale_solo_loopback() {
        let host = |h: &str| {
            let mut m = HeaderMap::new();
            m.insert(header::HOST, h.parse().unwrap());
            host_locale(&m)
        };
        for h in ["127.0.0.1", "127.0.0.1:4321", "localhost", "LocalHost:80", "[::1]", "[::1]:4321", "127.0.0.2:4321", "127.1.2.3", "[0:0:0:0:0:0:0:1]", "[0:0:0:0:0:0:0:1]:80"] {
            assert!(host(h), "{h}");
        }
        for h in ["evil.example", "127.0.0.1.evil.example", "localhost.evil.example:80", "[::1].evil", "127.0.0.1:", "localhost:x", "[::1]:", "0.0.0.0:4321", "127.0.0.2.evil", "[::2]", "[::1", "192.168.1.2", "127.1", "[::ffff:8.8.8.8]"] {
            assert!(!host(h), "{h}");
        }
        assert!(!host_locale(&HeaderMap::new()));
    }
}
