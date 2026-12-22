//! I controlli sui file ricevuti: il server accetta **solo buste** (vedi
//! `docs/sincronizzazione.md`, §Controlli). Non apre niente (non ha le chiavi): controlla la
//! forma, così un'app difettosa non può mandare testo in chiaro.

use base64::Engine as _;
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::{Result, SyncError};

/// A file of a space, identified by its name (the `chiave`).
///
/// The server accepts only these canonical paths; [`Chiave::parse`] rejects everything else
/// with a [`SyncError::Rifiutato`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chiave {
    /// `space.json`
    Spazio,
    /// `objects/<id>.json`
    Oggetto(Uuid),
    /// `media/<nome>`: the server-side name is a keyed fingerprint (64 hex digits).
    Immagine(String),
    /// `history/<oggetto>/<revisione>.json`: a history revision, with the new blocks
    /// (phase 10.9).
    Storia(Uuid, Uuid),
    /// `registro.json`: the register of the space (version and file imprints, in an envelope
    /// that only whoever has the space key writes), §6.8 of the plan.
    Registro,
    /// `condivisioni/<persona>.json`: the documents shared with a person (phase 10.8b), with
    /// their keys in envelopes. Only the owner writes it; the server reads the clear part
    /// (role, object ids and image names) to know what to let that person read and write.
    Condivisione(Uuid),
    /// `richieste/<persona>.json`: the shares that a person with documents asks the owner
    /// for («can share», 29 November 2026), in an envelope with the key of their share. They
    /// write it; the owner applies and removes it.
    Richiesta(Uuid),
}

impl Chiave {
    /// Parses a file key (path) into a `Chiave`, using only the canonical writing.
    ///
    /// Accepts exactly the forms of the variants (lowercase hyphenated UUIDs, hex64 image
    /// names); anything else is [`SyncError::Rifiutato`] with a translated message.
    pub fn parse(s: &str) -> Result<Chiave> {
        if s == "space.json" {
            return Ok(Chiave::Spazio);
        }
        if s == "registro.json" {
            return Ok(Chiave::Registro);
        }
        if let Some(rest) = s.strip_prefix("objects/").and_then(|r| r.strip_suffix(".json")) {
            // Solo la forma canonica (minuscole, con i trattini): un file, un nome.
            if let Ok(id) = rest.parse::<Uuid>() {
                if id.hyphenated().to_string() == rest {
                    return Ok(Chiave::Oggetto(id));
                }
            }
        }
        if let Some(rest) = s.strip_prefix("history/").and_then(|r| r.strip_suffix(".json")) {
            if let Some((o, r)) = rest.split_once('/') {
                if let (Ok(o), Ok(r)) = (o.parse::<Uuid>(), r.parse::<Uuid>()) {
                    if format!("{}/{}", o.hyphenated(), r.hyphenated()) == rest {
                        return Ok(Chiave::Storia(o, r));
                    }
                }
            }
        }
        if let Some(rest) = s.strip_prefix("condivisioni/").and_then(|r| r.strip_suffix(".json")) {
            if let Ok(id) = rest.parse::<Uuid>() {
                if id.hyphenated().to_string() == rest {
                    return Ok(Chiave::Condivisione(id));
                }
            }
        }
        if let Some(rest) = s.strip_prefix("richieste/").and_then(|r| r.strip_suffix(".json")) {
            if let Ok(id) = rest.parse::<Uuid>() {
                if id.hyphenated().to_string() == rest {
                    return Ok(Chiave::Richiesta(id));
                }
            }
        }
        if let Some(name) = s.strip_prefix("media/") {
            // Un'impronta con chiave (64 cifre esadecimali): non il nome che ha sul computer.
            let ok = name.len() == 64 && name.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
            if ok {
                return Ok(Chiave::Immagine(name.to_owned()));
            }
        }
        Err(SyncError::Rifiutato(cs_i18n::tr!("sync-chk-bad-name", s = s)))
    }

    /// The canonical path (file key) of a `Chiave`.
    ///
    /// The inverse of [`Chiave::parse`]: each variant renders the path it was parsed from.
    pub fn as_string(&self) -> String {
        match self {
            Chiave::Spazio => "space.json".into(),
            Chiave::Registro => "registro.json".into(),
            Chiave::Oggetto(id) => format!("objects/{id}.json"),
            Chiave::Immagine(n) => format!("media/{n}"),
            Chiave::Storia(o, r) => format!("history/{o}/{r}.json"),
            Chiave::Condivisione(u) => format!("condivisioni/{u}.json"),
            Chiave::Richiesta(u) => format!("richieste/{u}.json"),
        }
    }
}

/// Checks that `bytes` is the encrypted form of the file `chiave` of the space `spazio`.
///
/// Dispatches to the type-specific validator ([`verifica_spazio`], [`verifica_oggetto`],
/// …). Only the shape is checked — nothing is decrypted, the server has no keys. Errors
/// with a translated [`SyncError::Rifiutato`] describing the first problem found.
pub fn verifica(spazio: Uuid, chiave: &Chiave, bytes: &[u8]) -> Result<()> {
    match chiave {
        Chiave::Spazio => verifica_spazio(spazio, bytes),
        Chiave::Oggetto(id) => verifica_oggetto(spazio, *id, bytes),
        Chiave::Immagine(_) => verifica_immagine(spazio, bytes),
        Chiave::Storia(o, r) => verifica_storia(spazio, *o, *r, bytes),
        Chiave::Registro => verifica_registro(bytes),
        Chiave::Condivisione(u) => leggi_condivisione(*u, bytes).map(|_| ()),
        Chiave::Richiesta(_) => verifica_richiesta(bytes),
    }
}

/// The clear part of a sharing file: what the server applies.
///
/// The sharing key is encapsulated for the person (X-Wing); the object and image keys are
/// envelopes under it. This is what the server needs of the clear part, to enforce it without
/// any key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Condivisione {
    /// The role of the person on the whole share (never `Proprietario`).
    pub ruolo: crate::Ruolo,
    /// The objects the person may read, with the per-object role when it differs from the
    /// file's (`None`: the file's role).
    pub oggetti: Vec<(Uuid, Option<crate::Ruolo>)>,
    /// The server-side names of the images they may download.
    pub immagini: Vec<String>,
    /// They may export, copy and duplicate what they receive (`permessi.esporta`).
    pub esporta: bool,
    /// They may share on (`permessi.condivide`): it is the app of the owner that applies it.
    pub condivide: bool,
}

/// Whether `s` is a 64-character lowercase hex string.
fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Reads and validates the clear part of a sharing file `condivisioni/<persona>.json`
/// (phase 10.8b).
///
/// The sharing key is encapsulated for the person (X-Wing); the object and image keys are
/// envelopes under it. In clear: ids, generations, roles. Checks the format, that the file
/// belongs to `utente`, that no per-object role exceeds the file's role, and the shape of
/// every envelope. Returns the enforced [`Condivisione`], or a translated
/// [`SyncError::Rifiutato`].
pub fn leggi_condivisione(utente: Uuid, bytes: &[u8]) -> Result<Condivisione> {
    let what = "condivisione";
    let m = json_object(bytes, what)?;
    chiavi(&m, what, &["formato", "condivisione", "utente", "ruolo", "radici", "chiave", "oggetti"], &["modo", "nome", "immagini", "ruoli", "permessi", "esiti", "versione"])?;
    let bad = || rifiuta(cs_i18n::tr!("sync-chk-invalid", what = parte(what)));
    if m["formato"] != 1 {
        return Err(bad());
    }
    // Cresce a ogni riscrittura: chi riceve non torna a una più vecchia (30 novembre 2026).
    if m.get("versione").is_some_and(|v| v.as_u64().is_none()) {
        return Err(bad());
    }
    uuid_of(&m["condivisione"], what)?;
    if uuid_of(&m["utente"], what)? != utente {
        return Err(bad());
    }
    let parse_role = |v: &Value| v.as_str().and_then(crate::Ruolo::parse).filter(|r| *r != crate::Ruolo::Proprietario);
    let ruolo = parse_role(&m["ruolo"]).ok_or_else(bad)?;
    if let Some(v) = m.get("ruoli") {
        let Value::Object(r) = v else { return Err(bad()) };
        for (id, role) in r {
            id.parse::<Uuid>().map_err(|_| bad())?;
            // Nessun documento con un ruolo più alto di quello del file.
            if parse_role(role).is_none_or(|x| x > ruolo) {
                return Err(bad());
            }
        }
    }
    if m.get("modo").is_some_and(|v| !matches!(v.as_str(), Some("chiaro" | "cifrato"))) {
        return Err(bad());
    }
    let Value::Array(radici) = &m["radici"] else { return Err(bad()) };
    for r in radici {
        uuid_of(r, what)?;
    }
    let Value::Object(k) = &m["chiave"] else { return Err(bad()) };
    chiavi(k, what, &["kem", "busta"], &[])?;
    if b64(&k["kem"]).is_none() {
        return Err(bad());
    }
    busta(&k["busta"], what)?;
    if let Some(n) = m.get("nome") {
        busta(n, what)?;
    }
    if let Some(n) = m.get("esiti") {
        busta(n, what)?;
    }
    let Value::Object(ogg) = &m["oggetti"] else { return Err(bad()) };
    let mut oggetti = Vec::with_capacity(ogg.len());
    for (id, v) in ogg {
        let id: Uuid = id.parse().map_err(|_| bad())?;
        let Value::Object(e) = v else { return Err(bad()) };
        chiavi(e, what, &["g", "k"], &["c", "r", "h", "v"])?;
        // La versione confermata dal proprietario (30 novembre 2026): numero e impronta.
        if let Some(v) = e.get("v") {
            let Value::Object(v) = v else { return Err(bad()) };
            chiavi(v, what, &["rev", "i"], &[])?;
            if v["rev"].as_u64().is_none() || !v["i"].as_str().is_some_and(is_hex64) {
                return Err(bad());
            }
        }
        // Le chiavi delle generazioni passate, per la cronologia: `"<g>"` o `"<g>/<c>"` → busta.
        if let Some(h) = e.get("h") {
            let Value::Object(h) = h else { return Err(bad()) };
            for (k, env) in h {
                let mut parts = k.splitn(2, '/');
                if parts.next().and_then(|g| g.parse::<u32>().ok()).is_none() || parts.next().is_some_and(|c| c.parse::<Uuid>().is_err()) {
                    return Err(bad());
                }
                busta(env, what)?;
            }
        }
        if e["g"].as_u64().is_none_or(|g| g > u64::from(u32::MAX)) {
            return Err(bad());
        }
        if let Some(c) = e.get("c") {
            uuid_of(c, what)?;
        }
        busta(&e["k"], what)?;
        let r = match e.get("r") {
            Some(v) => Some(parse_role(v).filter(|x| *x <= ruolo).ok_or_else(bad)?),
            None => None,
        };
        oggetti.push((id, r));
    }
    let mut immagini = Vec::new();
    if let Some(v) = m.get("immagini") {
        let Value::Object(img) = v else { return Err(bad()) };
        for (name, env) in img {
            if !is_hex64(name) {
                return Err(bad());
            }
            busta(env, what)?;
            immagini.push(name.clone());
        }
    }
    let (mut esporta, mut condivide) = (false, false);
    if let Some(v) = m.get("permessi") {
        let Value::Object(p) = v else { return Err(bad()) };
        chiavi(p, what, &[], &["esporta", "condivide"])?;
        let flag = |k: &str| match p.get(k) {
            None => Ok(false),
            Some(Value::Bool(b)) => Ok(*b),
            Some(_) => Err(bad()),
        };
        esporta = flag("esporta")?;
        condivide = flag("condivide")?;
    }
    Ok(Condivisione { ruolo, oggetti, immagini, esporta, condivide })
}

/// `richieste/<persona>.json`: `{"formato": 1, "busta": <busta>}` and nothing else.
///
/// Checks exactly those two keys and that the envelope is well-formed.
fn verifica_richiesta(bytes: &[u8]) -> Result<()> {
    let m = json_object(bytes, "richiesta")?;
    chiavi(&m, "richiesta", &["formato", "busta"], &[])?;
    if m["formato"] != 1 {
        return Err(rifiuta(cs_i18n::tr!("sync-chk-invalid", what = parte("richiesta"))));
    }
    busta(&m["busta"], "richiesta")
}

/// `registro.json`: `{"formato": 1, "busta": <busta>}` and nothing else.
///
/// Checks exactly those two keys and that the envelope is well-formed.
fn verifica_registro(bytes: &[u8]) -> Result<()> {
    let m = json_object(bytes, "registro")?;
    chiavi(&m, "registro", &["formato", "busta"], &[])?;
    if m["formato"] != 1 {
        return Err(rifiuta(cs_i18n::tr!("sync-chk-registry-format")));
    }
    busta(&m["busta"], "registro")
}

/// The part name in the messages: the first word translated («oggetto (meta/campi)»), the
/// rest (file and field names) as is.
///
/// Translates the leading word (`oggetto`, `revisione`, `blocco`, `immagine`, `registro`)
/// through the catalog and appends `rest` untouched; an unknown head stays as it is.
fn parte(what: &str) -> String {
    let (head, rest) = what.split_once(' ').map_or((what, ""), |(h, r)| (h, r));
    let id = match head {
        "oggetto" => "sync-part-object",
        "revisione" => "sync-part-revision",
        "blocco" => "sync-part-block",
        "immagine" => "sync-part-image",
        "registro" => "sync-part-registry",
        _ => return what.to_owned(),
    };
    let head = cs_i18n::tr(id);
    if rest.is_empty() { head } else { format!("{head} {rest}") }
}

/// Builds a `Rifiutato` error for the given message.
fn rifiuta(msg: impl Into<String>) -> SyncError {
    SyncError::Rifiutato(msg.into())
}

/// Parses `bytes` as a JSON object, or rejects it.
///
/// A non-object or unparsable JSON is a translated `Rifiutato` naming `what`.
fn json_object(bytes: &[u8], what: &str) -> Result<Map<String, Value>> {
    match serde_json::from_slice::<Value>(bytes) {
        Ok(Value::Object(m)) => Ok(m),
        _ => Err(rifiuta(cs_i18n::tr!("sync-chk-not-json", what = parte(what)))),
    }
}

/// Only the allowed keys (and all the required ones); rejects unknown and missing keys.
///
/// Every key of `m` must be among `richieste` or `ammesse`, and every entry of `richieste`
/// must be present; violations give translated `Rifiutato` errors for `what`.
fn chiavi(m: &Map<String, Value>, what: &str, richieste: &[&str], ammesse: &[&str]) -> Result<()> {
    if let Some(k) = m.keys().find(|k| !richieste.contains(&k.as_str()) && !ammesse.contains(&k.as_str())) {
        return Err(rifiuta(cs_i18n::tr!("sync-chk-field-not-allowed", what = parte(what), k = k)));
    }
    if let Some(k) = richieste.iter().find(|k| !m.contains_key(**k)) {
        return Err(rifiuta(cs_i18n::tr!("sync-chk-missing", what = parte(what), k = k)));
    }
    Ok(())
}

/// The value as a UUID, or rejects it.
///
/// Accepts a string parsed as a [`Uuid`]; anything else is a translated `Rifiutato`.
fn uuid_of(v: &Value, what: &str) -> Result<Uuid> {
    v.as_str().and_then(|s| s.parse().ok()).ok_or_else(|| rifiuta(cs_i18n::tr!("sync-chk-bad-id", what = parte(what))))
}

/// The value as base64 bytes, if valid.
///
/// Standard-alphabet base64 of a string value; `None` for any other value or an invalid
/// encoding.
fn b64(v: &Value) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(v.as_str()?).ok()
}

/// An envelope: `{"n": 24 bytes, "c": at least 16 bytes}` (cipher text plus the authentication tag),
/// nothing else.
///
/// Validates the two keys and their sizes; anything else (extra keys, wrong lengths) is a
/// translated `Rifiutato`.
fn busta(v: &Value, what: &str) -> Result<()> {
    let Value::Object(m) = v else { return Err(rifiuta(cs_i18n::tr!("sync-chk-not-envelope", what = parte(what)))) };
    chiavi(m, what, &["n", "c"], &[])?;
    match (b64(&m["n"]), b64(&m["c"])) {
        (Some(n), Some(c)) if n.len() == 24 && c.len() >= 16 => Ok(()),
        _ => Err(rifiuta(cs_i18n::tr!("sync-chk-bad-envelope", what = parte(what)))),
    }
}

/// Validates the encrypted form of an object file.
///
/// Checks `objects/<id>.json`: the `id` in the file agrees with the requested one, the
/// space binding matches `spazio`, the generation fits u32, and the encrypted meta values
/// and each `body` block look like envelopes. Rejects with translated messages.
fn verifica_oggetto(spazio: Uuid, id: Uuid, bytes: &[u8]) -> Result<()> {
    let m = json_object(bytes, "oggetto")?;
    chiavi(&m, "oggetto", &["cifrato", "format", "id", "meta"], &["body"])?;
    if uuid_of(&m["id"], "oggetto")? != id {
        return Err(rifiuta(cs_i18n::tr!("sync-chk-obj-id")));
    }
    if !m["format"].is_u64() {
        return Err(rifiuta(cs_i18n::tr!("sync-chk-obj-format")));
    }
    let Value::Object(c) = &m["cifrato"] else { return Err(rifiuta(cs_i18n::tr!("sync-chk-obj-header"))) };
    chiavi(c, "oggetto (cifrato)", &["spazio", "generazione"], &["condivisione"])?;
    if let Some(sh) = c.get("condivisione") {
        // Cifrato con la chiave di una condivisione di documenti (fase 10.8b).
        uuid_of(sh, "oggetto (cifrato)")?;
    }
    if uuid_of(&c["spazio"], "oggetto (cifrato)")? != spazio {
        return Err(rifiuta(cs_i18n::tr!("sync-chk-obj-other-space")));
    }
    if c["generazione"].as_u64().is_none_or(|g| g > u64::from(u32::MAX)) {
        return Err(rifiuta(cs_i18n::tr!("sync-chk-obj-generation")));
    }
    let Value::Object(meta) = &m["meta"] else { return Err(rifiuta(cs_i18n::tr!("sync-chk-obj-meta"))) };
    chiavi(meta, "oggetto (meta)", &["campi", "relazioni", "figli"], &[])?;
    for (k, v) in meta {
        busta(v, &format!("oggetto (meta/{k})"))?;
    }
    if let Some(body) = m.get("body") {
        let Value::Array(blocks) = body else { return Err(rifiuta(cs_i18n::tr!("sync-chk-obj-body"))) };
        for b in blocks {
            let Value::Object(bm) = b else { return Err(rifiuta(cs_i18n::tr!("sync-chk-obj-block"))) };
            chiavi(bm, "blocco", &["id", "n", "c"], &[])?;
            uuid_of(&bm["id"], "blocco")?;
            let mut env = bm.clone();
            env.remove("id");
            busta(&Value::Object(env), "blocco")?;
        }
    }
    Ok(())
}

/// A revision: `{"spazio", "oggetto", "rev", "busta"}`, nothing else.
///
/// The space, object and revision ids must match; the optional key-selection fields
/// (`generazione`, `condivisione`) must be sound; the revision itself must be an envelope.
fn verifica_storia(spazio: Uuid, oggetto: Uuid, rev: Uuid, bytes: &[u8]) -> Result<()> {
    let m = json_object(bytes, "revisione")?;
    chiavi(&m, "revisione", &["spazio", "oggetto", "rev", "busta"], &["generazione", "condivisione"])?;
    // Con quale chiave dell'oggetto è chiusa (29 novembre 2026): la generazione e, per un
    // oggetto creato da chi ha dei documenti, la sua condivisione.
    if m.get("generazione").is_some_and(|g| g.as_u64().is_none_or(|g| g > u64::from(u32::MAX))) {
        return Err(rifiuta(cs_i18n::tr!("sync-chk-rev-mismatch")));
    }
    if let Some(c) = m.get("condivisione") {
        uuid_of(c, "revisione")?;
    }
    if uuid_of(&m["spazio"], "revisione")? != spazio || uuid_of(&m["oggetto"], "revisione")? != oggetto || uuid_of(&m["rev"], "revisione")? != rev {
        return Err(rifiuta(cs_i18n::tr!("sync-chk-rev-mismatch")));
    }
    busta(&m["busta"], "revisione")
}

/// Validates the encrypted form of a `space.json`.
///
/// Checks the id and the `modo` (`chiaro`/`cifrato`), that `name` is empty, the owner and
/// root order (when present) as UUIDs, and the `cifratura` section: an envelope for the
/// name (and one for the AI instructions, if any) and at least one key slot. Rejects with translated messages.
fn verifica_spazio(spazio: Uuid, bytes: &[u8]) -> Result<()> {
    let m = json_object(bytes, "space.json")?;
    chiavi(&m, "space.json", &["format", "id", "cifratura"], &["name", "owner", "root_order", "modo"])?;
    // Come lo tiene sul computer chi lo sincronizza («chiaro» o «cifrato»): un altro computer
    // che lo scarica fa lo stesso.
    if m.get("modo").is_some_and(|v| !matches!(v.as_str(), Some("chiaro" | "cifrato"))) {
        return Err(rifiuta(cs_i18n::tr!("sync-chk-space-mode")));
    }
    if uuid_of(&m["id"], "space.json")? != spazio {
        return Err(rifiuta(cs_i18n::tr!("sync-chk-space-other")));
    }
    if m.get("name").is_some_and(|n| n.as_str() != Some("")) {
        return Err(rifiuta(cs_i18n::tr!("sync-chk-space-name")));
    }
    if let Some(o) = m.get("owner") {
        uuid_of(o, "space.json (owner)")?;
    }
    if let Some(order) = m.get("root_order") {
        let Value::Array(ids) = order else { return Err(rifiuta(cs_i18n::tr!("sync-chk-space-root-order"))) };
        for v in ids {
            uuid_of(v, "space.json (root_order)")?;
        }
    }
    let Value::Object(c) = &m["cifratura"] else { return Err(rifiuta(cs_i18n::tr!("sync-chk-space-crypt"))) };
    chiavi(c, "space.json (cifratura)", &["formato", "alg", "slot", "nome"], &["ai"])?;
    busta(&c["nome"], "space.json (nome)")?;
    if let Some(ai) = c.get("ai") {
        busta(ai, "space.json (ai)")?;
    }
    let Value::Array(slots) = &c["slot"] else { return Err(rifiuta(cs_i18n::tr!("sync-chk-space-slots"))) };
    if slots.is_empty() {
        return Err(rifiuta(cs_i18n::tr!("sync-chk-space-no-slot")));
    }
    for s in slots {
        slot(s)?;
    }
    Ok(())
}

/// A space-key slot (`cs_crypto::Slot`): only encrypted keys and parameters, no user text.
///
/// Accepts `tipo` and `busta`, and the optional `portachiavi`, `utente`, `kem` and `kdf`
/// fields; the `kdf`, when present, must describe a sound Argon2id. Rejects with translated
/// messages.
fn slot(v: &Value) -> Result<()> {
    let what = "space.json (slot)";
    let Value::Object(m) = v else { return Err(rifiuta(cs_i18n::tr!("sync-chk-invalid", what = parte(what)))) };
    chiavi(m, what, &["tipo", "busta"], &["portachiavi", "kdf", "utente", "kem"])?;
    let tipo_ok = m["tipo"].as_str().is_some_and(|t| !t.is_empty() && t.len() <= 20 && t.bytes().all(|b| b.is_ascii_lowercase()));
    if !tipo_ok {
        return Err(rifiuta(cs_i18n::tr!("sync-chk-bad-type", what = parte(what))));
    }
    busta(&m["busta"], what)?;
    for k in ["portachiavi", "utente"] {
        if let Some(v) = m.get(k) {
            uuid_of(v, what)?;
        }
    }
    if let Some(kem) = m.get("kem") {
        if b64(kem).is_none() {
            return Err(rifiuta(cs_i18n::tr!("sync-chk-bad-kem", what = parte(what))));
        }
    }
    if let Some(kdf) = m.get("kdf") {
        let Value::Object(k) = kdf else { return Err(rifiuta(cs_i18n::tr!("sync-chk-bad-kdf", what = parte(what)))) };
        chiavi(k, what, &["alg", "memoria_kib", "passaggi", "thread", "sale"], &[])?;
        let ok = k["alg"].as_str() == Some("argon2id")
            && ["memoria_kib", "passaggi", "thread"].iter().all(|n| k[*n].is_u64())
            && b64(&k["sale"]).is_some();
        if !ok {
            return Err(rifiuta(cs_i18n::tr!("sync-chk-bad-kdf", what = parte(what))));
        }
    }
    Ok(())
}

/// The first bytes of the encrypted images (`cs-store`): `SCM1`, the origin space, then a
/// sealed blob `SCB1`.
pub const MEDIA_MAGIC: &[u8; 4] = b"SCM1";
/// The first bytes of a sealed blob (see [`MEDIA_MAGIC`]).
pub const BLOB_MAGIC: &[u8; 4] = b"SCB1";

/// In front of the encrypted image: the envelope of its name on the computer (`SCN1`,
/// length on 4 bytes, JSON).
///
/// The server-side name is a keyed fingerprint; without this envelope, the true name (the
/// fingerprint of the clear content) never reaches the server.
pub const MEDIA_NAME_MAGIC: &[u8; 4] = b"SCN1";

/// Validates the encrypted form of an image: the name envelope plus the `SCM1` space blob.
///
/// Checks the `SCN1` header (length, JSON, envelope) and then the sealed blob: the `SCM1`
/// magic, the origin space and the `SCB1` blob magic, with room for a 24-byte nonce and at
/// least 16 bytes of authentication tag.
fn verifica_immagine(spazio: Uuid, bytes: &[u8]) -> Result<()> {
    if bytes.len() < 8 || &bytes[..4] != MEDIA_NAME_MAGIC {
        return Err(rifiuta(cs_i18n::tr!("sync-chk-img-no-name")));
    }
    let len = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    if len > 4096 || bytes.len() < 8 + len {
        return Err(rifiuta(cs_i18n::tr!("sync-chk-img-bad-name")));
    }
    let head: Value = serde_json::from_slice(&bytes[8..8 + len]).map_err(|_| rifiuta(cs_i18n::tr!("sync-chk-img-bad-name")))?;
    busta(&head, "immagine (nome)")?;
    let bytes = &bytes[8 + len..];
    // SCM1 + 16 byte di spazio + SCB1 + 24 byte di nonce + almeno 16 di etichetta.
    if bytes.len() < 4 + 16 + 4 + 24 + 16 || &bytes[..4] != MEDIA_MAGIC {
        return Err(rifiuta(cs_i18n::tr!("sync-chk-img-not-sealed")));
    }
    if bytes[4..20] != *spazio.as_bytes() {
        return Err(rifiuta(cs_i18n::tr!("sync-chk-img-other-space")));
    }
    if &bytes[20..24] != BLOB_MAGIC {
        return Err(rifiuta(cs_i18n::tr!("sync-chk-img-blob")));
    }
    Ok(())
}
