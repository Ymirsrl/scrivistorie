//! Il portachiavi (`<dati>/portachiavi.json`, uno per utente): la chiave principale (MK)
//! cifrata due volte, con la password (Argon2id) e con la chiave di recupero (HKDF).
//!
//! Cambiare la password o rigenerare la chiave di recupero riscrive solo questo file: gli
//! spazi restano come sono, perché sono cifrati con la MK, che non cambia. Il file viaggia
//! con la sincronizzazione: il server lo conserva senza poterlo aprire.

use std::path::Path;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{aad, CryptoError, Envelope, KdfParams, Key, MasterKey, PublicKey, RecoveryKey, Result, UserKeys};

/// The name of the file in the data folder.
pub const KEYRING_FILE: &str = "portachiavi.json";

/// The version of the file format.
const FORMAT: u32 = 1;

/// The keyring: the master key (MK) double-encrypted, with the password and the recovery key.
///
/// Changing the password or regenerating the recovery key rewrites only this file: the
/// spaces stay as they are, because they are encrypted with the MK, which never changes.
/// The file travels with the synchronization; the server keeps it without being able to
/// open it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keyring {
    /// The format of the file ([`FORMAT`]); other values are rejected when reading.
    pub formato: u32,
    /// Identifies the keyring in the slots of the spaces.
    pub id: Uuid,
    /// Argon2id of the password (salt and parameters).
    pub kdf: KdfParams,
    /// The MK encrypted with the key derived from the password.
    pub password: Envelope,
    /// The MK encrypted with the recovery key.
    pub recupero: Envelope,
    /// The X-Wing key pair for sharing.
    pub coppia: KeyPairEntry,
    /// Authentication of the whole file (30 November 2026): BLAKE3 with a key derived from
    /// the MK, computed on the file without this field. Each envelope protects itself, but
    /// does not say whether the whole file is the one written by whoever holds the MK: a
    /// server could send one with the same id and unreadable envelopes (or different
    /// parameters), and the app would install it in place of the good one. Without the MK it
    /// cannot be forged. Old files do not have it: they take it on the first open
    /// ([`Keyring::seal`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mac: Option<String>,
    /// Grows by one at every change (password, recovery key), and is covered by the `mac`: an
    /// authentic but older keyring than the one held (the server resending the one with the
    /// old password) is recognized and not taken (30 November 2026). Old files do not have it
    /// (0).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub versione: u64,
}

/// Returns whether a value is zero (for skipping the `versione` field when serializing).
fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// The largest keyring one reads (from a file or the server): a real one weighs a few KB,
/// so this is a generous safety bound against absurd input.
pub const MAX_KEYRING_BYTES: usize = 1024 * 1024;

/// The key pair in the keyring: the public key in clear, the private seed encrypted with the
/// MK.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyPairEntry {
    /// The algorithm of the pair (`x-wing`).
    pub alg: String,
    /// The public key, in clear.
    pub pubblica: PublicKey,
    /// The private seed, sealed with the MK under the pair's AAD.
    pub privata: Envelope,
}

/// Authenticated-encryption binding for the key pair slot.
///
/// The AAD for [`KeyPairEntry::privata`]: binds the envelope to the keyring `id` and the
/// `portachiavi/coppia` label.
fn aad_pair(id: Uuid) -> Vec<u8> {
    aad(id, None, "portachiavi/coppia")
}

/// Authenticated-encryption binding for the password envelope.
///
/// Binds [`Keyring::password`] to the keyring `id` and the `portachiavi/password` label.
fn aad_password(id: Uuid) -> Vec<u8> {
    aad(id, None, "portachiavi/password")
}

/// Authenticated-encryption binding for the recovery envelope.
///
/// Binds [`Keyring::recupero`] to the keyring `id` and the `portachiavi/recupero` label.
fn aad_recovery(id: Uuid) -> Vec<u8> {
    aad(id, None, "portachiavi/recupero")
}

impl Keyring {
    /// Creates a new keyring: a fresh master key (MK) and the recovery key to show once.
    ///
    /// Derives the password with fresh Argon2id parameters, seals the MK under the password
    /// and the recovery keys, generates an X-Wing key pair and authenticates the whole file.
    /// Errors when the password is empty. Returns the keyring together with the master key
    /// and the recovery key (the caller shows the latter once).
    pub fn create(password: &str) -> Result<(Keyring, MasterKey, RecoveryKey)> {
        if password.is_empty() {
            return Err(CryptoError::Format(cs_i18n::tr!("crypto-serve-password")));
        }
        let id = Uuid::now_v7();
        let mk = MasterKey(Key::random());
        let recovery = RecoveryKey::random();
        let kdf = KdfParams::new();
        let kek = kdf.derive(&crate::chiavi::nfc(password))?;
        let pair = UserKeys::generate();
        let mut keyring = Keyring {
            formato: FORMAT,
            id,
            password: Envelope::seal(&kek, &aad_password(id), mk.0.bytes()),
            recupero: Envelope::seal(&recovery.key(), &aad_recovery(id), mk.0.bytes()),
            coppia: KeyPairEntry {
                alg: "x-wing".into(),
                pubblica: pair.public().clone(),
                privata: Envelope::seal(&mk.0, &aad_pair(id), pair.seed()),
            },
            kdf,
            mac: None,
            versione: 0,
        };
        keyring.seal(&mk);
        Ok((keyring, mk, recovery))
    }

    /// The BLAKE3 authenticator of the whole file (minus the `mac` field), keyed by the MK.
    ///
    /// Hashes the serialized keyring with the `mac` field removed, under a key derived from
    /// the MK (and the keyring id); the plaintext is cloned for the computation. The call
    /// panics if the keyring does not serialize, which is not expected.
    fn mac_of(&self, mk: &MasterKey) -> blake3::Hash {
        let mut plain = self.clone();
        plain.mac = None;
        let bytes = serde_json::to_vec(&plain).expect("il portachiavi si serializza");
        let key = mk.0.derive(self.id.as_bytes(), "scrivistorie 1 portachiavi mac");
        blake3::keyed_hash(key.bytes(), &bytes)
    }

    /// Authenticates the file with the MK; the modifying functions here call it themselves.
    ///
    /// Recomputes and stores the `mac` after every change (creation, password, recovery
    /// key), keeping the file tied to whoever holds the MK.
    pub fn seal(&mut self, mk: &MasterKey) {
        self.mac = Some(self.mac_of(mk).to_hex().to_string());
    }

    /// Whether the file is the one written by whoever holds this MK (envelopes, parameters
    /// and public key included).
    ///
    /// Compares the stored `mac` with [`Keyring::mac_of`] in constant time. Without a `mac`
    /// (an old file, or one the server stripped) the answer is `false`.
    pub fn verify(&self, mk: &MasterKey) -> bool {
        // `blake3::Hash` si confronta a tempo costante.
        self.mac.as_deref().and_then(|m| blake3::Hash::from_hex(m).ok()).is_some_and(|m| m == self.mac_of(mk))
    }

    /// Unlocks the keyring with the password, returning the master key.
    ///
    /// Derives the KEK with the stored KDF parameters (after NFC-normalizing the password)
    /// and opens the password envelope. A wrong password or a tampered envelope answers
    /// [`CryptoError::WrongPassword`].
    pub fn unlock(&self, password: &str) -> Result<MasterKey> {
        crate::chiavi::with_nfc(password, |pw| {
            let kek = self.kdf.derive(pw)?;
            let plain = self.password.open(&kek, &aad_password(self.id)).map_err(|_| CryptoError::WrongPassword)?;
            Ok(MasterKey(Key::from_slice(&plain)?))
        })
    }

    /// Unlocks the keyring with the recovery key (then pick a new password with
    /// [`Keyring::change_password`]).
    ///
    /// Opens the recovery envelope directly with the recovery key; a non-matching key (or a
    /// tampered envelope) answers [`CryptoError::WrongPassword`].
    pub fn unlock_with_recovery(&self, recovery: &RecoveryKey) -> Result<MasterKey> {
        let plain = self.recupero.open(&recovery.key(), &aad_recovery(self.id)).map_err(|_| CryptoError::WrongPassword)?;
        Ok(MasterKey(Key::from_slice(&plain)?))
    }

    /// The public key to publish on the server so others can share with us.
    ///
    /// Reads [`KeyPairEntry::pubblica`] without needing the MK.
    pub fn public_key(&self) -> &PublicKey {
        &self.coppia.pubblica
    }

    /// The user key pair (requires the MK); verifies the private key matches the public one
    /// stored in the file.
    ///
    /// Opens the private-seed envelope with the MK and rebuilds the pair; a seed of the
    /// wrong length, or one whose public half differs from `coppia.pubblica`, answers
    /// [`CryptoError::Tampered`].
    pub fn user_keys(&self, mk: &MasterKey) -> Result<UserKeys> {
        let seed = self.coppia.privata.open(&mk.0, &aad_pair(self.id))?;
        let seed: zeroize::Zeroizing<[u8; 32]> = zeroize::Zeroizing::new(seed.as_slice().try_into().map_err(|_| CryptoError::Tampered)?);
        let keys = UserKeys::from_seed(*seed);
        if keys.public() != &self.coppia.pubblica {
            return Err(CryptoError::Tampered);
        }
        Ok(keys)
    }

    /// Sets a new password (with a fresh salt). Requires the MK, i.e. an open keyring.
    ///
    /// Re-derives with new Argon2id parameters and re-seals the password envelope, bumps the
    /// version and re-authenticates. Errors when the password is empty.
    pub fn change_password(&mut self, mk: &MasterKey, new_password: &str) -> Result<()> {
        if new_password.is_empty() {
            return Err(CryptoError::Format(cs_i18n::tr!("crypto-serve-password")));
        }
        let kdf = KdfParams::new();
        let kek = kdf.derive(&crate::chiavi::nfc(new_password))?;
        self.password = Envelope::seal(&kek, &aad_password(self.id), mk.0.bytes());
        self.kdf = kdf;
        self.versione += 1;
        self.seal(mk);
        Ok(())
    }

    /// Changes the password knowing the current one, returning the master key.
    ///
    /// Convenience over [`Keyring::unlock`] + [`Keyring::change_password`]: a wrong `old`
    /// password fails before anything is written, and the caller gets the MK back for the
    /// follow-up operations.
    pub fn change_password_from(&mut self, old: &str, new_password: &str) -> Result<MasterKey> {
        let mk = self.unlock(old)?;
        self.change_password(&mk, new_password)?;
        Ok(mk)
    }

    /// A new recovery key (the old one stops working), returned to the caller.
    ///
    /// Re-seals the recovery envelope with a fresh random key, bumps the version and
    /// re-authenticates; the old recovery key no longer unlocks the file.
    pub fn new_recovery(&mut self, mk: &MasterKey) -> RecoveryKey {
        let recovery = RecoveryKey::random();
        self.recupero = Envelope::seal(&recovery.key(), &aad_recovery(self.id), mk.0.bytes());
        self.versione += 1;
        self.seal(mk);
        recovery
    }

    /// Parses a keyring from JSON, with the checks.
    ///
    /// Rejects oversized input (more than [`MAX_KEYRING_BYTES`]), an unknown format or key
    /// algorithm, an invalid public key or invalid KDF parameters. Malformed JSON gives a
    /// `Format` error naming `portachiavi`.
    pub fn from_json(text: &str) -> Result<Keyring> {
        if text.len() > MAX_KEYRING_BYTES {
            return Err(CryptoError::Format(cs_i18n::tr!("crypto-portachiavi-troppo-grande")));
        }
        let k: Keyring = serde_json::from_str(text).map_err(|e| CryptoError::Format(format!("portachiavi: {e}")))?;
        PublicKey::from_bytes(k.coppia.pubblica.bytes())?;
        if k.formato != FORMAT {
            return Err(CryptoError::Format(cs_i18n::tr!("crypto-portachiavi-formato-sconosciuto", v0 = k.formato)));
        }
        k.kdf.check()?;
        if k.coppia.alg != "x-wing" {
            return Err(CryptoError::Format(cs_i18n::tr!("crypto-portachiavi-coppia-sconosciuta", v0 = k.coppia.alg)));
        }
        Ok(k)
    }

    /// Serializes the keyring to pretty JSON.
    ///
    /// The inverse of [`Keyring::from_json`]; panics only if serialization fails, which is
    /// not expected.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("il portachiavi si serializza")
    }

    /// Loads the keyring from `path`, if it exists.
    ///
    /// `Ok(None)` when there is no file; an oversized (checked before reading) or malformed
    /// file is an error. Other read errors propagate.
    pub fn load(path: &Path) -> Result<Option<Keyring>> {
        if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_KEYRING_BYTES as u64) {
            return Err(CryptoError::Format(cs_i18n::tr!("crypto-portachiavi-troppo-grande")));
        }
        match std::fs::read_to_string(path) {
            Ok(t) => Keyring::from_json(&t).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Writes the keyring via a fresh 0600 temporary file and rename, never a half-written
    /// file ([`crate::write_secret`]).
    ///
    /// The parent folder is created if missing; the write is atomic on the same filesystem.
    pub fn save(&self, path: &Path) -> Result<()> {
        crate::write_secret(path, self.to_json().as_bytes())?;
        Ok(())
    }
}
