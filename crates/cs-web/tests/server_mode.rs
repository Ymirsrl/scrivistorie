//! The server: accounts, sessions, API keys, administration. Spaces only live in the app
//! (since 3 December 2026 the server no longer has the in-browser editor).

use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use base64::Engine as _;
use cs_web::{router, AppState, AuthConfig, Users};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

/// A server-mode test environment: a temp folder, a users store and the app state wired
/// in server mode with a sync store.
struct Env {
    /// Kept alive for the whole test.
    _dir: tempfile::TempDir,
    /// The router state to serve requests from.
    state: AppState,
    /// The users store (accounts, invites, API keys).
    users: Arc<Users>,
}

/// A server-mode test environment with users and a sync store.
///
/// Opens the users store and a sync store on the temp dir, uses the local origin
/// `:4321` for the allowed origins and builds the state with [`AppState::with_users`]
/// and [`AppState::with_sync`].
fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let auth = AuthConfig { token: None, allowed_origins: AuthConfig::local_origins(4321) };
    let users = Arc::new(Users::open(dir.path()).unwrap());
    let sync = Arc::new(cs_sync::SyncStore::open(&dir.path().join("sync"), cs_sync::Limiti::default()).unwrap());
    let state = AppState::with_workspace(None, Arc::new(auth), None, false).with_users(Arc::clone(&users)).with_sync(sync);
    Env { _dir: dir, state, users }
}

/// A request with an authentication: `cs_session=…` (cookie) or `csk_…` (API key).
///
/// Sends a JSON body when `body` is `Some`; parses the response body as JSON
/// (`Null` when it is not JSON).
async fn call(env: &Env, auth: &str, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    if auth.starts_with("csk_") {
        req = req.header(header::AUTHORIZATION, format!("Bearer {auth}"));
    } else if !auth.is_empty() {
        req = req.header(header::COOKIE, format!("cs_session={auth}"));
    }
    let body = match body {
        Some(v) => {
            req = req.header(header::CONTENT_TYPE, "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let resp = router(env.state.clone()).oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// An HTML form: status, `Location` and the cookie set.
///
/// From the fixed test address `192.0.2.1`; see [`form_from`] for other addresses.
async fn form(env: &Env, uri: &str, body: &str) -> (StatusCode, String, String) {
    form_from(env, uri, body, "192.0.2.1").await
}

/// Like `form`, but from another address (the limit on public forms counts per address).
///
/// The address is sent as the `X-Forwarded-For` header, as a real client behind the
/// local server would.
async fn form_from(env: &Env, uri: &str, body: &str, ip: &str) -> (StatusCode, String, String) {
    let req = Request::post(uri)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header("x-forwarded-for", ip)
        .body(Body::from(body.to_owned()))
        .unwrap();
    let resp = router(env.state.clone()).oneshot(req).await.unwrap();
    let get = |h| resp.headers().get(h).and_then(|v| v.to_str().ok()).unwrap_or("").to_owned();
    (resp.status(), get(header::LOCATION), get(header::SET_COOKIE))
}

/// The session id from a `Set-Cookie` value.
///
/// Takes the first cookie (`cs_session=…`) and drops its attributes.
fn session_of(cookie: &str) -> String {
    cookie.split(';').next().unwrap().trim_start_matches("cs_session=").to_owned()
}

/// Creates an account from the invitation page; returns the session.
///
/// Issues an invite (`admin` sets the admin flag) and fills the invitation form with a
/// fixed password; asserts the redirect and returns the session id.
async fn sign_up(env: &Env, admin: bool, username: &str) -> String {
    let token = env.users.create_invite(None, admin).unwrap();
    let (status, location, cookie) =
        form(env, &format!("/invito/{token}"), &format!("username={username}&name=&password=neve+sul+rifugio&password2=neve+sul+rifugio")).await;
    assert_eq!(status, StatusCode::SEE_OTHER, "{username}");
    assert_eq!(location, "/");
    session_of(&cookie)
}

/// Sul server non c'è l'editor: le pagine caricano `account.js`, e i file e le route dell'app
/// rispondono 404 anche a chi è entrato (docs/utenti.md, «Il server compilato senza l'app»).
#[tokio::test]
async fn il_server_non_ha_l_editor() {
    let e = env();
    let anna = sign_up(&e, true, "anna").await;
    let get = |uri: &'static str| {
        let (st, cookie) = (e.state.clone(), format!("cs_session={anna}"));
        async move {
            let r = router(st).oneshot(Request::get(uri).header(header::COOKIE, cookie).body(Body::empty()).unwrap()).await.unwrap();
            let status = r.status();
            let b = http_body_util::BodyExt::collect(r.into_body()).await.unwrap().to_bytes();
            (status, String::from_utf8_lossy(&b).into_owned())
        }
    };
    for pagina in ["/", "/profilo"] {
        let (s, html) = get(pagina).await;
        assert_eq!(s, StatusCode::OK, "{pagina}");
        assert!(html.contains("/static/account.js"), "{pagina}");
        assert!(!html.contains("app.js") && !html.contains("htmx"), "{pagina}");
    }
    let (s, js) = get("/static/account.js").await;
    assert_eq!(s, StatusCode::OK);
    assert!(!js.to_lowercase().contains("prosemirror"), "l'editor è finito nel pacchetto dell'account");
    for uri in ["/static/app.js", "/static/htmx.min.js", "/api/spaces", "/api/schema", "/api/ws", "/setup"] {
        assert_eq!(get(uri).await.0, StatusCode::NOT_FOUND, "{uri}");
    }
}

/// Logged-out behaviour (redirects and 401s), login with a safe `next`, and logout.
#[tokio::test]
async fn accesso_e_pagine_pubbliche() {
    let e = env();
    // Senza accesso: le pagine portano al login, le API rispondono 401.
    let resp = router(e.state.clone())
        .oneshot(Request::get("/profilo").header(header::ACCEPT, "text/html").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    assert_eq!(resp.headers()[header::LOCATION], "/login?next=/profilo");
    assert_eq!(call(&e, "", "GET", "/api/account", None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(call(&e, "", "GET", "/api/version", None).await.0, StatusCode::OK);
    let resp = router(e.state.clone()).oneshot(Request::get("/login").body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    // Invito: le password devono coincidere.
    let token = e.users.create_invite(None, true).unwrap();
    let (status, ..) = form(&e, &format!("/invito/{token}"), "username=anna&password=neve+sul+rifugio&password2=altra").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let anna = sign_up(&e, true, "anna").await;
    let (status, me) = call(&e, &anna, "GET", "/api/me", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!((me["mode"].as_str(), me["admin"].as_bool()), (Some("server"), Some(true)));
    // Accesso con nome e password; un "next" verso un altro sito non si segue.
    let (status, location, cookie) = form(&e, "/login", "username=anna&password=neve+sul+rifugio&next=//altro.example").await;
    assert_eq!((status, location.as_str()), (StatusCode::SEE_OTHER, "/"));
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Lax"));
    let (status, ..) = form(&e, "/login", "username=anna&password=sbagliata").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // Uscita.
    let req = Request::post("/logout").header(header::COOKIE, format!("cs_session={anna}")).body(Body::empty()).unwrap();
    router(e.state.clone()).oneshot(req).await.unwrap();
    assert_eq!(call(&e, &anna, "GET", "/api/me", None).await.0, StatusCode::UNAUTHORIZED);
}

/// API keys exist only via the app link; admins manage users and disabling an account kills
/// both its session and its key.
#[tokio::test]
async fn chiavi_amministrazione_e_disattivazione() {
    let e = env();
    let anna = sign_up(&e, true, "anna").await;
    let bruno = sign_up(&e, false, "bruno").await;
    // Le chiavi nascono dal collegamento dell'app (`/collega`); dal profilo non se ne creano.
    assert_eq!(call(&e, &bruno, "POST", "/api/account/keys", Some(json!({"name": "sync"}))).await.0, StatusCode::NOT_FOUND);
    let bruno_id = e.users.find("bruno").unwrap().id;
    let (_, secret) = e.users.create_api_key(bruno_id, "sync").unwrap();
    assert_eq!(call(&e, &secret, "GET", "/api/sync/stato", None).await.0, StatusCode::OK);
    let (_, acc) = call(&e, &bruno, "GET", "/api/account", None).await;
    assert_eq!(acc["keys"].as_array().unwrap().len(), 1);
    assert!(acc["keys"][0].get("hash").is_none(), "l'hash non esce");
    // Solo gli amministratori gestiscono gli utenti e spengono il server.
    assert_eq!(call(&e, &bruno, "GET", "/api/users", None).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&e, &bruno, "POST", "/api/shutdown", None).await.0, StatusCode::FORBIDDEN);
    let (status, users) = call(&e, &anna, "GET", "/api/users", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(users["users"].as_array().unwrap().len(), 2);
    // Bruno disattivato: sessione e chiave non valgono più.
    call(&e, &anna, "POST", &format!("/api/users/{bruno_id}"), Some(json!({"disabled": true}))).await;
    assert_eq!(call(&e, &bruno, "GET", "/api/me", None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(call(&e, &secret, "GET", "/api/me", None).await.0, StatusCode::UNAUTHORIZED);
}

/// The per-person sync quota: only the administrator chooses it, it applies to the app
/// (`/api/sync/stato`), and empty returns the server's one (3 December 2026).
#[tokio::test]
async fn quota_per_persona_dall_amministratore() {
    let e = env();
    let anna = sign_up(&e, true, "anna").await;
    let bruno = sign_up(&e, false, "bruno").await;
    let bruno_id = e.users.find("bruno").unwrap().id;
    let (_, secret) = e.users.create_api_key(bruno_id, "sync").unwrap();
    const GB: u64 = 1024 * 1024 * 1024;
    let (_, users) = call(&e, &anna, "GET", "/api/users", None).await;
    assert_eq!(users["quota_server"], json!(GB));
    let row = users["users"].as_array().unwrap().iter().find(|u| u["username"] == "bruno").unwrap().clone();
    assert_eq!((row["quota"]["quota"].as_u64(), row["quota"]["personale"].is_null()), (Some(GB), true));
    // Bruno non sceglie la sua quota.
    let uri = format!("/api/users/{bruno_id}/quota");
    assert_eq!(call(&e, &bruno, "POST", &uri, Some(json!({"mb": 0}))).await.0, StatusCode::FORBIDDEN);
    // Anna gliela dà: 5 MB, e l'app di Bruno la vede.
    let (s, q) = call(&e, &anna, "POST", &uri, Some(json!({"mb": 5}))).await;
    assert_eq!((s, q["quota"].as_u64(), q["personale"].as_u64()), (StatusCode::OK, Some(5 << 20), Some(5 << 20)));
    let (_, stato) = call(&e, &secret, "GET", "/api/sync/stato", None).await;
    assert_eq!(stato["quota"].as_u64(), Some(5 << 20));
    let (_, a) = call(&e, &anna, "GET", "/api/sync/stato", None).await;
    assert_eq!(a["quota"].as_u64(), Some(GB), "Anna resta con quella del server");
    // Valori assurdi no; vuota torna quella del server.
    assert_eq!(call(&e, &anna, "POST", &uri, Some(json!({"mb": u64::MAX}))).await.0, StatusCode::BAD_REQUEST);
    assert!(call(&e, &anna, "POST", &uri, Some(json!({"mb": -1}))).await.0.is_client_error());
    let (_, q) = call(&e, &anna, "POST", &uri, Some(json!({"mb": null}))).await;
    assert_eq!((q["quota"].as_u64(), q["personale"].is_null()), (Some(GB), true));
    // Un account che non c'è.
    let nessuno = format!("/api/users/{}/quota", uuid::Uuid::now_v7());
    assert_eq!(call(&e, &anna, "POST", &nessuno, Some(json!({"mb": 1}))).await.0, StatusCode::NOT_FOUND);
}

/// Registrations (phase 10.2): the mode is the administrator's choice, but without mail it
/// doesn't open and, if the file fixes it, it isn't changed; with open registration the form
/// queues the confirmation mail, and the confirmation goes through a button (POST), not the
/// link alone.
#[tokio::test]
async fn modalita_d_iscrizione() {
    let mut e = env();
    let admin = sign_up(&e, true, "anna").await;
    let bruno = sign_up(&e, false, "bruno").await;
    let (s, _) = call(&e, &bruno, "GET", "/api/server/iscrizioni", None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = call(&e, &admin, "GET", "/api/server/iscrizioni", None).await;
    assert_eq!((s, v["modalita"].as_str(), v["mail"].as_bool()), (StatusCode::OK, Some("invito"), Some(false)));
    // Senza mail non ci si iscrive.
    let (s, v) = call(&e, &admin, "PUT", "/api/server/iscrizioni", Some(json!({ "modalita": "libera" }))).await;
    assert_eq!((s, v["error"].as_str()), (StatusCode::CONFLICT, Some("no_mail")));
    let (s, ..) = form(&e, "/iscrizione", "email=x%40esempio.it").await;
    assert_eq!(s, StatusCode::OK, "pagina «solo su invito»");
    assert!(e.users.list().iter().all(|u| u.username != "x"));

    // Con la mail: si sceglie, e il modulo funziona.
    e.state = e.state.clone().with_server_options(cs_web::ServerOptions {
        mail: true,
        url: Some("https://storie.esempio.it".into()),
        termini: Some("https://storie.esempio.it/termini".into()),
        pagine: Some(e._dir.path().join("pagine")),
        clausole: vec!["Limitazione di responsabilità".into(), "Deroga al foro competente".into()],
        ..Default::default()
    });
    let (s, v) = call(&e, &admin, "PUT", "/api/server/iscrizioni", Some(json!({ "modalita": "libera" }))).await;
    assert_eq!((s, v["effettiva"].as_str()), (StatusCode::OK, Some("libera")));
    let issued = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() - 5;
    let body = format!("email=Carla%40esempio.it&username=carla&password=una+baita+in+quota&password2=una+baita+in+quota&mail_servizio=1&issued={issued}");
    // La privacy la serve il server, dal file; i termini sono altrove.
    const PRIVACY: &str = "# Privacy Policy\n\nI dati restano qui.\n";
    std::fs::create_dir_all(e._dir.path().join("pagine")).unwrap();
    std::fs::write(e._dir.path().join("pagine/privacy.md"), PRIVACY).unwrap();
    let page = |p: &'static str| {
        let st = e.state.clone();
        async move {
            let r = router(st).oneshot(Request::get(p).body(Body::empty()).unwrap()).await.unwrap();
            let status = r.status();
            let b = http_body_util::BodyExt::collect(r.into_body()).await.unwrap().to_bytes();
            (status, String::from_utf8_lossy(&b).into_owned())
        }
    };
    let (s, html) = page("/pagina/privacy").await;
    assert!(s == StatusCode::OK && html.contains("<h1>Privacy Policy</h1>"), "{s} {html}");
    let (s, _) = page("/pagina/termini").await;
    assert_eq!(s, StatusCode::SEE_OTHER, "termini: all'indirizzo del file");
    let (_, html) = page("/iscrizione").await;
    assert!(html.contains("approvo specificamente le clausole relative a: Limitazione di responsabilità, Deroga al foro competente."));
    assert!(html.contains(r#"href="/pagina/privacy""#));
    // Ogni consenso obbligatorio va dato a parte.
    for missing in ["", "&accetto=1", "&clausole=1"] {
        let (s, ..) = form_from(&e, "/iscrizione", &format!("{body}{missing}"), "198.51.100.7").await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "manca un consenso: {missing}");
    }
    assert!(e.users.find("carla").is_none());
    let (s, ..) = form(&e, "/iscrizione", &format!("{body}&accetto=1&clausole=1")).await;
    assert_eq!(s, StatusCode::OK);
    let carla = e.users.find("carla").unwrap();
    let kinds: Vec<_> = e.users.consents(carla.id).into_iter().map(|(k, v, _)| (k, v)).collect();
    assert_eq!(
        kinds,
        vec![
            ("termini".into(), Some("https://storie.esempio.it/termini".into())),
            ("privacy".into(), Some(format!("/pagina/privacy?v={}", &blake3::hash(PRIVACY.as_bytes()).to_hex()[..12]))),
            ("clausole".into(), Some("Limitazione di responsabilità, Deroga al foro competente".into())),
            ("mail_servizio".into(), None),
            ("mail_commerciali".into(), Some("no".into())),
        ]
    );
    assert!(!e.users.consent_given(carla.id, "mail_commerciali"));
    assert_eq!(carla.status, cs_users::Status::InAttesa);
    let mail = e.users.due_mail(10).into_iter().find(|m| m.recipient == "carla@esempio.it").unwrap();
    let link = mail.body.split_whitespace().find(|w| w.starts_with("https://storie.esempio.it/conferma/")).unwrap().to_owned();
    let path = link.trim_start_matches("https://storie.esempio.it");
    // Il link aperto (GET) mostra il pulsante e non conferma; il POST sì, ed entra.
    let resp = router(e.state.clone()).oneshot(Request::get(path).body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(e.users.find("carla").unwrap().status, cs_users::Status::InAttesa);
    let (s, location, cookie) = form(&e, path, "").await;
    assert_eq!((s, location.as_str()), (StatusCode::SEE_OTHER, "/"));
    assert!(cookie.starts_with("cs_session="));
    assert_eq!(e.users.find("carla").unwrap().status, cs_users::Status::Attivo);
    // Le comunicazioni commerciali si danno e si revocano dal proprio account.
    let carla = e.users.find("carla").unwrap();
    let carla_actor = carla.id;
    e.users.record_consent(carla_actor, &cs_users::iscrizione::Consent { kind: "mail_commerciali".into(), version: Some("sì".into()) }, None).unwrap();
    assert!(e.users.consent_given(carla_actor, "mail_commerciali"));
    e.users.record_consent(carla_actor, &cs_users::iscrizione::Consent { kind: "mail_commerciali".into(), version: Some("no".into()) }, None).unwrap();
    assert!(!e.users.consent_given(carla_actor, "mail_commerciali"));
    // Il campo trappola: nessun account, risposta uguale.
    let (s, ..) = form(&e, "/iscrizione", &format!("email=bot%40esempio.it&username=bot&password=una+baita+in+quota&password2=una+baita+in+quota&mail_servizio=1&sito=x&issued={issued}")).await;
    assert_eq!(s, StatusCode::OK);
    assert!(e.users.find("bot").is_none());

    // Fissata nel file: non si cambia da qui.
    e.state = e.state.clone().with_server_options(cs_web::ServerOptions {
        mail: true,
        mode_locked: Some(cs_users::iscrizione::Mode::Approvazione),
        ..Default::default()
    });
    let (s, v) = call(&e, &admin, "PUT", "/api/server/iscrizioni", Some(json!({ "modalita": "invito" }))).await;
    assert_eq!((s, v["error"].as_str()), (StatusCode::CONFLICT, Some("locked")));
    let (_, v) = call(&e, &admin, "GET", "/api/server/iscrizioni", None).await;
    assert_eq!((v["modalita"].as_str(), v["bloccata"].as_bool()), (Some("approvazione"), Some(true)));
}

/// In the browser there is only the account (3 December 2026): spaces, editor, schema, trash
/// and WebSocket no longer exist, not even for the administrator.
#[tokio::test]
async fn nel_browser_solo_l_account() {
    let e = env();
    let anna = sign_up(&e, true, "anna").await;
    // L'account sì.
    for uri in ["/api/me", "/api/account", "/api/account/sessioni", "/api/users", "/api/server/iscrizioni", "/api/version"] {
        assert_eq!(call(&e, &anna, "GET", uri, None).await.0, StatusCode::OK, "{uri}");
    }
    // I contenuti no.
    for (m, uri) in [
        ("GET", "/api/spaces"),
        ("POST", "/api/spaces"),
        ("GET", "/api/schema"),
        ("GET", "/api/trash"),
        ("GET", "/ui/spaces"),
        ("GET", "/api/ws"),
        ("GET", "/api/people"),
        ("GET", "/api/spell/dictionaries"),
    ] {
        let (s, _) = call(&e, &anna, m, uri, Some(json!({ "name": "x" }))).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{m} {uri}");
    }
    // La pagina iniziale dice come collegare l'app; il profilo c'è.
    let page = |uri: &'static str| {
        let st = e.state.clone();
        let anna = anna.clone();
        async move {
            let r = router(st).oneshot(Request::get(uri).header(header::COOKIE, format!("cs_session={anna}")).body(Body::empty()).unwrap()).await.unwrap();
            let status = r.status();
            (status, String::from_utf8_lossy(&r.into_body().collect().await.unwrap().to_bytes()).into_owned())
        }
    };
    let (s, html) = page("/").await;
    assert!(s == StatusCode::OK && html.contains("app Scrivistorie") && !html.contains("Nuovo spazio"), "{html}");
    assert_eq!(page("/profilo").await.0, StatusCode::OK);
    assert_eq!(page("/s/0193").await.0, StatusCode::NOT_FOUND);
    assert_eq!(page("/app").await.0, StatusCode::NOT_FOUND);
}

/// An encrypted `space.json` as the app sends it (the server only sees envelopes).
///
/// Builds a format-2 space file whose `name`, `owner` and ciphering fields are
/// envelopes of random bytes — the content the server must never read.
fn space_json(spazio: uuid::Uuid) -> Vec<u8> {
    let b64 = |n: usize| base64::engine::general_purpose::STANDARD.encode(vec![7u8; n]);
    let busta = || json!({ "n": b64(24), "c": b64(40) });
    serde_json::to_vec(&json!({
        "format": 2, "id": spazio, "name": "", "owner": uuid::Uuid::nil(),
        "cifratura": {
            "formato": 1, "alg": "xchacha20poly1305",
            "slot": [{ "tipo": "portachiavi", "portachiavi": uuid::Uuid::now_v7(), "busta": busta() }],
            "nome": busta(),
        }
    }))
    .unwrap()
}

/// An HTTP request to a public page from the given IP; returns status, body and location.
async fn html_from(env: &Env, method: &str, uri: &str, body: &str, ip: &str) -> (StatusCode, String, String) {
    let mut req = Request::builder().method(method).uri(uri).header("x-forwarded-for", ip);
    if method == "POST" {
        req = req.header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    }
    let resp = router(env.state.clone()).oneshot(req.body(Body::from(body.to_owned())).unwrap()).await.unwrap();
    let status = resp.status();
    let location = resp.headers().get(header::LOCATION).and_then(|v| v.to_str().ok()).unwrap_or("").to_owned();
    let b = resp.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&b).into_owned(), location)
}

/// The challenge in the page (`data-captcha`), solved as the browser does: the `captcha=…` field.
///
/// Parses the JSON-encoded challenge attribute, solves it with
/// [`cs_web::captcha::risolvi`] and returns the form field plus the challenge's
/// difficulty number.
fn solve_in(html: &str) -> (String, u64) {
    let start = html.find("data-captcha=\"").expect("la pagina ha la verifica") + "data-captcha=\"".len();
    let raw = &html[start..start + html[start..].find('"').unwrap()];
    let json = raw.replace("&quot;", "\"").replace("&#34;", "\"").replace("&#x22;", "\"").replace("&amp;", "&").replace("&#38;", "&").replace("&#x26;", "&");
    let sfida: cs_web::captcha::Sfida = serde_json::from_str(&json).unwrap_or_else(|e| panic!("{e}: {json}"));
    let field = cs_web::captcha::risolvi(&sfida);
    (format!("captcha={}", url_encode(&field)), sfida.maxnumber)
}

/// Percent-encodes a string for a form body.
///
/// Everything that is not ASCII alphanumeric becomes `%HH`.
fn url_encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// The proof of work on public forms (`docs/utenti.md`, «Captcha»): without a solution or with
/// an already-used one you don't pass; login errors stop the address that errs, not the account
/// for everyone; an account under attack asks for a longer check; a registration sent too early
/// pretends to succeed; the forgotten password wants the check.
#[tokio::test]
async fn captcha_sui_moduli_pubblici() {
    let mut e = env();
    let admin = sign_up(&e, true, "anna").await;
    e.state = e.state.clone().with_server_options(cs_web::ServerOptions {
        mail: true,
        url: Some("https://storie.esempio.it".into()),
        termini: Some("https://storie.esempio.it/termini".into()),
        privacy: Some("https://storie.esempio.it/privacy".into()),
        captcha: cs_web::captcha::CaptchaOptions { attivo: true, difficolta: 2000, esterno: None },
        ..Default::default()
    });
    let pw = "username=anna&password=neve+sul+rifugio";

    // Accesso: la pagina porta la sfida e lo script.
    let (s, html, _) = html_from(&e, "GET", "/login", "", "203.0.113.1").await;
    assert_eq!(s, StatusCode::OK);
    assert!(html.contains("/static/captcha.js") && html.contains(r#"name="captcha""#));
    let (field, max) = solve_in(&html);
    assert_eq!(max, 2000);
    let (s, html2, _) = html_from(&e, "POST", "/login", pw, "203.0.113.1").await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "senza verifica");
    assert!(html2.contains("verifica automatica non è riuscita"));
    let (s, _, loc) = html_from(&e, "POST", "/login", &format!("{pw}&{field}"), "203.0.113.1").await;
    assert_eq!((s, loc.as_str()), (StatusCode::SEE_OTHER, "/"));
    let (s, ..) = html_from(&e, "POST", "/login", &format!("{pw}&{field}"), "203.0.113.1").await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "una sfida vale una volta");

    // Cinque errori dallo stesso indirizzo: quell'indirizzo si ferma per quell'account…
    let login_from = |ip: &'static str, password: &'static str| {
        let e = &e;
        async move {
            let (_, html, _) = html_from(e, "GET", "/login", "", ip).await;
            let (field, _) = solve_in(&html);
            html_from(e, "POST", "/login", &format!("username=anna&password={password}&{field}"), ip).await
        }
    };
    for _ in 0..5 {
        assert_eq!(login_from("203.0.113.9", "sbagliata").await.0, StatusCode::UNAUTHORIZED);
    }
    let (s, html, _) = login_from("203.0.113.9", "neve+sul+rifugio").await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "anche con la password giusta, da lì");
    assert!(html.contains("Troppi tentativi sbagliati"));
    // … ma l'account non è chiuso per tutti.
    assert_eq!(login_from("203.0.113.10", "neve+sul+rifugio").await.0, StatusCode::SEE_OTHER);

    // Altri errori da altri indirizzi: l'account è «sotto attacco» e serve la verifica lunga.
    for ip in ["198.51.100.1", "198.51.100.2", "198.51.100.3", "198.51.100.4", "198.51.100.5"] {
        assert_eq!(login_from(ip, "sbagliata").await.0, StatusCode::UNAUTHORIZED);
    }
    let (s, html, _) = login_from("198.51.100.6", "neve+sul+rifugio").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(html.contains("serve una verifica automatica più lunga"), "{html}");
    let (field, max) = solve_in(&html);
    assert!(max >= 2000 * 16, "la pagina porta la sfida lunga: {max}");
    let (s, ..) = html_from(&e, "POST", "/login", &format!("{pw}&{field}"), "198.51.100.6").await;
    assert_eq!(s, StatusCode::SEE_OTHER, "con la verifica lunga si entra");

    // Iscrizione: spedita subito, finge di riuscire ma non crea niente; dopo 2 secondi va.
    call(&e, &admin, "PUT", "/api/server/iscrizioni", Some(json!({ "modalita": "libera" }))).await;
    let reg = "email=dora%40esempio.it&username=dora&password=una+baita+in+quota&password2=una+baita+in+quota&accetto=1&clausole=1&mail_servizio=1";
    let (_, html, _) = html_from(&e, "GET", "/iscrizione", "", "192.0.2.50").await;
    assert!(!html.contains(r#"name="issued""#), "l'ora è nella sfida firmata");
    let (field, _) = solve_in(&html);
    let (s, html, _) = html_from(&e, "POST", "/iscrizione", &format!("{reg}&{field}"), "192.0.2.50").await;
    assert!(s == StatusCode::OK && html.contains("Controlla la posta"));
    assert!(e.users.list().iter().all(|u| u.username != "dora"), "troppo presto: è un programma");
    let (_, html, _) = html_from(&e, "GET", "/iscrizione", "", "192.0.2.51").await;
    let (field, _) = solve_in(&html);
    tokio::time::sleep(std::time::Duration::from_millis(2100)).await;
    let (s, html, _) = html_from(&e, "POST", "/iscrizione", &format!("{reg}&{field}"), "192.0.2.51").await;
    assert!(s == StatusCode::OK && html.contains("Controlla la posta"), "{s}");
    assert!(e.users.list().iter().any(|u| u.username == "dora"));
    // La pagina «controlla la posta» ha la verifica per rimandare la mail.
    let (field, _) = solve_in(&html);
    let (s, ..) = html_from(&e, "POST", "/conferma-di-nuovo", "email=dora%40esempio.it", "192.0.2.51").await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "rimandare senza verifica");
    let (s, html, _) = html_from(&e, "POST", "/conferma-di-nuovo", &format!("email=dora%40esempio.it&{field}"), "192.0.2.51").await;
    assert!(s == StatusCode::OK && html.contains("ti abbiamo mandato un link nuovo"), "{s}");

    // Password dimenticata.
    let (_, html, _) = html_from(&e, "GET", "/password-dimenticata", "", "192.0.2.60").await;
    let (field, _) = solve_in(&html);
    let (s, ..) = html_from(&e, "POST", "/password-dimenticata", "login=anna", "192.0.2.60").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, html, _) = html_from(&e, "POST", "/password-dimenticata", &format!("login=anna&{field}"), "192.0.2.60").await;
    assert!(s == StatusCode::OK && html.contains("Controlla la posta"), "{s}");
    // Una sfida dell'accesso non vale per un altro modulo.
    let (_, html, _) = html_from(&e, "GET", "/login", "", "192.0.2.61").await;
    let (field, _) = solve_in(&html);
    let (s, ..) = html_from(&e, "POST", "/password-dimenticata", &format!("login=anna&{field}"), "192.0.2.61").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

/// The administrator deletes an account (even a disabled one) with all its data: username and
/// mail become free again, queued mail for that address disappears; one's own cannot.
#[tokio::test]
async fn l_amministratore_elimina_un_account() {
    let e = env();
    let admin = sign_up(&e, true, "anna").await;
    let bruno_session = sign_up(&e, false, "bruno").await;
    let bruno = e.users.find_login("bruno").unwrap();
    e.users.set_email(bruno.id, "bruno@example.org").unwrap();
    e.users.enqueue_mail("bruno@example.org", "vecchia", "una mail di prima").unwrap();
    // Uno spazio di Bruno sul server di sincronizzazione.
    let sync = e.state.sync.clone().unwrap();
    let spazio = uuid::Uuid::now_v7();
    sync.crea_spazio(bruno.id, spazio).unwrap();
    sync.scrivi(bruno.id, spazio, "space.json", 0, Some(&space_json(spazio))).unwrap();

    // Non lo fa chi non è amministratore, né su se stessi.
    let anna = e.users.find_login("anna").unwrap();
    let (s, _) = call(&e, &bruno_session, "POST", &format!("/api/users/{}/elimina", anna.id), None).await;
    assert_ne!(s, StatusCode::OK);
    e.users.set_disabled(bruno.id, true, None).unwrap();
    let (s, v) = call(&e, &admin, "POST", &format!("/api/users/{}/elimina", anna.id), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    let (_, list) = call(&e, &admin, "GET", "/api/users", None).await;
    assert_eq!(list["me"], json!(anna.id));

    let (s, v) = call(&e, &admin, "POST", &format!("/api/users/{}/elimina", bruno.id), None).await;
    assert_eq!((s, &v["spazi"]), (StatusCode::OK, &json!(1)), "{v}");
    assert!(e.users.get(bruno.id).is_none());
    assert!(sync.stato(bruno.id).unwrap().spazi.is_empty(), "lo spazio di Bruno è tolto");
    assert!(e.users.find_login("bruno").is_none() && e.users.find_login("bruno@example.org").is_none());
    assert!(
        !e.users.recent_mail(50).iter().any(|m| m.recipient == "bruno@example.org" && m.subject == "vecchia"),
        "le mail di prima per quell'indirizzo non restano"
    );
    // Da capo: stesso nome utente, stessa mail.
    sign_up(&e, false, "bruno").await;
    let nuovo = e.users.find_login("bruno").unwrap();
    assert_ne!(nuovo.id, bruno.id);
    e.users.set_email(nuovo.id, "bruno@example.org").unwrap();
}

/// Extra session defenses (verification of the 30 November 2026 fixes, 3.4): a request that
/// changes something, started from another site, is refused even without `Origin`, and with a
/// public `https` address the cookie is always `Secure`.
#[tokio::test]
async fn richieste_da_altri_siti_e_cookie_sicuro() {
    let mut e = env();
    let anna = sign_up(&e, true, "anna").await;
    let name = |site: &'static str| {
        let req = Request::post("/api/account/name")
            .header(header::COOKIE, format!("cs_session={anna}"))
            .header(header::CONTENT_TYPE, "application/json")
            .header("sec-fetch-site", site)
            .body(Body::from(json!({ "name": "Anna" }).to_string()))
            .unwrap();
        router(e.state.clone()).oneshot(req)
    };
    assert_eq!(name("cross-site").await.unwrap().status(), StatusCode::FORBIDDEN);
    assert!(name("same-origin").await.unwrap().status().is_success());
    // Senza X-Forwarded-Proto il cookie non è `Secure`; con `--url https://…` sì.
    let (_, _, cookie) = form(&e, "/login", "username=anna&password=neve+sul+rifugio").await;
    assert!(!cookie.contains("Secure"), "{cookie}");
    e.state = e.state.clone().with_server_options(cs_web::ServerOptions { url: Some("https://storie.esempio.it".into()), ..Default::default() });
    let (_, _, cookie) = form(&e, "/login", "username=anna&password=neve+sul+rifugio").await;
    assert!(cookie.contains("Secure"), "{cookie}");
}

/// The mail (needed to recover the password) changes only with the account password: whoever
/// stole a session cannot change it (verification of the 30 November 2026 fixes, 3.5).
#[tokio::test]
async fn cambiare_la_mail_vuole_la_password() {
    let e = env();
    let anna = sign_up(&e, true, "anna").await;
    let (st, _) = call(&e, &anna, "POST", "/api/account/email", Some(json!({ "email": "anna@esempio.it" }))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "senza password");
    let (st, _) = call(&e, &anna, "POST", "/api/account/email", Some(json!({ "email": "anna@esempio.it", "password": "sbagliata" }))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "password sbagliata");
    assert_eq!(e.users.find("anna").unwrap().email, None);
    let (st, v) = call(&e, &anna, "POST", "/api/account/email", Some(json!({ "email": "anna@esempio.it", "password": "neve sul rifugio" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(e.users.find("anna").unwrap().email.as_deref(), Some("anna@esempio.it"));
}

/// Behind Traefik in a container (3 December 2026): the connection arrives from the Docker
/// network, not loopback. With the proxy network among the trusted ones the «forgotten
/// password» limit counts per person; an address the browser writes itself to the left of the
/// header doesn't bypass it; without trusted proxies the header doesn't count.
#[tokio::test]
async fn indirizzo_vero_dietro_un_proxy_fidato() {
    use axum::extract::connect_info::MockConnectInfo;
    let traefik: std::net::SocketAddr = "10.0.1.176:41234".parse().unwrap();
    /// Sends a «forgotten password» request from the given peer with an `X-Forwarded-For`
    /// header and returns the status.
    async fn manda(e: &Env, peer: std::net::SocketAddr, xff: &str) -> StatusCode {
        let req = Request::post("/password-dimenticata")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header("x-forwarded-for", xff)
            .body(Body::from("login=anna"))
            .unwrap();
        router(e.state.clone()).layer(MockConnectInfo(peer)).oneshot(req).await.unwrap().status()
    }
    let opzioni = |fidati: &[&str]| cs_web::ServerOptions {
        mail: true,
        proxy_fidati: cs_web::indirizzo::proxy_fidati(fidati).unwrap(),
        ..Default::default()
    };

    let mut e = env();
    e.state = e.state.clone().with_server_options(opzioni(&["10.0.0.0/8"]));
    // Tre tentativi di fila sono ammessi (la verifica automatica li respinge, ma non è il
    // limite), il quarto no.
    for _ in 0..3 {
        assert_ne!(manda(&e, traefik, "198.51.100.7").await, StatusCode::TOO_MANY_REQUESTS);
    }
    assert_eq!(manda(&e, traefik, "198.51.100.7").await, StatusCode::TOO_MANY_REQUESTS);
    // Un indirizzo inventato a sinistra non cambia chi è.
    for finto in ["203.0.113.1", "203.0.113.2", "127.0.0.1"] {
        assert_eq!(manda(&e, traefik, &format!("{finto}, 198.51.100.7")).await, StatusCode::TOO_MANY_REQUESTS, "{finto}");
    }
    // Un'altra persona dietro lo stesso proxy non è bloccata.
    assert_ne!(manda(&e, traefik, "198.51.100.8").await, StatusCode::TOO_MANY_REQUESTS);

    // Senza la rete del proxy fra i fidati vale l'indirizzo del proxy: l'intestazione non
    // conta, e tutti finiscono nello stesso conto (il caso di prima della correzione).
    let mut e = env();
    e.state = e.state.clone().with_server_options(opzioni(&[]));
    for i in 0..3 {
        assert_ne!(manda(&e, traefik, &format!("198.51.100.{i}")).await, StatusCode::TOO_MANY_REQUESTS);
    }
    assert_eq!(manda(&e, traefik, "198.51.100.99").await, StatusCode::TOO_MANY_REQUESTS);
    // Collegato direttamente: l'intestazione di chi non è un proxy fidato non conta.
    let mut e = env();
    e.state = e.state.clone().with_server_options(opzioni(&["10.0.0.0/8"]));
    let diretto: std::net::SocketAddr = "198.51.100.50:5555".parse().unwrap();
    for i in 0..3 {
        assert_ne!(manda(&e, diretto, &format!("203.0.113.{i}")).await, StatusCode::TOO_MANY_REQUESTS);
    }
    assert_eq!(manda(&e, diretto, "203.0.113.99").await, StatusCode::TOO_MANY_REQUESTS);
}

/// La sezione «Lingue» della pagina account c'è solo per l'amministratore e mostra le lingue
/// installate; la gestione (`gestione` in `GET /api/lingue`) è solo sua.
#[tokio::test]
async fn l_amministratore_vede_le_lingue() {
    let e = env();
    let admin = sign_up(&e, true, "anna").await;
    let bruno = sign_up(&e, false, "bruno").await;
    let pagina = |sess: String| {
        let state = e.state.clone();
        async move {
            let req = Request::get("/").header(header::COOKIE, format!("cs_session={sess}")).body(Body::empty()).unwrap();
            let resp = router(state).oneshot(req).await.unwrap();
            assert_eq!(resp.status(), StatusCode::OK);
            String::from_utf8(resp.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap()
        }
    };
    let html = pagina(admin.clone()).await;
    assert!(html.contains("data-lingue-sezione"), "{html}");
    assert!(html.contains(r#"data-action="languages""#), "{html}");
    assert!(html.contains("Italiano") && html.contains("English"), "{html}");
    let html = pagina(bruno.clone()).await;
    assert!(!html.contains("data-lingue-sezione") && !html.contains(r#"data-action="languages""#), "{html}");

    let (_, v) = call(&e, &admin, "GET", "/api/lingue", None).await;
    assert_eq!(v["gestione"], true, "{v}");
    let (_, v) = call(&e, &bruno, "GET", "/api/lingue", None).await;
    assert_eq!(v["gestione"], false, "{v}");
}

/// Revisione EN 1.6: sul server un errore interno (qui del database degli account, con un
/// percorso nel messaggio) arriva al client come «errore interno» generico; il dettaglio
/// resta nel registro del server.
#[tokio::test]
async fn errore_interno_generico_sul_server() {
    let e = env();
    let admin = sign_up(&e, true, "anna").await;
    // Un guasto del database: l'inserimento di un invito fallisce con un messaggio che porta
    // un percorso del server.
    let db = rusqlite::Connection::open(e._dir.path().join(cs_users::DB_FILE)).unwrap();
    db.execute_batch(
        "CREATE TRIGGER guasto BEFORE INSERT ON tokens WHEN NEW.kind = 'invito'
         BEGIN SELECT RAISE(ABORT, '/data/segreto/system.db: disco rotto'); END;",
    )
    .unwrap();
    let (s, v) = call(&e, &admin, "POST", "/api/users/invites", Some(json!({ "admin": false }))).await;
    assert_eq!((s, v["error"].as_str()), (StatusCode::INTERNAL_SERVER_ERROR, Some("internal")), "{v}");
    assert_eq!(v["message"].as_str(), Some(cs_i18n::tr!("web-errore-interno").as_str()), "{v}");
    let corpo = v.to_string();
    assert!(!corpo.contains("/data") && !corpo.contains("disco rotto"), "{corpo}");
}

/// Revisione EN 1.6: la pagina pubblica di un testo legale non ancora pubblicato non dice il
/// percorso del file sul server, solo dove va scritto (`pagine/<nome>.md`).
#[tokio::test]
async fn pagina_legale_senza_percorso() {
    let mut e = env();
    let pagine = e._dir.path().join("pagine");
    e.state = e.state.clone().with_server_options(cs_web::ServerOptions { pagine: Some(pagine.clone()), ..Default::default() });
    let resp = router(e.state.clone()).oneshot(Request::get("/pagina/privacy").body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let html = String::from_utf8(resp.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(html.contains("<code>pagine/privacy.md</code>"), "{html}");
    assert!(!html.contains(&*pagine.to_string_lossy()), "{html}");
}

/// Revisione EN 1.6 (fix): un guasto del database mentre si conferma il collegamento di
/// un'app (`POST /collega`) non finisce nella pagina HTML con il testo di SQLite e il
/// percorso: è un 500 con il messaggio generico. Gli errori di chi conferma (codice già
/// usato) restano nella pagina, 400.
#[tokio::test]
async fn collega_guasto_del_database_generico() {
    let e = env();
    let anna = sign_up(&e, false, "anna").await;
    let manda = |codice: String| {
        let st = e.state.clone();
        let anna = anna.clone();
        async move {
            let req = Request::post("/collega")
                .header(header::COOKIE, format!("cs_session={anna}"))
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!("codice={codice}&scelta=si")))
                .unwrap();
            let resp = router(st).oneshot(req).await.unwrap();
            let status = resp.status();
            (status, String::from_utf8_lossy(&resp.into_body().collect().await.unwrap().to_bytes()).into_owned())
        }
    };
    // Un errore di chi conferma: la pagina, 400, con il suo messaggio.
    let usato = e.users.start_link("Portatile").unwrap();
    assert!(e.users.bind_link(&usato.code, &anna).unwrap());
    let (s, _) = manda(usato.code.clone()).await;
    assert_eq!(s, StatusCode::OK);
    let (s, html) = manda(usato.code.clone()).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{html}");
    assert!(html.contains("già stato usato") || html.contains("already"), "{html}");

    // Un guasto del database, con un percorso nel messaggio.
    let link = e.users.start_link("Fisso").unwrap();
    assert!(e.users.bind_link(&link.code, &anna).unwrap());
    let db = rusqlite::Connection::open(e._dir.path().join(cs_users::DB_FILE)).unwrap();
    db.execute_batch(
        "CREATE TRIGGER guasto BEFORE UPDATE OF status ON device_links
         BEGIN SELECT RAISE(ABORT, '/data/segreto/system.db: disco rotto'); END;",
    )
    .unwrap();
    let (s, corpo) = manda(link.code.clone()).await;
    assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR, "{corpo}");
    assert!(!corpo.contains("/data") && !corpo.contains("disco rotto"), "{corpo}");
    let v: Value = serde_json::from_str(&corpo).unwrap();
    assert_eq!(v["message"].as_str(), Some(cs_i18n::tr!("web-errore-interno").as_str()), "{v}");
}
