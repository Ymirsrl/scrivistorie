use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use cs_core::{Actor, AllowAll, Core, NewObject};
use cs_web::{router, AppState, AuthConfig, ExportConfig};
use http_body_util::BodyExt;
use serde_json::json;
use tower::ServiceExt;

/// Test environment: a temporary directory, a core and the app state built around them.
struct Env {
    _dir: tempfile::TempDir,
    state: AppState,
}

/// Helper: a temporary core and an app state for the tests.
///
/// Opens an empty core with `AllowAll`, a fresh export config and a local-only auth token.
fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path(), Box::new(AllowAll)).unwrap();
    let export = Arc::new(ExportConfig::new(dir.path().join("modelli"), false));
    let auth = AuthConfig { token: Some("t".into()), allowed_origins: AuthConfig::local_origins(1) };
    Env { _dir: dir, state: AppState::new(core, Arc::new(auth), export) }
}

/// Helper: an authenticated GET request to the router.
async fn get(e: &Env, uri: &str) -> (StatusCode, axum::http::HeaderMap, String) {
    send(e, Request::get(uri).header(header::COOKIE, "cs_token=t").body(Body::empty()).unwrap()).await
}

/// Helper: an authenticated `application/x-www-form-urlencoded` POST to the router.
async fn post_form(e: &Env, uri: &str, form: &str) -> (StatusCode, axum::http::HeaderMap, String) {
    let req = Request::post(uri)
        .header(header::COOKIE, "cs_token=t")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(form.to_owned()))
        .unwrap();
    send(e, req).await
}

/// Helper: sends a request through the router and returns status, headers and body text.
///
/// Runs the request on a clone of the router; the body is read fully and converted to a
/// string (the request is expected to succeed and the body to be valid UTF-8).
async fn send(e: &Env, req: Request<Body>) -> (StatusCode, axum::http::HeaderMap, String) {
    let resp = router(e.state.clone()).oneshot(req).await.unwrap();
    let (status, headers) = (resp.status(), resp.headers().clone());
    let body = String::from_utf8(resp.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    (status, headers, body)
}

/// Pages and HTMX fragments: creating a space and objects, editing fields, changing type and
/// relations.
#[tokio::test]
async fn pagine_e_frammenti() {
    let e = env();
    let (st, _, html) = get(&e, "/").await;
    assert_eq!(st, StatusCode::OK);
    assert!(html.contains("ancora nessuno spazio"));

    let (st, headers, _) = post_form(&e, "/ui/spaces", "name=Il+rifugio").await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let location = headers["HX-Redirect"].to_str().unwrap().to_owned();
    let space = location.trim_start_matches("/s/").to_owned();

    let (st, _, html) = get(&e, &location).await;
    assert_eq!(st, StatusCode::OK);
    assert!(html.contains(&format!("data-space=\"{space}\"")));
    assert!(html.contains("/static/app.js"));

    // Creazione dal dialogo: risponde con l'evento per aprire l'oggetto.
    let (st, headers, _) =
        post_form(&e, &format!("/ui/spaces/{space}/objects"), "type=personaggio&title=Anna&parent=").await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let trigger: serde_json::Value = serde_json::from_str(headers["HX-Trigger"].to_str().unwrap()).unwrap();
    let anna = trigger["cs:open"]["id"].as_str().unwrap().to_owned();

    let (_, _, tree) = get(&e, &format!("/ui/spaces/{space}/tree")).await;
    assert!(tree.contains("Anna") && tree.contains("personaggio"));

    let (_, _, types) = get(&e, &format!("/ui/spaces/{space}/types")).await;
    assert!(types.contains("personaggio") && types.contains("Anna"));

    // Il campo "nome" è stato usato come titolo; si modifica dal pannello dettagli.
    let (_, _, details) = get(&e, &format!("/ui/spaces/{space}/objects/{anna}/details")).await;
    assert!(details.contains("value=\"Anna\""));
    let (st, _, details) =
        post_form(&e, &format!("/ui/spaces/{space}/objects/{anna}/fields"), "field=nome&value=Anna+Rossi")
            .await;
    assert_eq!(st, StatusCode::OK);
    assert!(details.contains("Anna Rossi"));
    let (_, _, details) =
        post_form(&e, &format!("/ui/spaces/{space}/objects/{anna}/fields"), "field=et%C3%A0&value=34").await;
    assert!(details.contains("età") && details.contains("value=\"34\""));

    // Cambio di tipo: uno proposto, poi uno libero con "Altro…"; il titolo resta.
    let uri = format!("/ui/spaces/{space}/objects/{anna}/type");
    let (st, _, details) = post_form(&e, &uri, "type=luogo&custom_type=").await;
    assert_eq!(st, StatusCode::OK);
    assert!(
        details.contains("<option value=\"luogo\" selected>Luogo</option>") && details.contains("Anna Rossi")
    );
    let (_, _, details) = post_form(&e, &uri, "type=&custom_type=fazione").await;
    assert!(details.contains("<option value=\"fazione\" selected>fazione</option>"));
    let (_, _, tree) = get(&e, &format!("/ui/spaces/{space}/tree")).await;
    assert!(tree.contains("fazione"));
    let (st, _, _) = post_form(&e, &uri, "type=&custom_type=+").await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Relazioni dal pannello dettagli: collega, vedi dal lato del target, togli da lì.
    let mut ids = Vec::new();
    for body in ["type=scena&title=Stazione&parent=", "type=personaggio&title=Bruno&parent="] {
        let (_, headers, _) = post_form(&e, &format!("/ui/spaces/{space}/objects"), body).await;
        let trigger: serde_json::Value = serde_json::from_str(headers["HX-Trigger"].to_str().unwrap()).unwrap();
        ids.push(trigger["cs:open"]["id"].as_str().unwrap().to_owned());
    }
    let (scena, bruno) = (ids[0].clone(), ids[1].clone());
    let link_uri = format!("/ui/spaces/{space}/objects/{scena}/link");
    let (st, _, details) = post_form(&e, &link_uri, &format!("rel=personaggi&side=out&target={bruno}")).await;
    assert_eq!(st, StatusCode::OK);
    assert!(details.contains("data-rel=\"personaggi\" data-side=\"out\"") && details.contains("Bruno"));
    // Anna ora è una "fazione": i Personaggi non la ammettono.
    let (st, _, _) = post_form(&e, &link_uri, &format!("rel=personaggi&side=out&target={anna}")).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (_, _, bruno_details) = get(&e, &format!("/ui/spaces/{space}/objects/{bruno}/details")).await;
    assert!(bruno_details.contains("<h4>Appare in") && bruno_details.contains("Stazione"));
    let (st, _, bruno_details) = post_form(
        &e,
        &format!("/ui/spaces/{space}/objects/{bruno}/unlink"),
        &format!("rel=personaggi&side=in&target={scena}"),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert!(!bruno_details.contains("<h4>Appare in") && bruno_details.contains("+ Appare in"));
    let (st, _, _) = post_form(&e, &link_uri, "rel=personaggi&target=").await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    let (st, _, _) = get(&e, "/static/app.css").await;
    assert_eq!(st, StatusCode::OK);
    let (st, _, _) = get(&e, "/static/nulla.js").await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

/// HTML in titles is escaped and rendered harmless in every page and fragment.
#[tokio::test]
async fn titoli_con_html_vengono_resi_innocui() {
    let e = env();
    let me = Actor::local();
    let core = e.state.core();
    let (space, id) = tokio::task::spawn_blocking(move || {
        let s = core.create_space(&me, "<b>S</b>").unwrap().id;
        let req = NewObject {
            type_key: "appunto".into(),
            parent: None,
            position: None,
            fields: [("titolo".to_string(), json!("<script>alert(1)</script>"))].into_iter().collect(),
            body: None,
            has_body: true,
        };
        (s, core.create_object(&me, s, req).unwrap().object.id)
    })
    .await
    .unwrap();
    for uri in [
        "/".to_owned(),
        format!("/ui/spaces/{space}/tree"),
        format!("/ui/spaces/{space}/objects/{id}/details"),
        format!("/ui/spaces/{space}/search?q=alert"),
    ] {
        let (_, _, html) = get(&e, &uri).await;
        assert!(!html.contains("<script>alert") && !html.contains("<b>S</b>"), "{uri}: {html}");
    }
}

/// Un legame fra segnalibri dal pannello: si crea con `qui`/`altro`, si vede con i
/// segnalibri dei due capi, i segnalibri di un oggetto si elencano dall'API, si toglie con
/// gli stessi campi.
#[tokio::test]
async fn collegare_segnalibri_dal_pannello() {
    use cs_core::Op;
    use cs_model::{Block, Segment};
    let e = env();
    let me = Actor::local();
    let core = e.state.core();
    let (space, a, b) = tokio::task::spawn_blocking(move || {
        let s = core.create_space(&me, "S").unwrap().id;
        let nuovo = |titolo: &str, id: &str, nome: &str| {
            let req = NewObject {
                type_key: "appunto".into(),
                parent: None,
                position: None,
                fields: [("titolo".to_string(), json!(titolo))].into_iter().collect(),
                body: None,
                has_body: true,
            };
            let doc = core.create_object(&me, s, req).unwrap().object.id;
            let v = json!({ "type": cs_model::BOOKMARK_TYPE, "id": id, "titolo": nome, "colore": "viola" });
            let bm = Segment::Other(v.as_object().unwrap().clone());
            let block = Block::paragraph(vec![Segment::text("Qui "), bm, Segment::text(" e oltre.")]);
            core.apply_ops(&me, s, doc, vec![Op::InsertBlock { after: None, block }]).unwrap();
            doc
        };
        let a = nuovo("Alfa", "bm-a", "punto alfa");
        let b = nuovo("Beta", "bm-b", "punto beta");
        (s, a, b)
    })
    .await
    .unwrap();
    let form = format!("rel=cita&side=out&target={a}&qui=bm-b&altro=bm-a");
    let (st, _, html) = post_form(&e, &format!("/ui/spaces/{space}/objects/{b}/link"), &form).await;
    assert_eq!(st, StatusCode::OK, "{html}");
    assert!(html.contains("data-bookmark=\"bm-a\""), "{html}");
    assert!(html.contains("data-bookmark-go=\"bm-b\""), "{html}");
    assert!(html.contains("data-bookmark-link=\"bm-b\""), "{html}");
    assert!(html.contains("punto alfa"), "{html}");

    // Visto da A (legame in entrata): i capi stanno dall'altra parte.
    let (_, _, html_a) = get(&e, &format!("/ui/spaces/{space}/objects/{a}/details")).await;
    assert!(html_a.contains("data-bookmark=\"bm-b\"") && html_a.contains("data-bookmark-go=\"bm-a\""), "{html_a}");

    // Elenco dei segnalibri di un oggetto.
    let (st, _, json_text) = get(&e, &format!("/api/spaces/{space}/objects/{a}/bookmarks")).await;
    assert_eq!(st, StatusCode::OK, "{json_text}");
    assert!(json_text.contains("bm-a"), "{json_text}");

    // Senza gli stessi capi il legame non si toglie; con gli stessi sì.
    let (_, _, html) = post_form(&e, &format!("/ui/spaces/{space}/objects/{b}/unlink"), &format!("rel=cita&side=out&target={a}")).await;
    assert!(html.contains("data-bookmark=\"bm-a\""), "{html}");
    let (st, _, html) = post_form(&e, &format!("/ui/spaces/{space}/objects/{b}/unlink"), &form).await;
    assert_eq!(st, StatusCode::OK, "{html}");
    assert!(!html.contains("data-bookmark=\"bm-a\""), "{html}");

    // Sul lato dell'albero i capi non hanno senso.
    let (st, _, _) = post_form(&e, &format!("/ui/spaces/{space}/objects/{b}/link"), &format!("rel=figli&side=children&target={a}&qui=bm-b")).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    // Un legame rotto (l'altro documento non c'è): sotto il segnalibro non si apre niente.
    let core = e.state.core();
    let manca = tokio::task::spawn_blocking(move || {
        let me = Actor::local();
        let req = NewObject {
            type_key: "appunto".into(),
            parent: None,
            position: None,
            fields: [("titolo".to_string(), json!("Gamma"))].into_iter().collect(),
            body: None,
            has_body: true,
        };
        let c = core.create_object(&me, space, req).unwrap().object.id;
        let op = Op::AddRelation { rel: "cita".into(), target: c, da: Some("bm-b".into()), a: None };
        core.apply_ops(&me, space, b, vec![op]).unwrap();
        core.delete_object(&me, space, c).unwrap();
        c
    })
    .await
    .unwrap();
    let (_, _, html) = get(&e, &format!("/ui/spaces/{space}/objects/{b}/details")).await;
    let elenco = html.split("class=\"bm-links\"").nth(1).expect("i legami sotto il segnalibro");
    let elenco = elenco.split("</ul>").next().unwrap();
    assert!(elenco.contains("class=\"broken\""), "{elenco}");
    assert!(!html.contains(&format!("data-open=\"{manca}\"")), "{html}");
}

/// Il collegamento semplice: senza nome di relazione si crea quello del nucleo; il pannello lo
/// mostra da tutte e due le parti e, in sola lettura (cestino), senza moduli per aggiungere.
#[tokio::test]
async fn collegamento_in_sola_lettura() {
    let e = env();
    let (_, headers, _) = post_form(&e, "/ui/spaces", "name=Il+rifugio").await;
    let space = headers["HX-Redirect"].to_str().unwrap().trim_start_matches("/s/").to_owned();
    let mut ids = Vec::new();
    for body in ["type=scena&title=Stazione&parent=", "type=personaggio&title=Bruno&parent="] {
        let (_, headers, _) = post_form(&e, &format!("/ui/spaces/{space}/objects"), body).await;
        let trigger: serde_json::Value = serde_json::from_str(headers["HX-Trigger"].to_str().unwrap()).unwrap();
        ids.push(trigger["cs:open"]["id"].as_str().unwrap().to_owned());
    }
    let (scena, bruno) = (ids[0].clone(), ids[1].clone());
    // Senza collegamenti non c'è la riga «+ Collegamenti»: lo crea già «+ Relazione» col nome vuoto.
    let (_, _, html) = get(&e, &format!("/ui/spaces/{space}/objects/{scena}/details")).await;
    assert!(!html.contains("rel-section-empty\" data-rel=\"collegamento\"") && html.contains("+ Relazione"), "{html}");
    // Il nome vuoto arriva al nucleo e diventa «collegamento».
    let (st, _, html) = post_form(&e, &format!("/ui/spaces/{space}/objects/{scena}/link"), &format!("rel=&side=out&target={bruno}")).await;
    assert_eq!(st, StatusCode::OK, "{html}");
    assert!(html.contains("data-rel=\"collegamento\"") && html.contains("Bruno") && html.contains("rel-add"), "{html}");
    // Con un collegamento la sezione c'è, e «+ Aggiungi» dice a quale relazione.
    assert!(html.contains("+ Aggiungi a «\u{2068}Collegamenti\u{2069}»") || html.contains("+ Aggiungi a «Collegamenti»"), "{html}");
    let (_, _, html) = get(&e, &format!("/ui/spaces/{space}/objects/{bruno}/details")).await;
    assert!(html.contains("data-rel=\"collegamento\"") && html.contains("Stazione"), "{html}");

    // Nel cestino il pannello è in sola lettura: la voce c'è, i moduli no.
    let core = e.state.core();
    let (trash, scena_id) = tokio::task::spawn_blocking({
        let (space, scena) = (space.parse().unwrap(), scena.parse().unwrap());
        move || {
            let me = Actor::local();
            core.trash_object(&me, space, scena).unwrap();
            (core.trash(&me).unwrap().id, scena)
        }
    })
    .await
    .unwrap();
    let (st, _, html) = get(&e, &format!("/ui/spaces/{trash}/objects/{scena_id}/details")).await;
    assert_eq!(st, StatusCode::OK, "{html}");
    assert!(html.contains("data-rel=\"collegamento\"") && html.contains("Bruno"), "{html}");
    assert!(!html.contains("rel-add") && !html.contains("rel-section-empty") && !html.contains("rel-remove"), "{html}");
}
