//! Real synchronization (phase 10.7): a server on a port, two computers linked to the same
//! account. A plain and an encrypted space travel between them; different edits merge, the
//! same paragraph changed twice keeps both versions, deletions arrive in the trash, and the
//! server never sees plain text.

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

/// A running test server: an empty workspace, its users and sync stores, and its URL.
struct Server {
    /// The server's temp directory (torn down when dropped).
    dir: tempfile::TempDir,
    /// The server's users store.
    users: Arc<Users>,
    /// The server's base URL, on a free local port.
    url: String,
    /// The server's sync archive: the register tests tamper with it directly.
    sync: Arc<SyncStore>,
}

/// Starts a server on a free port (users, sync store, empty workspace) and returns it.
/// The server has no local workspace and no encryption of its own.
async fn server() -> Server {
    let dir = tempfile::tempdir().unwrap();
    let auth = AuthConfig { token: None, allowed_origins: Vec::new() };
    let users = Arc::new(Users::open(dir.path()).unwrap());
    let sync = Arc::new(SyncStore::open(&dir.path().join("sync"), Limiti::default()).unwrap());
    let state = AppState::with_workspace(None, Arc::new(auth), None, false).with_users(Arc::clone(&users)).with_sync(Arc::clone(&sync));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
    Server { dir, users, url, sync }
}

/// A test app: its own data core, export config, token auth, crypto and link state, kept in
/// a fresh temp directory.
struct App {
    /// The app's temp directory (torn down when dropped).
    dir: tempfile::TempDir,
    /// The full app state used by the router.
    state: AppState,
}

/// A test app: its own data core, export config, token auth, crypto and link state.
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
    /// Returns the app's core (used directly by the tests to set up data).
    fn core(&self) -> Arc<Core> {
        self.state.core()
    }

    /// Sends an authenticated request to the app; returns the status and the JSON body
    /// (`Null` if it isn't JSON).
    ///
    /// Builds a request to `uri` with the bearer token and an optional JSON body, runs it
    /// straight through the router, and returns the status and the parsed body.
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

    /// The HTML of a page of the app (`/`, `/ui/nav`…).
    async fn html(&self, uri: &str) -> String {
        let req = Request::builder().uri(uri).header(header::AUTHORIZATION, format!("Bearer {TOKEN}")).body(Body::empty()).unwrap();
        let resp = router(self.state.clone()).oneshot(req).await.unwrap();
        String::from_utf8_lossy(&resp.into_body().collect().await.unwrap().to_bytes()).into_owned()
    }

    /// A sync round, which must succeed.
    ///
    /// Calls `/api/sincro/ora` and asserts that it answers `OK`, returning the response body.
    async fn sync(&self) -> Value {
        let (s, v) = self.call("POST", "/api/sincro/ora", None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }

    /// The text of an object's paragraphs.
    ///
    /// Reads the object and returns each paragraph as its plain text (all segments joined).
    fn texts(&self, space: Uuid, id: Uuid) -> Vec<String> {
        let o = self.core().get_object(&Actor::local(), space, id).unwrap().object;
        o.body.iter().flatten().map(|b| {
            let mut s = String::new();
            b.walk(&mut |_, seg| s.push_str(&cs_model::plain_text(seg.unwrap_or_default())));
            s
        }).collect()
    }

    /// Replaces the paragraph at `index` with `text`, in an update op on its current block.
    ///
    /// Applies an `UpdateBlock` op based on the current block's fingerprint, so the change
    /// is recorded as a normal local edit.
    fn edit(&self, space: Uuid, id: Uuid, index: usize, text: &str) {
        let core = self.core();
        let o = core.get_object(&Actor::local(), space, id).unwrap().object;
        let old = &o.body.as_ref().unwrap()[index];
        let block = Block { id: old.id, ..Block::paragraph(vec![Segment::text(text)]) };
        core.apply_ops(&Actor::local(), space, id, vec![Op::UpdateBlock { id: old.id, base: old.hash(), block }]).unwrap();
    }
}

/// Links the app to the `user` on the server, as the device `prova`, and opens its keyring
/// (see [`link_as`]).
async fn link(a: &App, s: &Server, user: Uuid) {
    link_as(a, s, user, "prova").await;
}

/// Links the app to the `user` on the server as the given device and opens its keyring.
///
/// Asks the server for a link, confirms it with the server's users store, then polls
/// `/api/collegamento` until the link arrives (40 × 250 ms), and opens the keyring with
/// the test password. Panics if the link never arrives.
async fn link_as(a: &App, s: &Server, user: Uuid, device: &str) {
    let (st, p) = a.call("POST", "/api/collegamento", Some(json!({ "server": s.url, "dispositivo": device }))).await;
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

/// All files under `dir`, recursively, whose bytes contain `needle`.
///
/// Used to assert that no plain text or plain file names leak into the server's sync store
/// or the app's data directory.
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
///
/// Creates a `capitolo` object with `titolo` set to `title`, then inserts one paragraph per
/// string (in order) as its body.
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

/// Two computers, one account: a plain and an encrypted space travel between them; edits on
/// both merge, the same paragraph changed twice keeps both versions, deletions arrive in the
/// trash, and the server never sees plain text.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn due_computer_uno_spazio_in_chiaro_e_uno_cifrato() {
    let s = server().await;
    let inv = s.users.create_invite(None, false).unwrap();
    let (anna, _) = s.users.accept_invite(&inv, &cs_users::NewAccount { username: "anna", name: "Anna", email: "", password: PW }).unwrap();

    // Computer A: portachiavi, uno spazio in chiaro con un capitolo e un'immagine.
    let a = app();
    let (st, _) = a.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&a, &s, anna.id).await;
    let ca = a.core();
    let romanzo = ca.create_space(&Actor::local(), "Romanzo della valle").unwrap().id;
    let cap = doc(&ca, romanzo, "Il ghiacciaio", &["Primo paragrafo.", "Secondo paragrafo.", "Terzo paragrafo."]);
    let gif = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\xff\xff\xff\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";
    let img = ca.put_media(&Actor::local(), romanzo, gif).unwrap();

    // Si sincronizza: tutto sul server, niente in chiaro.
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{romanzo}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["stato"]["stato"], json!("ok"), "{v}");
    assert!(v["stato"]["inviati"].as_u64().unwrap() >= 3, "{v}");
    for needle in ["ghiacciaio", "Primo paragrafo", "Romanzo della valle", "GIF89a", "capitolo"] {
        assert!(grep(&s.dir.path().join("sync"), needle).is_empty(), "«{needle}» in chiaro sul server");
    }
    // L'immagine sul server ha un nome con chiave: il suo nome qui (l'impronta del contenuto)
    // non c'è.
    let local_name = img.src.strip_prefix("media/").unwrap().split('.').next().unwrap().to_owned();
    assert!(grep(&s.dir.path().join("sync"), &local_name[..24]).is_empty(), "nome dell'immagine in chiaro sul server");
    // Un secondo giro non manda niente.
    let v = a.sync().await;
    let me = v["spazi"].as_array().unwrap().iter().find(|x| x["id"] == json!(romanzo)).unwrap().clone();
    assert_eq!((me["stato"]["inviati"].as_u64(), me["stato"]["ricevuti"].as_u64()), (Some(0), Some(0)), "{me}");

    // Computer B: riceve il portachiavi; lo spazio è sul server e lo scarica.
    let b = app();
    link(&b, &s, anna.id).await;
    let (_, v) = b.call("GET", "/api/sincro", None).await;
    let remote_only = v["spazi"].as_array().unwrap().iter().find(|x| x["id"] == json!(romanzo)).unwrap().clone();
    assert_eq!(remote_only["qui"], json!(false), "{v}");
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{romanzo}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let cb = b.core();
    assert_eq!(cb.space_meta_for_sync(romanzo).unwrap().name, "Romanzo della valle");
    assert!(cb.space_meta_for_sync(romanzo).unwrap().cifratura.is_none(), "in chiaro come su A");
    assert_eq!(b.texts(romanzo, cap), ["Primo paragrafo.", "Secondo paragrafo.", "Terzo paragrafo."]);
    let name = img.src.strip_prefix("media/").unwrap();
    assert_eq!(cb.read_media_for_sync(romanzo, name).unwrap().unwrap(), gif);

    // Modifiche diverse sui due computer, prima di sincronizzare: si uniscono.
    a.edit(romanzo, cap, 0, "Primo, riscritto su A.");
    b.edit(romanzo, cap, 2, "Terzo, riscritto su B.");
    a.sync().await;
    let v = b.sync().await;
    assert!(v.to_string().contains("\"conflitti\":0"), "{v}");
    a.sync().await;
    let expected = ["Primo, riscritto su A.", "Secondo paragrafo.", "Terzo, riscritto su B."];
    assert_eq!(a.texts(romanzo, cap), expected);
    assert_eq!(b.texts(romanzo, cap), expected);

    // Lo stesso paragrafo cambiato su tutti e due: restano tutte e due le versioni.
    a.edit(romanzo, cap, 1, "Secondo secondo A.");
    b.edit(romanzo, cap, 1, "Secondo secondo B.");
    a.sync().await;
    b.sync().await;
    a.sync().await;
    let ta = a.texts(romanzo, cap);
    assert_eq!(ta, b.texts(romanzo, cap));
    assert_eq!(ta.len(), 5, "{ta:?}");
    assert_eq!(&ta[1], "Secondo secondo B.");
    assert!(ta[2].starts_with("⚠ Conflitto"));
    assert_eq!(&ta[3], "Secondo secondo A.");

    // Un capitolo nuovo su B, poi eliminato su A: su B finisce nel cestino.
    let nuovo = doc(&cb, romanzo, "Capitolo nuovo", &["Scritto su B."]);
    b.sync().await;
    a.sync().await;
    assert_eq!(a.texts(romanzo, nuovo), ["Scritto su B."]);
    ca.trash_object(&Actor::local(), romanzo, nuovo).unwrap();
    a.sync().await;
    b.sync().await;
    assert!(cb.get_object(&Actor::local(), romanzo, nuovo).is_err(), "eliminato anche su B");
    let trash = cb.trash(&Actor::local()).unwrap();
    assert!(trash.trash.iter().any(|t| t.id == nuovo), "nel cestino di B");

    // Rinominato su B: il nome arriva su A.
    cb.rename_space(&Actor::local(), romanzo, "La valle").unwrap();
    b.sync().await;
    a.sync().await;
    assert_eq!(ca.space_meta_for_sync(romanzo).unwrap().name, "La valle");

    // Uno spazio cifrato: va e torna cifrato.
    let (st, v) = a.call("POST", "/api/spaces", Some(json!({ "name": "Diario segreto", "cifrato": true }))).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let diario = v["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    let pagina = doc(&ca, diario, "Pagina", &["Il fenicottero viola."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{diario}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(grep(&s.dir.path().join("sync"), "fenicottero").is_empty());
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{diario}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(cb.space_meta_for_sync(diario).unwrap().cifratura.is_some(), "cifrato anche su B");
    assert_eq!(b.texts(diario, pagina), ["Il fenicottero viola."]);
    assert!(grep(&b.dir.path().join("dati"), "fenicottero").is_empty(), "su B è cifrato su disco");
    // Una password dello spazio messa su A arriva su B (gli slot viaggiano con space.json).
    let (st, v) = a.call("POST", &format!("/api/spaces/{diario}/password"), Some(json!({ "password": "password del diario" }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
    a.sync().await;
    b.sync().await;
    let slots = serde_json::to_value(&cb.space_meta_for_sync(diario).unwrap().cifratura.unwrap().slots).unwrap();
    assert!(slots.to_string().contains("\"password\""), "{slots}");
    let (st, _) = b.call("POST", &format!("/api/spaces/{diario}/blocca"), None).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, v) = b.call("POST", &format!("/api/spaces/{diario}/apri"), Some(json!({ "password": "password del diario" }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "su B si apre con la password messa su A: {v}");
    // Bloccato su A: non si sincronizza, e lo dice.
    let (st, _) = a.call("POST", &format!("/api/spaces/{diario}/blocca"), None).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let v = a.sync().await;
    let me = v["spazi"].as_array().unwrap().iter().find(|x| x["id"] == json!(diario)).unwrap().clone();
    assert_eq!(me["stato"]["stato"], json!("bloccato"), "{me}");

    // Smettere di sincronizzare (e togliere dal server).
    let (st, v) = a.call("DELETE", &format!("/api/sincro/spazi/{diario}"), Some(json!({ "anche_dal_server": true }))).await;
    assert_eq!((st, v["eliminato_dal_server"].as_bool()), (StatusCode::OK, Some(true)), "{v}");
}

/// The version history travels with the space: saved versions arrive with their author and
/// device, stay signed, and follow renames and deletions — also in an encrypted space.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn la_cronologia_viaggia_con_lo_spazio() {
    use cs_core::RevisionKind;
    let s = server().await;
    let inv = s.users.create_invite(None, false).unwrap();
    let (anna, _) = s.users.accept_invite(&inv, &cs_users::NewAccount { username: "anna", name: "Anna", email: "", password: PW }).unwrap();
    let me = Actor::local();

    // Computer A: un capitolo con due versioni salvate, prima di sincronizzare.
    let a = app();
    let (st, _) = a.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link_as(&a, &s, anna.id, "Computer A").await;
    let ca = a.core();
    let sp = ca.create_space(&me, "Romanzo").unwrap().id;
    let cap = doc(&ca, sp, "Il bivacco", &["Prima riga.", "Seconda riga."]);
    let (st, _) = a.call("POST", &format!("/api/sincro/spazi/{sp}"), None).await;
    assert_eq!(st, StatusCode::OK);
    let v1 = ca.save_version(&me, sp, cap, "Prima stesura", Some("da rileggere")).unwrap();
    a.edit(sp, cap, 1, "Seconda riga, riscritta.");
    let v2 = ca.save_version(&me, sp, cap, "Seconda stesura", None).unwrap();
    a.sync().await;
    for needle in ["Prima stesura", "da rileggere", "Seconda riga"] {
        assert!(grep(&s.dir.path().join("sync"), needle).is_empty(), "«{needle}» in chiaro sul server");
    }

    // Computer B: scarica lo spazio, con la cronologia di prima.
    let b = app();
    link_as(&b, &s, anna.id, "Computer B").await;
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{sp}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let cb = b.core();
    let hb = cb.history(&me, sp, cap).unwrap();
    let names: Vec<_> = hb.iter().filter_map(|r| r.name.clone()).collect();
    assert_eq!(names, ["Seconda stesura", "Prima stesura"], "{hb:?}");
    assert!(hb.iter().all(|r| r.kind != RevisionKind::External), "niente «modifica esterna» per ciò che arriva: {hb:?}");
    assert!(hb.iter().all(|r| r.da.as_deref() == Some("Computer A")), "{hb:?}");
    let (_, old) = cb.revision(&me, sp, cap, v1.rev).unwrap();
    let text: Vec<String> = old
        .body
        .iter()
        .flatten()
        .map(|b| {
            let mut s = String::new();
            b.walk(&mut |_, seg| s.push_str(&cs_model::plain_text(seg.unwrap_or_default())));
            s
        })
        .collect();
    assert_eq!(text, ["Prima riga.", "Seconda riga."]);
    // Nell'API, il computer di qui.
    let (_, v) = b.call("GET", &format!("/api/spaces/{sp}/objects/{cap}/history"), None).await;
    assert_eq!(v["dispositivo"], json!("Computer B"), "{v}");
    assert_eq!(v["revisions"][0]["da"], json!("Computer A"), "{v}");
    // Firmata da chi l'ha scritta, e la firma torna.
    assert_eq!(v["revisions"][0]["firma"]["verificata"], json!(true), "{v}");

    // Una modifica su B e una versione salvata lì: su A arrivano la modifica (senza
    // «modifica esterna») e la versione, «da Computer B».
    b.edit(sp, cap, 0, "Prima riga, da B.");
    let v3 = cb.save_version(&me, sp, cap, "Versione di B", None).unwrap();
    b.sync().await;
    a.sync().await;
    assert_eq!(a.texts(sp, cap)[0], "Prima riga, da B.");
    let ha = ca.history(&me, sp, cap).unwrap();
    assert!(ha.iter().all(|r| r.kind != RevisionKind::External), "{ha:?}");
    let from_b = ha.iter().find(|r| r.rev == v3.rev).expect("la versione di B è arrivata");
    assert_eq!(from_b.da.as_deref(), Some("Computer B"));
    assert_eq!(ha.len(), hb.len() + 1, "{ha:?}");

    // Rinominata su A, eliminata su A: su B lo stesso.
    ca.rename_version(&me, sp, cap, v1.rev, "Prima stesura (rivista)", None).unwrap();
    ca.delete_version(&me, sp, cap, v2.rev).unwrap();
    a.sync().await;
    b.sync().await;
    let hb = cb.history(&me, sp, cap).unwrap();
    let names: Vec<_> = hb.iter().filter_map(|r| r.name.clone()).collect();
    assert_eq!(names, ["Versione di B", "Prima stesura (rivista)"], "{hb:?}");
    // La versione di B si legge ancora (i suoi blocchi non dipendevano da quella eliminata).
    let (_, o) = cb.revision(&me, sp, cap, v3.rev).unwrap();
    assert_eq!(o.body.as_ref().unwrap().len(), 2);
    let (_, o) = ca.revision(&me, sp, cap, v3.rev).unwrap();
    assert_eq!(o.body.as_ref().unwrap().len(), 2);

    // Un altro giro non manda né riceve niente.
    a.sync().await;
    let v = b.sync().await;
    let me_b = v["spazi"].as_array().unwrap().iter().find(|x| x["id"] == json!(sp)).unwrap().clone();
    assert_eq!((me_b["stato"]["inviati"].as_u64(), me_b["stato"]["ricevuti"].as_u64()), (Some(0), Some(0)), "{me_b}");

    // Uno spazio cifrato: la cronologia arriva, e sul disco di B resta cifrata.
    let (st, v) = a.call("POST", "/api/spaces", Some(json!({ "name": "Diario", "cifrato": true }))).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let diario = v["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    let pagina = doc(&ca, diario, "Pagina", &["Il gipeto planava."]);
    ca.save_version(&me, diario, pagina, "Versione segreta", None).unwrap();
    let (st, _) = a.call("POST", &format!("/api/sincro/spazi/{diario}"), None).await;
    assert_eq!(st, StatusCode::OK);
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{diario}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let names: Vec<_> = cb.history(&me, diario, pagina).unwrap().into_iter().filter_map(|r| r.name).collect();
    assert_eq!(names, ["Versione segreta"]);
    for needle in ["Versione segreta", "gipeto"] {
        assert!(grep(&b.dir.path().join("dati"), needle).is_empty(), "«{needle}» in chiaro sul disco di B");
        assert!(grep(&s.dir.path().join("sync"), needle).is_empty(), "«{needle}» in chiaro sul server");
    }
}

/// The history revisions the server keeps for a space (not deleted).
fn server_history(s: &Server, user: Uuid, space: Uuid) -> Vec<String> {
    let m = s.sync.modifiche(user, space, 0, 10_000).unwrap();
    m.voci.into_iter().filter(|v| v.chiave.starts_with("history/") && !v.eliminato).map(|v| v.chiave).collect()
}

/// «Elimina la cronologia…» (5 dicembre 2026): solo qui (il server la tiene, e non torna),
/// solo dal server (qui resta, non riparte, e gli altri computer la perdono; le revisioni
/// nuove arrivano intere), ovunque; dell'elemento o di tutto l'albero; la quota si libera.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eliminare_la_cronologia_qui_dal_server_o_ovunque() {
    let s = server().await;
    let inv = s.users.create_invite(None, false).unwrap();
    let (anna, _) = s.users.accept_invite(&inv, &cs_users::NewAccount { username: "anna", name: "Anna", email: "", password: PW }).unwrap();
    let me = Actor::local();
    let a = app();
    let (st, _) = a.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link_as(&a, &s, anna.id, "Computer A").await;
    let ca = a.core();
    let sp = ca.create_space(&me, "Romanzo").unwrap().id;
    let cap = doc(&ca, sp, "Il bivacco", &["Prima riga.", "Seconda riga."]);
    let o: NewObject = serde_json::from_value(json!({ "type": "scena", "parent": cap, "fields": { "titolo": "La notte" } })).unwrap();
    let scena = ca.create_object(&me, sp, o).unwrap().object.id;
    // Più di cento parole: una revisione automatica con questo paragrafo, che la versione
    // nuova di sotto ha uguale.
    let lungo = "Il vento sul tetto della baita. ".repeat(25);
    let b0 = Block::paragraph(vec![Segment::text(lungo.trim())]);
    ca.apply_ops(&me, sp, scena, vec![Op::InsertBlock { after: None, block: b0 }]).unwrap();
    ca.save_version(&me, sp, cap, "Capitolo", None).unwrap();
    assert!(ca.history(&me, sp, scena).unwrap().iter().any(|r| r.kind == cs_core::RevisionKind::Auto));
    ca.save_version(&me, sp, scena, "Scena", None).unwrap();
    let (st, _) = a.call("POST", &format!("/api/sincro/spazi/{sp}"), None).await;
    assert_eq!(st, StatusCode::OK);
    a.sync().await;
    let b = app();
    link_as(&b, &s, anna.id, "Computer B").await;
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{sp}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let cb = b.core();
    let of = |keys: &[String], id: Uuid| keys.iter().filter(|k| k.starts_with(&format!("history/{id}/"))).count();
    let all = server_history(&s, anna.id, sp);
    let (on_cap, on_scena) = (of(&all, cap), of(&all, scena));
    assert!(on_cap > 0 && on_scena > 0, "{all:?}");
    let usato = s.sync.stato(anna.id).unwrap().usato;

    // Quanto c'è: con i figli, il capitolo e la scena.
    let base = format!("/api/spaces/{sp}/objects/{cap}/history");
    let (_, u) = a.call("GET", &format!("{base}/uso?figli=true"), None).await;
    assert_eq!((u["oggetti"].as_u64(), u["contenuti"].as_u64(), u["sincronizzato"].as_bool()), (Some(2), Some(1), Some(true)), "{u}");
    assert_eq!(u["revisioni_server"].as_u64(), Some((on_cap + on_scena) as u64), "{u}");
    assert!(u["byte"].as_u64().unwrap() > 0);

    // 1. Solo qui, solo il capitolo: il server la tiene, e non torna qui.
    let (st, v) = a.call("POST", &format!("{base}/elimina"), Some(json!({ "dove": "qui" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(v["revisioni"].as_u64().unwrap() > 0 && v["revisioni_server"] == json!(0), "{v}");
    assert!(ca.history(&me, sp, cap).unwrap().is_empty());
    a.sync().await;
    a.sync().await;
    assert!(ca.history(&me, sp, cap).unwrap().is_empty(), "la cronologia del server non torna");
    assert_eq!(of(&server_history(&s, anna.id, sp), cap), on_cap, "il server la tiene");
    assert!(!ca.history(&me, sp, scena).unwrap().is_empty());

    // 2. Dal server, con la scena: qui la scena resta, sul server niente, B la perde.
    let (st, v) = a.call("POST", &format!("{base}/elimina"), Some(json!({ "dove": "server", "figli": true }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["revisioni_server"].as_u64(), Some((on_cap + on_scena) as u64), "{v}");
    a.sync().await;
    assert!(server_history(&s, anna.id, sp).is_empty(), "{:?}", server_history(&s, anna.id, sp));
    assert!(s.sync.stato(anna.id).unwrap().usato < usato, "la quota si libera");
    let kept = ca.history(&me, sp, scena).unwrap();
    assert!(!kept.is_empty(), "qui resta");
    a.sync().await;
    assert!(server_history(&s, anna.id, sp).is_empty(), "e non riparte");
    b.sync().await;
    assert!(cb.history(&me, sp, cap).unwrap().is_empty() && cb.history(&me, sp, scena).unwrap().is_empty());

    // Una versione nuova della scena: arriva a B intera (i blocchi tenuti solo su A non
    // contano come già mandati).
    let nuova = ca.save_version(&me, sp, scena, "Dopo", None).unwrap();
    a.sync().await;
    assert_eq!(of(&server_history(&s, anna.id, sp), scena), 1);
    b.sync().await;
    let (_, o) = cb.revision(&me, sp, scena, nuova.rev).unwrap();
    assert_eq!(o.body.as_ref().map(Vec::len), Some(1), "la revisione arriva con il testo");
    assert_eq!(ca.history(&me, sp, scena).unwrap().len(), kept.len() + 1);

    // 3. Ovunque, solo la scena: qui e sul server.
    let (st, v) = a.call("POST", &format!("/api/spaces/{sp}/objects/{scena}/history/elimina"), Some(json!({ "dove": "ovunque" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["revisioni_server"].as_u64(), Some(1), "{v}");
    a.sync().await;
    b.sync().await;
    assert!(ca.history(&me, sp, scena).unwrap().is_empty());
    assert!(cb.history(&me, sp, scena).unwrap().is_empty());
    assert!(server_history(&s, anna.id, sp).is_empty());

    // Uno spazio che non si sincronizza: solo qui.
    let altro = ca.create_space(&me, "Appunti").unwrap().id;
    let nota = doc(&ca, altro, "Nota", &["Una riga."]);
    ca.save_version(&me, altro, nota, "V", None).unwrap();
    let url = format!("/api/spaces/{altro}/objects/{nota}/history/elimina");
    assert_eq!(a.call("POST", &url, Some(json!({ "dove": "server" }))).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(a.call("POST", &url, Some(json!({ "dove": "qui" }))).await.0, StatusCode::OK);
    assert!(ca.history(&me, altro, nota).unwrap().is_empty());
}

/// The space entry with `id` from a `/api/sincro` answer's `spazi` array, or `Null` when
/// the space isn't among them.
fn space_of(v: &Value, id: Uuid) -> Value {
    v["spazi"].as_array().unwrap().iter().find(|x| x["id"] == json!(id)).cloned().unwrap_or(Value::Null)
}

/// The space register (§6.8): a server that re-sends old content as new, invents a deletion
/// or re-sends an old register cannot change anything on the other computer; an old register
/// is an alarm.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn il_registro_scopre_un_server_che_bara() {
    let s = server().await;
    let inv = s.users.create_invite(None, false).unwrap();
    let (anna, _) = s.users.accept_invite(&inv, &cs_users::NewAccount { username: "anna", name: "Anna", email: "", password: PW }).unwrap();
    let a = app();
    let (st, _) = a.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&a, &s, anna.id).await;
    let ca = a.core();
    let romanzo = ca.create_space(&Actor::local(), "Romanzo della valle").unwrap().id;
    let cap = doc(&ca, romanzo, "Il ghiacciaio", &["Prima versione."]);
    let nota = doc(&ca, romanzo, "Una nota", &["Da non perdere."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{romanzo}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    // Il registro c'è, ed è una busta.
    let reg1 = s.sync.leggi(anna.id, romanzo, "registro.json").unwrap().dati;
    let text = String::from_utf8_lossy(&reg1);
    assert!(text.contains("busta") && !text.contains("objects/"), "{text}");

    let b = app();
    link(&b, &s, anna.id).await;
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{romanzo}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    b.sync().await;
    assert_eq!(b.texts(romanzo, cap), ["Prima versione."]);

    // Una modifica vera arriva, confermata dal registro; nessun allarme, niente in attesa.
    let key = format!("objects/{cap}.json");
    let old_cap = s.sync.leggi(anna.id, romanzo, &key).unwrap().dati;
    a.edit(romanzo, cap, 0, "Seconda versione.");
    a.sync().await;
    let v = b.sync().await;
    assert_eq!(b.texts(romanzo, cap), ["Seconda versione."]);
    let me = space_of(&v, romanzo);
    assert_eq!((me["allarmi"].as_array().map(Vec::len), me["in_attesa"].as_u64()), (Some(0), Some(0)), "{me}");

    // 1. Il server rimanda la versione vecchia come se fosse nuova: B non la prende.
    let cur = s.sync.leggi(anna.id, romanzo, &key).unwrap().rev;
    s.sync.scrivi(anna.id, romanzo, &key, cur, Some(&old_cap)).unwrap();
    // 2. Il server inventa un'eliminazione: B non elimina.
    let nkey = format!("objects/{nota}.json");
    let cur = s.sync.leggi(anna.id, romanzo, &nkey).unwrap().rev;
    s.sync.scrivi(anna.id, romanzo, &nkey, cur, None).unwrap();
    let v = b.sync().await;
    assert_eq!(b.texts(romanzo, cap), ["Seconda versione."], "la versione vecchia non è passata");
    assert_eq!(b.texts(romanzo, nota), ["Da non perdere."], "l'eliminazione inventata non è passata");
    let me = space_of(&v, romanzo);
    assert_eq!(me["in_attesa"].as_u64(), Some(2), "{me}");

    // 3. Il server rimanda un registro vecchio: allarme, e lo si ignora.
    let cur = s.sync.leggi(anna.id, romanzo, "registro.json").unwrap().rev;
    s.sync.scrivi(anna.id, romanzo, "registro.json", cur, Some(&reg1)).unwrap();
    let v = b.sync().await;
    let me = space_of(&v, romanzo);
    let alarms = me["allarmi"].as_array().cloned().unwrap_or_default();
    assert_eq!(alarms.len(), 1, "{me}");
    assert!(alarms[0]["messaggio"].as_str().unwrap().contains("registro dello spazio più vecchio"), "{me}");
    assert_eq!(b.texts(romanzo, cap), ["Seconda versione."]);
    // «Ho visto»: l'avviso si toglie.
    let (st, _) = b.call("DELETE", &format!("/api/sincro/spazi/{romanzo}/allarmi"), None).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (_, v) = b.call("GET", "/api/sincro", None).await;
    assert_eq!(space_of(&v, romanzo)["allarmi"], json!([]));

    // 4. Un registro che non si apre (manomesso): allarme.
    let cur = s.sync.leggi(anna.id, romanzo, "registro.json").unwrap().rev;
    let mut bad: Value = serde_json::from_slice(&reg1).unwrap();
    bad["busta"]["n"] = json!("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA");
    s.sync.scrivi(anna.id, romanzo, "registro.json", cur, Some(&serde_json::to_vec(&bad).unwrap())).unwrap();
    let v = b.sync().await;
    let me = space_of(&v, romanzo);
    assert!(me["allarmi"].to_string().contains("non si apre"), "{me}");

    // Il lavoro vero continua: A scrive ancora (il registro si riscrive sopra quello
    // manomesso), e B riceve.
    let other = doc(&ca, romanzo, "Un capitolo nuovo", &["Scritto dopo."]);
    a.sync().await;
    b.sync().await;
    assert_eq!(b.texts(romanzo, other), ["Scritto dopo."]);
}

/// A space of ours whose sync state was saved before roles existed (an empty `ruolo`): when
/// the server no longer has it, the copy here stays. It must not be taken for a received space
/// whose access was revoked, which is deleted without the trash.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn uno_spazio_nostro_senza_ruolo_non_si_elimina() {
    let s = server().await;
    let inv = s.users.create_invite(None, false).unwrap();
    let anna = s.users.accept_invite(&inv, &cs_users::NewAccount { username: "anna", name: "Anna", email: "", password: PW }).unwrap().0;
    let a = app();
    let (st, _) = a.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&a, &s, anna.id).await;
    let core = a.core();
    let saga = core.create_space(&Actor::local(), "Racconti").unwrap().id;
    let uno = doc(&core, saga, "Il primo", &["La neve cadeva sul rifugio."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{saga}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    // Lo stato com'era prima dei ruoli.
    let path = core.data_dir().join("sync").join(format!("{saga}.json"));
    let mut state: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    state["ruolo"] = json!("");
    std::fs::write(&path, state.to_string()).unwrap();
    s.sync.elimina_spazio(anna.id, saga).unwrap();
    a.sync().await;
    assert!(core.get_object(&Actor::local(), saga, uno).is_ok(), "la copia resta");
}

/// Uno spazio scaricato che non ha ancora finito il primo giro (21 dicembre 2026) ha il nome
/// provvisorio: il pannello e la pagina iniziale dicono «Sincronizzazione in corso…», e il
/// segno torna `ok` dopo il giro.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lo_spazio_al_primo_giro_si_vede_in_corso() {
    let s = server().await;
    let inv = s.users.create_invite(None, false).unwrap();
    let (anna, _) = s.users.accept_invite(&inv, &cs_users::NewAccount { username: "anna", name: "Anna", email: "", password: PW }).unwrap();
    let a = app();
    let (st, _) = a.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&a, &s, anna.id).await;
    let space = a.core().create_space(&Actor::local(), "Romanzo della valle").unwrap().id;
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{space}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");

    let b = app();
    link(&b, &s, anna.id).await;
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{space}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let mark = |html: &str| {
        let at = html.find(&space.to_string()).unwrap_or_else(|| panic!("spazio non nel pannello: {html}"));
        let rest = &html[at..];
        let i = rest.find("data-sync=\"").expect("segno della sincronizzazione") + 11;
        rest[i..i + rest[i..].find('"').unwrap()].to_owned()
    };
    assert_eq!(mark(&b.html("/ui/nav").await), "ok");

    // Come subito dopo lo scaricamento, prima che il giro finisca: lo stato non ha ancora
    // un «ultimo».
    let path = walk(&b.dir.path().join("dati")).into_iter().find(|p| p.ends_with(format!("{space}.json")) && p.parent().is_some_and(|d| d.ends_with("sync"))).expect("stato della sincronizzazione");
    let mut state: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    state["ultimo"] = json!(0);
    std::fs::write(&path, serde_json::to_vec(&state).unwrap()).unwrap();
    let nav = b.html("/ui/nav").await;
    assert_eq!(mark(&nav), "in_corso");
    assert!(nav.contains("class=\"space-syncing\""), "{nav}");
    let home = b.html("/").await;
    assert!(home.contains("class=\"space-syncing\""), "{home}");

    b.sync().await;
    // Nessun giro in corso: sul telefono lo schermo può spegnersi.
    assert_eq!(b.call("GET", "/api/sincro/attivo", None).await.1, json!({ "attivo": false }));
    assert_eq!(mark(&b.html("/ui/nav").await), "ok");
    assert!(!b.html("/").await.contains("space-syncing"));
}

/// All files under `dir`, recursively.
fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() { out.extend(walk(&p)) } else { out.push(p) }
    }
    out
}

/// A relay to `target` that, while `cut` is on, closes a connection once it has carried more
/// than `limit` bytes from the server: an answer that stops halfway, as on a phone whose
/// network goes away or whose request takes too long.
async fn cutting_network(target: &str, limit: usize) -> (String, tokio::sync::watch::Sender<bool>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let target = target.trim_start_matches("http://").to_owned();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = tokio::sync::watch::channel(false);
    tokio::spawn(async move {
        loop {
            let (inside, _) = listener.accept().await.unwrap();
            let (target, cut) = (target.clone(), rx.clone());
            tokio::spawn(async move {
                let outside = tokio::net::TcpStream::connect(target).await.unwrap();
                let (mut ir, mut iw) = inside.into_split();
                let (mut or, mut ow) = outside.into_split();
                let up = tokio::spawn(async move {
                    let _ = tokio::io::copy(&mut ir, &mut ow).await;
                });
                let (mut buf, mut carried) = (vec![0u8; 64 * 1024], 0);
                loop {
                    let n = match or.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    carried += n;
                    if *cut.borrow() && carried > limit {
                        break;
                    }
                    if iw.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                }
                up.abort();
            });
        }
    });
    (url, tx)
}

/// An answer that stops halfway (21 dicembre 2026): it was taken for an empty one, so the
/// download believed the server did not have the files, the round ended «ok» with one file
/// out of many, the cursor went past them and the registry raised alarms. Now the round fails
/// and the next one, with the network back, brings everything.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn una_risposta_interrotta_non_finisce_ok() {
    let s = server().await;
    let inv = s.users.create_invite(None, false).unwrap();
    let (anna, _) = s.users.accept_invite(&inv, &cs_users::NewAccount { username: "anna", name: "Anna", email: "", password: PW }).unwrap();
    let a = app();
    let (st, _) = a.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&a, &s, anna.id).await;
    let ca = a.core();
    let space = ca.create_space(&Actor::local(), "Romanzo grande").unwrap().id;
    let docs: Vec<Uuid> = (0..12).map(|i| doc(&ca, space, &format!("Capitolo {i}"), &["Testo."])).collect();
    for i in 0..3u8 {
        let mut img = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\xff\xff\xff\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;".to_vec();
        img.extend((0..1_500_000u32).map(|x| (x.wrapping_mul(2_654_435_761) >> 13) as u8 ^ i));
        ca.put_media(&Actor::local(), space, &img).unwrap();
    }
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{space}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");

    // B passa da una rete che taglia le risposte lunghe.
    let (net, cut) = cutting_network(&s.url, 1_000_000).await;
    let b = app();
    let (st, p) = b.call("POST", "/api/collegamento", Some(json!({ "server": net, "dispositivo": "telefono" }))).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    s.users.confirm_link(p["codice"].as_str().unwrap(), anna.id, true).unwrap();
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if b.call("GET", "/api/collegamento", None).await.1["collegato"] == json!(true) {
            break;
        }
    }
    tokio::time::sleep(Duration::from_millis(600)).await;
    let (st, v) = b.call("POST", "/api/portachiavi/apri", Some(json!({ "password": PW }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");

    cut.send(true).unwrap();
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{space}"), None).await;
    assert_ne!(st, StatusCode::OK, "il giro non doveva riuscire: {v}");
    let (_, v) = b.call("GET", "/api/sincro", None).await;
    let me = space_of(&v, space);
    assert_ne!(me["stato"]["stato"], json!("ok"), "{me}");
    assert_eq!(me["allarmi"].as_array().map_or(0, Vec::len), 0, "{me}");

    // La rete torna: il giro dopo porta tutto, senza allarmi.
    cut.send(false).unwrap();
    b.sync().await;
    let (_, v) = b.call("GET", "/api/sincro", None).await;
    let me = space_of(&v, space);
    assert_eq!(me["stato"]["stato"], json!("ok"), "{me}");
    assert_eq!(me["allarmi"].as_array().map_or(0, Vec::len), 0, "{me}");
    for d in &docs {
        assert_eq!(b.texts(space, *d), vec!["Testo.".to_owned()]);
    }
    assert_eq!(b.core().space_meta_for_sync(space).unwrap().name, "Romanzo grande");
    let media = walk(&b.dir.path().join("dati")).into_iter().filter(|p| p.to_string_lossy().contains("/media/")).count();
    assert_eq!(media, 3);

    // Una copia rovinata prima della correzione: il cursore è oltre un `space.json` mai
    // arrivato, che il registro non fa richiedere. Il primo giro dopo l'aggiornamento rilegge
    // tutto l'elenco, una volta, e lo prende.
    let path = walk(&b.dir.path().join("dati")).into_iter().find(|p| p.ends_with(format!("{space}.json")) && p.parent().is_some_and(|d| d.ends_with("sync"))).expect("stato della sincronizzazione");
    let mut state: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(state["riletto"], json!(1), "{state}");
    state["voci"].as_object_mut().unwrap().remove("space.json");
    state.as_object_mut().unwrap().remove("riletto");
    std::fs::write(&path, serde_json::to_vec(&state).unwrap()).unwrap();
    b.sync().await;
    let state: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(state["voci"]["space.json"].is_object(), "{}", state["voci"]);
    assert_eq!(state["riletto"], json!(1));
    let (_, v) = b.call("GET", "/api/sincro", None).await;
    assert_eq!(space_of(&v, space)["allarmi"].as_array().map_or(0, Vec::len), 0);
}

/// Lo stesso spazio sincronizzato di nuovo, con un altro server, senza riavviare l'app (21
/// dicembre 2026): la chiave di sincronizzazione è nuova, ma il sigillatore usava ancora la
/// vecchia, rimasta in memoria. Sul server nuovo arrivavano documenti e nome dello spazio che
/// un altro dispositivo, con la chiave nuova, non apriva («campi non si apre»).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn con_un_server_nuovo_si_sigilla_con_la_chiave_nuova() {
    let s1 = server().await;
    let s2 = server().await;
    let new_user = |s: &Server| {
        let inv = s.users.create_invite(None, false).unwrap();
        s.users.accept_invite(&inv, &cs_users::NewAccount { username: "anna", name: "Anna", email: "", password: PW }).unwrap().0
    };
    let (anna1, anna2) = (new_user(&s1), new_user(&s2));

    let a = app();
    let (st, _) = a.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&a, &s1, anna1.id).await;
    let ca = a.core();
    let space = ca.create_space(&Actor::local(), "Romanzo della valle").unwrap().id;
    let docs: Vec<Uuid> = (0..3).map(|i| doc(&ca, space, &format!("Capitolo {i}"), &["Primo.", "Secondo."])).collect();
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{space}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");

    // Un altro server, senza riavviare l'app: si scollega, si collega, si sincronizza di nuovo.
    let (st, v) = a.call("DELETE", "/api/collegamento", None).await;
    assert!(st.is_success(), "{st} {v}");
    link(&a, &s2, anna2.id).await;
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{space}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    a.sync().await;

    let b = app();
    link(&b, &s2, anna2.id).await;
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{space}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(b.core().space_meta_for_sync(space).unwrap().name, "Romanzo della valle");
    for d in &docs {
        assert_eq!(b.texts(space, *d), vec!["Primo.".to_owned(), "Secondo.".to_owned()]);
    }
    let (_, v) = b.call("GET", "/api/sincro", None).await;
    let me = space_of(&v, space);
    assert_eq!(me["allarmi"].as_array().map_or(0, Vec::len), 0, "{me}");

    // Le copie già sul server con la chiave vecchia (prima della correzione): il primo giro
    // dopo l'aggiornamento le trova dalla base e le rimanda con la chiave di adesso.
    let state_path = walk(&a.dir.path().join("dati")).into_iter().find(|p| p.ends_with(format!("{space}.json")) && p.parent().is_some_and(|d| d.ends_with("sync"))).unwrap();
    let key = format!("objects/{}.json", docs[0]);
    let base = walk(&a.dir.path().join("dati")).into_iter().find(|p| p.ends_with(format!("objects_{}.json", docs[0]))).expect("base dell'oggetto");
    let (_kr, mk, _) = cs_crypto::Keyring::create(PW).unwrap();
    let (_, other) = cs_crypto::SpaceSlots::create(space, &mk, Uuid::now_v7());
    let object = a.core().get_object(&Actor::local(), space, docs[0]).unwrap().object;
    std::fs::write(&base, cs_store::Sealer::new().seal_object(space, &other, &object)).unwrap();
    let mut state: Value = serde_json::from_slice(&std::fs::read(&state_path).unwrap()).unwrap();
    let rev = state["voci"][&key]["rev"].as_u64().unwrap();
    let others: Vec<(String, u64)> = docs[1..].iter().map(|d| format!("objects/{d}.json")).map(|k| (k.clone(), state["voci"][&k]["rev"].as_u64().unwrap())).collect();
    state.as_object_mut().unwrap().remove("sigilli");
    std::fs::write(&state_path, serde_json::to_vec(&state).unwrap()).unwrap();
    let v = a.sync().await;
    // Solo l'oggetto: `space.json` sul server si apre, gli altri oggetti pure. (Il server qui
    // ha già la copia buona: i byte sono gli stessi e la versione non cambia.)
    let sent = space_of(&v, space)["stato"]["inviati"].as_u64().unwrap();
    assert_eq!(sent, 1, "{}", space_of(&v, space));
    let state: Value = serde_json::from_slice(&std::fs::read(&state_path).unwrap()).unwrap();
    assert!(state["voci"][&key]["rev"].as_u64().unwrap() >= rev);
    for (k, r) in others {
        assert_eq!(state["voci"][&k]["rev"].as_u64(), Some(r), "{k} rimandato senza motivo");
    }
    assert_eq!(state["sigilli"], json!(1));
    b.sync().await;
    assert_eq!(b.texts(space, docs[0]), vec!["Primo.".to_owned(), "Secondo.".to_owned()]);

    // Lo stesso controllo su B (lo spazio scaricato, come sul telefono): non manda niente, né
    // `space.json` né la cronologia, che ha solo in parte.
    let b_state = walk(&b.dir.path().join("dati")).into_iter().find(|p| p.ends_with(format!("{space}.json")) && p.parent().is_some_and(|d| d.ends_with("sync"))).unwrap();
    let mut state: Value = serde_json::from_slice(&std::fs::read(&b_state).unwrap()).unwrap();
    state.as_object_mut().unwrap().remove("sigilli");
    std::fs::write(&b_state, serde_json::to_vec(&state).unwrap()).unwrap();
    let v = b.sync().await;
    assert_eq!(space_of(&v, space)["stato"]["inviati"].as_u64(), Some(0), "{}", space_of(&v, space));
}
