//! La condivisione cifrata (fase 10.8), con un server vero: Anna (due computer) condivide uno
//! spazio in chiaro e uno cifrato con Bruno; Bruno li scarica e li apre con il suo slot,
//! modifica da editor; la chiave di Bruno è verificata al primo uso (una chiave cambiata
//! blocca la condivisione); tolto Bruno (la sua copia si elimina), lo spazio ha una chiave nuova che l'altro computer di
//! Anna adotta, e Bruno non riceve più niente.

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

/// A running test server: its data directory, stores and contact URL.
struct Server {
    /// The server's data directory (users database, sync store).
    dir: tempfile::TempDir,
    /// The server's users store.
    users: Arc<Users>,
    /// The server's sync store.
    sync: Arc<SyncStore>,
    /// The base URL the server listens on.
    url: String,
}

/// Starts a server on a free port (users, sync store, empty workspace) and returns it.
///
/// Listens on `127.0.0.1:0` and spawns the axum router with token-less auth, so the tests can
/// drive it over HTTP at the returned URL.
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

/// A test app, like a desktop app: its data directory and a full [`AppState`].
struct App {
    /// The app's data directory.
    dir: tempfile::TempDir,
    /// The app state (own core, export config, token auth, crypto and link state).
    state: AppState,
}

/// A test app: its own data core, export config, token auth, crypto and link state.
///
/// Everything lives in a fresh temp directory, as on a real computer. The auth token is the
/// fixed [`TOKEN`], so every request of the tests authenticates with it.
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
    /// Returns the app's core.
    fn core(&self) -> Arc<Core> {
        self.state.core()
    }

    /// Fetches the page at `uri` as an HTML string, authenticated with the test token.
    async fn html(&self, uri: &str) -> String {
        let req = Request::builder().uri(uri).header(header::AUTHORIZATION, format!("Bearer {TOKEN}")).body(Body::empty()).unwrap();
        let resp = router(self.state.clone()).oneshot(req).await.unwrap();
        String::from_utf8_lossy(&resp.into_body().collect().await.unwrap().to_bytes()).into_owned()
    }

    /// Sends an authenticated request to the app; returns the status and the JSON body (`Null` if it isn't JSON).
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

    /// A sync round, which must succeed.
    async fn sync(&self) -> Value {
        let (s, v) = self.call("POST", "/api/sincro/ora", None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }

    /// The text of an object's paragraphs.
    fn texts(&self, space: Uuid, id: Uuid) -> Vec<String> {
        let o = self.core().get_object(&Actor::local(), space, id).unwrap().object;
        o.body.iter().flatten().map(|b| {
            let mut s = String::new();
            b.walk(&mut |_, seg| s.push_str(&cs_model::plain_text(seg.unwrap_or_default())));
            s
        }).collect()
    }

    /// Replaces the paragraph at `index` with `text`, in an update op on its current block.
    fn edit(&self, space: Uuid, id: Uuid, index: usize, text: &str) {
        let core = self.core();
        let o = core.get_object(&Actor::local(), space, id).unwrap().object;
        let old = &o.body.as_ref().unwrap()[index];
        let block = Block { id: old.id, ..Block::paragraph(vec![Segment::text(text)]) };
        core.apply_ops(&Actor::local(), space, id, vec![Op::UpdateBlock { id: old.id, base: old.hash(), block }]).unwrap();
    }
}

/// Links the app to the `user` on the server and opens its keyring.
///
/// Starts a device link on the app, confirms it on the server as `user`, polls until the app
/// reports itself linked, then opens its keyring with the shared [`PW`]. Panics if the link
/// never arrives.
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

/// All files under `dir` whose bytes contain `needle`.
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


/// The space entry with `id` from a `/api/sincro` answer, or `Null`.
fn space_of(v: &Value, id: Uuid) -> Value {
    v["spazi"].as_array().unwrap().iter().find(|x| x["id"] == json!(id)).cloned().unwrap_or(Value::Null)
}

/// Anna shares a plain and an encrypted space with Bruno — he edits, comments and signs, keys
/// are checked and re-accepted — then Anna removes him, and the encrypted space, guarded by
/// its password.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn anna_condivide_con_bruno_e_poi_lo_toglie() {
    let s = server().await;
    let new_account = |u: &'static str, n: &'static str| {
        let inv = s.users.create_invite(None, false).unwrap();
        s.users.accept_invite(&inv, &cs_users::NewAccount { username: u, name: n, email: "", password: PW }).unwrap().0
    };
    let anna = new_account("anna", "Anna");
    let bruno = new_account("bruno", "Bruno");

    // Anna, primo computer: uno spazio in chiaro, sincronizzato.
    let a = app();
    let (st, _) = a.call("POST", "/api/portachiavi", Some(json!({ "password": PW, "password2": PW }))).await;
    assert_eq!(st, StatusCode::OK);
    link(&a, &s, anna.id).await;
    let ca = a.core();
    let romanzo = ca.create_space(&Actor::local(), "Romanzo a quattro mani").unwrap().id;
    let cap = doc(&ca, romanzo, "Il rifugio", &["La stufa era accesa.", "Fuori nevicava."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{romanzo}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");

    // Anna, secondo computer: scarica lo spazio.
    let a2 = app();
    link(&a2, &s, anna.id).await;
    let (st, v) = a2.call("POST", &format!("/api/sincro/scarica/{romanzo}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");

    // Bruno: portachiavi suo, collegato (la chiave pubblica va sul server).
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
    let (_, v) = b.call("GET", "/api/sincro", None).await;
    assert!(space_of(&v, romanzo).is_null(), "non ancora condiviso: {v}");

    // Condividere: con chi non esiste, no; con Bruno sì (prima volta: la chiave si ricorda).
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{romanzo}/persone"), Some(json!({ "nome": "carla", "ruolo": "editor" }))).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{v}");
    // Con il permesso di esportare: la copia di Bruno resta in chiaro, come quella di Anna (senza
    // permesso sarebbe cifrata: `documenti.rs`, `spazio_intero_senza_permesso_di_esportare`).
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{romanzo}/persone"), Some(json!({ "nome": "bruno", "ruolo": "editor", "esporta": true }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["prima_volta"], json!(true), "{v}");
    let impronta = v["impronta"].as_str().unwrap().to_owned();
    assert_eq!(impronta.len(), 49, "10 gruppi di 4: {impronta}");
    // Da editor, Bruno non condivide a sua volta.
    let (_, v) = a.call("GET", &format!("/api/sincro/spazi/{romanzo}/persone"), None).await;
    let persone = v["persone"].as_array().unwrap();
    assert_eq!(persone.len(), 2, "{v}");
    let pb = persone.iter().find(|p| p["username"] == json!("bruno")).unwrap();
    assert_eq!((pb["ruolo"].as_str(), pb["verifica"].as_str(), pb["impronta"].as_str()), (Some("editor"), Some("ok"), Some(impronta.as_str())));

    // Bruno lo vede (il nome si apre con il suo slot) e lo scarica.
    let (_, v) = b.call("GET", "/api/sincro", None).await;
    let r = space_of(&v, romanzo);
    assert_eq!((r["nome"].as_str(), r["ruolo"].as_str(), r["proprietario_nome"].as_str()), (Some("Romanzo a quattro mani"), Some("editor"), Some("anna")), "{v}");
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{romanzo}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(b.texts(romanzo, cap), ["La stufa era accesa.", "Fuori nevicava."]);
    let (st, v) = b.call("POST", &format!("/api/sincro/spazi/{romanzo}/persone"), Some(json!({ "nome": "anna", "ruolo": "editor" }))).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");

    // Bruno scrive, Anna riceve (sui due computer).
    b.edit(romanzo, cap, 1, "Fuori nevicava forte, scrisse Bruno.");
    b.sync().await;
    a.sync().await;
    a2.sync().await;
    assert_eq!(a.texts(romanzo, cap)[1], "Fuori nevicava forte, scrisse Bruno.");
    assert_eq!(a2.texts(romanzo, cap)[1], "Fuori nevicava forte, scrisse Bruno.");

    // Chi ha cambiato che cosa: le modifiche fatte nell'app le firma l'account del
    // collegamento, e dall'altra parte si vede il nome.
    let edit_http = |app: &App, index: usize, text: &str| {
        let o = app.core().get_object(&Actor::local(), romanzo, cap).unwrap().object;
        let old = o.body.as_ref().unwrap()[index].clone();
        let block = Block { id: old.id, ..Block::paragraph(vec![Segment::text(text)]) };
        let op = Op::UpdateBlock { id: old.id, base: old.hash(), block };
        (old.id, json!({ "object": cap, "ops": [op] }))
    };
    let (b0, body) = edit_http(&b, 0, "La stufa era accesa, disse Bruno.");
    let (st, v) = b.call("POST", &format!("/api/spaces/{romanzo}/ops"), Some(body)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(b.core().get_object(&Actor::local(), romanzo, cap).unwrap().object.updated_by, Some(bruno.id));
    b.sync().await;
    a.sync().await;
    let o = a.core().get_object(&Actor::local(), romanzo, cap).unwrap().object;
    assert_eq!((o.updated_by, o.created_by), (Some(bruno.id), None), "creato prima del collegamento: senza firma");
    let (_, v) = a.call("GET", &format!("/api/spaces/{romanzo}/objects/{cap}/authors"), None).await;
    assert_eq!((v["blocks"][b0.to_string()]["name"].as_str(), v["blocks"][b0.to_string()]["by"].as_str()), (Some("Bruno"), Some(bruno.id.to_string().as_str())), "{v}");
    // Anna risponde dalla sua app: per lei è «Tu», per Bruno «Anna».
    let (_, body) = edit_http(&a, 0, "La stufa era accesa, rispose Anna.");
    let (st, v) = a.call("POST", &format!("/api/spaces/{romanzo}/ops"), Some(body)).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (_, v) = a.call("GET", &format!("/api/spaces/{romanzo}/objects/{cap}/authors"), None).await;
    assert_eq!(v["blocks"][b0.to_string()]["name"], json!("Tu"), "{v}");
    a.sync().await;
    b.sync().await;
    let (_, v) = b.call("GET", &format!("/api/spaces/{romanzo}/objects/{cap}/authors"), None).await;
    assert_eq!((v["blocks"][b0.to_string()]["name"].as_str(), v["blocks"][b0.to_string()]["by"].as_str()), (Some("Anna"), Some(anna.id.to_string().as_str())), "{v}");
    assert_eq!(b.core().get_object(&Actor::local(), romanzo, cap).unwrap().object.updated_by, Some(anna.id));
    // Un commento di Bruno: per Anna è di Bruno, e lei non lo può cancellare come suo.
    let (st, v) = b.call("POST", &format!("/api/spaces/{romanzo}/comments"), Some(json!({ "blocco": b0, "body": [Block::paragraph(vec![Segment::text("Più legna!")])] }))).await;
    assert!(st.is_success(), "{st} {v}");
    b.sync().await;
    a.sync().await;
    let c = a.core().comments_for_object(&Actor::local(), romanzo, cap).unwrap().into_iter().find(|c| c.testo.contains("legna")).unwrap();
    assert_eq!(c.info.author, Some(bruno.id));

    // Firme: ogni versione porta la firma di chi la manda, e chi riceve la controlla.
    let firme = doc(&ca, romanzo, "Le firme", &["Prima riga.", "Seconda riga."]);
    a.sync().await;
    b.sync().await;
    let fkey = format!("objects/{firme}.json");
    let signer_on = |app: &App| cs_web::sincro::load_state(&app.core(), romanzo).unwrap().voci[&fkey].firmato;
    assert_eq!(signer_on(&b), Some(anna.id), "la versione di Anna, firmata da lei");
    let edit_on = |app: &App, actor: &Actor, index: usize, text: &str| {
        let o = app.core().get_object(actor, romanzo, firme).unwrap().object;
        let old = o.body.as_ref().unwrap()[index].clone();
        let block = Block { id: old.id, ..Block::paragraph(vec![Segment::text(text)]) };
        app.core().apply_ops(actor, romanzo, firme, vec![Op::UpdateBlock { id: old.id, base: old.hash(), block }]).unwrap();
        old.id
    };
    let alarms = |v: &Value| space_of(v, romanzo)["allarmi"].to_string();
    // 1. Bruno scrive: per Anna la versione è firmata da Bruno.
    let bruno_me = Actor::local().signing_as(bruno.id);
    let f0 = edit_on(&b, &bruno_me, 0, "Prima riga, di Bruno.");
    b.sync().await;
    a.sync().await;
    assert_eq!((a.texts(romanzo, firme)[0].as_str(), signer_on(&a)), ("Prima riga, di Bruno.", Some(bruno.id)));
    let details = format!("/ui/spaces/{romanzo}/objects/{firme}/details");
    let page = a.html(&details).await;
    assert!(page.contains("da Bruno") && page.contains("class=\"signed\""), "{page}");
    // 2. L'app di Bruno scrive nel file che è stata Anna: la firma dice Bruno, e per Anna il
    // blocco è di Bruno (e la versione non risulta di Anna).
    let finta_anna = Actor::local().signing_as(anna.id);
    let f1 = edit_on(&b, &finta_anna, 1, "Seconda riga, «di Anna».");
    b.sync().await;
    a.sync().await;
    let o = a.core().get_object(&Actor::local(), romanzo, firme).unwrap().object;
    assert_eq!((o.updated_by, signer_on(&a)), (Some(anna.id), Some(bruno.id)), "il file dice Anna, la firma Bruno");
    let (_, v) = a.call("GET", &format!("/api/spaces/{romanzo}/objects/{firme}/authors"), None).await;
    assert_eq!(v["blocks"][f1.to_string()]["by"], json!(bruno.id), "{v}");
    assert_eq!(v["blocks"][f0.to_string()]["by"], json!(bruno.id), "{v}");
    let page = a.html(&details).await;
    assert!(page.contains("da Bruno") && page.contains("class=\"signed\""), "nei dettagli chi ha firmato, non chi dice il file");
    // 3. Il server dice che una versione di Bruno l'ha mandata Anna: la firma non torna.
    let db = rusqlite::Connection::open(s.dir.path().join("sync").join("sync.db")).unwrap();
    edit_on(&b, &bruno_me, 0, "Prima riga, ancora di Bruno.");
    b.sync().await;
    db.execute("UPDATE file SET firmatario = ?1 WHERE chiave = ?2", rusqlite::params![anna.id, fkey]).unwrap();
    let v = a.sync().await;
    assert!(alarms(&v).contains("la firma attribuita a te non è valida"), "{v}");
    assert_eq!(a.texts(romanzo, firme)[0], "Prima riga, di Bruno.", "non applicato");
    // Il server si ravvede: la versione arriva (il registro la chiede di nuovo).
    db.execute("UPDATE file SET firmatario = ?1 WHERE chiave = ?2", rusqlite::params![bruno.id, fkey]).unwrap();
    a.call("DELETE", &format!("/api/sincro/spazi/{romanzo}/allarmi"), None).await;
    let v = a.sync().await;
    assert_eq!(a.texts(romanzo, firme)[0], "Prima riga, ancora di Bruno.", "{v}");
    // 4. Il server toglie la firma: il registro dice che l'ha firmata Bruno, quindi no.
    edit_on(&b, &bruno_me, 0, "Prima riga, firmata e poi spogliata.");
    b.sync().await;
    db.execute("UPDATE file SET firma = NULL, firmatario = NULL WHERE chiave = ?1", [&fkey]).unwrap();
    let v = a.sync().await;
    assert!(alarms(&v).contains("la firma manca"), "{v}");
    assert_eq!(a.texts(romanzo, firme)[0], "Prima riga, ancora di Bruno.");
    a.call("DELETE", &format!("/api/sincro/spazi/{romanzo}/allarmi"), None).await;
    // 5. Una chiave di firma nuova per Bruno sul server: non vale finché Anna non la accetta.
    let vera = s.sync.chiave_firma(bruno.id).unwrap().expect("Bruno ha pubblicato la sua chiave di firma").chiave;
    let altra = cs_crypto::SigningKey::from_seed(&[7u8; 64]);
    s.sync.pubblica_chiave_firma(bruno.id, cs_crypto::SIGNING_ALG, altra.public().bytes()).unwrap();
    // (La chiave di chi firma si chiede quando arriva qualcosa di suo.)
    edit_on(&b, &bruno_me, 1, "Seconda riga, di nuovo di Bruno.");
    b.sync().await;
    let v = a.sync().await;
    assert_eq!(a.texts(romanzo, firme)[1], "Seconda riga, di nuovo di Bruno.", "firmata con la chiave ricordata: vale");
    let nuove = v["firme_nuove"].as_array().cloned().unwrap_or_default();
    assert_eq!((nuove.len(), nuove[0]["nome"].as_str()), (1, Some("Bruno")), "{v}");
    assert_eq!(nuove[0]["nuova"].as_str(), Some(altra.public().fingerprint().as_str()));
    let (st, _) = a.call("POST", &format!("/api/sincro/firme/{}/accetta", bruno.id), None).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (_, v) = a.call("GET", "/api/sincro", None).await;
    assert_eq!(v["firme_nuove"], json!([]));
    // Di nuovo la chiave vera (per il resto della prova).
    s.sync.pubblica_chiave_firma(bruno.id, cs_crypto::SIGNING_ALG, &vera).unwrap();
    edit_on(&b, &bruno_me, 1, "Seconda riga, ultima di Bruno.");
    b.sync().await;
    let v = a.sync().await;
    assert_eq!(v["firme_nuove"].as_array().map(Vec::len), Some(1), "{v}");
    a.call("POST", &format!("/api/sincro/firme/{}/accetta", bruno.id), None).await;
    drop(db);

    // Uno spazio cifrato, condiviso in lettura: su Bruno resta cifrato e si apre con lo slot.
    let (st, v) = a.call("POST", "/api/spaces", Some(json!({ "name": "Taccuino", "cifrato": true }))).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let taccuino = v["id"].as_str().unwrap().parse::<Uuid>().unwrap();
    let nota = doc(&ca, taccuino, "Nota", &["Il camoscio bianco."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{taccuino}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{taccuino}/persone"), Some(json!({ "nome": "bruno", "ruolo": "lettore" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["prima_volta"], json!(false), "chiave già vista: {v}");
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{taccuino}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let cb = b.core();
    assert!(cb.space_meta_for_sync(taccuino).unwrap().cifratura.is_some());
    assert_eq!(b.texts(taccuino, nota), ["Il camoscio bianco."]);
    assert!(grep(&b.dir.path().join("dati"), "camoscio").is_empty(), "cifrato sul disco di Bruno");
    for needle in ["camoscio", "nevicava", "Taccuino", "quattro mani", "Bruno"] {
        assert!(grep(&s.dir.path().join("sync"), needle).is_empty(), "«{needle}» in chiaro sul server");
    }
    let (st, _) = b.call("POST", &format!("/api/spaces/{taccuino}/blocca"), None).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, _) = b.call("POST", "/api/portachiavi/apri", Some(json!({ "password": PW }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, v) = b.call("POST", &format!("/api/spaces/{taccuino}/apri"), None).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "si apre con lo slot di Bruno: {v}");
    assert_eq!(b.texts(taccuino, nota), ["Il camoscio bianco."]);
    // Da lettore, qui lo spazio è in sola lettura: né modifiche né commenti.
    let o = cb.get_object(&Actor::local(), taccuino, nota).unwrap().object;
    let first = o.body.as_ref().unwrap()[0].clone();
    let changed = Block { id: first.id, ..Block::paragraph(vec![Segment::text("Modificato da Bruno.")]) };
    let r = cb.apply_ops(&Actor::local(), taccuino, nota, vec![Op::UpdateBlock { id: first.id, base: first.hash(), block: changed }]);
    assert!(matches!(r, Err(cs_core::CoreError::Forbidden)), "{r:?}");
    let commento = |testo: &str| -> cs_core::NewComment {
        serde_json::from_value(json!({ "blocco": first.id, "body": [Block::paragraph(vec![Segment::text(testo)])] })).unwrap()
    };
    assert!(cb.create_comment(&Actor::local(), taccuino, commento("Da lettore.")).is_err());
    assert_eq!(cb.role(&Actor::local(), taccuino), Some(cs_core::Role::Reader));
    let v = b.sync().await;
    assert_eq!(space_of(&v, taccuino)["stato"]["stato"], json!("ok"), "{v}");

    // Da commentatore: i commenti di Bruno arrivano ad Anna; il testo resta in sola lettura.
    let (st, _) = a.call("PUT", &format!("/api/sincro/spazi/{taccuino}/persone/{}", bruno.id), Some(json!({ "ruolo": "commentatore" }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    b.sync().await;
    assert_eq!(cb.role(&Actor::local(), taccuino), Some(cs_core::Role::Commenter));
    let r = cb.apply_ops(&Actor::local(), taccuino, nota, vec![Op::DeleteBlock { id: first.id, base: first.hash() }]);
    assert!(r.is_err(), "{r:?}");
    cb.create_comment(&Actor::local(), taccuino, commento("Bello il camoscio, scrive Bruno.")).unwrap();
    let v = b.sync().await;
    let me = space_of(&v, taccuino);
    assert_eq!((me["stato"]["stato"].as_str(), me["stato"]["inviati"].as_u64()), (Some("ok"), Some(1)), "{me}");
    a.sync().await;
    let comments = ca.comments_for_object(&Actor::local(), taccuino, nota).unwrap();
    assert!(comments.iter().any(|c| c.testo.contains("scrive Bruno")), "{comments:?}");
    assert_eq!(a.texts(taccuino, nota), ["Il camoscio bianco."]);

    // Da commentatore Bruno risolve un commento di Anna (29 novembre 2026): il file del commento
    // è di Anna e il server non lo accetterebbe da lui, quindi parte una nota «risolto da
    // Bruno»; l'app di Anna la applica al commento e lo rimanda a tutti.
    // (Dalle API, come l'interfaccia: commenti e modifiche portano l'account del collegamento.)
    let (st, v) = a
        .call("POST", &format!("/api/spaces/{taccuino}/comments"), Some(json!({ "blocco": first.id, "body": [Block::paragraph(vec![Segment::text("Il camoscio è troppo bianco?")])] })))
        .await;
    assert!(st.is_success(), "{v}");
    let di_anna: Uuid = v["id"].as_str().or(v["object"]["id"].as_str()).unwrap().parse().unwrap();
    a.sync().await;
    b.sync().await;
    let (st, v) = b.call("POST", &format!("/api/spaces/{taccuino}/comments/{di_anna}/status"), Some(json!({ "stato": "risolto" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let v = b.sync().await;
    let me = space_of(&v, taccuino);
    assert_eq!(me["stato"]["stato"].as_str(), Some("ok"), "nessun file rifiutato: {me}");
    a.sync().await;
    let comments = ca.comments_for_object(&Actor::local(), taccuino, nota).unwrap();
    let c = comments.iter().find(|c| c.info.id == di_anna).unwrap();
    assert_eq!(c.info.status, "risolto", "{comments:?}");
    assert!(comments.iter().any(|c| c.info.parent == Some(di_anna) && c.imposta_stato.as_deref() == Some("risolto")), "{comments:?}");
    // Anna lo riapre: arriva anche a Bruno.
    let (st, v) = a.call("POST", &format!("/api/spaces/{taccuino}/comments/{di_anna}/status"), Some(json!({ "stato": "aperto" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let va = a.sync().await;
    let ca_status = ca.comments_for_object(&Actor::local(), taccuino, nota).unwrap().into_iter().find(|c| c.info.id == di_anna).unwrap().info.status;
    let vb = b.sync().await;
    let comments = cb.comments_for_object(&Actor::local(), taccuino, nota).unwrap();
    assert_eq!(comments.iter().find(|c| c.info.id == di_anna).unwrap().info.status, "aperto", "anna={ca_status} {} {}", space_of(&va, taccuino), space_of(&vb, taccuino));

    // La chiave di Bruno cambia sul server (portachiavi nuovo, o un server che imbroglia):
    // Anna non condivide più finché non la accetta.
    let altra = cs_crypto::UserKeys::generate();
    s.sync.pubblica_chiave(bruno.id, "x-wing", altra.public().bytes()).unwrap();
    let (_, v) = a.call("GET", &format!("/api/sincro/spazi/{taccuino}/persone"), None).await;
    let pb = v["persone"].as_array().unwrap().iter().find(|p| p["username"] == json!("bruno")).unwrap().clone();
    assert_eq!(pb["verifica"], json!("cambiata"), "{v}");
    let nuova = pb["impronta_nuova"].as_str().unwrap().to_owned();
    let (st, v) = a.call("PUT", &format!("/api/sincro/spazi/{taccuino}/persone/{}", bruno.id), Some(json!({ "ruolo": "editor" }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "il ruolo si cambia senza chiavi: {v}");
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{romanzo}/persone"), Some(json!({ "nome": "bruno", "ruolo": "editor" }))).await;
    assert_eq!((st, v["error"].as_str()), (StatusCode::CONFLICT, Some("key_changed")), "{v}");
    assert_eq!(v["details"][1].as_str(), Some(nuova.as_str()), "{v}");
    let (st, _) = a.call("POST", &format!("/api/sincro/persone/{}/accetta", bruno.id), Some(json!({ "impronta": "SBAGLIATA" }))).await;
    assert_eq!(st, StatusCode::CONFLICT);
    let (st, v) = a.call("POST", &format!("/api/sincro/persone/{}/accetta", bruno.id), Some(json!({ "impronta": nuova }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
    // (La chiave vera di Bruno torna: di nuovo «cambiata», di nuovo accettata.)
    let (st, v) = b.call("POST", "/api/collegamento/portachiavi", None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (_, v) = a.call("GET", &format!("/api/sincro/spazi/{romanzo}/persone"), None).await;
    let pb = v["persone"].as_array().unwrap().iter().find(|p| p["username"] == json!("bruno")).unwrap().clone();
    assert_eq!((pb["verifica"].as_str(), pb["impronta_nuova"].as_str()), (Some("cambiata"), Some(impronta.as_str())), "{v}");
    let (st, _) = a.call("POST", &format!("/api/sincro/persone/{}/accetta", bruno.id), Some(json!({ "impronta": impronta }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT);

    // Anna toglie Bruno dal romanzo: chiave nuova; il secondo computer di Anna la adotta.
    let old_server_key = std::fs::read_to_string(b.dir.path().join("config/sincronizzazione").join(format!("{romanzo}.chiave"))).unwrap();
    let old_space_json = s.sync.leggi(anna.id, romanzo, "space.json").unwrap().dati;
    let (st, v) = a.call("DELETE", &format!("/api/sincro/spazi/{romanzo}/persone/{}", bruno.id), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let new_key = std::fs::read_to_string(a.dir.path().join("config/sincronizzazione").join(format!("{romanzo}.chiave"))).unwrap();
    assert_ne!(new_key, old_server_key, "chiave dello spazio cambiata");
    a.edit(romanzo, cap, 0, "La stufa era spenta: Bruno se n'era andato.");
    a.sync().await;
    let v = a2.sync().await;
    assert_eq!(space_of(&v, romanzo)["stato"]["stato"], json!("ok"), "{v}");
    assert_eq!(a2.texts(romanzo, cap)[0], "La stufa era spenta: Bruno se n'era andato.");
    let key2 = std::fs::read_to_string(a2.dir.path().join("config/sincronizzazione").join(format!("{romanzo}.chiave"))).unwrap();
    assert_eq!(key2, new_key, "il secondo computer ha la chiave nuova");
    // Un giro in più su tutti e due non manda niente.
    a.sync().await;
    let v = a2.sync().await;
    let me = space_of(&v, romanzo);
    assert_eq!((me["stato"]["inviati"].as_u64(), me["stato"]["ricevuti"].as_u64()), (Some(0), Some(0)), "{me}");
    assert_eq!(me["allarmi"], json!([]), "{me}");
    // Il server rimanda il space.json di prima (con la chiave vecchia, che Bruno ha): il
    // secondo computer non ci torna, e lo segnala.
    let cur = s.sync.leggi(anna.id, romanzo, "space.json").unwrap().rev;
    s.sync.scrivi(anna.id, romanzo, "space.json", cur, Some(&old_space_json)).unwrap();
    let v = a2.sync().await;
    let me = space_of(&v, romanzo);
    assert!(me["allarmi"].to_string().contains("chiave dello spazio che non vale più"), "{me}");
    let key2 = std::fs::read_to_string(a2.dir.path().join("config/sincronizzazione").join(format!("{romanzo}.chiave"))).unwrap();
    assert_eq!(key2, new_key, "il secondo computer tiene la chiave nuova");
    // Il proprietario rimette quello giusto sul server.
    a.sync().await;
    let now = s.sync.leggi(anna.id, romanzo, "space.json").unwrap().dati;
    assert_ne!(now, old_space_json, "space.json di nuovo quello giusto");
    a2.call("DELETE", &format!("/api/sincro/spazi/{romanzo}/allarmi"), None).await;
    let v = a2.sync().await;
    assert_eq!(space_of(&v, romanzo)["allarmi"], json!([]), "{v}");
    // Bruno: lo spazio non è più sul server per lui, e la sua copia si elimina (senza cestino).
    let v = b.sync().await;
    assert!(v["spazi"].as_array().unwrap().iter().all(|x| x["id"] != json!(romanzo)), "{v}");
    assert!(b.core().space_meta_for_sync(romanzo).is_err(), "la copia di Bruno non c'è più");
    let (st, _) = b.call("POST", &format!("/api/sincro/scarica/{romanzo}"), None).await;
    assert_ne!(st, StatusCode::OK);
    // E il file nuovo sul server non si apre con la chiave vecchia.
    let bytes = s.sync.leggi(anna.id, romanzo, &format!("objects/{cap}.json")).unwrap().dati;
    let old: [u8; 32] = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, old_server_key.trim()).unwrap().try_into().unwrap();
    assert!(cs_store::Sealer::new().open_object(romanzo, &cs_crypto::SpaceKey::from_bytes(old), &bytes).is_err());
    assert!(cs_store::Sealer::new().open_object(romanzo, &cs_crypto::SpaceKey::from_bytes(
        base64::Engine::decode(&base64::engine::general_purpose::STANDARD, new_key.trim()).unwrap().try_into().unwrap()), &bytes).is_ok());

    // Togliere dallo spazio cifrato, che ha una password sua: con la password sbagliata non
    // succede niente; con quella giusta la password resta, sulla chiave nuova.
    let pw_spazio = "la password del taccuino";
    let (st, v) = a.call("POST", &format!("/api/spaces/{taccuino}/password"), Some(json!({ "password": pw_spazio }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
    a.sync().await;
    let (_, v) = a.call("GET", &format!("/api/sincro/spazi/{taccuino}/persone"), None).await;
    assert_eq!(v["password_spazio"], json!(true), "{v}");
    let (st, v) = a
        .call("DELETE", &format!("/api/sincro/spazi/{taccuino}/persone/{}", bruno.id), Some(json!({ "password_spazio": "sbagliata davvero" })))
        .await;
    assert_eq!((st, v["error"].as_str()), (StatusCode::BAD_REQUEST, Some("wrong_password")), "{v}");
    let v = b.sync().await;
    assert_ne!(space_of(&v, taccuino)["stato"]["stato"], json!("tolto"), "con la password sbagliata Bruno resta: {v}");
    let (st, v) = a
        .call("DELETE", &format!("/api/sincro/spazi/{taccuino}/persone/{}", bruno.id), Some(json!({ "password_spazio": pw_spazio })))
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["password_tolta"], json!(false), "{v}");
    assert_eq!(a.texts(taccuino, nota), ["Il camoscio bianco."]);
    let (st, _) = a.call("POST", &format!("/api/spaces/{taccuino}/blocca"), None).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    // Si riapre con la password dello spazio (la chiave nuova ha il suo slot «password»)…
    let (st, v) = a.call("POST", &format!("/api/spaces/{taccuino}/apri"), Some(json!({ "password": pw_spazio }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
    assert_eq!(a.texts(taccuino, nota), ["Il camoscio bianco."]);
    let (st, _) = a.call("POST", &format!("/api/spaces/{taccuino}/blocca"), None).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    // …e con il portachiavi.
    let (st, _) = a.call("POST", "/api/portachiavi/apri", Some(json!({ "password": PW }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, v) = a.call("POST", &format!("/api/spaces/{taccuino}/apri"), None).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
    assert_eq!(a.texts(taccuino, nota), ["Il camoscio bianco."]);
    b.sync().await;
    assert!(b.core().space_meta_for_sync(taccuino).is_err(), "anche lo spazio cifrato se ne va");
}

/// A hostile server tries to have an app adopt a space key of its choosing (security review
/// of 30 November 2026, A1): it corrupts the keyring slot and adds a «user» slot holding its
/// own DEK, sealed with X-Wing for the victim's public key (known to the server). No app must
/// adopt it: neither the owner, nor someone who received the space, nor a first-time downloader.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn server_ostile_non_cambia_la_chiave_dello_spazio() {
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
        if s.sync.chiave_pubblica(anna.id).unwrap().is_some() && s.sync.chiave_pubblica(bruno.id).unwrap().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let public_of = |u: Uuid| cs_crypto::PublicKey::from_bytes(&s.sync.chiave_pubblica(u).unwrap().unwrap().chiave).unwrap();
    let falsa = cs_crypto::SpaceKey::from_bytes([9u8; 32]);
    let key_file = |app: &App, space: Uuid| std::fs::read_to_string(app.dir.path().join("config/sincronizzazione").join(format!("{space}.chiave"))).unwrap();
    // Il server riscrive `space.json` (senza firma: non ha la chiave di firma di nessuno).
    // `guasta`: rende illeggibile lo slot del portachiavi; `vittima`: la persona per cui mette
    // lo slot «utente» con la chiave falsa.
    let forge = |space: Uuid, vittima: Uuid, guasta: bool| {
        let cur = s.sync.leggi(anna.id, space, "space.json").unwrap();
        let mut v: Value = serde_json::from_slice(&cur.dati).unwrap();
        let mut slots: cs_crypto::SpaceSlots = serde_json::from_value(v["cifratura"].clone()).unwrap();
        if guasta {
            for sl in slots.slot.iter_mut().filter(|sl| sl.tipo == "portachiavi") {
                sl.busta = Some(cs_crypto::Envelope::seal(&cs_crypto::Key::random(), b"guasto", &[0u8; 32]));
            }
        }
        slots.add_user(space, &falsa, vittima, &public_of(vittima)).unwrap();
        let nome = v["cifratura"]["nome"].clone();
        v["cifratura"] = serde_json::to_value(&slots).unwrap();
        v["cifratura"]["nome"] = nome;
        s.sync.scrivi(anna.id, space, "space.json", cur.rev, Some(&serde_json::to_vec(&v).unwrap())).unwrap();
    };
    let opens_with_fake = |space: Uuid, id: Uuid| {
        let bytes = s.sync.leggi(anna.id, space, &format!("objects/{id}.json")).unwrap().dati;
        cs_store::Sealer::new().open_object(space, &falsa, &bytes).is_ok()
    };

    // 1. Lo spazio di Anna: per lei vale solo lo slot del suo portachiavi.
    let ca = a.core();
    let romanzo = ca.create_space(&Actor::local(), "Romanzo").unwrap().id;
    let cap = doc(&ca, romanzo, "Il rifugio", &["La stufa era accesa."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{romanzo}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let chiave_anna = key_file(&a, romanzo);
    forge(romanzo, anna.id, true);
    let v = a.sync().await;
    assert_eq!(key_file(&a, romanzo), chiave_anna, "Anna non adotta la chiave del server: {}", space_of(&v, romanzo));
    a.edit(romanzo, cap, 0, "La stufa era accesa, e nessuno la leggeva.");
    a.sync().await;
    assert!(!opens_with_fake(romanzo, cap), "il server non legge ciò che Anna manda");

    // 2. Uno spazio ricevuto: Bruno non adotta una chiave che Anna non ha firmato.
    let taccuino = ca.create_space(&Actor::local(), "Taccuino").unwrap().id;
    let nota = doc(&ca, taccuino, "Nota", &["Il camoscio bianco."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{taccuino}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{taccuino}/persone"), Some(json!({ "nome": "bruno", "ruolo": "editor", "esporta": true }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{taccuino}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let chiave_bruno = key_file(&b, taccuino);
    // B8: nel dialogo, l'impronta della chiave di firma di Anna, da confrontare con lei.
    let firma_anna = cs_crypto::SigningPublicKey::from_bytes(&s.sync.chiave_firma(anna.id).unwrap().unwrap().chiave).unwrap().fingerprint();
    let (_, v) = b.call("GET", "/api/sincro", None).await;
    let fp = space_of(&v, taccuino)["firma_proprietario"].clone();
    assert_eq!((fp["impronta"].as_str(), fp["confermata"].as_bool()), (Some(firma_anna.as_str()), Some(false)), "{v}");
    let (_, v) = a.call("GET", "/api/sincro", None).await;
    assert!(space_of(&v, taccuino)["firma_proprietario"].is_null(), "per Anna lo spazio è suo: {v}");
    let (st, _) = b.call("POST", &format!("/api/sincro/firme/{}/conferma", anna.id), Some(json!({ "impronta": "SBAGLIATA" }))).await;
    assert_eq!(st, StatusCode::CONFLICT);
    let (st, _) = b.call("POST", &format!("/api/sincro/firme/{}/conferma", anna.id), Some(json!({ "impronta": firma_anna }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (_, v) = b.call("GET", "/api/sincro", None).await;
    assert_eq!(space_of(&v, taccuino)["firma_proprietario"]["confermata"], json!(true), "{v}");
    forge(taccuino, bruno.id, false);
    let v = b.sync().await;
    assert_eq!(key_file(&b, taccuino), chiave_bruno, "Bruno non adotta la chiave del server: {}", space_of(&v, taccuino));
    b.edit(taccuino, nota, 0, "Il camoscio bianco, scrisse Bruno.");
    b.sync().await;
    assert!(!opens_with_fake(taccuino, nota), "il server non legge ciò che Bruno manda");
    // Una chiave nuova vera (Anna la firma) invece vale ancora: Anna toglie e rimette Bruno.
    a.sync().await;
    let (st, v) = a.call("DELETE", &format!("/api/sincro/spazi/{taccuino}/persone/{}", bruno.id), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{taccuino}/persone"), Some(json!({ "nome": "bruno", "ruolo": "editor", "esporta": true }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    a.sync().await;
    let v = b.sync().await;
    assert_ne!(key_file(&b, taccuino), chiave_bruno, "la chiave nuova firmata da Anna vale: {}", space_of(&v, taccuino));
    assert_eq!(key_file(&b, taccuino), key_file(&a, taccuino));

    // 3. Il primo download: lo slot di Bruno sostituito prima che lo scarichi.
    let diario = ca.create_space(&Actor::local(), "Diario").unwrap().id;
    let pagina = doc(&ca, diario, "Pagina", &["Neve fresca."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{diario}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{diario}/persone"), Some(json!({ "nome": "bruno", "ruolo": "editor", "esporta": true }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    forge(diario, bruno.id, false);
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{diario}"), None).await;
    assert_ne!(st, StatusCode::OK, "uno space.json non firmato da Anna non si scarica: {v}");
    assert!(b.core().space_meta_for_sync(diario).is_err());
    // Anna rimanda il suo (il giro dopo): adesso si scarica, con la chiave vera.
    a.edit(diario, pagina, 0, "Neve fresca sul sentiero.");
    a.sync().await;
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{diario}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(key_file(&b, diario), key_file(&a, diario));

    // 4. Uno spazio condiviso prima delle firme (21 novembre): il suo `space.json` sul server non
    // è firmato. Bruno non lo scarica finché il giro di Anna non lo rimanda firmato.
    let quaderno = ca.create_space(&Actor::local(), "Quaderno").unwrap().id;
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{quaderno}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{quaderno}/persone"), Some(json!({ "nome": "bruno", "ruolo": "lettore" }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    a.sync().await;
    let db = rusqlite::Connection::open(s.dir.path().join("sync").join("sync.db")).unwrap();
    let n = db
        .execute("UPDATE file SET firma = NULL, firmatario = NULL WHERE spazio = ?1 AND chiave = 'space.json'", [quaderno])
        .unwrap();
    assert_eq!(n, 1);
    let state_file = a.dir.path().join("dati/sync").join(format!("{quaderno}.json"));
    let mut sv: Value = serde_json::from_slice(&std::fs::read(&state_file).unwrap()).unwrap();
    sv["voci"]["space.json"].as_object_mut().unwrap().remove("firmato");
    std::fs::write(&state_file, serde_json::to_vec(&sv).unwrap()).unwrap();
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{quaderno}"), None).await;
    assert_ne!(st, StatusCode::OK, "non firmato: {v}");
    a.sync().await;
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{quaderno}"), None).await;
    assert_eq!(st, StatusCode::OK, "rimandato firmato dal giro di Anna: {v}");
}

/// A server claims a received space belongs to another account of its own, which signs a
/// `space.json` with a space key chosen by the server (security review of 30 November 2026,
/// point 1 after the plan). Bruno doesn't switch owners on his own: he reports it, and a key
/// signed by the «new» owner counts only once he accepts it by comparing fingerprints.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn il_server_non_cambia_il_proprietario() {
    let s = server().await;
    let new_account = |u: &'static str, n: &'static str| {
        let inv = s.users.create_invite(None, false).unwrap();
        s.users.accept_invite(&inv, &cs_users::NewAccount { username: u, name: n, email: "", password: PW }).unwrap().0
    };
    let anna = new_account("anna", "Anna");
    let bruno = new_account("bruno", "Bruno");
    let mallory = new_account("mallory", "Mallory");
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
    let taccuino = ca.create_space(&Actor::local(), "Taccuino").unwrap().id;
    let nota = doc(&ca, taccuino, "Nota", &["Il camoscio bianco."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{taccuino}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{taccuino}/persone"), Some(json!({ "nome": "bruno", "ruolo": "editor", "esporta": true }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{taccuino}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let key_file = || std::fs::read_to_string(b.dir.path().join("config/sincronizzazione").join(format!("{taccuino}.chiave"))).unwrap();
    let chiave_bruno = key_file();

    // Il server: lo spazio ora è di Mallory (un account suo), con una chiave di firma sua, e un
    // `space.json` firmato da lei con lo slot di Bruno che apre una chiave scelta dal server.
    let db = rusqlite::Connection::open(s.dir.path().join("sync").join("sync.db")).unwrap();
    db.execute("UPDATE spazi SET proprietario = ?1 WHERE id = ?2", rusqlite::params![mallory.id, taccuino]).unwrap();
    let firma_mallory = cs_crypto::SigningKey::from_seed(&[7u8; 64]);
    s.sync.pubblica_chiave_firma(mallory.id, cs_crypto::SIGNING_ALG, firma_mallory.public().bytes()).unwrap();
    let falsa = cs_crypto::SpaceKey::from_bytes([9u8; 32]);
    let cur = s.sync.leggi(mallory.id, taccuino, "space.json").unwrap();
    let mut v: Value = serde_json::from_slice(&cur.dati).unwrap();
    let mut slots: cs_crypto::SpaceSlots = serde_json::from_value(v["cifratura"].clone()).unwrap();
    let pk_bruno = cs_crypto::PublicKey::from_bytes(&s.sync.chiave_pubblica(bruno.id).unwrap().unwrap().chiave).unwrap();
    slots.add_user(taccuino, &falsa, bruno.id, &pk_bruno).unwrap();
    let nome = v["cifratura"]["nome"].clone();
    v["cifratura"] = serde_json::to_value(&slots).unwrap();
    v["cifratura"]["nome"] = nome;
    let bytes = serde_json::to_vec(&v).unwrap();
    // Il messaggio firmato di una versione (`docs/sincronizzazione.md`, «Firme»).
    let mut msg = taccuino.as_bytes().to_vec();
    msg.extend_from_slice(b"space.json");
    msg.push(0);
    msg.extend_from_slice(blake3::hash(&bytes).to_hex().as_bytes());
    let firma = firma_mallory.sign("versione", &msg);
    s.sync.scrivi_firmato(mallory.id, taccuino, "space.json", cur.rev, Some(&bytes), Some(&firma)).unwrap();
    drop(db);

    // Bruno non adotta la chiave, e il proprietario resta Anna, con un allarme e Mallory da
    // accettare (con l'impronta della sua firma).
    let v = b.sync().await;
    assert_eq!(key_file(), chiave_bruno, "Bruno non adotta la chiave di «Mallory»: {}", space_of(&v, taccuino));
    let me = space_of(&v, taccuino);
    assert!(me["allarmi"].to_string().contains("Mallory") || me["allarmi"].to_string().contains("mallory"), "{me}");
    assert_eq!(me["proprietario"], json!(anna.id), "{me}");
    let nuovo = me["proprietario_nuovo"].clone();
    assert_eq!(nuovo["id"], json!(mallory.id), "{me}");
    assert_eq!(nuovo["impronta"].as_str(), Some(firma_mallory.public().fingerprint().as_str()), "{me}");
    b.edit(taccuino, nota, 0, "Il camoscio bianco, scrisse Bruno.");
    b.sync().await;
    let bytes = s.sync.leggi(mallory.id, taccuino, &format!("objects/{nota}.json")).unwrap().dati;
    assert!(cs_store::Sealer::new().open_object(taccuino, &falsa, &bytes).is_err(), "il server non legge ciò che Bruno manda");

    // Accettare con un'impronta sbagliata no; con quella giusta (Bruno ha confrontato con
    // Mallory) sì, e da lì la chiave che lei firma vale.
    let url = format!("/api/sincro/spazi/{taccuino}/proprietario/accetta");
    let (st, _) = b.call("POST", &url, Some(json!({ "impronta": "SBAGLIATA" }))).await;
    assert_eq!(st, StatusCode::CONFLICT);
    let (st, v) = b.call("POST", &url, Some(json!({ "impronta": nuovo["impronta"] }))).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{v}");
    b.call("DELETE", &format!("/api/sincro/spazi/{taccuino}/allarmi"), None).await;
    let v = b.sync().await;
    let me = space_of(&v, taccuino);
    assert_eq!((me["proprietario"].clone(), me["proprietario_nuovo"].is_null()), (json!(mallory.id), true), "{me}");
    assert_ne!(key_file(), chiave_bruno, "accettata Mallory, la sua chiave vale: {me}");
}

/// A server that can be switched off and on again on the same port, keeping its data.
struct Spegnibile {
    /// The address it listens on (the same after every restart).
    addr: std::net::SocketAddr,
    /// The server state, reused on every start.
    state: AppState,
    /// Stops the running instance (graceful shutdown).
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    /// The running instance.
    task: Option<tokio::task::JoinHandle<()>>,
}

impl Spegnibile {
    /// Starts serving the same state on the same address.
    async fn accendi(&mut self) {
        let listener = tokio::net::TcpListener::bind(self.addr).await.unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let state = self.state.clone();
        self.task = Some(tokio::spawn(async move {
            axum::serve(listener, router(state)).with_graceful_shutdown(async { let _ = rx.await; }).await.unwrap();
        }));
        self.stop = Some(tx);
    }

    /// Stops the server and waits until the port is closed.
    async fn spegni(&mut self) {
        if let Some(tx) = self.stop.take() {
            let _ = tx.send(());
        }
        if let Some(t) = self.task.take() {
            let _ = tokio::time::timeout(Duration::from_secs(5), t).await;
        }
    }
}

/// How many `SyncStatus` events for `space` are waiting in `rx` (the panel reloads on each).
fn sync_events(rx: &mut tokio::sync::broadcast::Receiver<cs_core::Event>, space: Uuid) -> usize {
    let mut n = 0;
    while let Ok(ev) = rx.try_recv() {
        if matches!(ev, cs_core::Event::SyncStatus { space: s } if s == space) {
            n += 1;
        }
    }
    n
}

/// The sync mark of `space` in the side panel (`ok`, `attenzione`), from `/ui/nav`.
async fn nav_mark(a: &App, space: Uuid) -> String {
    let html = a.html("/ui/nav").await;
    let at = html.find(&space.to_string()).unwrap_or_else(|| panic!("spazio non nel pannello: {html}"));
    let rest = &html[at..];
    let i = rest.find("data-sync=\"").expect("segno della sincronizzazione") + 11;
    rest[i..i + rest[i..].find('"').unwrap()].to_owned()
}

/// The sync server goes off and comes back (6 dicembre 2026): while it is off, the side panel
/// is not reloaded at every attempt and a received space keeps its role (reader); when it is
/// back, the first round clears the warning in the panel by itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn server_spento_e_riacceso_il_pannello_resta_calmo() {
    let dir = tempfile::tempdir().unwrap();
    let auth = AuthConfig { token: None, allowed_origins: Vec::new() };
    let users = Arc::new(Users::open(dir.path()).unwrap());
    let sync = Arc::new(SyncStore::open(&dir.path().join("sync"), Limiti::default()).unwrap());
    let state = AppState::with_workspace(None, Arc::new(auth), None, false).with_users(Arc::clone(&users)).with_sync(Arc::clone(&sync));
    let addr = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap();
    let mut srv = Spegnibile { addr, state, stop: None, task: None };
    srv.accendi().await;
    let s = Server { dir, users, sync, url: format!("http://{addr}") };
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
    let romanzo = a.core().create_space(&Actor::local(), "Romanzo").unwrap().id;
    doc(&a.core(), romanzo, "Il rifugio", &["La stufa era accesa."]);
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{romanzo}"), None).await;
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
    let (st, v) = a.call("POST", &format!("/api/sincro/spazi/{romanzo}/persone"), Some(json!({ "nome": "bruno", "ruolo": "lettore", "esporta": true }))).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, v) = b.call("POST", &format!("/api/sincro/scarica/{romanzo}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    a.sync().await;
    b.sync().await;
    assert_eq!(b.core().role(&Actor::local(), romanzo), Some(cs_core::Role::Reader));
    assert_eq!(nav_mark(&a, romanzo).await, "ok");
    assert_eq!(nav_mark(&b, romanzo).await, "ok");

    // Server spento: tre tentativi. Il pannello si ricarica una volta sola (compare l'avviso),
    // e per Bruno lo spazio resta in sola lettura.
    srv.spegni().await;
    let (mut ra, mut rb) = (a.core().subscribe(), b.core().subscribe());
    for _ in 0..3 {
        let (st, _) = a.call("POST", "/api/sincro/ora", None).await;
        assert!(!st.is_success(), "server spento: {st}");
        let (st, _) = b.call("POST", "/api/sincro/ora", None).await;
        assert!(!st.is_success(), "server spento: {st}");
    }
    assert_eq!(sync_events(&mut ra, romanzo), 1, "Anna: un avviso, non uno a ogni tentativo");
    assert_eq!(sync_events(&mut rb, romanzo), 1, "Bruno: un avviso, non uno a ogni tentativo");
    assert_eq!(b.core().role(&Actor::local(), romanzo), Some(cs_core::Role::Reader), "senza server il ruolo non cambia");
    assert_eq!(nav_mark(&a, romanzo).await, "attenzione");
    assert_eq!(nav_mark(&b, romanzo).await, "attenzione");

    // Server riacceso: il primo giro riuscito ridisegna il pannello, senza l'avviso.
    srv.accendi().await;
    a.sync().await;
    b.sync().await;
    assert_eq!(sync_events(&mut ra, romanzo), 1, "Anna: il pannello si ridisegna senza l'avviso");
    assert_eq!(sync_events(&mut rb, romanzo), 1, "Bruno: il pannello si ridisegna senza l'avviso");
    assert_eq!(nav_mark(&a, romanzo).await, "ok");
    assert_eq!(b.core().role(&Actor::local(), romanzo), Some(cs_core::Role::Reader));
    srv.spegni().await;
}
