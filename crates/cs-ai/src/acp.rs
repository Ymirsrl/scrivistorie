//! CLI agents via ACP v1 (phase 11.4): Claude Code (`claude-agent-acp`), Codex
//! (`codex-acp`), Gemini CLI (`gemini --acp`), OpenCode, Goose…
//!
//! Scrivistorie plays the part of the editor (the ACP «client»): it starts the agent as
//! a child process and talks to it in JSON-RPC over stdin and stdout, one line per message.
//!
//! - **Startup**: the command without a shell, with a reduced environment (PATH, HOME,
//!   language, proxy and the providers' variables, plus the configured ones), in an empty
//!   folder of the dialogue that is removed with it; on Unix in its own process group, closed at
//!   the end with all its children (even the ones the agent leaves alive).
//! - **Session**: `initialize` (version 1, no file or terminal capabilities), then
//!   `session/new` with the Scrivistorie MCP server (HTTP if the agent declares it, else
//!   stdio through the bridge), then `session/prompt`. If the agent can, the session of the
//!   previous message is resumed with `session/load`; otherwise each message opens a new one,
//!   with the dialogue history in the prompt.
//! - **Updates**: text and reasoning arrive in pieces; the agent's tools become lines in
//!   the thread (the Scrivistorie ones already have theirs from the MCP server).
//! - **Permissions**: the Scrivistorie tools are allowed; everything else (file, terminal,
//!   web) is denied. This is a limitation, not a sandbox: an agent can still use its own
//!   tools without asking (see docs/ai-piano.md).
//! - **Stopping**: `session/cancel`, then a few seconds of waiting, then the process is
//!   closed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::config::Agente;
use crate::dialogo::Ruolo;
use crate::mcp::{RegistroMcp, Titolare, NOME};
use crate::motore::{
    Capacita, ErroreMotore, Esecutore, Esito, Evento, MotivoFine, Motore, Richiesta, StatoStrumento,
};
use crate::strumenti::{LEGGONO, SCRIVONO};

/// How long to wait for the agent to stop after `session/cancel`.
const ATTESA_STOP: Duration = Duration::from_secs(5);
/// How long to wait for the startup (`initialize` and `session/new`).
const ATTESA_AVVIO: Duration = Duration::from_secs(60);

/// An ACP agent, ready to answer one response.
///
/// Describes how to reach the agent (its executable and configuration), the
/// Scrivistorie MCP server to offer it, where to put its working folder and an
/// optional session to resume. Implements the [`Motore`] trait.
pub struct MotoreAcp {
    /// The agent's configuration (command, arguments, environment).
    pub agente: Agente,
    /// The MCP server registry used to issue per-response tokens.
    pub mcp: Arc<RegistroMcp>,
    /// Who the response runs for (the dialogue and its tools).
    pub titolare: Titolare,
    /// `http://127.0.0.1:<port>/mcp`, if the server knows it.
    pub mcp_url: Option<String>,
    /// The stdio MCP bridge executable (the app, `scrivistorie`), for agents without HTTP.
    pub ponte: Option<PathBuf>,
    /// Where to create the agent's folder: one per dialogue (`<cartelle>/<dialogo>`),
    /// empty and stable, because agents bind their sessions to the folder.
    pub cartelle: PathBuf,
    /// The session to resume (from the previous message), if the agent supports it.
    pub riprendi: Option<String>,
}

/// The environment variables passed to the agent: the ones needed to find programs,
/// configuration and access, and to reach the network.
const AMBIENTE: [&str; 33] = [
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TERM",
    "TMPDIR",
    "TEMP",
    "TMP",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
    "XDG_RUNTIME_DIR",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "WINDIR",
    "APPDATA",
    "LOCALAPPDATA",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "COMSPEC",
    "PATHEXT",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "NO_PROXY",
    "NODE_EXTRA_CA_CERTS",
];
/// The prefixes of the providers' variables (API keys and agent settings).
const PREFISSI: [&str; 8] =
    ["ANTHROPIC_", "CLAUDE_", "OPENAI_", "CODEX_", "GEMINI_", "GOOGLE_", "OPENCODE_", "GOOSE_"];

/// The reduced environment for the agent: the variables to find programs, configuration and
/// access, and to go out to the network, plus the provider ones.
///
/// Built from the current process environment; the allowed names are matched
/// case-insensitively, plus the provider prefixes and `SSL_CERT_FILE`.
fn ambiente_ridotto() -> Vec<(String, String)> {
    std::env::vars()
        .filter(|(k, _)| {
            let u = k.to_ascii_uppercase();
            AMBIENTE.contains(&u.as_str())
                || PREFISSI.iter().any(|p| u.starts_with(p))
                || u == "SSL_CERT_FILE"
        })
        .collect()
}

/// Finds a command in the `PATH` (with the `PATHEXT` extensions on Windows).
///
/// A command containing a path separator is checked directly as a file; otherwise every
/// `PATH` directory is searched with each extension. `None` when not found.
pub fn trova_nel_path(comando: &str) -> Option<PathBuf> {
    // In un flatpak l'agente gira sul sistema: lo si cerca lì.
    if cs_core::ambiente::in_flatpak() {
        return cs_core::ambiente::cerca_sul_sistema(comando);
    }
    let p = Path::new(comando);
    if p.components().count() > 1 {
        return p.is_file().then(|| p.to_path_buf());
    }
    let estensioni: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT".into())
            .split(';')
            .map(|e| e.to_ascii_lowercase())
            .collect()
    } else {
        vec![String::new()]
    };
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for e in &estensioni {
            let f = dir.join(format!("{comando}{e}"));
            if f.is_file() {
                return Some(f);
            }
        }
    }
    None
}

/// The command to start, in `cartella`: on Windows the `.cmd` scripts (npm's) go through
/// `cmd /c`.
///
/// Resolves the executable in the `PATH` first ([`trova_nel_path`]), failing with
/// [`ErroreMotore::Configurazione`] when missing, and attaches the agent's arguments and
/// environment: the reduced one ([`ambiente_ridotto`]) plus the agent's own variables. In a
/// flatpak the agent runs on the host ([`cs_core::ambiente::sul_sistema`]) with the host
/// session's environment plus the agent's own variables: the sandbox's (`PATH`, `XDG_…`)
/// would be wrong there.
fn comando(agente: &Agente, cartella: &Path) -> Result<Command, ErroreMotore> {
    let trovato = trova_nel_path(&agente.comando).ok_or_else(|| {
        ErroreMotore::Configurazione(cs_i18n::tr!("ai-comando-non-trova-installalo-indica", v0 = agente.nome, v1 = agente.comando))
    })?;
    let script = trovato
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    let mut c = if script {
        let mut c = std::process::Command::new("cmd");
        c.arg("/d").arg("/c").arg(&trovato);
        c
    } else {
        std::process::Command::new(&trovato)
    };
    c.args(&agente.argomenti);
    // Dentro un'AppImage: l'agente con le librerie del sistema, non con quelle dell'AppImage.
    for (k, v) in cs_core::ambiente::ambiente_host() {
        match v {
            Some(v) => c.env(k, v),
            None => c.env_remove(k),
        };
    }
    c.current_dir(cartella);
    if !cs_core::ambiente::in_flatpak() {
        c.env_clear().envs(ambiente_ridotto());
    }
    c.envs(&agente.ambiente);
    Ok(Command::from(cs_core::ambiente::sul_sistema(c)))
}

/// A message from the agent that is not a response.
enum DallAgente {
    /// A request from the agent that expects a reply.
    Richiesta { id: Value, metodo: String, params: Value },
    /// A notification from the agent (no reply expected).
    Notifica { metodo: String, params: Value },
}

/// The pending request ids mapped to the channel end that receives their response
/// (an error as `(code, message)`).
type Attese = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, (i64, String)>>>>>;

/// The JSON-RPC connection with the agent.
///
/// A mutex-wrapped stdin (writes are serialized), the map of pending requests and the
/// incremental message id.
struct Connessione {
    /// The child's stdin, writes locked.
    stdin: tokio::sync::Mutex<ChildStdin>,
    /// The pending requests by id.
    attese: Attese,
    /// The next message id.
    prossimo: AtomicU64,
}

impl Connessione {
    /// Writes one JSON-RPC message (a line) to the agent.
    ///
    /// Serializes `v`, appends a newline and writes and flushes it to stdin.
    /// [`ErroreMotore::Protocollo`] on serialization or I/O failure.
    async fn scrivi(&self, v: Value) -> Result<(), ErroreMotore> {
        let mut s = serde_json::to_string(&v).map_err(|e| ErroreMotore::Protocollo(e.to_string()))?;
        s.push('\n');
        let mut w = self.stdin.lock().await;
        w.write_all(s.as_bytes())
            .await
            .map_err(|e| ErroreMotore::Protocollo(cs_i18n::tr!("ai-agente-non-ascolta-piu", e = e)))?;
        w.flush().await.map_err(|e| ErroreMotore::Protocollo(e.to_string()))
    }

    /// Sends a request; the response arrives with the receiver.
    ///
    /// Allocates the next id, registers the sender, writes the message and returns the
    /// `oneshot` receiver that the reading task completes. Dropping the receiver
    /// cancels the wait.
    async fn manda(
        &self,
        metodo: &str,
        params: Value,
    ) -> Result<oneshot::Receiver<Result<Value, (i64, String)>>, ErroreMotore> {
        let id = self.prossimo.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.attese.lock().unwrap_or_else(|e| e.into_inner()).insert(id, tx);
        self.scrivi(json!({ "jsonrpc": "2.0", "id": id, "method": metodo, "params": params })).await?;
        Ok(rx)
    }

    /// Sends a notification (without an id).
    ///
    /// Fire-and-forget at the protocol level, but I/O errors still surface.
    async fn notifica(&self, metodo: &str, params: Value) -> Result<(), ErroreMotore> {
        self.scrivi(json!({ "jsonrpc": "2.0", "method": metodo, "params": params })).await
    }

    /// Replies to a request the agent made, with a result or an error.
    ///
    /// Writes either a `result` or an `error { code, message }` JSON-RPC response.
    async fn rispondi(&self, id: Value, esito: Result<Value, (i64, String)>) -> Result<(), ErroreMotore> {
        let v = match esito {
            Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
            Err((code, message)) => {
                json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
            }
        };
        self.scrivi(v).await
    }
}

/// Reads the agent's lines: the responses go to who is waiting, the rest to the channel.
///
/// Runs on a spawned task. A line with a `method` and an `id` is a
/// [`DallAgente::Richiesta`]; with a `method` only, a [`DallAgente::Notifica`]; with an
/// `id` only, the response to the matching pending request (or dropped when none
/// waits). Non-JSON lines are debug-logged and skipped. When stdout closes, every
/// still-pending request is failed.
fn leggi(stdout: tokio::process::ChildStdout, attese: Attese, tx: mpsc::Sender<DallAgente>) {
    cs_i18n::spawn(async move {
        let mut righe = BufReader::new(stdout).lines();
        while let Ok(Some(r)) = righe.next_line().await {
            let Ok(v) = serde_json::from_str::<Value>(r.trim()) else {
                if !r.trim().is_empty() {
                    tracing::debug!("riga non JSON dall'agente: {}", r.chars().take(200).collect::<String>());
                }
                continue;
            };
            let metodo = v.get("method").and_then(Value::as_str).map(str::to_string);
            let id = v.get("id").cloned().filter(|i| !i.is_null());
            match (metodo, id) {
                (Some(metodo), Some(id)) => {
                    let params = v.get("params").cloned().unwrap_or(Value::Null);
                    let _ = tx.send(DallAgente::Richiesta { id, metodo, params }).await;
                }
                (Some(metodo), None) => {
                    let params = v.get("params").cloned().unwrap_or(Value::Null);
                    let _ = tx.send(DallAgente::Notifica { metodo, params }).await;
                }
                (None, Some(id)) => {
                    let Some(n) = id.as_u64() else { continue };
                    let Some(w) = attese.lock().unwrap_or_else(|e| e.into_inner()).remove(&n) else {
                        continue;
                    };
                    let esito = match v.get("error") {
                        Some(e) => Err((
                            e.get("code").and_then(Value::as_i64).unwrap_or(0),
                            e.get("message").and_then(Value::as_str).unwrap_or("errore").to_string(),
                        )),
                        None => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
                    };
                    let _ = w.send(esito);
                }
                (None, None) => {}
            }
        }
        // Chiuso: chi aspetta ancora riceve un errore.
        attese.lock().unwrap_or_else(|e| e.into_inner()).clear();
    });
}

/// The last lines of stderr, to explain an error.
///
/// A background task keeps a rolling window of the last 20 lines; error paths append
/// them to their message when non-empty.
fn coda_stderr(stderr: tokio::process::ChildStderr) -> Arc<Mutex<Vec<String>>> {
    let coda = Arc::new(Mutex::new(Vec::new()));
    let c = Arc::clone(&coda);
    cs_i18n::spawn(async move {
        let mut righe = BufReader::new(stderr).lines();
        while let Ok(Some(r)) = righe.next_line().await {
            tracing::debug!(target: "cs_ai::acp", "{r}");
            let mut v = c.lock().unwrap_or_else(|e| e.into_inner());
            v.push(r);
            if v.len() > 20 {
                v.remove(0);
            }
        }
    });
    coda
}

/// The agent's process, closed with its whole group when left.
///
/// On Unix the child is started in its own process group, so closing it can also reach
/// every grandchild the agent leaves behind; the shutdown first signals the group,
/// then hard-kills it.
struct Processo {
    /// The child process handle.
    figlio: Child,
}

impl Processo {
    /// Closes the process: the whole group on Unix, then a hard kill, then the child.
    ///
    /// Unix: `kill -TERM` the group and wait up to 2s; then `kill -KILL` the group
    /// again (in case the leader already exited but children remain), then `start_kill`
    /// and wait up to 2s on the child. Failures to kill are ignored.
    async fn chiudi(&mut self) {
        #[cfg(unix)]
        if let Some(pid) = self.figlio.id() {
            // Tutto il gruppo (creato all'avvio): anche i figli che l'agente lascia vivi.
            let gruppo = |segnale: &str| {
                let _ = cs_core::ambiente::per_il_sistema(&mut std::process::Command::new("kill"))
                    .args([segnale, "--", &format!("-{pid}")])
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
            };
            gruppo("-TERM");
            if tokio::time::timeout(Duration::from_secs(2), self.figlio.wait()).await.is_err() {
                gruppo("-KILL");
            }
            // Anche se il capogruppo è già uscito, i figli rimasti nel gruppo si chiudono.
            gruppo("-KILL");
        }
        let _ = self.figlio.start_kill();
        let _ = tokio::time::timeout(Duration::from_secs(2), self.figlio.wait()).await;
    }
}

/// The prompt text: instructions, conversation so far, message.
///
/// Wraps the system text in `<istruzioni>`, tells the agent to use only the
/// Scrivistorie tools, and — when `con_storia` is true — replays the earlier messages
/// in `<conversazione>` before the current one.
fn prompt(r: &Richiesta, con_storia: bool) -> String {
    let mut t = String::new();
    t.push_str("<istruzioni>\n");
    t.push_str(r.sistema.trim());
    t.push_str(&format!(
        "\n\nGli strumenti di Scrivistorie sono nel server MCP «{NOME}». Non usare altri strumenti (file, terminale, \
         web): lavora solo con i testi qui sotto e con gli strumenti di Scrivistorie.\n</istruzioni>\n\n"
    ));
    let (ultimo, prima) = r.messaggi.split_last().map(|(u, p)| (Some(u), p)).unwrap_or((None, &[]));
    if con_storia && !prima.is_empty() {
        t.push_str("<conversazione>\n");
        for m in prima {
            let chi = if m.ruolo == Ruolo::Utente { "Utente" } else { "AI" };
            t.push_str(&format!("[{chi}]\n{}\n\n", m.testo.trim()));
        }
        t.push_str("</conversazione>\n\n");
    }
    if let Some(u) = ultimo {
        t.push_str(u.testo.trim());
    }
    t
}

/// Whether a tool title names one of our tools, so its permission can be granted on its own.
///
/// Only the exact forms agents use are recognized, for a tool that exists: the server name and
/// the tool (`mcp__scrivistorie__commenta`, `scrivistorie/commenta`, also with `.`, `:`, `__`
/// or a space, and `Tool: ` or `MCP: ` in front), the tool with the server in brackets
/// (`commenta (scrivistorie MCP Server)`), or the bare name of a tool in [`SCRIVONO`].
/// Merely containing the name is not enough: the title of a shell command carries its text
/// (`cat scrivistorie.md; …`), and that one must be refused. The title is written by the
/// agent, so this stays a filter and not a security boundary.
fn di_scrivistorie(titolo: &str) -> bool {
    let t = titolo.trim().to_lowercase();
    if SCRIVONO.contains(&t.as_str()) {
        return true;
    }
    let noto = |s: &str| SCRIVONO.contains(&s) || LEGGONO.contains(&s);
    let t = ["mcp__", "tool: ", "mcp: "].iter().find_map(|p| t.strip_prefix(p)).unwrap_or(&t);
    if let Some(resto) = t.strip_prefix(NOME) {
        return ["__", "/", ".", ": ", ":", " "].iter().any(|sep| resto.strip_prefix(sep).is_some_and(noto));
    }
    t.split_once(" (").is_some_and(|(nome, server)| {
        noto(nome) && server.strip_suffix(')').is_some_and(|s| s == NOME || s.strip_suffix(" mcp server") == Some(NOME))
    })
}

/// The `text` of a text-type content block, if any.
///
/// `content` is an ACP `content` block; only blocks whose `type` is `"text"` are
/// looked at.
fn testo_di(content: &Value) -> Option<&str> {
    (content.get("type").and_then(Value::as_str) == Some("text"))
        .then(|| content.get("text").and_then(Value::as_str))
        .flatten()
}

/// Picks a permission option: the first of the wanted kinds, in order of preference.
///
/// Returns the `optionId` of the first option whose `kind` appears in `generi`, if any.
fn opzione(options: &Value, generi: &[&str]) -> Option<String> {
    let opts = options.as_array()?;
    generi.iter().find_map(|g| {
        opts.iter()
            .find(|o| o.get("kind").and_then(Value::as_str) == Some(g))
            .and_then(|o| o.get("optionId").and_then(Value::as_str))
            .map(str::to_string)
    })
}

impl MotoreAcp {
    /// The MCP server description for the agent: over HTTP if possible, otherwise over stdio
    /// with the bridge.
    ///
    /// The HTTP form carries the `Authorization` header with the bearer `token`; the
    /// stdio form runs the `mcp-ponte` bridge command, passing the URL and the token in
    /// its environment. Both `mcp_url` and `ponte` missing is an
    /// [`ErroreMotore::Configurazione`].
    fn server_mcp(&self, token: &str, http: bool) -> Result<Value, ErroreMotore> {
        match (&self.mcp_url, &self.ponte) {
            (Some(url), _) if http => Ok(json!({
                "type": "http",
                "name": NOME,
                "url": url,
                "headers": [{ "name": "Authorization", "value": format!("Bearer {token}") }]
            })),
            (Some(url), Some(ponte)) => Ok(json!({
                "name": NOME,
                "command": ponte,
                "args": ["mcp-ponte"],
                "env": [
                    { "name": "SCRIVISTORIE_MCP_URL", "value": url },
                    { "name": "SCRIVISTORIE_MCP_TOKEN", "value": token }
                ]
            })),
            _ => Err(ErroreMotore::Configurazione(
                cs_i18n::tr!("ai-server-mcp-scrivistorie-non-raggiungibile"),
            )),
        }
    }

    /// Runs a whole session against the agent: initialize, the MCP server, the prompt, and
    /// the updates until the answer arrives (or the stop request fires).
    ///
    /// Negotiates ACP version 1, registers a per-response MCP token, optionally resumes
    /// the previous session (replying `-32601` to anything else during the load), sends
    /// the prompt and streams [`Evento`]s for text, thoughts, tools and permissions.
    /// A stop token or the time limit cancels the session and waits [`ATTESA_STOP`].
    /// Returns the [`Esito`] (completed, limited, refused or stopped), or an
    /// [`ErroreMotore`] on protocol or configuration failures.
    async fn sessione(
        &self,
        r: Richiesta,
        esecutore: Arc<dyn Esecutore>,
        out: mpsc::Sender<Evento>,
        stop: CancellationToken,
        cartella: &Path,
        processo: &mut Option<Processo>,
    ) -> Result<Esito, ErroreMotore> {
        let mut cmd = comando(&self.agente, cartella)?;
        cmd.stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        #[cfg(unix)]
        cmd.process_group(0);
        let mut figlio = cmd
            .spawn()
            .map_err(|e| ErroreMotore::Configurazione(cs_i18n::tr!("ai-non-avvia", v0 = self.agente.nome, e = e)))?;
        let stdin = figlio.stdin.take().ok_or_else(|| ErroreMotore::Protocollo("stdin".into()))?;
        let stdout = figlio.stdout.take().ok_or_else(|| ErroreMotore::Protocollo("stdout".into()))?;
        let stderr = figlio.stderr.take().map(coda_stderr);
        *processo = Some(Processo { figlio });
        let conn = Connessione {
            stdin: tokio::sync::Mutex::new(stdin),
            attese: Attese::default(),
            prossimo: AtomicU64::new(1),
        };
        let (tx, mut rx) = mpsc::channel::<DallAgente>(256);
        leggi(stdout, Arc::clone(&conn.attese), tx);
        let spiega = |e: String| {
            let coda = stderr
                .as_ref()
                .map(|c| c.lock().unwrap_or_else(|e| e.into_inner()).join("\n"))
                .unwrap_or_default();
            if coda.trim().is_empty() {
                e
            } else {
                format!("{e}\n{}", coda.trim())
            }
        };
        let attendi = |rx: oneshot::Receiver<Result<Value, (i64, String)>>, cosa: &'static str| async move {
            match tokio::time::timeout(ATTESA_AVVIO, rx).await {
                Err(_) => Err((0, cs_i18n::tr!("ai-agente-non-risponde", cosa = cosa))),
                Ok(Err(_)) => Err((0, cs_i18n::tr!("ai-agente-chiuso", cosa = cosa))),
                Ok(Ok(r)) => r,
            }
        };

        // 1. initialize
        let init = conn
            .manda(
                "initialize",
                json!({
                    "protocolVersion": 1,
                    "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false },
                    "clientInfo": { "name": "scrivistorie", "title": "Scrivistorie", "version": env!("CARGO_PKG_VERSION") }
                }),
            )
            .await?;
        let init = tokio::select! {
            r = attendi(init, "avvio") => r.map_err(|(_, m)| ErroreMotore::Protocollo(spiega(m)))?,
            _ = stop.cancelled() => return Ok(Esito { testo: String::new(), motivo: MotivoFine::Fermata, uso: None }),
        };
        if init.get("protocolVersion").and_then(Value::as_u64) != Some(1) {
            return Err(ErroreMotore::Protocollo(cs_i18n::tr!("ai-parla-versione-acp-scrivistorie-non", v0 = self.agente.nome, v1 = init.get("protocolVersion").cloned().unwrap_or(Value::Null))));
        }
        let http =
            init.pointer("/agentCapabilities/mcpCapabilities/http").and_then(Value::as_bool) == Some(true);
        let carica = init.pointer("/agentCapabilities/loadSession").and_then(Value::as_bool) == Some(true);

        // 2. Il server MCP, con un token che vale per questa risposta.
        let biglietto = self.mcp.registra(self.titolare, esecutore, r.strumenti.clone(), out.clone());
        let server = self.server_mcp(&biglietto.token, http || self.ponte.is_none())?;

        // La sessione di prima, se l'agente sa riprenderla: la storia ce l'ha già lui. Durante
        // il caricamento l'agente rimanda la storia: non si mostra.
        let mut ripresa = None;
        if let (Some(id), true) = (&self.riprendi, carica) {
            let mut caricamento = conn
                .manda(
                    "session/load",
                    json!({ "sessionId": id, "cwd": cartella, "mcpServers": [server.clone()] }),
                )
                .await?;
            let esito = loop {
                tokio::select! {
                    r = &mut caricamento => break r.ok().and_then(Result::ok),
                    Some(m) = rx.recv() => if let DallAgente::Richiesta { id, metodo, .. } = m {
                        conn.rispondi(id, Err((-32601, cs_i18n::tr!("ai-non-durante-caricamento", metodo = metodo)))).await?;
                    },
                    _ = tokio::time::sleep(ATTESA_AVVIO) => break None,
                    _ = stop.cancelled() => return Ok(Esito { testo: String::new(), motivo: MotivoFine::Fermata, uso: None }),
                }
            };
            // La risposta può arrivare prima che il ciclo abbia letto la storia rimandata (le
            // notifiche sono già in coda, l'ordine di `select!` è casuale): si scarta il resto.
            while let Ok(m) = rx.try_recv() {
                if let DallAgente::Richiesta { id, metodo, .. } = m {
                    conn.rispondi(id, Err((-32601, cs_i18n::tr!("ai-non-durante-caricamento", metodo = metodo)))).await?;
                }
            }
            match esito {
                Some(_) => ripresa = Some(id.clone()),
                None => {
                    tracing::info!(agente = %self.agente.id, "sessione non ripresa: se ne apre una nuova")
                }
            }
        }
        let sessione = if let Some(s) = ripresa.clone() {
            s
        } else {
            let nuova = conn.manda("session/new", json!({ "cwd": cartella, "mcpServers": [server] })).await?;
            let s = tokio::select! {
                r = attendi(nuova, "sessione") => match r {
                    Ok(v) => v.get("sessionId").and_then(Value::as_str).map(str::to_string)
                        .ok_or_else(|| ErroreMotore::Protocollo(cs_i18n::tr!("ai-sessione-senza-id")))?,
                    Err((-32000, m)) => return Err(ErroreMotore::Accesso(cs_i18n::tr!("ai-chiede-accedere-aprilo-volta-terminale", v0 = self.agente.nome, m = m))),
                    Err((_, m)) => return Err(ErroreMotore::Protocollo(spiega(m))),
                },
                _ = stop.cancelled() => return Ok(Esito { testo: String::new(), motivo: MotivoFine::Fermata, uso: None }),
            };
            if carica {
                let _ = out.send(Evento::Sessione { id: s.clone() }).await;
            }
            s
        };

        // 3. Il prompt (senza la storia se la sessione è ripresa), e gli aggiornamenti finché
        // arriva la risposta.
        let testo_prompt = prompt(&r, ripresa.is_none());
        let mut risposta = conn
            .manda(
                "session/prompt",
                json!({ "sessionId": sessione, "prompt": [{ "type": "text", "text": testo_prompt }] }),
            )
            .await?;
        let mut testo = String::new();
        let mut strumenti: HashMap<String, (String, bool)> = HashMap::new();
        // Gli strumenti a cui si è negato il permesso: la loro riga c'è già.
        let mut negati: std::collections::HashSet<String> = std::collections::HashSet::new();
        let scadenza = tokio::time::Instant::now() + Duration::from_secs(r.limiti.secondi.max(1));
        let mut fermata: Option<MotivoFine> = None;
        let mut limite_stop: Option<tokio::time::Instant> = None;
        loop {
            let attesa_stop = async {
                match limite_stop {
                    Some(t) => tokio::time::sleep_until(t).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                // Prima i messaggi già arrivati: la risposta al prompt arriva dopo gli ultimi
                // pezzi di testo, ma passa da un altro canale.
                biased;
                Some(m) = rx.recv() => match m {
                    DallAgente::Notifica { metodo, params } if metodo == "session/update" => {
                        let u = params.get("update").cloned().unwrap_or(Value::Null);
                        match u.get("sessionUpdate").and_then(Value::as_str).unwrap_or_default() {
                            "agent_message_chunk" => if let Some(t) = u.get("content").and_then(testo_di) {
                                testo.push_str(t);
                                let _ = out.send(Evento::Testo { testo: t.to_string() }).await;
                            },
                            "agent_thought_chunk" => if let Some(t) = u.get("content").and_then(testo_di) {
                                let _ = out.send(Evento::Pensiero { testo: t.to_string() }).await;
                            },
                            "tool_call" | "tool_call_update" => {
                                let id = u.get("toolCallId").and_then(Value::as_str).unwrap_or_default().to_string();
                                let titolo = u.get("title").and_then(Value::as_str).map(str::to_string);
                                let voce = strumenti.entry(id.clone()).or_insert_with(|| {
                                    let t = titolo.clone().unwrap_or_else(|| "strumento".into());
                                    let nostro = di_scrivistorie(&t);
                                    (t, nostro)
                                });
                                if let Some(t) = titolo { voce.1 |= di_scrivistorie(&t); voce.0 = t; }
                                let (titolo, nostro) = voce.clone();
                                if nostro || negati.contains(&id) { continue; }
                                let stato = match u.get("status").and_then(Value::as_str) {
                                    Some("completed") => Some(StatoStrumento::Riuscito { riassunto: cs_i18n::tr!("ai-tool-used", titolo = titolo) }),
                                    Some("failed") => Some(StatoStrumento::Fallito { errore: cs_i18n::tr!("ai-tool-failed", titolo = titolo) }),
                                    _ if u.get("sessionUpdate").and_then(Value::as_str) == Some("tool_call") => Some(StatoStrumento::Avviato),
                                    _ => None,
                                };
                                if let Some(stato) = stato {
                                    let _ = out.send(Evento::Strumento { id: format!("acp-{id}"), nome: titolo, stato }).await;
                                }
                            }
                            _ => {}
                        }
                    }
                    DallAgente::Notifica { .. } => {}
                    DallAgente::Richiesta { id, metodo, params } => {
                        let esito = if metodo == "session/request_permission" {
                            let call = params.get("toolCall").cloned().unwrap_or(Value::Null);
                            let tid = call.get("toolCallId").and_then(Value::as_str).unwrap_or_default();
                            let titolo = call.get("title").and_then(Value::as_str).map(str::to_string)
                                .or_else(|| strumenti.get(tid).map(|s| s.0.clone()))
                                .unwrap_or_else(|| cs_i18n::tr!("ai-an-action"));
                            let nostro = di_scrivistorie(&titolo) || strumenti.get(tid).is_some_and(|s| s.1);
                            let opts = params.get("options").cloned().unwrap_or(Value::Null);
                            let scelta = if nostro {
                                opzione(&opts, &["allow_once", "allow_always"])
                            } else {
                                negati.insert(tid.to_string());
                                let _ = out.send(Evento::Strumento {
                                    id: format!("permesso-{tid}"),
                                    nome: titolo.clone(),
                                    stato: StatoStrumento::Fallito { errore: cs_i18n::tr!("ai-permission-denied", titolo = titolo) },
                                }).await;
                                opzione(&opts, &["reject_once", "reject_always"])
                            };
                            Ok(match scelta {
                                Some(o) => json!({ "outcome": { "outcome": "selected", "optionId": o } }),
                                None => json!({ "outcome": { "outcome": "cancelled" } }),
                            })
                        } else {
                            // Nessuna capacità su file né terminale.
                            Err((-32601, cs_i18n::tr!("ai-non-disponibile-scrivistorie", metodo = metodo)))
                        };
                        conn.rispondi(id, esito).await?;
                    }
                },
                esito = &mut risposta => {
                    let motivo = match esito {
                        Ok(Ok(v)) => match v.get("stopReason").and_then(Value::as_str).unwrap_or("end_turn") {
                            "max_tokens" => MotivoFine::Troncata,
                            "max_turn_requests" => MotivoFine::Limite { quale: cs_i18n::tr!("ai-turni-dell-agente") },
                            "refusal" => MotivoFine::Rifiutata,
                            "cancelled" => fermata.clone().unwrap_or(MotivoFine::Fermata),
                            _ => fermata.clone().unwrap_or(MotivoFine::Completata),
                        },
                        Ok(Err((_, m))) if fermata.is_none() => return Err(ErroreMotore::Protocollo(spiega(m))),
                        Err(_) if fermata.is_none() => return Err(ErroreMotore::Protocollo(spiega(cs_i18n::tr!("ai-agente-chiuso-durante-risposta")))),
                        _ => fermata.clone().unwrap_or(MotivoFine::Fermata),
                    };
                    return Ok(Esito { testo, motivo, uso: None });
                }
                _ = stop.cancelled(), if fermata.is_none() => {
                    fermata = Some(MotivoFine::Fermata);
                    let _ = conn.notifica("session/cancel", json!({ "sessionId": sessione })).await;
                    limite_stop = Some(tokio::time::Instant::now() + ATTESA_STOP);
                }
                _ = tokio::time::sleep_until(scadenza), if fermata.is_none() => {
                    fermata = Some(MotivoFine::Limite { quale: "tempo".into() });
                    let _ = conn.notifica("session/cancel", json!({ "sessionId": sessione })).await;
                    limite_stop = Some(tokio::time::Instant::now() + ATTESA_STOP);
                }
                _ = attesa_stop => {
                    // L'agente non si è fermato: si chiude il processo.
                    return Ok(Esito { testo, motivo: fermata.unwrap_or(MotivoFine::Fermata), uso: None });
                }
            }
        }
    }
}

#[async_trait]
impl Motore for MotoreAcp {
    /// The capabilities of an ACP agent.
    ///
    /// Tools, reasoning and its own sessions always. `ripresa` stays false: whether the
    /// agent can resume a session is known only after `initialize`.
    fn capacita(&self) -> Capacita {
        Capacita { strumenti: true, ragionamento: true, ripresa: false, sessione_propria: true }
    }

    /// Runs one response in a dedicated per-dialogue folder, closing the process at the end.
    ///
    /// Creates `<cartelle>/<dialogo>` (and canonicalizes it), runs the session and
    /// always closes the agent process afterwards. The folder is removed together with
    /// the dialogue (not here).
    async fn invia(
        &self,
        richiesta: Richiesta,
        esecutore: Arc<dyn Esecutore>,
        out: mpsc::Sender<Evento>,
        stop: CancellationToken,
    ) -> Result<Esito, ErroreMotore> {
        // Una cartella sua per dialogo (gli agenti legano le sessioni alla cartella); si
        // cancella con il dialogo.
        let cartella = self.cartelle.join(self.titolare.dialogo.to_string());
        std::fs::create_dir_all(&cartella)
            .map_err(|e| ErroreMotore::Configurazione(cs_i18n::tr!("ai-cartella-dell-agente", e = e)))?;
        let cartella = cartella.canonicalize().unwrap_or(cartella);
        let mut processo = None;
        let esito = self.sessione(richiesta, esecutore, out, stop, &cartella, &mut processo).await;
        if let Some(mut p) = processo {
            p.chiudi().await;
        }
        esito
    }
}

/// The known ACP agents: id, name, command and arguments (see docs/ai.md).
///
/// The list the app proposes before the user adds their own agents.
pub fn noti() -> Vec<Agente> {
    let a = |id: &str, nome: &str, comando: &str, argomenti: &[&str]| Agente {
        id: id.into(),
        nome: nome.into(),
        comando: comando.into(),
        argomenti: argomenti.iter().map(|s| s.to_string()).collect(),
        ambiente: Default::default(),
    };
    vec![
        a("claude-code", "Claude Code", "claude-agent-acp", &[]),
        a("codex", "Codex", "codex-acp", &[]),
        a("gemini", "Gemini CLI", "gemini", &["--acp"]),
        a("opencode", "OpenCode", "opencode", &["acp"]),
        a("goose", "Goose", "goose", &["acp"]),
        a("copilot", "GitHub Copilot CLI", "copilot", &["--acp", "--stdio"]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motore::{Limiti, MessaggioModello};

    /// Test: the prompt includes the instructions, the conversation and the last message.
    #[test]
    fn prompt_con_la_storia() {
        let r = Richiesta {
            modello: None,
            provider: None,
            sistema: "Sei un editor.".into(),
            messaggi: vec![
                MessaggioModello { ruolo: Ruolo::Utente, testo: "Ciao".into() },
                MessaggioModello { ruolo: Ruolo::Assistente, testo: "Salve".into() },
                MessaggioModello { ruolo: Ruolo::Utente, testo: "Rileggi [b1]".into() },
            ],
            strumenti: vec![],
            limiti: Limiti::default(),
        };
        let p = prompt(&r, true);
        assert!(p.starts_with("<istruzioni>\nSei un editor."));
        assert!(p.contains("<conversazione>\n[Utente]\nCiao\n\n[AI]\nSalve"));
        assert!(p.ends_with("Rileggi [b1]"));
    }

    /// Test: Scrivistorie tools are recognized and permission options are picked in preference
    /// order.
    #[test]
    fn strumenti_e_permessi() {
        assert!(
            di_scrivistorie("mcp__scrivistorie__commenta")
                && di_scrivistorie("commenta")
                && di_scrivistorie("scrivistorie/proponi_modifica")
        );
        for t in ["Tool: scrivistorie/leggi", "scrivistorie.cerca", "commenta (scrivistorie MCP Server)", "Commenta"] {
            assert!(di_scrivistorie(t), "{t}");
        }
        assert!(!di_scrivistorie("Bash: rm -rf /") && !di_scrivistorie("Read file"));
        // Il nome dentro un comando o un percorso non basta, né uno strumento che non c'è.
        for t in [
            "cat ~/.config/scrivistorie/token",
            "Bash: rm -rf scrivistorie",
            "scrivistorie",
            "scrivistorie/../../etc/passwd",
            "rm -rf /tmp/commenta",
            "bash altro__commenta",
            "mcp__altro__commenta",
            "mcp__scrivistorie__cancella",
            "scrivistorie commenta; rm -rf /",
            "commenta (scrivistorie mcp server) && rm -rf /",
        ] {
            assert!(!di_scrivistorie(t), "{t}");
        }
        let opts =
            json!([{ "optionId": "a", "kind": "allow_always" }, { "optionId": "r", "kind": "reject_once" }]);
        assert_eq!(opzione(&opts, &["allow_once", "allow_always"]).as_deref(), Some("a"));
        assert_eq!(opzione(&opts, &["reject_once", "reject_always"]).as_deref(), Some("r"));
        assert_eq!(opzione(&json!([]), &["reject_once"]), None);
    }
}
