//! I pacchetti di lingua nel server HTTP (docs/lingua.md): la cartella `lingue/` osservata,
//! l'API `/api/lingue`, la lingua scelta e la pagina dell'app con i testi della lingua.
//!
//! Il registro delle lingue è uno solo per processo e le prove girano in parallelo: ogni prova
//! usa etichette sue (`qa…`, uso privato) e non sovrappone `it` né `en`.

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use cs_core::{AllowAll, Core};
use cs_web::{router, AppState, AuthConfig, ExportConfig, Users};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

const TOKEN: &str = "segreto";

/// L'app per una persona sola, con la cartella delle lingue in una cartella temporanea.
struct Env {
    dir: tempfile::TempDir,
    state: AppState,
}

impl Env {
    fn lingue(&self) -> std::path::PathBuf {
        self.dir.path().join("lingue")
    }
}

fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path().join("dati"), Box::new(AllowAll)).unwrap();
    let export = Arc::new(ExportConfig::new(dir.path().join("modelli"), false));
    let auth = AuthConfig { token: Some(TOKEN.into()), allowed_origins: AuthConfig::local_origins(4321) };
    let state = AppState::new(core, Arc::new(auth), export).with_lingue_dir(dir.path().join("lingue"));
    Env { dir, state }
}

/// Una richiesta con il token, intestazioni in più e un corpo grezzo: stato e corpo in testo.
async fn raw(state: &AppState, method: &str, uri: &str, headers: &[(&str, &str)], body: Vec<u8>) -> (StatusCode, String) {
    let mut req = Request::builder().method(method).uri(uri);
    if state.users.is_none() {
        req = req.header(header::AUTHORIZATION, format!("Bearer {TOKEN}"));
    }
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let resp = router(state.clone()).oneshot(req.body(Body::from(body)).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

async fn call(state: &AppState, method: &str, uri: &str, headers: &[(&str, &str)], body: Vec<u8>) -> (StatusCode, Value) {
    let (status, text) = raw(state, method, uri, headers, body).await;
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

/// Un pacchetto non firmato (dunque non ufficiale), con un messaggio della pagina e uno del
/// frontend.
fn pacchetto(tag: &str, nome: &str, direzione: &str) -> Vec<u8> {
    let contenuto = json!({
        "formato": 1, "lingua": tag, "nome": nome, "direzione": direzione, "versione": 2,
        "riferimento": "prova",
        "file": {
            "interfaccia.ftl": "lang-ui = Sprache der Oberfläche\nmenu-home = Startseite </script>\n",
            "web.ftl": "web-ruolo-editor = darf schreiben\n",
        },
    });
    serde_json::to_vec(&json!({ "contenuto": contenuto.to_string() })).unwrap()
}

/// Uno spazio nuovo; il suo id.
async fn spazio(e: &Env) -> String {
    let (st, v) = call(&e.state, "POST", "/api/spaces", &[("content-type", "application/json")], json!({"name": "Prova"}).to_string().into_bytes()).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    v["id"].as_str().unwrap().to_owned()
}

/// Il JSON di `<script type="application/json" id="ui-texts">`.
fn ui_texts(html: &str) -> Value {
    let inizio = html.find(r#"id="ui-texts">"#).expect("manca #ui-texts") + r#"id="ui-texts">"#.len();
    let fine = inizio + html[inizio..].find("</script>").unwrap();
    serde_json::from_str(&html[inizio..fine]).unwrap()
}

/// Un pacchetto non firmato: senza conferma 409 con l'anteprima e nulla scritto; con la
/// conferma si installa, sta nell'elenco e nel menu della pagina, segnato come non ufficiale.
#[tokio::test]
async fn installare_mostra_la_lingua_nel_menu() {
    let e = env();
    let s = spazio(&e).await;
    let (st, v) = call(&e.state, "POST", "/api/lingue", &[], pacchetto("qaa", "Deutsch", "ltr")).await;
    assert_eq!(st, StatusCode::CONFLICT, "{v}");
    assert_eq!((v["non_ufficiale"].as_bool(), v["lingua"].as_str(), v["nome"].as_str()), (Some(true), Some("qaa"), Some("Deutsch")));
    assert_eq!(v["versione"], 2);
    assert!(v["completezza"].is_number() && v["avvisi"].is_array(), "{v}");
    assert!(!e.lingue().join("qaa.lingua.json").exists());
    assert!(!cs_i18n::lingue().iter().any(|l| l.tag == "qaa"));

    let (st, v) = call(&e.state, "POST", "/api/lingue?conferma=1", &[], pacchetto("qaa", "Deutsch", "ltr")).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!((v["tag"].as_str(), v["nome"].as_str(), v["pacchetto"]["ufficiale"].as_bool()), (Some("qaa"), Some("Deutsch"), Some(false)));
    assert!(e.lingue().join("qaa.lingua.json").exists());

    let (st, v) = call(&e.state, "GET", "/api/lingue", &[], Vec::new()).await;
    assert_eq!(st, StatusCode::OK);
    assert!(v["lingue"].as_array().unwrap().iter().any(|l| l["tag"] == "qaa"), "{v}");
    assert_eq!(v["catalogo"], false);
    // Nell'app per una persona sola si gestisce sempre: il dialogo tiene i suoi pulsanti.
    assert_eq!(v["gestione"], true, "{v}");

    let (st, html) = raw(&e.state, "GET", &format!("/s/{s}"), &[], Vec::new()).await;
    assert_eq!(st, StatusCode::OK);
    assert!(html.contains(r#"data-ui-lang="qaa" lang="qaa""#) && html.contains("Deutsch"), "{html}");
    assert!(html.contains(r#"data-ui-lang="it" lang="it""#) && html.contains(r#"data-ui-lang="en" lang="en""#), "{html}");
    assert!(html.contains("(non ufficiale)"), "{html}");

    // Un pacchetto rovinato: 422 col messaggio tradotto.
    let (st, v) = call(&e.state, "POST", "/api/lingue?conferma=1", &[], b"{non json".to_vec()).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(v["message"].as_str().unwrap().contains("pacchetto di lingua illeggibile"), "{v}");
}

/// Con la lingua scelta nel cookie la pagina ha `lang`, `dir` e i testi del pacchetto per il
/// frontend (con `<` scritto come `<`); un pacchetto da destra a sinistra dà `dir="rtl"`.
#[tokio::test]
async fn la_pagina_ha_testi_lang_e_dir() {
    let e = env();
    let s = spazio(&e).await;
    for (tag, dir) in [("qab", "ltr"), ("qac", "rtl")] {
        let (st, v) = call(&e.state, "POST", "/api/lingue?conferma=1", &[], pacchetto(tag, "Prova", dir)).await;
        assert_eq!(st, StatusCode::OK, "{v}");
    }
    let (st, html) = raw(&e.state, "GET", &format!("/s/{s}"), &[("cookie", "cs_lang=qab")], Vec::new()).await;
    assert_eq!(st, StatusCode::OK);
    assert!(html.contains(r#"<html lang="qab" dir="ltr">"#), "{html}");
    assert!(html.contains("Sprache der Oberfläche"), "il testo del pacchetto nel modello: {html}");
    assert!(!html.contains("Startseite </script>"), "un </script> nei testi non chiude il tag");
    let testi = ui_texts(&html);
    assert_eq!(testi["tag"], "qab");
    assert!(testi["fonti"]["qab"].as_str().unwrap().contains("web-ruolo-editor = darf schreiben"), "{testi}");
    assert!(testi["lingue"].as_array().unwrap().iter().any(|l| l[0] == "qab" && l[1] == "Prova"), "{testi}");

    let (_, html) = raw(&e.state, "GET", &format!("/s/{s}"), &[("cookie", "cs_lang=qac")], Vec::new()).await;
    assert!(html.contains(r#"<html lang="qac" dir="rtl">"#), "{html}");

    // Le lingue incorporate senza pacchetto: niente testi in più.
    let (_, html) = raw(&e.state, "GET", &format!("/s/{s}"), &[("cookie", "cs_lang=en")], Vec::new()).await;
    assert!(html.contains(r#"<html lang="en" dir="ltr">"#), "{html}");
    let testi = ui_texts(&html);
    assert_eq!((testi["tag"].as_str(), testi["fonti"].as_object().map(|o| o.len())), (Some("en"), Some(0)));
}

/// Una lingua tolta: il cookie che la sceglieva vale come assente (italiano), senza errori.
#[tokio::test]
async fn cookie_di_lingua_tolta() {
    let e = env();
    let s = spazio(&e).await;
    let (st, _) = call(&e.state, "POST", "/api/lingue?conferma=1", &[], pacchetto("qad", "Prova", "ltr")).await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = call(&e.state, "DELETE", "/api/lingue/qad", &[], Vec::new()).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    assert!(!e.lingue().join("qad.lingua.json").exists());
    let (st, html) = raw(&e.state, "GET", &format!("/s/{s}"), &[("cookie", "cs_lang=qad")], Vec::new()).await;
    assert_eq!(st, StatusCode::OK);
    assert!(html.contains(r#"<html lang="it" dir="ltr">"#), "{html}");
    assert!(!html.contains(r#"data-ui-lang="qad""#));
    // Un'etichetta non valida non tocca niente.
    let (st, _) = call(&e.state, "DELETE", "/api/lingue/..%2Fx", &[], Vec::new()).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
}

/// Il server: per tutti i suoi utenti, una lingua è data con i suoi file.
struct Server {
    _dir: tempfile::TempDir,
    state: AppState,
    users: Arc<Users>,
}

fn server() -> Server {
    let dir = tempfile::tempdir().unwrap();
    let auth = AuthConfig { token: None, allowed_origins: AuthConfig::local_origins(4321) };
    let users = Arc::new(Users::open(dir.path()).unwrap());
    let sync = Arc::new(cs_sync::SyncStore::open(&dir.path().join("sync"), cs_sync::Limiti::default()).unwrap());
    let state = AppState::with_workspace(None, Arc::new(auth), None, false)
        .with_users(Arc::clone(&users))
        .with_sync(sync)
        .with_lingue_dir(dir.path().join("lingue"));
    Server { _dir: dir, state, users }
}

/// Un account dall'invito; la sessione.
async fn iscrivi(s: &Server, admin: bool, username: &str) -> String {
    let token = s.users.create_invite(None, admin).unwrap();
    let body = format!("username={username}&name=&password=neve+sul+rifugio&password2=neve+sul+rifugio");
    let req = Request::post(format!("/invito/{token}"))
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header("x-forwarded-for", "192.0.2.1")
        .body(Body::from(body))
        .unwrap();
    let resp = router(s.state.clone()).oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::SEE_OTHER, "{username}");
    let cookie = resp.headers()[header::SET_COOKIE].to_str().unwrap();
    cookie.split(';').next().unwrap().trim_start_matches("cs_session=").to_owned()
}

/// Sul server una lingua chiesta e assente dà l'inglese (non l'italiano); senza richiesta,
/// o con il cookie di una lingua che non c'è, resta l'italiano.
#[tokio::test]
async fn server_lingua_assente_risponde_in_inglese() {
    let s = server();
    let (st, html) = raw(&s.state, "GET", "/login", &[("accept-language", "ja")], Vec::new()).await;
    assert_eq!(st, StatusCode::OK);
    assert!(html.contains(r#"<html lang="en" dir="ltr">"#), "{html}");
    let (_, html) = raw(&s.state, "GET", "/login", &[], Vec::new()).await;
    assert!(html.contains(r#"<html lang="it" dir="ltr">"#), "{html}");
    // Il cookie di una lingua che sul server non c'è (più) vale come assente.
    let (_, html) = raw(&s.state, "GET", "/login", &[("cookie", "cs_lang=qzz")], Vec::new()).await;
    assert!(html.contains(r#"<html lang="it" dir="ltr">"#), "{html}");
}

/// Sul server installa e toglie solo l'amministratore; gli altri vedono l'elenco, ma non i
/// file rovinati.
#[tokio::test]
async fn solo_l_amministratore_installa_sul_server() {
    let s = server();
    let admin = iscrivi(&s, true, "anna").await;
    let bruno = iscrivi(&s, false, "bruno").await;
    let ck = |sess: &str| format!("cs_session={sess}");
    let (st, _) = call(&s.state, "POST", "/api/lingue?conferma=1", &[("cookie", &ck(&bruno))], pacchetto("qae", "Prova", "ltr")).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, v) = call(&s.state, "POST", "/api/lingue?conferma=1", &[("cookie", &ck(&admin))], pacchetto("qae", "Prova", "ltr")).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (st, _) = call(&s.state, "DELETE", "/api/lingue/qae", &[("cookie", &ck(&bruno))], Vec::new()).await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    std::fs::write(s._dir.path().join("lingue").join("rotto.lingua.json"), b"{rotto").unwrap();
    cs_web::lingue::ricarica(&s._dir.path().join("lingue"));
    let (st, v) = call(&s.state, "GET", "/api/lingue", &[("cookie", &ck(&bruno))], Vec::new()).await;
    assert_eq!(st, StatusCode::OK);
    assert!(v["lingue"].as_array().unwrap().iter().any(|l| l["tag"] == "qae"), "{v}");
    assert_eq!(v["guasti"], json!([]));
    let (_, v) = call(&s.state, "GET", "/api/lingue", &[("cookie", &ck(&admin))], Vec::new()).await;
    assert_eq!(v["guasti"][0]["file"], "rotto.lingua.json", "{v}");
    assert!(v["guasti"][0]["errore"].as_str().unwrap().contains("illeggibile"), "{v}");

    let (st, _) = call(&s.state, "DELETE", "/api/lingue/qae", &[("cookie", &ck(&admin))], Vec::new()).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
}

/// Anche le pagine fuori dall'app (accesso con il captcha, pagina dell'account con il dialogo
/// delle lingue) danno al frontend i testi della lingua: senza, il JS ricadrebbe sull'italiano.
#[tokio::test]
async fn le_pagine_fuori_dall_app_hanno_i_testi_della_lingua() {
    let s = server();
    let admin = iscrivi(&s, true, "carla").await;
    let ck = format!("cs_session={admin}");
    let (st, v) = call(&s.state, "POST", "/api/lingue?conferma=1", &[("cookie", &ck)], pacchetto("qaj", "Prova", "ltr")).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    // L'accesso (plain.html).
    let (st, html) = raw(&s.state, "GET", "/login", &[("cookie", "cs_lang=qaj")], Vec::new()).await;
    assert_eq!(st, StatusCode::OK);
    assert!(html.contains(r#"<html lang="qaj" dir="ltr">"#), "{html}");
    let testi = ui_texts(&html);
    assert_eq!(testi["tag"], "qaj");
    assert!(testi["fonti"]["qaj"].as_str().unwrap().contains("web-ruolo-editor = darf schreiben"), "{testi}");
    assert!(!html.contains("Startseite </script>"), "un </script> nei testi non chiude il tag");
    // La pagina dell'account (base.html), dove c'è «Gestisci le lingue…».
    let (st, html) = raw(&s.state, "GET", "/", &[("cookie", &format!("{ck}; cs_lang=qaj"))], Vec::new()).await;
    assert_eq!(st, StatusCode::OK, "{html}");
    let testi = ui_texts(&html);
    assert_eq!(testi["tag"], "qaj");
    assert!(testi["lingue"].as_array().unwrap().iter().any(|l| l[0] == "qaj"), "{testi}");
}

/// Un file messo a mano nella cartella arriva da solo nell'elenco (la cartella è osservata);
/// un `.tmp` no; tolto il file, la lingua sparisce.
#[tokio::test]
async fn la_cartella_osservata_segue_i_file() {
    let e = env();
    let ha = |tag: &'static str| {
        let state = e.state.clone();
        async move {
            let (_, v) = call(&state, "GET", "/api/lingue", &[], Vec::new()).await;
            v["lingue"].as_array().unwrap().iter().any(|l| l["tag"] == tag)
        }
    };
    let aspetta = |tag: &'static str, atteso: bool| {
        let ha = &ha;
        async move {
            for _ in 0..40 {
                if ha(tag).await == atteso {
                    return true;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            false
        }
    };
    std::fs::write(e.lingue().join("qag.lingua.json.tmp"), pacchetto("qah", "Prova", "ltr")).unwrap();
    std::fs::write(e.lingue().join("qaf.lingua.json"), pacchetto("qaf", "Prova", "ltr")).unwrap();
    assert!(aspetta("qaf", true).await, "il file messo a mano non arriva entro 2 s");
    assert!(!ha("qah").await, "un .tmp non si carica");
    std::fs::remove_file(e.lingue().join("qaf.lingua.json")).unwrap();
    assert!(aspetta("qaf", false).await, "il file tolto resta nell'elenco");
}

// ---- Il catalogo (Compito 7): server HTTP finto, chiavi di prova ----

use std::collections::HashMap;

use cs_i18n::pacchetto as pacc;
use ed25519_dalek::SigningKey;
use sha2::{Digest, Sha256};

const SEME: [u8; 32] = [21; 32];
const ALTRO_SEME: [u8; 32] = [22; 32];

fn chiavi_prova() -> Vec<(String, [u8; 32])> {
    vec![("prova".to_owned(), SigningKey::from_bytes(&SEME).verifying_key().to_bytes())]
}

/// Un pacchetto firmato con la chiave di prova, della versione data.
fn pacchetto_firmato(tag: &str, versione: u64) -> Vec<u8> {
    let c = json!({
        "formato": 1, "lingua": tag, "nome": "Prova", "direzione": "ltr", "versione": versione,
        "riferimento": "prova", "file": { "web.ftl": "web-ruolo-editor = darf schreiben\n" },
    });
    serde_json::to_vec(&pacc::firma(&c.to_string(), "prova", &SEME)).unwrap()
}

fn sha(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

fn voce(tag: &str, versione: u64, url: &str, sha256: &str) -> Value {
    json!({ "lingua": tag, "nome": "Prova", "versione": versione, "url": url, "sha256": sha256, "completezza": 10 })
}

/// Il catalogo firmato con il seme dato (o non firmato se `None`).
fn catalogo(voci: Vec<Value>, seme: Option<&[u8; 32]>) -> Vec<u8> {
    let c = json!({ "formato": 1, "lingue": voci }).to_string();
    match seme {
        Some(s) => serde_json::to_vec(&pacc::firma(&c, "prova", s)).unwrap(),
        None => serde_json::to_vec(&json!({ "contenuto": c })).unwrap(),
    }
}

/// Un server HTTP su questo computer che serve i file dati (percorso → byte); l'indirizzo base.
async fn server_finto(file: Vec<(&str, Vec<u8>)>) -> String {
    let file: Arc<HashMap<String, Vec<u8>>> = Arc::new(file.into_iter().map(|(p, b)| (p.to_owned(), b)).collect());
    let app = axum::Router::new().fallback(move |uri: axum::http::Uri| {
        let file = Arc::clone(&file);
        async move {
            match file.get(uri.path()) {
                Some(b) => (StatusCode::OK, b.clone()).into_response_parts(),
                None => (StatusCode::NOT_FOUND, Vec::new()).into_response_parts(),
            }
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

trait Parti {
    fn into_response_parts(self) -> (StatusCode, Vec<u8>);
}
impl Parti for (StatusCode, Vec<u8>) {
    fn into_response_parts(self) -> (StatusCode, Vec<u8>) {
        self
    }
}

fn con_catalogo(e: &Env, base: &str) -> AppState {
    e.state.clone().with_lingue_catalogo(Some(&format!("{base}/catalogo.json"))).with_chiavi_lingue(chiavi_prova())
}

#[tokio::test]
async fn catalogo_non_configurato() {
    let e = env();
    let (st, v) = call(&e.state, "GET", "/api/lingue", &[], vec![]).await;
    assert_eq!((st, &v["catalogo"]), (StatusCode::OK, &json!(false)));
    let (st, v) = call(&e.state, "GET", "/api/lingue/catalogo", &[], vec![]).await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE, "{v}");
    assert!(v["message"].as_str().is_some_and(|m| !m.is_empty()));
    let (st, _) = call(&e.state, "POST", "/api/lingue/catalogo/qba", &[], vec![]).await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn catalogo_firmato_installa() {
    let e = env();
    let pack = pacchetto_firmato("qbb", 2);
    // L'indirizzo del pacchetto è relativo a quello del catalogo.
    let cat = catalogo(vec![voce("qbb", 2, "pacchetti/qbb.lingua.json", &sha(&pack).to_uppercase())], Some(&SEME));
    let base = server_finto(vec![("/catalogo.json", cat), ("/pacchetti/qbb.lingua.json", pack)]).await;
    let st = con_catalogo(&e, &base);
    let (s, v) = call(&st, "GET", "/api/lingue", &[], vec![]).await;
    assert_eq!((s, &v["catalogo"]), (StatusCode::OK, &json!(true)));
    let (s, v) = call(&st, "GET", "/api/lingue/catalogo", &[], vec![]).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["lingue"][0]["lingua"], "qbb");
    assert_eq!(v["lingue"][0]["installata"], Value::Null);
    let (s, v) = call(&st, "POST", "/api/lingue/catalogo/qbb", &[], vec![]).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["tag"], "qbb");
    assert_eq!(v["pacchetto"]["ufficiale"], true, "firmato con la chiave di prova");
    assert!(e.lingue().join("qbb.lingua.json").is_file());
    let (_, v) = call(&st, "GET", "/api/lingue/catalogo", &[], vec![]).await;
    assert_eq!(v["lingue"][0]["installata"], 2);
    // Una lingua che il catalogo non ha.
    let (s, _) = call(&st, "POST", "/api/lingue/catalogo/qbz", &[], vec![]).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    call(&st, "DELETE", "/api/lingue/qbb", &[], vec![]).await;
}

#[tokio::test]
async fn catalogo_non_firmato_si_rifiuta() {
    let e = env();
    let pack = pacchetto_firmato("qbc", 1);
    let v = voce("qbc", 1, "/qbc.lingua.json", &sha(&pack));
    // Non firmato; firmato con una chiave che non si conosce; firma che non torna.
    let mut manomesso: Value = serde_json::from_slice(&catalogo(vec![v.clone()], Some(&SEME))).unwrap();
    manomesso["contenuto"] = json!(manomesso["contenuto"].as_str().unwrap().replace("\"Prova\"", "\"Altro\""));
    let varianti = [
        ("non firmato", catalogo(vec![v.clone()], None)),
        ("chiave sconosciuta", serde_json::to_vec(&{
            let mut b = serde_json::to_value(pacc::firma(&json!({"formato":1,"lingue":[v.clone()]}).to_string(), "altra", &ALTRO_SEME)).unwrap();
            b["firma"]["chiave"] = json!("altra");
            b
        }).unwrap()),
        ("manomesso", serde_json::to_vec(&manomesso).unwrap()),
        ("firma di un'altra chiave", catalogo(vec![v.clone()], Some(&ALTRO_SEME))),
    ];
    for (nome, cat) in varianti {
        let base = server_finto(vec![("/catalogo.json", cat), ("/qbc.lingua.json", pack.clone())]).await;
        let st = con_catalogo(&e, &base);
        let (s, v) = call(&st, "GET", "/api/lingue/catalogo", &[], vec![]).await;
        assert_eq!(s, StatusCode::BAD_GATEWAY, "{nome}: {v}");
        let (s, _) = call(&st, "POST", "/api/lingue/catalogo/qbc", &[], vec![]).await;
        assert_eq!(s, StatusCode::BAD_GATEWAY, "{nome}");
        assert!(!e.lingue().join("qbc.lingua.json").exists(), "{nome}");
    }
}

/// Il catalogo offre solo pacchetti ufficiali: uno non firmato, anche con l'impronta giusta
/// nel catalogo firmato, non si installa.
#[tokio::test]
async fn catalogo_rifiuta_un_pacchetto_non_ufficiale() {
    let e = env();
    let pack = pacchetto("qbm", "Prova", "ltr");
    let cat = catalogo(vec![voce("qbm", 2, "/qbm.lingua.json", &sha(&pack))], Some(&SEME));
    let base = server_finto(vec![("/catalogo.json", cat), ("/qbm.lingua.json", pack)]).await;
    let st = con_catalogo(&e, &base);
    let (s, v) = call(&st, "POST", "/api/lingue/catalogo/qbm", &[], vec![]).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(v["message"].as_str().unwrap().contains("solo pacchetti ufficiali"), "{v}");
    assert!(!e.lingue().join("qbm.lingua.json").exists(), "niente scritto");
    assert!(!cs_i18n::lingue().iter().any(|l| l.tag == "qbm"));
}

#[tokio::test]
async fn sha256_diverso_si_rifiuta() {
    let e = env();
    let pack = pacchetto_firmato("qbd", 1);
    let cat = catalogo(vec![voce("qbd", 1, "/qbd.lingua.json", &sha(b"un altro file"))], Some(&SEME));
    let base = server_finto(vec![("/catalogo.json", cat), ("/qbd.lingua.json", pack)]).await;
    let st = con_catalogo(&e, &base);
    let (s, v) = call(&st, "POST", "/api/lingue/catalogo/qbd", &[], vec![]).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(!e.lingue().join("qbd.lingua.json").exists(), "niente scritto");
    assert!(!cs_i18n::lingue().iter().any(|l| l.tag == "qbd"));
}

#[tokio::test]
async fn non_torna_a_una_versione_vecchia() {
    let e = env();
    let (p2, p1) = (pacchetto_firmato("qbe", 2), pacchetto_firmato("qbe", 1));
    let (p3, ) = (pacchetto_firmato("qbe", 3), );
    let cat = |v: u64, p: &[u8]| catalogo(vec![voce("qbe", v, "/qbe.lingua.json", &sha(p))], Some(&SEME));
    let base2 = server_finto(vec![("/catalogo.json", cat(2, &p2)), ("/qbe.lingua.json", p2.clone())]).await;
    let (s, v) = call(&con_catalogo(&e, &base2), "POST", "/api/lingue/catalogo/qbe", &[], vec![]).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // La stessa versione: già installata.
    let (s, v) = call(&con_catalogo(&e, &base2), "POST", "/api/lingue/catalogo/qbe", &[], vec![]).await;
    assert_eq!((s, &v["error"]), (StatusCode::CONFLICT, &json!("already_installed")), "{v}");
    // Una più vecchia: no, e il file resta quello della 2.
    let base1 = server_finto(vec![("/catalogo.json", cat(1, &p1)), ("/qbe.lingua.json", p1)]).await;
    let (s, v) = call(&con_catalogo(&e, &base1), "POST", "/api/lingue/catalogo/qbe", &[], vec![]).await;
    assert_eq!((s, &v["error"]), (StatusCode::CONFLICT, &json!("version_older")), "{v}");
    assert_eq!(std::fs::read(e.lingue().join("qbe.lingua.json")).unwrap(), p2);
    // Una più nuova: sì (aggiornamento).
    let base3 = server_finto(vec![("/catalogo.json", cat(3, &p3)), ("/qbe.lingua.json", p3)]).await;
    let (s, v) = call(&con_catalogo(&e, &base3), "POST", "/api/lingue/catalogo/qbe", &[], vec![]).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["pacchetto"]["versione"], 3);
    call(&e.state, "DELETE", "/api/lingue/qbe", &[], vec![]).await;
}

#[tokio::test]
async fn catalogo_non_scarica_da_indirizzi_non_ammessi() {
    let e = env();
    let pack = pacchetto_firmato("qbf", 1);
    // Un pacchetto su http verso un altro computer, e uno su un altro schema.
    for url in ["http://esempio.invalid/qbf.lingua.json", "ftp://127.0.0.1/qbf.lingua.json", "file:///etc/passwd"] {
        let cat = catalogo(vec![voce("qbf", 1, url, &sha(&pack))], Some(&SEME));
        let base = server_finto(vec![("/catalogo.json", cat)]).await;
        let (s, v) = call(&con_catalogo(&e, &base), "POST", "/api/lingue/catalogo/qbf", &[], vec![]).await;
        assert_eq!(s, StatusCode::BAD_GATEWAY, "{url}: {v}");
        assert_eq!(v["error"], "catalog_url", "{url}");
    }
    // Il catalogo stesso su http verso un altro computer: no.
    let st = e.state.clone().with_lingue_catalogo(Some("http://esempio.invalid/catalogo.json")).with_chiavi_lingue(chiavi_prova());
    let (s, _) = call(&st, "GET", "/api/lingue/catalogo", &[], vec![]).await;
    assert_eq!(s, StatusCode::BAD_GATEWAY);
}

#[tokio::test]
async fn un_pacchetto_oltre_il_limite_si_rifiuta() {
    let e = env();
    let grande = vec![b'x'; pacc::DIMENSIONE_MASSIMA + 1];
    let cat = catalogo(vec![voce("qbg", 1, "/qbg.lingua.json", &sha(&grande))], Some(&SEME));
    let base = server_finto(vec![("/catalogo.json", cat), ("/qbg.lingua.json", grande)]).await;
    let (s, v) = call(&con_catalogo(&e, &base), "POST", "/api/lingue/catalogo/qbg", &[], vec![]).await;
    assert_eq!(s, StatusCode::BAD_GATEWAY, "{v}");
}

/// Uno stato fatto a mano (senza `with_lingue_dir`) non scrive mai nella cartella dell'utente.
#[tokio::test]
async fn senza_cartella_delle_lingue_non_si_scrive() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path().join("dati"), Box::new(AllowAll)).unwrap();
    let export = Arc::new(ExportConfig::new(dir.path().join("modelli"), false));
    let auth = AuthConfig { token: Some(TOKEN.into()), allowed_origins: AuthConfig::local_origins(4321) };
    let state = AppState::new(core, Arc::new(auth), export);
    let (s, _) = call(&state, "POST", "/api/lingue?conferma=1", &[], pacchetto("qbh", "Prova", "ltr")).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
    let (s, _) = call(&state, "DELETE", "/api/lingue/qbh", &[], vec![]).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
}

/// L'installazione dall'API e il ricaricamento della cartella non si pestano i piedi: la
/// lingua appena installata c'è sempre (prima poteva sparire, e la risposta era `null`).
#[tokio::test]
async fn installare_mentre_si_ricarica_non_perde_la_lingua() {
    let e = env();
    let dir = e.lingue();
    let fermo = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let f = Arc::clone(&fermo);
    let d = dir.clone();
    let t = std::thread::spawn(move || {
        while !f.load(std::sync::atomic::Ordering::Relaxed) {
            cs_web::lingue::ricarica(&d);
        }
    });
    for i in 0..15 {
        let (s, v) = call(&e.state, "POST", "/api/lingue?conferma=1", &[], pacchetto("qbi", "Prova", "ltr")).await;
        assert_eq!(s, StatusCode::OK, "giro {i}: {v}");
        assert_eq!(v["tag"], "qbi", "giro {i}");
        let (s, _) = call(&e.state, "DELETE", "/api/lingue/qbi", &[], vec![]).await;
        assert_eq!(s, StatusCode::NO_CONTENT);
        assert!(!cs_i18n::lingue().iter().any(|l| l.tag == "qbi"), "giro {i}: tolta, poi risuscitata");
    }
    fermo.store(true, std::sync::atomic::Ordering::Relaxed);
    t.join().unwrap();
}

/// La regola «mai indietro» legge la cartella, non il registro del processo (la riga di comando
/// non lo carica): un file più nuovo nella cartella, registro vuoto.
#[test]
fn controllo_versione_legge_la_cartella_non_il_registro() {
    use cs_web::lingue::catalogo::{controlla_versione, ErroreCatalogo};
    let dir = tempfile::tempdir().unwrap();
    assert!(!cs_i18n::lingue().iter().any(|l| l.tag == "qbj"), "registro vuoto");
    assert!(controlla_versione(dir.path(), "qbj", 1).is_ok(), "niente file: si installa");
    std::fs::write(dir.path().join("qbj.lingua.json"), pacchetto_firmato("qbj", 5)).unwrap();
    assert!(matches!(controlla_versione(dir.path(), "qbj", 3), Err(ErroreCatalogo::Vecchia { installata: 5, offerta: 3, .. })));
    assert!(matches!(controlla_versione(dir.path(), "qbj", 5), Err(ErroreCatalogo::GiaInstallata { versione: 5, .. })));
    assert!(controlla_versione(dir.path(), "qbj", 6).is_ok());
}

/// Lo stesso per l'intero giro `installa_da_catalogo` (quello della CLI): il file resta intatto.
#[tokio::test]
async fn installa_da_catalogo_senza_registro_non_torna_indietro() {
    use cs_web::lingue::catalogo::{installa_da_catalogo, ErroreCatalogo};
    let dir = tempfile::tempdir().unwrap();
    let nuovo = pacchetto_firmato("qbk", 5);
    std::fs::write(dir.path().join("qbk.lingua.json"), &nuovo).unwrap();
    let vecchio = pacchetto_firmato("qbk", 2);
    let cat = catalogo(vec![voce("qbk", 2, "/qbk.lingua.json", &sha(&vecchio))], Some(&SEME));
    let base = server_finto(vec![("/catalogo.json", cat), ("/qbk.lingua.json", vecchio)]).await;
    let r = installa_da_catalogo(&format!("{base}/catalogo.json"), "qbk", dir.path(), &chiavi_prova()).await;
    assert!(matches!(r, Err(ErroreCatalogo::Vecchia { .. })), "{r:?}");
    assert_eq!(std::fs::read(dir.path().join("qbk.lingua.json")).unwrap(), nuovo);
}

/// Una richiesta con il token: stato, intestazioni e corpo in byte.
async fn grezza(state: &AppState, method: &str, uri: &str, headers: &[(&str, &str)]) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let mut req = Request::builder().method(method).uri(uri).header(header::AUTHORIZATION, format!("Bearer {TOKEN}"));
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let resp = router(state.clone()).oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
    let (parts, body) = resp.into_parts();
    (parts.status, parts.headers, body.collect().await.unwrap().to_bytes().to_vec())
}

/// Un `.zip` compilato: `lingua.toml` con il testo dato e un `interfaccia.ftl`.
fn zip_compilato(toml: &str) -> Vec<u8> {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opz = zip::write::SimpleFileOptions::default();
    z.start_file("lingua.toml", opz).unwrap();
    z.write_all(toml.as_bytes()).unwrap();
    z.start_file("interfaccia.ftl", opz).unwrap();
    z.write_all("lang-ui = Sprache der Oberfläche\n".as_bytes()).unwrap();
    z.finish().unwrap().into_inner()
}

/// Il pacchetto base: `application/zip`, un nome di file con la versione, il LEGGIMI nella
/// lingua della richiesta; si rilegge con `da_zip` (è da compilare, dunque non valido) e si
/// scarica anche senza gestire le lingue (sul server, un utente comune).
#[tokio::test]
async fn il_pacchetto_base_si_scarica() {
    let e = env();
    let (st, h, corpo) = grezza(&e.state, "GET", "/api/lingue/base.zip", &[]).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(h[header::CONTENT_TYPE], "application/zip");
    let nome = format!("attachment; filename=\"scrivistorie-lingua-base-{}.zip\"", env!("CARGO_PKG_VERSION"));
    assert_eq!(h[header::CONTENT_DISPOSITION], nome.as_str());
    assert!(cs_i18n::pacchetto::e_zip(&corpo));
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(corpo)).unwrap();
    let mut leggimi = String::new();
    std::io::Read::read_to_string(&mut zip.by_name("LEGGIMI.txt").unwrap(), &mut leggimi).unwrap();
    assert!(leggimi.contains("COME TRADURRE SCRIVISTORIE"), "{leggimi}");
    assert!(zip.by_name("lingua.toml").is_ok() && zip.by_name("web.ftl").is_ok());
    // Nella lingua della richiesta (il cookie): in inglese.
    let (_, _, corpo) = grezza(&e.state, "GET", "/api/lingue/base.zip", &[("cookie", "cs_lang=en")]).await;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(corpo)).unwrap();
    let mut leggimi = String::new();
    std::io::Read::read_to_string(&mut zip.by_name("LEGGIMI.txt").unwrap(), &mut leggimi).unwrap();
    assert!(leggimi.contains("HOW TO TRANSLATE SCRIVISTORIE"), "{leggimi}");
    // Il base non compilato non si installa: manca la lingua.
    let (_, _, base) = grezza(&e.state, "GET", "/api/lingue/base.zip", &[]).await;
    let (st, v) = call(&e.state, "POST", "/api/lingue?conferma=1", &[], base).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{v}");

    // Sul server lo scarica anche chi non è amministratore.
    let s = server();
    let sessione = iscrivi(&s, false, "ada").await;
    let cookie = format!("cs_session={sessione}");
    let req = Request::get("/api/lingue/base.zip").header(header::COOKIE, cookie).body(Body::empty()).unwrap();
    let resp = router(s.state.clone()).oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

/// Uno `.zip` compilato si installa come un `.lingua.json` non firmato: 409 senza conferma,
/// poi 200 con `conferma=1`, e la lingua compare.
#[tokio::test]
async fn installare_uno_zip_compilato() {
    let e = env();
    let zip = zip_compilato("lingua = \"qae\"\nnome = \"Deutsch\"\nversione = 3\n");
    let (st, v) = call(&e.state, "POST", "/api/lingue", &[], zip.clone()).await;
    assert_eq!(st, StatusCode::CONFLICT, "{v}");
    assert_eq!((v["lingua"].as_str(), v["nome"].as_str(), v["versione"].as_u64()), (Some("qae"), Some("Deutsch"), Some(3)));
    assert!(!e.lingue().join("qae.lingua.json").exists());
    let (st, v) = call(&e.state, "POST", "/api/lingue?conferma=1", &[], zip).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!((v["tag"].as_str(), v["pacchetto"]["ufficiale"].as_bool()), (Some("qae"), Some(false)));
    assert!(e.lingue().join("qae.lingua.json").exists());
}

/// Uno `.zip` sbagliato dice perché, con il nome del campo (422).
#[tokio::test]
async fn uno_zip_sbagliato_dice_perche() {
    let e = env();
    let zip = zip_compilato("lingua = \"qaf\"\nversione = 1\n");
    let (st, v) = call(&e.state, "POST", "/api/lingue?conferma=1", &[], zip).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(v["message"].as_str().unwrap().contains("nome"), "{v}");
    // Uno zip rovinato (solo l'inizio).
    let (st, v) = call(&e.state, "POST", "/api/lingue?conferma=1", &[], b"PK\x03\x04rotto".to_vec()).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(!e.lingue().join("qaf.lingua.json").exists());
}
