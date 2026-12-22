use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use cs_core::{AllowAll, Core};
use cs_web::{router, AppState, AuthConfig, ExportConfig};
use futures_util::StreamExt;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

const TOKEN: &str = "segreto";

/// A test environment: a temporary data directory and the [`AppState`] built on top of it,
/// shared by the helper functions ([`env`], [`call`], [`raw`], [`download`]).
///
/// The state embeds the in-memory core, the auth configuration and the export configuration,
/// so every test runs in isolation; dropping the `Env` removes the temp directory.
struct Env {
    /// The temporary directory backing the app's data; kept alive for the whole test so that
    /// files are not cleaned up under a running test.
    _dir: tempfile::TempDir,
    /// The app state served to the router: core, auth config and export config.
    state: AppState,
}

/// Builds a test environment: a fresh temporary data directory, an in-memory [`Core`] opened
/// with [`AllowAll`] (no permission checks) and the [`AppState`] holding them together with an
/// export directory under the temp dir and an auth config that accepts the `segreto` token
/// from the local origins on port `4321`.
///
/// Returns the [`Env`]; its temporary directory is dropped when the test ends.
fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path(), Box::new(AllowAll)).unwrap();
    let export = Arc::new(ExportConfig::new(dir.path().join("modelli"), false));
    let auth = AuthConfig { token: Some(TOKEN.into()), allowed_origins: AuthConfig::local_origins(4321) };
    Env { _dir: dir, state: AppState::new(core, Arc::new(auth), export) }
}

/// Sends an authorized JSON request to the app's router and returns the status code and the
/// parsed JSON body.
///
/// * `method` — the HTTP method (`GET`, `POST`, `DELETE`, ...).
/// * `uri` — the request path, query string included.
/// * `body` — the JSON payload: `Some` also sets `Content-Type: application/json`, `None`
///   sends an empty body.
///
/// The `Authorization: Bearer segreto` header is always added. The response body is parsed as
/// JSON, or returned as `Value::Null` when empty or unparsable. Panics if the request cannot
/// be built or the router returns an error.
async fn call(env: &Env, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut req =
        Request::builder().method(method).uri(uri).header(header::AUTHORIZATION, format!("Bearer {TOKEN}"));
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
    let json =
        if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap_or(Value::Null) };
    (status, json)
}

/// Requests without a token are refused with `401`; with the token but a foreign `Origin`
/// they are refused with `403`; with the token in a cookie from a known local origin they
/// succeed, since the token can also arrive in the `cs_token` cookie.
#[tokio::test]
async fn senza_token_o_da_origine_estranea_rifiutato() {
    let e = env();
    let resp = router(e.state.clone())
        .oneshot(Request::get("/api/spaces").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    let resp = router(e.state.clone())
        .oneshot(
            Request::get("/api/spaces")
                .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
                .header(header::ORIGIN, "https://sito-qualsiasi.example")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    let resp = router(e.state.clone())
        .oneshot(
            Request::get("/api/me")
                .header(header::COOKIE, format!("cs_token={TOKEN}"))
                .header(header::ORIGIN, "http://127.0.0.1:4321")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

/// The first visit with the token in the query string sets the session cookie: the page is
/// served with `200` and a `cs_token=segreto;` cookie marked `HttpOnly`.
#[tokio::test]
async fn primo_accesso_imposta_il_cookie() {
    let e = env();
    let resp = router(e.state.clone())
        .oneshot(Request::get(format!("/?token={TOKEN}")).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let cookie = resp.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap();
    assert!(cookie.starts_with("cs_token=segreto;") && cookie.contains("HttpOnly"));
}

/// A full round trip: creating a space and objects, inserting a block with a reference to
/// another object, backlinks and search, editing from the same base (the second edit is a
/// `409` conflict carrying the current text), moving in the tree, deleting, and the error
/// statuses returned by missing objects and blank search queries.
#[tokio::test]
async fn percorso_completo() {
    let e = env();
    let (st, space) = call(&e, "POST", "/api/spaces", Some(json!({"name": "Il rifugio"}))).await;
    assert_eq!(st, StatusCode::CREATED);
    let s = space["id"].as_str().unwrap().to_owned();

    let (st, anna) = call(
        &e,
        "POST",
        &format!("/api/spaces/{s}/objects"),
        Some(json!({"type": "personaggio", "fields": {"nome": "Anna"}})),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let anna_id = anna["object"]["id"].as_str().unwrap().to_owned();

    let (_, scena) = call(
        &e,
        "POST",
        &format!("/api/spaces/{s}/objects"),
        Some(json!({"type": "scena", "fields": {"titolo": "L'arrivo"}})),
    )
    .await;
    let scena_id = scena["object"]["id"].as_str().unwrap().to_owned();

    // Inserimento di un paragrafo con un riferimento ad Anna.
    let block_id = cs_model::new_id().to_string();
    let ops = json!({"object": scena_id, "ops": [{"op": "insert_block", "block": {
        "id": block_id, "type": "paragraph",
        "content": [{"text": "Quando "}, {"ref": anna_id, "anchor": "Anna"}, {"text": " entrò"}]
    }}]});
    let (st, view) = call(&e, "POST", &format!("/api/spaces/{s}/ops"), Some(ops)).await;
    assert_eq!(st, StatusCode::OK, "{view}");
    let base = view["hashes"][&block_id].as_str().unwrap().to_owned();

    let (_, back) = call(&e, "GET", &format!("/api/spaces/{s}/objects/{anna_id}/backlinks"), None).await;
    assert_eq!(back["mentions"][0]["src_title"], "L'arrivo");

    let (_, hits) = call(&e, "GET", &format!("/api/spaces/{s}/search?q=entro"), None).await;
    assert_eq!(hits[0]["object"], scena_id.as_str());

    // Due modifiche dalla stessa base: la seconda è in conflitto.
    let update = |text: &str| {
        json!({"object": scena_id, "ops": [{"op": "update_block", "id": block_id, "base": base,
            "block": {"id": block_id, "type": "paragraph", "content": [{"text": text}]}}]})
    };
    let (st, _) = call(&e, "POST", &format!("/api/spaces/{s}/ops"), Some(update("prima"))).await;
    assert_eq!(st, StatusCode::OK);
    let (st, conflict) = call(&e, "POST", &format!("/api/spaces/{s}/ops"), Some(update("seconda"))).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(conflict["error"], "conflict");
    assert_eq!(conflict["conflicts"][0]["current"]["content"][0]["text"], "prima");

    // Albero: la scena va sotto Anna (solo per provare lo spostamento).
    let (st, _) = call(
        &e,
        "POST",
        &format!("/api/spaces/{s}/objects/{scena_id}/move"),
        Some(json!({"parent": anna_id})),
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (_, kids) = call(&e, "GET", &format!("/api/spaces/{s}/tree?parent={anna_id}"), None).await;
    assert_eq!(kids[0]["title"], "L'arrivo");

    let (st, _) = call(&e, "DELETE", &format!("/api/spaces/{s}/objects/{scena_id}"), None).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, err) = call(&e, "GET", &format!("/api/spaces/{s}/objects/{scena_id}"), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(err["error"], "not_found");

    let (st, _) = call(&e, "GET", &format!("/api/spaces/{s}/search?q=%20"), None).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
}

/// A connected websocket receives the events of the server: right after a space is created on
/// a blocking task, the socket delivers a `space_created` event within the timeout.
#[tokio::test]
async fn websocket_riceve_gli_eventi() {
    let e = env();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = router(e.state.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let url = format!("ws://{addr}/api/ws?token={TOKEN}");
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    // Lascia al server il tempo di iscriversi agli eventi.
    tokio::time::sleep(Duration::from_millis(100)).await;

    let core = e.state.core();
    tokio::task::spawn_blocking(move || core.create_space(&cs_core::Actor::local(), "Nuovo").unwrap())
        .await
        .unwrap();

    let msg = tokio::time::timeout(Duration::from_secs(5), ws.next()).await.unwrap().unwrap().unwrap();
    let ev: Value = serde_json::from_str(msg.to_text().unwrap()).unwrap();
    assert_eq!(ev["event"], "space_created");
}

/// A leftover cookie from a previous launch does not block a fresh token in the link: the new
/// token in the query wins and is set again on the response.
#[tokio::test]
async fn cookie_di_un_avvio_precedente_non_blocca_il_link_nuovo() {
    let e = env();
    let resp = router(e.state.clone())
        .oneshot(
            Request::get(format!("/?token={TOKEN}"))
                .header(header::COOKIE, "cs_token=token-del-lancio-precedente")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let cookie = resp.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap();
    assert!(cookie.starts_with(&format!("cs_token={TOKEN};")));
}

/// Downloads a URI with an `Authorization: Bearer` header and returns the status code, the
/// `Content-Disposition` header value (empty when absent) and the body as a `String`.
///
/// Used by the export tests to read the produced file the way a browser would. Panics on an
/// invalid request, a non-UTF-8 body or a router error.
async fn download(env: &Env, uri: &str) -> (StatusCode, String, String) {
    let req = Request::get(uri)
        .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
        .body(Body::empty())
        .unwrap();
    let resp = router(env.state.clone()).oneshot(req).await.unwrap();
    let status = resp.status();
    let disposition = resp
        .headers()
        .get(header::CONTENT_DISPOSITION)
        .map(|v| v.to_str().unwrap().to_owned())
        .unwrap_or_default();
    let body = String::from_utf8(resp.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    (status, disposition, body)
}

/// Markdown export of a single note and of a whole project: the `scope` (whole tree or just
/// the object), YAML metadata with `metadata=1`, the table of contents with `toc=0`, the
/// DOCX/EPUB/HTML zip formats with their content types and magic bytes, `format=doc` refused,
/// and the descendant-type counts used by the «titles to print» boxes.
#[tokio::test]
async fn esportazione_markdown_di_una_nota_e_di_un_progetto() {
    let e = env();
    let (_, sp) = call(&e, "POST", "/api/spaces", Some(json!({"name": "Romanzi"}))).await;
    let s = sp["id"].as_str().unwrap().to_owned();
    let new = |ty: &str, title: &str, parent: Option<&str>, text: &str| {
        json!({"type": ty, "parent": parent, "fields": {"titolo": title},
               "body": [{"id": "0190c8a0-0000-7000-8000-000000000001", "type": "paragraph", "content": [{"text": text}]}]})
    };
    let (st, libro) =
        call(&e, "POST", &format!("/api/spaces/{s}/objects"), Some(new("libro", "Neve", None, "Dedica.")))
            .await;
    assert_eq!(st, StatusCode::CREATED, "{libro}");
    let libro = libro["object"]["id"].as_str().unwrap().to_owned();
    let (_, cap) = call(
        &e,
        "POST",
        &format!("/api/spaces/{s}/objects"),
        Some(new("capitolo", "Il ritorno", Some(&libro), "Neve.")),
    )
    .await;
    let cap = cap["object"]["id"].as_str().unwrap().to_owned();
    call(&e, "POST", &format!("/api/spaces/{s}/objects"), Some(new("scena", "Uno", Some(&cap), "Treno.")))
        .await;
    call(&e, "POST", &format!("/api/spaces/{s}/objects"), Some(new("scena", "Due", Some(&cap), "Casa.")))
        .await;

    let base = format!("/api/spaces/{s}/objects/{libro}/export");
    let (st, disp, md) = download(&e, &format!("{base}?format=md")).await;
    assert_eq!(st, StatusCode::OK);
    assert!(disp.contains("filename=\"Neve.md\""));
    assert_eq!(md, "# Neve\n\nDedica.\n\n## Il ritorno\n\nNeve.\n\nTreno.\n\n* * *\n\nCasa.\n");

    let (_, _, md) = download(&e, &format!("{base}?scope=single")).await;
    assert_eq!(md, "# Neve\n\nDedica.\n");
    let (_, _, md) = download(&e, &format!("{base}?metadata=1&untitled=&toc=0")).await;
    assert!(
        md.starts_with(
            "---\ntitle: \"Neve\"\ntype: \"libro\"\n---\n\nDedica.\n\n# Il ritorno\n\nNeve.\n\n## Uno\n"
        ),
        "{md}"
    );

    let (st, _, _) = download(&e, &format!("{base}?format=doc")).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // DOCX ed EPUB: archivi zip, con il tipo e il nome giusti; HTML come testo.
    for (fmt, mime, magic) in [
        ("docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document", &b"PK\x03\x04"[..]),
        ("odt", "application/vnd.oasis.opendocument.text", &b"PK\x03\x04"[..]),
        ("epub", "application/epub+zip", &b"PK\x03\x04"[..]),
        ("html", "text/html; charset=utf-8", &b"<!DOCTYPE html>"[..]),
    ] {
        let req = Request::get(format!("{base}?format={fmt}"))
            .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
            .body(Body::empty())
            .unwrap();
        let resp = router(e.state.clone()).oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "{fmt}");
        assert_eq!(resp.headers()[header::CONTENT_TYPE], mime);
        assert!(resp.headers()[header::CONTENT_DISPOSITION].to_str().unwrap().contains(&format!("Neve.{fmt}")));
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        assert!(bytes.starts_with(magic), "{fmt}");
    }

    // Tipi dei discendenti, per le caselle "Titoli da stampare".
    let (st, types) = call(&e, "GET", &format!("{base}/types"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        types,
        json!([{"type": "capitolo", "label": "Capitolo", "count": 1}, {"type": "scena", "label": "Scena", "count": 2}])
    );
    // Titoli dei capitoli nascosti anche loro: tra capitolo e scena nessun titolo, scene separate.
    let (_, _, md) = download(&e, &format!("{base}?untitled=capitolo,scena")).await;
    assert_eq!(md, "# Neve\n\nDedica.\n\nNeve.\n\nTreno.\n\n* * *\n\nCasa.\n");
}

/// Typst and PDF export with the shipped templates: the template list from the seeded and
/// user-added files, generated Typst and PDF bytes, a template that fails to compile (the
/// error names the line), and rejection of unknown or path-traversing template names.
#[tokio::test]
async fn esportazione_typst_e_pdf_con_i_modelli() {
    let e = env();
    let dir = e.state.export().templates_dir.clone();
    cs_export::template::seed(&dir).unwrap();
    // Un modello aggiunto dall'utente compare nell'elenco; uno rotto dà un errore leggibile.
    std::fs::write(dir.join("rotto.typ"), "// nome: Rotto\n#let documento(body) = body\n").unwrap();
    let (st, list) = call(&e, "GET", "/api/export/templates", None).await;
    assert_eq!(st, StatusCode::OK);
    let keys: Vec<&str> = list.as_array().unwrap().iter().map(|t| t["key"].as_str().unwrap()).collect();
    for k in ["romanzo-a5", "tascabile", "trade-6x9", "manoscritto-a4", "rotto"] {
        assert!(keys.contains(&k), "{keys:?}");
    }
    assert_eq!(list[0]["name"], "Manoscritto A4 (per editori)");

    let (_, sp) = call(&e, "POST", "/api/spaces", Some(json!({"name": "Romanzi"}))).await;
    let s = sp["id"].as_str().unwrap().to_owned();
    let (_, libro) = call(
        &e,
        "POST",
        &format!("/api/spaces/{s}/objects"),
        Some(json!({"type": "libro", "fields": {"titolo": "Neve", "autore": "F. L."}})),
    )
    .await;
    let libro = libro["object"]["id"].as_str().unwrap().to_owned();
    call(
        &e,
        "POST",
        &format!("/api/spaces/{s}/objects"),
        Some(json!({"type": "capitolo", "parent": libro, "fields": {"titolo": "Il ritorno"}})),
    )
    .await;
    let base = format!("/api/spaces/{s}/objects/{libro}/export");

    let (st, disp, typ) = download(&e, &format!("{base}?format=typ&template=tascabile")).await;
    assert_eq!(st, StatusCode::OK);
    assert!(disp.contains("filename=\"Neve.typ\""));
    assert!(typ.starts_with("// nome: Tascabile"), "il modello sta in testa");
    assert!(
        typ.contains("#show: documento.with(\n  titolo: \"Neve\",")
            && typ.contains("\"autore\": \"F. L.\"")
            && typ.contains("\n= Il ritorno\n")
    );

    let req = Request::get(format!("{base}?format=pdf&template=manoscritto-a4"))
        .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
        .body(Body::empty())
        .unwrap();
    let resp = router(e.state.clone()).oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()[header::CONTENT_TYPE], "application/pdf");
    let pdf = resp.into_body().collect().await.unwrap().to_bytes();
    assert!(pdf.starts_with(b"%PDF"));

    let (st, err) = call(&e, "GET", &format!("{base}?format=pdf&template=rotto"), None).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(err["message"].as_str().unwrap().contains("il modello «Rotto» deve definire documento"), "{err}");
    std::fs::write(dir.join("rotto.typ"), "// nome: Rotto\n#let cambio-scena() = []\n#let documento(titolo: \"\", tipo: \"\", metadati: (:), body) = { set page(paper: \"a99\"); body }\n").unwrap();
    let (_, err) = call(&e, "GET", &format!("{base}?format=pdf&template=rotto"), None).await;
    assert!(err["message"].as_str().unwrap().contains("nel modello «Rotto», riga 3:"), "{err}");
    let (st, _) = call(&e, "GET", &format!("{base}?format=pdf&template=..%2Fsegreto"), None).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) = call(&e, "GET", &format!("{base}?format=pdf&template=inesistente"), None).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
}

/// F8: una cartella annidata oltre il limite si rifiuta con un errore, senza costruire l'albero.
#[tokio::test]
async fn importazione_di_cartelle_troppo_annidate_rifiutata() {
    let e = env();
    let path = format!("{}nota.md", "a/".repeat(cs_model::PROFONDITA_MASSIMA));
    let (st, a) = call(&e, "POST", "/api/import", Some(json!({"files": [{"path": path, "text": "Testo\n"}]}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{a}");
}

/// Importing a folder of Markdown files into a new or an existing space: the import plan
/// previews the tree and the report and is used once, and a second import can go into the
/// existing space wrapped in a project folder, applying exclusions and dropped fields.
#[tokio::test]
async fn importazione_di_una_cartella_markdown() {
    let e = env();
    let files = json!({"files": [
        {"path": "testi/Best of.md", "text": "---\ntitle: Best of\ndate: 2026-10-15\nautore: Franz\n---\n\n# Best of\n"},
        {"path": "testi/Best of/2 Clima.md", "text": "# Clima\n\nSi chinò.\n"},
        {"path": "testi/Best of/10 Inverno.md", "text": "Neve e [[Clima]].\n"},
        {"path": "testi/AGENTS.md", "text": "da non importare"},
        {"path": "testi/Pictures/a.png", "text": ""}
    ]});
    let (st, a) = call(&e, "POST", "/api/import", Some(files.clone())).await;
    assert_eq!(st, StatusCode::OK, "{a}");
    assert_eq!(a["root"]["title"], "testi");
    assert_eq!(a["total"], 4);
    assert_eq!(a["report"]["skipped_count"], 1);
    assert_eq!(a["report"]["fields"], json!({"autore": 1, "date": 1}));
    let titles: Vec<&str> =
        a["root"]["children"].as_array().unwrap().iter().map(|n| n["title"].as_str().unwrap()).collect();
    assert_eq!(titles, vec!["AGENTS", "Best of"]);
    let id = a["id"].as_str().unwrap().to_owned();

    // Un'importazione che non riesce (un campo nuovo su un tipo che non c'è) non lascia lo spazio
    // che aveva creato, e l'anteprima resta.
    let (_, before) = call(&e, "GET", "/api/spaces", None).await;
    let (st, v) = call(&e, "POST", &format!("/api/import/{id}"), Some(json!({
        "target": "new_space", "name": "Non riuscito", "folder_type": "libro", "file_type": "inesistente",
        "field_map": { "date": "+" }
    }))).await;
    assert!(!st.is_success(), "{v}");
    assert_eq!(call(&e, "GET", "/api/spaces", None).await.1, before);

    // Spazio nuovo, senza AGENTS, con i file come capitoli.
    let (st, done) = call(&e, "POST", &format!("/api/import/{id}"), Some(json!({
        "target": "new_space", "name": "Testi", "folder_type": "libro", "file_type": "capitolo", "exclude": ["AGENTS.md"],
        "drop_fields": ["date"]
    }))).await;
    assert_eq!(st, StatusCode::OK, "{done}");
    assert_eq!(done["created"], 3);
    let s = done["space"].as_str().unwrap().to_owned();
    let (_, roots) = call(&e, "GET", &format!("/api/spaces/{s}/tree"), None).await;
    assert_eq!(roots[0]["title"], "Best of");
    assert_eq!(roots[0]["type"], "libro");
    let best = roots[0]["id"].as_str().unwrap().to_owned();
    let (_, obj) = call(&e, "GET", &format!("/api/spaces/{s}/objects/{best}"), None).await;
    assert_eq!(obj["object"]["fields"], json!({"autore": "Franz", "titolo": "Best of"}));
    let (_, kids) = call(&e, "GET", &format!("/api/spaces/{s}/tree?parent={best}"), None).await;
    let kids: Vec<(&str, &str)> = kids
        .as_array()
        .unwrap()
        .iter()
        .map(|k| (k["title"].as_str().unwrap(), k["type"].as_str().unwrap()))
        .collect();
    assert_eq!(kids, vec![("Clima", "capitolo"), ("10 Inverno", "capitolo")]);
    // Il piano è stato usato: una seconda conferma non trova niente.
    let (st, _) =
        call(&e, "POST", &format!("/api/import/{id}"), Some(json!({"target": "new_space", "name": "X"})))
            .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // Di nuovo, dentro lo spazio esistente con un oggetto per la cartella.
    let (_, a) = call(&e, "POST", "/api/import", Some(files)).await;
    let id = a["id"].as_str().unwrap().to_owned();
    let (st, done) = call(
        &e,
        "POST",
        &format!("/api/import/{id}"),
        Some(json!({
            "target": "existing", "space": s, "wrap": true
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{done}");
    assert_eq!(done["created"], 5);
    let (_, roots) = call(&e, "GET", &format!("/api/spaces/{s}/tree"), None).await;
    let titles: Vec<&str> = roots.as_array().unwrap().iter().map(|n| n["title"].as_str().unwrap()).collect();
    assert_eq!(titles, vec!["Best of", "testi"]);
    assert_eq!(roots[1]["type"], "progetto");
}

/// Renaming an object, moving it to the trash and restoring or emptying it: the trash entry
/// counts the deleted objects and shows its space of origin, restoring brings the space back,
/// and deleting or emptying removes the objects for good (restoring afterwards is a `404`).
#[tokio::test]
async fn rinomina_e_cestino() {
    let e = env();
    let (_, sp) = call(&e, "POST", "/api/spaces", Some(json!({"name": "Romanzi"}))).await;
    let s = sp["id"].as_str().unwrap().to_owned();
    let (_, libro) = call(
        &e,
        "POST",
        &format!("/api/spaces/{s}/objects"),
        Some(json!({"type": "libro", "fields": {"titolo": "Neve"}})),
    )
    .await;
    let libro = libro["object"]["id"].as_str().unwrap().to_owned();
    call(
        &e,
        "POST",
        &format!("/api/spaces/{s}/objects"),
        Some(json!({"type": "capitolo", "parent": libro, "fields": {"titolo": "Uno"}})),
    )
    .await;

    let (st, v) = call(
        &e,
        "POST",
        &format!("/api/spaces/{s}/objects/{libro}/rename"),
        Some(json!({"title": "Neve fresca"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["object"]["fields"]["titolo"], "Neve fresca");

    let (st, entry) = call(&e, "POST", &format!("/api/spaces/{s}/objects/{libro}/trash"), None).await;
    assert_eq!(st, StatusCode::OK, "{entry}");
    assert_eq!(entry["count"], 2);
    let (_, trash) = call(&e, "GET", "/api/trash", None).await;
    assert_eq!(trash["kind"], "trash");
    assert_eq!(trash["trash"][0]["from_space_name"], "Romanzi");
    let t = trash["id"].as_str().unwrap().to_owned();
    let (_, roots) = call(&e, "GET", &format!("/api/spaces/{t}/tree"), None).await;
    assert_eq!(roots[0]["title"], "Neve fresca");
    // Il cestino è in fondo all'elenco degli spazi.
    let (_, spaces) = call(&e, "GET", "/api/spaces", None).await;
    assert_eq!(spaces.as_array().unwrap().last().unwrap()["id"], t);

    let (st, r) = call(&e, "POST", &format!("/api/trash/{libro}/restore"), None).await;
    assert_eq!((st, r["space"].as_str().unwrap()), (StatusCode::OK, s.as_str()));
    let (_, roots) = call(&e, "GET", &format!("/api/spaces/{s}/tree"), None).await;
    assert_eq!(roots[0]["title"], "Neve fresca");

    call(&e, "POST", &format!("/api/spaces/{s}/objects/{libro}/trash"), None).await;
    let (st, p) = call(&e, "DELETE", &format!("/api/trash/{libro}"), None).await;
    assert_eq!((st, p["deleted"].as_u64()), (StatusCode::OK, Some(2)));
    let (st, p) = call(&e, "POST", "/api/trash/empty", None).await;
    assert_eq!((st, p["deleted"].as_u64()), (StatusCode::OK, Some(0)));
    let (st, _) = call(&e, "POST", &format!("/api/trash/{libro}/restore"), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

/// Object and space paths are exposed through the API (an existing on-disk file for objects,
/// a directory for spaces, `404` for unknown objects); the `reveal` endpoint that opens the
/// folder on the computer is refused on a non-local server with `not_local`.
#[tokio::test]
async fn percorso_del_file_e_mostra_nella_cartella() {
    let e = env();
    let (_, sp) = call(&e, "POST", "/api/spaces", Some(json!({"name": "Romanzi"}))).await;
    let s = sp["id"].as_str().unwrap().to_owned();
    let (_, o) =
        call(&e, "POST", &format!("/api/spaces/{s}/objects"), Some(json!({"type": "appunto", "fields": {"titolo": "Neve"}})))
            .await;
    let id = o["object"]["id"].as_str().unwrap().to_owned();

    let (st, v) = call(&e, "GET", &format!("/api/spaces/{s}/objects/{id}/path"), None).await;
    assert_eq!(st, StatusCode::OK);
    let path = std::path::PathBuf::from(v["path"].as_str().unwrap());
    assert!(path.is_absolute() && path.is_file(), "{path:?}");
    assert!(path.ends_with(format!("spaces/{s}/objects/{id}.json")));

    let (st, v) = call(&e, "GET", &format!("/api/spaces/{s}/path"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(std::path::Path::new(v["path"].as_str().unwrap()).is_dir());

    let altro = "01a1a878-db5d-74f1-b1e9-4e8b9b24ee9f";
    let (st, _) = call(&e, "GET", &format!("/api/spaces/{s}/objects/{altro}/path"), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // Su un server non locale non si apre nulla.
    let (st, v) = call(&e, "POST", &format!("/api/spaces/{s}/objects/{id}/reveal"), None).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert_eq!(v["error"], "not_local");
}

/// The comments API: creating a comment anchored to a block (with range and quote), replying
/// in the thread, listing by object and by block, changing the status (invalid values are
/// `400`), keeping comments out of search, and deleting a comment together with its replies.
#[tokio::test]
async fn commenti_api() {
    let e = env();
    let (_, sp) = call(&e, "POST", "/api/spaces", Some(json!({"name": "Il rifugio"}))).await;
    let s = sp["id"].as_str().unwrap().to_owned();

    let (_, scena) = call(
        &e,
        "POST",
        &format!("/api/spaces/{s}/objects"),
        Some(json!({"type": "scena", "fields": {"titolo": "L'arrivo"}})),
    )
    .await;
    let scena_id = scena["object"]["id"].as_str().unwrap().to_owned();

    let block_id = cs_model::new_id().to_string();
    let ops = json!({"object": scena_id, "ops": [{"op": "insert_block", "block": {
        "id": block_id, "type": "paragraph", "content": [{"text": "Quando Anna entrò, il fuoco era spento."}]
    }}]});
    let (st, _) = call(&e, "POST", &format!("/api/spaces/{s}/ops"), Some(ops)).await;
    assert_eq!(st, StatusCode::OK);

    // Un commento ancorato al blocco, con intervallo e citazione.
    let (st, c) = call(
        &e,
        "POST",
        &format!("/api/spaces/{s}/comments"),
        Some(json!({
            "blocco": block_id, "da": 7, "a": 11, "citazione": "Anna",
            "body": [{"id": cs_model::new_id(), "type": "paragraph", "content": [{"text": "Controlla il tempo verbale."}]}]
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{c}");
    let cid = c["object"]["id"].as_str().unwrap().to_owned();
    assert_eq!(c["object"]["type"], "commento");
    assert_eq!(c["object"]["fields"]["blocco"], block_id.as_str());
    assert_eq!(c["object"]["fields"]["stato"], "aperto");

    // Risposta nel thread.
    let (st, r) = call(
        &e,
        "POST",
        &format!("/api/spaces/{s}/comments"),
        Some(json!({
            "blocco": block_id, "in_risposta_a": cid,
            "body": [{"id": cs_model::new_id(), "type": "paragraph", "content": [{"text": "Sono d'accordo."}]}]
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{r}");
    let rid = r["object"]["id"].as_str().unwrap().to_owned();

    // Vista per oggetto e per blocco.
    let (st, list) = call(&e, "GET", &format!("/api/spaces/{s}/objects/{scena_id}/comments"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(list.as_array().unwrap().len(), 2);
    assert_eq!(list[0]["id"], cid.as_str());
    assert_eq!(list[0]["testo"], "Controlla il tempo verbale.");
    assert_eq!(list[1]["parent"], cid.as_str());
    let (st, list) = call(&e, "GET", &format!("/api/spaces/{s}/blocks/{block_id}/comments"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(list.as_array().unwrap().len(), 2);

    // I commenti non sono nella ricerca (l'elenco per tipo è coperto dai test di core).
    let (_, hits) = call(&e, "GET", &format!("/api/spaces/{s}/search?q=tempo"), None).await;
    assert!(hits.as_array().unwrap().iter().all(|h| h["object"] != cid.as_str()));

    // Stato: risolto, poi di nuovo aperto; valore non valido → 400.
    let (st, v) = call(
        &e,
        "POST",
        &format!("/api/spaces/{s}/comments/{cid}/status"),
        Some(json!({"stato": "risolto"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["object"]["fields"]["stato"], "risolto");
    let (st, v) = call(
        &e,
        "POST",
        &format!("/api/spaces/{s}/comments/{cid}/status"),
        Some(json!({"stato": "boh"})),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(v["error"], "invalid");

    // Blocco inesistente → 404; intervallo assurdo → 400.
    let (st, _) = call(
        &e,
        "POST",
        &format!("/api/spaces/{s}/comments"),
        Some(json!({"blocco": cs_model::new_id(), "body": []})),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = call(
        &e,
        "POST",
        &format!("/api/spaces/{s}/comments"),
        Some(json!({"blocco": block_id, "da": 9, "a": 2, "body": []})),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Elimina il commento: via anche la risposta, e sparisce dalle viste.
    let (st, _) = call(&e, "DELETE", &format!("/api/spaces/{s}/comments/{cid}"), None).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, list) = call(&e, "GET", &format!("/api/spaces/{s}/objects/{scena_id}/comments"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(list.as_array().unwrap().is_empty());
    let (st, _) = call(&e, "DELETE", &format!("/api/spaces/{s}/comments/{cid}"), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = call(&e, "GET", &format!("/api/spaces/{s}/objects/{rid}"), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

/// Switching between workspace folders: opening (rejecting relative paths and non-directories,
/// creating new ones with `create`, confirming non-empty ones with `force`), listing the
/// remembered folders and forgetting them. Without a folder the space APIs answer
/// `no_workspace` while the workspace API itself still works.
#[tokio::test]
async fn cartelle_di_lavoro() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("conf").join("config.toml");
    let auth = AuthConfig { token: Some(TOKEN.into()), allowed_origins: AuthConfig::local_origins(4321) };
    let state = AppState::with_workspace(None, Arc::new(auth), Some(Arc::new(cs_web::Folders::new(config.clone()))), true);
    let e = Env { _dir: tempfile::tempdir().unwrap(), state };

    // Senza cartella: le API si fermano, la scelta della cartella no.
    let (st, v) = call(&e, "GET", "/api/spaces", None).await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(v["error"], "no_workspace");
    let (st, v) = call(&e, "GET", "/api/workspace", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["current"], Value::Null);
    assert_eq!(v["fixed"], false);

    // Percorso relativo, cartella che non esiste senza `create`, file al posto di una cartella.
    let (st, _) = call(&e, "POST", "/api/workspace/open", Some(json!({"path": "relativa"}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let a = dir.path().join("A");
    let (st, _) = call(&e, "POST", "/api/workspace/open", Some(json!({"path": a}))).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    std::fs::write(dir.path().join("file"), "x").unwrap();
    let (st, v) = call(&e, "POST", "/api/workspace/open", Some(json!({"path": dir.path().join("file")}))).await;
    assert_eq!((st, v["error"].as_str()), (StatusCode::BAD_REQUEST, Some("not_a_directory")));

    // Cartella nuova: creata, aperta, ricordata.
    let (st, _) = call(&e, "POST", "/api/workspace/open", Some(json!({"path": a, "create": true}))).await;
    assert_eq!(st, StatusCode::OK);
    assert!(a.join("spaces").is_dir());
    call(&e, "POST", "/api/spaces", Some(json!({"name": "In A"}))).await;
    let names = |v: &Value| v.as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    let (_, v) = call(&e, "GET", "/api/spaces", None).await;
    assert!(names(&v).contains(&"In A".to_owned()));

    // Una cartella con altri file: serve la conferma.
    let b = dir.path().join("B");
    std::fs::create_dir(&b).unwrap();
    std::fs::write(b.join("appunti.txt"), "x").unwrap();
    let (st, v) = call(&e, "POST", "/api/workspace/open", Some(json!({"path": b}))).await;
    assert_eq!((st, v["error"].as_str()), (StatusCode::CONFLICT, Some("not_empty")));
    let (st, _) = call(&e, "POST", "/api/workspace/open", Some(json!({"path": b, "force": true}))).await;
    assert_eq!(st, StatusCode::OK);
    let (_, v) = call(&e, "GET", "/api/spaces", None).await;
    assert!(!names(&v).contains(&"In A".to_owned()), "ogni cartella ha i suoi spazi");

    // L'elenco: B aperta, A ricordata; A si toglie, B no (è aperta).
    let (_, v) = call(&e, "GET", "/api/workspace", None).await;
    let list: Vec<(String, bool)> = v["folders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["name"].as_str().unwrap().to_owned(), f["current"].as_bool().unwrap()))
        .collect();
    assert_eq!(list, vec![("B".to_owned(), true), ("A".to_owned(), false)]);
    let b_real = b.canonicalize().unwrap();
    let (st, _) = call(&e, "POST", "/api/workspace/forget", Some(json!({"path": b_real}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) = call(&e, "POST", "/api/workspace/forget", Some(json!({"path": a.canonicalize().unwrap()}))).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let cfg = cs_web::config::Config::load(&config).unwrap();
    assert_eq!(cfg.current, Some(b_real.clone()));
    assert_eq!(cfg.folders.len(), 1);

    // Le sottocartelle, per sfogliare.
    let (st, v) = call(&e, "GET", &format!("/api/fs/dirs?path={}", dir.path().display()), None).await;
    assert_eq!(st, StatusCode::OK);
    let dirs: Vec<&str> = v["dirs"].as_array().unwrap().iter().map(|d| d.as_str().unwrap()).collect();
    assert_eq!(dirs, ["A", "B", "conf"]);
}

/// With a fixed workspace folder (as in the app), opening another folder is refused with
/// `fixed_folder`, and on a non-local server the filesystem browsing endpoint is `403`.
#[tokio::test]
async fn cartella_fissa_con_data() {
    let e = env();
    let (_, v) = call(&e, "GET", "/api/workspace", None).await;
    assert_eq!(v["fixed"], true);
    let (st, v) = call(&e, "POST", "/api/workspace/open", Some(json!({"path": "/tmp", "create": true}))).await;
    assert_eq!((st, v["error"].as_str()), (StatusCode::CONFLICT, Some("fixed_folder")));
    // Con un server non locale non si sfogliano le cartelle.
    let (st, _) = call(&e, "GET", "/api/fs/dirs", None).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
}

/// The version endpoint returns the app name and the build version; the shutdown endpoint
/// answers `202` right away and then wakes the tasks waiting on the shutdown signal.
#[tokio::test]
async fn versione_e_spegnimento() {
    let e = env();
    let (st, v) = call(&e, "GET", "/api/version", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["app"], "scrivistorie");
    assert!(v["build"].as_str().unwrap().starts_with(env!("CARGO_PKG_VERSION")));
    // Lo spegnimento risponde subito e poi avvisa chi aspetta il segnale.
    let signal = std::sync::Arc::clone(&e.state.shutdown);
    let waiting = tokio::spawn(async move { signal.notified().await });
    let (st, _) = call(&e, "POST", "/api/shutdown", None).await;
    assert_eq!(st, StatusCode::ACCEPTED);
    tokio::time::timeout(std::time::Duration::from_secs(2), waiting).await.expect("segnale di spegnimento").unwrap();
}

/// Export with a table of contents (on by default, off with `toc=0`), split into one file per
/// document inside a zip (names parsed from the local headers), types excluded with
/// `exclude=`, LaTeX output, and `split` ignored when exporting a single object.
#[tokio::test]
async fn esportazione_con_indice_e_in_parti() {
    let e = env();
    let (_, sp) = call(&e, "POST", "/api/spaces", Some(json!({"name": "Racconti"}))).await;
    let s = sp["id"].as_str().unwrap().to_owned();
    let new = |ty: &str, title: &str, parent: Option<&str>, text: &str| {
        json!({"type": ty, "parent": parent, "fields": {"titolo": title},
               "body": [{"id": cs_model::new_id(), "type": "paragraph", "content": [{"text": text}]}]})
    };
    let (_, root) = call(&e, "POST", &format!("/api/spaces/{s}/objects"), Some(new("raccolta", "Condizionati", None, ""))).await;
    let root = root["object"]["id"].as_str().unwrap().to_owned();
    for (t, text) in [("La cascata", "Acqua."), ("Il barista", "Caffè."), ("Il/barista", "Altro.")] {
        call(&e, "POST", &format!("/api/spaces/{s}/objects"), Some(new("racconto", t, Some(&root), text))).await;
    }
    let base = format!("/api/spaces/{s}/objects/{root}/export");

    // Indice di default; con toc=0 no.
    let (_, _, md) = download(&e, &format!("{base}?format=md")).await;
    assert!(md.contains("**Indice**\n\n- [La cascata](#la-cascata)\n- [Il barista](#il-barista)"), "{md}");
    let (_, _, md) = download(&e, &format!("{base}?format=md&toc=0")).await;
    assert!(!md.contains("Indice"));

    // Un file per racconto, in uno zip; la radice senza testo non ha un file suo.
    let req = Request::get(format!("{base}?format=md&split=1"))
        .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
        .body(Body::empty())
        .unwrap();
    let resp = router(e.state.clone()).oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()[header::CONTENT_TYPE], "application/zip");
    assert!(resp.headers()[header::CONTENT_DISPOSITION].to_str().unwrap().contains("Condizionati.zip"));
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    // I nomi dei file, dalle intestazioni locali dello zip.
    let mut names = Vec::new();
    let mut i = 0;
    while bytes[i..].starts_with(&[0x50, 0x4b, 0x03, 0x04]) {
        let size = u32::from_le_bytes(bytes[i + 18..i + 22].try_into().unwrap()) as usize;
        let n = u16::from_le_bytes([bytes[i + 26], bytes[i + 27]]) as usize;
        let x = u16::from_le_bytes([bytes[i + 28], bytes[i + 29]]) as usize;
        names.push(String::from_utf8(bytes[i + 30..i + 30 + n].to_vec()).unwrap());
        i += 30 + n + x + size;
    }
    assert_eq!(names, ["0 - Indice.md", "1 - La cascata.md", "2 - Il barista.md", "3 - Il_barista.md"]);

    // Contenuti esclusi per tipo: gli appunti non ci sono.
    call(&e, "POST", &format!("/api/spaces/{s}/objects"), Some(new("appunto", "Da rivedere", Some(&root), "Nota."))).await;
    let (_, _, md) = download(&e, &format!("{base}?format=md&exclude=appunto")).await;
    assert!(md.contains("Acqua.") && !md.contains("Da rivedere") && !md.contains("Nota."), "{md}");
    let (_, _, md) = download(&e, &format!("{base}?format=md")).await;
    assert!(md.contains("Da rivedere"));

    // LaTeX.
    let (st, disp, tex) = download(&e, &format!("{base}?format=tex")).await;
    assert_eq!(st, StatusCode::OK);
    assert!(disp.contains("Condizionati.tex") && tex.contains("\\chapter*{La cascata}"), "{tex}");

    // Solo l'oggetto: `split` non conta.
    let (_, disp, _) = download(&e, &format!("{base}?format=md&split=1&scope=single")).await;
    assert!(disp.contains("Condizionati.md"));
}

/// The file names of a zip archive, read from its local file headers.
///
/// Walks the local headers (signature `PK\x03\x04`), skipping the name and extra fields and
/// the (uncompressed) data: enough for the zips these tests produce. Panics if `bytes` is not
/// a well-formed sequence of such headers.
fn zip_names(bytes: &[u8]) -> Vec<String> {
    let mut names = Vec::new();
    let mut i = 0;
    while bytes[i..].starts_with(&[0x50, 0x4b, 0x03, 0x04]) {
        let size = u32::from_le_bytes(bytes[i + 18..i + 22].try_into().unwrap()) as usize;
        let n = u16::from_le_bytes([bytes[i + 26], bytes[i + 27]]) as usize;
        let x = u16::from_le_bytes([bytes[i + 28], bytes[i + 29]]) as usize;
        names.push(String::from_utf8(bytes[i + 30..i + 30 + n].to_vec()).unwrap());
        i += 30 + n + x + size;
    }
    names
}

/// Sends a raw request (with extra headers) and returns the full response.
///
/// Used when tests need control over individual headers (media uploads with `x-file-name`,
/// cookies, `content-type`); the `Authorization: Bearer segreto` header is always added and
/// the bytes are sent as the request body. Panics on request errors.
async fn raw(env: &Env, method: &str, uri: &str, headers: &[(&str, &str)], body: Vec<u8>) -> axum::response::Response {
    let mut req = Request::builder().method(method).uri(uri).header(header::AUTHORIZATION, format!("Bearer {TOKEN}"));
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    router(env.state.clone()).oneshot(req.body(Body::from(body)).unwrap()).await.unwrap()
}

/// Uploading, reading and exporting images, and copying them to another space: the upload
/// response (type, name, dimensions), serving with an `immutable` cache header, non-image
/// rejection, traversal-proof URLs, the exports carrying the `images/` folder, DOCX/EPUB/PDF
/// embedding, and the copy endpoint with its `path` read-back.
#[tokio::test]
async fn immagini_caricamento_lettura_ed_esportazione() {
    let e = env();
    let (_, sp) = call(&e, "POST", "/api/spaces", Some(json!({"name": "Album"}))).await;
    let s = sp["id"].as_str().unwrap().to_owned();
    let gif = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\xff\xff\xff\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;".to_vec();

    let resp = raw(&e, "POST", &format!("/api/spaces/{s}/media"), &[("x-file-name", "Mappa%20valle.gif")], gif.clone()).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let up: Value = serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!((up["type"].as_str(), up["name"].as_str(), up["width"].as_u64()), (Some("image/gif"), Some("Mappa valle.gif"), Some(1)));
    let src = up["src"].as_str().unwrap().to_owned();
    let file = src.strip_prefix("media/").unwrap().to_owned();

    // Non è un'immagine: rifiutata con un messaggio.
    let resp = raw(&e, "POST", &format!("/api/spaces/{s}/media"), &[], b"ciao".to_vec()).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    let resp = raw(&e, "GET", &format!("/api/spaces/{s}/media/{file}"), &[], vec![]).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()[header::CONTENT_TYPE], "image/gif");
    assert!(resp.headers()[header::CACHE_CONTROL].to_str().unwrap().contains("immutable"));
    assert_eq!(resp.into_body().collect().await.unwrap().to_bytes().to_vec(), gif);
    let resp = raw(&e, "GET", &format!("/api/spaces/{s}/media/..%2F..%2Fspace.json"), &[], vec![]).await;
    assert_ne!(resp.status(), StatusCode::OK);

    // Una nota con l'immagine.
    let body = json!([{"id": cs_model::new_id(), "type": "image", "src": src, "alt": "Mappa", "name": "Mappa valle.gif",
                       "caption": [{"text": "La valle"}]}]);
    let (st, nota) = call(&e, "POST", &format!("/api/spaces/{s}/objects"), Some(json!({"type": "nota", "fields": {"titolo": "Valle"}, "body": body}))).await;
    assert_eq!(st, StatusCode::CREATED, "{nota}");
    let id = nota["object"]["id"].as_str().unwrap().to_owned();
    let base = format!("/api/spaces/{s}/objects/{id}/export");

    // HTML e Markdown: uno zip con il file e la cartella images/, anche per una nota sola.
    for (format, main) in [("html", "Valle.html"), ("md", "Valle.md"), ("tex", "Valle.tex")] {
        let resp = raw(&e, "GET", &format!("{base}?format={format}"), &[], vec![]).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers()[header::CONTENT_TYPE], "application/zip", "{format}");
        assert!(resp.headers()[header::CONTENT_DISPOSITION].to_str().unwrap().contains("Valle.zip"));
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let image = if format == "tex" { "images/Mappa-valle.png" } else { "images/Mappa-valle.gif" };
        assert_eq!(zip_names(&bytes), [main, image], "{format}");
    }
    // DOCX ed EPUB la incorporano: un file solo.
    let resp = raw(&e, "GET", &format!("{base}?format=docx"), &[], vec![]).await;
    assert!(resp.headers()[header::CONTENT_TYPE].to_str().unwrap().contains("wordprocessingml"));
    let names = zip_names(&resp.into_body().collect().await.unwrap().to_bytes());
    assert!(names.contains(&"word/media/image1.gif".to_owned()), "{names:?}");
    // PDF con l'immagine.
    cs_export::template::seed(&e.state.export().templates_dir).unwrap();
    let resp = raw(&e, "GET", &format!("{base}?format=pdf"), &[], vec![]).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let pdf = resp.into_body().collect().await.unwrap().to_bytes();
    assert!(String::from_utf8_lossy(&pdf).contains("/Image"));

    // Copia in un altro spazio.
    let (_, sp2) = call(&e, "POST", "/api/spaces", Some(json!({"name": "Altro"}))).await;
    let s2 = sp2["id"].as_str().unwrap().to_owned();
    let (st, out) = call(&e, "POST", &format!("/api/spaces/{s2}/media/copy"), Some(json!({"from": s, "file": file}))).await;
    assert_eq!((st, out["src"].as_str()), (StatusCode::OK, Some(src.as_str())));
    let resp = raw(&e, "GET", &format!("/api/spaces/{s2}/media/{file}"), &[], vec![]).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let (st, p) = call(&e, "GET", &format!("/api/spaces/{s2}/media/{file}/path"), None).await;
    assert!(st == StatusCode::OK && p["path"].as_str().unwrap().ends_with(&file));
}

/// A gray PNG `w`×`h`, every pixel `(x+y) mod 256`: a small, deterministic image whose bytes
/// are enough for the image tests, written with uncompressed zlib streams so the output is
/// stable across runs.
fn png_grigio(w: u32, h: u32) -> Vec<u8> {
    /// Appends a PNG chunk to `out`: the big-endian data length, the four-byte chunk type, the
    /// data itself and the CRC-32 of type plus data.
    fn chunk(out: &mut Vec<u8>, kind: &[u8], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut c = crc32fast::Hasher::new();
        c.update(kind);
        c.update(data);
        out.extend(kind);
        out.extend(data);
        out.extend(c.finalize().to_be_bytes());
    }
    let mut ihdr = w.to_be_bytes().to_vec();
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([8, 0, 0, 0, 0]);
    let mut raw = Vec::new();
    for y in 0..h {
        raw.push(0);
        raw.extend((0..w).map(|x| ((x + y) % 256) as u8));
    }
    let mut z = vec![0x78, 0x01];
    let chunks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, c) in chunks.iter().enumerate() {
        z.push(u8::from(i + 1 == chunks.len()));
        z.extend((c.len() as u16).to_le_bytes());
        z.extend((!(c.len() as u16)).to_le_bytes());
        z.extend(*c);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    z.extend(((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// Reduced copies of images are served (and cached on disk) with the `?w=` variant, while
/// unknown widths and images already smaller than the request keep serving the original.
#[tokio::test]
async fn copie_ridotte_delle_immagini() {
    let e = env();
    let (_, sp) = call(&e, "POST", "/api/spaces", Some(json!({"name": "Album"}))).await;
    let s = sp["id"].as_str().unwrap().to_owned();
    let big = png_grigio(1700, 40);
    let resp = raw(&e, "POST", &format!("/api/spaces/{s}/media"), &[], big.clone()).await;
    let up: Value = serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(up["width"], 1700);
    let file = up["src"].as_str().unwrap().strip_prefix("media/").unwrap().to_owned();
    // ?w=240: una copia JPEG, che resta nella cache.
    for _ in 0..2 {
        let resp = raw(&e, "GET", &format!("/api/spaces/{s}/media/{file}?w=240"), &[], vec![]).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers()[header::CONTENT_TYPE], "image/jpeg");
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        assert!(bytes.starts_with(b"\xff\xd8") && bytes.len() < big.len());
    }
    let stem = file.split('.').next().unwrap();
    assert!(e._dir.path().join("cache-immagini").join(format!("{stem}-240.jpg")).exists());
    // Senza `w`, o con una larghezza che non è una delle varianti: l'originale.
    for q in ["", "?w=999"] {
        let resp = raw(&e, "GET", &format!("/api/spaces/{s}/media/{file}{q}"), &[], vec![]).await;
        assert_eq!(resp.headers()[header::CONTENT_TYPE], "image/png");
        assert_eq!(resp.into_body().collect().await.unwrap().to_bytes().to_vec(), big);
    }
    // Già piccola: l'originale anche con ?w=1600 (e la cache lo ricorda).
    let small = png_grigio(300, 20);
    let resp = raw(&e, "POST", &format!("/api/spaces/{s}/media"), &[], small.clone()).await;
    let up: Value = serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let file = up["src"].as_str().unwrap().strip_prefix("media/").unwrap().to_owned();
    for _ in 0..2 {
        let resp = raw(&e, "GET", &format!("/api/spaces/{s}/media/{file}?w=1600"), &[], vec![]).await;
        assert_eq!(resp.into_body().collect().await.unwrap().to_bytes().to_vec(), small);
    }
}

/// External images are downloaded by URL: local addresses (this computer or the local network)
/// are refused, except in tests via `SCRIVISTORIE_PROVA_IMMAGINI_LOCALI`; non-images, missing
/// files, non-HTTP URLs and failed downloads are refused with a readable message.
#[tokio::test]
async fn immagini_esterne_scaricate() {
    let e = env();
    let (_, sp) = call(&e, "POST", "/api/spaces", Some(json!({"name": "Album"}))).await;
    let s = sp["id"].as_str().unwrap().to_owned();
    // Un piccolo sito con un'immagine, una pagina e un file troppo grande.
    let img = png_grigio(30, 20);
    let site = axum::Router::new()
        .route("/foto/Rifugio%20Vajolet.png", axum::routing::get({
            let img = img.clone();
            move || async move { ([(header::CONTENT_TYPE, "image/png")], img) }
        }))
        .route("/pagina.html", axum::routing::get(|| async { "<html>no</html>" }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    let url = format!("/api/spaces/{s}/media/scarica");
    // Un indirizzo del computer o della rete locale non si scarica (30 novembre 2026)…
    let (st, err) = call(&e, "POST", &url, Some(json!({"url": format!("http://{addr}/foto/Rifugio%20Vajolet.png")}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{err}");
    let (st, _) = call(&e, "POST", &url, Some(json!({"url": "http://localhost:9/a.png"}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    // …tranne che nelle prove, dove il sito è proprio qui.
    std::env::set_var("SCRIVISTORIE_PROVA_IMMAGINI_LOCALI", "1");

    let (st, up) = call(&e, "POST", &url, Some(json!({"url": format!("http://{addr}/foto/Rifugio%20Vajolet.png")}))).await;
    assert_eq!(st, StatusCode::OK, "{up}");
    assert_eq!((up["name"].as_str(), up["width"].as_u64(), up["type"].as_str()), (Some("Rifugio Vajolet.png"), Some(30), Some("image/png")));
    let file = up["src"].as_str().unwrap().strip_prefix("media/").unwrap().to_owned();
    let resp = raw(&e, "GET", &format!("/api/spaces/{s}/media/{file}"), &[], vec![]).await;
    assert_eq!(resp.into_body().collect().await.unwrap().to_bytes().to_vec(), img);

    // Non un'immagine, non trovata, non http: rifiutate con un messaggio.
    let (st, _) = call(&e, "POST", &url, Some(json!({"url": format!("http://{addr}/pagina.html")}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, err) = call(&e, "POST", &url, Some(json!({"url": format!("http://{addr}/manca.png")}))).await;
    assert_eq!((st, err["error"].as_str()), (StatusCode::BAD_GATEWAY, Some("download_failed")));
    assert!(err["message"].as_str().unwrap().contains("404"), "{err}");
    let (st, _) = call(&e, "POST", &url, Some(json!({"url": "file:///etc/passwd"}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
}

/// The effective schema is served (`/api/schema`) with its types (including `title_field` and
/// `level`), relations and warnings; renaming an object without a title field writes into the
/// title field declared by its type.
#[tokio::test]
async fn schema_effettivo_e_titolo_secondo_il_tipo() {
    let e = env();
    let (st, schema) = call(&e, "GET", "/api/schema", None).await;
    assert_eq!(st, StatusCode::OK);
    let types: Vec<&str> = schema["types"].as_array().unwrap().iter().map(|t| t["key"].as_str().unwrap()).collect();
    assert!(types.contains(&"oggetto") && types.contains(&"commento"));
    let oggetto = schema["types"].as_array().unwrap().iter().find(|t| t["key"] == "oggetto").unwrap();
    assert_eq!((oggetto["title_field"].as_str(), oggetto["level"].as_str()), (Some("nome"), Some("core")));
    let rels: Vec<&str> = schema["relations"].as_array().unwrap().iter().map(|r| r["key"].as_str().unwrap()).collect();
    assert!(rels.contains(&"libro_capitolo") && rels.contains(&"possiede"));
    assert_eq!(schema["warnings"].as_array().unwrap().len(), 0);

    // Rinominare un oggetto senza titolo scrive nel campo del titolo del suo tipo.
    let (_, sp) = call(&e, "POST", "/api/spaces", Some(json!({"name": "S"}))).await;
    let s = sp["id"].as_str().unwrap().to_owned();
    let (_, o) = call(&e, "POST", &format!("/api/spaces/{s}/objects"), Some(json!({"type": "oggetto"}))).await;
    let id = o["object"]["id"].as_str().unwrap().to_owned();
    let (st, r) = call(&e, "POST", &format!("/api/spaces/{s}/objects/{id}/rename"), Some(json!({"title": "La spada"}))).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["object"]["fields"]["nome"], "La spada");
}

/// Declared relations enforce cardinality: linking a second object where the relation is
/// `one` conflicts with the details of what would move, while `replace` switches instead. The
/// per-section view reflects the incoming side, unlinking removes it, and the declared
/// relation can be widened afterwards.
#[tokio::test]
async fn relazioni_dichiarate_e_conferma_della_cardinalita() {
    let e = env();
    let (_, space) = call(&e, "POST", "/api/spaces", Some(json!({ "name": "Saga" }))).await;
    let space = space["id"].as_str().unwrap().to_owned();
    // Una relazione dell'utente: un solo comandante per soldato.
    let (status, rel) = call(
        &e,
        "POST",
        "/api/schema/relations",
        Some(json!({ "label": "Comanda", "inverse_label": "Comandato da", "from": ["personaggio"], "to": ["personaggio"], "inverse_cardinality": "one" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rel}");
    assert_eq!(rel["key"], "comanda");
    let mut ids = Vec::new();
    for nome in ["Marco", "Giulia", "Luca"] {
        let (_, o) = call(&e, "POST", &format!("/api/spaces/{space}/objects"), Some(json!({ "type": "personaggio", "fields": { "nome": nome } }))).await;
        ids.push(o["object"]["id"].as_str().unwrap().to_owned());
    }
    let (marco, giulia, luca) = (&ids[0], &ids[1], &ids[2]);
    let link = |owner: &str, replace: bool| json!({ "owner": owner, "rel": "comanda", "target": luca, "replace": replace });
    assert_eq!(call(&e, "POST", &format!("/api/spaces/{space}/link"), Some(link(marco, false))).await.0, StatusCode::NO_CONTENT);
    // Giulia: Luca va tolto dal file di Marco → 409 con i dettagli.
    let (status, body) = call(&e, "POST", &format!("/api/spaces/{space}/link"), Some(link(giulia, false))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"], "cardinality");
    assert_eq!(body["link"]["removals"][0]["holder"], marco.as_str());
    assert_eq!(call(&e, "POST", &format!("/api/spaces/{space}/link"), Some(link(giulia, true))).await.0, StatusCode::NO_CONTENT);
    // La vista per sezioni dal lato di Luca: "Comandato da", un posto solo, Giulia.
    let (_, view) = call(&e, "GET", &format!("/api/spaces/{space}/objects/{luca}/relation-view"), None).await;
    let sec = view["sections"].as_array().unwrap().iter().find(|s| s["key"] == "comanda" && s["side"] == "in").unwrap().clone();
    assert_eq!((sec["side"].as_str(), sec["label"].as_str(), sec["one"].as_bool()), (Some("in"), Some("Comandato da"), Some(true)));
    assert_eq!(sec["items"][0]["id"], giulia.as_str());
    // Togliere.
    let body = json!({ "a": giulia, "rel": "comanda", "b": luca });
    assert_eq!(call(&e, "POST", &format!("/api/spaces/{space}/unlink"), Some(body)).await.0, StatusCode::NO_CONTENT);
    let (_, o) = call(&e, "GET", &format!("/api/spaces/{space}/objects/{giulia}"), None).await;
    assert!(o["object"]["rel"].get("comanda").is_none(), "{o}");
    // Modifica della relazione: allargare sì.
    let (status, rel) = call(&e, "POST", "/api/schema/relations/comanda", Some(json!({ "widen_inverse": true }))).await;
    assert_eq!((status, rel["inverse_cardinality"].as_str()), (StatusCode::OK, Some("many")));
}

/// A standard schema package is uploaded, installed and version-checked via the API: the
/// initial state has no package, installing a version makes its types visible, and installing
/// the same version again is refused with `422 contract`.
#[tokio::test]
async fn pacchetto_standard_dall_api() {
    let e = env();
    let (status, info) = call(&e, "GET", "/api/schema/standard", None).await;
    assert_eq!((status, info["version"].clone(), info["package"].clone()), (StatusCode::OK, Value::Null, Value::Null));
    let pkg = |v: u64| {
        json!({ "format": 1, "version": v, "types": [ { "format": 1, "id": "01a1b7c0-0000-7000-8000-0000000b0001", "key": "episodio", "label": "Episodio",
            "fields": [ { "id": "01a1b7c0-0000-7000-8000-0000000b0002", "key": "titolo", "label": "Titolo", "kind": "text" } ] } ] })
    };
    let (status, info) = call(&e, "PUT", "/api/schema/standard", Some(pkg(1))).await;
    assert_eq!((status, info["version"].as_u64()), (StatusCode::OK, Some(1)), "{info}");
    let (_, schema) = call(&e, "GET", "/api/schema", None).await;
    assert!(schema["types"].as_array().unwrap().iter().any(|t| t["key"] == "episodio"));
    // Stessa versione: 422 con i motivi.
    let (status, err) = call(&e, "PUT", "/api/schema/standard", Some(pkg(1))).await;
    assert_eq!((status, err["error"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("contract")));
    assert!(err["details"][0].as_str().unwrap().contains("la versione deve crescere"), "{err}");
    let (_, info) = call(&e, "GET", "/api/schema/standard", None).await;
    assert_eq!((info["version"].as_u64(), info["package"]["version"].as_u64()), (Some(1), Some(1)));
}

/// Decodes the percent-encoded `x-resoconto` header of a response into a JSON value.
///
/// The header carries the export report (warnings per format): percentages are decoded
/// byte-by-byte and the result is parsed as JSON, or `Value::Null` when the header is absent.
/// Panics on malformed percent-encoding or JSON.
fn decode_report(resp: &axum::response::Response) -> Value {
    let raw = resp.headers().get("x-resoconto").map(|v| v.to_str().unwrap().to_owned()).unwrap_or_default();
    let mut out = Vec::new();
    let b = raw.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            out.push(u8::from_str_radix(&raw[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    if out.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&out).unwrap()
    }
}

/// Templates managed from the app: creating a copy of a built-in, saving broken sources (kept
/// with a line-numbered error), renaming, previewing an unsaved source, restoring built-ins,
/// deleting custom ones (and rejecting traversal), and the embedded fonts.
#[tokio::test]
async fn modelli_dall_app() {
    let e = env();
    cs_export::template::seed(&e.state.export().templates_dir).unwrap();
    // Un modello nuovo, copia del tascabile.
    let (st, t) = call(&e, "POST", "/api/export/templates", Some(json!({"name": "Il mio tascabile", "from": "tascabile"}))).await;
    assert_eq!(st, StatusCode::CREATED, "{t}");
    assert_eq!((t["key"].as_str(), t["builtin"].as_bool()), (Some("il-mio-tascabile"), Some(false)));
    let source = t["source"].as_str().unwrap().to_owned();
    assert!(source.starts_with("// nome: Il mio tascabile\n"), "{source}");
    // Salvato con un errore: resta salvato, e l'errore dice la riga.
    let rotto = format!("{source}\n#nonesiste()\n");
    let (st, r) = call(&e, "PUT", "/api/export/templates/il-mio-tascabile", Some(json!({"name": "Il mio tascabile", "description": "Prova", "source": rotto}))).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    let err = r["errors"][0].as_str().unwrap();
    assert!(err.contains("nel modello «Il mio tascabile», riga"), "{err}");
    let (_, got) = call(&e, "GET", "/api/export/templates/il-mio-tascabile", None).await;
    assert!(got["source"].as_str().unwrap().contains("#nonesiste()"));
    assert_eq!(got["description"], "Prova");
    // Corretto e rinominato.
    let (_, r) = call(&e, "PUT", "/api/export/templates/il-mio-tascabile", Some(json!({"name": "Tascabile mio", "source": source}))).await;
    assert_eq!(r["errors"].as_array().unwrap().len(), 0, "{r}");
    assert_eq!(r["template"]["name"], "Tascabile mio");
    let (_, list) = call(&e, "GET", "/api/export/templates", None).await;
    assert!(list.as_array().unwrap().iter().any(|t| t["key"] == "il-mio-tascabile" && t["name"] == "Tascabile mio"));

    // Anteprima di un sorgente non salvato, con il documento d'esempio.
    let (st, p) = call(&e, "POST", "/api/export/anteprima", Some(json!({"source": source, "pages": 2}))).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(p["pages"].as_array().unwrap().len(), 2, "{}", p["errors"]);
    assert!(p["total"].as_u64().unwrap() >= 2);
    assert!(p["pages"][0].as_str().unwrap().starts_with("<svg"));
    let (_, p) = call(&e, "POST", "/api/export/anteprima", Some(json!({"source": "#let documento(body) = body", "name": "X"}))).await;
    assert!(p["pages"].as_array().unwrap().is_empty() && !p["errors"].as_array().unwrap().is_empty(), "{p}");

    // I modelli forniti non si eliminano: si ripristinano.
    let (st, _) = call(&e, "DELETE", "/api/export/templates/tascabile", None).await;
    assert_eq!(st, StatusCode::CONFLICT);
    let (_, r) = call(&e, "PUT", "/api/export/templates/tascabile", Some(json!({"name": "Tascabile cambiato", "source": source}))).await;
    assert_eq!(r["template"]["modified"], true);
    let (st, r) = call(&e, "POST", "/api/export/templates/tascabile/ripristina", None).await;
    assert_eq!((st, r["modified"].as_bool(), r["name"].as_str()), (StatusCode::OK, Some(false), Some("Tascabile 11 × 18 cm")));
    let (st, _) = call(&e, "DELETE", "/api/export/templates/il-mio-tascabile", None).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, _) = call(&e, "GET", "/api/export/templates/il-mio-tascabile", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = call(&e, "PUT", "/api/export/templates/..%2Ffuori", Some(json!({"name": "x", "source": "x"}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Caratteri: quelli incorporati ci sono; un file che non è un carattere no.
    let (_, f) = call(&e, "GET", "/api/export/caratteri", None).await;
    assert!(f["families"].as_array().unwrap().iter().any(|n| n == "Libertinus Serif"), "{f}");
    assert!(f["files"].as_array().unwrap().is_empty());
    let resp = raw(&e, "POST", "/api/export/caratteri", &[("x-file-name", "finto.ttf")], b"non sono un carattere".to_vec()).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let resp = raw(&e, "POST", "/api/export/caratteri", &[("x-file-name", "..%2Fx.exe")], b"x".to_vec()).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

/// The export report header lists warnings per format: PDF reports both a missing image and a
/// low resolution (with pages and DPI), the other formats only the missing one.
#[tokio::test]
async fn resoconto_dell_esportazione() {
    let e = env();
    cs_export::template::seed(&e.state.export().templates_dir).unwrap();
    let (_, sp) = call(&e, "POST", "/api/spaces", Some(json!({"name": "Album"}))).await;
    let s = sp["id"].as_str().unwrap().to_owned();
    let resp = raw(&e, "POST", &format!("/api/spaces/{s}/media"), &[("x-file-name", "piccola.png")], png_grigio(300, 200)).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let up: Value = serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let src = up["src"].as_str().unwrap().to_owned();
    let body = json!([
        {"id": cs_model::new_id(), "type": "image", "src": src, "alt": "Mappa", "name": "piccola.png", "size": "full"},
        {"id": cs_model::new_id(), "type": "image", "src": "media/00000000000000000000000000000000.png", "alt": "Perduta"},
    ]);
    let (_, nota) = call(&e, "POST", &format!("/api/spaces/{s}/objects"), Some(json!({"type": "nota", "fields": {"titolo": "Valle"}, "body": body}))).await;
    let id = nota["object"]["id"].as_str().unwrap().to_owned();
    let base = format!("/api/spaces/{s}/objects/{id}/export");

    let resp = raw(&e, "GET", &format!("{base}?format=pdf"), &[], vec![]).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let r = decode_report(&resp);
    let generi: Vec<&str> = r["avvisi"].as_array().unwrap().iter().map(|a| a["genere"].as_str().unwrap()).collect();
    assert_eq!(generi, ["immagine_mancante", "risoluzione_insufficiente"], "{r}");
    assert!(!r["avvisi"][1]["pagine"].as_array().unwrap().is_empty());
    assert!(r["avvisi"][1]["dpi"].as_u64().unwrap() < 200);
    assert!(r["avvisi"][0]["testo"].as_str().unwrap().contains("Perduta"));
    // Negli altri formati solo le immagini mancanti.
    let resp = raw(&e, "GET", &format!("{base}?format=docx"), &[], vec![]).await;
    let r = decode_report(&resp);
    assert_eq!(r["avvisi"].as_array().unwrap().len(), 1, "{r}");
}

/// Runs a git command in `dir` and returns its stdout.
///
/// Panics with the stderr message if git is missing or the command fails: these tests depend
/// on git being installed, which the caller checks before running.
fn git_out(dir: &std::path::Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git").args(args).current_dir(dir).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A space is exported to a git archive (history commits then the current state, settings
/// remembered, no commit when nothing changed, non-empty folders refused), pushed to a bare
/// remote, and reimported on another machine where the space appears again with its content
/// and its cache; importing it again replaces it.
#[tokio::test]
async fn archivio_git_esportato_e_reimportato() {
    if std::process::Command::new("git").arg("--version").output().is_err() {
        return; // senza git non si prova
    }
    let e = env();
    let (_, sp) = call(&e, "POST", "/api/spaces", Some(json!({"name": "Romanzi / bozze"}))).await;
    let s = sp["id"].as_str().unwrap().to_owned();
    let (_, libro) = call(&e, "POST", &format!("/api/spaces/{s}/objects"), Some(json!({"type": "libro", "fields": {"titolo": "Neve"}}))).await;
    let libro = libro["object"]["id"].as_str().unwrap().to_owned();
    let (_, cap) = call(&e, "POST", &format!("/api/spaces/{s}/objects"), Some(json!({"type": "capitolo", "parent": libro, "fields": {"titolo": "Il ritorno: prima parte"}}))).await;
    let cap = cap["object"]["id"].as_str().unwrap().to_owned();
    let block = cs_model::new_id().to_string();
    let words = (0..120).map(|i| format!("parola{i}")).collect::<Vec<_>>().join(" ");
    let ops = json!({"object": cap, "ops": [{"op": "insert_block", "block": {"id": block, "type": "paragraph", "content": [{"text": words}]}}]});
    let (st, _) = call(&e, "POST", &format!("/api/spaces/{s}/ops"), Some(ops)).await;
    assert_eq!(st, StatusCode::OK);

    let (st, stato) = call(&e, "GET", "/api/git", None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(stato["git"].is_string());

    let repo = tempfile::tempdir().unwrap();
    let dir = repo.path().join("archivio");
    let (st, r) = call(&e, "POST", "/api/git/esporta", Some(json!({"cartella": dir}))).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert!(r["commit"].as_u64().unwrap() >= 1, "{r}");
    let md = std::fs::read_to_string(dir.join("Romanzi bozze/01 Neve/01 Il ritorno prima parte.md")).unwrap();
    assert!(md.contains("parola119") && md.contains("Il ritorno: prima parte"), "{md}");
    assert!(dir.join(format!("_scrivistorie/spazi/{s}/space.json")).exists());
    assert!(std::fs::read_to_string(dir.join("LEGGIMI.md")).unwrap().contains("Romanzi / bozze"));
    let log = git_out(&dir, &["log", "--format=%s | %an | %ad"]);
    // La revisione della cronologia, poi lo stato attuale.
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(lines.len(), 2, "{log}");
    assert!(lines[0].starts_with("Esportazione da Scrivistorie"), "{log}");
    assert!(lines[1].starts_with("Il ritorno: prima parte: 120 parole"), "{log}");
    // Le impostazioni si ricordano.
    let (_, stato) = call(&e, "GET", "/api/git", None).await;
    assert_eq!(stato["cartella"].as_str().unwrap(), dir.to_str().unwrap());
    // Di nuovo, senza cambiamenti (anche un secondo dopo): nessun commit.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let (_, r) = call(&e, "POST", "/api/git/esporta", Some(json!({"cartella": dir}))).await;
    assert_eq!(r["commit"], 0, "{r}");
    // Una cartella con altro dentro non si usa.
    let other = repo.path().join("altro");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("mio.txt"), "x").unwrap();
    let (st, r) = call(&e, "POST", "/api/git/esporta", Some(json!({"cartella": other}))).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{r}");
    // Un indirizzo remoto: un clone vuoto riceve i commit.
    let remote = repo.path().join("remoto.git");
    git_out(repo.path(), &["init", "-q", "--bare", remote.to_str().unwrap()]);
    let (st, r) = call(&e, "POST", "/api/git/esporta", Some(json!({"cartella": dir, "remoto": remote, "invia": true}))).await;
    assert_eq!((st, r["inviato"].as_bool()), (StatusCode::OK, Some(true)), "{r}");
    assert!(!git_out(&remote, &["log", "--oneline", "main"]).is_empty());

    // Su un altro computer: dall'indirizzo, si legge e si importa.
    let e2 = env();
    let url = format!("file://{}", remote.display());
    let (st, letto) = call(&e2, "POST", "/api/git/leggi", Some(json!({"origine": url}))).await;
    assert_eq!(st, StatusCode::OK, "{letto}");
    assert_eq!(letto["spazi"][0]["id"].as_str(), Some(s.as_str()));
    assert_eq!(letto["spazi"][0]["esiste"], false);
    let (st, imp) = call(&e2, "POST", "/api/git/importa", Some(json!({"cartella": letto["cartella"], "spazi": [s]}))).await;
    assert_eq!(st, StatusCode::OK, "{imp}");
    let (_, view) = call(&e2, "GET", &format!("/api/spaces/{s}/objects/{cap}"), None).await;
    assert!(view["object"]["body"][0]["content"][0]["text"].as_str().unwrap().contains("parola119"), "{view}");
    let (_, hits) = call(&e2, "GET", &format!("/api/spaces/{s}/search?q=parola7"), None).await;
    assert_eq!(hits[0]["object"].as_str(), Some(cap.as_str()), "la cache conosce lo spazio importato");
    // Importandolo di nuovo: si sostituisce.
    let (_, imp) = call(&e2, "POST", "/api/git/importa", Some(json!({"cartella": dir, "spazi": [s]}))).await;
    assert_eq!(imp["sostituiti"], 1, "{imp}");
    let (st, _) = call(&e2, "POST", "/api/git/leggi", Some(json!({"origine": repo.path().join("altro")}))).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
}

/// The remote already has commits (a service README, another computer's export): export merges
/// them (`unito: true`) keeping the foreign files, the two computers share each other's
/// spaces, and a space deleted on this computer leaves the archive.
#[tokio::test]
async fn archivio_git_unito_al_remoto() {
    if std::process::Command::new("git").arg("--version").output().is_err() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let remote = tmp.path().join("remoto.git");
    git_out(tmp.path(), &["init", "-q", "--bare", "-b", "main", remote.to_str().unwrap()]);
    // Il repository creato sul servizio, con il suo README.
    let seed = tmp.path().join("seme");
    git_out(tmp.path(), &["clone", "-q", remote.to_str().unwrap(), seed.to_str().unwrap()]);
    std::fs::write(seed.join("README.md"), "# scst-test\n").unwrap();
    git_out(&seed, &["add", "-A"]);
    git_out(&seed, &["-c", "user.name=GitLab", "-c", "user.email=g@l", "commit", "-q", "-m", "Initial commit"]);
    git_out(&seed, &["push", "-q", "origin", "HEAD:main"]);

    // Due computer, uno spazio ciascuno, lo stesso remoto.
    let (e1, e2) = (env(), env());
    let (_, a) = call(&e1, "POST", "/api/spaces", Some(json!({"name": "Del primo"}))).await;
    let (_, b) = call(&e2, "POST", "/api/spaces", Some(json!({"name": "Del secondo"}))).await;
    for (e, s, t) in [(&e1, &a, "Uno"), (&e2, &b, "Due")] {
        let s = s["id"].as_str().unwrap();
        call(e, "POST", &format!("/api/spaces/{s}/objects"), Some(json!({"type": "nota", "fields": {"titolo": t}, "body": [{"id": cs_model::new_id(), "type": "paragraph", "content": [{"text": "testo"}]}]}))).await;
    }
    let (d1, d2) = (tmp.path().join("a1"), tmp.path().join("a2"));
    let url = remote.to_str().unwrap();
    let (st, r) = call(&e1, "POST", "/api/git/esporta", Some(json!({"cartella": d1, "remoto": url, "invia": true}))).await;
    assert_eq!((st, r["inviato"].as_bool(), r["unito"].as_bool()), (StatusCode::OK, Some(true), Some(true)), "{r}");
    assert!(d1.join("README.md").exists(), "il README del servizio resta");
    let (st, r) = call(&e2, "POST", "/api/git/esporta", Some(json!({"cartella": d2, "remoto": url, "invia": true}))).await;
    assert_eq!((st, r["unito"].as_bool()), (StatusCode::OK, Some(true)), "{r}");
    let nomi = |r: &Value| {
        let mut v = r["spazi"].as_array().unwrap().iter().map(|s| s["nome"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        v.sort();
        v
    };
    assert_eq!(nomi(&r), ["Del primo", "Del secondo"]);
    // Il secondo esporta di nuovo: lo spazio del primo resta (non è stato eliminato qui).
    let (_, r) = call(&e2, "POST", "/api/git/esporta", Some(json!({"cartella": d2, "remoto": url, "invia": true}))).await;
    assert_eq!(nomi(&r), ["Del primo", "Del secondo"], "{r}");
    let a_id = a["id"].as_str().unwrap();
    assert!(d2.join(format!("_scrivistorie/spazi/{a_id}/space.json")).exists());
    assert!(d2.join("Del primo/01 Uno.md").exists());
    // Il primo riceve lo spazio del secondo e lo può importare.
    let (_, r) = call(&e1, "POST", "/api/git/esporta", Some(json!({"cartella": d1, "remoto": url, "invia": true}))).await;
    assert_eq!(nomi(&r), ["Del primo", "Del secondo"], "{r}");
    let (_, letto) = call(&e1, "POST", "/api/git/leggi", Some(json!({"origine": d1}))).await;
    let b_id = b["id"].as_str().unwrap();
    let (st, _) = call(&e1, "POST", "/api/git/importa", Some(json!({"cartella": letto["cartella"], "spazi": [b_id]}))).await;
    assert_eq!(st, StatusCode::OK);
    // Uno spazio eliminato su questo computer esce dall'archivio.
    let (st, _) = call(&e2, "DELETE", &format!("/api/spaces/{b_id}"), None).await;
    assert!(st.is_success(), "{st}");
    let (_, r) = call(&e2, "POST", "/api/git/esporta", Some(json!({"cartella": d2}))).await;
    assert_eq!(nomi(&r), ["Del primo"], "{r}");
}

/// Language is inherited along the tree: the API reports the effective `lang` and where it
/// comes from (`lang_from`), the details page shows the inherited row, changing the field
/// overrides it, and the HTML exports carry the right `lang` per document.
#[tokio::test]
async fn lingua_ereditata_nell_api_nei_dettagli_e_nell_esportazione() {
    let e = env();
    let (_, sp) = call(&e, "POST", "/api/spaces", Some(json!({"name": "Bilingue"}))).await;
    let s = sp["id"].as_str().unwrap().to_owned();
    let (st, libro) = call(&e, "POST", &format!("/api/spaces/{s}/objects"), Some(json!({"type": "libro", "fields": {"titolo": "Snow", "lingua": "inglese"}}))).await;
    assert_eq!(st, StatusCode::CREATED, "{libro}");
    assert_eq!(libro["object"]["fields"]["lingua"], "en", "il nome diventa l'etichetta");
    let libro = libro["object"]["id"].as_str().unwrap().to_owned();
    let (_, cap) = call(&e, "POST", &format!("/api/spaces/{s}/objects"), Some(json!({"type": "capitolo", "parent": libro, "fields": {"titolo": "Neige"}}))).await;
    let cap = cap["object"]["id"].as_str().unwrap().to_owned();

    // Il capitolo eredita l'inglese dal libro.
    let (_, v) = call(&e, "GET", &format!("/api/spaces/{s}/objects/{cap}"), None).await;
    assert_eq!(v["lang"], "en");
    assert_eq!(v["lang_from"], libro.as_str());

    // Nei dettagli: la riga «Lingua» con la lingua ereditata come voce vuota.
    let resp = raw(&e, "GET", &format!("/ui/spaces/{s}/objects/{cap}/details"), &[], Vec::new()).await;
    let html = String::from_utf8(resp.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(html.contains("data-field=\"lingua\""), "{html}");
    assert!(html.contains("Eredita: Inglese — English (da «Snow»)"), "{html}");

    // Dai dettagli, il capitolo in francese.
    let resp = raw(
        &e,
        "POST",
        &format!("/ui/spaces/{s}/objects/{cap}/fields"),
        &[("content-type", "application/x-www-form-urlencoded")],
        b"field=lingua&value=fr".to_vec(),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let (_, v) = call(&e, "GET", &format!("/api/spaces/{s}/objects/{cap}"), None).await;
    assert_eq!((v["lang"].as_str(), v["lang_from"].as_str()), (Some("fr"), Some(cap.as_str())));

    // Esportato da solo, il capitolo è in francese; il libro intero in inglese, col capitolo in francese.
    let (_, _, html) = download(&e, &format!("/api/spaces/{s}/objects/{cap}/export?format=html")).await;
    assert!(html.contains("<html lang=\"fr\">"), "{html}");
    let (_, _, html) = download(&e, &format!("/api/spaces/{s}/objects/{libro}/export?format=html")).await;
    assert!(html.contains("<html lang=\"en\">") && html.contains("<div lang=\"fr\">"), "{html}");

    // Tolta la lingua al capitolo, si esporta con quella ereditata.
    raw(&e, "POST", &format!("/ui/spaces/{s}/objects/{cap}/fields"), &[("content-type", "application/x-www-form-urlencoded")], b"field=lingua&value=".to_vec()).await;
    let (_, _, html) = download(&e, &format!("/api/spaces/{s}/objects/{cap}/export?format=html")).await;
    assert!(html.contains("<html lang=\"en\">"), "{html}");
}

/// The interface language follows the browser's `Accept-Language`, overridden by the `cs_lang`
/// cookie, whose chosen language wins over the browser and applies to the whole UI.
#[tokio::test]
async fn interfaccia_in_inglese() {
    let e = env();
    let (_, sp) = call(&e, "POST", "/api/spaces", Some(json!({"name": "Bilingue"}))).await;
    let s = sp["id"].as_str().unwrap().to_owned();
    let (_, libro) = call(&e, "POST", &format!("/api/spaces/{s}/objects"), Some(json!({"type": "libro", "fields": {"titolo": "Snow", "lingua": "en"}}))).await;
    let libro = libro["object"]["id"].as_str().unwrap().to_owned();
    let (_, cap) = call(&e, "POST", &format!("/api/spaces/{s}/objects"), Some(json!({"type": "capitolo", "parent": libro, "fields": {"titolo": "Neige"}}))).await;
    let cap = cap["object"]["id"].as_str().unwrap().to_owned();
    let page = |uri: String, headers: Vec<(&'static str, &'static str)>| {
        let e = &e;
        async move {
            let resp = raw(e, "GET", &uri, &headers, Vec::new()).await;
            String::from_utf8(resp.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap()
        }
    };
    let details = format!("/ui/spaces/{s}/objects/{cap}/details");

    // Senza scelta: l'italiano.
    let html = page(details.clone(), vec![]).await;
    assert!(html.contains("Proprietà") && html.contains("Eredita: Inglese — English (da «Snow»)"), "{html}");

    // Il browser in inglese.
    let html = page(details.clone(), vec![("accept-language", "en-GB,en;q=0.9,it;q=0.5")]).await;
    assert!(html.contains("Properties") && html.contains("Inherits: English (from “Snow”)"), "{html}");
    assert!(html.contains(">Language</label>"), "{html}");

    // La scelta nel cookie vince sul browser.
    let html = page(details.clone(), vec![("accept-language", "en"), ("cookie", "cs_lang=it")]).await;
    assert!(html.contains("Proprietà"), "{html}");
    let html = page(format!("/s/{s}"), vec![("cookie", "a=b; cs_lang=en")]).await;
    assert!(html.contains("<html lang=\"en\" dir=\"ltr\">"), "{html}");
    assert!(html.contains("Find and replace") && html.contains("Interface language"), "{html}");
}

/// The spell checker (docs/ortografia.md): without a dictionary nothing is marked; a
/// dictionary downloaded from the «catalogue» (here a small local server) enables wrong-word
/// ranges in UTF-16 positions and suggestions; the personal dictionary add/remove works
/// (unmarked after adding, whole words only), and removing the dictionary resets checking.
#[tokio::test]
async fn controllo_ortografico() {
    let mut env = env();
    let dir = env._dir.path().join("dizionari");
    env.state = env.state.clone().with_spell(cs_web::Speller::new(&dir).with_system_dirs(vec![]));

    // Senza dizionario: nessuna parola segnata, e `dictionary` vuoto.
    let (s, v) = call(&env, "POST", "/api/spell/check", Some(json!({ "lang": "it", "texts": ["ciao mondo"] }))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v, json!({ "dictionary": null, "misses": [[]] }));
    let (_, v) = call(&env, "GET", "/api/spell/dictionaries", None).await;
    let it = v["catalogue"].as_array().unwrap().iter().find(|d| d["name"] == "it_IT").unwrap().clone();
    assert_eq!(it["installed"], Value::Null);

    // Il «catalogo»: un server con it_IT/it_IT.aff e .dic.
    let files = axum::Router::new().route(
        "/{lang}/{file}",
        axum::routing::get(|axum::extract::Path((_, file)): axum::extract::Path<(String, String)>| async move {
            match file.as_str() {
                "it_IT.aff" => (StatusCode::OK, "SET UTF-8\nTRY aeioulnrstcdmpbgfvhzqà\nPFX L Y 1\nPFX L 0 l' .\n".to_owned()),
                "it_IT.dic" => (StatusCode::OK, "5\nciao\nmondo\nalbero/L\ncittà\nnotte\n".to_owned()),
                _ => (StatusCode::NOT_FOUND, String::new()),
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, files).await.unwrap() });
    std::env::set_var("SCRIVISTORIE_DIZIONARI_URL", format!("http://{addr}/"));
    let (s, v) = call(&env, "POST", "/api/spell/dictionaries/it_IT/download", None).await;
    assert_eq!((s, v), (StatusCode::OK, json!({ "installed": "it_IT" })));
    assert!(dir.join("it_IT.aff").is_file() && dir.join("it_IT.dic").is_file());
    let (s, _) = call(&env, "POST", "/api/spell/dictionaries/xx_XX/download", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (_, v) = call(&env, "GET", "/api/spell/dictionaries", None).await;
    assert_eq!(v["available"], json!([{ "name": "it_IT", "source": "app" }]));

    // Le parole sbagliate, con le posizioni in UTF-16 («𝒜» vale due).
    let texts = json!({ "lang": "it-IT", "texts": ["ciao mondo crudele", "𝒜 l’albero di citta", ""] });
    let (s, v) = call(&env, "POST", "/api/spell/check", Some(texts.clone())).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["dictionary"], "it_IT");
    assert_eq!(v["misses"], json!([[{ "start": 11, "end": 18 }], [{ "start": 0, "end": 2 }, { "start": 12, "end": 14 }, { "start": 15, "end": 20 }], []]));
    let (_, v) = call(&env, "POST", "/api/spell/suggest", Some(json!({ "lang": "it", "word": "citta" }))).await;
    assert_eq!(v["suggestions"][0], "città");

    // «Aggiungi al dizionario»: la parola non è più segnata.
    let (s, _) = call(&env, "POST", "/api/spell/words", Some(json!({ "word": "crudele" }))).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, v) = call(&env, "GET", "/api/spell/words", None).await;
    assert_eq!(v, json!({ "words": ["crudele"] }));
    let (_, v) = call(&env, "POST", "/api/spell/check", Some(texts)).await;
    assert_eq!(v["misses"][0], json!([]));
    let (s, _) = call(&env, "POST", "/api/spell/words", Some(json!({ "word": "due parole" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = call(&env, "POST", "/api/spell/words", Some(json!({ "word": "crudele", "add": false }))).await;
    assert_eq!(s, StatusCode::NO_CONTENT);

    // Togliere il dizionario.
    let (s, _) = call(&env, "DELETE", "/api/spell/dictionaries/it_IT", None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, v) = call(&env, "POST", "/api/spell/check", Some(json!({ "lang": "it", "texts": ["ciao"] }))).await;
    assert_eq!(v["dictionary"], Value::Null);
}

/// A book `[p"intro", h2"Uno", p"a", h2"Due", p"b"]` in a new space; returns space and book.
fn libro(e: &Env) -> (cs_model::Uuid, cs_model::Uuid) {
    use cs_model::{Block, Segment};
    let core = e.state.core();
    let me = cs_core::Actor::local();
    let s = core.create_space(&me, "Romanzo").unwrap().id;
    let p = |t: &str| Block::paragraph(vec![Segment::text(t)]);
    let h = |t: &str| Block::heading(2, vec![Segment::text(t)]);
    let n: cs_core::NewObject = serde_json::from_value(json!({ "type": "libro", "fields": { "titolo": "Il libro" } })).unwrap();
    let n = cs_core::NewObject { body: Some(vec![p("intro"), h("Uno"), p("a"), h("Due"), p("b")]), ..n };
    (s, core.create_object(&me, s, n).unwrap().object.id)
}

/// «Dividi…» from the API (6 dicembre 2026): the preview, then the split; the book has two
/// children and two open proposals.
#[tokio::test]
async fn dividere_dall_api() {
    let e = env();
    let (s, doc) = libro(&e);
    let url = format!("/api/spaces/{s}/objects/{doc}/dividi");
    let (st, pre) = call(&e, "POST", &url, Some(json!({ "anteprima": true }))).await;
    assert_eq!(st, StatusCode::OK, "{pre}");
    assert_eq!(pre["marcatori"], json!([["titolo:2", 2]]));
    assert_eq!(pre["marcatore"], json!("titolo:2"));
    assert_eq!(pre["pezzi"], json!([["Uno", 1], ["Due", 1]]));
    let (st, out) = call(&e, "POST", &url, Some(json!({ "marcatore": "titolo:2", "tipo": "capitolo" }))).await;
    assert_eq!(st, StatusCode::OK, "{out}");
    assert_eq!((out["figli"].as_array().unwrap().len(), out["proposte"].as_array().unwrap().len()), (2, 2));
    let (_, kids) = call(&e, "GET", &format!("/api/spaces/{s}/tree?parent={doc}"), None).await;
    assert_eq!(kids.as_array().unwrap().iter().map(|k| k["title"].as_str().unwrap()).collect::<Vec<_>>(), ["Uno", "Due"]);
    // Nei dettagli il collegamento porta il nome del figlio, non «l'elemento creato».
    let resp = raw(&e, "GET", &format!("/ui/spaces/{s}/objects/{doc}/details"), &[], Vec::new()).await;
    let html = String::from_utf8(resp.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(html.contains("Apri «Uno»"), "{html}");
    assert!(!html.contains("Apri l&#x27;elemento creato") && !html.contains("Apri l'elemento creato"), "{html}");
}

/// The tree rows say whether the type has a text (`data-has-text`): «Dividi…» in the ⋮ menu
/// only for those.
#[tokio::test]
async fn righe_dell_albero_con_il_testo() {
    let e = env();
    let (s, doc) = libro(&e);
    let core = e.state.core();
    let me = cs_core::Actor::local();
    let t = core.create_type(&me, "Fascicolo", None, false, None, vec![]).unwrap();
    let senza = core.create_object(&me, s, cs_core::NewObject { type_key: t.key.clone(), parent: None, position: None, fields: Default::default(), body: None, has_body: false }).unwrap().object.id;
    let resp = raw(&e, "GET", &format!("/ui/spaces/{s}/tree"), &[], Vec::new()).await;
    let html = String::from_utf8(resp.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    let row = |id: cs_model::Uuid| html.split("class=\"row\"").find(|r| r.contains(&format!("data-open=\"{id}\""))).unwrap().split('>').next().unwrap().to_owned();
    assert!(row(doc).contains("data-has-text"), "{}", row(doc));
    assert!(!row(senza).contains("data-has-text"), "{}", row(senza));
}

/// An invalid break, or a missing one when not previewing: 400 and nothing created.
#[tokio::test]
async fn dividere_marcatore_non_valido() {
    let e = env();
    let (s, doc) = libro(&e);
    let url = format!("/api/spaces/{s}/objects/{doc}/dividi");
    for body in [json!({ "marcatore": "titolo:9", "tipo": "capitolo" }), json!({ "tipo": "capitolo" }), json!({ "marcatore": "scena" })] {
        let (st, v) = call(&e, "POST", &url, Some(body.clone())).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{body} → {v}");
    }
    let (_, kids) = call(&e, "GET", &format!("/api/spaces/{s}/tree?parent={doc}"), None).await;
    assert!(kids.as_array().unwrap().is_empty());
}

/// In a space received as reader: 403 and no children.
#[tokio::test]
async fn dividere_da_lettore_no() {
    let e = env();
    let (s, doc) = libro(&e);
    e.state.core().set_remote_role(s, Some(cs_core::Role::Reader));
    let (st, v) = call(&e, "POST", &format!("/api/spaces/{s}/objects/{doc}/dividi"), Some(json!({ "marcatore": "titolo:2", "tipo": "capitolo" }))).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{v}");
    let (_, kids) = call(&e, "GET", &format!("/api/spaces/{s}/tree?parent={doc}"), None).await;
    assert!(kids.as_array().unwrap().is_empty());
}

/// Importing and splitting (6 dicembre 2026): every file is divided at its `##`; the pieces are
/// children of the chosen type, created directly (no proposals: there is no original to
/// compare with). An invalid break is a 400.
#[tokio::test]
async fn importare_e_dividere() {
    let e = env();
    let files = json!({"files": [
        {"path": "testi/Libro.md", "text": "# Libro\n\nIntro.\n\n## Uno\n\nPrimo.\n\n## Due\n\nSecondo.\n"}
    ]});
    let (_, a) = call(&e, "POST", "/api/import", Some(files.clone())).await;
    let id = a["id"].as_str().unwrap().to_owned();
    let (st, v) = call(&e, "POST", &format!("/api/import/{id}"), Some(json!({
        "target": "new_space", "name": "X", "file_type": "libro", "dividi": "titolo:9"
    }))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{v}");
    // Un tipo dei pezzi che non c'è, o senza testo: 400, e l'anteprima resta.
    for tipo in ["inesistente", "commento"] {
        let (st, v) = call(&e, "POST", &format!("/api/import/{id}"), Some(json!({
            "target": "new_space", "name": "X", "file_type": "libro", "dividi": "titolo:2", "tipo_pezzi": tipo
        }))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{tipo}: {v}");
    }
    // L'anteprima dei pezzi, senza consumare il piano.
    let (st, pre) = call(&e, "POST", &format!("/api/import/{id}/dividi"), Some(json!({"dividi": "titolo:2"}))).await;
    assert_eq!(st, StatusCode::OK, "{pre}");
    let libro = &pre["children"][0];
    assert_eq!(libro["title"], "Libro", "{pre}");
    let pezzi: Vec<&str> = libro["children"].as_array().unwrap().iter().map(|p| p["title"].as_str().unwrap()).collect();
    assert_eq!(pezzi, ["Uno", "Due"]);
    let (st, done) = call(&e, "POST", &format!("/api/import/{id}"), Some(json!({
        "target": "new_space", "name": "Testi", "file_type": "libro", "dividi": "titolo:2", "tipo_pezzi": "capitolo"
    }))).await;
    assert_eq!(st, StatusCode::OK, "{done}");
    let s = done["space"].as_str().unwrap().to_owned();
    let (_, roots) = call(&e, "GET", &format!("/api/spaces/{s}/tree"), None).await;
    assert_eq!((roots[0]["title"].as_str(), roots[0]["type"].as_str()), (Some("Libro"), Some("libro")));
    let libro = roots[0]["id"].as_str().unwrap().to_owned();
    let (_, kids) = call(&e, "GET", &format!("/api/spaces/{s}/tree?parent={libro}"), None).await;
    let kids: Vec<(&str, &str)> = kids.as_array().unwrap().iter().map(|k| (k["title"].as_str().unwrap(), k["type"].as_str().unwrap())).collect();
    assert_eq!(kids, vec![("Uno", "capitolo"), ("Due", "capitolo")]);
    let (_, obj) = call(&e, "GET", &format!("/api/spaces/{s}/objects/{libro}"), None).await;
    // Il primo `#` è già il titolo dell'oggetto (l'importazione lo toglie dal testo): resta l'introduzione.
    assert_eq!(obj["object"]["body"].as_array().unwrap().len(), 1, "nel libro resta l'introduzione: {obj}");
    let (_, comments) = call(&e, "GET", &format!("/api/spaces/{s}/objects/{libro}/comments"), None).await;
    assert!(comments.as_array().is_none_or(|c| c.is_empty()), "nessuna proposta: {comments}");
}

/// Revisione EN 1.1, nell'app: tutte le route con un corpo grande passano dal limite delle
/// richieste grandi. Con zero posti e un'attesa breve, un corpo senza lunghezza dichiarata
/// riceve 503; uno piccolo di lunghezza nota non aspetta (arriva al gestore).
#[tokio::test]
async fn richieste_grandi_nell_app() {
    let mut e = env();
    e.state = e.state.clone().with_richieste_grandi(0, Duration::from_millis(50));
    let (_, space) = call(&e, "POST", "/api/spaces", Some(json!({ "name": "Romanzo" }))).await;
    let space = space["id"].as_str().unwrap().to_owned();
    let manda = |uri: String, body: Body| {
        let st = e.state.clone();
        async move {
            let req = Request::post(uri)
                .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(body)
                .unwrap();
            let resp = router(st).oneshot(req).await.unwrap();
            let status = resp.status();
            let bytes = resp.into_body().collect().await.unwrap().to_bytes();
            (status, serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null))
        }
    };
    let a_pezzi = || Body::from_stream(futures_util::stream::iter([Ok::<_, std::io::Error>(axum::body::Bytes::from_static(b"{}"))]));
    let id = uuid::Uuid::now_v7();
    for uri in [
        "/api/import".to_owned(),
        format!("/api/import/uploads/{id}"),
        format!("/api/import/{id}/images"),
        format!("/api/spaces/{space}/pacchetto"),
        format!("/api/spaces/{space}/media"),
        "/api/export/caratteri".to_owned(),
    ] {
        let (s, v) = manda(uri.clone(), a_pezzi()).await;
        assert_eq!((s, v["error"].as_str()), (StatusCode::SERVICE_UNAVAILABLE, Some("busy")), "{uri}: {v}");
        let (s, v) = manda(uri.clone(), Body::from("{}")).await;
        assert_ne!(s, StatusCode::SERVICE_UNAVAILABLE, "{uri}: {v}");
    }
    // Le altre route non ne sanno niente.
    let (s, v) = manda("/api/spaces".to_owned(), a_pezzi()).await;
    assert_ne!(s, StatusCode::SERVICE_UNAVAILABLE, "{v}");
}

/// Revisione EN F7: con `--no-token` (nessun token) una pagina ricollegata a `127.0.0.1` dal
/// DNS di un altro sito manda `Origin` uguale a `Host` e prima passava. Ora senza token passa
/// solo un `Host` di loopback (`127.0.0.1`, `localhost`, `[::1]`, con qualsiasi porta).
#[tokio::test]
async fn senza_token_solo_host_locale() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path(), Box::new(AllowAll)).unwrap();
    let export = Arc::new(ExportConfig::new(dir.path().join("modelli"), false));
    let auth = AuthConfig { token: None, allowed_origins: AuthConfig::local_origins(4321) };
    let state = AppState::new(core, Arc::new(auth), export);
    let manda = |host: &'static str, origin: Option<&'static str>| {
        let state = state.clone();
        async move {
            let mut req = Request::get("/api/spaces").header(header::HOST, host);
            if let Some(o) = origin {
                req = req.header(header::ORIGIN, o);
            }
            router(state).oneshot(req.body(Body::empty()).unwrap()).await.unwrap().status()
        }
    };
    // Il DNS rebinding: Host e Origin del sito che attacca, uguali fra loro.
    assert_eq!(manda("evil.example", Some("http://evil.example")).await, StatusCode::FORBIDDEN);
    assert_eq!(manda("evil.example:4321", Some("http://evil.example:4321")).await, StatusCode::FORBIDDEN);
    assert_eq!(manda("evil.example", None).await, StatusCode::FORBIDDEN);
    // Un nome che comincia come un indirizzo locale non basta.
    assert_eq!(manda("127.0.0.1.evil.example", None).await, StatusCode::FORBIDDEN);
    assert_eq!(manda("localhost.evil.example:4321", None).await, StatusCode::FORBIDDEN);
    // Gli indirizzi locali, con qualsiasi porta.
    assert_eq!(manda("127.0.0.1:4321", Some("http://127.0.0.1:4321")).await, StatusCode::OK);
    assert_eq!(manda("localhost:5555", None).await, StatusCode::OK);
    assert_eq!(manda("LOCALHOST:4321", None).await, StatusCode::OK);
    assert_eq!(manda("[::1]:4321", None).await, StatusCode::OK);
    assert_eq!(manda("127.0.0.1", None).await, StatusCode::OK);
}
