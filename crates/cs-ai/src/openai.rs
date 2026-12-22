//! The Chat Completions engine: the same format for OpenAI, OpenRouter, Ollama, llama.cpp,
//! LM Studio, Mistral and the other compatible services. Only the address, the key and the
//! headers change (see [`Fornitore`]).
//!
//! The response arrives in pieces (SSE). Reading takes into account what one really meets:
//! events split in half (even inside a UTF-8 character), comment lines
//! (`: OPENROUTER PROCESSING`), several `data:` lines, `\r\n`, an error inside a response
//! already started with 200, a close without `[DONE]`. Token usage arrives with
//! `stream_options.include_usage`; OpenRouter adds `usage.cost` in USD.
//!
//! Models and providers: `GET /models` gives the list of models (with name, context and prices
//! when the service provides them, like OpenRouter); `GET /models/{author}/{model}/endpoints`
//! the providers of a model, if the service exposes them (OpenRouter). A chosen provider goes
//! into the request as `provider: {only: [slug], allow_fallbacks: false}`.
//!
//! Tools: if the model asks to use them, the engine has them executed by the [`Esecutore`]
//! and sends the results in a new call, up to `limiti.giri`. Invalid arguments come back to
//! the model as an error, so it can correct them.

use std::collections::BTreeMap;
use std::time::Duration;

use async_trait::async_trait;
use futures_util::StreamExt;
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::config::{Formato, Fornitore};
use crate::dialogo::Ruolo;
use crate::motore::{
    Capacita, Costo, ErroreMotore, Esecutore, Esito, Evento, MotivoFine, Motore, Richiesta, StatoStrumento,
    Uso,
};

/// A Chat Completions provider together with its API key.
///
/// Wraps an HTTP client, the provider configuration (base address, custom headers, default
/// models) and the optional key used for bearer authentication. Every request — model lists,
/// provider lists and chat calls — goes through this engine.
pub struct MotoreOpenai {
    /// The HTTP client used for every request.
    client: reqwest::Client,
    /// The provider configuration: base address, default models, custom headers.
    fornitore: Fornitore,
    /// The API key, if the provider requires one (`None` for local servers like Ollama).
    chiave: Option<String>,
}

impl MotoreOpenai {
    /// Creates a Chat Completions engine for the given provider and its key (if any).
    ///
    /// Pass the shared HTTP client (timeouts, proxy and TLS are configured there), the
    /// provider and the optional key; no request is made here.
    pub fn new(client: reqwest::Client, fornitore: Fornitore, chiave: Option<String>) -> MotoreOpenai {
        MotoreOpenai { client, fornitore, chiave }
    }

    /// The absolute provider URL for `path`.
    ///
    /// Joins `path` to the provider's base address, trimming a trailing `/` from the address so
    /// that `https://…/v1` and `https://…/v1/` give the same result. Returns a plain `String`.
    fn url(&self, path: &str) -> String {
        format!("{}/{}", self.fornitore.indirizzo.trim_end_matches('/'), path)
    }

    /// An error when the service is configured with a format this engine does not speak
    /// ([`Formato::Anthropic`]), instead of sending requests it cannot understand.
    fn formato_previsto(&self) -> Result<(), ErroreMotore> {
        match self.fornitore.formato {
            Formato::Openai => Ok(()),
            Formato::Anthropic => Err(ErroreMotore::Configurazione(cs_i18n::tr!("ai-formato-non-previsto", nome = self.fornitore.nome))),
        }
    }

    /// A request builder with bearer auth, the OpenRouter identification header, and the provider's custom headers.
    ///
    /// Adds the bearer token when a key is configured, fills in the `X-OpenRouter-Title` header
    /// for OpenRouter addresses unless the provider already sets it (or `X-Title`), then applies
    /// the provider's custom headers. The returned builder still needs a body before being sent.
    fn req(&self, metodo: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let mut r = self.client.request(metodo, self.url(path));
        if let Some(k) = &self.chiave {
            r = r.bearer_auth(k);
        }
        // OpenRouter chiede di presentarsi (classifiche delle app): lo si fa da sé con il nome;
        // un indirizzo (`HTTP-Referer`) solo se lo si mette nelle intestazioni del fornitore.
        if self.fornitore.indirizzo.contains("openrouter.ai") {
            let ha = |h: &str| self.fornitore.intestazioni.keys().any(|k| k.eq_ignore_ascii_case(h));
            if !ha("X-OpenRouter-Title") && !ha("X-Title") {
                r = r.header("X-OpenRouter-Title", "Scrivistorie");
            }
        }
        for (k, v) in &self.fornitore.intestazioni {
            r = r.header(k, v);
        }
        r
    }

    /// GETs a JSON endpoint with a 30-second timeout, checking the response status first.
    ///
    /// Sends the request with [`Self::req`], enforces a 30-second timeout to avoid hanging on a
    /// dead endpoint, checks the status via [`controlla`], and parses the body as JSON. Returns
    /// `ErroreMotore::Protocollo` if the body is not valid JSON.
    async fn get_json(&self, path: &str) -> Result<Value, ErroreMotore> {
        self.formato_previsto()?;
        let resp = self
            .req(reqwest::Method::GET, path)
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(errore_rete)?;
        let resp = controlla(resp).await?;
        resp.json().await.map_err(|e| ErroreMotore::Protocollo(e.to_string()))
    }

    /// The service's models (`GET /models`), in id order; also doubles as a connection test.
    ///
    /// Reads `data` (OpenAI/OpenRouter) or `models` (some compatible servers), parses each entry
    /// with [`InfoModello::da_json`], drops unparseable ones, and sorts by id, removing
    /// duplicates. Empty when the service returns nothing usable. A bad status or network
    /// failure propagates as an [`ErroreMotore`].
    pub async fn modelli(&self) -> Result<Vec<InfoModello>, ErroreMotore> {
        let v = self.get_json("models").await?;
        let mut out: Vec<InfoModello> = v["data"]
            .as_array()
            .or_else(|| v["models"].as_array())
            .map(|a| a.iter().filter_map(InfoModello::da_json).collect())
            .unwrap_or_default();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out.dedup_by(|a, b| a.id == b.id);
        Ok(out)
    }

    /// The providers that serve a model, when the service lists them (OpenRouter); empty otherwise.
    ///
    /// Only OpenRouter-style `author/name` ids are queried; any other id (or one containing
    /// `?`, `#` or spaces) yields an empty list. A 400/404/405 status or an unparseable body —
    /// the service simply does not list providers — also returns an empty list. The result is
    /// sorted by input price (the unknown ones first, then the cheapest), then by name.
    pub async fn provider(&self, modello: &str) -> Result<Vec<InfoProvider>, ErroreMotore> {
        // Solo modelli "autore/nome": è la forma degli id di OpenRouter.
        if modello.split('/').count() != 2 || modello.contains(['?', '#', ' ']) {
            return Ok(Vec::new());
        }
        let v = match self.get_json(&format!("models/{modello}/endpoints")).await {
            Ok(v) => v,
            // Il servizio non sa elencare i provider: non è un errore.
            Err(ErroreMotore::Http { stato: 400 | 404 | 405, .. }) | Err(ErroreMotore::Protocollo(_)) => {
                return Ok(Vec::new())
            }
            Err(e) => return Err(e),
        };
        let mut out: Vec<InfoProvider> = v["data"]["endpoints"]
            .as_array()
            .map(|a| a.iter().filter_map(InfoProvider::da_json).collect())
            .unwrap_or_default();
        out.sort_by(|a, b| {
            a.prezzo_in
                .partial_cmp(&b.prezzo_in)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.nome.cmp(&b.nome))
        });
        Ok(out)
    }
}

/// A per-token price (string, as OpenRouter gives it) in dollars per million tokens.
///
/// Accepts either a JSON string or number, rejects negative values, and rounds to three
/// decimals (so `"0.0000003"` becomes `0.3`). Returns `None` for missing or invalid input.
fn per_milione(v: &Value) -> Option<f64> {
    let x = match v {
        Value::String(s) => s.parse::<f64>().ok()?,
        Value::Number(n) => n.as_f64()?,
        _ => return None,
    };
    (x >= 0.0).then_some((x * 1_000_000.0 * 1000.0).round() / 1000.0)
}

/// A model in the service's listing, with the prices normalized to dollars per million tokens.
///
/// Fields are `None` when the service does not provide them (for example price for OpenAI).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InfoModello {
    /// The model's id (for example `openai/gpt-4o`), used in requests.
    pub id: String,
    /// The display name, when it differs from the id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nome: Option<String>,
    /// The context length, in tokens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contesto: Option<u64>,
    /// Dollars per million input tokens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prezzo_in: Option<f64>,
    /// Dollars per million output tokens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prezzo_out: Option<f64>,
}

impl InfoModello {
    /// Builds model info from a `GET /models` entry, when it has at least an id or a name.
    ///
    /// Takes the `id` (falling back to the `name`), keeps the `name` only when it differs from
    /// the id, and reads `context_length` and `pricing.prompt`/`pricing.completion` through
    /// [`per_milione`]. Returns `None` when the entry has neither id nor name.
    fn da_json(m: &Value) -> Option<InfoModello> {
        let id = m["id"].as_str().or_else(|| m["name"].as_str())?.to_string();
        let nome = m["name"].as_str().filter(|n| *n != id).map(str::to_string);
        Some(InfoModello {
            id,
            nome,
            contesto: m["context_length"].as_u64(),
            prezzo_in: per_milione(&m["pricing"]["prompt"]),
            prezzo_out: per_milione(&m["pricing"]["completion"]),
        })
    }
}

/// A provider endpoint that can serve a model (as OpenRouter lists them).
///
/// The `slug` is what goes into `provider.only` in a request; the other fields are optional,
/// since not every endpoint reports quantization, context, prices or availability.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InfoProvider {
    /// The slug to put in `provider.only` (for example `deepinfra/turbo`).
    pub slug: String,
    /// The provider's display name (for example `DeepInfra`).
    pub nome: String,
    /// The quantization of this endpoint (`fp4`, `bf16`, …); `None` when unknown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quantizzazione: Option<String>,
    /// The context length this endpoint accepts, in tokens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contesto: Option<u64>,
    /// Dollars per million input tokens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prezzo_in: Option<f64>,
    /// Dollars per million output tokens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prezzo_out: Option<f64>,
    /// Availability over the last thirty minutes, as a percentage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disponibilita: Option<f64>,
}

impl InfoProvider {
    /// Builds provider info from a `GET /models/{model}/endpoints` entry.
    ///
    /// Reads `provider_name` (required), derives the `slug` from `tag` or by lowercasing the
    /// name, drops empty/`unknown` quantization, and parses the prices via [`per_milione`].
    /// Returns `None` when the entry has no provider name.
    fn da_json(e: &Value) -> Option<InfoProvider> {
        let nome = e["provider_name"].as_str()?.to_string();
        let slug =
            e["tag"].as_str().map(str::to_string).unwrap_or_else(|| nome.to_lowercase().replace(' ', "-"));
        Some(InfoProvider {
            slug,
            nome,
            quantizzazione: e["quantization"]
                .as_str()
                .filter(|q| !q.is_empty() && *q != "unknown")
                .map(str::to_string),
            contesto: e["context_length"].as_u64(),
            prezzo_in: per_milione(&e["pricing"]["prompt"]),
            prezzo_out: per_milione(&e["pricing"]["completion"]),
            disponibilita: e["uptime_last_30m"].as_f64(),
        })
    }
}

/// Maps a network error to `ErroreMotore`, distinguishing timeouts and connection failures.
///
/// Timeouts become a `Rete` error with the `ai-timeout` message, refused connections
/// `ai-connect-failed`, and anything else the error text with the URL stripped (so that keys
/// appearing in URLs are not echoed back).
fn errore_rete(e: reqwest::Error) -> ErroreMotore {
    if e.is_timeout() {
        ErroreMotore::Rete(cs_i18n::tr!("ai-timeout"))
    } else if e.is_connect() {
        ErroreMotore::Rete(cs_i18n::tr!("ai-connect-failed"))
    } else {
        ErroreMotore::Rete(e.without_url().to_string())
    }
}

/// Checks the response: returns it on success, otherwise builds `ErroreMotore` from the
/// status (401/403 as `Accesso`) and the service's message, if there is one.
///
/// Reads the body of a failed response, prefers the service's structured `error` message via
/// [`messaggio_errore`], and falls back to the first 300 characters of the raw body text;
/// empty bodies become the status line itself. A `2xx` status passes the response through
/// untouched.
async fn controlla(resp: reqwest::Response) -> Result<reqwest::Response, ErroreMotore> {
    let stato = resp.status();
    if stato.is_success() {
        return Ok(resp);
    }
    let body = resp.text().await.unwrap_or_default();
    let messaggio = serde_json::from_str::<Value>(&body)
        .ok()
        .and_then(|v| messaggio_errore(&v))
        .unwrap_or_else(|| body.chars().take(300).collect::<String>().trim().to_string());
    let messaggio = if messaggio.is_empty() { stato.to_string() } else { messaggio };
    Err(match stato.as_u16() {
        401 | 403 => ErroreMotore::Accesso(messaggio),
        s => ErroreMotore::Http { stato: s, messaggio },
    })
}

/// The `error` field of a JSON body as a message string, if present.
///
/// Handles both shapes services use: `{"error": "message"}` and
/// `{"error": {"message": "..."}}`; anything else is serialized back to JSON (which lets a
/// numeric error code be reported too, without a message). Returns `None` when the value has
/// no `error` field, or it is `null` (some services always send it).
fn messaggio_errore(v: &Value) -> Option<String> {
    let e = v.get("error").filter(|e| !e.is_null())?;
    Some(match e {
        Value::String(s) => s.clone(),
        _ => e["message"].as_str().map(str::to_string).unwrap_or_else(|| e.to_string()),
    })
}

/// An incoming tool call, accumulated piece by piece from the stream.
#[derive(Debug, Default, Clone)]
struct ChiamataStrumento {
    /// The tool call's id (set once, often on the first fragment).
    id: String,
    /// The tool name, appended across fragments.
    nome: String,
    /// The JSON argument text, appended across fragments (parsed only after the round).
    argomenti: String,
}

/// The outcome of a single call to the service (one round).
#[derive(Debug, Default)]
struct Giro {
    /// The text accumulated in this round, in order.
    testo: String,
    /// The tool calls seen so far, keyed by their `index` in the stream.
    strumenti: BTreeMap<u64, ChiamataStrumento>,
    /// The `finish_reason` of the round, when the model sent one.
    fine: Option<String>,
    /// The token usage sent at the end of the response, if any.
    uso: Option<Uso>,
    /// `true` when a stop was requested while the round was in flight.
    fermata: bool,
    /// `true` when the deadline passed while the round was in flight.
    scaduta: bool,
}

/// Reads the SSE events from a stream of bytes.
///
/// Keeps a byte buffer and slices complete events (terminated by a blank line) out of it,
/// tolerating streams cut at arbitrary byte positions and `\r\n` line endings.
#[derive(Default)]
struct LettoreSse {
    /// The bytes received but not yet part of a complete event.
    buf: Vec<u8>,
}

impl LettoreSse {
    /// Adds bytes and returns the payloads (`data:`) of the events that completed.
    ///
    /// Carriage returns are discarded while buffering, so `\r\n` and `\n` endings behave the
    /// same. Every completed event's payload is extracted through [`dati`]; bytes that do not
    /// yet form a complete event stay in the buffer for the next call.
    fn aggiungi(&mut self, b: &[u8]) -> Vec<String> {
        self.buf.extend(b.iter().copied().filter(|c| *c != b'\r'));
        let mut out = Vec::new();
        while let Some(p) = self.buf.windows(2).position(|w| w == b"\n\n") {
            let ev: Vec<u8> = self.buf.drain(..p + 2).collect();
            if let Some(d) = dati(&ev) {
                out.push(d);
            }
        }
        out
    }

    /// What remains at the end of the stream (a final event without the trailing blank line).
    ///
    /// Takes whatever bytes are still buffered and treats them as one last event, returning its
    /// payload when it has any (a stream cut right after the last `data:` line). Clears the
    /// buffer either way.
    fn fine(&mut self) -> Option<String> {
        let ev = std::mem::take(&mut self.buf);
        dati(&ev)
    }
}

/// The joined `data:` lines of a single SSE event, if there are any.
///
/// Splits the raw event into lines, keeps those starting with `data:` (stripping the prefix and
/// one optional space), and joins them with newlines — the way an event payload that spans
/// several `data:` lines is reassembled. Events with no `data:` line (comments, blank frames)
/// yield `None`. The bytes are decoded lossily, so a stream cut even inside a UTF-8 character
/// does not abort the parse.
fn dati(ev: &[u8]) -> Option<String> {
    let s = String::from_utf8_lossy(ev);
    let righe: Vec<&str> =
        s.lines().filter_map(|l| l.strip_prefix("data:").map(|d| d.strip_prefix(' ').unwrap_or(d))).collect();
    if righe.is_empty() {
        None
    } else {
        Some(righe.join("\n"))
    }
}

impl MotoreOpenai {
    /// Sends one chat request and reads the SSE stream until `[DONE]`, the end of the stream,
    /// a stop request, or the deadline; returns the round accumulated so far. Streams can be
    /// cut mid-event (even inside a UTF-8 character).
    ///
    /// Sends `corpo` to `chat/completions` racing the send itself against the stop token and
    /// the deadline (a stop or expiry returns an empty round; the service may already have
    /// received the request). The status is checked with [`controlla`], then every chunk is buffered through
    /// [`LettoreSse`] and fed to [`Self::evento`]. A stream that ends neither with `[DONE]`
    /// nor with a finish reason — unless stopped or expired — fails with `Protocollo` and the
    /// `ai-response-cut` message.
    async fn giro(
        &self,
        corpo: Value,
        out: &mpsc::Sender<Evento>,
        stop: &CancellationToken,
        scadenza: Instant,
    ) -> Result<Giro, ErroreMotore> {
        let mut g = Giro::default();
        let invio = self.req(reqwest::Method::POST, "chat/completions").json(&corpo).send();
        let resp = tokio::select! {
            r = invio => r.map_err(errore_rete)?,
            _ = stop.cancelled() => { g.fermata = true; return Ok(g) }
            _ = tokio::time::sleep_until(scadenza) => { g.scaduta = true; return Ok(g) }
        };
        let resp = controlla(resp).await?;
        let mut flusso = resp.bytes_stream();
        let mut sse = LettoreSse::default();
        let mut finita = false;
        loop {
            let pezzo = tokio::select! {
                p = flusso.next() => p,
                _ = stop.cancelled() => { g.fermata = true; break }
                _ = tokio::time::sleep_until(scadenza) => { g.scaduta = true; break }
            };
            let eventi = match pezzo {
                Some(Ok(b)) => sse.aggiungi(&b),
                Some(Err(e)) => return Err(errore_rete(e)),
                None => {
                    let resto: Vec<String> = sse.fine().into_iter().collect();
                    for d in resto {
                        finita |= self.evento(&d, &mut g, out).await?;
                    }
                    break;
                }
            };
            for d in eventi {
                finita |= self.evento(&d, &mut g, out).await?;
            }
            if finita {
                break;
            }
        }
        if !finita && g.fine.is_none() && !g.fermata && !g.scaduta {
            return Err(ErroreMotore::Protocollo(cs_i18n::tr!("ai-response-cut")));
        }
        Ok(g)
    }

    /// Handles one response event; returns `true` at `[DONE]`, `false` otherwise.
    ///
    /// Parses the event as JSON; a parse failure is a `Protocollo` error. A top-level `error`
    /// object (an error inside a stream already started with 200) becomes an `Http` error with
    /// its code. Otherwise the first choice's `delta.content` is forwarded as `Evento::Testo`,
    /// `reasoning`/`reasoning_content` as `Evento::Pensiero`, `delta.tool_calls` fragments are
    /// accumulated into `g.strumenti` (keyed by `index`), and `finish_reason` into `g.fine`.
    /// A final `usage` object (prompt/completion tokens and OpenRouter's `cost`) is forwarded as
    /// `Evento::Uso` and kept in `g.uso`.
    async fn evento(&self, d: &str, g: &mut Giro, out: &mpsc::Sender<Evento>) -> Result<bool, ErroreMotore> {
        let d = d.trim();
        if d == "[DONE]" {
            return Ok(true);
        }
        if d.is_empty() {
            return Ok(false);
        }
        let v: Value = serde_json::from_str(d)
            .map_err(|e| ErroreMotore::Protocollo(cs_i18n::tr!("ai-bad-chunk", e = e)))?;
        if let Some(m) = messaggio_errore(&v) {
            let stato = v["error"]["code"].as_u64().unwrap_or(500) as u16;
            return Err(ErroreMotore::Http { stato, messaggio: m });
        }
        if let Some(c) = v["choices"].get(0) {
            let delta = &c["delta"];
            if let Some(t) = delta["content"].as_str().filter(|t| !t.is_empty()) {
                g.testo.push_str(t);
                let _ = out.send(Evento::Testo { testo: t.to_string() }).await;
            }
            let pensiero = delta["reasoning"].as_str().or_else(|| delta["reasoning_content"].as_str());
            if let Some(t) = pensiero.filter(|t| !t.is_empty()) {
                let _ = out.send(Evento::Pensiero { testo: t.to_string() }).await;
            }
            if let Some(calls) = delta["tool_calls"].as_array() {
                for (n, call) in calls.iter().enumerate() {
                    let i = call["index"].as_u64().unwrap_or(n as u64);
                    let s = g.strumenti.entry(i).or_default();
                    if let Some(id) = call["id"].as_str() {
                        s.id = id.to_string();
                    }
                    if let Some(nome) = call["function"]["name"].as_str() {
                        s.nome.push_str(nome);
                    }
                    if let Some(a) = call["function"]["arguments"].as_str() {
                        s.argomenti.push_str(a);
                    }
                }
            }
            if let Some(f) = c["finish_reason"].as_str() {
                g.fine = Some(f.to_string());
            }
        }
        if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
            let uso = Uso {
                token_in: u["prompt_tokens"].as_u64(),
                token_out: u["completion_tokens"].as_u64(),
                costo: u["cost"].as_f64().map(|valore| Costo {
                    valore,
                    valuta: "USD".into(),
                    parziale: false,
                }),
            };
            let _ = out.send(Evento::Uso { uso: uso.clone() }).await;
            g.uso = Some(uso);
        }
        Ok(false)
    }
}

/// Sums two token usages, keeping the one present when the other is `None`.
///
/// Used to total the usage across the rounds of one request: a round without usage (for
/// example one cut mid-stream) leaves the accumulated usage unchanged.
fn somma(a: Option<Uso>, b: Option<Uso>) -> Option<Uso> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.somma(&b)),
        (a, b) => a.or(b),
    }
}

#[async_trait]
impl Motore for MotoreOpenai {
    /// The engine's capabilities: tools and reasoning, no resume, no session of its own.
    ///
    /// Declares that the engine supports tool calls and reasoning deltas, but neither
    /// interrupted-response resume nor a server-side session: every call is stateless.
    fn capacita(&self) -> Capacita {
        Capacita { strumenti: true, ragionamento: true, ripresa: false, sessione_propria: false }
    }

    /// Sends the request, going around again while the model asks for tools (up to the
    /// round limit), streaming text, thoughts, tool calls and usage to `out`; stops on a stop
    /// request or when the deadline or the spend limit is hit.
    ///
    /// Picks the model (from the request, or the provider's first default), builds the message
    /// list (system prompt first), and adds the tools, `max_tokens` and a `provider.only`
    /// choice when present. Each round streams into `out` and accumulates text and usage; the
    /// loop ends on a round without tool calls, cancellation (`MotivoFine::Fermata`), the time
    /// deadline, the spend limit, or the tool-round limit. A `length` finish is reported as
    /// `Troncata` and `content_filter` as `Rifiutata`. When the model asks for tools, the
    /// assistant's `tool_calls` are replayed message-by-message (invalid JSON arguments are fed
    /// back as a `Fallito` tool result so the model can correct itself) and the loop repeats.
    /// Errors come from the network ([`errore_rete`]), a bad status ([`controlla`]) or a
    /// malformed stream ([`Self::evento`]).
    async fn invia(
        &self,
        r: Richiesta,
        esecutore: std::sync::Arc<dyn Esecutore>,
        out: mpsc::Sender<Evento>,
        stop: CancellationToken,
    ) -> Result<Esito, ErroreMotore> {
        self.formato_previsto()?;
        let Some(modello) = r.modello.clone().or_else(|| self.fornitore.modelli.first().cloned()) else {
            return Err(ErroreMotore::Configurazione(cs_i18n::tr!("ai-choose-model", nome = self.fornitore.nome)));
        };
        let mut messaggi = vec![json!({ "role": "system", "content": r.sistema })];
        for m in &r.messaggi {
            let role = match m.ruolo {
                Ruolo::Utente => "user",
                Ruolo::Assistente => "assistant",
            };
            messaggi.push(json!({ "role": role, "content": m.testo }));
        }
        let strumenti: Vec<Value> = r
            .strumenti
            .iter()
            .map(|s| json!({ "type": "function", "function": { "name": s.nome, "description": s.descrizione, "parameters": s.schema } }))
            .collect();
        let scadenza = Instant::now() + Duration::from_secs(r.limiti.secondi.max(1));
        let mut testo = String::new();
        let mut uso: Option<Uso> = None;
        let mut giri = 0u32;
        loop {
            let mut corpo = json!({
                "model": modello,
                "messages": messaggi,
                "stream": true,
                "stream_options": { "include_usage": true },
            });
            if !strumenti.is_empty() {
                corpo["tools"] = Value::Array(strumenti.clone());
            }
            if let Some(n) = r.limiti.token_uscita {
                corpo["max_tokens"] = n.into();
            }
            if let Some(p) = r.provider.as_deref().filter(|p| !p.is_empty()) {
                corpo["provider"] = json!({ "only": [p], "allow_fallbacks": false });
            }
            let g = self.giro(corpo, &out, &stop, scadenza).await?;
            testo.push_str(&g.testo);
            uso = somma(uso, g.uso.clone());
            let esito = |motivo| Esito { testo: testo.clone(), motivo, uso: uso.clone() };
            if g.fermata {
                return Ok(esito(MotivoFine::Fermata));
            }
            if g.scaduta {
                return Ok(esito(MotivoFine::Limite { quale: cs_i18n::tr!("ai-limit-time") }));
            }
            if let (Some(max), Some(c)) = (r.limiti.spesa, uso.as_ref().and_then(|u| u.costo.as_ref())) {
                if c.valore > max {
                    return Ok(esito(MotivoFine::Limite { quale: cs_i18n::tr!("ai-limit-spend") }));
                }
            }
            if g.strumenti.is_empty() {
                let motivo = match g.fine.as_deref() {
                    Some("length") => MotivoFine::Troncata,
                    Some("content_filter") => MotivoFine::Rifiutata,
                    _ => MotivoFine::Completata,
                };
                return Ok(esito(motivo));
            }
            if giri >= r.limiti.giri {
                return Ok(esito(MotivoFine::Limite { quale: cs_i18n::tr!("ai-tool-rounds") }));
            }
            giri += 1;
            // Il messaggio dell'assistente con le chiamate, poi un risultato per chiamata.
            let chiamate: Vec<ChiamataStrumento> = g.strumenti.into_values().collect();
            messaggi.push(json!({
                "role": "assistant",
                "content": if g.testo.is_empty() { Value::Null } else { Value::String(g.testo.clone()) },
                "tool_calls": chiamate.iter().map(|c| json!({
                    "id": c.id, "type": "function",
                    "function": { "name": c.nome, "arguments": c.argomenti },
                })).collect::<Vec<_>>(),
            }));
            for c in chiamate {
                if stop.is_cancelled() {
                    return Ok(esito(MotivoFine::Fermata));
                }
                let _ = out
                    .send(Evento::Strumento {
                        id: c.id.clone(),
                        nome: c.nome.clone(),
                        stato: StatoStrumento::Avviato,
                    })
                    .await;
                let argomenti = if c.argomenti.trim().is_empty() {
                    Ok(json!({}))
                } else {
                    serde_json::from_str::<Value>(&c.argomenti)
                };
                let (contenuto, stato) = match argomenti {
                    Err(e) => {
                        let msg = cs_i18n::tr!("ai-bad-arguments", e = e);
                        (msg.clone(), StatoStrumento::Fallito { errore: msg })
                    }
                    Ok(a) => {
                        let ris = esecutore.esegui(&c.nome, a).await;
                        let stato = if ris.errore {
                            StatoStrumento::Fallito { errore: ris.riassunto }
                        } else {
                            StatoStrumento::Riuscito { riassunto: ris.riassunto }
                        };
                        (ris.contenuto, stato)
                    }
                };
                let _ = out.send(Evento::Strumento { id: c.id.clone(), nome: c.nome.clone(), stato }).await;
                messaggi.push(json!({ "role": "tool", "tool_call_id": c.id, "content": contenuto }));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motore::{DefStrumento, Limiti, MessaggioModello, NessunoStrumento, RisultatoStrumento};
    use axum::body::{Body, Bytes};
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::{IntoResponse, Response};
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use std::sync::{Arc, Mutex};

    /// A fake service: each call is answered with the next canned response of the list.
    /// Records every received headers/body pair for later assertions.
    #[derive(Clone, Default)]
    struct Finto {
        risposte: Arc<Mutex<Vec<Risposta>>>,
        ricevute: Arc<Mutex<Vec<(HeaderMap, Value)>>>,
    }

    /// A canned reply used by the fake OpenAI endpoint in tests.
    #[derive(Clone)]
    enum Risposta {
        /// Byte chunks, with a pause between one and the next (milliseconds).
        Flusso(Vec<Vec<u8>>, u64),
        /// A fixed HTTP error: status code and body text.
        Errore(StatusCode, &'static str),
    }

    /// The fake chat endpoint: records every received headers/body pair, then answers with
    /// the next canned response (an error or a chunked stream).
    async fn completions(
        axum::extract::State(f): axum::extract::State<Finto>,
        h: HeaderMap,
        Json(v): Json<Value>,
    ) -> Response {
        f.ricevute.lock().unwrap().push((h, v));
        let r = f.risposte.lock().unwrap().remove(0);
        match r {
            Risposta::Errore(s, b) => (s, b).into_response(),
            Risposta::Flusso(pezzi, pausa) => {
                let s = futures_util::stream::iter(pezzi).then(move |p| async move {
                    tokio::time::sleep(Duration::from_millis(pausa)).await;
                    Ok::<_, std::convert::Infallible>(Bytes::from(p))
                });
                Response::builder()
                    .header("content-type", "text/event-stream")
                    .body(Body::from_stream(s))
                    .unwrap()
            }
        }
    }

    /// Starts the fake service and returns its base URL (`http://…/v1`).
    async fn avvia(f: Finto) -> String {
        let app = Router::new()
            .route("/v1/chat/completions", post(completions))
            .route(
                "/v1/models",
                get(|| async {
                    Json(json!({ "data": [
                        { "id": "zeta" },
                        { "id": "alfa/beta", "name": "Alfa: Beta", "context_length": 128000,
                          "pricing": { "prompt": "0.0000003", "completion": "0.0000012" } }
                    ] }))
                }),
            )
            .route(
                "/v1/models/alfa/beta/endpoints",
                get(|| async {
                    Json(json!({ "data": { "id": "alfa/beta", "endpoints": [
                        { "provider_name": "Relace", "tag": "relace/fp4", "quantization": "fp4", "context_length": 64000,
                          "pricing": { "prompt": "0.0000002", "completion": "0.000001" }, "uptime_last_30m": 99.5 },
                        { "provider_name": "DeepInfra", "tag": "deepinfra", "quantization": "unknown",
                          "pricing": { "prompt": "0.0000004", "completion": "0.000002" } }
                    ] } }))
                }),
            )
            .with_state(f);
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        format!("http://{addr}/v1")
    }

    /// An engine pointed at the fake service.
    fn motore(url: &str) -> MotoreOpenai {
        let f = Fornitore {
            id: "finto".into(),
            nome: "Finto".into(),
            formato: Default::default(),
            indirizzo: url.into(),
            chiave: None,
            modelli: vec!["m1".into()],
            intestazioni: BTreeMap::from([("X-OpenRouter-Title".into(), "Scrivistorie".into())]),
        };
        MotoreOpenai::new(reqwest::Client::new(), f, Some("sk-prova".into()))
    }

    /// A service configured with the format that is not implemented says so, without calling it.
    #[tokio::test]
    async fn formato_anthropic_non_previsto() {
        let mut m = motore("http://127.0.0.1:9/v1");
        m.fornitore.formato = Formato::Anthropic;
        assert!(matches!(m.modelli().await, Err(ErroreMotore::Configurazione(_))));
    }

    /// `"error": null` is not an error.
    #[test]
    fn errore_nullo_non_e_un_errore() {
        assert_eq!(messaggio_errore(&json!({ "error": null })), None);
        assert_eq!(messaggio_errore(&json!({ "error": { "message": "no" } })).as_deref(), Some("no"));
    }

    /// A basic request with the given tools.
    fn richiesta(strumenti: Vec<DefStrumento>) -> Richiesta {
        Richiesta {
            modello: None,
            provider: None,
            sistema: "Sei un aiuto alla scrittura.".into(),
            messaggi: vec![MessaggioModello { ruolo: Ruolo::Utente, testo: "Ciao".into() }],
            strumenti,
            limiti: Limiti::default(),
        }
    }

    /// Encodes events as `data:` lines followed by a blank line.
    fn sse(eventi: &[&str]) -> Vec<u8> {
        eventi.iter().map(|e| format!("data: {e}\n\n")).collect::<String>().into_bytes()
    }

    /// Drains an event channel into a vector.
    async fn raccogli(mut rx: mpsc::Receiver<Evento>) -> Vec<Evento> {
        let mut v = Vec::new();
        while let Some(e) = rx.recv().await {
            v.push(e);
        }
        v
    }

    /// A stream cut at random points (comments, `\r\n`, split events, even inside a UTF-8
    /// character) is reassembled, with usage and cost forwarded.
    #[tokio::test]
    async fn risposta_a_pezzi_spezzati_con_uso_e_costo() {
        // Un flusso con commenti, \r\n, più righe data:, e tagliato a caso (anche dentro "è").
        let mut tutto = b": OPENROUTER PROCESSING\r\n\r\n".to_vec();
        tutto.extend(sse(&[r#"{"choices":[{"delta":{"role":"assistant","content":"Anna "}}]}"#]));
        tutto.extend(b"data: {\"choices\":[{\"delta\":\r\ndata: {\"content\":\"entr\xc3\xb2 \xc3\xa8 uscita.\"}}]}\r\n\r\n");
        tutto.extend(sse(&[
            r#"{"choices":[{"delta":{"reasoning":"penso"}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#,
            r#"{"choices":[],"usage":{"prompt_tokens":12,"completion_tokens":5,"cost":0.0004}}"#,
            "[DONE]",
        ]));
        let pezzi: Vec<Vec<u8>> = tutto.chunks(7).map(|c| c.to_vec()).collect();
        let f = Finto::default();
        f.risposte.lock().unwrap().push(Risposta::Flusso(pezzi, 0));
        let url = avvia(f.clone()).await;
        let (tx, rx) = mpsc::channel(64);
        let esito = motore(&url)
            .invia(richiesta(vec![]), std::sync::Arc::new(NessunoStrumento), tx, CancellationToken::new())
            .await
            .unwrap();
        let eventi = raccogli(rx).await;
        assert_eq!(esito.testo, "Anna entrò è uscita.");
        assert_eq!(esito.motivo, MotivoFine::Completata);
        let uso = esito.uso.unwrap();
        assert_eq!((uso.token_in, uso.token_out), (Some(12), Some(5)));
        assert_eq!(uso.costo.unwrap().valuta, "USD");
        assert!(eventi.contains(&Evento::Pensiero { testo: "penso".into() }));
        // La richiesta: modello predefinito, chiave, intestazioni, uso richiesto.
        let (h, v) = f.ricevute.lock().unwrap()[0].clone();
        assert_eq!(v["model"], "m1");
        assert_eq!(v["stream_options"]["include_usage"], true);
        assert_eq!(v["messages"][0]["role"], "system");
        assert_eq!(h["authorization"], "Bearer sk-prova");
        assert_eq!(h["x-openrouter-title"], "Scrivistorie");
    }

    /// Service errors: 401 and 429 responses, an error inside a stream already started with
    /// 200, a stream closed without `[DONE]`, and a dead address.
    #[tokio::test]
    async fn errori_del_servizio() {
        let f = Finto::default();
        f.risposte.lock().unwrap().extend([
            Risposta::Errore(
                StatusCode::UNAUTHORIZED,
                r#"{"error":{"message":"No auth credentials found","code":401}}"#,
            ),
            Risposta::Errore(StatusCode::TOO_MANY_REQUESTS, "rallenta"),
            // Errore dentro una risposta già cominciata con 200.
            Risposta::Flusso(
                vec![sse(&[
                    r#"{"choices":[{"delta":{"content":"Ini"}}]}"#,
                    r#"{"error":{"message":"Provider returned error","code":502}}"#,
                ])],
                0,
            ),
            // Chiusa senza fine né [DONE].
            Risposta::Flusso(vec![sse(&[r#"{"choices":[{"delta":{"content":"Ini"}}]}"#])], 0),
        ]);
        let url = avvia(f).await;
        let m = motore(&url);
        let invia = || async {
            let (tx, _rx) = mpsc::channel(64);
            m.invia(richiesta(vec![]), std::sync::Arc::new(NessunoStrumento), tx, CancellationToken::new())
                .await
        };
        assert_eq!(invia().await.unwrap_err(), ErroreMotore::Accesso("No auth credentials found".into()));
        assert_eq!(
            invia().await.unwrap_err(),
            ErroreMotore::Http { stato: 429, messaggio: "rallenta".into() }
        );
        assert_eq!(
            invia().await.unwrap_err(),
            ErroreMotore::Http { stato: 502, messaggio: "Provider returned error".into() }
        );
        assert!(matches!(invia().await.unwrap_err(), ErroreMotore::Protocollo(_)));
        // Nessun servizio all'indirizzo.
        let spento = motore("http://127.0.0.1:9/v1");
        let (tx, _rx) = mpsc::channel(64);
        assert!(matches!(
            spento
                .invia(richiesta(vec![]), std::sync::Arc::new(NessunoStrumento), tx, CancellationToken::new())
                .await
                .unwrap_err(),
            ErroreMotore::Rete(_)
        ));
    }

    /// Cancelling the token stops the request mid-stream and returns the partial text.
    #[tokio::test]
    async fn fermata_a_meta() {
        let f = Finto::default();
        let pezzi: Vec<Vec<u8>> = (0..50)
            .map(|i| sse(&[&format!(r#"{{"choices":[{{"delta":{{"content":"p{i} "}}}}]}}"#)]))
            .collect();
        f.risposte.lock().unwrap().push(Risposta::Flusso(pezzi, 30));
        let url = avvia(f).await;
        let (tx, mut rx) = mpsc::channel(64);
        let stop = CancellationToken::new();
        let s2 = stop.clone();
        tokio::spawn(async move {
            // Ferma dopo il secondo pezzo.
            let mut n = 0;
            while let Some(e) = rx.recv().await {
                if matches!(e, Evento::Testo { .. }) {
                    n += 1;
                    if n == 2 {
                        s2.cancel();
                    }
                }
            }
        });
        let esito = motore(&url)
            .invia(richiesta(vec![]), std::sync::Arc::new(NessunoStrumento), tx, stop)
            .await
            .unwrap();
        assert_eq!(esito.motivo, MotivoFine::Fermata);
        assert!(esito.testo.starts_with("p0 p1"), "{}", esito.testo);
        assert!(!esito.testo.contains("p40"));
    }

    /// An `Esecutore` that records its calls `(name, arguments)` for assertions and always
    /// returns a fixed successful result.
    struct Contatore(Mutex<Vec<(String, Value)>>);

    #[async_trait]
    impl Esecutore for Contatore {
        /// Records the call and returns a fixed successful result.
        async fn esegui(&self, nome: &str, argomenti: Value) -> RisultatoStrumento {
            self.0.lock().unwrap().push((nome.to_string(), argomenti.clone()));
            RisultatoStrumento {
                contenuto: "Anna: protagonista".into(),
                errore: false,
                riassunto: "ha letto Anna".into(),
            }
        }
    }

    /// A tool-call round: split calls across events, one with invalid arguments fed back as an
    /// error, and the results sent in the follow-up request.
    #[tokio::test]
    async fn giro_di_strumenti() {
        let f = Finto::default();
        f.risposte.lock().unwrap().extend([
            // Due chiamate, a frammenti; la seconda con argomenti non validi.
            Risposta::Flusso(
                vec![sse(&[
                    r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"leggi_oggetto","arguments":"{\"id\":"}}]}}]}"#,
                    r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"o1\"}"}},{"index":1,"id":"c2","function":{"name":"cerca","arguments":"{rotto"}}]}}]}"#,
                    r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":10,"completion_tokens":3}}"#,
                    "[DONE]",
                ])],
                0,
            ),
            Risposta::Flusso(
                vec![sse(&[
                    r#"{"choices":[{"delta":{"content":"Anna è la protagonista."},"finish_reason":"stop"}],"usage":{"prompt_tokens":30,"completion_tokens":6}}"#,
                    "[DONE]",
                ])],
                0,
            ),
        ]);
        let url = avvia(f.clone()).await;
        let es = std::sync::Arc::new(Contatore(Mutex::new(vec![])));
        let def = DefStrumento {
            nome: "leggi_oggetto".into(),
            descrizione: "Legge".into(),
            schema: json!({"type":"object"}),
        };
        let (tx, rx) = mpsc::channel(64);
        let esito =
            motore(&url).invia(richiesta(vec![def]), es.clone(), tx, CancellationToken::new()).await.unwrap();
        let eventi = raccogli(rx).await;
        assert_eq!(esito.testo, "Anna è la protagonista.");
        assert_eq!(esito.uso.unwrap().token_in, Some(40));
        assert_eq!(*es.0.lock().unwrap(), vec![("leggi_oggetto".to_string(), json!({"id":"o1"}))]);
        assert!(eventi.iter().any(|e| matches!(e, Evento::Strumento { stato: StatoStrumento::Fallito { .. }, nome, .. } if nome == "cerca")));
        // La seconda chiamata porta le chiamate e i risultati.
        let (_, v) = f.ricevute.lock().unwrap()[1].clone();
        let msgs = v["messages"].as_array().unwrap();
        assert_eq!(msgs[2]["tool_calls"][0]["function"]["arguments"], "{\"id\":\"o1\"}");
        assert_eq!(msgs[3]["role"], "tool");
        assert_eq!(msgs[3]["content"], "Anna: protagonista");
        assert!(msgs[4]["content"].as_str().unwrap().contains("argomenti non validi"));
        assert_eq!(f.ricevute.lock().unwrap()[0].1["tools"][0]["function"]["name"], "leggi_oggetto");
    }

    /// The tool-round limit is enforced, and `modelli`/`provider` parse the listings sorted by
    /// id (and by price for providers).
    #[tokio::test]
    async fn limite_dei_giri_e_modelli() {
        let f = Finto::default();
        let chiamata = Risposta::Flusso(
            vec![sse(&[
                r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c","function":{"name":"x","arguments":"{}"}}]},"finish_reason":"tool_calls"}]}"#,
                "[DONE]",
            ])],
            0,
        );
        f.risposte.lock().unwrap().extend([chiamata.clone(), chiamata.clone(), chiamata]);
        let url = avvia(f).await;
        let mut r =
            richiesta(vec![DefStrumento { nome: "x".into(), descrizione: "".into(), schema: json!({}) }]);
        r.limiti.giri = 2;
        let (tx, _rx) = mpsc::channel(64);
        let esito = motore(&url)
            .invia(r, std::sync::Arc::new(NessunoStrumento), tx, CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(esito.motivo, MotivoFine::Limite { quale: "giri di strumenti".into() });
        let m = motore(&url).modelli().await.unwrap();
        assert_eq!(m.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["alfa/beta", "zeta"]);
        assert_eq!(
            (m[0].nome.as_deref(), m[0].contesto, m[0].prezzo_in, m[0].prezzo_out),
            (Some("Alfa: Beta"), Some(128000), Some(0.3), Some(1.2))
        );
        let p = motore(&url).provider("alfa/beta").await.unwrap();
        assert_eq!(
            p.iter().map(|p| p.slug.as_str()).collect::<Vec<_>>(),
            ["relace/fp4", "deepinfra"],
            "dal più economico"
        );
        assert_eq!((p[0].quantizzazione.as_deref(), p[1].quantizzazione.as_deref()), (Some("fp4"), None));
        // Un servizio che non elenca i provider: nessuno, senza errore.
        assert!(motore(&url).provider("zeta").await.unwrap().is_empty());
        assert!(motore(&url).provider("x/y").await.unwrap().is_empty());
    }

    /// A chosen provider is sent in the request as `provider.only`; none is sent without a choice.
    #[tokio::test]
    async fn provider_scelto_nella_richiesta() {
        let f = Finto::default();
        let fine = || {
            Risposta::Flusso(
                vec![sse(&[r#"{"choices":[{"delta":{"content":"ok"},"finish_reason":"stop"}]}"#, "[DONE]"])],
                0,
            )
        };
        f.risposte.lock().unwrap().extend([fine(), fine()]);
        let url = avvia(f.clone()).await;
        let mut r = richiesta(vec![]);
        r.provider = Some("relace/fp4".into());
        let (tx, _rx) = mpsc::channel(64);
        motore(&url)
            .invia(r, std::sync::Arc::new(NessunoStrumento), tx, CancellationToken::new())
            .await
            .unwrap();
        let (tx, _rx) = mpsc::channel(64);
        motore(&url)
            .invia(richiesta(vec![]), std::sync::Arc::new(NessunoStrumento), tx, CancellationToken::new())
            .await
            .unwrap();
        let v = f.ricevute.lock().unwrap();
        assert_eq!(v[0].1["provider"], json!({ "only": ["relace/fp4"], "allow_fallbacks": false }));
        assert!(v[1].1.get("provider").is_none(), "senza scelta, niente provider");
    }
}
