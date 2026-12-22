//! L'app in una finestra nativa (`scrivistorie-app`, crate `cs-app`): ciò che la pagina non può
//! fare da sola dentro la finestra e che fa il server, che gira nello stesso processo.
//!
//! - **Salva con nome**: nel browser un'esportazione si scarica; nella finestra la pagina manda
//!   il file qui (`POST /api/app/salva?nome=…`), il server chiede dove salvarlo con la finestra
//!   di dialogo del sistema e lo scrive.
//! - **Link esterni**: si aprono nel browser del sistema (`POST /api/app/apri`), non nella
//!   finestra dell'app.
//! - **Mostra nella cartella** un file appena salvato (`POST /api/app/mostra`).
//! - **Scegliere una cartella** di lavoro con la finestra di dialogo del sistema
//!   (`POST /api/app/scegli-cartella`).
//! - **Pacchetti aperti** con un doppio clic (o trascinati sull'icona): la finestra li mette in
//!   coda ([`FinestraState::apri`]) e la pagina chiede in quale spazio importarli
//!   (`GET /api/app/aperti`, `POST /api/app/aperti/leggi`, `POST /api/app/aperti/scarta`).
//!
//!
//! Senza finestra (l'app nel browser, il server per più persone) queste rotte rispondono 404.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Query, State};
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{ApiError, AppState};

/// What the native window can do; `cs-app` provides it.
///
/// The interface thread must never block on these calls: the routes invoke them through
/// [`cs_i18n::spawn_blocking`].
pub trait Finestra: Send + Sync {
    /// «Save as»: the system dialog, proposed with `nome` in the `cartella` folder. `None` if
    /// cancelled. Called off the interface thread.
    fn salva_con_nome(&self, nome: &str, cartella: Option<&Path>) -> Option<PathBuf>;
    /// «Choose a folder»: the system dialog, opened on `inizio`. `None` if cancelled.
    fn scegli_cartella(&self, inizio: Option<&Path>) -> Option<PathBuf>;
}


/// The native window and the files saved in this session (only those can be revealed in the
/// file manager).
///
/// One instance lives in the app state while the window exists; the `aperti` queue bridges
/// the files opened by double click (or dropped on the icon) to the page that imports them.
pub struct FinestraState {
    /// The native window the routes talk to.
    pub finestra: Box<dyn Finestra>,
    /// The files saved in this session — the only ones «mostra» will reveal.
    salvati: Mutex<Vec<PathBuf>>,
    /// The files opened with the app (packages), waiting for the page to import them.
    aperti: Mutex<Vec<PathBuf>>,
    /// The last chosen folder, to propose it the next time.
    ultima: Mutex<Option<PathBuf>>,
}

impl FinestraState {
    /// A new state around the given native window.
    ///
    /// Starts with an empty saved-file list, an empty package queue and no remembered
    /// folder.
    pub fn new(finestra: Box<dyn Finestra>) -> FinestraState {
        FinestraState { finestra, salvati: Mutex::default(), aperti: Mutex::default(), ultima: Mutex::default() }
    }

    /// A file opened with the app (double click, argument, dropped on the icon): goes to the
    /// queue.
    ///
    /// The path is canonicalized (best effort) and added once — duplicates are ignored.
    pub fn apri(&self, path: PathBuf) {
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        let mut a = self.aperti.lock().unwrap();
        if !a.contains(&path) {
            tracing::info!(file = %path.display(), "file aperto con l'app");
            a.push(path);
        }
    }

    /// Removes a file from the queue; `true` if it was there.
    ///
    /// Used both after importing a queued file and when discarding it.
    fn togli(&self, path: &Path) -> bool {
        let mut a = self.aperti.lock().unwrap();
        let n = a.len();
        a.retain(|p| p != path);
        a.len() != n
    }
}

/// A file the app opens: a Scrivistorie package (`*.scst`, or `*.scrivistorie.json` as
/// before 23 November 2026).
///
/// The extension match is case-insensitive and requires a non-empty stem (a bare `.scst` is
/// not a package).
pub fn file_da_aprire(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
        let n = n.to_lowercase();
        [cs_core::PACKAGE_EXT, cs_core::PACKAGE_EXT_OLD].iter().any(|e| n.len() > e.len() + 1 && n.ends_with(&format!(".{e}")))
    })
}

/// The exports (PDF with the images, zip, packages of whole spaces) can be large: the
/// request-body limit of the save route, just under 2 GiB.
const MAX_FILE: usize = 2 * 1024 * 1024 * 1024 - 1;

/// Builds the `/api/app/*` routes handled by the native window.
///
/// Each route answers `404` when there is no window; the save route carries the large-body
/// limit ([`MAX_FILE`]).
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/app/salva", post(salva).layer(DefaultBodyLimit::max(MAX_FILE)))
        .route("/api/app/apri", post(apri))
        .route("/api/app/mostra", post(mostra))
        .route("/api/app/scegli-cartella", post(scegli_cartella))
        .route("/api/app/aperti", axum::routing::get(aperti))
        .route("/api/app/aperti/leggi", post(leggi_aperto))
        .route("/api/app/aperti/scarta", post(scarta_aperto))

}

/// The native window state, or a `404` when there is no window.
///
/// Used by all the `/api/app/*` routes: without the window (the app in the browser, the
/// server for several people) they answer `404`.
fn finestra(st: &AppState) -> Result<Arc<FinestraState>, ApiError> {
    st.finestra.clone().ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "no_window", cs_i18n::tr!("web-solo-nell-app-finestra")))
}

/// A proposed file name: without folders or characters the systems do not accept.
///
/// Replaces the invalid characters (`/ \ : * ? " < > |` and the control characters) with
/// `_`, strips leading dots and whitespace, takes at most 200 characters and falls back to
/// `esportazione` when nothing is left.
fn nome_pulito(nome: &str) -> String {
    let n: String = nome
        .chars()
        .map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() { '_' } else { c })
        .collect();
    let n = n.trim().trim_start_matches('.').trim().to_owned();
    if n.is_empty() {
        "esportazione".into()
    } else {
        n.chars().take(200).collect()
    }
}

/// The path chosen in the dialog, with the extension of the proposed name if it has none
/// (20 dicembre 2026).
///
/// Some save dialogs (the portal's, in a flatpak) do not add it when the name is changed:
/// «Il porto» for a PDF becomes «Il porto.pdf». A different extension chosen on purpose
/// stays; and if a file with the extension already exists the path stays as chosen, so as
/// not to overwrite a file the dialog has not asked about.
fn con_estensione(scelto: PathBuf, proposto: &str) -> PathBuf {
    let Some(ext) = Path::new(proposto).extension().filter(|e| !e.is_empty()) else { return scelto };
    if scelto.extension().is_some() {
        return scelto;
    }
    let mut nome = scelto.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    if nome.is_empty() {
        return scelto;
    }
    nome.push(".");
    nome.push(ext);
    let con = scelto.with_file_name(nome);
    if con.exists() {
        scelto
    } else {
        con
    }
}

/// The folder proposed the first time: «Scaricati» (Downloads) or the home folder.
///
/// Looks for a `Scaricati`/`Downloads` child of the home directory (from `HOME` or
/// `USERPROFILE`); falls back to the home folder itself, or `None` without a home.
fn cartella_predefinita() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from)?;
    ["Scaricati", "Downloads"].iter().map(|d| home.join(d)).find(|p| p.is_dir()).or(Some(home))
}

/// The query of the save route: the proposed file name.
#[derive(Deserialize)]
struct SalvaQuery {
    /// The proposed name, sanitized by [`nome_pulito`].
    nome: String,
}

/// `POST /api/app/salva?nome=…`, body: the file.
///
/// Asks the system dialog (`salva_con_nome`, off the async thread), proposing the last
/// chosen folder or the default one, and writes the bytes (adding the proposed extension
/// if the chosen name has none, [`con_estensione`]). Answers `{percorso, nome}`, or
/// `{annullato: true}` when the dialog was cancelled; a failed write answers `500`
/// (`write_failed`). The saved path is remembered for «mostra» and as the next proposal.
async fn salva(State(st): State<AppState>, Query(q): Query<SalvaQuery>, body: Bytes) -> Result<Json<Value>, ApiError> {
    let f = finestra(&st)?;
    let nome = nome_pulito(&q.nome);
    let res = cs_i18n::spawn_blocking(move || -> Result<Option<PathBuf>, String> {
        let cartella = f.ultima.lock().unwrap().clone().or_else(cartella_predefinita);
        let Some(path) = f.finestra.salva_con_nome(&nome, cartella.as_deref()) else { return Ok(None) };
        let path = con_estensione(path, &nome);
        std::fs::write(&path, &body).map_err(|e| format!("{}: {e}", path.display()))?;
        *f.ultima.lock().unwrap() = path.parent().map(Path::to_path_buf);
        f.salvati.lock().unwrap().push(path.clone());
        Ok(Some(path))
    })
    .await
    .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
    .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "write_failed", cs_i18n::tr!("web-file-non-salvato", e = e)))?;
    Ok(Json(match res {
        Some(p) => json!({
            "percorso": p.to_string_lossy(),
            "nome": p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        }),
        None => json!({ "annullato": true }),
    }))
}

/// The body of the open-link route.
#[derive(Deserialize)]
struct Url {
    /// The address to open in the system browser.
    url: String,
}

/// An address that can be given to the system browser: only web and mail.
///
/// Accepts `http://`, `https://` and `mailto:` only; anything else (in particular
/// `file://`, `javascript:` or an address with whitespace or control characters) is
/// refused, so the route cannot be abused to open local files or run code.
fn url_esterno(url: &str) -> bool {
    let u = url.trim();
    let lower = u.to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:"))
        && !u.chars().any(|c| c.is_control() || c == ' ')
}

/// `POST /api/app/apri` `{url}`: opens the link in the system browser.
///
/// Refuses addresses [`url_esterno`] does not accept (`400`); the browser is opened through
/// [`crate::reveal::open_url`] and `204` answers on success.
async fn apri(State(st): State<AppState>, Json(b): Json<Url>) -> Result<StatusCode, ApiError> {
    finestra(&st)?;
    if !url_esterno(&b.url) {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-aprono-solo-indirizzi-web-http")));
    }
    crate::reveal::open_url(b.url.trim()).map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}

/// The body of the routes that take a file path (reveal, read, discard).
#[derive(Deserialize)]
struct Percorso {
    /// The path of the file on this computer.
    percorso: String,
}

/// `POST /api/app/mostra` `{percorso}`: a file saved in this session, in the file manager.
///
/// Only the files saved by the app in this session can be revealed — any other path answers
/// `404`. The reveal runs off the async thread and answers `{esito}` from
/// [`crate::reveal::reveal`].
async fn mostra(State(st): State<AppState>, Json(b): Json<Percorso>) -> Result<Json<Value>, ApiError> {
    let f = finestra(&st)?;
    let path = PathBuf::from(&b.percorso);
    if !f.salvati.lock().unwrap().contains(&path) {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-mostrano-solo-file-salvati-dall")));
    }
    let r = cs_i18n::spawn_blocking(move || crate::reveal::reveal(&path))
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?;
    Ok(Json(json!({ "esito": r })))
}

/// The body of the choose-folder route.
#[derive(Deserialize)]
struct Inizio {
    /// The folder where the dialog opens, if it exists.
    #[serde(default)]
    inizio: Option<String>,
}

/// `POST /api/app/scegli-cartella` `{inizio}`: `{percorso}`, or `{annullato: true}`.
///
/// Opens the system dialog on `inizio` (an existing folder, else the home folder) and
/// answers the chosen path, or `{annullato: true}` when cancelled.
async fn scegli_cartella(State(st): State<AppState>, Json(b): Json<Inizio>) -> Result<Json<Value>, ApiError> {
    let f = finestra(&st)?;
    let inizio = b.inizio.filter(|s| !s.trim().is_empty()).map(PathBuf::from).filter(|p| p.is_dir());
    let scelta = cs_i18n::spawn_blocking(move || {
        let inizio = inizio.or_else(|| std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from));
        f.finestra.scegli_cartella(inizio.as_deref())
    })
    .await
    .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?;
    Ok(Json(match scelta {
        Some(p) => json!({ "percorso": p.to_string_lossy() }),
        None => json!({ "annullato": true }),
    }))
}

/// `GET /api/app/aperti`: `{file: [{percorso, nome}]}`, the open packages to import.
///
/// Lists the queued files with their paths and file names; the page proposes them for
/// import.
async fn aperti(State(st): State<AppState>) -> Result<Json<Value>, ApiError> {
    let f = finestra(&st)?;
    let list: Vec<Value> = f
        .aperti
        .lock()
        .unwrap()
        .iter()
        .map(|p| json!({ "percorso": p.to_string_lossy(), "nome": p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() }))
        .collect();
    Ok(Json(json!({ "file": list })))
}

/// `POST /api/app/aperti/leggi` `{percorso}`: the content of a queued file (JSON), which
/// leaves the queue.
///
/// Only the queued files are readable: the page reads no other file on the computer (`404`
/// otherwise). The bytes, read off the async thread, must be JSON or the route answers
/// `400`.
async fn leggi_aperto(State(st): State<AppState>, Json(b): Json<Percorso>) -> Result<Json<Value>, ApiError> {
    let f = finestra(&st)?;
    let path = PathBuf::from(&b.percorso);
    if !f.aperti.lock().unwrap().contains(&path) {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-file-non-tra-quelli-aperti")));
    }
    let p2 = path.clone();
    let text = cs_i18n::spawn_blocking(move || std::fs::read(&p2))
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
        .map_err(|e| ApiError::bad_request(format!("{}: {e}", path.display())))?;
    let v: Value = serde_json::from_slice(&text).map_err(|_| ApiError::bad_request(cs_i18n::tr!("web-non-file-json", v0 = nome_di(&path))))?;
    f.togli(&path);
    Ok(Json(v))
}

/// `POST /api/app/aperti/scarta` `{percorso}`: removes a file from the queue without
/// importing it.
///
/// Always answers `204`, whether the file was in the queue or not.
async fn scarta_aperto(State(st): State<AppState>, Json(b): Json<Percorso>) -> Result<StatusCode, ApiError> {
    let f = finestra(&st)?;
    f.togli(Path::new(&b.percorso));
    Ok(StatusCode::NO_CONTENT)
}

/// The file name of a path, or the whole path if there is none.
fn nome_di(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

#[cfg(test)]
mod tests {


    use super::*;

    /// Cleaned file names accept only valid characters, and only web/mail addresses are
    /// external; both package extensions are recognized.
    #[test]
    fn nomi_e_indirizzi() {
        assert_eq!(nome_pulito("Il porto.pdf"), "Il porto.pdf");
        assert_eq!(nome_pulito("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(nome_pulito("a:b*c?.docx"), "a_b_c_.docx");
        assert_eq!(nome_pulito("  .  "), "esportazione");
    }

    #[test]
    fn estensione_aggiunta_se_manca() {
        let d = tempfile::tempdir().unwrap();
        let p = |n: &str| d.path().join(n);
        // Il nome cambiato senza estensione: quella proposta.
        assert_eq!(con_estensione(p("Il porto"), "Romanzo.pdf"), p("Il porto.pdf"));
        // Un'estensione scelta resta.
        assert_eq!(con_estensione(p("Il porto.txt"), "Romanzo.pdf"), p("Il porto.txt"));
        assert_eq!(con_estensione(p("Il porto.pdf"), "Romanzo.pdf"), p("Il porto.pdf"));
        // Proposta senza estensione: niente da aggiungere.
        assert_eq!(con_estensione(p("Il porto"), "Romanzo"), p("Il porto"));
        // Un file con l'estensione c'è già: non si sovrascrive senza che il dialogo l'abbia chiesto.
        std::fs::write(p("Esiste.pdf"), b"x").unwrap();
        assert_eq!(con_estensione(p("Esiste"), "Romanzo.pdf"), p("Esiste"));
        assert!(url_esterno("https://example.org/a?b=c"));
        assert!(url_esterno("mailto:anna@example.org"));
        assert!(!url_esterno("file:///etc/passwd"));
        assert!(!url_esterno("javascript:alert(1)"));
        assert!(!url_esterno("https://a b"));
        assert!(file_da_aprire(Path::new("/home/a/Neve.scst")));
        assert!(file_da_aprire(Path::new("Neve.SCST")));
        assert!(!file_da_aprire(Path::new(".scst")));
        assert!(file_da_aprire(Path::new("/home/a/Neve.scrivistorie.json")));
        assert!(file_da_aprire(Path::new("Neve.Scrivistorie.JSON")));
        assert!(!file_da_aprire(Path::new("/home/a/dati.json")));
    }
}
