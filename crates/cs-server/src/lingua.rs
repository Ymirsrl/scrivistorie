//! I comandi `scrivistorie-server lingua …`: chiavi di firma, preparazione e controllo dei
//! pacchetti di lingua, e gestione di quelli installati in `<data>/lingue`. I messaggi sono in
//! italiano, come quelli di `utenti …`.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use clap::Subcommand;
use cs_i18n::pacchetto::{self, Contenuto, LinguaToml, Provenienza};
use cs_i18n::registro::{self, Direzione};
use ed25519_dalek::SigningKey;

/// L'esito di un comando: l'errore si stampa com'è.
type Esito = Result<(), Box<dyn std::error::Error>>;

/// Id della chiave quando si firma senza `--id-chiave`.
const ID_PREDEFINITO: &str = "scrivistorie";

/// I file `.ftl` che un pacchetto può contenere.
const FILE_FTL: &[&str] = &["interfaccia.ftl", "web.ftl", "server.ftl", "schema.ftl"];

/// I sottocomandi di `lingua`.
#[derive(Subcommand)]
pub enum LinguaCmd {
    /// Crea una chiave di firma nuova (32 byte casuali, in base64) e stampa la chiave pubblica.
    ChiaveNuova {
        /// Il file della chiave (non deve esistere; permessi 0600).
        #[arg(long)]
        out: PathBuf,
    },
    /// Scrive il pacchetto base per tradurre: uno `.zip` con i testi inglesi e `lingua.toml`.
    Base {
        /// Il file `.zip` da scrivere (non deve esistere).
        #[arg(long)]
        out: PathBuf,
    },
    /// Prepara un pacchetto da una cartella con i file `.ftl`, o da uno `.zip` compilato da chi
    /// traduce, firmandolo se si dà la chiave. I valori non dati vengono da `lingua.toml`.
    Pacchetto {
        /// La cartella con interfaccia.ftl, web.ftl, server.ftl, schema.ftl (quelli che ci sono;
        /// può avere un `lingua.toml`), oppure lo `.zip` compilato.
        cartella: PathBuf,
        /// L'etichetta della lingua (per esempio `fr` o `en-GB`); vince su `lingua.toml`.
        #[arg(long)]
        lingua: Option<String>,
        /// Il nome della lingua, scritto nella lingua stessa; vince su `lingua.toml`.
        #[arg(long)]
        nome: Option<String>,
        /// La versione del pacchetto (numero intero); vince su `lingua.toml`.
        #[arg(long)]
        versione: Option<u64>,
        /// La direzione di scrittura: `ltr` (predefinita) o `rtl`.
        #[arg(long)]
        direzione: Option<String>,
        /// Il file della chiave di firma.
        #[arg(long)]
        firma: Option<PathBuf>,
        /// L'id della chiave (predefinito: scrivistorie).
        #[arg(long)]
        id_chiave: Option<String>,
        /// Il file da scrivere.
        #[arg(long)]
        out: PathBuf,
    },
    /// Controlla un pacchetto: esito, provenienza, completezza, avvisi.
    Controlla {
        /// Il file del pacchetto.
        file: PathBuf,
    },
    /// Elenca i pacchetti installati in `<data>/lingue`.
    Elenco,
    /// Installa un pacchetto da un file (`.lingua.json`, o lo `.zip` compilato dal pacchetto base,
    /// che diventa un pacchetto non firmato), o dal catalogo se si dà l'etichetta di una lingua
    /// (serve `[lingue] catalogo` nel file di configurazione).
    Installa {
        /// Il file del pacchetto, o l'etichetta della lingua nel catalogo.
        file: String,
    },
    /// Prepara il catalogo firmato dai file `*.lingua.json` di una cartella.
    Catalogo {
        /// La cartella con i pacchetti (`*.lingua.json`).
        cartella: PathBuf,
        /// L'indirizzo da cui si scaricheranno i pacchetti (il nome del file si aggiunge).
        #[arg(long)]
        base: String,
        /// Il file della chiave di firma.
        #[arg(long)]
        firma: PathBuf,
        /// L'id della chiave (predefinito: scrivistorie).
        #[arg(long)]
        id_chiave: Option<String>,
        /// Il file da scrivere.
        #[arg(long)]
        out: PathBuf,
    },
    /// Toglie un pacchetto installato.
    Togli {
        /// L'etichetta della lingua.
        tag: String,
    },
}

/// Esegue un sottocomando. `data` è la cartella dei dati, se nota (serve a elenco, installa,
/// togli); `catalogo` l'indirizzo scritto nel file di configurazione, per installa.
pub fn esegui(data: Option<&Path>, catalogo: Option<&str>, cmd: LinguaCmd) -> Esito {
    let cartella = || -> Result<PathBuf, String> {
        data.map(|d| d.join("lingue")).ok_or_else(|| "manca la cartella dei dati: --data, o `data` nel file di configurazione".to_owned())
    };
    match cmd {
        LinguaCmd::ChiaveNuova { out } => chiave_nuova(&out),
        LinguaCmd::Base { out } => base(&out),
        LinguaCmd::Pacchetto { cartella, lingua, nome, versione, direzione, firma, id_chiave, out } => {
            let dati = DatiRiga { lingua, nome, versione, direzione };
            prepara(&cartella, &dati, firma.as_deref(), id_chiave.as_deref(), &out)
        }
        LinguaCmd::Controlla { file } => controlla(&file),
        LinguaCmd::Elenco => elenco(&cartella()?),
        LinguaCmd::Installa { file } => installa(&cartella()?, catalogo, &file),
        LinguaCmd::Catalogo { cartella, base, firma, id_chiave, out } => prepara_catalogo(&cartella, &base, &firma, id_chiave.as_deref(), &out),
        LinguaCmd::Togli { tag } => togli(&cartella()?, &tag),
    }
}

/// Crea una chiave di firma, la scrive in `out` (che non deve esistere; permessi 0600) e stampa
/// quella pubblica.
fn chiave_nuova(out: &Path) -> Esito {
    let mut seme = [0u8; 32];
    getrandom::fill(&mut seme).map_err(|e| format!("il sistema operativo non dà byte casuali: {e}"))?;
    let mut opzioni = std::fs::OpenOptions::new();
    opzioni.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opzioni.mode(0o600);
    }
    let mut f = opzioni.open(out).map_err(|e| format!("non scrivo la chiave in {}: {e}", out.display()))?;
    writeln!(f, "{}", STANDARD.encode(seme))?;
    let pubblica = SigningKey::from_bytes(&seme).verifying_key();
    println!("Chiave privata scritta in {} (non va mai nel repository).", out.display());
    println!("Chiave pubblica (base64): {}", STANDARD.encode(pubblica.to_bytes()));
    println!("Per rendere ufficiali i pacchetti firmati con questa chiave, aggiungi id e chiave pubblica a CHIAVI_UFFICIALI in crates/cs-i18n/src/pacchetto.rs.");
    Ok(())
}

/// Legge una chiave privata dal file (una riga, base64 di 32 byte).
fn leggi_chiave(file: &Path) -> Result<[u8; 32], Box<dyn std::error::Error>> {
    let testo = std::fs::read_to_string(file).map_err(|e| format!("non leggo la chiave {}: {e}", file.display()))?;
    let bytes = STANDARD.decode(testo.trim()).map_err(|_| format!("la chiave {} non è base64", file.display()))?;
    <[u8; 32]>::try_from(bytes.as_slice()).map_err(|_| format!("la chiave {} non è di 32 byte", file.display()).into())
}

/// Scrive lo `.zip` base con il LEGGIMI in italiano; non sovrascrive un file che esiste.
fn base(out: &Path) -> Esito {
    let leggimi = cs_i18n::tr_in("it", "lang-base-leggimi", None);
    let bytes = pacchetto::pacchetto_base(&leggimi);
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(out).map_err(|e| format!("non scrivo {}: {e}", out.display()))?;
    f.write_all(&bytes).map_err(|e| format!("non scrivo {}: {e}", out.display()))?;
    println!("Pacchetto base scritto in {} ({} byte): da dare a chi traduce.", out.display(), bytes.len());
    Ok(())
}

/// I valori dati sulla riga di comando: vincono su quelli di `lingua.toml`.
struct DatiRiga {
    lingua: Option<String>,
    nome: Option<String>,
    versione: Option<u64>,
    direzione: Option<String>,
}

/// Il messaggio per un campo che non c'è né in `lingua.toml` né sulla riga di comando.
fn manca(campo: &str) -> String {
    format!("manca «{campo}»: scrivilo in lingua.toml o daglielo con --{campo}")
}

/// Mette sopra ai valori di `lingua.toml` quelli della riga di comando e controlla il risultato.
fn completa(t: &mut LinguaToml, riga: &DatiRiga) -> Result<(), String> {
    if let Some(l) = &riga.lingua {
        t.lingua.clone_from(l);
    }
    if let Some(n) = &riga.nome {
        t.nome.clone_from(n);
    }
    if let Some(v) = riga.versione {
        t.versione = v;
    }
    if let Some(d) = &riga.direzione {
        t.direzione = match d.as_str() {
            "ltr" => Direzione::Ltr,
            "rtl" => Direzione::Rtl,
            altro => return Err(format!("direzione «{altro}» non valida: ltr o rtl")),
        };
    }
    for (campo, valore) in [("lingua", &t.lingua), ("nome", &t.nome)] {
        if valore.trim().is_empty() {
            return Err(manca(campo));
        }
    }
    if t.versione == 0 {
        return Err("«versione» deve essere almeno 1 (scrivila in lingua.toml o dalla con --versione)".to_owned());
    }
    Ok(())
}

/// Prepara un pacchetto da una cartella di `.ftl` o da uno `.zip` compilato, lo firma se c'è la
/// chiave e lo scrive in `out`, sostituendo un file che esiste. Prima lo rilegge con gli stessi
/// controlli dell'app: uno che non passa non si scrive.
fn prepara(cartella: &Path, riga: &DatiRiga, firma: Option<&Path>, id_chiave: Option<&str>, out: &Path) -> Esito {
    if id_chiave.is_some() && firma.is_none() {
        return Err("--id-chiave senza --firma: indica il file della chiave".into());
    }
    let contenuto = if cartella.is_file() {
        let bytes = std::fs::read(cartella).map_err(|e| format!("non leggo {}: {e}", cartella.display()))?;
        if !pacchetto::e_zip(&bytes) {
            return Err(format!("{} non è una cartella né uno .zip", cartella.display()).into());
        }
        let mut errore = None;
        let c = pacchetto::da_zip_con(&bytes, |t| match completa(t, riga) {
            Ok(()) => Ok(()),
            Err(e) => {
                errore = Some(e);
                Err(pacchetto::ErrorePacchetto::LinguaToml(String::new()))
            }
        });
        match (c, errore) {
            (_, Some(e)) => return Err(format!("{}: {e}", cartella.display()).into()),
            (c, None) => {
                let mut c = c.map_err(|e| format!("{}: {e}", cartella.display()))?;
                c.riferimento = riferimento(c.riferimento);
                c
            }
        }
    } else {
        let mut file = BTreeMap::new();
        for nome_file in FILE_FTL {
            let p = cartella.join(nome_file);
            if p.is_file() {
                let testo = std::fs::read_to_string(&p).map_err(|e| format!("non leggo {}: {e}", p.display()))?;
                file.insert((*nome_file).to_owned(), senza_bom(testo));
            }
        }
        if file.is_empty() {
            return Err(format!("in {} non c'è nessun file .ftl ({})", cartella.display(), FILE_FTL.join(", ")).into());
        }
        let p_toml = cartella.join("lingua.toml");
        let mut t = if p_toml.is_file() {
            let testo = std::fs::read_to_string(&p_toml).map_err(|e| format!("non leggo {}: {e}", p_toml.display()))?;
            pacchetto::leggi_lingua_toml_parziale(testo.strip_prefix('\u{feff}').unwrap_or(&testo)).map_err(|e| format!("{}: {e}", p_toml.display()))?
        } else {
            // Senza `lingua.toml` la versione va data a mano: non c'è un predefinito silenzioso (0 = manca).
            LinguaToml { lingua: String::new(), nome: String::new(), versione: 0, direzione: Direzione::Ltr, riferimento: String::new() }
        };
        completa(&mut t, riga)?;
        // Come per lo `.zip`: l'etichetta si scrive normalizzata (se non è valida la rifiuta il controllo qui sotto).
        let lingua = registro::normalizza_tag(&t.lingua).unwrap_or(t.lingua);
        Contenuto { formato: 1, lingua, nome: t.nome, direzione: t.direzione, versione: t.versione, riferimento: riferimento(t.riferimento), file }
    };
    let contenuto = serde_json::to_string(&contenuto)?;
    let (bytes, esito) = match firma {
        Some(f) => {
            let id = id_chiave.unwrap_or(ID_PREDEFINITO);
            let privata = leggi_chiave(f)?;
            let busta = pacchetto::firma(&contenuto, id, &privata);
            let bytes = serde_json::to_vec_pretty(&busta)?;
            let pubblica = SigningKey::from_bytes(&privata).verifying_key().to_bytes();
            let esito = pacchetto::leggi_con(&bytes, &[(id, pubblica)]);
            (bytes, esito)
        }
        None => {
            let busta = pacchetto::Busta { contenuto, firma: None };
            let bytes = serde_json::to_vec_pretty(&busta)?;
            let esito = pacchetto::leggi(&bytes);
            (bytes, esito)
        }
    };
    // Un pacchetto che l'app rifiuterebbe non si scrive.
    let letto = esito.map_err(|e| format!("il pacchetto non passa i controlli, non lo scrivo: {e}"))?;
    std::fs::write(out, &bytes).map_err(|e| format!("non scrivo {}: {e}", out.display()))?;
    println!("Pacchetto {} («{}») versione {} scritto in {} ({} byte).", letto.contenuto.lingua, letto.contenuto.nome, letto.contenuto.versione, out.display(), bytes.len());
    println!("Completezza: {}%.", letto.info.completezza);
    for a in &letto.info.avvisi {
        println!("Avviso: {a}");
    }
    Ok(())
}

/// Toglie il BOM UTF-8 all'inizio di un testo (certi editor lo scrivono; Fluent lo darebbe come errore).
fn senza_bom(testo: String) -> String {
    match testo.strip_prefix('\u{feff}') {
        Some(resto) => resto.to_owned(),
        None => testo,
    }
}

/// Il riferimento del pacchetto: quello di `lingua.toml`, o la versione di questo programma.
fn riferimento(dato: String) -> String {
    if dato.trim().is_empty() { env!("CARGO_PKG_VERSION").to_owned() } else { dato }
}

/// Stampa il riepilogo di un pacchetto letto.
fn descrivi(letto: &pacchetto::Letto) {
    let c = &letto.contenuto;
    let tag = registro::normalizza_tag(&c.lingua).unwrap_or_else(|| c.lingua.clone());
    let provenienza = match &letto.provenienza {
        Provenienza::Ufficiale(id) => format!("ufficiale ({id})"),
        Provenienza::NonUfficiale => "non ufficiale".to_owned(),
    };
    println!("Lingua: {tag}");
    println!("Nome: {}", c.nome);
    println!("Versione: {}", c.versione);
    println!("Provenienza: {provenienza}");
    println!("Completezza: {}%", letto.info.completezza);
    if letto.info.avvisi.is_empty() {
        println!("Avvisi: nessuno");
    } else {
        println!("Avvisi:");
        for a in &letto.info.avvisi {
            println!("  - {a}");
        }
    }
}

/// Legge un pacchetto e ne stampa il riepilogo, senza installarlo.
fn controlla(file: &Path) -> Esito {
    let bytes = std::fs::read(file).map_err(|e| format!("non leggo {}: {e}", file.display()))?;
    let letto = pacchetto::leggi(&bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    descrivi(&letto);
    Ok(())
}

/// Stampa i pacchetti di `dir`, uno per riga, con l'errore per quelli che non si leggono.
fn elenco(dir: &Path) -> Esito {
    let risultati = pacchetto::carica_cartella(dir);
    if risultati.is_empty() {
        println!("Nessun pacchetto di lingua in {}.", dir.display());
        return Ok(());
    }
    let lingue = registro::lingue();
    for (p, r) in risultati {
        let nome_file = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match r {
            Ok(tag) => match lingue.iter().find(|l| l.tag == tag).and_then(|l| l.pacchetto.as_ref().map(|i| (l, i))) {
                Some((l, i)) => println!(
                    "{tag:<12} {:<24} versione {:<4} {:<14} {}%",
                    l.nome,
                    i.versione,
                    if i.ufficiale { "ufficiale" } else { "non ufficiale" },
                    i.completezza
                ),
                None => println!("{tag:<12} ({nome_file})"),
            },
            Err(e) => println!("{nome_file}: errore: {e}"),
        }
    }
    Ok(())
}

/// Costruisce il catalogo firmato: una voce per ogni `*.lingua.json` della cartella.
fn prepara_catalogo(cartella: &Path, base: &str, firma: &Path, id_chiave: Option<&str>, out: &Path) -> Esito {
    use sha2::{Digest, Sha256};
    let mut nomi: Vec<PathBuf> = std::fs::read_dir(cartella)
        .map_err(|e| format!("non leggo {}: {e}", cartella.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file() && p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(".lingua.json")))
        .collect();
    nomi.sort();
    if nomi.is_empty() {
        return Err(format!("in {} non c'è nessun file *.lingua.json", cartella.display()).into());
    }
    let base = if base.ends_with('/') { base.to_owned() } else { format!("{base}/") };
    let mut voci = Vec::new();
    for p in nomi {
        let bytes = std::fs::read(&p).map_err(|e| format!("non leggo {}: {e}", p.display()))?;
        let nome_file = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // I pacchetti si leggono senza chiavi: qui contano formato e contenuto, non la firma.
        let letto = pacchetto::leggi_con(&bytes, &[]).map_err(|e| format!("{}: {e}", p.display()))?;
        let c = &letto.contenuto;
        let sha: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
        voci.push(pacchetto::VoceCatalogo {
            lingua: registro::normalizza_tag(&c.lingua).unwrap_or_else(|| c.lingua.clone()),
            nome: c.nome.clone(),
            versione: c.versione,
            url: format!("{base}{nome_file}"),
            sha256: sha,
            completezza: letto.info.completezza,
        });
    }
    let n = voci.len();
    let contenuto = serde_json::to_string(&pacchetto::Catalogo { formato: 1, lingue: voci })?;
    let id = id_chiave.unwrap_or(ID_PREDEFINITO);
    let busta = pacchetto::firma(&contenuto, id, &leggi_chiave(firma)?);
    std::fs::write(out, serde_json::to_vec_pretty(&busta)?).map_err(|e| format!("non scrivo {}: {e}", out.display()))?;
    println!("Catalogo con {n} lingue firmato con la chiave «{id}» e scritto in {}.", out.display());
    Ok(())
}

/// Installa in `dir` un pacchetto da un file (anche lo `.zip` compilato); se `arg` non è un file, lo
/// cerca come etichetta nel catalogo, che dev'essere configurato.
fn installa(dir: &Path, catalogo: Option<&str>, arg: &str) -> Esito {
    let file = Path::new(arg);
    if !file.is_file() {
        let Some(url) = cs_web::lingue::catalogo::indirizzo_effettivo(catalogo) else {
            return Err(format!("catalogo non configurato: indica un file (non trovo «{arg}»), oppure imposta `[lingue] catalogo` nel file di configurazione").into());
        };
        return installa_dal_catalogo(dir, &url, arg);
    }
    let bytes = std::fs::read(file).map_err(|e| format!("non leggo {}: {e}", file.display()))?;
    // Uno `.zip` compilato dal pacchetto base diventa un pacchetto non firmato (come nel dialogo).
    let bytes = if pacchetto::e_zip(&bytes) {
        let contenuto = pacchetto::da_zip(&bytes).map_err(|e| format!("{}: {e}", file.display()))?;
        let busta = pacchetto::Busta { contenuto: serde_json::to_string(&contenuto)?, firma: None };
        serde_json::to_vec(&busta)?
    } else {
        bytes
    };
    let letto = pacchetto::installa(dir, &bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    println!("Installato in {}.", dir.display());
    descrivi(&letto);
    println!("Un server in funzione lo trova da solo, guardando la cartella.");
    Ok(())
}

/// Scarica dal catalogo (con un runtime a parte, in un altro thread: si può essere già dentro uno).
fn installa_dal_catalogo(dir: &Path, url: &str, tag: &str) -> Esito {
    let chiavi: Vec<(String, [u8; 32])> = pacchetto::CHIAVI_UFFICIALI.iter().map(|(i, k)| ((*i).to_owned(), *k)).collect();
    let (dir_t, url_t, tag_t) = (dir.to_path_buf(), url.to_owned(), tag.to_owned());
    let esito = std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
        rt.block_on(cs_web::lingue::catalogo::installa_da_catalogo(&url_t, &tag_t, &dir_t, &chiavi)).map_err(|e| e.to_string())
    })
    .join()
    .map_err(|_| "lo scaricamento è terminato in modo anomalo".to_owned())??;
    println!("Installato dal catalogo in {}.", dir.display());
    descrivi(&esito);
    println!("Un server in funzione lo trova da solo, guardando la cartella.");
    Ok(())
}

/// Toglie il pacchetto `tag` da `dir`; se non c'era non è un errore.
fn togli(dir: &Path, tag: &str) -> Esito {
    pacchetto::togli_file(dir, tag).map_err(|e| format!("non tolgo «{tag}»: {e}"))?;
    println!("Pacchetto «{tag}» tolto (se c'era).");
    Ok(())
}
