//! Gli slot di uno spazio cifrato (in `space.json`, campo `cifratura`): la chiave dello spazio
//! (DEK) cifrata in più modi.
//!
//! - **portachiavi**: con la MK di un portachiavi (il modo normale);
//! - **password**: con una password dello spazio (facoltativa: per aprirlo su un computer
//!   senza il portachiavi);
//! - **utente**: per un'altra persona, con la sua chiave pubblica X-Wing (spazio condiviso).
//!
//! Gli slot di tipi che non conosciamo si conservano così come sono.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{aad, CryptoError, Envelope, KdfParams, Key, MasterKey, PublicKey, Result, SharedEnvelope, SpaceKey, UserKeys};

/// The format version of a `cifratura` block.
const FORMAT: u32 = 1;
/// The algorithm the envelopes use.
const ALG: &str = "xchacha20poly1305";

/// One slot: the space DEK, encrypted one way.
///
/// The fields depend on the type: `portachiavi` (with the keyring's [`MasterKey`]),
/// `password` (with Argon2id [`KdfParams`]) or `utente` (with X-Wing, for the person's
/// [`PublicKey`]). Unknown slot types keep their fields in `altro` and are preserved untouched.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    /// The type: `portachiavi`, `password`, `utente` (or an unknown one).
    pub tipo: String,
    /// The "keyring" slot: the id of the keyring.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub portachiavi: Option<Uuid>,
    /// The "password" slot: the Argon2id parameters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kdf: Option<KdfParams>,
    /// The sealed envelope carrying the encrypted DEK.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub busta: Option<Envelope>,
    /// The "user" slot: the person (and the X-Wing encapsulations below).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utente: Option<Uuid>,
    /// The encapsulated X-Wing KEM of a "user" slot (base64 in JSON).
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::b64::opt")]
    pub kem: Option<Vec<u8>>,
    /// Any field of an unknown slot, kept as it was read.
    #[serde(flatten)]
    pub altro: serde_json::Map<String, serde_json::Value>,
}

/// The `cifratura` field of `space.json`: the same DEK, encrypted in several ways.
///
/// The writer keeps exactly one slot per keyring, person or password; [`SpaceSlots::check`]
/// enforces that on read, so a tampered extra slot cannot hide the real one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpaceSlots {
    /// The format version (1).
    pub formato: u32,
    /// The AEAD algorithm (xchacha20poly1305).
    pub alg: String,
    /// The slots, one per keyring/person/password.
    pub slot: Vec<Slot>,
}

/// Authenticated-encryption binding for a keyring slot.
///
/// Domain-separates `space` + `keyring` with the `slot/portachiavi` label, so an envelope
/// cannot be moved between slots or between spaces.
fn aad_keyring(space: Uuid, keyring: Uuid) -> Vec<u8> {
    aad(space, Some(keyring), "slot/portachiavi")
}

/// Authenticated-encryption binding for a space-password slot.
///
/// Binds `space` with the `slot/password` label (there is exactly one password slot).
fn aad_password(space: Uuid) -> Vec<u8> {
    aad(space, None, "slot/password")
}

/// Authenticated-encryption binding for a user slot.
///
/// Binds `space` + `user` with the `slot/utente` label, so each person's slot is distinct.
fn aad_user(space: Uuid, user: Uuid) -> Vec<u8> {
    aad(space, Some(user), "slot/utente")
}

impl SpaceSlots {
    /// A new encrypted space: the DEK, with the keyring slot.
    ///
    /// Generates a fresh [`SpaceKey`], seals it for `mk` of `keyring` and returns the slots (to
    /// be written into `space.json`) together with the key. The key itself is never written down.
    pub fn create(space: Uuid, mk: &MasterKey, keyring: Uuid) -> (SpaceSlots, SpaceKey) {
        let dek = SpaceKey(Key::random());
        let mut slots = SpaceSlots { formato: FORMAT, alg: ALG.into(), slot: Vec::new() };
        slots.add_keyring(space, &dek, mk, keyring);
        (slots, dek)
    }

    /// Checks a `cifratura` read from a file. Rejects duplicate slots (two for the same
    /// keyring or person, two passwords): the real writer always keeps exactly one, and an
    /// extra one can only serve to hide the real one.
    ///
    /// Also validates the format version, the algorithm and the KDF parameters of every
    /// password slot. Unknown slot types are left alone.
    pub fn check(&self) -> Result<()> {
        if self.formato != FORMAT || self.alg != ALG {
            return Err(CryptoError::Format(cs_i18n::tr!("crypto-cifratura-formato-sconosciuto", v0 = self.formato, v1 = self.alg)));
        }
        let mut seen = std::collections::HashSet::new();
        for s in &self.slot {
            if let Some(k) = &s.kdf {
                k.check()?;
            }
            let who = match s.tipo.as_str() {
                "portachiavi" => s.portachiavi,
                "utente" => s.utente,
                "password" => None,
                _ => continue,
            };
            if !seen.insert((s.tipo.as_str(), who)) {
                return Err(CryptoError::Format(cs_i18n::tr!("crypto-slot-doppio", tipo = s.tipo.as_str())));
            }
        }
        Ok(())
    }

    /// The slots of a type, for a given keyring or person.
    ///
    /// The `keyring` filter applies to `portachiavi` slots, `user` to `utente` ones; a `None`
    /// filter matches every slot of that type.
    fn matching<'a>(&'a self, tipo: &'a str, keyring: Option<Uuid>, user: Option<Uuid>) -> impl Iterator<Item = &'a Slot> + 'a {
        self.slot
            .iter()
            .filter(move |s| s.tipo == tipo && (keyring.is_none() || s.portachiavi == keyring) && (user.is_none() || s.utente == user))
    }

    /// Adds (or replaces) the slot of a keyring.
    ///
    /// Removes any previous slot of the same keyring (e.g. after re-encrypting the DEK) and
    /// pushes a `portachiavi` slot sealing the DEK with `mk`.
    pub fn add_keyring(&mut self, space: Uuid, dek: &SpaceKey, mk: &MasterKey, keyring: Uuid) {
        self.slot.retain(|s| !(s.tipo == "portachiavi" && s.portachiavi == Some(keyring)));
        self.slot.push(Slot {
            tipo: "portachiavi".into(),
            portachiavi: Some(keyring),
            kdf: None,
            busta: Some(Envelope::seal(mk.key(), &aad_keyring(space, keyring), dek.key().bytes())),
            utente: None,
            kem: None,
            altro: Default::default(),
        });
    }

    /// Opens the space with a keyring.
    ///
    /// Tries the keyring's `portachiavi` slot(s) and opens the DEK envelope with `mk`. The last
    /// error wins: `Format` when there is no slot for this keyring at all, `Tampered` when the
    /// slot is malformed, otherwise the open error.
    pub fn open_with_keyring(&self, space: Uuid, mk: &MasterKey, keyring: Uuid) -> Result<SpaceKey> {
        let mut err = CryptoError::Format(cs_i18n::tr!("crypto-spazio-non-tuo-portachiavi"));
        for slot in self.matching("portachiavi", Some(keyring), None) {
            let Some(busta) = slot.busta.as_ref() else {
                err = CryptoError::Tampered;
                continue;
            };
            match busta.open(mk.key(), &aad_keyring(space, keyring)).and_then(|p| Key::from_slice(&p)) {
                Ok(k) => return Ok(SpaceKey(k)),
                Err(e) => err = e,
            }
        }
        Err(err)
    }

    /// A password for the space (replaces the one that was there).
    ///
    /// Derives a key from `password` with fresh Argon2id parameters, seals the DEK with it and
    /// stores the slot (the previous password slot is removed). `Format` for an empty password;
    /// the derivation itself can also fail.
    pub fn set_password(&mut self, space: Uuid, dek: &SpaceKey, password: &str) -> Result<()> {
        if password.is_empty() {
            return Err(CryptoError::Format(cs_i18n::tr!("crypto-serve-password")));
        }
        let kdf = KdfParams::new();
        let key = kdf.derive(&crate::chiavi::nfc(password))?;
        self.remove_password();
        self.slot.push(Slot {
            tipo: "password".into(),
            portachiavi: None,
            busta: Some(Envelope::seal(&key, &aad_password(space), dek.key().bytes())),
            kdf: Some(kdf),
            utente: None,
            kem: None,
            altro: Default::default(),
        });
        Ok(())
    }

    /// Shares the space with a person: the DEK wrapped for their public key.
    ///
    /// Seals the DEK with X-Wing for `public` and stores the `utente` slot (replacing an older
    /// one, if any). Removing access means a new DEK: see `docs/fase10-piano.md` §6.12.3.
    pub fn add_user(&mut self, space: Uuid, dek: &SpaceKey, user: Uuid, public: &PublicKey) -> Result<()> {
        let shared = SharedEnvelope::seal(public, &aad_user(space, user), dek.key().bytes())?;
        self.remove_user(user);
        self.slot.push(Slot {
            tipo: "utente".into(),
            portachiavi: None,
            kdf: None,
            busta: Some(shared.busta),
            utente: Some(user),
            kem: Some(shared.kem),
            altro: Default::default(),
        });
        Ok(())
    }

    /// Removes the slot of a person (replacing it later means a new DEK).
    ///
    /// Only the slot goes away; a former member's access is actually cut only with a new DEK
    /// (see the note on `docs/fase10-piano.md` §6.12.3).
    pub fn remove_user(&mut self, user: Uuid) {
        self.slot.retain(|s| !(s.tipo == "utente" && s.utente == Some(user)));
    }

    /// The people the space is shared with.
    ///
    /// The ids of every `utente` slot, in file order (duplicates cannot occur after
    /// [`SpaceSlots::check`]).
    pub fn users(&self) -> Vec<Uuid> {
        self.slot.iter().filter(|s| s.tipo == "utente").filter_map(|s| s.utente).collect()
    }

    /// Opens a space shared with us.
    ///
    /// Tries the `utente` slots of `user` and unwraps the DEK with [`UserKeys::open`]. `Format`
    /// when the space is not shared with `user`, `Tampered` when a matching slot is malformed,
    /// otherwise the open error.
    pub fn open_as_user(&self, space: Uuid, user: Uuid, keys: &UserKeys) -> Result<SpaceKey> {
        let mut err = CryptoError::Format(cs_i18n::tr!("crypto-spazio-non-condiviso-te"));
        for slot in self.matching("utente", None, Some(user)) {
            let (Some(kem), Some(busta)) = (&slot.kem, &slot.busta) else {
                err = CryptoError::Tampered;
                continue;
            };
            let env = SharedEnvelope { kem: kem.clone(), busta: busta.clone() };
            match keys.open(&aad_user(space, user), &env).and_then(|p| Key::from_slice(&p)) {
                Ok(k) => return Ok(SpaceKey(k)),
                Err(e) => err = e,
            }
        }
        Err(err)
    }

    /// Removes the space password.
    pub fn remove_password(&mut self) {
        self.slot.retain(|s| s.tipo != "password");
    }

    /// Whether the space has a password slot.
    pub fn has_password(&self) -> bool {
        self.slot.iter().any(|s| s.tipo == "password")
    }

    /// Opens the space with its password.
    ///
    /// Derives the key with the slot's parameters (on the NFC form of the password) and opens
    /// the DEK. Returns `WrongPassword` when there is no password slot or the password is wrong,
    /// `Tampered` when the slot is malformed, `Format` when its parameters are not valid.
    pub fn open_with_password(&self, space: Uuid, password: &str) -> Result<SpaceKey> {
        let mut err = CryptoError::WrongPassword;
        for slot in self.matching("password", None, None) {
            let (Some(kdf), Some(busta)) = (&slot.kdf, &slot.busta) else {
                err = CryptoError::Tampered;
                continue;
            };
            let opened = crate::chiavi::with_nfc(password, |pw| {
                let key = kdf.derive(pw)?;
                busta.open(&key, &aad_password(space)).map_err(|_| CryptoError::WrongPassword)
            });
            match opened {
                Ok(plain) => return Ok(SpaceKey(Key::from_slice(&plain)?)),
                Err(e) => err = e,
            }
        }
        Err(err)
    }
}
