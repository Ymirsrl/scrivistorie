//! Il pacchetto base per chi traduce: uno `.zip` con l'inglese e un `lingua.toml` da compilare,
//! e la lettura dello `.zip` compilato. Lo `.zip` viene da fuori: si leggono solo i nomi
//! ammessi, con un tetto alla dimensione decompressa (mai allocare oltre il limite).

use crate::pacchetto::{Contenuto, ErrorePacchetto, DIMENSIONE_MASSIMA, FILE_AMMESSI};
use crate::registro::{self, Direzione};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// Quante voci di file al massimo (cartelle e voci di sistema, come `__MACOSX/`, non contano).
const VOCI_MASSIME: usize = 16;
/// Quante voci al massimo nell'archivio, di qualunque tipo: non si leggono directory centrali enormi.
const VOCI_TOTALI_MASSIME: usize = 64;
/// Il file dello `.zip` con i dati della lingua.
const TOML: &str = "lingua.toml";
/// Le istruzioni per chi traduce, nella lingua scelta da chi crea lo `.zip`.
const LEGGIMI: &str = "LEGGIMI.txt";
/// Le stesse istruzioni di `LEGGIMI.txt`, sempre in inglese (per chi non legge la lingua dell'interfaccia).
const README: &str = "README.txt";

/// Il contenuto di `lingua.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinguaToml {
    #[serde(default)]
    pub lingua: String,
    #[serde(default)]
    pub nome: String,
    #[serde(default = "uno")]
    pub versione: u64,
    #[serde(default = "ltr")]
    pub direzione: Direzione,
    #[serde(default)]
    pub riferimento: String,
}

/// La versione predefinita di `lingua.toml`.
fn uno() -> u64 {
    1
}
/// Il verso di scrittura predefinito di `lingua.toml`.
fn ltr() -> Direzione {
    Direzione::Ltr
}

/// Legge `lingua.toml` senza i controlli sui valori (chi chiama può completarli, per esempio
/// dalla riga di comando); restano gli errori di sintassi e le chiavi sconosciute.
pub fn leggi_lingua_toml_parziale(testo: &str) -> Result<LinguaToml, ErrorePacchetto> {
    toml::from_str(testo).map_err(|e| ErrorePacchetto::LinguaToml(e.message().to_owned()))
}

/// I controlli sui valori finali: `lingua` (un'etichetta valida) e `nome` non vuoti, `versione` almeno 1.
pub fn controlla_lingua_toml(t: &LinguaToml) -> Result<(), ErrorePacchetto> {
    for (campo, valore) in [("lingua", &t.lingua), ("nome", &t.nome)] {
        if valore.trim().is_empty() {
            return Err(ErrorePacchetto::LinguaToml(crate::tr!("lang-pack-err-toml-manca", campo = campo)));
        }
    }
    if t.versione < 1 {
        return Err(ErrorePacchetto::LinguaToml(crate::tr!("lang-pack-err-toml-versione")));
    }
    if registro::normalizza_tag(&t.lingua).is_none() {
        return Err(ErrorePacchetto::LinguaToml(crate::tr!("lang-pack-err-toml-tag", tag = t.lingua)));
    }
    Ok(())
}

/// Legge `lingua.toml` e ne controlla i valori ([`controlla_lingua_toml`]).
pub fn leggi_lingua_toml(testo: &str) -> Result<LinguaToml, ErrorePacchetto> {
    let t = leggi_lingua_toml_parziale(testo)?;
    controlla_lingua_toml(&t)?;
    Ok(t)
}

/// Il `lingua.toml` da compilare, senza la riga finale `riferimento`.
const LINGUA_TOML: &str = "# Fill in these fields. / Compila questi campi.\n\
# lingua: the language tag, e.g. \"fr\" or \"pt-BR\". / l'etichetta della lingua, per esempio \"fr\".\n\
lingua = \"\"\n\
# nome: the name of the language, in that language, e.g. \"Francais\". / il nome della lingua, nella lingua.\n\
nome = \"\"\n\
# versione: raise it at each new release of your translation. / alzala a ogni nuova uscita.\n\
versione = 1\n\
# direzione: \"ltr\" (left to right) or \"rtl\" (right to left). / \"ltr\" o \"rtl\".\n\
direzione = \"ltr\"\n\
# riferimento: the Scrivistorie version this was translated from; leave it as is. / lascialo com'e.\n";

/// Lo `.zip` da dare a chi traduce: i quattro `.ftl` inglesi, `lingua.toml` da compilare e
/// `LEGGIMI.txt` (il testo `leggimi`, scelto da chi chiama nella lingua giusta) e `README.txt`
/// (le stesse istruzioni in inglese).
pub fn pacchetto_base(leggimi: &str) -> Vec<u8> {
    let en = crate::SOURCES.iter().find(|(l, _)| *l == "en").map_or(&[][..], |(_, f)| *f);
    let toml = format!("{LINGUA_TOML}riferimento = \"{}\"\n", env!("CARGO_PKG_VERSION"));
    let opzioni = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut z = ZipWriter::new(Cursor::new(Vec::new()));
    let mut scrivi = |nome: &str, testo: &str| {
        z.start_file(nome, opzioni).expect("scrittura in memoria");
        z.write_all(testo.as_bytes()).expect("scrittura in memoria");
    };
    scrivi(LEGGIMI, leggimi);
    scrivi(README, &crate::tr_in("en", "lang-base-leggimi", None));
    scrivi(TOML, &toml);
    for (nome, testo) in en {
        scrivi(nome, testo);
    }
    z.finish().expect("scrittura in memoria").into_inner()
}

/// I primi byte di uno `.zip` (anche vuoto).
pub fn e_zip(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06")
}

/// Il nome di una voce dentro lo `.zip`: `Ok(None)` se va ignorata, altrimenti (cartella, nome).
fn classifica(grezzo: &str) -> Result<Option<(Option<String>, String)>, ErrorePacchetto> {
    let n = grezzo.replace('\\', "/");
    if n.starts_with("__MACOSX/") || n.ends_with('/') || n.rsplit('/').next() == Some(".DS_Store") {
        return Ok(None);
    }
    let no = || ErrorePacchetto::ZipVoce(grezzo.to_owned());
    let b = n.as_bytes();
    if n.starts_with('/') || (b.len() >= 2 && b[1] == b':') {
        return Err(no());
    }
    let parti: Vec<&str> = n.split('/').collect();
    if parti.iter().any(|p| p.is_empty() || *p == "." || *p == "..") || parti.len() > 2 {
        return Err(no());
    }
    let nome = parti[parti.len() - 1];
    if nome != TOML && nome != LEGGIMI && nome != README && !FILE_AMMESSI.contains(&nome) {
        return Err(no());
    }
    let cartella = (parti.len() == 2).then(|| parti[0].to_owned());
    Ok(Some((cartella, nome.to_owned())))
}

/// Il numero di voci che la fine della directory centrale dichiara (`None` se non si trova o è zip64).
fn voci_dichiarate(bytes: &[u8]) -> Option<usize> {
    let i = bytes.windows(4).rposition(|f| f == b"PK\x05\x06")?;
    let n = u16::from_le_bytes(bytes.get(i + 10..i + 12)?.try_into().ok()?);
    (n != u16::MAX).then_some(usize::from(n))
}

/// Legge lo `.zip` compilato dal traduttore: ne esce il contenuto di un pacchetto (formato 1)
/// da serializzare e far passare da [`crate::pacchetto::leggi`] o `installa`.
pub fn da_zip(bytes: &[u8]) -> Result<Contenuto, ErrorePacchetto> {
    da_zip_con(bytes, |_| Ok(()))
}

/// Come [`da_zip`], ma `completa` può cambiare i valori letti da `lingua.toml` (che qui può
/// avere `lingua` e `nome` vuoti) prima dei controlli, che valgono sui valori risultanti.
pub fn da_zip_con(bytes: &[u8], completa: impl FnOnce(&mut LinguaToml) -> Result<(), ErrorePacchetto>) -> Result<Contenuto, ErrorePacchetto> {
    if bytes.len() > DIMENSIONE_MASSIMA {
        return Err(ErrorePacchetto::ZipTroppoGrande);
    }
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|e| ErrorePacchetto::Zip(e.to_string()))?;
    if zip.len() > VOCI_TOTALI_MASSIME {
        return Err(ErrorePacchetto::ZipTroppeVoci);
    }
    // La libreria fonde in silenzio due voci con lo stesso nome esatto: se la directory centrale
    // ne dichiara di più di quelle lette, il pacchetto è ambiguo.
    if voci_dichiarate(bytes).is_some_and(|n| n != zip.len()) {
        return Err(ErrorePacchetto::Zip(crate::tr!("lang-pack-err-zip-ripetute")));
    }
    // Prima i nomi (niente si decomprime finché non sono tutti validi).
    let mut voci: Vec<(usize, String)> = Vec::new();
    let mut cartella: Option<Option<String>> = None;
    for i in 0..zip.len() {
        let f = zip.by_index_raw(i).map_err(|e| ErrorePacchetto::Zip(e.to_string()))?;
        let grezzo = f.name().to_owned();
        let Some((c, nome)) = classifica(&grezzo)? else { continue };
        if voci.len() >= VOCI_MASSIME {
            return Err(ErrorePacchetto::ZipTroppeVoci);
        }
        match &cartella {
            None => cartella = Some(c),
            Some(prima) if *prima == c => {}
            Some(_) => return Err(ErrorePacchetto::ZipVoce(grezzo)),
        }
        if voci.iter().any(|(_, n)| *n == nome) {
            return Err(ErrorePacchetto::ZipVoce(grezzo));
        }
        if !matches!(f.compression(), CompressionMethod::Stored | CompressionMethod::Deflated) {
            return Err(ErrorePacchetto::ZipMetodo(grezzo));
        }
        voci.push((i, nome));
    }
    let mut resto = DIMENSIONE_MASSIMA as u64;
    let mut testi: BTreeMap<String, String> = BTreeMap::new();
    for (i, nome) in voci {
        if nome == LEGGIMI || nome == README {
            continue;
        }
        let mut f = zip.by_index(i).map_err(|e| ErrorePacchetto::Zip(e.to_string()))?;
        let mut buf = Vec::new();
        f.by_ref().take(resto + 1).read_to_end(&mut buf).map_err(|e| ErrorePacchetto::Zip(format!("{nome}: {e}")))?;
        if buf.len() as u64 > resto {
            return Err(ErrorePacchetto::ZipTroppoGrande);
        }
        resto -= buf.len() as u64;
        let testo = String::from_utf8(buf).map_err(|_| ErrorePacchetto::ZipNonUtf8(nome.clone()))?;
        // Un BOM UTF-8 (Blocco note, certi editor) non è parte del testo: Fluent lo darebbe come errore.
        let testo = testo.strip_prefix('\u{feff}').map(str::to_owned).unwrap_or(testo);
        testi.insert(nome, testo);
    }
    let toml = testi.remove(TOML).ok_or(ErrorePacchetto::ZipSenzaToml)?;
    let mut t = leggi_lingua_toml_parziale(&toml)?;
    completa(&mut t)?;
    controlla_lingua_toml(&t)?;
    let lingua = registro::normalizza_tag(&t.lingua).ok_or_else(|| ErrorePacchetto::Tag(t.lingua.clone()))?;
    Ok(Contenuto { formato: 1, lingua, nome: t.nome, direzione: t.direzione, versione: t.versione, riferimento: t.riferimento, file: testi })
}
