//! The AI in the server (phase 11, `docs/ai-piano.md`).
//!
//! It exists in the desktop app (local mode) when the program is compiled with the `ai`
//! feature. Where it is missing (server mode, or no `ai` feature) `GET /api/ai/stato` says
//! why and the other routes answer 403.
//!
//! - Configuration (`[ai]` in `config.toml`, or `<data>/ai/impostazioni.toml` with `--data`),
//!   keys in the keyring, connection test and list of models;
//! - dialogues of a space: list, create, read (with the text of the ongoing response),
//!   messages (response in the background, `client_request_id` to avoid repeats), stop;
//! - events `{"event":"ai", …}` on the WebSocket, only to the user of the dialogue, numbered
//!   (`seq`).

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;

use crate::AppState;

#[cfg(feature = "ai")]
pub use dentro::AiRuntime;

/// Routes for the AI API: `/api/ai/stato` is always mounted; the rest of the routes are
/// added only when the server is compiled with the `ai` feature (see the `dentro` module).
pub(crate) fn router() -> Router<AppState> {
    let r = Router::new().route("/api/ai/stato", get(stato));
    #[cfg(feature = "ai")]
    let r = dentro::router(r);
    r
}

/// Rewrites the AI dialogues of a space that becomes encrypted (`da` is none), stops being
/// encrypted (`a` is none) or changes key, so nothing stays in the clear on disk. Uses the
/// runtime of the passed app state (a no-op without the `ai` feature or an open workspace).
pub(crate) fn ricifra_dialoghi(st: &AppState, space: uuid::Uuid, da: Option<cs_crypto::SpaceKey>, a: Option<cs_crypto::SpaceKey>) {
    #[cfg(feature = "ai")]
    if let (Some(rt), Some(ws)) = (&st.ai, st.workspace()) {
        rt.ricifra(&ws, space, da, a);
    }
    #[cfg(not(feature = "ai"))]
    let _ = (st, space, da, a);
}

/// The routes outside the app's authentication: the MCP server for agents (with its own
/// token). An empty router without the `ai` feature.
pub(crate) fn router_mcp() -> Router<AppState> {
    #[cfg(feature = "ai")]
    return dentro::mcp_router();
    #[cfg(not(feature = "ai"))]
    Router::new()
}

/// The answer of `GET /api/ai/stato`: whether the AI is available, and why not if not.
#[derive(Serialize)]
struct Stato {
    /// Whether the AI is usable in this server right now.
    disponibile: bool,
    /// Why it is not available, to show to whoever asks.
    #[serde(skip_serializing_if = "Option::is_none")]
    motivo: Option<String>,
    /// The configured engines, flattened into the answer (absent when the AI is not available).
    #[cfg(feature = "ai")]
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    motori: Option<dentro::Motori>,
}

/// Why the AI is not available, if it is not: either the server was compiled without the
/// `ai` feature, or the runtime is not enabled on this server. `None` when the AI works.
fn motivo(st: &AppState) -> Option<String> {
    if !cfg!(feature = "ai") {
        Some(cs_i18n::tr!("web-questa-versione-compilata-senza-ai"))
    } else if !st.has_ai() {
        Some(cs_i18n::tr!("web-ai-non-attiva-questo-server"))
    } else {
        None
    }
}

/// Handler for `GET /api/ai/stato`: returns whether the AI is available, why not (if it is
/// not), and the configured engines with their readiness. Always answers 200.
async fn stato(State(st): State<AppState>) -> Json<Stato> {
    let motivo = motivo(&st);
    #[cfg(feature = "ai")]
    let motori = match (&motivo, st.ai.clone()) {
        (None, Some(rt)) => Some(rt.motori().await),
        _ => None,
    };
    Json(Stato {
        disponibile: motivo.is_none(),
        motivo,
        #[cfg(feature = "ai")]
        motori,
    })
}

/// The AI itself: runtime, routes and runs, compiled only with the `ai` feature.
#[cfg(feature = "ai")]
mod dentro {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    use axum::extract::{Path as UrlPath, State};
    use axum::http::StatusCode;
    use axum::routing::{get, post, put};
    use axum::{Extension, Json, Router};
    use cs_ai::chiavi;
    use cs_ai::codec::{leggi_oggetto, VoceRegistro};
    use cs_ai::esecuzione::{self, Contesto, Emetti, Parziali};
    use cs_ai::{
        AiConfig, Archivio, Dialogo, EventoAi, FonteChiave, Gettone, InfoModello, InfoMotore, InfoProvider, Messaggio, MotoreOpenai,
        Record, Richiesta, Ruolo, Sintesi,
    };
    use cs_core::{Actor, Core, Permission};
    use serde::{Deserialize, Serialize};
    use tokio::sync::broadcast;
    use cs_ai::{reqwest, CancellationToken};
    use uuid::Uuid;

    use crate::config::Config;
    use crate::{ApiError, AppState, Workspace};

    /// The result of the route handlers of this module.
    type ApiResult<T> = Result<T, ApiError>;

    /// Where the AI configuration comes from.
    enum Sorgente {
        /// The `[ai]` section of the app's configuration file.
        Config(PathBuf),
        /// A standalone file (with `--data`, which has no app configuration).
        File(PathBuf),
    }

    /// A list of models read from a service, and when it was read (cache freshness).
    type ElencoModelli = (std::time::Instant, Arc<Vec<InfoModello>>);

    /// The server's AI runtime: the configuration source, the dialogue archives of the open
    /// workspace, the in-flight responses, and the events sent to the WebSocket. Guarded by
    /// mutexes internally; clonable state lives in `AppState::ai`.
    pub struct AiRuntime {
        /// Where the configuration is read from (and written back to).
        sorgente: Sorgente,
        /// Serializes configuration writes: one modification at a time.
        lock: Mutex<()>,
        /// The dialogue archives, keyed by workspace path (opened once, then cached).
        archivi: Mutex<HashMap<PathBuf, Arc<Archivio>>>,
        /// The in-flight responses, by dialogue.
        attivi: Arc<Mutex<HashMap<Uuid, CancellationToken>>>,
        /// The partial responses in progress (streamed text), shared with the executor.
        parziali: Parziali,
        /// The event channel towards the WebSocket.
        eventi: broadcast::Sender<EventoAi>,
        /// The shared HTTP client (15 s connection timeout, user agent of the app).
        http: reqwest::Client,
        /// The model lists per service, with the time they were read.
        modelli: Mutex<HashMap<String, ElencoModelli>>,
        /// The models that do not support tools (fixed format), by engine and model.
        senza_strumenti: cs_ai::ripiego::SenzaStrumenti,
        /// The MCP tokens of the in-flight agent responses.
        pub(crate) mcp: Arc<cs_ai::mcp::RegistroMcp>,
        /// The address the server listens on (for the `/mcp` URL given to agents).
        indirizzo: std::sync::OnceLock<std::net::SocketAddr>,
        /// The executable that is the stdio MCP bridge (this program).
        ponte: std::sync::OnceLock<PathBuf>,
    }

    impl AiRuntime {
        /// With the configuration in the `[ai]` section of `config.toml` at `config_path`.
        pub fn with_config(config_path: PathBuf) -> AiRuntime {
            AiRuntime::new(Sorgente::Config(config_path))
        }

        /// With a fixed folder: the configuration in `<data>/ai/impostazioni.toml`.
        pub fn with_data_dir(data: &Path) -> AiRuntime {
            AiRuntime::new(Sorgente::File(data.join("ai").join("impostazioni.toml")))
        }

        /// Builds a runtime from its configuration source, with empty archives, no active
        /// responses, a fresh 1024-slot event channel and an HTTP client with a 15-second
        /// connect timeout. Panics if the HTTP client cannot be built.
        fn new(sorgente: Sorgente) -> AiRuntime {
            AiRuntime {
                sorgente,
                lock: Mutex::new(()),
                archivi: Mutex::new(HashMap::new()),
                attivi: Default::default(),
                parziali: Parziali::default(),
                modelli: Mutex::new(HashMap::new()),
                senza_strumenti: Default::default(),
                mcp: Default::default(),
                indirizzo: Default::default(),
                ponte: Default::default(),
                eventi: broadcast::channel(1024).0,
                http: reqwest::Client::builder()
                    .connect_timeout(std::time::Duration::from_secs(15))
                    .user_agent(concat!("Scrivistorie/", env!("CARGO_PKG_VERSION")))
                    .build()
                    .expect("client HTTP"),
            }
        }

        /// The address the server listens on: agents need it for the MCP server URL. Set once
        /// (further calls are ignored) when the server starts.
        pub fn imposta_indirizzo(&self, a: std::net::SocketAddr) {
            let _ = self.indirizzo.set(a);
        }

        /// The executable that acts as the MCP bridge over stdio (`scrivistorie mcp-ponte`).
        /// Set once (further calls are ignored) when the server starts.
        pub fn imposta_ponte(&self, p: PathBuf) {
            let _ = self.ponte.set(p);
        }

        /// The URL agents use for the MCP server, if the address is set. A listening address
        /// that is not bound to the loopback (or is unspecified) is replaced by `127.0.0.1`;
        /// IPv6 addresses are bracketed.
        fn mcp_url(&self) -> Option<String> {
            self.indirizzo.get().map(|a| {
                let ip = if a.ip().is_unspecified() || !a.ip().is_loopback() { "127.0.0.1".to_string() } else { a.ip().to_string() };
                let ip = if ip.contains(':') { format!("[{ip}]") } else { ip };
                format!("http://{ip}:{}/mcp", a.port())
            })
        }

        /// Subscribes to the AI events channel: every subscriber receives all events; the
        /// event producer drops the message if nobody is subscribed.
        pub fn subscribe(&self) -> broadcast::Receiver<EventoAi> {
            self.eventi.subscribe()
        }

        /// The current AI configuration, read from the source (a `Config` section or a TOML
        /// file). A missing `File` source yields the default configuration. Returns a message
        /// describing the failure (unreadable file, invalid TOML).
        pub fn config(&self) -> Result<AiConfig, String> {
            match &self.sorgente {
                Sorgente::Config(p) => Config::load(p).map(|c| c.ai).map_err(|e| e.to_string()),
                Sorgente::File(p) => match std::fs::read_to_string(p) {
                    Ok(s) => toml::from_str(&s).map_err(|e| format!("{}: {e}", p.display())),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(AiConfig::default()),
                    Err(e) => Err(e.to_string()),
                },
            }
        }

        /// Writes the configuration back to its source, under the config lock. A `File`
        /// source is written through a temporary file and renamed, so a crash cannot leave a
        /// half-written configuration. Returns a message on failure.
        fn salva_config(&self, ai: AiConfig) -> Result<(), String> {
            let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
            match &self.sorgente {
                Sorgente::Config(p) => {
                    let mut c = Config::load(p).map_err(|e| e.to_string())?;
                    c.ai = ai;
                    c.save(p).map_err(|e| e.to_string())
                }
                Sorgente::File(p) => {
                    let text = toml::to_string_pretty(&ai).map_err(|e| e.to_string())?;
                    if let Some(d) = p.parent() {
                        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
                    }
                    let tmp = p.with_extension("toml.tmp");
                    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
                    std::fs::rename(&tmp, p).map_err(|e| e.to_string())
                }
            }
        }

        /// The dialogue archive of the open workspace, opened once and then cached. Opening
        /// the archive reads/writes under `<workspace>/ai/dialoghi`; the returned archive is
        /// cached per workspace path. Also subscribes to core events: when an encrypted space
        /// is locked, its dialogues are dropped from memory and its in-flight responses
        /// cancelled. Errors are wrapped as internal server errors.
        fn archivio(&self, ws: &Workspace) -> ApiResult<Arc<Archivio>> {
            let mut a = self.archivi.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(x) = a.get(&ws.path) {
                return Ok(Arc::clone(x));
            }
            let root = ws.path.join("ai").join("dialoghi");
            let sigillo: Arc<dyn cs_ai::Sigillo> = Arc::new(cs_ai::SigilloSpazi(Arc::clone(&ws.core)));
            let x = Arc::new(Archivio::apri_con(&root, Some(sigillo)).map_err(interno)?);
            a.insert(ws.path.clone(), Arc::clone(&x));
            // Uno spazio cifrato si blocca: i suoi dialoghi escono dalla memoria e le risposte
            // in corso si fermano.
            if let Ok(h) = tokio::runtime::Handle::try_current() {
                let attivi = Arc::clone(&self.attivi);
                let mut ev = ws.core.subscribe();
                let arch = Arc::downgrade(&x);
                h.spawn(async move {
                    loop {
                        match ev.recv().await {
                            Ok(cs_core::Event::SpaceLocked { space }) => {
                                let Some(arch) = arch.upgrade() else { break };
                                let tolti = arch.dimentica(space);
                                let attivi = attivi.lock().unwrap_or_else(|e| e.into_inner());
                                for id in tolti {
                                    if let Some(t) = attivi.get(&id) {
                                        t.cancel();
                                    }
                                }
                            }
                            Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                            Err(broadcast::error::RecvError::Closed) => break,
                        }
                    }
                });
            }
            Ok(x)
        }

        /// Rewrites the dialogues of a space that becomes encrypted (`da` none), stops being
        /// encrypted (`a` none) or changes key, so nothing stays in the clear on disk. Errors
        /// are logged, not returned.
        pub(crate) fn ricifra(&self, ws: &Workspace, space: Uuid, da: Option<cs_crypto::SpaceKey>, a: Option<cs_crypto::SpaceKey>) {
            let res = self.archivio(ws).and_then(|arch| {
                let da = da.map(cs_ai::ChiaveSpazio);
                let a = a.map(cs_ai::ChiaveSpazio);
                arch.ricifra(space, da.as_ref().map(|k| k as &dyn cs_ai::Sigillo), a.as_ref().map(|k| k as &dyn cs_ai::Sigillo))
                    .map_err(interno)
            });
            match res {
                Ok(0) => {}
                Ok(n) => tracing::info!(%space, dialoghi = n, "dialoghi dell'AI ricifrati"),
                Err(e) => tracing::error!(%space, "dialoghi dell'AI non ricifrati: {}", e.message),
            }
        }

        /// The configured engines, for the settings panel: one entry per provider (with the
        /// state of its key in the keyring) and one per configured agent (with whether its
        /// executable is found in the `PATH`). Reads the keyring on a blocking thread.
        pub async fn motori(&self) -> Motori {
            let cfg = self.config().unwrap_or_default();
            let fornitori = cfg.fornitori.clone();
            let chiavi = cs_i18n::spawn_blocking(move || {
                fornitori
                    .iter()
                    .map(|f| match &f.chiave {
                        None => "nessuna",
                        Some(k) if chiavi::presente(k) => "presente",
                        Some(_) => "mancante",
                    })
                    .collect::<Vec<_>>()
            })
            .await
            .unwrap_or_default();
            let motori = cfg
                .fornitori
                .iter()
                .zip(chiavi.into_iter().chain(std::iter::repeat("mancante")))
                .map(|(f, chiave)| MotoreOut {
                    id: f.id.clone(),
                    nome: f.nome.clone(),
                    tipo: "api",
                    pronto: chiave != "mancante",
                    chiave,
                    modelli: f.modelli.clone(),
                })
                .collect::<Vec<_>>();
            let mut motori = motori;
            for a in &cfg.agenti {
                let trovato = cs_ai::acp::trova_nel_path(&a.comando).is_some();
                motori.push(MotoreOut { id: a.id.clone(), nome: a.nome.clone(), tipo: "agente", pronto: trovato, chiave: "nessuna", modelli: Vec::new() });
            }
            Motori { motori, predefinito: cfg.predefinito.clone() }
        }

        /// A callback that broadcasts events to the channel: given to the executor so the
        /// model runs can emit their events (dropped when nobody is subscribed).
        fn emetti(&self) -> Emetti {
            let tx = self.eventi.clone();
            Arc::new(move |e| {
                let _ = tx.send(e);
            })
        }
    }

    /// Wraps an error as an internal server error (status 500, code `internal`), with the
    /// error's text as the message.
    fn interno(e: impl std::fmt::Display) -> ApiError {
        ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string())
    }

    /// Maps an AI error into an API error with the right status: not found → 404, busy →
    /// 409, invalid → 400, everything else → 500.
    fn da_ai(e: cs_ai::AiError) -> ApiError {
        match e {
            cs_ai::AiError::NonTrovato => ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-dialogo-non-trovato")),
            cs_ai::AiError::Occupato => ApiError::new(StatusCode::CONFLICT, "busy", e.to_string()),
            cs_ai::AiError::NonValido(m) => ApiError::bad_request(m),
            e => interno(e),
        }
    }

    /// The engines of the settings panel: providers, agents and the default choice.
    #[derive(Serialize)]
    pub struct Motori {
        /// The engines, in configuration order.
        motori: Vec<MotoreOut>,
        /// The current default engine/model, if any.
        #[serde(skip_serializing_if = "Option::is_none")]
        predefinito: Option<cs_ai::Predefinito>,
    }

    /// A single engine as shown in the settings panel.
    #[derive(Serialize)]
    struct MotoreOut {
        /// The engine id used in the configuration.
        id: String,
        /// The display name.
        nome: String,
        /// `"api"` (a provider) or `"agente"` (an ACP agent).
        tipo: &'static str,
        /// The state of the provider's key: "nessuna" (local service), "presente", "mancante".
        chiave: &'static str,
        /// Whether the engine is ready: `false` when the key is missing or the agent
        /// executable is not found.
        pronto: bool,
        /// The models of the provider.
        modelli: Vec<String>,
    }

    /// Adds the AI routes behind the app's authentication: configuration, provider keys,
    /// model lists, agents, usage, commands, and the per-space dialogues, actions,
    /// instructions and consent.
    pub(super) fn router(r: Router<AppState>) -> Router<AppState> {
        r.route("/api/ai/config", get(leggi_config).put(scrivi_config))
            .route("/api/ai/fornitori/{id}/chiave", put(scrivi_chiave).delete(togli_chiave))
            .route("/api/ai/fornitori/{id}/modelli", get(modelli))
            .route("/api/ai/fornitori/{id}/provider", get(provider))
            .route("/api/ai/agenti", get(agenti))
            .route("/api/ai/consumi", get(consumi))
            .route("/api/ai/comandi", get(comandi))
            .route("/api/spaces/{space}/ai/azioni", post(azione))
            .route("/api/spaces/{space}/ai/dialoghi", get(elenca).post(crea))
            .route("/api/spaces/{space}/ai/dialoghi/{id}", get(leggi).patch(cambia).delete(elimina))
            .route("/api/spaces/{space}/ai/dialoghi/{id}/messaggi", post(messaggio))
            .route("/api/spaces/{space}/ai/dialoghi/{id}/ferma", post(ferma))
            .route("/api/spaces/{space}/ai/stima", post(stima))
            .route("/api/spaces/{space}/ai", get(istruzioni).put(scrivi_istruzioni))
            .route("/api/spaces/{space}/ai/consenso", get(consenso).put(scrivi_consenso))
    }

    /// This server's AI runtime, if there is one (local mode with the feature). When the AI
    /// is not available, returns a 403 `ai_unavailable` with the reason.
    fn rt(st: &AppState) -> ApiResult<Arc<AiRuntime>> {
        match (super::motivo(st), &st.ai) {
            (None, Some(rt)) => Ok(Arc::clone(rt)),
            (m, _) => Err(ApiError::new(StatusCode::FORBIDDEN, "ai_unavailable", m.unwrap_or_else(|| cs_i18n::tr!("web-ai-non-disponibile")))),
        }
    }

    /// The runtime if the actor may configure the AI (permission `AiConfigure`); otherwise
    /// returns a forbidden error.
    fn configura(st: &AppState, actor: &Actor) -> ApiResult<Arc<AiRuntime>> {
        let rt = rt(st)?;
        if !st.core().allows(actor, None, Permission::AiConfigure) {
            return Err(ApiError::from(cs_core::CoreError::Forbidden));
        }
        Ok(rt)
    }

    // --- configurazione ------------------------------------------------------------

    /// The configuration as read for the settings panel.
    #[derive(Serialize)]
    struct ConfigOut {
        /// The whole AI configuration.
        config: AiConfig,
    }

    /// Handler for `GET /api/ai/config`: reads the AI configuration (for those allowed to
    /// configure it).
    async fn leggi_config(State(st): State<AppState>, Extension(actor): Extension<Actor>) -> ApiResult<Json<ConfigOut>> {
        let rt = configura(&st, &actor)?;
        let config = rt.config().map_err(interno)?;
        Ok(Json(ConfigOut { config }))
    }

    /// Handler for `PUT /api/ai/config`: validates and writes the AI configuration; returns
    /// it as saved. Validation covers non-empty alphanumeric ids (unique across providers and
    /// agents) and provider addresses starting with `http(s)://`. The write runs on a
    /// blocking thread.
    async fn scrivi_config(
        State(st): State<AppState>,
        Extension(actor): Extension<Actor>,
        Json(c): Json<AiConfig>,
    ) -> ApiResult<Json<AiConfig>> {
        let rt = configura(&st, &actor)?;
        let mut visti = std::collections::HashSet::new();
        for f in &c.fornitori {
            if f.id.trim().is_empty() || !f.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                return Err(ApiError::bad_request(cs_i18n::tr!("web-id-non-valido-lettere-cifre", v0 = f.id)));
            }
            if !visti.insert(f.id.clone()) || c.agenti.iter().any(|a| a.id == f.id) {
                return Err(ApiError::bad_request(cs_i18n::tr!("web-due-fornitori-stesso-id", v0 = f.id)));
            }
            if !(f.indirizzo.starts_with("http://") || f.indirizzo.starts_with("https://")) {
                return Err(ApiError::bad_request(cs_i18n::tr!("web-indirizzo-deve-cominciare-http-https", v0 = f.nome)));
            }
        }
        for a in &c.agenti {
            if a.id.trim().is_empty() || !a.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                return Err(ApiError::bad_request(cs_i18n::tr!("web-id-non-valido-lettere-cifre", v0 = a.id)));
            }
            if !visti.insert(a.id.clone()) {
                return Err(ApiError::bad_request(cs_i18n::tr!("web-due-motori-stesso-id", v0 = a.id)));
            }
            if a.comando.trim().is_empty() {
                return Err(ApiError::bad_request(cs_i18n::tr!("web-manca-comando", v0 = a.nome)));
            }
        }
        let rt2 = Arc::clone(&rt);
        let c2 = c.clone();
        cs_i18n::spawn_blocking(move || rt2.salva_config(c2)).await.map_err(interno)?.map_err(interno)?;
        Ok(Json(c))
    }

    /// The totals of a group of calls (a day, a space, a model…).
    #[derive(Serialize, Default)]
    struct Totale {
        /// How many calls went into this total.
        chiamate: usize,
        /// Total input tokens.
        token_in: u64,
        /// Total output tokens.
        token_out: u64,
        /// Total declared cost.
        costo: f64,
        /// Calls without a cost declared by the service.
        senza_costo: usize,
    }

    /// The full usage answer: per day, per space, latest calls, currencies and limits.
    #[derive(Serialize)]
    struct Consumi {
        /// The totals per day (`YYYY-MM-DD`), most recent first.
        giorni: Vec<ConsumoGiorno>,
        /// The totals per space.
        spazi: Vec<ConsumoSpazio>,
        /// The latest calls, most recent first.
        ultime: Vec<cs_ai::Chiamata>,
        /// The currencies that appear in the costs.
        valute: Vec<String>,
        /// The spending limits in force.
        limiti: cs_ai::Limiti,
    }

    /// The usage of a single day.
    #[derive(Serialize)]
    struct ConsumoGiorno {
        /// The day, as `YYYY-MM-DD`.
        giorno: String,
        /// The day's totals.
        totale: Totale,
    }

    /// The usage of a single space.
    #[derive(Serialize)]
    struct ConsumoSpazio {
        /// The space id.
        id: Uuid,
        /// The space name (a placeholder when no longer accessible).
        nome: String,
        /// The space's totals.
        totale: Totale,
    }

    /// The query parameters of the consumption route: an optional space filter.
    #[derive(Deserialize)]
    struct ConsumiQuery {
        /// Only the calls of this space when set.
        #[serde(default)]
        spazio: Option<Uuid>,
    }

    /// Handler for `GET /api/ai/consumi`: the caller's AI usage — per day (last 60) and per
    /// space, plus the latest 50 calls. Computed on a blocking thread; needs an open
    /// workspace.
    async fn consumi(
        State(st): State<AppState>,
        Extension(actor): Extension<Actor>,
        axum::extract::Query(q): axum::extract::Query<ConsumiQuery>,
    ) -> ApiResult<Json<Consumi>> {
        let rt = rt(&st)?;
        let ws = st.workspace().ok_or_else(|| interno(cs_i18n::tr!("web-nessuna-cartella-aperta")))?;
        let archivio = rt.archivio(&ws)?;
        let cfg = rt.config().map_err(interno)?;
        let core = Arc::clone(&ws.core);
        let utente = actor.user;
        let out = cs_i18n::spawn_blocking(move || {
            let tutte = archivio.chiamate(utente, q.spazio);
            let somma = |t: &mut Totale, c: &cs_ai::Chiamata| {
                t.chiamate += 1;
                t.token_in += c.token_in.unwrap_or(0);
                t.token_out += c.token_out.unwrap_or(0);
                match c.costo {
                    Some(v) => t.costo += v,
                    None => t.senza_costo += 1,
                }
            };
            let mut giorni: std::collections::BTreeMap<String, Totale> = Default::default();
            let mut spazi: std::collections::BTreeMap<Uuid, Totale> = Default::default();
            let mut valute: Vec<String> = Vec::new();
            for c in &tutte {
                somma(giorni.entry(c.il.chars().take(10).collect()).or_default(), c);
                somma(spazi.entry(c.spazio).or_default(), c);
                if let Some(v) = &c.valuta {
                    if !valute.contains(v) {
                        valute.push(v.clone());
                    }
                }
            }
            let nomi: HashMap<Uuid, String> = core.list_spaces(&actor).unwrap_or_default().into_iter().map(|s| (s.id, s.name)).collect();
            Consumi {
                giorni: giorni.into_iter().rev().take(60).map(|(giorno, totale)| ConsumoGiorno { giorno, totale }).collect(),
                spazi: spazi
                    .into_iter()
                    .map(|(id, totale)| ConsumoSpazio { id, nome: nomi.get(&id).cloned().unwrap_or_else(|| cs_i18n::tr!("web-spazio-non-piu-accessibile")), totale })
                    .collect(),
                ultime: tutte.into_iter().rev().take(50).collect(),
                valute,
                limiti: cfg.limiti.clone(),
            }
        })
        .await
        .map_err(interno)?;
        Ok(Json(out))
    }

    /// An ACP agent for the settings panel: a configured or known agent, with the path of
    /// its command when found.
    #[derive(Serialize)]
    struct AgenteOut {
        /// The agent definition, flattened in the answer.
        #[serde(flatten)]
        agente: cs_ai::Agente,
        /// The path of the command, if found in the `PATH`.
        trovato: Option<String>,
        /// Whether the agent is configured in the AI settings.
        configurato: bool,
        /// Whether it is one of the agents known by default.
        noto: bool,
    }

    /// Handler for `GET /api/ai/agenti`: the ACP agents — the configured ones followed by the
    /// known but unconfigured ones — with the resolved path of their commands (found on a
    /// blocking thread).
    async fn agenti(State(st): State<AppState>, Extension(actor): Extension<Actor>) -> ApiResult<Json<Vec<AgenteOut>>> {
        let rt = configura(&st, &actor)?;
        let cfg = rt.config().map_err(interno)?;
        let noti = cs_ai::acp::noti();
        let mut out: Vec<AgenteOut> = cfg
            .agenti
            .iter()
            .map(|a| AgenteOut { agente: a.clone(), trovato: None, configurato: true, noto: noti.iter().any(|n| n.id == a.id) })
            .collect();
        for n in noti {
            if !cfg.agenti.iter().any(|a| a.id == n.id) {
                out.push(AgenteOut { agente: n, trovato: None, configurato: false, noto: true });
            }
        }
        let out = cs_i18n::spawn_blocking(move || {
            for a in &mut out {
                a.trovato = cs_ai::acp::trova_nel_path(&a.agente.comando).map(|p| p.display().to_string());
            }
            out
        })
        .await
        .map_err(interno)?;
        Ok(Json(out))
    }

    /// The MCP server for agents: outside the app's authentication, guarded by the agents'
    /// own token. POST is the only method supported.
    pub(crate) fn mcp_router() -> Router<AppState> {
        Router::new().route("/mcp", axum::routing::post(mcp_post).get(mcp_altro).delete(mcp_altro))
    }

    /// Non-POST MCP requests are not supported: no SSE stream nor sessions, only POST.
    async fn mcp_altro() -> StatusCode {
        // Niente flusso SSE né sessioni: solo POST.
        StatusCode::METHOD_NOT_ALLOWED
    }

    /// Handler for `POST /mcp`: relays a single MCP request (with `Host`, `Origin` and
    /// `Authorization` headers) to the MCP server ([`cs_ai::mcp`]) and returns its JSON answer, or
    /// 404 when there is no AI runtime.
    async fn mcp_post(State(st): State<AppState>, headers: axum::http::HeaderMap, body: axum::body::Bytes) -> axum::response::Response {
        use axum::response::IntoResponse;
        let Some(rt) = st.ai.clone() else { return StatusCode::NOT_FOUND.into_response() };
        let h = |k: axum::http::HeaderName| headers.get(k).and_then(|v| v.to_str().ok()).map(str::to_string);
        let (stato, corpo) = cs_ai::mcp::rispondi_http(
            &rt.mcp,
            h(axum::http::header::HOST).as_deref(),
            h(axum::http::header::ORIGIN).as_deref(),
            h(axum::http::header::AUTHORIZATION).as_deref(),
            &body,
        )
        .await;
        let stato = StatusCode::from_u16(stato).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        match corpo {
            Some(v) => (stato, Json(v)).into_response(),
            None => stato.into_response(),
        }
    }

    /// The body of `PUT /api/ai/fornitori/{id}/chiave`: the key to store.
    #[derive(Deserialize)]
    struct ChiaveBody {
        /// The provider's API key.
        chiave: String,
    }

    /// Handler for `PUT /api/ai/fornitori/{id}/chiave`: saves a provider's key in the
    /// keyring (under the provider's own name, or `fornitore/{id}`) and links it in the
    /// configuration. Empty keys are rejected; keyring failures are `503`.
    async fn scrivi_chiave(
        State(st): State<AppState>,
        Extension(actor): Extension<Actor>,
        UrlPath(id): UrlPath<String>,
        Json(b): Json<ChiaveBody>,
    ) -> ApiResult<StatusCode> {
        let rt = configura(&st, &actor)?;
        let chiave = b.chiave.trim().to_string();
        if chiave.is_empty() {
            return Err(ApiError::bad_request(cs_i18n::tr!("web-chiave-vuota")));
        }
        cs_i18n::spawn_blocking(move || -> Result<(), ApiError> {
            let mut c = rt.config().map_err(interno)?;
            let f = c.fornitori.iter_mut().find(|f| f.id == id).ok_or_else(|| ApiError::bad_request(cs_i18n::tr!("web-fornitore-sconosciuto")))?;
            let nome = match &f.chiave {
                Some(FonteChiave::Portachiavi(n)) => n.clone(),
                _ => format!("fornitore/{id}"),
            };
            chiavi::salva_nel_portachiavi(&nome, &chiave)
                .map_err(|e| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "keyring", e.to_string()))?;
            f.chiave = Some(FonteChiave::Portachiavi(nome));
            rt.salva_config(c).map_err(interno)
        })
        .await
        .map_err(interno)??;
        Ok(StatusCode::NO_CONTENT)
    }

    /// Handler for `DELETE /api/ai/fornitori/{id}/chiave`: removes a provider's key from the
    /// keyring (on a blocking thread). The configuration keeps pointing to it: until a new key
    /// is saved, the provider reports it as missing.
    async fn togli_chiave(
        State(st): State<AppState>,
        Extension(actor): Extension<Actor>,
        UrlPath(id): UrlPath<String>,
    ) -> ApiResult<StatusCode> {
        let rt = configura(&st, &actor)?;
        cs_i18n::spawn_blocking(move || -> Result<(), ApiError> {
            let c = rt.config().map_err(interno)?;
            let f = c.fornitore(&id).ok_or_else(|| ApiError::bad_request(cs_i18n::tr!("web-fornitore-sconosciuto")))?;
            if let Some(FonteChiave::Portachiavi(n)) = &f.chiave {
                chiavi::togli_dal_portachiavi(n)
                    .map_err(|e| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "keyring", e.to_string()))?;
            }
            Ok(())
        })
        .await
        .map_err(interno)??;
        Ok(StatusCode::NO_CONTENT)
    }

    /// Where agents keep their working folders (one per response, deleted when the response
    /// ends): `<workspace>/ai/agenti`. Errors when there is no open workspace.
    fn archivio_cartella_agenti(st: &AppState) -> ApiResult<PathBuf> {
        let ws = st.workspace().ok_or_else(|| ApiError::bad_request(cs_i18n::tr!("web-nessuna-cartella-aperta")))?;
        Ok(ws.path.join("ai").join("agenti"))
    }

    /// The engine of a provider, with its key read from the keyring (on a blocking thread).
    /// A provider without a configured key is used without one (a local service); when the
    /// configured key cannot be read the answer is a 400 `missing_key` that tells the user to
    /// add it in the AI settings.
    async fn motore_api(rt: &AiRuntime, id: &str) -> ApiResult<MotoreOpenai> {
        let c = rt.config().map_err(interno)?;
        let f = c
            .fornitore(id)
            .cloned()
            .ok_or_else(|| ApiError::bad_request(cs_i18n::tr!("web-motore-non-configurato", id = id)))?;
        let chiave = match f.chiave.clone() {
            None => None,
            Some(fonte) => Some(
                cs_i18n::spawn_blocking(move || chiavi::leggi(&fonte)).await.map_err(interno)?.map_err(|e| {
                    ApiError::new(StatusCode::BAD_REQUEST, "missing_key", cs_i18n::tr!("web-aggiungila-nelle-impostazioni-dell-ai", v0 = f.nome, e = e))
                })?,
            ),
        };
        Ok(MotoreOpenai::new(rt.http.clone(), f, chiave))
    }

    /// The answer of `GET /api/ai/fornitori/{id}/modelli`.
    #[derive(Serialize)]
    struct ModelliOut {
        /// The models of the service.
        modelli: Vec<InfoModello>,
    }

    /// The query of the models route: whether to force a re-read.
    #[derive(Deserialize)]
    struct ModelliQuery {
        /// Re-reads the list even if it is in memory (the connection test).
        #[serde(default)]
        aggiorna: bool,
    }

    /// Handler for `GET /api/ai/fornitori/{id}/modelli`: the models of a service, cached in
    /// memory for ten minutes; `aggiorna=true` re-reads and doubles as the connection test.
    /// Provider failures become `502`.
    async fn modelli(
        State(st): State<AppState>,
        UrlPath(id): UrlPath<String>,
        axum::extract::Query(q): axum::extract::Query<ModelliQuery>,
    ) -> ApiResult<Json<ModelliOut>> {
        let rt = rt(&st)?;
        if !q.aggiorna {
            if let Some((quando, m)) = rt.modelli.lock().unwrap_or_else(|e| e.into_inner()).get(&id) {
                if quando.elapsed() < std::time::Duration::from_secs(600) {
                    return Ok(Json(ModelliOut { modelli: m.as_ref().clone() }));
                }
            }
        }
        let m = motore_api(&rt, &id).await?;
        let modelli = Arc::new(m.modelli().await.map_err(|e| ApiError::new(StatusCode::BAD_GATEWAY, "provider", e.to_string()))?);
        rt.modelli.lock().unwrap_or_else(|e| e.into_inner()).insert(id, (std::time::Instant::now(), Arc::clone(&modelli)));
        Ok(Json(ModelliOut { modelli: modelli.as_ref().clone() }))
    }

    /// The query of the providers route: the model to look up.
    #[derive(Deserialize)]
    struct ProviderQuery {
        /// The model id requested.
        modello: String,
    }

    /// The answer of `GET /api/ai/fornitori/{id}/provider`.
    #[derive(Serialize)]
    struct ProviderOut {
        /// The providers offering the model.
        provider: Vec<InfoProvider>,
    }

    /// Handler for `GET /api/ai/fornitori/{id}/provider`: the providers of a model, if the
    /// service lists them (OpenRouter); otherwise empty. Provider failures become `502`.
    async fn provider(
        State(st): State<AppState>,
        UrlPath(id): UrlPath<String>,
        axum::extract::Query(q): axum::extract::Query<ProviderQuery>,
    ) -> ApiResult<Json<ProviderOut>> {
        let rt = rt(&st)?;
        let m = motore_api(&rt, &id).await?;
        let provider = m.provider(q.modello.trim()).await.map_err(|e| ApiError::new(StatusCode::BAD_GATEWAY, "provider", e.to_string()))?;
        Ok(Json(ProviderOut { provider }))
    }

    // --- dialoghi --------------------------------------------------------------------

    /// Checks that the user may use the AI in the space: grants the runtime, core and
    /// archive for the dialogue routes. Reads the space instructions (which checks that the
    /// actor may use the AI there), requires the space to be exportable (sending text to a model exports it, phase
    /// 10.8), and for an encrypted space requires it to be unlocked and the dialogues loaded,
    /// plus the user's consent on file.
    async fn accesso(st: &AppState, actor: &Actor, space: Uuid) -> ApiResult<(Arc<AiRuntime>, Arc<Core>, Arc<Archivio>)> {
        let rt = rt(st)?;
        let ws = st.workspace().ok_or_else(|| interno(cs_i18n::tr!("web-nessuna-cartella-aperta")))?;
        let core = Arc::clone(&ws.core);
        let (c2, a2) = (Arc::clone(&core), actor.clone());
        crate::routes::blocking(move || c2.ai_instructions(&a2, space)).await?;
        // Mandare il testo a un modello è portarlo fuori: non in uno spazio ricevuto senza il
        // permesso di esportare (fase 10.8).
        core.require_exportable(space)?;
        let archivio = rt.archivio(&ws)?;
        // Uno spazio cifrato: bloccato risponde 423; aperto, i dialoghi si leggono adesso, e
        // l'AI ci lavora solo con il consenso dell'utente.
        if core.is_encrypted_space(space) {
            if !core.is_space_unlocked(space) {
                return Err(ApiError::from(cs_core::CoreError::Locked(space)));
            }
            let a2 = Arc::clone(&archivio);
            cs_i18n::spawn_blocking(move || a2.carica(space)).await.map_err(interno)?.map_err(interno)?;
            if !archivio.consenso(space) {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    "ai_cifrato",
                    cs_i18n::tr!("web-spazio-cifrato-ai-ci-lavora"),
                ));
            }
        }
        Ok((rt, core, archivio))
    }

    /// The body and answer of the consent routes: a boolean.
    #[derive(Serialize, Deserialize)]
    struct ConsensoBody {
        /// Whether the user consents.
        consenso: bool,
    }

    /// Handler for `GET /api/spaces/{space}/ai/consenso`: the consent to use the AI in an
    /// encrypted space (on this computer).
    async fn consenso(
        State(st): State<AppState>,
        Extension(actor): Extension<Actor>,
        UrlPath(space): UrlPath<Uuid>,
    ) -> ApiResult<Json<ConsensoBody>> {
        let rt = rt(&st)?;
        let ws = st.workspace().ok_or_else(|| interno(cs_i18n::tr!("web-nessuna-cartella-aperta")))?;
        let core = Arc::clone(&ws.core);
        crate::routes::blocking(move || core.ai_instructions(&actor, space)).await?;
        Ok(Json(ConsensoBody { consenso: rt.archivio(&ws)?.consenso(space) }))
    }

    /// Handler for `PUT /api/spaces/{space}/ai/consenso`: stores or clears the consent to use
    /// the AI in an encrypted space; a bad request for spaces that are not encrypted.
    async fn scrivi_consenso(
        State(st): State<AppState>,
        Extension(actor): Extension<Actor>,
        UrlPath(space): UrlPath<Uuid>,
        Json(b): Json<ConsensoBody>,
    ) -> ApiResult<Json<ConsensoBody>> {
        let rt = rt(&st)?;
        let ws = st.workspace().ok_or_else(|| interno(cs_i18n::tr!("web-nessuna-cartella-aperta")))?;
        let core = Arc::clone(&ws.core);
        crate::routes::blocking(move || core.ai_instructions(&actor, space)).await?;
        if !ws.core.is_encrypted_space(space) {
            return Err(ApiError::new(StatusCode::BAD_REQUEST, "invalid", cs_i18n::tr!("web-spazio-non-cifrato")));
        }
        let archivio = rt.archivio(&ws)?;
        archivio.consenti(space, b.consenso).map_err(interno)?;
        tracing::info!(%space, consenso = b.consenso, "consenso all'AI in uno spazio cifrato");
        Ok(Json(ConsensoBody { consenso: b.consenso }))
    }

    /// The dialogue of a user in a space, if it exists and belongs there: reads by user and
    /// id, and answers not-found when the dialogue is in another space.
    fn suo(archivio: &Archivio, actor: &Actor, space: Uuid, id: Uuid) -> ApiResult<Dialogo> {
        let d = archivio.leggi(actor.user, id).map_err(da_ai)?;
        if d.spazio != space {
            return Err(da_ai(cs_ai::AiError::NonTrovato));
        }
        Ok(d)
    }

    /// Handler for `GET /api/spaces/{space}/ai/dialoghi`: the summaries of the user's
    /// dialogues in a space.
    async fn elenca(
        State(st): State<AppState>,
        Extension(actor): Extension<Actor>,
        UrlPath(space): UrlPath<Uuid>,
    ) -> ApiResult<Json<Vec<Sintesi>>> {
        let (_, _, archivio) = accesso(&st, &actor, space).await?;
        Ok(Json(archivio.elenca(space, actor.user)))
    }

    /// The body of `POST /api/spaces/{space}/ai/dialoghi`: the optional fields of a new
    /// dialogue.
    #[derive(Deserialize, Default)]
    struct NuovoDialogo {
        /// The initial title, when not picking the default.
        #[serde(default)]
        titolo: Option<String>,
        /// The engine when not using the default.
        #[serde(default)]
        motore: Option<String>,
        /// The model when not using the engine's default.
        #[serde(default)]
        modello: Option<String>,
    }

    /// Handler for `POST /api/spaces/{space}/ai/dialoghi`: creates a new dialogue, picking
    /// the engine/model defaults when not given (the configured default, else the first
    /// provider or agent). A bad request when no engine is configured at all.
    async fn crea(
        State(st): State<AppState>,
        Extension(actor): Extension<Actor>,
        UrlPath(space): UrlPath<Uuid>,
        body: Option<Json<NuovoDialogo>>,
    ) -> ApiResult<Json<DialogoOut>> {
        let (rt, _, archivio) = accesso(&st, &actor, space).await?;
        let b = body.map(|Json(b)| b).unwrap_or_default();
        let cfg = rt.config().map_err(interno)?;
        let motore = b
            .motore
            .or_else(|| cfg.predefinito.as_ref().map(|p| p.motore.clone()))
            .or_else(|| cfg.fornitori.first().map(|f| f.id.clone()))
            .or_else(|| cfg.agenti.first().map(|a| a.id.clone()))
            .ok_or_else(|| ApiError::bad_request(cs_i18n::tr!("web-nessun-motore-configurato-aggiungine-nelle")))?;
        let pred = cfg.predefinito.as_ref().filter(|p| p.motore == motore);
        let modello = b.modello.clone().or_else(|| pred.and_then(|p| p.modello.clone()));
        // Il provider predefinito vale per il modello predefinito.
        let provider = pred.filter(|p| p.modello == modello).and_then(|p| p.provider.clone());
        let titolo = b.titolo.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| cs_i18n::tr!("web-nuovo-dialogo"));
        let d = archivio.crea(space, actor.user, titolo.trim(), InfoMotore { motore, modello, provider }).map_err(da_ai)?;
        Ok(Json(out(&rt, d)))
    }

    /// A dialogue as returned to the client: the dialogue itself plus its live state.
    #[derive(Serialize)]
    struct DialogoOut {
        /// The dialogue data, flattened into the answer.
        #[serde(flatten)]
        dialogo: Dialogo,
        /// The text of the ongoing response, if there is one.
        #[serde(skip_serializing_if = "Option::is_none")]
        parziale: Option<String>,
        /// The short ids of the blocks read by the model (`b1`…), and which object and block
        /// each one corresponds to.
        blocchi: std::collections::BTreeMap<String, BloccoLetto>,
    }

    /// Where a short read-block id points: an object and a block inside it.
    #[derive(Serialize)]
    struct BloccoLetto {
        /// The object id of the read block.
        oggetto: Uuid,
        /// The block id inside the object.
        blocco: Uuid,
    }

    /// Builds the client view of a dialogue: the dialogue plus its current partial response
    /// and read-block map.
    fn out(rt: &AiRuntime, dialogo: Dialogo) -> DialogoOut {
        let parziale = rt.parziali.lock().unwrap_or_else(|e| e.into_inner()).get(&dialogo.id).cloned();
        let blocchi = dialogo
            .registro
            .blocchi_letti()
            .map(|(b, oggetto, blocco)| (b.to_string(), BloccoLetto { oggetto, blocco }))
            .collect();
        DialogoOut { dialogo, parziale, blocchi }
    }

    /// Handler for `GET /api/spaces/{space}/ai/dialoghi/{id}`: reads one dialogue with its
    /// partial response and read-block map.
    async fn leggi(
        State(st): State<AppState>,
        Extension(actor): Extension<Actor>,
        UrlPath((space, id)): UrlPath<(Uuid, Uuid)>,
    ) -> ApiResult<Json<DialogoOut>> {
        let (rt, _, archivio) = accesso(&st, &actor, space).await?;
        Ok(Json(out(&rt, suo(&archivio, &actor, space, id)?)))
    }

    /// The body of `PATCH /api/spaces/{space}/ai/dialoghi/{id}`: what to change.
    #[derive(Deserialize)]
    struct CambiaDialogo {
        /// A new title, when set.
        #[serde(default)]
        titolo: Option<String>,
        /// A different engine, when set.
        #[serde(default)]
        motore: Option<String>,
        /// A different model, when set; `""` goes back to the engine's default model.
        #[serde(default)]
        modello: Option<String>,
        /// A different provider, when set; `""` lets the service choose. When changing the
        /// model without a provider, the provider goes back to none.
        #[serde(default)]
        provider: Option<String>,
    }

    /// Handler for `PATCH /api/spaces/{space}/ai/dialoghi/{id}`: changes a dialogue's title
    /// and/or engine, model and provider. A change of engine/model/provider that the actor
    /// may configure also becomes the default for new dialogues (persisted on a blocking
    /// thread).
    async fn cambia(
        State(st): State<AppState>,
        Extension(actor): Extension<Actor>,
        UrlPath((space, id)): UrlPath<(Uuid, Uuid)>,
        Json(b): Json<CambiaDialogo>,
    ) -> ApiResult<Json<DialogoOut>> {
        let (rt, _, archivio) = accesso(&st, &actor, space).await?;
        let d = suo(&archivio, &actor, space, id)?;
        if let Some(t) = b.titolo.map(|t| t.trim().to_string()).filter(|t| !t.is_empty() && *t != d.titolo) {
            archivio.aggiungi(id, Record::Titolo { titolo: t }).map_err(da_ai)?;
        }
        if b.motore.is_some() || b.modello.is_some() || b.provider.is_some() {
            let motore = b.motore.unwrap_or(d.motore.motore.clone());
            let modello = match b.modello {
                Some(m) if m.trim().is_empty() => None,
                Some(m) => Some(m.trim().to_string()),
                None if motore == d.motore.motore => d.motore.modello.clone(),
                None => None,
            };
            let provider = match b.provider {
                Some(p) if p.trim().is_empty() => None,
                Some(p) => Some(p.trim().to_string()),
                None if motore == d.motore.motore && modello == d.motore.modello => d.motore.provider.clone(),
                None => None,
            };
            let nuovo = InfoMotore { motore, modello, provider };
            if nuovo != d.motore {
                archivio.aggiungi(id, Record::Motore { motore: nuovo.clone() }).map_err(da_ai)?;
                // L'ultima scelta diventa il predefinito dei dialoghi nuovi (si cambia sempre
                // da un dialogo o dalle impostazioni).
                if st.core().allows(&actor, None, Permission::AiConfigure) {
                    let rt2 = Arc::clone(&rt);
                    cs_i18n::spawn_blocking(move || -> Result<(), String> {
                        let mut c = rt2.config()?;
                        let p = cs_ai::Predefinito { motore: nuovo.motore, modello: nuovo.modello, provider: nuovo.provider };
                        if c.predefinito.as_ref() != Some(&p) {
                            c.predefinito = Some(p);
                            rt2.salva_config(c)?;
                        }
                        Ok(())
                    })
                    .await
                    .map_err(interno)?
                    .map_err(interno)?;
                }
            }
        }
        Ok(Json(out(&rt, suo(&archivio, &actor, space, id)?)))
    }

    /// Handler for `DELETE /api/spaces/{space}/ai/dialoghi/{id}`: deletes a dialogue (and
    /// the agent folder with the same id, when present).
    async fn elimina(
        State(st): State<AppState>,
        Extension(actor): Extension<Actor>,
        UrlPath((space, id)): UrlPath<(Uuid, Uuid)>,
    ) -> ApiResult<StatusCode> {
        let (_, _, archivio) = accesso(&st, &actor, space).await?;
        suo(&archivio, &actor, space, id)?;
        archivio.elimina(actor.user, id).map_err(da_ai)?;
        // La cartella dell'agente del dialogo, se c'era.
        if let Ok(dir) = archivio_cartella_agenti(&st) {
            let _ = std::fs::remove_dir_all(dir.join(id.to_string()));
        }
        Ok(StatusCode::NO_CONTENT)
    }

    /// The body of `POST /api/spaces/{space}/ai/dialoghi/{id}/messaggi`.
    #[derive(Deserialize)]
    struct NuovoMessaggio {
        /// The text of the message written by the user.
        testo: String,
        /// The context tokens (documents, selections, groups) the message refers to.
        #[serde(default)]
        contesto: Vec<Gettone>,
        /// An id chosen by the client: a second send with the same id is not repeated.
        #[serde(default)]
        richiesta: Option<String>,
        /// What the AI may do with this message: comment, propose changes.
        #[serde(default)]
        azioni: cs_ai::Azioni,
        /// A command (`/id` or quick action): `testo` is its request, and the command
        /// decides the message and what the AI may do.
        #[serde(default)]
        comando: Option<String>,
        /// Where the result of the command goes, if not the command's own destination.
        #[serde(default)]
        destinazione: Option<cs_ai::Destinazione>,
    }

    /// The answer of a message send: the saved message and the started run.
    #[derive(Serialize)]
    struct InvioOut {
        /// The message as saved.
        messaggio: Messaggio,
        /// The id of the run, when one was started.
        #[serde(skip_serializing_if = "Option::is_none")]
        run: Option<Uuid>,
        /// The send had already arrived: nothing new.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        ripetuto: bool,
    }

    /// The context of a message as text for the model, with the new registry entries: reads
    /// the referenced objects (with their headings), the selection, and for `Figli`/`Collegati`
    /// tokens lists up to `MAX_GRUPPO` children or linked documents. Returns the text
    /// and the registry entries, or a core error.
    fn contesto_testo(
        core: &Core,
        actor: &Actor,
        space: Uuid,
        reg: &mut cs_ai::Registro,
        gettoni: &[Gettone],
    ) -> cs_core::Result<(String, Vec<VoceRegistro>)> {
        /// How many children or linked objects are read at most from one token.
        const MAX_GRUPPO: usize = 30;
        let mut testo = String::new();
        let mut voci = Vec::new();
        let mut letti = std::collections::HashSet::new();
        let mut leggi = |id: Uuid, reg: &mut cs_ai::Registro, testo: &mut String, voci: &mut Vec<VoceRegistro>| -> cs_core::Result<()> {
            let v = core.get_object(actor, space, id)?;
            if letti.insert(id) {
                let int = crate::ai_strumenti::intestazione(core, space, &v.object);
                let l = leggi_oggetto(reg, &v.object, &int);
                testo.push_str(&l.testo);
                voci.extend(l.voci);
            }
            Ok(())
        };
        for g in gettoni {
            let (id, blocchi, sel) = match g {
                Gettone::Oggetto { id } => (*id, None, None),
                Gettone::Selezione { oggetto, blocchi, testo } => (*oggetto, Some(blocchi.clone()), testo.clone()),
                Gettone::Figli { id } => {
                    let titolo = core.get_object(actor, space, *id)?.object.title();
                    let figli = core.tree(actor, space, Some(*id))?;
                    testo.push_str(&format!("I documenti dentro «{titolo}» ({}):\n", figli.len()));
                    for n in figli.iter().take(MAX_GRUPPO) {
                        leggi(n.info.id, reg, &mut testo, &mut voci)?;
                    }
                    if figli.len() > MAX_GRUPPO {
                        testo.push_str(&format!("(e altri {}, non letti)\n", figli.len() - MAX_GRUPPO));
                    }
                    continue;
                }
                Gettone::Collegati { id } => {
                    let titolo = core.get_object(actor, space, *id)?.object.title();
                    let c = crate::ai_strumenti::collegamenti(core, actor, space, *id)?;
                    let mut ids: Vec<Uuid> = Vec::new();
                    for x in &c {
                        if !ids.contains(&x.id) {
                            ids.push(x.id);
                        }
                    }
                    testo.push_str(&format!("I documenti collegati a «{titolo}» ({}):\n", ids.len()));
                    for x in ids.iter().take(MAX_GRUPPO) {
                        leggi(*x, reg, &mut testo, &mut voci)?;
                    }
                    if ids.len() > MAX_GRUPPO {
                        testo.push_str(&format!("(e altri {}, non letti)\n", ids.len() - MAX_GRUPPO));
                    }
                    continue;
                }
            };
            leggi(id, reg, &mut testo, &mut voci)?;
            if let Some(blocchi) = blocchi {
                let ids: Vec<&str> = blocchi.iter().filter_map(|b| reg.breve(*b)).collect();
                testo.push_str(&format!("L'utente ha selezionato: {}", ids.join(", ")));
                if let Some(s) = sel.filter(|s| !s.trim().is_empty()) {
                    testo.push_str(&format!(" (testo selezionato: «{}»)", s.trim()));
                }
                testo.push('\n');
            }
        }
        Ok((testo, voci))
    }

    /// Handler for `POST /api/spaces/{space}/ai/dialoghi/{id}/messaggi`: sends a message to a
    /// dialogue and starts the response in the background. See [`invia`].
    async fn messaggio(
        State(st): State<AppState>,
        Extension(actor): Extension<Actor>,
        UrlPath((space, id)): UrlPath<(Uuid, Uuid)>,
        Json(b): Json<NuovoMessaggio>,
    ) -> ApiResult<(StatusCode, Json<InvioOut>)> {
        invia(st, actor, space, id, b).await
    }

    /// A command by name: the configured commands (or the built-in ones). The name is
    /// trimmed, any leading `/` removed and lowercased; a bad request when it does not exist.
    fn comando(cfg: &AiConfig, id: &str) -> ApiResult<cs_ai::Comando> {
        let id = id.trim().trim_start_matches('/').to_lowercase();
        cfg.comandi().into_iter().find(|c| c.id == id).ok_or_else(|| ApiError::bad_request(cs_i18n::tr!("web-comando-non-esiste", id = id)))
    }

    /// Handler for `GET /api/ai/comandi`: the commands, for the ✨ menu and for `/` in the
    /// dialogue.
    async fn comandi(State(st): State<AppState>) -> ApiResult<Json<Vec<cs_ai::Comando>>> {
        let rt = rt(&st)?;
        Ok(Json(rt.config().map_err(interno)?.comandi()))
    }

    /// The body of `POST /api/spaces/{space}/ai/azioni`: a quick action on a selection.
    #[derive(Deserialize)]
    struct AzioneRapida {
        /// The command to run.
        comando: String,
        /// The selection (and, when needed, other context).
        contesto: Vec<Gettone>,
        /// The answer to the command's question, if it has one.
        #[serde(default)]
        richiesta: String,
        /// Where the result goes (proposals, applied text, child document, answer in the
        /// dialogue); absent: the command's own destination.
        #[serde(default)]
        destinazione: Option<cs_ai::Destinazione>,
    }

    /// The answer of a quick action: the new dialogue and the started run.
    #[derive(Serialize)]
    struct AzioneOut {
        /// The dialogue created for the command.
        dialogo: Uuid,
        /// The run started for the response, if any.
        #[serde(skip_serializing_if = "Option::is_none")]
        run: Option<Uuid>,
    }

    /// Handler for `POST /api/spaces/{space}/ai/azioni`: a quick action on the selection — a
    /// new dialogue with the command as its message, titled after the command (and the
    /// document of the request, when any). The engine is the command's, else the default one,
    /// else the first provider or agent.
    async fn azione(
        State(st): State<AppState>,
        Extension(actor): Extension<Actor>,
        UrlPath(space): UrlPath<Uuid>,
        Json(b): Json<AzioneRapida>,
    ) -> ApiResult<(StatusCode, Json<AzioneOut>)> {
        let (rt, core, archivio) = accesso(&st, &actor, space).await?;
        let cfg = rt.config().map_err(interno)?;
        let c = comando(&cfg, &b.comando)?;
        let oggetto = b.contesto.iter().find_map(|g| match g {
            Gettone::Selezione { oggetto, .. } | Gettone::Oggetto { id: oggetto } => Some(*oggetto),
            _ => None,
        });
        let titolo_doc = match oggetto {
            Some(o) => {
                let (c2, a2) = (Arc::clone(&core), actor.clone());
                crate::routes::blocking(move || Ok(c2.get_object(&a2, space, o)?.object.title())).await?
            }
            None => String::new(),
        };
        let motore = c
            .motore
            .clone()
            .or_else(|| cfg.predefinito.as_ref().map(|p| p.motore.clone()))
            .or_else(|| cfg.fornitori.first().map(|f| f.id.clone()))
            .or_else(|| cfg.agenti.first().map(|a| a.id.clone()))
            .ok_or_else(|| ApiError::bad_request(cs_i18n::tr!("web-nessun-motore-configurato-aggiungine-nelle")))?;
        let pred = cfg.predefinito.as_ref().filter(|p| p.motore == motore);
        let info = InfoMotore {
            motore,
            modello: pred.and_then(|p| p.modello.clone()),
            provider: pred.and_then(|p| p.provider.clone()),
        };
        let titolo = if titolo_doc.is_empty() { c.nome.clone() } else { format!("{} · {titolo_doc}", c.nome) };
        let d = archivio.crea(space, actor.user, &titolo, info).map_err(da_ai)?;
        let m = NuovoMessaggio {
            testo: b.richiesta,
            contesto: b.contesto,
            richiesta: None,
            azioni: Default::default(),
            comando: Some(c.id),
            destinazione: b.destinazione,
        };
        let (s, Json(r)) = invia(st, actor, space, d.id, m).await?;
        Ok((s, Json(AzioneOut { dialogo: d.id, run: r.run })))
    }

    /// Saves the message (resolving commands), checks the limits and starts the model run in
    /// the background. Handles the command's message construction, rejects repeated sends
    /// with the same `richiesta` id (`200` with `ripetuto`), refuses a busy dialogue (`409`),
    /// enforces the per-dialogue and per-day spending limits (`409`), prepares the engine
    /// (a provider with its key, or an ACP agent whose executable must be in the `PATH`),
    /// builds the model context and system prompt with the space instructions, appends the
    /// message and the registry entries to the archive, and spawns the run. Returns the saved
    /// message and the run id (`202`).
    async fn invia(st: AppState, actor: Actor, space: Uuid, id: Uuid, mut b: NuovoMessaggio) -> ApiResult<(StatusCode, Json<InvioOut>)> {
        let (rt, core, archivio) = accesso(&st, &actor, space).await?;
        let d = suo(&archivio, &actor, space, id)?;
        // Un comando: il suo messaggio e le sue azioni.
        let mut applica = false;
        if let Some(cid) = b.comando.clone() {
            let cfg = rt.config().map_err(interno)?;
            let mut c = comando(&cfg, &cid)?;
            if let Some(d) = b.destinazione {
                c.destinazione = d;
            }
            let selezione = b.contesto.iter().find_map(|g| match g {
                Gettone::Selezione { testo, .. } => testo.clone(),
                _ => None,
            });
            let oggetto = b.contesto.iter().find_map(|g| match g {
                Gettone::Selezione { oggetto, .. } | Gettone::Oggetto { id: oggetto } => Some(*oggetto),
                _ => None,
            });
            let (titolo, tipo) = match oggetto {
                Some(o) => {
                    let (c2, a2) = (Arc::clone(&core), actor.clone());
                    crate::routes::blocking(move || {
                        let o = c2.get_object(&a2, space, o)?.object;
                        Ok((o.title(), o.type_key))
                    })
                    .await
                    .unwrap_or_default()
                }
                None => Default::default(),
            };
            if c.chiede.is_some() && b.testo.trim().is_empty() {
                return Err(ApiError::bad_request(format!("/{}: {}", c.id, c.chiede.clone().unwrap_or_default())));
            }
            b.testo = c.messaggio(selezione.as_deref().unwrap_or_default(), &titolo, &tipo, &b.testo);
            b.azioni = cs_ai::Azioni { lettura: b.azioni.lettura, ..c.azioni() };
            applica = c.destinazione.applica_subito();
        }
        if b.testo.trim().is_empty() {
            return Err(ApiError::bad_request(cs_i18n::tr!("web-messaggio-vuoto")));
        }
        // Lo stesso invio ripetuto (rete, doppio clic): si restituisce quello già arrivato.
        if let Some(r) = &b.richiesta {
            if let Some(m) = d.messaggi.iter().find(|m| m.richiesta.as_deref() == Some(r.as_str())) {
                return Ok((StatusCode::OK, Json(InvioOut { messaggio: m.clone(), run: None, ripetuto: true })));
            }
        }
        if d.run_attivo().is_some() {
            return Err(da_ai(cs_ai::AiError::Occupato));
        }
        // Il motore si prepara prima di salvare il messaggio: senza chiave non parte niente.
        let cfg = rt.config().map_err(interno)?;
        // I limiti di spesa (solo i costi che i servizi dichiarano).
        if let Some(max) = cfg.limiti.spesa_dialogo {
            let spesa: f64 = d.runs.iter().filter_map(|r| r.uso.as_ref()?.costo.as_ref().map(|c| c.valore)).sum();
            if spesa >= max {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    "limite_spesa",
                    cs_i18n::tr!("web-questo-dialogo-ha-gia-speso", spesa = format!("{:.4}", spesa), max = max),
                ));
            }
        }
        if let Some(max) = cfg.limiti.spesa_giorno {
            let oggi = cs_core::now_rfc3339().chars().take(10).collect::<String>();
            let a2 = Arc::clone(&archivio);
            let utente = actor.user;
            let spesa = cs_i18n::spawn_blocking(move || a2.spesa_del_giorno(utente, &oggi)).await.map_err(interno)?;
            if spesa >= max {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    "limite_spesa",
                    cs_i18n::tr!("web-oggi-hai-gia-speso-limite", spesa = format!("{:.4}", spesa), max = max),
                ));
            }
        }
        let agente = cfg.agente(&d.motore.motore).filter(|_| cfg.fornitore(&d.motore.motore).is_none()).cloned();
        let api = match &agente {
            Some(a) => {
                if cs_ai::acp::trova_nel_path(&a.comando).is_none() {
                    return Err(ApiError::bad_request(cs_i18n::tr!("web-comando-non-trova-installalo-indica", v0 = a.nome, v1 = a.comando)));
                }
                None
            }
            None => Some(motore_api(&rt, &d.motore.motore).await?),
        };
        // Il contesto letto adesso, e il prompt di sistema con le istruzioni dello spazio.
        let (c2, a2, gettoni, mut reg) = (Arc::clone(&core), actor.clone(), b.contesto.clone(), d.registro.clone());
        let modifiche = b.azioni.modifiche;
        let etichette = b.azioni.etichette;
        let ambito = b.azioni.lettura;
        let (contesto, voci, sistema, vicini) = crate::routes::blocking(move || {
            let (t, v) = contesto_testo(&c2, &a2, space, &mut reg, &gettoni)?;
            // I documenti del messaggio: da lì si misurano «collegati» e «genitore».
            let ancore: Vec<Uuid> = gettoni
                .iter()
                .map(|g| match g {
                    Gettone::Oggetto { id } | Gettone::Figli { id } | Gettone::Collegati { id } => *id,
                    Gettone::Selezione { oggetto, .. } => *oggetto,
                })
                .collect();
            let vicini = crate::ai_strumenti::vicini(&c2, &a2, space, &ancore, ambito);
            let nome = c2.space(&a2, space)?.name;
            let istruzioni = c2.ai_instructions(&a2, space)?;
            let mut sistema = cs_ai::prompt::sistema(&nome, &istruzioni);
            if modifiche {
                sistema.push_str(&crate::ai_strumenti::tipi_per_ai(&c2.schema_for(space)));
            }
            if etichette {
                sistema.push_str(&crate::ai_strumenti::etichette_per_ai(&c2, &a2));
            }
            Ok((t, v, sistema, vicini))
        })
        .await?;
        if !voci.is_empty() {
            archivio.aggiungi(id, Record::Registro { voci }).map_err(da_ai)?;
        }
        let testo = b.testo.trim().to_string();
        let per_il_modello = if contesto.is_empty() { None } else { Some(format!("{testo}\n\n{contesto}")) };
        let messaggio = Messaggio {
            id: cs_model::new_id(),
            ruolo: Ruolo::Utente,
            testo,
            il: cs_core::now_rfc3339(),
            contesto: b.contesto,
            run: None,
            per_il_modello,
            richiesta: b.richiesta,
            azioni: Some(b.azioni),
        };
        let emetti = rt.emetti();
        let ctx_base = |run| Contesto {
            archivio: Arc::clone(&archivio),
            utente: actor.user,
            spazio: space,
            dialogo: id,
            run,
            emetti: Arc::clone(&emetti),
            parziali: rt.parziali.clone(),
        };
        // Il messaggio si salva e si annuncia; poi comincia la risposta.
        ctx_base(Uuid::nil()).salva(Record::Messaggio { messaggio: messaggio.clone() }).map_err(da_ai)?;
        let (run, riga) = archivio.inizia_run(id).map_err(da_ai)?;
        emetti(EventoAi {
            utente: actor.user,
            spazio: space,
            dialogo: id,
            seq: riga.seq,
            corpo: cs_ai::CorpoEvento::Riga { riga },
        });
        let d = archivio.leggi(actor.user, id).map_err(da_ai)?;
        // Gli strumenti (o il formato fisso, per i modelli che non li reggono) li aggiunge il
        // motore con ripiego.
        let richiesta = Richiesta {
            modello: d.motore.modello.clone(),
            provider: d.motore.provider.clone(),
            sistema,
            messaggi: d.messaggi_modello(),
            strumenti: Vec::new(),
            limiti: cfg.limiti.clone(),
        };
        let interno: Arc<dyn cs_ai::Motore> = match (api, &agente) {
            (Some(m), _) => Arc::new(m),
            (None, Some(a)) => Arc::new(cs_ai::acp::MotoreAcp {
                agente: a.clone(),
                mcp: Arc::clone(&rt.mcp),
                titolare: cs_ai::mcp::Titolare { utente: actor.user, spazio: space, dialogo: id, run },
                mcp_url: rt.mcp_url(),
                ponte: rt.ponte.get().cloned(),
                cartelle: archivio_cartella_agenti(&st)?,
                // La sessione del messaggio prima, se era dello stesso agente.
                riprendi: d.sessione_agente.as_ref().filter(|(m, _)| *m == a.id).map(|(_, s)| s.clone()),
            }),
            (None, None) => unreachable!("o un servizio o un agente"),
        };
        let motore = cs_ai::ripiego::ConRipiego {
            interno,
            azioni: b.azioni,
            chiave: format!("{}|{}", d.motore.motore, d.motore.modello.as_deref().unwrap_or_default()),
            memo: rt.senza_strumenti.clone(),
        };
        // Commenti e suggerimenti dell'AI: dell'utente, con il modello e il dialogo.
        let servizio = cfg
            .fornitore(&d.motore.motore)
            .map(|f| f.nome.clone())
            .or_else(|| agente.as_ref().map(|a| a.nome.clone()))
            .unwrap_or_else(|| d.motore.motore.clone());
        let etichetta = match &d.motore.modello {
            Some(m) => format!("{m} ({servizio})"),
            None => servizio,
        };
        let esecutore = crate::ai_strumenti::EsecutoreAi {
            core: Arc::clone(&core),
            actor: actor.clone(),
            space,
            registro: d.registro.clone().into(),
            azioni: b.azioni,
            applica,
            vicini,
            via: cs_core::ViaAi { etichetta, dialogo: id },
            ctx: ctx_base(run),
            archivio: Arc::clone(&archivio),
        };
        let stop = CancellationToken::new();
        rt.attivi.lock().unwrap_or_else(|e| e.into_inner()).insert(id, stop.clone());
        let ctx = ctx_base(run);
        let rt2 = Arc::clone(&rt);
        cs_i18n::spawn(async move {
            esecuzione::esegui(ctx, Arc::new(motore), richiesta, Arc::new(esecutore), stop).await;
            rt2.attivi.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        });
        Ok((StatusCode::ACCEPTED, Json(InvioOut { messaggio, run: Some(run), ripetuto: false })))
    }

    /// Handler for `POST /api/spaces/{space}/ai/dialoghi/{id}/ferma`: stops the active
    /// response of a dialogue — marked as stopping, the stop event is emitted and the run's
    /// cancellation token is fired. `204` when no response is running, `202` when the stop
    /// was requested.
    async fn ferma(
        State(st): State<AppState>,
        Extension(actor): Extension<Actor>,
        UrlPath((space, id)): UrlPath<(Uuid, Uuid)>,
    ) -> ApiResult<StatusCode> {
        let (rt, _, archivio) = accesso(&st, &actor, space).await?;
        let d = suo(&archivio, &actor, space, id)?;
        let Some(run) = d.run_attivo().map(|r| r.id) else { return Ok(StatusCode::NO_CONTENT) };
        let token = rt.attivi.lock().unwrap_or_else(|e| e.into_inner()).get(&id).cloned();
        if let Ok(riga) = archivio.aggiungi(id, Record::Run { run, stato: cs_ai::StatoRun::InArresto, motivo: None, errore: None }) {
            (rt.emetti())(EventoAi { utente: actor.user, spazio: space, dialogo: id, seq: riga.seq, corpo: cs_ai::CorpoEvento::Riga { riga } });
        }
        if let Some(t) = token {
            t.cancel();
        }
        Ok(StatusCode::ACCEPTED)
    }

    /// The body and answer of the space AI instructions routes.
    #[derive(Serialize, Deserialize)]
    struct IstruzioniBody {
        /// The instructions text.
        istruzioni: String,
    }

    /// Handler for `GET /api/spaces/{space}/ai`: the AI instructions of the space (AI users
    /// read them; the owner writes them).
    async fn istruzioni(
        State(st): State<AppState>,
        Extension(actor): Extension<Actor>,
        UrlPath(space): UrlPath<Uuid>,
    ) -> ApiResult<Json<IstruzioniBody>> {
        rt(&st)?;
        let core = st.core();
        let istruzioni = crate::routes::blocking(move || core.ai_instructions(&actor, space)).await?;
        Ok(Json(IstruzioniBody { istruzioni }))
    }

    /// Handler for `PUT /api/spaces/{space}/ai`: writes the AI instructions of the space and
    /// returns them as saved.
    async fn scrivi_istruzioni(
        State(st): State<AppState>,
        Extension(actor): Extension<Actor>,
        UrlPath(space): UrlPath<Uuid>,
        Json(b): Json<IstruzioniBody>,
    ) -> ApiResult<Json<IstruzioniBody>> {
        rt(&st)?;
        let core = st.core();
        let istruzioni = crate::routes::blocking(move || {
            core.set_ai_instructions(&actor, space, &b.istruzioni)?;
            core.ai_instructions(&actor, space)
        })
        .await?;
        Ok(Json(IstruzioniBody { istruzioni }))
    }

    /// The body of `POST /api/spaces/{space}/ai/stima`: what to estimate.
    #[derive(Deserialize)]
    struct StimaBody {
        /// The message text to estimate.
        #[serde(default)]
        testo: String,
        /// The context tokens (documents, selections) the message refers to.
        #[serde(default)]
        contesto: Vec<Gettone>,
        /// A dialogue whose history is included in the estimate.
        #[serde(default)]
        dialogo: Option<Uuid>,
    }

    /// The answer of the estimate route.
    #[derive(Serialize)]
    struct StimaOut {
        /// Estimated tokens for the message with its context.
        messaggio: u64,
        /// Estimated tokens for the whole request (history of the dialogue included), with a
        /// fixed overhead of 300 tokens for the system prompt.
        totale: u64,
    }

    /// Handler for `POST /api/spaces/{space}/ai/stima`: an estimate of the tokens before
    /// sending — the message with its context, plus the dialogue's history when one is given.
    async fn stima(
        State(st): State<AppState>,
        Extension(actor): Extension<Actor>,
        UrlPath(space): UrlPath<Uuid>,
        Json(b): Json<StimaBody>,
    ) -> ApiResult<Json<StimaOut>> {
        let (_, core, archivio) = accesso(&st, &actor, space).await?;
        let d = match b.dialogo {
            Some(id) => Some(suo(&archivio, &actor, space, id)?),
            None => None,
        };
        let mut reg = d.as_ref().map(|d| d.registro.clone()).unwrap_or_default();
        let a2 = actor.clone();
        let (contesto, _) = crate::routes::blocking(move || contesto_testo(&core, &a2, space, &mut reg, &b.contesto)).await?;
        let messaggio = cs_ai::prompt::stima_token(&b.testo) + cs_ai::prompt::stima_token(&contesto);
        let storia: u64 = d
            .map(|d| d.messaggi_modello().iter().map(|m| cs_ai::prompt::stima_token(&m.testo)).sum())
            .unwrap_or(0);
        Ok(Json(StimaOut { messaggio, totale: messaggio + storia + 300 }))
    }

}
