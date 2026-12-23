//! The HTTP server of Scrivistorie, shared by the two executables: the app
//! (`scrivistorie`, crate `cs-desktop`) and the multi-person server
//! (`scrivistorie-server`, crate `cs-server`).
//!
//! Exposes `cs-core` as a JSON API and a WebSocket for events. The objects and the cache
//! are never touched directly: the requests become calls to `cs-core`, executed in
//! `spawn_blocking` because the service is synchronous.
//!
//! Main types: [`AppState`] (the state shared by every handler: the open workspace,
//! auth, users, sync, ciphering, AI and spelling), [`ServerOptions`] (the
//! multi-person server's page-facing options), and the routers built by [`router`] /
//! [`app_router`] / [`server_router`]. Configuration folders and files live in the
//! [`config`] module.
//!
//! In local mode there is a single implicit user; requests must carry the token
//! generated at startup and, if they have an `Origin`, it must be one of the allowed
//! ones (the app's window). In server mode (with [`AppState::with_users`]) access is
//! with an account: browser session or API key (see `docs/utenti.md`).

mod accounts;
mod assets;
#[cfg(feature = "app")]
mod categorie;
#[cfg(feature = "app")]
pub mod cifratura;
#[cfg(feature = "app")]
mod ai;
#[cfg(feature = "ai")]
mod ai_strumenti;
#[cfg(feature = "app")]
mod history;
pub mod i18n;
mod auth;
#[cfg(feature = "app")]
pub mod config;
mod error;
#[cfg(feature = "app")]
mod export;
mod grandi;
pub mod captcha;
#[cfg(feature = "app")]
pub mod finestra;
#[cfg(feature = "app")]
mod import;
#[cfg(feature = "app")]
mod libro;
mod iscrizione;
pub mod lingue;
pub mod indirizzo;
#[cfg(feature = "app")]
mod git;
#[cfg(feature = "app")]
pub use git::askpass_main as git_askpass;
mod mail;
#[cfg(feature = "app")]
mod modelli;
#[cfg(feature = "app")]
mod ortografia;
mod collega;
mod comuni;
#[cfg(feature = "app")]
pub mod collegamento;
#[cfg(feature = "app")]
pub mod sincro;
#[cfg(feature = "app")]
pub mod condivisione;
#[cfg(feature = "app")]
mod documenti;
#[cfg(feature = "app")]
mod pacchetto;
#[cfg(feature = "app")]
mod firme;
#[cfg(feature = "app")]
mod persone;
mod sync;
mod pagine;
mod profilo;
#[cfg(feature = "app")]
mod media;
#[cfg(feature = "app")]
mod schema_ui;
#[cfg(feature = "app")]
pub mod reveal;
#[cfg(feature = "app")]
mod registro;
#[cfg(feature = "app")]
mod routes;
pub mod run;
#[cfg(feature = "app")]
mod ui;
#[cfg(feature = "app")]
mod viste;
#[cfg(feature = "app")]
mod workspace;
#[cfg(feature = "app")]
mod ws;

use std::path::PathBuf;
#[cfg(feature = "app")]
use std::sync::RwLock;
use std::sync::{Arc, Mutex};

use axum::Router;
#[cfg(feature = "app")]
use cs_core::Core;

pub use accounts::SESSION_COOKIE;
#[cfg(feature = "ai")]
pub use ai::AiRuntime;
pub use auth::{AuthConfig, TOKEN_COOKIE};
pub use cs_users::Users;
pub use error::ApiError;
#[cfg(feature = "app")]
pub use export::ExportConfig;
pub use grandi::{RichiesteGrandi, RICHIESTE_GRANDI};
pub use sync::MAX_LOTTO;
#[cfg(feature = "app")]
pub use import::ImportSessions;
#[cfg(feature = "app")]
pub use workspace::{Folders, Workspace};

/// The multi-person server (`scrivistorie-server`) options that matter for the pages:
/// where it is, whether it sends mail, how registration works.
///
/// Only public-facing settings: everything internal (bind address, folders) lives in
/// the configuration file instead.
#[derive(Debug, Clone, Default)]
pub struct ServerOptions {
    /// The public address, for the links in the mail; without it, derived from the request.
    pub url: Option<String>,
    /// The server sends mail (SMTP or test folder). Without mail one registers only by
    /// invitation.
    pub mail: bool,
    /// The registration mode fixed in the server's file: then it cannot be changed from
    /// the interface.
    pub mode_locked: Option<cs_users::iscrizione::Mode>,
    /// Addresses of the Terms of Service (and the Privacy Policy, in `privacy`). Without
    /// them the server serves them itself (`/pagina/termini`, `/pagina/privacy`) from
    /// the files in `pagine`.
    pub termini: Option<String>,
    /// The Privacy Policy address (`/pagina/privacy` when None).
    pub privacy: Option<String>,
    /// The folder with the texts the server serves: `termini.md`, `privacy.md`.
    pub pagine: Option<std::path::PathBuf>,
    /// The clauses to approve specifically (articles 1341-1342 c.c.); empty: the default
    /// ones (`iscrizione::clausole_predefinite`).
    pub clausole: Vec<String>,
    /// Only mail addresses of these domains can register (empty: all).
    pub domini: Vec<String>,
    /// The automated verification of public forms (`captcha`).
    pub captcha: captcha::CaptchaOptions,
    /// The proxies trusted for `X-Forwarded-For`, besides loopback (`indirizzo`).
    pub proxy_fidati: Vec<indirizzo::IpNet>,
}

/// State shared by the handlers.
///
/// Build once per process (via [`AppState::new`] or the builder-style `with_*`
/// methods) and clone cheaply into every route. Local mode vs account mode is decided
/// by the presence of `users`.
#[derive(Clone)]
pub struct AppState {
    /// The open folder; `None` until one is chosen (first opening).
    #[cfg(feature = "app")]
    workspace: Arc<RwLock<Option<Arc<Workspace>>>>,
    /// How requests are authenticated: token, allowed origins, cookies.
    pub auth: Arc<AuthConfig>,
    /// The analyzed imports waiting for confirmation, by plan id (dropped when the folder
    /// changes).
    #[cfg(feature = "app")]
    pub imports: Arc<ImportSessions>,
    /// The server runs on the user's computer (loopback address): it may open the file
    /// manager with "Show in folder" and browse folders to choose one. On a remote
    /// server the folder would open there.
    #[cfg(feature = "app")]
    pub reveal: bool,
    /// Folders managed with the configuration file; `None` with `--data` (fixed folder).
    #[cfg(feature = "app")]
    pub folders: Option<Arc<Folders>>,
    /// Shutdown signal (menu Scrivistorie → Spegni): `main` waits on it together with
    /// Ctrl+C.
    pub shutdown: Arc<tokio::sync::Notify>,
    /// Identifies this executable (`GET /api/version`): a fresh start with a different
    /// executable replaces the running one instead of opening it.
    pub build: Arc<str>,
    /// Server mode: the accounts. `None` in local mode.
    pub users: Option<Arc<cs_users::Users>>,
    /// Per-address throttle over login attempts (server mode).
    pub(crate) throttle: Arc<accounts::Throttle>,
    /// Per-address request limit on the public forms (registration, forgotten password).
    pub(crate) limiter: Arc<iscrizione::IpLimiter>,
    /// The challenges of the automated verification of the public forms.
    pub(crate) captcha: Arc<captcha::Captcha>,
    /// The multi-person server options.
    pub server: Arc<ServerOptions>,
    /// I posti per le richieste con un corpo grande (revisione EN 1.1, [`grandi`]).
    pub(crate) grandi: Arc<RichiesteGrandi>,
    /// The keyring and the encrypted spaces (desktop version).
    #[cfg(feature = "app")]
    pub crypto: Arc<cifratura::CryptoState>,
    /// Server mode: the synchronization archive (envelopes only).
    pub sync: Option<Arc<cs_sync::SyncStore>>,
    /// The app on the computer: the link to a synchronization server.
    #[cfg(feature = "app")]
    pub link: Arc<collegamento::LinkState>,
    /// The synchronization engine (app on the computer).
    #[cfg(feature = "app")]
    pub sincro: Arc<sincro::SyncEngine>,
    /// The AI (desktop version): configuration, dialogues, ongoing responses.
    #[cfg(feature = "ai")]
    pub ai: Option<Arc<ai::AiRuntime>>,
    /// The app in a native window (`cs-app`): save-as, links in the system browser.
    #[cfg(feature = "app")]
    pub finestra: Option<Arc<finestra::FinestraState>>,
    /// The spelling checker (docs/ortografia.md): dictionaries and personal words.
    #[cfg(feature = "app")]
    pub spell: Arc<cs_spell::Speller>,
    /// La cartella dei pacchetti di lingua (docs/lingua.md): nella configurazione dell'app, o
    /// `<dati>/lingue` sul server.
    /// Vuota finché non si chiama [`AppState::with_lingue_dir`]: l'API non scrive allora da
    /// nessuna parte (503), così uno stato fatto a mano non tocca la cartella dell'utente.
    pub lingue_dir: PathBuf,
    /// L'indirizzo del catalogo delle lingue; `None`: non configurato.
    pub lingue_catalogo: Option<Arc<str>>,
    /// Le chiavi che rendono ufficiale il catalogo e i pacchetti scaricati; `None`: quelle
    /// incorporate (`CHIAVI_UFFICIALI`). Solo per le prove.
    pub lingue_chiavi: Option<Arc<ChiaviLingue>>,
    /// L'osservatore della cartella delle lingue ([`lingue::avvia`]): finché vive, i file
    /// messi o tolti nella cartella arrivano da soli. `None` finché non si chiama
    /// [`AppState::with_lingue_dir`].
    lingue_osservatore: Arc<Mutex<Option<notify::RecommendedWatcher>>>,
}

/// Le chiavi ufficiali per le lingue: (id, chiave pubblica Ed25519).
pub type ChiaviLingue = Vec<(String, [u8; 32])>;

/// Identifier of the running executable: version plus size and modification time of the file,
/// so each rebuild has a different one (without reading the file, which in the debug version
/// weighs hundreds of MB).
///
/// Falls back to a fixed «sconosciuto» stamp when the executable's metadata cannot be
/// read (e.g. in tests).
pub fn build_id() -> String {
    let stamp = std::env::current_exe()
        .and_then(std::fs::metadata)
        .map(|m| {
            let mtime = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            format!("{:08x}", crc32fast::hash(format!("{}:{mtime}", m.len()).as_bytes()))
        })
        .unwrap_or_else(|_| "sconosciuto".into());
    format!("{}-{stamp}", env!("CARGO_PKG_VERSION"))
}

impl AppState {
    /// State with an already-open, fixed folder (as with `--data`, and in tests).
    ///
    /// No managed folders and no reveal; always local mode.
    #[cfg(feature = "app")]
    pub fn new(core: Arc<Core>, auth: Arc<AuthConfig>, export: Arc<ExportConfig>) -> AppState {
        AppState::with_workspace(Some(Workspace::from_parts(core, export)), auth, None, false)
    }

    /// State with the given workspace, auth config, managed folders and reveal flag.
    ///
    /// The base constructor (used by `new` and by tests): every other field takes its
    /// default value (no users, no sync, default keyring and speller paths).
    #[cfg(feature = "app")]
    pub fn with_workspace(
        workspace: Option<Workspace>,
        auth: Arc<AuthConfig>,
        folders: Option<Arc<Folders>>,
        reveal: bool,
    ) -> AppState {
        AppState {
            workspace: Arc::new(RwLock::new(workspace.map(Arc::new))),
            reveal,
            folders,
            ..AppState::base(auth)
        }
    }

    /// Lo stato di `scrivistorie-server`: gli account `users`, nessuna cartella di lavoro.
    pub fn server(auth: Arc<AuthConfig>, users: Arc<cs_users::Users>) -> AppState {
        AppState::base(auth).with_users(users)
    }

    /// Ogni campo con il suo valore vuoto o predefinito.
    fn base(auth: Arc<AuthConfig>) -> AppState {
        AppState {
            #[cfg(feature = "app")]
            workspace: Default::default(),
            auth,
            #[cfg(feature = "app")]
            imports: Default::default(),
            shutdown: Arc::new(tokio::sync::Notify::new()),
            build: Arc::from(env!("CARGO_PKG_VERSION")),
            #[cfg(feature = "app")]
            reveal: false,
            #[cfg(feature = "app")]
            folders: None,
            users: None,
            throttle: Default::default(),
            limiter: Default::default(),
            captcha: Default::default(),
            server: Default::default(),
            grandi: Default::default(),
            #[cfg(feature = "app")]
            crypto: Arc::new(cifratura::CryptoState::default()),
            sync: None,
            #[cfg(feature = "app")]
            link: Arc::new(collegamento::LinkState::default()),
            #[cfg(feature = "app")]
            sincro: Arc::new(sincro::SyncEngine::default()),
            #[cfg(feature = "ai")]
            ai: None,
            #[cfg(feature = "app")]
            finestra: None,
            #[cfg(feature = "app")]
            spell: Arc::new(cs_spell::Speller::new(config::config_dir().join(SPELL_DIR))),
            lingue_dir: PathBuf::new(),
            lingue_catalogo: None,
            lingue_chiavi: None,
            lingue_osservatore: Default::default(),
        }
    }

    /// The app in a native window.
    ///
    /// Builder: wraps `f` in a [`finestra::FinestraState`].
    #[cfg(feature = "app")]
    pub fn with_finestra(mut self, f: Box<dyn finestra::Finestra>) -> AppState {
        self.finestra = Some(Arc::new(finestra::FinestraState::new(f)));
        self
    }

    /// The dictionaries in another folder (with `--config-dir`, `--data`, on the server; in
    /// tests without the system ones).
    ///
    /// Builder-style: the `Speller` is shared behind an `Arc`.
    #[cfg(feature = "app")]
    pub fn with_spell(mut self, spell: cs_spell::Speller) -> AppState {
        self.spell = Arc::new(spell);
        self
    }

    /// I pacchetti di lingua in questa cartella: la crea se manca, la carica e la osserva (vedi
    /// [`lingue::avvia`]). L'app la chiama con la cartella della configurazione
    /// (`config_dir()/lingue`, o quella di `--config-dir`), il server con `<dati>/lingue`, le
    /// prove con una cartella temporanea. Senza questa chiamata non si carica niente.
    pub fn with_lingue_dir(mut self, dir: PathBuf) -> AppState {
        let osservatore = lingue::avvia(dir.clone());
        self.lingue_dir = dir;
        self.lingue_osservatore = Arc::new(Mutex::new(osservatore));
        self
    }

    /// L'indirizzo del catalogo delle lingue: quello della configurazione (`[lingue] catalogo`)
    /// o, se manca, `CATALOGO` (oggi vuoto: «non configurato»).
    pub fn with_lingue_catalogo(mut self, configurato: Option<&str>) -> AppState {
        self.lingue_catalogo = lingue::catalogo::indirizzo_effettivo(configurato).map(Arc::from);
        self
    }

    /// Altre chiavi ufficiali per il catalogo e i pacchetti scaricati (per le prove).
    #[doc(hidden)]
    pub fn with_chiavi_lingue(mut self, chiavi: Vec<(String, [u8; 32])>) -> AppState {
        self.lingue_chiavi = Some(Arc::new(chiavi));
        self
    }

    /// The keyring somewhere else (for tests).
    ///
    /// Tests point this at a temporary folder so encrypted spaces never touch the
    /// user's real keyring.
    #[cfg(feature = "app")]
    pub fn with_crypto(mut self, crypto: cifratura::CryptoState) -> AppState {
        self.crypto = Arc::new(crypto);
        self
    }

    /// Enables the AI (desktop version).
    ///
    /// Compile-time gated on the `ai` feature.
    #[cfg(feature = "ai")]
    pub fn with_ai(mut self, rt: ai::AiRuntime) -> AppState {
        self.ai = Some(Arc::new(rt));
        self
    }

    /// Whether the AI is active in this server.
    ///
    /// Always `false` when compiled without the `ai` feature.
    #[cfg(feature = "app")]
    pub fn has_ai(&self) -> bool {
        #[cfg(feature = "ai")]
        return self.ai.is_some();
        #[cfg(not(feature = "ai"))]
        false
    }

    /// Server mode: log in with an account. The file manager and the folder chooser are not
    /// there (the folder is on the server).
    ///
    /// Also turns the reveal flag off.
    pub fn with_users(mut self, users: Arc<cs_users::Users>) -> AppState {
        self.users = Some(users);
        #[cfg(feature = "app")]
        {
            self.reveal = false;
        }
        self
    }

    /// The link to the server in another folder (for tests).
    ///
    /// By default the link lives in the configuration folder.
    #[cfg(feature = "app")]
    pub fn with_link(mut self, link: collegamento::LinkState) -> AppState {
        self.link = Arc::new(link);
        self
    }

    /// The sync archive (server mode).
    ///
    /// Server mode only; the app never has one.
    pub fn with_sync(mut self, sync: Arc<cs_sync::SyncStore>) -> AppState {
        self.sync = Some(sync);
        self
    }

    /// The server options (mail, registrations, public address).
    ///
    /// Overrides the default (empty) options; used at startup and by tests.
    pub fn with_server_options(mut self, options: ServerOptions) -> AppState {
        self.server = Arc::new(options);
        self
    }

    /// Quante richieste con un corpo grande alla volta e quanto aspettano le altre (di regola
    /// [`RICHIESTE_GRANDI`] e 20 s; vedi [`grandi`]). Da chiamare prima di costruire il router:
    /// le copie dello stato fatte dopo condividono gli stessi posti.
    pub fn with_richieste_grandi(mut self, posti: usize, attesa: std::time::Duration) -> AppState {
        self.grandi = Arc::new(RichiesteGrandi::new(posti, attesa));
        self
    }

    /// The open folder, if any.
    ///
    /// Takes a snapshot clone of the `Arc`; callers keep it alive for as long as they
    /// need the workspace's core.
    #[cfg(feature = "app")]
    pub fn workspace(&self) -> Option<Arc<Workspace>> {
        self.workspace.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Replaces the open folder, locking the previous one's encrypted spaces and clearing the
    /// analyzed imports.
    ///
    /// Locks the old folder's encrypted spaces (saving their snapshot) before swapping
    /// the pointer, then drops the analyzed imports, which belonged to the old folder.
    #[cfg(feature = "app")]
    pub(crate) fn set_workspace(&self, ws: Option<Arc<Workspace>>) {
        // Gli spazi cifrati della cartella di prima si bloccano (istantanea salvata).
        if let Some(old) = self.workspace() {
            old.core.lock_all();
        }
        *self.workspace.write().unwrap_or_else(|e| e.into_inner()) = ws;
        // Le importazioni analizzate valevano per la cartella di prima.
        self.imports.clear();
    }

    /// The core of the open folder. Requests arrive here only with an open folder: without
    /// one, the `require_workspace` middleware stops them first.
    ///
    /// Panics if no folder is open — the middleware contract above is what makes this
    /// safe for the handlers inside the app router.
    #[cfg(feature = "app")]
    pub fn core(&self) -> Arc<Core> {
        Arc::clone(&self.workspace().expect("nessuna cartella aperta").core)
    }

    /// The export configuration of the open folder.
    ///
    /// Same panic contract as [`Self::core`].
    #[cfg(feature = "app")]
    pub fn export(&self) -> Arc<ExportConfig> {
        Arc::clone(&self.workspace().expect("nessuna cartella aperta").export)
    }
}

/// Without an open folder, pages lead to the folder choice and the APIs answer 503; only the
/// choice itself and the static files stay reachable.
///
/// Axum middleware: browser requests (Accept: text/html) get a redirect to `/setup`,
/// everything else a JSON `503` error. The «free» paths are the setup, login and
/// invite pages, the APIs of the workspace, the file system, the window, the version and the
/// shutdown, and the static assets.
#[cfg(feature = "app")]
async fn require_workspace(
    axum::extract::State(state): axum::extract::State<AppState>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let path = req.uri().path();
    let free = path == "/setup" || path == "/login" || path == "/logout" || path.starts_with("/invito/") || path == "/api/shutdown" || path == "/api/version" || path.starts_with("/api/workspace") || path.starts_with("/api/fs/") || path.starts_with("/api/app/") || path.starts_with("/static/");
    if state.workspace().is_none() && !free {
        let html = req
            .headers()
            .get(axum::http::header::ACCEPT)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|a| a.contains("text/html"));
        if html {
            return axum::response::Redirect::to("/setup").into_response();
        }
        return ApiError::new(
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            "no_workspace",
            cs_i18n::tr!("web-no-workspace-open"),
        )
        .into_response();
    }
    next.run(req).await
}

#[cfg(feature = "app")]
pub use cs_spell::Speller;

/// The dictionaries folder, inside the configuration or data folder.
#[cfg(feature = "app")]
pub const SPELL_DIR: &str = "dizionari";

/// La cartella dei pacchetti di lingua, dentro quella della configurazione o dei dati.
pub const LINGUE_DIR: &str = "lingue";

/// The router: the app's, or the multi-user server's (with accounts).
///
/// With the `app` feature, `app_router` when `state.users` is not set; otherwise (and always,
/// when compiled without it, like `scrivistorie-server` on its own) [`server_router`].
pub fn router(state: AppState) -> Router {
    #[cfg(feature = "app")]
    if state.users.is_none() {
        return app_router(state);
    }
    server_router(state)
}

/// The multi-user server (`scrivistorie-server`): in the browser only the account (login,
/// registration, profile, users and administration), the app's linking and the
/// synchronization (`/api/sync`, envelopes only). Spaces and the editor live only in the app.
///
/// Layers: authentication ([`auth::require_auth`]), the generic message for internal
/// errors ([`error::nascondi_interni`]), the interface-language middleware and HTTP tracing,
/// in that order.
pub fn server_router(state: AppState) -> Router {
    Router::new()
        .merge(accounts::router())
        .merge(iscrizione::router())
        .merge(profilo::router())
        .merge(sync::router(state.clone()))
        .merge(collega::router())
        .merge(comuni::server_router())
        .layer(axum::middleware::from_fn_with_state(state.clone(), auth::require_auth))
        // Revisione EN 1.6: al client solo «errore interno», il dettaglio nel registro.
        .layer(axum::middleware::from_fn(error::nascondi_interni))
        .layer(axum::middleware::from_fn_with_state(state.clone(), i18n::middleware))
        .layer(tower_http::trace::TraceLayer::new_for_http())
        .with_state(state)
}

/// The app (`scrivistorie`, `scrivistorie-app`): one person, the work folder on the computer.
///
/// Merges the routes of every desktop feature (ciphering, git, history, views,
/// categories, AI, linking, sync, sharing, documents, window, spelling) plus the MCP
/// router of the AI agents; layers activity tracking, `require_workspace`,
/// authentication, the language middleware and HTTP tracing.
#[cfg(feature = "app")]
pub fn app_router(state: AppState) -> Router {
    routes::router(state.clone())
        .merge(cifratura::router())
        .merge(git::router())
        .merge(history::router())
        .merge(viste::router())
        .merge(categorie::router())
        .merge(ai::router())
        .merge(collegamento::router())
        .merge(sincro::router())
        .merge(condivisione::router())
        .merge(documenti::router())
        .merge(finestra::router())
        .merge(ortografia::router())
        .layer(axum::middleware::from_fn_with_state(state.clone(), cifratura::track_activity))
        .layer(axum::middleware::from_fn_with_state(state.clone(), require_workspace))
        .layer(axum::middleware::from_fn_with_state(state.clone(), auth::require_auth))
        // Il server MCP degli agenti ha il suo token (vedi cs_ai::mcp).
        .merge(ai::router_mcp())
        // La lingua dell'interfaccia (docs/lingua.md), per tutte le pagine, anche login e errori.
        .layer(axum::middleware::from_fn_with_state(state.clone(), i18n::middleware))
        .layer(tower_http::trace::TraceLayer::new_for_http())
        .with_state(state)
}

/// Generates a random token for standalone mode (64 hexadecimal characters, 244 random bits).
///
/// Two v4 UUIDs concatenated in simple (no dashes) form; in each, 6 bits are
/// fixed by the version and the variant.
#[cfg(feature = "app")]
pub fn generate_token() -> String {
    format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}

/// Name of the file, in the data folder, that keeps the token between runs.
#[cfg(feature = "app")]
pub const TOKEN_FILE: &str = "token";

/// Reads the token saved in the data folder, or generates and saves one
/// (readable only by the user). This keeps the browser cookie and saved links
/// valid after a restart. To change it, just delete the file.
///
/// On Unix an existing file is chmod'd to `0600`; a new file is created with `0600`
/// from the start and fsynced before returning. I/O errors (unreadable file,
/// unwritable folder) propagate.
#[cfg(feature = "app")]
pub fn load_or_create_token(data_dir: &std::path::Path) -> std::io::Result<String> {
    let path = data_dir.join(TOKEN_FILE);
    match std::fs::read_to_string(&path) {
        Ok(t) if !t.trim().is_empty() => {
            // Un token che c'era già, magari con permessi più larghi: solo per il proprietario.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
            }
            return Ok(t.trim().to_owned());
        }
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    std::fs::create_dir_all(data_dir)?;
    let token = generate_token();
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    use std::io::Write;
    let mut f = options.open(&path)?;
    f.write_all(token.as_bytes())?;
    f.sync_all()?;
    Ok(token)
}

#[cfg(all(test, feature = "app"))]
mod tests {
    use super::*;

    /// The token is kept between runs, is 64 hex characters with 0600 permissions, and
    /// changes once the file is deleted (see [`load_or_create_token`]).
    #[test]
    fn token_conservato_tra_gli_avvii() {
        let dir = tempfile::tempdir().unwrap();
        let a = load_or_create_token(dir.path()).unwrap();
        let b = load_or_create_token(dir.path()).unwrap();
        assert_eq!(a, b);
        assert_eq!(a.len(), 64);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join(TOKEN_FILE)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::remove_file(dir.path().join(TOKEN_FILE)).unwrap();
        assert_ne!(load_or_create_token(dir.path()).unwrap(), a);
    }
}
