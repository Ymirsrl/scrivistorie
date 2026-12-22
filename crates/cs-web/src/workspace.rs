//! The open working folder, and switching from one folder to another.
//!
//! The app opens one data folder at a time ([`Workspace`]: the core, file watching,
//! export models). Without `--data` the folder is chosen from the app and can be changed
//! while it is running: the new folder opens beside the old one and, if it succeeds,
//! replaces it; requests already in flight finish on the old one.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use cs_core::{AllowAll, Authorizer, Core, Watcher};
use serde::{Deserialize, Serialize};

use crate::config::{self, Config, FolderKind};
use crate::{ApiError, AppState, ExportConfig};

/// An open data folder: the core, the export models and, when requested, the file watchers.
/// One workspace is current at a time; requests run against whichever was current when they
/// started.
pub struct Workspace {
    /// The path of the open data folder.
    pub path: PathBuf,
    /// The core over the folder's data (spaces, objects, media).
    pub core: Arc<Core>,
    /// The export configuration (templates and the warmed-up Typst engine).
    pub export: Arc<ExportConfig>,
    /// The file watcher keeping the core in sync with the disk (kept alive here).
    _watcher: Option<Watcher>,
    /// The schema watcher reloading the standard package on changes (kept alive here).
    _schema_watcher: Option<Watcher>,
}

impl Workspace {
    /// Opens (and initializes if needed) a data folder: the core plus cache, file watching
    /// when `watch` is set, and the layout templates (seeded on first use). The Typst engine
    /// is warmed up in the background so the first export is fast. Returns an `Err` string
    /// when the folder cannot be opened or watched.
    pub fn open(path: &Path, watch: bool) -> Result<Workspace, String> {
        Workspace::open_with(path, watch, Box::new(AllowAll))
    }

    /// Like [`Workspace::open`], with the given [`Authorizer`] instead of [`AllowAll`]. A schema-watcher failure is only logged: the schema still
    /// reloads at startup and after every change made from the app.
    pub fn open_with(path: &Path, watch: bool, auth: Box<dyn Authorizer>) -> Result<Workspace, String> {
        let core = Core::open(path, auth).map_err(|e| e.to_string())?;
        let watcher = if watch { Some(core.start_watcher().map_err(|e| e.to_string())?) } else { None };
        let schema_watcher = if watch {
            // Lo schema senza osservazione funziona lo stesso: si rilegge all'avvio e dopo ogni modifica dall'app.
            core.start_schema_watcher().map_err(|e| tracing::warn!(%e, "schema non osservato")).ok()
        } else {
            None
        };
        // I modelli predefiniti si copiano la prima volta; poi la cartella è dell'utente.
        let templates_dir = path.join("modelli");
        if let Err(e) = cs_export::template::seed(&templates_dir) {
            tracing::warn!(cartella = %templates_dir.display(), "modelli non copiati: {e}");
        }
        let export = Arc::new(ExportConfig::new(templates_dir, true));
        {
            let export = Arc::clone(&export);
            std::thread::spawn(move || {
                export.engine();
            });
        }
        Ok(Workspace { path: path.to_path_buf(), core, export, _watcher: watcher, _schema_watcher: schema_watcher })
    }

    /// Builds a workspace from already-open parts (used in tests): no file watching, no
    /// template seeding. The path is the core's data directory.
    pub fn from_parts(core: Arc<Core>, export: Arc<ExportConfig>) -> Workspace {
        Workspace { path: core.data_dir().to_path_buf(), core, export, _watcher: None, _schema_watcher: None }
    }
}

/// The working folders managed through the configuration file (absent with `--data`).
pub struct Folders {
    /// The configuration file that records the known folders and which one is in use.
    pub config_path: PathBuf,
    /// One configuration change at a time.
    lock: Mutex<()>,
}

impl Folders {
    /// A folders manager backed by the given configuration file (loaded and saved on every
    /// change).
    pub fn new(config_path: PathBuf) -> Folders {
        Folders { config_path, lock: Mutex::new(()) }
    }

    /// Applies `f` to the configuration, saves it and returns the new configuration, one
    /// change at a time (a mutex serializes concurrent updates). Loading or saving failures
    /// become `internal` errors.
    fn update(&self, f: impl FnOnce(&mut Config)) -> Result<Config, ApiError> {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut cfg = Config::load(&self.config_path).map_err(internal)?;
        f(&mut cfg);
        cfg.save(&self.config_path).map_err(internal)?;
        Ok(cfg)
    }
}

/// An "internal server error" `ApiError` (code `internal`) with the error's text as the
/// message.
fn internal(e: impl std::fmt::Display) -> ApiError {
    ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string())
}

/// A "bad request" `ApiError` with the given error code and message.
fn bad(code: &'static str, msg: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, code, msg.into())
}

// --- API ---------------------------------------------------------------------------

/// One folder of the folder list the app shows: its path, display name, kind and whether it
/// is the current working one.
#[derive(Serialize)]
struct FolderView {
    /// The full path of the folder.
    path: PathBuf,
    /// The name to show ([`folder_name`]).
    name: String,
    /// What the folder looks like now (missing, empty, a data folder…).
    kind: FolderKind,
    /// Whether it is the open one.
    current: bool,
}

/// A folder's display name: its last path component, or the whole path when there is none
/// (e.g. the root).
fn folder_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

/// The folder state for the app: the currently open workspace, whether the folder is fixed
/// (server started with `--data`), the configuration file path, the suggested folder and the
/// known folders with their names and kinds.
pub(crate) async fn info(State(st): State<AppState>) -> Result<impl IntoResponse, ApiError> {
    let current = st.workspace().map(|w| w.path.clone());
    let (fixed, config_path, cfg) = match &st.folders {
        Some(f) => (false, Some(f.config_path.clone()), Config::load(&f.config_path).map_err(internal)?),
        None => (true, None, Config::default()),
    };
    let mut paths: Vec<PathBuf> = cfg.folders.into_iter().map(|f| f.path).collect();
    if let Some(c) = &current {
        if !paths.contains(c) {
            paths.insert(0, c.clone());
        }
    }
    let folders: Vec<FolderView> = paths
        .into_iter()
        .map(|p| FolderView {
            name: folder_name(&p),
            kind: config::inspect(&p),
            current: Some(&p) == current.as_ref(),
            path: p,
        })
        .collect();
    Ok(Json(serde_json::json!({
        "current": current,
        "fixed": fixed,
        "config": config_path,
        "suggested": config::suggested_folder(),
        "folders": folders,
    })))
}

/// Body of the "open a folder" request.
#[derive(Deserialize)]
pub(crate) struct OpenBody {
    /// The path to open (expanded with `~`; must be absolute).
    path: String,
    /// Create the folder if it does not exist.
    #[serde(default)]
    create: bool,
    /// Use the folder even if it contains other files.
    #[serde(default)]
    force: bool,
}

/// Opens a folder (creating it when asked) and makes it the working one, remembering it in
/// the configuration.
///
/// Without a folders manager (server started with `--data`) it conflicts. The path must be
/// absolute; after creation it is canonicalized and compared with the current workspace to
/// avoid a re-open. The workspace is opened on the blocking pool; a folder that looks like
/// something else (`FolderKind::Other`) needs `force`.
pub(crate) async fn open(State(st): State<AppState>, Json(body): Json<OpenBody>) -> Result<impl IntoResponse, ApiError> {
    let Some(folders) = st.folders.clone() else {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "fixed_folder",
            cs_i18n::tr!("web-server-stato-avviato-data-cartella"),
        ));
    };
    let path = config::expand_home(&body.path);
    if !path.is_absolute() {
        return Err(bad("invalid_path", cs_i18n::tr!("web-serve-percorso-completo-esempio-home")));
    }
    match config::inspect(&path) {
        FolderKind::NotADirectory => return Err(bad("not_a_directory", cs_i18n::tr!("web-non-cartella", v0 = path.display()))),
        FolderKind::Missing if !body.create => {
            return Err(ApiError::new(StatusCode::NOT_FOUND, "missing", cs_i18n::tr!("web-cartella-non-esiste", v0 = path.display())))
        }
        FolderKind::Missing => std::fs::create_dir_all(&path)
            .map_err(|e| bad("create_failed", cs_i18n::tr!("web-cartella-non-creata", e = e)))?,
        FolderKind::Other if !body.force => {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "not_empty",
                cs_i18n::tr!("web-contiene-gia-altri-file-scrivistorie", v0 = path.display()),
            ))
        }
        _ => {}
    }
    // Si canonicalizza dopo averla creata, per confrontare i percorsi senza sorprese.
    let path = path.canonicalize().unwrap_or(path);
    if st.workspace().is_some_and(|w| w.path == path) {
        folders.update(|c| c.use_folder(&path))?;
        return Ok(Json(serde_json::json!({ "path": path })));
    }
    let p = path.clone();
    let ws = cs_i18n::spawn_blocking(move || Workspace::open(&p, true))
        .await
        .map_err(internal)?
        .map_err(|e| bad("open_failed", cs_i18n::tr!("web-cartella-non-aperta", e = e)))?;
    folders.update(|c| c.use_folder(&path))?;
    st.set_workspace(Some(Arc::new(ws)));
    tracing::info!(cartella = %path.display(), "cartella di lavoro cambiata");
    Ok(Json(serde_json::json!({ "path": path })))
}

/// Body of the "forget a folder" request: the path to remove from the known list.
#[derive(Deserialize)]
pub(crate) struct ForgetBody {
    /// The path, exactly as in the list.
    path: PathBuf,
}

/// Removes a folder from the known list (not the currently open one — that is refused). The
/// files on disk are left untouched.
pub(crate) async fn forget(State(st): State<AppState>, Json(body): Json<ForgetBody>) -> Result<impl IntoResponse, ApiError> {
    let Some(folders) = st.folders.clone() else {
        return Err(ApiError::new(StatusCode::CONFLICT, "fixed_folder", cs_i18n::tr!("web-server-stato-avviato-data")));
    };
    if st.workspace().is_some_and(|w| w.path == body.path) {
        return Err(bad("current", cs_i18n::tr!("web-cartella-aperta-apri-prima-altra")));
    }
    folders.update(|c| c.forget(&body.path))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Query of the "list folders" endpoint: the starting folder of the listing.
#[derive(Deserialize)]
pub(crate) struct DirsQuery {
    /// The folder to list (expanded with `~`); the home directory when absent.
    #[serde(default)]
    path: Option<String>,
}

/// The subfolders of a folder, to choose where to work. Only available with the server on the
/// user's computer (a remote server would show its own folders): otherwise it is refused with
/// `403 not_local`. The listing runs on the blocking pool and is sorted case-insensitively;
/// the response also carries the folder's parent, the home directory and its kind.
pub(crate) async fn dirs(State(st): State<AppState>, Query(q): Query<DirsQuery>) -> Result<impl IntoResponse, ApiError> {
    if !st.reveal {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "not_local", cs_i18n::tr!("web-server-non-gira-questo-computer-2")));
    }
    let start = q
        .path
        .filter(|p| !p.trim().is_empty())
        .map(|p| config::expand_home(&p))
        .or_else(config::home_dir)
        .unwrap_or_else(|| PathBuf::from("/"));
    let list = cs_i18n::spawn_blocking(move || -> Result<serde_json::Value, ApiError> {
        let dir = start.canonicalize().map_err(|_| {
            ApiError::new(StatusCode::NOT_FOUND, "missing", cs_i18n::tr!("web-cartella-non-esiste", v0 = start.display()))
        })?;
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .map_err(|e| bad("unreadable", cs_i18n::tr!("web-cartella-non-leggibile", e = e)))?
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| !n.starts_with('.'))
            .collect();
        names.sort_by_key(|n| n.to_lowercase());
        Ok(serde_json::json!({
            "path": dir,
            "parent": dir.parent(),
            "home": config::home_dir(),
            "kind": config::inspect(&dir),
            "dirs": names,
        }))
    })
    .await
    .map_err(internal)??;
    Ok(Json(list))
}
