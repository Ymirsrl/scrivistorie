//! Signatures: who wrote what. Each person has a **hybrid** signing key — ML-DSA-65
//! (FIPS 204, against quantum computers) together with Ed25519 (in case a flaw were found
//! in ML-DSA): a signature holds only if both hold.
//!
//! The key isn't stored: it's derived from the keyring's master key (HKDF, two labels), so
//! every computer that opens the same keyring has the same signing key, and it changes when
//! the keyring does (like the X-Wing pair).
//!
//! Formats:
//! - public key: Ed25519 (32 bytes) ‖ ML-DSA-65 (1952 bytes) = 1984 bytes;
//! - signature: Ed25519 (64 bytes) ‖ ML-DSA-65 (3309 bytes) = 3373 bytes;
//! - signed message: `"scrivistorie 1 firma\0" ‖ context ‖ "\0" ‖ data`, with ML-DSA
//!   context `"scrivistorie"` (domain separation: a signature for one use doesn't hold for
//!   another). ML-DSA is in the deterministic variant.

use ed25519_dalek::Signer as _;
use ml_dsa::{EncodedSignature, EncodedVerifyingKey, Keypair as _, MlDsa65};
use zeroize::Zeroizing;

use crate::recupero::crockford_groups;
use crate::{CryptoError, MasterKey, Result};

/// Length of the Ed25519 public key.
const ED_PUB: usize = 32;
/// Length of an Ed25519 signature.
const ED_SIG: usize = 64;
/// Length of a signing public key.
pub const SIGNING_PUBLIC_LEN: usize = ED_PUB + 1952;
/// Length of a signature.
pub const SIGNATURE_LEN: usize = ED_SIG + 3309;
/// The algorithm's name, as published.
pub const SIGNING_ALG: &str = "ml-dsa-65+ed25519";
/// The ML-DSA context (domain separation).
const ML_CTX: &[u8] = b"scrivistorie";

/// The signed message: the domain prefix, the context, a separator and the data.
///
/// Builds `"scrivistorie 1 firma\0" ‖ context ‖ "\0" ‖ data`, the exact bytes both signing
/// and verification run over.
fn message(context: &str, data: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(24 + context.len() + data.len());
    m.extend_from_slice(b"scrivistorie 1 firma\0");
    m.extend_from_slice(context.as_bytes());
    m.push(0);
    m.extend_from_slice(data);
    m
}

/// A person's (private) signing key: an ML-DSA-65 key and an Ed25519 key, used together.
pub struct SigningKey {
    /// The ML-DSA-65 signing key.
    ml: ml_dsa::SigningKey<MlDsa65>,
    /// The Ed25519 signing key.
    ed: ed25519_dalek::SigningKey,
}

/// Formats the value for `Debug`.
impl std::fmt::Debug for SigningKey {
    /// Formats the key showing only its public part.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SigningKey({})", self.public().fingerprint())
    }
}

impl SigningKey {
    /// A fresh random seed (for a key that doesn't come from the keyring: the one that signs
    /// a server's standard bundle).
    ///
    /// 64 random bytes from the OS (`random`); panics only if the OS provides none.
    pub fn generate_seed() -> Zeroizing<[u8; 64]> {
        Zeroizing::new(crate::random::<64>())
    }

    /// From the 64 seed bytes: 32 for ML-DSA, 32 for Ed25519.
    ///
    /// Splits the seed in two halves — first 32 bytes for ML-DSA, last 32 for Ed25519 —
    /// and builds both keys. The ML-DSA seed buffer is zeroized afterwards.
    pub fn from_seed(seed: &[u8; 64]) -> SigningKey {
        let mut ml_seed = ml_dsa::B32::default();
        ml_seed.copy_from_slice(&seed[..32]);
        let mut ed_seed = Zeroizing::new([0u8; 32]);
        ed_seed.copy_from_slice(&seed[32..]);
        let key = SigningKey { ml: ml_dsa::SigningKey::from_seed(&ml_seed), ed: ed25519_dalek::SigningKey::from_bytes(&ed_seed) };
        zeroize::Zeroize::zeroize(ml_seed.as_mut_slice());
        key
    }

    /// The signing-key seed of whoever holds this keyring.
    ///
    /// Derives the 64 seed bytes from the master key with two HKDF labels (one per
    /// algorithm), so it's deterministic for a given keyring and unrecoverable without it.
    pub fn seed_from_master(mk: &MasterKey) -> Zeroizing<[u8; 64]> {
        let mut seed = Zeroizing::new([0u8; 64]);
        seed[..32].copy_from_slice(mk.key().derive(b"", "scrivistorie 1 firma ml-dsa-65").bytes());
        seed[32..].copy_from_slice(mk.key().derive(b"", "scrivistorie 1 firma ed25519").bytes());
        seed
    }

    /// The signing key of whoever holds this keyring.
    ///
    /// Builds the key from the master's derived seed (see `seed_from_master`).
    pub fn from_master(mk: &MasterKey) -> SigningKey {
        SigningKey::from_seed(&Self::seed_from_master(mk))
    }

    /// The public signing key: the Ed25519 verifying key followed by the ML-DSA-65 one,
    /// in the published order.
    pub fn public(&self) -> SigningPublicKey {
        let mut b = Vec::with_capacity(SIGNING_PUBLIC_LEN);
        b.extend_from_slice(self.ed.verifying_key().as_bytes());
        b.extend_from_slice(self.ml.verifying_key().encode().as_slice());
        SigningPublicKey(b)
    }

    /// Signs `data` for the use `context`.
    ///
    /// Signs the domain-separated message with both keys and concatenates the Ed25519 and
    /// ML-DSA-65 signatures. Never fails (the ML-DSA context is short); the ML-DSA variant
    /// is deterministic, so the same message and key always give the same signature.
    pub fn sign(&self, context: &str, data: &[u8]) -> Vec<u8> {
        let m = message(context, data);
        let mut out = Vec::with_capacity(SIGNATURE_LEN);
        out.extend_from_slice(&self.ed.sign(&m).to_bytes());
        let sig = self.ml.expanded_key().sign_deterministic(&m, ML_CTX).expect("contesto corto: la firma riesce");
        out.extend_from_slice(sig.encode().as_slice());
        out
    }
}

/// A public signing key: the Ed25519 verifying key followed by the ML-DSA-65 one.
#[derive(Clone, PartialEq, Eq)]
pub struct SigningPublicKey(Vec<u8>);

/// Formats the value for `Debug`.
impl std::fmt::Debug for SigningPublicKey {
    /// Formats the key showing only its fingerprint.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SigningPublicKey({})", self.fingerprint())
    }
}

impl SigningPublicKey {
    /// Builds a public key from bytes, checking the length and both parts.
    ///
    /// Requires exactly [`SIGNING_PUBLIC_LEN`] bytes and a valid Ed25519 verifying key in
    /// the first 32 bytes (the ML-DSA half is checked at verification); otherwise
    /// [`CryptoError::Format`]. The bytes are copied.
    pub fn from_bytes(b: &[u8]) -> Result<SigningPublicKey> {
        if b.len() != SIGNING_PUBLIC_LEN {
            return Err(CryptoError::Format(cs_i18n::tr!("crypto-chiave-firma-lunghezza-sbagliata")));
        }
        let ed: [u8; ED_PUB] = b[..ED_PUB].try_into().expect("lunghezza controllata");
        ed25519_dalek::VerifyingKey::from_bytes(&ed).map_err(|_| CryptoError::Format(cs_i18n::tr!("crypto-chiave-firma-non-valida")))?;
        Ok(SigningPublicKey(b.to_vec()))
    }

    /// The raw key bytes.
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    /// The fingerprint to compare by voice (like the X-Wing key's, with another domain):
    /// 10 groups of 4 characters.
    pub fn fingerprint(&self) -> String {
        let mut h = blake3::Hasher::new();
        h.update(b"scrivistorie/impronta-firma/1\0");
        h.update(&self.0);
        crockford_groups(h.finalize().as_bytes(), 40)
    }

    /// Whether the signature holds (both parts) for `data` and the use `context`.
    ///
    /// Rejects a signature of the wrong length, then verifies the Ed25519 half strictly and
    /// the ML-DSA-65 half with the domain context; both must pass for the whole signature
    /// to hold. Never panics on malformed input — a parse failure is just `false`.
    pub fn verify(&self, context: &str, data: &[u8], signature: &[u8]) -> bool {
        if signature.len() != SIGNATURE_LEN {
            return false;
        }
        let m = message(context, data);
        let ed_ok = (|| {
            let key = ed25519_dalek::VerifyingKey::from_bytes(&self.0[..ED_PUB].try_into().ok()?).ok()?;
            let sig = ed25519_dalek::Signature::from_bytes(&signature[..ED_SIG].try_into().ok()?);
            key.verify_strict(&m, &sig).ok()
        })()
        .is_some();
        let ml_ok = (|| {
            let enc = EncodedVerifyingKey::<MlDsa65>::try_from(&self.0[ED_PUB..]).ok()?;
            let key = ml_dsa::VerifyingKey::<MlDsa65>::decode(&enc);
            let enc_sig = EncodedSignature::<MlDsa65>::try_from(&signature[ED_SIG..]).ok()?;
            let sig = ml_dsa::Signature::<MlDsa65>::decode(&enc_sig)?;
            key.verify_with_context(&m, ML_CTX, &sig).then_some(())
        })()
        .is_some();
        ed_ok && ml_ok
    }
}

