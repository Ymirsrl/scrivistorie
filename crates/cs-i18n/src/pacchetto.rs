//! Il pacchetto di lingua su disco: la busta JSON, la firma Ed25519, i controlli al caricamento
//! e la cartella dei pacchetti installati.
//!
//! Una busta è `{"contenuto": "<testo JSON>", "firma": {"chiave": "<id>", "ed25519": "<base64>"}}`.
//! La firma (facoltativa) è sui byte UTF-8 di `contenuto`. Un pacchetto è *ufficiale* solo se la
//! firma c'è, l'id della chiave è tra quelle note e la verifica riesce; senza firma o con una
//! chiave sconosciuta è *non ufficiale*; con una chiave nota e una firma che non torna è
//! rifiutato. L'etichetta registrata è sempre quella scritta nel contenuto, mai il nome del file.

use crate::registro::{self, Direzione, InfoPacchetto};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub use crate::zip_base::{controlla_lingua_toml, da_zip, da_zip_con, e_zip, leggi_lingua_toml, leggi_lingua_toml_parziale, pacchetto_base, LinguaToml};

/// Le chiavi pubbliche che rendono ufficiale un pacchetto: (id, chiave Ed25519).
pub const CHIAVI_UFFICIALI: &[(&str, [u8; 32])] = &[];

/// L'indirizzo del catalogo delle lingue (l'elenco firmato dei pacchetti scaricabili). Vuoto
/// nella prima versione: senza catalogo configurato non si scarica niente (docs/lingua.md).
pub const CATALOGO: &str = "";

/// La dimensione massima di un pacchetto (controllata sui byte grezzi, prima di leggerlo).
pub const DIMENSIONE_MASSIMA: usize = 4 * 1024 * 1024;

/// I soli nomi di file ammessi nel pacchetto.
pub(crate) const FILE_AMMESSI: &[&str] = &["interfaccia.ftl", "web.ftl", "server.ftl", "schema.ftl"];

/// Come finisce il nome del file di un pacchetto installato (`<tag>.lingua.json`).
const SUFFISSO: &str = ".lingua.json";

/// La firma di una busta: quale chiave l'ha fatta e il suo valore.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Firma {
    pub chiave: String,
    /// La firma, in base64 standard.
    pub ed25519: String,
}

/// Il file del pacchetto (o del catalogo): il contenuto come testo, e la firma su quel testo.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Busta {
    pub contenuto: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firma: Option<Firma>,
}

/// Il contenuto di un pacchetto di lingua: i suoi dati e i testi.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contenuto {
    pub formato: u32,
    pub lingua: String,
    pub nome: String,
    pub direzione: Direzione,
    pub versione: u64,
    /// Da quale versione dell'italiano è tradotto (testo libero).
    pub riferimento: String,
    /// Nome del file `.ftl` → testo.
    pub file: BTreeMap<String, String>,
}

/// Da chi viene un pacchetto, secondo la firma.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Provenienza {
    /// Firmato con la chiave di questo id.
    Ufficiale(String),
    NonUfficiale,
}

/// Un pacchetto letto e controllato.
#[derive(Clone, Debug)]
pub struct Letto {
    pub contenuto: Contenuto,
    pub provenienza: Provenienza,
    pub info: InfoPacchetto,
}

/// Perché un pacchetto (o il catalogo) è stato rifiutato. `Display` dà il messaggio nella lingua
/// corrente.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ErrorePacchetto {
    TroppoGrande,
    Json(String),
    Formato(u32),
    Tag(String),
    FirmaNonValida,
    /// Il catalogo non è firmato, o lo è con una chiave che non si conosce: non si usa.
    CatalogoNonFirmato,
    Fluent { file: String, errori: usize },
    FileSconosciuto(String),
    /// Un altro file della cartella ha già questa etichetta (ne vale uno solo).
    TagRipetuto(String),
    Io(String),
    /// Lo `.zip` non si legge.
    Zip(String),
    /// Lo `.zip` (o ciò che contiene, decompresso) supera la dimensione massima.
    ZipTroppoGrande,
    ZipTroppeVoci,
    /// Una voce dello `.zip` con un nome non ammesso.
    ZipVoce(String),
    /// Una voce compressa con un metodo non ammesso.
    ZipMetodo(String),
    ZipNonUtf8(String),
    ZipSenzaToml,
    /// Un errore di `lingua.toml` (il dettaglio nomina il campo).
    LinguaToml(String),
}

impl std::fmt::Display for ErrorePacchetto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let testo = match self {
            Self::TroppoGrande => crate::tr!("lang-pack-err-troppo-grande"),
            Self::Json(d) => crate::tr!("lang-pack-err-json", dettaglio = d),
            Self::Formato(n) => crate::tr!("lang-pack-err-formato", formato = n),
            Self::Tag(t) => crate::tr!("lang-pack-err-tag", tag = t),
            Self::FirmaNonValida => crate::tr!("lang-pack-err-firma"),
            Self::CatalogoNonFirmato => crate::tr!("lang-pack-err-catalogo-firma"),
            Self::Fluent { file, errori } => crate::tr!("lang-pack-err-fluent", file = file, errori = errori),
            Self::FileSconosciuto(n) => crate::tr!("lang-pack-err-file", file = n),
            Self::TagRipetuto(t) => crate::tr!("lang-pack-err-tag-ripetuto", tag = t),
            Self::Io(d) => crate::tr!("lang-pack-err-io", dettaglio = d),
            Self::Zip(d) => crate::tr!("lang-pack-err-zip", dettaglio = d),
            Self::ZipTroppoGrande => crate::tr!("lang-pack-err-zip-troppo-grande"),
            Self::ZipTroppeVoci => crate::tr!("lang-pack-err-zip-troppe-voci"),
            Self::ZipVoce(n) => crate::tr!("lang-pack-err-zip-voce", voce = n),
            Self::ZipMetodo(n) => crate::tr!("lang-pack-err-zip-metodo", voce = n),
            Self::ZipNonUtf8(n) => crate::tr!("lang-pack-err-zip-utf8", file = n),
            Self::ZipSenzaToml => crate::tr!("lang-pack-err-zip-senza-toml"),
            Self::LinguaToml(d) => crate::tr!("lang-pack-err-toml", dettaglio = d),
        };
        f.write_str(&testo)
    }
}

impl std::error::Error for ErrorePacchetto {}

/// Firma `contenuto` con la chiave privata (32 byte): per le prove e per lo strumento che
/// prepara i pacchetti ufficiali.
pub fn firma(contenuto: &str, id: &str, chiave_privata: &[u8; 32]) -> Busta {
    let sig = SigningKey::from_bytes(chiave_privata).sign(contenuto.as_bytes());
    Busta { contenuto: contenuto.to_owned(), firma: Some(Firma { chiave: id.to_owned(), ed25519: STANDARD.encode(sig.to_bytes()) }) }
}

/// Legge e controlla un pacchetto con le chiavi ufficiali incorporate.
pub fn leggi(bytes: &[u8]) -> Result<Letto, ErrorePacchetto> {
    leggi_con(bytes, CHIAVI_UFFICIALI)
}

/// Come [`leggi`], con l'elenco delle chiavi ufficiali dato (per le prove).
pub fn leggi_con(bytes: &[u8], chiavi: &[(&str, [u8; 32])]) -> Result<Letto, ErrorePacchetto> {
    if bytes.len() > DIMENSIONE_MASSIMA {
        return Err(ErrorePacchetto::TroppoGrande);
    }
    let busta: Busta = serde_json::from_slice(bytes).map_err(|e| ErrorePacchetto::Json(e.to_string()))?;
    let provenienza = verifica(&busta, chiavi)?;
    let contenuto: Contenuto = serde_json::from_str(&busta.contenuto).map_err(|e| ErrorePacchetto::Json(e.to_string()))?;
    if contenuto.formato != 1 {
        return Err(ErrorePacchetto::Formato(contenuto.formato));
    }
    let tag = registro::normalizza_tag(&contenuto.lingua).ok_or_else(|| ErrorePacchetto::Tag(contenuto.lingua.clone()))?;
    let mut file = Vec::new();
    for (nome, testo) in &contenuto.file {
        if !FILE_AMMESSI.contains(&nome.as_str()) {
            return Err(ErrorePacchetto::FileSconosciuto(nome.clone()));
        }
        if let Err((_, errori)) = fluent_syntax::parser::parse(testo.as_str()) {
            return Err(ErrorePacchetto::Fluent { file: nome.clone(), errori: errori.len() });
        }
        file.push((nome.clone(), testo.clone()));
    }
    let (completezza, mut avvisi) = registro::analizza(&file);
    avvisi.extend(avvisi_html(&tag, &file));
    let info = InfoPacchetto { versione: contenuto.versione, ufficiale: matches!(provenienza, Provenienza::Ufficiale(_)), completezza, avvisi };
    Ok(Letto { contenuto, provenienza, info })
}

/// La provenienza di una busta: non ufficiale senza firma o con una chiave che non è tra `chiavi`;
/// errore se la chiave è nota e la firma non torna.
fn verifica(busta: &Busta, chiavi: &[(&str, [u8; 32])]) -> Result<Provenienza, ErrorePacchetto> {
    let Some(firma) = &busta.firma else { return Ok(Provenienza::NonUfficiale) };
    let Some((_, pubblica)) = chiavi.iter().find(|(id, _)| *id == firma.chiave) else { return Ok(Provenienza::NonUfficiale) };
    let chiave = VerifyingKey::from_bytes(pubblica).map_err(|_| ErrorePacchetto::FirmaNonValida)?;
    let grezza = STANDARD.decode(&firma.ed25519).map_err(|_| ErrorePacchetto::FirmaNonValida)?;
    let grezza: [u8; 64] = grezza.try_into().map_err(|_| ErrorePacchetto::FirmaNonValida)?;
    chiave.verify_strict(busta.contenuto.as_bytes(), &Signature::from_bytes(&grezza)).map_err(|_| ErrorePacchetto::FirmaNonValida)?;
    Ok(Provenienza::Ufficiale(firma.chiave.clone()))
}

/// Una voce del catalogo: un pacchetto scaricabile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoceCatalogo {
    pub lingua: String,
    pub nome: String,
    pub versione: u64,
    /// Dove si scarica il pacchetto (anche relativo all'indirizzo del catalogo).
    pub url: String,
    /// L'impronta SHA-256 dei byte del file del pacchetto, in esadecimale.
    pub sha256: String,
    /// Percentuale (0–100) dei messaggi italiani tradotti.
    pub completezza: u8,
}

/// Il catalogo delle lingue: `contenuto` di una busta, firmata dal progetto.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalogo {
    pub formato: u32,
    pub lingue: Vec<VoceCatalogo>,
}

/// Dimensione massima del catalogo.
pub const DIMENSIONE_MASSIMA_CATALOGO: usize = 1024 * 1024;

/// Legge il catalogo: una busta come quella dei pacchetti, ma **solo firmata** con una delle
/// `chiavi` note. Non firmato, chiave sconosciuta o firma sbagliata: errore, il catalogo non si
/// usa.
pub fn leggi_catalogo(bytes: &[u8], chiavi: &[(&str, [u8; 32])]) -> Result<Catalogo, ErrorePacchetto> {
    if bytes.len() > DIMENSIONE_MASSIMA_CATALOGO {
        return Err(ErrorePacchetto::TroppoGrande);
    }
    let busta: Busta = serde_json::from_slice(bytes).map_err(|e| ErrorePacchetto::Json(e.to_string()))?;
    match verifica(&busta, chiavi)? {
        Provenienza::Ufficiale(_) => {}
        Provenienza::NonUfficiale => return Err(ErrorePacchetto::CatalogoNonFirmato),
    }
    let catalogo: Catalogo = serde_json::from_str(&busta.contenuto).map_err(|e| ErrorePacchetto::Json(e.to_string()))?;
    if catalogo.formato != 1 {
        return Err(ErrorePacchetto::Formato(catalogo.formato));
    }
    Ok(catalogo)
}

/// Un avviso per ogni messaggio che l'interfaccia mostra con formattazione (`HTML_MESSAGES`) e
/// che nel pacchetto ha tag che il filtro scarterebbe. Il pacchetto resta accettato. Si guardano
/// solo i testi fissi del messaggio: è un limite accettato, perché a runtime il filtro HTML
/// ripulisce comunque l'uscita già formattata.
fn avvisi_html(tag: &str, file: &[(String, String)]) -> Vec<String> {
    use fluent_syntax::ast::{Entry, PatternElement};
    let mut avvisi = Vec::new();
    for (nome, testo) in file {
        let Ok(res) = fluent_syntax::parser::parse(testo.as_str()) else { continue };
        for voce in &res.body {
            let Entry::Message(m) = voce else { continue };
            if !crate::HTML_MESSAGES.contains(&m.id.name) {
                continue;
            }
            let Some(p) = &m.value else { continue };
            let mut solo_testo = String::new();
            for el in &p.elements {
                if let PatternElement::TextElement { value } = el {
                    solo_testo.push_str(value);
                }
            }
            let vietati = crate::html::disallowed_tags(&solo_testo);
            if !vietati.is_empty() {
                avvisi.push(format!("{tag}/{nome}: il messaggio «{}» ha tag non ammessi, che verranno tolti: {}", m.id.name, vietati.join(" ")));
            }
        }
    }
    avvisi
}

/// Mette nel registro un pacchetto già controllato e ne dà l'etichetta normalizzata.
fn registra_letto(l: &Letto) -> Result<String, ErrorePacchetto> {
    let tag = registro::normalizza_tag(&l.contenuto.lingua).ok_or_else(|| ErrorePacchetto::Tag(l.contenuto.lingua.clone()))?;
    let file: Vec<(String, String)> = l.contenuto.file.iter().map(|(n, t)| (n.clone(), t.clone())).collect();
    // `registra` ricalcola da sé completezza e avvisi dei messaggi: qui si passano solo quelli
    // dei tag HTML, per non averli doppi.
    let mut info = l.info.clone();
    info.avvisi = avvisi_html(&tag, &file);
    registro::registra(&tag, &l.contenuto.nome, l.contenuto.direzione, info, &file).map_err(ErrorePacchetto::Tag)?;
    Ok(tag)
}

/// I tag registrati da ciascuna cartella (per toglierli quando il file sparisce).
static DA_CARTELLA: Mutex<Option<HashMap<PathBuf, BTreeSet<String>>>> = Mutex::new(None);

/// Ricorda che la lingua `tag` viene dalla cartella `dir` (vedi [`DA_CARTELLA`]).
fn segna(dir: &Path, tag: &str) {
    let mut g = DA_CARTELLA.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(HashMap::new).entry(dir.to_path_buf()).or_default().insert(tag.to_owned());
}

/// Controlla il pacchetto, lo scrive in `dir` come `<tag>.lingua.json` (file temporaneo e
/// rinomina: mai un file a metà) e lo registra.
pub fn installa(dir: &Path, bytes: &[u8]) -> Result<Letto, ErrorePacchetto> {
    installa_con(dir, bytes, CHIAVI_UFFICIALI)
}

/// Come [`installa`], con l'elenco delle chiavi ufficiali dato (per le prove).
pub fn installa_con(dir: &Path, bytes: &[u8], chiavi: &[(&str, [u8; 32])]) -> Result<Letto, ErrorePacchetto> {
    let letto = leggi_con(bytes, chiavi)?;
    let tag = registro::normalizza_tag(&letto.contenuto.lingua).ok_or_else(|| ErrorePacchetto::Tag(letto.contenuto.lingua.clone()))?;
    let io = |e: std::io::Error| ErrorePacchetto::Io(e.to_string());
    std::fs::create_dir_all(dir).map_err(io)?;
    let finale = dir.join(format!("{tag}{SUFFISSO}"));
    // Un nome temporaneo tutto suo (processo, contatore, istante): due installazioni insieme,
    // anche da due processi (il dialogo e la riga di comando), non scrivono nello stesso file.
    // Finisce in `.tmp`, che il caricamento ignora.
    /// Distingue i file temporanei dello stesso processo.
    static CONTATORE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = CONTATORE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    let tmp = dir.join(format!("{tag}{SUFFISSO}.{}-{n}-{ns}.tmp", std::process::id()));
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp).map_err(io)?;
        if let Err(e) = f.write_all(bytes) {
            drop(f);
            let _ = std::fs::remove_file(&tmp);
            return Err(io(e));
        }
    }
    if let Err(e) = std::fs::rename(&tmp, &finale) {
        let _ = std::fs::remove_file(&tmp);
        return Err(io(e));
    }
    registra_letto(&letto)?;
    segna(dir, &tag);
    Ok(letto)
}

/// Cancella il file del pacchetto `tag` (non c'è già: va bene) e lo toglie dal registro.
pub fn togli_file(dir: &Path, tag: &str) -> std::io::Result<()> {
    // Un'etichetta non valida (`../x`, un percorso assoluto) non tocca niente.
    let Some(tag) = registro::normalizza_tag(tag) else {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "etichetta di lingua non valida"));
    };
    match std::fs::remove_file(dir.join(format!("{tag}{SUFFISSO}"))) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    registro::togli(&tag);
    if let Some(m) = DA_CARTELLA.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        if let Some(s) = m.get_mut(dir) {
            s.remove(&tag);
        }
    }
    Ok(())
}

/// Un file della cartella con l'esito della lettura: (etichetta normalizzata, pacchetto) o errore.
type FileLetto = (PathBuf, Result<(String, Letto), ErrorePacchetto>);

/// Registra ogni `*.lingua.json` valido di `dir` (si ignorano `*.tmp` e gli altri file) e toglie
/// dal registro le lingue che questa cartella aveva caricato e che ora non ci sono più. Per
/// ogni file dà l'etichetta registrata o l'errore.
pub fn carica_cartella(dir: &Path) -> Vec<(PathBuf, Result<String, ErrorePacchetto>)> {
    let mut risultati = Vec::new();
    let mut presenti = BTreeSet::new();
    let mut nomi: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(it) => it.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(SUFFISSO)) && p.is_file()).collect(),
        Err(_) => Vec::new(),
    };
    nomi.sort();
    // Prima si leggono tutti; poi, per ogni etichetta, vale un solo file: quello che si chiama
    // `<tag>.lingua.json`, altrimenti il primo in ordine di nome. Gli altri sono errori: un file
    // con il nome sbagliato non ne scavalca uno installato. Se però il file giusto non c'è più
    // (togli_file) e resta solo quello dal nome sbagliato, questo si carica (scelta voluta).
    let mut letti: Vec<FileLetto> = Vec::new();
    for p in nomi {
        let r = std::fs::read(&p).map_err(|e| ErrorePacchetto::Io(e.to_string())).and_then(|b| leggi(&b)).and_then(|l| {
            let tag = registro::normalizza_tag(&l.contenuto.lingua).ok_or_else(|| ErrorePacchetto::Tag(l.contenuto.lingua.clone()))?;
            Ok((tag, l))
        });
        letti.push((p, r));
    }
    let nome_di = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut vincitore: HashMap<String, usize> = HashMap::new();
    for (i, (p, r)) in letti.iter().enumerate() {
        if let Ok((tag, _)) = r {
            let giusto = nome_di(p) == format!("{tag}{SUFFISSO}");
            match vincitore.get(tag) {
                None => {
                    vincitore.insert(tag.clone(), i);
                }
                Some(&j) if giusto && nome_di(&letti[j].0) != format!("{tag}{SUFFISSO}") => {
                    vincitore.insert(tag.clone(), i);
                }
                _ => {}
            }
        }
    }
    for (i, (p, r)) in letti.into_iter().enumerate() {
        let r = match r {
            Ok((tag, l)) if vincitore.get(&tag) == Some(&i) => registra_letto(&l).inspect(|t| {
                presenti.insert(t.clone());
            }),
            Ok((tag, _)) => Err(ErrorePacchetto::TagRipetuto(tag)),
            Err(e) => Err(e),
        };
        risultati.push((p, r));
    }
    let mut g = DA_CARTELLA.lock().unwrap_or_else(|e| e.into_inner());
    let prima = g.get_or_insert_with(HashMap::new).entry(dir.to_path_buf()).or_default();
    for tag in prima.difference(&presenti) {
        registro::togli(tag);
    }
    *prima = presenti;
    risultati
}
