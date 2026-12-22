//! Condividere dei documenti, invece di uno spazio intero (fase 10.8b, `docs/condivisione.md`).
//!
//! Chi riceve dei documenti non ha la chiave dello spazio: riceve, in un **file di
//! condivisione** sul server (`condivisioni/<persona>.json`, lo scrive solo il proprietario),
//! una **chiave della condivisione** incapsulata per lui con X-Wing e, in buste con quella, le
//! chiavi degli oggetti del ramo condiviso (i documenti scelti, i loro discendenti, i commenti
//! su di loro) e delle immagini che usano. Il server legge la parte in chiaro (ruolo, id,
//! nomi delle immagini) e lascia leggere e scrivere solo quei file.
//!
//! - La chiave della condivisione **viene da quella dello spazio** (`SpaceKey::share_key`):
//!   chi ha la chiave dello spazio (il proprietario, su ogni suo computer, e chi vede tutto lo
//!   spazio) la ricalcola. Ciò che crea chi ha ricevuto i documenti (commenti, figli,
//!   immagini) è cifrato con chiavi derivate da lei, e l'intestazione dell'oggetto lo dice
//!   (`"condivisione"`): chi ha la chiave dello spazio lo apre, e il proprietario ne mette la
//!   chiave nei file di condivisione delle altre persone.
//! - A ogni giro il proprietario ricalcola il ramo di ogni condivisione (un figlio aggiunto
//!   dopo, un commento nuovo) e, se è cambiato, riscrive il file.
//! - **Togliere** un documento a qualcuno: il file di condivisione si toglie (o perde quella
//!   radice) e gli oggetti che quella persona poteva aprire prendono una **generazione nuova**
//!   della chiave: chi resta riceve le chiavi nuove, chi è uscito non apre le versioni dopo.
//!
//! Dalla parte di chi riceve, lo spazio qui contiene solo i documenti condivisi (le radici al
//! primo livello). Si sincronizza con un giro suo ([`sync_docs`]): senza `space.json`, senza
//! il registro (non ha la chiave per leggerlo) e senza la cronologia.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use axum::extract::{Path as AxPath, State};
use axum::http::StatusCode;
use axum::routing::{delete, get};
use axum::{Json, Router};
use cs_core::{Actor, Core};
use cs_crypto::{aad, Envelope, ObjectKey, ShareKey, SharedEnvelope, SpaceKey};
use cs_model::{Uuid, COMMENT_TYPE, REL_CHILDREN};
use cs_store::Sealer;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::collegamento::{remote_of, Remote};
use crate::condivisione::{self as cond, Trust};
use crate::registro;
use crate::sincro::{self, b64d, b64e, base_path, fingerprint, internal, save_state, Entry, SpaceState, Status};
use crate::{ApiError, AppState};

mod cessione;
mod richieste;
pub(crate) use cessione::{apply_handovers, CessioneDoc};
pub(crate) use richieste::{apply_requests, request_user};

/// The valid roles of a shared document, from the strongest to the weakest.
const RUOLI: [&str; 3] = ["editor", "commentatore", "lettore"];

/// The maximum size (in bytes) of a single batch sent to the server; bigger payloads are
/// split into several requests.
const BATCH_BYTES: usize = 8 * 1024 * 1024;

/// The person behind a server key of the form `condivisioni/<persona>.json`, or `None` when
/// the key is not a share file or its id does not parse. Used to turn a sync entry into the
/// person it belongs to.
pub fn share_user(key: &str) -> Option<Uuid> {
    key.strip_prefix("condivisioni/")?.strip_suffix(".json")?.parse().ok()
}

/// The share-file key (server path) of a person, used both to read and to write it.
pub fn share_file_key(user: Uuid) -> String {
    format!("condivisioni/{user}.json")
}

// --- il file di condivisione -------------------------------------------------------------------

/// The key of one object inside a share file: its generation, the sharing it comes from (when
/// it is not the space's own) and the object key wrapped in an envelope with the sharing key.
///
/// Serialized with the keys abbreviated (`r` for the role, `h` for the past generations,
/// `v` for the confirmed version) so the file stays compact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyEntry {
    /// The generation of the key that sealed the object's current version.
    pub g: u32,
    /// The sharing the key comes from, when the object is not sealed with the space key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub c: Option<Uuid>,
    /// The role on this object, when the shared documents have different roles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r: Option<String>,
    /// The object's key wrapped for the recipient.
    pub k: Envelope,
    /// The keys of the past generations that seal that object's history (`"<g>"` or
    /// `"<g>/<c>"` → envelope with the sharing key), needed by the recipient to open the
    /// history lines of earlier versions.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub h: BTreeMap<String, Envelope>,
    /// The version of the object on the server that the owner's registry confirms: the
    /// recipient has no registry, and without this the server could send back an old version
    /// (signed by the owner) or an invented deletion. The share file is signed and its
    /// `versione` grows, so only this entry decides which version to apply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub v: Option<VersioneOggetto>,
}

/// The version of an object on the server: its revision number and the BLAKE3 fingerprint of
/// its bytes on the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersioneOggetto {
    /// The revision number of the object on the server.
    pub rev: u64,
    /// The fingerprint (BLAKE3 of the bytes on the server) of that revision.
    pub i: String,
}

/// A share file as it lives on the server (see `cs_sync::controlli::leggi_condivisione`): the
/// share key wrapped for the person, the roots of the shared branch with their keys, the
/// sealed images and the extra permissions. Only the owner writes it; it is signed and its
/// `versione` grows on every rewrite.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShareFile {
    /// The format version of the file.
    pub formato: u32,
    /// The id of the sharing (the key derived from the space key).
    pub condivisione: Uuid,
    /// The person the file was written for.
    pub utente: Uuid,
    /// The role of the person, the highest among the shared documents.
    pub ruolo: String,
    /// How the owner keeps the space (`cifrato` or `chiaro`): when encrypted, the copy of
    /// the recipient is encrypted too.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub modo: String,
    /// The roots of the shared branch (the chosen documents, top level for the recipient).
    pub radici: Vec<Uuid>,
    /// The role of each shared document (root), when they differ; `ruolo` is the highest.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ruoli: BTreeMap<Uuid, String>,
    /// The share key, wrapped (X-Wing) for the person.
    pub chiave: SharedEnvelope,
    /// The sealed names of the roots, to show the branch without reading the objects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nome: Option<Envelope>,
    /// The key entry of every object of the branch, by object id.
    pub oggetti: BTreeMap<Uuid, KeyEntry>,
    /// The sealed image keys: server name → envelope (local name and key) with the sharing
    /// key.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub immagini: BTreeMap<String, Envelope>,
    /// What the person may do in addition: export, copy and duplicate, and share onward. By
    /// default nothing.
    #[serde(default, skip_serializing_if = "Permessi::is_empty")]
    pub permessi: Permessi,
    /// How the person's requests to share went (`richieste.rs`), in an envelope with the
    /// sharing key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub esiti: Option<Envelope>,
    /// Grows on every rewrite: the recipient never falls back to an older version of the
    /// file, even if it is signed by the owner (the server could be sending the one from
    /// before a new key, or of a document that was taken away). Files written before this
    /// field existed have `0`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub versione: u64,
}

/// Whether a number is zero; the serde skip helper for the `versione` field of `ShareFile`.
fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// The extra permissions of a document sharing, kept in clear in the share file (the server
/// applies them): export/copy/duplicate and sharing onward.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Permessi {
    /// May export, copy and duplicate the received documents.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub esporta: bool,
    /// May share the received documents onward.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub condivide: bool,
}

impl Permessi {
    /// Whether no extra permission is set (used by serde to skip the field).
    fn is_empty(&self) -> bool {
        !self.esporta && !self.condivide
    }
}

/// The part of a share file that decides whether it must be rewritten: role, roots, per-document
/// roles, the key entries (generation, sharing, role, history keys, confirmed version) and the
/// images — everything that a new branch or new keys would change.
type Summary = (
    String,
    Vec<Uuid>,
    BTreeMap<Uuid, String>,
    BTreeMap<Uuid, (u32, Option<Uuid>, Option<String>, Vec<String>, Option<VersioneOggetto>)>,
    BTreeSet<String>,
    Permessi,
);

/// The part of a share file that decides whether it must be rewritten; two files with the same
/// summary are byte-for-byte the same in what matters, so the owner skips the rewrite.
fn summary(f: &ShareFile) -> Summary {
    (
        f.ruolo.clone(),
        f.radici.clone(),
        f.ruoli.clone(),
        f.oggetti.iter().map(|(id, e)| (*id, (e.g, e.c, e.r.clone(), e.h.keys().cloned().collect(), e.v.clone()))).collect(),
        f.immagini.keys().cloned().collect(),
        f.permessi,
    )
}

/// How much a role counts, so the strongest can be picked: `editor` 2, `commentatore` 1, anything
/// else 0.
fn rank(r: &str) -> u8 {
    match r {
        "editor" => 2,
        "commentatore" => 1,
        _ => 0,
    }
}

impl ShareFile {
    /// The role of a shared document (a root): its own when present, otherwise the file's
    /// general role.
    fn root_role(&self, root: Uuid) -> &str {
        self.ruoli.get(&root).map_or(self.ruolo.as_str(), String::as_str)
    }

    /// Sets (or adds) the role of a shared document, registering the root when it is new; the
    /// file's general role becomes the highest one among its documents.
    fn set_root_role(&mut self, root: Uuid, ruolo: &str) {
        if self.ruoli.is_empty() {
            for r in self.radici.clone() {
                self.ruoli.insert(r, self.ruolo.clone());
            }
        }
        if !self.radici.contains(&root) {
            self.radici.push(root);
        }
        self.ruoli.insert(root, ruolo.to_owned());
        self.fix_role();
    }

    /// Removes a root (and its role) from the share file, then recomputes the general role.
    fn remove_root(&mut self, root: Uuid) {
        self.radici.retain(|r| *r != root);
        self.ruoli.remove(&root);
        self.fix_role();
    }

    /// The file's general role, recomputed as the highest among the roles of its documents.
    fn fix_role(&mut self) {
        if let Some(best) = self.radici.iter().map(|r| self.root_role(*r).to_owned()).max_by_key(|r| rank(r)) {
            self.ruolo = best;
        }
    }
}

/// The AAD for the sealed share name of a space (`condivisione/nome`), binding it to the
/// space.
fn name_aad(space: Uuid) -> Vec<u8> {
    aad(space, None, "condivisione/nome")
}

/// The AAD for a sealed image key inside a share file (`immagine/<server_name>`), binding it
/// to the space and the server-side name of the image.
fn image_aad(space: Uuid, server_name: &str) -> Vec<u8> {
    aad(space, None, &format!("immagine/{server_name}"))
}

/// An image inside a share file: its name on the receiving computer and its key, sealed
/// together in an envelope with the sharing key.
#[derive(Serialize, Deserialize)]
struct ImageKey {
    /// The local name of the image.
    nome: String,
    /// The base64-encoded image key bytes.
    k: String,
}

/// The key of an object key in the recipient state: `id/g[/c]`, where `c` is the sharing the
/// key comes from when it is not the space's own.
fn key_id(id: Uuid, g: u32, c: Option<Uuid>) -> String {
    match c {
        Some(c) => format!("{id}/{g}/{c}"),
        None => format!("{id}/{g}"),
    }
}

// --- lo stato di chi riceve -------------------------------------------------------------------

/// A space of which only shared documents exist here: the state the recipient persists between
/// sync rounds. It keeps the share key fingerprint, the received object keys (including the
/// past generations), the images, the per-document roles and the versions the share file
/// confirms.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DocState {
    /// The current sharing (the id of the share key derived from the owner's space key).
    pub condivisione: Uuid,
    /// The person who shared the documents with us.
    pub proprietario: Uuid,
    /// The roots of the shared branch, shown as the top level here.
    #[serde(default)]
    pub radici: Vec<Uuid>,
    /// The received object keys, also of the past generations (`id/g[/c]` → envelope with the
    /// sharing key), needed to open history lines.
    #[serde(default)]
    pub chiavi: BTreeMap<String, Envelope>,
    /// The received images: server name → envelope (local name and key).
    #[serde(default)]
    pub immagini: BTreeMap<String, Envelope>,
    /// The fingerprint of the wrapped share key: changes when the owner makes a new share
    /// key, and forces re-reading the file.
    #[serde(default)]
    pub impronta_chiave: String,
    /// Files that could not be opened yet (their key arrives later): they are asked again
    /// next round.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mancanti: BTreeMap<String, u64>,
    /// The share file has changed: next round re-reads the whole listing from scratch.
    #[serde(default)]
    pub rilista: bool,
    /// The role on every received object, when the shared documents have different roles.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ruoli: BTreeMap<Uuid, String>,
    /// Objects handed over to us and moved into one of our own spaces (`cessione.rs`): they
    /// are no longer received here, and removing them is not a revoked access.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub ceduti: BTreeSet<Uuid>,
    /// The version of the share file received (`ShareFile::versione`): an older one is not
    /// accepted.
    #[serde(default)]
    pub versione: u64,
    /// The object versions the share file confirms (`KeyEntry::v`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub versioni: BTreeMap<Uuid, VersioneOggetto>,
}

/// Maps a share-file role string (`editor` / `commentatore` / `lettore`) to the core
/// `Role`; anything unknown maps to `Editor`.
fn role_of(r: &str) -> cs_core::Role {
    match r {
        "lettore" => cs_core::Role::Reader,
        "commentatore" => cs_core::Role::Commenter,
        _ => cs_core::Role::Editor,
    }
}

/// The per-document roles received become the limit of what is done here (in the core), via
/// `set_remote_object_roles`; the sync status is refreshed when anything changed.
pub(crate) fn apply_object_roles(core: &Core, space: Uuid, state: &SpaceState) {
    let map: HashMap<Uuid, cs_core::Role> =
        state.documenti.iter().flat_map(|d| d.ruoli.iter()).map(|(id, r)| (*id, role_of(r))).collect();
    if core.set_remote_object_roles(space, map) {
        core.notify_sync_status(space);
    }
}

/// A stable fingerprint of a sealed envelope: the first 32 hex characters of the BLAKE3 hash
/// of its JSON bytes. Used to tell whether a share key (or its wrapping) changed. An
/// un-serializable envelope yields the fingerprint of an empty input, never a panic.
fn envelope_fingerprint(e: &SharedEnvelope) -> String {
    blake3::hash(&serde_json::to_vec(e).unwrap_or_default()).to_hex()[..32].to_string()
}

// --- il ramo condiviso ----------------------------------------------------------------------

/// The objects of a branch — the roots, all their descendants, and the comments on them —
/// plus the images they use, walking the tree from the roots (each node visited once via a
/// stack). Objects that cannot be read are skipped.
pub(crate) fn subtree(core: &Core, space: Uuid, roots: &[Uuid]) -> (BTreeSet<Uuid>, BTreeSet<String>) {
    let mut objects = BTreeSet::new();
    let mut images = BTreeSet::new();
    let mut stack: Vec<Uuid> = roots.to_vec();
    while let Some(id) = stack.pop() {
        if !objects.insert(id) {
            continue;
        }
        let Ok(o) = core.read_object_for_sync(space, id) else { continue };
        images.extend(cs_core::media_refs(&o));
        for t in o.rel.get(REL_CHILDREN).into_iter().flatten() {
            stack.push(t.id());
        }
        if o.type_key != COMMENT_TYPE {
            for c in core.comments_for_object(&Actor::local(), space, id).unwrap_or_default() {
                stack.push(c.info.id);
            }
        }
    }
    (objects, images)
}

/// The comma-joined titles of the roots (only the readable ones), sealed as the share
/// file's `nome` so the branch shows a name without reading the objects.
fn titles(core: &Core, space: Uuid, roots: &[Uuid]) -> String {
    roots.iter().filter_map(|r| core.read_object_for_sync(space, *r).ok()).map(|o| o.title()).collect::<Vec<_>>().join(", ")
}

// --- dalla parte di chi ha la chiave dello spazio ---------------------------------------------

/// The key of an object (of this generation and sharing) for whoever holds the space key:
/// derived directly, or through the sharing's key when `c` is `Some`.
pub(crate) fn object_key_of(dek: &SpaceKey, space: Uuid, id: Uuid, g: u32, c: Option<Uuid>) -> ObjectKey {
    match c {
        None => dek.object_key(space, id, g),
        Some(s) => dek.share_key(space, s).object_key(space, id, g),
    }
}

/// An image sent by a holder of shared documents, tried with the names key of every share of
/// the space: returns the local name, the plain image and the sharing it belonged to, or
/// `None` when no share opens it.
pub(crate) fn open_shared_media(sealer: &Sealer, space: Uuid, dek: &SpaceKey, state: &SpaceState, bytes: &[u8]) -> Option<(String, Vec<u8>, Uuid)> {
    for f in state.condivisioni.values() {
        let sk = dek.share_key(space, f.condivisione);
        if let Some((name, sealed)) = sealer.unwrap_media_key(space, &sk.names_key(space), bytes) {
            let plain = sealer.open_media_key(space, &sk.image_key(space, &name), &name, &sealed)?;
            return Some((name, plain, f.condivisione));
        }
    }
    None
}

/// The server-side name of one of our images and the sharing whose key it comes from; when
/// the image is one we already sent, its recorded server name and origin sharing are reused,
/// otherwise a fresh server name is derived from the space's names key.
fn image_server_name(sealer: &Sealer, space: Uuid, dek: &SpaceKey, state: &SpaceState, name: &str) -> (String, Option<Uuid>) {
    for (k, e) in &state.voci {
        if e.nome.as_deref() == Some(name) {
            if let Some(h) = k.strip_prefix("media/") {
                return (h.to_owned(), e.c);
            }
        }
    }
    (sealer.media_server_name(space, dek, name), None)
}

/// The version of an object as the space's registry confirms it (or as just sent, waiting to
/// be registered this round): the one that goes into the share file so the recipient applies
/// exactly that version. `None` when nothing is registered nor pending.
fn confirmed_version(state: &SpaceState, id: Uuid) -> Option<VersioneOggetto> {
    let key = format!("objects/{id}.json");
    let reg = state.registro.as_ref().and_then(|n| n.dati.file.get(&key));
    let pending = state.da_registrare.get(&key);
    let best = match (reg, pending) {
        (Some(r), Some(p)) if p.rev > r.rev => p,
        (Some(r), _) => r,
        (None, Some(p)) => p,
        (None, None) => return None,
    };
    (!best.impronta.is_empty()).then(|| VersioneOggetto { rev: best.rev, i: best.impronta.clone() })
}

/// The share file as it should be now: the branch recomputed, every object and image key
/// sealed in an envelope with the sharing key, the per-object roles and the confirmed
/// versions filled in, and the history keys of the past generations collected.
fn desired(st: &AppState, space: Uuid, dek: &SpaceKey, state: &SpaceState, f: &ShareFile) -> ShareFile {
    let core = st.core();
    let sealer = &st.sincro.sealer;
    let sk = dek.share_key(space, f.condivisione);
    let (objects, images) = subtree(&core, space, &f.radici);
    // Il ruolo di ogni oggetto: il più alto tra i documenti condivisi che lo contengono.
    let mut roles: HashMap<Uuid, String> = HashMap::new();
    if !f.ruoli.is_empty() {
        for root in &f.radici {
            let role = f.root_role(*root);
            for id in subtree(&core, space, &[*root]).0 {
                let e = roles.entry(id).or_insert_with(|| role.to_owned());
                if rank(role) > rank(e) {
                    *e = role.to_owned();
                }
            }
        }
    }
    let mut out = f.clone();
    out.oggetti = objects
        .into_iter()
        .filter(|id| core.object_path_for_sync(space, *id).exists())
        .map(|id| {
            let (g, c) = state.voci.get(&format!("objects/{id}.json")).map_or((0, None), |e| (e.g, e.c));
            let key = object_key_of(dek, space, id, g, c);
            // La cronologia: le chiavi delle altre generazioni con cui sono chiuse le sue revisioni.
            let prefix = format!("history/{id}/");
            let h: BTreeMap<String, Envelope> = state
                .voci
                .iter()
                .filter(|(k, e)| k.starts_with(&prefix) && (e.g, e.c) != (g, c))
                .map(|(_, e)| (e.g, e.c))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .map(|(hg, hc)| {
                    let name = match hc {
                        Some(c) => format!("{hg}/{c}"),
                        None => hg.to_string(),
                    };
                    (name, sk.wrap_object_key(space, id, hg, &object_key_of(dek, space, id, hg, hc)))
                })
                .collect();
            (id, KeyEntry { g, c, r: roles.get(&id).cloned(), k: sk.wrap_object_key(space, id, g, &key), h, v: confirmed_version(state, id) })
        })
        .collect();
    out.immagini = images
        .into_iter()
        .filter(|n| core.media_dir(space).join(n).exists())
        .map(|name| {
            let (h, c) = image_server_name(sealer, space, dek, state, &name);
            let key = match c {
                None => dek.image_key(space, &name),
                Some(s) => dek.share_key(space, s).image_key(space, &name),
            };
            let env = Envelope::seal_json(sk.key(), &image_aad(space, &h), &ImageKey { nome: name, k: b64e(key.bytes()) });
            (h, env)
        })
        .collect();
    out
}

/// Each round, for the owner: the share files whose branch changed (new children or comments,
/// new keys, removed documents) are rewritten on the server. `force` lists the persons to
/// rewrite even without changes; returns how many files were written.
pub(crate) async fn update_shares(st: &AppState, remote: &Remote, space: Uuid, state: &mut SpaceState, dek: &SpaceKey, force: &[Uuid]) -> Result<usize, ApiError> {
    Ok(update_shares_detail(st, remote, space, state, dek, force).await?.0)
}

/// Like [`update_shares`], but also reports the persons whose file the server rejected
/// (person → reason); on a rejected write the local share file is kept as it was.
async fn update_shares_detail(
    st: &AppState,
    remote: &Remote,
    space: Uuid,
    state: &mut SpaceState,
    dek: &SpaceKey,
    force: &[Uuid],
) -> Result<(usize, BTreeMap<Uuid, String>), ApiError> {
    let mut failed = BTreeMap::new();
    if state.condivisioni.is_empty() {
        return Ok((0, failed));
    }
    let core = st.core();
    let mut todo = Vec::new();
    for (u, f) in state.condivisioni.clone() {
        let mut want = desired(st, space, dek, state, &f);
        if summary(&want) == summary(&f) && !force.contains(&u) {
            continue;
        }
        // Ciò che è uscito dal ramo (spostato altrove, tolto): la persona ne aveva la chiave,
        // quindi da qui in poi ne ha una nuova (si rimanda con questo giro).
        let gone: Vec<Uuid> = f.oggetti.keys().filter(|id| !want.oggetti.contains_key(id)).copied().collect();
        if !gone.is_empty() {
            new_generation(state, gone, f.condivisione);
            want = desired(st, space, dek, state, &f);
        }
        let names = titles(&core, space, &want.radici);
        want.nome = Some(Envelope::seal(dek.share_key(space, want.condivisione).key(), &name_aad(space), names.as_bytes()));
        want.versione = f.versione.saturating_add(1);
        let bytes = serde_json::to_vec(&want).map_err(internal)?;
        let key = share_file_key(u);
        let base = state.voci.get(&key).map_or(0, |e| e.rev);
        todo.push((key, base, Some(bytes), u, want));
    }
    let items: Vec<(String, u64, Option<Vec<u8>>)> = todo.iter().map(|(k, b, d, ..)| (k.clone(), *b, d.clone())).collect();
    let results = send_owned(st, remote, space, items).await?;
    let mut sent = 0;
    for (key, _, data, u, want) in todo {
        match results.get(&key) {
            Some(Ok(rev)) => {
                let impronta = registro::impronta(data.as_deref().unwrap_or_default());
                state.voci.insert(key.clone(), Entry { rev: *rev, hash: impronta.clone(), ..Default::default() });
                state.da_registrare.insert(key, registro::Voce { rev: *rev, impronta, da: crate::firme::my_key(st).map(|_| state.utente) });
                state.condivisioni.insert(u, want);
                sent += 1;
            }
            Some(Err(m)) => {
                tracing::warn!(%space, persona = %u, "il file di condivisione non è stato scritto: {m}");
                failed.insert(u, m.clone());
            }
            None => {
                failed.insert(u, cs_i18n::tr!("web-documenti-nessuna-risposta"));
            }
        }
    }
    Ok((sent, failed))
}

/// Sends files that only the owner writes (the share files), in batches.
///
/// If the server holds a different version than the one remembered here (written by another
/// computer of the same account, or a stale local state), the file is retried on top of it:
/// the right version is the one computed now from the branch. Deleting a file that is no
/// longer on the server is considered already done.
async fn send_owned(st: &AppState, remote: &Remote, space: Uuid, items: Vec<(String, u64, Option<Vec<u8>>)>) -> Result<HashMap<String, Result<u64, String>>, ApiError> {
    let mut results = send(st, remote, space, &items).await?;
    let conflicts: Vec<&(String, u64, Option<Vec<u8>>)> =
        items.iter().filter(|(k, ..)| matches!(results.get(k), Some(Err(m)) if m == "conflitto")).collect();
    if conflicts.is_empty() {
        return Ok(results);
    }
    let (listed, _) = list_changes(remote, space, 0).await?;
    let mut again = Vec::new();
    for (k, _, data) in conflicts {
        let now = listed.get(k);
        let rev = now.and_then(|v| v["rev"].as_u64()).unwrap_or(0);
        let deleted = now.is_none_or(|v| v["eliminato"] == json!(true));
        if data.is_none() && deleted {
            results.insert(k.clone(), Ok(rev));
            continue;
        }
        tracing::info!(%space, chiave = %k, rev, "file di condivisione: il server ne aveva un'altra versione, si riscrive sopra quella");
        again.push((k.clone(), rev, data.clone()));
    }
    if !again.is_empty() {
        results.extend(send(st, remote, space, &again).await?);
    }
    Ok(results)
}

/// Sends files to the server (signed), in batches of at most [`BATCH_BYTES`].
///
/// For each key it returns the outcome: the new revision number, or the reason of the refusal
/// (`conflitto`, when the server has a newer revision). A `None` payload deletes the file.
pub(crate) async fn send(st: &AppState, remote: &Remote, space: Uuid, items: &[(String, u64, Option<Vec<u8>>)]) -> Result<HashMap<String, Result<u64, String>>, ApiError> {
    let signing = crate::firme::my_key(st);
    let mut out = HashMap::new();
    let mut i = 0;
    while i < items.len() {
        let mut size = 0;
        let mut voci = Vec::new();
        while i < items.len() && (voci.is_empty() || size + items[i].2.as_ref().map_or(0, Vec::len) <= BATCH_BYTES) {
            let (k, base, data) = &items[i];
            size += data.as_ref().map_or(0, Vec::len);
            let impronta = data.as_deref().map(registro::impronta).unwrap_or_default();
            let mut v = match data {
                Some(d) => json!({ "chiave": k, "base": base, "dati": b64e(d) }),
                None => json!({ "chiave": k, "base": base, "eliminato": true }),
            };
            if let Some(f) = crate::firme::sign_version(signing.as_deref(), space, k, &impronta) {
                v["firma"] = json!(f);
            }
            voci.push(v);
            i += 1;
        }
        let (s, r) = remote
            .json(remote.req(reqwest::Method::POST, &format!("/api/sync/spazi/{space}/invia")).timeout(crate::sincro::TRANSFER_TIMEOUT).json(&json!({ "voci": voci })))
            .await?;
        if !s.is_success() {
            return Err(remote.failed(s, &r));
        }
        for e in r["esiti"].as_array().into_iter().flatten() {
            let Some(k) = e["chiave"].as_str() else { continue };
            let res = match e["esito"].as_str() {
                Some("ok") => Ok(e["rev"].as_u64().unwrap_or(0)),
                Some("conflitto") => Err("conflitto".to_owned()),
                _ => Err(e["messaggio"].as_str().map_or_else(|| cs_i18n::tr!("web-file-rifiutato"), str::to_owned)),
            };
            out.insert(k.to_owned(), res);
        }
    }
    Ok(out)
}

/// The objects a person could open get a new key generation (and those sealed with their share
/// key move to the space key), so someone removed cannot open the versions that come after;
/// they are sent again on the next round.
fn new_generation(state: &mut SpaceState, objects: impl IntoIterator<Item = Uuid>, share: Uuid) {
    for id in objects {
        if let Some(e) = state.voci.get_mut(&format!("objects/{id}.json")) {
            e.g = e.g.saturating_add(1);
            if e.c == Some(share) {
                e.c = None;
            }
            e.hash.clear();
        }
    }
}

/// After a new space key (10.8a, someone left the whole space): the share keys derive from
/// it, so they change too. The objects and images of the shares move to the space key
/// (everything is sent again anyway).
pub(crate) fn forget_share_families(state: &mut SpaceState) {
    for e in state.voci.values_mut() {
        e.c = None;
    }
}

/// After a new space key: every share key is rebuilt from it and re-sealed for the person
/// (with the remembered key). Returns the persons whose files must be rewritten; errors if
/// the person's public key changed.
pub(crate) async fn reseal_shares(st: &AppState, remote: &Remote, space: Uuid, state: &mut SpaceState, dek: &SpaceKey) -> Result<Vec<Uuid>, ApiError> {
    let link = st.link.link().ok_or_else(|| internal("non collegato"))?;
    let mut out = Vec::new();
    for (u, f) in state.condivisioni.iter_mut() {
        let Some(pk) = cond::public_key_of(remote, *u).await? else { continue };
        if let Trust::Changed(old) = cond::check_key(st, &link.server, *u, "", "", &pk)? {
            return Err(cond::key_changed(&u.to_string(), &old, &pk));
        }
        f.chiave = dek.share_key(space, f.condivisione).seal_for(&pk, space, f.condivisione, *u).map_err(internal)?;
        out.push(*u);
    }
    Ok(out)
}

// --- dalla parte di chi riceve ------------------------------------------------------------------

/// The share key, for a recipient of documents: from memory, from the key file (clear spaces
/// here) or from the share file with an open keyring. The given `file` is used when its key
/// no longer matches the remembered one.
fn recipient_key(st: &AppState, space: Uuid, state: &SpaceState, file: Option<&ShareFile>) -> Option<ShareKey> {
    let doc = state.documenti.as_ref()?;
    if let Some(f) = file {
        if envelope_fingerprint(&f.chiave) != doc.impronta_chiave || f.condivisione != doc.condivisione {
            let uk = sincro::user_keys(st)?;
            return ShareKey::open_shared(&uk, &f.chiave, space, f.condivisione, state.utente).ok();
        }
    }
    if let Some(k) = st.sincro.doc_key(space) {
        return Some(k);
    }
    if state.modo == "chiaro" {
        if let Some(k) = sincro::load_sync_key(st, space) {
            return Some(ShareKey::from_bytes(*k.key().bytes()));
        }
    }
    let bytes = std::fs::read(base_path(&st.core(), space, &share_file_key(state.utente))).ok()?;
    let f: ShareFile = serde_json::from_slice(&bytes).ok()?;
    let uk = sincro::user_keys(st)?;
    ShareKey::open_shared(&uk, &f.chiave, space, f.condivisione, state.utente).ok()
}

/// Remembers the share key in memory (and, for clear spaces, in the key file on disk).
fn remember_key(st: &AppState, space: Uuid, state: &SpaceState, sk: &ShareKey) -> Result<(), ApiError> {
    st.sincro.set_doc_key(space, sk.clone());
    if state.modo == "chiaro" {
        sincro::save_sync_key(st, space, &SpaceKey::from_bytes(*sk.key().bytes()))?;
    }
    Ok(())
}

/// Applies the arriving share file to the recipient state: first revokes the documents it no
/// longer carries, then stores its keys and images, makes its roots the top level here, keeps
/// the newest version number and applies the per-document roles in the core.
fn receive_share(st: &AppState, space: Uuid, state: &mut SpaceState, sk: &ShareKey, f: &ShareFile) -> Result<(), ApiError> {
    let core = st.core();
    revoke_removed(st, space, state, f)?;
    let doc = state.documenti.get_or_insert_with(Default::default);
    doc.condivisione = f.condivisione;
    doc.impronta_chiave = envelope_fingerprint(&f.chiave);
    doc.versione = doc.versione.max(f.versione);
    doc.versioni = f.oggetti.iter().filter_map(|(id, e)| Some((*id, e.v.clone()?))).collect();
    for (id, e) in &f.oggetti {
        doc.chiavi.insert(key_id(*id, e.g, e.c), e.k.clone());
        // Le generazioni passate, per la cronologia.
        for (name, env) in &e.h {
            let mut parts = name.splitn(2, '/');
            let Some(hg) = parts.next().and_then(|g| g.parse::<u32>().ok()) else { continue };
            let hc = parts.next().and_then(|c| c.parse::<Uuid>().ok());
            doc.chiavi.insert(key_id(*id, hg, hc), env.clone());
        }
    }
    doc.ruoli = if f.ruoli.is_empty() { BTreeMap::new() } else { f.oggetti.iter().map(|(id, e)| (*id, e.r.clone().unwrap_or_else(|| f.ruolo.clone()))).collect() };
    doc.immagini.extend(f.immagini.clone());
    if doc.radici != f.radici {
        doc.radici = f.radici.clone();
        core.apply_synced_space_meta(space, None, None, Some(f.radici.clone()), None)?;
    }
    doc.rilista = true;
    remember_key(st, space, state, sk)?;
    if state.ruolo != f.ruolo {
        state.ruolo = f.ruolo.clone();
    }
    apply_object_roles(&core, space, state);
    Ok(())
}

/// The documents the new share file no longer has (the owner removed them, or moved them out
/// of the shared branch): whoever has them open is warned and the local copy is deleted,
/// without the trash — they are not sent back as deletions, they are forgotten.
fn revoke_removed(st: &AppState, space: Uuid, state: &mut SpaceState, f: &ShareFile) -> Result<(), ApiError> {
    let core = st.core();
    let Some(old) = std::fs::read(base_path(&core, space, &share_file_key(state.utente)))
        .ok()
        .and_then(|b| serde_json::from_slice::<ShareFile>(&b).ok())
    else {
        return Ok(());
    };
    // Prima le radici tolte (con loro vanno i discendenti), poi il resto.
    let mut removed: Vec<Uuid> = old.radici.iter().filter(|r| !f.radici.contains(r) && !f.oggetti.contains_key(r)).copied().collect();
    let rest: Vec<Uuid> = old.oggetti.keys().filter(|id| !f.oggetti.contains_key(id) && !removed.contains(id)).copied().collect();
    removed.extend(rest);
    // Ceduti a noi: sono già in un nostro spazio.
    let ceduti = state.documenti.as_ref().map(|d| d.ceduti.clone()).unwrap_or_default();
    removed.retain(|id| !ceduti.contains(id));
    if removed.is_empty() {
        return Ok(());
    }
    let name = core.space_meta_for_sync(space).map(|m| m.name).unwrap_or_default();
    let owner = state.documenti.as_ref().and_then(|d| crate::persone::nome(st, d.proprietario));
    core.notify_access_revoked(space, name, owner, removed.clone(), false, true);
    for id in &removed {
        let key = format!("objects/{id}.json");
        state.voci.remove(&key);
        let _ = std::fs::remove_file(base_path(&core, space, &key));
        if let Some(d) = state.documenti.as_mut() {
            d.mancanti.remove(&key);
        }
    }
    let gone = core.purge_received_objects(space, &removed)?;
    tracing::info!(%space, documenti = gone.len(), "accesso tolto a dei documenti: la copia qui è eliminata");
    Ok(())
}

/// The key of an object, for a recipient of the documents: derived from the share key when
/// the object is sealed with the current sharing, otherwise unwrapped from the received
/// keys (`None` when the key is missing or does not open).
fn recipient_object_key(space: Uuid, doc: &DocState, sk: &ShareKey, id: Uuid, g: u32, c: Option<Uuid>) -> Option<ObjectKey> {
    if c == Some(doc.condivisione) {
        return Some(sk.object_key(space, id, g));
    }
    let env = doc.chiavi.get(&key_id(id, g, c))?;
    sk.unwrap_object_key(space, id, g, env).ok()
}

/// An image that arrived, for a recipient of the documents: the local name and the plain
/// image, either from the share key (an image we sent ourselves, or from another computer of
/// this person) or from the received image envelope. `None` when it does not open, or
/// when the name in the envelope is not a plain file name.
fn recipient_media(sealer: &Sealer, space: Uuid, doc: &DocState, sk: &ShareKey, server_name: &str, bytes: &[u8]) -> Option<(String, Vec<u8>, Option<Uuid>)> {
    // Mandata da qui (o da un altro computer di questa persona).
    if let Some((name, sealed)) = sealer.unwrap_media_key(space, &sk.names_key(space), bytes) {
        let plain = sealer.open_media_key(space, &sk.image_key(space, &name), &name, &sealed)?;
        return Some((name, plain, Some(doc.condivisione)));
    }
    let env = doc.immagini.get(server_name)?;
    let ik: ImageKey = env.open_json(sk.key(), &image_aad(space, server_name)).ok()?;
    let key = cs_crypto::Key::from_bytes(b64d(&ik.k)?.try_into().ok()?);
    let (_, sealed) = cs_crypto::split_media_name(bytes)?;
    let plain = sealer.open_media_key(space, &key, &ik.nome, sealed)?;
    if ik.nome.is_empty() || ik.nome.contains(['/', '\\']) || ik.nome.starts_with('.') {
        return None;
    }
    Some((ik.nome, plain, None))
}

/// One round on a space of which we hold shared documents: pull, then push, up to three times
/// to settle, and report the final status (blocked / needs the keyring / ok with counts).
pub(crate) async fn sync_docs(st: &AppState, remote: &Remote, space: Uuid, mut state: SpaceState, ruolo: &str) -> Result<Status, ApiError> {
    let core = st.core();
    if state.modo == "cifrato" && !core.is_space_unlocked(space) {
        return Ok(Status { stato: "bloccato".into(), messaggio: Some(cs_i18n::tr!("web-spazio-cifrato-chiuso-sincronizza-quando")), ultimo: state.ultimo, ..Default::default() });
    }
    let Some(mut sk) = recipient_key(st, space, &state, None) else {
        return Ok(Status { stato: "chiave".into(), messaggio: Some(cs_i18n::tr!("web-apri-portachiavi-sincronizzare-questo-spazio")), ultimo: state.ultimo, ..Default::default() });
    };
    apply_object_roles(&core, space, &state);
    let _ = st.sincro.set_pub(space, Status { stato: "in_corso".into(), ultimo: state.ultimo, ..Default::default() });
    let (mut got, mut sent, mut conflicts) = (0, 0, 0);
    for _round in 0..3 {
        let (g, c) = pull_docs(st, remote, space, &mut state, &mut sk).await?;
        got += g;
        conflicts += c;
        let (s, again) = push_docs(st, remote, space, &mut state, &sk, ruolo).await?;
        sent += s;
        save_state(&core, space, &state)?;
        if !again {
            break;
        }
    }
    state.ultimo = sincro::now();
    state.conflitti = conflicts;
    save_state(&core, space, &state)?;
    if sent + got > 0 {
        tracing::info!(%space, inviati = sent, ricevuti = got, "documenti condivisi sincronizzati");
    }
    Ok(Status { stato: "ok".into(), ultimo: state.ultimo, conflitti: conflicts, inviati: sent, ricevuti: got, ..Default::default() })
}

/// The list of changes on the server since `da`, paged with `max=500` until the server says
/// there are no more; for each file only its last entry counts. Returns the found entries and
/// the cursor to continue from. Errors if the space is gone or another request fails.
async fn list_changes(remote: &Remote, space: Uuid, da: u64) -> Result<(BTreeMap<String, Value>, u64), ApiError> {
    let mut listed = BTreeMap::new();
    let mut cursore = da;
    loop {
        let path = format!("/api/sync/spazi/{space}/modifiche?da={cursore}&max=500");
        let (s, m) = remote.json(remote.req(reqwest::Method::GET, &path)).await?;
        if s == StatusCode::NOT_FOUND {
            return Err(ApiError::new(StatusCode::NOT_FOUND, "space_gone", cs_i18n::tr!("web-spazio-non-piu-sul-server-2")));
        }
        if !s.is_success() {
            return Err(remote.failed(s, &m));
        }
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
    Ok((listed, cursore))
}

/// Whether the share file that arrived can be applied: the owner signed it (with the
/// remembered key) and it is not older than the one already seen.
///
/// Without the signature the server could supply a share key and its own object keys: it
/// could read what is written here and show invented documents. A recipient has no space
/// registry, so the signature is the only defence. `false`: the file is not applied and an
/// alarm is sounded.
fn trusted_share(st: &AppState, space: Uuid, state: &mut SpaceState, owner: Uuid, key: &str, g: &sincro::Got, f: &ShareFile) -> bool {
    let signer = sincro::check_signature(st, space, state, key, g).ok().flatten();
    if signer != Some(owner) {
        sincro::allarme(space, state, cs_i18n::tr!("web-documenti-condivisione-non-firmata"));
        return false;
    }
    if f.versione < state.documenti.as_ref().map_or(0, |d| d.versione) {
        sincro::allarme(space, state, cs_i18n::tr!("web-documenti-condivisione-vecchia"));
        return false;
    }
    true
}

/// Pulls the shared documents of a space: the share file first (it brings the keys), then the
/// objects, revisions and media; returns (received, conflicts).
///
/// Files whose confirmed version does not match what the share file says are left "mancanti"
/// and retried next round; deletions invented by the server for still-shared objects are
/// ignored.
async fn pull_docs(st: &AppState, remote: &Remote, space: Uuid, state: &mut SpaceState, sk: &mut ShareKey) -> Result<(usize, usize), ApiError> {
    let core = st.core();
    let me = state.utente;
    let share_key = share_file_key(me);
    let full = state.documenti.as_ref().is_some_and(|d| d.rilista) || state.riletto < sincro::RILETTURA;
    state.riletto = sincro::RILETTURA;
    let (mut listed, mut cursore) = list_changes(remote, space, if full { 0 } else { state.cursore }).await?;
    // 1. Il file di condivisione per primo: porta le chiavi.
    if let Some(v) = listed.remove(&share_key) {
        if v["eliminato"] == json!(true) {
            return Err(ApiError::new(StatusCode::NOT_FOUND, "space_gone", cs_i18n::tr!("web-spazio-non-piu-sul-server-2")));
        }
        let rev = v["rev"].as_u64().unwrap_or(0);
        if state.voci.get(&share_key).is_none_or(|e| e.rev != rev) {
            if let Some(g) = sincro::download(remote, space, &[share_key.as_str()]).await?.remove(&share_key) {
                let f: ShareFile = serde_json::from_slice(&g.bytes).map_err(|_| internal(cs_i18n::tr!("web-documenti-condivisione-non-valida")))?;
                if f.utente != me {
                    return Err(internal(cs_i18n::tr!("web-documenti-condivisione-non-valida")));
                }
                sincro::ensure_signers(st, remote, state, [&g]).await;
                let owner = state.documenti.as_ref().map(|d| d.proprietario).unwrap_or_default();
                // Non firmato dal proprietario: non si applica (allarme), si resta con le chiavi
                // che si hanno, e il resto del giro va avanti.
                if trusted_share(st, space, state, owner, &share_key, &g, &f) {
                    let Some(k) = recipient_key(st, space, state, Some(&f)) else {
                        return Err(ApiError::new(StatusCode::LOCKED, "keyring_locked", cs_i18n::tr!("web-apri-portachiavi-serve-sua-password")));
                    };
                    *sk = k;
                    receive_share(st, space, state, sk, &f)?;
                    sincro::write_atomic(&base_path(&core, space, &share_key), &g.bytes)?;
                    state.voci.insert(share_key.clone(), Entry { rev: g.rev, hash: registro::impronta(&g.bytes), ..Default::default() });
                    // Le chiavi nuove aprono anche file già elencati: si rilegge tutto.
                    if !full {
                        (listed, cursore) = list_changes(remote, space, 0).await?;
                        listed.remove(&share_key);
                    }
                }
            }
        }
    }
    let full = full || state.documenti.as_ref().is_some_and(|d| d.rilista);
    let doc = state.documenti.clone().unwrap_or_default();
    // 2. Il resto (e i file che non si erano aperti).
    let files = local_doc_files(&core, space, state);
    let mut wanted: Vec<(String, u64, bool)> = Vec::new();
    let mut retry: Vec<String> = doc.mancanti.keys().filter(|k| !listed.contains_key(*k)).cloned().collect();
    retry.retain(|k| k.starts_with("objects/") || k.starts_with("media/") || k.starts_with("history/"));
    for k in retry {
        wanted.push((k.clone(), doc.mancanti[&k], sincro::local_changed(&core, space, &k, files.get(&k), state.voci.get(&k))));
    }
    let mut got = 0;
    for (key, v) in &listed {
        if !(key.starts_with("objects/") || key.starts_with("media/") || key.starts_with("history/")) {
            continue;
        }
        // Ceduti a noi e portati in un nostro spazio: non si ricevono più qui.
        if cessione::is_handed_over(&doc, key) {
            continue;
        }
        let Some(rev) = v["rev"].as_u64() else { continue };
        let entry = state.voci.get(key).cloned();
        if entry.as_ref().is_some_and(|e| e.rev == rev) {
            continue;
        }
        // La cronologia (29 novembre 2026): si riceve e basta; le revisioni si sommano.
        if let Some((object, r)) = sincro::history_key(key) {
            if v["eliminato"] == json!(true) {
                core.apply_synced_revisions(space, object, Vec::new(), &[r])?;
                state.voci.remove(key);
            } else {
                wanted.push((key.clone(), rev, false));
            }
            continue;
        }
        let changed_here = sincro::local_changed(&core, space, key, files.get(key), entry.as_ref()) && !sincro::unsendable(&core, space, key, state);
        // Un'eliminazione di un oggetto che il file di condivisione (firmato) dà ancora: il
        // server la inventa (quelle vere arrivano togliendolo dal file, `revoke_removed`).
        if v["eliminato"] == json!(true) && sincro::object_id(key).is_some_and(|id| doc.versioni.contains_key(&id)) {
            continue;
        }
        if v["eliminato"] == json!(true) {
            if !changed_here {
                sincro::delete_local(&core, space, key, entry.as_ref())?;
                got += 1;
            }
            state.voci.remove(key);
            let _ = std::fs::remove_file(base_path(&core, space, key));
        } else {
            wanted.push((key.clone(), rev, changed_here));
        }
    }
    let mut conflicts = 0;
    let mut mancanti = BTreeMap::new();
    for chunk in wanted.chunks(sincro::DOWNLOAD_CHUNK) {
        let keys: Vec<&str> = chunk.iter().map(|(k, _, _)| k.as_str()).collect();
        let by_key = sincro::download(remote, space, &keys).await?;
        sincro::ensure_signers(st, remote, state, by_key.values()).await;
        for (key, rev, changed_here) in chunk {
            let Some(g) = by_key.get(key) else { continue };
            let Ok(signer) = sincro::check_signature(st, space, state, key, g) else { continue };
            let Some(doc) = state.documenti.clone() else { continue };
            // La versione che il file di condivisione conferma: la stessa si applica; una più
            // nuova aspetta il file nuovo (il giro del proprietario); una più vecchia, o la stessa
            // con un altro contenuto, è il server che la rimanda o la cambia.
            if let Some(exp) = sincro::object_id(key).and_then(|id| doc.versioni.get(&id)) {
                let same = g.rev == exp.rev && registro::impronta(&g.bytes) == exp.i;
                if !same {
                    if g.rev <= exp.rev {
                        sincro::allarme(space, state, cs_i18n::tr!("web-documenti-versione-oggetto-vecchia", key = key.as_str()));
                    }
                    mancanti.insert(key.clone(), *rev);
                    continue;
                }
            }
            let res = if let Some(id) = sincro::object_id(key) {
                apply_doc_object(st, space, state, &doc, sk, id, key, g.rev, &g.bytes, *changed_here, signer)
            } else if let Some((object, r)) = sincro::history_key(key) {
                apply_doc_history(st, space, state, &doc, sk, object, r, key, g.rev, &g.bytes, signer)
            } else {
                apply_doc_media(st, space, state, &doc, sk, key, g.rev, &g.bytes, signer)
            };
            match res {
                Ok(Some(c)) => {
                    conflicts += c;
                    got += 1;
                }
                Ok(None) => {
                    mancanti.insert(key.clone(), *rev);
                }
                Err(e) => return Err(e),
            }
        }
    }
    // Con l'elenco intero: ciò che non è più condiviso (e qui non è cambiato) va via.
    if full {
        let gone: Vec<String> = state
            .voci
            .keys()
            .filter(|k| (k.starts_with("objects/") || k.starts_with("media/")) && !listed.contains_key(*k) && !mancanti.contains_key(*k))
            // Un oggetto che il file di condivisione dà ancora non sparisce perché il server non
            // lo elenca.
            .filter(|k| sincro::object_id(k).is_none_or(|id| !doc.versioni.contains_key(&id)))
            .cloned()
            .collect();
        for key in gone {
            let entry = state.voci.get(&key).cloned();
            if !sincro::local_changed(&core, space, &key, files.get(&key), entry.as_ref()) {
                sincro::delete_local(&core, space, &key, entry.as_ref())?;
                state.voci.remove(&key);
            }
        }
    }
    if let Some(d) = state.documenti.as_mut() {
        d.mancanti = mancanti;
        d.rilista = false;
    }
    state.cursore = cursore;
    save_state(&core, space, state)?;
    Ok((got, conflicts))
}

/// An object that arrived, for a recipient of the documents: it opens with the key from the
/// share file, is merged (three-way) when the local copy changed in the meantime, and applied
/// in the core with who signed it (the caller has already checked the signature and the
/// confirmed version). Returns the number of conflicts, or
/// `None` when it cannot be opened (yet).
#[allow(clippy::too_many_arguments)]
fn apply_doc_object(
    st: &AppState,
    space: Uuid,
    state: &mut SpaceState,
    doc: &DocState,
    sk: &ShareKey,
    id: Uuid,
    key: &str,
    rev: u64,
    bytes: &[u8],
    changed_here: bool,
    signer: Option<Uuid>,
) -> Result<Option<usize>, ApiError> {
    let core = st.core();
    let sealer = &st.sincro.sealer;
    let key_for = |oid: Uuid, g: u32, c: Option<Uuid>| recipient_object_key(space, doc, sk, oid, g, c);
    let Ok((remote_obj, g, c)) = sealer.open_object_keys(space, bytes, &key_for) else {
        tracing::warn!(%space, chiave = %key, "documento condiviso che non si apre (ancora)");
        return Ok(None);
    };
    if remote_obj.id != id {
        return Ok(None);
    }
    let mut conflicts = 0;
    let mut forced = false;
    let object = if changed_here {
        match core.read_object_for_sync(space, id) {
            Ok(local) => {
                let base = std::fs::read(base_path(&core, space, key)).ok().and_then(|b| sealer.open_object_keys(space, &b, &key_for).ok()).map(|x| x.0);
                let m = cs_core::unione::merge3(base.as_ref(), &local, &remote_obj);
                conflicts = m.conflicts;
                forced = true;
                m.object
            }
            Err(_) => remote_obj,
        }
    } else {
        remote_obj
    };
    core.apply_synced_object_signed(space, object, signer)?;
    sincro::write_atomic(&base_path(&core, space, key), bytes)?;
    let mut e = fingerprint(&core.object_path_for_sync(space, id), None).ok_or_else(|| internal(cs_i18n::tr!("web-file-non-scritto")))?;
    e.rev = rev;
    e.firmato = signer;
    e.g = g;
    e.c = c;
    if forced {
        e.hash.clear();
    }
    state.voci.insert(key.to_owned(), e);
    Ok(Some(conflicts))
}

/// A history revision that arrived, for a recipient of the documents: it opens with the key
/// of its generation (from the share file) and is added to the others. `None`: not opened
/// (yet).
#[allow(clippy::too_many_arguments)]
fn apply_doc_history(
    st: &AppState,
    space: Uuid,
    state: &mut SpaceState,
    doc: &DocState,
    sk: &ShareKey,
    object: Uuid,
    rev_id: Uuid,
    key: &str,
    rev: u64,
    bytes: &[u8],
    signer: Option<Uuid>,
) -> Result<Option<usize>, ApiError> {
    let (g, c) = sincro::history_family(bytes);
    let Some(okey) = recipient_object_key(space, doc, sk, object, g, c) else { return Ok(None) };
    let Some((revision, blocks)) = sincro::open_history_with(space, &okey, object, rev_id, bytes) else { return Ok(None) };
    let hash = sincro::revision_hash(&revision);
    st.core().apply_synced_revisions(space, object, vec![(revision, blocks)], &[])?;
    state.voci.insert(key.to_owned(), Entry { rev, hash, firmato: signer, g, c, ..Default::default() });
    Ok(Some(0))
}

/// A media file that arrived, for a recipient of the documents: `None` when it cannot be
/// opened with the keys at hand; sealed again on disk when this space is kept encrypted.
#[allow(clippy::too_many_arguments)]
fn apply_doc_media(st: &AppState, space: Uuid, state: &mut SpaceState, doc: &DocState, sk: &ShareKey, key: &str, rev: u64, bytes: &[u8], signer: Option<Uuid>) -> Result<Option<usize>, ApiError> {
    let core = st.core();
    let sealer = &st.sincro.sealer;
    let server_name = key.strip_prefix("media/").unwrap_or_default();
    let Some((name, plain, c)) = recipient_media(sealer, space, doc, sk, server_name, bytes) else { return Ok(None) };
    let disk = if state.modo == "cifrato" {
        let local = core.space_key(space)?;
        sealer.seal_media(space, &local, &name, &plain)
    } else {
        plain
    };
    core.apply_synced_media(space, &name, &disk)?;
    let mut e = fingerprint(&core.media_dir(space).join(&name), None).ok_or_else(|| internal(cs_i18n::tr!("web-immagine-non-scritta")))?;
    e.rev = rev;
    e.nome = Some(name);
    e.firmato = signer;
    e.c = c;
    state.voci.insert(key.to_owned(), e);
    Ok(Some(0))
}

/// The local files to send: the shared branch's objects (roots, descendants, comments) and
/// every image in the space's media folder, mapped by server key → path. Media files not yet known to the server get the
/// synthetic `new-media/<name>` key.
fn local_doc_files(core: &Core, space: Uuid, state: &SpaceState) -> BTreeMap<String, Option<std::path::PathBuf>> {
    let roots = state.documenti.as_ref().map(|d| d.radici.clone()).unwrap_or_default();
    let (objects, _) = subtree(core, space, &roots);
    let mut out = BTreeMap::new();
    for id in objects {
        let p = core.object_path_for_sync(space, id);
        if p.exists() {
            out.insert(format!("objects/{id}.json"), Some(p));
        }
    }
    let by_name: HashMap<&str, &str> = state.voci.iter().filter(|(k, _)| k.starts_with("media/")).filter_map(|(k, e)| Some((e.nome.as_deref()?, k.as_str()))).collect();
    if let Ok(rd) = std::fs::read_dir(core.media_dir(space)) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name.ends_with(".tmp") || !e.path().is_file() {
                continue;
            }
            if let Some(k) = by_name.get(name.as_str()) {
                out.insert((*k).to_owned(), Some(e.path()));
            } else {
                // Un'immagine nuova qui: il nome sul server lo dà la chiave della condivisione.
                out.insert(format!("new-media/{name}"), Some(e.path()));
            }
        }
    }
    out
}

/// What is to be sent: the server key, the base revision, the content (or a deletion) and the
/// shape of the entry that will be recorded locally on success.
type Todo = (String, u64, Option<Vec<u8>>, Option<Entry>);

/// Sends the shared branch to the server (new media, changed objects, deletions) and returns
/// (sent, whether another round is needed): a `conflitto` answer means the branch changed
/// again and the round is repeated.
async fn push_docs(st: &AppState, remote: &Remote, space: Uuid, state: &mut SpaceState, sk: &ShareKey, ruolo: &str) -> Result<(usize, bool), ApiError> {
    if ruolo == "lettore" {
        return Ok((0, false));
    }
    let core = st.core();
    let sealer = &st.sincro.sealer;
    let Some(doc) = state.documenti.clone() else { return Ok((0, false)) };
    let editor = ruolo == "editor";
    // Il ruolo su ogni documento (può cambiare da un documento all'altro).
    let can_edit = |id: Uuid| editor && !matches!(core.role_on(&Actor::local(), space, id), Some(cs_core::Role::Reader | cs_core::Role::Commenter));
    let files = local_doc_files(&core, space, state);
    let mut todo: Vec<Todo> = Vec::new();
    for (key, path) in &files {
        let Some(path) = path else { continue };
        if let Some(name) = key.strip_prefix("new-media/") {
            if !editor {
                continue;
            }
            let plain = if state.modo == "cifrato" { core.read_media_for_sync(space, name)?.unwrap_or_default() } else { std::fs::read(path).map_err(internal)? };
            let nk = sk.names_key(space);
            let h = Sealer::media_server_name_key(&nk, name);
            let sealed = sealer.seal_media_key(space, &sk.image_key(space, name), name, &plain);
            let bytes = sealer.wrap_media_key(space, &nk, name, &sealed);
            let mut fp = fingerprint(path, None).unwrap_or_default();
            fp.nome = Some(name.to_owned());
            fp.c = Some(doc.condivisione);
            todo.push((format!("media/{h}"), 0, Some(bytes), Some(fp)));
            continue;
        }
        let Some(id) = sincro::object_id(key) else { continue };
        let old = state.voci.get(key);
        let Some(mut fp) = fingerprint(path, old) else { continue };
        if old.is_some_and(|o| o.hash == fp.hash) {
            continue;
        }
        let Ok(o) = core.read_object_for_sync(space, id) else { continue };
        // Da commentatore o lettore (su questo documento): solo i propri commenti (quelli
        // degli altri, risolti qui, viaggiano come nota).
        if !can_edit(id) && (o.type_key != COMMENT_TYPE || sincro::comment_author(&o).is_some_and(|c| c != state.utente)) {
            continue;
        }
        let (g, c) = old.map_or((0, Some(doc.condivisione)), |o| (o.g, o.c));
        let Some(okey) = recipient_object_key(space, &doc, sk, id, g, c) else {
            tracing::warn!(%space, %id, "manca la chiave dell'oggetto: non si manda");
            continue;
        };
        let bytes = sealer.seal_object_key(space, &okey, &o, g, c);
        fp.g = g;
        fp.c = c;
        todo.push((key.clone(), old.map_or(0, |o| o.rev), Some(bytes), Some(fp)));
    }
    // Eliminati qui (non le radici: quelle le toglie solo chi le ha condivise).
    for (key, e) in &state.voci {
        let Some(id) = sincro::object_id(key) else { continue };
        let mine = doc.ruoli.get(&id).is_none_or(|r| r == "editor");
        if !files.contains_key(key) && !core.object_path_for_sync(space, id).exists() && !doc.radici.contains(&id) && editor && mine {
            todo.push((key.clone(), e.rev, None, None));
        }
    }
    if todo.is_empty() {
        return Ok((0, false));
    }
    let items: Vec<(String, u64, Option<Vec<u8>>)> = todo.iter().map(|(k, b, d, _)| (k.clone(), *b, d.clone())).collect();
    let results = send(st, remote, space, &items).await?;
    let (mut sent, mut again) = (0, false);
    let me = state.utente;
    for (key, _, data, fp) in todo {
        match results.get(&key) {
            Some(Ok(rev)) => {
                sent += 1;
                match (data, fp) {
                    (Some(d), Some(fp)) => {
                        if key.starts_with("objects/") {
                            sincro::write_atomic(&base_path(&core, space, &key), &d)?;
                        }
                        state.voci.insert(key, Entry { rev: *rev, firmato: crate::firme::my_key(st).map(|_| me), ..fp });
                    }
                    _ => {
                        state.voci.remove(&key);
                        let _ = std::fs::remove_file(base_path(&core, space, &key));
                    }
                }
            }
            Some(Err(m)) if m == "conflitto" => again = true,
            Some(Err(m)) => {
                tracing::warn!(%space, chiave = %key, "il server rifiuta il file: {m}");
                state.errore = Some(format!("{key}: {m}"));
            }
            None => {}
        }
    }
    Ok((sent, again))
}

/// Downloads here the documents shared with us in a space: the space is created (encrypted
/// here, with a key of this computer, if the owner keeps it encrypted or exporting is not
/// allowed) and the first round brings the
/// documents.
pub(crate) async fn download_docs(st: &AppState, space: Uuid, owner: Uuid, esporta: bool) -> Result<(), ApiError> {
    let core = st.core();
    let (link, remote) = remote_of(st).await?;
    if core.space_meta_for_sync(space).is_ok() {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-spazio-c-gia-questo-computer")));
    }
    let me = link.utente.id;
    let key = share_file_key(me);
    let g = sincro::download(&remote, space, &[key.as_str()])
        .await?
        .remove(&key)
        .ok_or_else(|| ApiError::new(StatusCode::CONFLICT, "not_ready", cs_i18n::tr!("web-spazio-sul-server-non-ha")))?;
    let f: ShareFile = serde_json::from_slice(&g.bytes).map_err(|_| internal(cs_i18n::tr!("web-documenti-condivisione-non-valida")))?;
    // Senza il permesso di esportare la copia qui sta cifrata (con una chiave di qui).
    let modo = if f.modo == "cifrato" || !esporta { "cifrato" } else { "chiaro" };
    let mut state = SpaceState {
        server: link.server.clone(),
        utente: me,
        modo: modo.into(),
        ruolo: f.ruolo.clone(),
        esporta,
        documenti: Some(DocState { condivisione: f.condivisione, proprietario: owner, ..Default::default() }),
        ..Default::default()
    };
    sincro::ensure_signers(st, &remote, &state, [&g]).await;
    if !trusted_share(st, space, &mut state, owner, &key, &g, &f) {
        return Err(ApiError::new(StatusCode::CONFLICT, "unsigned_space", cs_i18n::tr!("web-documenti-condivisione-non-firmata-scarica")));
    }
    let uk = sincro::user_keys(st).ok_or_else(sincro::keyring_locked)?;
    let sk = ShareKey::open_shared(&uk, &f.chiave, space, f.condivisione, me).map_err(|_| {
        ApiError::new(StatusCode::CONFLICT, "other_keyring", cs_i18n::tr!("web-spazio-stato-cifrato-altro-portachiavi"))
    })?;
    let name = f.nome.as_ref().and_then(|e| e.open_string(sk.key(), &name_aad(space)).ok()).map(|s| s.to_string()).unwrap_or_default();
    let name = if name.trim().is_empty() { cs_i18n::tr!("web-documenti-condivisi-nome") } else { name };
    if modo == "cifrato" {
        let (mk, kid) = st.crypto.master().ok_or_else(sincro::keyring_locked)?;
        let (slots, local) = cs_crypto::SpaceSlots::create(space, &mk, kid);
        core.create_synced_space(&Actor::local(), space, &name, Some((slots, local)))?;
    } else {
        core.create_synced_space(&Actor::local(), space, &name, None)?;
    }
    receive_share(st, space, &mut state, &sk, &f)?;
    if let Some(d) = state.documenti.as_mut() {
        d.rilista = false;
    }
    sincro::write_atomic(&base_path(&core, space, &key), &g.bytes)?;
    state.voci.insert(key, Entry { rev: g.rev, hash: registro::impronta(&g.bytes), ..Default::default() });
    save_state(&core, space, &state)?;
    tracing::info!(%space, modo, "documenti condivisi scaricati dal server");
    Ok(())
}

/// The name of a space of which we hold documents, read from its share file (and verified):
/// `None` when the file is missing, not signed by the owner or does not open with our keys.
pub(crate) async fn remote_name(st: &AppState, remote: &Remote, space: Uuid, me: Uuid, owner: Uuid) -> Option<String> {
    let key = share_file_key(me);
    let g = sincro::download(remote, space, &[key.as_str()]).await.ok()?.remove(&key)?;
    let f: ShareFile = serde_json::from_slice(&g.bytes).ok()?;
    let mut state = SpaceState {
        server: st.link.link()?.server,
        utente: me,
        documenti: Some(DocState { proprietario: owner, ..Default::default() }),
        ..Default::default()
    };
    sincro::ensure_signers(st, remote, &state, [&g]).await;
    if !trusted_share(st, space, &mut state, owner, &key, &g, &f) {
        return None;
    }
    let uk = sincro::user_keys(st)?;
    let sk = ShareKey::open_shared(&uk, &f.chiave, space, f.condivisione, me).ok()?;
    f.nome.as_ref().and_then(|e| e.open_string(sk.key(), &name_aad(space)).ok()).map(|s| s.to_string())
}

// --- API ---------------------------------------------------------------------------------------

/// The HTTP routes for managing shared documents (people, roles, requests, handovers). All are
/// under `/api/sincro/…` and take the space id and the relevant ids in their path.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/sincro/spazi/{id}/oggetti/{obj}/persone", get(list).post(share))
        .route("/api/sincro/spazi/{id}/oggetti/{obj}/condiviso", get(shared_with))
        .route("/api/sincro/spazi/{id}/oggetti/{obj}/persone/{utente}", delete(unshare).put(set_doc_role))
        .route("/api/sincro/spazi/{id}/condivisioni/{utente}", axum::routing::put(set_role).delete(remove_person))
        .route("/api/sincro/spazi/{id}/richieste/{richiesta}", delete(withdraw))
        .route("/api/sincro/spazi/{id}/oggetti/{obj}/cessione", axum::routing::put(cessione::offer).delete(cessione::cancel))
        .route("/api/sincro/spazi/{id}/oggetti/{obj}/cessione/accetta", axum::routing::post(cessione::accept))
}

/// The shared root that gives `obj` (itself or an ancestor) to a person in a share file, with
/// its role: among the covering roots, the one with the highest role wins; on a tie, `obj`
/// itself. `None` when no root covers `obj`.
fn covering(core: &Core, space: Uuid, f: &ShareFile, obj: Uuid) -> Option<(Uuid, String)> {
    let mut best: Option<(Uuid, String)> = None;
    for r in &f.radici {
        if *r != obj && !subtree(core, space, &[*r]).0.contains(&obj) {
            continue;
        }
        let role = f.root_role(*r).to_owned();
        let better = match &best {
            None => true,
            Some((b, br)) => rank(&role) > rank(br) || (rank(&role) == rank(br) && *r == obj && *b != obj),
        };
        if better {
            best = Some((*r, role));
        }
    }
    best
}

/// Who has this document (from here or from a higher root), with the state of their key, and
/// the hand-over in progress: for the owner's side of the sharing dialog. For received documents it delegates to the
/// recipient view.
async fn list(State(st): State<AppState>, AxPath((space, obj)): AxPath<(Uuid, Uuid)>) -> Result<Json<Value>, ApiError> {
    let (link, remote) = remote_of(&st).await?;
    let core = st.core();
    let state = sincro::linked_state(&core, space, &link);
    if let Some(s) = state.as_ref().filter(|s| s.documenti.is_some()) {
        return Ok(Json(richieste::recipient_view(&st, space, obj, s).await?));
    }
    let synced = state.as_ref().is_some_and(|s| s.documenti.is_none());
    let mut persone = Vec::new();
    if let Some(state) = state.as_ref().filter(|_| synced) {
        for (u, f) in &state.condivisioni {
            let Some((root, ruolo)) = covering(&core, space, f, obj) else { continue };
            let nome = crate::persone::nome(&st, *u).unwrap_or_default();
            let username = cond::known(&st, &link.server, *u).map(|k| k.username).filter(|n| !n.is_empty()).unwrap_or_else(|| nome.clone());
            let key = cond::public_key_of(&remote, *u).await?;
            let (verifica, impronta, nuova) = match (cond::known(&st, &link.server, *u), key) {
                (Some(k), Some(sk)) if k.chiave != sk => ("cambiata", Some(k.chiave.fingerprint()), Some(sk.fingerprint())),
                (Some(k), _) => ("ok", Some(k.chiave.fingerprint()), None),
                (None, Some(sk)) => ("nuova", Some(sk.fingerprint()), None),
                (None, None) => ("senza_chiave", None, None),
            };
            let from = (root != obj).then(|| core.read_object_for_sync(space, root).map(|o| o.title()).unwrap_or_default());
            persone.push(json!({
                "utente": u, "username": username, "nome": nome, "ruolo": ruolo, "da_qui": root == obj, "da": from,
                // Il ruolo dato proprio a questo documento, se ce n'è uno (anche più basso).
                "ruolo_qui": f.radici.contains(&obj).then(|| f.root_role(obj).to_owned()),
                "esporta": f.permessi.esporta, "condivide": f.permessi.condivide,
                "verifica": verifica, "impronta": impronta, "impronta_nuova": nuova,
            }));
        }
    }
    // Una cessione di questo documento in corso (29 novembre 2026).
    let cessione = if synced {
        sincro::server_roles(&st, &remote)
            .await
            .ok()
            .and_then(|r| r.get(&space).cloned())
            .and_then(|i| i["cessioni_documenti"].as_array().and_then(|l| l.iter().find(|c| c["oggetto"] == json!(obj)).cloned()))
            .unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    Ok(Json(json!({ "sincronizzato": synced, "persone": persone, "cessione": cessione })))
}

/// "Shared with", in the details column: who has this document, from here or from a higher one
/// (from the local share files), and who sees the whole space (from the server; offline, only
/// the first ones, with `offline`). For received documents: who shared them and with which
/// role we hold them.
async fn shared_with(State(st): State<AppState>, AxPath((space, obj)): AxPath<(Uuid, Uuid)>) -> Result<Json<Value>, ApiError> {
    let core = st.core();
    let Some(state) = sincro::load_state(&core, space) else { return Ok(Json(json!({ "persone": [] }))) };
    let name = |u: Uuid| crate::persone::nome(&st, u).unwrap_or_default();
    if let Some(doc) = &state.documenti {
        return Ok(Json(json!({
            "ricevuto": true,
            "persone": [
                { "utente": doc.proprietario, "nome": name(doc.proprietario), "ruolo": "proprietario", "ambito": "spazio" },
                { "utente": state.utente, "io": true, "ruolo": match core.role_on(&Actor::local(), space, obj) {
                    Some(cs_core::Role::Reader) => "lettore",
                    Some(cs_core::Role::Commenter) => "commentatore",
                    _ => "editor",
                }, "ambito": "documento" },
            ],
        })));
    }
    let mut persone = Vec::new();
    for (u, f) in &state.condivisioni {
        let Some((root, ruolo)) = covering(&core, space, f, obj) else { continue };
        let da = (root != obj).then(|| core.read_object_for_sync(space, root).map(|o| o.title()).unwrap_or_default());
        persone.push(json!({ "utente": u, "nome": name(*u), "ruolo": ruolo, "ambito": "documento", "da": da }));
    }
    let mut offline = false;
    let mut whole = Vec::new();
    match remote_of(&st).await {
        Ok((link, remote)) => match tokio::time::timeout(std::time::Duration::from_secs(5), cond::members(&remote, space)).await {
            Ok(Ok(members)) => {
                for (u, ruolo, username) in members {
                    let me = u == link.utente.id;
                    let nome = if me { String::new() } else { crate::persone::nome(&st, u).filter(|n| !n.is_empty()).unwrap_or(username) };
                    whole.push(json!({ "utente": u, "nome": nome, "io": me, "ruolo": ruolo, "ambito": "spazio" }));
                }
            }
            _ => offline = true,
        },
        Err(_) => offline = true,
    }
    whole.extend(persone);
    Ok(Json(json!({ "persone": whole, "offline": offline })))
}

/// The body of a sharing request: the person, the role and the optional
/// extra permissions. For received documents the same fields become a request to the
/// owner.
#[derive(Deserialize)]
pub(crate) struct ShareBody {
    /// The username (or mail) on the server of the person to share with.
    pub nome: String,
    /// The role to give (`editor`, `commentatore` or `lettore`).
    pub ruolo: String,
    /// May export, copy and duplicate (absent: as before; for a new person, no).
    #[serde(default)]
    pub esporta: Option<bool>,
    /// May share onward (absent: as before; for a new person, no).
    #[serde(default)]
    pub condivide: Option<bool>,
}

impl ShareBody {
    /// Applies the requested optional permissions onto `p`, keeping the others as they were.
    fn apply(&self, p: &mut Permessi) {
        if let Some(e) = self.esporta {
            p.esporta = e;
        }
        if let Some(c) = self.condivide {
            p.condivide = c;
        }
    }
}

/// Whether documents received in this space may be shared onward, from the share file as it
/// is here.
pub(crate) fn received_can_share(st: &AppState, space: Uuid) -> bool {
    let core = st.core();
    let Some(state) = sincro::load_state(&core, space).filter(|s| s.documenti.is_some()) else { return false };
    std::fs::read(base_path(&core, space, &share_file_key(state.utente)))
        .ok()
        .and_then(|b| serde_json::from_slice::<ShareFile>(&b).ok())
        .is_some_and(|f| f.permessi.condivide)
}

/// Withdraws a share request still waiting on the owner's side (received documents).
async fn withdraw(State(st): State<AppState>, AxPath((space, id)): AxPath<(Uuid, Uuid)>) -> Result<StatusCode, ApiError> {
    richieste::withdraw(&st, space, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Shares the document `obj` (with its descendants) with a person; the actual work happens in
/// [`share_inner`].
async fn share(State(st): State<AppState>, AxPath((space, obj)): AxPath<(Uuid, Uuid)>, Json(b): Json<ShareBody>) -> Result<Json<Value>, ApiError> {
    share_inner(&st, space, obj, b).await
}

/// Implements sharing a document: for received documents a request goes to the owner; otherwise
/// the share file and the branch keys are rewritten and the sync round sends the objects.
pub(crate) async fn share_inner(st: &AppState, space: Uuid, obj: Uuid, b: ShareBody) -> Result<Json<Value>, ApiError> {
    let st = st.clone();
    if !RUOLI.contains(&b.ruolo.as_str()) {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-ruolo-sconosciuto", v0 = b.ruolo)));
    }
    if b.nome.trim().is_empty() {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-scrivi-nome-utente-persona")));
    }
    // Documenti ricevuti: si chiede al proprietario.
    if sincro::load_state(&st.core(), space).is_some_and(|s| s.documenti.is_some()) {
        return richieste::ask(&st, space, obj, &b).await;
    }
    // Lo stato dello spazio si cambia fuori da un giro (che lo riscriverebbe com'era).
    let guard = st.sincro.running.lock().await;
    let (link, remote, mut state) = cond::owned(&st, space).await?;
    let core = st.core();
    core.read_object_for_sync(space, obj).map_err(|_| ApiError::bad_request(cs_i18n::tr!("web-documenti-oggetto-sconosciuto")))?;
    let p = cond::find_person(&remote, &b.nome).await?;
    if p.id == link.utente.id {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-documenti-non-con-te")));
    }
    // Chi vede già tutto lo spazio non ha bisogno dei documenti.
    if cond::members(&remote, space).await?.iter().any(|(u, ..)| *u == p.id) {
        return Err(ApiError::new(StatusCode::CONFLICT, "already_member", cs_i18n::tr!("web-documenti-vede-gia-spazio", username = p.username)));
    }
    let key = p.chiave.clone().ok_or_else(|| {
        ApiError::new(StatusCode::CONFLICT, "no_public_key", cs_i18n::tr!("web-non-ha-ancora-collegato-app", v0 = p.username))
    })?;
    let trust = cond::check_key(&st, &link.server, p.id, &p.username, &p.nome, &key)?;
    if let Trust::Changed(old) = &trust {
        return Err(cond::key_changed(&p.username, old, &key));
    }
    let dek = cond::dek(&st, space, &state)?;
    match state.condivisioni.get_mut(&p.id) {
        Some(f) => {
            f.set_root_role(obj, &b.ruolo);
            b.apply(&mut f.permessi);
        }
        None => {
            let share = Uuid::now_v7();
            let sk = dek.share_key(space, share);
            let chiave = sk.seal_for(&key, space, share, p.id).map_err(internal)?;
            state.condivisioni.insert(
                p.id,
                ShareFile {
                    formato: 1,
                    condivisione: share,
                    utente: p.id,
                    ruolo: b.ruolo.clone(),
                    modo: state.modo.clone(),
                    radici: vec![obj],
                    ruoli: BTreeMap::from([(obj, b.ruolo.clone())]),
                    chiave,
                    nome: None,
                    oggetti: BTreeMap::new(),
                    immagini: BTreeMap::new(),
                    permessi: { let mut p = Permessi::default(); b.apply(&mut p); p },
                    esiti: None,
                    versione: 0,
                },
            );
        }
    }
    // Il file di condivisione, con le chiavi del ramo; poi il giro manda gli oggetti.
    let (_, failed) = update_shares_detail(&st, &remote, space, &mut state, &dek, &[p.id]).await?;
    if let Some(why) = failed.get(&p.id) {
        // Non si ricorda una condivisione che il server non ha.
        return Err(ApiError::new(StatusCode::BAD_GATEWAY, "share_not_written", format!("{} ({why})", cs_i18n::tr!("web-documenti-non-scritto"))));
    }
    sincro::save_state_pub(&core, space, &state)?;
    drop(guard);
    sincro::sync_all(&st).await?;
    tracing::info!(%space, %obj, persona = %p.username, ruolo = %b.ruolo, "documento condiviso");
    Ok(Json(json!({
        "utente": p.id, "username": p.username, "nome": p.nome, "ruolo": b.ruolo,
        "impronta": key.fingerprint(), "prima_volta": trust == Trust::New,
    })))
}

/// The body of a role change on a shared document (or a whole space): the optional new role
/// and the optional extra permissions. Absent fields are left as they are.
#[derive(Deserialize)]
struct RoleBody {
    /// The new role; absent: the role stays as it is (only the permissions change).
    #[serde(default)]
    ruolo: Option<String>,
    /// May export, copy and duplicate.
    #[serde(default)]
    esporta: Option<bool>,
    /// May share onward.
    #[serde(default)]
    condivide: Option<bool>,
}

impl RoleBody {
    /// Validates the requested role, if present; returns a bad-request error otherwise.
    fn check(&self) -> Result<(), ApiError> {
        match &self.ruolo {
            Some(r) if !RUOLI.contains(&r.as_str()) => Err(ApiError::bad_request(cs_i18n::tr!("web-ruolo-sconosciuto", v0 = r))),
            _ => Ok(()),
        }
    }

    /// Applies the requested optional permissions onto `p`, keeping the others as they were.
    fn apply(&self, p: &mut Permessi) {
        if let Some(e) = self.esporta {
            p.esporta = e;
        }
        if let Some(c) = self.condivide {
            p.condivide = c;
        }
    }
}

/// Changes the role (or the extra permissions) of a person on every document shared with them
/// in the space, rewriting the share file on the server.
async fn set_role(State(st): State<AppState>, AxPath((space, user)): AxPath<(Uuid, Uuid)>, Json(b): Json<RoleBody>) -> Result<StatusCode, ApiError> {
    b.check()?;
    let _guard = st.sincro.running.lock().await;
    let (_, remote, mut state) = cond::owned(&st, space).await?;
    let dek = cond::dek(&st, space, &state)?;
    let f = state.condivisioni.get_mut(&user).ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-documenti-persona-senza")))?;
    // Lo stesso ruolo per tutti i documenti di questo spazio condivisi con la persona.
    if let Some(r) = &b.ruolo {
        f.ruoli.clear();
        f.ruolo = r.clone();
    }
    b.apply(&mut f.permessi);
    write_or_fail(&st, &remote, space, &mut state, &dek, user).await?;
    sincro::save_state_pub(&st.core(), space, &state)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Changes the role of a person on one document shared with them (which must be a root): the
/// other documents of the same space keep theirs. The extra permissions, instead, are of the
/// person: they apply to everything shared with them in the space.
async fn set_doc_role(State(st): State<AppState>, AxPath((space, obj, user)): AxPath<(Uuid, Uuid, Uuid)>, Json(b): Json<RoleBody>) -> Result<StatusCode, ApiError> {
    b.check()?;
    let _guard = st.sincro.running.lock().await;
    let (_, remote, mut state) = cond::owned(&st, space).await?;
    let dek = cond::dek(&st, space, &state)?;
    let f = state.condivisioni.get_mut(&user).ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-documenti-persona-senza")))?;
    if let Some(r) = &b.ruolo {
        if !f.radici.contains(&obj) {
            return Err(ApiError::bad_request(cs_i18n::tr!("web-documenti-non-da-qui")));
        }
        f.set_root_role(obj, r);
    }
    b.apply(&mut f.permessi);
    write_or_fail(&st, &remote, space, &mut state, &dek, user).await?;
    sincro::save_state_pub(&st.core(), space, &state)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Takes a shared document (a root) away from a person: the objects they could open get a new
/// key generation and, if no root remains, the whole sharing is removed ([`remove`]).
async fn unshare(State(st): State<AppState>, AxPath((space, obj, user)): AxPath<(Uuid, Uuid, Uuid)>) -> Result<Json<Value>, ApiError> {
    let guard = st.sincro.running.lock().await;
    let (_, remote, mut state) = cond::owned(&st, space).await?;
    let core = st.core();
    let dek = cond::dek(&st, space, &state)?;
    let f = state.condivisioni.get(&user).cloned().ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-documenti-persona-senza")))?;
    if !f.radici.contains(&obj) {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-documenti-non-da-qui")));
    }
    let before: BTreeSet<Uuid> = f.oggetti.keys().copied().collect();
    let rest: Vec<Uuid> = f.radici.iter().copied().filter(|r| *r != obj).collect();
    if rest.is_empty() {
        return remove(&st, &remote, space, state, user, guard).await;
    }
    let still = subtree(&core, space, &rest).0;
    new_generation(&mut state, before.into_iter().filter(|id| !still.contains(id)), f.condivisione);
    if let Some(f) = state.condivisioni.get_mut(&user) {
        f.remove_root(obj);
    }
    write_or_fail(&st, &remote, space, &mut state, &dek, user).await?;
    sincro::save_state_pub(&core, space, &state)?;
    drop(guard);
    sincro::sync_all(&st).await?;
    Ok(Json(json!({ "tolto": true })))
}

/// Takes all the documents away from a person (the owner), or the person leaves of their own
/// accord (deleting their share file while keeping the local copy).
async fn remove_person(State(st): State<AppState>, AxPath((space, user)): AxPath<(Uuid, Uuid)>) -> Result<Json<Value>, ApiError> {
    let (link, remote) = remote_of(&st).await?;
    if user == link.utente.id {
        // Si esce: il proprio file di condivisione si elimina. La copia qui resta.
        let key = share_file_key(user);
        // La versione attuale del file sul server (il proprietario può averlo appena riscritto).
        let (listed, _) = list_changes(&remote, space, 0).await?;
        let base = listed.get(&key).and_then(|v| v["rev"].as_u64()).unwrap_or(0);
        let r = send(&st, &remote, space, &[(key.clone(), base, None)]).await?;
        if let Some(Err(m)) = r.get(&key) {
            return Err(ApiError::bad_request(m.clone()));
        }
        // Si è usciti da sé: niente avviso, e la copia qui resta.
        {
            let _guard = st.sincro.running.lock().await;
            sincro::gone_as(&st, space, false);
        }
        sincro::sync_all(&st).await?;
        return Ok(Json(json!({ "uscito": true })));
    }
    let guard = st.sincro.running.lock().await;
    let (_, remote, state) = cond::owned(&st, space).await?;
    remove(&st, &remote, space, state, user, guard).await
}

/// Takes all the documents of a space away from a person (the owner): the share file is
/// deleted on the server (which gives them nothing more) and the objects they could open get a
/// new key.
///
/// Used by the documents' "Remove" and, for whole spaces, by sharing the whole space with them
/// (documents are no longer needed) and by removing them from the space (since 30 Nov 2026:
/// before, the documents and the new share key remained). Does nothing if they have none.
pub(crate) async fn drop_share(st: &AppState, remote: &Remote, space: Uuid, state: &mut SpaceState, user: Uuid) -> Result<(), ApiError> {
    let Some(f) = state.condivisioni.get(&user).cloned() else { return Ok(()) };
    // Prima il server (non vede più niente), poi le chiavi nuove.
    let key = share_file_key(user);
    let base = state.voci.get(&key).map_or(0, |e| e.rev);
    let r = send_owned(st, remote, space, vec![(key.clone(), base, None)]).await?;
    match r.get(&key) {
        Some(Ok(rev)) => {
            state.da_registrare.insert(key.clone(), registro::Voce { rev: *rev, impronta: String::new(), da: crate::firme::my_key(st).map(|_| state.utente) });
        }
        Some(Err(m)) => return Err(ApiError::bad_request(m.clone())),
        // Senza un esito non si sa se la persona vede ancora i documenti: non si dice «tolto».
        None => return Err(ApiError::new(StatusCode::BAD_GATEWAY, "share_not_written", cs_i18n::tr!("web-documenti-non-scritto"))),
    }
    state.voci.remove(&key);
    state.condivisioni.remove(&user);
    new_generation(state, f.oggetti.keys().copied(), f.condivisione);
    Ok(())
}

/// Rewrites the share file of a person; if the server refuses it, a bad-gateway error says
/// so instead of silently keeping an outdated share.
async fn write_or_fail(st: &AppState, remote: &Remote, space: Uuid, state: &mut SpaceState, dek: &SpaceKey, user: Uuid) -> Result<(), ApiError> {
    let (_, failed) = update_shares_detail(st, remote, space, state, dek, &[user]).await?;
    match failed.get(&user) {
        Some(why) => Err(ApiError::new(StatusCode::BAD_GATEWAY, "share_not_written", format!("{} ({why})", cs_i18n::tr!("web-documenti-non-scritto")))),
        None => Ok(()),
    }
}

/// Removes all the documents shared with a person: deletes the share file on the
/// server, issues new keys for the objects they could open and then runs a sync round.
async fn remove(
    st: &AppState,
    remote: &Remote,
    space: Uuid,
    mut state: SpaceState,
    user: Uuid,
    guard: tokio::sync::MutexGuard<'_, ()>,
) -> Result<Json<Value>, ApiError> {
    let core = st.core();
    if !state.condivisioni.contains_key(&user) {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-documenti-persona-senza")));
    }
    drop_share(st, remote, space, &mut state, user).await?;
    sincro::save_state_pub(&core, space, &state)?;
    drop(guard);
    sincro::sync_all(st).await?;
    tracing::info!(%space, persona = %user, "documenti non più condivisi, chiavi nuove");
    Ok(Json(json!({ "tolto": true })))
}
