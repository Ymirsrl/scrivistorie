//! Document sharing (phase 10.8b), against a real server: Anna (two computers) shares a
//! chapter (with its scenes) with Bruno. Bruno sees only that branch, edits it as an editor,
//! adds a scene of his own and comments as a commentator; the server does not let him read
//! the rest. When the chapter is revoked, the server gives him nothing more and the later
//! versions have a new key.
//!
//! These integration tests spin up a real server in a temporary directory and real apps,
//! link them, and exercise the full sync loop: sharing with roles, encrypted spaces with
//! images, whole-space sharing and the export permission, transfer (of spaces and documents),
//! history reaching recipients, and defence against a hostile server that forges share files
//! or replays old versions.

#![allow(dead_code)]

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use cs_core::{Actor, AllowAll, Core, NewObject, Op};
use cs_model::{Block, Segment, Uuid};
use cs_sync::{Limiti, SyncStore};
use cs_web::cifratura::CryptoState;
use cs_web::collegamento::LinkState;
use cs_web::{router, AppState, AuthConfig, ExportConfig, Users};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

const TOKEN: &str = "t";
const PW: &str = "la neve sul tetto della baita";

/// A running real server (see [`server`]) and the handles to its backing stores, used to
/// inspect and corrupt the state from the tests.
struct Server {
    /// The server's temporary data directory.
    dir: tempfile::TempDir,
    /// The server's account store.
    users: Arc<Users>,
    /// The server's sync store (spaces, files, keys).
    sync: Arc<SyncStore>,
    /// The base URL of the HTTP server.
    url: String,
}

/// Starts a real server in a temporary directory on a random port and returns a handle to
/// it. The server keeps running in the background (served by tokio) until dropped.
async fn server() -> Server {
    let dir = tempfile::tempdir().unwrap();
    let auth = AuthConfig { token: None, allowed_origins: Vec::new() };
    let users = Arc::new(Users::open(dir.path()).unwrap());
    let sync = Arc::new(SyncStore::open(&dir.path().join("sync"), Limiti::default()).unwrap());
    let state = AppState::with_workspace(None, Arc::new(auth), None, false).with_users(Arc::clone(&users)).with_sync(Arc::clone(&sync));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
    Server { dir, users, sync, url }
}

/// A local app under test: its temporary data directory and the app state behind the HTTP
/// router.
struct App {
    /// The app's temporary data directory.
    dir: tempfile::TempDir,
    /// The app state (core, HTTP state, keyring and links).
    state: AppState,
}

/// A local app (core, HTTP state, keyring and links) in a fresh temporary directory, with
/// the test [`TOKEN`] as its authentication token.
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

impl App {
    /// The core of this app.
    fn core(&self) -> Arc<Core> {
        self.state.core()
    }

    /// Fetches `uri` with the test token and returns the page as a string (for the `/ui/…`
    /// HTML routes).
    async fn html(&self, uri: &str) -> String {
        let req = Request::builder().uri(uri).header(header::AUTHORIZATION, format!("Bearer {TOKEN}")).body(Body::empty()).unwrap();
        let resp = router(self.state.clone()).oneshot(req).await.unwrap();
        String::from_utf8_lossy(&resp.into_body().collect().await.unwrap().to_bytes()).into_owned()
    }

    /// Sends a request (method, uri, optional JSON body) with the test token and returns the
    /// status and the parsed body (`Null` when the body is not JSON).
    async fn call(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(uri).header(header::AUTHORIZATION, format!("Bearer {TOKEN}"));
        let body = match body {
            Some(v) => {
                req = req.header(header::CONTENT_TYPE, "application/json");
                Body::from(v.to_string())
            }
            None => Body::empty(),
        };
        let resp = router(self.state.clone()).oneshot(req.body(body).unwrap()).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    /// One sync round-trip (`POST /api/sincro/ora`), which must succeed; returns its answer.
    async fn sync(&self) -> Value {
        let (s, v) = self.call("POST", "/api/sincro/ora", None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }

    /// The text of the paragraphs of an object (each block walked to its plain text).
    fn texts(&self, space: Uuid, id: Uuid) -> Vec<String> {
        let o = self.core().get_object(&Actor::local(), space, id).unwrap().object;
        o.body.iter().flatten().map(|b| {
            let mut s = String::new();
            b.walk(&mut |_, seg| s.push_str(&cs_model::plain_text(seg.unwrap_or_default())));
            s
        }).collect()
    }

    /// Replaces the text of the paragraph at `index` of the object with `text` (its other
    /// attributes kept). Panics on a core error.
    fn edit(&self, space: Uuid, id: Uuid, index: usize, text: &str) {
        let core = self.core();
        let o = core.get_object(&Actor::local(), space, id).unwrap().object;
        let old = &o.body.as_ref().unwrap()[index];
        let block = Block { id: old.id, ..Block::paragraph(vec![Segment::text(text)]) };
        core.apply_ops(&Actor::local(), space, id, vec![Op::UpdateBlock { id: old.id, base: old.hash(), block }]).unwrap();
    }
}

/// Links `a` to `s` as `user` and opens its keyring: asks for a link, makes the server accept
/// it for `user`, waits for the handshake, then opens the keyring with the shared password.
async fn link(a: &App, s: &Server, user: Uuid) {
    let (st, p) = a.call("POST", "/api/collegamento", Some(json!({ "server": s.url, "dispositivo": "prova" }))).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    s.users.confirm_link(p["codice"].as_str().unwrap(), user, true).unwrap();
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let (_, v) = a.call("GET", "/api/collegamento", None).await;
        if v["collegato"] == json!(true) {
            tokio::time::sleep(Duration::from_millis(600)).await;
            let (st, v) = a.call("POST", "/api/portachiavi/apri", Some(json!({ "password": PW }))).await;
            assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
            return;
        }
    }
    panic!("collegamento non arrivato");
}

/// Recursively finds the files under `dir` whose bytes contain `needle`; the tests use it to
/// prove that some plaintext never reaches the disk.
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

/// Creates a chapter object with the given title and paragraphs; returns its id.
fn doc(core: &Core, space: Uuid, title: &str, paras: &[&str]) -> Uuid {
    let o: NewObject = serde_json::from_value(json!({ "type": "capitolo", "fields": { "titolo": title } })).unwrap();
    let id = core.create_object(&Actor::local(), space, o).unwrap().object.id;
    let mut after = None;
    for p in paras {
        let b = Block::paragraph(vec![Segment::text(*p)]);
        let bid = b.id;
        core.apply_ops(&Actor::local(), space, id, vec![Op::InsertBlock { after, block: b }]).unwrap();
        after = Some(bid);
    }
    id
}


/// The space entry with `id` in a `/api/sincro` response value, or `null`.
fn space_of(v: &Value, id: Uuid) -> Value {
    v["spazi"].as_array().unwrap().iter().find(|x| x["id"] == json!(id)).cloned().unwrap_or(Value::Null)
}


/// Creates a scene object under `parent` with the given title and one paragraph; returns its
/// id.
fn child(core: &Core, space: Uuid, parent: Uuid, title: &str, para: &str) -> Uuid {
    let o: NewObject = serde_json::from_value(json!({ "type": "scena", "parent": parent, "fields": { "titolo": title } })).unwrap();
    let id = core.create_object(&Actor::local(), space, o).unwrap().object.id;
    let b = Block::paragraph(vec![Segment::text(para)]);
    core.apply_ops(&Actor::local(), space, id, vec![Op::InsertBlock { after: None, block: b }]).unwrap();
    id
}

/// Whether `core` can load the object `id` in `space` (as its local actor).
fn has(core: &Core, space: Uuid, id: Uuid) -> bool {
    core.get_object(&Actor::local(), space, id).is_ok()
}

/// The `cifrato.generazione` field of an object file's JSON (the encryption generation).
fn header_generation(bytes: &[u8]) -> u64 {
    let v: Value = serde_json::from_slice(bytes).unwrap();
    v["cifrato"]["generazione"].as_u64().unwrap()
}

/// Anna shares a chapter (with its scene) with Bruno on a real server: he edits it, then
/// comments as a commentator, and when Anna revokes the chapter a new key is issued and
/// Bruno's copy is deleted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn anna_condivide_un_capitolo_con_bruno() {
    let s = server().await;
    let new_account = |u: &'static str, n: &'static str| {
        let inv = s.users.create_invite(None, false).unwrap();
        s.users.accept_invite(&inv, &cs_users::NewAccount { username: u, name: n, email: "", password: PW }).unwrap().0
    };
    let anna = new_account("anna", "Anna");
    let bruno = new_account("bruno", "Bruno");

    // Anna: uno spazio con due capitoli; il primo ha una scena.
    let a = app();
    let (st, _) = a.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&a, &s, anna.id).await;
    let ca = a.core();
    let saga = ca.create_space(&Actor::local(), "La saga del passo").unwrap().id;
    let cap1 = doc(&ca, saga, "Il valico", &["Il vento fischiava sul valico."]);
    let scena1 = child(&ca, saga, cap1, "La bufera", "Arrivò la bufera.");
    let cap2 = doc(&ca, saga, "Il segreto", &["Nessuno doveva saperlo."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");

    // L'altro computer di Anna ha tutto lo spazio.
    let a2 = app();
    link(&a2, &s, anna.id).await;
    let (st, v) = a2.call("POST", &format!("/api/sincro/scarica/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");

    // Bruno, collegato.
    let b = app();
    let (st, _) = b.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&b, &s, bruno.id).await;
    for _ in 0..40 {
        if s.sync.chiave_pubblica(bruno.id).unwrap().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    // Anna condivide il primo capitolo (con la sua scena) con Bruno, da editor.
    let url = format!("/api/sincro/spazi/{saga}/oggetti/{cap1}/persone");
    let (st, v) = a.call("POST", &url, Some(json!({ "nome": "bruno", "ruolo": "editor" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["prima_volta"], json!(true), "{v}");
    let (_, v) = a.call("GET", &url, None).await;
    assert_eq!(v["persone"][0]["username"], json!("bruno"), "{v}");
    assert_eq!(v["persone"][0]["da_qui"], json!(true), "{v}");
    let (_, v) = a.call("GET", &format!("/api/sincro/spazi/{saga}/oggetti/{scena1}/persone"), None).await;
    assert_eq!((v["persone"][0]["da_qui"].as_bool(), v["persone"][0]["da"].as_str()), (Some(false), Some("Il valico")), "{v}");

    // Bruno vede «Il valico» (il nome viene dal file di condivisione) e lo scarica.
    let (_, v) = b.call("GET", "/api/sincro", None).await;
    let r = space_of(&v, saga);
    assert_eq!((r["nome"].as_str(), r["ruolo"].as_str(), r["documenti"].as_bool()), (Some("Il valico"), Some("editor"), Some(true)), "{v}");
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let cb = b.core();
    assert_eq!(b.texts(saga, cap1), ["Il vento fischiava sul valico."]);
    assert_eq!(b.texts(saga, scena1), ["Arrivò la bufera."]);
    assert!(!has(&cb, saga, cap2), "l'altro capitolo non arriva");
    // Il server non lascia leggere a Bruno ciò che non è condiviso, e non legge niente.
    assert!(s.sync.leggi(bruno.id, saga, &format!("objects/{cap2}.json")).is_err());
    assert!(s.sync.leggi(bruno.id, saga, "space.json").is_err());
    for secret in ["valico", "bufera", "segreto", "La saga"] {
        assert!(grep(&s.dir.path().join("sync"), secret).is_empty(), "«{secret}» in chiaro sul server");
    }

    // Bruno scrive nella scena: Anna riceve, sui due computer.
    b.edit(saga, scena1, 0, "Arrivò la bufera, scrisse Bruno.");
    b.sync().await;
    a.sync().await;
    a2.sync().await;
    assert_eq!(a.texts(saga, scena1), ["Arrivò la bufera, scrisse Bruno."]);
    assert_eq!(a2.texts(saga, scena1), ["Arrivò la bufera, scrisse Bruno."]);

    // Anna aggiunge una scena al capitolo: arriva a Bruno (il file di condivisione si
    // aggiorna da solo).
    let scena2 = child(&ca, saga, cap1, "Il rifugio", "Trovarono il rifugio.");
    a.sync().await;
    b.sync().await;
    assert_eq!(b.texts(saga, scena2), ["Trovarono il rifugio."]);

    // Bruno aggiunge una scena sua: cifrata con la chiave della condivisione, Anna la apre (su
    // tutti e due i computer) e la sua risposta torna a Bruno.
    let scena3 = child(&cb, saga, cap1, "La discesa", "Scesero all'alba.");
    b.sync().await;
    a.sync().await;
    a2.sync().await;
    assert_eq!(a.texts(saga, scena3), ["Scesero all'alba."]);
    assert_eq!(a2.texts(saga, scena3), ["Scesero all'alba."]);
    let figli = |c: &Core| c.get_object(&Actor::local(), saga, cap1).unwrap().object.rel[cs_model::REL_CHILDREN].len();
    assert_eq!(figli(&ca), 3);
    a.edit(saga, scena3, 0, "Scesero all'alba, corresse Anna.");
    a.sync().await;
    b.sync().await;
    assert_eq!(b.texts(saga, scena3), ["Scesero all'alba, corresse Anna."]);
    let (_, v) = a.call("GET", "/api/sincro", None).await;
    assert_eq!(space_of(&v, saga)["allarmi"], json!([]), "nessun allarme: {v}");

    // Da commentatore: Bruno commenta, il testo resta in sola lettura qui.
    let (st, v) = a.call("PUT", &format!("/api/sincro/spazi/{saga}/condivisioni/{}", bruno.id), Some(json!({ "ruolo": "commentatore" }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
    b.sync().await;
    let blocco = cb.get_object(&Actor::local(), saga, cap1).unwrap().object.body.unwrap()[0].id;
    let (st, v) = b
        .call("POST", &format!("/api/spaces/{saga}/comments"), Some(json!({ "blocco": blocco, "body": [Block::paragraph(vec![Segment::text("Bellissimo inizio!")])] })))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let commento: Uuid = v["object"]["id"].as_str().unwrap().parse().unwrap();
    let o = cb.get_object(&Actor::local(), saga, cap1).unwrap().object;
    let old = o.body.as_ref().unwrap()[0].clone();
    let op = Op::UpdateBlock { id: old.id, base: old.hash(), block: Block { id: old.id, ..Block::paragraph(vec![Segment::text("No")]) } };
    let (st, _) = b.call("POST", &format!("/api/spaces/{saga}/ops"), Some(json!({ "object": cap1, "ops": [op] }))).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "da commentatore il testo non si cambia");
    b.sync().await;
    a.sync().await;
    assert!(has(&ca, saga, commento), "il commento di Bruno arriva ad Anna");

    // Anna toglie il capitolo a Bruno: il server non gli dà più niente, e le versioni dopo
    // hanno una chiave nuova (generazione 1).
    let (st, v) = a.call("DELETE", &format!("/api/sincro/spazi/{saga}/oggetti/{cap1}/persone/{}", bruno.id), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(s.sync.stato(bruno.id).unwrap().spazi.is_empty());
    let got = s.sync.leggi(anna.id, saga, &format!("objects/{cap1}.json")).unwrap();
    assert_eq!(header_generation(&got.dati), 1, "chiave nuova per ciò che Bruno poteva aprire");
    a2.sync().await;
    a2.edit(saga, cap1, 0, "Il vento taceva.");
    a2.sync().await;
    a.sync().await;
    assert_eq!(a.texts(saga, cap1), ["Il vento taceva."]);
    // Bruno: avvisato (le finestre aperte lo dicono), e la copia qui si elimina.
    let mut events = cb.subscribe();
    b.sync().await;
    let (_, v) = b.call("GET", "/api/sincro", None).await;
    assert!(v["spazi"].as_array().unwrap().iter().all(|x| x["id"] != json!(saga)), "lo spazio non c'è più: {v}");
    let revoked = std::iter::from_fn(|| events.try_recv().ok()).find(|e| matches!(e, cs_core::Event::AccessRevoked { .. }));
    match revoked {
        Some(cs_core::Event::AccessRevoked { space, whole, deleted, owner, .. }) => {
            assert_eq!((space, whole, deleted, owner.as_deref()), (saga, true, true, Some("Anna")));
        }
        other => panic!("nessun avviso: {other:?}"),
    }
    assert!(!has(&cb, saga, cap1) && !has(&cb, saga, scena1), "la copia di Bruno non c'è più");
    assert!(cb.space_meta_for_sync(saga).is_err(), "nemmeno lo spazio");
}

/// Removing one of two shared documents when the local state is behind the server: the
/// server's version wins, the recipient is warned and that document's copy is deleted; the
/// other one stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn togliere_un_documento_con_lo_stato_indietro() {
    let s = server().await;
    let new_account = |u: &'static str, n: &'static str| {
        let inv = s.users.create_invite(None, false).unwrap();
        s.users.accept_invite(&inv, &cs_users::NewAccount { username: u, name: n, email: "", password: PW }).unwrap().0
    };
    let anna = new_account("anna", "Anna");
    let bruno = new_account("bruno", "Bruno");
    let a = app();
    let (st, _) = a.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&a, &s, anna.id).await;
    let ca = a.core();
    let saga = ca.create_space(&Actor::local(), "Racconti").unwrap().id;
    let uno = doc(&ca, saga, "Il primo", &["Uno."]);
    let figlio = child(&ca, saga, uno, "Dentro il primo", "Uno e mezzo.");
    let due = doc(&ca, saga, "Il secondo", &["Due."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let b = app();
    let (st, _) = b.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&b, &s, bruno.id).await;
    for _ in 0..40 {
        if s.sync.chiave_pubblica(bruno.id).unwrap().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    for d in [uno, due] {
        let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}/oggetti/{d}/persone"), Some(json!({ "nome": "bruno", "ruolo": "lettore" }))).await;
        assert_eq!(st, StatusCode::OK, "{v}");
    }
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let cb = b.core();
    assert!(has(&cb, saga, uno) && has(&cb, saga, figlio) && has(&cb, saga, due));

    // Lo stato di Anna ricorda una versione vecchia del file di condivisione di Bruno.
    let path = ca.data_dir().join("sync").join(format!("{saga}.json"));
    let mut state: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let key = format!("condivisioni/{}.json", bruno.id);
    let rev = state["voci"][&key]["rev"].as_u64().unwrap();
    state["voci"][&key]["rev"] = json!(rev - 1);
    std::fs::write(&path, serde_json::to_vec(&state).unwrap()).unwrap();

    let (st, v) = a.call("DELETE", &format!("/api/sincro/spazi/{saga}/oggetti/{uno}/persone/{}", bruno.id), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let mut events = cb.subscribe();
    b.sync().await;
    let revoked = std::iter::from_fn(|| events.try_recv().ok()).find(|e| matches!(e, cs_core::Event::AccessRevoked { .. }));
    match revoked {
        Some(cs_core::Event::AccessRevoked { whole, deleted, ids, .. }) => {
            assert!(!whole && deleted && ids.contains(&uno) && ids.contains(&figlio), "{ids:?}");
        }
        other => panic!("nessun avviso: {other:?}"),
    }
    assert!(!has(&cb, saga, uno) && !has(&cb, saga, figlio), "il documento tolto non c'è più");
    assert!(has(&cb, saga, due), "l'altro resta");
    let trash = cb.list_spaces(&Actor::local()).unwrap().into_iter().find(|m| m.kind == cs_store::SpaceKind::Trash);
    assert!(trash.is_none_or(|t| t.trash.is_empty()), "niente nel cestino");
    // Un altro giro non rimanda niente come eliminazione, e il server ha ancora tutto.
    b.sync().await;
    assert!(s.sync.leggi(anna.id, saga, &format!("objects/{uno}.json")).is_ok());

    // Tolto anche l'ultimo, con lo stato di nuovo indietro: anche lo spazio se ne va.
    let mut state: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let rev = state["voci"][&key]["rev"].as_u64().unwrap();
    state["voci"][&key]["rev"] = json!(rev - 1);
    std::fs::write(&path, serde_json::to_vec(&state).unwrap()).unwrap();
    let (st, v) = a.call("DELETE", &format!("/api/sincro/spazi/{saga}/oggetti/{due}/persone/{}", bruno.id), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(s.sync.stato(bruno.id).unwrap().spazi.is_empty());
    b.sync().await;
    assert!(!has(&cb, saga, due));
    assert!(cb.space_meta_for_sync(saga).is_err());
}

/// A tiny PNG (base64) for the first image in the image tests.
const PNG_A: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
/// Another tiny PNG (base64), different from [`PNG_A`].
const PNG_B: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";

/// Decodes a PNG image from a base64 string.
fn png(b64: &str) -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.decode(b64).unwrap()
}

/// Appends a new image block to the object (`bytes` stored as a media file first) and returns
/// the image's file name in the space.
fn add_image(core: &Core, space: Uuid, id: Uuid, bytes: &[u8]) -> String {
    let info = core.put_media(&Actor::local(), space, bytes).unwrap();
    let o = core.get_object(&Actor::local(), space, id).unwrap().object;
    let after = o.body.as_ref().and_then(|b| b.last()).map(|b| b.id);
    let block: Block = serde_json::from_value(json!({ "id": Uuid::now_v7(), "type": "image", "src": info.src })).unwrap();
    core.apply_ops(&Actor::local(), space, id, vec![Op::InsertBlock { after, block }]).unwrap();
    info.src.trim_start_matches("media/").to_owned()
}

/// A document of an encrypted space with images: Bruno receives it encrypted (with a key of
/// his own) together with the image, both add images that reach the other side, Anna later
/// removes Carla, and Bruno gets the new key and keeps syncing; leaving on his own deletes
/// nothing locally.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn documento_di_uno_spazio_cifrato_con_le_immagini() {
    let s = server().await;
    let new_account = |u: &'static str, n: &'static str| {
        let inv = s.users.create_invite(None, false).unwrap();
        s.users.accept_invite(&inv, &cs_users::NewAccount { username: u, name: n, email: "", password: PW }).unwrap().0
    };
    let anna = new_account("anna", "Anna");
    let bruno = new_account("bruno", "Bruno");
    let a = app();
    let (st, _) = a.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&a, &s, anna.id).await;
    let b = app();
    let (st, _) = b.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&b, &s, bruno.id).await;
    for _ in 0..40 {
        if s.sync.chiave_pubblica(bruno.id).unwrap().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    // Uno spazio cifrato con una pagina che ha un'immagine, e un'altra pagina.
    let (st, v) = a.call("POST", "/api/spaces", Some(json!({ "name": "Diario", "cifrato": true }))).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let diario = v["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    let ca = a.core();
    let pagina = doc(&ca, diario, "Pagina del lago", &["Il lago ghiacciato."]);
    let img_a = add_image(&ca, diario, pagina, &png(PNG_A));
    let altra = doc(&ca, diario, "Pagina privata", &["Solo per me."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{diario}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{diario}/oggetti/{pagina}/persone"), Some(json!({ "nome": "bruno", "ruolo": "editor" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");

    // Bruno la scarica: cifrata anche sul suo disco (con una chiave sua), con l'immagine.
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{diario}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let cb = b.core();
    assert!(cb.space_meta_for_sync(diario).unwrap().cifratura.is_some(), "cifrato anche qui");
    assert_eq!(b.texts(diario, pagina)[0], "Il lago ghiacciato.");
    assert!(!has(&cb, diario, altra));
    assert!(grep(&b.dir.path().join("dati"), "ghiacciato").is_empty(), "cifrato sul disco di Bruno");
    assert_eq!(cb.read_media_for_sync(diario, &img_a).unwrap().unwrap(), png(PNG_A));

    // Bruno aggiunge un'immagine sua: arriva ad Anna.
    let img_b = add_image(&cb, diario, pagina, &png(PNG_B));
    b.sync().await;
    a.sync().await;
    assert_eq!(ca.read_media_for_sync(diario, &img_b).unwrap().unwrap(), png(PNG_B));
    let o = ca.get_object(&Actor::local(), diario, pagina).unwrap().object;
    assert_eq!(o.body.unwrap().len(), 3, "testo e due immagini");
    for needle in ["ghiacciato", "Solo per me", "Diario", "lago"] {
        assert!(grep(&s.dir.path().join("sync"), needle).is_empty(), "«{needle}» in chiaro sul server");
    }
    let (_, v) = a.call("GET", "/api/sincro", None).await;
    assert_eq!(space_of(&v, diario)["allarmi"], json!([]), "{v}");

    // Carla vede tutto lo spazio; poi Anna la toglie: lo spazio ha una chiave nuova, e con lei
    // la chiave della condivisione di Bruno, che la riceve e continua.
    let carla = new_account("carla", "Carla");
    let c = app();
    let (st, _) = c.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&c, &s, carla.id).await;
    for _ in 0..40 {
        if s.sync.chiave_pubblica(carla.id).unwrap().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{diario}/persone"), Some(json!({ "nome": "carla", "ruolo": "lettore" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = a.call("DELETE", &format!("/api/sincro/spazi/{diario}/persone/{}", carla.id), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    a.edit(diario, pagina, 0, "Il lago si sciolse.");
    a.sync().await;
    b.sync().await;
    assert_eq!(b.texts(diario, pagina)[0], "Il lago si sciolse.", "Bruno segue con la chiave nuova");
    b.edit(diario, pagina, 0, "Il lago si sciolse in fretta.");
    b.sync().await;
    a.sync().await;
    assert_eq!(a.texts(diario, pagina)[0], "Il lago si sciolse in fretta.");

    // Bruno esce da solo: il server non gli dà più niente, la copia resta.
    let (st, v) = b.call("DELETE", &format!("/api/sincro/spazi/{diario}/condivisioni/{}", bruno.id), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(s.sync.stato(bruno.id).unwrap().spazi.is_empty());
    assert_eq!(b.texts(diario, pagina)[0], "Il lago si sciolse in fretta.");
    a.sync().await;
    let (_, v) = a.call("GET", "/api/sincro", None).await;
    assert_eq!(space_of(&v, diario)["condivisi"], json!(0), "{v}");
}

/// Different roles on different documents: Bruno edits the first, cannot edit or comment the
/// second (reader) nor edit the third (commentator), but edits the scene inside the second;
/// raising the second's role to editor takes effect after the next sync.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ruoli_diversi_su_documenti_diversi() {
    let s = server().await;
    let new_account = |u: &'static str, n: &'static str| {
        let inv = s.users.create_invite(None, false).unwrap();
        s.users.accept_invite(&inv, &cs_users::NewAccount { username: u, name: n, email: "", password: PW }).unwrap().0
    };
    let anna = new_account("anna", "Anna");
    let bruno = new_account("bruno", "Bruno");
    let a = app();
    let (st, _) = a.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&a, &s, anna.id).await;
    let b = app();
    let (st, _) = b.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&b, &s, bruno.id).await;
    for _ in 0..40 {
        if s.sync.chiave_pubblica(bruno.id).unwrap().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let ca = a.core();
    let sp = ca.create_space(&Actor::local(), "Racconti").unwrap().id;
    let uno = doc(&ca, sp, "Primo", &["Uno."]);
    let due = doc(&ca, sp, "Secondo", &["Due."]);
    let scena = child(&ca, sp, due, "Scena del secondo", "Scena.");
    let tre = doc(&ca, sp, "Terzo", &["Tre."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{sp}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    // Editor del primo, lettore del secondo, commentatore del terzo; la scena del secondo da editor.
    for (id, ruolo) in [(uno, "editor"), (due, "lettore"), (tre, "commentatore"), (scena, "editor")] {
        let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{sp}/oggetti/{id}/persone"), Some(json!({ "nome": "bruno", "ruolo": ruolo }))).await;
        assert_eq!(st, StatusCode::OK, "{v}");
    }
    let (_, v) = a.call("GET", &format!("/api/sincro/spazi/{sp}/oggetti/{due}/condiviso"), None).await;
    assert_eq!(v["persone"].as_array().unwrap().iter().find(|p| p["ambito"] == "documento").unwrap()["ruolo"], json!("lettore"), "{v}");
    let (_, v) = a.call("GET", &format!("/api/sincro/spazi/{sp}/oggetti/{scena}/condiviso"), None).await;
    assert_eq!(v["persone"].as_array().unwrap().iter().find(|p| p["ambito"] == "documento").unwrap()["ruolo"], json!("editor"), "{v}");

    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{sp}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let cb = b.core();
    let edit = |id: Uuid, text: &str| {
        let o = cb.get_object(&Actor::local(), sp, id).unwrap().object;
        let old = o.body.as_ref().unwrap()[0].clone();
        let op = Op::UpdateBlock { id: old.id, base: old.hash(), block: Block { id: old.id, ..Block::paragraph(vec![Segment::text(text)]) } };
        (json!({ "object": id, "ops": [op] }), old.id)
    };
    let ops = format!("/api/spaces/{sp}/ops");
    let (body, _) = edit(uno, "Uno, scrisse Bruno.");
    assert_eq!(b.call("POST", &ops, Some(body)).await.0, StatusCode::OK, "editor del primo");
    let (body, _) = edit(due, "No.");
    assert_eq!(b.call("POST", &ops, Some(body)).await.0, StatusCode::FORBIDDEN, "lettore del secondo");
    let (body, _) = edit(tre, "No.");
    assert_eq!(b.call("POST", &ops, Some(body)).await.0, StatusCode::FORBIDDEN, "commentatore del terzo");
    let (body, _) = edit(scena, "Scena, scrisse Bruno.");
    assert_eq!(b.call("POST", &ops, Some(body)).await.0, StatusCode::OK, "editor della scena dentro il secondo");
    // Un commento sul terzo sì, sul secondo no.
    let blocco = |id: Uuid| cb.get_object(&Actor::local(), sp, id).unwrap().object.body.unwrap()[0].id;
    let comment = |id: Uuid| json!({ "blocco": blocco(id), "body": [Block::paragraph(vec![Segment::text("Nota")])] });
    assert_eq!(b.call("POST", &format!("/api/spaces/{sp}/comments"), Some(comment(tre))).await.0, StatusCode::CREATED);
    assert_eq!(b.call("POST", &format!("/api/spaces/{sp}/comments"), Some(comment(due))).await.0, StatusCode::FORBIDDEN);
    b.sync().await;
    a.sync().await;
    assert_eq!(a.texts(sp, uno), ["Uno, scrisse Bruno."]);
    assert_eq!(a.texts(sp, scena), ["Scena, scrisse Bruno."]);
    assert_eq!(a.texts(sp, due), ["Due."]);

    // Anna cambia il ruolo sul secondo: editor, il primo resta com'è.
    let (st, v) = a.call("PUT", &format!("/api/sincro/spazi/{sp}/oggetti/{due}/persone/{}", bruno.id), Some(json!({ "ruolo": "editor" }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
    b.sync().await;
    let (body, _) = edit(due, "Due, ora scrive anche Bruno.");
    assert_eq!(b.call("POST", &ops, Some(body)).await.0, StatusCode::OK);
    let (body, _) = edit(tre, "No.");
    assert_eq!(b.call("POST", &ops, Some(body)).await.0, StatusCode::FORBIDDEN, "il terzo resta da commentatore");
    b.sync().await;
    a.sync().await;
    assert_eq!(a.texts(sp, due), ["Due, ora scrive anche Bruno."]);
}

/// A changed server address keeps the same account linked and adopts the current address; a
/// local copy of Anna's space that was never linked cannot be attached even when Anna shares
/// a document in it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn indirizzo_nuovo_del_server_e_copie_non_collegate() {
    let s = server().await;
    let new_account = |u: &'static str, n: &'static str| {
        let inv = s.users.create_invite(None, false).unwrap();
        s.users.accept_invite(&inv, &cs_users::NewAccount { username: u, name: n, email: "", password: PW }).unwrap().0
    };
    let anna = new_account("anna", "Anna");
    let bruno = new_account("bruno", "Bruno");
    let a = app();
    let (st, _) = a.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&a, &s, anna.id).await;
    let ca = a.core();
    let sp = ca.create_space(&Actor::local(), "Quaderno").unwrap().id;
    let pagina = doc(&ca, sp, "Pagina", &["Testo."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{sp}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");

    // Lo stato ricorda un altro indirizzo del server (prima una porta diversa): con lo stesso
    // account resta collegato e prende l'indirizzo di adesso.
    let file = ca.data_dir().join("sync").join(format!("{sp}.json"));
    let mut state: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let now = state["server"].clone();
    state["server"] = json!("http://127.0.0.1:1");
    std::fs::write(&file, serde_json::to_vec(&state).unwrap()).unwrap();
    let (_, v) = a.call("GET", "/api/sincro", None).await;
    assert_eq!(space_of(&v, sp)["sincronizzato"], json!(true), "{v}");
    let state: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(state["server"], now);

    // Bruno ha qui una copia dello spazio di Anna (stesso id), non collegata; Anna gli
    // condivide un documento. Il dialogo lo dice, e «Sincronizza» spiega perché no.
    let b = app();
    let (st, _) = b.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&b, &s, bruno.id).await;
    for _ in 0..40 {
        if s.sync.chiave_pubblica(bruno.id).unwrap().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    b.core().create_synced_space(&Actor::local(), sp, "Quaderno (copia)", None).unwrap();
    let (st, v) = b.call("POST", &format!("/api/sincro/spazi/{sp}"), None).await;
    assert_eq!((st, v["error"].as_str()), (StatusCode::CONFLICT, Some("other_owner")), "{v}");
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{sp}/oggetti/{pagina}/persone"), Some(json!({ "nome": "bruno", "ruolo": "lettore" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (_, v) = b.call("GET", "/api/sincro", None).await;
    let r = space_of(&v, sp);
    assert_eq!((r["qui"].as_bool(), r["scollegato"].as_bool(), r["proprietario_nome"].as_str()), (Some(true), Some(true), Some("anna")), "{v}");
    let (st, v) = b.call("POST", &format!("/api/sincro/spazi/{sp}"), None).await;
    assert_eq!((st, v["error"].as_str()), (StatusCode::CONFLICT, Some("shared_space")), "{v}");
}

/// The "can export, copy and duplicate" permission (29 November 2026): without it the
/// recipient's copy stays encrypted on disk and the app refuses export, copy, duplication and
/// moving to another space; granted afterwards, everything unlocks; revoked, the copy is
/// re-encrypted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn permesso_di_esportare() {
    let s = server().await;
    let new_account = |u: &'static str, n: &'static str| {
        let inv = s.users.create_invite(None, false).unwrap();
        s.users.accept_invite(&inv, &cs_users::NewAccount { username: u, name: n, email: "", password: PW }).unwrap().0
    };
    let anna = new_account("anna", "Anna");
    let bruno = new_account("bruno", "Bruno");
    let a = app();
    let (st, _) = a.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&a, &s, anna.id).await;
    let ca = a.core();
    // Uno spazio in chiaro sul computer di Anna.
    let saga = ca.create_space(&Actor::local(), "Racconti").unwrap().id;
    let uno = doc(&ca, saga, "Il primo", &["La neve cadeva sul rifugio."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let b = app();
    let (st, _) = b.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&b, &s, bruno.id).await;
    for _ in 0..40 {
        if s.sync.chiave_pubblica(bruno.id).unwrap().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}/oggetti/{uno}/persone"), Some(json!({ "nome": "bruno", "ruolo": "editor" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (_, v) = a.call("GET", &format!("/api/sincro/spazi/{saga}/oggetti/{uno}/persone"), None).await;
    assert_eq!(v["persone"][0]["esporta"], json!(false), "di predefinito no: {v}");
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let cb = b.core();
    assert_eq!(b.texts(saga, uno), ["La neve cadeva sul rifugio."]);
    // Sul disco di Bruno la copia è cifrata (Anna la tiene in chiaro).
    let on_disk = std::fs::read_to_string(cb.object_path_for_sync(saga, uno)).unwrap();
    assert!(!on_disk.contains("neve") && !on_disk.contains("Il primo"), "{on_disk}");
    assert!(!cb.can_export(saga));
    // Niente esportazione, copia, duplicazione, spostamento in un altro spazio.
    let (st, v) = b.call("GET", &format!("/api/spaces/{saga}/objects/{uno}/export?format=markdown"), None).await;
    assert_eq!((st, v["error"].as_str()), (StatusCode::FORBIDDEN, Some("not_exportable")), "{v}");
    let (st, v) = b.call("POST", &format!("/api/spaces/{saga}/objects/{uno}/copy"), Some(json!({ "after": uno }))).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
    let mio = cb.create_space(&Actor::local(), "Mio").unwrap().id;
    let (st, v) = b.call("POST", &format!("/api/spaces/{saga}/objects/{uno}/copy"), Some(json!({ "spazio": mio }))).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
    assert!(cb.move_to_space(&Actor::local(), saga, uno, mio, None, None).is_err());
    let (st, _) = b.call("GET", &format!("/api/spaces/{saga}/pacchetto"), None).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    // Il pannello lo sa (l'editor blocca copia e taglia).
    let nav = b.html("/ui/nav").await;
    assert!(nav.contains("data-no-export"), "{nav}");

    // Anna dà il permesso: al giro dopo Bruno esporta e copia.
    let (st, v) = a.call("PUT", &format!("/api/sincro/spazi/{saga}/oggetti/{uno}/persone/{}", bruno.id), Some(json!({ "esporta": true }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
    b.sync().await;
    assert!(cb.can_export(saga));
    let (st, v) = b.call("GET", &format!("/api/spaces/{saga}/objects/{uno}/export?format=markdown"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = b.call("POST", &format!("/api/spaces/{saga}/objects/{uno}/copy"), Some(json!({ "spazio": mio }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
}

/// A whole space shared without the export permission: Bruno's copy is encrypted on disk
/// with the server's key even though Anna keeps hers plain, and it still syncs. If the
/// permission had been granted and is revoked, the plain copy is re-encrypted next cycle.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn spazio_intero_senza_permesso_di_esportare() {
    let s = server().await;
    let new_account = |u: &'static str, n: &'static str| {
        let inv = s.users.create_invite(None, false).unwrap();
        s.users.accept_invite(&inv, &cs_users::NewAccount { username: u, name: n, email: "", password: PW }).unwrap().0
    };
    let anna = new_account("anna", "Anna");
    let bruno = new_account("bruno", "Bruno");
    let a = app();
    let (st, _) = a.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&a, &s, anna.id).await;
    let ca = a.core();
    let saga = ca.create_space(&Actor::local(), "Racconti").unwrap().id;
    let uno = doc(&ca, saga, "Il primo", &["La neve cadeva sul rifugio."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let b = app();
    let (st, _) = b.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&b, &s, bruno.id).await;
    for _ in 0..40 {
        if s.sync.chiave_pubblica(bruno.id).unwrap().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // Con il permesso: la copia è in chiaro, come quella di Anna.
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}/persone"), Some(json!({ "nome": "bruno", "ruolo": "editor", "esporta": true }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let cb = b.core();
    let path = cb.object_path_for_sync(saga, uno);
    assert!(std::fs::read_to_string(&path).unwrap().contains("neve"));
    assert!(cb.can_export(saga));
    // Tolto il permesso: al giro dopo la copia si cifra, e si continua a sincronizzare.
    let (st, v) = a.call("PUT", &format!("/api/sincro/spazi/{saga}/persone/{}", bruno.id), Some(json!({ "ruolo": "editor", "esporta": false }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
    let (_, v) = a.call("GET", &format!("/api/sincro/spazi/{saga}/persone"), None).await;
    assert!(v["persone"].as_array().unwrap().iter().any(|p| p["username"] == json!("bruno") && p["esporta"] == json!(false)), "{v}");
    b.sync().await;
    assert!(!cb.can_export(saga));
    assert!(!std::fs::read_to_string(&path).unwrap().contains("neve"), "cifrata sul disco");
    assert_eq!(b.texts(saga, uno), ["La neve cadeva sul rifugio."]);
    // Un giro in più non manda niente (i file non cambiati restano «uguali al server»).
    let before = s.sync.leggi(anna.id, saga, &format!("objects/{uno}.json")).unwrap().rev;
    b.sync().await;
    assert_eq!(s.sync.leggi(anna.id, saga, &format!("objects/{uno}.json")).unwrap().rev, before);
    // Bruno scrive: arriva ad Anna.
    let scena = child(&cb, saga, uno, "Scena di Bruno", "Il vento girò.");
    b.sync().await;
    a.sync().await;
    assert_eq!(a.texts(saga, scena), ["Il vento girò."]);
    let (st, _) = b.call("GET", &format!("/api/spaces/{saga}/objects/{uno}/export?format=markdown"), None).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
}

/// History reaches document recipients (29 November 2026): versions Anna saved before sharing
/// are readable on Bruno's computer and new ones arrive at the next cycle; the server does
/// not give history for the documents Bruno cannot see.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn la_cronologia_arriva_a_chi_riceve() {
    let s = server().await;
    let new_account = |u: &'static str, n: &'static str| {
        let inv = s.users.create_invite(None, false).unwrap();
        s.users.accept_invite(&inv, &cs_users::NewAccount { username: u, name: n, email: "", password: PW }).unwrap().0
    };
    let anna = new_account("anna", "Anna");
    let bruno = new_account("bruno", "Bruno");
    let a = app();
    let (st, _) = a.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&a, &s, anna.id).await;
    let ca = a.core();
    let saga = ca.create_space(&Actor::local(), "Racconti").unwrap().id;
    let uno = doc(&ca, saga, "Il primo", &["La prima stesura."]);
    ca.save_version(&Actor::local(), saga, uno, "Prima stesura", None).unwrap();
    a.edit(saga, uno, 0, "La seconda stesura, più lunga.");
    ca.save_version(&Actor::local(), saga, uno, "Seconda stesura", None).unwrap();
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let b = app();
    let (st, _) = b.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&b, &s, bruno.id).await;
    for _ in 0..40 {
        if s.sync.chiave_pubblica(bruno.id).unwrap().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}/oggetti/{uno}/persone"), Some(json!({ "nome": "bruno", "ruolo": "editor" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    b.sync().await;
    let cb = b.core();
    let names: Vec<String> = cb.history(&Actor::local(), saga, uno).unwrap().into_iter().filter_map(|r| r.name).collect();
    assert!(names.contains(&"Prima stesura".to_owned()) && names.contains(&"Seconda stesura".to_owned()), "{names:?}");
    let first = cb.history(&Actor::local(), saga, uno).unwrap().into_iter().find(|r| r.name.as_deref() == Some("Prima stesura")).unwrap();
    let (_, old) = cb.revision(&Actor::local(), saga, uno, first.rev).unwrap();
    let text: String = old.body.iter().flatten().map(|b| { let mut s = String::new(); b.walk(&mut |_, seg| s.push_str(&cs_model::plain_text(seg.unwrap_or_default()))); s }).collect();
    assert_eq!(text, "La prima stesura.");
    // Una versione nuova di Anna arriva al giro dopo.
    a.edit(saga, uno, 0, "La terza stesura.");
    ca.save_version(&Actor::local(), saga, uno, "Terza stesura", None).unwrap();
    a.sync().await;
    b.sync().await;
    assert!(cb.history(&Actor::local(), saga, uno).unwrap().iter().any(|r| r.name.as_deref() == Some("Terza stesura")));
    // Il server non dà la cronologia di ciò che Bruno non vede.
    let due = doc(&ca, saga, "Il secondo", &["Non per Bruno."]);
    ca.save_version(&Actor::local(), saga, due, "Segreta", None).unwrap();
    a.sync().await;
    let st = s.sync.stato(bruno.id).unwrap();
    assert_eq!(st.spazi.len(), 1);
    let m = s.sync.modifiche(bruno.id, saga, 0, 1000).unwrap();
    assert!(m.voci.iter().all(|v| !v.chiave.contains(&due.to_string())), "{:?}", m.voci.iter().map(|v| &v.chiave).collect::<Vec<_>>());
    assert!(m.voci.iter().any(|v| v.chiave.starts_with(&format!("history/{uno}/"))));
}

/// "Can share" (29 November 2026): Bruno, a reader of the chapter with the share permission,
/// asks to give it to Carla. He cannot go beyond his own role; Anna's app applies the share
/// on its turn, and Bruno sees how it went.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bruno_chiede_di_condividere_con_carla() {
    let s = server().await;
    let new_account = |u: &'static str, n: &'static str| {
        let inv = s.users.create_invite(None, false).unwrap();
        s.users.accept_invite(&inv, &cs_users::NewAccount { username: u, name: n, email: "", password: PW }).unwrap().0
    };
    let anna = new_account("anna", "Anna");
    let bruno = new_account("bruno", "Bruno");
    let carla = new_account("carla", "Carla");
    let mut apps = Vec::new();
    for u in [anna.id, bruno.id, carla.id] {
        let x = app();
        let (st, _) = x.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
        assert_eq!(st, StatusCode::OK);
        link(&x, &s, u).await;
        for _ in 0..40 {
            if s.sync.chiave_pubblica(u).unwrap().is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        apps.push(x);
    }
    let (a, b, c) = (&apps[0], &apps[1], &apps[2]);
    let ca = a.core();
    let saga = ca.create_space(&Actor::local(), "Racconti").unwrap().id;
    let uno = doc(&ca, saga, "Il primo", &["La neve cadeva sul rifugio."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let base = format!("/api/sincro/spazi/{saga}/oggetti/{uno}/persone");
    // Senza il permesso Bruno non chiede.
    let (st, v) = a.call("POST", &base, Some(json!({ "nome": "bruno", "ruolo": "lettore" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (_, v) = b.call("GET", &base, None).await;
    assert_eq!((v["ricevuto"].as_bool(), v["condivide"].as_bool()), (Some(true), Some(false)), "{v}");
    let (st, v) = b.call("POST", &base, Some(json!({ "nome": "carla", "ruolo": "lettore" }))).await;
    assert_eq!((st, v["error"].as_str()), (StatusCode::FORBIDDEN, Some("not_allowed")), "{v}");
    assert!(!b.html("/ui/nav").await.contains("data-can-share"));
    // Anna glielo dà.
    let (st, v) = a.call("PUT", &format!("{base}/{}", bruno.id), Some(json!({ "condivide": true }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
    b.sync().await;
    assert!(b.html("/ui/nav").await.contains("data-can-share"));
    let (_, v) = b.call("GET", &base, None).await;
    assert_eq!((v["condivide"].as_bool(), v["ruolo"].as_str()), (Some(true), Some("lettore")), "{v}");
    // Non più del suo ruolo, né l'esportazione che non ha, né ad Anna.
    let (st, v) = b.call("POST", &base, Some(json!({ "nome": "carla", "ruolo": "editor" }))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    let (st, v) = b.call("POST", &base, Some(json!({ "nome": "carla", "ruolo": "lettore", "esporta": true }))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    let (st, v) = b.call("POST", &base, Some(json!({ "nome": "anna", "ruolo": "lettore" }))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    let (st, v) = b.call("POST", &base, Some(json!({ "nome": "carla", "ruolo": "lettore" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["richiesta"], json!(true));
    // Sul server: una busta, niente in chiaro.
    let req = s.sync.leggi(anna.id, saga, &format!("richieste/{}.json", bruno.id)).unwrap();
    let text = String::from_utf8_lossy(&req.dati);
    assert!(!text.contains("carla") && !text.contains(&carla.id.to_string()), "{text}");
    let (_, v) = b.call("GET", &base, None).await;
    assert_eq!(v["richieste"].as_array().map(Vec::len), Some(1), "{v}");

    // Il giro di Anna la applica e la toglie; Carla riceve il capitolo.
    a.sync().await;
    assert!(s.sync.leggi(anna.id, saga, &format!("richieste/{}.json", bruno.id)).is_err(), "eliminata");
    let (_, v) = a.call("GET", &base, None).await;
    let carla_row = v["persone"].as_array().unwrap().iter().find(|p| p["username"] == "carla").cloned().expect("carla");
    assert_eq!(carla_row["ruolo"], json!("lettore"), "{v}");
    let (st, v) = c.call("POST", &format!("/api/sincro/scarica/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(c.texts(saga, uno), ["La neve cadeva sul rifugio."]);
    // Bruno vede com'è andata.
    b.sync().await;
    let (_, v) = b.call("GET", &base, None).await;
    assert_eq!(v["richieste"].as_array().map(Vec::len), Some(0), "{v}");
    assert_eq!(v["esiti"][0]["esito"], json!("ok"), "{v}");
    assert_eq!(v["esiti"][0]["nome"], json!("carla"), "{v}");

    // I permessi sono per persona (20 dicembre 2026): Carla ha da Anna anche un altro documento,
    // che Bruno non ha. Bruno chiede di darle l'esportazione del suo: il documento resta
    // condiviso, il permesso no, perché varrebbe anche per l'altro.
    let altro = doc(&ca, saga, "Il secondo", &["Solo per Carla."]);
    a.sync().await;
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}/oggetti/{altro}/persone"), Some(json!({ "nome": "carla", "ruolo": "lettore" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = a.call("PUT", &format!("{base}/{}", bruno.id), Some(json!({ "esporta": true }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
    b.sync().await;
    let ask = json!({ "nome": "carla", "ruolo": "lettore", "esporta": true, "condivide": true });
    let (st, v) = b.call("POST", &base, Some(ask.clone())).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    a.sync().await;
    let carla_perms = |v: &Value| {
        let p = v["persone"].as_array().unwrap().iter().find(|p| p["username"] == "carla").cloned().expect("carla");
        (p["esporta"].as_bool(), p["condivide"].as_bool())
    };
    let (_, v) = a.call("GET", &base, None).await;
    assert_eq!(carla_perms(&v), (Some(false), Some(false)), "{v}");
    b.sync().await;
    let (_, v) = b.call("GET", &base, None).await;
    let esiti: Vec<_> = v["esiti"].as_array().unwrap().iter().filter_map(|e| e["esito"].as_str()).collect();
    assert!(esiti.contains(&"ok_senza_permessi"), "{v}");
    // Tolto l'altro documento, la stessa richiesta dà anche i permessi.
    let (st, v) = a.call("DELETE", &format!("/api/sincro/spazi/{saga}/oggetti/{altro}/persone/{}", carla.id), None).await;
    assert!(st.is_success(), "{v}");
    b.sync().await;
    let (st, v) = b.call("POST", &base, Some(ask)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    a.sync().await;
    let (_, v) = a.call("GET", &base, None).await;
    assert_eq!(carla_perms(&v), (Some(true), Some(true)), "{v}");
}

/// Transferring a space (29 November 2026): Anna gives it to Bruno, a member, and stays a
/// reader; Bruno accepts from his app and is now the owner (shares, writes `space.json`), and
/// Anna receives his changes. Then Bruno offers it back to Anna while leaving and she refuses
/// (his copy stays); he offers again and she accepts: the key changes and Bruno's copy is
/// deleted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn anna_cede_lo_spazio_a_bruno() {
    let s = server().await;
    let new_account = |u: &'static str, n: &'static str| {
        let inv = s.users.create_invite(None, false).unwrap();
        s.users.accept_invite(&inv, &cs_users::NewAccount { username: u, name: n, email: "", password: PW }).unwrap().0
    };
    let anna = new_account("anna", "Anna");
    let bruno = new_account("bruno", "Bruno");
    let mut apps = Vec::new();
    for u in [anna.id, bruno.id] {
        let x = app();
        let (st, _) = x.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
        assert_eq!(st, StatusCode::OK);
        link(&x, &s, u).await;
        for _ in 0..40 {
            if s.sync.chiave_pubblica(u).unwrap().is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        apps.push(x);
    }
    let (a, b) = (&apps[0], &apps[1]);
    let ca = a.core();
    let saga = ca.create_space(&Actor::local(), "Racconti").unwrap().id;
    let uno = doc(&ca, saga, "Il primo", &["La neve cadeva sul rifugio."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    // Solo a chi vede già lo spazio.
    let (st, v) = a.call("PUT", &format!("/api/sincro/spazi/{saga}/cessione"), Some(json!({ "utente": bruno.id, "resta": "lettore" }))).await;
    assert!(!st.is_success() && v["message"].as_str().is_some_and(|m| m.contains("prima condividilo")), "{st} {v}");
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}/persone"), Some(json!({ "nome": "bruno", "ruolo": "editor", "esporta": true }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = a.call("PUT", &format!("/api/sincro/spazi/{saga}/cessione"), Some(json!({ "utente": bruno.id, "resta": "lettore" }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
    let (_, v) = a.call("GET", &format!("/api/sincro/spazi/{saga}/persone"), None).await;
    assert_eq!(v["cessione"]["a_nome"], json!("bruno"), "{v}");
    let (_, v) = b.call("GET", "/api/sincro", None).await;
    let sp = space_of(&v, saga);
    assert_eq!((sp["cessione"]["da_nome"].as_str(), sp["cessione"]["resta"].as_str()), (Some("anna"), Some("lettore")), "{v}");
    // Bruno accetta.
    let (st, v) = b.call("POST", &format!("/api/sincro/spazi/{saga}/cessione/accetta"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (_, v) = b.call("GET", "/api/sincro", None).await;
    assert_eq!(space_of(&v, saga)["ruolo"], json!("proprietario"), "{v}");
    assert!(space_of(&v, saga)["cessione"].is_null(), "{v}");
    // Bruno scrive; Anna, ora lettrice, riceve e non può più scrivere.
    b.edit(saga, uno, 0, "Bruno ha preso lo spazio.");
    b.sync().await;
    a.sync().await;
    assert_eq!(a.texts(saga, uno), ["Bruno ha preso lo spazio."]);
    let (_, v) = a.call("GET", "/api/sincro", None).await;
    assert_eq!(space_of(&v, saga)["ruolo"], json!("lettore"), "{v}");
    assert!(ca.get_object(&Actor::local(), saga, uno).is_ok());
    let (st, _) = a.call("PUT", &format!("/api/sincro/spazi/{saga}/cessione"), Some(json!({ "utente": bruno.id, "resta": "esce" }))).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "non è più sua");
    // Lo spazio.json ora lo scrive Bruno, con lo slot del suo portachiavi.
    let sj = String::from_utf8(s.sync.leggi(bruno.id, saga, "space.json").unwrap().dati).unwrap();
    assert!(sj.matches("\"portachiavi\"").count() >= 2, "{sj}");

    // Bruno lo offre ad Anna uscendo, Anna rifiuta: per Bruno non cambia niente, la copia resta.
    let (st, v) = b.call("PUT", &format!("/api/sincro/spazi/{saga}/cessione"), Some(json!({ "utente": anna.id, "resta": "esce" }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
    let (st, v) = a.call("DELETE", &format!("/api/sincro/spazi/{saga}/cessione"), None).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
    b.sync().await;
    assert_eq!(b.texts(saga, uno), ["Bruno ha preso lo spazio."], "rifiutata: la copia di Bruno resta");

    // Bruno lo ridà ad Anna e se ne va: chiave nuova, Bruno fuori.
    let before = s.sync.leggi(anna.id, saga, "space.json").unwrap().dati;
    let (st, v) = b.call("PUT", &format!("/api/sincro/spazi/{saga}/cessione"), Some(json!({ "utente": anna.id, "resta": "esce" }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}/cessione/accetta"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["chiave_nuova"], json!(true), "{v}");
    let after = s.sync.leggi(anna.id, saga, "space.json").unwrap().dati;
    assert_ne!(before, after);
    a.edit(saga, uno, 0, "Di nuovo di Anna.");
    a.sync().await;
    let (_, v) = b.call("POST", "/api/sincro/ora", None).await;
    let _ = v;
    // Uscito cedendolo (1 dicembre 2026): la copia di Bruno si elimina.
    let rimasti: Vec<Uuid> = b.core().list_spaces(&Actor::local()).unwrap().into_iter().map(|m| m.id).collect();
    assert!(!rimasti.contains(&saga), "la copia di Bruno è eliminata");
    assert!(s.sync.stato(bruno.id).unwrap().spazi.is_empty());
}

/// Transferring an encrypted space whose copy is locked on disk (1 December 2026): accepting
/// while the space is closed asks to open it first and the server changes nothing; once open,
/// the transfer goes through.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cedere_uno_spazio_cifrato_chiuso_non_lo_lascia_a_meta() {
    let s = server().await;
    let new_account = |u: &'static str, n: &'static str| {
        let inv = s.users.create_invite(None, false).unwrap();
        s.users.accept_invite(&inv, &cs_users::NewAccount { username: u, name: n, email: "", password: PW }).unwrap().0
    };
    let anna = new_account("anna", "Anna");
    let bruno = new_account("bruno", "Bruno");
    let mut apps = Vec::new();
    for u in [anna.id, bruno.id] {
        let x = app();
        let (st, _) = x.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
        assert_eq!(st, StatusCode::OK);
        link(&x, &s, u).await;
        for _ in 0..40 {
            if s.sync.chiave_pubblica(u).unwrap().is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        apps.push(x);
    }
    let (a, b) = (&apps[0], &apps[1]);
    let (st, v) = a.call("POST", "/api/spaces", Some(json!({ "name": "Taccuino", "cifrato": true }))).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let taccuino = v["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    let nota = doc(&a.core(), taccuino, "Nota", &["Il camoscio bianco."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{taccuino}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    // Le offerte per Bruno (lo spazio condiviso, poi la cessione): la sua finestra lo sa.
    let mut eventi = b.core().subscribe();
    let offerte = |rx: &mut tokio::sync::broadcast::Receiver<cs_core::Event>| {
        std::iter::from_fn(|| rx.try_recv().ok()).filter(|e| *e == cs_core::Event::SyncOffers).count()
    };
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{taccuino}/persone"), Some(json!({ "nome": "bruno", "ruolo": "editor" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    b.sync().await;
    assert!(offerte(&mut eventi) >= 1, "lo spazio condiviso è un'offerta");
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{taccuino}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    b.sync().await;
    let _ = offerte(&mut eventi);
    let (st, v) = a.call("PUT", &format!("/api/sincro/spazi/{taccuino}/cessione"), Some(json!({ "utente": bruno.id, "resta": "esce" }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
    b.sync().await;
    assert_eq!(offerte(&mut eventi), 1, "la cessione è un'offerta");
    b.sync().await;
    assert_eq!(offerte(&mut eventi), 0, "niente di nuovo, niente evento");

    // Bruno chiude lo spazio e accetta: gli si chiede di aprirlo, e sul server non cambia niente.
    let (st, _) = b.call("POST", &format!("/api/spaces/{taccuino}/blocca"), None).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, _) = b.call("POST", "/api/portachiavi/apri", Some(json!({ "password": PW }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, v) = b.call("POST", &format!("/api/sincro/spazi/{taccuino}/cessione/accetta"), None).await;
    assert_eq!((st, v["error"].as_str()), (StatusCode::LOCKED, Some("locked")), "{v}");
    let (_, v) = b.call("GET", "/api/sincro", None).await;
    assert_eq!(space_of(&v, taccuino)["ruolo"], json!("editor"), "{v}");
    assert_eq!(space_of(&v, taccuino)["cessione"]["da_nome"], json!("anna"), "l'offerta resta: {v}");

    // Aperto, la cessione va: chiave nuova, Bruno scrive, Anna non riceve più.
    let (st, v) = b.call("POST", &format!("/api/spaces/{taccuino}/apri"), None).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
    let (st, v) = b.call("POST", &format!("/api/sincro/spazi/{taccuino}/cessione/accetta"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["chiave_nuova"], json!(true), "{v}");
    let (_, v) = b.call("GET", "/api/sincro", None).await;
    assert_eq!(space_of(&v, taccuino)["ruolo"], json!("proprietario"), "{v}");
    b.edit(taccuino, nota, 0, "Ora è di Bruno.");
    b.sync().await;
    a.sync().await;
    assert!(s.sync.stato(anna.id).unwrap().spazi.is_empty());
    let rimasti: Vec<Uuid> = a.core().list_spaces(&Actor::local()).unwrap().into_iter().map(|m| m.id).collect();
    assert!(!rimasti.contains(&taccuino), "Anna è uscita cedendolo: la sua copia è eliminata");
}

/// Transferring a document (29 November 2026): Anna gives "Il primo" (shared with Bruno) to
/// him and stays an editor; Bruno brings it into his own space "Miei". On Anna's turn the
/// document leaves her space and comes back to her as a document shared by Bruno; what Anna
/// writes reaches Bruno.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn anna_cede_un_documento_a_bruno() {
    let s = server().await;
    let new_account = |u: &'static str, n: &'static str| {
        let inv = s.users.create_invite(None, false).unwrap();
        s.users.accept_invite(&inv, &cs_users::NewAccount { username: u, name: n, email: "", password: PW }).unwrap().0
    };
    let anna = new_account("anna", "Anna");
    let bruno = new_account("bruno", "Bruno");
    let mut apps = Vec::new();
    for u in [anna.id, bruno.id] {
        let x = app();
        let (st, _) = x.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
        assert_eq!(st, StatusCode::OK);
        link(&x, &s, u).await;
        for _ in 0..40 {
            if s.sync.chiave_pubblica(u).unwrap().is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        apps.push(x);
    }
    let (a, b) = (&apps[0], &apps[1]);
    let (ca, cb) = (a.core(), b.core());
    let saga = ca.create_space(&Actor::local(), "Racconti").unwrap().id;
    let uno = doc(&ca, saga, "Il primo", &["La neve cadeva sul rifugio."]);
    let figlio = child(&ca, saga, uno, "Scena", "Il vento.");
    let altro = doc(&ca, saga, "Il secondo", &["Resta ad Anna."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let miei = cb.create_space(&Actor::local(), "Miei").unwrap().id;
    let (st, v) = b.call("POST", &format!("/api/sincro/spazi/{miei}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let base = format!("/api/sincro/spazi/{saga}/oggetti/{uno}");
    let (st, v) = a.call("POST", &format!("{base}/persone"), Some(json!({ "nome": "bruno", "ruolo": "lettore" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = a.call("PUT", &format!("{base}/cessione"), Some(json!({ "utente": bruno.id, "resta": "editor" }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
    // L'offerta non dà a Bruno il permesso di esportare: varrebbe per tutto ciò che ha ricevuto,
    // e resterebbe anche ritirando l'offerta (20 dicembre 2026).
    let (_, v) = a.call("GET", &format!("{base}/persone"), None).await;
    assert_eq!((v["persone"][0]["ruolo"].as_str(), v["persone"][0]["esporta"].as_bool()), (Some("editor"), Some(false)), "{v}");
    // Bruno accetta (senza aver ancora scaricato i documenti: li scarica la sua app).
    let (st, v) = b.call("POST", &format!("{base}/cessione/accetta"), Some(json!({ "spazio": miei }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["ricondiviso"], json!(true), "{v}");
    assert_eq!(b.texts(miei, uno), ["La neve cadeva sul rifugio."]);
    assert_eq!(b.texts(miei, figlio), ["Il vento."]);
    // Il giro di Anna: il documento esce dal suo spazio, il secondo resta; lo riceve da Bruno.
    a.sync().await;
    a.sync().await;
    assert!(!has(&ca, saga, uno) && !has(&ca, saga, figlio), "uscito dallo spazio di Anna");
    assert!(has(&ca, saga, altro));
    assert_eq!(a.texts(miei, uno), ["La neve cadeva sul rifugio."], "Anna lo riceve da Bruno");
    let (_, v) = a.call("GET", "/api/sincro", None).await;
    assert_eq!(space_of(&v, miei)["ruolo"], json!("editor"), "{v}");
    let listed = s.sync.modifiche(anna.id, saga, 0, 1000).unwrap().voci;
    assert!(listed.iter().any(|x| x.chiave == format!("objects/{uno}.json") && x.eliminato), "eliminato dallo spazio di Anna sul server");
    assert!(s.sync.stato(anna.id).unwrap().spazi.iter().all(|x| x.cessioni_documenti.is_empty()), "cessione chiusa");
    // Anna scrive, Bruno riceve nel suo spazio; Bruno non riceve più niente nello spazio di Anna.
    a.edit(miei, uno, 0, "Anna continua a scrivere.");
    a.sync().await;
    b.sync().await;
    assert_eq!(b.texts(miei, uno), ["Anna continua a scrivere."]);
    assert!(cb.space_meta_for_sync(saga).is_err() || !has(&cb, saga, uno), "niente nello spazio di Anna");
    // Togliere il file di condivisione di Bruno non è una manomissione: nessun allarme.
    a.sync().await;
    let (_, v) = a.call("GET", "/api/sincro", None).await;
    assert!(space_of(&v, saga)["allarmi"].as_array().is_none_or(|x| x.is_empty()), "{v}");
}

/// Bruno leaves on his own (deleting his share file) before Anna removes him: the file is
/// already gone from the server. The journal must record it as deleted without a false
/// "security check" (30 November 2026).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn togliere_chi_e_gia_uscito_non_da_allarmi() {
    let s = server().await;
    let new_account = |u: &'static str, n: &'static str| {
        let inv = s.users.create_invite(None, false).unwrap();
        s.users.accept_invite(&inv, &cs_users::NewAccount { username: u, name: n, email: "", password: PW }).unwrap().0
    };
    let anna = new_account("anna", "Anna");
    let bruno = new_account("bruno", "Bruno");
    let mut apps = Vec::new();
    for u in [anna.id, bruno.id] {
        let x = app();
        let (st, _) = x.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
        assert_eq!(st, StatusCode::OK);
        link(&x, &s, u).await;
        for _ in 0..40 {
            if s.sync.chiave_pubblica(u).unwrap().is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        apps.push(x);
    }
    let (a, b) = (&apps[0], &apps[1]);
    let ca = a.core();
    let saga = ca.create_space(&Actor::local(), "Racconti").unwrap().id;
    let uno = doc(&ca, saga, "Il primo", &["La neve cadeva sul rifugio."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}/oggetti/{uno}/persone"), Some(json!({ "nome": "bruno", "ruolo": "lettore" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    a.sync().await;
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    // Bruno esce; Anna non lo sa ancora e lo toglie.
    let (st, v) = b.call("DELETE", &format!("/api/sincro/spazi/{saga}/condivisioni/{}", bruno.id), None).await;
    assert!(st.is_success(), "{st} {v}");
    let (st, v) = a.call("DELETE", &format!("/api/sincro/spazi/{saga}/condivisioni/{}", bruno.id), None).await;
    assert!(st.is_success(), "{st} {v}");
    for _ in 0..3 {
        a.sync().await;
    }
    let (_, v) = a.call("GET", "/api/sincro", None).await;
    assert!(space_of(&v, saga)["allarmi"].as_array().is_none_or(|x| x.is_empty()), "{v}");

    // Come prima del 29 novembre: il file di condivisione eliminato sul server da Anna (un altro
    // suo computer, o l'app di allora) senza segnarlo nel registro, e l'app che poi lo toglie
    // trovandolo già eliminato. Il registro lo dava presente: niente allarme, si corregge.
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}/oggetti/{uno}/persone"), Some(json!({ "nome": "bruno", "ruolo": "lettore" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    a.sync().await;
    a.sync().await;
    let key = format!("condivisioni/{}.json", bruno.id);
    let rev = s.sync.leggi(anna.id, saga, &key).unwrap().rev;
    s.sync.scrivi(anna.id, saga, &key, rev, None).unwrap();
    let (st, v) = a.call("DELETE", &format!("/api/sincro/spazi/{saga}/condivisioni/{}", bruno.id), None).await;
    assert!(st.is_success(), "{st} {v}");
    for _ in 0..3 {
        a.sync().await;
    }
    let (_, v) = a.call("GET", "/api/sincro", None).await;
    assert!(space_of(&v, saga)["allarmi"].as_array().is_none_or(|x| x.is_empty()), "{v}");
}

/// A hostile server tries to give Bruno a share key and object keys of its own choosing
/// (security review of 30 November 2026, A2): with those it could read what Bruno writes.
/// Then it re-sends an old version of the file, signed by Anna. Bruno takes neither, not even
/// on the first download; Anna puts her file back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn server_ostile_non_inventa_la_condivisione() {
    let s = server().await;
    let new_account = |u: &'static str, n: &'static str| {
        let inv = s.users.create_invite(None, false).unwrap();
        s.users.accept_invite(&inv, &cs_users::NewAccount { username: u, name: n, email: "", password: PW }).unwrap().0
    };
    let anna = new_account("anna", "Anna");
    let bruno = new_account("bruno", "Bruno");
    let mut apps = Vec::new();
    for u in [anna.id, bruno.id] {
        let x = app();
        let (st, _) = x.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
        assert_eq!(st, StatusCode::OK);
        link(&x, &s, u).await;
        for _ in 0..40 {
            if s.sync.chiave_pubblica(u).unwrap().is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        apps.push(x);
    }
    let (a, b) = (&apps[0], &apps[1]);
    let pk_bruno = cs_crypto::PublicKey::from_bytes(&s.sync.chiave_pubblica(bruno.id).unwrap().unwrap().chiave).unwrap();
    let falsa = cs_crypto::ShareKey::from_bytes([5u8; 32]);
    let key = format!("condivisioni/{}.json", bruno.id);
    // Il server riscrive il file di condivisione di Bruno con chiavi sue (senza firma).
    let forge = |space: Uuid| {
        let cur = s.sync.leggi(anna.id, space, &key).unwrap();
        let mut v: Value = serde_json::from_slice(&cur.dati).unwrap();
        let cond: Uuid = v["condivisione"].as_str().unwrap().parse().unwrap();
        v["chiave"] = serde_json::to_value(falsa.seal_for(&pk_bruno, space, cond, bruno.id).unwrap()).unwrap();
        let ids: Vec<String> = v["oggetti"].as_object().unwrap().keys().cloned().collect();
        for id in ids {
            let g = v["oggetti"][&id]["g"].as_u64().unwrap() as u32;
            let oid: Uuid = id.parse().unwrap();
            let k = falsa.wrap_object_key(space, oid, g, &falsa.object_key(space, oid, g));
            v["oggetti"][&id]["k"] = serde_json::to_value(k).unwrap();
        }
        s.sync.scrivi(anna.id, space, &key, cur.rev, Some(&serde_json::to_vec(&v).unwrap())).unwrap();
    };
    let opens_with_fake = |space: Uuid, id: Uuid| {
        let bytes = s.sync.leggi(anna.id, space, &format!("objects/{id}.json")).unwrap().dati;
        cs_store::Sealer::new().open_object_keys(space, &bytes, &|o, g, _| Some(falsa.object_key(space, o, g))).is_ok()
    };
    let alarms = |v: &Value, space: Uuid| space_of(v, space)["allarmi"].to_string();
    let versione = |space: Uuid| cs_web::sincro::load_state(&b.core(), space).unwrap().documenti.unwrap().versione;

    // Anna condivide un capitolo con Bruno, che lo scarica.
    let ca = a.core();
    let saga = ca.create_space(&Actor::local(), "La saga").unwrap().id;
    let cap = doc(&ca, saga, "Il valico", &["Il vento fischiava."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}/oggetti/{cap}/persone"), Some(json!({ "nome": "bruno", "ruolo": "editor" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    a.sync().await;
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let v1 = versione(saga);
    assert!(v1 >= 1, "il file porta la sua versione");
    let db = rusqlite::Connection::open(s.dir.path().join("sync").join("sync.db")).unwrap();
    let vecchio = s.sync.leggi(anna.id, saga, &key).unwrap().dati;
    let firma_vecchia: Vec<u8> = db.query_row("SELECT firma FROM file WHERE chiave = ?1", [&key], |r| r.get(0)).unwrap();

    // 1. Il file falso: Bruno non lo prende, e ciò che scrive il server non lo legge.
    forge(saga);
    let v = b.sync().await;
    assert!(alarms(&v, saga).contains("non ha firmato"), "{v}");
    b.edit(saga, cap, 0, "Il vento fischiava, scrisse Bruno.");
    b.sync().await;
    assert!(!opens_with_fake(saga, cap), "il server non legge ciò che Bruno manda");
    // Anna riceve la modifica di Bruno e rimette il suo file; Bruno lo prende.
    a.sync().await;
    assert_eq!(a.texts(saga, cap), ["Il vento fischiava, scrisse Bruno."]);
    b.call("DELETE", &format!("/api/sincro/spazi/{saga}/allarmi"), None).await;
    let v = b.sync().await;
    assert_eq!(space_of(&v, saga)["allarmi"], json!([]), "{v}");
    let v2 = versione(saga);
    assert!(v2 > v1, "il file di Anna, riscritto: {v1} → {v2}");

    // 2. Il server rimanda il file di prima, con la firma di Anna di allora: troppo vecchio.
    let cur = s.sync.leggi(anna.id, saga, &key).unwrap().rev;
    s.sync.scrivi_firmato(anna.id, saga, &key, cur, Some(&vecchio), Some(&firma_vecchia)).unwrap();
    let v = b.sync().await;
    assert!(alarms(&v, saga).contains("versione vecchia"), "{v}");
    assert_eq!(versione(saga), v2);
    drop(db);

    // 3. Il primo download: il file falso c'è già prima che Bruno scarichi.
    let diario = ca.create_space(&Actor::local(), "Diario").unwrap().id;
    let pagina = doc(&ca, diario, "Pagina", &["Neve fresca."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{diario}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{diario}/oggetti/{pagina}/persone"), Some(json!({ "nome": "bruno", "ruolo": "editor" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    a.sync().await;
    forge(diario);
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{diario}"), None).await;
    assert_ne!(st, StatusCode::OK, "un file di condivisione non firmato da Anna non si scarica: {v}");
    assert!(b.core().space_meta_for_sync(diario).is_err());
    a.sync().await;
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{diario}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(b.texts(diario, pagina), ["Neve fresca."]);
}

/// Bruno receives a document and then the whole space; Anna removes him from the space. He
/// must lose everything, including the documents he had before, on the server and in the keys
/// (verification of the 30 November 2026 fixes, 2.1).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn togliere_un_membro_toglie_anche_i_documenti() {
    let s = server().await;
    let new_account = |u: &'static str, n: &'static str| {
        let inv = s.users.create_invite(None, false).unwrap();
        s.users.accept_invite(&inv, &cs_users::NewAccount { username: u, name: n, email: "", password: PW }).unwrap().0
    };
    let anna = new_account("anna", "Anna");
    let bruno = new_account("bruno", "Bruno");
    let mut apps = Vec::new();
    for u in [anna.id, bruno.id] {
        let x = app();
        let (st, _) = x.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
        assert_eq!(st, StatusCode::OK);
        link(&x, &s, u).await;
        for _ in 0..40 {
            if s.sync.chiave_pubblica(u).unwrap().is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        apps.push(x);
    }
    let (a, b) = (&apps[0], &apps[1]);
    let ca = a.core();
    let saga = ca.create_space(&Actor::local(), "La saga").unwrap().id;
    let cap = doc(&ca, saga, "Il valico", &["Il vento fischiava."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    // Prima un documento, poi tutto lo spazio.
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}/oggetti/{cap}/persone"), Some(json!({ "nome": "bruno", "ruolo": "editor" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    a.sync().await;
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}/persone"), Some(json!({ "nome": "bruno", "ruolo": "editor" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    a.sync().await;
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(b.texts(saga, cap), ["Il vento fischiava."]);
    // Anna lo toglie dallo spazio.
    let (st, v) = a.call("DELETE", &format!("/api/sincro/spazi/{saga}/persone/{}", bruno.id), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    a.sync().await;
    a.sync().await;
    assert!(s.sync.leggi(bruno.id, saga, &format!("objects/{cap}.json")).is_err(), "il server non gli dà più il documento");
    let stato = cs_web::sincro::load_state(&ca, saga).unwrap();
    assert!(!stato.condivisioni.contains_key(&bruno.id), "nessuna condivisione di documenti per Bruno");
    let key = format!("condivisioni/{}.json", bruno.id);
    assert!(s.sync.leggi(anna.id, saga, &key).is_err(), "il suo file di condivisione non c'è più");
}

/// The server sends a document recipient an old version of an object signed by the owner,
/// or an invented deletion (verification of the 30 November 2026 fixes, 2.6). Bruno has no
/// space journal and used to apply anything signed. Now the share file (signed, with its
/// `versione`) states the version and fingerprint of every object, so Bruno does not go back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn chi_riceve_non_torna_a_una_versione_vecchia() {
    let s = server().await;
    let new_account = |u: &'static str, n: &'static str| {
        let inv = s.users.create_invite(None, false).unwrap();
        s.users.accept_invite(&inv, &cs_users::NewAccount { username: u, name: n, email: "", password: PW }).unwrap().0
    };
    let anna = new_account("anna", "Anna");
    let bruno = new_account("bruno", "Bruno");
    let mut apps = Vec::new();
    for u in [anna.id, bruno.id] {
        let x = app();
        let (st, _) = x.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
        assert_eq!(st, StatusCode::OK);
        link(&x, &s, u).await;
        for _ in 0..40 {
            if s.sync.chiave_pubblica(u).unwrap().is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        apps.push(x);
    }
    let (a, b) = (&apps[0], &apps[1]);
    let ca = a.core();
    let saga = ca.create_space(&Actor::local(), "La saga").unwrap().id;
    let cap = doc(&ca, saga, "Il valico", &["Prima versione."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}/oggetti/{cap}/persone"), Some(json!({ "nome": "bruno", "ruolo": "lettore" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    a.sync().await;
    a.sync().await;
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(b.texts(saga, cap), ["Prima versione."]);
    // La versione di adesso sul server, con la firma di Anna: quella che il server rimanderà.
    let key = format!("objects/{cap}.json");
    let db = rusqlite::Connection::open(s.dir.path().join("sync").join("sync.db")).unwrap();
    let vecchia = s.sync.leggi(anna.id, saga, &key).unwrap().dati;
    let firma: Vec<u8> = db.query_row("SELECT firma FROM file WHERE chiave = ?1", [&key], |r| r.get(0)).unwrap();
    // Anna cambia il testo; Bruno lo riceve.
    a.edit(saga, cap, 0, "Seconda versione.");
    a.sync().await;
    a.sync().await;
    b.sync().await;
    b.sync().await;
    assert_eq!(b.texts(saga, cap), ["Seconda versione."]);
    // 1. Il server rimanda la prima, firmata da Anna, come una versione nuova.
    let cur = s.sync.leggi(anna.id, saga, &key).unwrap().rev;
    s.sync.scrivi_firmato(anna.id, saga, &key, cur, Some(&vecchia), Some(&firma)).unwrap();
    let v = b.sync().await;
    assert_eq!(b.texts(saga, cap), ["Seconda versione."], "Bruno non torna alla prima: {}", space_of(&v, saga));
    // 2. Un'eliminazione inventata: l'oggetto resta (lo elenca ancora il file di condivisione).
    let cur = s.sync.leggi(anna.id, saga, &key).unwrap().rev;
    s.sync.scrivi(anna.id, saga, &key, cur, None).unwrap();
    b.sync().await;
    assert_eq!(b.texts(saga, cap), ["Seconda versione."], "l'eliminazione inventata non toglie l'oggetto");
    drop(db);
    // (Dalla parte di Anna, il file che il server ha cambiato aspetta il suo registro e ne
    // blocca gli invii finché non si risolve: il limite già scritto in
    // `docs/sincronizzazione.md`, «Registro dello spazio», «Da sapere».)
}

/// Un legame fra segnalibri verso un documento non condiviso non rivela niente di quel
/// documento: Anna lega un punto di B a un segnalibro «segreto» di A e condivide solo B con
/// Bruno; nel pannello delle relazioni di B, sull'app di Bruno, il legame verso A è solo un
/// riferimento rotto: il titolo del segnalibro («segreto») e quello di A non compaiono in
/// nessun campo. Il filtro dei documenti leggibili del core è provato in `cs-core`
/// (`capi_verso_documenti_illeggibili_non_si_vedono`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn capi_non_rivelano_segnalibri_illeggibili() {
    let s = server().await;
    let new_account = |u: &'static str, n: &'static str| {
        let inv = s.users.create_invite(None, false).unwrap();
        s.users.accept_invite(&inv, &cs_users::NewAccount { username: u, name: n, email: "", password: PW }).unwrap().0
    };
    let anna = new_account("anna", "Anna");
    let bruno = new_account("bruno", "Bruno");
    let a = app();
    let (st, _) = a.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&a, &s, anna.id).await;
    let b = app();
    let (st, _) = b.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&b, &s, bruno.id).await;
    for _ in 0..40 {
        if s.sync.chiave_pubblica(bruno.id).unwrap().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    // Anna: A con un segnalibro «segreto», B con un segnalibro suo, legati nei due sensi.
    let ca = a.core();
    let me = Actor::local();
    let sp = ca.create_space(&me, "Racconti").unwrap().id;
    let segnalibro = |id: &str, titolo: &str| {
        let v = json!({ "type": cs_model::BOOKMARK_TYPE, "id": id, "titolo": titolo, "colore": "viola" });
        Segment::Other(v.as_object().unwrap().clone())
    };
    let con_segnalibro = |titolo: &str, id: &str, nome: &str| {
        let doc = doc(&ca, sp, titolo, &[]);
        let block = Block::paragraph(vec![Segment::text("Qui "), segnalibro(id, nome), Segment::text(" e oltre.")]);
        ca.apply_ops(&me, sp, doc, vec![Op::InsertBlock { after: None, block }]).unwrap();
        doc
    };
    let doc_a = con_segnalibro("Il nascosto", "bm-a", "segreto");
    let doc_b = con_segnalibro("Il condiviso", "bm-b", "visibile");
    let capi = |da: &str, a: &str| cs_model::Anchors { da: Some(da.into()), a: Some(a.into()) };
    ca.link_ends(&me, sp, doc_b, "vedi", doc_a, &capi("bm-b", "bm-a"), Some(doc_b), false).unwrap();
    ca.link_ends(&me, sp, doc_a, "vedi", doc_b, &capi("bm-a", "bm-b"), Some(doc_a), false).unwrap();
    let vista = serde_json::to_string(&ca.relation_view(&me, sp, doc_b).unwrap()).unwrap();
    assert!(vista.contains("segreto"), "Anna lo vede: {vista}");
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{sp}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{sp}/oggetti/{doc_b}/persone"), Some(json!({ "nome": "bruno", "ruolo": "lettore" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");

    // Bruno riceve solo B.
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{sp}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    b.sync().await;
    let cb = b.core();
    assert!(has(&cb, sp, doc_b) && !has(&cb, sp, doc_a));
    let view = cb.relation_view(&me, sp, doc_b).unwrap();
    // L'app di Bruno non ha A: il legame (che sta nel file di B, che Bruno legge) si vede
    // come riferimento rotto, senza niente di A: né titolo, né tipo, né il segnalibro.
    let verso_a: Vec<_> = view.sections.iter().flat_map(|sec| sec.items.iter()).filter(|i| i.id == doc_a).collect();
    assert_eq!(verso_a.len(), 1, "{verso_a:?}");
    let it = verso_a[0];
    assert_eq!((it.owner, it.title.as_deref(), it.type_key.as_deref()), (doc_b, None, None));
    assert_eq!(it.qui.as_ref().and_then(|q| q.title.as_deref()), Some("visibile"));
    let altro = it.altro.as_ref().unwrap();
    assert_eq!((altro.id.as_str(), altro.title.as_deref(), altro.color.as_str()), ("bm-a", None, ""));
    let vista = serde_json::to_string(&view).unwrap();
    for segreto in ["segreto", "Il nascosto"] {
        assert!(!vista.contains(segreto), "«{segreto}» nella vista di Bruno: {vista}");
    }
    // Nemmeno dall'API.
    let (st, v) = b.call("GET", &format!("/api/spaces/{sp}/objects/{doc_b}/relation-view"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(!v.to_string().contains("segreto") && !v.to_string().contains("Il nascosto"), "{v}");
}
