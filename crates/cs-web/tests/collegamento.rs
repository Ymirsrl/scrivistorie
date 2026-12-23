//! End-to-end tests for linking the app to the server (phase 10.7, §7 of the plan): a real
//! server on a port, two apps (two computers) that link with a code, the keyring travelling
//! between them, and the unlink.

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use cs_core::{AllowAll, Core};
use cs_sync::{Limiti, SyncStore};
use cs_web::cifratura::CryptoState;
use cs_web::collegamento::LinkState;
use cs_web::{router, AppState, AuthConfig, ExportConfig, Users};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

const TOKEN: &str = "t";
const PW: &str = "la neve sul tetto della baita";

/// A running `scrivistorie-server` test instance: the temporary data folder, the users and
/// sync store backing it, the URL of its listening port and its application state.
struct Server {
    /// Keeps the temporary data directory alive for the whole test.
    _dir: tempfile::TempDir,
    /// The users of the test server (accounts, invites, sessions, API keys).
    users: Arc<Users>,
    /// The sync store holding the keyrings, public keys and encrypted spaces.
    sync: Arc<SyncStore>,
    /// The base URL of the server, e.g. `http://127.0.0.1:xxxxx`.
    url: String,
    /// The server's application state, also used to issue direct requests.
    state: AppState,
}

/// Starts a real server (like `scrivistorie-server`) on a free localhost port: a temporary
/// data folder with a users store and a sync store, an app state built from them and an axum
/// HTTP listener spawned in the background. Returns the [`Server`] handle with its URL and
/// state.
async fn server() -> Server {
    let dir = tempfile::tempdir().unwrap();
    let auth = AuthConfig { token: None, allowed_origins: Vec::new() };
    let users = Arc::new(Users::open(dir.path()).unwrap());
    let sync = Arc::new(SyncStore::open(&dir.path().join("sync"), Limiti::default()).unwrap());
    let state = AppState::with_workspace(None, Arc::new(auth), None, false).with_users(Arc::clone(&users)).with_sync(Arc::clone(&sync));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app = router(state.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    Server { _dir: dir, users, sync, url, state }
}

/// A test app running on one "computer": its own temporary data and configuration folder,
/// and the application state built on top of it.
struct App {
    /// The app's data and configuration directory (spaces, keyring, link config).
    dir: tempfile::TempDir,
    /// The app's application state, used to issue direct requests.
    state: AppState,
}

/// Builds the local app as if running on a person's computer: its own data folder (a `Core`),
/// export models, an auth config with the test `TOKEN` and loopback origins, a keyring file
/// and a link state. The app starts unlinked to any server. `TOKEN` and `PW` are its
/// credentials.
fn app() -> App {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path().join("dati"), Box::new(AllowAll)).unwrap();
    let export = Arc::new(ExportConfig::new(dir.path().join("modelli"), false));
    let auth = AuthConfig { token: Some(TOKEN.into()), allowed_origins: AuthConfig::local_origins(4321) };
    let config = dir.path().join("config");
    let state = AppState::new(core, Arc::new(auth), export)
        .with_crypto(CryptoState::new(config.join("portachiavi.json")))
        .with_link(LinkState::new(config, false));
    App { dir, state }
}

/// Sends a request through the router and returns the response status and body.
///
/// `auth` is set as the `Authorization` header when given, `body` as a JSON payload (setting
/// the `Content-Type` header). The body is parsed as JSON, falling back to the raw text when
/// it cannot be parsed.
async fn call(state: &AppState, auth: Option<&str>, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(a) = auth {
        req = req.header(header::AUTHORIZATION, a);
    }
    let body = match body {
        Some(v) => {
            req = req.header(header::CONTENT_TYPE, "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let resp = router(state.clone()).oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned())))
}

/// Runs [`call`] against the given app, authenticating with its `TOKEN` as the
/// `Authorization: Bearer` header.
async fn local(a: &App, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    call(&a.state, Some(&format!("Bearer {TOKEN}")), method, uri, body).await
}

/// Un server che ha cambiato nome e ha ancora configurato quello vecchio: la conferma si apre
/// all'indirizzo scritto dalla persona, non a quello che il server dice di avere.
#[tokio::test]
async fn la_conferma_si_apre_all_indirizzo_scritto() {
    let dir = tempfile::tempdir().unwrap();
    let auth = AuthConfig { token: None, allowed_origins: Vec::new() };
    let users = Arc::new(Users::open(dir.path()).unwrap());
    let state = AppState::with_workspace(None, Arc::new(auth), None, false)
        .with_users(users)
        .with_server_options(cs_web::ServerOptions { url: Some("http://vecchio.esempio.it".into()), ..Default::default() });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });

    let a = app();
    let (st, p) = local(&a, "POST", "/api/collegamento", Some(json!({ "server": url, "dispositivo": "Portatile" }))).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["url"], json!(format!("{url}/collega?codice={}", p["codice"].as_str().unwrap())));
}

/// Drives a full link of the app to the server: POSTs a link request to the app, reads the
/// returned code, confirms it on the server for `user` with device name `device`, then polls
/// the app until it reports `collegato: true` and returns the final link state. Panics if the
/// link reports an error or never arrives.
async fn link(a: &App, s: &Server, user: uuid::Uuid, device: &str) -> Value {
    let (st, p) = local(a, "POST", "/api/collegamento", Some(json!({ "server": s.url, "dispositivo": device }))).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    let code = p["codice"].as_str().unwrap().to_owned();
    assert!(p["url"].as_str().unwrap().ends_with(&format!("/collega?codice={code}")), "{p}");
    // Prima della conferma: in attesa.
    let (_, v) = local(a, "GET", "/api/collegamento", None).await;
    assert_eq!((v["collegato"].as_bool(), v["in_corso"]["stato"].as_str()), (Some(false), Some("attesa")));
    s.users.confirm_link(&code, user, true).unwrap();
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let (_, v) = local(a, "GET", "/api/collegamento", None).await;
        if v["collegato"] == json!(true) {
            // L'allineamento del portachiavi segue di un soffio.
            tokio::time::sleep(Duration::from_millis(500)).await;
            return local(a, "GET", "/api/collegamento", None).await.1;
        }
        assert_ne!(v["in_corso"]["stato"], json!("errore"), "{v}");
    }
    panic!("il collegamento non arriva");
}

/// A TCP relay in front of `target`; while the returned sender holds `true` the network is
/// "down": open connections are cut and new ones closed at once.
async fn flaky_network(target: &str) -> (String, tokio::sync::watch::Sender<bool>) {
    let target = target.trim_start_matches("http://").to_owned();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = tokio::sync::watch::channel(false);
    tokio::spawn(async move {
        loop {
            let (mut inside, _) = listener.accept().await.unwrap();
            let (mut rx, target) = (rx.clone(), target.clone());
            tokio::spawn(async move {
                if *rx.borrow() {
                    return;
                }
                let mut outside = tokio::net::TcpStream::connect(target).await.unwrap();
                tokio::select! {
                    _ = tokio::io::copy_bidirectional(&mut inside, &mut outside) => {}
                    _ = rx.wait_for(|down| *down) => {}
                }
            });
        }
    });
    (url, tx)
}

/// The network goes away for longer than a hiccup while the person confirms in the browser (a
/// phone takes it from an app in the background): the app keeps waiting and links.
#[tokio::test]
async fn la_conferma_arriva_anche_dopo_un_buco_di_rete() {
    let s = server().await;
    let inv = s.users.create_invite(None, false).unwrap();
    let (anna, _) = s.users.accept_invite(&inv, &cs_users::NewAccount { username: "anna", name: "Anna", email: "", password: PW }).unwrap();
    let (url, down) = flaky_network(&s.url).await;

    let a = app();
    let (st, p) = local(&a, "POST", "/api/collegamento", Some(json!({ "server": url, "dispositivo": "Telefono" }))).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    down.send(true).unwrap();
    s.users.confirm_link(p["codice"].as_str().unwrap(), anna.id, true).unwrap();
    tokio::time::sleep(Duration::from_secs(13)).await;
    let (_, v) = local(&a, "GET", "/api/collegamento", None).await;
    assert_eq!(v["in_corso"]["stato"], json!("attesa"), "{v}");

    down.send(false).unwrap();
    for _ in 0..20 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if local(&a, "GET", "/api/collegamento", None).await.1["collegato"] == json!(true) {
            return;
        }
    }
    panic!("il collegamento non arriva");
}

/// Two computers link and unlink, sharing the keyring and syncing password changes.
#[tokio::test]
async fn collegare_due_computer_e_scollegare() {
    let s = server().await;
    let inv = s.users.create_invite(None, false).unwrap();
    let (anna, session) =
        s.users.accept_invite(&inv, &cs_users::NewAccount { username: "anna", name: "Anna", email: "", password: PW }).unwrap();

    // Primo computer: ha già un portachiavi (spazi cifrati).
    let a1 = app();
    let (st, _) = local(&a1, "POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);

    // Indirizzi sbagliati.
    let (st, v) = local(&a1, "POST", "/api/collegamento", Some(json!({ "server": "  " }))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    let (st, v) = local(&a1, "POST", "/api/collegamento", Some(json!({ "server": "http://127.0.0.1:9" }))).await;
    assert_eq!((st, v["error"].as_str()), (StatusCode::BAD_GATEWAY, Some("server_unreachable")), "{v}");

    // La pagina di conferma sul server. Con la sessione che il browser aveva già (che sullo
    // stesso computer potrebbe essere di un'altra persona): si esce e si rientra.
    let (_, p) = local(&a1, "POST", "/api/collegamento", Some(json!({ "server": s.url, "dispositivo": "Portatile di Anna" }))).await;
    let code = p["codice"].as_str().unwrap().to_owned();
    let html_get = |uri: String, cookie: Option<String>| {
        let mut req = Request::builder().uri(uri).header(header::ACCEPT, "text/html");
        if let Some(c) = cookie {
            req = req.header(header::COOKIE, c);
        }
        router(s.state.clone()).oneshot(req.body(Body::empty()).unwrap())
    };
    let resp = html_get(format!("/collega?codice={}", code.to_lowercase()), Some(format!("cs_session={session}"))).await.unwrap();
    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    let to = resp.headers()[header::LOCATION].to_str().unwrap().to_owned();
    assert!(to.starts_with("/login?next=") && to.contains(&code), "{to}");
    assert!(resp.headers()[header::SET_COOKIE].to_str().unwrap().contains("Max-Age=0"));
    assert!(s.users.session_user(&session).is_none(), "la sessione di prima è chiusa");
    // Anche confermare da una sessione vecchia rimanda all'accesso, e il codice resta in attesa.
    let (_, old) = s.users.login("anna", PW).unwrap();
    let req = Request::builder()
        .method("POST")
        .uri("/collega")
        .header(header::COOKIE, format!("cs_session={old}"))
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(format!("codice={code}&scelta=si")))
        .unwrap();
    let resp = router(s.state.clone()).oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    assert_eq!(s.users.link_info(&code).unwrap().unwrap().status, "attesa");
    // La pagina d'accesso spiega perché.
    let resp = html_get(to.clone(), None).await.unwrap();
    let html = String::from_utf8(resp.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(html.contains("ogni volta con la password") || html.contains("always log in"), "{html}");
    // Entrata con la password per questo codice: la sessione nuova vede la conferma.
    let body = format!("username=anna&password={}&next=%2Fcollega%3Fcodice%3D{code}", PW.replace(' ', "+"));
    let req = Request::post("/login")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header("x-forwarded-for", "192.0.2.1")
        .body(Body::from(body))
        .unwrap();
    let resp = router(s.state.clone()).oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    assert_eq!(resp.headers()[header::LOCATION], format!("/collega?codice={code}").as_str());
    let cookie = resp.headers()[header::SET_COOKIE].to_str().unwrap();
    let fresh = cookie.split(';').next().unwrap().trim_start_matches("cs_session=").to_owned();
    let resp = html_get(format!("/collega?codice={code}"), Some(format!("cs_session={fresh}"))).await.unwrap();
    let html = String::from_utf8(resp.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(html.contains("Portatile di Anna") && html.contains(&code), "{html}");
    // Senza sessione: all'accesso, e poi di nuovo qui.
    let req = Request::builder().uri(format!("/collega?codice={code}")).header(header::ACCEPT, "text/html").body(Body::empty()).unwrap();
    let resp = router(s.state.clone()).oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    let to = resp.headers()[header::LOCATION].to_str().unwrap().to_owned();
    assert!(to.starts_with("/login?next=") && to.contains("collega") && to.contains(&code), "{to}");
    // Annullato dall'app.
    let (st, _) = local(&a1, "DELETE", "/api/collegamento/in-corso", None).await;
    assert_eq!(st, StatusCode::NO_CONTENT);

    // Collegato: la chiave è in un file (qui niente portachiavi del sistema), il portachiavi
    // e la chiave pubblica sono sul server.
    let v = link(&a1, &s, anna.id, "Portatile di Anna").await;
    assert_eq!(v["collegamento"]["utente"]["username"], json!("anna"), "{v}");
    assert_eq!(v["collegamento"]["chiave_in"], json!("file"));
    let key_file = a1.dir.path().join("config/sincronizzazione.chiave");
    assert!(std::fs::read_to_string(&key_file).unwrap().starts_with("csk_"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&key_file).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let on_server = s.sync.portachiavi(anna.id).unwrap().expect("portachiavi sul server");
    let local_kr = std::fs::read(a1.dir.path().join("config/portachiavi.json")).unwrap();
    assert_eq!(on_server.dati, local_kr);
    assert!(s.sync.chiave_pubblica(anna.id).unwrap().is_some());
    assert!(s.users.get(anna.id).unwrap().api_keys.iter().any(|k| k.device && k.name == "Portatile di Anna"));
    let (st, v) = local(&a1, "POST", "/api/collegamento/prova", None).await;
    assert_eq!((st, v["spazi"].as_u64()), (StatusCode::OK, Some(0)), "{v}");

    // Secondo computer, senza portachiavi: lo riceve dal server e si apre con la stessa password.
    let a2 = app();
    let v = link(&a2, &s, anna.id, "Fisso in studio").await;
    assert!(v["portachiavi"].as_str().unwrap().contains("arrivato dal server"), "{v}");
    assert_eq!(std::fs::read(a2.dir.path().join("config/portachiavi.json")).unwrap(), local_kr);
    let (st, _) = local(&a2, "POST", "/api/portachiavi/apri", Some(json!({ "password": PW }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT);

    // Password cambiata sul secondo: il primo, allineando, riceve il portachiavi nuovo.
    let nuova = "un'altra frase per il portachiavi";
    let (st, v) =
        local(&a2, "POST", "/api/portachiavi/password", Some(json!({ "vecchia": PW, "password": nuova, "password2": nuova }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
    tokio::time::sleep(Duration::from_millis(800)).await;
    let (_, v) = local(&a1, "POST", "/api/collegamento/portachiavi", None).await;
    assert_eq!(v["esito"], json!("scaricato"), "{v}");
    let (st, _) = local(&a1, "POST", "/api/portachiavi/apri", Some(json!({ "password": nuova }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT);

    // Scollegato: la chiave è revocata sul server e dimenticata qui.
    let (st, v) = local(&a1, "DELETE", "/api/collegamento", None).await;
    assert_eq!((st, v["revocata"].as_bool()), (StatusCode::OK, Some(true)), "{v}");
    assert!(!key_file.exists());
    let (_, v) = local(&a1, "GET", "/api/collegamento", None).await;
    assert_eq!(v["collegato"], json!(false));
    assert_eq!(s.users.get(anna.id).unwrap().api_keys.iter().filter(|k| k.device).count(), 1);
    // Il secondo, scollegato dal profilo sul server: se ne accorge alla prova.
    let k2 = s.users.get(anna.id).unwrap().api_keys.iter().find(|k| k.device).unwrap().id;
    s.users.revoke_api_key(anna.id, k2).unwrap();
    let (st, v) = local(&a2, "POST", "/api/collegamento/prova", None).await;
    assert_eq!((st, v["error"].as_str()), (StatusCode::BAD_GATEWAY, Some("link_revoked")), "{v}");
}

/// A refused code leaves the app unlinked, and another app is not accepted as a server.
#[tokio::test]
async fn codice_rifiutato_e_app_al_posto_del_server() {
    let s = server().await;
    let inv = s.users.create_invite(None, false).unwrap();
    let (anna, _) = s.users.accept_invite(&inv, &cs_users::NewAccount { username: "anna", name: "", email: "", password: PW }).unwrap();
    let a = app();
    let (_, p) = local(&a, "POST", "/api/collegamento", Some(json!({ "server": s.url }))).await;
    s.users.confirm_link(p["codice"].as_str().unwrap(), anna.id, false).unwrap();
    let mut last = Value::Null;
    for _ in 0..30 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        last = local(&a, "GET", "/api/collegamento", None).await.1;
        if last["in_corso"]["stato"] == json!("rifiutato") {
            break;
        }
    }
    assert_eq!(last["in_corso"]["stato"], json!("rifiutato"), "{last}");
    assert_eq!(last["collegato"], json!(false));
    assert!(s.users.get(anna.id).unwrap().api_keys.is_empty());

    // Un'altra app (non un server): lo si dice chiaro.
    let other = app();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let st2 = other.state.clone();
    tokio::spawn(async move { axum::serve(listener, router(st2)).await.unwrap() });
    let (st, v) = local(&a, "POST", "/api/collegamento", Some(json!({ "server": url }))).await;
    assert_eq!((st, v["error"].as_str()), (StatusCode::BAD_GATEWAY, Some("not_a_server")), "{v}");
}

/// Two computers with their own keyrings: the second adopts the server's, and its encrypted
/// spaces stay openable (with the new password).
#[tokio::test]
async fn due_portachiavi_diversi_si_passa_a_quello_del_server() {
    let s = server().await;
    let inv = s.users.create_invite(None, false).unwrap();
    let (anna, _) = s.users.accept_invite(&inv, &cs_users::NewAccount { username: "anna", name: "", email: "", password: PW }).unwrap();
    let a1 = app();
    local(&a1, "POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    link(&a1, &s, anna.id, "A").await;

    let a2 = app();
    let altra = "un'altra frase del secondo computer";
    local(&a2, "POST", "/api/portachiavi", Some(json!({ "password": altra, "password2": altra }))).await;
    let (st, v) = local(&a2, "POST", "/api/spaces", Some(json!({ "name": "Diario", "cifrato": true }))).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let diario = v["id"].as_str().unwrap().to_owned();
    let v = link(&a2, &s, anna.id, "B").await;
    assert_eq!(v["portachiavi_diverso"], json!(true), "{v}");

    // Password sbagliata del portachiavi del server.
    let (st, v) = local(&a2, "POST", "/api/collegamento/portachiavi/adotta", Some(json!({ "password": altra }))).await;
    assert_eq!((st, v["error"].as_str()), (StatusCode::BAD_REQUEST, Some("wrong_password")), "{v}");
    // Giusta: lo spazio cifrato riceve lo slot, il portachiavi di qui è quello del server.
    let (st, v) = local(&a2, "POST", "/api/collegamento/portachiavi/adotta", Some(json!({ "password": PW }))).await;
    assert_eq!((st, v["esito"].as_str(), v["spazi_cifrati"].as_u64()), (StatusCode::OK, Some("adottato"), Some(1)), "{v}");
    assert_eq!(
        std::fs::read(a2.dir.path().join("config/portachiavi.json")).unwrap(),
        std::fs::read(a1.dir.path().join("config/portachiavi.json")).unwrap()
    );
    assert!(a2.dir.path().join("config/portachiavi.precedente.json").exists());
    let (_, v) = local(&a2, "GET", "/api/collegamento", None).await;
    assert_eq!(v["portachiavi_diverso"], json!(false));
    // Tutto bloccato; si riapre con la password del portachiavi del server.
    local(&a2, "POST", "/api/portachiavi/blocca", None).await;
    let (st, _) = local(&a2, "POST", "/api/portachiavi/apri", Some(json!({ "password": PW }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, v) = local(&a2, "POST", &format!("/api/spaces/{diario}/apri"), None).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
}

/// As above, but the server keyring's password is not remembered: adopt it with its recovery
/// key and a new password, which goes back to the server and reaches the first computer.
#[tokio::test]
async fn due_portachiavi_diversi_con_la_chiave_di_recupero() {
    let s = server().await;
    let inv = s.users.create_invite(None, false).unwrap();
    let (anna, _) = s.users.accept_invite(&inv, &cs_users::NewAccount { username: "anna", name: "", email: "", password: PW }).unwrap();
    let a1 = app();
    let (_, v) = local(&a1, "POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    let recupero = v["chiave_recupero"].as_str().unwrap().to_owned();
    link(&a1, &s, anna.id, "A").await;

    let a2 = app();
    let altra = "un'altra frase del secondo computer";
    let (_, v) = local(&a2, "POST", "/api/portachiavi", Some(json!({ "password": altra, "password2": altra }))).await;
    let recupero_altro = v["chiave_recupero"].as_str().unwrap().to_owned();
    let (st, v) = local(&a2, "POST", "/api/spaces", Some(json!({ "name": "Diario", "cifrato": true }))).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let diario = v["id"].as_str().unwrap().to_owned();
    let v = link(&a2, &s, anna.id, "B").await;
    assert_eq!(v["portachiavi_diverso"], json!(true), "{v}");

    let nuova = "una frase nuova per tutti i computer";
    let adotta = |chiave: &str, p2: &str| json!({ "chiave_recupero": chiave, "nuova_password": nuova, "nuova_password2": p2 });
    // La chiave di recupero del portachiavi di qui non apre quello del server.
    let (st, v) = local(&a2, "POST", "/api/collegamento/portachiavi/adotta", Some(adotta(&recupero_altro, nuova))).await;
    assert_eq!((st, v["error"].as_str()), (StatusCode::BAD_REQUEST, Some("wrong_password")), "{v}");
    // Le due password nuove devono coincidere.
    let (st, _) = local(&a2, "POST", "/api/collegamento/portachiavi/adotta", Some(adotta(&recupero, "diversa"))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, v) = local(&a2, "POST", "/api/collegamento/portachiavi/adotta", Some(adotta(&recupero, nuova))).await;
    assert_eq!((st, v["esito"].as_str(), v["spazi_cifrati"].as_u64()), (StatusCode::OK, Some("adottato"), Some(1)), "{v}");

    // Il portachiavi con la password nuova torna sul server…
    let local_kr = || std::fs::read(a2.dir.path().join("config/portachiavi.json")).unwrap();
    let mut ok = false;
    for _ in 0..100 {
        if s.sync.portachiavi(anna.id).unwrap().is_some_and(|v| v.dati == local_kr()) {
            ok = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(ok, "il portachiavi con la password nuova non è arrivato sul server");
    // … e arriva al primo computer, che si apre con la password nuova.
    let (_, v) = local(&a1, "POST", "/api/collegamento/portachiavi", None).await;
    assert_eq!(v["esito"], json!("scaricato"), "{v}");
    let (st, _) = local(&a1, "POST", "/api/portachiavi/apri", Some(json!({ "password": nuova }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    // Sul secondo, lo spazio cifrato di prima si apre con la password nuova.
    local(&a2, "POST", "/api/portachiavi/blocca", None).await;
    let (st, _) = local(&a2, "POST", "/api/portachiavi/apri", Some(json!({ "password": nuova }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, v) = local(&a2, "POST", &format!("/api/spaces/{diario}/apri"), None).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
}

/// A hostile (or broken) server sends a keyring with the same id and unopenable envelopes
/// (security review of 30 November 2026, N1). The app now only installs a keyring
/// authenticated with the master key; while the keyring is closed it waits for the next
/// opening. A real password change from another computer still arrives.
#[tokio::test]
async fn server_ostile_non_sostituisce_il_portachiavi() {
    let s = server().await;
    let inv = s.users.create_invite(None, false).unwrap();
    let (anna, _) = s.users.accept_invite(&inv, &cs_users::NewAccount { username: "anna", name: "", email: "", password: PW }).unwrap();
    let a1 = app();
    local(&a1, "POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    link(&a1, &s, anna.id, "A").await;
    let kr_file = a1.dir.path().join("config/portachiavi.json");
    let buono = std::fs::read(&kr_file).unwrap();
    // Il server sostituisce il portachiavi: stesso id, buste che non si aprono.
    let forge = || {
        let cur = s.sync.portachiavi(anna.id).unwrap().unwrap();
        let mut v: Value = serde_json::from_slice(&cur.dati).unwrap();
        let guasta = cs_crypto::Envelope::seal(&cs_crypto::Key::random(), b"guasto", &[0u8; 32]);
        v["password"] = serde_json::to_value(&guasta).unwrap();
        v["recupero"] = serde_json::to_value(&guasta).unwrap();
        s.sync.scrivi_portachiavi(anna.id, cur.rev, &serde_json::to_vec(&v).unwrap()).unwrap();
    };

    // 1. Portachiavi aperto: quello del server non si installa, e sul server torna il nostro.
    forge();
    let (_, v) = local(&a1, "POST", "/api/collegamento/portachiavi", None).await;
    assert_ne!(v["esito"], json!("scaricato"), "{v}");
    assert_eq!(std::fs::read(&kr_file).unwrap(), buono, "il portachiavi di qui resta");
    assert_eq!(s.sync.portachiavi(anna.id).unwrap().unwrap().dati, buono, "sul server torna il nostro");
    local(&a1, "POST", "/api/portachiavi/blocca", None).await;
    assert_eq!(opens(&a1, PW).await, StatusCode::NO_CONTENT);

    // 2. Portachiavi chiuso: non si può controllare, quindi non si tocca niente fino
    // all'apertura; aperto con la password, quello del server si scarta.
    local(&a1, "POST", "/api/portachiavi/blocca", None).await;
    forge();
    let (_, v) = local(&a1, "POST", "/api/collegamento/portachiavi", None).await;
    assert_ne!(v["esito"], json!("scaricato"), "{v}");
    assert_eq!(std::fs::read(&kr_file).unwrap(), buono, "il portachiavi di qui resta");
    assert_eq!(opens(&a1, PW).await, StatusCode::NO_CONTENT);
    assert_eq!(std::fs::read(&kr_file).unwrap(), buono);

    // 3. Un cambio di password vero dal secondo computer, mentre il primo è chiuso: il primo si
    // apre con la password nuova, e da lì ha il portachiavi nuovo.
    let (_, v) = local(&a1, "POST", "/api/collegamento/portachiavi", None).await;
    assert!(v["esito"].is_string(), "{v}");
    let a2 = app();
    link(&a2, &s, anna.id, "B").await;
    assert_eq!(opens(&a2, PW).await, StatusCode::NO_CONTENT);
    let nuova = "un'altra frase per il portachiavi";
    let (st, v) = local(&a2, "POST", "/api/portachiavi/password", Some(json!({ "vecchia": PW, "password": nuova, "password2": nuova }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
    let mut arrived = false;
    for _ in 0..100 {
        if s.sync.portachiavi(anna.id).unwrap().is_some_and(|k| k.dati == std::fs::read(a2.dir.path().join("config/portachiavi.json")).unwrap()) {
            arrived = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(arrived, "la password nuova non è arrivata sul server");
    local(&a1, "POST", "/api/portachiavi/blocca", None).await;
    local(&a1, "POST", "/api/collegamento/portachiavi", None).await;
    assert_eq!(opens(&a1, nuova).await, StatusCode::NO_CONTENT, "la password nuova apre il primo computer");
    assert_eq!(std::fs::read(&kr_file).unwrap(), std::fs::read(a2.dir.path().join("config/portachiavi.json")).unwrap());
    // Una copia del portachiavi di prima resta da parte.
    let backups: Vec<_> = std::fs::read_dir(a1.dir.path().join("config/portachiavi.precedenti")).unwrap().flatten().collect();
    assert!(!backups.is_empty());

    // 4. Il server rimanda il portachiavi di prima: autentico (`mac` giusto), ma più vecchio,
    // con la password vecchia. Non torna, né con il portachiavi aperto né con quello chiuso
    // (verifica delle correzioni del 30 novembre 2026, 1.2).
    let nuovo = std::fs::read(&kr_file).unwrap();
    let replay = || {
        let cur = s.sync.portachiavi(anna.id).unwrap().unwrap();
        s.sync.scrivi_portachiavi(anna.id, cur.rev, &buono).unwrap();
    };
    replay();
    let (_, v) = local(&a1, "POST", "/api/collegamento/portachiavi", None).await;
    assert_ne!(v["esito"], json!("scaricato"), "portachiavi aperto: {v}");
    assert_eq!(std::fs::read(&kr_file).unwrap(), nuovo);
    local(&a1, "POST", "/api/portachiavi/blocca", None).await;
    replay();
    local(&a1, "POST", "/api/collegamento/portachiavi", None).await;
    assert_ne!(opens(&a1, PW).await, StatusCode::NO_CONTENT, "la password vecchia non riapre");
    assert_eq!(opens(&a1, nuova).await, StatusCode::NO_CONTENT);
    assert_eq!(std::fs::read(&kr_file).unwrap(), nuovo, "il portachiavi di qui resta quello nuovo");
}

/// Tries to open the app's keyring with the password `pw` (`POST /api/portachiavi/apri`),
/// returning only the HTTP status code.
async fn opens(a: &App, pw: &str) -> StatusCode {
    local(a, "POST", "/api/portachiavi/apri", Some(json!({ "password": pw }))).await.0
}

/// `/api/collega/inizia` is public: an address asking for too many codes is stopped, others
/// are not (fixes verification of 30 November 2026, 3.3).
#[tokio::test]
async fn troppi_collegamenti_dallo_stesso_indirizzo() {
    let s = server().await;
    let start = |ip: &'static str| {
        let req = Request::post("/api/collega/inizia")
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-forwarded-for", ip)
            .body(Body::from(json!({ "dispositivo": "prova" }).to_string()))
            .unwrap();
        router(s.state.clone()).oneshot(req)
    };
    for i in 0..5 {
        assert_eq!(start("192.0.2.7").await.unwrap().status(), StatusCode::OK, "richiesta {i}");
    }
    assert_eq!(start("192.0.2.7").await.unwrap().status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(start("192.0.2.8").await.unwrap().status(), StatusCode::OK, "un altro indirizzo passa");
}
