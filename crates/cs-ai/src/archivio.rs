//! Dove si salvano i dialoghi: `<dati>/ai/dialoghi/<spazio>/<dialogo>.jsonl`.
//!
//! - **Privati e fuori dagli spazi** (decisione D3 di docs/ai-piano.md): non stanno nella
//!   cartella `spaces/`, quindi non viaggiano con la sincronizzazione; ognuno vede solo i
//!   propri.
//! - **Solo in coda**: ogni cambiamento è una riga aggiunta in fondo, scritta per intero e
//!   portata su disco prima di rispondere. Se il processo si ferma a metà di una riga, alla
//!   rilettura l'ultima riga incompleta si ignora.
//! - **Una risposta per volta** per dialogo ([`Archivio::inizia_run`]).
//! - **Ripresa**: all'apertura, le risposte rimaste in corso diventano `interrotto`; nessuna
//!   chiamata o strumento si ripete da solo.
//! - **Spazi cifrati**: ogni riga di un dialogo di uno spazio cifrato è una busta
//!   (`{"seq":…,"busta":"…"}`, chiave derivata da quella dello spazio, vedi [`Sigillo`]). I
//!   dialoghi di uno spazio bloccato non si leggono: si caricano quando lo spazio si apre
//!   ([`Archivio::carica`]) e si tolgono dalla memoria quando si blocca
//!   ([`Archivio::dimentica`]). L'AI lavora in uno spazio cifrato solo con il consenso
//!   esplicito di chi la usa ([`Archivio::consenso`]), che resta su questo computer.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::dialogo::{Dialogo, InfoMotore, Record, Riga, StatoRun};
use crate::{adesso, AiError, Result};

/// A dialogue as it appears in the list: a short summary of its current state.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sintesi {
    /// The id of the dialogue.
    pub id: Uuid,
    /// The title of the dialogue.
    pub titolo: String,
    /// The engine (and possibly the model) used for the dialogue.
    pub motore: InfoMotore,
    /// When the dialogue was created (ISO 8601).
    pub creato: String,
    /// When the dialogue was last changed (ISO 8601).
    pub aggiornato: String,
    /// How many messages it has.
    pub messaggi: usize,
}

/// A line of the call log: one finished response, with engine, tokens and (when the service
/// declares it) cost.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Chiamata {
    /// When the call finished (ISO 8601).
    pub il: String,
    /// The user who started the response.
    pub utente: Uuid,
    /// The space the dialogue belongs to.
    pub spazio: Uuid,
    /// The dialogue that was answered.
    pub dialogo: Uuid,
    /// The run of the response.
    pub run: Uuid,
    /// The engine used (the key of the configuration).
    pub motore: String,
    /// The model used, if the engine names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modello: Option<String>,
    /// The state the run ended in.
    pub stato: StatoRun,
    /// The input tokens, if the service reports them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_in: Option<u64>,
    /// The output tokens, if the service reports them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_out: Option<u64>,
    /// The cost declared by the service (`None`: it does not say).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub costo: Option<f64>,
    /// The currency of the cost, if the service declares one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valuta: Option<String>,
}

/// The archive of the dialogues on disk: a folder of JSONL files, one per dialogue, plus the
/// call log and the consents for the encrypted spaces.
///
/// See the module documentation for the invariants: the dialogues are private and outside
/// the spaces, written only in append, one response at a time, resumable after an
/// interruption, and sealed for the encrypted spaces (while a space is locked its dialogues
/// can be neither read nor written).
pub struct Archivio {
    /// The root folder of the archive (`<dati>/ai/dialoghi`).
    root: PathBuf,
    /// The dialogues already read (all of them after opening, except those of encrypted
    /// spaces that are locked).
    cache: Mutex<HashMap<Uuid, Dialogo>>,
    /// Who seals and opens the lines of the encrypted spaces (`None`: everything in clear,
    /// for the tests).
    sigillo: Option<Arc<dyn Sigillo>>,
    /// The spaces with unread sealed dialogues (the space was locked).
    chiusi: Mutex<HashSet<Uuid>>,
    /// The encrypted spaces where the user has consented to use the AI.
    consensi: Mutex<BTreeSet<Uuid>>,
}

/// Seals and opens the lines of the dialogues of encrypted spaces.
///
/// The archive keeps an optional `dyn Sigillo`: the store side of the cryptography is behind
/// this trait so the archive does not depend on `cs-core` (the two implementations,
/// `ChiaveSpazio` and `SigilloSpazi`, are provided by this crate). Each line is sealed and
/// opened by the space, the dialogue and its number (`seq`).
pub trait Sigillo: Send + Sync {
    /// Whether the space is encrypted: the lines of its dialogues go into envelopes.
    fn cifrato(&self, spazio: Uuid) -> bool;
    /// Whether the space key is in memory (the space is open), so the lines can be sealed or
    /// opened.
    fn aperto(&self, spazio: Uuid) -> bool;
    /// Seals a clear line into an envelope for the given dialogue and line number.
    fn chiudi(&self, spazio: Uuid, dialogo: Uuid, seq: u64, chiaro: &[u8]) -> std::result::Result<Vec<u8>, String>;
    /// Opens an envelope back into a clear line for the given dialogue and line number.
    fn apri(&self, spazio: Uuid, dialogo: Uuid, seq: u64, busta: &[u8]) -> std::result::Result<Vec<u8>, String>;
}

/// The key of the lines of a dialogue: derived from the space key, different from the key of
/// every object; the seal is bound to space, dialogue and line number.
///
/// This is how the dialogues of an encrypted space can be read with the same space key but
/// from outside the sealed object files.
fn chiave_riga(dek: &cs_crypto::SpaceKey, spazio: Uuid, dialogo: Uuid) -> cs_crypto::Key {
    dek.object_key(spazio, dialogo, 0).key().derive(b"", "scrivistorie 1 dialogo ai")
}

/// The additional authenticated data (AAD) of a dialogue line: binds the seal to the space,
/// the dialogue and the line number, so a sealed line cannot be moved to another place.
fn aad_riga(spazio: Uuid, dialogo: Uuid, seq: u64) -> Vec<u8> {
    cs_crypto::aad(spazio, Some(dialogo), &format!("ai/{seq}"))
}

/// A `Sigillo` that seals and opens the lines with a given space key: used to re-seal a
/// dialogue when the key of the space changes (see `Archivio::ricifra`).
pub struct ChiaveSpazio(pub cs_crypto::SpaceKey);

impl Sigillo for ChiaveSpazio {
    /// Always reports the space as encrypted: this sealer holds a key, it does not ask the
    /// space.
    fn cifrato(&self, _: Uuid) -> bool {
        true
    }
    /// Always reports the space as open: the held key is always usable.
    fn aperto(&self, _: Uuid) -> bool {
        true
    }
    /// Seals a clear line into an envelope, with the key derived from the held space key.
    fn chiudi(&self, spazio: Uuid, dialogo: Uuid, seq: u64, chiaro: &[u8]) -> std::result::Result<Vec<u8>, String> {
        Ok(cs_crypto::seal_blob(&chiave_riga(&self.0, spazio, dialogo), &aad_riga(spazio, dialogo, seq), chiaro))
    }
    /// Opens an envelope back into a clear line, with the key derived from the held space
    /// key.
    fn apri(&self, spazio: Uuid, dialogo: Uuid, seq: u64, busta: &[u8]) -> std::result::Result<Vec<u8>, String> {
        cs_crypto::open_blob(&chiave_riga(&self.0, spazio, dialogo), &aad_riga(spazio, dialogo, seq), busta)
            .map(|z| z.to_vec())
            .map_err(|e| e.to_string())
    }
}

/// A `Sigillo` that uses the key the core (`cs_core`) keeps in memory for every encrypted
/// open space: the usual implementation for the running app.
pub struct SigilloSpazi(pub Arc<cs_core::Core>);

impl Sigillo for SigilloSpazi {
    /// Whether the space is encrypted, as the core declares (`Core::is_encrypted_space`).
    fn cifrato(&self, spazio: Uuid) -> bool {
        self.0.is_encrypted_space(spazio)
    }
    /// Whether the space is unlocked, as the core declares (`Core::is_space_unlocked`).
    fn aperto(&self, spazio: Uuid) -> bool {
        self.0.is_space_unlocked(spazio)
    }
    /// Seals a clear line with the space key the core has in memory (errors of the key
    /// lookup, as a string).
    fn chiudi(&self, spazio: Uuid, dialogo: Uuid, seq: u64, chiaro: &[u8]) -> std::result::Result<Vec<u8>, String> {
        let dek = self.0.space_key(spazio).map_err(|e| e.to_string())?;
        ChiaveSpazio(dek).chiudi(spazio, dialogo, seq, chiaro)
    }
    /// Opens a sealed line with the space key the core has in memory (errors of the key
    /// lookup, as a string).
    fn apri(&self, spazio: Uuid, dialogo: Uuid, seq: u64, busta: &[u8]) -> std::result::Result<Vec<u8>, String> {
        let dek = self.0.space_key(spazio).map_err(|e| e.to_string())?;
        ChiaveSpazio(dek).apri(spazio, dialogo, seq, busta)
    }
}

/// A line of a sealed dialogue file: the line number in clear and the envelope (base64).
#[derive(Serialize, Deserialize)]
struct RigaChiusa {
    /// The number of the line.
    seq: u64,
    /// The envelope (base64), sealable and openable by the `Sigillo`.
    busta: String,
}

/// A line of the file as bytes: the line serialized in clear, or — when `sigillo` says the
/// space is encrypted — sealed into an envelope (`RigaChiusa`).
///
/// `AiError::NonValido` when the sealer cannot seal (the key of the space is not in memory).
/// It does not write anything: that is up to the caller.
fn testo_riga(sigillo: Option<&dyn Sigillo>, spazio: Uuid, dialogo: Uuid, riga: &Riga) -> Result<Vec<u8>> {
    let chiaro = serde_json::to_vec(riga)?;
    match sigillo {
        None => Ok(chiaro),
        Some(s) => {
            let busta = s.chiudi(spazio, dialogo, riga.seq, &chiaro).map_err(AiError::NonValido)?;
            Ok(serde_json::to_vec(&RigaChiusa { seq: riga.seq, busta: cs_crypto::b64::encode(&busta) })?)
        }
    }
}

/// Reads a line of the file: in clear, or sealed (needs `sigillo`).
///
/// `Ok(None)` when the line is sealed and no one can open it (the space is locked); any
/// tampering of the envelope is an error (`AiError::NonValido`), as is a sealed line whose
/// number contradicts the one in the clear part.
fn leggi_riga(sigillo: Option<&dyn Sigillo>, spazio: Uuid, dialogo: Uuid, l: &str) -> Result<Option<Riga>> {
    if let Ok(c) = serde_json::from_str::<RigaChiusa>(l) {
        let Some(s) = sigillo else { return Ok(None) };
        let busta = cs_crypto::b64::decode(&c.busta).map_err(|e| AiError::NonValido(e.to_string()))?;
        let chiaro = s.apri(spazio, dialogo, c.seq, &busta).map_err(AiError::NonValido)?;
        let riga: Riga = serde_json::from_slice(&chiaro)?;
        if riga.seq != c.seq {
            return Err(AiError::NonValido(cs_i18n::tr!("ai-riga-cifrata-fuori-posto")));
        }
        return Ok(Some(riga));
    }
    Ok(Some(serde_json::from_str(l)?))
}

impl Archivio {
    /// Opens the archive in `root` (usually `<dati>/ai/dialoghi`), creating it if it is
    /// missing, and marks as `interrotto` the responses still in progress.
    ///
    /// With no sealer (everything in clear). It reads the dialogues of every folder found; a
    /// corrupted dialogue is logged and skipped, not an error.
    pub fn apri(root: &Path) -> Result<Archivio> {
        Archivio::apri_con(root, None)
    }

    /// Like [`Archivio::apri`], with who seals and opens the lines of encrypted spaces.
    ///
    /// With `Some` sealer the lines of the encrypted spaces are read as envelopes; with
    /// `None` everything is read in clear (a space with sealed lines stays unread).
    pub fn apri_con(root: &Path, sigillo: Option<Arc<dyn Sigillo>>) -> Result<Archivio> {
        fs::create_dir_all(root)?;
        let consensi = fs::read_to_string(Archivio::file_consensi_in(root))
            .ok()
            .and_then(|t| serde_json::from_str::<BTreeSet<Uuid>>(&t).ok())
            .unwrap_or_default();
        let a = Archivio {
            root: root.to_path_buf(),
            cache: Mutex::new(HashMap::new()),
            sigillo,
            chiusi: Mutex::new(HashSet::new()),
            consensi: Mutex::new(consensi),
        };
        for dir in fs::read_dir(root)? {
            let dir = dir?.path();
            let Some(spazio) = dir.file_name().and_then(|n| n.to_str()).and_then(|n| Uuid::parse_str(n).ok()) else { continue };
            if dir.is_dir() {
                a.chiusi.lock().unwrap().insert(spazio);
                a.carica(spazio)?;
            }
        }
        Ok(a)
    }

    /// The file with the consents for the encrypted spaces: `consensi-cifrati.json` next to
    /// the archive root (outside the spaces, like the dialogues).
    fn file_consensi_in(root: &Path) -> PathBuf {
        root.parent().unwrap_or(root).join("consensi-cifrati.json")
    }

    /// Whether the user has consented to use the AI in this encrypted space.
    ///
    /// The consent is read from the consents file at opening; it stays on this computer.
    pub fn consenso(&self, spazio: Uuid) -> bool {
        self.consensi.lock().unwrap().contains(&spazio)
    }

    /// Grants (`si = true`) or revokes (`si = false`) the consent to use the AI in an
    /// encrypted space.
    ///
    /// When the consent changes, the consents file is rewritten atomically (temporary file
    /// and rename). An unchanged consent writes nothing.
    pub fn consenti(&self, spazio: Uuid, si: bool) -> Result<()> {
        let mut c = self.consensi.lock().unwrap();
        let cambiato = if si { c.insert(spazio) } else { c.remove(&spazio) };
        if cambiato {
            let p = Archivio::file_consensi_in(&self.root);
            let tmp = p.with_extension("json.tmp");
            fs::write(&tmp, serde_json::to_vec_pretty(&*c)?)?;
            fs::rename(&tmp, &p)?;
        }
        Ok(())
    }

    /// The sealer for a space, `Some` only when the archive has one and the space is
    /// encrypted (see `Sigillo::cifrato`).
    fn sigillo_per(&self, spazio: Uuid) -> Option<&dyn Sigillo> {
        self.sigillo.as_deref().filter(|s| s.cifrato(spazio))
    }

    /// Reads the dialogues of a space not yet read: at startup, or when an encrypted and
    /// locked space has been opened. If the space is still locked it does nothing (and
    /// returns `Ok(())`), ready to be called again.
    ///
    /// The responses left half-way (the program stopped while they were in progress) get a
    /// final `interrotto` line; unreadable dialogue files are logged and skipped.
    pub fn carica(&self, spazio: Uuid) -> Result<()> {
        let mut chiusi = self.chiusi.lock().unwrap();
        if !chiusi.contains(&spazio) {
            return Ok(());
        }
        let sigillo = self.sigillo.as_deref().filter(|s| s.aperto(spazio));
        let dir = self.root.join(spazio.to_string());
        let mut letti = Vec::new();
        if let Ok(rd) = fs::read_dir(&dir) {
            for f in rd {
                let p = f?.path();
                let Some(id) = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| n.strip_suffix(".jsonl"))
                    .and_then(|n| Uuid::parse_str(n).ok())
                else {
                    continue;
                };
                match leggi_file(&p, sigillo, spazio, id) {
                    Ok(Lettura::Dialogo(d)) => letti.push(*d),
                    // Cifrato e bloccato: si riprova quando lo spazio si apre.
                    Ok(Lettura::Chiuso) => return Ok(()),
                    Ok(Lettura::Vuoto) => tracing::warn!("dialogo senza intestazione ignorato: {}", p.display()),
                    Err(e) => tracing::warn!("dialogo illeggibile ignorato: {}: {e}", p.display()),
                }
            }
        }
        chiusi.remove(&spazio);
        drop(chiusi);
        let mut attivi = Vec::new();
        {
            let mut cache = self.cache.lock().unwrap();
            for d in letti {
                attivi.extend(d.runs.iter().filter(|r| r.stato.attivo()).map(|r| (d.id, r.id)));
                cache.insert(d.id, d);
            }
        }
        for (d, run) in attivi {
            self.aggiungi(d, Record::Run { run, stato: StatoRun::Interrotto, motivo: None, errore: None })?;
        }
        Ok(())
    }

    /// An encrypted space has been locked: its dialogues leave memory (they will be read
    /// again at the next opening).
    ///
    /// Returns the ids of the dialogues removed, or an empty vector when the space was not
    /// encrypted or had none in memory.
    pub fn dimentica(&self, spazio: Uuid) -> Vec<Uuid> {
        if self.sigillo_per(spazio).is_none() {
            return vec![];
        }
        let mut chiusi = self.chiusi.lock().unwrap();
        let mut cache = self.cache.lock().unwrap();
        let tolti: Vec<Uuid> = cache.values().filter(|d| d.spazio == spazio).map(|d| d.id).collect();
        for id in &tolti {
            cache.remove(id);
        }
        chiusi.insert(spazio);
        tolti
    }

    /// Rewrites the dialogues of a space: the sealed lines are opened with `da` and sealed
    /// again with `a` (`None`: in clear).
    ///
    /// Used when the space becomes encrypted, stops being so, or changes key. The incomplete
    /// last line (the process stopped mid-line) is dropped; each file is rewritten through a
    /// temporary file and renamed. Returns how many dialogue files were rewritten.
    pub fn ricifra(&self, spazio: Uuid, da: Option<&dyn Sigillo>, a: Option<&dyn Sigillo>) -> Result<usize> {
        let _g = self.cache.lock().unwrap();
        let dir = self.root.join(spazio.to_string());
        let Ok(rd) = fs::read_dir(&dir) else { return Ok(0) };
        let mut n = 0;
        for f in rd {
            let p = f?.path();
            let Some(id) =
                p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".jsonl")).and_then(|n| Uuid::parse_str(n).ok())
            else {
                continue;
            };
            let text = fs::read_to_string(&p)?;
            let mut out = Vec::new();
            // Una riga a metà in fondo (il processo si è fermato) si lascia cadere.
            let complete: Vec<&str> = if text.ends_with('\n') || text.is_empty() {
                text.lines().collect()
            } else {
                let mut v: Vec<&str> = text.lines().collect();
                v.pop();
                v
            };
            for l in complete.into_iter().filter(|l| !l.trim().is_empty()) {
                let riga = leggi_riga(da, spazio, id, l)?
                    .ok_or_else(|| AiError::NonValido(cs_i18n::tr!("ai-dialogo-cifrato-nessuna-chiave-aprirlo")))?;
                out.extend(testo_riga(a, spazio, id, &riga)?);
                out.push(b'\n');
            }
            let tmp = p.with_extension("jsonl.tmp");
            {
                let mut f = File::create(&tmp)?;
                f.write_all(&out)?;
                f.sync_all()?;
            }
            fs::rename(&tmp, &p)?;
            n += 1;
        }
        Ok(n)
    }

    /// The call log of a space: in `registro/`, next to the archive root (outside the
    /// dialogue folders).
    fn file_registro(&self, spazio: Uuid) -> PathBuf {
        self.root.parent().unwrap_or(&self.root).join("registro").join(format!("{spazio}.jsonl"))
    }

    /// Records a finished response in the call log (one line per response), appending to the
    /// file of its space.
    ///
    /// The file and its folder are created if missing. The line is not forced to disk, unlike
    /// those of the dialogues.
    /// Like the dialogues, the log is not inside the spaces.
    pub fn registra_chiamata(&self, c: &Chiamata) -> Result<()> {
        use std::io::Write;
        let p = self.file_registro(c.spazio);
        if let Some(d) = p.parent() {
            fs::create_dir_all(d)?;
        }
        let _g = self.cache.lock().unwrap();
        let mut f = fs::OpenOptions::new().create(true).append(true).open(&p)?;
        let mut riga = serde_json::to_vec(c)?;
        riga.push(b'\n');
        f.write_all(&riga)?;
        Ok(())
    }

    /// The calls of a user — their own, since the log is private like the dialogues — of one
    /// space (`Some`) or of all of them (`None`), from the oldest.
    ///
    /// Unreadable lines are skipped; the result is sorted by `il`.
    pub fn chiamate(&self, utente: Uuid, spazio: Option<Uuid>) -> Vec<Chiamata> {
        let dir = self.root.parent().unwrap_or(&self.root).join("registro");
        let files: Vec<PathBuf> = match spazio {
            Some(s) => vec![self.file_registro(s)],
            None => fs::read_dir(&dir)
                .map(|r| r.filter_map(|e| e.ok().map(|e| e.path())).collect())
                .unwrap_or_default(),
        };
        let mut out: Vec<Chiamata> = files
            .iter()
            .filter_map(|p| fs::read_to_string(p).ok())
            .flat_map(|t| {
                t.lines().filter_map(|l| serde_json::from_str::<Chiamata>(l).ok()).collect::<Vec<_>>()
            })
            .filter(|c| c.utente == utente)
            .collect();
        out.sort_by(|a, b| a.il.cmp(&b.il));
        out
    }

    /// How much a user spent in a day (`YYYY-MM-DD`, UTC), summing the costs declared by the
    /// services across all the spaces.
    ///
    /// Calls without a declared cost count as nothing.
    pub fn spesa_del_giorno(&self, utente: Uuid, giorno: &str) -> f64 {
        self.chiamate(utente, None).iter().filter(|c| c.il.starts_with(giorno)).filter_map(|c| c.costo).sum()
    }

    /// The file path of a dialogue: `<root>/<space>/<id>.jsonl`.
    fn file(&self, spazio: Uuid, id: Uuid) -> PathBuf {
        self.root.join(spazio.to_string()).join(format!("{id}.jsonl"))
    }

    /// Creates a new dialogue of `utente` in `spazio`, with the given title and engine.
    ///
    /// The first line (`Creato`) is written to disk with sequence 1, then the dialogue is
    /// cached and returned. Errors come from the file write.
    pub fn crea(&self, spazio: Uuid, utente: Uuid, titolo: &str, motore: InfoMotore) -> Result<Dialogo> {
        let id = cs_model::new_id();
        let riga = Riga {
            seq: 1,
            il: adesso(),
            record: Record::Creato { id, spazio, utente, titolo: titolo.to_string(), motore },
        };
        let p = self.file(spazio, id);
        fs::create_dir_all(p.parent().expect("il file ha una cartella"))?;
        self.scrivi_riga(&p, spazio, id, &riga)?;
        let d = Dialogo::da_prima_riga(&riga).expect("la prima riga è Creato");
        self.cache.lock().unwrap().insert(id, d.clone());
        Ok(d)
    }

    /// The dialogues of a user in a space, from the most recent (by `aggiornato`).
    ///
    /// It first tries to load the space if it is still unread; a failure to load is only
    /// logged, and the list has the dialogues already in memory.
    pub fn elenca(&self, spazio: Uuid, utente: Uuid) -> Vec<Sintesi> {
        if let Err(e) = self.carica(spazio) {
            tracing::warn!(%spazio, "dialoghi non letti: {e}");
        }
        let mut v: Vec<Sintesi> = self
            .cache
            .lock()
            .unwrap()
            .values()
            .filter(|d| d.spazio == spazio && d.utente == utente)
            .map(|d| Sintesi {
                id: d.id,
                titolo: d.titolo.clone(),
                motore: d.motore.clone(),
                creato: d.creato.clone(),
                aggiornato: d.aggiornato.clone(),
                messaggi: d.messaggi.len(),
            })
            .collect();
        v.sort_by(|a, b| b.aggiornato.cmp(&a.aggiornato));
        v
    }

    /// A dialogue, if it belongs to the user (the dialogues of the others do not exist for
    /// them).
    ///
    /// `AiError::NonTrovato` when the dialogue is not cached or is not the user's.
    pub fn leggi(&self, utente: Uuid, id: Uuid) -> Result<Dialogo> {
        self.cache.lock().unwrap().get(&id).filter(|d| d.utente == utente).cloned().ok_or(AiError::NonTrovato)
    }

    /// Adds a line to a dialogue and returns the line with its (new) number.
    ///
    /// The line is appended to the file (flushed) before being applied to the cached
    /// dialogue, so the disk stays the source of truth. A run state transition that is not
    /// allowed is refused with `AiError::NonValido`.
    pub fn aggiungi(&self, id: Uuid, record: Record) -> Result<Riga> {
        let mut cache = self.cache.lock().unwrap();
        let d = cache.get_mut(&id).ok_or(AiError::NonTrovato)?;
        if let Record::Run { run, stato, .. } = &record {
            if let Some(attuale) = d.runs.iter().find(|r| r.id == *run) {
                if !attuale.stato.puo_passare(*stato) {
                    return Err(AiError::NonValido(cs_i18n::tr!("ai-risposta-non-puo-passare", v0 = format!("{:?}", attuale.stato), stato = format!("{:?}", stato))));
                }
            }
        }
        let riga = Riga { seq: d.seq + 1, il: adesso(), record };
        self.scrivi_riga(&self.file(d.spazio, id), d.spazio, id, &riga)?;
        d.applica(&riga);
        Ok(riga)
    }

    /// Starts a response for a dialogue: writes the first `Run` line (state `InCoda`) and
    /// returns the id of the response and the saved line.
    ///
    /// `AiError::Occupato` when a response of the dialogue is already in progress (one
    /// response at a time).
    pub fn inizia_run(&self, id: Uuid) -> Result<(Uuid, Riga)> {
        let mut cache = self.cache.lock().unwrap();
        let d = cache.get_mut(&id).ok_or(AiError::NonTrovato)?;
        if d.run_attivo().is_some() {
            return Err(AiError::Occupato);
        }
        let run = cs_model::new_id();
        let riga = Riga {
            seq: d.seq + 1,
            il: adesso(),
            record: Record::Run { run, stato: StatoRun::InCoda, motivo: None, errore: None },
        };
        self.scrivi_riga(&self.file(d.spazio, id), d.spazio, id, &riga)?;
        d.applica(&riga);
        Ok((run, riga))
    }

    /// Takes the next line number for an event that is not saved (a piece of the response
    /// streamed to the user), advancing the counter of the dialogue.
    pub fn prossimo_seq(&self, id: Uuid) -> Result<u64> {
        let mut cache = self.cache.lock().unwrap();
        let d = cache.get_mut(&id).ok_or(AiError::NonTrovato)?;
        d.seq += 1;
        Ok(d.seq)
    }

    /// Deletes a dialogue of the user: removes its file and drops it from the cache.
    ///
    /// `AiError::NonTrovato` when it is not the user's, `AiError::Occupato` while a response
    /// is in progress (it must be finished or interrupted first).
    pub fn elimina(&self, utente: Uuid, id: Uuid) -> Result<()> {
        let mut cache = self.cache.lock().unwrap();
        let d = cache.get(&id).filter(|d| d.utente == utente).ok_or(AiError::NonTrovato)?;
        if d.run_attivo().is_some() {
            return Err(AiError::Occupato);
        }
        fs::remove_file(self.file(d.spazio, id))?;
        cache.remove(&id);
        Ok(())
    }
}

impl Archivio {
    /// Writes a line at the end of the file (in an envelope if the space is encrypted, see
    /// `testo_riga`) and flushes it to disk (`sync_data`).
    ///
    /// The write is only-appended: a crash in the middle leaves a partial line, which the
    /// reader drops.
    fn scrivi_riga(&self, p: &Path, spazio: Uuid, dialogo: Uuid, riga: &Riga) -> Result<()> {
        let mut line = testo_riga(self.sigillo_per(spazio), spazio, dialogo, riga)?;
        line.push(b'\n');
        let mut f = OpenOptions::new().create(true).append(true).open(p)?;
        f.write_all(&line)?;
        f.sync_data()?;
        Ok(())
    }
}

/// How the reading of a dialogue file went.
enum Lettura {
    /// The dialogue was read (with its header line).
    Dialogo(Box<Dialogo>),
    /// The file has no header line (not a dialogue file, or empty).
    Vuoto,
    /// The lines are sealed and the space is locked: nothing could be read.
    Chiuso,
}

/// Reads a dialogue from its file, applying the lines to its state.
///
/// A last incomplete line (the process stopped while writing it) is ignored — and cut from
/// the file, so the next appended line does not stick to it; any other unreadable line is an
/// error. Sealed lines the sealer cannot open give `Lettura::Chiuso`.
fn leggi_file(p: &Path, sigillo: Option<&dyn Sigillo>, spazio: Uuid, id: Uuid) -> Result<Lettura> {
    let text = {
        let mut s = String::new();
        let mut r = BufReader::new(File::open(p)?);
        let mut line = String::new();
        while r.read_line(&mut line)? > 0 {
            s.push_str(&line);
            line.clear();
        }
        s
    };
    let complete = text.is_empty() || text.ends_with('\n');
    if !complete {
        // Si toglie la riga a metà, così la prossima riga aggiunta non ci si attacca.
        let keep = text.rfind('\n').map_or(0, |i| i + 1);
        OpenOptions::new().write(true).open(p)?.set_len(keep as u64)?;
    }
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let mut d: Option<Dialogo> = None;
    for (i, l) in lines.iter().enumerate() {
        let riga: Riga = match leggi_riga(sigillo, spazio, id, l) {
            Ok(Some(r)) => r,
            Ok(None) => return Ok(Lettura::Chiuso),
            Err(_) if i + 1 == lines.len() && !complete => break,
            Err(e) => return Err(e),
        };
        match &mut d {
            None => d = Dialogo::da_prima_riga(&riga),
            Some(d) => d.applica(&riga),
        }
        if d.is_none() {
            return Ok(Lettura::Vuoto);
        }
    }
    Ok(d.map_or(Lettura::Vuoto, |d| Lettura::Dialogo(Box::new(d))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialogo::{Messaggio, Ruolo};

    /// An `InfoMotore` for tests.
    fn motore() -> InfoMotore {
        InfoMotore { motore: "ollama".into(), modello: Some("llama3".into()), provider: None }
    }

    /// A `Record::Messaggio` for tests.
    fn msg(testo: &str) -> Record {
        Record::Messaggio {
            messaggio: Messaggio {
                id: cs_model::new_id(),
                ruolo: Ruolo::Utente,
                testo: testo.into(),
                il: adesso(),
                contesto: vec![],
                run: None,
                per_il_modello: None,
                richiesta: None,
                azioni: None,
            },
        }
    }

    /// Test: dialogues are saved, private per user, and reopened.
    #[test]
    fn dialoghi_salvati_privati_e_riaperti() {
        let dir = tempfile::tempdir().unwrap();
        let (sp, anna, bruno) = (cs_model::new_id(), cs_model::new_id(), cs_model::new_id());
        let a = Archivio::apri(dir.path()).unwrap();
        let d = a.crea(sp, anna, "Capitolo 2", motore()).unwrap();
        a.aggiungi(d.id, msg("Accorcia il dialogo")).unwrap();
        a.aggiungi(d.id, Record::Titolo { titolo: "Il dialogo".into() }).unwrap();
        assert_eq!(a.elenca(sp, anna).len(), 1);
        assert!(a.elenca(sp, bruno).is_empty(), "i dialoghi sono privati");
        assert!(matches!(a.leggi(bruno, d.id), Err(AiError::NonTrovato)));
        drop(a);
        let a = Archivio::apri(dir.path()).unwrap();
        let d2 = a.leggi(anna, d.id).unwrap();
        assert_eq!(d2.titolo, "Il dialogo");
        assert_eq!(d2.messaggi.len(), 1);
        assert_eq!(d2.seq, 3);
        // Il file sta fuori dalla cartella degli spazi.
        assert!(dir.path().join(sp.to_string()).join(format!("{}.jsonl", d.id)).exists());
        a.elimina(anna, d.id).unwrap();
        assert!(a.elenca(sp, anna).is_empty());
    }

    /// Test: one response at a time, and responses in progress are interrupted at restart.
    #[test]
    fn una_risposta_per_volta_e_interrotte_al_riavvio() {
        let dir = tempfile::tempdir().unwrap();
        let (sp, anna) = (cs_model::new_id(), cs_model::new_id());
        let a = Archivio::apri(dir.path()).unwrap();
        let d = a.crea(sp, anna, "Prova", motore()).unwrap();
        let (run, _) = a.inizia_run(d.id).unwrap();
        assert!(matches!(a.inizia_run(d.id), Err(AiError::Occupato)));
        a.aggiungi(d.id, Record::Run { run, stato: StatoRun::InCorso, motivo: None, errore: None }).unwrap();
        // Un passaggio non ammesso.
        assert!(a
            .aggiungi(d.id, Record::Run { run, stato: StatoRun::InCoda, motivo: None, errore: None })
            .is_err());
        assert!(matches!(a.elimina(anna, d.id), Err(AiError::Occupato)));
        // Il server si ferma con la risposta in corso.
        drop(a);
        let a = Archivio::apri(dir.path()).unwrap();
        let d2 = a.leggi(anna, d.id).unwrap();
        assert_eq!(d2.runs[0].stato, StatoRun::Interrotto);
        assert!(d2.run_attivo().is_none());
        // Ora se ne può fare un'altra.
        a.inizia_run(d.id).unwrap();
    }

    /// An encrypted space for the tests: the key exists only while the test "opens" the
    /// space.
    struct Prova {
        /// The space key, sealed with while the space is open.
        chiave: cs_crypto::SpaceKey,
        /// Whether the test space is currently "open" (the flag checked by `aperto`).
        aperto: std::sync::atomic::AtomicBool,
    }

    impl Sigillo for Prova {
        /// Always reports the space as encrypted.
        fn cifrato(&self, _: Uuid) -> bool {
            true
        }
        /// True only when the test opens the space.
        fn aperto(&self, _: Uuid) -> bool {
            self.aperto.load(std::sync::atomic::Ordering::SeqCst)
        }
        /// Seals a line, refusing while the test space is locked.
        fn chiudi(&self, sp: Uuid, d: Uuid, seq: u64, c: &[u8]) -> std::result::Result<Vec<u8>, String> {
            if !self.aperto(sp) {
                return Err("bloccato".into());
            }
            ChiaveSpazio(self.chiave.clone()).chiudi(sp, d, seq, c)
        }
        /// Opens a line, refusing while the test space is locked.
        fn apri(&self, sp: Uuid, d: Uuid, seq: u64, b: &[u8]) -> std::result::Result<Vec<u8>, String> {
            if !self.aperto(sp) {
                return Err("bloccato".into());
            }
            ChiaveSpazio(self.chiave.clone()).apri(sp, d, seq, b)
        }
    }

    /// Test: dialogues of encrypted spaces are sealed on disk and handled when locked or
    /// re-encrypted.
    #[test]
    fn dialoghi_cifrati_negli_spazi_cifrati() {
        use std::sync::atomic::Ordering;
        let dir = tempfile::tempdir().unwrap();
        let (sp, anna) = (cs_model::new_id(), cs_model::new_id());
        let prova = Arc::new(Prova { chiave: cs_crypto::SpaceKey::from_bytes([7; 32]), aperto: true.into() });
        let a = Archivio::apri_con(dir.path(), Some(prova.clone())).unwrap();
        let d = a.crea(sp, anna, "Il diario segreto", motore()).unwrap();
        a.aggiungi(d.id, msg("La lettera nel cassetto")).unwrap();
        let p = dir.path().join(sp.to_string()).join(format!("{}.jsonl", d.id));
        let testo = fs::read_to_string(&p).unwrap();
        assert!(!testo.contains("cassetto") && !testo.contains("diario"), "su disco solo buste: {testo}");
        assert_eq!(testo.lines().count(), 2);
        // Bloccato: escono dalla memoria e non si scrive.
        prova.aperto.store(false, Ordering::SeqCst);
        assert_eq!(a.dimentica(sp), vec![d.id]);
        assert!(a.elenca(sp, anna).is_empty());
        assert!(a.aggiungi(d.id, msg("dopo")).is_err());
        assert!(a.leggi(anna, d.id).is_err());
        // Riaperto il programma con lo spazio bloccato: niente; aperto lo spazio: tutto.
        drop(a);
        let a = Archivio::apri_con(dir.path(), Some(prova.clone())).unwrap();
        assert!(a.elenca(sp, anna).is_empty());
        prova.aperto.store(true, Ordering::SeqCst);
        assert_eq!(a.elenca(sp, anna).len(), 1);
        assert_eq!(a.leggi(anna, d.id).unwrap().messaggi[0].testo, "La lettera nel cassetto");
        // Chiave nuova (si è tolto l'accesso a qualcuno): si ricifra, e si legge con la nuova.
        let nuova = ChiaveSpazio(cs_crypto::SpaceKey::from_bytes([9; 32]));
        assert_eq!(a.ricifra(sp, Some(prova.as_ref()), Some(&nuova)).unwrap(), 1);
        drop(a);
        let a = Archivio::apri_con(dir.path(), Some(Arc::new(nuova))).unwrap();
        assert_eq!(a.leggi(anna, d.id).unwrap().titolo, "Il diario segreto");
        // Spazio non più cifrato: in chiaro, si legge senza chiavi.
        let nuova = ChiaveSpazio(cs_crypto::SpaceKey::from_bytes([9; 32]));
        a.ricifra(sp, Some(&nuova), None).unwrap();
        assert!(fs::read_to_string(&p).unwrap().contains("cassetto"));
        drop(a);
        let a = Archivio::apri(dir.path()).unwrap();
        assert_eq!(a.leggi(anna, d.id).unwrap().messaggi.len(), 1);
        // Il consenso resta su questo computer.
        assert!(!a.consenso(sp));
        a.consenti(sp, true).unwrap();
        drop(a);
        let a = Archivio::apri(dir.path()).unwrap();
        assert!(a.consenso(sp));
        a.consenti(sp, false).unwrap();
        assert!(!a.consenso(sp));
    }

    /// Test: a partial line at the end of the file is dropped on reading.
    #[test]
    fn riga_a_meta_ignorata() {
        let dir = tempfile::tempdir().unwrap();
        let (sp, anna) = (cs_model::new_id(), cs_model::new_id());
        let a = Archivio::apri(dir.path()).unwrap();
        let d = a.crea(sp, anna, "Prova", motore()).unwrap();
        a.aggiungi(d.id, msg("uno")).unwrap();
        drop(a);
        let p = dir.path().join(sp.to_string()).join(format!("{}.jsonl", d.id));
        let mut f = OpenOptions::new().append(true).open(&p).unwrap();
        f.write_all(br#"{"seq":3,"il":"2026-11-10T18:00:00Z","tipo":"mess"#).unwrap();
        drop(f);
        let a = Archivio::apri(dir.path()).unwrap();
        let d2 = a.leggi(anna, d.id).unwrap();
        assert_eq!(d2.messaggi.len(), 1);
        assert_eq!(d2.seq, 2);
        // La riga a metà è stata tolta: le righe nuove si leggono.
        a.aggiungi(d.id, msg("due")).unwrap();
        drop(a);
        let a = Archivio::apri(dir.path()).unwrap();
        assert_eq!(a.leggi(anna, d.id).unwrap().messaggi.len(), 2);
    }
}
