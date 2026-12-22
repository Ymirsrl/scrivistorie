//! The encryption of Scrivistorie's spaces (phase 10.4; the plan is in `docs/fase10-piano.md`
//! §6, the format in `docs/cifratura.md`).
//!
//! ```text
//! password ──Argon2id(salt)──▶ KEK ──┐
//! recovery key ──HKDF──▶ RK ─────────┼─ encrypt ▶ master key MK                (Keyring)
//!                                     │
//! MK ─encrypt▶ space key DEK                                                  (slot «keyring»)
//! space password ─Argon2id▶ ─encrypt▶ DEK                                     (slot «password»)
//! DEK ─HKDF▶ text · media · names · fingerprints · index                      (SpaceKeys)
//! DEK ─HKDF(object, generation)▶ object key                                   (ObjectKey)
//! X-Wing pair (ML-KEM-768 + X25519) in the keyring ─▶ envelope for one person (sharing)
//! MK ─HKDF▶ signing key (ML-DSA-65 + Ed25519) ─▶ who wrote what               (signatures)
//! ```
//!
//! It is pure Rust (RustCrypto and BLAKE3): XChaCha20-Poly1305 to encrypt, Argon2id for the
//! passwords, HKDF-SHA256 for the subkeys, keyed BLAKE3 for the names and fingerprints.
//! Keys are zeroized (`zeroize`) when no longer needed and are never printed.
//!
//! # Main building blocks
//!
//! - `Envelope` (and the `SCB1` blobs) seal a value for a place, bound to its associated
//!   data so an envelope can't be moved elsewhere;
//! - the key types (`Key`, `MasterKey`, `ObjectKey`, `ShareKey`, `SpaceKey`, `SpaceKeys`)
//!   drive the derivation hierarchy shown above;
//! - `slot` (`Slot`, `SpaceSlots`) stores how a space can be opened (keyring or password);
//! - `condivisione` (`PublicKey`, `SharedEnvelope`, `UserKeys`) shares a key with one
//!   person post-quantum (ML-KEM-768 + X25519);
//! - `firma` (`SigningKey`, `SigningPublicKey`) signs and verifies who wrote what
//!   (ML-DSA-65 + Ed25519);
//! - `portachiavi` (`Keyring`) and `recupero` (`RecoveryKey`) manage the keyring and the
//!   recovery key; `segreti` (`write_secret`) exposes how a secret value is written.
//!
//! It has no knowledge of files, objects and caches: it provides the bricks. The use inside
//! the spaces is phase 10.5. Across the workspace (core, web and sync layers) this crate is
//! the single crypto foundation: every space that is encrypted, every key that is shared,
//! and every signature that is verified goes through it.

mod busta;
mod chiavi;
mod condivisione;
mod firma;
mod portachiavi;
mod recupero;
mod segreti;
mod slot;

#[cfg(test)]
mod tests;

pub use busta::{aad, open_blob, seal_blob, Envelope, BLOB_MAGIC};
pub use chiavi::{KdfParams, Key, MasterKey, ObjectKey, ShareKey, SpaceKey, SpaceKeys, MIN_PASSWORD};
pub use condivisione::{PublicKey, SharedEnvelope, UserKeys};
pub use firma::{SigningKey, SigningPublicKey, SIGNATURE_LEN, SIGNING_ALG, SIGNING_PUBLIC_LEN};
pub use portachiavi::{KeyPairEntry, Keyring, KEYRING_FILE, MAX_KEYRING_BYTES};
pub use recupero::RecoveryKey;
pub use segreti::write_secret;
pub use slot::{Slot, SpaceSlots};

/// Errors of the encryption. Deliberately few: an attacker must not learn *why* an envelope
/// doesn't open.
#[derive(Debug, thiserror::Error)]
pub enum CryptoError {
    /// Wrong password (or recovery key).
    #[error("{}", cs_i18n::tr!("crypto-password-sbagliata"))]
    WrongPassword,
    /// An envelope that won't open: wrong key, changed or moved data.
    #[error("{}", cs_i18n::tr!("crypto-dati-cifrati-non-validi-manomessi"))]
    Tampered,
    /// A format we don't know, or malformed input.
    #[error("{}", cs_i18n::tr!("crypto-formato-non-valido", v0 = .0))]
    Format(String),
    /// The recovery key was written wrongly.
    #[error("{}", cs_i18n::tr!("crypto-chiave-recupero-non-valida", v0 = .0))]
    Recovery(String),
    /// An underlying I/O error.
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

/// The result of this crate's functions.
pub type Result<T> = std::result::Result<T, CryptoError>;

/// Random bytes from the operating system. Panics if the system provides none: without
/// random bytes nothing can be encrypted safely, and continuing with predictable bytes
/// would be worse (security review of 30 November 2026, B6: deliberate choice).
pub(crate) fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("il sistema operativo non dà byte casuali");
    b
}

/// Standard base64 (with `=` padding), for the JSON fields.
pub mod b64 {
    use base64::engine::general_purpose::STANDARD;
    use base64::Engine;
    use serde::{Deserialize, Deserializer, Serializer};

    /// Encodes bytes to standard base64.
    pub fn encode(b: &[u8]) -> String {
        STANDARD.encode(b)
    }

    /// Decodes standard base64, mapping errors to `CryptoError::Format`.
    pub fn decode(s: &str) -> Result<Vec<u8>, crate::CryptoError> {
        STANDARD.decode(s).map_err(|e| crate::CryptoError::Format(format!("base64: {e}")))
    }

    /// Serializes bytes as a base64 string (serde helper).
    pub fn serialize<S: Serializer>(b: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&encode(b))
    }

    /// Deserializes a base64 string into bytes (serde helper).
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let s = String::deserialize(d)?;
        decode(&s).map_err(serde::de::Error::custom)
    }

    /// For the optional fields.
    pub mod opt {
        use serde::{Deserialize, Deserializer, Serializer};

        /// Serializes optional bytes, or `null` when absent.
        pub fn serialize<S: Serializer>(b: &Option<Vec<u8>>, s: S) -> Result<S::Ok, S::Error> {
            match b {
                Some(b) => super::serialize(b, s),
                None => s.serialize_none(),
            }
        }

        /// Deserializes optional bytes from a base64 string or `null`.
        pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<u8>>, D::Error> {
            match Option::<String>::deserialize(d)? {
                Some(s) => super::decode(&s).map(Some).map_err(serde::de::Error::custom),
                None => Ok(None),
            }
        }
    }
}

/// The first bytes of an image as it travels to the sync server: the envelope of its name
/// on this computer, then the encrypted image (`docs/sincronizzazione.md`).
pub const MEDIA_NAME_MAGIC: &[u8; 4] = b"SCN1";

/// Splits the name envelope (JSON) from the encrypted image, in an `SCN1` file.
///
/// Returns `(name envelope, encrypted image)` after checking the magic and the envelope
/// length (a 4-byte big-endian prefix, capped at 4096); `None` for anything malformed.
pub fn split_media_name(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    if bytes.len() < 8 || &bytes[..4] != MEDIA_NAME_MAGIC {
        return None;
    }
    let len = u32::from_be_bytes(bytes[4..8].try_into().ok()?) as usize;
    if len > 4096 || bytes.len() < 8 + len {
        return None;
    }
    Some((&bytes[8..8 + len], &bytes[8 + len..]))
}
