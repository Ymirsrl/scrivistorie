//! Encrypted spaces in the app (phase 10.5): the user's keyring, opening and locking spaces,
//! and the automatic lock.
//!
//! The keyring (`portachiavi.json`) lives in the app's configuration directory, not in a
//! workspace folder: it belongs to the user and opens the encrypted spaces of all their
//! folders. It is created at the first encrypted space, together with the recovery key to
//! print. The master key stays in memory as long as at least one encrypted space is open;
//! when the last one locks (by hand, or after 10 minutes without activity) the key is
//! dropped and the password is asked again.
//!
//! Encrypted spaces exist only in the app: in server mode these APIs are not present
//! (`docs/fase10-piano.md` §6.11).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use cs_core::Actor;
use cs_crypto::{Keyring, MasterKey, RecoveryKey};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::routes::blocking;
use crate::{ApiError, AppState};

/// Minutes of inactivity after which an encrypted space locks itself automatically.
pub const IDLE_MINUTES: u64 = 10;

/// Minimum length of the keyring password, imposed on creation and on every change.
pub const MIN_PASSWORD: usize = cs_crypto::MIN_PASSWORD;

/// The mutex-guarded state of the encryption module, accessed through [`CryptoState::lock`].
#[derive(Default)]
struct Inner {
    /// The installed keyring, if one exists (loaded from disk at start). It is only replaced,
    /// never held `None` once a keyring has been created.
    keyring: Option<Keyring>,
    /// The master key derived from the password, present while the keyring is open.
    mk: Option<MasterKey>,
    /// Last activity `Instant` per open encrypted space, used by the automatic lock.
    activity: HashMap<Uuid, Instant>,
}

/// The app's encryption state: where the keyring lives, the auto-lock idle time and the
/// guarded [`Inner`] state.
pub struct CryptoState {
    /// Where the keyring (`portachiavi.json`) is stored, in the config directory.
    path: PathBuf,
    /// How long an open encrypted space can stay inactive before locking itself.
    idle: Duration,
    /// The guarded mutable state ([`Inner`]).
    inner: Mutex<Inner>,
}

impl CryptoState {
    /// The encryption state for the keyring at `path` (usually
    /// `<config-directory>/portachiavi.json`).
    ///
    /// The keyring is loaded from disk; an unreadable or corrupted file is logged and the
    /// keyring counts as missing: the app starts anyway, with the encrypted spaces locked.
    pub fn new(path: PathBuf) -> CryptoState {
        let keyring = match Keyring::load(&path) {
            Ok(k) => k,
            Err(e) => {
                tracing::error!(file = %path.display(), "portachiavi illeggibile: {e}");
                None
            }
        };
        CryptoState { path, idle: Duration::from_secs(IDLE_MINUTES * 60), inner: Mutex::new(Inner { keyring, ..Default::default() }) }
    }

    /// Marks the keyring as open using an already-derived master key; used when switching to
    /// the keyring of the linked account. Leaves the activity timers alone.
    pub(crate) fn set_master(&self, mk: MasterKey) {
        self.lock().mk = Some(mk);
    }

    /// A clone of this computer's keyring, if any; used when the keyring must be shared with
    /// the server or written into a git archive.
    pub(crate) fn keyring(&self) -> Option<Keyring> {
        self.lock().keyring.clone()
    }

    /// Replaces the installed keyring with another one (from the server, from an archive),
    /// saving the replaced keyring aside in `portachiavi.precedenti/` (the last five copies).
    ///
    /// The open master key stays valid only when the new keyring has the same id; otherwise it
    /// is dropped, so the spaces stay locked until the password is asked again. Any pending
    /// server keyring is removed.
    pub(crate) fn install_keyring(&self, kr: Keyring) -> Result<(), ApiError> {
        let io = |e: String| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e);
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| io(e.to_string()))?;
        }
        if let Some(old) = self.keyring().filter(|old| *old != kr) {
            self.backup(&old).map_err(io)?;
        }
        kr.save(&self.path).map_err(|e| io(e.to_string()))?;
        let _ = std::fs::remove_file(self.pending_path());
        let mut g = self.lock();
        if g.keyring.as_ref().is_some_and(|k| k.id != kr.id) {
            g.mk = None;
        }
        g.keyring = Some(kr);
        Ok(())
    }

    /// Saves a copy of the keyring being replaced into `portachiavi.precedenti/` (timestamped,
    /// pruned to the last five).
    ///
    /// A failure here (or a hostile server) must not leave the user without the keyring that
    /// opened their spaces, which is why the copy is written before the new keyring is
    /// installed.
    fn backup(&self, old: &Keyring) -> Result<(), String> {
        let dir = self.path.with_file_name("portachiavi.precedenti");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or_default();
        old.save(&dir.join(format!("{ms:015}.json"))).map_err(|e| e.to_string())?;
        let mut all: Vec<PathBuf> = std::fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).collect();
        all.sort();
        while all.len() > 5 {
            let _ = std::fs::remove_file(all.remove(0));
        }
        Ok(())
    }

    /// Where a keyring offered by the server is put aside while the local one is closed,
    /// pending the next unlock.
    fn pending_path(&self) -> PathBuf {
        self.path.with_file_name("portachiavi.server.json")
    }

    /// The keyring arrived from the server, if one is currently waiting to be decided.
    fn pending(&self) -> Option<Keyring> {
        Keyring::load(&self.pending_path()).ok().flatten()
    }

    /// Considers a keyring from the server that has the same id as the local one but differs
    /// (a new password set on another computer, or a lying server — security review of
    /// 30 November 2026, N1).
    ///
    /// A server keyring older than the local one is refused outright, and so is one that is
    /// not authenticated with the local master key ([`Keyring::verify`]). While the keyring is
    /// open a valid keyring is installed immediately; while it is closed it cannot be
    /// verified, so it is set aside and decided at the next unlock
    /// ([`CryptoState::unlock_with`]).
    pub(crate) fn offer_keyring(&self, kr: Keyring) -> Result<Offerto, ApiError> {
        let mk = self.lock().mk.clone();
        // Autentico ma più vecchio di quello di qui (il server rimanda quello con la password di
        // prima): no (verifica delle correzioni del 30 novembre 2026, 1.2).
        if self.keyring().is_some_and(|local| kr.versione < local.versione) {
            tracing::warn!(server = kr.versione, qui = self.keyring().map(|k| k.versione), "il portachiavi sul server è più vecchio di quello di qui: non si installa");
            let _ = std::fs::remove_file(self.pending_path());
            return Ok(Offerto::Rifiutato);
        }
        match mk {
            Some(mk) if kr.verify(&mk) => {
                self.install_keyring(kr)?;
                Ok(Offerto::Installato)
            }
            Some(_) => {
                tracing::warn!("il portachiavi sul server non è autenticato con la chiave principale di qui: non si installa");
                let _ = std::fs::remove_file(self.pending_path());
                Ok(Offerto::Rifiutato)
            }
            None => {
                kr.save(&self.pending_path()).map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?;
                Ok(Offerto::InAttesa)
            }
        }
    }

    /// Opens the keyring by calling `open` (with the password or the recovery key) and, when a
    /// pending server keyring is present, decides on it.
    ///
    /// If the local keyring does not open but the pending one does (the password changed on
    /// another computer), the pending one wins, provided it can be authenticated and yields
    /// the same master key. An old keyring without a `mac` is sealed here so future
    /// verifications work. Errors when there is no keyring at all, or when the open fails and
    /// nothing else can open the keyring.
    ///
    /// Returns the keyring in use, the master key, and whether this keyring (or the decision
    /// on the server one) must be re-aligned with the server.
    pub(crate) fn unlock_with(&self, open: impl Fn(&Keyring) -> cs_crypto::Result<MasterKey>) -> Result<(Keyring, MasterKey, bool), ApiError> {
        let local = self.keyring().ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "no_keyring", cs_i18n::tr!("web-non-c-portachiavi")))?;
        let pending = self.pending().filter(|p| p.id == local.id && p.versione >= local.versione);
        match open(&local) {
            Ok(mk) => {
                if let Some(p) = pending {
                    if p.verify(&mk) {
                        tracing::info!("il portachiavi arrivato dal server è autenticato: si usa");
                        self.install_keyring(p.clone())?;
                        return Ok((p, mk, false));
                    }
                    tracing::warn!("il portachiavi arrivato dal server non è autenticato con la chiave principale: scartato");
                    let _ = std::fs::remove_file(self.pending_path());
                    return Ok((local, mk, true));
                }
                if local.mac.is_none() {
                    let mut sealed = local;
                    sealed.seal(&mk);
                    sealed.save(&self.path).map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?;
                    self.lock().keyring = Some(sealed.clone());
                    return Ok((sealed, mk, true));
                }
                Ok((local, mk, false))
            }
            Err(e) => {
                if let Some(p) = pending {
                    // La stessa chiave principale: la coppia di qui si apre con lei.
                    if let Ok(mk) = open(&p).map_err(|_| ()).and_then(|mk| if p.verify(&mk) && local.user_keys(&mk).is_ok() { Ok(mk) } else { Err(()) }) {
                        tracing::info!("aperto con il portachiavi arrivato dal server (password cambiata su un altro computer)");
                        self.install_keyring(p.clone())?;
                        return Ok((p, mk, false));
                    }
                }
                Err(crypt(e))
            }
        }
    }

    /// Returns the same state with a different auto-lock idle time; used by tests to shorten
    /// the idle period.
    pub fn with_idle(mut self, idle: Duration) -> CryptoState {
        self.idle = idle;
        self
    }

    /// Locks the inner state, recovering from a poisoned mutex (a panicked holder) by taking
    /// over its contents.
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The master key, when the keyring is open, with the id of the keyring it belongs to;
    /// `None` while the keyring is closed.
    pub(crate) fn master(&self) -> Option<(MasterKey, Uuid)> {
        let g = self.lock();
        Some((g.mk.clone()?, g.keyring.as_ref()?.id))
    }

    /// Records activity on a space, postponing its automatic lock; ignored while the keyring
    /// is closed, when no timers are kept.
    pub fn touch(&self, space: Uuid) {
        let mut g = self.lock();
        if g.mk.is_some() {
            g.activity.insert(space, Instant::now());
        }
    }

    /// Drops the master key and all the activity timers: the keyring is closed and the
    /// password will be asked again.
    fn forget_master(&self) {
        let mut g = self.lock();
        g.mk = None;
        g.activity.clear();
    }
}

/// How the offer of a server keyring went ([`CryptoState::offer_keyring`]).
pub(crate) enum Offerto {
    /// The keyring was verified against the master key and installed right away.
    Installato,
    /// The keyring was refused (older, or not authenticated) and discarded.
    Rifiutato,
    /// The keyring was set aside, waiting for the next unlock to be decided.
    InAttesa,
}

impl Default for CryptoState {
    /// Default value: the keyring in the app's configuration directory
    /// (`<config>/portachiavi.json`).
    fn default() -> Self {
        CryptoState::new(crate::config::config_dir().join(cs_crypto::KEYRING_FILE))
    }
}

/// Builds the routes for the keyring (`/api/portachiavi*`) and for the per-space encrypt,
/// decrypt, open, lock and password endpoints, all mounted on the app's router.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/portachiavi", get(keyring_status).post(create_keyring))
        .route("/api/portachiavi/apri", post(open_keyring))
        .route("/api/portachiavi/recupera", post(recover_keyring))
        .route("/api/portachiavi/password", post(change_password))
        .route("/api/portachiavi/nuovo-recupero", post(new_recovery))
        .route("/api/portachiavi/blocca", post(lock_everything))
        .route("/api/spaces/{space}/apri", post(unlock_space))
        .route("/api/spaces/{space}/blocca", post(lock_space))
        .route("/api/spaces/{space}/cifra", post(encrypt_space))
        .route("/api/spaces/{space}/decifra", post(decrypt_space))
        .route("/api/spaces/{space}/password", post(space_password))
}

/// The error returned when a request needs the master key but the keyring is closed: `423
/// Locked` with kind `keyring_locked` and the translated message asking for the password.
fn keyring_locked() -> ApiError {
    ApiError::new(StatusCode::LOCKED, "keyring_locked", cs_i18n::tr!("web-portachiavi-chiuso-serve-sua-password"))
}

/// Maps a [`cs_crypto::CryptoError`] to a user-facing [`ApiError`]: a wrong password becomes
/// `400 wrong_password`, a recovery-key problem an `invalid` carrying its message, and
/// anything else a generic `400 invalid`.
fn crypt(e: cs_crypto::CryptoError) -> ApiError {
    match e {
        cs_crypto::CryptoError::WrongPassword => ApiError::new(StatusCode::BAD_REQUEST, "wrong_password", cs_i18n::tr!("web-password-sbagliata")),
        cs_crypto::CryptoError::Recovery(m) => ApiError::new(StatusCode::BAD_REQUEST, "invalid", m),
        other => ApiError::new(StatusCode::BAD_REQUEST, "invalid", other.to_string()),
    }
}

/// Runs a CPU-bound closure on the blocking pool so the router stays responsive; a panic in
/// the pool is reported as `500 internal`.
async fn spawn<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, ApiError> {
    cs_i18n::spawn_blocking(f).await.map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))
}

/// Validates a keyring password: the two fields must match and be at least [`MIN_PASSWORD`]
/// characters. On failure returns `400 invalid` with the translated reason.
pub(crate) fn check_new_password(p: &str, p2: &str) -> Result<(), ApiError> {
    if p != p2 {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "invalid", cs_i18n::tr!("web-due-password-non-coincidono-2")));
    }
    if p.chars().count() < MIN_PASSWORD {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid",
            cs_i18n::tr!("web-password-portachiavi-deve-avere-almeno", MIN_PASSWORD = MIN_PASSWORD),
        ));
    }
    Ok(())
}

// --- portachiavi ------------------------------------------------------------------------

/// The status reported by `GET /api/portachiavi`: whether a keyring exists, is open, and the
/// related details shown in the app's keyring dialog.
#[derive(Serialize)]
struct KeyringStatus {
    /// Whether a keyring exists.
    esiste: bool,
    /// Whether it is open (the master key is in memory).
    aperto: bool,
    /// Fingerprint of the public key (for sharing, later).
    impronta: Option<String>,
    /// Minutes of inactivity before the encrypted spaces lock by themselves.
    blocco_minuti: u64,
    /// The minimum password length, shown in the dialog.
    min_password: usize,
    /// The encrypted spaces open in this folder.
    aperti: Vec<Uuid>,
    /// Where the keyring lives (this app's configuration directory).
    file: String,
    /// The account the app is linked to; the keyring is that account's.
    account: Option<String>,
    /// The server host the account is linked to.
    server: Option<String>,
}

/// `GET /api/portachiavi`: builds the keyring status ([`KeyringStatus`]) from the crypto state
/// and the current workspace. Never errors.
async fn keyring_status(State(st): State<AppState>) -> Result<Json<KeyringStatus>, ApiError> {
    let c = &st.crypto;
    let g = c.lock();
    Ok(Json(KeyringStatus {
        esiste: g.keyring.is_some(),
        aperto: g.mk.is_some(),
        impronta: g.keyring.as_ref().map(|k| k.public_key().fingerprint()),
        blocco_minuti: c.idle.as_secs() / 60,
        min_password: MIN_PASSWORD,
        aperti: st.workspace().map(|w| w.core.unlocked_spaces()).unwrap_or_default(),
        file: c.path.display().to_string(),
        account: st.link.link().map(|l| if l.utente.name.is_empty() { l.utente.username.clone() } else { format!("{} ({})", l.utente.username, l.utente.name) }),
        server: st.link.link().map(|l| l.server.split("://").nth(1).unwrap_or(&l.server).trim_end_matches('/').to_owned()),
    }))
}

// Password e chiave di recupero in `Zeroizing`: la memoria si azzera quando si buttano
// (revisione di sicurezza del 30 novembre 2026, B4).
/// The body of `POST /api/portachiavi`: the new password, typed twice.
#[derive(Deserialize)]
struct NewKeyring {
    /// The new password.
    password: Zeroizing<String>,
    /// The new password again, to check it was typed correctly.
    password2: Zeroizing<String>,
}

/// The answer carrying a freshly issued recovery key.
#[derive(Serialize)]
struct RecoveryAnswer {
    /// The recovery key, to be shown only once so the user can print or copy it.
    chiave_recupero: Zeroizing<String>,
}

/// `POST /api/portachiavi`: creates the keyring at the first encrypted space with the given
/// password, saving it to disk and leaving it open. Errors `409 exists` when a keyring is
/// already there; returns the recovery key to print.
async fn create_keyring(State(st): State<AppState>, Json(b): Json<NewKeyring>) -> Result<Json<RecoveryAnswer>, ApiError> {
    check_new_password(&b.password, &b.password2)?;
    if st.crypto.lock().keyring.is_some() {
        return Err(ApiError::new(StatusCode::CONFLICT, "exists", cs_i18n::tr!("web-portachiavi-c-gia")));
    }
    let path = st.crypto.path.clone();
    let (kr, mk, recovery) = spawn(move || -> Result<_, ApiError> {
        let (kr, mk, recovery) = Keyring::create(&b.password).map_err(crypt)?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?;
        }
        kr.save(&path).map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?;
        Ok((kr, mk, recovery))
    })
    .await??;
    let shown = recovery.display();
    let mut g = st.crypto.lock();
    g.keyring = Some(kr);
    g.mk = Some(mk);
    tracing::info!("portachiavi creato");
    crate::collegamento::keyring_changed(&st);
    Ok(Json(RecoveryAnswer { chiave_recupero: shown }))
}

/// The body of the password-only endpoints: the keyring password.
#[derive(Deserialize)]
struct Password {
    /// The keyring password.
    password: Zeroizing<String>,
}

/// `POST /api/portachiavi/apri`: opens the keyring with its password, deciding as well on any
/// pending server keyring. Errors `404 no_keyring` when none exists, `400 wrong_password` for
/// a wrong password.
async fn open_keyring(State(st): State<AppState>, Json(b): Json<Password>) -> Result<StatusCode, ApiError> {
    if st.crypto.lock().keyring.is_none() {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "no_keyring", cs_i18n::tr!("web-non-c-ancora-portachiavi")));
    }
    let st2 = st.clone();
    let (_, mk, changed) = spawn(move || st2.crypto.unlock_with(|kr| kr.unlock(&b.password))).await??;
    st.crypto.lock().mk = Some(mk);
    if changed {
        crate::collegamento::keyring_changed(&st);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The body of `POST /api/portachiavi/recupera`: the recovery key and the new password, twice.
#[derive(Deserialize)]
struct Recover {
    /// The recovery key that opens the keyring.
    chiave_recupero: Zeroizing<String>,
    /// The new password.
    password: Zeroizing<String>,
    /// The new password again.
    password2: Zeroizing<String>,
}

/// `POST /api/portachiavi/recupera`: for a forgotten password, opens the keyring with the
/// recovery key and sets the new password on it. A recovery key that opens another keyring is
/// reported as `wrong_password`.
async fn recover_keyring(State(st): State<AppState>, Json(b): Json<Recover>) -> Result<StatusCode, ApiError> {
    check_new_password(&b.password, &b.password2)?;
    let path = st.crypto.path.clone();
    let st2 = st.clone();
    let (kr, mk) = spawn(move || -> Result<_, ApiError> {
        let recovery = RecoveryKey::parse(&b.chiave_recupero).map_err(crypt)?;
        let (mut kr, mk, _) = st2.crypto.unlock_with(|kr| kr.unlock_with_recovery(&recovery)).map_err(|e| {
            if e.error == "wrong_password" {
                ApiError::new(StatusCode::BAD_REQUEST, "wrong_password", cs_i18n::tr!("web-chiave-recupero-non-apre-questo"))
            } else {
                e
            }
        })?;
        kr.change_password(&mk, &b.password).map_err(crypt)?;
        kr.save(&path).map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?;
        Ok((kr, mk))
    })
    .await??;
    let mut g = st.crypto.lock();
    g.keyring = Some(kr);
    g.mk = Some(mk);
    tracing::info!("password del portachiavi reimpostata con la chiave di recupero");
    crate::collegamento::keyring_changed(&st);
    Ok(StatusCode::NO_CONTENT)
}

/// The body of `POST /api/portachiavi/password`: the old password plus the new one, twice.
#[derive(Deserialize)]
struct ChangePassword {
    /// The current password, to authenticate the change.
    vecchia: Zeroizing<String>,
    /// The new password.
    password: Zeroizing<String>,
    /// The new password again.
    password2: Zeroizing<String>,
}

/// `POST /api/portachiavi/password`: changes the keyring password, requiring the old one.
async fn change_password(State(st): State<AppState>, Json(b): Json<ChangePassword>) -> Result<StatusCode, ApiError> {
    check_new_password(&b.password, &b.password2)?;
    let path = st.crypto.path.clone();
    let st2 = st.clone();
    let kr = spawn(move || -> Result<_, ApiError> {
        let (mut kr, mk, _) = st2.crypto.unlock_with(|kr| kr.unlock(&b.vecchia))?;
        kr.change_password(&mk, &b.password).map_err(crypt)?;
        kr.save(&path).map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?;
        Ok(kr)
    })
    .await??;
    st.crypto.lock().keyring = Some(kr);
    crate::collegamento::keyring_changed(&st);
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/portachiavi/nuovo-recupero`: issues a new recovery key (the old one stops
/// working); the password is required. Returns the new key to show once.
async fn new_recovery(State(st): State<AppState>, Json(b): Json<Password>) -> Result<Json<RecoveryAnswer>, ApiError> {
    let path = st.crypto.path.clone();
    let st2 = st.clone();
    let (kr, shown) = spawn(move || -> Result<_, ApiError> {
        let (mut kr, mk, _) = st2.crypto.unlock_with(|kr| kr.unlock(&b.password))?;
        let r = kr.new_recovery(&mk);
        kr.save(&path).map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?;
        Ok((kr, r.display()))
    })
    .await??;
    st.crypto.lock().keyring = Some(kr);
    crate::collegamento::keyring_changed(&st);
    Ok(Json(RecoveryAnswer { chiave_recupero: shown }))
}

/// `POST /api/portachiavi/blocca`: locks every open encrypted space and drops the master key.
async fn lock_everything(State(st): State<AppState>) -> Result<StatusCode, ApiError> {
    lock_all(&st).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Locks every space in the current workspace (on the blocking pool) and drops the master
/// key; also used at exit.
pub(crate) async fn lock_all(st: &AppState) {
    if let Some(ws) = st.workspace() {
        let core = std::sync::Arc::clone(&ws.core);
        let _ = cs_i18n::spawn_blocking(move || core.lock_all()).await;
    }
    st.crypto.forget_master();
}

// --- spazi ------------------------------------------------------------------------------

/// The optional body of `POST /api/spaces/{space}/apri`.
#[derive(Deserialize, Default)]
struct UnlockBody {
    /// The space's own password, for a space that is not in the keyring (copied from another
    /// computer): opened this way, the space is adopted into the keyring when that one is open.
    #[serde(default)]
    password: Option<Zeroizing<String>>,
}

/// `POST /api/spaces/{space}/apri`: unlocks an encrypted space, either with the space's own
/// password (adopting it into the keyring when open) or with the keyring slot of the current
/// master key; spaces shared by other people open with their «user» slot. Errors
/// `keyring_locked` when the keyring is closed and no password is given.
async fn unlock_space(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
    body: Option<Json<UnlockBody>>,
) -> Result<StatusCode, ApiError> {
    let body = body.map(|Json(b)| b).unwrap_or_default();
    let core = st.core();
    let master = st.crypto.master();
    match body.password.filter(|p| !p.is_empty()) {
        Some(pw) => {
            blocking(move || {
                core.unlock_space_with_password(&actor, space, &pw)?;
                if let Some((mk, kid)) = master {
                    if !core.in_keyring(space, kid)? {
                        if let Err(e) = core.adopt_space(&actor, space, &mk, kid) {
                            tracing::warn!(%space, "spazio aperto con la sua password, ma non messo nel portachiavi: {e}");
                        }
                    }
                }
                Ok::<_, cs_core::CoreError>(())
            })
            .await?;
        }
        None => {
            let (mk, kid) = master.ok_or_else(keyring_locked)?;
            let c = core.clone();
            let (inside, has_pw) = blocking(move || Ok::<_, cs_core::CoreError>((c.in_keyring(space, kid)?, c.has_space_password(space)?))).await?;
            if !inside {
                // Uno spazio condiviso con noi da un'altra persona: si apre con lo slot «utente».
                if let Some(dek) = crate::sincro::open_shared(&st, space) {
                    blocking(move || core.unlock_space_with_key(&actor, space, dek)).await?;
                    st.crypto.touch(space);
                    return Ok(StatusCode::NO_CONTENT);
                }
                let msg = if has_pw {
                    cs_i18n::tr!("web-questo-spazio-non-tuo-portachiavi")
                } else {
                    cs_i18n::tr!("web-questo-spazio-non-tuo-portachiavi-2")
                };
                return Err(ApiError::new(StatusCode::CONFLICT, if has_pw { "space_password" } else { "not_in_keyring" }, msg));
            }
            blocking(move || core.unlock_space(&actor, space, &mk, kid)).await?;
        }
    }
    st.crypto.touch(space);
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/spaces/{space}/blocca`: locks one encrypted space, dropping the master key when
/// no space is left unlocked.
async fn lock_space(State(st): State<AppState>, Path(space): Path<Uuid>) -> Result<StatusCode, ApiError> {
    let core = st.core();
    blocking(move || core.lock_space(space)).await?;
    if st.core().unlocked_spaces().is_empty() {
        st.crypto.forget_master();
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/spaces/{space}/cifra`: encrypts a space, re-encrypting its objects and media
/// with the space keys and re-sealing the existing AI dialogues. Returns the number of
/// objects encrypted.
async fn encrypt_space(State(st): State<AppState>, Extension(actor): Extension<Actor>, Path(space): Path<Uuid>) -> Result<Json<serde_json::Value>, ApiError> {
    let (mk, kid) = st.crypto.master().ok_or_else(keyring_locked)?;
    let core = st.core();
    let c = core.clone();
    let n = blocking(move || core.encrypt_space(&actor, space, &mk, kid)).await?;
    // I dialoghi dell'AI che c'erano già si chiudono in buste anche loro.
    crate::ai::ricifra_dialoghi(&st, space, None, c.space_key(space).ok());
    st.crypto.touch(space);
    tracing::info!(%space, oggetti = n, "spazio cifrato");
    Ok(Json(serde_json::json!({ "oggetti": n })))
}

/// `POST /api/spaces/{space}/decifra`: decrypts a space, re-writing its objects and media in
/// clear, and the AI dialogues too. Returns the number of objects decrypted.
async fn decrypt_space(State(st): State<AppState>, Extension(actor): Extension<Actor>, Path(space): Path<Uuid>) -> Result<Json<serde_json::Value>, ApiError> {
    let core = st.core();
    let old = core.space_key(space).ok();
    let n = blocking(move || core.decrypt_space(&actor, space)).await?;
    crate::ai::ricifra_dialoghi(&st, space, old, None);
    tracing::info!(%space, oggetti = n, "spazio decifrato");
    Ok(Json(serde_json::json!({ "oggetti": n })))
}

/// The body of `POST /api/spaces/{space}/password`: the space's extra password.
#[derive(Deserialize)]
struct SpacePassword {
    /// The new password; `null` removes the space's password.
    password: Option<String>,
}

/// `POST /api/spaces/{space}/password`: sets (or removes, with `null`) the extra password of
/// an encrypted space, refusing passwords shorter than [`MIN_PASSWORD`].
async fn space_password(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
    Json(b): Json<SpacePassword>,
) -> Result<StatusCode, ApiError> {
    if let Some(p) = &b.password {
        if p.chars().count() < MIN_PASSWORD {
            return Err(ApiError::new(StatusCode::BAD_REQUEST, "invalid", cs_i18n::tr!("web-almeno-caratteri", MIN_PASSWORD = MIN_PASSWORD)));
        }
    }
    let core = st.core();
    blocking(move || core.set_space_password(&actor, space, b.password.as_deref())).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Creates an encrypted space (called by `POST /api/spaces` with `"cifrato": true`), requiring
/// an open keyring for the space keys, and marks the space as active. Returns the new space's
/// metadata.
pub(crate) async fn create_encrypted(st: &AppState, actor: Actor, name: String) -> Result<cs_store::SpaceMeta, ApiError> {
    let (mk, kid) = st.crypto.master().ok_or_else(keyring_locked)?;
    let core = st.core();
    let meta = blocking(move || core.create_encrypted_space(&actor, &name, &mk, kid)).await?;
    st.crypto.touch(meta.id);
    Ok(meta)
}

// --- attività e blocco automatico -------------------------------------------------------

/// The id of the space mentioned in a path (`/api/spaces/<id>/…`, `/ui/spaces/<id>/…`,
/// `/s/<id>`), if any; `None` for other paths or unparsable ids.
fn space_in_path(path: &str) -> Option<Uuid> {
    let rest = path.strip_prefix("/api/spaces/").or_else(|| path.strip_prefix("/ui/spaces/")).or_else(|| path.strip_prefix("/s/"))?;
    Uuid::parse_str(rest.split('/').next()?).ok()
}

/// Middleware run on every request: a request touching a space postpones that space's
/// auto-lock, and while an encrypted space is open the browser must not cache responses
/// (names, titles, texts) — static files and keyring responses are handled separately. (AI in
/// encrypted spaces: sealed dialogues and user consent, in `ai.rs`.)
pub(crate) async fn track_activity(
    State(st): State<AppState>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let path = req.uri().path().to_owned();
    // Con uno spazio cifrato aperto nessuna risposta va nella cache del browser (nomi, titoli,
    // testi); i file statici sì.
    // Le risposte del portachiavi (la chiave di recupero) neanche, sempre.
    let open = !path.starts_with("/static/")
        && (path.starts_with("/api/portachiavi") || st.workspace().is_some_and(|w| !w.core.unlocked_spaces().is_empty()));
    let Some(space) = space_in_path(&path) else {
        let mut resp = next.run(req).await;
        if open {
            resp.headers_mut().insert(axum::http::header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-store"));
        }
        return resp;
    };
    st.crypto.touch(space);
    let sealed = st.workspace().is_some_and(|w| w.core.seal_state(space).cifrato);
    if !sealed {
        let mut resp = next.run(req).await;
        if open {
            resp.headers_mut().insert(axum::http::header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-store"));
        }
        return resp;
    }
    // Il browser non tiene copie su disco delle risposte di uno spazio cifrato.
    let mut resp = next.run(req).await;
    resp.headers_mut().insert(axum::http::header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-store"));
    resp
}

/// Spawns the background task of the automatic lock: every minute it locks the encrypted
/// spaces that have been idle longer than the configured time and drops the master key when
/// no space is left open; every ten minutes it saves the cache snapshots of the still-open
/// spaces. The task lives for the whole process.
pub(crate) fn spawn_autolock(st: &AppState) {
    let st = st.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(Duration::from_secs(60));
        let mut ticks: u64 = 0;
        loop {
            every.tick().await;
            ticks += 1;
            let Some(ws) = st.workspace() else { continue };
            let core = std::sync::Arc::clone(&ws.core);
            let open = core.unlocked_spaces();
            let idle: Vec<Uuid> = {
                let mut g = st.crypto.lock();
                let now = Instant::now();
                let idle = open
                    .iter()
                    .copied()
                    .filter(|s| g.activity.get(s).is_none_or(|t| now.duration_since(*t) >= st.crypto.idle))
                    .collect();
                g.activity.retain(|s, _| open.contains(s));
                idle
            };
            let save = ticks.is_multiple_of(10);
            let c2 = std::sync::Arc::clone(&core);
            let idle2 = idle.clone();
            let _ = cs_i18n::spawn_blocking(move || {
                for s in &idle2 {
                    tracing::info!(space = %s, "spazio cifrato bloccato: nessuna attività");
                    let _ = c2.lock_space(*s);
                }
                if save {
                    for s in c2.unlocked_spaces() {
                        let _ = c2.save_snapshot(s);
                    }
                }
            })
            .await;
            if core.unlocked_spaces().is_empty() {
                st.crypto.forget_master();
            }
        }
    });
}
