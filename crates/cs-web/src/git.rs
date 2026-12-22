//! The git archive (`docs/esportazione.md`, «Archivio git»): all spaces in a git repository,
//! kept as a backup with history or carried to another computer without the synchronization
//! server.
//!
//! The repository:
//!
//! ```text
//! LEGGIMI.md
//! _scrivistorie/repository.json        list of spaces, how far the history reaches
//! _scrivistorie/spazi/<id>/            each space's folder as on disk (encrypted if the space is)
//! _scrivistorie/schema/                the user's types and fields
//! _scrivistorie/portachiavi.json       the keyring (locked by its password), if there are encrypted spaces
//! <Space name>/                        the clear-text spaces in Markdown, to read (also on GitHub)
//! ```
//!
//! Exporting: every revision of the clear-text history not yet in the repository becomes a
//! commit (with the revision's author and time, and the Markdown of the document at that
//! moment); then a commit with the current state. It uses the `git` program installed on the
//! computer, with its credentials for pushing to the remote.
//!
//! Importing: from a folder or an address (it clones): the chosen spaces are restored as they
//! were, with the same id; the ones already here are replaced. Changes are not merged: to
//! work on several computers together there is the synchronization.
//!
//! Only in the app (not on a server).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use cs_core::{Actor, Core};
use cs_export::{ExportDoc, Options};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{ApiError, AppState};

/// The app's folder in the repository: the spaces as they are on disk, ready to be
/// re-imported. Made visible (the first version used `.scrivistorie`, hidden in file
/// managers: still read, and moved to the new name at the next export).
const META_DIR: &str = "_scrivistorie";
/// The hidden folder name used by the first archive version, still accepted on import.
const OLD_META_DIR: &str = ".scrivistorie";
/// The name of the repository file inside [`META_DIR`] (the list of spaces and their state).
const REPO_FILE: &str = "repository.json";
/// The settings (folder and remote), in the app's data directory.
const SETTINGS_FILE: &str = "git.json";

/// The routes for the git archive.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/git", get(stato))
        .route("/api/git/esporta", post(esporta))
        .route("/api/git/leggi", post(leggi))
        .route("/api/git/importa", post(importa))
}

/// Builds an unprocessable-entity API error with kind `git`.
fn invalid(m: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "git", m.into())
}

// --- git --------------------------------------------------------------------------------

/// Variables with which git asks this same program for credentials (`GIT_ASKPASS`).
const ASKPASS_ENV: &str = "SCRIVISTORIE_GIT_ASKPASS";
/// The username git's askpass request should answer with.
const USER_ENV: &str = "SCRIVISTORIE_GIT_UTENTE";
/// The token (or password) git's askpass request should answer with.
const TOKEN_ENV: &str = "SCRIVISTORIE_GIT_TOKEN";

/// Username and token (or password) for an HTTPS remote.
#[derive(Clone, Default)]
pub(crate) struct Credenziali {
    /// The username; defaults to `oauth2` when empty.
    utente: String,
    /// The access token (or password) sent to the remote.
    token: String,
}

/// If git launched this program to ask for credentials (`GIT_ASKPASS`), answers with the
/// username or token read from the variables the app passed to git and returns `true`: the
/// program should exit right away. Call it at the start of `main` of programs that contain
/// the app. This way the token never goes through the command line or a file.
pub fn askpass_main() -> bool {
    if std::env::var_os(ASKPASS_ENV).is_none() {
        return false;
    }
    let prompt = std::env::args().nth(1).unwrap_or_default();
    let answer = std::env::var(if asks_username(&prompt) { USER_ENV } else { TOKEN_ENV }).unwrap_or_default();
    println!("{answer}");
    true
}

/// Whether git's credential prompt asks for a username («Username for 'https://…': »): the
/// prompt starts with «Username…», anything else is answered with the token.
fn asks_username(prompt: &str) -> bool {
    prompt.trim_start().to_lowercase().starts_with("username")
}

/// The program git should call to ask for credentials: this same executable, or the one in
/// `SCRIVISTORIE_ASKPASS_BIN` for tests. `None` when the executable cannot be known.
fn askpass_program() -> Option<PathBuf> {
    std::env::var_os("SCRIVISTORIE_ASKPASS_BIN").map(PathBuf::from).or_else(|| std::env::current_exe().ok())
}

/// The `git` program, run in a fixed folder (the archive) with optional credentials.
struct Git {
    /// The working directory of every git command.
    dir: PathBuf,
    /// The credentials handed to git's askpass, when the remote needs them.
    creds: Option<Credenziali>,
}

impl Git {
    /// A git wrapper for commands run in `dir`, with optional credentials for HTTPS remotes.
    fn new(dir: impl Into<PathBuf>, creds: Option<Credenziali>) -> Git {
        Git { dir: dir.into(), creds }
    }

    /// A `git` command configured for this repository: terminal prompts disabled, batch-mode
    /// SSH, and the askpass program answering with [`Credenziali`] (only when a token is set).
    fn command(&self) -> Command {
        let mut c = Command::new("git");
        cs_core::ambiente::per_il_sistema(&mut c);
        c.current_dir(&self.dir)
            // Mai una domanda sul terminale (credenziali, frasi delle chiavi): meglio un errore.
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C");
        if std::env::var_os("GIT_SSH_COMMAND").is_none() {
            c.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
        }
        // Le credenziali scritte nel dialogo: git le chiede a questo programma.
        if let (Some(cr), Some(exe)) = (self.creds.as_ref().filter(|c| !c.token.is_empty()), askpass_program()) {
            c.env("GIT_ASKPASS", exe)
                .env(ASKPASS_ENV, "1")
                .env(USER_ENV, if cr.utente.is_empty() { "oauth2" } else { &cr.utente })
                .env(TOKEN_ENV, &cr.token);
        }
        c
    }

    /// Runs git with the given arguments and extra environment variables and returns its
    /// stdout. On failure (a non-zero exit) returns the trimmed stderr, or a translated error
    /// when git itself cannot be launched or reports nothing.
    fn run_env(&self, args: &[&str], env: &[(&str, &str)]) -> Result<String, String> {
        let out = self
            .command()
            .args(args)
            .envs(env.iter().copied())
            .output()
            .map_err(|e| cs_i18n::tr!("web-git-non-avvia-installato", e = e))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            let err = String::from_utf8_lossy(&out.stderr);
            let err = err.trim();
            Err(if err.is_empty() { cs_i18n::tr!("web-git-non-riuscito", v0 = args.first().unwrap_or(&"")) } else { err.to_owned() })
        }
    }

    /// Runs git with the given arguments and no extra environment (see [`Git::run_env`]).
    fn run(&self, args: &[&str]) -> Result<String, String> {
        self.run_env(args, &[])
    }
}

/// Turns a raw git error into a readable message: when it looks like the remote rejected the
/// credentials (or the SSH key), returns the translated explanation; anything else passes
/// through unchanged.
fn explain(err: &str) -> String {
    let e = err.to_lowercase();
    if e.contains("could not read username")
        || e.contains("authentication failed")
        || e.contains("terminal prompts disabled")
        || e.contains("invalid username or password")
        || e.contains("http basic: access denied")
        || e.contains("403")
    {
        cs_i18n::tr!("web-remoto-non-ha-accettato-credenziali", v0 = err.lines().last().unwrap_or(err).trim())
    } else if e.contains("permission denied (publickey") || e.contains("host key verification failed") {
        cs_i18n::tr!("web-chiave-ssh-non-stata-accettata", v0 = err.lines().last().unwrap_or(err).trim())
    } else {
        err.to_owned()
    }
}

/// The installed git version («x.y.z»), or `None` when git is not installed or fails to run.
fn git_version() -> Option<String> {
    let out = cs_core::ambiente::per_il_sistema(&mut Command::new("git")).arg("--version").output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().trim_start_matches("git version ").to_owned())
}

// --- impostazioni e stato ---------------------------------------------------------------

/// The git archive settings persisted in [`SETTINGS_FILE`]: folder, remote, remembered
/// credentials, and which spaces this computer has exported.
#[derive(Default, Serialize, Deserialize)]
struct Settings {
    /// The archive folder used for the last export.
    #[serde(default)]
    cartella: Option<PathBuf>,
    /// The remote the archive is pushed to.
    #[serde(default)]
    remoto: Option<String>,
    /// The time of the last export, as RFC 3339.
    #[serde(default)]
    ultima: Option<String>,
    /// The username for the remote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    utente: Option<String>,
    /// The token, only when the user chose to remember it (the file is readable only by the
    /// owner of the computer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    token: Option<String>,
    /// The spaces this computer has put into the archive: one that is no longer here was
    /// deleted and leaves the archive; the others belong to another computer and stay.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    esportati: Vec<Uuid>,
}

/// The path of the git settings file ([`SETTINGS_FILE`]) under the core's data directory.
fn settings_path(st: &AppState) -> PathBuf {
    st.core().data_dir().join(SETTINGS_FILE)
}

/// Reads the settings file, falling back to [`Settings::default`] when it is missing or
/// unreadable.
fn load_settings(st: &AppState) -> Settings {
    std::fs::read(settings_path(st)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Writes the settings file atomically and readable only by its owner from the start
/// ([`cs_crypto::write_secret`]: it may hold the remembered token); failures are logged.
fn save_settings(st: &AppState, s: &Settings) {
    if let Ok(b) = serde_json::to_vec_pretty(s) {
        if let Err(e) = cs_crypto::write_secret(&settings_path(st), &b) {
            tracing::warn!("impostazioni dell'archivio git non salvate: {e}");
        }
    }
}

/// The credentials of a request: those typed in the dialog, with an optional request to
/// remember them. A `ricorda: false` forgets the saved token.
#[derive(Deserialize, Default)]
struct CredBody {
    /// The username typed in the dialog; falls back to the remembered one.
    #[serde(default)]
    utente: Option<String>,
    /// The token typed in the dialog; falls back to the remembered one.
    #[serde(default)]
    token: Option<String>,
    /// Whether to save the token: `true` saves, `false` forgets, absent leaves it alone.
    #[serde(default)]
    ricorda: Option<bool>,
}

/// The credentials for a request: those typed in the dialog or, when no token is given, the
/// remembered ones. Returns `None` when no token is available at all.
fn credentials(st: &AppState, body: &CredBody) -> Option<Credenziali> {
    let saved = load_settings(st);
    let utente = body.utente.clone().map(|u| u.trim().to_owned()).filter(|u| !u.is_empty()).or(saved.utente).unwrap_or_default();
    let token = body.token.clone().map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()).or(saved.token)?;
    Some(Credenziali { utente, token })
}

/// Saves the typed username and, when requested, the token into the settings; `ricorda:
/// false` forgets the saved token.
fn remember_credentials(st: &AppState, body: &CredBody) {
    let mut s = load_settings(st);
    if let Some(u) = body.utente.as_ref().map(|u| u.trim()).filter(|u| !u.is_empty()) {
        s.utente = Some(u.to_owned());
    }
    match body.ricorda {
        Some(true) => {
            if let Some(t) = body.token.as_ref().map(|t| t.trim()).filter(|t| !t.is_empty()) {
                s.token = Some(t.to_owned());
            }
        }
        Some(false) => s.token = None,
        None => {}
    }
    save_settings(st, &s);
}

/// The status returned by `GET /api/git`.
#[derive(Serialize)]
struct Stato {
    /// The installed git version (`None`: git is not installed).
    git: Option<String>,
    /// The archive folder of the last export.
    cartella: Option<PathBuf>,
    /// The configured remote.
    remoto: Option<String>,
    /// The last export time (RFC 3339).
    ultima: Option<String>,
    /// The remembered username.
    utente: Option<String>,
    /// Whether a token is remembered (the token itself is never sent back).
    token_salvato: bool,
}

/// `GET /api/git`: returns the installed git version, the saved settings and whether a token
/// is remembered ([`Stato`]).
async fn stato(State(st): State<AppState>) -> Result<Json<Stato>, ApiError> {
    let s = load_settings(&st);
    let git = cs_i18n::spawn_blocking(git_version).await.ok().flatten();
    Ok(Json(Stato { git, cartella: s.cartella, remoto: s.remoto, ultima: s.ultima, utente: s.utente, token_salvato: s.token.is_some() }))
}

// --- il file del repository -------------------------------------------------------------

/// The `repository.json` file of an archive: the format, the export time and the list of
/// spaces with their state ([`RepoSpace`]).
#[derive(Default, Clone, Serialize, Deserialize)]
pub(crate) struct RepoFile {
    /// The file format version.
    formato: u32,
    /// When the archive was exported, as RFC 3339.
    #[serde(default)]
    esportato: String,
    /// The spaces in the archive.
    #[serde(default)]
    spazi: Vec<RepoSpace>,
}

/// A space in an archive as recorded in the repository file.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct RepoSpace {
    /// The space's id.
    id: Uuid,
    /// The space's name (empty for encrypted spaces, whose name stays sealed).
    nome: String,
    /// Whether the space is encrypted on disk.
    cifrato: bool,
    /// The Markdown folder (for clear-text spaces).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cartella: Option<String>,
    /// The time of the last history revision already committed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cronologia_fino_a: Option<String>,
    /// How many objects the space holds.
    #[serde(default)]
    oggetti: usize,
}

/// The app's folder in an archive: the current [`META_DIR`], or the hidden old one when the
/// archive is from the first version (detected by which folder holds `repository.json`).
fn meta_dir(dir: &Path) -> PathBuf {
    let new = dir.join(META_DIR);
    if !new.join(REPO_FILE).exists() && dir.join(OLD_META_DIR).join(REPO_FILE).exists() {
        dir.join(OLD_META_DIR)
    } else {
        new
    }
}

/// Reads and parses the archive's repository file, `None` when it is missing or unparsable.
fn read_repo_file(dir: &Path) -> Option<RepoFile> {
    std::fs::read(meta_dir(dir).join(REPO_FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok())
}

// --- nomi dei file ----------------------------------------------------------------------

/// A safe file name from a title: characters that file systems reject are replaced with
/// spaces, whitespace is collapsed, at most 80 characters long, never empty and never just
/// dots (the «senza titolo» fallback is substituted then).
pub(crate) fn file_name(title: &str) -> String {
    let mut s: String = title
        .chars()
        .map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    s = s.trim_matches(|c: char| c == '.' || c == ' ').chars().take(80).collect::<String>().trim_end().to_owned();
    if s.is_empty() {
        cs_i18n::tr!("web-senza-titolo")
    } else {
        s
    }
}

/// The Markdown path of every object of a space (relative to the space folder), in tree order:
/// `01 Titolo.md` at the first level, children in the `01 Titolo/` subfolder with their own
/// counters. Errors when the tree or an object cannot be read.
fn markdown_paths(core: &Core, actor: &Actor, space: Uuid) -> cs_core::Result<Vec<(Uuid, PathBuf, cs_model::Object)>> {
    let mut out = Vec::new();
    let roots = core.tree(actor, space, None)?;
    let width = roots.len().to_string().len().max(2);
    for (i, root) in roots.iter().enumerate() {
        let objects = core.collect(actor, space, root.info.id, true)?;
        // Pila delle cartelle per profondità, e contatori dei figli.
        let mut dirs: Vec<PathBuf> = Vec::new();
        let mut counters: Vec<usize> = Vec::new();
        let mut child_counts: HashMap<Uuid, usize> = HashMap::new();
        for (_, o) in &objects {
            child_counts.insert(o.id, o.rel.get(cs_model::REL_CHILDREN).map_or(0, |v| v.len()));
        }
        let mut parents: Vec<Uuid> = Vec::new();
        for (depth, o) in objects {
            dirs.truncate(depth);
            counters.truncate(depth + 1);
            parents.truncate(depth);
            let n = if depth == 0 {
                i + 1
            } else {
                if counters.len() <= depth {
                    counters.resize(depth + 1, 0);
                }
                counters[depth] += 1;
                counters[depth]
            };
            let w = if depth == 0 { width } else { child_counts.get(&parents[depth - 1]).copied().unwrap_or(1).to_string().len().max(2) };
            let stem = format!("{n:0w$} {}", file_name(&o.title()));
            let base: PathBuf = dirs.last().cloned().unwrap_or_default();
            let path = base.join(format!("{stem}.md"));
            dirs.push(base.join(&stem));
            parents.push(o.id);
            counters.push(0);
            out.push((o.id, path, o));
        }
    }
    Ok(out)
}

/// The Markdown of an object, with its fields in a YAML header. Images are rewritten to
/// point at the archive copies in `_scrivistorie/spazi/<id>/media/`, as relative paths from
/// the file's own folder (hence `rel_path`); `space_dir` is the name of the space's folder
/// in the archive (its id).
fn markdown_of(core: &Core, actor: &Actor, space: Uuid, o: cs_model::Object, rel_path: &Path, space_dir: &str) -> String {
    let schema = core.schema_for(space);
    // Il file nello spazio di ogni immagine, riconosciuta dai byte.
    let mut origin: HashMap<Vec<u8>, String> = HashMap::new();
    let doc = ExportDoc::with_schema(vec![(0, o)], &schema, |src| {
        let (kind, bytes) = core.read_media_src(actor, space, src)?;
        origin.insert(bytes.clone(), src.rsplit('/').next().unwrap_or(src).to_owned());
        Some(cs_export::ImageData { ext: kind.extension().to_owned(), bytes, width: None, height: None })
    });
    let md = cs_export::to_markdown(&doc, &Options { metadata: true, toc: false, ..Options::default() });
    // `images/<nome>` → il file nello spazio copiato.
    let up = "../".repeat(rel_path.components().count());
    let mut out = md;
    for (path, pic) in &doc.images {
        if let Some(file) = origin.get(&pic.data.bytes) {
            out = out.replace(&format!("]({path})"), &format!("]({up}{META_DIR}/spazi/{space_dir}/media/{file})"));
        }
    }
    out
}

// --- esportazione -----------------------------------------------------------------------

/// The body of `POST /api/git/esporta`.
#[derive(Deserialize)]
struct EsportaBody {
    /// The absolute folder of the archive.
    cartella: PathBuf,
    /// The remote to push to.
    #[serde(default)]
    remoto: Option<String>,
    /// Whether to push to the remote after the commits.
    #[serde(default)]
    invia: bool,
    /// The credentials of the request.
    #[serde(flatten)]
    cred: CredBody,
}

/// The outcome of an export, returned to the client and used to update the settings.
#[derive(Serialize, Default)]
pub(crate) struct Esito {
    /// The archive folder.
    cartella: PathBuf,
    /// New commits: the history revisions, plus the commit of the current state.
    commit: usize,
    /// How many history revisions became commits.
    revisioni: usize,
    /// The spaces in the archive after the export.
    spazi: Vec<RepoSpace>,
    /// Whether the archive was pushed to the remote.
    inviato: bool,
    /// The remote had commits missing here: they were merged into the history.
    unito: bool,
    /// Warnings (for example a missing keyring for encrypted spaces).
    avvisi: Vec<String>,
}

/// `POST /api/git/esporta`: validates the request (absolute folder, remote required when
/// pushing), exports the spaces into the archive on a blocking task ([`export_repo`]) and
/// updates the remembered settings. Returns the [`Esito`].
async fn esporta(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Json(body): Json<EsportaBody>,
) -> Result<Json<Esito>, ApiError> {
    if !body.cartella.is_absolute() {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-scrivi-percorso-completo-cartella")));
    }
    let remoto = body.remoto.map(|r| r.trim().to_owned()).filter(|r| !r.is_empty());
    if body.invia && remoto.is_none() {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-inviare-serve-indirizzo-repository-remoto")));
    }
    let st2 = st.clone();
    let dir = body.cartella.clone();
    let rem = remoto.clone();
    let creds = credentials(&st, &body.cred);
    remember_credentials(&st, &body.cred);
    let esito = cs_i18n::spawn_blocking(move || export_repo(&st2, &actor, &dir, rem.as_deref(), body.invia, creds))
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
        .map_err(invalid)?;
    let mut s = load_settings(&st);
    // Gli spazi di questo computer messi nell'archivio (vedi `Settings::esportati`).
    let here: HashSet<Uuid> = st.core().list_spaces(&Actor::local()).map(|v| v.into_iter().map(|m| m.id).collect()).unwrap_or_default();
    for sp in esito.spazi.iter().filter(|sp| here.contains(&sp.id)) {
        if !s.esportati.contains(&sp.id) {
            s.esportati.push(sp.id);
        }
    }
    s.cartella = Some(body.cartella);
    s.remoto = remoto;
    s.ultima = Some(cs_core::now_rfc3339());
    save_settings(&st, &s);
    tracing::info!(cartella = %esito.cartella.display(), commit = esito.commit, "archivio git esportato");
    Ok(Json(esito))
}

/// Who wrote a revision, for git: the names of the people in `by` that are not the local user
/// (joined with `, `); `None` when everyone is the local user, so git's own configuration (or
/// the «Scrivistorie» fallback) applies.
fn author_name(st: &AppState, by: &[Uuid]) -> Option<String> {
    let names: Vec<String> = by
        .iter()
        .filter(|b| !crate::persone::sono_io(st, **b))
        .filter_map(|b| crate::persone::nome(st, *b))
        .collect();
    (!names.is_empty()).then(|| names.join(", "))
}

/// The core export run off the request: commits the pending history revisions, rewrites the
/// current state (spaces, schema, keyring) into the archive, and optionally pushes to the
/// remote, merging when the remote has commits missing here.
///
/// Errors when git is not installed, the folder already contains foreign files, the Markdown
/// cannot be written, or a remote operation fails. Only used in the app.
pub(crate) fn export_repo(st: &AppState, actor: &Actor, dir: &Path, remoto: Option<&str>, invia: bool, creds: Option<Credenziali>) -> Result<Esito, String> {
    let core = st.core();
    git_version().ok_or(cs_i18n::tr!("web-serve-git-installato-sul-computer"))?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let git = Git::new(dir, creds.clone());
    let is_repo = dir.join(".git").exists();
    let previous = read_repo_file(dir);
    // Una cartella con altro dentro (non un nostro archivio) non si tocca.
    let has_other = std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten().any(|e| e.file_name() != ".git");
    if has_other && previous.is_none() {
        return Err(cs_i18n::tr!("web-cartella-contiene-gia-altri-file", v0 = dir.display()));
    }
    if !is_repo {
        git.run(&["init", "-q"])?;
        let _ = git.run(&["symbolic-ref", "HEAD", "refs/heads/main"]);
    }
    // Chi firma i commit dello stato attuale: la configurazione di git, o un nome di ripiego.
    let configured = git.run(&["config", "user.name"]).map(|s| !s.trim().is_empty()).unwrap_or(false);
    let fallback: Vec<(&str, &str)> = if configured {
        Vec::new()
    } else {
        vec![
            ("GIT_AUTHOR_NAME", "Scrivistorie"),
            ("GIT_AUTHOR_EMAIL", "scrivistorie@localhost"),
            ("GIT_COMMITTER_NAME", "Scrivistorie"),
            ("GIT_COMMITTER_EMAIL", "scrivistorie@localhost"),
        ]
    };
    let marks: HashMap<Uuid, String> = previous
        .as_ref()
        .map(|p| p.spazi.iter().filter_map(|s| s.cronologia_fino_a.clone().map(|m| (s.id, m))).collect())
        .unwrap_or_default();

    let spaces: Vec<cs_store::SpaceMeta> = core
        .list_spaces(actor)
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|s| s.kind == cs_store::SpaceKind::Normal)
        // Gli spazi ricevuti senza il permesso di esportare restano fuori dall'archivio.
        .filter(|s| core.can_export(s.id))
        .collect();
    let mut esito = Esito { cartella: dir.to_path_buf(), ..Default::default() };

    // Le cartelle in Markdown: nomi unici tra gli spazi.
    // Gli spazi dell'archivio che qui non ci sono e che questo computer non ha mai esportato:
    // vengono da un altro computer (unendo il remoto) e restano come sono.
    let local_ids: HashSet<Uuid> = spaces.iter().map(|s| s.id).collect();
    let mine: HashSet<Uuid> = load_settings(st).esportati.into_iter().collect();
    let carried: Vec<RepoSpace> = previous
        .as_ref()
        .map(|p| p.spazi.iter().filter(|s| !local_ids.contains(&s.id) && !mine.contains(&s.id)).cloned().collect())
        .unwrap_or_default();
    let carried_ids: HashSet<Uuid> = carried.iter().map(|s| s.id).collect();
    let mut used: HashSet<String> = [META_DIR.to_owned(), OLD_META_DIR.to_owned(), ".git".to_owned()].into();
    used.extend(carried.iter().filter_map(|s| s.cartella.as_ref().map(|c| c.to_lowercase())));
    let mut folders: HashMap<Uuid, String> = HashMap::new();
    for s in &spaces {
        if core.is_encrypted_space(s.id) {
            continue;
        }
        let base = file_name(&s.name);
        let mut name = base.clone();
        let mut n = 2;
        while !used.insert(name.to_lowercase()) {
            name = format!("{base} ({n})");
            n += 1;
        }
        folders.insert(s.id, name);
    }

    // 1. La cronologia non ancora nel repository, un commit per revisione.
    let mut pending: Vec<(cs_core::RevisionInfo, Uuid, Uuid, String)> = Vec::new(); // (revisione, spazio, oggetto, percorso)
    let mut paths_by_space: HashMap<Uuid, Vec<(Uuid, PathBuf, cs_model::Object)>> = HashMap::new();
    let mut last_rev: HashMap<Uuid, String> = HashMap::new();
    for s in &spaces {
        let Some(folder) = folders.get(&s.id) else { continue };
        let paths = markdown_paths(&core, actor, s.id).map_err(|e| e.to_string())?;
        for (id, path, o) in &paths {
            if o.body.is_none() {
                continue;
            }
            let Ok(revs) = core.history(actor, s.id, *id) else { continue };
            for r in revs {
                if marks.get(&s.id).is_some_and(|m| r.at.as_str() <= m.as_str()) {
                    continue;
                }
                let e = last_rev.entry(s.id).or_default();
                if r.at > *e {
                    *e = r.at.clone();
                }
                pending.push((r, s.id, *id, format!("{folder}/{}", path.to_string_lossy())));
            }
        }
        paths_by_space.insert(s.id, paths);
    }
    pending.sort_by(|a, b| a.0.at.cmp(&b.0.at));
    for (r, space, id, path) in &pending {
        let (at, by) = (&r.at, &r.by);
        let Ok((_, o)) = core.revision(actor, *space, *id, r.rev) else { continue };
        let rel = Path::new(path);
        let title = o.title();
        let md = markdown_of(&core, actor, *space, o, rel.parent().unwrap_or(Path::new("")), &space.to_string());
        let full = dir.join(rel);
        if let Some(p) = full.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        std::fs::write(&full, md).map_err(|e| e.to_string())?;
        git.run(&["add", "--", path])?;
        // Niente da registrare (la revisione non cambia il Markdown): si passa oltre.
        if git.run(&["diff", "--cached", "--quiet"]).is_ok() {
            continue;
        }
        let name = author_name(st, by);
        let mut env: Vec<(&str, &str)> = vec![("GIT_AUTHOR_DATE", at.as_str())];
        let fb = fallback.clone();
        if let Some(n) = name.as_deref() {
            env.push(("GIT_AUTHOR_NAME", n));
            env.push(("GIT_AUTHOR_EMAIL", ""));
        } else {
            env.extend(fb.iter().filter(|(k, _)| k.starts_with("GIT_AUTHOR")).copied());
        }
        env.extend(fb.iter().filter(|(k, _)| k.starts_with("GIT_COMMITTER")).copied());
        let msg = format!("{}: {}", if title.is_empty() { cs_i18n::tr!("web-senza-titolo") } else { title.clone() }, revision_label(r));
        git.run_env(&["commit", "-q", "-m", &msg], &env)?;
        esito.commit += 1;
        esito.revisioni += 1;
    }

    // 2. Lo stato attuale: si riscrive tutto ciò che è dell'app.
    let meta = dir.join(META_DIR);
    // Un archivio della prima versione: la cartella nascosta lascia il posto a quella visibile
    // (con dentro gli spazi di un altro computer, che si spostano).
    let old_meta = dir.join(OLD_META_DIR);
    if old_meta.exists() {
        for id in &carried_ids {
            let from = old_meta.join("spazi").join(id.to_string());
            if from.exists() {
                let _ = std::fs::create_dir_all(meta.join("spazi"));
                let _ = std::fs::rename(&from, meta.join("spazi").join(id.to_string()));
            }
        }
        let _ = std::fs::remove_dir_all(&old_meta);
    }
    // Si riscrivono gli spazi di questo computer; quelli di un altro restano.
    if let Ok(entries) = std::fs::read_dir(meta.join("spazi")) {
        for e in entries.flatten() {
            let keep = e.file_name().to_str().and_then(|n| n.parse::<Uuid>().ok()).is_some_and(|id| carried_ids.contains(&id));
            if !keep {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    let _ = std::fs::remove_dir_all(meta.join("schema"));
    if let Some(p) = &previous {
        for s in p.spazi.iter().filter(|s| !carried_ids.contains(&s.id)) {
            if let Some(f) = s.cartella.as_deref().filter(|f| !f.is_empty() && !f.contains("..") && !f.starts_with('.') && !f.starts_with('_')) {
                let _ = std::fs::remove_dir_all(dir.join(f));
            }
        }
    }
    std::fs::create_dir_all(meta.join("spazi")).map_err(|e| e.to_string())?;
    let mut repo = RepoFile { formato: 1, esportato: cs_core::now_rfc3339(), spazi: Vec::new() };
    for s in &spaces {
        let src = core.space_dir_for_archive(actor, s.id).map_err(|e| e.to_string())?;
        cs_core::archivio::copy_dir(&src, &meta.join("spazi").join(s.id.to_string())).map_err(|e| cs_i18n::tr!("web-copia", v0 = s.name, e = e))?;
        let cifrato = core.is_encrypted_space(s.id);
        let mut entry = RepoSpace {
            id: s.id,
            // Il nome di uno spazio cifrato è cifrato anche sul disco: in chiaro non va.
            nome: if cifrato { String::new() } else { s.name.clone() },
            cifrato,
            cartella: folders.get(&s.id).cloned(),
            cronologia_fino_a: last_rev.get(&s.id).cloned().or_else(|| marks.get(&s.id).cloned()),
            oggetti: 0,
        };
        if let (Some(folder), Some(paths)) = (folders.get(&s.id), paths_by_space.remove(&s.id)) {
            entry.oggetti = paths.len();
            for (_, path, o) in paths {
                let rel = Path::new(folder).join(&path);
                let md = markdown_of(&core, actor, s.id, o, rel.parent().unwrap_or(Path::new("")), &s.id.to_string());
                if let Some(p) = dir.join(&rel).parent() {
                    std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
                }
                std::fs::write(dir.join(&rel), md).map_err(|e| e.to_string())?;
            }
        } else {
            entry.oggetti = core.object_ids_on_disk(s.id).map(|v| v.len()).unwrap_or(0);
        }
        repo.spazi.push(entry);
    }
    repo.spazi.extend(carried);
    // Lo schema dell'utente: i suoi tipi e campi.
    let schema_src = core.data_dir().join("schema").join("users").join(actor.user.to_string());
    if schema_src.exists() {
        cs_core::archivio::copy_dir(&schema_src, &meta.join("schema")).map_err(|e| e.to_string())?;
    }
    // Il portachiavi, se ci sono spazi cifrati: è chiuso dalla sua password.
    let _ = std::fs::remove_file(meta.join(cs_crypto::KEYRING_FILE));
    if repo.spazi.iter().any(|s| s.cifrato) {
        match st.crypto.keyring() {
            Some(kr) => kr.save(&meta.join(cs_crypto::KEYRING_FILE)).map_err(|e| e.to_string())?,
            None => esito.avvisi.push(cs_i18n::tr!("web-ci-sono-spazi-cifrati-ma")),
        }
    }
    // L'ora dell'esportazione cambia solo se cambia qualcos'altro: niente commit vuoti.
    if let Some(p) = &previous {
        let same = serde_json::to_value(RepoFile { esportato: String::new(), ..p.clone() }).ok()
            == serde_json::to_value(RepoFile { esportato: String::new(), ..repo.clone() }).ok();
        if same {
            repo.esportato = p.esportato.clone();
        }
    }
    std::fs::write(meta.join(REPO_FILE), serde_json::to_vec_pretty(&repo).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("LEGGIMI.md"), leggimi(&repo)).map_err(|e| e.to_string())?;
    git.run(&["add", "-A"])?;
    if git.run(&["diff", "--cached", "--quiet"]).is_err() {
        let msg = cs_i18n::tr!("web-esportazione-scrivistorie", v0 = repo.spazi.len());
        git.run_env(&["commit", "-q", "-m", &msg], &fallback)?;
        esito.commit += 1;
    }
    esito.spazi = repo.spazi;

    // 3. Il remoto.
    if let Some(url) = remoto {
        let has_origin = git.run(&["remote"]).map(|r| r.lines().any(|l| l.trim() == "origin")).unwrap_or(false);
        if has_origin {
            git.run(&["remote", "set-url", "origin", url])?;
        } else {
            git.run(&["remote", "add", "origin", url])?;
        }
        if invia {
            let branch = git.run(&["rev-parse", "--abbrev-ref", "HEAD"])?.trim().to_owned();
            let fail = |e: String| cs_i18n::tr!("web-commit-sono-pronti-ma-invio", v0 = explain(&e));
            // Il remoto ha commit che qui non ci sono (il README creato da GitLab o GitHub,
            // un'esportazione da un altro computer): prima si uniscono.
            git.run(&["fetch", "-q", "origin"]).map_err(fail)?;
            let remote_ref = format!("origin/{branch}");
            let has_remote = git.run(&["rev-parse", "--verify", "-q", &remote_ref]).is_ok();
            if has_remote && git.run(&["merge-base", "--is-ancestor", &remote_ref, "HEAD"]).is_err() {
                merge_remote(&git, dir, &remote_ref, &fallback)?;
                esito.commit += 1;
                esito.unito = true;
                esito.avvisi.push(cs_i18n::tr!("web-remoto-aveva-commit-qui-non"));
                esito.spazi = read_repo_file(dir).map(|r| r.spazi).unwrap_or(esito.spazi);
            }
            git.run(&["push", "-q", "-u", "origin", &branch]).map_err(fail)?;
            esito.inviato = true;
        }
    }
    Ok(esito)
}

/// Merges the remote branch into the local history: where both sides changed the same
/// lines, the local version wins (`-X ours`); a file removed on one side and changed on the
/// other stays as it is here. Afterwards the repository file also includes the remote's spaces that
/// are not here, and old-archive space folders are moved to the new name.
fn merge_remote(git: &Git, dir: &Path, remote_ref: &str, fallback: &[(&str, &str)]) -> Result<(), String> {
    let theirs: Option<RepoFile> = [META_DIR, OLD_META_DIR]
        .iter()
        .find_map(|m| git.run(&["show", &format!("{remote_ref}:{m}/{REPO_FILE}")]).ok())
        .and_then(|t| serde_json::from_str(&t).ok());
    let msg = cs_i18n::tr!("web-unione-remoto");
    let merged = git.run_env(&["merge", "-q", "--no-edit", "-X", "ours", "--allow-unrelated-histories", "-m", &msg, remote_ref], fallback);
    if merged.is_err() {
        // Restano i conflitti che `-X ours` non risolve.
        let unmerged = git.run(&["diff", "--name-only", "--diff-filter=U"]).unwrap_or_default();
        if unmerged.trim().is_empty() {
            let _ = git.run(&["merge", "--abort"]);
            return Err(cs_i18n::tr!("web-unione-remoto-non-riuscita", v0 = merged.err().unwrap_or_default()));
        }
        for path in unmerged.lines().map(str::trim).filter(|p| !p.is_empty()) {
            if git.run(&["checkout", "--ours", "--", path]).is_ok() {
                git.run(&["add", "--", path])?;
            } else {
                git.run(&["rm", "-q", "--cached", "--", path])?;
                let _ = std::fs::remove_file(dir.join(path));
            }
        }
        git.run_env(&["commit", "-q", "--no-edit", "-m", &msg], fallback)?;
    }
    // L'elenco: gli spazi di qui, più quelli del remoto che qui mancano.
    if let (Some(mut ours), Some(theirs)) = (read_repo_file(dir), theirs) {
        let known: HashSet<Uuid> = ours.spazi.iter().map(|s| s.id).collect();
        let extra: Vec<RepoSpace> = theirs.spazi.into_iter().filter(|s| !known.contains(&s.id)).collect();
        if !extra.is_empty() {
            ours.spazi.extend(extra);
            std::fs::write(dir.join(META_DIR).join(REPO_FILE), serde_json::to_vec_pretty(&ours).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            std::fs::write(dir.join("LEGGIMI.md"), leggimi(&ours)).map_err(|e| e.to_string())?;
        }
        // Un archivio vecchio del remoto: le sue cartelle degli spazi vanno con le altre.
        let old = dir.join(OLD_META_DIR);
        if old.exists() {
            for s in &ours.spazi {
                let from = old.join("spazi").join(s.id.to_string());
                let to = dir.join(META_DIR).join("spazi").join(s.id.to_string());
                if from.exists() && !to.exists() {
                    let _ = std::fs::rename(&from, &to);
                }
            }
            let _ = std::fs::remove_dir_all(&old);
        }
        git.run(&["add", "-A"])?;
        if git.run(&["diff", "--cached", "--quiet"]).is_err() {
            git.run_env(&["commit", "-q", "-m", &cs_i18n::tr!("web-elenco-degli-spazi-dopo-unione")], fallback)?;
        }
    }
    Ok(())
}

/// The commit message of a revision: the version name, or a label for its kind (start,
/// external change, restore, or daily work with the word count).
fn revision_label(r: &cs_core::RevisionInfo) -> String {
    match (&r.name, r.kind) {
        (Some(n), _) => cs_i18n::tr!("web-git-versione", nome = n),
        (None, cs_store::RevisionKind::Start) => cs_i18n::tr!("web-git-inizio"),
        (None, cs_store::RevisionKind::External) => cs_i18n::tr!("web-modifica-esterna"),
        (None, cs_store::RevisionKind::Restore) => cs_i18n::tr!("web-prima-ripristino"),
        (None, cs_store::RevisionKind::Daily) => cs_i18n::tr!("web-lavoro-giorno-parole", v0 = r.words),
        (None, _) => cs_i18n::tr!("web-git-parole", n = r.words),
    }
}

/// The README of an archive: a translated intro plus the list of spaces (with their Markdown
/// folders and element counts, or a note for encrypted spaces).
fn leggimi(repo: &RepoFile) -> String {
    let mut s = cs_i18n::tr!("web-archivio-scrivistorie-questo-repository-stato");
    for sp in &repo.spazi {
        match (&sp.cartella, sp.cifrato) {
            (Some(f), _) => s.push_str(&format!("- [{}](<{f}/>), {}\n", sp.nome, cs_i18n::tr!("web-git-elementi", n = sp.oggetti))),
            (None, true) => s.push_str(&cs_i18n::tr!("web-cifrato-elementi", v0 = if sp.nome.is_empty() { cs_i18n::tr!("web-uno-spazio") } else { sp.nome.clone() }, v1 = sp.oggetti)),
            (None, false) => s.push_str(&format!("- {}\n", sp.nome)),
        }
    }
    s
}

// --- importazione -----------------------------------------------------------------------

/// The body of `POST /api/git/leggi`.
#[derive(Deserialize)]
struct LeggiBody {
    /// A folder on the computer, or the address of a repository to clone.
    origine: String,
    /// The credentials of the request (used when cloning).
    #[serde(flatten)]
    cred: CredBody,
}

/// A space of an archive as listed by `POST /api/git/leggi`.
#[derive(Serialize)]
struct SpazioNelRepo {
    /// The space's id.
    id: Uuid,
    /// The space's name.
    nome: String,
    /// Whether the space is encrypted.
    cifrato: bool,
    /// How many objects it holds.
    oggetti: usize,
    /// Whether the space already exists on this computer (importing it replaces it).
    esiste: bool,
    /// The space's name here, when it exists.
    nome_qui: Option<String>,
}

/// The outcome of `POST /api/git/leggi`, ready for the import step.
#[derive(Serialize)]
struct Letto {
    /// The folder to import from (the clone, for an address).
    cartella: PathBuf,
    /// When the archive was exported.
    esportato: String,
    /// The spaces in the archive, with which ones already exist here.
    spazi: Vec<SpazioNelRepo>,
}

/// Whether a string looks like a URL (has a scheme, or `user@host:path` as SSH addresses do)
/// rather than a local path.
fn is_url(s: &str) -> bool {
    s.contains("://") || (s.contains('@') && s.contains(':') && !s.starts_with('/'))
}

/// `POST /api/git/leggi`: reads an archive — a local folder or one cloned from a URL, picking
/// the right branch when the default one is not the archive's — and lists the spaces in it
/// with which ones already exist. Refused when the source is not a Scrivistorie archive.
async fn leggi(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Json(body): Json<LeggiBody>,
) -> Result<Json<Letto>, ApiError> {
    let origine = body.origine.trim().to_owned();
    if origine.is_empty() {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-scegli-cartella-scrivi-indirizzo-repository")));
    }
    let st2 = st.clone();
    let creds = credentials(&st, &body.cred);
    remember_credentials(&st, &body.cred);
    let out = cs_i18n::spawn_blocking(move || -> Result<Letto, String> {
        let core = st2.core();
        let dir = if is_url(&origine) {
            git_version().ok_or(cs_i18n::tr!("web-serve-git-installato-sul-computer"))?;
            // I cloni delle letture di prima non servono più.
            if let Ok(entries) = std::fs::read_dir(core.data_dir().join("tmp")) {
                for e in entries.flatten() {
                    if e.file_name().to_string_lossy().starts_with("git-") {
                        let _ = std::fs::remove_dir_all(e.path());
                    }
                }
            }
            let tmp = core.data_dir().join("tmp").join(format!("git-{}", Uuid::now_v7()));
            std::fs::create_dir_all(tmp.parent().unwrap_or(&tmp)).map_err(|e| e.to_string())?;
            let git = Git::new(tmp.parent().unwrap_or(&tmp), creds.clone());
            git.run(&["clone", "-q", "--", &origine, &tmp.to_string_lossy()]).map_err(|e| cs_i18n::tr!("web-repository-non-clona", v0 = explain(&e)))?;
            // Un remoto il cui ramo principale non è quello dell'archivio: si prende `main`, o
            // il primo ramo che c'è.
            if read_repo_file(&tmp).is_none() {
                let g = Git::new(&tmp, None);
                let branches = g.run(&["branch", "-r", "--format=%(refname:short)"]).unwrap_or_default();
                let pick = branches.lines().map(str::trim).find(|b| *b == "origin/main").or_else(|| branches.lines().map(str::trim).find(|b| !b.ends_with("/HEAD") && !b.is_empty()));
                if let Some(b) = pick {
                    let local = b.trim_start_matches("origin/");
                    let _ = g.run(&["checkout", "-q", "-B", local, b]);
                }
            }
            tmp
        } else {
            PathBuf::from(&origine)
        };
        let repo = read_repo_file(&dir).ok_or_else(|| cs_i18n::tr!("web-non-archivio-scrivistorie-manca", v0 = dir.display(), META_DIR = META_DIR, REPO_FILE = REPO_FILE))?;
        let here: BTreeMap<Uuid, String> = core.list_spaces(&actor).map_err(|e| e.to_string())?.into_iter().map(|s| (s.id, s.name)).collect();
        Ok(Letto {
            cartella: dir,
            esportato: repo.esportato,
            spazi: repo
                .spazi
                .into_iter()
                .map(|s| SpazioNelRepo { esiste: here.contains_key(&s.id), nome_qui: here.get(&s.id).cloned(), id: s.id, nome: s.nome, cifrato: s.cifrato, oggetti: s.oggetti })
                .collect(),
        })
    })
    .await
    .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
    .map_err(invalid)?;
    Ok(Json(out))
}

/// The body of `POST /api/git/importa`.
#[derive(Deserialize)]
struct ImportaBody {
    /// The archive folder (as returned by `leggi`).
    cartella: PathBuf,
    /// The ids of the spaces to import.
    spazi: Vec<Uuid>,
}

/// The outcome of an import, returned to the client.
#[derive(Serialize, Default)]
struct Importato {
    /// The ids of the imported spaces.
    spazi: Vec<Uuid>,
    /// How many of them already existed and were replaced.
    sostituiti: usize,
    /// How many user types or fields were new and got installed.
    tipi: usize,
    /// Whether the archive's keyring was installed.
    portachiavi: bool,
    /// Warnings (for example a different keyring already installed).
    avvisi: Vec<String>,
}

/// `POST /api/git/importa`: installs the archive's missing user types and keyring (when
/// needed) and restores each chosen space, replacing the ones that already exist; encrypted
/// spaces are unlocked right away when the keyring is open. Returns the [`Importato`].
async fn importa(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Json(body): Json<ImportaBody>,
) -> Result<Json<Importato>, ApiError> {
    if body.spazi.is_empty() {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-scegli-almeno-spazio")));
    }
    let st2 = st.clone();
    let out = cs_i18n::spawn_blocking(move || -> Result<Importato, String> {
        let core = st2.core();
        let dir = body.cartella;
        let repo = read_repo_file(&dir).ok_or(cs_i18n::tr!("web-non-archivio-scrivistorie"))?;
        let meta = meta_dir(&dir);
        let mut out = Importato::default();
        // I tipi e i campi dell'utente che qui mancano.
        let schema_dst = core.data_dir().join("schema").join("users").join(actor.user.to_string());
        if let Ok(entries) = walk_files(&meta.join("schema")) {
            for rel in entries {
                let dst = schema_dst.join(&rel);
                if !dst.exists() {
                    if let Some(p) = dst.parent() {
                        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
                    }
                    std::fs::copy(meta.join("schema").join(&rel), &dst).map_err(|e| e.to_string())?;
                    out.tipi += 1;
                }
            }
            if out.tipi > 0 {
                core.reload_schema();
            }
        }
        // Il portachiavi: se qui non c'è, si usa quello dell'archivio.
        let wants_keys = repo.spazi.iter().any(|s| s.cifrato && body.spazi.contains(&s.id));
        if wants_keys {
            match (cs_crypto::Keyring::load(&meta.join(cs_crypto::KEYRING_FILE)), st2.crypto.keyring()) {
                (Ok(Some(kr)), None) => {
                    st2.crypto.install_keyring(kr).map_err(|e| e.message)?;
                    out.portachiavi = true;
                }
                (Ok(Some(kr)), Some(mine)) if kr.id != mine.id => out.avvisi.push(
                    cs_i18n::tr!("web-spazi-cifrati-dell-archivio-sono"),
                ),
                _ => {}
            }
        }
        let here: HashSet<Uuid> = core.list_spaces(&actor).map_err(|e| e.to_string())?.into_iter().map(|s| s.id).collect();
        for id in body.spazi {
            if !repo.spazi.iter().any(|s| s.id == id) {
                return Err(cs_i18n::tr!("web-spazio-non-nell-archivio", id = id));
            }
            let src = meta.join("spazi").join(id.to_string());
            core.import_space_dir(&actor, &src).map_err(|e| e.to_string())?;
            if here.contains(&id) {
                out.sostituiti += 1;
            }
            out.spazi.push(id);
        }
        // Uno spazio cifrato importato si apre subito se il portachiavi è aperto.
        if let Some((mk, kid)) = st2.crypto.master() {
            for id in &out.spazi {
                if core.is_encrypted_space(*id) && !core.is_space_unlocked(*id) {
                    let _ = core.unlock_space(&actor, *id, &mk, kid);
                }
            }
        }
        Ok(out)
    })
    .await
    .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
    .map_err(invalid)?;
    tracing::info!(spazi = out.spazi.len(), sostituiti = out.sostituiti, "archivio git importato");
    Ok(Json(out))
}

/// The files of a directory, each with its path relative to `dir`; errors when a directory
/// cannot be read.
fn walk_files(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    /// Recursively collects the files under `base/rel` into `out`, descending into
    /// subdirectories.
    fn go(base: &Path, rel: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
        for e in std::fs::read_dir(base.join(rel))? {
            let e = e?;
            let r = rel.join(e.file_name());
            if e.file_type()?.is_dir() {
                go(base, &r, out)?;
            } else {
                out.push(r);
            }
        }
        Ok(())
    }
    go(dir, Path::new(""), &mut out)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// File names (sanitized, truncated, never empty), URL detection, askpass prompt
    /// detection and credential-error explanations behave correctly.
    #[test]
    fn nomi_dei_file() {
        assert_eq!(file_name("Capitolo 1: l'inizio / la fine?"), "Capitolo 1 l'inizio la fine");
        assert_eq!(file_name("  ...  "), "senza titolo");
        assert_eq!(file_name("..segreto"), "segreto");
        assert_eq!(file_name(&"a".repeat(200)).len(), 80);
        assert!(is_url("https://github.com/a/b.git") && is_url("git@github.com:a/b.git"));
        assert!(!is_url("/home/anna/archivio") && !is_url("C:\\archivio"));
        assert!(asks_username("Username for 'https://gitlab.esempio.it': "));
        assert!(!asks_username("Password for 'https://anna@gitlab.esempio.it': "));
        assert!(explain("fatal: Authentication failed for 'https://x/'").contains("token"));
    }
}
