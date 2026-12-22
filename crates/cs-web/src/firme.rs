//! Firme: chi ha scritto cosa (§6.12.1 del piano, `docs/sincronizzazione.md`, «Firme»).
//!
//! Ogni versione che l'app manda al server (oggetti, immagini, `space.json`, cronologia,
//! registro) porta la firma di chi la manda, con la sua chiave di firma ibrida
//! (ML-DSA-65 + Ed25519, `cs_crypto::SigningKey`). La chiave si ricava dal portachiavi, e si
//! conserva (come la chiave del collegamento) per firmare anche con il portachiavi chiuso.
//!
//! Chi riceve controlla la firma con la chiave pubblica di quella persona, vista la prima
//! volta sul server e poi ricordata (`firme.json` nella cartella di configurazione, come le
//! chiavi X-Wing in `persone.json`): il server non può fingersi qualcuno. Una chiave diversa
//! da quella ricordata (portachiavi rifatto, o un server che bara) non vale finché chi usa
//! l'app non la accetta; intanto ciò che è firmato con lei risulta «non verificato».
//!
//! Il messaggio firmato: contesto `versione`, dati `id dello spazio (16 byte) ‖ chiave del
//! file ‖ 0 ‖ impronta` (BLAKE3 esadecimale dei byte sul server; vuota per un'eliminazione).

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use cs_crypto::{SigningKey, SigningPublicKey, SIGNING_ALG};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::collegamento::Remote;
use crate::AppState;

/// The signing context used for the signatures on file versions.
pub const CONTEXT: &str = "versione";
/// The file with the remembered signing keys, in the link's folder.
const FILE: &str = "firme.json";

/// Base64-encodes `v` with the standard alphabet into an ASCII string.
///
/// Infallible; used to store keys, signatures and fingerprints as JSON strings.
fn b64e(v: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(v)
}

/// Base64-decodes `s` (standard alphabet), or `None` if it is not valid base64.
fn b64d(s: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(s).ok()
}

/// Seconds since the Unix epoch, or `0` if the clock is before it (a skewed clock).
///
/// Used for the timestamps written into the book (`visto`).
fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// The signed data for a version of a space file.
///
/// Structure: the space id (16 bytes) ‖ the file key ‖ a `0` byte ‖ the imprint
/// (hexadecimal BLAKE3 of the server bytes; empty for a deletion). `key` is the file key
/// and `impronta` the imprint; the result is signed under the [`CONTEXT`] context.
pub fn version_message(space: Uuid, key: &str, impronta: &str) -> Vec<u8> {
    let mut m = Vec::with_capacity(16 + key.len() + 1 + impronta.len());
    m.extend_from_slice(space.as_bytes());
    m.extend_from_slice(key.as_bytes());
    m.push(0);
    m.extend_from_slice(impronta.as_bytes());
    m
}

/// The cached signing material: the 64-byte seed (zeroized on drop) and the signing key
/// derived from it, shared through an `Arc`.
type Loaded = (Zeroizing<[u8; 64]>, Arc<SigningKey>);

/// The signing key in memory, and who has published it on the server in this session.
///
/// Held by `AppState::sincro.firme`. `key` is derived from the open keyring or from the
/// stored seed; `book` caches `firme.json` from disk. Every field is `Mutex`-guarded so the
/// state can be shared and updated by concurrent tasks (and while the link is closed).
#[derive(Default)]
pub struct State {
    /// The seed and the derived signing key, if there is one on this computer.
    key: Mutex<Option<Loaded>>,
    /// Who already published the signing key: `(server, fingerprint)`.
    published: Mutex<Option<(String, String)>>,
    /// The people whose key has already been asked to the server in this round.
    asked: Mutex<HashSet<Uuid>>,
    /// `firme.json` in memory (re-read after every write).
    book: Mutex<Option<Book>>,
}

/// Locks the given mutex, recovering the guard even if the lock is poisoned.
///
/// If a thread panicked while holding the lock, `into_inner` recovers the (possibly
/// inconsistent) value instead of panicking; the callers tolerate that. Never panics in
/// practice.
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The signing key of the person using the app.
///
/// With the keyring open, the seed is derived from the master key and stored in the link's
/// signing-seed store (kept, so the app keeps signing with the keyring closed); otherwise
/// the stored seed is used. `st` is the app state whose link and keyring are consulted.
/// The key is derived from the seed once and then cached in [`State::key`]. Returns `None`
/// only when the keyring was never opened on this computer, so no seed exists yet.
pub fn my_key(st: &AppState) -> Option<Arc<SigningKey>> {
    let fs = &st.sincro.firme;
    if let Some((mk, _)) = st.crypto.master() {
        let seed = SigningKey::seed_from_master(&mk);
        let mut cur = lock(&fs.key);
        if cur.as_ref().is_none_or(|(s, _)| **s != *seed) {
            let stored = st.link.load_signing_seed();
            if stored.as_deref() != Some(&*seed) {
                st.link.store_signing_seed(&seed);
            }
            *cur = Some((seed.clone(), Arc::new(SigningKey::from_seed(&seed))));
        }
        return cur.as_ref().map(|(_, k)| Arc::clone(k));
    }
    let mut cur = lock(&fs.key);
    if cur.is_none() {
        let seed = st.link.load_signing_seed()?;
        *cur = Some((seed.clone(), Arc::new(SigningKey::from_seed(&seed))));
    }
    cur.as_ref().map(|(_, k)| Arc::clone(k))
}

/// The app is disconnected: the kept signing key is already gone (`LinkState::forget`); this
/// drops the one held in memory and the published marker. On disk nothing changes.
pub fn forget(st: &AppState) {
    *lock(&st.sincro.firme.key) = None;
    *lock(&st.sincro.firme.published) = None;
}

/// Signs a version under the [`CONTEXT`] context.
///
/// `key` is the signer (from [`my_key`]), `space` the space id, `file` the file key and
/// `impronta` the imprint. Returns the base64-encoded signature, or `None` without a key.
pub fn sign_version(key: Option<&SigningKey>, space: Uuid, file: &str, impronta: &str) -> Option<String> {
    key.map(|k| b64e(&k.sign(CONTEXT, &version_message(space, file, impronta))))
}

/// Publishes the signing public key on the server, unless it was already done in this
/// session for that server.
///
/// Looks the local key up with [`my_key`] and sends `PUT /api/sync/chiave-firma` with the
/// algorithm ([`SIGNING_ALG`]) and the base64-encoded public key. On success the
/// `(server, fingerprint)` pair is remembered, so the next rounds of the same session skip
/// the call. Failures are only logged (a server that does not know the signatures yet is
/// retried next round); a missing local key is silently ignored.
pub async fn publish(st: &AppState, remote: &Remote, server: &str) {
    let Some(k) = my_key(st) else { return };
    let public = k.public();
    let fp = public.fingerprint();
    if lock(&st.sincro.firme.published).as_ref().is_some_and(|(s, f)| s == server && *f == fp) {
        return;
    }
    let body = json!({ "alg": SIGNING_ALG, "chiave": b64e(public.bytes()) });
    match remote.json(remote.req(reqwest::Method::PUT, "/api/sync/chiave-firma").json(&body)).await {
        Ok((s, _)) if s.is_success() => *lock(&st.sincro.firme.published) = Some((server.to_owned(), fp)),
        Ok((s, v)) => tracing::warn!("chiave di firma non pubblicata: {}", remote.failed(s, &v).message),
        // Il server non risponde (non ha ancora le firme, o è spento): si riprova al giro dopo.
        Err(_) => {}
    }
}

// --- le chiavi delle persone (verifica al primo uso) ----------------------------------------

/// The signing key of a person as it was first seen.
///
/// One entry of the book (`firme.json`), keyed by user. The first key comes from the server
/// (trust on first use): until the user confirms its fingerprint, a hostile server could
/// have supplied its own and signed as that person with it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Nota {
    /// The remembered key (base64).
    pub chiave: String,
    /// When the key was first seen, as [`now`] seconds.
    pub visto: u64,
    /// A different key the server gives now: it does not count until it is accepted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nuova: Option<String>,
    /// The user compared the fingerprint with the person and confirmed it (security review,
    /// 30 November 2026, B8). The first key comes from the server: confirmed only after the
    /// user approves it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confermata: bool,
}

/// The fingerprint of a base64 signing key, if it is valid.
///
/// Decodes `k` and parses it as a [`SigningPublicKey`]; `None` if either step fails.
fn fingerprint_of(k: &str) -> Option<String> {
    b64d(k).and_then(|b| SigningPublicKey::from_bytes(&b).ok()).map(|k| k.fingerprint())
}

/// The remembered signing key of a person: fingerprint and whether it is confirmed (after
/// [`ensure_keys`]).
///
/// Looks the person `user` up in the book for `server`. `me` is the current user: one's own
/// key always counts as confirmed. Returns `None` if the person has no valid remembered key.
pub fn signing_of(st: &AppState, server: &str, me: Uuid, user: Uuid) -> Option<(String, bool)> {
    let book = load(st);
    let n = book.get(server)?.get(&user)?;
    Some((fingerprint_of(&n.chiave)?, n.confermata || user == me))
}

/// «I compared the fingerprint»: a person's remembered key is confirmed, if its fingerprint
/// is the one that was seen (if it changed in the meantime, no).
///
/// `impronta` must match the fingerprint of the remembered key; the book is then saved.
/// Returns `false` (and changes nothing) when there is no entry or the fingerprint differs.
pub fn confirm(st: &AppState, server: &str, user: Uuid, impronta: &str) -> bool {
    let mut book = load(st);
    let Some(n) = book.get_mut(server).and_then(|p| p.get_mut(&user)) else { return false };
    if fingerprint_of(&n.chiave).as_deref() != Some(impronta) {
        return false;
    }
    n.confermata = true;
    save(st, &book);
    true
}

/// The remembered signing keys, indexed by server and then by person.
type Book = BTreeMap<String, BTreeMap<Uuid, Nota>>;

/// The path of `firme.json` in the link's folder.
fn path(st: &AppState) -> PathBuf {
    st.link.dir().join(FILE)
}

/// The book in memory, read from disk once if not loaded yet.
///
/// A `None` cache slot is filled from `firme.json` (a missing file gives an empty book, an
/// unreadable one its backup copy: [`crate::libro::leggi`]). Returns a clone, so the callers can mutate it and save it
/// back with [`save`].
fn load(st: &AppState) -> Book {
    lock(&st.sincro.firme.book)
        .get_or_insert_with(|| crate::libro::leggi(&path(st)))
        .clone()
}

/// Writes the book to `firme.json` through a temporary file and a rename; on failure only
/// a warning is logged.
///
/// Replaces the in-memory cache with `book` and writes a temporary file next to the target
/// before renaming it, so a crash never leaves a half-written book. Failures (for instance
/// a read-only folder) are logged and swallowed.
fn save(st: &AppState, book: &Book) {
    *lock(&st.sincro.firme.book) = Some(book.clone());
    if let Err(e) = crate::libro::scrivi(&path(st), book) {
        tracing::warn!("{FILE}: chiavi di firma non salvate: {e}");
    }
}

/// A new synchronization round: the keys are requested from the server again.
///
/// Clears the `asked` set, so the next [`ensure_keys`] call re-fetches the keys.
pub fn new_round(st: &AppState) {
    lock(&st.sincro.firme.asked).clear();
}

/// Makes sure the signing keys of these people are known: one's own (from the keyring), the
/// others from the server (remembered the first time; if they change, the new one waits).
///
/// Fetches each person's key from `GET /api/sync/chiavi/{u}/firma` (one's own only from
/// [`my_key`]: never from the server, which could answer with a key of its own and sign in our
/// name; with no keyring here, the one already in the book stays) and writes it into the book for `server`. A first-seen key is remembered as
/// `chiave`; a changed key is kept aside as `Nota::nuova` until the user accepts it; one's
/// own key always counts as remembered. People already asked in this round (`asked`) are
/// skipped, and a failed/absent fetch is silently skipped.
pub async fn ensure_keys(st: &AppState, remote: &Remote, server: &str, me: Uuid, people: impl IntoIterator<Item = Uuid>) {
    let todo: Vec<Uuid> = {
        let mut asked = lock(&st.sincro.firme.asked);
        people.into_iter().filter(|u| asked.insert(*u)).collect()
    };
    if todo.is_empty() {
        return;
    }
    let mut fetched: Vec<(Uuid, String)> = Vec::new();
    for u in &todo {
        if *u == me {
            if let Some(k) = my_key(st) {
                fetched.push((me, b64e(k.public().bytes())));
            }
            continue;
        }
        let Ok((s, v)) = remote.json(remote.req(reqwest::Method::GET, &format!("/api/sync/chiavi/{u}/firma"))).await else { continue };
        if !s.is_success() || v["alg"] != SIGNING_ALG {
            continue;
        }
        let Some(k) = v["chiave"].as_str().filter(|k| b64d(k).is_some_and(|b| SigningPublicKey::from_bytes(&b).is_ok())) else { continue };
        fetched.push((*u, k.to_owned()));
    }
    if fetched.is_empty() {
        return;
    }
    let mut book = load(st);
    let people = book.entry(server.to_owned()).or_default();
    let mut changed = false;
    for (u, k) in fetched {
        match people.get_mut(&u) {
            None => {
                people.insert(u, Nota { chiave: k, visto: now(), ..Default::default() });
                changed = true;
            }
            // La propria chiave vale sempre (il portachiavi è qui).
            Some(n) if u == me && n.chiave != k => {
                *n = Nota { chiave: k, visto: now(), ..Default::default() };
                changed = true;
            }
            Some(n) if n.chiave == k => {
                if n.nuova.take().is_some() {
                    changed = true;
                }
            }
            Some(n) => {
                if n.nuova.as_deref() != Some(k.as_str()) {
                    n.nuova = Some(k);
                    changed = true;
                }
            }
        }
    }
    if changed {
        save(st, &book);
    }
}

/// The outcome of checking the signature of an arrived version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdetto {
    /// Signed by this person, with the remembered key.
    Verificata(Uuid),
    /// The version carries no signature (`firma` was `None`).
    NonFirmata,
    /// Signed by them, but their key is unknown, or is a new key not yet accepted.
    NonVerificabile(Uuid),
    /// The signature does not hold: the file was changed, or they did not write it.
    Falsa(Uuid),
}

impl Verdetto {
    /// The signer, only for a verified signature.
    ///
    /// Returns the person's id for [`Verdetto::Verificata`], `None` otherwise.
    pub fn signer(&self) -> Option<Uuid> {
        match self {
            Verdetto::Verificata(u) => Some(*u),
            _ => None,
        }
    }
}

/// Checks the signature of a version.
///
/// `firma` is `(who the server says, the raw signature)`, `space` the space id, `key` the
/// file key and `impronta` the imprint. A missing `firma` gives [`Verdetto::NonFirmata`]; a
/// person without a remembered key gives `NonVerificabile`; a signature that only
/// matches the new, unaccepted key also gives `NonVerificabile`. Only a match against the
/// remembered key yields [`Verdetto::Verificata`]; anything else is [`Verdetto::Falsa`].
pub fn verify(st: &AppState, server: &str, firma: Option<&(Uuid, Vec<u8>)>, space: Uuid, key: &str, impronta: &str) -> Verdetto {
    let Some((who, sig)) = firma else { return Verdetto::NonFirmata };
    let msg = version_message(space, key, impronta);
    let book = load(st);
    let Some(n) = book.get(server).and_then(|p| p.get(who)) else { return Verdetto::NonVerificabile(*who) };
    let check = |k: &str| b64d(k).and_then(|b| SigningPublicKey::from_bytes(&b).ok()).is_some_and(|pk| pk.verify(CONTEXT, &msg, sig));
    if check(&n.chiave) {
        Verdetto::Verificata(*who)
    } else if n.nuova.as_deref().is_some_and(check) {
        Verdetto::NonVerificabile(*who)
    } else {
        Verdetto::Falsa(*who)
    }
}

/// The people with a new signing key to accept: (person, remembered fingerprint, new
/// fingerprint).
///
/// Only for `server`; each person whose `nuova` key is set is listed once. A key that does
/// not parse as a public key yields an empty fingerprint (`""`).
pub fn pending(st: &AppState, server: &str) -> Vec<(Uuid, String, String)> {
    let fp = |k: &str| b64d(k).and_then(|b| SigningPublicKey::from_bytes(&b).ok()).map(|k| k.fingerprint()).unwrap_or_default();
    load(st)
        .get(server)
        .into_iter()
        .flatten()
        .filter_map(|(u, n)| Some((*u, fp(&n.chiave), fp(n.nuova.as_deref()?))))
        .collect()
}

/// Accepts a person's new key (after comparing the fingerprint).
///
/// Promotes `Nota::nuova` to the remembered key and saves the book, marking it confirmed
/// (the dialog has the user compare the fingerprint before calling this). Returns `false`
/// (and changes nothing) when the person has no new key to accept.
pub fn accept(st: &AppState, server: &str, user: Uuid) -> bool {
    let mut book = load(st);
    let Some(n) = book.get_mut(server).and_then(|p| p.get_mut(&user)) else { return false };
    let Some(k) = n.nuova.take() else { return false };
    // Accettata dopo aver confrontato l'impronta (il dialogo lo chiede): confermata.
    *n = Nota { chiave: k, visto: now(), nuova: None, confermata: true };
    save(st, &book);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{routing::get, Json, Router};
    use serde_json::json;

    /// Without a keyring on this computer, one's own key is not taken from the server (which
    /// could give a key of its own, remembered as certain); other people's still are.
    #[tokio::test]
    async fn la_propria_chiave_non_arriva_dal_server() {
        let key = b64e(SigningKey::from_seed(&[7; 64]).public().bytes());
        let body = json!({ "alg": SIGNING_ALG, "chiave": key });
        let app = Router::new().route("/api/sync/chiavi/{u}/firma", get(move || async move { Json(body) }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let dir = tempfile::tempdir().unwrap();
        let auth = crate::AuthConfig { token: None, allowed_origins: Vec::new() };
        let st = AppState::with_workspace(None, Arc::new(auth), None, false)
            .with_link(crate::collegamento::LinkState::new(dir.path().to_owned(), false));
        let remote = Remote::new(&url, None).unwrap();
        let (me, other) = (Uuid::now_v7(), Uuid::now_v7());
        ensure_keys(&st, &remote, &url, me, [me, other]).await;
        let people = load(&st).remove(&url).unwrap_or_default();
        assert!(people.contains_key(&other));
        assert!(!people.contains_key(&me), "la propria chiave viene solo dal portachiavi");
    }
}
