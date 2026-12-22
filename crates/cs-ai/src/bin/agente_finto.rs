//! A fake ACP agent, for the automated tests (no network nor key needed).
//!
//! It speaks ACP v1 over stdin and stdout and uses the MCP server it receives in
//! `session/new` (HTTP or stdio). What it does depends on the prompt:
//! - it reads the MCP tools; if the prompt contains `[b1]` and there is a `commenta` tool,
//!   it comments on `b1` (asking permission first, as real agents do);
//! - with "proponi" it proposes an edit of `b1`;
//! - it always asks permission for a terminal command and reports what it received;
//! - with "lento" it leaves a child process alive (its pid in `FINTO_PID`), ignores
//!   `session/cancel` and keeps writing.
//!
//! Variables: `FINTO_HTTP=0` to declare only MCP over stdio; `FINTO_ACCESSO=1` to ask for
//! access in `session/new`; `FINTO_PID` the file where to write the child's pid;
//! `FINTO_CARICA=1` to declare `loadSession` (the session is a file in the folder: it is
//! resumed with `session/load`, replaying a piece of history).

use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

/// The agent state of one ACP conversation: incoming JSON-RPC and its message bookkeeping.
struct Agente {
    /// Incoming JSON-RPC messages read from stdin.
    rx: mpsc::Receiver<Value>,
    /// Counter of the requests made to the client: their id is 1000 plus this.
    prossimo: u64,
    /// Whether a `session/cancel` has been received.
    annullato: bool,
}

/// Writes a JSON-RPC line to stdout and flushes.
async fn scrivi(v: Value) {
    let mut out = tokio::io::stdout();
    let _ = out.write_all(format!("{v}\n").as_bytes()).await;
    let _ = out.flush().await;
}

impl Agente {
    /// Sends a `session/update` with the given update.
    async fn aggiorna(&self, sessione: &str, update: Value) {
        scrivi(json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": sessione, "update": update } })).await;
    }

    /// Appends a text chunk to the answer ("says" something).
    ///
    /// Sends an `agent_message_chunk` update with the given text as a text chunk.
    async fn dice(&self, sessione: &str, t: &str) {
        self.aggiorna(
            sessione,
            json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": t } }),
        )
        .await;
    }

    /// A request to the client; meanwhile notifications (`session/cancel`) are noted.
    ///
    /// Sends a request with an increasing id and waits for its matching result, setting
    /// `annullato` whenever a `session/cancel` arrives. Returns the response result, or
    /// `Value::Null` if the response never comes or the channel closes.
    async fn chiedi(&mut self, metodo: &str, params: Value) -> Value {
        let id = 1000 + self.prossimo;
        self.prossimo += 1;
        scrivi(json!({ "jsonrpc": "2.0", "id": id, "method": metodo, "params": params })).await;
        while let Some(m) = self.rx.recv().await {
            if m.get("id").and_then(Value::as_u64) == Some(id) && m.get("method").is_none() {
                return m.get("result").cloned().unwrap_or(Value::Null);
            }
            if m.get("method").and_then(Value::as_str) == Some("session/cancel") {
                self.annullato = true;
            }
        }
        Value::Null
    }
}

/// The MCP client: HTTP or stdio, as the configuration says.
enum Mcp {
    /// JSON-RPC over a POST to the server's URL, with an optional bearer header.
    Http { url: String, auth: String, client: reqwest::Client },
    /// JSON-RPC over stdin/stdout of a spawned process.
    Stdio(Box<Stdio>),
}

/// A spawned MCP server process with piped stdin and stdout.
struct Stdio {
    /// Where the requests are written.
    stdin: tokio::process::ChildStdin,
    /// The lines of the answers.
    righe: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    /// The process, kept here because dropping it would kill it.
    _figlio: tokio::process::Child,
}

impl Mcp {
    /// Builds the MCP client from the server configuration: HTTP or stdio.
    ///
    /// With an `url` in the config an HTTP client is returned (taking the `Authorization`
    /// header, if any); otherwise the `command` is spawned with `args` and `env` from the
    /// config. Panics if the stdio child cannot be spawned or its pipes taken.
    fn da(cfg: &Value) -> Mcp {
        if let Some(url) = cfg.get("url").and_then(Value::as_str) {
            let auth = cfg["headers"]
                .as_array()
                .and_then(|h| h.iter().find(|x| x["name"] == "Authorization"))
                .and_then(|x| x["value"].as_str())
                .unwrap_or_default();
            return Mcp::Http { url: url.into(), auth: auth.into(), client: reqwest::Client::new() };
        }
        let mut c = tokio::process::Command::new(cfg["command"].as_str().unwrap_or_default());
        for a in cfg["args"].as_array().into_iter().flatten() {
            c.arg(a.as_str().unwrap_or_default());
        }
        for e in cfg["env"].as_array().into_iter().flatten() {
            c.env(e["name"].as_str().unwrap_or_default(), e["value"].as_str().unwrap_or_default());
        }
        let mut f = c
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .expect("ponte MCP");
        let stdin = f.stdin.take().unwrap();
        let righe = BufReader::new(f.stdout.take().unwrap()).lines();
        Mcp::Stdio(Box::new(Stdio { stdin, righe, _figlio: f }))
    }

    /// Sends one JSON-RPC request to the MCP server and returns its response.
    ///
    /// Over HTTP the request is a POST with the bearer auth; failures produce a JSON-RPC
    /// error object. Over stdio it is one line written to the child, and the next line read
    /// is the response. Returns `Value::Null` when the response cannot be parsed.
    async fn rpc(&mut self, id: u64, metodo: &str, params: Value) -> Value {
        let m = json!({ "jsonrpc": "2.0", "id": id, "method": metodo, "params": params });
        match self {
            Mcp::Http { url, auth, client } => {
                let r =
                    client.post(url.as_str()).header("Authorization", auth.as_str()).json(&m).send().await;
                match r {
                    Ok(r) if r.status().is_success() => r.json().await.unwrap_or(Value::Null),
                    Ok(r) => json!({ "error": { "message": format!("HTTP {}", r.status()) } }),
                    Err(e) => json!({ "error": { "message": e.to_string() } }),
                }
            }
            Mcp::Stdio(s) => {
                let Stdio { stdin, righe, .. } = s.as_mut();
                let _ = stdin.write_all(format!("{m}\n").as_bytes()).await;
                let _ = stdin.flush().await;
                match righe.next_line().await {
                    Ok(Some(l)) => serde_json::from_str(&l).unwrap_or(Value::Null),
                    _ => json!({ "error": { "message": "ponte chiuso" } }),
                }
            }
        }
    }
}

/// Handles one `session/prompt`: describes the MCP tools, comments or proposes when the
/// prompt asks, requests permission for a terminal command, and on "lento" loops forever
/// ignoring `session/cancel`.
///
/// The returned value is the `session/prompt` result, answering `cancelled` when a cancel
/// arrived, `end_turn` otherwise.
async fn prompt(a: &mut Agente, sessione: &str, testo: &str, mcp_cfg: &Value) -> Value {
    a.aggiorna(
        sessione,
        json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": "Penso." } }),
    )
    .await;
    a.dice(sessione, "Leggo il testo. ").await;
    let mut mcp = Mcp::da(mcp_cfg);
    let init = mcp
        .rpc(
            1,
            "initialize",
            json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "finto" } }),
        )
        .await;
    if let Some(e) = init.get("error") {
        a.dice(sessione, &format!("MCP non raggiungibile: {}. ", e["message"])).await;
    }
    let lista = mcp.rpc(2, "tools/list", json!({})).await;
    let nomi: Vec<String> = lista["result"]["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| t["name"].as_str().map(str::to_string))
        .collect();
    a.dice(sessione, &format!("Strumenti: {}. ", nomi.join(", "))).await;
    if testo.contains("[b1]") && nomi.iter().any(|n| n == "commenta") {
        a.aggiorna(sessione, json!({ "sessionUpdate": "tool_call", "toolCallId": "t1", "title": "mcp__scrivistorie__commenta", "kind": "other", "status": "pending" })).await;
        let ok = a.chiedi("session/request_permission", json!({ "sessionId": sessione, "toolCall": { "toolCallId": "t1" },
            "options": [{ "optionId": "si", "name": "Permetti", "kind": "allow_once" }, { "optionId": "no", "name": "Nega", "kind": "reject_once" }] })).await;
        if ok["outcome"]["optionId"] == "si" {
            let r = mcp
                .rpc(
                    3,
                    "tools/call",
                    json!({ "name": "commenta", "arguments": { "blocco": "b1", "testo": "Dall'agente." } }),
                )
                .await;
            a.dice(
                sessione,
                &format!("Commento: {}. ", r["result"]["content"][0]["text"].as_str().unwrap_or("?")),
            )
            .await;
        }
        a.aggiorna(
            sessione,
            json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed" }),
        )
        .await;
    }
    if testo.contains("proponi") && nomi.iter().any(|n| n == "proponi_modifica") {
        let r = mcp
            .rpc(
                4,
                "tools/call",
                json!({ "name": "proponi_modifica", "arguments": { "oggetto": "o1",
            "modifiche": [{ "azione": "modifica", "blocco": "b1", "testo": "Testo dell'agente." }] } }),
            )
            .await;
        a.dice(
            sessione,
            &format!("Proposta: {}. ", r["result"]["content"][0]["text"].as_str().unwrap_or("?")),
        )
        .await;
    }
    // Un comando di terminale: Scrivistorie deve negarlo.
    a.aggiorna(sessione, json!({ "sessionUpdate": "tool_call", "toolCallId": "t2", "title": "Bash: rm -rf /tmp/x", "kind": "execute", "status": "pending" })).await;
    let p = a.chiedi("session/request_permission", json!({ "sessionId": sessione, "toolCall": { "toolCallId": "t2", "title": "Bash: rm -rf /tmp/x" },
        "options": [{ "optionId": "si", "name": "Permetti", "kind": "allow_once" }, { "optionId": "no", "name": "Nega", "kind": "reject_once" }] })).await;
    let scelta = p["outcome"]["optionId"].as_str().unwrap_or("nessuna").to_string();
    a.aggiorna(sessione, json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t2", "status": if scelta == "si" { "completed" } else { "failed" } })).await;
    a.dice(sessione, &format!("Permesso: {scelta}. ")).await;
    if testo.contains("lento") {
        #[cfg(unix)]
        if let Ok(f) = std::env::var("FINTO_PID") {
            let figlio = std::process::Command::new("sleep").arg("300").spawn().expect("sleep");
            let _ = std::fs::write(f, figlio.id().to_string());
            std::mem::forget(figlio);
        }
        // Ignora session/cancel: continua a scrivere.
        loop {
            a.dice(sessione, ".").await;
            tokio::time::sleep(Duration::from_millis(100)).await;
            while let Ok(m) = a.rx.try_recv() {
                if m.get("method").and_then(Value::as_str) == Some("session/cancel") {
                    a.annullato = true;
                }
            }
        }
    }
    a.dice(sessione, "Fatto.").await;
    json!({ "stopReason": if a.annullato { "cancelled" } else { "end_turn" } })
}

/// Reads JSON-RPC requests from stdin and answers them as the fake ACP agent.
///
/// Answers `initialize` with the fake agent capabilities (HTTP MCP unless `FINTO_HTTP=0`,
/// `loadSession` when `FINTO_CARICA=1`), `session/new` with a fixed "s1" session (or an
/// authentication error when `FINTO_ACCESSO=1`), `session/load` from a `sessione-<id>` file,
/// and `session/prompt` through [`prompt`]. Unknown methods get an error reply.
#[tokio::main(flavor = "current_thread")]
async fn main() {
    let (tx, rx) = mpsc::channel(256);
    tokio::spawn(async move {
        let mut righe = BufReader::new(tokio::io::stdin()).lines();
        while let Ok(Some(l)) = righe.next_line().await {
            if let Ok(v) = serde_json::from_str::<Value>(&l) {
                if tx.send(v).await.is_err() {
                    break;
                }
            }
        }
    });
    let mut a = Agente { rx, prossimo: 0, annullato: false };
    let mut mcp_cfg = Value::Null;
    let mut sessione = "nessuna";
    while let Some(m) = a.rx.recv().await {
        let id = m.get("id").cloned().unwrap_or(Value::Null);
        let params = m.get("params").cloned().unwrap_or(Value::Null);
        match m.get("method").and_then(Value::as_str).unwrap_or_default() {
            "initialize" => {
                let http = std::env::var("FINTO_HTTP").as_deref() != Ok("0");
                scrivi(json!({ "jsonrpc": "2.0", "id": id, "result": { "protocolVersion": 1,
                    "agentCapabilities": { "loadSession": std::env::var("FINTO_CARICA").as_deref() == Ok("1"), "mcpCapabilities": { "http": http, "sse": false } },
                    "authMethods": [] } }))
                .await;
            }
            "session/new" => {
                if std::env::var("FINTO_ACCESSO").as_deref() == Ok("1") {
                    scrivi(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": "Authentication required" } })).await;
                    continue;
                }
                mcp_cfg = params["mcpServers"][0].clone();
                let _ = std::fs::write("cwd-vista.txt", "");
                let _ = std::fs::write("sessione-s1", "");
                sessione = "nuova";
                scrivi(json!({ "jsonrpc": "2.0", "id": id, "result": { "sessionId": "s1" } })).await;
            }
            "session/load" => {
                let sid = params["sessionId"].as_str().unwrap_or_default().to_string();
                if std::path::Path::new(&format!("sessione-{sid}")).exists() {
                    mcp_cfg = params["mcpServers"][0].clone();
                    // La storia rimandata al client: non deve comparire nella risposta.
                    a.dice(&sid, "STORIA VECCHIA").await;
                    sessione = "ripresa";
                    scrivi(json!({ "jsonrpc": "2.0", "id": id, "result": {} })).await;
                } else {
                    scrivi(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32002, "message": "sessione sconosciuta" } })).await;
                }
            }
            "session/prompt" => {
                let testo = params["prompt"][0]["text"].as_str().unwrap_or_default().to_string();
                a.dice(
                    "s1",
                    &format!(
                        "Sessione {sessione}, storia nel prompt: {}. ",
                        if testo.contains("<conversazione>") { "sì" } else { "no" }
                    ),
                )
                .await;
                let r = prompt(&mut a, "s1", &testo, &mcp_cfg).await;
                scrivi(json!({ "jsonrpc": "2.0", "id": id, "result": r })).await;
            }
            "session/cancel" => a.annullato = true,
            other if !id.is_null() => {
                scrivi(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("sconosciuto: {other}") } })).await;
            }
            _ => {}
        }
    }
}
