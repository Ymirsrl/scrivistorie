//! Il server MCP di Scrivistorie per gli agenti CLI (fase 11.4).
//!
//! Un agente avviato da un dialogo riceve gli strumenti di Scrivistorie come server MCP: gli
//! stessi di un modello via API (`commenta`, `proponi_modifica`…), eseguiti dallo stesso
//! [`Esecutore`] con i permessi di chi usa l'AI.
//!
//! - **Token**: ogni risposta registra un token casuale ([`RegistroMcp::registra`]), legato a
//!   utente, spazio, dialogo e risposta; vale finché la risposta è in corso (il [`Biglietto`]
//!   lo revoca quando finisce) e comunque non oltre una scadenza. Viaggia solo
//!   nell'intestazione `Authorization: Bearer`, mai nell'URL o negli argomenti.
//! - **Trasporto**: HTTP «streamable» in versione minima (una richiesta JSON-RPC per POST,
//!   risposta `application/json`, nessuna sessione né SSE), che va bene sia per le revisioni
//!   con `initialize` sia per quella senza stato del 2026. [`rispondi_http`] controlla `Host` e
//!   `Origin` (solo loopback) e il token; il server web lo monta su `/mcp`. Per gli agenti
//!   che conoscono solo stdio c'è il ponte `scrivistorie mcp-ponte`, che inoltra le righe
//!   di stdin allo stesso indirizzo.
//! - Il protocollo è scritto a mano (poche chiamate: `initialize`, `ping`, `tools/list`,
//!   `tools/call`) invece di usare `rmcp`: niente dipendenze che cambiano a ogni versione per
//!   così poco, e le stesse prove per HTTP e stdio.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::motore::{DefStrumento, Esecutore, Evento, StatoStrumento};

/// The MCP protocol revisions the server knows, most recent first.
pub const VERSIONI: [&str; 4] = ["2026-07-28", "2025-06-18", "2025-03-26", "2024-11-05"];

/// The MCP server name, as the agent sees it (tools become e.g. `mcp__scrivistorie__commenta`).
pub const NOME: &str = "scrivistorie";

/// The maximum lifetime of a token, even if the response never finishes.
const DURATA: Duration = Duration::from_secs(2 * 3600);

/// Who owns a token: the account, space, dialogue and response run it was issued for.
///
/// Carried inside [`RegistroMcp`] and returned by [`RegistroMcp::titolare`], so the executor
/// can attribute what an agent does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Titolare {
    /// The account the agent acts for.
    pub utente: Uuid,
    /// The space the agent works in.
    pub spazio: Uuid,
    /// The dialogue this response belongs to.
    pub dialogo: Uuid,
    /// The single response run (the token is valid only while it is running).
    pub run: Uuid,
}

/// One live token entry: who owns it, what to run and how long it is valid.
struct Voce {
    /// Who the token was issued for.
    titolare: Titolare,
    /// Who executes the tool calls.
    esecutore: Arc<dyn Esecutore>,
    /// The tools the agent may call with this token.
    strumenti: Vec<DefStrumento>,
    /// Where to send the tool events (the lines in the dialogue's thread).
    eventi: mpsc::Sender<Evento>,
    /// When the token stops being valid, even if the response is still running.
    scade: Instant,
}

/// What it takes to answer for a token: the executor, the tools and where the events go.
type Uso = (Arc<dyn Esecutore>, Vec<DefStrumento>, mpsc::Sender<Evento>);

/// The active MCP tokens.
///
/// A map from token to its [`Voce`], guarded by a mutex. Entries expire after [`DURATA`] and
/// are pruned on every registration; a token dies when its [`Biglietto`] is dropped.
#[derive(Default)]
pub struct RegistroMcp {
    /// Token → the live entry; lookups compare and remove under the mutex.
    voci: Mutex<HashMap<String, Voce>>,
}

/// Keeps a token alive: dropping it revokes the token, so it works no more.
///
/// This is the RAII handle returned by [`RegistroMcp::registra`]; it limits the token's life
/// to the response run it was issued for.
pub struct Biglietto {
    /// The registry the token lives in (used to revoke it on drop).
    registro: Arc<RegistroMcp>,
    /// The token itself, to send in the `Authorization: Bearer` header.
    pub token: String,
}

/// Revokes the token when the ticket is dropped, so it no longer works.
///
/// This bounds the token's lifetime to the response run it was issued for.
impl Drop for Biglietto {
    /// Revokes the held token.
    fn drop(&mut self) {
        self.registro.revoca(&self.token);
    }
}

/// A fresh, unpredictable MCP token with the `cs-mcp-` prefix.
///
/// Concatenates the simple form of two random UUIDs (244 random bits), so tokens cannot be
/// guessed; lookups compare in constant time (see [`uguali`]).
fn token_nuovo() -> String {
    format!("cs-mcp-{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

/// Constant-time comparison, so a token cannot be guessed one character at a time.
///
/// XORs the bytes of equal-length strings and accepts only when the full-length comparison is
/// zero; a length mismatch is false without looking at the contents.
fn uguali(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

impl RegistroMcp {
    /// A token for a response: the tools the agent can use and who executes them.
    ///
    /// Prunes the expired entries, inserts the new one and returns the [`Biglietto`] that keeps
    /// it alive. `eventi` is the channel where the tool events go as dialogue lines.
    pub fn registra(
        self: &Arc<Self>,
        titolare: Titolare,
        esecutore: Arc<dyn Esecutore>,
        strumenti: Vec<DefStrumento>,
        eventi: mpsc::Sender<Evento>,
    ) -> Biglietto {
        let token = token_nuovo();
        let voce = Voce { titolare, esecutore, strumenti, eventi, scade: Instant::now() + DURATA };
        let mut v = self.voci.lock().unwrap_or_else(|e| e.into_inner());
        v.retain(|_, x| x.scade > Instant::now());
        v.insert(token.clone(), voce);
        Biglietto { registro: Arc::clone(self), token }
    }

    /// Revokes a token (called when its request finishes).
    ///
    /// Removes the entry, so later requests carrying the token are denied with an
    /// [`ErroreMcp::Token`]. This is what the [`Biglietto`]'s `Drop` calls.
    pub fn revoca(&self, token: &str) {
        self.voci.lock().unwrap_or_else(|e| e.into_inner()).remove(token);
    }

    /// The owner of a valid token.
    ///
    /// `None` when the token is unknown (the comparison is constant-time), already revoked or
    /// expired.
    pub fn titolare(&self, token: &str) -> Option<Titolare> {
        let v = self.voci.lock().unwrap_or_else(|e| e.into_inner());
        v.iter().find(|(t, x)| uguali(t, token) && x.scade > Instant::now()).map(|(_, x)| x.titolare)
    }

    /// The executor, tools and event channel of a valid token.
    ///
    /// The private counterpart of [`RegistroMcp::titolare`]: like it, respects expiration and
    /// constant-time comparison, and returns the pieces [`RegistroMcp::gestisci`] needs to answer.
    fn voce(&self, token: &str) -> Option<Uso> {
        let v = self.voci.lock().unwrap_or_else(|e| e.into_inner());
        v.iter()
            .find(|(t, x)| uguali(t, token) && x.scade > Instant::now())
            .map(|(_, x)| (Arc::clone(&x.esecutore), x.strumenti.clone(), x.eventi.clone()))
    }

    /// Handles a JSON-RPC message (or batch) for the given token; `None` for notifications only.
    ///
    /// Resolves the token first ([`ErroreMcp::Token`] when invalid), then runs every message of
    /// the batch through [`una`]. The replies come back as a JSON-RPC batch answer; when there
    /// are none (only notifications) the result is `None`.
    pub async fn gestisci(&self, token: &str, msg: Value) -> Result<Option<Value>, ErroreMcp> {
        let (esecutore, strumenti, eventi) = self.voce(token).ok_or(ErroreMcp::Token)?;
        if let Value::Array(lotto) = msg {
            let mut out = Vec::new();
            for m in lotto {
                if let Some(r) = una(&esecutore, &strumenti, &eventi, m).await {
                    out.push(r);
                }
            }
            return Ok((!out.is_empty()).then_some(Value::Array(out)));
        }
        Ok(una(&esecutore, &strumenti, &eventi, msg).await)
    }
}

/// Transport errors, raised before JSON-RPC handling.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ErroreMcp {
    /// The token is missing, wrong or expired.
    #[error("{}", cs_i18n::tr!("ai-token-mcp-mancante-sbagliato-scaduto"))]
    Token,
    /// The request did not come from a local host (or origin).
    #[error("{}", cs_i18n::tr!("ai-richiesta-indirizzo-non-locale"))]
    Origine,
}

/// A JSON-RPC success response with the given id and result.
///
/// Always `jsonrpc: 2.0`; `id` is passed through unchanged (the request's id).
fn risposta(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// A JSON-RPC error response with the given id, code and message.
///
/// Used for the protocol-level errors (`-32700`, `-32601`, `-32602`); the message goes to the agent as is.
fn errore_rpc(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// Handles a single JSON-RPC request: `initialize`, `ping`, `tools/list`, `tools/call`.
///
/// Notifications (no `id`) get no answer. `tools/call` resolves the tool, sends the `Avviato`
/// event, runs it on the executor and sends the outcome event; unknown tools and methods get a
/// JSON-RPC error response. `initialize` negotiates the protocol version from [`VERSIONI`].
async fn una(
    esecutore: &Arc<dyn Esecutore>,
    strumenti: &[DefStrumento],
    eventi: &mpsc::Sender<Evento>,
    m: Value,
) -> Option<Value> {
    let metodo = m.get("method").and_then(Value::as_str).unwrap_or_default().to_string();
    // Senza id è una notifica (o una risposta, che qui non si aspetta): niente da rispondere.
    let id = m.get("id").cloned().filter(|i| !i.is_null())?;
    let params = m.get("params").cloned().unwrap_or(Value::Null);
    Some(match metodo.as_str() {
        "initialize" => {
            let chiesta = params.get("protocolVersion").and_then(Value::as_str).unwrap_or(VERSIONI[1]);
            let versione = if VERSIONI.contains(&chiesta) { chiesta } else { VERSIONI[1] };
            risposta(
                &id,
                json!({
                    "protocolVersion": versione,
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": { "name": NOME, "title": "Scrivistorie", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": "Gli strumenti di Scrivistorie scrivono commenti e proposte nel testo dell'autore. \
                                     Gli id dei blocchi (b3) e degli oggetti (o1) sono quelli del testo nel messaggio."
                }),
            )
        }
        "ping" => risposta(&id, json!({})),
        "tools/list" => {
            let tools: Vec<Value> = strumenti
                .iter()
                .map(|s| json!({ "name": s.nome, "description": s.descrizione, "inputSchema": s.schema }))
                .collect();
            risposta(&id, json!({ "tools": tools }))
        }
        "tools/call" => {
            let nome = params.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
            if !strumenti.iter().any(|s| s.nome == nome) {
                return Some(errore_rpc(&id, -32602, &format!("strumento sconosciuto: {nome}")));
            }
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let tid = format!("mcp-{}", Uuid::new_v4().simple());
            let _ = eventi
                .send(Evento::Strumento {
                    id: tid.clone(),
                    nome: nome.clone(),
                    stato: StatoStrumento::Avviato,
                })
                .await;
            let r = esecutore.esegui(&nome, args).await;
            let stato = if r.errore {
                StatoStrumento::Fallito { errore: r.riassunto.clone() }
            } else {
                StatoStrumento::Riuscito { riassunto: r.riassunto.clone() }
            };
            let _ = eventi.send(Evento::Strumento { id: tid, nome, stato }).await;
            risposta(
                &id,
                json!({ "content": [{ "type": "text", "text": r.contenuto }], "isError": r.errore }),
            )
        }
        _ => errore_rpc(&id, -32601, &format!("metodo sconosciuto: {metodo}")),
    })
}

/// Whether `host` (with or without a port) is an address of this computer.
///
/// Accepts `localhost`, `127.0.0.1` and `::1` (in brackets with a port, as in a `Host` header), with any
/// port stripped first; a name like `127.0.0.1.evil.example` is rejected because the match is on the
/// whole host.
pub fn host_locale(host: &str) -> bool {
    let h = host.trim();
    let senza_porta = if let Some(r) = h.strip_prefix('[') {
        r.split(']').next().unwrap_or_default()
    } else if h == "::1" {
        h
    } else {
        h.rsplit_once(':').map(|(a, _)| a).unwrap_or(h)
    };
    matches!(senza_porta.to_ascii_lowercase().as_str(), "localhost" | "127.0.0.1" | "::1")
}

/// An HTTP request to `/mcp`: the response status and body.
///
/// Only requests for a local host are accepted (against DNS rebinding) and, when the browser
/// sends `Origin`, from a local origin (or `null`); the token sits in `Authorization: Bearer`.
pub async fn rispondi_http(
    registro: &RegistroMcp,
    host: Option<&str>,
    origin: Option<&str>,
    authorization: Option<&str>,
    corpo: &[u8],
) -> (u16, Option<Value>) {
    if !host.is_some_and(host_locale) {
        return (403, Some(json!({ "error": ErroreMcp::Origine.to_string() })));
    }
    if let Some(o) = origin {
        let h = o.split("://").nth(1).unwrap_or(o);
        if o != "null" && !host_locale(h) {
            return (403, Some(json!({ "error": ErroreMcp::Origine.to_string() })));
        }
    }
    let token = authorization.and_then(|a| a.strip_prefix("Bearer ")).map(str::trim).unwrap_or_default();
    if token.is_empty() || registro.titolare(token).is_none() {
        return (401, Some(json!({ "error": ErroreMcp::Token.to_string() })));
    }
    let Ok(msg) = serde_json::from_slice::<Value>(corpo) else {
        return (400, Some(errore_rpc(&Value::Null, -32700, "JSON non valido")));
    };
    match registro.gestisci(token, msg).await {
        Ok(Some(v)) => (200, Some(v)),
        Ok(None) => (202, None),
        Err(e) => (401, Some(json!({ "error": e.to_string() }))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motore::RisultatoStrumento;
    use async_trait::async_trait;

    /// A test [`Esecutore`] that echoes the tool name and arguments back.
    struct Eco;

    /// An [`Esecutore`] that echoes the tool name and arguments.
    #[async_trait]
    impl Esecutore for Eco {
        /// Echoes the tool name and its arguments back.
        async fn esegui(&self, nome: &str, a: Value) -> RisultatoStrumento {
            RisultatoStrumento {
                contenuto: format!("{nome}: {a}"),
                errore: false,
                riassunto: format!("eco {nome}"),
            }
        }
    }

    /// Tokens issue tools, are checked on every request, and stop working when dropped.
    #[tokio::test]
    async fn token_strumenti_e_revoca() {
        let reg = Arc::new(RegistroMcp::default());
        let (tx, mut rx) = mpsc::channel(8);
        let t = Titolare { utente: Uuid::nil(), spazio: Uuid::nil(), dialogo: Uuid::nil(), run: Uuid::nil() };
        let def = DefStrumento {
            nome: "commenta".into(),
            descrizione: "d".into(),
            schema: json!({"type":"object"}),
        };
        let b = reg.registra(t, Arc::new(Eco), vec![def], tx);
        let auth = format!("Bearer {}", b.token);
        let post = |h: &'static str, o: Option<&'static str>, a: Option<String>, body: Value| {
            let reg = Arc::clone(&reg);
            async move { rispondi_http(&reg, Some(h), o, a.as_deref(), body.to_string().as_bytes()).await }
        };
        let init =
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}});
        let (s, v) = post("127.0.0.1:4321", None, Some(auth.clone()), init.clone()).await;
        assert_eq!(
            (s, v.unwrap()["result"]["protocolVersion"].as_str().map(str::to_owned)),
            (200, Some("2025-06-18".into()))
        );
        assert_eq!(
            post("evil.example:4321", None, Some(auth.clone()), init.clone()).await.0,
            403,
            "DNS rebinding"
        );
        assert_eq!(
            post("localhost:4321", Some("https://evil.example"), Some(auth.clone()), init.clone()).await.0,
            403
        );
        assert_eq!(post("localhost", None, Some("Bearer sbagliato".into()), init.clone()).await.0, 401);
        assert_eq!(post("localhost", None, None, init.clone()).await.0, 401);
        let (s, _) = post(
            "[::1]:9",
            None,
            Some(auth.clone()),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        )
        .await;
        assert_eq!(s, 202);
        let (_, v) = post(
            "localhost",
            None,
            Some(auth.clone()),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        )
        .await;
        assert_eq!(v.unwrap()["result"]["tools"][0]["name"], "commenta");
        let call = json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"commenta","arguments":{"blocco":"b1"}}});
        let (_, v) = post("localhost", None, Some(auth.clone()), call).await;
        assert_eq!(v.unwrap()["result"]["content"][0]["text"], "commenta: {\"blocco\":\"b1\"}");
        assert!(matches!(rx.recv().await, Some(Evento::Strumento { stato: StatoStrumento::Avviato, .. })));
        assert!(matches!(
            rx.recv().await,
            Some(Evento::Strumento { stato: StatoStrumento::Riuscito { .. }, .. })
        ));
        let altro = json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"cancella_tutto"}});
        let (_, v) = post("localhost", None, Some(auth.clone()), altro).await;
        assert_eq!(v.unwrap()["error"]["code"], -32602);
        // Finita la risposta, il token non vale più.
        drop(b);
        assert_eq!(post("localhost", None, Some(auth), init).await.0, 401);
    }

    /// Local-host detection accepts loopback addresses with or without a port.
    #[test]
    fn host_locali() {
        assert!(
            host_locale("localhost:1")
                && host_locale("127.0.0.1")
                && host_locale("[::1]:4321")
                && host_locale("::1")
                && host_locale("LOCALHOST")
        );
        assert!(!host_locale("127.0.0.1.evil.example") && !host_locale("192.168.1.2:80") && !host_locale(""));
    }
}
