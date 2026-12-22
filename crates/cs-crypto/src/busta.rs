//! Envelopes: ciphertext with XChaCha20-Poly1305, a random 192-bit nonce and **associated
//! data** that says where the envelope lives (space, object, part). An envelope copied
//! elsewhere doesn't open.
//!
//! Two forms: [`Envelope`] for the JSON (`{"n": …, "c": …}` in base64) and the binary blobs
//! ([`seal_blob`], [`open_blob`]) for images and cache snapshots.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{b64, random, CryptoError, Key, Result};

/// Length of the nonce (XChaCha20).
const NONCE: usize = 24;
/// Length of the Poly1305 tag.
const TAG: usize = 16;

/// The first four bytes of an encrypted blob (version 1).
pub const BLOB_MAGIC: &[u8; 4] = b"SCB1";

/// The associated data of an envelope: domain and format version, space, object (or none),
/// part (for example a block's id, «meta», «nome», «indice», «immagine»).
///
/// The encoding uses fixed or prefixed lengths, so two different places never give the same
/// bytes.
pub fn aad(space: Uuid, object: Option<Uuid>, part: &str) -> Vec<u8> {
    let mut v = Vec::with_capacity(24 + 33 + 4 + part.len());
    v.extend_from_slice(b"scrivistorie/busta/1\0");
    v.extend_from_slice(space.as_bytes());
    match object {
        Some(o) => {
            v.push(1);
            v.extend_from_slice(o.as_bytes());
        }
        None => v.push(0),
    }
    // Le parti sono etichette e id: una più lunga di 4 GiB è un errore di programmazione, e
    // troncarne la lunghezza renderebbe ambigui i dati associati.
    let len = u32::try_from(part.len()).expect("parte dei dati associati troppo lunga");
    v.extend_from_slice(&len.to_be_bytes());
    v.extend_from_slice(part.as_bytes());
    v
}

/// The cipher for a key.
///
/// Builds the XChaCha20-Poly1305 cipher from `key`; cheap, so it's constructed per call.
fn cipher(key: &Key) -> XChaCha20Poly1305 {
    XChaCha20Poly1305::new(key.bytes().into())
}

/// Encrypts with XChaCha20-Poly1305 (panics only on unreasonable input).
///
/// Encrypts `plain` under the given `nonce` and associated data. The AEAD failure path is
/// unreachable for any reasonable plaintext length, hence the `expect`.
fn seal_raw(key: &Key, nonce: &[u8; NONCE], aad: &[u8], plain: &[u8]) -> Vec<u8> {
    cipher(key)
        .encrypt(&XNonce::from(*nonce), Payload { msg: plain, aad })
        .expect("XChaCha20-Poly1305 cifra qualunque lunghezza ragionevole")
}

/// Decrypts and validates, returning `Tampered` on any failure.
///
/// A wrong nonce length, ciphertext shorter than the tag, or a failed authentication tag is
/// [`CryptoError::Tampered`]; the recovered plaintext is zeroized.
fn open_raw(key: &Key, nonce: &[u8], aad: &[u8], ct: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    if nonce.len() != NONCE || ct.len() < TAG {
        return Err(CryptoError::Tampered);
    }
    let nonce = XNonce::try_from(nonce).map_err(|_| CryptoError::Tampered)?;
    cipher(key)
        .decrypt(&nonce, Payload { msg: ct, aad })
        .map(Zeroizing::new)
        .map_err(|_| CryptoError::Tampered)
}

/// An envelope in JSON: a nonce and the ciphertext, with the tag appended, both base64.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope {
    /// The nonce (24 bytes).
    #[serde(rename = "n", with = "b64")]
    pub nonce: Vec<u8>,
    /// The ciphertext with the tag appended.
    #[serde(rename = "c", with = "b64")]
    pub ciphertext: Vec<u8>,
}

/// Formats the value for `Debug`.
impl std::fmt::Debug for Envelope {
    /// Formats the envelope without exposing its contents.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Envelope({} byte)", self.ciphertext.len())
    }
}

impl Envelope {
    /// Encrypts `plain` for the place `aad` (see [`aad`]).
    ///
    /// Draws a fresh random nonce for each call, so sealing the same text twice gives
    /// different envelope bytes.
    pub fn seal(key: &Key, aad: &[u8], plain: &[u8]) -> Envelope {
        let nonce = random::<NONCE>();
        Envelope { nonce: nonce.to_vec(), ciphertext: seal_raw(key, &nonce, aad, plain) }
    }

    /// Encrypts a value as JSON.
    ///
    /// Serializes `value` (panics only if it isn't serializable) and seals the bytes.
    pub fn seal_json<T: Serialize>(key: &Key, aad: &[u8], value: &T) -> Envelope {
        let plain = Zeroizing::new(serde_json::to_vec(value).expect("un valore serializzabile"));
        Envelope::seal(key, aad, &plain)
    }

    /// Opens the envelope; the plaintext is zeroized when no longer needed.
    ///
    /// Errors with [`CryptoError::Tampered`] when it doesn't open for this key and `aad`.
    pub fn open(&self, key: &Key, aad: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        open_raw(key, &self.nonce, aad, &self.ciphertext)
    }

    /// Opens an envelope that contains JSON.
    ///
    /// Opens then parses the JSON into `T`; a parse failure is [`CryptoError::Tampered`].
    pub fn open_json<T: serde::de::DeserializeOwned>(&self, key: &Key, aad: &[u8]) -> Result<T> {
        let plain = self.open(key, aad)?;
        serde_json::from_slice(&plain).map_err(|_| CryptoError::Tampered)
    }

    /// Opens an envelope that contains UTF-8 text.
    ///
    /// Opens then interprets the bytes as UTF-8 (returned zeroized); invalid UTF-8 is
    /// [`CryptoError::Tampered`].
    pub fn open_string(&self, key: &Key, aad: &[u8]) -> Result<Zeroizing<String>> {
        let plain = self.open(key, aad)?;
        std::str::from_utf8(&plain).map(|s| Zeroizing::new(s.to_owned())).map_err(|_| CryptoError::Tampered)
    }

    /// The fingerprint of the ciphertext (BLAKE3), to spot conflicts without decrypting:
    /// it only changes if the envelope has been rewritten.
    ///
    /// Hashes the nonce and the ciphertext; two envelopes with the same fingerprint are the
    /// same encrypted bytes.
    pub fn fingerprint(&self) -> String {
        let mut h = blake3::Hasher::new();
        h.update(&self.nonce);
        h.update(&self.ciphertext);
        h.finalize().to_hex().to_string()
    }
}

/// Encrypts a binary blob: `SCB1`, nonce, ciphertext and tag.
///
/// Packs the [`BLOB_MAGIC`] prefix, a fresh nonce and the sealed bytes into one vector,
/// framed for [`open_blob`].
pub fn seal_blob(key: &Key, aad: &[u8], plain: &[u8]) -> Vec<u8> {
    let nonce = random::<NONCE>();
    let ct = seal_raw(key, &nonce, aad, plain);
    let mut out = Vec::with_capacity(4 + NONCE + ct.len());
    out.extend_from_slice(BLOB_MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    out
}

/// Opens a blob from [`seal_blob`].
///
/// Rejects a blob that's too short ([`CryptoError::Tampered`]) or without the
/// `SCB1` marker ([`CryptoError::Format`]); the rest goes through `open_raw`. The
/// plaintext is zeroized.
pub fn open_blob(key: &Key, aad: &[u8], blob: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    if blob.len() < 4 + NONCE + TAG {
        return Err(CryptoError::Tampered);
    }
    if &blob[..4] != BLOB_MAGIC {
        return Err(CryptoError::Format(cs_i18n::tr!("crypto-non-blob-cifrato-scrivistorie")));
    }
    open_raw(key, &blob[4..4 + NONCE], aad, &blob[4 + NONCE..])
}
