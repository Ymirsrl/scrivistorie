//! Spazi cifrati su disco (fase 10.5; formato in `docs/cifratura.md`).
//!
//! La cifratura sta qui, sotto tutto il resto: `cs-core` e `cs-index` leggono e scrivono
//! oggetti in chiaro come sempre, e lo store cifra quando scrive e decifra quando legge, per
//! gli spazi cifrati **aperti** (di cui ha la chiave, vedi [`crate::Store::unlock_space`]).
//! Se lo spazio è bloccato le letture e le scritture rispondono [`crate::StoreError::Locked`].
//!
//! Ogni file cifrato porta con sé lo **spazio d'origine** (quello delle chiavi): un oggetto
//! spostato nel cestino resta cifrato con le chiavi del suo spazio, senza ricifrarlo; torna a
//! casa così com'è.
//!
//! ```text
//! objects/<id>.json   {"cifrato": {"spazio", "generazione"}, "format", "id",
//!                      "meta": {"campi", "relazioni", "figli"}, "body": [{"id", "n", "c"}, …]}
//! media/<nome>        "SCM1" · spazio d'origine (16 byte) · blob cifrato (SCB1 …)
//! history/<id>/       revisions.jsonl e blocks.jsonl: una busta per riga
//! space.json          nome e istruzioni dell'AI in buste ("cifratura": {…, "nome", "ai"})
//! ```
//!
//! Le buste di un oggetto si riusano finché la parte non cambia: ricifrare tutto a ogni
//! salvataggio cambierebbe ogni byte del file (nonce nuovi) e la sincronizzazione vedrebbe
//! conflitti dove non ce ne sono.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

use cs_crypto::{aad, Envelope, Key, ObjectKey, SpaceKey, SpaceKeys};
use cs_model::{Block, BlockHash, Object, REL_CHILDREN};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use uuid::Uuid;

/// The placeholder written on disk (in the trash) for the name of a locked encrypted space:
/// until the space is unlocked again, the space meta shows this constant instead of the real
/// name. UI code should show [`locked_name`] (the translated form) rather than this raw value.
pub const LOCKED_NAME: &str = "Spazio cifrato";

/// The name shown for a locked encrypted space, in the interface language.
///
/// Returns the translation of `store-locked-space` for the current thread's interface
/// language, i.e. the translated counterpart of the raw on-disk placeholder [`LOCKED_NAME`].
/// Trivial getter; never panics.
pub fn locked_name() -> String {
    cs_i18n::tr!("store-locked-space")
}

/// The name of a space to display in the interface: the placeholder of a locked space is
/// translated into the interface language.
///
/// Returns [`locked_name`] when `name` is the placeholder of a locked space (in any
/// language, detected via [`is_locked_name`]); otherwise `name` is returned unchanged.
pub fn display_space_name(name: &str) -> String {
    if is_locked_name(name) { locked_name() } else { name.to_owned() }
}

/// Whether this is the name of a locked space, in any interface language.
///
/// True for the on-disk placeholder [`LOCKED_NAME`] and for its translation into every known
/// interface language, so a locked space is recognized no matter the app's language. Used by
/// [`display_space_name`] to decide what a space's name should look like.
pub fn is_locked_name(name: &str) -> bool {
    name == LOCKED_NAME || cs_i18n::lingue().iter().any(|l| cs_i18n::tr_in(l.tag, "store-locked-space", None) == name)
}

/// The magic bytes (`SCM1`) prefixed to every sealed media file, so a sealed blob is
/// recognizable without opening it.
const MEDIA_MAGIC: &[u8; 4] = b"SCM1";

/// The keys of an open (unlocked) space: the data-encryption key and the sub-keys it derives.
///
/// Held behind an `Arc` in the [`Crypt`] maps so that the store and the sealer can take cheap
/// clones and seal or open with the space's key. Built by [`Crypt::unlock`] and discarded
/// (its key zeroed on drop) by [`Crypt::lock`].
pub(crate) struct Unlocked {
    /// The space's data-encryption key (DEK), kept to re-derive sub-keys on demand.
    pub dek: SpaceKey,
    /// The per-purpose sub-keys derived from `dek` (see [`SpaceKeys`]).
    pub keys: SpaceKeys,
}

/// How a space is configured (loaded from `space.json`): whether it is encrypted and whether
/// it is the account's trash space.
///
/// Stored per space in the [`Crypt`] state and consulted while reading and writing so the
/// store knows whether to seal files. It is `Copy`, so it is passed and stored by value.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Flags {
    /// The space is encrypted: everything written to it goes into envelopes.
    pub encrypted: bool,
    /// The space is the trash bucket of an account.
    pub trash: bool,
}

/// The envelopes of the last version of an object that was written or read, kept to reuse.
///
/// Re-encrypting every part on each save would change every byte of the file (fresh nonces)
/// and the synchronization would see conflicts where there are none. The cache is valid only
/// while the file's `origin`, `generation` and `share` stay the same; otherwise it is
/// replaced wholesale.
struct EnvCache {
    /// The origin space of the cached file (the space whose keys sealed it).
    origin: Uuid,
    /// The key generation of the cached file.
    generation: u32,
    /// The sharing whose key seals the object, when it is not the space's own.
    share: Option<Uuid>,
    /// The three `meta` parts (`campi`, `relazioni`, `figli`), keyed by part digest.
    parts: HashMap<&'static str, ([u8; 32], Envelope)>,
    /// The sealed body blocks, keyed by block id, with each block's digest.
    blocks: HashMap<Uuid, (BlockHash, Envelope)>,
}

/// The encryption state, shared between the clones of the `Store` (and reused by the
/// `Sealer`).
///
/// Keeps, per space: the open keys, the configured flags, the origin of every sealed object
/// seen, the cache of reusable envelopes and the set of spaces being decrypted. All access
/// goes through the [`r`], [`w`] and [`m`] helpers, which recover from poisoned locks, so a
/// panic while one of these is held does not corrupt the store.
#[derive(Default)]
pub(crate) struct Crypt {
    /// The open (unlocked) spaces: space id → its keys.
    keys: RwLock<HashMap<Uuid, Arc<Unlocked>>>,
    /// The configured flags of every known space.
    spaces: RwLock<HashMap<Uuid, Flags>>,
    /// Encrypted objects read or written: id → origin space. Thus an object moved into the
    /// trash (which `cs-core` always reads before moving it) stays encrypted with the keys of
    /// its origin space, and comes back home as it is.
    sealed: RwLock<HashMap<Uuid, Uuid>>,
    /// The reusable envelopes of the last written or read version of each sealed object.
    envs: Mutex<HashMap<Uuid, EnvCache>>,
    /// Spaces that are mid-decryption: they appear in clear to readers and writers, even
    /// though `space.json` (re-read in the meantime) still has the slots.
    decrypting: RwLock<std::collections::HashSet<Uuid>>,
}

impl std::fmt::Debug for Crypt {
    /// Formats the value for display (debug): lists the ids of the currently unlocked spaces,
    /// but never the keys themselves; the structure is printed non-exhaustively.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let open: Vec<Uuid> = self.keys.read().map(|k| k.keys().copied().collect()).unwrap_or_default();
        f.debug_struct("Crypt").field("aperti", &open).finish_non_exhaustive()
    }
}

/// Acquires a read lock on `l`, recovering from a poisoned lock by using its inner value.
///
/// Returns the read guard; panics only if the lock is write-held by the current thread
/// (standard `RwLock` behavior).
fn r<T>(l: &RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    l.read().unwrap_or_else(|e| e.into_inner())
}

/// Acquires a write lock on `l`, recovering from a poisoned lock by using its inner value.
///
/// Returns the write guard; panics if the lock is held (read or write) by the current thread.
fn w<T>(l: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    l.write().unwrap_or_else(|e| e.into_inner())
}

/// Acquires a mutex lock on `l`, recovering from a poisoned lock by using its inner value.
///
/// Returns the guard; panics if the mutex is already held by the current thread (recursive
/// locking, which the code never does).
fn m<T>(l: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    l.lock().unwrap_or_else(|e| e.into_inner())
}

impl Crypt {
    /// Marks a space as open: derives its sub-keys from `dek` and stores them as an
    /// `Arc<Unlocked>` in the open-keys map, replacing any previous entry for the space.
    /// No return value; called whenever the store unlocks a space with its key.
    pub fn unlock(&self, space: Uuid, dek: SpaceKey) {
        let keys = dek.subkeys(space);
        w(&self.keys).insert(space, Arc::new(Unlocked { dek, keys }));
    }

    /// Locks a space: removes its keys from the open map (the dropped `SpaceKey` zeroes its
    /// bytes) and forgets the cached envelopes whose origin is that space. Afterwards, reads
    /// and writes to the space answer [`crate::StoreError::Locked`].
    pub fn lock(&self, space: Uuid) {
        w(&self.keys).remove(&space);
        m(&self.envs).retain(|_, c| c.origin != space);
    }

    /// The open keys of a space as an `Arc<Unlocked>` clone, or `None` when it is locked.
    pub fn keys(&self, space: Uuid) -> Option<Arc<Unlocked>> {
        r(&self.keys).get(&space).cloned()
    }

    /// The ids of the currently unlocked spaces, in an arbitrary (map) order.
    pub fn unlocked(&self) -> Vec<Uuid> {
        r(&self.keys).keys().copied().collect()
    }

    /// The flags of a space, or `None` when the space is not known.
    ///
    /// While a space is mid-decryption it is reported as *not* encrypted, so it can be read
    /// and written in clear even though `space.json` (re-read in the meantime) still has its
    /// slots.
    pub fn flags(&self, space: Uuid) -> Option<Flags> {
        let f = r(&self.spaces).get(&space).copied()?;
        Some(if r(&self.decrypting).contains(&space) { Flags { encrypted: false, ..f } } else { f })
    }

    /// Sets the stored flags of a space (encrypted / trash), replacing any previous value.
    pub fn set_flags(&self, space: Uuid, flags: Flags) {
        w(&self.spaces).insert(space, flags);
    }

    /// Marks a space as mid-decryption (`on = true`) or as finished (`on = false`), so that
    /// readers and writers see it in clear during the conversion. See [`Crypt::flags`].
    pub fn set_decrypting(&self, space: Uuid, on: bool) {
        if on {
            w(&self.decrypting).insert(space);
        } else {
            w(&self.decrypting).remove(&space);
        }
    }

    /// Remembers the origin space of an encrypted object that was read or written, so that it
    /// stays sealed with the origin's keys when moved around (for example into the trash).
    pub fn remember_sealed(&self, id: Uuid, origin: Uuid) {
        w(&self.sealed).insert(id, origin);
    }

    /// Forgets the origin of an encrypted object and its cached envelopes (for example when
    /// the object is permanently deleted, so that memory is released).
    pub fn forget_sealed(&self, id: Uuid) {
        w(&self.sealed).remove(&id);
        m(&self.envs).remove(&id);
    }

    /// The origin space of an encrypted object, if it was read or written here before.
    pub fn sealed_origin(&self, id: Uuid) -> Option<Uuid> {
        r(&self.sealed).get(&id).copied()
    }
}

// --- oggetti --------------------------------------------------------------------------

/// The header of an encrypted object (the `cifrato` field): the origin space, the key
/// generation and — when the object is not sealed with the space's own key — the sharing
/// whose key seals it. Stored in the sealed files on disk and re-parsed on open; exported to
/// callers through [`object_header`].
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct SealInfo {
    /// The origin space: the space of the keys that sealed the object.
    pub spazio: Uuid,
    /// The key generation used to seal it; a new generation is issued when a document is
    /// taken away from a recipient.
    pub generazione: u32,
    /// The document sharing whose key sealed it (phase 10.8b): an object created by a
    /// recipient of shared documents, not by the one holding the space key. Whoever holds the
    /// space key recomputes it via `SpaceKey::share_key`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condivisione: Option<Uuid>,
}

/// The on-disk form of an object's metadata: its fields, its relations and its ordered
/// children, each sealed in its own envelope (the envelopes are reused while the part stays
/// unchanged).
#[derive(Serialize, Deserialize)]
struct SealedMeta {
    /// The object's fields, minus `format`, `id` and `body`.
    campi: Envelope,
    /// The object's `rel` map, minus the `figli` (children) relation.
    relazioni: Envelope,
    /// The ordered children (the `figli` relation), or null.
    figli: Envelope,
}

/// One block of a sealed object's body: its id kept in clear — it is needed to recompute the
/// order digest and the block AAD — and its envelope flattened into the surrounding JSON.
#[derive(Serialize, Deserialize)]
struct SealedBlock {
    /// The block's id, in clear so the order digest and the AAD can be derived again.
    id: Uuid,
    /// The sealed, canonical bytes of the block.
    #[serde(flatten)]
    env: Envelope,
}

/// An encrypted object exactly as it is written on disk: the header, the sealed meta parts
/// and the sealed body. It round-trips through JSON without any transformation, so a
/// validated file can be opened and re-written byte for byte.
#[derive(Serialize, Deserialize)]
struct SealedFile {
    /// The header: origin space, generation and sharing.
    cifrato: SealInfo,
    /// The object's format number, kept in clear in the file.
    format: u64,
    /// The object's id, kept in clear to bind the parts to it.
    id: Uuid,
    /// The three sealed metadata parts (fields, relations, children).
    meta: SealedMeta,
    /// The sealed body blocks, or `None` when the object has no body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    body: Option<Vec<SealedBlock>>,
}

/// Whether a file is an encrypted object: the `"cifrato"` key is present and the header
/// parses.
///
/// The check does not depend on field order, so a reformatted file stays recognized as
/// sealed. Used by the store to tell sealed objects from plaintext ones when reading a space
/// that is (or was) known to be encrypted.
pub(crate) fn is_sealed(bytes: &[u8]) -> bool {
    bytes.windows(9).any(|w| w == b"\"cifrato\"") && seal_info(bytes).is_some()
}

/// The header alone of an encrypted file (origin space, generation and sharing), or `None`
/// when the bytes are not a sealed object or the header does not parse.
pub(crate) fn seal_info(bytes: &[u8]) -> Option<SealInfo> {
    /// Header that wraps the sealed payload's metadata.
    #[derive(Deserialize)]
    struct Head {
        cifrato: SealInfo,
    }
    serde_json::from_slice::<Head>(bytes).ok().map(|h| h.cifrato)
}

/// The names of the three sealed `meta` parts, in the order they are produced and read back.
const PARTS: [&str; 3] = ["campi", "relazioni", "figli"];

/// The associated data (AAD) of a sealed `meta` part, binding it to the space, the object,
/// the generation and the part's name.
///
/// The `campi` part also includes the digest of the ordered block list (which is kept in
/// clear in the file): swapping, removing or adding a block therefore fails the open, since
/// the sealed fields no longer match the clear order digest.
fn part_aad(origin: Uuid, id: Uuid, generation: u32, part: &str, order: &[u8; 32]) -> Vec<u8> {
    let mut v = aad(origin, Some(id), &format!("g{generation}/meta/{part}"));
    if part == "campi" {
        v.extend_from_slice(order);
    }
    v
}

/// The digest of the ordered block ids (or of the absence of a body), included in the AAD of
/// the `campi` part so that the file cannot be tampered with without invalidating the meta.
///
/// Computed with BLAKE3 over the marker `"corpo"` followed by each block id, or over
/// `"senza corpo"` when the object has no body.
fn order_digest(ids: Option<Vec<Uuid>>) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    match ids {
        Some(ids) => {
            h.update(b"corpo");
            for id in ids {
                h.update(id.as_bytes());
            }
        }
        None => {
            h.update(b"senza corpo");
        }
    }
    *h.finalize().as_bytes()
}

/// The associated data (AAD) of a single sealed block, binding it to the space, the object,
/// the generation and the block's id.
fn block_aad(origin: Uuid, id: Uuid, generation: u32, block: Uuid) -> Vec<u8> {
    aad(origin, Some(id), &format!("g{generation}/blocco/{block}"))
}

/// Splits a (prepared) object into the three `meta` parts: fields, relations, children.
///
/// Removes `format`, `id` and `body` from the JSON map, separates the relations map from the
/// rest of the fields and pulls the `figli` relation out of it. The object must be prepared
/// (serializable into a JSON object); panics otherwise.
fn split(object: &Object) -> [Value; 3] {
    let Value::Object(mut map) = serde_json::to_value(object).expect("un oggetto si serializza") else {
        unreachable!("un oggetto è una mappa JSON")
    };
    for k in ["format", "id", "body"] {
        map.remove(k);
    }
    let mut rel = match map.remove("rel") {
        Some(Value::Object(r)) => r,
        _ => Map::new(),
    };
    let children = rel.remove(REL_CHILDREN).unwrap_or(Value::Null);
    [Value::Object(map), Value::Object(rel), children]
}

/// The digest of a `meta` part's JSON combined with the block-order digest.
///
/// Used to compare a part with the cached one: when the digest is unchanged the previous
/// envelope is reused instead of sealing the part again. Computed with BLAKE3 over the
/// compact JSON bytes and the order digest.
fn digest(v: &Value, order: &[u8; 32]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(&serde_json::to_vec(v).expect("JSON"));
    h.update(order);
    *h.finalize().as_bytes()
}

impl Crypt {
    /// Seals a (prepared) object with the keys of `origin`, reusing the envelopes of the
    /// parts that did not change.
    ///
    /// `generation` must be that of the previous file, if any (`0` for a new object); the
    /// object's key is derived from the space key. Returns the sealed file bytes (pretty JSON
    /// with a trailing newline). Panics if the object cannot be serialized or is not a JSON
    /// object — the caller must have prepared it.
    pub fn seal_object(&self, origin: Uuid, k: &Unlocked, object: &Object, generation: u32) -> Vec<u8> {
        self.seal_object_with(origin, &k.dek.object_key(origin, object.id, generation), object, generation, None)
    }

    /// Like [`Crypt::seal_object`], but with an explicit object key and sharing.
    ///
    /// `share` is `Some` when the object is sealed with the key of a document sharing (an
    /// object created by a recipient of shared documents) rather than with the space's own
    /// key; the header records it so that whoever holds the space key can recompute the
    /// object's key. Panics as [`Crypt::seal_object`] does.
    pub fn seal_object_with(&self, origin: Uuid, key: &ObjectKey, object: &Object, generation: u32, share: Option<Uuid>) -> Vec<u8> {
        let mut envs = m(&self.envs);
        let cache = envs.entry(object.id).or_insert_with(|| EnvCache {
            origin,
            generation,
            share,
            parts: HashMap::new(),
            blocks: HashMap::new(),
        });
        if cache.origin != origin || cache.generation != generation || cache.share != share {
            *cache = EnvCache { origin, generation, share, parts: HashMap::new(), blocks: HashMap::new() };
        }
        let values = split(object);
        let order = order_digest(object.body.as_ref().map(|b| b.iter().map(|x| x.id).collect()));
        let mut sealed = Vec::with_capacity(3);
        for (name, value) in PARTS.iter().zip(values.iter()) {
            let d = digest(value, &order);
            let env = match cache.parts.get(name) {
                Some((h, e)) if *h == d => e.clone(),
                _ => {
                    let e = Envelope::seal_json(key.key(), &part_aad(origin, object.id, generation, name, &order), value);
                    cache.parts.insert(name, (d, e.clone()));
                    e
                }
            };
            sealed.push(env);
        }
        let body = object.body.as_ref().map(|blocks| {
            let mut fresh = HashMap::with_capacity(blocks.len());
            let out = blocks
                .iter()
                .map(|b| {
                    let h = b.hash();
                    let env = match cache.blocks.get(&b.id) {
                        Some((old, e)) if *old == h => e.clone(),
                        _ => Envelope::seal(key.key(), &block_aad(origin, object.id, generation, b.id), &b.canonical_bytes()),
                    };
                    fresh.insert(b.id, (h, env.clone()));
                    SealedBlock { id: b.id, env }
                })
                .collect();
            cache.blocks = fresh;
            out
        });
        let [figli, relazioni, campi] = [sealed.pop(), sealed.pop(), sealed.pop()].map(|e| e.expect("tre parti"));
        let file = SealedFile {
            cifrato: SealInfo { spazio: origin, generazione: generation, condivisione: share },
            format: object.format,
            id: object.id,
            meta: SealedMeta { campi, relazioni, figli },
            body,
        };
        let mut out = serde_json::to_vec_pretty(&file).expect("un file cifrato si serializza");
        out.push(b'\n');
        out
    }

    /// Opens an encrypted file with the space's key: the object's JSON value (ready for the
    /// migrations) and the header. Also remembers the envelopes read, so the next write can
    /// reuse them.
    ///
    /// Errors (a translated message) when the bytes are not a valid sealed object, when a
    /// part or a block cannot be opened (tampered file or wrong key) or when a block's id
    /// does not match the header one.
    pub fn open_object(&self, k: &Unlocked, bytes: &[u8]) -> Result<(Value, SealInfo), String> {
        self.open_object_with(bytes, &|info, id| Some(dek_object_key(&k.dek, info, id)))
    }

    /// Like [`Crypt::open_object`], with the object key given by `key_for`.
    ///
    /// `key_for` receives the file's header and the object's id and returns the `ObjectKey`
    /// to use (for example from the space key, or from a sharing's key); returning `None`
    /// fails the open with the translated "sealed part" error. Errors as
    /// [`Crypt::open_object`].
    pub fn open_object_with(&self, bytes: &[u8], key_for: &dyn Fn(&SealInfo, Uuid) -> Option<ObjectKey>) -> Result<(Value, SealInfo), String> {
        let file: SealedFile = serde_json::from_slice(bytes).map_err(|e| cs_i18n::tr!("store-sealed-file-invalid", e = e))?;
        let SealInfo { spazio: origin, generazione: generation, condivisione: share } = file.cifrato;
        let key = key_for(&file.cifrato, file.id).ok_or_else(|| cs_i18n::tr!("store-part-sealed", what = "meta"))?;
        let bad = |what: &str| cs_i18n::tr!("store-part-sealed", what = what);
        let order = order_digest(file.body.as_ref().map(|b| b.iter().map(|x| x.id).collect()));
        let mut parts = Vec::with_capacity(3);
        let mut cached = HashMap::new();
        for (name, env) in PARTS.iter().zip([&file.meta.campi, &file.meta.relazioni, &file.meta.figli]) {
            let v: Value = env.open_json(key.key(), &part_aad(origin, file.id, generation, name, &order)).map_err(|_| bad(name))?;
            cached.insert(*name, (digest(&v, &order), env.clone()));
            parts.push(v);
        }
        let mut map = match parts.remove(0) {
            Value::Object(m) => m,
            _ => return Err(bad("campi")),
        };
        let mut rel = match parts.remove(0) {
            Value::Object(m) => m,
            _ => return Err(bad("relazioni")),
        };
        let children = parts.remove(0);
        if !children.is_null() {
            rel.insert(REL_CHILDREN.into(), children);
        }
        if !rel.is_empty() {
            map.insert("rel".into(), Value::Object(rel));
        }
        map.insert("format".into(), file.format.into());
        map.insert("id".into(), serde_json::to_value(file.id).expect("uuid"));
        let mut blocks_cache = HashMap::new();
        if let Some(body) = &file.body {
            let mut out = Vec::with_capacity(body.len());
            for sb in body {
                let plain = sb.env.open(key.key(), &block_aad(origin, file.id, generation, sb.id)).map_err(|_| bad(&cs_i18n::tr!("store-a-block")))?;
                let block: Block = serde_json::from_slice(&plain).map_err(|_| bad(&cs_i18n::tr!("store-a-block")))?;
                if block.id != sb.id {
                    return Err(bad(&cs_i18n::tr!("store-a-block")));
                }
                blocks_cache.insert(sb.id, (block.hash(), sb.env.clone()));
                out.push(serde_json::from_slice::<Value>(&plain).map_err(|_| bad(&cs_i18n::tr!("store-a-block")))?);
            }
            map.insert("body".into(), Value::Array(out));
        }
        m(&self.envs).insert(file.id, EnvCache { origin, generation, share, parts: cached, blocks: blocks_cache });
        Ok((Value::Object(map), file.cifrato))
    }
}

/// The object key for someone holding the space key, re-computed for objects sealed with a
/// sharing's key.
///
/// Without a sharing, the space key derives the object key directly; with one, it first
/// derives the sharing's key (`SpaceKey::share_key`) and the object key from that, so that
/// objects created by the recipients of shared documents also open for the owner.
fn dek_object_key(dek: &SpaceKey, info: &SealInfo, id: Uuid) -> ObjectKey {
    match info.condivisione {
        None => dek.object_key(info.spazio, id, info.generazione),
        Some(share) => dek.share_key(info.spazio, share).object_key(info.spazio, id, info.generazione),
    }
}

// --- righe della cronologia ------------------------------------------------------------

/// The additional authenticated data (AAD) of a history-line envelope (`storia/<what>`),
/// binding it to the space, the object and the line kind.
pub(crate) fn history_aad(origin: Uuid, id: Uuid, what: &str) -> Vec<u8> {
    aad(origin, Some(id), &format!("storia/{what}"))
}

/// An encrypted history line: the given plaintext data sealed with the space's text key into
/// a compact-JSON envelope, with a trailing newline (one envelope per line in the
/// `revisions.jsonl` / `blocks.jsonl` files).
pub(crate) fn seal_line(k: &Unlocked, origin: Uuid, id: Uuid, what: &str, plain: &[u8]) -> Vec<u8> {
    let env = Envelope::seal(&k.keys.testo, &history_aad(origin, id, what), plain);
    let mut out = serde_json::to_vec(&env).expect("una busta si serializza");
    out.push(b'\n');
    out
}

/// Opens a single encrypted history line (the inverse of [`seal_line`]).
///
/// Returns `None` when the line is not valid JSON, the envelope does not open with the
/// space's text key, or the AAD does not match (different object or kind).
pub(crate) fn open_line(k: &Unlocked, origin: Uuid, id: Uuid, what: &str, line: &str) -> Option<Vec<u8>> {
    let env: Envelope = serde_json::from_str(line).ok()?;
    env.open(&k.keys.testo, &history_aad(origin, id, what)).ok().map(|z| z.to_vec())
}

// --- immagini --------------------------------------------------------------------------

/// The associated data (AAD) of a media-name envelope (`immagine/nome`), binding it to the
/// space. It has no object id: media names are wrapped per space.
fn media_name_aad(space: Uuid) -> Vec<u8> {
    aad(space, None, "immagine/nome")
}

/// The associated data (AAD) of an encrypted media blob (`immagine/<name>`), binding it to
/// the origin space and the media name.
fn media_aad(origin: Uuid, name: &str) -> Vec<u8> {
    aad(origin, None, &format!("immagine/{name}"))
}

/// Whether a media file is sealed: long enough to carry the magic and the origin (more than
/// 20 bytes) and starting with the `SCM1` magic.
pub(crate) fn is_sealed_media(bytes: &[u8]) -> bool {
    bytes.len() > 20 && &bytes[..4] == MEDIA_MAGIC
}

/// The origin space of a sealed media file (the 16 bytes following the magic), or `None`
/// when the bytes are not a sealed media file or the id does not parse.
pub(crate) fn sealed_media_origin(bytes: &[u8]) -> Option<Uuid> {
    is_sealed_media(bytes).then(|| Uuid::from_slice(&bytes[4..20]).ok()).flatten()
}

/// Seals a media blob with the space's image key, prefixing the `SCM1` magic and the origin,
/// as [`seal_media_key`] does.
pub(crate) fn seal_media(k: &Unlocked, origin: Uuid, name: &str, plain: &[u8]) -> Vec<u8> {
    seal_media_key(&k.dek.image_key(origin, name), origin, name, plain)
}

/// Seals a media blob with a given image key: the sealed blob is prefixed with the `SCM1`
/// magic and the origin space, so the origin stays readable without the keys. Returns the
/// complete on-disk media file bytes.
fn seal_media_key(key: &Key, origin: Uuid, name: &str, plain: &[u8]) -> Vec<u8> {
    let blob = cs_crypto::seal_blob(key, &media_aad(origin, name), plain);
    let mut out = Vec::with_capacity(20 + blob.len());
    out.extend_from_slice(MEDIA_MAGIC);
    out.extend_from_slice(origin.as_bytes());
    out.extend_from_slice(&blob);
    out
}

/// Opens a sealed media blob with the space's image key: `None` when the file is too short
/// or the blob does not open (wrong key, tampered file, wrong origin or name).
pub(crate) fn open_media(k: &Unlocked, origin: Uuid, name: &str, bytes: &[u8]) -> Option<Vec<u8>> {
    open_media_key(&k.dek.image_key(origin, name), origin, name, bytes)
}

/// Opens a sealed media blob with a given image key, skipping the 20-byte magic-and-origin
/// prefix. Returns `None` for files shorter than the prefix, or when the blob fails to open.
fn open_media_key(key: &Key, origin: Uuid, name: &str, bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() < 20 {
        return None;
    }
    cs_crypto::open_blob(key, &media_aad(origin, name), &bytes[20..]).ok().map(|z| z.to_vec())
}

/// Wraps a sealed media blob with the encrypted envelope of its local name, building the
/// wire/server form `SCN1 · length (4 bytes) · name envelope · sealed blob`. The server
/// cannot tell equal images apart, so the local name travels along inside its own envelope.
fn wrap_media(names: &Key, space: Uuid, local: &str, sealed: &[u8]) -> Vec<u8> {
    let env = Envelope::seal(names, &media_name_aad(space), local.as_bytes());
    let head = serde_json::to_vec(&env).expect("una busta si serializza");
    let mut out = Vec::with_capacity(8 + head.len() + sealed.len());
    out.extend_from_slice(cs_crypto::MEDIA_NAME_MAGIC);
    out.extend_from_slice(&u32::try_from(head.len()).unwrap_or(u32::MAX).to_be_bytes());
    out.extend_from_slice(&head);
    out.extend_from_slice(sealed);
    out
}

/// Unwraps a wrapped media blob into its local name and the sealed data — the inverse of
/// [`wrap_media`].
///
/// Returns `None` when the structure is invalid, when the name envelope does not open with
/// `names`, or when the name is one the store would not accept (empty, containing `/` or
/// `\`, or starting with `.`): only stored-worthy names get through.
fn unwrap_media(names: &Key, space: Uuid, bytes: &[u8]) -> Option<(String, Vec<u8>)> {
    let (head, sealed) = cs_crypto::split_media_name(bytes)?;
    let env: Envelope = serde_json::from_slice(head).ok()?;
    let name = env.open_string(names, &media_name_aad(space)).ok()?.to_string();
    // Solo nomi che lo store accetterebbe (niente percorsi).
    if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') {
        return None;
    }
    Some((name, sealed.to_vec()))
}

/// The header of an encrypted object — origin space, generation, sharing — or `None` when
/// the bytes are not a sealed object. Public so callers outside the store (for example
/// `cs-web`) can inspect a sealed file without opening it.
pub fn object_header(bytes: &[u8]) -> Option<(Uuid, u32, Option<Uuid>)> {
    seal_info(bytes).map(|i| (i.spazio, i.generazione, i.condivisione))
}

// --- sigillatore per la sincronizzazione ------------------------------------------------

/// Seals (and opens) the files of a space with a given key, outside of the `Store`.
///
/// Used by the synchronization, which sends everything encrypted to the server even when the
/// space on this computer is in clear (`docs/sincronizzazione.md`). The format is that of the
/// encrypted spaces; the envelopes of unchanged parts are reused, exactly as in the store
/// (the sealer keeps its own [`Crypt`] state). Unlocks a space on first use of its key and
/// forgets it with [`Sealer::forget`].
#[derive(Default)]
pub struct Sealer {
    /// The encryption state (open keys, envelope cache) held by the sealer.
    crypt: Crypt,
}

impl std::fmt::Debug for Sealer {
    /// Formats the value for display (debug), without exposing any keys.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sealer").finish_non_exhaustive()
    }
}

impl Sealer {
    /// Creates an empty sealer, with no open keys and no cached envelopes.
    pub fn new() -> Sealer {
        Sealer::default()
    }

    /// The open keys of a space, unlocking it with `dek` on first use.
    ///
    /// Returns the cached keys when the space is already open with this same `dek`; with a
    /// different key the space is locked (keys and cached envelopes dropped) and opened again
    /// with `dek`. Panics only if the entry vanished immediately after being inserted, which
    /// cannot happen.
    ///
    /// Prima la chiave data si ignorava se lo spazio era già aperto (21 dicembre 2026): una
    /// chiave di sincronizzazione nuova (lo spazio sincronizzato di nuovo, con un altro server)
    /// lasciava sigillare con la vecchia oggetti, nomi delle immagini e nome dello spazio, che
    /// gli altri dispositivi, con la chiave nuova, non aprivano.
    fn unlocked(&self, space: Uuid, dek: &SpaceKey) -> Arc<Unlocked> {
        if let Some(k) = self.crypt.keys(space) {
            if k.dek == *dek {
                return k;
            }
            self.crypt.lock(space);
        }
        self.crypt.unlock(space, dek.clone());
        self.crypt.keys(space).expect("appena aperta")
    }

    /// A (prepared) object in sealed form, with the keys of `space`.
    ///
    /// Uses generation `0` (a fresh seal). Unlocks the space with `dek` if needed; panics as
    /// [`Crypt::seal_object`] does.
    pub fn seal_object(&self, space: Uuid, dek: &SpaceKey, object: &Object) -> Vec<u8> {
        let k = self.unlocked(space, dek);
        self.crypt.seal_object(space, &k, object, 0)
    }

    /// Opens an object sealed for `space`: the object in clear.
    ///
    /// Errors with the translated "other space" message when the file's origin space is not
    /// `space`, with the `Crypt` messages when the file does not open, and with the
    /// translated "invalid object" message when the JSON value is not a valid `Object`.
    pub fn open_object(&self, space: Uuid, dek: &SpaceKey, bytes: &[u8]) -> Result<Object, String> {
        let k = self.unlocked(space, dek);
        let (value, info) = self.crypt.open_object(&k, bytes)?;
        if info.spazio != space {
            return Err(cs_i18n::tr!("store-object-other-space"));
        }
        Object::from_json_value(value).map(|(o, _)| o).map_err(|e| cs_i18n::tr!("store-object-invalid", e = e))
    }

    /// Like [`Sealer::seal_object`], with an explicit generation and sharing.
    ///
    /// When `share` is `Some`, the object is sealed with the key derived from that sharing
    /// (an object created by someone who received shared documents) rather than with the
    /// space's own; the header records it.
    pub fn seal_object_as(&self, space: Uuid, dek: &SpaceKey, object: &Object, generation: u32, share: Option<Uuid>) -> Vec<u8> {
        let info = SealInfo { spazio: space, generazione: generation, condivisione: share };
        self.crypt.seal_object_with(space, &dek_object_key(dek, &info, object.id), object, generation, share)
    }

    /// An object sealed with a given object key, for someone who does not hold the space key
    /// (the receivers of shared documents and the sharing flow).
    pub fn seal_object_key(&self, space: Uuid, key: &ObjectKey, object: &Object, generation: u32, share: Option<Uuid>) -> Vec<u8> {
        self.crypt.seal_object_with(space, key, object, generation, share)
    }

    /// Opens an object sealed with the key chosen by `key_for(id, generazione, condivisione)`:
    /// returns the object in clear along with its generation and sharing.
    ///
    /// `key_for` decides the key for every file it is asked to open (for example from the
    /// share cards the recipient holds). Errors when the origin space differs from `space`,
    /// when no key matches or the file does not open, or when the value is not a valid
    /// `Object`.
    pub fn open_object_keys(
        &self,
        space: Uuid,
        bytes: &[u8],
        key_for: &dyn Fn(Uuid, u32, Option<Uuid>) -> Option<ObjectKey>,
    ) -> Result<(Object, u32, Option<Uuid>), String> {
        let (value, info) = self.crypt.open_object_with(bytes, &|i, id| key_for(id, i.generazione, i.condivisione))?;
        if info.spazio != space {
            return Err(cs_i18n::tr!("store-object-other-space"));
        }
        let o = Object::from_json_value(value).map(|(o, _)| o).map_err(|e| cs_i18n::tr!("store-object-invalid", e = e))?;
        Ok((o, info.generazione, info.condivisione))
    }

    /// Seals a media blob with the space's image key (the result starts with `SCM1`, like the
    /// other sealed media files).
    pub fn seal_media(&self, space: Uuid, dek: &SpaceKey, name: &str, plain: &[u8]) -> Vec<u8> {
        seal_media(&self.unlocked(space, dek), space, name, plain)
    }

    /// An image sealed with a given image key (the result starts with `SCM1`, like the other
    /// sealed media files).
    pub fn seal_media_key(&self, space: Uuid, key: &Key, name: &str, plain: &[u8]) -> Vec<u8> {
        seal_media_key(key, space, name, plain)
    }

    /// Opens an image sealed with a given key, only when it belongs to `space`.
    ///
    /// Returns `None` when the origin recorded in the sealed file is not `space`, or when the
    /// blob does not open with the key.
    pub fn open_media_key(&self, space: Uuid, key: &Key, name: &str, bytes: &[u8]) -> Option<Vec<u8>> {
        if sealed_media_origin(bytes) != Some(space) {
            return None;
        }
        open_media_key(key, space, name, bytes)
    }

    /// The server-side name of an image, with a given names key: BLAKE3 (keyed with the names
    /// key) of the local name, hex-encoded. Purely a function of its inputs; it never touches
    /// the sealer's state.
    pub fn media_server_name_key(names: &Key, local: &str) -> String {
        blake3::keyed_hash(names.bytes(), local.as_bytes()).to_hex().to_string()
    }

    /// Like [`Sealer::wrap_media`], with a given names key instead of the space's own.
    pub fn wrap_media_key(&self, space: Uuid, names: &Key, local: &str, sealed: &[u8]) -> Vec<u8> {
        wrap_media(names, space, local, sealed)
    }

    /// Like [`Sealer::unwrap_media`], with a given names key instead of the space's own.
    pub fn unwrap_media_key(&self, space: Uuid, names: &Key, bytes: &[u8]) -> Option<(String, Vec<u8>)> {
        unwrap_media(names, space, bytes)
    }

    /// Opens a sealed media blob with the space's image key, when it belongs to `space`.
    ///
    /// `None` when the origin recorded in the file is not `space`, or when the blob does not
    /// open. Unlocks the space with `dek` if needed.
    pub fn open_media(&self, space: Uuid, dek: &SpaceKey, name: &str, bytes: &[u8]) -> Option<Vec<u8>> {
        if sealed_media_origin(bytes) != Some(space) {
            return None;
        }
        open_media(&self.unlocked(space, dek), space, name, bytes)
    }

    /// An image's name **on the server**: BLAKE3 with the space's names key of its local name
    /// (which is itself the hash of the clear content).
    ///
    /// Because the key differs per space, the server can neither recognize two equal images in
    /// different spaces, nor match a media file to a known image. Unlocks the space with
    /// `dek` if needed.
    pub fn media_server_name(&self, space: Uuid, dek: &SpaceKey, local: &str) -> String {
        Self::media_server_name_key(&self.unlocked(space, dek).keys.nomi, local)
    }

    /// An image as it goes to the server: `SCN1`, the length (4 bytes) and the envelope of
    /// its local name (to open it and put it back in place on arrival), then the sealed image
    /// itself (`SCM1`), using the space's names key.
    pub fn wrap_media(&self, space: Uuid, dek: &SpaceKey, local: &str, sealed: &[u8]) -> Vec<u8> {
        wrap_media(&self.unlocked(space, dek).keys.nomi, space, local, sealed)
    }

    /// The reverse of [`Sealer::wrap_media`]: the local name and the sealed image, when the
    /// name envelope opens with the space's names key and the name is one the store accepts.
    pub fn unwrap_media(&self, space: Uuid, dek: &SpaceKey, bytes: &[u8]) -> Option<(String, Vec<u8>)> {
        unwrap_media(&self.unlocked(space, dek).keys.nomi, space, bytes)
    }

    /// The space name (or AI instructions: `what` is `nome` or `ai`) sealed in an envelope
    /// with the space's text key, as written in `space.json` under `cifratura`.
    pub fn seal_space_text(&self, space: Uuid, dek: &SpaceKey, what: &str, text: &str) -> Envelope {
        Envelope::seal(&self.unlocked(space, dek).keys.testo, &name_aad(space, what), text.as_bytes())
    }

    /// Opens a sealed space text (`nome` or `ai`), the inverse of [`Sealer::seal_space_text`]:
    /// `None` when the envelope does not open with the space's text key.
    pub fn open_space_text(&self, space: Uuid, dek: &SpaceKey, what: &str, env: &Envelope) -> Option<String> {
        env.open_string(&self.unlocked(space, dek).keys.testo, &name_aad(space, what)).ok().map(|s| s.to_string())
    }

    /// Forgets the in-memory keys and envelopes of a space (as [`Crypt::lock`]), so that the
    /// next use of the space unlocks it again with the given key.
    pub fn forget(&self, space: Uuid) {
        self.crypt.lock(space);
    }
}

// --- space.json ------------------------------------------------------------------------

/// The `cifratura` field of `space.json`: the key slots plus the space name and the AI
/// instructions, each sealed with the space's text key.
///
/// The slots let a keyring open the space; the `nome` and `ai` envelopes are what the store
/// reads to show the name and the AI prompt without keeping them in clear on disk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpaceCrypt {
    /// The encrypted key slots (one per keyring that may open the space), flattened into the
    /// same JSON object.
    #[serde(flatten)]
    pub slots: cs_crypto::SpaceSlots,
    /// The sealed space name, absent when the space keeps it plaintext.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nome: Option<Envelope>,
    /// The sealed AI instructions, absent when the space keeps them plaintext.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai: Option<Envelope>,
}

impl Eq for SpaceCrypt {}

/// The associated data (AAD) of a space-name or AI envelope (`spazio/<what>`), binding it to
/// the space and the kind of text.
pub(crate) fn name_aad(space: Uuid, what: &str) -> Vec<u8> {
    aad(space, None, &format!("spazio/{what}"))
}

#[cfg(test)]
mod tests {
    use cs_model::{Block, Object, Segment};
    use uuid::Uuid;

    use crate::{Revision, RevisionKind, SpaceCrypt, SpaceKind, SpaceMeta, Store, StoreError, LOCKED_NAME};

    /// Whether a file's bytes contain the given ASCII substring; used to assert that no
    /// plaintext secret leaks into encrypted files on disk. Panics if the file cannot be read.
    fn has(path: &std::path::Path, needle: &str) -> bool {
        let b = std::fs::read(path).unwrap();
        b.windows(needle.len()).any(|w| w == needle.as_bytes())
    }

    /// A temp folder with an open encrypted space, returning (dir, store, space, key).
    ///
    /// Creates a keyring with password `"pw"`, a fresh space with its slots, unlocks it in
    /// the store and writes its `space.json` (encrypted, no sealed name or AI envelopes yet).
    fn setup() -> (tempfile::TempDir, Store, Uuid, cs_crypto::SpaceKey) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let (_kr, mk, _) = cs_crypto::Keyring::create("pw").unwrap();
        let space = Uuid::now_v7();
        let (slots, dek) = cs_crypto::SpaceSlots::create(space, &mk, Uuid::now_v7());
        store.unlock_space(space, dek.clone());
        let meta = SpaceMeta {
            format: 1,
            id: space,
            name: "Il diario segreto".into(),
            owner: Uuid::nil(),
            root_order: vec![],
            kind: SpaceKind::Normal,
            trash: vec![],
            members: vec![],
            grants: vec![],
            ai: crate::SpaceAi { istruzioni: "prima persona, passato remoto".into() },
            cifratura: Some(SpaceCrypt { slots, nome: None, ai: None }),
        };
        store.write_space_meta(&meta).unwrap();
        (dir, store, space, dek)
    }

    /// A `capitolo` object with the given paragraph texts, the standard title and some
    /// relations, built ready for sealing tests.
    fn doc(text: &[&str]) -> Object {
        let mut o = Object::with_body("capitolo");
        o.fields.insert("titolo".into(), "La lettera nascosta".into());
        o.rel.insert("personaggi".into(), vec![cs_model::RelTarget::Id(Uuid::now_v7())]);
        o.rel.insert(cs_model::REL_CHILDREN.into(), vec![cs_model::RelTarget::Id(Uuid::now_v7())]);
        o.body = Some(text.iter().map(|t| Block::paragraph(vec![Segment::text(*t)])).collect());
        o
    }

    /// Un oggetto cifrato di formato 3 (legame con capi) si rilegge senza risultare da riscrivere.
    #[test]
    fn oggetto_cifrato_con_capi_non_da_riscrivere() {
        let (_d, store, space, _dek) = setup();
        let mut o = doc(&["Il lupo sapeva tutto."]);
        let ends = cs_model::Anchors { da: Some("bm1".into()), a: Some("bm2".into()) };
        o.rel.insert("cita".into(), vec![cs_model::RelTarget::build(Uuid::now_v7(), ends, Default::default())]);
        store.write_object(space, &mut o).unwrap();
        assert_eq!(o.format, 3);
        let back = store.read_object(space, o.id).unwrap();
        assert_eq!((back.from_format, back.sealed, back.needs_rewrite), (3, Some(space), false));
        assert_eq!(back.object, o);
    }

    /// Sealing keeps content out of the file in clear, reuses the envelopes of unchanged
    /// parts (a rewriting that changes nothing leaves the file untouched; changing one block
    /// rewrites only that block), blocks reads and writes when the space is locked, and
    /// refuses tampered files (swapped or removed blocks, swapped envelopes, changed
    /// generation) as well as clear objects placed in an encrypted space. The cache also
    /// survives a restart: a fresh store re-reads and re-writes the same file byte for byte.
    #[test]
    fn oggetti_cifrati() {
        let (_d, store, space, dek) = setup();
        let mut o = doc(&["Il lupo sapeva tutto.", "Nessuno lo seppe mai."]);
        let first = store.write_object(space, &mut o).unwrap();
        assert!(first.written);
        let path = store.object_path(space, o.id);
        for secret in ["lupo", "Nessuno", "lettera", "capitolo", "personaggi"] {
            assert!(!has(&path, secret), "«{secret}» in chiaro nel file");
        }
        assert!(has(&path, "\"cifrato\"") && has(&path, &o.body.as_ref().unwrap()[0].id.to_string()), "id dei blocchi in chiaro");
        let back = store.read_object(space, o.id).unwrap();
        assert_eq!(back.object, o);
        assert_eq!((back.sealed, back.needs_rewrite), (Some(space), false));
        assert_eq!(back.file_hash, first.file_hash);

        // Riscrivere lo stesso oggetto non cambia un byte; cambiare un blocco cambia solo quello.
        let before: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(!store.write_object(space, &mut o.clone()).unwrap().written);
        let mut o2 = o.clone();
        o2.body.as_mut().unwrap()[1] = Block { id: o.body.as_ref().unwrap()[1].id, ..Block::paragraph(vec![Segment::text("Lo seppero tutti.")]) };
        assert!(store.write_object(space, &mut o2).unwrap().written);
        let after: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(after["body"][0], before["body"][0], "blocco invariato: stessa busta");
        assert_ne!(after["body"][1], before["body"][1]);
        // Relazioni e figli non sono cambiati: stesse buste (i campi sì: le statistiche).
        assert_eq!(after["meta"]["relazioni"], before["meta"]["relazioni"]);
        assert_eq!(after["meta"]["figli"], before["meta"]["figli"]);
        // Anche dopo un riavvio (nessuna busta in memoria): letto e riscritto uguale.
        let fresh = Store::open(store.root()).unwrap();
        fresh.unlock_space(space, dek);
        let mut again = fresh.read_object(space, o.id).unwrap().object;
        assert!(!fresh.write_object(space, &mut again).unwrap().written);

        // Bloccato: né letture né scritture.
        store.lock_space(space);
        assert!(matches!(store.read_object(space, o.id), Err(StoreError::Locked { .. })));
        assert!(matches!(store.write_object(space, &mut o2), Err(StoreError::Locked { .. })));
        // Un file manomesso non si apre.
        fresh.write_object(space, &mut o2).unwrap();
        let good: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(fresh.read_object(space, o.id).is_ok());
        let tampered: [&dyn Fn(&mut serde_json::Value); 4] = [
            &|v| v["body"].as_array_mut().unwrap().swap(0, 1),      // blocchi scambiati
            &|v| drop(v["body"].as_array_mut().unwrap().pop()),      // un blocco tolto
            &|v| v["meta"]["figli"] = v["meta"]["relazioni"].clone(), // buste scambiate
            &|v| v["cifrato"]["generazione"] = 7.into(),             // generazione cambiata
        ];
        for (i, t) in tampered.iter().enumerate() {
            let mut raw = good.clone();
            t(&mut raw);
            std::fs::write(&path, serde_json::to_vec_pretty(&raw).unwrap()).unwrap();
            assert!(matches!(fresh.read_object(space, o.id), Err(StoreError::Sealed { .. })), "manomissione {i}");
        }
        // Un file in chiaro messo nello spazio cifrato non si accetta.
        let mut fake = doc(&["Testo falso."]);
        fake.prepare().unwrap();
        std::fs::write(store.object_path(space, fake.id), fake.to_file_bytes()).unwrap();
        assert!(matches!(fresh.read_object(space, fake.id), Err(StoreError::Sealed { .. })));
    }

    /// The space name and AI instructions are sealed (no plaintext in `space.json`), the
    /// placeholder is shown while locked, retyping identical meta reuses the envelope (the
    /// file is byte-identical), and the name cannot be changed while locked.
    #[test]
    fn nome_dello_spazio() {
        let (d, store, space, dek) = setup();
        let file = d.path().join("spaces").join(space.to_string()).join("space.json");
        assert!(!has(&file, "diario") && !has(&file, "passato remoto"));
        let m = store.read_space_meta(space).unwrap().unwrap();
        assert_eq!((m.name.as_str(), m.ai.istruzioni.as_str()), ("Il diario segreto", "prima persona, passato remoto"));
        // Riscritto uguale: stessa busta.
        let before = std::fs::read(&file).unwrap();
        store.write_space_meta(&m).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), before);
        // Bloccato: il nome non si vede; si possono cambiare altre cose, non il nome.
        let locked = Store::open(store.root()).unwrap();
        let mut lm = locked.read_space_meta(space).unwrap().unwrap();
        assert_eq!(lm.name, LOCKED_NAME);
        assert!(locked.is_encrypted(space) && !locked.is_unlocked(space));
        lm.root_order = vec![Uuid::now_v7()];
        locked.write_space_meta(&lm).unwrap();
        locked.unlock_space(space, dek);
        assert_eq!(locked.read_space_meta(space).unwrap().unwrap().name, "Il diario segreto");
        let locked2 = Store::open(store.root()).unwrap();
        let mut lm2 = locked2.read_space_meta(space).unwrap().unwrap();
        lm2.name = "Altro".into();
        assert!(matches!(locked2.write_space_meta(&lm2), Err(StoreError::Locked { .. })));
    }

    /// An object sealed with a share's key opens both with the space key (which recomputes
    /// the share key) and with the share key itself, while a space-key object opens only with
    /// the right generation; media seal/open and wrap/unwrap round-trip with given keys, and
    /// the wrong names key does not unwrap.
    #[test]
    fn chiavi_delle_condivisioni_di_documenti() {
        // Fase 10.8b: un oggetto cifrato con la chiave di una condivisione si apre con la chiave
        // dello spazio (che la ricalcola) e con la chiave della condivisione; uno dello spazio
        // con la chiave dell'oggetto, data a parte.
        let sealer = crate::Sealer::new();
        let (space, share) = (Uuid::now_v7(), Uuid::now_v7());
        let dek = cs_crypto::SpaceKey::from_bytes([7; 32]);
        let sk = dek.share_key(space, share);
        let mut o = doc(&["Scritto da Bruno."]);
        o.id = Uuid::now_v7();
        let bytes = sealer.seal_object_key(space, &sk.object_key(space, o.id, 0), &o, 0, Some(share));
        assert_eq!(crate::object_header(&bytes), Some((space, 0, Some(share))));
        assert_eq!(sealer.open_object(space, &dek, &bytes).unwrap(), o, "chi ha la chiave dello spazio");
        let (back, g, c) = sealer.open_object_keys(space, &bytes, &|id, g, c| (c == Some(share)).then(|| sk.object_key(space, id, g))).unwrap();
        assert_eq!((back, g, c), (o.clone(), 0, Some(share)));
        assert!(sealer.open_object_keys(space, &bytes, &|id, g, _| Some(dek.object_key(space, id, g))).is_err());
        // Uno dello spazio, generazione 3.
        let mut p = doc(&["Scritto da Anna."]);
        p.id = Uuid::now_v7();
        let bytes = sealer.seal_object_as(space, &dek, &p, 3, None);
        assert_eq!(crate::object_header(&bytes), Some((space, 3, None)));
        let k = dek.object_key(space, p.id, 3);
        let (back, g, _) = sealer.open_object_keys(space, &bytes, &|_, g, _| (g == 3).then(|| k.clone())).unwrap();
        assert_eq!((back, g), (p.clone(), 3));
        // Le immagini, con chiavi date.
        let img = sk.image_key(space, "abc");
        let sealed = sealer.seal_media_key(space, &img, "abc", b"PNG...");
        let wrapped = sealer.wrap_media_key(space, &sk.names_key(space), "abc", &sealed);
        let (name, got) = sealer.unwrap_media_key(space, &sk.names_key(space), &wrapped).unwrap();
        assert_eq!(sealer.open_media_key(space, &img, &name, &got).unwrap(), b"PNG...");
        assert!(sealer.unwrap_media(space, &dek, &wrapped).is_none(), "non con i nomi dello spazio");
    }

    /// Objects, history and media stay sealed in the trash and return home as they are, while
    /// a plain space keeps content in clear; a store without the keys refuses them with
    /// [`StoreError::Locked`].
    #[test]
    fn cestino_cronologia_immagini() {
        let (d, store, space, _dek) = setup();
        let mut o = doc(&["Il segreto del faro."]);
        store.write_object(space, &mut o).unwrap();
        // Il cestino (in chiaro) e uno spazio normale.
        let trash = Uuid::now_v7();
        let plain = Uuid::now_v7();
        for (id, kind) in [(trash, SpaceKind::Trash), (plain, SpaceKind::Normal)] {
            store
                .write_space_meta(&SpaceMeta {
                    format: 1,
                    id,
                    name: "x".into(),
                    owner: Uuid::nil(),
                    root_order: vec![],
                    kind,
                    trash: vec![],
                    members: vec![],
                    grants: vec![],
                    ai: Default::default(),
                    cifratura: None,
                })
                .unwrap();
        }
        // Nel cestino resta cifrato con le chiavi del suo spazio.
        let mut read = store.read_object(space, o.id).unwrap().object;
        store.write_object(trash, &mut read).unwrap();
        store.delete_object(space, o.id).unwrap();
        let tpath = store.object_path(trash, o.id);
        assert!(!has(&tpath, "faro"));
        let back = Store::open(store.root()).unwrap();
        assert!(matches!(back.read_object(trash, o.id), Err(StoreError::Locked { space: s }) if s == space));
        let t = store.read_object(trash, o.id).unwrap();
        assert_eq!(t.sealed, Some(space));
        // E torna a casa così.
        let mut home = t.object;
        store.write_object(space, &mut home).unwrap();
        assert_eq!(store.read_object(space, o.id).unwrap().object, o);
        // In uno spazio normale si scrive in chiaro.
        let mut copy = doc(&["Testo in chiaro."]);
        store.write_object(plain, &mut copy).unwrap();
        assert!(has(&store.object_path(plain, copy.id), "Testo in chiaro."));

        // Cronologia.
        let blocks = o.body.clone().unwrap();
        let rev = Revision {
            rev: Uuid::now_v7(),
            at: "2026-11-15T10:00:00Z".into(),
            by: vec![],
            kind: RevisionKind::Version,
            name: Some("Prima stesura segreta".into()),
            note: None,
            type_key: o.type_key.clone(),
            fields: o.fields.clone(),
            rel: Default::default(),
            blocks: blocks.iter().map(|b| b.hash()).collect(),
            words: 4,
            changed: 0,
            da: None,
        };
        store.append_revision(space, o.id, &rev, &blocks).unwrap();
        let hdir = store.history_dir(space, o.id);
        for f in ["revisions.jsonl", "blocks.jsonl"] {
            assert!(!has(&hdir.join(f), "faro") && !has(&hdir.join(f), "segreta") && !has(&hdir.join(f), "lettera"), "{f}");
        }
        assert_eq!(store.read_revisions(space, o.id).unwrap(), vec![rev.clone()]);
        let wanted = rev.blocks.iter().copied().collect();
        assert_eq!(store.read_history_blocks(space, o.id, &wanted).unwrap().len(), 1);
        store.rewrite_revisions(space, o.id, std::slice::from_ref(&rev)).unwrap();
        assert!(!has(&hdir.join("revisions.jsonl"), "segreta"));
        assert_eq!(store.read_revisions(space, o.id).unwrap(), vec![rev]);
        assert!(matches!(back.read_revisions(space, o.id), Err(StoreError::Locked { .. })));

        // Immagini.
        let png = {
            let mut v = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
            v.extend(3u32.to_be_bytes());
            v.extend(2u32.to_be_bytes());
            v.extend([8, 2, 0, 0, 0]);
            v.extend(b"pixel segreti");
            v
        };
        let info = store.put_media(space, &png).unwrap().unwrap();
        let name = info.src.strip_prefix("media/").unwrap().to_owned();
        let mpath = store.media_path(space, &name).unwrap();
        assert!(!has(&mpath, "PNG") && !has(&mpath, "pixel"));
        assert_eq!(store.read_media(space, &name).unwrap().unwrap().1, png);
        assert!(matches!(back.read_media(space, &name), Err(StoreError::Locked { .. })));
        // Nel cestino resta cifrata; in uno spazio normale si scrive in chiaro.
        assert!(store.copy_media(space, trash, &name).unwrap());
        assert!(!has(&store.media_path(trash, &name).unwrap(), "pixel"));
        assert_eq!(store.read_media(trash, &name).unwrap().unwrap().1, png);
        assert!(store.copy_media(space, plain, &name).unwrap());
        assert!(has(&store.media_path(plain, &name).unwrap(), "pixel"));
        drop(d);
    }
}

#[cfg(test)]
mod chiave_cambiata {
    use cs_model::{Block, Object, Segment};
    use uuid::Uuid;

    use super::Sealer;

    /// Una chiave nuova per lo stesso spazio (21 dicembre 2026): il sigillatore che aveva aperto
    /// lo spazio con la vecchia sigilla con la nuova, e chi ha solo la nuova apre tutto. Prima
    /// usava la vecchia rimasta in memoria (anche per le parti non cambiate, già sigillate).
    #[test]
    fn con_una_chiave_nuova_si_sigilla_con_quella() {
        let (_kr, mk, _) = cs_crypto::Keyring::create("una password lunga").unwrap();
        let space = Uuid::now_v7();
        let (_, old) = cs_crypto::SpaceSlots::create(space, &mk, Uuid::now_v7());
        let (_, new) = cs_crypto::SpaceSlots::create(space, &mk, Uuid::now_v7());
        let mut o = Object::with_body("capitolo");
        o.fields.insert("titolo".into(), "La lettera".into());
        o.body = Some(vec![Block::paragraph(vec![Segment::text("Cara Anna,")])]);

        let sealer = Sealer::new();
        let _ = sealer.seal_object(space, &old, &o);
        let _ = sealer.seal_space_text(space, &old, "nome", "Romanzo");
        let old_media_name = sealer.media_server_name(space, &old, "foto.png");

        let sealed = sealer.seal_object(space, &new, &o);
        let name = sealer.seal_space_text(space, &new, "nome", "Romanzo");
        let media = sealer.seal_media(space, &new, "foto.png", b"immagine");

        let other = Sealer::new();
        assert!(other.open_object(space, &new, &sealed).is_ok());
        assert_eq!(other.open_space_text(space, &new, "nome", &name).as_deref(), Some("Romanzo"));
        assert_eq!(other.open_media(space, &new, "foto.png", &media).as_deref(), Some(&b"immagine"[..]));
        assert_ne!(sealer.media_server_name(space, &new, "foto.png"), old_media_name);
        assert_eq!(sealer.media_server_name(space, &new, "foto.png"), other.media_server_name(space, &new, "foto.png"));
        // E la vecchia non apre più ciò che è sigillato con la nuova.
        assert!(Sealer::new().open_object(space, &old, &sealed).is_err());
    }
}
