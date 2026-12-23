//! Collegare l'app a un server di sincronizzazione, lato app (fase 10.7,
//! `docs/fase10-piano.md` §7; il lato del server è in `collega.rs`).
//!
//! L'app chiede un codice al server, la persona lo conferma dal browser, l'app ritira la
//! chiave API e la mette nel **portachiavi del sistema** (o, se non c'è, in un file leggibile
//! solo dall'utente). Il collegamento (server, persona, dispositivo) sta in
//! `<configurazione>/sincronizzazione.json`. Collegata, l'app allinea il portachiavi degli
//! spazi cifrati con quello conservato sul server e pubblica la chiave pubblica.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use base64::Engine as _;
use cs_crypto::{Keyring, RecoveryKey};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::cifratura::Offerto;
use crate::{ApiError, AppState};

/// The link file, in the configuration directory.
pub const LINK_FILE: &str = "sincronizzazione.json";
/// The key, when there is no system keyring.
const KEY_FILE: &str = "sincronizzazione.chiave";
/// The signing-key seed (`firme.rs`), when there is no system keyring.
const SIGN_FILE: &str = "firma.chiave";
/// The name of the key in the system keyring (it goes through `cs-ai`: without the `ai`
/// feature the key always stays in a file).
const KEYRING_NAME: &str = "sincronizzazione";

/// The linked person on the sync server: the account the app acts as.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Persona {
    /// The user id of the person on the server.
    pub id: Uuid,
    /// The login name on the server.
    pub username: String,
    /// The display name, when set.
    #[serde(default)]
    pub name: String,
}

/// The saved link, as persisted in `<configurazione>/sincronizzazione.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Link {
    /// The address of the sync server.
    pub server: String,
    /// The linked person (the account the app acts as).
    pub utente: Persona,
    /// The name of this device.
    pub dispositivo: String,
    /// The id of the API key issued for this device.
    pub chiave_id: Uuid,
    /// Where the key lives: `portachiavi` (system) or `file`.
    pub chiave_in: String,
    /// When the link was made (seconds since 1970).
    pub collegato: u64,
    /// The keyring revision on the server at the last alignment.
    #[serde(default)]
    pub portachiavi_rev: u64,
}

/// A link in progress: the code is on screen, waiting for confirmation in the browser.
#[derive(Debug, Clone, Serialize)]
pub struct Pending {
    /// The address of the server being linked to.
    pub server: String,
    /// The name of this device.
    pub dispositivo: String,
    /// The code the person must confirm.
    pub codice: String,
    /// The server page where the person confirms.
    pub url: String,
    /// When the request expires (seconds since 1970).
    pub scade: u64,
    /// `attesa` (waiting), `rifiutato` (rejected), `scaduto` (expired), `errore`.
    pub stato: String,
    /// The error message, when the state is `errore`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub errore: Option<String>,
}

/// The app-side state of the link to the sync server: where the persisted files live, the
/// keyring choice and the in-memory link status.
pub struct LinkState {
    /// The configuration directory holding `sincronizzazione.json`, the key file and the
    /// signing-seed file.
    dir: PathBuf,
    /// Whether to use the system keyring (not in the tests).
    #[cfg_attr(not(feature = "ai"), allow(dead_code))]
    system_keyring: bool,
    /// The key name in the system keyring (different for every configuration directory, so
    /// two app instances have two separate links).
    #[cfg_attr(not(feature = "ai"), allow(dead_code))]
    keyring_name: String,
    /// The link request in progress, if any.
    pending: Mutex<Option<Pending>>,
    /// The account of the link, read once (`None` inside: not linked). It signs the changes
    /// made in this app (`Actor::author`).
    person: Mutex<Option<Option<Persona>>>,
    /// The outcome of the last keyring alignment, to show the user.
    keyring_note: Mutex<Option<String>>,
    /// Two different keyrings, here and on the server (the user is offered the server one).
    keyring_conflict: std::sync::atomic::AtomicBool,
}

impl Default for LinkState {
    /// In the configuration directory, using the system keyring — unless
    /// `SCRIVISTORIE_SENZA_PORTACHIAVI=1` is set (for tests, when the key goes into a file).
    ///
    /// Reads the environment flag and builds the state through [`LinkState::new`].
    fn default() -> Self {
        let system = std::env::var_os("SCRIVISTORIE_SENZA_PORTACHIAVI").is_none();
        LinkState::new(crate::config::config_dir(), system)
    }
}

/// Copies the secret in `file` into the system keyring under `name`; `true` when the keyring
/// gives the same value back, so the file is no longer needed.
///
/// `false` when there is no file, and on any failure (logged, without the secret).
#[cfg(feature = "ai")]
fn move_secret(file: &std::path::Path, name: &str) -> bool {
    let Ok(text) = std::fs::read_to_string(file).map(zeroize::Zeroizing::new) else { return false };
    let secret = text.trim();
    if secret.is_empty() {
        return false;
    }
    let back = cs_ai::chiavi::salva_nel_portachiavi(name, secret)
        .and_then(|()| cs_ai::chiavi::leggi(&cs_ai::FonteChiave::Portachiavi(name.to_owned())))
        .map(zeroize::Zeroizing::new);
    match back {
        Ok(k) if k.as_str() == secret => {
            tracing::info!(voce = %name, "segreto spostato dal file al portachiavi del sistema");
            true
        }
        Ok(_) => {
            tracing::warn!(voce = %name, "il portachiavi del sistema non restituisce quello che si è salvato: resta il file");
            false
        }
        Err(e) => {
            tracing::warn!(voce = %name, "segreto non spostato nel portachiavi del sistema: {e}");
            false
        }
    }
}

/// Unix timestamp (seconds since 1970).
///
/// Used for the link dates and the pending expiration; falls back to 0 when the system clock
/// is before the epoch (never in practice).
fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Builds a 500 `internal` [`ApiError`] from a displayable message.
///
/// Convenience for the module errors the user cannot act on from the UI (file I/O,
/// serialization, HTTP-client construction).
fn internal(e: impl std::fmt::Display) -> ApiError {
    ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string())
}

impl LinkState {
    /// A new state in `dir`, using the system keyring when `system_keyring` is true.
    ///
    /// Starts with no pending link, no cached person, no note and no keyring conflict; `dir`
    /// is used as-is (it is created later, lazily, by [`LinkState::save_link`]).
    pub fn new(dir: PathBuf, system_keyring: bool) -> LinkState {
        LinkState {
            dir,
            system_keyring,
            keyring_name: KEYRING_NAME.into(),
            pending: Mutex::new(None),
            person: Mutex::new(None),
            keyring_note: Mutex::new(None),
            keyring_conflict: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// For a non-default configuration directory: the system keyring entry carries its
    /// path in the name.
    ///
    /// In this way two instances of the app on two configuration directories never read or
    /// overwrite each other's keyring entry. Consumes and returns the state (builder style).
    pub fn separate(mut self) -> LinkState {
        self.keyring_name = format!("{KEYRING_NAME} {}", self.dir.display());
        self
    }

    /// The configuration directory.
    pub fn dir(&self) -> &std::path::Path {
        &self.dir
    }

    /// The pending link (mutex-guarded) for polling and cancellation.
    ///
    /// Returns a guard onto the shared slot; used by the API routes and by the polling task
    /// ([`spawn_wait`]) to read and update the request state.
    fn pending(&self) -> std::sync::MutexGuard<'_, Option<Pending>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Sets the keyring alignment note shown to the user.
    ///
    /// The note is the translated outcome of the last [`align_keyring`] run (`None` clears it).
    fn note(&self, n: Option<String>) {
        *self.keyring_note.lock().unwrap_or_else(|e| e.into_inner()) = n;
    }

    /// The saved link, if any.
    ///
    /// Reads and parses `sincronizzazione.json` in the configuration directory; an unreadable
    /// or malformed file is logged and treated as «not linked» (`None`).
    pub fn link(&self) -> Option<Link> {
        let text = std::fs::read_to_string(self.dir.join(LINK_FILE)).ok()?;
        match serde_json::from_str(&text) {
            Ok(l) => Some(l),
            Err(e) => {
                tracing::error!("{LINK_FILE} illeggibile: {e}");
                None
            }
        }
    }

    /// The account of the link, if the app is linked (cached in memory after the first read).
    ///
    /// The first call parses the link file; later calls return the cached value until the link
    /// changes (see [`LinkState::save_link`]). It is the value used to sign local changes
    /// (`Actor::author`).
    pub fn person(&self) -> Option<Persona> {
        let mut p = self.person.lock().unwrap_or_else(|e| e.into_inner());
        p.get_or_insert_with(|| self.link().map(|l| l.utente)).clone()
    }

    /// Atomically writes the link to the link file and invalidates the cached person.
    ///
    /// Creates the directory if needed, writes a `*.json.tmp` sibling and renames it over the
    /// file, so a crash mid-write leaves the previous link intact. The person cache is cleared
    /// so the next [`LinkState::person`] re-reads the new account.
    fn save_link(&self, link: &Link) -> Result<(), ApiError> {
        *self.person.lock().unwrap_or_else(|e| e.into_inner()) = None;
        std::fs::create_dir_all(&self.dir).map_err(internal)?;
        let text = serde_json::to_string_pretty(link).map_err(internal)?;
        let path = self.dir.join(LINK_FILE);
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(internal)?;
        std::fs::rename(&tmp, &path).map_err(internal)
    }

    /// Saves the key: in the system keyring when possible, otherwise in a file readable only
    /// by the user. Returns where it was stored.
    ///
    /// The system keyring is tried only under the `ai` feature; on failure (unavailable
    /// keyring) it falls back to [`cs_crypto::write_secret`] into `sincronizzazione.chiave`.
    /// The returned value is the `chiave_in` of the saved link: `portachiavi` or `file`.
    fn store_key(&self, key: &str) -> Result<String, ApiError> {
        #[cfg(feature = "ai")]
        if self.system_keyring {
            match cs_ai::chiavi::salva_nel_portachiavi(&self.keyring_name, key) {
                Ok(()) => {
                    let _ = std::fs::remove_file(self.dir.join(KEY_FILE));
                    return Ok("portachiavi".into());
                }
                Err(e) => tracing::warn!("portachiavi del sistema non disponibile ({e}): la chiave va in un file"),
            }
        }
        cs_crypto::write_secret(&self.dir.join(KEY_FILE), key.as_bytes()).map_err(internal)?;
        Ok("file".into())
    }

    /// The link key, or an explanation of why it is missing (system keyring closed or absent,
    /// entry gone, file missing).
    ///
    /// Reads from the system keyring when `link.chiave_in` says so (feature `ai`), otherwise
    /// from the key file (with the value trimmed). Returns `Err` with a user-facing explanation
    /// — never a panic — when the key cannot be read at all.
    fn load_key(&self, link: &Link) -> Result<String, String> {
        #[cfg(feature = "ai")]
        if link.chiave_in == "portachiavi" {
            return cs_ai::chiavi::leggi(&cs_ai::FonteChiave::Portachiavi(self.keyring_name.clone())).map_err(|e| {
                tracing::warn!(voce = %self.keyring_name, "chiave del collegamento non letta dal portachiavi del sistema: {e}");
                cs_i18n::tr!("web-chiave-collegamento-portachiavi", voce = format!("scrivistorie / {}", self.keyring_name), e = e.to_string())
            });
        }
        let _ = link;
        let path = self.dir.join(KEY_FILE);
        std::fs::read_to_string(&path).map(|s| s.trim().to_owned()).map_err(|e| {
            tracing::warn!(file = %path.display(), "chiave del collegamento non letta: {e}");
            cs_i18n::tr!("web-chiave-collegamento-file", file = path.display().to_string(), e = e.to_string())
        })
    }

    /// Saves the signing-key seed so documents can be signed even with the space keyring
    /// closed: in the system keyring when possible, otherwise in a file readable only by the
    /// user (like the link key: whoever reads that file can already send files on your behalf).
    ///
    /// The seed is base64-encoded into a `Zeroizing` buffer before writing. A failure to save
    /// it is only logged: signing then works only with the keyring open, never silently.
    pub(crate) fn store_signing_seed(&self, seed: &[u8; 64]) {
        use base64::Engine as _;
        let text = zeroize::Zeroizing::new(base64::engine::general_purpose::STANDARD.encode(seed));
        #[cfg(feature = "ai")]
        if self.system_keyring {
            match cs_ai::chiavi::salva_nel_portachiavi(&format!("{} firma", self.keyring_name), &text) {
                Ok(()) => {
                    let _ = std::fs::remove_file(self.dir.join(SIGN_FILE));
                    return;
                }
                Err(e) => tracing::warn!("portachiavi del sistema non disponibile ({e}): la chiave di firma va in un file"),
            }
        }
        if cs_crypto::write_secret(&self.dir.join(SIGN_FILE), text.as_bytes()).is_err() {
            tracing::warn!("chiave di firma non conservata: si firma solo con il portachiavi aperto");
        }
    }

    /// Loads the signing-key seed, from the system keyring or the user file.
    ///
    /// Prefers the system keyring (feature `ai`) and falls back to the file `firma.chiave`;
    /// returns `None` when neither exists or the decoded bytes are not exactly 64.
    pub(crate) fn load_signing_seed(&self) -> Option<zeroize::Zeroizing<[u8; 64]>> {
        use base64::Engine as _;
        #[allow(unused_mut)]
        let mut text: Option<zeroize::Zeroizing<String>> = None;
        #[cfg(feature = "ai")]
        if self.system_keyring {
            text = cs_ai::chiavi::leggi(&cs_ai::FonteChiave::Portachiavi(format!("{} firma", self.keyring_name))).ok().map(zeroize::Zeroizing::new);
        }
        let text = text.or_else(|| std::fs::read_to_string(self.dir.join(SIGN_FILE)).ok().map(zeroize::Zeroizing::new))?;
        let bytes = zeroize::Zeroizing::new(base64::engine::general_purpose::STANDARD.decode(text.trim()).ok()?);
        let mut seed = zeroize::Zeroizing::new([0u8; 64]);
        if bytes.len() != 64 {
            return None;
        }
        seed.copy_from_slice(&bytes);
        Some(seed)
    }

    /// Moves into the system keyring the secrets kept in files: the link key and the
    /// signing-key seed (blocking).
    ///
    /// For an app linked when it had no keyring (on Android, before the Keystore was used).
    /// Each file is deleted only after the keyring has given the same value back, and the link
    /// says where the key is; on any failure the file stays and keeps working. Doing it again
    /// also removes a file left behind by an interruption.
    pub fn sposta_nel_portachiavi(&self) {
        #[cfg(feature = "ai")]
        {
            if !self.system_keyring {
                return;
            }
            if let Some(mut link) = self.link() {
                let file = self.dir.join(KEY_FILE);
                if move_secret(&file, &self.keyring_name) {
                    let saved = link.chiave_in == "portachiavi" || {
                        link.chiave_in = "portachiavi".into();
                        self.save_link(&link).is_ok()
                    };
                    if saved {
                        let _ = std::fs::remove_file(&file);
                    }
                }
            }
            let file = self.dir.join(SIGN_FILE);
            if move_secret(&file, &format!("{} firma", self.keyring_name)) {
                let _ = std::fs::remove_file(&file);
            }
        }
    }

    /// Forgets the link: removes the key, the signing seed and the link file.
    ///
    /// Cleans the system keyring entries (feature `ai`) and deletes the three files in the
    /// configuration directory; errors are ignored (best effort). The cached person is
    /// invalidated.
    fn forget(&self) {
        #[cfg(feature = "ai")]
        if self.system_keyring {
            let _ = cs_ai::chiavi::togli_dal_portachiavi(&self.keyring_name);
            let _ = cs_ai::chiavi::togli_dal_portachiavi(&format!("{} firma", self.keyring_name));
        }
        let _ = std::fs::remove_file(self.dir.join(KEY_FILE));
        let _ = std::fs::remove_file(self.dir.join(SIGN_FILE));
        let _ = std::fs::remove_file(self.dir.join(LINK_FILE));
        *self.person.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

// --- il server dall'altra parte ------------------------------------------------------

/// The requests towards the server: address and API key (once linked).
#[derive(Clone)]
pub(crate) struct Remote {
    /// The base URL of the server (no trailing slash).
    pub(crate) base: String,
    /// The API key, present once the app is linked.
    key: Option<String>,
    /// The shared HTTP client (timeouts and user agent configured in [`Remote::new`]).
    http: reqwest::Client,
}

/// A server or network error as seen by the app user.
///
/// Logs the underlying error and answers 502 `server_unreachable` with a translated message
/// telling the user to check the address.
fn remote_err(server: &str, e: impl std::error::Error) -> ApiError {
    // Con tutte le cause (21 dicembre 2026): «error sending request» da solo non dice se la
    // connessione è stata chiusa, rifiutata, o se il TLS non è andato.
    let mut msg = e.to_string();
    let mut cause = e.source();
    while let Some(c) = cause {
        msg.push_str(": ");
        msg.push_str(&c.to_string());
        cause = c.source();
    }
    tracing::warn!(server, "server non raggiungibile: {msg}");
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        "server_unreachable",
        cs_i18n::tr!("web-server-non-risponde-controlla-indirizzo", server = server),
    )
}

impl Remote {
    /// A client for `base`, with the given API `key` once linked.
    ///
    /// Builds the [`reqwest::Client`] with a 30 s overall timeout, a 10 s connect timeout and
    /// the `Scrivistorie/<version>` user agent; only the client construction can fail (as a
    /// 500 `internal` [`ApiError`]).
    pub(crate) fn new(base: &str, key: Option<String>) -> Result<Remote, ApiError> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(10))
            .user_agent(concat!("Scrivistorie/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(internal)?;
        Ok(Remote { base: base.to_owned(), key, http })
    }

    /// Builds a request to the server, setting the interface language and the bearer key.
    ///
    /// The `ACCEPT_LANGUAGE` header makes the server answer errors and rejections in the UI
    /// language; the API key is attached as a bearer token when present.
    pub(crate) fn req(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        // I messaggi del server (errori, rifiuti) nella lingua dell'interfaccia.
        let r = self.http.request(method, format!("{}{path}", self.base)).header(reqwest::header::ACCEPT_LANGUAGE, cs_i18n::current());
        match &self.key {
            Some(k) => r.bearer_auth(k),
            None => r,
        }
    }

    /// Sends a JSON request and returns the status with the parsed body.
    ///
    /// A transport error becomes [`remote_err`] (502 `server_unreachable`), also while the
    /// body is arriving; a complete body that is empty or not JSON is returned as `null`. Error
    /// statuses are returned as they are: the caller can turn them into an [`ApiError`] with
    /// [`Remote::failed`].
    ///
    /// Una risposta interrotta a metà (tempo scaduto, rete persa: sul telefono capita) era
    /// presa per vuota (21 dicembre 2026): lo scaricamento credeva che il server non avesse i
    /// file, il giro finiva «ok» e il cursore andava oltre.
    pub(crate) async fn json(&self, r: reqwest::RequestBuilder) -> Result<(StatusCode, Value), ApiError> {
        let resp = r.send().await.map_err(|e| remote_err(&self.base, e))?;
        let status = StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
        let bytes = resp.bytes().await.map_err(|e| remote_err(&self.base, e))?;
        let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        Ok((status, body))
    }

    /// An [`ApiError`] describing a server failure, mapping 401 to a revoked link.
    ///
    /// A 401 means this computer is no longer recognized (the link was revoked); a 404
    /// `not_found` that names another Scrivistorie app on the computer becomes
    /// `not_a_server`. Everything else is `server_error` with the server's message.
    pub(crate) fn failed(&self, status: StatusCode, body: &Value) -> ApiError {
        let msg = body["message"].as_str().unwrap_or("errore");
        match status {
            // 502 e non 401: per la finestra un 401 vuol dire «la sessione dell'app non vale
            // più» (avviso fisso in cima), mentre qui è il server di sincronizzazione che non
            // riconosce più questo computer (1 dicembre 2026).
            StatusCode::UNAUTHORIZED => ApiError::new(
                StatusCode::BAD_GATEWAY,
                "link_revoked",
                cs_i18n::tr!("web-server-non-riconosce-piu-questo"),
            ),
            StatusCode::NOT_FOUND if body["error"] == "not_found" && (msg.contains("app sul computer") || msg.contains("app on the computer")) => ApiError::new(
                StatusCode::BAD_GATEWAY,
                "not_a_server",
                cs_i18n::tr!("web-app-scrivistorie-non-server-sincronizzazione", v0 = self.base),
            ),
            _ => ApiError::new(StatusCode::BAD_GATEWAY, "server_error", cs_i18n::tr!("web-server-risponde", v0 = self.base, msg = msg)),
        }
    }
}

/// Normalizes an address as a person would write it: `storie.esempio.it` becomes
/// `https://storie.esempio.it`, with no trailing slash; `http://` is accepted (tests, home
/// network) only when written in full.
///
/// Requires a non-empty host without whitespace and without a query (`?`) or fragment (`#`);
/// anything else answers 400 `bad_request` with a translated message.
pub fn normalize_server(input: &str) -> Result<String, ApiError> {
    let s = input.trim().trim_end_matches('/');
    if s.is_empty() {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-scrivi-indirizzo-server")));
    }
    let url = if s.starts_with("https://") || s.starts_with("http://") { s.to_owned() } else { format!("https://{s}") };
    let rest = url.split_once("://").map_or("", |(_, r)| r);
    let host = rest.split('/').next().unwrap_or("");
    if host.is_empty() || host.contains(char::is_whitespace) || rest.contains('?') || rest.contains('#') {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-non-sembra-indirizzo-server", input = input)));
    }
    Ok(url)
}

/// The confirmation page to open in the browser: on the address the person typed, which the
/// app has just reached.
///
/// The server also sends the full address, built from its configured public URL: with the old
/// one still configured (a server that changed name) the browser would open the old site.
/// The server's is kept only when it adds HTTPS to an address typed with `http://` (at home or
/// through a proxy): there the session cookie is `Secure` and would not work without it.
fn confirm_url(server: &str, from_server: &str, code: &str) -> String {
    if server.starts_with("http://") && from_server.starts_with("https://") {
        return from_server.to_owned();
    }
    let url = format!("{server}/collega?codice={}", crate::auth::encode_query(code));
    if url != from_server {
        tracing::warn!(%server, indirizzo_del_server = %from_server, "il server ha configurato un altro indirizzo pubblico: per la conferma si usa quello scritto");
    }
    url
}

/// `Scrivistorie on <computer name>` (translated), using the hostname where possible.
///
/// Reads `COMPUTERNAME` (Windows), `HOSTNAME`, or `/etc/hostname`, trimming a trailing
/// `.local`; falls back to a generic translated name when nothing usable is found.
pub fn default_device_name() -> String {
    let host = std::env::var("COMPUTERNAME")
        .ok()
        .or_else(|| std::env::var("HOSTNAME").ok())
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|h| h.trim().trim_end_matches(".local").to_owned())
        .filter(|h| !h.is_empty());
    match host {
        Some(h) => cs_i18n::tr!("web-scrivistorie", h = h),
        None => cs_i18n::tr!("web-scrivistorie-questo-computer"),
    }
}

// --- API dell'app ------------------------------------------------------------------------

/// Builds the app-side linking routes: status, start, cancel, test, keyring alignment and
/// keyring adoption.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/collegamento", get(status).post(start).delete(unlink))
        .route("/api/collegamento/in-corso", delete(cancel))
        .route("/api/collegamento/prova", post(check))
        .route("/api/collegamento/portachiavi", post(align_keyring_route))
        .route("/api/collegamento/portachiavi/adotta", post(adopt_keyring_route))
}

/// Runs a closure on the blocking pool.
///
/// Off-loads file I/O and cryptography onto a blocking-pool thread via
/// [`cs_i18n::spawn_blocking`]; a join error becomes [`internal`] (500).
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, ApiError> {
    cs_i18n::spawn_blocking(f).await.map_err(internal)
}

/// GET `/api/collegamento`: the link state, pending request and keyring note.
///
/// Returns whether the app is linked and the saved link, the pending request (if any), the
/// last keyring-alignment note, the keyring-conflict flag and the proposed device name.
async fn status(State(st): State<AppState>) -> Result<Json<Value>, ApiError> {
    let link_state = Arc::clone(&st.link);
    let link = blocking(move || link_state.link()).await?;
    let pending = st.link.pending().clone();
    let note = st.link.keyring_note.lock().unwrap_or_else(|e| e.into_inner()).clone();
    Ok(Json(json!({
        "collegato": link.is_some(),
        "collegamento": link,
        "in_corso": pending,
        "portachiavi": note,
        "portachiavi_diverso": st.link.keyring_conflict.load(std::sync::atomic::Ordering::Relaxed),
        "dispositivo_proposto": default_device_name(),
    })))
}

/// The body of a start-link request.
#[derive(Deserialize)]
struct StartBody {
    /// The address of the server, as the person writes it.
    server: String,
    /// The name of this device (defaults to [`default_device_name`] when empty).
    #[serde(default)]
    dispositivo: String,
}

/// Starts a link to a server: asks for a code and polls until it is confirmed.
///
/// Normalizes the address, calls `/api/collega/inizia` on the server and stores the
/// [`Pending`] state. A 401/404/405 answer means the other side is not a Scrivistorie sync
/// server (`not_a_server`), as does an answer missing the code, secret or URL. A background
/// task ([`spawn_wait`]) then polls until the confirmation, stores the key and aligns the
/// keyring. Returns the [`Pending`] view.
async fn start(State(st): State<AppState>, Json(b): Json<StartBody>) -> Result<Json<Value>, ApiError> {
    let server = normalize_server(&b.server)?;
    let device = match b.dispositivo.trim() {
        "" => default_device_name(),
        d => d.to_owned(),
    };
    let remote = Remote::new(&server, None)?;
    let (s, v) = remote.json(remote.req(reqwest::Method::POST, "/api/collega/inizia").json(&json!({ "dispositivo": device }))).await?;
    // Un server Scrivistorie risponde a chiunque qui: 401 o 404 vogliono dire che dall'altra
    // parte c'è altro (un'app sul computer, un sito qualsiasi).
    if s == StatusCode::UNAUTHORIZED || s == StatusCode::NOT_FOUND || s == StatusCode::METHOD_NOT_ALLOWED {
        return Err(ApiError::new(
            StatusCode::BAD_GATEWAY,
            "not_a_server",
            cs_i18n::tr!("web-non-risponde-server-sincronizzazione-scrivistorie", server = server),
        ));
    }
    if !s.is_success() {
        return Err(remote.failed(s, &v));
    }
    let (Some(codice), Some(segreto), Some(url)) = (v["codice"].as_str(), v["segreto"].as_str(), v["url"].as_str()) else {
        return Err(ApiError::new(StatusCode::BAD_GATEWAY, "not_a_server", cs_i18n::tr!("web-non-sembra-server-scrivistorie", server = server)));
    };
    let pending = Pending {
        server: server.clone(),
        dispositivo: device,
        codice: codice.to_owned(),
        url: confirm_url(&server, url, codice),
        scade: v["scade"].as_u64().unwrap_or(now() + 600),
        stato: "attesa".into(),
        errore: None,
    };
    *st.link.pending() = Some(pending.clone());
    st.link.note(None);
    tracing::info!(server = %server, codice = %pending.codice, "collegamento chiesto: si aspetta la conferma");
    spawn_wait(st.clone(), remote, &pending, segreto.to_owned(), v["intervallo"].as_u64().unwrap_or(2));
    Ok(Json(json!(pending)))
}

/// Polls the server every `interval` seconds until the code is confirmed; when it is,
/// saves the key and the link, then aligns the keyring.
///
/// Runs in a spawned task for as long as the pending state still matches `code` and stays in
/// `attesa`. While the network is missing it keeps trying until the code expires (a phone takes
/// the network from an app in the background, which is where it is while the person confirms in
/// the browser); a failed answer sets the state to `errore`. On confirmation [`finish`] stores the key and link; any other server state
/// (`rifiutato`, `scaduto`, …) is copied into the pending state.
fn spawn_wait(st: AppState, remote: Remote, pending: &Pending, secret: String, interval: u64) {
    let (code, expires) = (pending.codice.clone(), pending.scade);
    cs_i18n::spawn(async move {
        let set = |stato: &str, errore: Option<String>| {
            if let Some(p) = st.link.pending().as_mut().filter(|p| p.codice == code) {
                p.stato = stato.into();
                p.errore = errore;
            }
        };
        loop {
            tokio::time::sleep(Duration::from_secs(interval.clamp(1, 10))).await;
            // Annullato, o sostituito da un altro.
            if st.link.pending().as_ref().is_none_or(|p| p.codice != code || p.stato != "attesa") {
                return;
            }
            let r = remote.json(remote.req(reqwest::Method::POST, "/api/collega/attendi").json(&json!({ "segreto": secret }))).await;
            let v = match r {
                Ok((s, v)) if s.is_success() => v,
                Ok((s, v)) => {
                    set("errore", Some(remote.failed(s, &v).message));
                    return;
                }
                Err(_) => {
                    // Il server aveva risposto: manca la rete. Si riprova finché il codice vale.
                    if now() > expires {
                        set("scaduto", None);
                        return;
                    }
                    continue;
                }
            };
            match v["stato"].as_str() {
                Some("attesa") => {}
                Some("collegato") => {
                    let r = finish(&st, &remote, &v).await;
                    match r {
                        Ok(()) => {
                            let mut g = st.link.pending();
                            if g.as_ref().is_some_and(|p| p.codice == code) {
                                *g = None;
                            }
                        }
                        Err(e) => set("errore", Some(e.message)),
                    }
                    return;
                }
                Some(other) => {
                    set(other, None);
                    return;
                }
                None => {
                    set("errore", Some(cs_i18n::tr!("web-risposta-server-non-valida")));
                    return;
                }
            }
        }
    });
}

/// Stores the confirmed key and link, then aligns the keyring with the server.
///
/// Reads the key, person and key id from the server answer, stores the key (system keyring or
/// file), writes the link, and aligns the keyring. A keyring-alignment failure does not fail
/// the link: it only sets the note shown to the user.
async fn finish(st: &AppState, remote: &Remote, v: &Value) -> Result<(), ApiError> {
    let key = v["chiave"].as_str().ok_or_else(|| internal(cs_i18n::tr!("web-chiave-mancante")))?.to_owned();
    let utente: Persona = serde_json::from_value(v["utente"].clone()).map_err(internal)?;
    let chiave_id: Uuid = v["chiave_id"].as_str().and_then(|s| s.parse().ok()).ok_or_else(|| internal(cs_i18n::tr!("web-chiave-senza-id")))?;
    let device = st.link.pending().as_ref().map(|p| p.dispositivo.clone()).unwrap_or_default();
    let ls = Arc::clone(&st.link);
    let server = remote.base.clone();
    let link = blocking(move || -> Result<Link, ApiError> {
        let chiave_in = ls.store_key(&key)?;
        let link = Link { server, utente, dispositivo: device, chiave_id, chiave_in, collegato: now(), portachiavi_rev: 0 };
        ls.save_link(&link)?;
        Ok(link)
    })
    .await??;
    tracing::info!(server = %link.server, utente = %link.utente.username, "app collegata al server");
    if let Err(e) = align_keyring(st).await {
        st.link.note(Some(cs_i18n::tr!("web-portachiavi-non-allineato", v0 = e.message)));
    }
    Ok(())
}

/// Cancels the pending link request.
///
/// Clears the pending state; the polling task notices and stops. Answers `204 No Content`.
async fn cancel(State(st): State<AppState>) -> Result<StatusCode, ApiError> {
    *st.link.pending() = None;
    Ok(StatusCode::NO_CONTENT)
}

/// The server and its link key, loaded from the saved link.
///
/// Returns 409 `not_linked` when the app is not linked, or 409 `key_missing` when the link
/// exists but its key cannot be loaded any more (keyring closed, entry or file gone).
/// On success it returns the saved [`Link`] and a ready [`Remote`].
pub(crate) async fn remote_of(st: &AppState) -> Result<(Link, Remote), ApiError> {
    let ls = Arc::clone(&st.link);
    let (link, key) = blocking(move || {
        let link = ls.link();
        let key = link.as_ref().map(|l| ls.load_key(l));
        (link, key)
    })
    .await?;
    let link = link.ok_or_else(|| ApiError::new(StatusCode::CONFLICT, "not_linked", cs_i18n::tr!("web-app-non-collegata-server")))?;
    let key = match key {
        Some(Ok(k)) => k,
        Some(Err(why)) => {
            return Err(ApiError::new(StatusCode::CONFLICT, "key_missing", format!("{} ({why})", cs_i18n::tr!("web-chiave-collegamento-non-trova-piu"))))
        }
        None => return Err(ApiError::new(StatusCode::CONFLICT, "key_missing", cs_i18n::tr!("web-chiave-collegamento-non-trova-piu"))),
    };
    let remote = Remote::new(&link.server, Some(key))?;
    Ok((link, remote))
}

/// Tests the link by asking the server for its sync status.
///
/// Loads the link via [`remote_of`], asks `GET /api/sync/stato` and returns the quota, the
/// used space and the number of spaces, to show the user.
async fn check(State(st): State<AppState>) -> Result<Json<Value>, ApiError> {
    let (_, remote) = remote_of(&st).await?;
    let (s, v) = remote.json(remote.req(reqwest::Method::GET, "/api/sync/stato")).await?;
    if !s.is_success() {
        return Err(remote.failed(s, &v));
    }
    Ok(Json(json!({ "quota": v["quota"], "usato": v["usato"], "spazi": v["spazi"].as_array().map_or(0, Vec::len) })))
}

/// Unlinks: the key is revoked on the server (when it responds) and forgotten here.
///
/// Revokes the API key via `DELETE /api/account/keys/{id}` (best effort: a 401 counts as
/// revoked too, since the server no longer recognizes the device) and then forgets the key,
/// the signing seed and the link on this computer, clears the device name and the notes.
/// Returns `{"revocata": bool}`.
async fn unlink(State(st): State<AppState>) -> Result<Json<Value>, ApiError> {
    let mut revoked = false;
    if let Ok((link, remote)) = remote_of(&st).await {
        let path = format!("/api/account/keys/{}", link.chiave_id);
        if let Ok((s, _)) = remote.json(remote.req(reqwest::Method::DELETE, &path)).await {
            revoked = s.is_success() || s == StatusCode::UNAUTHORIZED;
        }
    }
    let ls = Arc::clone(&st.link);
    blocking(move || ls.forget()).await?;
    crate::firme::forget(&st);
    st.core().set_device_name(None);
    st.link.note(None);
    tracing::info!(revocata = revoked, "app scollegata dal server");
    Ok(Json(json!({ "revocata": revoked })))
}

/// Route handler that aligns the keyring and returns the outcome.
///
/// Runs [`align_keyring`] (with its single-alignment lock) and answers `{"esito": …}`.
async fn align_keyring_route(State(st): State<AppState>) -> Result<Json<Value>, ApiError> {
    let esito = align_keyring(&st).await?;
    Ok(Json(json!({ "esito": esito })))
}

/// After a keyring change on this computer (created, password, recovery): if the app is
/// linked, the keyring is pushed to the server.
///
/// Runs [`align_keyring`] in a spawned task; a failure is only logged and shown in the note,
/// never propagated — the caller is a UI action, not an API route.
pub(crate) fn keyring_changed(st: &AppState) {
    let st = st.clone();
    tokio::spawn(async move {
        if st.link.link().is_none() {
            return;
        }
        if let Err(e) = align_keyring(&st).await {
            tracing::warn!("portachiavi non portato sul server: {}", e.message);
            st.link.note(Some(cs_i18n::tr!("web-portachiavi-non-allineato", v0 = e.message)));
        }
    });
}

/// Aligns this computer's keyring with the one on the server and publishes the public key,
/// one alignment at a time. Outcomes: `nessuno`, `caricato`, `scaricato`, `uguale`,
/// `diverso` (two different keyrings: nothing is touched, the user is offered to adopt the
/// server one via `adopt_keyring_route`), `rifiutato` (the server's keyring is not
/// authentic: ours is uploaded again) and `in_attesa` (it is set aside until the password verifies it).
///
/// Two concurrent alignments would both upload on the same base revision and the second would
/// conflict, so a static mutex serializes them; the second starts from the state the first
/// left behind.
pub(crate) async fn align_keyring(st: &AppState) -> Result<String, ApiError> {
    // Un allineamento alla volta: due insieme (all'apertura del portachiavi e dal dialogo)
    // caricherebbero sulla stessa versione, e il secondo avrebbe un conflitto. Il secondo
    // parte dallo stato lasciato dal primo.
    /// Held for the whole alignment: one at a time.
    static ALIGN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = ALIGN.lock().await;
    align_keyring_now(st).await
}

/// The actual keyring alignment, without the single-alignment lock.
///
/// Downloads the server keyring (with its ETag revision), decides which side wins
/// (none/upload/download/equal/different) according to id and revision, publishes the public
/// key, saves the updated link revision and sets the user-facing note. Callers should go
/// through [`align_keyring`] to serialize runs.
async fn align_keyring_now(st: &AppState) -> Result<String, ApiError> {
    let (mut link, remote) = remote_of(st).await?;
    let local = st.crypto.keyring();
    let resp = remote.req(reqwest::Method::GET, "/api/sync/portachiavi").send().await.map_err(|e| remote_err(&remote.base, e))?;
    let server: Option<(u64, Keyring)> = match resp.status().as_u16() {
        404 => None,
        200 => {
            let rev = resp
                .headers()
                .get(reqwest::header::ETAG)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim_matches('"').parse().ok())
                .unwrap_or(0);
            let text = resp.text().await.map_err(|e| remote_err(&remote.base, e))?;
            let kr = Keyring::from_json(&text)
                .map_err(|e| ApiError::new(StatusCode::BAD_GATEWAY, "server_error", cs_i18n::tr!("web-portachiavi-sul-server-illeggibile", e = e)))?;
            Some((rev, kr))
        }
        s => {
            let status = StatusCode::from_u16(s).unwrap_or(StatusCode::BAD_GATEWAY);
            let v: Value = resp.json().await.unwrap_or(Value::Null);
            return Err(remote.failed(status, &v));
        }
    };
    let upload = |base: u64, kr: Keyring| {
        let remote = remote.clone();
        async move {
            let (s, v) = remote
                .json(
                    remote
                        .req(reqwest::Method::PUT, &format!("/api/sync/portachiavi?base={base}"))
                        .header(reqwest::header::CONTENT_TYPE, "application/json")
                        .body(kr.to_json()),
                )
                .await?;
            if !s.is_success() {
                return Err(remote.failed(s, &v));
            }
            Ok::<u64, ApiError>(v["rev"].as_u64().unwrap_or(0))
        }
    };
    let esito = match (local.clone(), server) {
        (None, None) => "nessuno",
        (Some(l), None) => {
            link.portachiavi_rev = upload(0, l).await?;
            "caricato"
        }
        (None, Some((rev, s))) => {
            st.crypto.install_keyring(s)?;
            link.portachiavi_rev = rev;
            "scaricato"
        }
        (Some(l), Some((rev, s))) if l.id != s.id => {
            let _ = rev;
            "diverso"
        }
        (Some(l), Some((rev, s))) => {
            if l.to_json() == s.to_json() {
                link.portachiavi_rev = rev;
                "uguale"
            } else if link.portachiavi_rev == rev {
                // Il server non è cambiato dall'ultima volta: vale quello di questo computer.
                link.portachiavi_rev = upload(rev, l).await?;
                "caricato"
            } else {
                // Cambiato altrove (password nuova da un altro computer): vale quello del server,
                // ma solo se è autenticato con la chiave principale (revisione di sicurezza del 30
                // novembre 2026, N1). Se no, sul server torna il nostro; con il portachiavi
                // chiuso si decide alla prossima apertura.
                match st.crypto.offer_keyring(s)? {
                    Offerto::Installato => {
                        link.portachiavi_rev = rev;
                        "scaricato"
                    }
                    Offerto::Rifiutato => {
                        link.portachiavi_rev = upload(rev, l).await?;
                        "rifiutato"
                    }
                    Offerto::InAttesa => "in_attesa",
                }
            }
        }
    };
    // La chiave pubblica, per la condivisione (fase 10.8).
    if let Some(kr) = st.crypto.keyring().filter(|_| esito != "diverso") {
        let key = base64::engine::general_purpose::STANDARD.encode(kr.public_key().bytes());
        let (s, v) = remote
            .json(remote.req(reqwest::Method::PUT, "/api/sync/chiave-pubblica").json(&json!({ "alg": "x-wing", "chiave": key })))
            .await?;
        if !s.is_success() {
            return Err(remote.failed(s, &v));
        }
    }
    let ls = Arc::clone(&st.link);
    let l2 = link.clone();
    blocking(move || ls.save_link(&l2)).await??;
    st.link.note(Some(
        match esito {
            "nessuno" => cs_i18n::tr!("web-nessun-portachiavi-ancora-nascera-primo"),
            "caricato" => cs_i18n::tr!("web-portachiavi-questo-computer-conservato-cifrato"),
            "scaricato" => cs_i18n::tr!("web-portachiavi-arrivato-dal-server-apre"),
            "uguale" => cs_i18n::tr!("web-portachiavi-stesso-qui-sul-server"),
            "rifiutato" => cs_i18n::tr!("web-portachiavi-server-non-autenticato"),
            "in_attesa" => cs_i18n::tr!("web-portachiavi-server-in-attesa"),
            _ => cs_i18n::tr!("web-questo-computer-ha-portachiavi-diverso"),
        }
        .to_owned(),
    ));
    st.link.keyring_conflict.store(esito == "diverso", std::sync::atomic::Ordering::Relaxed);
    tracing::info!(esito, "portachiavi allineato con il server");
    Ok(esito.to_owned())
}

/// The body of an adopt-keyring request: how to unlock the server keyring.
#[derive(Deserialize)]
struct AdoptBody {
    /// The password of the keyring that is on the server.
    #[serde(default)]
    password: String,
    /// Or, when that password is not remembered, its recovery key, together with a new
    /// keyring password (which then applies on every computer).
    #[serde(default)]
    chiave_recupero: String,
    /// The new keyring password (used with the recovery key).
    #[serde(default)]
    nuova_password: String,
    /// The new password repeated, to catch typos.
    #[serde(default)]
    nuova_password2: String,
}

/// Adopts the server keyring when the two differ. Adds the server keyring slot to the local
/// encrypted spaces (and to the sync keys of the spaces kept in clear), sets the local keyring aside
/// (`portachiavi.precedente.json`) and starts using the server one. Requires the local
/// keyring open and the server keyring password, or its recovery key plus a new password:
/// then the keyring is pushed back to the server with the new password for the other computers.
///
/// The local keyring must be open (423 `keyring_locked` otherwise) and the server must have a
/// keyring (409 `no_server_keyring`). When the keyrings already match it does nothing and
/// answers `{"esito": "uguale"}`. On success every encrypted space of this computer gets the
/// server keyring slot, the sync keys get it too, the local keyring is saved aside, and the
/// sync worker is woken. The response reports how many encrypted/clear spaces were converted
/// and how many failed.
async fn adopt_keyring_route(State(st): State<AppState>, Json(b): Json<AdoptBody>) -> Result<Json<Value>, ApiError> {
    let (mut link, remote) = remote_of(&st).await?;
    let (old_mk, old_kid) = st
        .crypto
        .master()
        .ok_or_else(|| ApiError::new(StatusCode::LOCKED, "keyring_locked", cs_i18n::tr!("web-apri-prima-portachiavi-questo-computer")))?;
    let resp = remote.req(reqwest::Method::GET, "/api/sync/portachiavi").send().await.map_err(|e| remote_err(&remote.base, e))?;
    if !resp.status().is_success() {
        return Err(ApiError::new(StatusCode::CONFLICT, "no_server_keyring", cs_i18n::tr!("web-sul-server-non-c-portachiavi")));
    }
    let rev = resp
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim_matches('"').parse().ok())
        .unwrap_or(0);
    let text = resp.text().await.map_err(|e| remote_err(&remote.base, e))?;
    let server_kr = Keyring::from_json(&text).map_err(internal)?;
    if server_kr.id == old_kid {
        return Ok(Json(json!({ "esito": "uguale" })));
    }
    let recovered = !b.chiave_recupero.trim().is_empty();
    let (server_kr, new_mk) = if recovered {
        crate::cifratura::check_new_password(&b.nuova_password, &b.nuova_password2)?;
        let (mut kr, text, pw) = (server_kr, b.chiave_recupero, b.nuova_password);
        blocking(move || -> Result<_, ApiError> {
            let recovery = RecoveryKey::parse(&text).map_err(|e| ApiError::bad_request(e.to_string()))?;
            let mk = kr.unlock_with_recovery(&recovery).map_err(|_| {
                ApiError::new(StatusCode::BAD_REQUEST, "wrong_password", cs_i18n::tr!("web-chiave-recupero-non-apre-portachiavi"))
            })?;
            kr.change_password(&mk, &pw).map_err(internal)?;
            Ok((kr, mk))
        })
        .await??
    } else {
        let (kr, pw) = (server_kr.clone(), b.password);
        let mk = blocking(move || kr.unlock(&pw))
            .await?
            .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "wrong_password", cs_i18n::tr!("web-password-portachiavi-server-sbagliata")))?;
        (server_kr, mk)
    };
    let new_kid = server_kr.id;

    // Gli spazi cifrati di qui: lo slot del portachiavi del server.
    let core = st.core();
    let (mk2, nmk2) = (old_mk.clone(), new_mk.clone());
    let (spaces, failed) = blocking(move || {
        let (mut done, mut failed) = (0usize, Vec::new());
        for meta in core.list_spaces(&cs_core::Actor::local()).unwrap_or_default() {
            let Some(c) = &meta.cifratura else { continue };
            let dek = if core.is_space_unlocked(meta.id) {
                core.space_key(meta.id).ok()
            } else {
                c.slots.open_with_keyring(meta.id, &mk2, old_kid).ok()
            };
            match dek.map(|dek| core.add_keyring_slot(meta.id, dek, &nmk2, new_kid)) {
                Some(Ok(())) => done += 1,
                _ => failed.push(meta.id),
            }
        }
        (done, failed)
    })
    .await?;
    let plain = crate::sincro::add_keyring_to_sync_slots(&st, &link, &new_mk, new_kid);

    // Il portachiavi di qui si mette da parte; si usa quello del server, già aperto.
    let dir = st.link.dir().to_path_buf();
    if let Some(old) = st.crypto.keyring() {
        let _ = old.save(&dir.join("portachiavi.precedente.json"));
    }
    st.crypto.install_keyring(server_kr)?;
    st.crypto.set_master(new_mk);
    link.portachiavi_rev = rev;
    let ls = Arc::clone(&st.link);
    let l2 = link.clone();
    blocking(move || ls.save_link(&l2)).await??;
    st.link.note(Some(
        if recovered {
            cs_i18n::tr!("web-questo-computer-usa-ora-portachiavi")
        } else {
            cs_i18n::tr!("web-questo-computer-usa-ora-portachiavi-2")
        },
    ));
    st.link.keyring_conflict.store(false, std::sync::atomic::Ordering::Relaxed);
    if recovered {
        // La password nuova: il portachiavi torna sul server.
        keyring_changed(&st);
    }
    st.sincro.wake();
    tracing::info!(spazi_cifrati = spaces, spazi_in_chiaro = plain, non_riusciti = failed.len(), "passato al portachiavi del server");
    Ok(Json(json!({ "esito": "adottato", "spazi_cifrati": spaces, "spazi_in_chiaro": plain, "non_riusciti": failed })))
}

#[cfg(test)]
mod tests {
    use super::confirm_url;

    /// The typed address wins; the server's only to go from `http` to `https`.
    #[test]
    fn indirizzo_della_conferma() {
        let vecchio = "https://vecchio.esempio.it/collega?codice=AB-12";
        assert_eq!(confirm_url("https://nuovo.esempio.it", vecchio, "AB-12"), "https://nuovo.esempio.it/collega?codice=AB-12");
        assert_eq!(confirm_url("http://192.168.1.5:4321", vecchio, "AB-12"), vecchio);
    }
}
