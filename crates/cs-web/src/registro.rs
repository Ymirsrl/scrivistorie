//! The space register on the sync server (§6.8 of the plan, `docs/sincronizzazione.md`,
//! «Registro dello spazio»).
//!
//! The envelopes protect each file on its own: the server can't change their text nor move
//! them elsewhere. What they don't stop, though, is a **removal**, a **re-sent old version**,
//! or an **invented deletion**. The register closes that gap: a `registro.json` file with,
//! for each file of the space, the version and the fingerprint (BLAKE3 of the bytes on the
//! server), and a register version number that always grows. It lives in an envelope with a
//! key derived from the space's key: the server can't read it nor forge it.
//!
//! - **Who writes** (owner, editor, commenter) adds the files it sent to the register,
//!   after sending them (with `base`: if another computer just changed one, it receives its
//!   own and retries). The entries of others aren't touched: an entry is replaced only with
//!   a newer version.
//! - **Who receives** applies a change only if the register confirms it (same version, same
//!   fingerprint). A change newer than the register waits (usually the register arrives in
//!   the same round); one that contradicts the register (same version, another content) is an
//!   **alarm**. If the register says a file has a newer version than the one we have, that one
//!   is asked for, and not getting it is an alarm too.
//! - **Older register** than the one already seen: alarm, and the one already seen is kept.
//!
//! A server that shows everyone, from some point on, a frozen copy of the space (without
//! anyone's changes) isn't detectable in general: everyone sees a register consistent with
//! the files. The history (`history/…`) isn't in the register: revisions only get added,
//! and each one has its own envelope.

use std::collections::BTreeMap;

use cs_crypto::{Envelope, SpaceKey};
use cs_model::Uuid;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// The file's name on the server.
pub const FILE: &str = "registro.json";

/// After how long (seconds) a change the register doesn't confirm becomes an alarm.
pub const ATTESA_MAX: u64 = 24 * 3600;

/// The register's content (clear-text only inside the app, never on the server).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registro {
    /// Grows by one on every write.
    pub versione: u64,
    /// Server file key → version and fingerprint.
    pub file: BTreeMap<String, Voce>,
}

/// A file in the register.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Voce {
    /// The version on the server.
    pub rev: u64,
    /// BLAKE3 (hex) of the bytes on the server; empty: the file was deleted.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub impronta: String,
    /// Who signed this version (`firma.rs`): the receiver wants it signed by them, so the
    /// server can't strip the signature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub da: Option<Uuid>,
}

impl Voce {
    /// Whether the file was deleted (empty fingerprint).
    pub fn eliminato(&self) -> bool {
        self.impronta.is_empty()
    }
}

/// The register as it was last seen: the content and the `registro.json` rev it was read at.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Noto {
    /// The `registro.json` version on the server.
    pub rev: u64,
    /// The register content.
    pub dati: Registro,
}

/// A change that arrived but the register doesn't confirm yet: kept aside while waiting.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Attesa {
    /// The change's version.
    pub rev: u64,
    /// Since when (Unix seconds).
    pub dal: u64,
    /// Already reported with an alarm (so it isn't repeated).
    #[serde(default)]
    pub segnalata: bool,
}

/// A security warning: it stays until it's acknowledged («Ho visto»).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Allarme {
    /// When the alarm was raised (Unix seconds).
    pub il: u64,
    /// The alarm's message.
    pub messaggio: String,
}

/// Whether a key belongs in the register: everything except the history, the register
/// itself, and the sharing requests (`richieste/`, `documenti/richieste.rs`). Those are exempt from the register's checks.
pub fn nel_registro(key: &str) -> bool {
    key != FILE && !key.starts_with("history/") && !key.starts_with("richieste/")
}

/// The fingerprint of a file's bytes on the server: BLAKE3 in hex.
pub fn impronta(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// A fingerprint of the space key, to remember keys already seen (no going back to an old
/// key: see `sincro::apply_remote`).
///
/// A BLAKE3 hash in key-derivation mode, truncated to 32 hex chars; it identifies "which space key this
/// computer already synced this space with".
pub fn impronta_chiave(dek: &SpaceKey) -> String {
    let mut h = blake3::Hasher::new_derive_key("scrivistorie 1 impronta della chiave dello spazio");
    h.update(dek.key().bytes());
    h.finalize().to_hex()[..32].to_string()
}

/// The envelope key derived from the space key for the register (domain-separated from every
/// other use of the space key).
fn chiave(space: Uuid, dek: &SpaceKey) -> cs_crypto::Key {
    dek.key().derive(space.as_bytes(), "scrivistorie 1 registro")
}

/// The associated data for a register envelope: the space with the `"registro"` part, so a
/// register can't be moved to another space or another use.
fn aad(space: Uuid) -> Vec<u8> {
    cs_crypto::aad(space, None, "registro")
}

/// The on-server form: `{"formato": 1, "busta": …}`, sealed with the register key. Never
/// panics: a register always serializes.
pub fn chiudi(space: Uuid, dek: &SpaceKey, r: &Registro) -> Vec<u8> {
    let env = Envelope::seal_json(&chiave(space, dek), &aad(space), r);
    serde_json::to_vec(&json!({ "formato": 1, "busta": env })).expect("un registro serializzabile")
}

/// Opens a register from the server (`None`: doesn't open with this key, or tampered).
///
/// Requires the `formato` marker and a valid envelope that opens with this space's key and
/// associated data; anything else, including tampering, is `None`.
pub fn apri(space: Uuid, dek: &SpaceKey, bytes: &[u8]) -> Option<Registro> {
    let v: Value = serde_json::from_slice(bytes).ok()?;
    if v["formato"] != json!(1) {
        return None;
    }
    let env: Envelope = serde_json::from_value(v["busta"].clone()).ok()?;
    env.open_json(&chiave(space, dek), &aad(space)).ok()
}

/// What to do with an arriving change, according to the register.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Esito {
    /// Confirmed (or no register, or a file that isn't registered): apply it.
    Applica,
    /// Newer than the register: wait for the register to confirm it.
    Attendi,
    /// The register has a newer version: it will be asked for later.
    Dopo,
    /// Contradicts the register: don't apply, and raise the alarm.
    Allarme(String),
}

/// Decides what to do with an incoming change (empty fingerprint: a deletion).
///
/// Without a register, or for a key that isn't registered, it's applied. An entry with the
/// same version and fingerprint confirms it; the same version but a different state (one of
/// the two fingerprints empty) or a different content is an alarm; a registered version
/// newer than the change says to ask for the newer one later; anything newer than the
/// register's entry, or without an entry, waits.
pub fn decidi(reg: Option<&Registro>, key: &str, rev: u64, impronta: &str) -> Esito {
    let Some(reg) = reg else { return Esito::Applica };
    if !nel_registro(key) {
        return Esito::Applica;
    }
    match reg.file.get(key) {
        Some(e) if e.rev == rev => {
            if e.impronta == impronta {
                Esito::Applica
            } else if e.eliminato() || impronta.is_empty() {
                Esito::Allarme(cs_i18n::tr!("web-server-dice-ma-registro-dice", key = key, v1 = stato(impronta), v2 = stato(&e.impronta)))
            } else {
                Esito::Allarme(cs_i18n::tr!("web-contenuto-mandato-dal-server-non", key = key))
            }
        }
        Some(e) if e.rev > rev => Esito::Dopo,
        _ => Esito::Attendi,
    }
}

/// Human label of a file state (deleted or present), for the alarm messages.
fn stato(impronta: &str) -> String {
    if impronta.is_empty() {
        cs_i18n::tr!("web-file-eliminato")
    } else {
        cs_i18n::tr!("web-file-presente")
    }
}

/// An incoming register: accepted if it isn't older than the one already seen. `Err`: the
/// alarm message.
///
/// Rejects a register with a lower `versione` than the known one (older: alarm) and one
/// with the same `versione` but different content (the server sent two different
/// registers). Returns the new [`Noto`] on success.
pub fn accetta(noto: Option<&Noto>, rev: u64, nuovo: Registro) -> Result<Noto, String> {
    if let Some(n) = noto {
        if nuovo.versione < n.dati.versione {
            return Err(cs_i18n::tr!("web-server-ha-mandato-registro-dello", v0 = nuovo.versione, v1 = n.dati.versione));
        }
        if nuovo.versione == n.dati.versione && nuovo != n.dati {
            return Err(cs_i18n::tr!("web-server-ha-mandato-due-registri", v0 = nuovo.versione));
        }
    }
    Ok(Noto { rev, dati: nuovo })
}

/// The new register: the known one plus the files sent from here (an entry is replaced only
/// with a newer version).
///
/// Starts from the known register (or an empty one), inserts each sent file's entry unless
/// the known one is newer, and grows `versione` by one.
pub fn unisci(noto: Option<&Registro>, mandati: &BTreeMap<String, Voce>) -> Registro {
    let mut r = noto.cloned().unwrap_or_default();
    for (k, v) in mandati {
        if r.file.get(k).is_none_or(|o| v.rev >= o.rev) {
            r.file.insert(k.clone(), v.clone());
        }
    }
    r.versione += 1;
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A register entry for tests.
    fn voce(rev: u64, imp: &str) -> Voce {
        Voce { rev, impronta: imp.into(), da: None }
    }

    /// `decidi` decides apply / wait / later / alarm against the register.
    #[test]
    fn decisioni() {
        let mut reg = Registro { versione: 3, ..Default::default() };
        reg.file.insert("objects/a.json".into(), voce(10, "aa"));
        reg.file.insert("objects/b.json".into(), voce(12, ""));
        let r = Some(&reg);
        assert_eq!(decidi(None, "objects/a.json", 1, "x"), Esito::Applica);
        assert_eq!(decidi(r, "history/a/b.json", 1, "x"), Esito::Applica);
        assert_eq!(decidi(r, "objects/a.json", 10, "aa"), Esito::Applica);
        assert!(matches!(decidi(r, "objects/a.json", 10, "bb"), Esito::Allarme(_)));
        assert!(matches!(decidi(r, "objects/a.json", 10, ""), Esito::Allarme(_)));
        assert_eq!(decidi(r, "objects/a.json", 9, "vecchia"), Esito::Dopo);
        assert_eq!(decidi(r, "objects/a.json", 11, "nuova"), Esito::Attendi);
        assert_eq!(decidi(r, "objects/c.json", 5, "c"), Esito::Attendi);
        assert_eq!(decidi(r, "objects/b.json", 12, ""), Esito::Applica);
        assert!(matches!(decidi(r, "objects/b.json", 12, "risorto"), Esito::Allarme(_)));
    }

    /// Closing hides the file names; opening needs the right space and key; merging keeps the
    /// newer entries; older or different registers are rejected.
    #[test]
    fn chiuso_versioni_e_unione() {
        let sp = Uuid::now_v7();
        let dek = SpaceKey::from_bytes([3; 32]);
        let mut reg = Registro { versione: 1, ..Default::default() };
        reg.file.insert("objects/a.json".into(), voce(10, "aa"));
        let bytes = chiudi(sp, &dek, &reg);
        assert!(!String::from_utf8_lossy(&bytes).contains("objects/a.json"), "il server non vede i nomi");
        assert_eq!(apri(sp, &dek, &bytes), Some(reg.clone()));
        assert_eq!(apri(Uuid::now_v7(), &dek, &bytes), None, "di un altro spazio");
        assert_eq!(apri(sp, &SpaceKey::from_bytes([4; 32]), &bytes), None);
        // Unione: le voci più nuove vincono, quelle più vecchie no.
        let mut mandati = BTreeMap::new();
        mandati.insert("objects/a.json".into(), voce(9, "vecchia"));
        mandati.insert("objects/b.json".into(), voce(11, "bb"));
        let u = unisci(Some(&reg), &mandati);
        assert_eq!((u.versione, &u.file["objects/a.json"], &u.file["objects/b.json"]), (2, &voce(10, "aa"), &voce(11, "bb")));
        // Registro più vecchio, o diverso con la stessa versione: no.
        let noto = accetta(None, 5, u.clone()).unwrap();
        assert!(accetta(Some(&noto), 6, reg.clone()).is_err());
        let mut altro = u.clone();
        altro.file.clear();
        assert!(accetta(Some(&noto), 6, altro).is_err());
        assert!(accetta(Some(&noto), 7, unisci(Some(&u), &BTreeMap::new())).is_ok());
        assert_ne!(impronta_chiave(&dek), impronta_chiave(&SpaceKey::from_bytes([4; 32])));
    }
}
