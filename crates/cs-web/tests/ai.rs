//! The server AI (phase 11.1), tested against a fake Chat Completions service: configuration,
//! private dialogues, context-carrying messages, the saved answer, repeated submission, one
//! response at a time, stop and restart. No real network and no real keys are used.
#![cfg(feature = "ai")]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{header, Request, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use cs_core::{AllowAll, Core};
use cs_web::{router, AiRuntime, AppState, AuthConfig, ExportConfig};
use futures_util::StreamExt;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

const TOKEN: &str = "segreto";

/// The fake service state: it records every request it receives and a pause (in ms) between
/// the streamed words of a response. Shared through [`Arc`] so the tests can inspect the
/// received requests.
#[derive(Clone, Default)]
struct Finto {
    /// The requests received by the endpoint, in order.
    ricevute: Arc<Mutex<Vec<Value>>>,
    /// The pause in ms between the words of a response.
    pausa: Arc<Mutex<u64>>,
}

/// The fake Chat Completions endpoint: records the request and streams one word every `pausa`
/// ms, then a `finish_reason: stop` event with a usage report and `[DONE]`.
async fn completions(axum::extract::State(f): axum::extract::State<Finto>, Json(v): Json<Value>) -> Response {
    f.ricevute.lock().unwrap().push(v);
    let pausa = *f.pausa.lock().unwrap();
    let parole = ["Anna ", "è ", "la ", "protagonista."];
    let mut pezzi: Vec<String> =
        parole.iter().map(|p| format!("data: {}\n\n", json!({"choices":[{"delta":{"content":p}}]}))).collect();
    pezzi.push(format!(
        "data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
        json!({"choices":[{"delta":{},"finish_reason":"stop"}]}),
        json!({"choices":[],"usage":{"prompt_tokens":120,"completion_tokens":4,"cost":0.0002}})
    ));
    let s = futures_util::stream::iter(pezzi).then(move |p| async move {
        tokio::time::sleep(Duration::from_millis(pausa)).await;
        Ok::<_, std::convert::Infallible>(Bytes::from(p))
    });
    Response::builder().header("content-type", "text/event-stream").body(Body::from_stream(s)).unwrap()
}

/// Starts the fake Chat Completions service on a random local port; returns the fake state
/// and its base URL (`http://127.0.0.1:<port>/v1`). The server runs until the test process
/// ends.
async fn servizio() -> (Finto, String) {
    let f = Finto::default();
    let app = Router::new()
        .route("/v1/chat/completions", post(completions))
        .route("/v1/models", get(|| async { Json(json!({ "data": [{ "id": "finto-1" }] })) }))
        .with_state(f.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (f, format!("http://{addr}/v1"))
}

/// An app state with a fresh core, export config and AI runtime in `dir`. The auth accepts
/// the test token from any local origin.
fn stato(dir: &std::path::Path) -> AppState {
    let core = Core::open(dir, Box::new(AllowAll)).unwrap();
    let export = Arc::new(ExportConfig::new(dir.join("modelli"), false));
    let auth = AuthConfig { token: Some(TOKEN.into()), allowed_origins: AuthConfig::local_origins(4321) };
    AppState::new(core, Arc::new(auth), export).with_ai(AiRuntime::with_data_dir(dir))
}

/// Performs an authenticated request against the app router and returns the (status, JSON
/// body) pair; an empty body becomes `Value::Null`. Panics on a router or body error.
async fn call(st: &AppState, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri).header(header::AUTHORIZATION, format!("Bearer {TOKEN}"));
    let body = match body {
        Some(v) => {
            req = req.header(header::CONTENT_TYPE, "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let resp = router(st.clone()).oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap_or(Value::Null) })
}

/// Waits (polling every 20 ms, up to 4 seconds) until the dialogue has no running response
/// (no run in `in_coda`, `in_corso` or `in_arresto`), then returns the dialogue. Panics if it
/// never settles.
async fn fine(st: &AppState, url: &str) -> Value {
    for _ in 0..200 {
        let (_, d) = call(st, "GET", url, None).await;
        let attivo = d["runs"].as_array().unwrap().iter().any(|r| {
            matches!(r["stato"].as_str(), Some("in_coda" | "in_corso" | "in_arresto"))
        });
        if !attivo {
            return d;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("la risposta non finisce");
}

/// A full dialogue through the API with a fake Chat Completions service: configuration, the
/// per-dialogue engine and provider, context, the saved answer, duplicate sending (refused),
/// one response at a time (a `409` meanwhile), stop at mid-response, restart, and the privacy
/// of the dialogue list.
#[tokio::test(flavor = "multi_thread")]
async fn dialogo_con_un_modello_via_api() {
    let dir = tempfile::tempdir().unwrap();
    let (finto, url) = servizio().await;
    let st = stato(dir.path());

    // Configurazione: un fornitore senza chiave (come Ollama), i suoi modelli.
    let (s, v) = call(&st, "GET", "/api/ai/stato", None).await;
    assert_eq!((s, v["disponibile"].as_bool()), (StatusCode::OK, Some(true)));
    let cfg = json!({
        "fornitori": [{ "id": "finto", "nome": "Finto", "indirizzo": url }],
        "predefinito": { "motore": "finto", "modello": "finto-1" }
    });
    assert_eq!(call(&st, "PUT", "/api/ai/config", Some(cfg)).await.0, StatusCode::OK);
    let (_, v) = call(&st, "GET", "/api/ai/fornitori/finto/modelli", None).await;
    assert_eq!(v["modelli"], json!([{ "id": "finto-1" }]));
    let (_, v) = call(&st, "GET", "/api/ai/fornitori/finto/provider?modello=finto-1", None).await;
    assert_eq!(v["provider"], json!([]), "un servizio senza provider");
    let (_, v) = call(&st, "GET", "/api/ai/stato", None).await;
    assert_eq!(v["motori"][0]["chiave"], "nessuna");
    assert!(dir.path().join("ai/impostazioni.toml").exists());
    let bad = json!({ "fornitori": [{ "id": "x y", "nome": "X", "indirizzo": "ftp://a" }] });
    assert_eq!(call(&st, "PUT", "/api/ai/config", Some(bad)).await.0, StatusCode::BAD_REQUEST);

    // Uno spazio con istruzioni e una scena.
    let (_, sp) = call(&st, "POST", "/api/spaces", Some(json!({ "name": "Romanzo" }))).await;
    let space = sp["id"].as_str().unwrap().to_string();
    call(&st, "PUT", &format!("/api/spaces/{space}/ai"), Some(json!({ "istruzioni": "Prima persona." }))).await;
    let (_, o) = call(
        &st,
        "POST",
        &format!("/api/spaces/{space}/objects"),
        Some(json!({ "type": "scena", "fields": { "titolo": "Il rifugio" },
            "body": [{ "id": "01a1a240-0000-7000-8000-0000000000b1", "type": "paragraph", "content": [{ "text": "Anna entrò nel rifugio." }] }] })),
    )
    .await;
    let obj = o["object"]["id"].as_str().unwrap().to_string();

    // Un dialogo, un messaggio con l'oggetto come contesto.
    let (s, d) = call(&st, "POST", &format!("/api/spaces/{space}/ai/dialoghi"), Some(json!({ "titolo": "Anna" }))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(d["motore"], json!({ "motore": "finto", "modello": "finto-1" }));
    // Il provider si sceglie per il dialogo; cambiando modello si torna a nessun provider.
    let dlg0 = format!("/api/spaces/{space}/ai/dialoghi/{}", d["id"].as_str().unwrap());
    let (_, x) = call(&st, "PATCH", &dlg0, Some(json!({ "provider": "relace/fp4" }))).await;
    assert_eq!(x["motore"]["provider"], "relace/fp4");
    let (_, x) = call(&st, "PATCH", &dlg0, Some(json!({ "modello": "finto-2" }))).await;
    assert!(x["motore"]["provider"].is_null());
    // Il modello scelto in un dialogo diventa il predefinito dei dialoghi nuovi.
    let (_, nuovo) = call(&st, "POST", &format!("/api/spaces/{space}/ai/dialoghi"), None).await;
    assert_eq!(nuovo["motore"], json!({ "motore": "finto", "modello": "finto-2" }));
    call(&st, "DELETE", &format!("/api/spaces/{space}/ai/dialoghi/{}", nuovo["id"].as_str().unwrap()), None).await;
    call(&st, "PATCH", &dlg0, Some(json!({ "modello": "finto-1" }))).await;
    let dlg = format!("/api/spaces/{space}/ai/dialoghi/{}", d["id"].as_str().unwrap());
    let (_, stima) = call(
        &st,
        "POST",
        &format!("/api/spaces/{space}/ai/stima"),
        Some(json!({ "testo": "Chi è Anna?", "contesto": [{ "tipo": "oggetto", "id": obj }] })),
    )
    .await;
    assert!(stima["messaggio"].as_u64().unwrap() > 10, "{stima}");
    let msg = json!({ "testo": "Chi è Anna?", "contesto": [{ "tipo": "oggetto", "id": obj }], "richiesta": "r1" });
    let (s, inv) = call(&st, "POST", &format!("{dlg}/messaggi"), Some(msg.clone())).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{inv}");
    let d = fine(&st, &dlg).await;
    let msgs = d["messaggi"].as_array().unwrap();
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[1]["ruolo"], "assistente");
    assert_eq!(msgs[1]["testo"], "Anna è la protagonista.");
    assert_eq!(d["runs"][0]["stato"], "finito");
    assert_eq!(d["blocchi"]["b1"]["oggetto"].as_str(), Some(obj.as_str()), "gli id brevi letti dal modello");
    assert_eq!(d["blocchi"]["b1"]["blocco"], "01a1a240-0000-7000-8000-0000000000b1");
    assert_eq!(d["runs"][0]["uso"]["costo"]["valuta"], "USD");
    // Il modello ha ricevuto il prompt con le istruzioni, il testo con gli id brevi.
    let req = finto.ricevute.lock().unwrap()[0].clone();
    assert_eq!(req["model"], "finto-1");
    let sistema = req["messages"][0]["content"].as_str().unwrap();
    assert!(sistema.contains("«Romanzo»") && sistema.contains("Prima persona."), "{sistema}");
    let utente = req["messages"][1]["content"].as_str().unwrap();
    assert!(utente.starts_with("Chi è Anna?") && utente.contains("[b1] Anna entrò nel rifugio."), "{utente}");

    // Lo stesso invio ripetuto non riparte.
    let (s, inv) = call(&st, "POST", &format!("{dlg}/messaggi"), Some(msg)).await;
    assert_eq!((s, inv["ripetuto"].as_bool()), (StatusCode::OK, Some(true)));
    assert_eq!(finto.ricevute.lock().unwrap().len(), 1);

    // Il secondo messaggio porta la storia, e il registro: stesso id breve per lo stesso blocco.
    *finto.pausa.lock().unwrap() = 300;
    let (s, _) = call(&st, "POST", &format!("{dlg}/messaggi"), Some(json!({ "testo": "E poi?", "contesto": [{ "tipo": "oggetto", "id": obj }] }))).await;
    assert_eq!(s, StatusCode::ACCEPTED);
    // Una risposta per volta.
    let (s, e) = call(&st, "POST", &format!("{dlg}/messaggi"), Some(json!({ "testo": "Ancora" }))).await;
    assert_eq!(s, StatusCode::CONFLICT, "{e}");
    // Lo stop a metà: la risposta si ferma e il testo arrivato resta.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let (_, d) = call(&st, "GET", &dlg, None).await;
    assert!(d["parziale"].as_str().is_some_and(|p| p.starts_with("Anna")), "{}", d["parziale"]);
    assert_eq!(call(&st, "POST", &format!("{dlg}/ferma"), None).await.0, StatusCode::ACCEPTED);
    let d = fine(&st, &dlg).await;
    assert_eq!(d["runs"][1]["stato"], "fermato");
    let ultimo = d["messaggi"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(ultimo["ruolo"], "assistente");
    assert!(ultimo["testo"].as_str().unwrap().len() < "Anna è la protagonista.".len());
    let req2 = finto.ricevute.lock().unwrap()[1].clone();
    assert_eq!(req2["messages"].as_array().unwrap().len(), 4, "sistema, domanda, risposta, domanda");
    assert!(req2["messages"][3]["content"].as_str().unwrap().contains("[b1]"));

    // Elenco e privatezza: un altro dialogo id non esiste.
    let (_, l) = call(&st, "GET", &format!("/api/spaces/{space}/ai/dialoghi"), None).await;
    assert_eq!(l.as_array().unwrap().len(), 1);
    assert_eq!(l[0]["titolo"], "Anna");
    let (s, _) = call(&st, "GET", &format!("/api/spaces/{space}/ai/dialoghi/{}", cs_model::new_id()), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (_, d) = call(&st, "PATCH", &dlg, Some(json!({ "titolo": "Su Anna", "modello": "" }))).await;
    assert_eq!((d["titolo"].as_str(), d["motore"]["modello"].is_null()), (Some("Su Anna"), true));
    assert_eq!(call(&st, "DELETE", &dlg, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&st, "GET", &dlg, None).await.0, StatusCode::NOT_FOUND);
}

/// Without a configured engine or with a missing key, sending fails and nothing is saved: the
/// provider is reported `mancante`/not ready, and the message is refused without creating a
/// dialogue message.
#[tokio::test(flavor = "multi_thread")]
async fn senza_chiave_e_senza_motore() {
    let dir = tempfile::tempdir().unwrap();
    let st = stato(dir.path());
    let (_, sp) = call(&st, "POST", "/api/spaces", Some(json!({ "name": "R" }))).await;
    let space = sp["id"].as_str().unwrap().to_string();
    // Nessun motore configurato.
    let (s, e) = call(&st, "POST", &format!("/api/spaces/{space}/ai/dialoghi"), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{e}");
    // Un fornitore con la chiave in una variabile che non c'è: il messaggio non parte.
    let cfg = json!({ "fornitori": [{ "id": "or", "nome": "OpenRouter", "indirizzo": "https://openrouter.ai/api/v1",
        "chiave": { "env": "CS_CHIAVE_CHE_NON_CE" } }] });
    call(&st, "PUT", "/api/ai/config", Some(cfg)).await;
    let (_, v) = call(&st, "GET", "/api/ai/stato", None).await;
    assert_eq!((v["motori"][0]["chiave"].as_str(), v["motori"][0]["pronto"].as_bool()), (Some("mancante"), Some(false)));
    let (_, d) = call(&st, "POST", &format!("/api/spaces/{space}/ai/dialoghi"), None).await;
    let dlg = format!("/api/spaces/{space}/ai/dialoghi/{}", d["id"].as_str().unwrap());
    let (s, e) = call(&st, "POST", &format!("{dlg}/messaggi"), Some(json!({ "testo": "Ciao" }))).await;
    assert_eq!((s, e["error"].as_str()), (StatusCode::BAD_REQUEST, Some("missing_key")), "{e}");
    let (_, d) = call(&st, "GET", &dlg, None).await;
    assert!(d["messaggi"].as_array().unwrap().is_empty(), "senza chiave il messaggio non si salva");
}

/// In server mode without accounts the AI status endpoint stays protected: an unauthenticated
/// request is never answered (the full status is covered by the server-mode tests).
#[tokio::test(flavor = "multi_thread")]
async fn modalita_server_senza_ai() {
    let dir = tempfile::tempdir().unwrap();
    let users = Arc::new(cs_web::Users::open(dir.path()).unwrap());
    let st = stato(dir.path()).with_users(users);
    let resp = router(st.clone())
        .oneshot(Request::get("/api/ai/stato").body(Body::empty()).unwrap())
        .await
        .unwrap();
    // Senza account non si entra; lo stato completo si controlla nelle prove della modalità server.
    assert_ne!(resp.status(), StatusCode::OK);
}

/// A fake model that uses the tools: on the first round it comments and (when allowed)
/// proposes, on the second it answers with a summary. The exact tool calls depend on the
/// `tools` list the server sent.
async fn strumenti_finti(axum::extract::State(f): axum::extract::State<Finto>, Json(v): Json<Value>) -> Response {
    f.ricevute.lock().unwrap().push(v.clone());
    let msgs = v["messages"].as_array().unwrap();
    let nomi: Vec<&str> = v["tools"].as_array().map(|t| t.iter().filter_map(|x| x["function"]["name"].as_str()).collect()).unwrap_or_default();
    let mut eventi = Vec::new();
    if msgs.iter().any(|m| m["role"] == "tool") || nomi.is_empty() {
        eventi.push(json!({"choices":[{"delta":{"content":"Ho segnalato un punto."},"finish_reason":"stop"}]}));
    } else {
        let mut calls = vec![json!({"index":0,"id":"c1","function":{"name":"commenta","arguments":
            json!({"blocco":"b1","testo":"Che rifugio? Descrivilo.","citazione":"rifugio"}).to_string()}})];
        if nomi.contains(&"proponi_modifica") {
            calls.push(json!({"index":1,"id":"c2","function":{"name":"proponi_modifica","arguments":
                json!({"oggetto":"o1","modifiche":[{"azione":"modifica","blocco":"b1","testo":"Anna entrò piano nel rifugio."}]}).to_string()}}));
        }
        eventi.push(json!({"choices":[{"delta":{"tool_calls":calls},"finish_reason":"tool_calls"}]}));
    }
    let body: String = eventi.iter().map(|e| format!("data: {e}\n\n")).collect::<String>() + "data: [DONE]\n\n";
    Response::builder().header("content-type", "text/event-stream").body(Body::from(body)).unwrap()
}

/// The AI's comments and edit proposals: created from the model's tool calls, listed as
/// contributions of the dialogue, attributable (`via_ai`), applicable without changing the
/// text until accepted, and refused with `changed` when the text changed in the meantime
/// (unless forced).
#[tokio::test(flavor = "multi_thread")]
async fn commenti_e_proposte_dall_ai() {
    let dir = tempfile::tempdir().unwrap();
    let f = Finto::default();
    let app = Router::new().route("/v1/chat/completions", post(strumenti_finti)).with_state(f.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let st = stato(dir.path());
    call(&st, "PUT", "/api/ai/config", Some(json!({ "fornitori": [{ "id": "f", "nome": "Finto", "indirizzo": url }] }))).await;
    let (_, sp) = call(&st, "POST", "/api/spaces", Some(json!({ "name": "R" }))).await;
    let space = sp["id"].as_str().unwrap().to_string();
    let (_, o) = call(&st, "POST", &format!("/api/spaces/{space}/objects"), Some(json!({ "type": "scena", "fields": { "titolo": "Il rifugio" },
        "body": [{ "id": "01a1a240-0000-7000-8000-0000000000e1", "type": "paragraph", "content": [{ "text": "Anna entrò nel rifugio." }] }] }))).await;
    let obj = o["object"]["id"].as_str().unwrap().to_string();
    let (_, d) = call(&st, "POST", &format!("/api/spaces/{space}/ai/dialoghi"), Some(json!({ "modello": "m" }))).await;
    let dlg = format!("/api/spaces/{space}/ai/dialoghi/{}", d["id"].as_str().unwrap());
    let ctx = json!([{ "tipo": "oggetto", "id": obj }]);

    // Solo risposta: nessuno strumento al modello.
    call(&st, "POST", &format!("{dlg}/messaggi"), Some(json!({ "testo": "Com'è?", "contesto": ctx }))).await;
    fine(&st, &dlg).await;
    assert!(f.ricevute.lock().unwrap()[0].get("tools").is_none());

    // Commenti sì, modifiche no: un commento sull'intervallo citato, scritto dall'AI.
    call(&st, "POST", &format!("{dlg}/messaggi"), Some(json!({ "testo": "Rileggi", "contesto": ctx, "azioni": { "commenti": true } }))).await;
    let d = fine(&st, &dlg).await;
    assert_eq!(d["runs"][1]["stato"], "finito", "{}", d["runs"][1]);
    let r = f.ricevute.lock().unwrap()[1].clone();
    assert_eq!(r["tools"].as_array().unwrap().len(), 1);
    assert!(r["messages"][0]["content"].as_str().unwrap().contains("Non hai il permesso di proporre modifiche"));
    let (_, cs) = call(&st, "GET", &format!("/api/spaces/{space}/objects/{obj}/comments"), None).await;
    let c = &cs.as_array().unwrap()[0];
    assert_eq!(c["testo"], "Che rifugio? Descrivilo.");
    assert_eq!((c["from"].as_i64(), c["to"].as_i64()), (Some(15), Some(22)), "{c}");
    assert_eq!(c["via_ai"], "m (Finto)");
    assert_eq!(d["contributi"][0]["genere"], "commenti");
    assert_eq!(d["contributi"][0]["titolo"], "Il rifugio");
    assert_eq!(d["contributi"][0]["blocchi"], json!(["b1"]));

    // Anche le modifiche: un suggerimento da accettare, del dialogo, e il testo non cambia.
    call(&st, "POST", &format!("{dlg}/messaggi"), Some(json!({ "testo": "Migliora", "contesto": ctx, "azioni": { "commenti": true, "modifiche": true } }))).await;
    let d = fine(&st, &dlg).await;
    let proposte = d["contributi"].as_array().unwrap().iter().find(|c| c["genere"] == "proposte").unwrap().clone();
    let (_, cs) = call(&st, "GET", &format!("/api/spaces/{space}/objects/{obj}/comments"), None).await;
    let s = cs.as_array().unwrap().iter().find(|c| c["proposta"].is_object()).unwrap().clone();
    assert_eq!(s["id"], proposte["ids"][0]);
    assert_eq!(s["dialogo_ai"], d["id"]);
    let (_, ob) = call(&st, "GET", &format!("/api/spaces/{space}/objects/{obj}"), None).await;
    assert_eq!(ob["object"]["body"][0]["content"][0]["text"], "Anna entrò nel rifugio.");
    // Accettata: il testo cambia.
    let (s2, _) = call(&st, "POST", &format!("/api/spaces/{space}/suggestions/{}/accept", s["id"].as_str().unwrap()), None).await;
    assert_eq!(s2, StatusCode::OK);
    let (_, ob) = call(&st, "GET", &format!("/api/spaces/{space}/objects/{obj}"), None).await;
    assert_eq!(ob["object"]["body"][0]["content"][0]["text"], "Anna entrò piano nel rifugio.");
}

/// A model that doesn't support tools (like some Ollama models): with tools it answers 400;
/// without, it uses the fixed textual format (the `::: commento … :::` blocks).
async fn senza_strumenti(axum::extract::State(f): axum::extract::State<Finto>, Json(v): Json<Value>) -> Response {
    f.ricevute.lock().unwrap().push(v.clone());
    if v.get("tools").is_some() {
        return Response::builder()
            .status(400)
            .header("content-type", "application/json")
            .body(Body::from(json!({"error":{"message":"registry.ollama.ai/library/piccolo does not support tools"}}).to_string()))
            .unwrap();
    }
    let testo = "Due osservazioni.\n\n::: commento b1 «rifugio»\nQuale rifugio?\n:::\n::: modifica b1\nAnna entrò di corsa nel rifugio.\n:::\n";
    let e = json!({"choices":[{"delta":{"content":testo},"finish_reason":"stop"}]});
    Response::builder().header("content-type", "text/event-stream").body(Body::from(format!("data: {e}\n\ndata: [DONE]\n\n"))).unwrap()
}

/// Models without tools fall back to the fixed format: first with tools (a 400 makes the
/// server retry without them), then without, and the fixed blocks become comments and edit
/// proposals.
#[tokio::test(flavor = "multi_thread")]
async fn formato_fisso_per_i_modelli_senza_strumenti() {
    let dir = tempfile::tempdir().unwrap();
    let f = Finto::default();
    let app = Router::new().route("/v1/chat/completions", post(senza_strumenti)).with_state(f.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let st = stato(dir.path());
    call(&st, "PUT", "/api/ai/config", Some(json!({ "fornitori": [{ "id": "f", "nome": "Finto", "indirizzo": url }] }))).await;
    let (_, sp) = call(&st, "POST", "/api/spaces", Some(json!({ "name": "R" }))).await;
    let space = sp["id"].as_str().unwrap().to_string();
    let (_, o) = call(&st, "POST", &format!("/api/spaces/{space}/objects"), Some(json!({ "type": "scena", "fields": { "titolo": "Il rifugio" },
        "body": [{ "id": "01a1a240-0000-7000-8000-0000000000e1", "type": "paragraph", "content": [{ "text": "Anna entrò nel rifugio." }] }] }))).await;
    let obj = o["object"]["id"].as_str().unwrap().to_string();
    let (_, d) = call(&st, "POST", &format!("/api/spaces/{space}/ai/dialoghi"), Some(json!({ "modello": "piccolo" }))).await;
    let dlg = format!("/api/spaces/{space}/ai/dialoghi/{}", d["id"].as_str().unwrap());
    let ctx = json!([{ "tipo": "oggetto", "id": obj }]);
    let azioni = json!({ "commenti": true, "modifiche": true });
    call(&st, "POST", &format!("{dlg}/messaggi"), Some(json!({ "testo": "Rileggi", "contesto": ctx, "azioni": azioni }))).await;
    let d = fine(&st, &dlg).await;
    assert_eq!(d["runs"][0]["stato"], "finito", "{}", d["runs"][0]);
    {
        let r = f.ricevute.lock().unwrap();
        assert_eq!(r.len(), 2, "con gli strumenti, poi con il formato fisso");
        assert!(r[1]["messages"][0]["content"].as_str().unwrap().contains("::: commento b3"));
    }
    // Il testo salvato è senza i blocchi; i blocchi sono diventati commento e proposta.
    let risposta = d["messaggi"].as_array().unwrap().iter().rfind(|m| m["ruolo"] == "assistente").unwrap();
    assert_eq!(risposta["testo"], "Due osservazioni.");
    let (_, cs) = call(&st, "GET", &format!("/api/spaces/{space}/objects/{obj}/comments"), None).await;
    let cs = cs.as_array().unwrap();
    assert!(cs.iter().any(|c| c["testo"] == "Quale rifugio?" && c["from"] == 15));
    let s = cs.iter().find(|c| c["proposta"].is_object()).unwrap();
    assert_eq!(s["proposta"]["dopo"]["content"][0]["text"], "Anna entrò di corsa nel rifugio.");
    assert_eq!(d["contributi"].as_array().unwrap().len(), 2);
    // Il secondo messaggio va subito con il formato fisso.
    call(&st, "POST", &format!("{dlg}/messaggi"), Some(json!({ "testo": "Ancora", "contesto": ctx, "azioni": azioni }))).await;
    fine(&st, &dlg).await;
    assert_eq!(f.ricevute.lock().unwrap().len(), 3);
}

/// A model that proposes a new field and a new element: on the first round it emits the
/// `proponi_campo`/`proponi_oggetto` tool calls, on the second a short confirmation.
async fn campi_e_oggetti(axum::extract::State(f): axum::extract::State<Finto>, Json(v): Json<Value>) -> Response {
    f.ricevute.lock().unwrap().push(v.clone());
    let msgs = v["messages"].as_array().unwrap();
    let e = if msgs.iter().any(|m| m["role"] == "tool") {
        json!({"choices":[{"delta":{"content":"Fatto."},"finish_reason":"stop"}]})
    } else {
        json!({"choices":[{"delta":{"tool_calls":[
            {"index":0,"id":"c1","function":{"name":"proponi_campo","arguments": json!({"oggetto":"o1","campo":"titolo","valore":"La baita"}).to_string()}},
            {"index":1,"id":"c2","function":{"name":"proponi_oggetto","arguments": json!({"oggetto":"o1","tipo":"personaggio","campi":{"nome":"Anna"},"testo":["La protagonista."]}).to_string()}},
            {"index":2,"id":"c3","function":{"name":"proponi_campo","arguments": json!({"oggetto":"o9","campo":"titolo","valore":"x"}).to_string()}}
        ]},"finish_reason":"tool_calls"}]})
    };
    Response::builder().header("content-type", "text/event-stream").body(Body::from(format!("data: {e}\n\ndata: [DONE]\n\n"))).unwrap()
}

/// Field and element proposals from the AI: created via tool calls, applied (or refused with
/// a conflict when the field changed in the meantime, unless forced). A proposal for an
/// object that does not exist is recorded as a failed tool call.
#[tokio::test(flavor = "multi_thread")]
async fn proposte_di_campo_e_di_elemento_dall_ai() {
    let dir = tempfile::tempdir().unwrap();
    let f = Finto::default();
    let app = Router::new().route("/v1/chat/completions", post(campi_e_oggetti)).with_state(f.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let st = stato(dir.path());
    call(&st, "PUT", "/api/ai/config", Some(json!({ "fornitori": [{ "id": "f", "nome": "Finto", "indirizzo": url }] }))).await;
    let (_, sp) = call(&st, "POST", "/api/spaces", Some(json!({ "name": "R" }))).await;
    let space = sp["id"].as_str().unwrap().to_string();
    let (_, o) = call(&st, "POST", &format!("/api/spaces/{space}/objects"), Some(json!({ "type": "scena", "fields": { "titolo": "Il rifugio", "alias": ["Baita"] }, "body": [] }))).await;
    let obj = o["object"]["id"].as_str().unwrap().to_string();
    let (_, d) = call(&st, "POST", &format!("/api/spaces/{space}/ai/dialoghi"), Some(json!({ "modello": "m" }))).await;
    let dlg = format!("/api/spaces/{space}/ai/dialoghi/{}", d["id"].as_str().unwrap());
    call(&st, "POST", &format!("{dlg}/messaggi"), Some(json!({ "testo": "Sistema", "contesto": [{ "tipo": "oggetto", "id": obj }], "azioni": { "commenti": false, "modifiche": true } }))).await;
    let d = fine(&st, &dlg).await;
    let r = f.ricevute.lock().unwrap()[0].clone();
    let sistema = r["messages"][0]["content"].as_str().unwrap();
    assert!(sistema.contains("- personaggio («Personaggio»): campi nome (titolo)"), "{sistema}");
    assert!(r["messages"][1]["content"].as_str().unwrap().contains("alias: Baita"), "i campi nella lettura");
    assert!(d["strumenti"].as_array().unwrap().iter().any(|s| s["errore"] == true && s["nome"] == "proponi_campo"), "o9 non esiste");
    let (_, cs) = call(&st, "GET", &format!("/api/spaces/{space}/objects/{obj}/comments"), None).await;
    let cs = cs.as_array().unwrap();
    assert_eq!(cs.len(), 2);
    let campo = cs.iter().find(|c| c["proposta"]["azione"] == "campo").unwrap();
    assert_eq!((campo["proposta"]["valore_prima"].as_str(), campo["proposta"]["valore"].as_str()), (Some("Il rifugio"), Some("La baita")));
    let nuovo = cs.iter().find(|c| c["proposta"]["azione"] == "oggetto").unwrap();
    let (s1, _) = call(&st, "POST", &format!("/api/spaces/{space}/suggestions/{}/accept", nuovo["id"].as_str().unwrap()), None).await;
    assert_eq!(s1, StatusCode::OK);
    let (_, tree) = call(&st, "GET", &format!("/api/spaces/{space}/tree"), None).await;
    assert!(tree.to_string().contains("Anna"), "{tree}");
    // Il campo è cambiato nel frattempo: 409, poi accettato forzando.
    call(&st, "POST", &format!("/api/spaces/{space}/ops"), Some(json!({ "object": obj, "ops": [{ "op": "set_field", "field": "titolo", "value": "Rifugio" }] }))).await;
    let sid = campo["id"].as_str().unwrap();
    let (s2, e) = call(&st, "POST", &format!("/api/spaces/{space}/suggestions/{sid}/accept"), None).await;
    assert_eq!((s2, e["error"].as_str()), (StatusCode::CONFLICT, Some("changed")));
    let (s3, _) = call(&st, "POST", &format!("/api/spaces/{space}/suggestions/{sid}/accept"), Some(json!({ "forza": true }))).await;
    assert_eq!(s3, StatusCode::OK);
    let (_, ob) = call(&st, "GET", &format!("/api/spaces/{space}/objects/{obj}"), None).await;
    assert_eq!(ob["object"]["fields"]["titolo"], "La baita");
}

/// The fake ACP agent of `cs-ai` (built by `cargo test --workspace`), as a path next to the
/// test binary, or `None` if it was not built.
fn agente_finto() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.parent()?;
    let p = dir.join(format!("cs-ai-agente-finto{}", std::env::consts::EXE_SUFFIX));
    p.is_file().then(|| p.display().to_string())
}

/// The app binary `scrivistorie` (crate `cs-desktop`), which acts as the MCP bridge for the
/// agents, as a path next to the test binary, or `None` if it was not built.
fn app_desktop() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.parent()?;
    let p = dir.join(format!("scrivistorie{}", std::env::consts::EXE_SUFFIX));
    p.is_file().then(|| p.display().to_string())
}

/// An ACP agent over the MCP bridge: configured agents serve dialogues, the tools run with
/// the agent's permissions (a denied `Bash` is reported as an error and the model cannot
/// read/react to it), and `/mcp` stays protected outside the app's authentication.
#[tokio::test(flavor = "multi_thread")]
async fn agente_acp_con_il_server_mcp() {
    let (Some(finto), Some(ponte)) = (agente_finto(), app_desktop()) else {
        eprintln!("agente finto o app non costruiti: si prova con cargo test --workspace");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let st = stato(dir.path());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let rt = st.ai.clone().unwrap();
    rt.imposta_indirizzo(addr);
    rt.imposta_ponte(ponte.into());
    let app = router(st.clone());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let (s, _) = call(&st, "PUT", "/api/ai/config", Some(json!({ "agenti": [
        { "id": "finto", "nome": "Agente finto", "comando": finto, "ambiente": { "FINTO_HTTP": "0" } },
        { "id": "finto-http", "nome": "Agente finto HTTP", "comando": finto }
    ] }))).await;
    assert_eq!(s, StatusCode::OK);
    let (_, agenti) = call(&st, "GET", "/api/ai/agenti", None).await;
    let a = agenti.as_array().unwrap();
    assert!(a.iter().any(|x| x["id"] == "finto" && x["configurato"] == true && x["trovato"].is_string()));
    assert!(a.iter().any(|x| x["id"] == "claude-code" && x["comando"] == "claude-agent-acp" && x["configurato"] == false));
    let (_, m) = call(&st, "GET", "/api/ai/stato", None).await;
    assert!(m["motori"].as_array().unwrap().iter().any(|x| x["id"] == "finto" && x["tipo"] == "agente" && x["pronto"] == true));

    let (_, sp) = call(&st, "POST", "/api/spaces", Some(json!({ "name": "R" }))).await;
    let space = sp["id"].as_str().unwrap().to_string();
    let (_, o) = call(&st, "POST", &format!("/api/spaces/{space}/objects"), Some(json!({ "type": "scena", "fields": { "titolo": "Il rifugio" },
        "body": [{ "id": "01a1a240-0000-7000-8000-0000000000e1", "type": "paragraph", "content": [{ "text": "Anna entrò nel rifugio." }] }] }))).await;
    let obj = o["object"]["id"].as_str().unwrap().to_string();
    let ctx = json!([{ "tipo": "oggetto", "id": obj }]);
    for motore in ["finto", "finto-http"] {
        let (_, d) = call(&st, "POST", &format!("/api/spaces/{space}/ai/dialoghi"), Some(json!({ "motore": motore }))).await;
        let dlg = format!("/api/spaces/{space}/ai/dialoghi/{}", d["id"].as_str().unwrap());
        let (s, _) = call(&st, "POST", &format!("{dlg}/messaggi"), Some(json!({ "testo": "Rileggi [b1] e proponi", "contesto": ctx, "azioni": { "commenti": true, "modifiche": true } }))).await;
        assert_eq!(s, StatusCode::ACCEPTED);
        let d = fine(&st, &dlg).await;
        assert_eq!(d["runs"][0]["stato"], "finito", "{motore}: {}", d["runs"][0]);
        let risposta = d["messaggi"].as_array().unwrap().iter().rfind(|m| m["ruolo"] == "assistente").unwrap()["testo"].as_str().unwrap().to_string();
        assert!(risposta.contains("Commento: Commento aggiunto a b1."), "{motore}: {risposta}");
        assert!(risposta.contains("Proposta: 1 proposta creata"), "{motore}: {risposta}");
        assert!(risposta.contains("Permesso: no."), "{motore}: {risposta}");
        let righe = d["strumenti"].as_array().unwrap();
        assert!(righe.iter().any(|r| r["errore"] == true && r["riassunto"].as_str().unwrap().contains("permesso negato: Bash")), "{righe:?}");
        assert_eq!(righe.iter().filter(|r| r["nome"].as_str().unwrap().starts_with("Bash")).count(), 1, "una riga sola per il permesso negato");
        assert!(righe.iter().any(|r| r["nome"] == "commenta" && r["errore"] != true), "{righe:?}");
        assert_eq!(d["contributi"].as_array().unwrap().len(), 2);
    }
    let (_, cs) = call(&st, "GET", &format!("/api/spaces/{space}/objects/{obj}/comments"), None).await;
    assert!(cs.as_array().unwrap().iter().any(|c| c["via_ai"] == "Agente finto" && c["testo"] == "Dall'agente."));

    // /mcp: fuori dall'autenticazione dell'app, ma con il suo token e solo da locale.
    let client = cs_ai::reqwest::Client::new();
    let url = format!("http://{addr}/mcp");
    let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}});
    let r = client.post(&url).bearer_auth("sbagliato").json(&init).send().await.unwrap();
    assert_eq!(r.status(), 401);
    let r = client.post(&url).bearer_auth(TOKEN).json(&init).send().await.unwrap();
    assert_eq!(r.status(), 401, "il token dell'app non vale per MCP");
    let r = client.post(&url).header("host", "evil.example").json(&init).send().await.unwrap();
    assert_eq!(r.status(), 403);
    assert_eq!(client.get(&url).send().await.unwrap().status(), 405);
}

/// The tool calls of one response of the script: a list of (tool name, arguments).
type Passo = Vec<(&'static str, Value)>;

/// A model that follows a script: at each request it emits the next queued tool calls (while
/// any remain), then a fixed text answer. The script and the recorded requests are shared
/// through [`Arc`] so a test can set up and inspect them.
#[derive(Clone, Default)]
struct Copione {
    /// The requests received, in order.
    ricevute: Arc<Mutex<Vec<Value>>>,
    /// The remaining steps of the script: each request takes (and pops) the front one.
    passi: Arc<Mutex<std::collections::VecDeque<Passo>>>,
}

/// The scripted Chat Completions endpoint: records the request, emits the next queued tool
/// calls (each as a `tool_calls` delta) if any remain, otherwise a `"Letto."` text answer.
async fn segue_copione(axum::extract::State(c): axum::extract::State<Copione>, Json(v): Json<Value>) -> Response {
    c.ricevute.lock().unwrap().push(v);
    let e = match c.passi.lock().unwrap().pop_front() {
        Some(chiamate) => {
            let tc: Vec<Value> = chiamate
                .iter()
                .enumerate()
                .map(|(i, (n, a))| json!({ "index": i, "id": format!("c{i}"), "function": { "name": n, "arguments": a.to_string() } }))
                .collect();
            json!({"choices":[{"delta":{"tool_calls": tc},"finish_reason":"tool_calls"}]})
        }
        None => json!({"choices":[{"delta":{"content":"Letto."},"finish_reason":"stop"}]}),
    };
    Response::builder().header("content-type", "text/event-stream").body(Body::from(format!("data: {e}\n\ndata: [DONE]\n\n"))).unwrap()
}

/// The tool results of the last request to the model, in order: the trailing `role == "tool"`
/// messages of the last recorded request, as raw content strings.
fn risultati(c: &Copione) -> Vec<String> {
    let r = c.ricevute.lock().unwrap();
    r.last().unwrap()["messages"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .take_while(|m| m["role"] == "tool")
        .map(|m| m["content"].as_str().unwrap().to_string())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect()
}

/// Reading follows the permission: `nessuno` offers no reading tools, `collegati`, `genitore`,
/// `spazio` and `tutti` widen what the model can read (referenced, same chapter, same space,
/// all spaces — with read-only for the other spaces), and a refused access is reported back
/// to the model.
#[tokio::test(flavor = "multi_thread")]
async fn lettura_secondo_il_permesso() {
    let dir = tempfile::tempdir().unwrap();
    let c = Copione::default();
    let app = Router::new().route("/v1/chat/completions", post(segue_copione)).with_state(c.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let st = stato(dir.path());
    call(&st, "PUT", "/api/ai/config", Some(json!({ "fornitori": [{ "id": "f", "nome": "Finto", "indirizzo": url }] }))).await;
    let crea = |space: String, v: Value| {
        let st = st.clone();
        async move { let (s, r) = call(&st, "POST", &format!("/api/spaces/{space}/objects"), Some(v.clone())).await; r["object"]["id"].as_str().unwrap_or_else(|| panic!("{s} {r} {v}")).to_string() }
    };
    let (_, sp) = call(&st, "POST", "/api/spaces", Some(json!({ "name": "Romanzo" }))).await;
    let space = sp["id"].as_str().unwrap().to_string();
    let (_, sp2) = call(&st, "POST", "/api/spaces", Some(json!({ "name": "Appunti" }))).await;
    let altro = sp2["id"].as_str().unwrap().to_string();
    // Anna è citata nella scena; La valle sta nello stesso capitolo; il Segreto è altrove.
    let anna = crea(space.clone(), json!({ "type": "personaggio", "fields": { "nome": "Anna" },
        "body": [{ "id": "01a1a240-0000-7000-8000-000000000201", "type": "paragraph", "content": [{ "text": "Guida alpina, testarda." }] }] })).await;
    let cap = crea(space.clone(), json!({ "type": "capitolo", "fields": { "titolo": "Uno" } })).await;
    let scena = crea(space.clone(), json!({ "type": "scena", "parent": cap, "fields": { "titolo": "Il rifugio" },
        "body": [{ "id": "01a1a240-0000-7000-8000-000000000202", "type": "paragraph", "content": [{ "ref": anna, "anchor": "Anna" }, { "text": " entrò nel rifugio." }] }] })).await;
    crea(space.clone(), json!({ "type": "scena", "parent": cap, "fields": { "titolo": "La valle" },
        "body": [{ "id": "01a1a240-0000-7000-8000-000000000203", "type": "paragraph", "content": [{ "text": "La valle era bianca." }] }] })).await;
    crea(space.clone(), json!({ "type": "scena", "fields": { "titolo": "Il segreto" },
        "body": [{ "id": "01a1a240-0000-7000-8000-000000000204", "type": "paragraph", "content": [{ "text": "Nessuno sa del segreto." }] }] })).await;
    crea(altro.clone(), json!({ "type": "scena", "fields": { "titolo": "Lontano" },
        "body": [{ "id": "01a1a240-0000-7000-8000-000000000205", "type": "paragraph", "content": [{ "text": "Un appunto lontano." }] }] })).await;

    let ctx = json!([{ "tipo": "oggetto", "id": scena }]);
    let manda = |lettura: &'static str, passi: Vec<Vec<(&'static str, Value)>>| {
        let (st, c, space, ctx) = (st.clone(), c.clone(), space.clone(), ctx.clone());
        async move {
            *c.passi.lock().unwrap() = passi.into();
            let (_, d) = call(&st, "POST", &format!("/api/spaces/{space}/ai/dialoghi"), Some(json!({ "modello": "m" }))).await;
            let dlg = format!("/api/spaces/{space}/ai/dialoghi/{}", d["id"].as_str().unwrap());
            let azioni = json!({ "commenti": true, "lettura": lettura });
            let (s, _) = call(&st, "POST", &format!("{dlg}/messaggi"), Some(json!({ "testo": "Leggi", "contesto": ctx, "azioni": azioni }))).await;
            assert_eq!(s, StatusCode::ACCEPTED);
            fine(&st, &dlg).await
        }
    };
    let nomi = |c: &Copione| -> Vec<String> {
        let r = c.ricevute.lock().unwrap();
        r.last().unwrap()["tools"].as_array().map(|t| t.iter().map(|x| x["function"]["name"].as_str().unwrap().to_string()).collect()).unwrap_or_default()
    };

    // Nessun permesso: niente strumenti di lettura; se il modello ci prova, errore.
    manda("nessuno", vec![vec![("leggi", json!({ "oggetto": "o1" }))]]).await;
    assert!(!nomi(&c).contains(&"leggi".to_string()));
    assert!(risultati(&c)[0].contains("non ti permette di leggere"), "{:?}", risultati(&c));

    // Collegati: Anna sì (citata), La valle e il Segreto no.
    let d = manda("collegati", vec![
        vec![("collegati", json!({ "oggetto": "o1" })), ("cerca", json!({ "testo": "valle" })), ("cerca", json!({ "testo": "Anna" }))],
        vec![("leggi", json!({ "oggetto": "o2" })), ("albero", json!({})), ("cerca", json!({ "testo": "x", "spazio": "s1" }))],
    ]).await;
    assert!(nomi(&c).contains(&"leggi".to_string()) && nomi(&c).contains(&"cerca".to_string()));
    let r = {
        let v = c.ricevute.lock().unwrap();
        v[v.len() - 2].clone()
    };
    let primi: Vec<String> = r["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "tool").map(|m| m["content"].as_str().unwrap().to_string()).collect();
    assert!(primi[0].contains("- o2 · Personaggio · «Anna» (citato nel testo)"), "{primi:?}");
    assert!(primi[1].starts_with("Niente per «valle»"), "{primi:?}");
    assert!(primi[2].contains("«Anna»"), "{primi:?}");
    let r = risultati(&c);
    assert!(r[0].contains("Guida alpina, testarda."), "{r:?}");
    assert!(r[1].contains("Primo livello di questo spazio:") && r[1].contains("«Anna»") && r[1].contains("fuori da ciò che puoi leggere"), "{r:?}");
    assert!(!r[1].contains("Il segreto"));
    assert!(r[2].contains("puoi cercare solo in questo spazio"));
    let righe = d["strumenti"].as_array().unwrap();
    assert!(righe.iter().any(|x| x["riassunto"] == "ha letto «Anna»"), "{righe:?}");

    // Genitore: anche La valle (stesso capitolo), non il Segreto.
    manda("genitore", vec![vec![("cerca", json!({ "testo": "valle" })), ("cerca", json!({ "testo": "segreto" }))]]).await;
    let r = risultati(&c);
    assert!(r[0].contains("«La valle»"), "{r:?}");
    assert!(r[1].starts_with("Niente"), "{r:?}");

    // Spazio: anche il Segreto; l'altro spazio no.
    manda("spazio", vec![vec![("cerca", json!({ "testo": "segreto" })), ("albero", json!({ "spazio": "s1" }))]]).await;
    let r = risultati(&c);
    assert!(r[0].contains("«Il segreto»"), "{r:?}");
    assert!(r[1].contains("solo questo spazio"), "{r:?}");

    // Tutti: gli spazi, e un documento di un altro spazio, che si legge e non si commenta.
    manda("tutti", vec![
        vec![("albero", json!({})), ("cerca", json!({ "testo": "lontano", "spazio": "tutti" }))],
        vec![("leggi", json!({ "oggetto": "o5" }))],
        vec![("commenta", json!({ "blocco": "b2", "testo": "Bello." }))],
    ]).await;
    let r = c.ricevute.lock().unwrap().clone();
    let tool = |i: usize| -> Vec<String> { r[r.len() - 4 + i]["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "tool").map(|m| m["content"].as_str().unwrap().to_string()).collect() };
    let t1 = tool(1);
    assert!(t1[t1.len() - 2].contains("Spazi:") && t1[t1.len() - 2].contains("«Romanzo» (questo)") && t1[t1.len() - 2].contains("«Appunti»"), "{t1:?}");
    assert!(t1[t1.len() - 1].contains("- o5 · Scena · «Lontano»"), "{t1:?}");
    assert_eq!(t1[t1.len() - 1].matches("Lontano»").count(), 1, "un documento una volta sola");
    let t2 = tool(2);
    assert!(t2.last().unwrap().contains("Un appunto lontano.") && t2.last().unwrap().contains("si può solo leggere"), "{t2:?}");
    assert!(risultati(&c)[0].contains("altro spazio: si può solo leggere"), "{:?}", risultati(&c));
}

/// Tags and categories from the AI: without the permission the tool fails; with it, tags
/// apply to objects and categories are resolved by path or unique name (a missing one is
/// reported), and the contribution and the tag/category listings reflect the changes.
#[tokio::test(flavor = "multi_thread")]
async fn tag_e_categorie_dall_ai() {
    let dir = tempfile::tempdir().unwrap();
    let c = Copione::default();
    let app = Router::new().route("/v1/chat/completions", post(segue_copione)).with_state(c.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let st = stato(dir.path());
    call(&st, "PUT", "/api/ai/config", Some(json!({ "fornitori": [{ "id": "f", "nome": "Finto", "indirizzo": url }] }))).await;
    // Una categoria pubblica (in locale si è amministratori) e una personale.
    let (s, luoghi) = call(&st, "POST", "/api/categorie", Some(json!({ "nome": "Luoghi", "tipo": "pubblica" }))).await;
    assert_eq!(s, StatusCode::OK, "{luoghi}");
    let (_, monti) = call(&st, "POST", "/api/categorie", Some(json!({ "nome": "Montagna", "genitore": luoghi["id"], "tipo": "pubblica" }))).await;
    let (_, elenco) = call(&st, "GET", "/api/categorie", None).await;
    assert_eq!(elenco["amministratore"], true);
    assert!(elenco["categorie"].as_array().unwrap().iter().any(|x| x["nome"] == "Romanzo" && x["tipo"] == "sistema" && x["modificabile"] == true));
    let (_, sp) = call(&st, "POST", "/api/spaces", Some(json!({ "name": "Romanzo" }))).await;
    let space = sp["id"].as_str().unwrap().to_string();
    let (_, o) = call(&st, "POST", &format!("/api/spaces/{space}/objects"), Some(json!({ "type": "scena", "fields": { "titolo": "Il rifugio" },
        "body": [{ "id": "01a1a240-0000-7000-8000-0000000004a1", "type": "paragraph", "content": [{ "text": "La neve sul rifugio." }] }] }))).await;
    let obj = o["object"]["id"].as_str().unwrap().to_string();
    let ctx = json!([{ "tipo": "oggetto", "id": obj }]);
    let manda = |azioni: Value, passi: Vec<Passo>| {
        let (st, c, space, ctx) = (st.clone(), c.clone(), space.clone(), ctx.clone());
        async move {
            *c.passi.lock().unwrap() = passi.into();
            let (_, d) = call(&st, "POST", &format!("/api/spaces/{space}/ai/dialoghi"), Some(json!({ "modello": "m" }))).await;
            let dlg = format!("/api/spaces/{space}/ai/dialoghi/{}", d["id"].as_str().unwrap());
            call(&st, "POST", &format!("{dlg}/messaggi"), Some(json!({ "testo": "Etichetta", "contesto": ctx, "azioni": azioni }))).await;
            fine(&st, &dlg).await
        }
    };
    // Senza permesso: niente strumento; se ci prova, errore.
    manda(json!({}), vec![vec![("etichetta", json!({ "oggetto": "o1", "aggiungi_tag": ["neve"] }))]]).await;
    assert!(risultati(&c)[0].contains("non ha permesso"), "{:?}", risultati(&c));
    // Con il permesso: tag e categorie, per percorso o per nome unico.
    let d = manda(json!({ "etichette": true }), vec![
        vec![("etichetta", json!({ "oggetto": "o1", "aggiungi_categorie": ["Drago"] }))],
        vec![("etichetta", json!({ "oggetto": "o1", "aggiungi_tag": ["#Neve", "rifugi alpini", "neve"], "aggiungi_categorie": ["Luoghi > Montagna", "romanzo"] }))],
    ]).await;
    let sistema = c.ricevute.lock().unwrap().last().unwrap()["messages"][0]["content"].as_str().unwrap().to_string();
    assert!(sistema.contains("- Luoghi › Montagna") && sistema.contains("- Genere › Romanzo"), "{sistema}");
    let r = c.ricevute.lock().unwrap().clone();
    let primo: Vec<String> = r[r.len() - 2]["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "tool").map(|m| m["content"].as_str().unwrap().to_string()).collect();
    assert!(primo.last().unwrap().contains("«Drago» non esiste"), "{primo:?}");
    assert!(risultati(&c)[0].starts_with("Fatto: +#Neve, +#rifugi alpini, +Luoghi › Montagna, +Genere › Romanzo"), "{:?}", risultati(&c));
    let (_, ob) = call(&st, "GET", &format!("/api/spaces/{space}/objects/{obj}"), None).await;
    assert!(ob["object"].get("tag").is_none(), "i tag non stanno nell'oggetto");
    let (_, t) = call(&st, "GET", &format!("/api/spaces/{space}/objects/{obj}/tag"), None).await;
    assert_eq!(t, json!(["Neve", "rifugi alpini"]));
    assert_eq!(ob["object"]["categorie"].as_array().unwrap().len(), 2);
    assert!(ob["object"]["categorie"].as_array().unwrap().contains(&monti["id"]));
    let k = d["contributi"].as_array().unwrap().iter().find(|x| x["genere"] == "etichette").unwrap();
    assert_eq!(k["etichette"].as_array().unwrap().len(), 4);
    // Raggruppamenti: per tag e per categoria (anche dalla madre).
    let (_, t) = call(&st, "GET", "/api/tag", None).await;
    assert!(t.as_array().unwrap().iter().any(|x| x["tag"] == "Neve" && x["oggetti"] == 1));
    let (_, g) = call(&st, "GET", "/api/tag/oggetti?tag=neve", None).await;
    assert_eq!(g[0]["title"], "Il rifugio");
    let (_, g) = call(&st, "GET", &format!("/api/categorie/{}/oggetti?sotto=true", luoghi["id"].as_str().unwrap()), None).await;
    assert_eq!(g.as_array().unwrap().len(), 1);
}

/// The quick actions (phase 11.5): «Fix» on a selection becomes a proposal; a user command
/// with «Apply now» changes the text; `/command` in an existing dialogue; a chosen
/// destination (child, dialogue panel) overrides the command's default.
#[tokio::test(flavor = "multi_thread")]
async fn azioni_rapide_sulla_selezione() {
    let dir = tempfile::tempdir().unwrap();
    let c = Copione::default();
    let app = Router::new().route("/v1/chat/completions", post(segue_copione)).with_state(c.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let st = stato(dir.path());
    call(&st, "PUT", "/api/ai/config", Some(json!({ "fornitori": [{ "id": "f", "nome": "Finto", "indirizzo": url }], "predefinito": { "motore": "f", "modello": "m" } }))).await;
    let (_, sp) = call(&st, "POST", "/api/spaces", Some(json!({ "name": "R" }))).await;
    let space = sp["id"].as_str().unwrap().to_string();
    let blocco = "01a1a240-0000-7000-8000-0000000000e1";
    let (_, o) = call(&st, "POST", &format!("/api/spaces/{space}/objects"), Some(json!({ "type": "scena", "fields": { "titolo": "Il rifugio" },
        "body": [{ "id": blocco, "type": "paragraph", "content": [{ "text": "Anna entro nel rifugio." }] }] }))).await;
    let obj = o["object"]["id"].as_str().unwrap().to_string();
    let sel = json!([{ "tipo": "selezione", "oggetto": obj, "blocchi": [blocco], "testo": "Anna entro nel rifugio." }]);
    let correzione = || vec![("proponi_modifica", json!({"oggetto":"o1","modifiche":[{"azione":"modifica","blocco":"b1","testo":"Anna entrò nel rifugio."}]}))];

    // I comandi predefiniti.
    let (s, cmd) = call(&st, "GET", "/api/ai/comandi", None).await;
    assert_eq!(s, StatusCode::OK);
    let ids: Vec<&str> = cmd.as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["correggi", "riscrivi", "accorcia", "allunga", "continua", "traduci", "riassumi"]);

    // Correggi: un dialogo nuovo, la selezione nel messaggio, una proposta; il testo non cambia.
    c.passi.lock().unwrap().push_back(correzione());
    let (s, r) = call(&st, "POST", &format!("/api/spaces/{space}/ai/azioni"), Some(json!({ "comando": "correggi", "contesto": sel }))).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{r}");
    let dlg = format!("/api/spaces/{space}/ai/dialoghi/{}", r["dialogo"].as_str().unwrap());
    let d = fine(&st, &dlg).await;
    assert_eq!(d["titolo"], "Correggi · Il rifugio");
    assert_eq!(d["runs"][0]["stato"], "finito", "{}", d["runs"][0]);
    assert!(d["messaggi"][0]["per_il_modello"].as_str().unwrap().contains("testo selezionato: «Anna entro nel rifugio.»"), "{}", d["messaggi"][0]);
    assert!(d["messaggi"][0]["testo"].as_str().unwrap().starts_with("Correggi"));
    let strumenti: Vec<String> = {
        let r = c.ricevute.lock().unwrap();
        r[0]["tools"].as_array().unwrap().iter().map(|t| t["function"]["name"].as_str().unwrap().to_string()).collect()
    };
    assert!(strumenti.contains(&"proponi_modifica".to_string()) && !strumenti.contains(&"commenta".to_string()), "{strumenti:?}");
    assert_eq!(d["contributi"][0]["genere"], "proposte");
    let (_, ob) = call(&st, "GET", &format!("/api/spaces/{space}/objects/{obj}"), None).await;
    assert_eq!(ob["object"]["body"][0]["content"][0]["text"], "Anna entro nel rifugio.");

    // Traduci chiede la lingua.
    let (s, _) = call(&st, "POST", &format!("/api/spaces/{space}/ai/azioni"), Some(json!({ "comando": "traduci", "contesto": sel }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = call(&st, "POST", &format!("/api/spaces/{space}/ai/azioni"), Some(json!({ "comando": "nessuno", "contesto": sel }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // Un comando dell'utente che applica subito: il testo cambia.
    call(&st, "PUT", "/api/ai/config", Some(json!({ "fornitori": [{ "id": "f", "nome": "Finto", "indirizzo": url }], "predefinito": { "motore": "f", "modello": "m" },
        "comandi": [{ "id": "sistema", "nome": "Sistema", "istruzione": "Sistema gli accenti: {selezione}", "destinazione": "applica" }] }))).await;
    c.passi.lock().unwrap().push_back(correzione());
    let (_, r) = call(&st, "POST", &format!("/api/spaces/{space}/ai/azioni"), Some(json!({ "comando": "sistema", "contesto": sel }))).await;
    let d = fine(&st, &format!("/api/spaces/{space}/ai/dialoghi/{}", r["dialogo"].as_str().unwrap())).await;
    assert_eq!(d["messaggi"][0]["testo"].as_str().unwrap().lines().next().unwrap(), "Sistema gli accenti: Anna entro nel rifugio.");
    assert_eq!(d["contributi"][0]["genere"], "applicate", "{}", d["contributi"]);
    let (_, ob) = call(&st, "GET", &format!("/api/spaces/{space}/objects/{obj}"), None).await;
    assert_eq!(ob["object"]["body"][0]["content"][0]["text"], "Anna entrò nel rifugio.");

    // `/sistema` in un dialogo che c'è già.
    c.passi.lock().unwrap().push_back(vec![]);
    let (s, _) = call(&st, "POST", &format!("{dlg}/messaggi"), Some(json!({ "testo": "", "comando": "/sistema", "contesto": sel }))).await;
    assert_eq!(s, StatusCode::ACCEPTED);
    let d = fine(&st, &dlg).await;
    assert!(d["messaggi"].as_array().unwrap().iter().any(|m| m["testo"].as_str().unwrap_or_default().starts_with("Sistema gli accenti")));

    // Il risultato scelto nel menu, al posto di quello del comando: un documento figlio...
    c.passi.lock().unwrap().push_back(vec![("proponi_oggetto", json!({"oggetto":"o1","tipo":"scena","posizione":"dentro",
        "campi":{"titolo":"In inglese"},"testo":["Anna entered the shelter."]}))]);
    let (s, r) = call(&st, "POST", &format!("/api/spaces/{space}/ai/azioni"),
        Some(json!({ "comando": "sistema", "contesto": sel, "destinazione": "figlio" }))).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{r}");
    let d = fine(&st, &format!("/api/spaces/{space}/ai/dialoghi/{}", r["dialogo"].as_str().unwrap())).await;
    let m = d["messaggi"][0]["testo"].as_str().unwrap();
    assert!(m.contains("`proponi_oggetto`") && m.contains("tipo \"scena\"") && !m.contains("`proponi_modifica`"), "{m}");
    assert_eq!(d["contributi"][0]["genere"], "creati", "{}", d["contributi"]);
    let (_, figli) = call(&st, "GET", &format!("/api/spaces/{space}/tree?parent={obj}"), None).await;
    assert_eq!(figli[0]["title"], "In inglese");
    assert_eq!(figli[0]["id"], d["contributi"][0]["ids"][0]);
    let (_, ob) = call(&st, "GET", &format!("/api/spaces/{space}/objects/{obj}"), None).await;
    assert_eq!(ob["object"]["body"][0]["content"][0]["text"], "Anna entrò nel rifugio.", "il testo non cambia");

    // ... o solo la risposta nel dialogo: nessuno strumento.
    let prima = c.ricevute.lock().unwrap().len();
    let (_, r) = call(&st, "POST", &format!("/api/spaces/{space}/ai/azioni"),
        Some(json!({ "comando": "sistema", "contesto": sel, "destinazione": "pannello" }))).await;
    let d = fine(&st, &format!("/api/spaces/{space}/ai/dialoghi/{}", r["dialogo"].as_str().unwrap())).await;
    assert!(d["messaggi"][0]["testo"].as_str().unwrap().ends_with("Rispondi qui, senza cambiare il testo."));
    assert!(c.ricevute.lock().unwrap()[prima].get("tools").is_none());
}

/// The consumption register and the spending limits (phase 11.6): the per-dialogue and daily
/// limits stop further messages (`limite_spesa`/`CONFLICT`) and the `/api/ai/consumi` report
/// sums calls, tokens and cost per space.
#[tokio::test(flavor = "multi_thread")]
async fn consumi_e_limiti_di_spesa() {
    let dir = tempfile::tempdir().unwrap();
    let (_f, url) = servizio().await;
    let st = stato(dir.path());
    call(&st, "PUT", "/api/ai/config", Some(json!({ "fornitori": [{ "id": "f", "nome": "Finto", "indirizzo": url }],
        "limiti": { "spesa_dialogo": 0.0003 } }))).await;
    let (_, sp) = call(&st, "POST", "/api/spaces", Some(json!({ "name": "Romanzo" }))).await;
    let space = sp["id"].as_str().unwrap().to_string();
    let (_, d) = call(&st, "POST", &format!("/api/spaces/{space}/ai/dialoghi"), Some(json!({ "modello": "m" }))).await;
    let dlg = format!("/api/spaces/{space}/ai/dialoghi/{}", d["id"].as_str().unwrap());
    for atteso in [StatusCode::ACCEPTED, StatusCode::ACCEPTED, StatusCode::CONFLICT] {
        let (s, r) = call(&st, "POST", &format!("{dlg}/messaggi"), Some(json!({ "testo": "Chi è?", "contesto": [] }))).await;
        assert_eq!(s, atteso, "{r}");
        if s == StatusCode::CONFLICT {
            assert_eq!(r["error"], "limite_spesa", "{r}");
        }
        fine(&st, &dlg).await;
    }
    let (s, c) = call(&st, "GET", "/api/ai/consumi", None).await;
    assert_eq!(s, StatusCode::OK, "{c}");
    let romanzo = c["spazi"].as_array().unwrap().iter().find(|x| x["nome"] == "Romanzo").unwrap().clone();
    assert_eq!(romanzo["totale"]["chiamate"], 2, "{c}");
    assert_eq!(romanzo["totale"]["token_in"], 240);
    assert!((romanzo["totale"]["costo"].as_f64().unwrap() - 0.0004).abs() < 1e-9);
    assert_eq!(c["ultime"].as_array().unwrap().len(), 2);
    assert_eq!(c["giorni"].as_array().unwrap().len(), 1);

    // Il limite del giorno vale anche per un dialogo nuovo.
    call(&st, "PUT", "/api/ai/config", Some(json!({ "fornitori": [{ "id": "f", "nome": "Finto", "indirizzo": url }],
        "limiti": { "spesa_giorno": 0.0004 } }))).await;
    let (_, d) = call(&st, "POST", &format!("/api/spaces/{space}/ai/dialoghi"), Some(json!({ "modello": "m" }))).await;
    let (s, _) = call(&st, "POST", &format!("/api/spaces/{space}/ai/dialoghi/{}/messaggi", d["id"].as_str().unwrap()), Some(json!({ "testo": "Ancora", "contesto": [] }))).await;
    assert_eq!(s, StatusCode::CONFLICT);
}

/// Recursively checks whether any file under `dir` contains `needle` as bytes; used to verify
/// what is (or is not) stored in clear text.
fn grep(dir: &std::path::Path, needle: &str) -> bool {
    std::fs::read_dir(dir).into_iter().flatten().flatten().any(|e| {
        let p = e.path();
        if p.is_dir() {
            grep(&p, needle)
        } else {
            std::fs::read(&p).unwrap_or_default().windows(needle.len()).any(|w| w == needle.as_bytes())
        }
    })
}

/// AI in encrypted spaces: with consent the dialogues run and stay encrypted on disk (even
/// the ones created before the space was encrypted); they lock with the space, come back in
/// clear when decrypted, and are refused until consent is given.
#[tokio::test(flavor = "multi_thread")]
async fn l_ai_negli_spazi_cifrati() {
    let dir = tempfile::tempdir().unwrap();
    let (finto, url) = servizio().await;
    let st = stato(dir.path()).with_crypto(cs_web::cifratura::CryptoState::new(dir.path().join("config").join("portachiavi.json")));
    let cfg = json!({
        "fornitori": [{ "id": "finto", "nome": "Finto", "indirizzo": url }],
        "predefinito": { "motore": "finto", "modello": "finto-1" }
    });
    assert_eq!(call(&st, "PUT", "/api/ai/config", Some(cfg)).await.0, StatusCode::OK);
    let pw = "la neve sul tetto della baita";
    assert_eq!(call(&st, "POST", "/api/portachiavi", Some(json!({ "password": pw, "password2": pw }))).await.0, StatusCode::OK);

    // Uno spazio normale con un dialogo già fatto: poi diventa cifrato.
    let (_, sp) = call(&st, "POST", "/api/spaces", Some(json!({ "name": "Diario" }))).await;
    let space = sp["id"].as_str().unwrap().to_string();
    let (_, o) = call(
        &st,
        "POST",
        &format!("/api/spaces/{space}/objects"),
        Some(json!({ "type": "scena", "fields": { "titolo": "La lettera" },
            "body": [{ "id": "01a1a240-0000-7000-8000-0000000000b1", "type": "paragraph", "content": [{ "text": "Anna nascose la lettera nel cassetto." }] }] })),
    )
    .await;
    let obj = o["object"]["id"].as_str().unwrap().to_string();
    let (_, d) = call(&st, "POST", &format!("/api/spaces/{space}/ai/dialoghi"), Some(json!({ "titolo": "Il cassetto segreto" }))).await;
    let dlg = format!("/api/spaces/{space}/ai/dialoghi/{}", d["id"].as_str().unwrap());
    let ai_dir = dir.path().join("ai").join("dialoghi");
    assert!(grep(&ai_dir, "cassetto segreto"), "in uno spazio normale i dialoghi sono in chiaro");
    let (s, v) = call(&st, "POST", &format!("/api/spaces/{space}/cifra"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(!grep(&ai_dir, "cassetto segreto"), "cifrato lo spazio, anche i dialoghi che c'erano");

    // Senza consenso l'AI non lavora; con il consenso sì, e i dialoghi restano cifrati.
    let (s, v) = call(&st, "GET", &format!("/api/spaces/{space}/ai/dialoghi"), None).await;
    assert_eq!((s, v["error"].as_str()), (StatusCode::CONFLICT, Some("ai_cifrato")));
    let (_, v) = call(&st, "GET", &format!("/api/spaces/{space}/ai/consenso"), None).await;
    assert_eq!(v["consenso"], json!(false));
    let (s, v) = call(&st, "PUT", &format!("/api/spaces/{space}/ai/consenso"), Some(json!({ "consenso": true }))).await;
    assert_eq!((s, &v["consenso"]), (StatusCode::OK, &json!(true)));
    let (s, v) = call(&st, "GET", &format!("/api/spaces/{space}/ai/dialoghi"), None).await;
    assert_eq!((s, v[0]["titolo"].as_str()), (StatusCode::OK, Some("Il cassetto segreto")), "{v}");
    let msg = json!({ "testo": "Dov'è la lettera?", "contesto": [{ "tipo": "oggetto", "id": obj }] });
    let (s, inv) = call(&st, "POST", &format!("{dlg}/messaggi"), Some(msg)).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{inv}");
    let d = fine(&st, &dlg).await;
    assert_eq!(d["messaggi"][1]["testo"], "Anna è la protagonista.");
    let utente = finto.ricevute.lock().unwrap()[0]["messages"][1]["content"].as_str().unwrap().to_owned();
    assert!(utente.contains("nel cassetto"), "il modello ha letto il testo dello spazio cifrato: {utente}");
    for parola in ["cassetto", "Dov'è la lettera", "protagonista"] {
        assert!(!grep(&ai_dir, parola), "«{parola}» non è in chiaro nei dialoghi");
        assert!(!grep(&dir.path().join("ai"), parola), "«{parola}» non è in chiaro nella cartella dell'AI");
    }

    // Bloccato lo spazio, i dialoghi non si vedono; riaperto, sì.
    assert_eq!(call(&st, "POST", &format!("/api/spaces/{space}/blocca"), None).await.0, StatusCode::NO_CONTENT);
    let (s, _) = call(&st, "GET", &dlg, None).await;
    assert_eq!(s, StatusCode::LOCKED);
    assert_eq!(call(&st, "POST", "/api/portachiavi/apri", Some(json!({ "password": pw }))).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&st, "POST", &format!("/api/spaces/{space}/apri"), None).await.0, StatusCode::NO_CONTENT);
    let (s, d) = call(&st, "GET", &dlg, None).await;
    assert_eq!((s, d["messaggi"].as_array().map(|m| m.len())), (StatusCode::OK, Some(2)), "{d}");

    // Tolto il consenso, di nuovo fuori; tolta la cifratura, i dialoghi tornano in chiaro.
    call(&st, "PUT", &format!("/api/spaces/{space}/ai/consenso"), Some(json!({ "consenso": false }))).await;
    let (s, _) = call(&st, "GET", &dlg, None).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, v) = call(&st, "POST", &format!("/api/spaces/{space}/decifra"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(grep(&ai_dir, "cassetto segreto"));
    let (s, d) = call(&st, "GET", &dlg, None).await;
    assert_eq!((s, d["messaggi"].as_array().map(|m| m.len())), (StatusCode::OK, Some(2)), "{d}");
}
