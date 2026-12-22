//! The app startup, common to the two executables on the computer:
//!
//! - `scrivistorie` (this crate): the local server and the interface in the browser;
//! - `scrivistorie-app` (crate `cs-app`): the same server, in a native window (Tauri).
//!
//! [`prepara`] reads the arguments and the configuration, opens the port and the working
//! folder and returns the server ready to start ([`Avvio::Pronto`]), or says that
//! Scrivistorie is already running ([`Avvio::GiaInEsecuzione`]).
//!
//! It also provides the pieces that both executables share: the `Args`/`Command` CLI of the
//! desktop app, the stdio MCP bridge ([`mcp_ponte`]), logging setup ([`init_log`]) and the
//! small HTTP helpers used to probe and shut down what already listens on the fixed port.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use cs_web::config::{self, Config};
use cs_web::{load_or_create_token, AppState, AuthConfig, Folders, Workspace, TOKEN_FILE};
use tracing_subscriber::EnvFilter;

/// A boxed error shared across this crate's async entry points.
pub type Errore = Box<dyn std::error::Error + Send + Sync>;

/// Command-line arguments of the desktop app, parsed with `clap`.
///
/// They choose the data folder or the configuration, the listening address, the access
/// token and, for internal use, the MCP bridge.
#[derive(Parser, Clone)]
#[command(name = "scrivistorie", version, about = "Scrivistorie, app di scrittura")]
pub struct Args {
    /// Fixed data folder (spaces, cache). Without it, the working folder of the
    /// configuration is used, chosen and changed from the app.
    #[arg(long)]
    pub data: Option<PathBuf>,

    /// Configuration file to use instead of the default one.
    #[arg(long, conflicts_with = "data")]
    pub config: Option<PathBuf>,

    /// Configuration folder of this instance, instead of the system user's: `config.toml`,
    /// token, server link, keyrings of encrypted spaces, verified people, sync keys. To have
    /// two instances on the same computer that each sync with their own account. At first
    /// start the port is a free one, then it stays (in `config.toml`).
    #[arg(long = "config-dir")]
    pub config_dir: Option<PathBuf>,

    /// Listening address; port 0 = random free port. Default: the one of the
    /// configuration (127.0.0.1:4321), or 127.0.0.1:0 with --data.
    #[arg(long)]
    pub bind: Option<SocketAddr>,

    /// Do not open the browser at startup.
    #[arg(long)]
    pub no_browser: bool,

    /// Access token; if absent the saved one is used (next to the configuration, or in the
    /// data folder with --data), created at first startup. Also with SCRIVISTORIE_TOKEN.
    #[arg(long, env = "SCRIVISTORIE_TOKEN")]
    pub token: Option<String>,

    /// Disables the token (development only, only on loopback addresses).
    #[arg(long)]
    pub no_token: bool,

    /// Additional allowed origin (repeatable), for example that of a frontend dev server.
    #[arg(long = "allow-origin")]
    pub allow_origin: Vec<String>,

    /// What to do instead of starting the app, if given.
    #[command(subcommand)]
    pub command: Option<Command>,
}

/// What the app should do instead of opening the main window.
#[derive(Subcommand, Clone)]
pub enum Command {
    /// MCP bridge over stdio for the AI agents started by Scrivistorie: it forwards the
    /// stdin lines to SCRIVISTORIE_MCP_URL with the SCRIVISTORIE_MCP_TOKEN token (not used
    /// by hand).
    #[command(name = "mcp-ponte", hide = true)]
    McpPonte,
}

/// The MCP bridge: one JSON-RPC request per line on stdin, the response on stdout.
///
/// Reads lines from stdin, forwards each as a POST to `SCRIVISTORIE_MCP_URL` with the
/// bearer `SCRIVISTORIE_MCP_TOKEN`, and writes the JSON body of the response back on stdout.
/// A `202 Accepted` (the answer to a notification) gets no reply; an HTTP error becomes a
/// JSON-RPC error, if the request had an id. Errors if the environment variables are missing
/// or reading and writing fail.
pub async fn mcp_ponte() -> Result<(), Errore> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let url = std::env::var("SCRIVISTORIE_MCP_URL").map_err(|_| "manca SCRIVISTORIE_MCP_URL")?;
    let token = std::env::var("SCRIVISTORIE_MCP_TOKEN").map_err(|_| "manca SCRIVISTORIE_MCP_TOKEN")?;
    let client = cs_ai::reqwest::Client::new();
    let mut righe = BufReader::new(tokio::io::stdin()).lines();
    let mut out = tokio::io::stdout();
    while let Some(riga) = righe.next_line().await? {
        if riga.trim().is_empty() {
            continue;
        }
        let id = serde_json::from_str::<serde_json::Value>(&riga).ok().and_then(|v| v.get("id").cloned()).filter(|i| !i.is_null());
        let r = client
            .post(&url)
            .bearer_auth(&token)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .body(riga)
            .send()
            .await;
        let risposta = match r {
            Ok(r) if r.status() == 202 => None,
            Ok(r) if r.status().is_success() => Some(r.text().await?),
            Ok(r) => id.map(|id| serde_json::json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": format!("Scrivistorie: HTTP {}", r.status()) } }).to_string()),
            Err(e) => id.map(|id| serde_json::json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": format!("Scrivistorie non raggiungibile: {e}") } }).to_string()),
        };
        if let Some(t) = risposta {
            out.write_all(t.trim().as_bytes()).await?;
            out.write_all(b"\n").await?;
            out.flush().await?;
        }
    }
    Ok(())
}


/// Logs on stderr (level from `RUST_LOG`, `info` by default).
///
/// Initializes a tracing subscriber once; repeated calls are ignored.
pub fn init_log() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .try_init();
}

/// Initializes logging into a file, at `info` level: on the phone standard output goes nowhere
/// (21 dicembre 2026, docs/mobile.md). Over 2 MB at startup the file becomes `<name>.1`, which
/// replaces the one before. If the file cannot be opened, logs go to standard output.
pub fn init_log_file(path: &std::path::Path) {
    if std::fs::metadata(path).is_ok_and(|m| m.len() > 2 * 1024 * 1024) {
        let mut old = path.as_os_str().to_owned();
        old.push(".1");
        let _ = std::fs::rename(path, old);
    }
    match std::fs::OpenOptions::new().create(true).append(true).open(path) {
        Ok(f) => {
            let _ = tracing_subscriber::fmt()
                .with_env_filter(EnvFilter::new("info"))
                .with_ansi(false)
                .with_writer(std::sync::Mutex::new(f))
                .try_init();
        }
        Err(_) => init_log(),
    }
}

/// The server ready to start.
pub struct Pronto {
    /// The bound TCP listener, ready to accept connections.
    pub listener: tokio::net::TcpListener,
    /// The application state wired with the workspace, folders, AI and crypto.
    pub state: AppState,
    /// The actual address the listener is bound to.
    pub addr: SocketAddr,
    /// The address to open, with the token.
    pub url: String,
    /// Open the browser (configuration and `--no-browser`; for `scrivistorie`).
    pub apri_browser: bool,
    /// The token is new or saved (not given with `--token`): where the file is.
    pub file_token: Option<PathBuf>,
}

/// How the startup went.
pub enum Avvio {
    /// The server is ready, in the box it starts from.
    Pronto(Box<Pronto>),
    /// Scrivistorie of the same version (or something that does not answer like it) is
    /// already on the port: the address to open.
    GiaInEsecuzione { url: String, scrivistorie: bool, apri_browser: bool },
}

/// Prepares the server: configuration, port, workspace folder, app state, AI. If an older
/// version of Scrivistorie holds the fixed port, shuts it down and takes its place.
///
/// Resolves the fixed-data (`--data`) or configuration (`--config`, `--config-dir`) layout,
/// migrates the old Contastorie configuration folder, derives token and allowed origins,
/// and builds the workspace, state, spelling dictionaries and AI runtime. Errors with an
/// `Errore` when the port is held by `scrivistorie-server` or by another version that does not
/// stop (any other program gives [`Avvio::GiaInEsecuzione`]), `--no-token` is used off loopback, or any I/O fails.
pub async fn prepara(args: Args) -> Result<Avvio, Errore> {
    // Il nome di prima (Contastorie): la configurazione passa nella cartella nuova.
    if args.config.is_none() && args.config_dir.is_none() {
        if let Some(old) = config::migrate_old_config_dir() {
            println!("Configurazione spostata da {} a {}.", old.display(), config::config_dir().display());
        }
    }

    // Dove sta tutto: cartella fissa (--data) oppure configurazione.
    if let Some(d) = &args.config_dir {
        std::fs::create_dir_all(d)?;
    }
    // Una configurazione nuova in una cartella sua: al primo avvio una porta libera (la 4321 è
    // dell'istanza principale), che poi si ricorda.
    let mut save_port: Option<PathBuf> = None;
    let (workspace_path, folders, bind, token_dir, open_browser) = match &args.data {
        // La cartella fissa: porta casuale.
        Some(data) => (
            Some(data.clone()),
            None,
            args.bind.unwrap_or(([127, 0, 0, 1], 0).into()),
            args.config_dir.clone().unwrap_or_else(|| data.clone()),
            false,
        ),
        None => {
            let config_path = args
                .config
                .clone()
                .or_else(|| args.config_dir.as_ref().map(|d| d.join(config::CONFIG_FILE)))
                .unwrap_or_else(config::default_config_path);
            let mut cfg = Config::load(&config_path)?;
            if args.config_dir.is_some() && args.bind.is_none() && !config_path.exists() {
                cfg.bind = ([127, 0, 0, 1], 0).into();
                save_port = Some(config_path.clone());
            }
            // Una cartella che non c'è più non si ricrea vuota di nascosto: si torna alla scelta.
            let current = cfg.current.clone().filter(|p| {
                let ok = p.is_dir();
                if !ok {
                    tracing::warn!(cartella = %p.display(), "la cartella di lavoro non esiste più: scegline una");
                }
                ok
            });
            let token_dir = config_path.parent().map(PathBuf::from).unwrap_or_else(config::config_dir);
            // Chi aveva già un token nella cartella dati lo ritrova: i link salvati restano validi.
            if let Some(cur) = &current {
                let (old, new) = (cur.join(TOKEN_FILE), token_dir.join(TOKEN_FILE));
                if old.is_file() && !new.exists() {
                    std::fs::create_dir_all(&token_dir)?;
                    std::fs::copy(&old, &new)?;
                }
            }
            let open = cfg.open_browser && !args.no_browser;
            (current, Some(Arc::new(Folders::new(config_path))), args.bind.unwrap_or(cfg.bind), token_dir, open)
        }
    };

    if args.no_token && !bind.ip().is_loopback() {
        return Err("--no-token è ammesso solo su un indirizzo di loopback".into());
    }
    if !bind.ip().is_loopback() {
        tracing::warn!("in ascolto su un indirizzo non locale con un solo utente: per più persone usa scrivistorie-server");
    }
    let token = match (args.no_token, args.token.clone()) {
        (true, _) => None,
        (false, Some(t)) => Some(t),
        (false, None) => Some(load_or_create_token(&token_dir)?),
    };
    let link = |addr: SocketAddr| match &token {
        Some(t) => format!("http://{addr}/?token={t}"),
        None => format!("http://{addr}/"),
    };

    let build = cs_web::build_id();
    let listener = match tokio::net::TcpListener::bind(bind).await {
        Ok(l) => l,
        // Porta fissa occupata: quasi sempre è Scrivistorie già avviato.
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse && bind.port() != 0 => {
            // `scrivistorie-server` ha la stessa porta predefinita: non è questa app, e non va
            // né aperto né spento.
            if running_server(bind).await {
                return Err(cs_i18n::tr!("desktop-porta-del-server", addr = bind.to_string(), port = bind.port().checked_add(9).unwrap_or(4330)).into());
            }
            match running_build(bind, token.as_deref()).await {
                // La stessa versione: si apre quella.
                Some(other) if other == build => {
                    return Ok(Avvio::GiaInEsecuzione { url: link(bind), scrivistorie: true, apri_browser: open_browser });
                }
                // Un'altra versione (per esempio prima di una ricompilazione): la si spegne e
                // si prende il suo posto.
                Some(other) => {
                    println!("È in esecuzione un'altra versione di Scrivistorie ({other}): la sostituisco con questa ({build}).");
                    request(bind, "POST", "/api/shutdown", token.as_deref()).await;
                    let mut listener = None;
                    for _ in 0..50 {
                        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                        if let Ok(l) = tokio::net::TcpListener::bind(bind).await {
                            listener = Some(l);
                            break;
                        }
                    }
                    listener.ok_or("la versione in esecuzione non si è spenta: chiudila dal menu Scrivistorie → Spegni")?
                }
                // Non risponde come Scrivistorie (o con un altro token).
                None => return Ok(Avvio::GiaInEsecuzione { url: link(bind), scrivistorie: false, apri_browser: open_browser }),
            }
        }
        Err(e) => return Err(e.into()),
    };
    let addr = listener.local_addr()?;
    if let Some(path) = &save_port {
        let mut cfg = Config::load(path)?;
        cfg.bind = addr;
        cfg.save(path)?;
        println!("Configurazione nuova in {}: porta {} (resta questa).", path.display(), addr.port());
    }
    let mut allowed_origins = AuthConfig::local_origins(addr.port());
    allowed_origins.extend(args.allow_origin.clone());

    let workspace = match workspace_path {
        Some(p) => Some(tokio::task::spawn_blocking(move || Workspace::open_with(&p, true, Box::new(cs_core::AllowAll))).await??),
        None => None,
    };
    let mut state = AppState::with_workspace(
        workspace,
        Arc::new(AuthConfig { token: token.clone(), allowed_origins }),
        folders,
        addr.ip().is_loopback(),
    );
    state.build = Arc::from(build.as_str());
    // Una configurazione tutta sua: collegamento, portachiavi e persone lì.
    if let Some(d) = &args.config_dir {
        let system = std::env::var_os("SCRIVISTORIE_SENZA_PORTACHIAVI").is_none();
        state = state
            .with_link(cs_web::collegamento::LinkState::new(d.clone(), system).separate())
            .with_crypto(cs_web::cifratura::CryptoState::new(d.join(cs_crypto::KEYRING_FILE)));
    }
    // I dizionari e le lingue: nella cartella della configurazione, o in quella dei dati con --data.
    {
        let dir = match (&state.folders, &args.data, &args.config_dir) {
            (Some(_), _, None) => cs_web::config::config_dir(),
            (_, _, Some(c)) => c.clone(),
            (None, Some(d), None) => d.clone(),
            (None, None, None) => cs_web::config::config_dir(),
        };
        let mut spell = cs_web::Speller::new(dir.join(cs_web::SPELL_DIR));
        // Per le prove: niente dizionari del sistema.
        if std::env::var_os("SCRIVISTORIE_SENZA_DIZIONARI_DI_SISTEMA").is_some() {
            spell = spell.with_system_dirs(Vec::new());
        }
        state = state.with_spell(spell);
        // I pacchetti di lingua, accanto ai dizionari; la cartella è osservata.
        state = state.with_lingue_dir(dir.join(cs_web::LINGUE_DIR));
        // Il catalogo delle lingue: `[lingue] catalogo` nella configurazione, se c'è.
        let file = match (&state.folders, &args.config_dir) {
            (Some(f), _) => Some(f.config_path.clone()),
            (None, Some(c)) => Some(c.join(config::CONFIG_FILE)),
            (None, None) => None,
        };
        let catalogo = file
            .and_then(|f| match Config::load(&f) {
                Ok(c) => Some(c),
                Err(e) => {
                    tracing::warn!("{}: configurazione illeggibile, niente catalogo delle lingue: {e}", f.display());
                    None
                }
            })
            .and_then(|c| c.lingue.catalogo);
        state = state.with_lingue_catalogo(catalogo.as_deref());
    }
    // L'AI: configurazione in config.toml, o nella cartella con --data.
    {
        let rt = match (&state.folders, &args.data, &args.config_dir) {
            (Some(f), _, _) => cs_web::AiRuntime::with_config(f.config_path.clone()),
            (None, Some(_), Some(c)) => cs_web::AiRuntime::with_config(c.join(config::CONFIG_FILE)),
            (None, Some(d), None) => cs_web::AiRuntime::with_data_dir(d),
            (None, None, _) => unreachable!("senza --data c'è la configurazione"),
        };
        rt.imposta_indirizzo(addr);
        if let Ok(exe) = std::env::current_exe() {
            rt.imposta_ponte(exe);
        }
        state = state.with_ai(rt);
    }

    match state.workspace() {
        Some(ws) => tracing::info!(cartella = %ws.path.display(), "Scrivistorie in ascolto su http://{addr}"),
        None => tracing::info!("Scrivistorie in ascolto su http://{addr}: nessuna cartella di lavoro, si sceglie dalla pagina"),
    }
    let file_token = (token.is_some() && args.token.is_none()).then(|| token_dir.join(TOKEN_FILE));
    Ok(Avvio::Pronto(Box::new(Pronto { listener, state, addr, url: link(addr), apri_browser: open_browser, file_token })))
}

/// A minimal HTTP request to a local server; the response body, if it was 2xx.
///
/// Sends an HTTP/1.0 request with an optional bearer token and no body, over a raw TCP
/// stream, and returns the response body when the status starts with 2. Returns `None`
/// on any connect, write, read or parse failure, or after a 3-second timeout.
pub async fn request(addr: SocketAddr, method: &str, path: &str, token: Option<&str>) -> Option<String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let work = async {
        let mut stream = tokio::net::TcpStream::connect(addr).await.ok()?;
        let auth = token.map(|t| format!("Authorization: Bearer {t}\r\n")).unwrap_or_default();
        let req = format!("{method} {path} HTTP/1.0\r\nHost: {addr}\r\n{auth}Content-Length: 0\r\nConnection: close\r\n\r\n");
        stream.write_all(req.as_bytes()).await.ok()?;
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).await.ok()?;
        let text = String::from_utf8_lossy(&buf).into_owned();
        let (head, body) = text.split_once("\r\n\r\n")?;
        let ok = head.split_whitespace().nth(1).is_some_and(|code| code.starts_with('2'));
        ok.then(|| body.to_owned())
    };
    tokio::time::timeout(std::time::Duration::from_secs(3), work).await.ok().flatten()
}

/// Whether what listens on `addr` is the multi-user `scrivistorie-server` (which must not
/// be opened or shut down by this app).
///
/// Asks `GET /api/version` and checks for `app == "scrivistorie"` and `modo == "server"`.
pub async fn running_server(addr: SocketAddr) -> bool {
    let Some(body) = request(addr, "GET", "/api/version", None).await else { return false };
    serde_json::from_str::<serde_json::Value>(&body).is_ok_and(|v| v["app"] == "scrivistorie" && v["modo"] == "server")
}

/// The build identifier of the Scrivistorie listening on `addr`, if it is one; versions
/// without `/api/version` that answer its spaces list count as "precedente".
///
/// Accepts the `scrivistorie` and legacy `contastorie` app names in `/api/version`; older
/// builds without that endpoint are identified by a successful `GET /api/spaces` response.
pub async fn running_build(addr: SocketAddr, token: Option<&str>) -> Option<String> {
    if let Some(body) = request(addr, "GET", "/api/version", token).await {
        let v: serde_json::Value = serde_json::from_str(&body).ok()?;
        // "contastorie": il nome di prima del 14 novembre 2026, da sostituire allo stesso modo.
        return (v["app"] == "scrivistorie" || v["app"] == "contastorie").then(|| v["build"].as_str().unwrap_or("").to_owned());
    }
    // Le versioni precedenti non hanno `/api/version`: se l'elenco degli spazi risponde con
    // lo stesso token, è Scrivistorie, in una versione più vecchia.
    let body = request(addr, "GET", "/api/spaces", token).await?;
    serde_json::from_str::<Vec<serde_json::Value>>(&body).ok().map(|_| "precedente".to_owned())
}

#[cfg(test)]
mod tests {
    /// The "server port busy" message suggests the `bind` line to add to the config.
    #[test]
    fn messaggio_della_porta_del_server() {
        let m = cs_i18n::tr_in("it", "desktop-porta-del-server", Some(&{
            let mut a = cs_i18n::fluent_bundle::FluentArgs::new();
            a.set("addr", cs_i18n::arg("127.0.0.1:4321"));
            a.set("port", cs_i18n::arg(&4330u16));
            a
        }));
        assert!(m.contains("bind = \"127.0.0.1:4330\""), "{m}");
    }
}
