//! The synchronization engine of the app (phase 10.7, `docs/sincronizzazione.md`).
//!
//! For every selected space the engine **receives** the changes made on the
//! server after the cursor (they are applied here, or merged with the local
//! ones through [`cs_core::unione::merge3`]), then **sends** the files changed
//! here since the last time, encrypted. The per-space state lives in
//! `<workspace>/sync/<space>.json` (the version and fingerprint of every file at
//! the last synchronization); the common versions of the objects (encrypted,
//! used as the merge base) live in `sync/<space>/base/`. Without a network
//! nothing is lost: the files changed here stay changed until the server
//! receives them.
//!
//! Everything on the server is encrypted. Spaces that are encrypted here use
//! their own key (and sync while they are open); clear-text spaces use a
//! **sync key** of their own, with a slot in the keyring (inside the server
//! `space.json`) and a copy on the computer at
//! `<configuration>/sincronizzazione/<space>.chiave` (the space here is clear,
//! so keeping its key here too does not weaken anything).
//!
//! This module contains the engine ([`SyncEngine`], its [`spawn`] background
//! round and [`sync_all`]), the on-disk state ([`SpaceState`], [`Entry`]), the
//! per-space logic ([`sync_space`], [`pull`], [`push`]), the key handling
//! (slots, rotations, signatures) and the HTTP API ([`router`]); the document
//! sharing (phase 10.8b) lives in `crate::documenti`.
//!
//! # The round
//!
//! [`sync_all`] runs over every synced space: it pulls the server changes
//! ([`pull`]), applies them through the core, pushes the local changes
//! ([`push`]) and stores a [`Status`] for the interface. The engine wakes on
//! local edits, on the server's long-poll notification, and on a fixed timer
//! (see [`spawn`]).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Path as AxPath, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine as _;
use cs_core::{Actor, Core, Event};
use cs_crypto::{Envelope, ObjectKey, SpaceKey, SpaceSlots};
use cs_model::Uuid;
use cs_store::Sealer;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::Notify;

use crate::collegamento::{remote_of, Link, Remote};
use crate::registro::{self, Allarme, Attesa, Esito};
use crate::{ApiError, AppState};

/// The largest batch to send at once, in bytes (before base64).
const BATCH_BYTES: usize = 8 * 1024 * 1024;
/// How many entries to ask for at a time (the changes listing pages by this).
const PAGE: usize = 500;

/// How long a request that carries files (`scarica`, `invia`) may take in all: up to 64 MB
/// per answer, on a phone's network (21 dicembre 2026). The other requests keep the 30
/// seconds of [`Remote`].
/// Rileggere tutto l'elenco del server, una volta (21 dicembre 2026): con una risposta
/// interrotta presa per vuota il cursore era andato oltre file mai arrivati (`space.json`, la
/// cronologia), che il registro da solo non fa richiedere. Si scarica solo ciò che manca o è
/// diverso.
pub(crate) const RILETTURA: u32 = 1;

/// Ricontrollare una volta le copie sul server di uno spazio nostro in chiaro (21 dicembre
/// 2026, [`reseal_old_key`]).
const CONTROLLO_SIGILLI: u32 = 1;

/// How many files are asked for in one `scarica` request (21 dicembre 2026; prima 100): a
/// smaller answer weighs less in memory, here and on the server, and an interrupted one costs
/// less to ask again.
pub(crate) const DOWNLOAD_CHUNK: usize = 25;

pub(crate) const TRANSFER_TIMEOUT: Duration = Duration::from_secs(600);

/// Builds an "internal" [`ApiError`] (HTTP 500) from a displayable cause.
pub(crate) fn internal(e: impl std::fmt::Display) -> ApiError {
    ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string())
}

/// The current time as Unix seconds.
pub(crate) fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Base64-encodes a byte slice.
pub(crate) fn b64e(v: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(v)
}

/// Decodes a base64 string, or `None` when it is invalid.
pub(crate) fn b64d(s: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(s).ok()
}

// --- stato su disco ----------------------------------------------------------------------

/// A file as it was at the last synchronization.
///
/// One [`Entry`] is kept in [`SpaceState::voci`] for every synced file of a
/// space: the server revision `rev`, the local fingerprint `hash`, and the
/// key-family metadata (`g`, `c`) the file was written with. An empty `hash`
/// marks the file as changed here and to be sent; an [`Entry`] whose local file
/// is gone means the file was deleted here.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Entry {
    /// The version of the file on the server.
    pub rev: u64,
    /// The fingerprint of the file here (empty: to be sent).
    #[serde(default)]
    pub hash: String,
    /// The modification time of the local file, in nanoseconds since the Unix
    /// epoch (used to skip re-hashing in [`fingerprint`]).
    #[serde(default)]
    pub mtime: u64,
    /// The size of the local file, in bytes (used with `mtime` to detect
    /// changes without reading the file).
    #[serde(default)]
    pub size: u64,
    /// For images: the local file name (on the server the name is a keyed
    /// fingerprint of it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nome: Option<String>,
    /// Who signed this version (the signature was verified), when known
    /// (`firme.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firmato: Option<Uuid>,
    /// For objects: the key generation on the server (it changes when a shared
    /// document is taken away from someone, phase 10.8b).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub g: u32,
    /// For objects and images: the document sharing whose key the file's key
    /// derives from (for files created by someone holding shared documents),
    /// when it is not the space's own key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub c: Option<Uuid>,
}

/// `true` when the value is zero (used by `#[serde(skip_serializing_if)]`).
fn is_zero(g: &u32) -> bool {
    *g == 0
}

/// The synchronization state of one space.
///
/// The on-disk mirror (in `<workspace>/sync/<space>.json`) of a space's place
/// in the sync engine: which server and account it belongs to, where the
/// cursor is, one [`Entry`] per file, plus the space registry, the pending
/// changes, the security alerts and the sharing/key metadata needed to keep
/// the copy in sync and to decide what is sent.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SpaceState {
    /// The server address this space is synced with.
    pub server: String,
    /// The account (on that server) the space belongs to; a state whose
    /// `utente` is not the linked account is not offered by [`linked_state`].
    pub utente: Uuid,
    /// `chiaro` or `cifrato`: how the space is stored on this computer.
    pub modo: String,
    /// The server cursor up to which the changes were received: the next
    /// `/api/sync/spazi/{space}/modifiche` listing starts from here.
    pub cursore: u64,
    /// The full re-reading done ([`RILETTURA`]): when lower, the next round starts the listing
    /// from the beginning, once.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub riletto: u32,
    /// The check of the server copies done ([`CONTROLLO_SIGILLI`], [`reseal_old_key`]).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub sigilli: u32,
    /// The files as they were at the last synchronization, by server key.
    #[serde(default)]
    pub voci: BTreeMap<String, Entry>,
    /// For clear-text spaces: the slots of the sync key (for the server
    /// `space.json`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<SpaceSlots>,
    /// When the last round ran, in Unix seconds.
    #[serde(default)]
    pub ultimo: u64,
    /// The error message of the last round, when there was one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub errore: Option<String>,
    /// How many merge conflicts the last round found.
    #[serde(default)]
    pub conflitti: usize,
    /// The revisions of each object as they were at the last read: if the
    /// revisions file did not change (date and size), it is not read again.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub storia: BTreeMap<Uuid, HistCache>,
    /// The role on the server (`proprietario`, `editor`, `commentatore`,
    /// `lettore`): as a reader or a commenter the space here is read-only (or
    /// comments only), even without a network.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ruolo: String,
    /// The space registry at the last read (`registro.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registro: Option<registro::Noto>,
    /// The files sent from here that the registry does not have yet.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub da_registrare: BTreeMap<String, registro::Voce>,
    /// The changes that arrived but the registry does not confirm yet (not
    /// applied).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub in_attesa: BTreeMap<String, Attesa>,
    /// The security alerts (the server sent something that does not add up).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allarmi: Vec<Allarme>,
    /// The fingerprints of the keys the space has had: the app never goes back
    /// to an old key.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chiavi_vecchie: Vec<String>,
    /// The documents shared with other people (phase 10.8b): the share files
    /// as they are on the server, per person (those who see the whole space
    /// read them; the owner writes them).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub condivisioni: BTreeMap<Uuid, crate::documenti::ShareFile>,
    /// For a space of which we only have documents shared with us (phase 10.8b).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub documenti: Option<crate::documenti::DocState>,
    /// The share files to rewrite anyway at the next round (new space key: the
    /// share keys derive from it).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub riscrivi_condivisioni: BTreeSet<Uuid>,
    /// Our files that the server has without the signature the registry says:
    /// they are sent back signed.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub da_rifirmare: BTreeSet<String>,
    /// In a received space: whoever shared it allows exporting, copying and
    /// duplicating (phase 10.8, 29 November 2026). Without it everything of the
    /// kind is blocked here and the copy stays encrypted.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub esporta: bool,
    /// Who created the space on the server (to tell who took the access away).
    /// For a received space it is also who must sign `space.json`
    /// (`space_json_signer`): it is fixed at download and the server alone does
    /// not change it (security revision of 30 November 2026).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proprietario: Option<Uuid>,
    /// The owner the server reports now, different from the fixed one (a space
    /// handed over, or a server that cheats): it matters only when the app user
    /// accepts it, comparing the fingerprint of their signing key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proprietario_nuovo: Option<Uuid>,
    /// For the owner: the sharing requests that arrived and were not applied
    /// yet (`documenti/richieste.rs`), person → version of the file.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub richieste: BTreeMap<Uuid, u64>,
    /// The documents of this space being handed over (from the server, every round).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cessioni_doc: Vec<crate::documenti::CessioneDoc>,
    /// The documents handed over from here, re-shared by whoever received them:
    /// object → (their space, their id).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cessioni_attese: BTreeMap<Uuid, (Uuid, Uuid)>,
    /// The owner offered the space to this person on exit ("Leave the space"):
    /// when the space disappears from the server for us (they accepted), the
    /// copy here is deleted (1 December 2026). Removed when the offer is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ceduto_a: Option<Uuid>,
    /// History revisions kept only on this computer («Delete the history…» from the
    /// server, 5 December 2026): never sent (their server copy, if any, is deleted), and
    /// what the server lists for them is ignored.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub storia_solo_qui: BTreeSet<String>,
    /// History revisions kept only on the server («Delete the history…» from this
    /// computer): their deletion here is not sent, and they are not downloaded again.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub storia_solo_server: BTreeSet<String>,
}

impl SpaceState {
    /// Whether a history revision is detached from the synchronization (kept only here or
    /// only on the server).
    pub(crate) fn storia_scollegata(&self, key: &str) -> bool {
        self.storia_solo_qui.contains(key) || self.storia_solo_server.contains(key)
    }

    /// Whether this space may be exported, copied and duplicated from here
    /// (always true for the owner).
    ///
    /// `true` for the owner (and for the states saved before roles existed,
    /// whose `ruolo` is empty); for received spaces it follows the `esporta`
    /// permission granted by whoever shared the space.
    pub(crate) fn export_allowed(&self) -> bool {
        self.ruolo.is_empty() || self.ruolo == "proprietario" || self.esporta
    }
}

/// Records a security alert for the space, skipping duplicates and keeping at
/// most 20 alerts.
///
/// The alert is appended to `state.allarmi` (with the current time) and logged
/// at `warn` with the space id; it does not stop the sync round. A message that
/// is already present is not added again, and when the list would exceed 20
/// entries the oldest one is dropped.
pub(crate) fn allarme(space: Uuid, state: &mut SpaceState, messaggio: String) {
    tracing::warn!(%space, "sincronizzazione, controllo di sicurezza: {messaggio}");
    if state.allarmi.iter().any(|a| a.messaggio == messaggio) {
        return;
    }
    state.allarmi.push(Allarme { il: now(), messaggio });
    if state.allarmi.len() > 20 {
        state.allarmi.remove(0);
    }
}

/// Remembers a retired space key, so the app never goes back to it.
///
/// Appends the key's fingerprint (from [`registro::impronta_chiave`]) to
/// [`SpaceState::chiavi_vecchie`] unless it is already there, so a server that
/// replays an old `space.json` (with, maybe, the slot of a removed person) is
/// refused later.
fn retire_key(state: &mut SpaceState, dek: &SpaceKey) {
    let id = registro::impronta_chiave(dek);
    if !state.chiavi_vecchie.contains(&id) {
        state.chiavi_vecchie.push(id);
    }
}

/// Maps a server-side role string to a [`cs_core::Role`] for read-only roles
/// (`lettore`/`commentatore`), or `None` when the role imposes no remote limit.
///
/// `None` means "no remote limit": the owner and the editor may change
/// everything here; the empty string (states saved before roles existed) also
/// maps to `None`. The result is applied as the local permission ceiling.
fn role_of(ruolo: &str) -> Option<cs_core::Role> {
    match ruolo {
        "lettore" => Some(cs_core::Role::Reader),
        "commentatore" => Some(cs_core::Role::Commenter),
        _ => None,
    }
}

/// Applies the server-side role as the local limit; redraws the panel if it changed.
///
/// Calls [`Core::set_remote_role`] with the mapping of [`role_of`] and, when
/// the effective role changed, notifies the open windows with a `SyncStatus`
/// event.
pub(crate) fn apply_role(core: &Core, space: Uuid, ruolo: &str) {
    if core.set_remote_role(space, role_of(ruolo)) {
        core.notify_sync_status(space);
    }
}

/// Applies the export permission as the local limit; redraws the panel if it changed.
///
/// Calls [`Core::set_remote_export`] with [`SpaceState::export_allowed`] and,
/// when the effective permission changed, notifies the open windows with a
/// `SyncStatus` event.
pub(crate) fn apply_export(core: &Core, space: Uuid, state: &SpaceState) {
    if core.set_remote_export(space, state.export_allowed()) {
        core.notify_sync_status(space);
    }
}

/// Encrypts on disk a received copy that lacks the export permission (an entire
/// space with the server key; shared documents with a local key, waiting for
/// the keyring if it is locked). Files unchanged here stay "equal to the
/// server". Returns `true` when the copy was encrypted.
///
/// Without the export permission the copy must not stay in clear text, because
/// whoever shared the space did not allow taking it away. The space is
/// re-encrypted on disk (`modo` becomes `"cifrato"`); the sync key file is
/// removed for a whole-space encryption, and the files that were unchanged
/// keep their "equal to the server" fingerprints. `Ok(false)` is returned
/// (without touching anything) when the space is already encrypted, the export
/// permission is present, the sync key is not here, or the keyring is still
/// locked (the copy waits for it). Errors of the core propagate as [`ApiError`].
pub(crate) fn encrypt_received(st: &AppState, space: Uuid, state: &mut SpaceState) -> Result<bool, ApiError> {
    if state.modo == "cifrato" || state.export_allowed() {
        return Ok(false);
    }
    let core = st.core();
    let (slots, dek) = if state.documenti.is_some() {
        let Some((mk, kid)) = st.crypto.master() else {
            tracing::info!(%space, "copia ricevuta da cifrare: si aspetta il portachiavi aperto");
            return Ok(false);
        };
        SpaceSlots::create(space, &mk, kid)
    } else {
        let (Some(slots), Some(dek)) = (state.slot.clone(), load_sync_key(st, space)) else { return Ok(false) };
        (slots, dek)
    };
    let path_of = |k: &str, e: &Entry| -> Option<PathBuf> {
        if let Some(id) = object_id(k) {
            Some(core.object_path_for_sync(space, id))
        } else if k.starts_with("media/") {
            e.nome.as_ref().map(|n| core.media_dir(space).join(n))
        } else {
            None
        }
    };
    let unchanged: Vec<String> = state
        .voci
        .iter()
        .filter(|(k, e)| !e.hash.is_empty() && path_of(k, e).and_then(|p| fingerprint(&p, Some(e))).is_some_and(|f| f.hash == e.hash))
        .map(|(k, _)| k.clone())
        .collect();
    let n = core.encrypt_received_space(space, slots, dek)?;
    state.modo = "cifrato".into();
    if state.documenti.is_none() {
        state.slot = None;
        let _ = std::fs::remove_file(key_path(st, space));
    }
    for k in unchanged {
        let Some(path) = state.voci.get(&k).and_then(|e| path_of(&k, e)) else { continue };
        if let (Some(e), Some(f)) = (state.voci.get_mut(&k), fingerprint(&path, None)) {
            (e.hash, e.mtime, e.size) = (f.hash, f.mtime, f.size);
        }
    }
    save_state(&core, space, state)?;
    core.notify_sync_status(space);
    tracing::info!(%space, oggetti = n, "copia ricevuta cifrata sul disco: chi l'ha condivisa non permette di esportare");
    Ok(true)
}

/// The revisions of an object as they were at the last read: id → fingerprint.
///
/// Cached per object in [`SpaceState::storia`], so that the local history is
/// only re-read when the revisions file really changed (mtime/size).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HistCache {
    /// The modification time of the revisions file at the last read, in
    /// nanoseconds since the Unix epoch.
    pub mtime: u64,
    /// The size of the revisions file at the last read, in bytes.
    pub size: u64,
    /// Revision id → BLAKE3 hash of the revision's serialized form.
    pub revs: BTreeMap<Uuid, String>,
}

/// The `sync` directory inside the core data directory.
fn sync_dir(core: &Core) -> PathBuf {
    core.data_dir().join("sync")
}

/// The on-disk path of the sync state file for a space.
fn state_path(core: &Core, space: Uuid) -> PathBuf {
    sync_dir(core).join(format!("{space}.json"))
}

/// The path where the last server version of a file (the merge base) is kept.
pub(crate) fn base_path(core: &Core, space: Uuid, key: &str) -> PathBuf {
    sync_dir(core).join(space.to_string()).join("base").join(key.replace('/', "_"))
}

/// Writes bytes to a file atomically (write to a `.tmp` sibling, then rename).
///
/// Creates the parent directory when missing. The content is written to a
/// `<name>.tmp` sibling first and then renamed over the target, so a reader
/// never observes a half-written file. Returns an "internal" [`ApiError`]
/// (HTTP 500) when any I/O step fails.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), ApiError> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(internal)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(internal)?;
    std::fs::rename(&tmp, path).map_err(internal)
}

/// Reads the sync state of a space from disk, or `None` when missing or invalid.
///
/// Loads `<workspace>/sync/<space>.json`; a missing file, an unreadable one, or
/// JSON that does not deserialize into [`SpaceState`] all yield `None` (the
/// caller treats the space as not synced). It never fails the sync round.
pub fn load_state(core: &Core, space: Uuid) -> Option<SpaceState> {
    let text = std::fs::read(state_path(core, space)).ok()?;
    serde_json::from_slice(&text).ok()
}

/// Persists the sync state of a space (public alias of [`save_state`]).
pub(crate) fn save_state_pub(core: &Core, space: Uuid, s: &SpaceState) -> Result<(), ApiError> {
    save_state(core, space, s)
}

/// Persists the sync state of a space to its JSON file.
///
/// Serializes pretty-printed JSON and writes it atomically through
/// [`write_atomic`]; both the serialization and the I/O errors become an
/// "internal" [`ApiError`] (HTTP 500).
pub(crate) fn save_state(core: &Core, space: Uuid, s: &SpaceState) -> Result<(), ApiError> {
    write_atomic(&state_path(core, space), &serde_json::to_vec_pretty(s).map_err(internal)?)
}

/// Deletes the sync state file and the base directory of a space.
///
/// Removes `<workspace>/sync/<space>.json` and the whole
/// `<workspace>/sync/<space>/` directory (merge bases included); failures are
/// ignored, since the state and the bases are rebuildable.
pub(crate) fn forget_state(core: &Core, space: Uuid) {
    let _ = std::fs::remove_file(state_path(core, space));
    let _ = std::fs::remove_dir_all(sync_dir(core).join(space.to_string()));
}

/// The spaces synced with this link, sorted by id.
///
/// Scans `<workspace>/sync/*.json`, parses every file name as a [`Uuid`], and
/// keeps only the states that belong to the linked account (through
/// [`linked_state`]). A missing or unreadable sync directory yields an empty
/// list.
pub fn synced_spaces(core: &Core, link: &Link) -> Vec<(Uuid, SpaceState)> {
    let Ok(rd) = std::fs::read_dir(sync_dir(core)) else { return Vec::new() };
    let mut out: Vec<(Uuid, SpaceState)> = rd
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.strip_suffix(".json")?.parse::<Uuid>().ok())
        .filter_map(|id| Some((id, linked_state(core, id, link)?)))
        .collect();
    out.sort_by_key(|(id, _)| *id);
    out
}

/// The sync state of a space if it belongs to the linked account. The account id
/// identifies the server better than the address: when the server changed
/// address and the app was relinked, the state is kept and follows the new one.
pub(crate) fn linked_state(core: &Core, space: Uuid, link: &Link) -> Option<SpaceState> {
    let mut s = load_state(core, space)?;
    if s.utente != link.utente.id {
        return None;
    }
    if s.server != link.server {
        tracing::info!(%space, prima = %s.server, adesso = %link.server, "il server ha un indirizzo nuovo: lo stato dello spazio lo segue");
        s.server = link.server.clone();
        let _ = save_state(core, space, &s);
    }
    Some(s)
}

// --- chiavi --------------------------------------------------------------------------------

/// The path of the sync key file of a space (the key of a clear-text space).
pub(crate) fn key_path(st: &AppState, space: Uuid) -> PathBuf {
    st.link.dir().join("sincronizzazione").join(format!("{space}.chiave"))
}

/// Writes the sync key of a clear-text space to its secret key file.
///
/// Base64-encodes the key bytes into a zeroized buffer and stores them with
/// [`cs_crypto::write_secret`] (0600 permissions) at
/// `<link>/sincronizzazione/<space>.chiave`. Returns an "internal" [`ApiError`]
/// when the file cannot be written.
pub(crate) fn save_sync_key(st: &AppState, space: Uuid, dek: &SpaceKey) -> Result<(), ApiError> {
    let text = zeroize::Zeroizing::new(b64e(dek.key().bytes()));
    cs_crypto::write_secret(&key_path(st, space), text.as_bytes()).map_err(internal)
}

/// Reads back the sync key of a clear-text space from its key file.
///
/// Returns `None` when the file is missing, its content is not valid base64,
/// or it does not decode into exactly 32 bytes.
pub(crate) fn load_sync_key(st: &AppState, space: Uuid) -> Option<SpaceKey> {
    let text = std::fs::read_to_string(key_path(st, space)).ok()?;
    let bytes: [u8; 32] = b64d(text.trim())?.try_into().ok()?;
    Some(SpaceKey::from_bytes(bytes))
}

/// Why a space cannot synchronize right now.
///
/// Returned by [`dek_of`] and turned into the `bloccato`/`chiave` statuses by
/// [`sync_space`].
#[derive(Debug)]
pub(crate) enum Skip {
    /// The encrypted space is locked: it synchronizes when it is opened.
    Locked,
    /// The clear-text space has no key here (the keyring must be opened).
    NoKey,
}

/// The person's key pair from the open keyring, which opens "user" slots.
///
/// Returns `None` when the keyring is closed, or its key pair cannot be opened
/// with the master key.
pub(crate) fn user_keys(st: &AppState) -> Option<cs_crypto::UserKeys> {
    let (mk, _) = st.crypto.master()?;
    st.crypto.keyring()?.user_keys(&mk).ok()
}

/// Opens the key of a space from its slots: with the keyring, or (for a space
/// shared with us) with the "user" slot of `user`.
///
/// `own`: the space is ours — then only the keyring slot counts, because a
/// "user" slot can be forged by anyone who knows our public key; the keyring
/// slot can only be written by someone holding the master key.
///
/// The slots structure is validated first ([`SpaceSlots::check`]); then the
/// keyring is tried, and for non-own spaces the "user" slot as a fallback.
/// Returns `None` when the key cannot be opened in any way.
pub(crate) fn open_slots(st: &AppState, space: Uuid, user: Uuid, slots: &SpaceSlots, own: bool) -> Option<SpaceKey> {
    slots.check().ok()?;
    let (mk, kid) = st.crypto.master()?;
    if let Ok(k) = slots.open_with_keyring(space, &mk, kid) {
        return Some(k);
    }
    if own {
        return None;
    }
    slots.open_as_user(space, user, &user_keys(st)?).ok()
}

/// Whether the space is ours, from its server role (empty in pre-role states).
///
/// `true` for the owner and for states saved before roles existed (whose
/// `ruolo` is empty); every other role is a space received from someone else.
pub(crate) fn is_own(ruolo: &str) -> bool {
    ruolo.is_empty() || ruolo == "proprietario"
}

/// Who must have signed `space.json` for its slots to count: us for an owned
/// space, the owner for a received one (only they write `space.json` on the server).
///
/// For a received space this is the owner fixed at download time
/// ([`SpaceState::proprietario`]), because the server alone must not decide
/// who signs it (security revision of 30 November 2026).
pub(crate) fn space_json_signer(state: &SpaceState) -> Option<Uuid> {
    if is_own(&state.ruolo) {
        Some(state.utente)
    } else {
        state.proprietario
    }
}

/// The key of an encrypted space here that opens only through the "user" slot
/// (shared with us), when the keyring is open.
///
/// `None` when there is no link, no stored slots for the space, or the "user"
/// slot cannot be opened (keyring closed or key missing).
pub(crate) fn open_shared(st: &AppState, space: Uuid) -> Option<SpaceKey> {
    let user = st.link.link()?.utente.id;
    let slots = st.core().space_slots(space).ok()?;
    slots.open_as_user(space, user, &user_keys(st)?).ok()
}

/// The slots that go into the server `space.json`: the space's own (encrypted
/// here) or the sync key's (clear here).
pub(crate) fn server_slots(core: &Core, space: Uuid, state: &SpaceState) -> Option<SpaceSlots> {
    if state.modo == "cifrato" {
        core.space_slots(space).ok()
    } else {
        state.slot.clone()
    }
}

/// Stores the server slots — in the core for an encrypted space, in the state
/// for a clear one — and marks `space.json` for resending.
///
/// After the slots change, our `space.json` must be sent again so the server
/// (and the other computers) sees the new keyring or password slots. Returns
/// the errors of [`Core::set_space_slots`] for encrypted spaces.
pub(crate) fn set_server_slots(core: &Core, space: Uuid, state: &mut SpaceState, slots: SpaceSlots) -> Result<(), ApiError> {
    if state.modo == "cifrato" {
        core.set_space_slots(space, slots)?;
    } else {
        state.slot = Some(slots);
    }
    // `space.json` va rimandato.
    if let Some(e) = state.voci.get_mut("space.json") {
        e.hash.clear();
    }
    Ok(())
}

/// Marks our `space.json` for resending on top of the server's `rev` version
/// (which is invalid: an old key, foreign slots, or a bad signature).
///
/// Sets the entry's base revision to the server's invalid one and clears the
/// local hash, so the next round writes our version above it.
fn resend_space_json(state: &mut SpaceState, rev: u64) {
    if let Some(e) = state.voci.get_mut("space.json") {
        e.rev = rev;
        e.hash.clear();
    }
}

/// Whether two space keys are equal (compared in constant time).
///
/// Delegates to the constant-time comparison of `cs_crypto::Key`, so comparing
/// keys leaks no timing information about their bytes.
pub(crate) fn same_key(a: &SpaceKey, b: &SpaceKey) -> bool {
    // A tempo costante (`cs_crypto::Key`).
    a.key() == b.key()
}

/// The space key to use for this state: the core's for an encrypted space here
/// (which must be unlocked), or the sync key kept on this computer for a clear space.
///
/// Returns [`Skip::Locked`] when the encrypted space is locked (or the core
/// cannot hand out its key) and [`Skip::NoKey`] when a clear space's sync key
/// is missing here.
pub(crate) fn dek_of(st: &AppState, space: Uuid, s: &SpaceState) -> Result<SpaceKey, Skip> {
    let core = st.core();
    if s.modo == "cifrato" {
        if !core.is_space_unlocked(space) {
            return Err(Skip::Locked);
        }
        core.space_key(space).map_err(|_| Skip::Locked)
    } else {
        load_sync_key(st, space).ok_or(Skip::NoKey)
    }
}

// --- i file di uno spazio --------------------------------------------------------------------

/// Who signed the last version of an object received (or sent) through sync, if
/// the local file is still that one: `Some(None)` without a verified signature;
/// `None` when the object is not synced or changed locally since.
///
/// Recomputed against the current file: [`Entry::firmato`] is reported only
/// when the local file still matches the last synced hash; an unreadable file
/// or a missing state also yields `None`.
pub(crate) fn last_signer(core: &Core, space: Uuid, id: Uuid) -> Option<Option<Uuid>> {
    let state = load_state(core, space)?;
    let entry = state.voci.get(&format!("objects/{id}.json"))?;
    let now = fingerprint(&core.object_path_for_sync(space, id), Some(entry))?;
    (!entry.hash.is_empty() && now.hash == entry.hash).then_some(entry.firmato)
}

/// A local file as it is now — fingerprint, size and mtime — recomputing the
/// hash only when the size or mtime changed.
///
/// When `old` has the same mtime and size and a non-empty hash, the file is
/// considered unchanged and a copy of `old` is returned;
/// otherwise the whole file is read and hashed (BLAKE3) and a fresh [`Entry`]
/// is built, carrying `rev`, `g` and `c` over from `old` when present. Returns
/// `None` when the metadata or the content cannot be read.
pub(crate) fn fingerprint(path: &Path, old: Option<&Entry>) -> Option<Entry> {
    let md = std::fs::metadata(path).ok()?;
    let mtime = md.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos() as u64;
    let size = md.len();
    if let Some(o) = old.filter(|o| o.mtime == mtime && o.size == size && !o.hash.is_empty()) {
        return Some(Entry { rev: o.rev, hash: o.hash.clone(), mtime, size, nome: o.nome.clone(), firmato: o.firmato, g: o.g, c: o.c });
    }
    let bytes = std::fs::read(path).ok()?;
    let (g, c) = old.map_or((0, None), |o| (o.g, o.c));
    Some(Entry { rev: old.map_or(0, |o| o.rev), hash: blake3::hash(&bytes).to_hex().to_string(), mtime, size, nome: None, firmato: None, g, c })
}

/// The sync fingerprint of `space.json`: name, AI instructions and root order.
///
/// The fingerprint is the BLAKE3 hash of the JSON `{nome, ai, ordine, slot}`;
/// because the encryption slots are part of it, a new space password (or a new
/// keyring slot) reaches the other computers too. Returns an [`Entry`] with
/// `rev` 0 (only its `hash` counts, compared with that of the last
/// synchronization) together with the space metadata it was built from.
fn space_fingerprint(core: &Core, space: Uuid) -> Option<(Entry, cs_store::SpaceMeta)> {
    let meta = core.space_meta_for_sync(space).ok()?;
    // Gli slot contano: una password dello spazio nuova (o tolta) va agli altri computer.
    let slots = meta.cifratura.as_ref().map(|c| serde_json::to_value(&c.slots).unwrap_or_default());
    let v = json!({ "nome": meta.name, "ai": meta.ai.istruzioni, "ordine": meta.root_order, "slot": slots });
    let hash = blake3::hash(v.to_string().as_bytes()).to_hex().to_string();
    Some((Entry { rev: 0, hash, ..Default::default() }, meta))
}

/// The local files to sync, as server key → path (`None` for `space.json`).
/// Media files use a keyed fingerprint of their local name on the server.
///
/// Lists `space.json` (with no path), every object on disk as
/// `objects/<id>.json`, and every file of the media directory. Media that
/// arrived from someone holding shared documents keeps the server key the
/// space already knows ([`Entry::nome`]); other media gets a fresh keyed name
/// from the sealer. Hidden files (leading `.`) and `.tmp` files are skipped.
fn local_files(core: &Core, space: Uuid, sealer: &Sealer, dek: &SpaceKey, known: &BTreeMap<String, Entry>) -> BTreeMap<String, Option<PathBuf>> {
    let mut out = BTreeMap::new();
    // Un'immagine arrivata da chi ha dei documenti condivisi ha sul server un nome suo (fase
    // 10.8b): resta quello.
    let server_names: HashMap<&str, &str> =
        known.iter().filter(|(k, e)| e.c.is_some() && k.starts_with("media/")).filter_map(|(k, e)| Some((e.nome.as_deref()?, k.as_str()))).collect();
    out.insert("space.json".to_owned(), None);
    for id in core.object_ids_on_disk(space).unwrap_or_default() {
        out.insert(format!("objects/{id}.json"), Some(core.object_path_for_sync(space, id)));
    }
    if let Ok(rd) = std::fs::read_dir(core.media_dir(space)) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.starts_with('.') && !name.ends_with(".tmp") && e.path().is_file() {
                let key = match server_names.get(name.as_str()) {
                    Some(k) => (*k).to_owned(),
                    None => format!("media/{}", sealer.media_server_name(space, dek, &name)),
                };
                out.insert(key, Some(e.path()));
            }
        }
    }
    out
}

/// The file name of a media path, if any.
pub(crate) fn media_local_name(path: &Path) -> Option<String> {
    path.file_name()?.to_str().map(str::to_owned)
}

// --- la cronologia (fase 10.9) ----------------------------------------------------------------

/// Parses a history key `history/<object>/<revision>.json` into (object, revision).
pub(crate) fn history_key(key: &str) -> Option<(Uuid, Uuid)> {
    let (o, r) = key.strip_prefix("history/")?.strip_suffix(".json")?.split_once('/')?;
    Some((o.parse().ok()?, r.parse().ok()?))
}

/// The BLAKE3 hash of a revision's JSON representation.
///
/// Identifies the content of a revision for the sync exchange; a serialization
/// failure yields the hash of the empty string (not expected in practice).
pub(crate) fn revision_hash(r: &cs_store::Revision) -> String {
    blake3::hash(&serde_json::to_vec(r).unwrap_or_default()).to_hex().to_string()
}

/// The local revisions as server files, key → hash; only the history of objects
/// whose revisions file changed is re-read.
///
/// Drops the cached entries of objects without a history, re-reads the
/// revisions files that changed (by mtime/size) since the last round, and
/// returns the `history/<object>/<rev>.json` keys of every cached revision.
fn local_history(core: &Core, space: Uuid, state: &mut SpaceState) -> BTreeMap<String, String> {
    let ids = core.history_ids_for_sync(space).unwrap_or_default();
    state.storia.retain(|id, _| ids.contains(id));
    let mut out = BTreeMap::new();
    for id in ids {
        let Some((mtime, size)) = core.revisions_stamp(space, id) else { continue };
        let fresh = state.storia.get(&id).is_some_and(|c| c.mtime == mtime && c.size == size);
        if !fresh {
            let Ok(revs) = core.revisions_for_sync(space, id) else { continue };
            let revs = revs.iter().map(|r| (r.rev, revision_hash(r))).collect();
            state.storia.insert(id, HistCache { mtime, size, revs });
        }
        for (rev, h) in &state.storia[&id].revs {
            let key = format!("history/{id}/{rev}.json");
            // Tenuta solo qui: per la sincronizzazione non c'è (se il server l'ha, va eliminata).
            if !state.storia_solo_qui.contains(&key) {
                out.insert(key, h.clone());
            }
        }
    }
    out
}

/// Whether a history revision changed here since the last sync (or is new).
///
/// `true` when the revision exists locally but has no server entry (it is new)
/// or its local hash differs from the last synced one. A revision that is not
/// in the local history is never considered changed.
fn history_changed(hist: &BTreeMap<String, String>, key: &str, entry: Option<&Entry>) -> bool {
    match (hist.get(key), entry) {
        (None, _) => false,
        (Some(_), None) => true,
        (Some(h), Some(e)) => *h != e.hash,
    }
}

/// The additional authenticated data for a history revision envelope.
///
/// Binds the envelope to the space, the object and the revision id, so sealed
/// revision bytes cannot be replayed under another object or revision.
fn history_aad(space: Uuid, object: Uuid, rev: Uuid) -> Vec<u8> {
    cs_crypto::aad(space, Some(object), &format!("storia/{rev}"))
}

/// Builds the server file for one revision: the revision plus the blocks that
/// were not in the preceding revision (named versions do not count: they can be
/// deleted, nor revisions kept only here: the server does not have them), sealed with the
/// object key.
///
/// The envelope uses the object key of generation `g` (and sharing `c`, for an
/// object created by someone holding shared documents): receivers open it with
/// their share file's keys, and someone removed (new generation) cannot open
/// what was written after.
#[allow(clippy::too_many_arguments)]
fn history_bundle(core: &Core, space: Uuid, dek: &SpaceKey, object: Uuid, revs: &[cs_store::Revision], i: usize, g: u32, c: Option<Uuid>, solo_qui: &HashSet<Uuid>) -> Result<Vec<u8>, ApiError> {
    let r = &revs[i];
    // Le revisioni tenute solo qui il server non le ha: i loro blocchi vanno mandati di nuovo.
    let before: HashSet<cs_model::BlockHash> = revs[..i]
        .iter()
        .rev()
        .find(|p| p.kind != cs_store::RevisionKind::Version && !solo_qui.contains(&p.rev))
        .map(|p| p.blocks.iter().copied().collect())
        .unwrap_or_default();
    let wanted: HashSet<cs_model::BlockHash> = r.blocks.iter().copied().filter(|h| !before.contains(h)).collect();
    let found = core.history_blocks_for_sync(space, object, &wanted)?;
    let blocks: Vec<Value> = r.blocks.iter().filter(|h| wanted.contains(h)).filter_map(|h| found.get(h)).map(|b| json!(b)).collect();
    let plain = serde_json::to_vec(&json!({ "revisione": r, "blocchi": blocks })).map_err(internal)?;
    let key = crate::documenti::object_key_of(dek, space, object, g, c);
    let env = Envelope::seal(key.key(), &history_aad(space, object, r.rev), &plain);
    let mut v = json!({ "spazio": space, "oggetto": object, "rev": r.rev, "busta": env });
    if g != 0 {
        v["generazione"] = json!(g);
    }
    if let Some(c) = c {
        v["condivisione"] = json!(c);
    }
    serde_json::to_vec(&v).map_err(internal)
}

/// The generation (and sharing) of the key that seals a server revision file.
///
/// Reads the `generazione`/`condivisione` fields out of a downloaded history
/// file; a missing, invalid or absent value defaults to `(0, None)` — the
/// space's own key with generation 0.
pub(crate) fn history_family(bytes: &[u8]) -> (u32, Option<Uuid>) {
    let v: Value = serde_json::from_slice(bytes).unwrap_or_default();
    let g = v["generazione"].as_u64().and_then(|g| u32::try_from(g).ok()).unwrap_or(0);
    let c = v["condivisione"].as_str().and_then(|c| c.parse().ok());
    (g, c)
}

/// Opens a server revision file (with the object key implied by its family).
fn open_history(space: Uuid, dek: &SpaceKey, object: Uuid, rev: Uuid, bytes: &[u8]) -> Option<(cs_store::Revision, Vec<cs_model::Block>)> {
    let (g, c) = history_family(bytes);
    open_history_with(space, &crate::documenti::object_key_of(dek, space, object, g, c), object, rev, bytes)
}

/// Opens a revision with the right object key (for receivers of shared
/// documents: from their share file).
pub(crate) fn open_history_with(space: Uuid, key: &ObjectKey, object: Uuid, rev: Uuid, bytes: &[u8]) -> Option<(cs_store::Revision, Vec<cs_model::Block>)> {
    let v: Value = serde_json::from_slice(bytes).ok()?;
    let env: Envelope = serde_json::from_value(v["busta"].clone()).ok()?;
    let plain = env.open(key.key(), &history_aad(space, object, rev)).ok()?;
    /// A decoded history bundle: the revision plus the blocks it carries.
    #[derive(Deserialize)]
    struct Bundle {
        /// The revision this bundle contains.
        revisione: cs_store::Revision,
        /// The blocks sent together with the revision (those not present in the
        /// preceding one).
        #[serde(default)]
        blocchi: Vec<cs_model::Block>,
    }
    let b: Bundle = serde_json::from_slice(&plain).ok()?;
    (b.revisione.rev == rev).then_some((b.revisione, b.blocchi))
}

/// Where «Delete the history…» deletes the revisions (5 December 2026).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum DoveStoria {
    /// Only on this computer: the server keeps its copy.
    Qui,
    /// Only on the server (and so on the other computers): this computer keeps its copy.
    Server,
    /// Here and on the server.
    Ovunque,
}

/// The history revisions of these objects that the server has (as far as this computer
/// knows): those it lists, minus those being deleted from it.
pub(crate) fn server_history_keys(state: &SpaceState, objects: &HashSet<Uuid>) -> Vec<String> {
    state
        .voci
        .keys()
        .filter(|k| history_key(k).is_some_and(|(o, _)| objects.contains(&o)))
        .filter(|k| !state.storia_solo_qui.contains(*k))
        .cloned()
        .collect()
}

/// Records in the sync state of a space what «Delete the history…» decided for these
/// objects, after the local revisions (`local`: those still here, as keys) were deleted or
/// not. The next round sends the deletions to the server, or leaves its copy.
pub(crate) fn detach_history(state: &mut SpaceState, objects: &HashSet<Uuid>, local: &[String], dove: DoveStoria) {
    let of_objects = |k: &String| history_key(k).is_some_and(|(o, _)| objects.contains(&o));
    match dove {
        DoveStoria::Qui => {
            // Ciò che il server ha resta là, e non torna qui.
            for k in server_history_keys(state, objects) {
                state.storia_solo_server.insert(k);
            }
            state.storia_solo_qui.retain(|k| !of_objects(k));
        }
        DoveStoria::Server => {
            // Ciò che c'è qui non va più al server; ciò che il server ha (anche quello tenuto
            // prima solo là) si elimina al prossimo giro.
            state.storia_solo_server.retain(|k| !of_objects(k));
            state.storia_solo_qui.extend(local.iter().cloned());
        }
        DoveStoria::Ovunque => {
            state.storia_solo_server.retain(|k| !of_objects(k));
            state.storia_solo_qui.retain(|k| !of_objects(k));
        }
    }
    // La cronologia locale di questi oggetti si rilegge al prossimo giro.
    for o in objects {
        state.storia.remove(o);
    }
}

/// Parses an object key `objects/<id>.json` into the object's id.
pub(crate) fn object_id(key: &str) -> Option<Uuid> {
    key.strip_prefix("objects/")?.strip_suffix(".json")?.parse().ok()
}

// --- il motore -----------------------------------------------------------------------------

/// How the synchronization of a space is going (for the interface).
///
/// This is the live status of one space, kept in [`SyncEngine::status`] and
/// serialized to the client (see `overview`); it is rebuilt at every round.
#[derive(Debug, Clone, Serialize, Default)]
pub struct Status {
    /// `ok`, `in_corso`, `errore`, `bloccato` (encrypted and locked), `chiave`
    /// (the keyring is needed), `offline`, `tolto` (no longer on the server for us).
    pub stato: String,
    /// An optional human-readable message (the error, or the reason the space
    /// cannot sync right now).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub messaggio: Option<String>,
    /// When the last round ran, in Unix seconds.
    pub ultimo: u64,
    /// The merge conflicts found in the last round.
    pub conflitti: usize,
    /// How many files were sent in the last round.
    pub inviati: usize,
    /// How many files were received in the last round.
    pub ricevuti: usize,
    /// Security alerts to look at (the count).
    #[serde(default)]
    pub allarmi: usize,
    /// Changes that arrived but the space registry does not confirm yet (the count).
    #[serde(default)]
    pub in_attesa: usize,
}

/// The mark of a space in the side panel: calm (in sync, or locked), conflicts, alarms.
type Badge = (bool, bool, bool);

/// The synchronization engine: the live status of every synced space, the
/// per-session keys, and the notifications used to wake the background round.
///
/// One instance lives in the app state's `sincro` field, shared (through `Arc`)
/// by the background round ([`spawn`]) and the API handlers. The `running`
/// mutex makes the rounds exclusive; `wake` lets the rest of the app ask for
/// one.
pub struct SyncEngine {
    /// Seals and opens the files for the server, with the keys of the spaces.
    pub(crate) sealer: Sealer,
    /// One round at a time.
    pub(crate) running: tokio::sync::Mutex<()>,
    /// The status of every synced space, keyed by space ([`Status`]).
    status: Mutex<HashMap<Uuid, Status>>,
    /// The mark each space shows in the side panel, as last notified ([`SyncEngine::set`]).
    shown: Mutex<HashMap<Uuid, Badge>>,
    /// Used to ask for a round as soon as possible ([`SyncEngine::wake`]).
    wake: Notify,
    /// The last time the server was probed: reachable or not, and when (Unix seconds).
    reachable: Mutex<Option<(bool, u64)>>,
    /// The signing key and the keys of the people (`firme.rs`).
    pub(crate) firme: crate::firme::State,
    /// The share keys of the document sharings received (phase 10.8b), opened
    /// in this session.
    doc_keys: Mutex<HashMap<Uuid, cs_crypto::ShareKey>>,
    /// The offers for the app user seen at the last round ([`note_offers`]).
    offers: Mutex<Option<Vec<String>>>,
}

impl Default for SyncEngine {
    /// Default value: an idle sync engine with no spaces, keys or status.
    fn default() -> Self {
        SyncEngine {
            sealer: Sealer::new(),
            running: tokio::sync::Mutex::new(()),
            status: Mutex::new(HashMap::new()),
            shown: Mutex::new(HashMap::new()),
            wake: Notify::new(),
            reachable: Mutex::new(None),
            firme: crate::firme::State::default(),
            doc_keys: Mutex::new(HashMap::new()),
            offers: Mutex::new(None),
        }
    }
}

impl SyncEngine {
    /// Updates the status of a space; `true` when the panel badge changes.
    ///
    /// Stores `s` under `space` and reports whether the visual badge (the
    /// state, whether there are conflicts or alarms) actually differs from the
    /// one last shown, so the caller notifies the interface only for a visible
    /// change. `in_corso` is a passing state set at the start of every round:
    /// it does not change the badge, so a round that fails as the previous one
    /// did does not reload the panel, and the first round that succeeds after
    /// a failure does (6 dicembre 2026). Before the first notification the
    /// panel shows the calm badge, so only a warning is worth one.
    fn set(&self, space: Uuid, s: Status) -> bool {
        let after = (s.stato == "ok" || s.stato == "bloccato", s.conflitti > 0, s.allarmi > 0);
        let passing = s.stato == "in_corso";
        self.status.lock().unwrap_or_else(|e| e.into_inner()).insert(space, s);
        if passing {
            return false;
        }
        let mut shown = self.shown.lock().unwrap_or_else(|e| e.into_inner());
        let before = shown.insert(space, after).unwrap_or((true, false, false));
        before != after
    }

    /// Forgets the status of a space that is no longer synced.
    fn forget(&self, space: Uuid) {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).remove(&space);
        self.shown.lock().unwrap_or_else(|e| e.into_inner()).remove(&space);
    }

    /// Updates the status of a space (crate-visible alias of [`SyncEngine::set`]).
    pub(crate) fn set_pub(&self, space: Uuid, s: Status) -> bool {
        self.set(space, s)
    }

    /// The share key of a space opened in this session, if any.
    pub(crate) fn doc_key(&self, space: Uuid) -> Option<cs_crypto::ShareKey> {
        self.doc_keys.lock().unwrap_or_else(|e| e.into_inner()).get(&space).cloned()
    }

    /// Remembers the share key of a space for this session.
    pub(crate) fn set_doc_key(&self, space: Uuid, k: cs_crypto::ShareKey) {
        self.doc_keys.lock().unwrap_or_else(|e| e.into_inner()).insert(space, k);
    }

    /// Forgets the share key of a space (e.g. when access is revoked).
    pub(crate) fn forget_doc_key(&self, space: Uuid) {
        self.doc_keys.lock().unwrap_or_else(|e| e.into_inner()).remove(&space);
    }

    /// The current sync status of a space, if any.
    pub fn status(&self, space: Uuid) -> Option<Status> {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).get(&space).cloned()
    }

    /// Asks for a sync round as soon as possible.
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// Records the outcome (and time) of the last probe of the server.
    fn set_reachable(&self, ok: bool) {
        *self.reachable.lock().unwrap_or_else(|e| e.into_inner()) = Some((ok, now()));
    }

    /// The last probe of the server: reachable or not, and when.
    pub fn reachable(&self) -> Option<(bool, u64)> {
        *self.reachable.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// How often a server that does not respond is retried at most (after 10, 20,
/// 40, 80 seconds, up to this cap).
pub const RETRY_MAX: u64 = 120;

/// One round over all synced spaces: receive, apply, send, and update statuses.
///
/// Takes the `running` lock (so rounds are exclusive), resolves the link and
/// the remote, refreshes the signing keys ([`crate::firme`]), probes the server
/// for the roles of every space, and then runs each synced space through
/// [`sync_space`] (or the documents variant in `crate::documenti` for spaces of
/// which we only have shared documents). Server-side changes of kind, owner,
/// export permission and handover offers are applied to the stored states along
/// the way. A space that is gone from the server stops syncing ([`gone`]); a
/// transient failure becomes an `errore`/`offline` status without stopping the
/// other spaces. `link_revoked` and `server_unreachable` errors are returned to
/// the caller.
pub async fn sync_all(st: &AppState) -> Result<(), ApiError> {
    let engine = Arc::clone(&st.sincro);
    let _g = engine.running.lock().await;
    let (link, remote) = remote_of(st).await?;
    let spaces = synced_spaces(&st.core(), &link);
    // Le chiavi di firma: si richiedono a ogni giro; la propria si pubblica (una volta).
    crate::firme::new_round(st);
    crate::firme::publish(st, &remote, &link.server).await;
    // Le revisioni nuove portano il nome di questo computer.
    if st.core().device_name().as_deref() != Some(link.dispositivo.as_str()) {
        st.core().set_device_name(Some(link.dispositivo.clone()));
    }
    let roles = match server_roles(st, &remote).await {
        Ok(r) => {
            engine.set_reachable(true);
            Some(r)
        }
        Err(e) => {
            if e.error == "server_unreachable" {
                engine.set_reachable(false);
            }
            None
        }
    };
    if let Some(r) = &roles {
        note_offers(st, link.utente.id, r);
    }
    for (space, state) in spaces {
        let ruolo = match roles.as_ref().map(|r| r.get(&space)) {
            // Lo spazio, sul server, non è più dei documenti (o lo è diventato): si smette.
            Some(Some(info)) if (info["documenti"] == json!(true)) != state.documenti.is_some() => {
                gone_as(st, space, false);
                continue;
            }
            Some(Some(info)) => {
                let esporta = info["esporta"].as_bool().unwrap_or(false);
                let owner = info["proprietario"].as_str().and_then(|o| o.parse().ok());
                let cessioni: Vec<crate::documenti::CessioneDoc> = serde_json::from_value(info["cessioni_documenti"].clone()).unwrap_or_default();
                let mut s2 = state.clone();
                s2.esporta = esporta;
                s2.cessioni_doc = cessioni;
                // L'offerta di cederlo uscendo, finché il server la ha (rifiutata o ritirata, no).
                let offer = &info["cessione"];
                s2.ceduto_a = (offer["da"] == json!(link.utente.id) && offer["resta"] == json!("esce"))
                    .then(|| offer["a"].as_str().and_then(|a| a.parse().ok()))
                    .flatten();
                match owner {
                    // Uno spazio ricevuto il cui proprietario, per il server, è cambiato: non lo si
                    // prende da soli (chi firma `space.json` decide la chiave dello spazio), lo si
                    // dice e lo si fa accettare.
                    Some(o) if !is_own(info["ruolo"].as_str().unwrap_or("proprietario")) && s2.proprietario.is_some_and(|p| p != o) => {
                        if s2.proprietario_nuovo != Some(o) {
                            s2.proprietario_nuovo = Some(o);
                            let who = crate::persone::nome(st, o).unwrap_or_else(|| o.to_string());
                            allarme(space, &mut s2, cs_i18n::tr!("web-proprietario-cambiato-dal-server", who = who));
                        }
                    }
                    Some(o) => {
                        s2.proprietario = Some(o);
                        s2.proprietario_nuovo = None;
                    }
                    None => {}
                }
                let changed = s2.esporta != state.esporta
                    || s2.cessioni_doc != state.cessioni_doc
                    || s2.proprietario != state.proprietario
                    || s2.proprietario_nuovo != state.proprietario_nuovo
                    || s2.ceduto_a != state.ceduto_a;
                if changed {
                    save_state(&st.core(), space, &s2)?;
                }
                info["ruolo"].as_str().unwrap_or("proprietario").to_owned()
            }
            // Il server risponde, ma lo spazio non c'è più per noi: eliminato, o non più
            // condiviso con noi. La copia qui resta; la sincronizzazione si ferma.
            Some(None) => {
                gone(st, space);
                continue;
            }
            // Il server non ha risposto: vale il ruolo che si sa (6 dicembre 2026; prima era
            // «proprietario», e uno spazio ricevuto in lettura diventava modificabile finché il
            // server non tornava).
            None if !state.ruolo.is_empty() => state.ruolo.clone(),
            None => "proprietario".to_owned(),
        };
        apply_role(&st.core(), space, &ruolo);
        let mut state = load_state(&st.core(), space).unwrap_or(state);
        if state.ruolo != ruolo {
            state.ruolo = ruolo.clone();
            save_state(&st.core(), space, &state)?;
        }
        apply_export(&st.core(), space, &state);
        if let Err(e) = encrypt_received(st, space, &mut state) {
            tracing::warn!(%space, "la copia ricevuta non si cifra: {}", e.message);
        }
        let r = if state.documenti.is_some() {
            crate::documenti::sync_docs(st, &remote, space, state, &ruolo).await
        } else {
            sync_space(st, &remote, space, state, &ruolo).await
        };
        match r {
            Ok(status) => {
                if engine.set(space, status) {
                    st.core().notify_sync_status(space);
                }
            }
            Err(e) if e.error == "space_gone" => gone(st, space),
            Err(e) => {
                let stato = if e.error == "server_unreachable" { "offline" } else { "errore" };
                tracing::warn!(%space, "sincronizzazione: {}", e.message);
                let mut s = engine.status(space).unwrap_or_default();
                s.stato = stato.into();
                s.messaggio = Some(e.message.clone());
                if engine.set(space, s) {
                    st.core().notify_sync_status(space);
                }
                if e.error == "link_revoked" || e.error == "server_unreachable" {
                    return Err(e);
                }
            }
        }
    }
    Ok(())
}

/// A space that is no longer on the server for us: stop syncing it. If it
/// belonged to someone else who revoked access, the open windows say so and the
/// local copy is deleted without the trash (whole space or received documents).
/// The copy of a space of ours that was handed over on leaving is deleted too;
/// any other space of ours stays here, no longer synced.
///
/// Shorthand for [`gone_as`] with `revoked` set.
pub(crate) fn gone(st: &AppState, space: Uuid) {
    gone_as(st, space, true);
}

/// Like [`gone`]; with `revoked` false (left on our own, or the space changed
/// kind on the server) no warning is shown and the copy stays. The copy of a space of ours
/// ([`is_own`], also in states saved before roles existed) always stays, unless handed over.
pub(crate) fn gone_as(st: &AppState, space: Uuid, revoked: bool) {
    let core = st.core();
    let before = load_state(&core, space);
    tracing::warn!(%space, "lo spazio non è più sul server per questo account");
    forget_state(&core, space);
    let _ = std::fs::remove_file(key_path(st, space));
    st.sincro.sealer.forget(space);
    core.set_remote_role(space, None);
    core.set_remote_object_roles(space, HashMap::new());
    core.set_remote_export(space, true);
    st.sincro.set(
        space,
        Status {
            stato: "tolto".into(),
            messaggio: Some(cs_i18n::tr!("web-spazio-non-piu-sul-server")),
            ..Default::default()
        },
    );
    core.notify_sync_status(space);
    // Uno spazio nostro, ceduto uscendo: chi lo riceve ha accettato. Qui non resta niente
    // (1 dicembre 2026); il contenuto è sul server, suo.
    if let Some(to) = before.as_ref().filter(|s| revoked && is_own(&s.ruolo)).and_then(|s| s.ceduto_a) {
        let name = core.space_meta_for_sync(space).map(|m| m.name).unwrap_or_default();
        core.notify_space_handed_over(space, name, crate::persone::nome(st, to));
        match core.purge_received_space(space) {
            Ok(()) => tracing::info!(%space, a = %to, "spazio ceduto: la copia qui è eliminata"),
            Err(e) => tracing::warn!(%space, "spazio ceduto, ma la copia qui non si elimina: {e}"),
        }
        return;
    }
    let Some(state) = before.filter(|s| revoked && !is_own(&s.ruolo)) else { return };
    let docs = state.documenti.as_ref();
    // Tutti i documenti ricevuti erano stati ceduti a noi (e portati in un nostro spazio): non è
    // un accesso tolto, e qui non resta niente.
    if docs.is_some_and(|d| !d.ceduti.is_empty() && d.radici.iter().all(|r| d.ceduti.contains(r))) {
        st.sincro.forget_doc_key(space);
        let _ = core.purge_received_space(space);
        return;
    }
    let meta = core.space_meta_for_sync(space).ok();
    let name = meta.as_ref().map(|m| m.name.clone()).unwrap_or_default();
    let owner = docs
        .map(|d| d.proprietario)
        .or(state.proprietario)
        .or_else(|| meta.as_ref().map(|m| m.owner).filter(|o| !o.is_nil()))
        .and_then(|o| crate::persone::nome(st, o));
    core.notify_access_revoked(space, name, owner, docs.map(|d| d.radici.clone()).unwrap_or_default(), true, true);
    st.sincro.forget_doc_key(space);
    match core.purge_received_space(space) {
        Ok(()) => tracing::info!(%space, "accesso tolto: la copia ricevuta è eliminata"),
        Err(e) => tracing::warn!(%space, "accesso tolto, ma la copia qui non si elimina: {e}"),
    }
}

/// The offers for the app user: spaces (or documents) shared with them and not
/// yet here, and spaces and documents being handed over to them. When they
/// change since the last round, the open windows are notified to show them.
///
/// Builds a sorted list of `spazio:<id>`, `cessione:<id>` and
/// `documento:<id>:<object>` keys from the server roles; only when that list
/// differs from the one seen at the previous round the app is notified with the
/// `SyncOffers` event.
fn note_offers(st: &AppState, me: Uuid, roles: &HashMap<Uuid, Value>) {
    let core = st.core();
    let here: HashSet<Uuid> = core.list_spaces(&Actor::local()).map(|l| l.into_iter().map(|m| m.id).collect()).unwrap_or_default();
    let mut keys = Vec::new();
    for (id, info) in roles {
        if !here.contains(id) && !is_own(info["ruolo"].as_str().unwrap_or("proprietario")) {
            keys.push(format!("spazio:{id}"));
        }
        if info["cessione"]["a"] == json!(me) {
            keys.push(format!("cessione:{id}"));
        }
        for c in info["cessioni_documenti"].as_array().into_iter().flatten() {
            if c["a"] == json!(me) && c["spazio_nuovo"].is_null() {
                keys.push(format!("documento:{id}:{}", c["oggetto"]));
            }
        }
    }
    keys.sort();
    let mut seen = st.sincro.offers.lock().unwrap_or_else(|e| e.into_inner());
    if seen.as_ref() != Some(&keys) {
        *seen = Some(keys);
        drop(seen);
        core.notify_sync_offers();
    }
}

/// The spaces on the server for this account: id → what the server says of it
/// (`ruolo`, `proprietario`, `esporta`, `documenti`, the pending handovers…). Also remembers the names of the people in those spaces.
///
/// GETs `/api/sync/stato`; a failed request returns the `ApiError` built by the
/// remote. The `persone` list in the reply is stored with
/// [`crate::persone::ricorda`] so the names are known later.
pub(crate) async fn server_roles(st: &AppState, remote: &Remote) -> Result<HashMap<Uuid, Value>, ApiError> {
    let (s, v) = remote.json(remote.req(reqwest::Method::GET, "/api/sync/stato")).await?;
    if !s.is_success() {
        return Err(remote.failed(s, &v));
    }
    crate::persone::ricorda(st, &v["persone"]);
    Ok(v["spazi"].as_array().into_iter().flatten().filter_map(|x| Some((x["id"].as_str()?.parse().ok()?, x.clone()))).collect())
}

/// One round over a single space: pull, send, and repeat when the server had
/// newer things; returns the resulting [`Status`].
///
/// First resolves the space key ([`dek_of`]): a locked or keyless space stops
/// here with a `bloccato`/`chiave` status. Then, for up to 4 rounds, the server
/// changes are pulled ([`pull`]), the share files and handovers are applied
/// (owner only), the local changes are pushed ([`push`]) and the state is saved;
/// `again` from the push (a conflict, or a registry written elsewhere)
/// continues the loop. The final [`Status`] carries the sent/received counts,
/// the conflicts, and the lengths of the alarm and pending lists.
async fn sync_space(st: &AppState, remote: &Remote, space: Uuid, mut state: SpaceState, ruolo: &str) -> Result<Status, ApiError> {
    let core = st.core();
    let mut dek = match dek_of(st, space, &state) {
        Ok(k) => k,
        Err(Skip::Locked) => {
            return Ok(Status {
                stato: "bloccato".into(),
                messaggio: Some(cs_i18n::tr!("web-spazio-cifrato-chiuso-sincronizza-quando")),
                ultimo: state.ultimo,
                conflitti: state.conflitti,
                ..Default::default()
            })
        }
        Err(Skip::NoKey) => {
            return Ok(Status {
                stato: "chiave".into(),
                messaggio: Some(cs_i18n::tr!("web-apri-portachiavi-sincronizzare-questo-spazio")),
                ultimo: state.ultimo,
                ..Default::default()
            })
        }
    };
    let _ = st.sincro.set(
        space,
        Status { stato: "in_corso".into(), ultimo: state.ultimo, conflitti: state.conflitti, allarmi: state.allarmi.len(), ..Default::default() },
    );
    // Un `space.json` nostro mandato senza firma (prima del 21 novembre, o da un computer senza
    // chiave di firma): si rimanda firmato, perché chi riceve lo spazio accetta gli slot (e lo
    // scarica) solo con la firma del proprietario (30 novembre 2026).
    if ruolo == "proprietario" && crate::firme::my_key(st).is_some() {
        if let Some(e) = state.voci.get_mut("space.json").filter(|e| e.firmato.is_none()) {
            e.hash.clear();
        }
    }
    if state.riletto < RILETTURA {
        state.cursore = 0;
        state.riletto = RILETTURA;
    }
    if state.sigilli < CONTROLLO_SIGILLI {
        if is_own(ruolo) && state.modo == "chiaro" {
            reseal_old_key(st, space, &mut state, &dek);
            reseal_space_json(st, remote, space, &mut state, &dek).await?;
        }
        state.sigilli = CONTROLLO_SIGILLI;
    }
    let (mut sent, mut got, mut conflicts) = (0, 0, 0);
    for _round in 0..4 {
        let (g, c) = pull(st, remote, space, &mut state, &mut dek).await?;
        got += g;
        conflicts += c;
        if ruolo == "proprietario" {
            // I documenti condivisi (fase 10.8b): un figlio o un commento nuovo, una chiave nuova.
            let force: Vec<Uuid> = std::mem::take(&mut state.riscrivi_condivisioni).into_iter().collect();
            let mut force = force;
            force.extend(crate::documenti::apply_handovers(st, remote, space, &mut state).await?);
            force.extend(crate::documenti::apply_requests(st, remote, space, &mut state, &dek).await?);
            sent += crate::documenti::update_shares(st, remote, space, &mut state, &dek, &force).await?;
        }
        let (s, again) = push(st, remote, space, &mut state, &dek, ruolo).await?;
        sent += s;
        // I file di condivisione dicono la versione di ogni oggetto (30 novembre 2026): dopo
        // aver mandato, si riscrivono con le versioni nuove nello stesso giro, così chi riceve
        // i documenti trova insieme l'oggetto e la conferma (se no la sua copia restava indietro
        // di un giro, e le sue modifiche andavano in conflitto).
        if ruolo == "proprietario" && s > 0 {
            sent += crate::documenti::update_shares(st, remote, space, &mut state, &dek, &[]).await?;
        }
        save_state(&core, space, &state)?;
        if !again {
            break;
        }
    }
    state.ultimo = now();
    state.errore = None;
    state.conflitti = conflicts;
    save_state(&core, space, &state)?;
    if sent + got > 0 {
        tracing::info!(%space, inviati = sent, ricevuti = got, conflitti = conflicts, "sincronizzato");
    }
    Ok(Status {
        stato: "ok".into(),
        messaggio: None,
        ultimo: state.ultimo,
        conflitti: conflicts,
        inviati: sent,
        ricevuti: got,
        allarmi: state.allarmi.len(),
        in_attesa: state.in_attesa.len(),
    })
}

/// The server copies sealed with an old key, in a clear space of ours, marked to be sent
/// again (21 dicembre 2026). Up to then the sealer kept using the key it had in memory when the
/// space got a new sync key (synced again, with another server, without restarting the app):
/// the other devices, with the new key, could not open those files («campi non si apre») nor
/// the name of the space. Only the computer that sent them has them in clear, so it sends again
/// the objects whose merge base (the copy on the server, kept only by who sent or received it)
/// does not open with the current key: a device that never received them has no base and
/// sends nothing. `space.json` is checked against the server ([`reseal_space_json`]); the
/// revisions are not sent again (they have no base to check, and a device could send only the
/// ones it has). Returns how many.
fn reseal_old_key(st: &AppState, space: Uuid, state: &mut SpaceState, dek: &SpaceKey) -> usize {
    let core = st.core();
    let sealer = &st.sincro.sealer;
    let mut n = 0;
    for (key, e) in state.voci.iter_mut() {
        let again = key.starts_with("objects/")
            && std::fs::read(base_path(&core, space, key)).is_ok_and(|bytes| {
                sealer
                    .open_object_keys(space, &bytes, &|id, g, c| Some(crate::documenti::object_key_of(dek, space, id, g, c)))
                    .is_err()
            });
        if again && !e.hash.is_empty() {
            e.hash.clear();
            n += 1;
        }
    }
    if n > 0 {
        tracing::info!(%space, file = n, "copie sul server da rimandare con la chiave di adesso");
    }
    n
}

/// `space.json` on the server with the name sealed with an old key ([`reseal_old_key`]): it is
/// sent again, but only from a device that has the real name. One that has only the
/// provisional name (it could not open the one on the server: a phone that downloaded the space
/// meanwhile) would put that one on the server in place of the real one.
async fn reseal_space_json(st: &AppState, remote: &Remote, space: Uuid, state: &mut SpaceState, dek: &SpaceKey) -> Result<(), ApiError> {
    let Some(entry) = state.voci.get("space.json").filter(|e| !e.hash.is_empty()) else { return Ok(()) };
    let local = st.core().space_meta_for_sync(space)?.name;
    let provisional = cs_i18n::lingue().iter().any(|l| cs_i18n::tr_in(l.tag, "core-spazio-sincronizzato", None) == local);
    if provisional {
        return Ok(());
    }
    let Some(got) = download(remote, space, &["space.json"]).await?.remove("space.json") else { return Ok(()) };
    if got.rev != entry.rev {
        return Ok(()); // cambiato altrove: lo porta il giro
    }
    let v: Value = serde_json::from_slice(&got.bytes).unwrap_or_default();
    let readable = match serde_json::from_value::<Envelope>(v["cifratura"]["nome"].clone()) {
        Ok(env) => st.sincro.sealer.open_space_text(space, dek, "nome", &env).is_some(),
        Err(_) => true, // senza nome cifrato non c'è niente da rimandare
    };
    if !readable {
        if let Some(e) = state.voci.get_mut("space.json") {
            e.hash.clear();
        }
        tracing::info!(%space, "space.json sul server con la chiave vecchia: si rimanda");
    }
    Ok(())
}

/// Pulls the entries changed on the server since the cursor. Returns (received, conflicts).
///
/// With the space registry (`registro.rs`) only what the registry confirms is
/// applied: first `space.json` (which may bring a new key), then the registry,
/// then everything else.
///
/// A `space_gone` error is raised when the server no longer has the space for
/// this account. The cursor advances to the server's `seq`; a `ricomincia`
/// reply prunes locally the files the server no longer has (unless they changed
/// here, or the registry still confirms them).
async fn pull(st: &AppState, remote: &Remote, space: Uuid, state: &mut SpaceState, dek: &mut SpaceKey) -> Result<(usize, usize), ApiError> {
    let core = st.core();
    let (mut got, mut conflicts) = (0, 0);
    // 1. L'elenco delle modifiche (tutte le pagine; di un file conta l'ultima).
    let mut listed: BTreeMap<String, Value> = BTreeMap::new();
    let mut ricomincia = false;
    let mut cursore = state.cursore;
    loop {
        let path = format!("/api/sync/spazi/{space}/modifiche?da={cursore}&max={PAGE}");
        let (s, m) = remote.json(remote.req(reqwest::Method::GET, &path)).await?;
        if s == StatusCode::NOT_FOUND && m["error"] == "not_found" {
            return Err(ApiError::new(StatusCode::NOT_FOUND, "space_gone", cs_i18n::tr!("web-spazio-non-piu-sul-server-2")));
        }
        if !s.is_success() {
            return Err(remote.failed(s, &m));
        }
        ricomincia |= m["ricomincia"] == json!(true);
        for v in m["voci"].as_array().into_iter().flatten() {
            if let Some(k) = v["chiave"].as_str() {
                listed.insert(k.to_owned(), v.clone());
            }
        }
        cursore = m["seq"].as_u64().unwrap_or(cursore);
        if m["altre"] != json!(true) {
            break;
        }
    }
    let impronta_of = |v: &Value| if v["eliminato"] == json!(true) { String::new() } else { v["impronta"].as_str().unwrap_or_default().to_owned() };

    // 2. `space.json` per primo: se porta una chiave nuova (qualcuno è uscito), gli altri file
    // (e il registro) sono cifrati con quella. Si controlla con il registro subito dopo.
    let mut space_json_checked = None;
    if let Some(v) = listed.get("space.json").cloned() {
        let rev = v["rev"].as_u64().unwrap_or(0);
        if v["eliminato"] != json!(true) && state.voci.get("space.json").is_none_or(|e| e.rev != rev) {
            if let Some(g) = download(remote, space, &["space.json"]).await?.remove("space.json") {
                ensure_signers(st, remote, state, [&g]).await;
                // Prima del registro (che arriva dopo). Una firma che non torna (l'allarme è
                // già dato) ferma tutto il file: gli slot decidono la chiave dello spazio.
                match check_signature(st, space, state, "space.json", &g) {
                    Err(()) => {
                        if is_own(&state.ruolo) {
                            resend_space_json(state, g.rev);
                        }
                    }
                    Ok(signer) => {
                        let (rev, bytes) = (g.rev, g.bytes);
                        match apply_remote(st, space, state, dek, "space.json", rev, &bytes, false, signer) {
                            Ok(_) => {
                                got += 1;
                                space_json_checked = Some((rev, registro::impronta(&bytes)));
                            }
                            Err(e) if e.error == "unreadable" => tracing::warn!(%space, "{}", e.message),
                            Err(e) => return Err(e),
                        }
                    }
                }
            }
        }
    }

    // 3. Il registro.
    if let Some(v) = listed.get(registro::FILE).cloned() {
        let rev = v["rev"].as_u64().unwrap_or(0);
        if v["eliminato"] != json!(true) && state.registro.as_ref().is_none_or(|n| n.rev != rev) {
            if let Some(g) = download(remote, space, &[registro::FILE]).await?.remove(registro::FILE) {
                ensure_signers(st, remote, state, [&g]).await;
                if check_signature(st, space, state, registro::FILE, &g).is_ok() {
                    receive_registro(space, state, dek, g.rev, &g.bytes);
                }
            }
        }
    }
    if let Some((rev, imp)) = space_json_checked {
        if let Esito::Allarme(m) = registro::decidi(state.registro.as_ref().map(|n| &n.dati), "space.json", rev, &imp) {
            allarme(space, state, m);
        }
    }

    // 4. Il resto.
    let mut wanted: Vec<(String, u64, bool)> = Vec::new();
    let mut expected: HashMap<String, String> = HashMap::new();
    let files = local_files(&core, space, &st.sincro.sealer, dek, &state.voci);
    let hist = local_history(&core, space, state);
    // Chi ha dei documenti condivisi (fase 10.8b) scrive senza il registro (non ha la chiave
    // dello spazio): ciò che manda, firmato da lui, si applica, e lo si registra da qui.
    let doc_people: HashSet<Uuid> = state.condivisioni.keys().copied().collect();
    let mut by_doc_people: HashMap<String, Uuid> = HashMap::new();
    for (key, v) in &listed {
        if key == "space.json" || key == registro::FILE {
            continue;
        }
        let Some(rev) = v["rev"].as_u64() else { continue };
        // Le richieste di condivisione (`documenti/richieste.rs`): le applica il proprietario,
        // a parte; non sono file dello spazio.
        if let Some(u) = crate::documenti::request_user(key) {
            if v["eliminato"] == json!(true) {
                state.richieste.remove(&u);
            } else if state.ruolo.is_empty() || state.ruolo == "proprietario" {
                state.richieste.insert(u, rev);
            }
            continue;
        }
        // Una revisione scollegata (solo qui o solo sul server): ciò che il server dice non la
        // tocca. Eliminata là (da qui o da un altro computer), la copia del server non c'è più.
        if state.storia_scollegata(key) {
            if v["eliminato"] == json!(true) {
                state.voci.remove(key);
                state.storia_solo_server.remove(key);
            }
            continue;
        }
        let entry = state.voci.get(key).cloned();
        // La nostra scrittura (anche un file di condivisione eliminato da qui, che non ha più
        // una voce ma aspetta il registro).
        if entry.as_ref().is_some_and(|e| e.rev == rev) || state.da_registrare.get(key).is_some_and(|d| d.rev == rev) {
            state.in_attesa.remove(key);
            continue;
        }
        let imp = impronta_of(v);
        let reg = state.registro.as_ref().map(|n| &n.dati);
        match registro::decidi(reg, key, rev, &imp) {
            Esito::Applica => {
                state.in_attesa.remove(key);
            }
            // Anche il proprio file di condivisione, eliminato da chi esce.
            Esito::Attendi
                if v["autore"].as_str().and_then(|a| a.parse().ok()).is_some_and(|a: Uuid| {
                    doc_people.contains(&a)
                        && (key.starts_with("objects/") || key.starts_with("media/") || (crate::documenti::share_user(key) == Some(a) && v["eliminato"] == json!(true)))
                }) =>
            {
                state.in_attesa.remove(key);
                by_doc_people.insert(key.clone(), v["autore"].as_str().and_then(|a| a.parse().ok()).unwrap_or_default());
            }
            // Un file di condivisione che il registro non conferma, in uno spazio nostro: i file
            // di condivisione li scriviamo solo noi, quindi non è nostro (il server lo ha
            // cambiato, revisione di sicurezza del 30 novembre 2026, A2). Si riscrive il nostro.
            Esito::Attendi
                if is_own(&state.ruolo)
                    && v["eliminato"] != json!(true)
                    && crate::documenti::share_user(key).is_some_and(|u| state.condivisioni.contains_key(&u)) =>
            {
                if let Some(u) = crate::documenti::share_user(key) {
                    state.riscrivi_condivisioni.insert(u);
                }
                if let Some(e) = state.voci.get_mut(key) {
                    e.rev = rev;
                }
                state.in_attesa.remove(key);
                continue;
            }
            Esito::Attendi => {
                let a = state.in_attesa.entry(key.clone()).or_insert_with(|| Attesa { rev, dal: now(), segnalata: false });
                a.rev = a.rev.max(rev);
                continue;
            }
            Esito::Dopo => continue,
            Esito::Allarme(m) => {
                allarme(space, state, m);
                continue;
            }
        }
        if reg.is_some() && registro::nel_registro(key) && !imp.is_empty() {
            expected.insert(key.clone(), imp.clone());
        }
        let changed_here = if history_key(key).is_some() {
            history_changed(&hist, key, entry.as_ref())
        } else {
            local_changed(&core, space, key, files.get(key), entry.as_ref()) && !unsendable(&core, space, key, state)
        };
        if v["eliminato"] == json!(true) {
            if let Some(u) = crate::documenti::share_user(key) {
                state.condivisioni.remove(&u);
                state.voci.remove(key);
                if by_doc_people.get(key) == Some(&u) {
                    state.da_registrare.insert(key.clone(), registro::Voce { rev, impronta: String::new(), da: Some(u) });
                }
                continue;
            }
            if changed_here {
                // Cambiato qui, eliminato là: resta, e si rimanda (base: la tombstone).
                state.voci.insert(key.to_owned(), Entry { rev, ..Default::default() });
            } else {
                delete_local(&core, space, key, entry.as_ref())?;
                state.voci.remove(key);
                let _ = std::fs::remove_file(base_path(&core, space, key));
                got += 1;
            }
        } else {
            wanted.push((key.to_owned(), rev, changed_here));
        }
    }
    // La cronologia per ultima: gli oggetti ci sono già.
    wanted.sort_by_key(|(k, _, _)| k.starts_with("history/"));
    for chunk in wanted.chunks(DOWNLOAD_CHUNK) {
        let keys: Vec<&str> = chunk.iter().map(|(k, _, _)| k.as_str()).collect();
        let by_key = download(remote, space, &keys).await?;
        ensure_signers(st, remote, state, by_key.values()).await;
        for (key, _, changed_here) in chunk {
            let Some(g) = by_key.get(key) else { continue };
            let (rev, bytes) = (&g.rev, &g.bytes);
            if let Some(exp) = expected.get(key) {
                if registro::impronta(bytes) != *exp {
                    allarme(space, state, cs_i18n::tr!("web-contenuto-mandato-dal-server-non", key = key));
                    continue;
                }
            }
            let Ok(signer) = check_signature(st, space, state, key, g) else { continue };
            if let Some(&autore) = by_doc_people.get(key) {
                if signer != Some(autore) {
                    // Senza la firma di chi l'ha mandato non lo conferma nessuno.
                    allarme(space, state, cs_i18n::tr!("web-documenti-firma-mancante", key = key));
                    continue;
                }
            }
            match apply_remote(st, space, state, dek, key, *rev, bytes, *changed_here, signer) {
                Ok(c) => {
                    conflicts += c;
                    got += 1;
                    if let Some(&autore) = by_doc_people.get(key) {
                        state.da_registrare.insert(key.clone(), registro::Voce { rev: *rev, impronta: registro::impronta(bytes), da: Some(autore) });
                    }
                }
                // Un file che non si apre (cifrato con una chiave che qui non c'è, o
                // manomesso) si salta e si segnala: non ferma gli altri.
                Err(e) if e.error == "unreadable" => {
                    tracing::warn!(%space, chiave = %key, "{}", e.message);
                    state.errore = Some(e.message);
                }
                Err(e) => return Err(e),
            }
        }
    }
    state.cursore = cursore;
    save_state(&core, space, state)?;
    // Il cursore era troppo vecchio: ciò che il server non ha più, e qui non è cambiato, va via
    // (se il registro non dice che c'è).
    if ricomincia {
        let files = local_files(&core, space, &st.sincro.sealer, dek, &state.voci);
        let hist = local_history(&core, space, state);
        let reg = state.registro.as_ref().map(|n| n.dati.clone());
        let gone: Vec<String> = state
            .voci
            .keys()
            .filter(|k| !listed.contains_key(*k) && *k != "space.json" && crate::documenti::share_user(k).is_none() && !state.storia_scollegata(k))
            .filter(|k| reg.as_ref().is_none_or(|r| r.file.get(*k).is_none_or(|e| e.eliminato())))
            .cloned()
            .collect();
        for key in gone {
            let entry = state.voci.get(&key).cloned();
            let changed = if history_key(&key).is_some() {
                history_changed(&hist, &key, entry.as_ref())
            } else {
                local_changed(&core, space, &key, files.get(&key), entry.as_ref())
            };
            if !changed {
                delete_local(&core, space, &key, entry.as_ref())?;
                state.voci.remove(&key);
            }
        }
    }
    // 5. Ciò che il registro dà più nuovo di quello che si ha (confermato dopo, o che il
    // server non ha mandato): lo si chiede, e si controlla.
    let (g, c) = resolve_registro(st, remote, space, state, dek).await?;
    got += g;
    conflicts += c;
    save_state(&core, space, state)?;
    Ok((got, conflicts))
}

/// A file downloaded from the server: version, bytes, and the signature with
/// who the server says sent it.
pub(crate) struct Got {
    /// The server revision of the file.
    pub rev: u64,
    /// The content of the file (encrypted, as stored on the server).
    pub bytes: Vec<u8>,
    /// `(signer, signature)`: who the server attributes the signature to,
    /// when it is present.
    pub firma: Option<(Uuid, Vec<u8>)>,
}

/// Downloads files from the server: key → (revision, bytes, signature).
///
/// POSTs the `chiavi` list to `/api/sync/spazi/{space}/scarica`; the rows of
/// the reply carrying a `chiave` plus base64 `dati`/`firma` become [`Got`]
/// values. The server answers in the order of the list and stops when the reply is too
/// big (`altre: true`): the keys after the last one it sent are asked for again, until it
/// has no more. A key missing from the result is not on the server (or was refused).
/// Returns the `ApiError` built by the remote when a request fails.
pub(crate) async fn download(remote: &Remote, space: Uuid, keys: &[&str]) -> Result<HashMap<String, Got>, ApiError> {
    let mut out = HashMap::new();
    let mut todo = keys;
    while !todo.is_empty() {
        let (s, r) = remote
            .json(remote.req(reqwest::Method::POST, &format!("/api/sync/spazi/{space}/scarica")).timeout(TRANSFER_TIMEOUT).json(&json!({ "chiavi": todo })))
            .await?;
        if !s.is_success() {
            return Err(remote.failed(s, &r));
        }
        // Senza l'elenco la risposta non dice niente: non vuol dire che i file non ci sono.
        if !r["voci"].is_array() {
            return Err(ApiError::new(StatusCode::BAD_GATEWAY, "server_error", cs_i18n::tr!("web-risposta-server-incompleta")));
        }
        let mut last = None;
        for x in r["voci"].as_array().into_iter().flatten() {
            let Some(key) = x["chiave"].as_str() else { continue };
            last = last.max(todo.iter().position(|k| *k == key));
            let firma = (|| Some((x["firmatario"].as_str()?.parse().ok()?, b64d(x["firma"].as_str()?)?)))();
            if let (Some(rev), Some(bytes)) = (x["rev"].as_u64(), x["dati"].as_str().and_then(b64d)) {
                out.insert(key.to_owned(), Got { rev, bytes, firma });
            }
        }
        // Si va sempre avanti nell'elenco: un server che non manda niente non fa girare a vuoto.
        match last {
            Some(i) if r["altre"] == json!(true) => todo = &todo[i + 1..],
            _ => break,
        }
    }
    Ok(out)
}

/// Verifies the signature of a received version (call [`ensure_signers`] first
/// for its signer's keys). `Err(())`: it must not be applied, and the alarm is
/// already given. `Ok`: who signed it, when the signature is verified.
pub(crate) fn check_signature(st: &AppState, space: Uuid, state: &mut SpaceState, key: &str, got: &Got) -> Result<Option<Uuid>, ()> {
    use crate::firme::Verdetto;
    let imp = registro::impronta(&got.bytes);
    let v = crate::firme::verify(st, &state.server, got.firma.as_ref(), space, key, &imp);
    let name = |u: Uuid| crate::persone::nome(st, u).unwrap_or_else(|| cs_i18n::tr!("web-te"));
    if let Verdetto::Falsa(u) = v {
        allarme(
            space,
            state,
            cs_i18n::tr!("web-firma-attribuita-non-valida-file", key = key, v1 = name(u)),
        );
        return Err(());
    }
    // Il registro dice chi l'ha firmato: senza quella firma, il server l'ha tolta o cambiata.
    let expected = state.registro.as_ref().and_then(|n| n.dati.file.get(key)).filter(|e| e.rev == got.rev).and_then(|e| e.da);
    if let Some(x) = expected {
        let ok = matches!(v, Verdetto::Verificata(u) | Verdetto::NonVerificabile(u) if u == x);
        // Una versione nostra che il server ha senza firma: mandata prima delle firme e
        // rimandata uguale dopo, quando il server teneva la versione di prima senza firma. Il
        // contenuto torna con il registro (l'impronta si controlla prima): la si accetta e la
        // si rimanda firmata, così il server la ha come dice il registro.
        if !ok && x == state.utente && v == Verdetto::NonFirmata {
            state.da_rifirmare.insert(key.to_owned());
            return Ok(None);
        }
        if !ok {
            allarme(space, state, cs_i18n::tr!("web-secondo-registro-dello-spazio-ha", key = key, v1 = name(x)));
            return Err(());
        }
    }
    Ok(v.signer())
}

/// Fetches the signing keys of everyone who signed these files.
///
/// Collects the signers named in the `firma` fields of the files and makes sure
/// their keys are known (asking the server through [`crate::firme::ensure_keys`]
/// when needed) before the signatures are verified.
pub(crate) async fn ensure_signers<'a>(st: &AppState, remote: &Remote, state: &SpaceState, got: impl IntoIterator<Item = &'a Got>) {
    let people: Vec<Uuid> = got.into_iter().filter_map(|g| g.firma.as_ref().map(|(u, _)| *u)).collect();
    if !people.is_empty() {
        crate::firme::ensure_keys(st, remote, &state.server, state.utente, people).await;
    }
}

/// A registry received from the server: opens and accepts it (or raises an
/// alarm). Returns `false` when it was rejected.
fn receive_registro(space: Uuid, state: &mut SpaceState, dek: &SpaceKey, rev: u64, bytes: &[u8]) -> bool {
    let Some(r) = registro::apri(space, dek, bytes) else {
        allarme(space, state, cs_i18n::tr!("web-registro-dello-spazio-sul-server"));
        return false;
    };
    match registro::accetta(state.registro.as_ref(), rev, r) {
        Ok(n) => {
            state.registro = Some(n);
            true
        }
        Err(m) => {
            allarme(space, state, m);
            false
        }
    }
}

/// After receiving: the files the registry gives as newer than what we have
/// (pending changes now confirmed, or ones the server had not sent) are fetched
/// and applied when they match the registry; confirmed deletions are done.
/// Overdue pending entries become an alarm.
async fn resolve_registro(st: &AppState, remote: &Remote, space: Uuid, state: &mut SpaceState, dek: &mut SpaceKey) -> Result<(usize, usize), ApiError> {
    let Some(reg) = state.registro.as_ref().map(|n| n.dati.clone()) else { return Ok((0, 0)) };
    let core = st.core();
    let (mut got, mut conflicts) = (0, 0);
    let files = local_files(&core, space, &st.sincro.sealer, dek, &state.voci);
    let mut fetch: Vec<String> = Vec::new();
    for (key, e) in &reg.file {
        if key == "space.json" {
            continue; // arriva sempre per primo, e si controlla allora
        }
        let ours = state.voci.get(key).cloned();
        if ours.as_ref().map_or(0, |o| o.rev) >= e.rev {
            continue;
        }
        // Scritto (o eliminato) da qui dopo, il registro non lo sa ancora: lo saprà da questo giro.
        if state.da_registrare.get(key).is_some_and(|d| d.rev >= e.rev) {
            continue;
        }
        if e.eliminato() {
            if let Some(o) = &ours {
                if local_changed(&core, space, key, files.get(key), Some(o)) {
                    state.voci.insert(key.clone(), Entry { rev: e.rev, ..Default::default() });
                } else {
                    delete_local(&core, space, key, Some(o))?;
                    state.voci.remove(key);
                    let _ = std::fs::remove_file(base_path(&core, space, key));
                    got += 1;
                }
            }
            state.in_attesa.remove(key);
        } else {
            fetch.push(key.clone());
        }
    }
    for chunk in fetch.chunks(DOWNLOAD_CHUNK) {
        let keys: Vec<&str> = chunk.iter().map(String::as_str).collect();
        let by_key = download(remote, space, &keys).await?;
        ensure_signers(st, remote, state, by_key.values()).await;
        let files = local_files(&core, space, &st.sincro.sealer, dek, &state.voci);
        for key in chunk {
            let e = &reg.file[key];
            match by_key.get(key).map(|g| (&g.rev, &g.bytes, g)) {
                Some((rev, bytes, g)) if *rev == e.rev && registro::impronta(bytes) == e.impronta => {
                    let Ok(signer) = check_signature(st, space, state, key, g) else { continue };
                    let entry = state.voci.get(key).cloned();
                    let changed_here = local_changed(&core, space, key, files.get(key), entry.as_ref()) && !unsendable(&core, space, key, state);
                    match apply_remote(st, space, state, dek, key, *rev, bytes, changed_here, signer) {
                        Ok(c) => {
                            conflicts += c;
                            got += 1;
                            state.in_attesa.remove(key);
                        }
                        Err(err) if err.error == "unreadable" => tracing::warn!(%space, chiave = %key, "{}", err.message),
                        Err(err) => return Err(err),
                    }
                }
                // Più nuovo del registro: aspetta il registro dopo.
                Some((rev, _, _)) if *rev > e.rev => {
                    state.in_attesa.entry(key.clone()).or_insert_with(|| Attesa { rev: *rev, dal: now(), segnalata: false });
                }
                Some((rev, _, _)) if *rev == e.rev => {
                    allarme(space, state, cs_i18n::tr!("web-contenuto-mandato-dal-server-non", key = key));
                }
                Some(_) => allarme(space, state, cs_i18n::tr!("web-server-manda-versione-piu-vecchia", key = key)),
                None => allarme(space, state, cs_i18n::tr!("web-server-non-manda-file-registro", key = key)),
            }
        }
    }
    // Le attese: quelle che ora si hanno (o superate) via; le altre, dopo un giorno, allarme.
    let now = now();
    let voci = &state.voci;
    state.in_attesa.retain(|k, a| voci.get(k).is_none_or(|e| e.rev < a.rev));
    let mut late = Vec::new();
    for (k, a) in state.in_attesa.iter_mut() {
        if !a.segnalata && now.saturating_sub(a.dal) > registro::ATTESA_MAX {
            a.segnalata = true;
            late.push(k.clone());
        }
    }
    for k in late {
        allarme(
            space,
            state,
            cs_i18n::tr!("web-modifica-arrivata-dal-server-non", k = k),
        );
    }
    Ok((got, conflicts))
}

/// Whether a local change will never be sent (as commenter, resolving another
/// person's comment here: only the "resolved by…" note goes out, not the file):
/// what arrives from the server counts.
///
/// Only true for the restricted roles (`commentatore`, `lettore`, `editor`)
/// combined with an object-level reader or commenter role on that document: a
/// change the server would reject (e.g. editing something we may only read)
/// must not cause the received version to be overwritten.
pub(crate) fn unsendable(core: &Core, space: Uuid, key: &str, state: &SpaceState) -> bool {
    if !matches!(state.ruolo.as_str(), "commentatore" | "lettore" | "editor") {
        return false;
    }
    let Some(id) = object_id(key) else { return false };
    // Il ruolo su quel documento (dei documenti ricevuti possono averne di diversi).
    let role = core.role_on(&Actor::local(), space, id);
    let reader = matches!(role, Some(cs_core::Role::Reader));
    if !reader && !matches!(role, Some(cs_core::Role::Commenter)) {
        return false;
    }
    core.read_object_for_sync(space, id)
        .is_ok_and(|o| reader || o.type_key != cs_model::COMMENT_TYPE || comment_author(&o).is_some_and(|c| c != state.utente))
}

/// Who wrote a comment (the `autore` field; `None` when missing or implicit).
pub(crate) fn comment_author(o: &cs_model::Object) -> Option<Uuid> {
    o.fields.get(cs_model::COMMENT_AUTHOR).and_then(|v| v.as_str()).and_then(|s| s.parse::<Uuid>().ok()).filter(|a| !a.is_nil())
}

/// Whether the file changed here since the last sync, from its entry state
/// (`None` path means `space.json`; a missing file was deleted here).
///
/// `space.json` is compared through [`space_fingerprint`] (only the parts that
/// are synced count, not the bytes of the file); a deleted local file counts as unchanged (the
/// send will report the deletion); a file without an entry, or whose hash
/// differs, means it changed.
pub(crate) fn local_changed(core: &Core, space: Uuid, _key: &str, file: Option<&Option<PathBuf>>, entry: Option<&Entry>) -> bool {
    match (file, entry) {
        (None, None) => false,
        (None, Some(_)) => false, // tolto qui: lo dirà l'invio
        (Some(_), None) => true,
        (Some(None), Some(e)) => space_fingerprint(core, space).is_none_or(|(f, _)| f.hash != e.hash),
        (Some(Some(path)), Some(e)) => fingerprint(path, Some(e)).is_none_or(|f| f.hash != e.hash),
    }
}

/// Deletes a synced file locally (a history revision, an object, or a media file).
///
/// Dispatches on the key: a history revision is removed through
/// [`Core::apply_synced_revisions`] (without incoming revisions), an object by
/// trashing it through [`Core::apply_synced_deletion`], a media file by its
/// entry's local name through [`Core::remove_synced_media`].
pub(crate) fn delete_local(core: &Core, space: Uuid, key: &str, entry: Option<&Entry>) -> Result<(), ApiError> {
    if let Some((object, rev)) = history_key(key) {
        core.apply_synced_revisions(space, object, Vec::new(), &[rev])?;
    } else if let Some(id) = object_id(key) {
        core.apply_synced_deletion(&Actor::local(), space, id)?;
    } else if let Some(name) = entry.and_then(|e| e.nome.as_deref()).filter(|_| key.starts_with("media/")) {
        core.remove_synced_media(space, name)?;
    }
    Ok(())
}

/// Applies a received file here (or merges it with the locally changed one).
/// Returns the number of conflicts.
///
/// Dispatches on the key kind: `space.json` (slots, key changes, name and
/// order), share files, objects (opened and, when changed here, merged with the
/// local copy over the stored base), history revisions, and media. Files that
/// cannot be opened are reported with an "unreadable" [`ApiError`] (HTTP 502)
/// without stopping the other files; any other error aborts the round. The
/// merge base of each received object is stored for the next merge.
#[allow(clippy::too_many_arguments)]
fn apply_remote(
    st: &AppState,
    space: Uuid,
    state: &mut SpaceState,
    dek: &mut SpaceKey,
    key: &str,
    rev: u64,
    bytes: &[u8],
    changed_here: bool,
    signer: Option<Uuid>,
) -> Result<usize, ApiError> {
    let core = st.core();
    let sealer = &st.sincro.sealer;
    let bad = |what: &str| ApiError::new(StatusCode::BAD_GATEWAY, "unreadable", format!("{key}: {what}"));
    let mut conflicts = 0;
    if key == "space.json" {
        let v: Value = serde_json::from_slice(bytes).map_err(|_| bad(&cs_i18n::tr!("web-space-json-non-valido")))?;
        let c = &v["cifratura"];
        // Gli slot (password dello spazio cambiata altrove, portachiavi nuovo, persone che
        // entrano): valgono quelli del server se si aprono con il portachiavi di qui (o con lo
        // slot «utente», per uno spazio condiviso con noi). Chi manomettesse `space.json` sul
        // server non può chiudere fuori questo computer. Se aprono una chiave **diversa**,
        // qualcuno è uscito dallo spazio: la chiave nuova vale da qui in poi.
        //
        // Gli slot valgono solo se `space.json` è firmato da chi lo scrive davvero (noi, o il
        // proprietario: `space_json_signer`). Senza quella firma il server potrebbe mettere uno
        // slot «utente» con una chiave sua, e l'app la adotterebbe (revisione di sicurezza del
        // 30 novembre 2026, A1): nome e ordine si prendono (il nome è in una busta con la
        // chiave che si ha), gli slot no, e una chiave nuova si rifiuta.
        let own = is_own(&state.ruolo);
        let trusted = signer.is_some() && signer == space_json_signer(state);
        let slots: Option<SpaceSlots> = serde_json::from_value(c.clone()).ok();
        let opened = slots.and_then(|sl| open_slots(st, space, state.utente, &sl, own).map(|k| (sl, k)));
        let mut local_slots = None;
        match opened {
            Some((sl, k)) if same_key(&k, dek) => {
                if !trusted {
                    // Il nostro `space.json` con gli slot di qualcun altro: si rimanda il nostro.
                    if own && server_slots(&core, space, state).is_none_or(|mine| mine != sl) {
                        resend_space_json(state, rev);
                        return Ok(0);
                    }
                } else if state.modo == "chiaro" {
                    state.slot = Some(sl);
                } else {
                    local_slots = Some(sl);
                }
            }
            // Una chiave che lo spazio ha già avuto: il server rimanda un `space.json` vecchio
            // (con dentro, magari, lo slot di chi è stato tolto). Non la si riprende.
            Some((_, k)) if state.chiavi_vecchie.contains(&registro::impronta_chiave(&k)) => {
                allarme(space, state, cs_i18n::tr!("web-server-ha-rimandato-versione-vecchia"));
                // Il proprietario rimanda quello giusto, sopra la versione del server.
                resend_space_json(state, rev);
                return Err(bad(&cs_i18n::tr!("web-chiave-vecchia-dello-spazio-rifiutata")));
            }
            Some((sl, k)) if trusted => adopt_new_key(st, space, state, dek, sl, k)?,
            // Una chiave nuova che il proprietario non ha firmato: non la si adotta.
            Some(_) => {
                allarme(space, state, cs_i18n::tr!("web-chiave-nuova-non-firmata"));
                if own {
                    resend_space_json(state, rev);
                }
                return Err(bad(&cs_i18n::tr!("web-chiave-nuova-non-firmata-rifiutata")));
            }
            None => {
                // Il nostro `space.json` senza uno slot che si apra con il portachiavi (guastato
                // o tolto sul server): si rimanda il nostro. Con il portachiavi chiuso non lo si
                // può sapere, e non si tocca niente.
                if own && !trusted && st.crypto.master().is_some() {
                    resend_space_json(state, rev);
                    return Ok(0);
                }
            }
        }
        let dek: &SpaceKey = dek;
        let open = |what: &str| -> Option<String> {
            let env: Envelope = serde_json::from_value(c[what].clone()).ok()?;
            sealer.open_space_text(space, dek, what, &env)
        };
        let order: Option<Vec<Uuid>> = serde_json::from_value(v["root_order"].clone()).ok();
        core.apply_synced_space_meta(space, open("nome"), Some(open("ai").unwrap_or_default()), order, local_slots)?;
        let (fp, _) = space_fingerprint(&core, space).ok_or_else(|| bad(&cs_i18n::tr!("web-spazio-sparito")))?;
        state.voci.insert(key.to_owned(), Entry { rev, firmato: signer, ..fp });
        return Ok(0);
    }
    if let Some(u) = crate::documenti::share_user(key) {
        // Un file di condivisione (fase 10.8b): si ricorda com'è sul server.
        let f: crate::documenti::ShareFile = serde_json::from_slice(bytes).map_err(|_| bad(&cs_i18n::tr!("web-documenti-condivisione-non-valida")))?;
        if f.utente != u {
            return Err(bad(&cs_i18n::tr!("web-documenti-condivisione-non-valida")));
        }
        // I file di condivisione li scrive solo il proprietario (revisione di sicurezza del 30
        // novembre 2026, A2). Se è nostro e non l'abbiamo firmato noi (un altro nostro computer
        // firma come noi), non lo si prende: il server potrebbe aver inventato una persona, o
        // messo una chiave sua. Quello di una persona che conosciamo si riscrive com'è qui.
        if is_own(&state.ruolo) && signer != Some(state.utente) {
            if state.condivisioni.contains_key(&u) {
                state.riscrivi_condivisioni.insert(u);
                if let Some(e) = state.voci.get_mut(key) {
                    e.rev = rev;
                }
            } else {
                allarme(space, state, cs_i18n::tr!("web-documenti-condivisione-sconosciuta", key = key));
            }
            return Ok(0);
        }
        state.condivisioni.insert(u, f);
        state.voci.insert(key.to_owned(), Entry { rev, hash: registro::impronta(bytes), firmato: signer, ..Default::default() });
        return Ok(0);
    }
    if let Some(id) = object_id(key) {
        let remote_obj = sealer.open_object(space, dek, bytes).map_err(|e| bad(&e))?;
        let (_, gen, share) = cs_store::object_header(bytes).unwrap_or((space, 0, None));
        let dek: &SpaceKey = dek;
        if remote_obj.id != id {
            return Err(bad(&cs_i18n::tr!("web-id-diverso-dal-nome-file")));
        }
        let mut forced_push = false;
        let object = if changed_here {
            match core.read_object_for_sync(space, id) {
                Ok(local) => {
                    let base = std::fs::read(base_path(&core, space, key)).ok().and_then(|b| sealer.open_object(space, dek, &b).ok());
                    let m = cs_core::unione::merge3(base.as_ref(), &local, &remote_obj);
                    conflicts = m.conflicts;
                    forced_push = true;
                    m.object
                }
                Err(_) => remote_obj,
            }
        } else {
            remote_obj
        };
        core.apply_synced_object_signed(space, object, signer)?;
        write_atomic(&base_path(&core, space, key), bytes)?;
        let path = core.object_path_for_sync(space, id);
        let mut e = fingerprint(&path, None).ok_or_else(|| bad(&cs_i18n::tr!("web-file-non-scritto")))?;
        e.rev = rev;
        e.firmato = signer;
        e.g = gen;
        e.c = share;
        if forced_push {
            e.hash.clear(); // l'unione va mandata al server
        }
        state.voci.insert(key.to_owned(), e);
        return Ok(conflicts);
    }
    if let Some((object, r)) = history_key(key) {
        // Le revisioni si sommano: quella arrivata si aggiunge (o sostituisce la stessa, una
        // versione rinominata altrove).
        let (revision, blocks) = open_history(space, dek, object, r, bytes).ok_or_else(|| bad(&cs_i18n::tr!("web-revisione-non-apre")))?;
        let hash = revision_hash(&revision);
        core.apply_synced_revisions(space, object, vec![(revision, blocks)], &[])?;
        let (g, c) = history_family(bytes);
        state.voci.insert(key.to_owned(), Entry { rev, hash, firmato: signer, g, c, ..Default::default() });
        return Ok(0);
    }
    if key.starts_with("media/") {
        let (name, disk, share) = match sealer.unwrap_media(space, dek, bytes) {
            Some((name, sealed)) => {
                let disk = if state.modo == "cifrato" {
                    sealed
                } else {
                    sealer.open_media(space, dek, &name, &sealed).ok_or_else(|| bad(&cs_i18n::tr!("web-immagine-non-apre")))?
                };
                (name, disk, None)
            }
            // Mandata da chi ha dei documenti condivisi: cifrata con la chiave della sua
            // condivisione (fase 10.8b), che da qui si ricalcola.
            None => {
                let (name, plain, share) = crate::documenti::open_shared_media(sealer, space, dek, state, bytes)
                    .ok_or_else(|| bad(&cs_i18n::tr!("web-immagine-non-apre")))?;
                let disk = if state.modo == "cifrato" { sealer.seal_media(space, dek, &name, &plain) } else { plain };
                (name, disk, Some(share))
            }
        };
        core.apply_synced_media(space, &name, &disk)?;
        let path = core.media_dir(space).join(&name);
        let mut e = fingerprint(&path, None).ok_or_else(|| bad(&cs_i18n::tr!("web-immagine-non-scritta")))?;
        e.rev = rev;
        e.nome = Some(name);
        e.firmato = signer;
        e.c = share;
        state.voci.insert(key.to_owned(), e);
    }
    Ok(conflicts)
}

/// The content to send to the server for a local file (`space.json`, media, or
/// an object encrypted or in clear).
///
/// For `space.json` a fresh `space.json` is built (slots, sealed name and AI
/// instructions, root order, mode). Media is sealed with the space key when the
/// space is clear (or re-wrapped with the share key for received shared
/// documents); objects of a generation or a sharing are re-sealed with their
/// key; the files of an encrypted space are read from disk as they are. Files
/// not recognized end with an "internal" [`ApiError`].
fn server_form(st: &AppState, space: Uuid, state: &SpaceState, dek: &SpaceKey, key: &str, path: Option<&Path>) -> Result<Vec<u8>, ApiError> {
    let core = st.core();
    let sealer = &st.sincro.sealer;
    if key == "space.json" {
        let meta = core.space_meta_for_sync(space)?;
        let slots = match (&meta.cifratura, &state.slot) {
            (Some(c), _) => serde_json::to_value(&c.slots).map_err(internal)?,
            (None, Some(s)) => serde_json::to_value(s).map_err(internal)?,
            (None, None) => return Err(internal(cs_i18n::tr!("web-spazio-senza-slot-sincronizzazione"))),
        };
        let mut cifratura = slots;
        cifratura["nome"] = serde_json::to_value(sealer.seal_space_text(space, dek, "nome", &meta.name)).map_err(internal)?;
        if !meta.ai.istruzioni.is_empty() {
            cifratura["ai"] = serde_json::to_value(sealer.seal_space_text(space, dek, "ai", &meta.ai.istruzioni)).map_err(internal)?;
        }
        let v = json!({
            "format": meta.format,
            "id": space,
            "name": "",
            "root_order": meta.root_order,
            "cifratura": cifratura,
            "modo": state.modo,
        });
        return serde_json::to_vec_pretty(&v).map_err(internal);
    }
    let path = path.ok_or_else(|| internal(cs_i18n::tr!("web-file-senza-percorso")))?;
    let (gen, share) = state.voci.get(key).map_or((0, None), |e| (e.g, e.c));
    if key.starts_with("media/") && share.is_some() {
        // Un'immagine arrivata da chi ha dei documenti condivisi: con le chiavi della sua
        // condivisione, come l'ha mandata (fase 10.8b).
        let name = media_local_name(path).ok_or_else(|| internal(cs_i18n::tr!("web-immagine-senza-nome")))?;
        let plain = core.read_media_for_sync(space, &name)?.ok_or_else(|| internal(cs_i18n::tr!("web-immagine-senza-nome")))?;
        let sk = dek.share_key(space, share.unwrap_or_default());
        let sealed = sealer.seal_media_key(space, &sk.image_key(space, &name), &name, &plain);
        return Ok(sealer.wrap_media_key(space, &sk.names_key(space), &name, &sealed));
    }
    if key.starts_with("media/") {
        // Cifrata (già su disco, o adesso), con davanti la busta del suo nome qui.
        let name = media_local_name(path).ok_or_else(|| internal(cs_i18n::tr!("web-immagine-senza-nome")))?;
        let sealed = if state.modo == "cifrato" {
            std::fs::read(path).map_err(internal)?
        } else {
            sealer.seal_media(space, dek, &name, &std::fs::read(path).map_err(internal)?)
        };
        return Ok(sealer.wrap_media(space, dek, &name, &sealed));
    }
    if let Some(id) = object_id(key).filter(|_| gen != 0 || share.is_some()) {
        // Una generazione nuova (fase 10.8b: tolto un documento a qualcuno) o un oggetto di una
        // condivisione: si cifra da qui, con la sua chiave.
        let o = core.read_object_for_sync(space, id)?;
        return Ok(sealer.seal_object_as(space, dek, &o, gen, share));
    }
    if state.modo == "cifrato" {
        // Già cifrato su disco, con le chiavi dello spazio.
        return std::fs::read(path).map_err(internal);
    }
    if let Some(id) = object_id(key) {
        let o = core.read_object_for_sync(space, id)?;
        return Ok(sealer.seal_object(space, dek, &o));
    }
    Err(internal(cs_i18n::tr!("web-file-sconosciuto", key = key)))
}

/// Sends the files changed here (and the deletions). Returns (sent, another round is needed).
///
/// Readers send nothing; commenters only their own comments (a resolution note
/// travels as a comment of ours). After the changed files, the space registry
/// is written with the files sent from here ([`write_registro`]); `true` is
/// returned when the server's reply asks for another round (a conflict, or a
/// registry written by someone else in the meantime).
async fn push(
    st: &AppState,
    remote: &Remote,
    space: Uuid,
    state: &mut SpaceState,
    dek: &SpaceKey,
    ruolo: &str,
) -> Result<(usize, bool), ApiError> {
    // Da lettore non si manda niente (e qui lo spazio è in sola lettura).
    if ruolo == "lettore" {
        return Ok((0, false));
    }
    let owner = ruolo == "proprietario";
    for key in std::mem::take(&mut state.da_rifirmare) {
        if let Some(e) = state.voci.get_mut(&key) {
            e.hash.clear();
        }
    }
    // Da commentatore: solo i commenti (e i suggerimenti, che sono commenti), file a sé.
    let commenter = ruolo == "commentatore";
    let core = st.core();
    let mut files = local_files(&core, space, &st.sincro.sealer, dek, &state.voci);
    let mut hist = local_history(&core, space, state);
    if commenter {
        // Solo i propri: un commento di un'altra persona risolto qui viaggia come nota
        // («risolto da…», un commento nostro), e il server non accetterebbe il suo file.
        let me = state.utente;
        files.retain(|key, _| {
            object_id(key).is_some_and(|id| {
                core.read_object_for_sync(space, id).is_ok_and(|o| o.type_key == cs_model::COMMENT_TYPE && comment_author(&o).is_none_or(|c| c == me))
            })
        });
        hist.clear();
    }
    /// A file to send: key, base version, content (`None`: a deletion), and its new entry.
    type Todo = (String, u64, Option<Vec<u8>>, Option<Entry>);
    let mut todo: Vec<Todo> = Vec::new();
    for (key, path) in &files {
        if key == "space.json" && !owner {
            continue;
        }
        let old = state.voci.get(key);
        let fp = match path {
            None => space_fingerprint(&core, space).map(|(f, _)| f),
            Some(p) => fingerprint(p, old),
        };
        let Some(mut fp) = fp else { continue };
        fp.nome = path.as_deref().and_then(media_local_name).filter(|_| key.starts_with("media/"));
        if let Some(o) = old {
            fp.g = o.g;
            fp.c = o.c;
        }
        if old.is_some_and(|o| o.hash == fp.hash) {
            // Invariato; si aggiornano data e dimensione.
            if let Some(o) = state.voci.get_mut(key) {
                o.mtime = fp.mtime;
                o.size = fp.size;
            }
            continue;
        }
        let bytes = server_form(st, space, state, dek, key, path.as_deref())?;
        todo.push((key.clone(), old.map_or(0, |o| o.rev), Some(bytes), Some(fp)));
    }
    // Le revisioni nuove o cambiate (una versione rinominata), oggetto per oggetto.
    let mut by_object: BTreeMap<Uuid, Vec<(String, Uuid, String)>> = BTreeMap::new();
    for (key, hash) in &hist {
        if state.voci.get(key).is_some_and(|e| e.hash == *hash) {
            continue;
        }
        if let Some((object, rev)) = history_key(key) {
            by_object.entry(object).or_default().push((key.clone(), rev, hash.clone()));
        }
    }
    for (object, changed) in by_object {
        let revs = core.revisions_for_sync(space, object)?;
        let solo_qui: HashSet<Uuid> =
            state.storia_solo_qui.iter().filter_map(|k| history_key(k)).filter(|(o, _)| *o == object).map(|(_, r)| r).collect();
        // La chiave della generazione attuale dell'oggetto.
        let (g, c) = state.voci.get(&format!("objects/{object}.json")).map_or((0, None), |e| (e.g, e.c));
        for (key, rev, hash) in changed {
            let Some(i) = revs.iter().position(|r| r.rev == rev) else { continue };
            // Una revisione già mandata resta nella sua famiglia (versione rinominata).
            let (g, c) = state.voci.get(&key).filter(|e| e.rev > 0).map_or((g, c), |e| (e.g, e.c));
            let bytes = history_bundle(&core, space, dek, object, &revs, i, g, c, &solo_qui)?;
            let base = state.voci.get(&key).map_or(0, |o| o.rev);
            todo.push((key, base, Some(bytes), Some(Entry { hash, g, c, ..Default::default() })));
        }
    }
    for (key, e) in &state.voci {
        // Da commentatore si eliminano solo oggetti (i propri commenti: il resto il server lo
        // rifiuta, e qui non si può).
        if commenter && object_id(key).is_none() {
            continue;
        }
        if commenter && object_id(key).is_some_and(|id| core.read_object_for_sync(space, id).is_ok()) {
            continue;
        }
        // Una revisione tenuta solo sul server: qui non c'è più apposta.
        if state.storia_solo_server.contains(key) {
            continue;
        }
        if !files.contains_key(key) && !hist.contains_key(key) && key != "space.json" && crate::documenti::share_user(key).is_none() {
            todo.push((key.clone(), e.rev, None, None));
        }
    }
    // `space.json` per primo (con una chiave nuova, gli altri la trovano prima dei file), la
    // cronologia per ultima (dopo i suoi oggetti).
    todo.sort_by_key(|(k, ..)| (k != "space.json", k.starts_with("history/")));
    if todo.is_empty() {
        let again = write_registro(remote, space, state, dek, crate::firme::my_key(st).as_deref()).await?;
        return Ok((0, again));
    }
    // Ogni versione firmata da chi la manda (se ha la chiave di firma: `firme.rs`).
    let signing = crate::firme::my_key(st);
    let me = state.utente;
    let (mut sent, mut again) = (0, false);
    let mut i = 0;
    while i < todo.len() {
        let mut size = 0;
        let mut batch = Vec::new();
        while i < todo.len() && (batch.is_empty() || size + todo[i].2.as_ref().map_or(0, Vec::len) <= BATCH_BYTES) {
            size += todo[i].2.as_ref().map_or(0, Vec::len);
            batch.push(i);
            i += 1;
        }
        let voci: Vec<Value> = batch
            .iter()
            .map(|&j| {
                let (k, base, data, _) = &todo[j];
                let impronta = data.as_deref().map(registro::impronta).unwrap_or_default();
                let mut v = match data {
                    Some(d) => json!({ "chiave": k, "base": base, "dati": b64e(d) }),
                    None => json!({ "chiave": k, "base": base, "eliminato": true }),
                };
                if let Some(f) = crate::firme::sign_version(signing.as_deref(), space, k, &impronta) {
                    v["firma"] = json!(f);
                }
                v
            })
            .collect();
        let (s, r) = remote
            .json(remote.req(reqwest::Method::POST, &format!("/api/sync/spazi/{space}/invia")).timeout(TRANSFER_TIMEOUT).json(&json!({ "voci": voci })))
            .await?;
        if !s.is_success() {
            return Err(remote.failed(s, &r));
        }
        let esiti: HashMap<String, Value> =
            r["esiti"].as_array().into_iter().flatten().filter_map(|e| Some((e["chiave"].as_str()?.to_owned(), e.clone()))).collect();
        for &j in &batch {
            let (key, _, data, fp) = &todo[j];
            let Some(e) = esiti.get(key) else { continue };
            match e["esito"].as_str() {
                Some("ok") => {
                    sent += 1;
                    let rev = e["rev"].as_u64().unwrap_or(0);
                    let da = signing.as_ref().map(|_| me);
                    if registro::nel_registro(key) {
                        let impronta = data.as_deref().map(registro::impronta).unwrap_or_default();
                        state.da_registrare.insert(key.clone(), registro::Voce { rev, impronta, da });
                    }
                    match (data, fp) {
                        (Some(d), Some(fp)) => {
                            state.voci.insert(key.clone(), Entry { rev, firmato: da, ..fp.clone() });
                            if object_id(key).is_some() {
                                write_atomic(&base_path(&core, space, key), d)?;
                            }
                        }
                        _ => {
                            state.voci.remove(key);
                            let _ = std::fs::remove_file(base_path(&core, space, key));
                        }
                    }
                }
                // Il server ha una versione più nuova: al prossimo giro la si riceve e unisce.
                Some("conflitto") => again = true,
                _ => {
                    let msg = e["messaggio"].as_str().map_or_else(|| cs_i18n::tr!("web-file-rifiutato"), str::to_owned);
                    tracing::warn!(%space, chiave = %key, "il server rifiuta il file: {msg}");
                    state.errore = Some(format!("{key}: {msg}"));
                }
            }
        }
        save_state(&core, space, state)?;
    }
    again |= write_registro(remote, space, state, dek, signing.as_deref()).await?;
    save_state(&core, space, state)?;
    Ok((sent, again))
}

/// After sending: the space registry with the files sent from here (or, when the
/// space has no registry yet, with every server file). Returns `true` when
/// another computer just changed it: receive theirs and retry next round. Not
/// called from a reader.
async fn write_registro(remote: &Remote, space: Uuid, state: &mut SpaceState, dek: &SpaceKey, signing: Option<&cs_crypto::SigningKey>) -> Result<bool, ApiError> {
    let mut mandati = state.da_registrare.clone();
    if state.registro.is_none() {
        // Il primo registro: i file che il server ha adesso (più quelli mandati da qui).
        let mut da = 0;
        loop {
            let path = format!("/api/sync/spazi/{space}/modifiche?da={da}&max={PAGE}");
            let (s, m) = remote.json(remote.req(reqwest::Method::GET, &path)).await?;
            if !s.is_success() {
                return Err(remote.failed(s, &m));
            }
            for v in m["voci"].as_array().into_iter().flatten() {
                let (Some(k), Some(rev)) = (v["chiave"].as_str(), v["rev"].as_u64()) else { continue };
                if !registro::nel_registro(k) {
                    continue;
                }
                let impronta = if v["eliminato"] == json!(true) { String::new() } else { v["impronta"].as_str().unwrap_or_default().to_owned() };
                if mandati.get(k).is_none_or(|o| rev > o.rev) {
                    mandati.insert(k.to_owned(), registro::Voce { rev, impronta, da: None });
                }
            }
            da = m["seq"].as_u64().unwrap_or(da);
            if m["altre"] != json!(true) {
                break;
            }
        }
    } else if mandati.is_empty() {
        return Ok(false);
    }
    let nuovo = registro::unisci(state.registro.as_ref().map(|n| &n.dati), &mandati);
    let base = state.registro.as_ref().map_or(0, |n| n.rev);
    let bytes = registro::chiudi(space, dek, &nuovo);
    let mut voce = json!({ "chiave": registro::FILE, "base": base, "dati": b64e(&bytes) });
    if let Some(f) = crate::firme::sign_version(signing, space, registro::FILE, &registro::impronta(&bytes)) {
        voce["firma"] = json!(f);
    }
    let (s, r) = remote
        .json(remote.req(reqwest::Method::POST, &format!("/api/sync/spazi/{space}/invia")).timeout(TRANSFER_TIMEOUT).json(&json!({ "voci": [voce] })))
        .await?;
    if !s.is_success() {
        return Err(remote.failed(s, &r));
    }
    let esito = r["esiti"].as_array().and_then(|a| a.first()).cloned().unwrap_or_default();
    match esito["esito"].as_str() {
        Some("ok") => {
            let rev = esito["rev"].as_u64().unwrap_or(0);
            state.registro = Some(registro::Noto { rev, dati: nuovo });
            state.da_registrare.clear();
            Ok(false)
        }
        Some("conflitto") => {
            // Un altro computer ha scritto il registro: lo si prende (anche se il cursore l'ha
            // già passato) e si riprova.
            if let Some(Got { rev, bytes, .. }) = download(remote, space, &[registro::FILE]).await?.remove(registro::FILE) {
                if !receive_registro(space, state, dek, rev, &bytes) {
                    // Rifiutato (manomesso, o più vecchio): il giro dopo lo si sostituisce con
                    // quello giusto, scritto sopra la sua versione.
                    state.registro.get_or_insert_with(Default::default).rev = rev;
                }
            }
            Ok(true)
        }
        _ => {
            let msg = esito["messaggio"].as_str().map_or_else(|| cs_i18n::tr!("web-file-rifiutato"), str::to_owned);
            tracing::warn!(%space, "il server rifiuta il registro dello spazio: {msg}");
            Ok(false)
        }
    }
}

/// The received slots open a different key: someone left the space and the owner
/// re-encrypted it with a new key. From now on that one counts (an encrypted
/// space here is re-keyed); files unchanged here stay "equal to the server".
///
/// Retires the old key ([`retire_key`]), stores the new key and slots
/// (re-keying the space when it is encrypted here and re-encrypting the AI
/// dialogs), drops the merge bases, and gives every media file a new server
/// name keyed with the new key. The files that were unchanged keep their
/// fingerprints so they are not resent.
fn adopt_new_key(st: &AppState, space: Uuid, state: &mut SpaceState, dek: &mut SpaceKey, slots: SpaceSlots, new: SpaceKey) -> Result<(), ApiError> {
    let core = st.core();
    let sealer = &st.sincro.sealer;
    let files = local_files(&core, space, sealer, dek, &state.voci);
    let unchanged: HashSet<String> = state
        .voci
        .iter()
        .filter(|(k, e)| files.get(*k).is_some_and(|p| !local_changed(&core, space, k, Some(p), Some(e))))
        .map(|(k, _)| k.clone())
        .collect();
    retire_key(state, dek);
    if state.modo == "cifrato" {
        let old = core.space_key(space).ok();
        core.rekey_space(space, slots, new.clone())?;
        crate::ai::ricifra_dialoghi(st, space, old, Some(new.clone()));
    } else {
        save_sync_key(st, space, &new)?;
        state.slot = Some(slots);
    }
    sealer.forget(space);
    // Le chiavi delle condivisioni di documenti venivano dalla chiave vecchia (fase 10.8b).
    crate::documenti::forget_share_families(state);
    for (k, mut e) in std::mem::take(&mut state.voci) {
        let path = files.get(&k).cloned().flatten();
        // Le immagini sul server hanno un nome nuovo (con la chiave nuova).
        let nk = match (&e.nome, k.starts_with("media/")) {
            (Some(n), true) => format!("media/{}", sealer.media_server_name(space, &new, n)),
            _ => k.clone(),
        };
        if state.modo == "cifrato" && unchanged.contains(&k) {
            if let Some(f) = path.as_deref().and_then(|p| fingerprint(p, None)) {
                (e.hash, e.mtime, e.size) = (f.hash, f.mtime, f.size);
            }
        }
        state.voci.insert(nk, e);
    }
    let _ = std::fs::remove_dir_all(sync_dir(&core).join(space.to_string()).join("base"));
    *dek = new;
    save_state(&core, space, state)?;
    tracing::info!(%space, "chiave nuova dello spazio arrivata dal server");
    Ok(())
}

/// A new key for the space (those who leave cannot open what is written after):
/// fresh slots with the keyring and the people who stay (`keep`), the space
/// re-keyed if it is encrypted here, everything to be resent. The space password
/// stays only if given again (`password`).
pub(crate) fn rotate_key(
    st: &AppState,
    space: Uuid,
    state: &mut SpaceState,
    keep: &[(Uuid, cs_crypto::PublicKey)],
    password: Option<&str>,
) -> Result<(), ApiError> {
    let core = st.core();
    let (mk, kid) = st.crypto.master().ok_or_else(keyring_locked)?;
    let (mut slots, new) = SpaceSlots::create(space, &mk, kid);
    for (u, pk) in keep {
        slots.add_user(space, &new, *u, pk).map_err(internal)?;
    }
    if let Some(pw) = password {
        slots.set_password(space, &new, pw).map_err(internal)?;
    }
    if let Ok(old) = dek_of(st, space, state) {
        retire_key(state, &old);
    }
    if state.modo == "cifrato" {
        let old = core.space_key(space).ok();
        core.rekey_space(space, slots, new.clone())?;
        crate::ai::ricifra_dialoghi(st, space, old, Some(new));
    } else {
        save_sync_key(st, space, &new)?;
        state.slot = Some(slots);
    }
    st.sincro.sealer.forget(space);
    for e in state.voci.values_mut() {
        e.hash.clear();
    }
    // Le chiavi delle condivisioni di documenti vengono da quella dello spazio (fase 10.8b).
    crate::documenti::forget_share_families(state);
    let _ = std::fs::remove_dir_all(sync_dir(&core).join(space.to_string()).join("base"));
    save_state(&core, space, state)?;
    tracing::info!(%space, persone = keep.len(), "chiave dello spazio cambiata");
    Ok(())
}

/// On the move to the server keyring: adds the new keyring slot to the sync key
/// of each synced clear space and marks `space.json` for resending. Returns how
/// many spaces were updated.
pub(crate) fn add_keyring_to_sync_slots(st: &AppState, link: &Link, mk: &cs_crypto::MasterKey, kid: Uuid) -> usize {
    let core = st.core();
    let mut n = 0;
    for (space, mut state) in synced_spaces(&core, link) {
        let (Some(slots), Some(dek)) = (state.slot.as_mut(), load_sync_key(st, space)) else { continue };
        if !slots.slot.iter().any(|x| x.tipo == "portachiavi" && x.portachiavi == Some(kid)) {
            slots.add_keyring(space, &dek, mk, kid);
            if let Some(e) = state.voci.get_mut("space.json") {
                e.hash.clear();
            }
            if save_state(&core, space, &state).is_ok() {
                n += 1;
            }
        }
    }
    n
}

// --- cominciare, smettere, scaricare ------------------------------------------------------

/// Starts syncing a space of this computer with the server.
///
/// A space already synced with this link is left alone; the trash cannot be
/// synced. An encrypted space must be open (else a `locked` error); a clear one
/// gets a fresh sync key with a keyring slot (the `keyring_locked` error when
/// the keyring is closed). The space is then registered on the server with a
/// `POST /api/sync/spazi`; a `shared_space` or `other_owner` error is returned
/// when the server attributes the space to someone else.
async fn start_space(st: &AppState, space: Uuid) -> Result<(), ApiError> {
    let core = st.core();
    let (link, remote) = remote_of(st).await?;
    if linked_state(&core, space, &link).is_some() {
        return Ok(());
    }
    let meta = core.space_meta_for_sync(space)?;
    if meta.kind == cs_store::SpaceKind::Trash {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-cestino-non-sincronizza")));
    }
    let encrypted = meta.cifratura.is_some();
    let mut state = SpaceState {
        server: link.server.clone(),
        utente: link.utente.id,
        modo: if encrypted { "cifrato" } else { "chiaro" }.into(),
        ..Default::default()
    };
    if encrypted {
        if !core.is_space_unlocked(space) {
            let mut e = ApiError::new(StatusCode::LOCKED, "locked", cs_i18n::tr!("web-apri-spazio-cifrato-prima-sincronizzarlo"));
            e.details = vec![space.to_string()];
            return Err(e);
        }
    } else {
        // Una chiave di sincronizzazione nuova, con lo slot nel portachiavi.
        let (mk, kid) = st.crypto.master().ok_or_else(keyring_locked)?;
        let (slots, dek) = SpaceSlots::create(space, &mk, kid);
        save_sync_key(st, space, &dek)?;
        state.slot = Some(slots);
    }
    let (s, v) = remote.json(remote.req(reqwest::Method::POST, "/api/sync/spazi").json(&json!({ "id": space }))).await?;
    if !s.is_success() {
        // Lo spazio sul server è di un'altra persona: se lo condivide con noi, lo si dice.
        if s == StatusCode::FORBIDDEN {
            if let Some(info) = server_roles(st, &remote).await.ok().and_then(|r| r.get(&space).cloned()) {
                let who = info["proprietario_nome"].as_str().unwrap_or("?").to_owned();
                return Err(ApiError::new(StatusCode::CONFLICT, "shared_space", cs_i18n::tr!("web-spazio-condiviso-copia-scollegata", who = who)));
            }
            return Err(ApiError::new(StatusCode::CONFLICT, "other_owner", cs_i18n::tr!("web-spazio-di-altro-account")));
        }
        return Err(remote.failed(s, &v));
    }
    save_state(&core, space, &state)?;
    tracing::info!(%space, modo = %state.modo, "lo spazio comincia a sincronizzarsi");
    Ok(())
}

/// The error returned when a locked keyring is required.
pub(crate) fn keyring_locked() -> ApiError {
    ApiError::new(StatusCode::LOCKED, "keyring_locked", cs_i18n::tr!("web-apri-portachiavi-serve-sua-password"))
}

/// Downloads here a space that exists on the server.
///
/// Refuses a space that is already on this computer. Fetches the remote
/// `space.json` (only trusted when signed as [`remote_space_json`] requires),
/// opens the slots (with the keyring, or the "user" slot for a space shared
/// with us), and creates the space here with
/// [`Core::create_synced_space`] — encrypted unless the export permission
/// allows keeping it clear. The sync key is stored for clear-text spaces.
async fn download_space(st: &AppState, space: Uuid, ruolo: &str, owner: Option<Uuid>, esporta: bool) -> Result<(), ApiError> {
    let core = st.core();
    let (link, remote) = remote_of(st).await?;
    if core.space_meta_for_sync(space).is_ok() {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-spazio-c-gia-questo-computer")));
    }
    st.crypto.master().ok_or_else(keyring_locked)?;
    let mut state = SpaceState {
        server: link.server.clone(),
        utente: link.utente.id,
        ruolo: ruolo.to_owned(),
        esporta,
        proprietario: owner,
        ..Default::default()
    };
    let (bytes, slots) = remote_space_json(st, &remote, space, &mut state).await?;
    let v: Value = serde_json::from_slice(&bytes).map_err(internal)?;
    let dek = open_slots(st, space, link.utente.id, &slots, is_own(ruolo)).ok_or_else(|| {
        ApiError::new(StatusCode::CONFLICT, "other_keyring", cs_i18n::tr!("web-spazio-stato-cifrato-altro-portachiavi"))
    })?;
    // Senza il permesso di esportare la copia qui sta cifrata, anche se il proprietario la tiene
    // in chiaro: con la chiave del server, i file qui sono come quelli del server.
    let modo = if state.export_allowed() { v["modo"].as_str().unwrap_or("cifrato").to_owned() } else { "cifrato".to_owned() };
    state.modo = modo.clone();
    let env: Option<Envelope> = serde_json::from_value(v["cifratura"]["nome"].clone()).ok();
    let name = env.and_then(|e| st.sincro.sealer.open_space_text(space, &dek, "nome", &e)).unwrap_or_default();
    if modo == "cifrato" {
        core.create_synced_space(&Actor::local(), space, &name, Some((slots, dek)))?;
    } else {
        save_sync_key(st, space, &dek)?;
        state.slot = Some(slots);
        core.create_synced_space(&Actor::local(), space, &name, None)?;
    }
    save_state(&core, space, &state)?;
    tracing::info!(%space, modo, "spazio scaricato dal server");
    Ok(())
}

// --- API -----------------------------------------------------------------------------------

/// Builds the axum router for the sync API.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/sincro", get(overview))
        .route("/api/sincro/ora", post(now_route))
        .route("/api/sincro/attivo", get(active_route))
        .route("/api/sincro/cerca", post(search_route))
        .route("/api/sincro/firme/{utente}/accetta", post(accept_signing_key))
        .route("/api/sincro/firme/{utente}/conferma", post(confirm_signing_key))
        .route("/api/sincro/spazi/{id}/proprietario/accetta", post(accept_owner))
        .route("/api/sincro/spazi/{id}", post(start_route).delete(stop_route))
        .route("/api/sincro/scarica/{id}", post(download_route))
        .route("/api/sincro/spazi/{id}/allarmi", axum::routing::delete(clear_alarms))
}

/// "Seen": clears the security alerts of a space.
///
/// Loads the space's sync state, empties `allarmi`, saves it, zeroes the alarm
/// count in the live [`Status`] and notifies the open windows. Responds 400
/// when the space does not sync.
async fn clear_alarms(State(st): State<AppState>, AxPath(id): AxPath<Uuid>) -> Result<StatusCode, ApiError> {
    let core = st.core();
    let mut state = load_state(&core, id).ok_or_else(|| ApiError::bad_request(cs_i18n::tr!("web-spazio-non-sincronizza")))?;
    state.allarmi.clear();
    save_state(&core, id, &state)?;
    if let Some(mut s) = st.sincro.status(id) {
        s.allarmi = 0;
        st.sincro.set(id, s);
    }
    core.notify_sync_status(id);
    Ok(StatusCode::NO_CONTENT)
}

/// The spaces here and on the server, with their sync status.
async fn overview(State(st): State<AppState>) -> Result<Json<Value>, ApiError> {
    let Some(link) = st.link.link() else { return Ok(Json(json!({ "collegato": false, "spazi": [] }))) };
    let core = st.core();
    let synced: HashMap<Uuid, SpaceState> = synced_spaces(&core, &link).into_iter().collect();
    let mut out: Vec<Value> = Vec::new();
    let mut here = HashSet::new();
    for meta in core.list_spaces(&Actor::local())? {
        if meta.kind == cs_store::SpaceKind::Trash {
            continue;
        }
        here.insert(meta.id);
        let s = synced.get(&meta.id);
        out.push(json!({
            "id": meta.id,
            "nome": meta.name,
            "qui": true,
            "sincronizzato": s.is_some(),
            "modo": s.map_or(if meta.cifratura.is_some() { "cifrato" } else { "chiaro" }, |s| s.modo.as_str()),
            "stato": st.sincro.status(meta.id),
            "ultimo": s.map(|s| s.ultimo),
            "allarmi": s.map(|s| s.allarmi.clone()).unwrap_or_default(),
            "in_attesa": s.map_or(0, |s| s.in_attesa.len()),
            "documenti": s.is_some_and(|s| s.documenti.is_some()),
            "condivisi": s.map_or(0, |s| s.condivisioni.len()),
        }));
    }
    // Quelli sul server che qui non ci sono (da un altro computer).
    let mut remote_only = Vec::new();
    if let Ok((_, remote)) = remote_of(&st).await {
        match server_roles(&st, &remote).await {
            Ok(roles) => {
                for (id, info) in &roles {
                    if let Some(x) = out.iter_mut().find(|x| x["id"] == json!(id)) {
                        x["ruolo"] = info["ruolo"].clone();
                        x["proprietario"] = info["proprietario"].clone();
                        x["proprietario_nome"] = info["proprietario_nome"].clone();
                        // Per uno spazio ricevuto vale il proprietario fissato qui, non quello che
                        // dice il server; quello del server, se è diverso, è da accettare.
                        if let Some(s) = synced.get(id).filter(|s| !is_own(&s.ruolo)) {
                            if let Some(p) = s.proprietario {
                                x["proprietario"] = json!(p);
                                x["proprietario_nome"] = json!(crate::persone::nome(&st, p));
                            }
                            if let Some(n) = s.proprietario_nuovo {
                                x["proprietario_nuovo"] = json!({ "id": n, "nome": crate::persone::nome(&st, n) });
                            }
                        }
                        if !info["cessione"].is_null() {
                            x["cessione"] = info["cessione"].clone();
                        }
                        if let Some(list) = info["cessioni_documenti"].as_array() {
                            let titled: Vec<Value> = list
                                .iter()
                                .map(|c| {
                                    let mut c = c.clone();
                                    let obj = c["oggetto"].as_str().and_then(|o| o.parse::<Uuid>().ok());
                                    if let Some(t) = obj.and_then(|o| core.read_object_for_sync(*id, o).ok()).map(|o| o.title()) {
                                        c["titolo"] = json!(t);
                                    }
                                    c
                                })
                                .collect();
                            x["cessioni_documenti"] = json!(titled);
                        }
                        // Una copia qui di uno spazio che sul server è di un'altra persona (e
                        // condiviso con noi), non collegata: non si sincronizza da qui.
                        if x["sincronizzato"] == json!(false) && info["ruolo"] != json!("proprietario") {
                            x["scollegato"] = json!(true);
                            x["documenti"] = info["documenti"].clone();
                        }
                    }
                }
                for (id, info) in roles {
                    if !here.contains(&id) {
                        // Il nome è cifrato anche lui: si vede con il portachiavi aperto.
                        let documenti = info["documenti"] == json!(true);
                        let nome = if documenti {
                            let owner = info["proprietario"].as_str().and_then(|o| o.parse().ok()).unwrap_or_default();
                            crate::documenti::remote_name(&st, &remote, id, link.utente.id, owner).await
                        } else {
                            remote_name(&st, &remote, id, link.utente.id, &info).await
                        };
                        remote_only.push(json!({
                            "id": id, "qui": false, "sul_server": true, "ruolo": info["ruolo"], "nome": nome,
                            "proprietario": info["proprietario"], "proprietario_nome": info["proprietario_nome"], "documenti": documenti,
                            "cessione": info["cessione"],
                            "cessioni_documenti": info["cessioni_documenti"],
                        }));
                    }
                }
            }
            Err(e) => return Ok(Json(json!({ "collegato": true, "io": link.utente.id, "spazi": out, "errore": e.message }))),
        }
        // Le chiavi di firma dei proprietari degli spazi ricevuti (B8): da confermare.
        let owners: HashSet<Uuid> = out
            .iter()
            .chain(&remote_only)
            .filter_map(|x| received_owner(x, link.utente.id))
            .chain(out.iter().filter_map(|x| x["proprietario_nuovo"]["id"].as_str()?.parse().ok()))
            .collect();
        if !owners.is_empty() {
            crate::firme::ensure_keys(&st, &remote, &link.server, link.utente.id, owners).await;
        }
    }
    out.extend(remote_only);
    // Per gli spazi (e i documenti) ricevuti: l'impronta della chiave di firma del proprietario,
    // e se chi usa l'app l'ha confrontata con lui (revisione di sicurezza del 30 novembre 2026,
    // B8). Con quella chiave si decide se una chiave nuova dello spazio vale.
    for x in &mut out {
        let Some(owner) = received_owner(x, link.utente.id) else { continue };
        if let Some((impronta, confermata)) = crate::firme::signing_of(&st, &link.server, link.utente.id, owner) {
            x["firma_proprietario"] = json!({ "impronta": impronta, "confermata": confermata });
        }
        let nuovo: Option<Uuid> = x["proprietario_nuovo"]["id"].as_str().and_then(|n| n.parse().ok());
        if let Some((impronta, _)) = nuovo.and_then(|n| crate::firme::signing_of(&st, &link.server, link.utente.id, n)) {
            x["proprietario_nuovo"]["impronta"] = json!(impronta);
        }
    }
    // Chiavi di firma cambiate, da accettare (dopo aver confrontato l'impronta).
    let firme: Vec<Value> = crate::firme::pending(&st, &link.server)
        .into_iter()
        .map(|(u, old, new)| json!({ "utente": u, "nome": crate::history::display_name(&st, u), "vecchia": old, "nuova": new }))
        .collect();
    Ok(Json(json!({ "collegato": true, "io": link.utente.id, "spazi": out, "firme_nuove": firme })))
}

/// The owner of a received space (someone else's), from an `overview` row.
///
/// Returns the `proprietario` id when it is not the app user and the role is
/// not `proprietario`; `None` for our own spaces.
fn received_owner(x: &Value, me: Uuid) -> Option<Uuid> {
    let owner: Uuid = x["proprietario"].as_str()?.parse().ok()?;
    (owner != me && x["ruolo"].as_str().is_some_and(|r| r != "proprietario")).then_some(owner)
}

/// The name of a space on the server (from its `space.json`, opened with the keyring).
///
/// Downloads and opens the remote `space.json` with the key of its slots (see
/// [`open_slots`]); `None` when the name cannot be read (no keyring, locked
/// space, or the server has no readable `space.json`).
async fn remote_name(st: &AppState, remote: &Remote, space: Uuid, user: Uuid, info: &Value) -> Option<String> {
    let ruolo = info["ruolo"].as_str().unwrap_or("proprietario");
    let owner = info["proprietario"].as_str().and_then(|o| o.parse().ok());
    let mut state = SpaceState { server: remote_server(st)?, utente: user, ruolo: ruolo.to_owned(), proprietario: owner, ..Default::default() };
    let (bytes, slots) = remote_space_json(st, remote, space, &mut state).await.ok()?;
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    let dek = open_slots(st, space, user, &slots, is_own(ruolo))?;
    let env: Envelope = serde_json::from_value(v["cifratura"]["nome"].clone()).ok()?;
    st.sincro.sealer.open_space_text(space, &dek, "nome", &env)
}

/// The server address of the current link, if any.
fn remote_server(st: &AppState) -> Option<String> {
    st.link.link().map(|l| l.server)
}

/// The `space.json` of a space not yet here, with its slots, when it can be
/// trusted: for a received space it must be signed by the owner, otherwise the
/// server could plant a "user" slot with its own key. For our own space the
/// keyring slot is enough (only the master-key holder can write it), so spaces
/// sent before signatures exist can still be downloaded.
async fn remote_space_json(st: &AppState, remote: &Remote, space: Uuid, state: &mut SpaceState) -> Result<(Vec<u8>, SpaceSlots), ApiError> {
    let g = download(remote, space, &["space.json"])
        .await?
        .remove("space.json")
        .ok_or_else(|| ApiError::new(StatusCode::CONFLICT, "not_ready", cs_i18n::tr!("web-spazio-sul-server-non-ha")))?;
    let v: Value = serde_json::from_slice(&g.bytes).map_err(internal)?;
    let slots: SpaceSlots = serde_json::from_value(v["cifratura"].clone()).map_err(internal)?;
    if !is_own(&state.ruolo) {
        ensure_signers(st, remote, state, [&g]).await;
        let signer = check_signature(st, space, state, "space.json", &g).ok().flatten();
        if signer.is_none() || signer != space_json_signer(state) {
            return Err(ApiError::new(StatusCode::CONFLICT, "unsigned_space", cs_i18n::tr!("web-space-json-non-firmato-proprietario")));
        }
    }
    Ok((g.bytes, slots))
}

/// Whether a sync round is running now (`{"attivo": bool}`). On the phone the page asks it to
/// keep the screen on meanwhile (21 dicembre 2026, `docs/mobile.md`): with the screen off
/// Android takes the network away from the app, and a long download stopped halfway.
async fn active_route(State(st): State<AppState>) -> Json<Value> {
    Json(json!({ "attivo": st.sincro.running.try_lock().is_err() }))
}

/// "Sync now": runs a round, then returns the overview.
async fn now_route(State(st): State<AppState>) -> Result<Json<Value>, ApiError> {
    sync_all(&st).await?;
    overview(State(st)).await
}

/// Accepts a person's new signing key (after comparing the fingerprint with them).
///
/// Confirms through [`crate::firme::accept`]; fails with 409 when the app is not
/// linked and with 404 when that person has no new key to accept.
async fn accept_signing_key(State(st): State<AppState>, AxPath(utente): AxPath<Uuid>) -> Result<StatusCode, ApiError> {
    let link = st.link.link().ok_or_else(|| ApiError::new(StatusCode::CONFLICT, "not_linked", cs_i18n::tr!("web-app-non-collegata-server")))?;
    if !crate::firme::accept(&st, &link.server, utente) {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-nessuna-chiave-firma-nuova-questa")));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The body of the signing-key confirmation requests: the fingerprint of the
/// key as the user compared it.
#[derive(serde::Deserialize)]
struct Impronta {
    /// The fingerprint the user says they compared (the printable form of the
    /// signing key's hash).
    impronta: String,
}

/// "I compared the fingerprint" of a person's signing key (B8). The fingerprint
/// must be the one seen: if the remembered key differs, return 409.
async fn confirm_signing_key(State(st): State<AppState>, AxPath(utente): AxPath<Uuid>, Json(b): Json<Impronta>) -> Result<StatusCode, ApiError> {
    let link = st.link.link().ok_or_else(|| ApiError::new(StatusCode::CONFLICT, "not_linked", cs_i18n::tr!("web-app-non-collegata-server")))?;
    if !crate::firme::confirm(&st, &link.server, utente, b.impronta.trim()) {
        return Err(ApiError::new(StatusCode::CONFLICT, "fingerprint_mismatch", cs_i18n::tr!("web-impronta-firma-non-corrisponde")));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Accepts the new owner of a received space (handed over by its previous owner)
/// after comparing the fingerprint of their signing key: from then on a new space
/// key signed by them counts. `space.json` is re-read from the server (the list
/// starts over).
async fn accept_owner(State(st): State<AppState>, AxPath(id): AxPath<Uuid>, Json(b): Json<Impronta>) -> Result<StatusCode, ApiError> {
    let (link, remote) = remote_of(&st).await?;
    let _guard = st.sincro.running.lock().await;
    let core = st.core();
    let mut state = load_state(&core, id).ok_or_else(|| ApiError::bad_request(cs_i18n::tr!("web-spazio-non-sincronizza")))?;
    let nuovo = state
        .proprietario_nuovo
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-nessun-proprietario-nuovo")))?;
    crate::firme::ensure_keys(&st, &remote, &link.server, link.utente.id, [nuovo]).await;
    if !crate::firme::confirm(&st, &link.server, nuovo, b.impronta.trim()) {
        return Err(ApiError::new(StatusCode::CONFLICT, "fingerprint_mismatch", cs_i18n::tr!("web-impronta-firma-non-corrisponde")));
    }
    state.proprietario = Some(nuovo);
    state.proprietario_nuovo = None;
    state.cursore = 0;
    save_state(&core, id, &state)?;
    tracing::info!(space = %id, proprietario = %nuovo, "proprietario nuovo accettato");
    Ok(StatusCode::NO_CONTENT)
}

/// "Search for the server": probes the link's server right away. If it responds,
/// a round starts in the background (the reply does not wait for it).
async fn search_route(State(st): State<AppState>) -> Result<Json<Value>, ApiError> {
    let (link, remote) = remote_of(&st).await?;
    let r = remote.json(remote.req(reqwest::Method::GET, "/api/sync/stato").timeout(Duration::from_secs(10))).await;
    let (ok, msg) = match r {
        Ok((s, _)) if s.is_success() => (true, None),
        Ok((s, v)) => (true, Some(remote.failed(s, &v).message)),
        Err(e) => (false, Some(e.message)),
    };
    st.sincro.set_reachable(ok);
    if ok {
        st.sincro.wake();
    }
    Ok(Json(json!({ "server": link.server, "raggiungibile": ok, "messaggio": msg, "riprova_ogni": RETRY_MAX })))
}

/// Starts syncing a space and runs a round, returning its status.
async fn start_route(State(st): State<AppState>, AxPath(id): AxPath<Uuid>) -> Result<Json<Value>, ApiError> {
    start_space(&st, id).await?;
    sync_all(&st).await?;
    Ok(Json(json!({ "stato": st.sincro.status(id) })))
}

/// The request body of the "stop syncing" API ([`stop_route`]).
#[derive(Deserialize, Default)]
struct StopBody {
    /// Whether to delete the space from the server too (owner only).
    #[serde(default)]
    anche_dal_server: bool,
}

/// Stops syncing a space, deleting it from the server too when asked.
///
/// When `anche_dal_server` is set, the space is deleted on the server first (an
/// already-gone space counts as deleted). Then the local sync state, the sync
/// key file and the live status are forgotten.
async fn stop_route(State(st): State<AppState>, AxPath(id): AxPath<Uuid>, body: Option<Json<StopBody>>) -> Result<Json<Value>, ApiError> {
    let body = body.map(|Json(b)| b).unwrap_or_default();
    let mut deleted = false;
    if body.anche_dal_server {
        let (_, remote) = remote_of(&st).await?;
        let (s, v) = remote.json(remote.req(reqwest::Method::DELETE, &format!("/api/sync/spazi/{id}"))).await?;
        if !s.is_success() && s != StatusCode::NOT_FOUND {
            return Err(remote.failed(s, &v));
        }
        deleted = true;
    }
    let core = st.core();
    forget_state(&core, id);
    let _ = std::fs::remove_file(key_path(&st, id));
    st.sincro.sealer.forget(id);
    st.sincro.forget(id);
    Ok(Json(json!({ "eliminato_dal_server": deleted })))
}

/// Downloads a server space (or shared documents), applies the export limit, and
/// runs a round, returning the status.
async fn download_route(State(st): State<AppState>, AxPath(id): AxPath<Uuid>) -> Result<Json<Value>, ApiError> {
    let (_, remote) = remote_of(&st).await?;
    let roles = server_roles(&st, &remote).await?;
    let info = roles.get(&id).cloned().unwrap_or_default();
    let ruolo = info["ruolo"].as_str().unwrap_or("proprietario").to_owned();
    let esporta = info["esporta"].as_bool().unwrap_or(false);
    if info["documenti"] == json!(true) {
        let owner = info["proprietario"].as_str().and_then(|o| o.parse().ok()).unwrap_or_default();
        crate::documenti::download_docs(&st, id, owner, esporta).await?;
    } else {
        let owner = info["proprietario"].as_str().and_then(|o| o.parse().ok());
        download_space(&st, id, &ruolo, owner, esporta).await?;
    }
    if let Some(state) = load_state(&st.core(), id) {
        apply_export(&st.core(), id, &state);
    }
    sync_all(&st).await?;
    Ok(Json(json!({ "stato": st.sincro.status(id) })))
}

// --- il giro in sottofondo --------------------------------------------------------------------

/// In the app: a round at startup, then when something changes here (after a
/// two-second pause), when the server notifies (long-poll) and every five
/// minutes anyway; without a network it retries with growing pauses.
pub fn spawn(st: &AppState) {
    // Alla prima apertura non c'è ancora una cartella di lavoro: la si aspetta.
    if let (Some(link), Some(ws)) = (st.link.link(), st.workspace()) {
        let core = Arc::clone(&ws.core);
        // Il ruolo negli spazi ricevuti vale da subito, anche senza rete.
        for (space, state) in synced_spaces(&core, &link) {
            core.set_remote_role(space, role_of(&state.ruolo));
            core.set_remote_export(space, state.export_allowed());
        }
        core.set_device_name(Some(link.dispositivo));
    }
    // Le modifiche fatte qui svegliano il giro.
    {
        let st = st.clone();
        tokio::spawn(async move {
            loop {
                let Some(ws) = st.workspace() else {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue;
                };
                let mut rx = ws.core.subscribe();
                drop(ws);
                loop {
                    match rx.recv().await {
                        Ok(ev) if local_edit(&ev) => {
                            tokio::time::sleep(Duration::from_secs(2)).await;
                            st.sincro.wake();
                        }
                        Ok(_) => {}
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => st.sincro.wake(),
                        Err(_) => break,
                    }
                }
                // Cartella di lavoro cambiata: un'altra iscrizione.
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });
    }
    let st = st.clone();
    tokio::spawn(async move {
        let mut backoff = 5u64;
        let mut last_seq = 0u64;
        loop {
            let has_link = st.link.link().is_some();
            let linked = has_link && st.workspace().is_some();
            if linked {
                match sync_all(&st).await {
                    Ok(()) => backoff = 5,
                    Err(e) => {
                        tracing::debug!("giro di sincronizzazione: {}", e.message);
                        // Server spento o rete assente all'avvio: si riprova da soli, sempre più
                        // di rado ma almeno ogni RETRY_MAX secondi («Cerca il server» subito).
                        backoff = (backoff * 2).min(RETRY_MAX);
                    }
                }
            }
            // Aspetta: una modifica qui, il server che avvisa, o il tempo.
            let wait_remote = async {
                if has_link && !linked {
                    // La cartella di lavoro si sta ancora aprendo: si riprova tra poco.
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    return;
                }
                if !linked || backoff > 5 {
                    tokio::time::sleep(Duration::from_secs(if linked { backoff } else { 300 })).await;
                    return;
                }
                match remote_of(&st).await {
                    Ok((_, remote)) => {
                        let path = format!("/api/sync/stato?dopo={last_seq}&attesa=50");
                        let r = remote.req(reqwest::Method::GET, &path).timeout(Duration::from_secs(70)).send().await;
                        match r {
                            Ok(resp) => {
                                let v: Value = resp.json().await.unwrap_or(Value::Null);
                                let seq = v["seq"].as_u64().unwrap_or(last_seq);
                                if seq == last_seq {
                                    tokio::time::sleep(Duration::from_secs(1)).await;
                                }
                                last_seq = seq;
                            }
                            // Il server si è fermato mentre si aspettava: un giro presto, che
                            // se non risponde fa partire i tentativi.
                            Err(_) => {
                                st.sincro.set_reachable(false);
                                tokio::time::sleep(Duration::from_secs(10)).await;
                            }
                        }
                    }
                    Err(_) => tokio::time::sleep(Duration::from_secs(RETRY_MAX)).await,
                }
            };
            tokio::select! {
                () = st.sincro.wake.notified() => {}
                () = wait_remote => {}
                () = tokio::time::sleep(Duration::from_secs(300)) => {}
            }
            // Svegliati a mano («Cerca il server», «Sincronizza ora») o dopo un tentativo: se
            // il server risponde di nuovo, si torna all'attesa lunga.
            if st.sincro.reachable().is_some_and(|(ok, _)| ok) && backoff > 5 {
                backoff = 5;
            }
        }
    });
}

/// Whether an event is a local edit that should wake the sync round.
///
/// `true` for edits done here (`ObjectChanged` with a `by`), creations,
/// deletions, tree/rename/unlock changes and comment changes; everything else
/// does not start a round.
fn local_edit(ev: &Event) -> bool {
    match ev {
        Event::ObjectChanged { by, .. } => by.is_some(),
        Event::ObjectCreated { .. }
        | Event::ObjectDeleted { .. }
        | Event::TreeChanged { .. }
        | Event::SpaceRenamed { .. }
        | Event::SpaceUnlocked { .. }
        | Event::CommentsChanged { .. } => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The files that do not fit in a reply (`altre: true`) are asked for again, skipping the
    /// missing ones; a server that always says `altre` without sending anything does not make
    /// the app loop.
    #[tokio::test]
    async fn scarica_anche_i_file_che_non_entrano_nella_risposta() {
        use axum::{extract::Path, routing::post, Json, Router};
        // Un file per risposta; «b» non c'è; nello spazio nullo, sempre «altre» e niente file.
        let app = Router::new().route(
            "/api/sync/spazi/{id}/scarica",
            post(|Path(id): Path<Uuid>, Json(b): Json<Value>| async move {
                if id.is_nil() {
                    return Json(json!({ "voci": [], "altre": true }));
                }
                let keys: Vec<String> = serde_json::from_value(b["chiavi"].clone()).unwrap();
                let mut present = keys.into_iter().filter(|k| k != "b");
                let voci: Vec<Value> = present.next().map(|k| json!({ "chiave": k, "rev": 1, "dati": b64e(k.as_bytes()) })).into_iter().collect();
                Json(json!({ "voci": voci, "altre": present.next().is_some() }))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let remote = Remote::new(&url, None).unwrap();
        let got = download(&remote, Uuid::now_v7(), &["a", "b", "c", "d"]).await.unwrap();
        let mut keys: Vec<_> = got.iter().map(|(k, g)| (k.as_str(), g.bytes.as_slice())).collect();
        keys.sort();
        assert_eq!(keys, [("a", b"a".as_slice()), ("c", b"c"), ("d", b"d")]);
        assert!(download(&remote, Uuid::nil(), &["a"]).await.unwrap().is_empty());
    }
}
