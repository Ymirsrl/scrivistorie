//! Post-quantum sharing: each person has an **X-Wing** key pair (hybrid encapsulation
//! ML-KEM-768 + X25519, draft-connolly-cfrg-xwing-kem), with the private part in the
//! keyring. To give a key (of a space or an object) to someone, it is put in a
//! [`SharedEnvelope`]: X-Wing yields a shared secret, HKDF derives a key from it, and
//! XChaCha20-Poly1305 encrypts with the associated data of the place.
//!
//! Hybrid: it stays safe as long as one of the two holds (ML-KEM against quantum computers,
//! X25519 if a flaw were found in ML-KEM).

use serde::{Deserialize, Serialize};
use x_wing::{Decapsulator, DecapsulationKeyRejectNonContrib, EncapsulationKey, KeyExport, TryDecapsulate};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::recupero::crockford_groups;
use crate::{b64, random, CryptoError, Envelope, Key, Result};

/// Length of the X-Wing public key.
pub const PUBLIC_KEY_LEN: usize = x_wing::ENCAPSULATION_KEY_SIZE;
/// Length of the encapsulated text.
const KEM_LEN: usize = x_wing::CIPHERTEXT_SIZE;

/// An X-Wing public key (1216 bytes: ML-KEM-768 and X25519), serialized as a single base64
/// string.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct PublicKey(#[serde(with = "b64")] Vec<u8>);

/// Read from JSON, validated at once (security review of 30 November 2026, B1): a key with
/// the wrong length, or invalid, never even enters memory.
impl<'de> Deserialize<'de> for PublicKey {
    /// Deserializes the base64 key and validates it immediately.
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<PublicKey, D::Error> {
        let bytes: Vec<u8> = b64::deserialize(d)?;
        PublicKey::from_bytes(&bytes).map_err(serde::de::Error::custom)
    }
}

/// Formats the value for `Debug`.
impl std::fmt::Debug for PublicKey {
    /// Formats the key as `PublicKey(<fingerprint>)`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PublicKey({})", self.fingerprint())
    }
}

impl PublicKey {
    /// Builds a public key from bytes, checking the length and the X-Wing encapsulation key.
    ///
    /// Checks that `b` is exactly 1216 bytes and that X-Wing accepts it as an encapsulation
    /// key; otherwise [`CryptoError::Format`]. The bytes are copied.
    pub fn from_bytes(b: &[u8]) -> Result<PublicKey> {
        if b.len() != PUBLIC_KEY_LEN {
            return Err(CryptoError::Format(cs_i18n::tr!("crypto-chiave-pubblica-lunghezza-sbagliata")));
        }
        EncapsulationKey::try_from(b).map_err(|_| CryptoError::Format(cs_i18n::tr!("crypto-chiave-pubblica-non-valida")))?;
        Ok(PublicKey(b.to_vec()))
    }

    /// The raw key bytes.
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    /// The fingerprint to compare by voice: BLAKE3 of the key, 10 groups of 4 characters
    /// (200 bits, Crockford base32). Two people reading the same fingerprint have the same key.
    pub fn fingerprint(&self) -> String {
        let mut h = blake3::Hasher::new();
        h.update(b"scrivistorie/impronta/1\0");
        h.update(&self.0);
        crockford_groups(h.finalize().as_bytes(), 40)
    }

    /// The X-Wing encapsulation key, re-checked at use; [`CryptoError::Format`] if invalid.
    fn encapsulation_key(&self) -> Result<EncapsulationKey> {
        EncapsulationKey::try_from(self.0.as_slice()).map_err(|_| CryptoError::Format(cs_i18n::tr!("crypto-chiave-pubblica-non-valida")))
    }
}

/// One person's key pair: the private 32-byte seed and the public key. The private part is
/// zeroized on drop (the public key is exempt).
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct UserKeys {
    /// The private seed, the source of both the decapsulation key and the public key.
    seed: [u8; 32],
    /// The public key (not secret, so it isn't zeroized).
    #[zeroize(skip)]
    public: PublicKey,
}

/// Formats the value for `Debug`.
impl std::fmt::Debug for UserKeys {
    /// Formats the key pair showing only its public part.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "UserKeys({:?})", self.public)
    }
}

/// From the X-Wing shared secret to the envelope key.
///
/// Derives the envelope key from the shared secret with HKDF, domain-separated for
/// sharing; it's the key that seals the inner [`Envelope`].
fn shared_key(ss: &[u8]) -> Result<Key> {
    let k = Key::from_slice(ss)?;
    Ok(k.derive(b"scrivistorie/condivisione/1", "scrivistorie 1 condivisione"))
}

impl UserKeys {
    /// A fresh key pair, from operating-system random bytes. Panics only if the OS
    /// provides no random bytes (see `random`).
    pub fn generate() -> UserKeys {
        UserKeys::from_seed(random())
    }

    /// A key pair from a 32-byte seed: derives the X-Wing decapsulation key and the public
    /// key from it. Used by tests and by the keyring round-trip.
    pub(crate) fn from_seed(seed: [u8; 32]) -> UserKeys {
        let dk = DecapsulationKeyRejectNonContrib::from(seed);
        let public = PublicKey(dk.encapsulation_key().to_bytes().to_vec());
        UserKeys { seed, public }
    }

    /// The private seed.
    pub(crate) fn seed(&self) -> &[u8; 32] {
        &self.seed
    }

    /// The public key.
    pub fn public(&self) -> &PublicKey {
        &self.public
    }

    /// Opens an envelope sent to this person.
    ///
    /// Checks the encapsulate text's length (1120 bytes) and decapsulates it with X-Wing;
    /// any mismatch is [`CryptoError::Tampered`]. The inner envelope is opened with the
    /// derived key and the given associated data. The plaintext is zeroized when done.
    pub fn open(&self, aad: &[u8], env: &SharedEnvelope) -> Result<Zeroizing<Vec<u8>>> {
        if env.kem.len() != KEM_LEN {
            return Err(CryptoError::Tampered);
        }
        let ct = x_wing::Ciphertext::try_from(env.kem.as_slice()).map_err(|_| CryptoError::Tampered)?;
        let dk = DecapsulationKeyRejectNonContrib::from(self.seed);
        let ss = Zeroizing::new(dk.try_decapsulate(&ct).map_err(|_| CryptoError::Tampered)?);
        env.busta.open(&shared_key(&ss)?, aad)
    }
}

/// An envelope for one person: the text encapsulated with X-Wing (1120 bytes) and the
/// envelope encrypted with the key derived from it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedEnvelope {
    /// The X-Wing encapsulate text (1120 bytes, base64 in JSON).
    #[serde(with = "b64")]
    pub kem: Vec<u8>,
    /// The sealed payload, readable only by whoever holds the matching secret seed.
    pub busta: Envelope,
}

/// Formats the value for `Debug`.
impl std::fmt::Debug for SharedEnvelope {
    /// Formats the envelope showing only the inner sealed part.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SharedEnvelope({:?})", self.busta)
    }
}

impl SharedEnvelope {
    /// Encrypts `plain` for whoever holds the private key of `to`, for the place `aad`.
    ///
    /// Encapsulates a shared secret with `to`'s X-Wing key, derives the envelope key from
    /// it and seals `plain` with the associated data `aad`. Only a matching
    /// [`UserKeys::open`] can read the result.
    pub fn seal(to: &PublicKey, aad: &[u8], plain: &[u8]) -> Result<SharedEnvelope> {
        use x_wing::Encapsulate;
        let (ct, ss) = to.encapsulation_key()?.encapsulate();
        let ss = Zeroizing::new(ss);
        Ok(SharedEnvelope { kem: ct.to_vec(), busta: Envelope::seal(&shared_key(&ss)?, aad, plain) })
    }
}
