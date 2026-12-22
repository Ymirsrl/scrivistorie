//! Encrypted spaces from the app API (phase 10.5): keyrings, encrypted space, locking and
//! opening, encrypting an existing space, "locked" responses.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use cs_core::{AllowAll, Core};
use cs_web::cifratura::CryptoState;
use cs_web::{router, AppState, AuthConfig, ExportConfig};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

const TOKEN: &str = "t";

/// Test environment: a temporary core and app state with a crypto keyring.
struct Env {
    /// The temporary directory (kept alive for the whole test).
    dir: tempfile::TempDir,
    state: AppState,
}

/// Helper: a temporary core and app state with a crypto keyring for the tests.
///
/// The keyring lives at `config/portachiavi.json` inside the temporary directory.
fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path().join("dati"), Box::new(AllowAll)).unwrap();
    let export = Arc::new(ExportConfig::new(dir.path().join("modelli"), false));
    let auth = AuthConfig { token: Some(TOKEN.into()), allowed_origins: AuthConfig::local_origins(4321) };
    let state = AppState::new(core, Arc::new(auth), export).with_crypto(CryptoState::new(dir.path().join("config").join("portachiavi.json")));
    Env { dir, state }
}

/// Helper: sends an authenticated JSON request to the router.
///
/// Replies with the status and the parsed JSON body (`Null` when the body is not JSON).
async fn call(env: &Env, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri).header(header::AUTHORIZATION, format!("Bearer {TOKEN}"));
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

/// Recursively searches the files under `dir` for a byte sequence (to check for plaintext
/// leftovers after encrypting).
///
/// Walks every directory under `dir` and every file, looking for `needle` as a contiguous
/// byte slice (unreadable files are treated as empty).
fn grep(dir: &std::path::Path, needle: &str) -> bool {
    std::fs::read_dir(dir).unwrap().flatten().any(|e| {
        let p = e.path();
        if p.is_dir() {
            grep(&p, needle)
        } else {
            std::fs::read(&p).unwrap_or_default().windows(needle.len()).any(|w| w == needle.as_bytes())
        }
    })
}

/// Keyrings, encrypted spaces, locking, encrypting an existing space, and password recovery.
#[tokio::test]
async fn portachiavi_e_spazi_cifrati() {
    let e = env();
    let (s, v) = call(&e, "GET", "/api/portachiavi", None).await;
    assert_eq!((s, &v["esiste"], &v["aperto"]), (StatusCode::OK, &json!(false), &json!(false)));
    // Senza portachiavi aperto non si crea uno spazio cifrato.
    let (s, v) = call(&e, "POST", "/api/spaces", Some(json!({ "name": "Diario", "cifrato": true }))).await;
    assert_eq!((s, v["error"].as_str()), (StatusCode::LOCKED, Some("keyring_locked")));
    // Il portachiavi: password lunga, ripetuta uguale.
    let (s, _) = call(&e, "POST", "/api/portachiavi", Some(json!({ "password": "corta", "password2": "corta" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let pw = "la neve sul tetto della baita";
    let (s, v) = call(&e, "POST", "/api/portachiavi", Some(json!({ "password": pw, "password2": pw }))).await;
    assert_eq!(s, StatusCode::OK);
    let recovery = v["chiave_recupero"].as_str().unwrap().to_owned();
    assert_eq!(recovery.split('-').count(), 13);
    assert!(e.dir.path().join("config/portachiavi.json").exists());
    let (s, _) = call(&e, "POST", "/api/portachiavi", Some(json!({ "password": pw, "password2": pw }))).await;
    assert_eq!(s, StatusCode::CONFLICT, "uno solo");

    // Spazio cifrato, con un documento.
    let (s, v) = call(&e, "POST", "/api/spaces", Some(json!({ "name": "Diario segreto", "cifrato": true }))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert!(v.get("cifratura").is_none(), "gli slot non vanno al browser");
    assert_eq!((&v["cifrato"], &v["aperto"]), (&json!(true), &json!(true)));
    let space = v["id"].as_str().unwrap().to_owned();
    let (s, o) = call(&e, "POST", &format!("/api/spaces/{space}/objects"), Some(json!({ "type": "capitolo", "fields": { "titolo": "Il lago ghiacciato" } }))).await;
    assert_eq!(s, StatusCode::CREATED, "{o}");
    let obj = o["object"]["id"].as_str().unwrap().to_owned();
    let (_, hits) = call(&e, "GET", &format!("/api/spaces/{space}/search?q=ghiacciato"), None).await;
    assert_eq!(hits.as_array().map(|a| a.len()), Some(1), "{hits}");
    // Nessuna copia nella cache del browser.
    let resp = router(e.state.clone())
        .oneshot(Request::get(format!("/api/spaces/{space}/objects/{obj}")).header(header::AUTHORIZATION, format!("Bearer {TOKEN}")).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.headers()[header::CACHE_CONTROL], "no-store");
    // (Senza AI qui: l'AI negli spazi cifrati, con il consenso, è in `tests/ai.rs`.)
    let (s, _) = call(&e, "GET", &format!("/api/spaces/{space}/ai/dialoghi"), None).await;
    assert_ne!(s, StatusCode::OK);

    // «Blocca tutto»: lo spazio risponde 423 e il nome non si vede; serve la password.
    let (s, _) = call(&e, "POST", "/api/portachiavi/blocca", None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, v) = call(&e, "GET", &format!("/api/spaces/{space}/objects/{obj}"), None).await;
    assert_eq!((s, v["error"].as_str(), v["details"][0].as_str()), (StatusCode::LOCKED, Some("locked"), Some(space.as_str())));
    let (_, list) = call(&e, "GET", "/api/spaces", None).await;
    let me = list.as_array().unwrap().iter().find(|x| x["id"] == json!(space)).unwrap().clone();
    assert_eq!((me["name"].as_str(), &me["aperto"]), (Some("Spazio cifrato"), &json!(false)));
    let (s, v) = call(&e, "POST", &format!("/api/spaces/{space}/apri"), None).await;
    assert_eq!((s, v["error"].as_str()), (StatusCode::LOCKED, Some("keyring_locked")));
    let (s, _) = call(&e, "POST", "/api/portachiavi/apri", Some(json!({ "password": "sbagliata" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = call(&e, "POST", "/api/portachiavi/apri", Some(json!({ "password": pw }))).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = call(&e, "POST", &format!("/api/spaces/{space}/apri"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, v) = call(&e, "GET", &format!("/api/spaces/{space}/objects/{obj}"), None).await;
    assert_eq!((s, &v["object"]["fields"]["titolo"]), (StatusCode::OK, &json!("Il lago ghiacciato")));

    // Uno spazio esistente diventa cifrato.
    let (_, p) = call(&e, "POST", "/api/spaces", Some(json!({ "name": "Romanzo in chiaro" }))).await;
    let plain = p["id"].as_str().unwrap().to_owned();
    call(&e, "POST", &format!("/api/spaces/{plain}/objects"), Some(json!({ "type": "capitolo", "fields": { "titolo": "La lanterna rossa" } }))).await;
    assert!(grep(&e.dir.path().join("dati"), "lanterna"));
    let (s, v) = call(&e, "POST", &format!("/api/spaces/{plain}/cifra"), None).await;
    assert_eq!((s, &v["oggetti"]), (StatusCode::OK, &json!(1)));
    call(&e, "POST", "/api/portachiavi/blocca", None).await;
    for secret in ["lanterna", "Romanzo", "ghiacciato", "segreto"] {
        assert!(!grep(&e.dir.path().join("dati"), secret), "«{secret}» resta in chiaro");
    }

    // Password dimenticata: la chiave di recupero (scritta male) ne sceglie una nuova.
    let nuova = "il sentiero dietro il rifugio";
    let sloppy = recovery.replace('-', " ").to_lowercase();
    let (s, _) = call(&e, "POST", "/api/portachiavi/recupera", Some(json!({ "chiave_recupero": sloppy, "password": nuova, "password2": nuova }))).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = call(&e, "POST", &format!("/api/spaces/{plain}/apri"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, hits) = call(&e, "GET", &format!("/api/spaces/{plain}/search?q=lanterna"), None).await;
    assert_eq!(hits.as_array().map(|a| a.len()), Some(1));
    call(&e, "POST", "/api/portachiavi/blocca", None).await;
    let (s, _) = call(&e, "POST", "/api/portachiavi/apri", Some(json!({ "password": pw }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "la password vecchia non vale più");
    let (s, _) = call(&e, "POST", "/api/portachiavi/apri", Some(json!({ "password": nuova }))).await;
    assert_eq!(s, StatusCode::NO_CONTENT);

    // E torna in chiaro.
    call(&e, "POST", &format!("/api/spaces/{plain}/apri"), None).await;
    let (s, _) = call(&e, "POST", &format!("/api/spaces/{plain}/decifra"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(grep(&e.dir.path().join("dati"), "lanterna"));
}

/// An encrypted space moved to another computer (another keyring): it does not open with the
/// keyring, it opens with its own password, and from there it enters the new keyring.
#[tokio::test]
async fn spazio_da_un_altro_computer_con_la_sua_password() {
    let e = env();
    let pw = "la neve sul tetto della baita";
    call(&e, "POST", "/api/portachiavi", Some(json!({ "password": pw, "password2": pw }))).await;
    let (_, v) = call(&e, "POST", "/api/spaces", Some(json!({ "name": "Viaggio", "cifrato": true }))).await;
    let space = v["id"].as_str().unwrap().to_owned();
    let (s, _) = call(&e, "POST", &format!("/api/spaces/{space}/password"), Some(json!({ "password": "password dello spazio" }))).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = call(&e, "POST", "/api/portachiavi/blocca", None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);

    // «L'altro computer»: stessi dati, un portachiavi diverso.
    let Env { dir, state } = e;
    drop(state);
    let core = Core::open(dir.path().join("dati"), Box::new(AllowAll)).unwrap();
    let export = Arc::new(ExportConfig::new(dir.path().join("modelli"), false));
    let auth = AuthConfig { token: Some(TOKEN.into()), allowed_origins: AuthConfig::local_origins(4321) };
    let state = AppState::new(core, Arc::new(auth), export).with_crypto(CryptoState::new(dir.path().join("altro").join("portachiavi.json")));
    let e = Env { dir, state };
    let altra = "un'altra password per l'altro computer";
    call(&e, "POST", "/api/portachiavi", Some(json!({ "password": altra, "password2": altra }))).await;

    let (s, v) = call(&e, "POST", &format!("/api/spaces/{space}/apri"), None).await;
    assert_eq!((s, v["error"].as_str()), (StatusCode::CONFLICT, Some("space_password")), "{v}");
    let (s, _) = call(&e, "POST", &format!("/api/spaces/{space}/apri"), Some(json!({ "password": "sbagliata!!" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, v) = call(&e, "POST", &format!("/api/spaces/{space}/apri"), Some(json!({ "password": "password dello spazio" }))).await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    let (_, v) = call(&e, "GET", "/api/spaces", None).await;
    let sp = v.as_array().unwrap().iter().find(|x| x["id"] == json!(space)).unwrap().clone();
    assert_eq!((&sp["name"], &sp["aperto"]), (&json!("Viaggio"), &json!(true)));

    // Adesso è anche nel portachiavi nuovo: dopo il blocco si apre senza la sua password.
    call(&e, "POST", &format!("/api/spaces/{space}/blocca"), None).await;
    call(&e, "POST", "/api/portachiavi/apri", Some(json!({ "password": altra }))).await;
    let (s, v) = call(&e, "POST", &format!("/api/spaces/{space}/apri"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
}
