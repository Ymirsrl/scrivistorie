//! The synchronization APIs (phase 10.6): device API keys, real files of an encrypted space
//! from `cs-core`, conflicts, long polling, roles, a deleted account.

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use base64::Engine as _;
use cs_core::{Actor, AllowAll, Core, NewObject};
use cs_sync::{Limiti, SyncStore};
use cs_web::{router, AppState, AuthConfig, Users};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;
use uuid::Uuid;

/// An isolated test environment: a temp dir, an app state and the users store backing it; the
/// sync store lives in the same temp dir.
struct Env {
    /// Keeps the temporary directory alive for the whole test.
    dir: tempfile::TempDir,
    /// The application state, used to issue direct requests.
    state: AppState,
    /// The users of the environment (accounts, invites, API keys).
    users: Arc<Users>,
}

/// Sets up an isolated test environment: a temp dir, a users store, a sync store and an app
/// state wired to both.
fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let auth = AuthConfig { token: None, allowed_origins: AuthConfig::local_origins(4321) };
    let users = Arc::new(Users::open(dir.path()).unwrap());
    let sync = Arc::new(SyncStore::open(&dir.path().join("sync"), Limiti::default()).unwrap());
    let state = AppState::with_workspace(None, Arc::new(auth), None, false).with_users(Arc::clone(&users)).with_sync(sync);
    Env { dir, state, users }
}

/// Creates a non-admin account with an API key (its "device"), returning `(user id, key)`.
fn account(env: &Env, username: &str) -> (Uuid, String) {
    account_as(env, username, false)
}

/// Creates an account, optionally an admin, with an API key, returning `(user id, key)`. The
/// account is created through an invite and its first device API key.
fn account_as(env: &Env, username: &str, admin: bool) -> (Uuid, String) {
    let token = env.users.create_invite(None, admin).unwrap();
    let (user, _) = env
        .users
        .accept_invite(&token, &cs_users::NewAccount { username, name: "", email: "", password: "neve sul rifugio" })
        .unwrap();
    let (_, key) = env.users.create_api_key(user.id, "portatile").unwrap();
    (user.id, key)
}

/// Sends a raw request through the router and returns `(status, body bytes, ETag)`. The key
/// becomes the `Authorization` header (empty: no header); `json` sets the `Content-Type`.
async fn raw(env: &Env, key: &str, method: &str, uri: &str, body: Body, json: bool) -> (StatusCode, Vec<u8>, String) {
    let mut req = Request::builder().method(method).uri(uri);
    if !key.is_empty() {
        req = req.header(header::AUTHORIZATION, format!("Bearer {key}"));
    }
    if json {
        req = req.header(header::CONTENT_TYPE, "application/json");
    }
    let resp = router(env.state.clone()).oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let etag = resp.headers().get(header::ETAG).and_then(|v| v.to_str().ok()).unwrap_or("").to_owned();
    (status, resp.into_body().collect().await.unwrap().to_bytes().to_vec(), etag)
}

/// Sends a JSON request (an empty body when `None`) and parses the JSON response, returning
/// `(status, value)`; an unparseable body becomes `Value::Null`.
async fn call(env: &Env, key: &str, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let b = body.as_ref().map_or(Body::empty(), |v| Body::from(v.to_string()));
    let (s, bytes, _) = raw(env, key, method, uri, b, body.is_some()).await;
    (s, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// Base64-encodes bytes with the standard alphabet (as the sync protocol does).
fn b64(v: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(v)
}

/// Builds a real encrypted space with `cs-core` (a keyring, an encrypted space, an object and
/// an image) and returns its files the way the app would send them to the server: `space.json`
/// and the objects as stored, and the media wrapped with the keyed naming the app uses.
fn real_space() -> (tempfile::TempDir, Uuid, Vec<(String, Vec<u8>)>) {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path(), Box::new(AllowAll)).unwrap();
    let me = Actor::local();
    let (kr, mk, _) = cs_crypto::Keyring::create("pw").unwrap();
    let space = core.create_encrypted_space(&me, "Romanzo segreto", &mk, kr.id).unwrap().id;
    core.set_space_password(&me, space, Some("password dello spazio")).unwrap();
    let obj: NewObject = serde_json::from_value(json!({ "type": "capitolo", "fields": { "titolo": "Il ghiacciaio" } })).unwrap();
    let cap = core.create_object(&me, space, obj).unwrap().object.id;
    let gif = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\xff\xff\xff\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";
    core.put_media(&me, space, gif).unwrap();
    let _ = cap;
    let root = dir.path().join("spaces").join(space.to_string());
    let mut files = vec![("space.json".to_owned(), std::fs::read(root.join("space.json")).unwrap())];
    for e in std::fs::read_dir(root.join("objects")).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        files.push((format!("objects/{name}"), std::fs::read(e.path()).unwrap()));
    }
    // Le immagini come le manda l'app: nome con chiave, busta del nome davanti.
    let (sealer, dek) = (cs_store::Sealer::new(), core.space_key(space).unwrap());
    for e in std::fs::read_dir(root.join("media")).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let bytes = sealer.wrap_media(space, &dek, &name, &std::fs::read(e.path()).unwrap());
        files.push((format!("media/{}", sealer.media_server_name(space, &dek, &name)), bytes));
    }
    (dir, space, files)
}

/// A real encrypted space from `cs-core` synced to the server: uploads, plaintext
/// privacy, a second device, conflicts with ETags, long-polling and state with quota.
#[tokio::test]
async fn spazio_cifrato_vero_sul_server() {
    let e = env();
    let (_anna, key) = account(&e, "anna");
    let (_d, space, files) = real_space();
    assert!(files.len() >= 3, "{files:?}");

    // Senza chiave: niente.
    let (s, _) = call(&e, "", "GET", "/api/sync/stato", None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = call(&e, &key, "POST", "/api/sync/spazi", Some(json!({ "id": space }))).await;
    assert_eq!(s, StatusCode::CREATED);

    // Il lotto con i file veri: tutti accettati.
    let voci: Vec<Value> = files.iter().map(|(k, d)| json!({ "chiave": k, "base": 0, "dati": b64(d) })).collect();
    let (s, v) = call(&e, &key, "POST", &format!("/api/sync/spazi/{space}/invia"), Some(json!({ "voci": voci }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    for esito in v["esiti"].as_array().unwrap() {
        assert_eq!(esito["esito"], "ok", "{esito}");
    }
    // Sul server non c'è testo in chiaro.
    let blob = e.dir.path().join("sync");
    for needle in ["ghiacciaio", "Romanzo segreto", "capitolo", "GIF89a"] {
        assert!(grep(&blob, needle).is_empty(), "«{needle}» in chiaro sul server");
    }

    // Un secondo dispositivo: le modifiche da zero, poi i file con «scarica».
    let (_, key2) = {
        let anna = e.users.find("anna").unwrap();
        e.users.create_api_key(anna.id, "fisso").unwrap()
    };
    let (_, m) = call(&e, &key2, "GET", &format!("/api/sync/spazi/{space}/modifiche?da=0"), None).await;
    let keys: Vec<String> = m["voci"].as_array().unwrap().iter().map(|x| x["chiave"].as_str().unwrap().to_owned()).collect();
    assert_eq!(keys.len(), files.len());
    let (_, got) = call(&e, &key2, "POST", &format!("/api/sync/spazi/{space}/scarica"), Some(json!({ "chiavi": keys }))).await;
    for (k, d) in &files {
        let item = got["voci"].as_array().unwrap().iter().find(|x| x["chiave"] == json!(k)).unwrap();
        assert_eq!(base64::engine::general_purpose::STANDARD.decode(item["dati"].as_str().unwrap()).unwrap(), *d, "{k}");
    }
    let cursor = m["seq"].as_u64().unwrap();

    // Conflitto: il secondo dispositivo scrive su una base vecchia.
    let (obj_key, obj) = files.iter().find(|(k, _)| k.starts_with("objects/")).unwrap().clone();
    let rev = |k: &str| {
        m["voci"].as_array().unwrap().iter().find(|x| x["chiave"] == json!(k)).unwrap()["rev"].as_u64().unwrap()
    };
    let base = rev(&obj_key);
    let mut changed: Value = serde_json::from_slice(&obj).unwrap();
    changed["cifrato"]["generazione"] = json!(1);
    let changed = serde_json::to_vec(&changed).unwrap();
    let uri = format!("/api/sync/spazi/{space}/file?chiave={obj_key}&base={base}");
    let (s, b, _) = raw(&e, &key, "PUT", &uri, Body::from(changed.clone()), false).await;
    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    let (s, v) = {
        let (s, b, _) = raw(&e, &key2, "PUT", &uri, Body::from(obj.clone()), false).await;
        (s, serde_json::from_slice::<Value>(&b).unwrap())
    };
    assert_eq!((s, v["error"].as_str()), (StatusCode::CONFLICT, Some("conflict")), "{v}");
    let now: u64 = v["details"][0].as_str().unwrap().parse().unwrap();
    // Il secondo dispositivo rilegge la versione del server (con l'ETag) e riprova.
    let (_, dati, etag) = raw(&e, &key2, "GET", &format!("/api/sync/spazi/{space}/file?chiave={obj_key}"), Body::empty(), false).await;
    assert_eq!((dati, etag), (changed, format!("\"{now}\"")));

    // Attesa lunga: risponde appena un altro dispositivo scrive.
    let e2 = Env { dir: tempfile::tempdir().unwrap(), state: e.state.clone(), users: Arc::clone(&e.users) };
    let waiter = {
        let (st, k) = (e2.state.clone(), key2.clone());
        tokio::spawn(async move {
            let env = Env { dir: tempfile::tempdir().unwrap(), state: st, users: e2.users };
            let t = std::time::Instant::now();
            let (_, m) = call(&env, &k, "GET", &format!("/api/sync/spazi/{space}/modifiche?da={now}&attesa=20"), None).await;
            (m, t.elapsed())
        })
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    let del = format!("/api/sync/spazi/{space}/file?chiave={obj_key}&base={now}");
    let (s, _) = call(&e, &key, "DELETE", &del, None).await;
    assert_eq!(s, StatusCode::OK);
    let (m2, waited) = waiter.await.unwrap();
    assert!(waited < Duration::from_secs(10), "{waited:?}");
    assert_eq!(m2["voci"][0]["eliminato"], json!(true), "{m2}");
    assert!(cursor < m2["seq"].as_u64().unwrap());

    // Lo stato: lo spazio, con la quota usata.
    let (_, st) = call(&e, &key, "GET", "/api/sync/stato", None).await;
    assert_eq!(st["spazi"][0]["id"], json!(space));
    assert!(st["usato"].as_u64().unwrap() > 0);
}

/// A plaintext (non-encrypted) file upload is rejected and never written to disk.
#[tokio::test]
async fn testo_in_chiaro_rifiutato() {
    let e = env();
    let (_, key) = account(&e, "anna");
    let space = Uuid::now_v7();
    call(&e, &key, "POST", "/api/sync/spazi", Some(json!({ "id": space }))).await;
    let id = Uuid::now_v7();
    let plain = json!({ "format": 2, "id": id, "type": "capitolo", "fields": { "titolo": "Uno" }, "body": [] }).to_string();
    let (s, b, _) =
        raw(&e, &key, "PUT", &format!("/api/sync/spazi/{space}/file?chiave=objects/{id}.json&base=0"), Body::from(plain), false).await;
    let v: Value = serde_json::from_slice(&b).unwrap();
    assert_eq!((s, v["error"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("rejected")), "{v}");
    assert!(grep(&e.dir.path().join("sync"), "Uno").is_empty());
}

/// Membership and roles, versioned keyrings, public keys, and a deleted account's
/// space disappearing for other members.
#[tokio::test]
async fn membri_portachiavi_chiavi_e_account_eliminato() {
    let e = env();
    let (anna, ka) = account(&e, "anna");
    let (bruno, kb) = account(&e, "bruno");
    let space = Uuid::now_v7();
    call(&e, &ka, "POST", "/api/sync/spazi", Some(json!({ "id": space }))).await;
    // Bruno non vede lo spazio finché Anna non lo aggiunge.
    let (s, _) = call(&e, &kb, "GET", &format!("/api/sync/spazi/{space}/modifiche"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = call(&e, &kb, "PUT", &format!("/api/sync/spazi/{space}/membri/{bruno}"), Some(json!({ "ruolo": "editor" }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "chi non è membro non sa nemmeno che lo spazio c'è");
    let (s, _) = call(&e, &ka, "PUT", &format!("/api/sync/spazi/{space}/membri/{bruno}"), Some(json!({ "ruolo": "lettore" }))).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = call(&e, &ka, "PUT", &format!("/api/sync/spazi/{space}/membri/{}", Uuid::now_v7()), Some(json!({ "ruolo": "lettore" }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "persona che non esiste");
    let (_, m) = call(&e, &kb, "GET", &format!("/api/sync/spazi/{space}/membri"), None).await;
    assert_eq!(m.as_array().unwrap().len(), 2);
    assert_eq!(m[1]["nome"], json!("bruno"));
    let (_, st) = call(&e, &kb, "GET", "/api/sync/stato", None).await;
    assert_eq!(st["spazi"][0]["ruolo"], json!("lettore"));

    // Portachiavi con versione.
    let (s, _) = call(&e, &ka, "GET", "/api/sync/portachiavi", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, b, _) = raw(&e, &ka, "PUT", "/api/sync/portachiavi?base=0", Body::from(r#"{"formato":1}"#), false).await;
    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    let (s, _, _) = raw(&e, &ka, "PUT", "/api/sync/portachiavi?base=0", Body::from(r#"{"formato":1}"#), false).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, b, etag) = raw(&e, &ka, "GET", "/api/sync/portachiavi", Body::empty(), false).await;
    assert_eq!((s, b.as_slice()), (StatusCode::OK, br#"{"formato":1}"#.as_slice()));
    assert!(!etag.is_empty());
    // Bruno non legge il portachiavi di Anna: ognuno il suo.
    let (s, _) = call(&e, &kb, "GET", "/api/sync/portachiavi", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Chiave pubblica: Anna la pubblica, Bruno la legge.
    let pubkey = vec![3u8; 1216];
    let (s, _) = call(&e, &ka, "PUT", "/api/sync/chiave-pubblica", Some(json!({ "alg": "x-wing", "chiave": b64(&pubkey) }))).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, k) = call(&e, &kb, "GET", &format!("/api/sync/chiavi/{anna}"), None).await;
    assert_eq!(k["chiave"], json!(b64(&pubkey)));

    // Account di Anna eliminato: il suo spazio sparisce anche per Bruno.
    e.users.request_deletion(anna, "neve sul rifugio", "anna").unwrap();
    let (_, kadmin) = account_as(&e, "carla", true);
    let (s, v) = call(&e, &kadmin, "POST", &format!("/api/users/{anna}/elimina-subito"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (_, st) = call(&e, &kb, "GET", "/api/sync/stato", None).await;
    assert_eq!(st["spazi"], json!([]));
    let (s, _) = call(&e, &kb, "GET", &format!("/api/sync/chiavi/{anna}"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

/// Recursively searches a directory and returns the paths of the files whose content contains
/// `needle` (used to assert that no plaintext ever lands in the sync store).
fn grep(dir: &std::path::Path, needle: &str) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return out };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(grep(&p, needle));
        } else if std::fs::read(&p).unwrap().windows(needle.len()).any(|w| w == needle.as_bytes()) {
            out.push(p);
        }
    }
    out
}

/// Un corpo che arriva a pezzi e senza lunghezza dichiarata (come una richiesta `chunked`): chi
/// tiene il `Sender` decide quando finisce. Il canale ha posto per un solo pezzo, così un secondo
/// `send` torna solo quando il gestore ha cominciato a leggere il corpo.
fn corpo_a_pezzi() -> (tokio::sync::mpsc::Sender<Vec<u8>>, Body) {
    let (tx, rx) = tokio::sync::mpsc::channel::<Vec<u8>>(1);
    let pezzi = futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|c| (Ok::<_, std::io::Error>(axum::body::Bytes::from(c)), rx))
    });
    (tx, Body::from_stream(pezzi))
}

/// Una richiesta JSON con la chiave, da mandare anche in un altro task: `(stato, corpo)`.
async fn manda(state: AppState, key: String, uri: String, body: Body) -> (StatusCode, Value) {
    let req = Request::post(uri)
        .header(header::AUTHORIZATION, format!("Bearer {key}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(body)
        .unwrap();
    let resp = router(state).oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// Revisione EN 1.1: le richieste con un corpo grande passano poche alla volta (qui una). Una
/// seconda aspetta che la prima finisca e poi passa; se l'attesa scade risponde 503 con un
/// messaggio tradotto. Le richieste piccole (lunghezza nota, sotto la soglia) non aspettano.
#[tokio::test]
async fn richieste_grandi_in_coda() {
    let mut e = env();
    let (_, key) = account(&e, "anna");
    let space = Uuid::now_v7();
    call(&e, &key, "POST", "/api/sync/spazi", Some(json!({ "id": space }))).await;
    let uri = format!("/api/sync/spazi/{space}/invia");

    // Attesa breve: la seconda richiesta grande rinuncia.
    e.state = e.state.clone().with_richieste_grandi(1, Duration::from_millis(200));
    let (tx, body) = corpo_a_pezzi();
    let prima = tokio::spawn(manda(e.state.clone(), key.clone(), uri.clone(), body));
    tx.send(b"{\"voci\":".to_vec()).await.unwrap();
    // Torna quando il primo pezzo è stato letto: la prima richiesta tiene il posto.
    tx.send(b" ".to_vec()).await.unwrap();

    let (tx2, body2) = corpo_a_pezzi();
    tx2.send(b"{\"voci\":[]}".to_vec()).await.unwrap();
    drop(tx2);
    let (s, v) = manda(e.state.clone(), key.clone(), uri.clone(), body2).await;
    assert_eq!((s, v["error"].as_str()), (StatusCode::SERVICE_UNAVAILABLE, Some("busy")), "{v}");
    assert!(v["message"].as_str().is_some_and(|m| m.contains("richieste")), "{v}");

    // Una richiesta piccola passa subito, anche col posto occupato.
    let (s, v) = call(&e, &key, "POST", &uri, Some(json!({ "voci": [] }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");

    tx.send(b"[]}".to_vec()).await.unwrap();
    drop(tx);
    let (s, v) = prima.await.unwrap();
    assert_eq!(s, StatusCode::OK, "{v}");

    // Attesa lunga: la seconda richiesta (grande, legittima) aspetta e poi passa.
    e.state = e.state.clone().with_richieste_grandi(1, Duration::from_secs(20));
    let (tx, body) = corpo_a_pezzi();
    let prima = tokio::spawn(manda(e.state.clone(), key.clone(), uri.clone(), body));
    tx.send(b"{\"voci\":".to_vec()).await.unwrap();
    tx.send(b" ".to_vec()).await.unwrap();

    // Due MB di spazi dentro il JSON: lunghezza nota, ma sopra la soglia.
    let mut grande = b"{\"voci\":[]".to_vec();
    grande.resize(2 * 1024 * 1024, b' ');
    grande.push(b'}');
    let seconda = tokio::spawn(manda(e.state.clone(), key.clone(), uri.clone(), Body::from(grande)));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!seconda.is_finished(), "la seconda richiesta grande deve aspettare la prima");

    tx.send(b"[]}".to_vec()).await.unwrap();
    drop(tx);
    assert_eq!(prima.await.unwrap().0, StatusCode::OK);
    let (s, v) = seconda.await.unwrap();
    assert_eq!(s, StatusCode::OK, "{v}");
}

/// Revisione EN 1.1, sul server: oltre il limite del lotto (base64 e JSON compresi) la richiesta
/// è rifiutata con 413 senza arrivare al gestore; le route grandi dell'app (importazione,
/// pacchetti, caratteri, immagini) sul server non ci sono proprio.
#[tokio::test]
async fn corpo_oltre_il_limite_rifiutato_sul_server() {
    let e = env();
    let (_, key) = account(&e, "anna");
    let space = Uuid::now_v7();
    call(&e, &key, "POST", "/api/sync/spazi", Some(json!({ "id": space }))).await;

    let limite = cs_web::MAX_LOTTO * 4 / 3 + 1024 * 1024;
    let mut troppo = b"{\"voci\":[]".to_vec();
    troppo.resize(limite + 1, b' ');
    troppo.push(b'}');
    let (s, _) = manda(e.state.clone(), key.clone(), format!("/api/sync/spazi/{space}/invia"), Body::from(troppo)).await;
    assert_eq!(s, StatusCode::PAYLOAD_TOO_LARGE);

    for uri in [
        "/api/import".to_owned(),
        "/api/import/uploads/x".to_owned(),
        "/api/import/x/images".to_owned(),
        format!("/api/spaces/{space}/pacchetto"),
        format!("/api/spaces/{space}/media"),
        "/api/export/caratteri".to_owned(),
    ] {
        let (s, _) = manda(e.state.clone(), key.clone(), uri.clone(), Body::from("{}")).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{uri}");
    }
}
