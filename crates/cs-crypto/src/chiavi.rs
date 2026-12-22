//! Chiavi: il tipo [`Key`] (256 bit, azzerata quando si butta, mai stampata), Argon2id per le
//! password ([`KdfParams`]) e le sottochiavi di uno spazio ([`SpaceKeys`], HKDF-SHA256).

use hkdf::Hkdf;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use uuid::Uuid;
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::{b64, random, CryptoError, Result};

/// A 256-bit key.
///
/// It is compared in constant time (security review of 30 November 2026, B2), as are
/// [`MasterKey`], [`SpaceKey`], [`ShareKey`] and [`ObjectKey`], which wrap it. The bytes are
/// zeroed when the value is dropped ([`Zeroize`] / [`ZeroizeOnDrop`]) and [`Debug`] printing
/// only ever shows `Key(***)`, never the raw bytes.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct Key([u8; 32]);

impl PartialEq for Key {
    /// Compares two keys in constant time, without leaking their value.
    ///
    /// Uses [`subtle::ConstantTimeEq`], so the running time does not depend on how many bytes
    /// match. Because [`Key`] derives [`Clone`], this is the comparison the derived
    /// `PartialEq` of the wrapper key types ([`MasterKey`], [`SpaceKey`], …) uses.
    fn eq(&self, other: &Key) -> bool {
        use subtle::ConstantTimeEq;
        self.0.ct_eq(&other.0).into()
    }
}

impl Eq for Key {}

impl std::fmt::Debug for Key {
    /// Formats the key without revealing its value.
    ///
    /// Always prints `Key(***)`, so keys can safely appear in logs, dumps and error messages;
    /// the raw bytes are never serialized through [`Debug`].
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(***)")
    }
}

impl Key {
    /// A random key from the crate's secure RNG (32 fresh bytes).
    pub fn random() -> Key {
        Key(random())
    }

    /// Wraps the given 32 bytes into a [`Key`].
    ///
    /// Takes ownership of the array as-is; no validation or copying happens here, so the
    /// caller is responsible for the provenance of the bytes.
    pub fn from_bytes(b: [u8; 32]) -> Key {
        Key(b)
    }

    /// Builds a [`Key`] from a slice, failing if it is not exactly 32 bytes.
    ///
    /// Used to restore keys from decrypted envelopes and open share keys; a wrong-length input
    /// answers [`CryptoError::Tampered`].
    pub(crate) fn from_slice(b: &[u8]) -> Result<Key> {
        let arr: [u8; 32] = b.try_into().map_err(|_| CryptoError::Tampered)?;
        Ok(Key(arr))
    }

    /// The raw 32 bytes of the key (a reference; the bytes are not copied out).
    pub fn bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Derives a subkey with HKDF-SHA256: `salt` binds the key to a place (the space),
    /// `label` to a use; different labels yield independent keys.
    ///
    /// Deterministic: the same key, salt and label always produce the same subkey, so derived
    /// keys never need to be stored. `label` is used as the HKDF info; for binary labels use
    /// [`Key::derive_info`].
    pub fn derive(&self, salt: &[u8], label: &str) -> Key {
        self.derive_info(salt, label.as_bytes())
    }

    /// Like [`Key::derive`], but with an arbitrary byte label.
    ///
    /// Used internally to mix extra domain data (ids, generations, fixed label prefixes) into
    /// the derived key. The HKDF expansion to 32 bytes can never fail (hence the `expect`);
    /// the output buffer is zeroed before returning.
    pub(crate) fn derive_info(&self, salt: &[u8], info: &[u8]) -> Key {
        let hk = Hkdf::<Sha256>::new(Some(salt), &self.0);
        let mut out = [0u8; 32];
        hk.expand(info, &mut out).expect("32 byte sono sempre ammessi");
        let key = Key(out);
        out.zeroize();
        key
    }
}

/// The master key of the keyring (MK): it encrypts the keys of the spaces.
///
/// Wraps a [`Key`] held in memory; it is produced when a keyring is created or unlocked and
/// is sealed (with a password or a recovery key) inside the keyring file. Like every wrapping
/// type here it derives [`PartialEq`] in constant time and never prints its value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MasterKey(pub(crate) Key);

impl MasterKey {
    /// The underlying [`Key`].
    pub fn key(&self) -> &Key {
        &self.0
    }
}

/// The key of a space (DEK): the root from which the subkeys of the space are derived.
///
/// Wraps a [`Key`]. All the cryptography of one space — text, media, names, fingerprints and
/// the index — derives from it via [`SpaceKey::subkeys`]; per-object and per-share keys come
/// from [`SpaceKey::object_key`] and [`SpaceKey::share_key`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceKey(pub(crate) Key);

impl SpaceKey {
    /// The underlying [`Key`].
    pub fn key(&self) -> &Key {
        &self.0
    }

    /// From 32 bytes: a space's sync key in clear, kept on the computer (see
    /// `docs/sincronizzazione.md`).
    ///
    /// This is the form stored for syncing between computers; the bytes are owned directly
    /// (no copy, no zeroing happens here).
    pub fn from_bytes(b: [u8; 32]) -> SpaceKey {
        SpaceKey(Key(b))
    }

    /// The key of an object, derived and never stored. `generation` changes when someone's
    /// access is removed (new key, object re-encrypted).
    ///
    /// The derivation binds space, object and generation, so the same object id under another
    /// space or generation yields a different key; see the free [`object_key`] function.
    pub fn object_key(&self, space: Uuid, object: Uuid, generation: u32) -> ObjectKey {
        object_key(&self.0, space, object, generation)
    }

    /// The key of an image (from the name of its file).
    ///
    /// Derives from the space root and the file name, so an image can be decrypted by anyone
    /// holding the space key, without any extra key stored next to the file.
    pub fn image_key(&self, space: Uuid, name: &str) -> Key {
        image_key(&self.0, space, name)
    }

    /// The key of a document share (phase 10.8b, `docs/condivisione.md`): recipients get it
    /// for themselves, and with it encrypt what they create (comments, children, images).
    /// Whoever has the space key recomputes it from the share id.
    ///
    /// Deterministic from the space and share ids, so it never needs to be stored: the space
    /// owner re-derives it and seals it for each recipient ([`ShareKey::seal_for`]).
    pub fn share_key(&self, space: Uuid, share: Uuid) -> ShareKey {
        let mut info = b"scrivistorie 1 condivisione".to_vec();
        info.extend_from_slice(share.as_bytes());
        ShareKey(self.0.derive_info(space.as_bytes(), &info))
    }

    /// The subkeys for the space `space`.
    ///
    /// Derives the five single-purpose [`SpaceKeys`] (text, media, names, fingerprints,
    /// index) from this key and the space id, each under its own label.
    pub fn subkeys(&self, space: Uuid) -> SpaceKeys {
        let d = |label: &str| self.0.derive(space.as_bytes(), label);
        SpaceKeys {
            testo: d("scrivistorie 1 testo"),
            media: d("scrivistorie 1 media"),
            nomi: d("scrivistorie 1 nomi"),
            impronte: d("scrivistorie 1 impronte"),
            indice: d("scrivistorie 1 indice"),
        }
    }
}

/// Derives the [`ObjectKey`] of an object from the root key of a space.
///
/// The HKDF info mixes the object id and the generation into `scrivistorie 1 oggetto`, bound
/// to the space id as the salt; shared by [`SpaceKey::object_key`] and
/// [`ShareKey::object_key`].
fn object_key(root: &Key, space: Uuid, object: Uuid, generation: u32) -> ObjectKey {
    let mut info = b"scrivistorie 1 oggetto".to_vec();
    info.extend_from_slice(object.as_bytes());
    info.extend_from_slice(&generation.to_be_bytes());
    ObjectKey(root.derive_info(space.as_bytes(), &info))
}

/// Derives the image key for a file name from the root key of a space.
///
/// The HKDF info mixes the file name into `scrivistorie 1 immagine`, bound to the space id as
/// the salt; shared by [`SpaceKey::image_key`] and [`ShareKey::image_key`].
fn image_key(root: &Key, space: Uuid, name: &str) -> Key {
    let mut info = b"scrivistorie 1 immagine".to_vec();
    info.extend_from_slice(name.as_bytes());
    root.derive_info(space.as_bytes(), &info)
}

/// The key of a document share ([`SpaceKey::share_key`]): the keys of the objects and images
/// that the document recipients create come from it, just as the keys of the space come from
/// its own key.
///
/// It is sealed for each recipient bound to space, share and person
/// ([`ShareKey::seal_for`] / [`ShareKey::open_shared`]) and hands out the object keys in the
/// share file ([`ShareKey::wrap_object_key`] / [`ShareKey::unwrap_object_key`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareKey(pub(crate) Key);

impl ShareKey {
    /// The underlying [`Key`].
    pub fn key(&self) -> &Key {
        &self.0
    }

    /// Wraps the given 32 bytes into a [`ShareKey`].
    ///
    /// Used when a share envelope opens to a plain 32-byte key. No validation or zeroing
    /// happens here.
    pub fn from_bytes(b: [u8; 32]) -> ShareKey {
        ShareKey(Key(b))
    }

    /// The key of an object, derived from the share key with the given generation.
    ///
    /// Same derivation domain as the space-rooted one ([`object_key`]), so the documents a
    /// recipient creates are encrypted under keys the space owner can also derive (through
    /// [`SpaceKey::share_key`]).
    pub fn object_key(&self, space: Uuid, object: Uuid, generation: u32) -> ObjectKey {
        object_key(&self.0, space, object, generation)
    }

    /// The key of an image (from the name of its file).
    ///
    /// Equivalent to [`SpaceKey::image_key`] but derived from the share key, for the images
    /// attached by the document recipients.
    pub fn image_key(&self, space: Uuid, name: &str) -> Key {
        image_key(&self.0, space, name)
    }

    /// The key for the names of images sent by the document recipients (the name on the
    /// server and the name envelope on the computer).
    ///
    /// Same label as the space's `nomi` subkey ([`SpaceKeys::nomi`]) but another root, so a
    /// different key: whoever has the space key gets it by re-deriving the share key first
    /// ([`SpaceKey::share_key`]).
    pub fn names_key(&self, space: Uuid) -> Key {
        self.0.derive(space.as_bytes(), "scrivistorie 1 nomi")
    }

    /// The key sealed for a person, bound to space, share and person.
    ///
    /// Encrypts this share key to the recipient's public key; the associated data
    /// ([`ShareKey::aad_for`]) binds the envelope to the space, share and user, so it cannot
    /// be replayed for another context. This is how a document share is granted.
    pub fn seal_for(&self, to: &crate::PublicKey, space: Uuid, share: Uuid, user: Uuid) -> crate::Result<crate::SharedEnvelope> {
        crate::SharedEnvelope::seal(to, &Self::aad_for(space, share, user), self.0.bytes())
    }

    /// Opens a share key received from someone.
    ///
    /// Decrypts `env` with the caller's [`crate::UserKeys`], checking the same space/share/user
    /// binding used by [`ShareKey::seal_for`]; a tampered, replayed or wrongly bound envelope
    /// fails to open.
    pub fn open_shared(keys: &crate::UserKeys, env: &crate::SharedEnvelope, space: Uuid, share: Uuid, user: Uuid) -> crate::Result<ShareKey> {
        let plain = keys.open(&Self::aad_for(space, share, user), env)?;
        Key::from_slice(&plain).map(ShareKey)
    }

    /// The associated data binding the envelope to space, share and person.
    ///
    /// Shared by [`ShareKey::seal_for`] and [`ShareKey::open_shared`] so that both sides agree
    /// on the context (`condivisione/{share}/{user}` under the space id).
    fn aad_for(space: Uuid, share: Uuid, user: Uuid) -> Vec<u8> {
        crate::aad(space, None, &format!("condivisione/{share}/{user}"))
    }

    /// The key of an object (of the given `generation`) sealed for whoever holds this share
    /// key: this is how object keys are handed out in the share file.
    ///
    /// The envelope is bound to space, object and generation ([`crate::aad`] with
    /// `chiave/{generation}`); the counterpart is [`ShareKey::unwrap_object_key`].
    pub fn wrap_object_key(&self, space: Uuid, object: Uuid, generation: u32, key: &ObjectKey) -> crate::Envelope {
        crate::Envelope::seal(&self.0, &crate::aad(space, Some(object), &format!("chiave/{generation}")), key.0.bytes())
    }

    /// Opens a sealed [`ObjectKey`] produced by [`ShareKey::wrap_object_key`].
    ///
    /// Requires the same space, object and generation the envelope was sealed with; the
    /// decrypted 32 bytes become an [`ObjectKey`]. This is how the recipient side reads the
    /// documents of a share.
    pub fn unwrap_object_key(&self, space: Uuid, object: Uuid, generation: u32, env: &crate::Envelope) -> crate::Result<ObjectKey> {
        let plain = env.open(&self.0, &crate::aad(space, Some(object), &format!("chiave/{generation}")))?;
        Key::from_slice(&plain).map(ObjectKey)
    }
}

/// The key of an object: it encrypts its blocks, the `meta` envelopes, the comments and the
/// proposals. It is shared on its own, without the space key.
///
/// Derived from the space or share root ([`SpaceKey::object_key`], [`ShareKey::object_key`])
/// or received sealed from someone else ([`ObjectKey::seal_for`] / [`ObjectKey::open_shared`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectKey(pub(crate) Key);

impl ObjectKey {
    /// The underlying [`Key`].
    pub fn key(&self) -> &Key {
        &self.0
    }

    /// Wraps an existing [`Key`] into an [`ObjectKey`].
    ///
    /// Used when a key already comes as a plain [`Key`] (derived or unwrapped elsewhere) and
    /// only needs the [`ObjectKey`] type.
    pub fn from_key(key: Key) -> ObjectKey {
        ObjectKey(key)
    }

    /// The key sealed for a person (sharing a document): bound to space, object,
    /// generation and person.
    ///
    /// Encrypts this object key to the recipient's public key; the associated data
    /// ([`ObjectKey::aad_for`]) prevents the envelope from being used for another object,
    /// generation or person.
    pub fn seal_for(
        &self,
        to: &crate::PublicKey,
        space: Uuid,
        object: Uuid,
        generation: u32,
        user: Uuid,
    ) -> crate::Result<crate::SharedEnvelope> {
        crate::SharedEnvelope::seal(to, &Self::aad_for(space, object, generation, user), self.0.bytes())
    }

    /// Opens a key received from someone.
    ///
    /// Decrypts `env` with the caller's [`crate::UserKeys`] under the same space/object/
    /// generation/user binding used by [`ObjectKey::seal_for`] and returns the [`ObjectKey`].
    pub fn open_shared(
        keys: &crate::UserKeys,
        env: &crate::SharedEnvelope,
        space: Uuid,
        object: Uuid,
        generation: u32,
        user: Uuid,
    ) -> crate::Result<ObjectKey> {
        let plain = keys.open(&Self::aad_for(space, object, generation, user), env)?;
        Key::from_slice(&plain).map(ObjectKey)
    }

    /// The associated data binding the envelope to space, object, generation and person.
    ///
    /// The context string is `chiave/{generation}/{user}` under the space id with the object
    /// id; used by both [`ObjectKey::seal_for`] and [`ObjectKey::open_shared`].
    fn aad_for(space: Uuid, object: Uuid, generation: u32, user: Uuid) -> Vec<u8> {
        crate::aad(space, Some(object), &format!("chiave/{generation}/{user}"))
    }
}

/// The subkeys of a space, one per use.
///
/// Derived together from the space root ([`SpaceKey::subkeys`]); keeping the uses separate
/// means a compromise of one use (say the image names) does not expose the others.
#[derive(Debug)]
pub struct SpaceKeys {
    /// Blocks, fields, title, relations, comments, proposals, space name.
    pub testo: Key,
    /// The images.
    pub media: Key,
    /// The image file names (BLAKE3 keyed with the content).
    pub nomi: Key,
    /// Fingerprints in the history and for deduplication.
    pub impronte: Key,
    /// The encrypted snapshot of the cache.
    pub indice: Key,
}

impl SpaceKeys {
    /// The file name of an image: BLAKE3 with `nomi` over the plain content. Two equal images
    /// get the same name (a single file), but the name reveals nothing about the content.
    ///
    /// Content-addressed and keyed: equal content always maps to the same (deterministic)
    /// name, yet the name leaks nothing without the `nomi` key.
    pub fn media_name(&self, plain: &[u8]) -> String {
        blake3::keyed_hash(self.nomi.bytes(), plain).to_hex().to_string()
    }

    /// A keyed fingerprint (history, deduplication).
    ///
    /// BLAKE3 keyed with [`SpaceKeys::impronte`] over the plain content: deterministic, but
    /// unguessable without the key, so identical documents can be matched without revealing
    /// their content.
    pub fn fingerprint(&self, plain: &[u8]) -> String {
        blake3::keyed_hash(self.impronte.bytes(), plain).to_hex().to_string()
    }
}

/// Argon2id parameters, saved next to what they protect (they can be raised over time).
///
/// Serialized and deserialized — the salt through the `b64` module — and validated against
/// [`KdfParams::check`] when read back from a file, so weak or absurdly expensive settings
/// are rejected. [`Debug`] and [`Default`] are provided:
/// [`Debug`] omits the salt, [`Default`] produces fresh random parameters.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KdfParams {
    /// Always `argon2id`.
    pub alg: String,
    /// Memory in KiB.
    pub memoria_kib: u32,
    /// The number of passes (cost parameter `t`).
    pub passaggi: u32,
    /// The number of threads (parallelism `p`).
    pub thread: u32,
    /// The per-key random salt.
    #[serde(with = "b64")]
    pub sale: Vec<u8>,
}

impl std::fmt::Debug for KdfParams {
    /// Formats the Argon2id parameters without the salt.
    ///
    /// Prints `argon2id(m=… KiB, t=…, p=…)` so the cost settings can appear in logs; the
    /// salt (not a secret) is left out.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "argon2id(m={} KiB, t={}, p={})", self.memoria_kib, self.passaggi, self.thread)
    }
}

/// The minimum length of a keyring password, in characters.
///
/// This crate does not enforce it (the tests use short passwords to run fast): the code that
/// asks the user for the password (the app, `cs-web`) checks it with this constant.
pub const MIN_PASSWORD: usize = 10;

/// Normalizes a password to NFC form so the same key derives on any system or keyboard.
///
/// A password typed with decomposed accents must unlock the same key everywhere; the
/// normalized string is returned zeroing-on-drop so the plain password does not linger in
/// memory.
pub(crate) fn nfc(password: &str) -> zeroize::Zeroizing<String> {
    use unicode_normalization::UnicodeNormalization;
    zeroize::Zeroizing::new(password.nfc().collect())
}

/// Opens with the password in NFC; if it is not the right password and the written password
/// was not NFC, it also tries the original form (a keyring or slot from before November 2026).
///
/// Keeps older keyrings that were sealed with the unnormalized password working, while new
/// ones are always opened through NFC.
pub(crate) fn with_nfc<T>(password: &str, open: impl Fn(&str) -> Result<T>) -> Result<T> {
    let n = nfc(password);
    match open(&n) {
        Err(CryptoError::WrongPassword) if n.as_str() != password => open(password),
        r => r,
    }
}

/// Default values: 64 MiB, 3 passes, 1 thread (like SiYuan). In tests: 1 MiB.
const DEFAULT_MEMORY_KIB: u32 = if cfg!(test) { 1024 } else { 64 * 1024 };
/// See [`DEFAULT_MEMORY_KIB`].
const DEFAULT_PASSES: u32 = 3;

/// Limits for parameters read from a file: nothing too weak (below the 19 MiB OWASP
/// recommends for Argon2id; 1 MiB in tests) nor so heavy it blocks the app. The parameters
/// also arrive from the server (keyring, “password” slot), which cannot weaken them (the
/// envelope would not open) but could inflate them: since 30 November 2026 at most 256 MiB,
/// 8 passes and 4 threads (before 1 GiB, 16 and 16; the ones in use are 64 MiB, 3 and 1).
const MIN_MEMORY_KIB: u32 = if cfg!(test) { 1024 } else { 19 * 1024 };
/// See [`MIN_MEMORY_KIB`].
const MAX_MEMORY_KIB: u32 = 256 * 1024;
/// See [`MIN_MEMORY_KIB`].
const MAX_PASSES: u32 = 8;
/// See [`MIN_MEMORY_KIB`].
const MAX_THREADS: u32 = 4;

impl KdfParams {
    /// New parameters with a random salt and the default Argon2id values.
    ///
    /// The salt is 16 fresh bytes from the crate's secure RNG; the cost follows
    /// [`DEFAULT_MEMORY_KIB`] and [`DEFAULT_PASSES`] with 1 thread.
    pub fn new() -> KdfParams {
        KdfParams {
            alg: "argon2id".into(),
            memoria_kib: DEFAULT_MEMORY_KIB,
            passaggi: DEFAULT_PASSES,
            thread: 1,
            sale: random::<16>().to_vec(),
        }
    }

    /// Validates parameters read from a file against the allowed limits.
    ///
    /// Rejects a non-`argon2id` algorithm, a memory outside the min/max window, passes or
    /// threads outside `1..=MAX`, and a salt whose length is not 16–64 bytes; the failures are
    /// [`CryptoError::Format`] with a translated message. Panics on nothing.
    pub fn check(&self) -> Result<()> {
        let bad = |m: &str| Err(CryptoError::Format(cs_i18n::tr!("crypto-parametri-argon2id", m = m)));
        if self.alg != "argon2id" {
            return bad(&cs_i18n::tr!("crypto-algoritmo-sconosciuto"));
        }
        if !(MIN_MEMORY_KIB..=MAX_MEMORY_KIB).contains(&self.memoria_kib) {
            return bad(&cs_i18n::tr!("crypto-memoria-fuori-dai-limiti"));
        }
        if !(1..=MAX_PASSES).contains(&self.passaggi) || !(1..=MAX_THREADS).contains(&self.thread) {
            return bad(&cs_i18n::tr!("crypto-passaggi-thread-fuori-dai-limiti"));
        }
        if !(16..=64).contains(&self.sale.len()) {
            return bad(&cs_i18n::tr!("crypto-sale-lunghezza-sbagliata"));
        }
        Ok(())
    }

    /// Derives the key from a password (Argon2id), deliberately slow (hundreds of ms).
    ///
    /// Validates the parameters first, then hashes `password` into 32 bytes; the output buffer
    /// is zeroed before returning. Errors ([`CryptoError::Format`]) come from invalid
    /// parameters or a hashing failure; a wrong password still derives a key — the failure
    /// appears later, when the key fails to decrypt.
    pub fn derive(&self, password: &str) -> Result<Key> {
        self.check()?;
        let params = argon2::Params::new(self.memoria_kib, self.passaggi, self.thread, Some(32))
            .map_err(|e| CryptoError::Format(cs_i18n::tr!("crypto-parametri-argon2id-2", e = e)))?;
        let argon = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
        let mut out = [0u8; 32];
        argon
            .hash_password_into(password.as_bytes(), &self.sale, &mut out)
            .map_err(|e| CryptoError::Format(format!("Argon2id: {e}")))?;
        let key = Key(out);
        out.zeroize();
        Ok(key)
    }
}

impl Default for KdfParams {
    /// Default value: [`KdfParams::new`] with a random salt.
    ///
    /// A fresh [`KdfParams`] every time (the salt is always new), so this is meant for first
    /// creation — never reuse one saved instance verbatim for a key.
    fn default() -> Self {
        KdfParams::new()
    }
}
