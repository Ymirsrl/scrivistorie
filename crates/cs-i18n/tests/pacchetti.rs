//! Prove del formato dei pacchetti di lingua, della firma e dei controlli. Binario separato dai
//! test interni: ogni prova usa un'etichetta sua e ripulisce il registro alla fine.

use cs_i18n::pacchetto::{self, Busta, ErrorePacchetto, Provenienza};
use cs_i18n::registro::{lingue, togli};
use ed25519_dalek::SigningKey;
use std::collections::BTreeMap;

const SEME: [u8; 32] = [7; 32];
const ALTRO_SEME: [u8; 32] = [9; 32];

fn pubblica(seme: &[u8; 32]) -> [u8; 32] {
    SigningKey::from_bytes(seme).verifying_key().to_bytes()
}

struct Pulisci(&'static str);
impl Drop for Pulisci {
    fn drop(&mut self) {
        togli(self.0);
    }
}

fn contenuto(tag: &str, file: &[(&str, &str)]) -> String {
    let file: BTreeMap<&str, &str> = file.iter().copied().collect();
    serde_json::json!({
        "formato": 1, "lingua": tag, "nome": "Prova", "direzione": "ltr",
        "versione": 3, "riferimento": "abc", "file": file,
    })
    .to_string()
}

fn busta_non_firmata(c: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "contenuto": c })).unwrap()
}

fn busta_firmata(c: &str, id: &str, seme: &[u8; 32]) -> Vec<u8> {
    serde_json::to_vec(&pacchetto::firma(c, id, seme)).unwrap()
}

const WEB: &str = "web-ruolo-editor = può scrivere\n";

#[test]
fn pacchetto_firmato_con_chiave_nota_e_ufficiale() {
    let c = contenuto("qaa", &[("web.ftl", WEB)]);
    let b = busta_firmata(&c, "k1", &SEME);
    let l = pacchetto::leggi_con(&b, &[("k1", pubblica(&SEME))]).unwrap();
    assert_eq!(l.provenienza, Provenienza::Ufficiale("k1".into()));
    assert_eq!(l.contenuto.lingua, "qaa");
}

#[test]
fn pacchetto_senza_firma_e_non_ufficiale() {
    let c = contenuto("qab", &[("web.ftl", WEB)]);
    let l = pacchetto::leggi_con(&busta_non_firmata(&c), &[("k1", pubblica(&SEME))]).unwrap();
    assert_eq!(l.provenienza, Provenienza::NonUfficiale);
    assert!(!l.info.ufficiale);
}

#[test]
fn firma_di_chiave_sconosciuta_e_non_ufficiale() {
    let c = contenuto("qac", &[("web.ftl", WEB)]);
    let b = busta_firmata(&c, "sconosciuta", &SEME);
    let l = pacchetto::leggi_con(&b, &[("k1", pubblica(&SEME))]).unwrap();
    assert_eq!(l.provenienza, Provenienza::NonUfficiale);
    // Anche con le chiavi ufficiali incorporate (nessuna) non è ufficiale.
    assert_eq!(pacchetto::leggi(&b).unwrap().provenienza, Provenienza::NonUfficiale);
}

#[test]
fn contenuto_cambiato_dopo_la_firma_si_rifiuta() {
    let c = contenuto("qad", &[("web.ftl", WEB)]);
    let mut busta: Busta = pacchetto::firma(&c, "k1", &SEME);
    busta.contenuto = busta.contenuto.replace("Prova", "Altra");
    let b = serde_json::to_vec(&busta).unwrap();
    assert!(matches!(pacchetto::leggi_con(&b, &[("k1", pubblica(&SEME))]), Err(ErrorePacchetto::FirmaNonValida)));
    // Firmato con un'altra chiave privata, stesso id.
    let b2 = busta_firmata(&c, "k1", &ALTRO_SEME);
    assert!(matches!(pacchetto::leggi_con(&b2, &[("k1", pubblica(&SEME))]), Err(ErrorePacchetto::FirmaNonValida)));
    // Firma malformata con chiave nota.
    let mut busta = pacchetto::firma(&c, "k1", &SEME);
    busta.firma.as_mut().unwrap().ed25519 = "non-base64!!".into();
    let b3 = serde_json::to_vec(&busta).unwrap();
    assert!(matches!(pacchetto::leggi_con(&b3, &[("k1", pubblica(&SEME))]), Err(ErrorePacchetto::FirmaNonValida)));
    busta.firma.as_mut().unwrap().ed25519 = "AAAA".into();
    let b4 = serde_json::to_vec(&busta).unwrap();
    assert!(matches!(pacchetto::leggi_con(&b4, &[("k1", pubblica(&SEME))]), Err(ErrorePacchetto::FirmaNonValida)));
}

#[test]
fn rifiuti() {
    // Più di 4 MB.
    let grande = vec![b' '; pacchetto::DIMENSIONE_MASSIMA + 1];
    assert!(matches!(pacchetto::leggi(&grande), Err(ErrorePacchetto::TroppoGrande)));
    // Formato 2.
    let c = contenuto("qae", &[("web.ftl", WEB)]).replace("\"formato\":1", "\"formato\":2");
    assert!(matches!(pacchetto::leggi(&busta_non_firmata(&c)), Err(ErrorePacchetto::Formato(2))));
    // Tag con spazio.
    let c = contenuto("x y", &[("web.ftl", WEB)]);
    assert!(matches!(pacchetto::leggi(&busta_non_firmata(&c)), Err(ErrorePacchetto::Tag(_))));
    // .ftl rotto.
    let c = contenuto("qae", &[("web.ftl", "chiave-senza-valore =\n= { \n")]);
    assert!(matches!(pacchetto::leggi(&busta_non_firmata(&c)), Err(ErrorePacchetto::Fluent { .. })));
    // File non ammesso.
    let c = contenuto("qae", &[("altro.ftl", WEB)]);
    assert!(matches!(pacchetto::leggi(&busta_non_firmata(&c)), Err(ErrorePacchetto::FileSconosciuto(_))));
    // JSON illeggibile.
    assert!(matches!(pacchetto::leggi(b"{"), Err(ErrorePacchetto::Json(_))));
}

#[test]
fn completezza_rispetto_all_italiano() {
    use fluent_syntax::ast::{Entry, Resource};
    // Metà (per difetto, se sono dispari) dei messaggi italiani incorporati, copiati tali e quali (argomenti validi).
    let mut totale = 0usize;
    let mut scelti = 0usize;
    let mut file: Vec<(String, String)> = Vec::new();
    for (nome, src) in cs_i18n::SOURCES.iter().find(|(l, _)| *l == "it").unwrap().1 {
        let res = fluent_syntax::parser::parse(*src).unwrap();
        let mut body = Vec::new();
        for e in res.body {
            if matches!(e, Entry::Message(_)) {
                totale += 1;
                if totale.is_multiple_of(2) {
                    scelti += 1;
                    body.push(e);
                }
            }
        }
        file.push(((*nome).to_owned(), fluent_syntax::serializer::serialize(&Resource { body })));
    }
    assert!(totale > 20, "troppi pochi messaggi: {totale}");
    let atteso = ((scelti * 100 + totale / 2) / totale) as u8;
    assert!((49..=50).contains(&atteso), "{atteso}");
    let pezzi: Vec<(&str, &str)> = file.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
    let c = contenuto("qaf", &pezzi);
    let l = pacchetto::leggi(&busta_non_firmata(&c)).unwrap();
    assert_eq!(l.info.completezza, atteso);
    assert!(l.info.avvisi.is_empty(), "{:?}", l.info.avvisi);
    // L'italiano intero vale 100.
    let tutto: Vec<(&str, &str)> = cs_i18n::SOURCES.iter().find(|(l, _)| *l == "it").unwrap().1.to_vec();
    let c = contenuto("qaf", &tutto);
    assert_eq!(pacchetto::leggi(&busta_non_firmata(&c)).unwrap().info.completezza, 100);
}

#[test]
fn avvisi_per_html_nei_messaggi_html() {
    let id = cs_i18n::HTML_MESSAGES[0];
    let ftl = format!("{id} = ciao <img src=x> e <kbd>Ctrl</kbd>\n");
    let c = contenuto("qag", &[("web.ftl", &ftl)]);
    let l = pacchetto::leggi(&busta_non_firmata(&c)).unwrap();
    assert!(l.info.avvisi.iter().any(|a| a.contains(id) && a.contains("<img")), "{:?}", l.info.avvisi);
    // Un messaggio che non è HTML non dà avviso.
    let c = contenuto("qag", &[("web.ftl", "web-ruolo-editor = <b>x</b>\n")]);
    let l = pacchetto::leggi(&busta_non_firmata(&c)).unwrap();
    assert!(l.info.avvisi.is_empty(), "{:?}", l.info.avvisi);
}

fn ha(tag: &str) -> bool {
    lingue().iter().any(|l| l.tag == tag)
}

#[test]
fn installa_scrive_e_registra_e_togli_cancella() {
    let _p = Pulisci("qah");
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("lingue");
    let c = contenuto("qah", &[("web.ftl", WEB)]);
    let l = pacchetto::installa(&sub, &busta_non_firmata(&c)).unwrap();
    assert_eq!(l.contenuto.lingua, "qah");
    assert!(sub.join("qah.lingua.json").is_file());
    assert!(std::fs::read_dir(&sub).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".tmp")));
    assert!(ha("qah"));
    // Carico la cartella: viene registrata anche da lì, poi tolgo il file e ricarico.
    pacchetto::carica_cartella(&sub);
    pacchetto::togli_file(&sub, "qah").unwrap();
    assert!(!sub.join("qah.lingua.json").exists());
    pacchetto::carica_cartella(&sub);
    assert!(!ha("qah"));
}

#[test]
fn carica_cartella_ignora_tmp_e_segnala_i_guasti() {
    let _p1 = Pulisci("qai");
    let _p2 = Pulisci("qak");
    let dir = tempfile::tempdir().unwrap();
    let buono = contenuto("qai", &[("web.ftl", WEB)]);
    std::fs::write(dir.path().join("qai.lingua.json"), busta_non_firmata(&buono)).unwrap();
    let tmp = contenuto("qak", &[("web.ftl", WEB)]);
    std::fs::write(dir.path().join("qak.lingua.json.tmp"), busta_non_firmata(&tmp)).unwrap();
    std::fs::write(dir.path().join("rotto.lingua.json"), b"{ non json").unwrap();
    std::fs::write(dir.path().join("note.txt"), b"x").unwrap();
    let r = pacchetto::carica_cartella(dir.path());
    assert_eq!(r.len(), 2, "{r:?}");
    assert_eq!(r.iter().filter(|(_, e)| e.is_ok()).count(), 1);
    assert_eq!(r.iter().filter(|(_, e)| e.is_err()).count(), 1);
    assert!(ha("qai"));
    assert!(!ha("qak"));
}

#[test]
fn il_nome_del_file_non_decide_il_tag() {
    let _p = Pulisci("de");
    let dir = tempfile::tempdir().unwrap();
    let c = contenuto("de", &[("web.ftl", WEB)]);
    std::fs::write(dir.path().join("fr.lingua.json"), busta_non_firmata(&c)).unwrap();
    let r = pacchetto::carica_cartella(dir.path());
    assert_eq!(r[0].1.as_deref().unwrap(), "de");
    assert!(ha("de"));
    assert!(!ha("fr"));
}

#[test]
fn togli_file_rifiuta_etichette_che_escono_dalla_cartella() {
    let radice = tempfile::tempdir().unwrap();
    let dir = radice.path().join("lingue");
    std::fs::create_dir_all(&dir).unwrap();
    let fuori = radice.path().join("x.lingua.json");
    std::fs::write(&fuori, b"x").unwrap();
    let assoluto = radice.path().join("x");
    for tag in ["../x", "../../x", assoluto.to_str().unwrap(), "", "a/b"] {
        let e = pacchetto::togli_file(&dir, tag).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput, "{tag}");
    }
    assert!(fuori.exists());
    // Anche un file assoluto con il suffisso resta al suo posto.
    let e = pacchetto::togli_file(&dir, radice.path().join("x").to_str().unwrap()).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput);
    assert!(fuori.exists());
}

#[test]
fn gli_avvisi_dei_messaggi_non_sono_doppi_dopo_la_registrazione() {
    let _p = Pulisci("qao");
    let dir = tempfile::tempdir().unwrap();
    // Un messaggio con un argomento che l'italiano non ha, e uno HTML con un tag vietato.
    let id_html = cs_i18n::HTML_MESSAGES[0];
    let ftl = format!("web-ruolo-editor = può {{ $inventato }}\n{id_html} = <img src=x>\n");
    let c = contenuto("qao", &[("web.ftl", &ftl)]);
    let l = pacchetto::installa(dir.path(), &busta_non_firmata(&c)).unwrap();
    let nel_letto = |p: &str| l.info.avvisi.iter().filter(|a| a.contains(p)).count();
    assert_eq!(nel_letto("inventato"), 1);
    let info = lingue().into_iter().find(|l| l.tag == "qao").unwrap().pacchetto.unwrap();
    let nel_registro = |p: &str| info.avvisi.iter().filter(|a| a.contains(p)).count();
    assert_eq!(nel_registro("inventato"), 1, "{:?}", info.avvisi);
    assert_eq!(nel_registro("<img"), 1, "{:?}", info.avvisi);
    assert_eq!(info.avvisi.len(), l.info.avvisi.len());
}

#[test]
fn due_file_con_la_stessa_etichetta_ne_vale_uno() {
    let _p = Pulisci("qap");
    let dir = tempfile::tempdir().unwrap();
    let giusto = contenuto("qap", &[("web.ftl", WEB)]).replace("Prova", "Giusto");
    let sbagliato = contenuto("qap", &[("web.ftl", WEB)]).replace("Prova", "Sbagliato");
    // Il nome in ordine alfabetico viene dopo di quello giusto, ma vincerebbe se fosse «ultimo».
    std::fs::write(dir.path().join("qap.lingua.json"), busta_non_firmata(&giusto)).unwrap();
    std::fs::write(dir.path().join("zzz.lingua.json"), busta_non_firmata(&sbagliato)).unwrap();
    let r = pacchetto::carica_cartella(dir.path());
    assert_eq!(r.len(), 2);
    for (p, e) in &r {
        let nome = p.file_name().unwrap().to_string_lossy();
        if nome == "qap.lingua.json" {
            assert_eq!(e.as_ref().unwrap(), "qap");
        } else {
            assert!(matches!(e, Err(ErrorePacchetto::TagRipetuto(t)) if t == "qap"), "{e:?}");
        }
    }
    assert_eq!(lingue().into_iter().find(|l| l.tag == "qap").unwrap().nome, "Giusto");
    // Ricaricando, il file con il nome giusto vince ancora.
    pacchetto::carica_cartella(dir.path());
    assert_eq!(lingue().into_iter().find(|l| l.tag == "qap").unwrap().nome, "Giusto");
    // Scelta: tolto il file giusto, quello con il nome sbagliato (che è valido) si carica alla
    // ricarica, e lo si vede dal suo nome nell'elenco dei risultati.
    pacchetto::togli_file(dir.path(), "qap").unwrap();
    let r = pacchetto::carica_cartella(dir.path());
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].1.as_ref().unwrap(), "qap");
    assert_eq!(lingue().into_iter().find(|l| l.tag == "qap").unwrap().nome, "Sbagliato");
}

#[test]
fn senza_file_dal_nome_giusto_vale_il_primo_in_ordine() {
    let _p = Pulisci("qaq");
    let dir = tempfile::tempdir().unwrap();
    let a = contenuto("qaq", &[("web.ftl", WEB)]).replace("Prova", "Primo");
    let b = contenuto("qaq", &[("web.ftl", WEB)]).replace("Prova", "Secondo");
    std::fs::write(dir.path().join("a.lingua.json"), busta_non_firmata(&a)).unwrap();
    std::fs::write(dir.path().join("b.lingua.json"), busta_non_firmata(&b)).unwrap();
    let r = pacchetto::carica_cartella(dir.path());
    assert!(r[0].1.is_ok());
    assert!(matches!(r[1].1, Err(ErrorePacchetto::TagRipetuto(_))));
    assert_eq!(lingue().into_iter().find(|l| l.tag == "qaq").unwrap().nome, "Primo");
}

fn catalogo_json() -> String {
    serde_json::json!({ "formato": 1, "lingue": [{ "lingua": "fr", "nome": "Français", "versione": 1, "url": "fr.lingua.json", "sha256": "ab", "completezza": 50 }] }).to_string()
}

#[test]
fn catalogo_solo_se_firmato_da_chiave_nota() {
    let chiavi = [("scrivistorie", pubblica(&SEME))];
    let ok = busta_firmata(&catalogo_json(), "scrivistorie", &SEME);
    let c = pacchetto::leggi_catalogo(&ok, &chiavi).unwrap();
    assert_eq!(c.lingue[0].lingua, "fr");
    assert_eq!(pacchetto::leggi_catalogo(&busta_non_firmata(&catalogo_json()), &chiavi), Err(ErrorePacchetto::CatalogoNonFirmato));
    assert_eq!(pacchetto::leggi_catalogo(&busta_firmata(&catalogo_json(), "altra", &SEME), &chiavi), Err(ErrorePacchetto::CatalogoNonFirmato));
    assert_eq!(pacchetto::leggi_catalogo(&busta_firmata(&catalogo_json(), "scrivistorie", &ALTRO_SEME), &chiavi), Err(ErrorePacchetto::FirmaNonValida));
    // Senza chiavi note (la prima versione) nessun catalogo vale.
    assert_eq!(pacchetto::leggi_catalogo(&ok, &[]), Err(ErrorePacchetto::CatalogoNonFirmato));
}

/// Due installazioni dello stesso pacchetto insieme (il dialogo e la riga di comando, in due
/// processi): ognuna scrive il suo file temporaneo, così nessuna sposta al suo posto il file
/// mezzo scritto dell'altra; alla fine c'è un file valido e nessun `.tmp`.
#[test]
fn due_installazioni_insieme_lasciano_un_file_valido() {
    let _p = Pulisci("qaz");
    let dir = tempfile::tempdir().unwrap();
    // Un pacchetto grande (un commento lungo), perché la scrittura duri.
    let lungo = |c: &str| busta_non_firmata(&contenuto("qaz", &[("web.ftl", &format!("# {}\n{WEB}", c.repeat(2 << 20)))]));
    let pacchetti = [lungo("x"), lungo("y")];
    for _ in 0..20 {
        let barriera = std::sync::Barrier::new(2);
        std::thread::scope(|s| {
            let fili: Vec<_> = pacchetti
                .iter()
                .map(|b| {
                    let barriera = &barriera;
                    let dir = dir.path();
                    s.spawn(move || {
                        barriera.wait();
                        pacchetto::installa(dir, b)
                    })
                })
                .collect();
            for f in fili {
                f.join().unwrap().expect("ogni installazione riesce");
            }
        });
        let finale = std::fs::read(dir.path().join("qaz.lingua.json")).unwrap();
        assert!(pacchetti.contains(&finale), "il file installato è uno dei due pacchetti, intero");
        pacchetto::leggi(&finale).unwrap();
        assert!(std::fs::read_dir(dir.path()).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".tmp")));
    }
}

// ---- Il pacchetto base e la lettura dello .zip ----

mod zip_base {
    use super::Pulisci;
    use cs_i18n::pacchetto::{self, ErrorePacchetto};
    use std::io::{Cursor, Read, Write};
    use zip::write::SimpleFileOptions;

    fn zip_di(voci: &[(&str, &[u8])]) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (nome, dati) in voci {
            if nome.ends_with('/') {
                z.add_directory(*nome, SimpleFileOptions::default()).unwrap();
            } else {
                z.start_file(*nome, SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
                z.write_all(dati).unwrap();
            }
        }
        z.finish().unwrap().into_inner()
    }

    const TOML: &str = "lingua = \"qzb\"\nnome = \"Prova\"\nversione = 2\ndirezione = \"ltr\"\n";
    const FTL: &[u8] = b"web-ruolo-editor = can write\n";

    fn base_compilato(tag: &str) -> Vec<u8> {
        let base = pacchetto::pacchetto_base("leggimi");
        let mut a = zip::ZipArchive::new(Cursor::new(base)).unwrap();
        let mut voci: Vec<(String, Vec<u8>)> = Vec::new();
        for i in 0..a.len() {
            let mut f = a.by_index(i).unwrap();
            let mut b = Vec::new();
            f.read_to_end(&mut b).unwrap();
            let nome = f.name().to_owned();
            let b = if nome == "lingua.toml" { format!("lingua = \"{tag}\"\nnome = \"Prova\"\nversione = 1\ndirezione = \"ltr\"\n").into_bytes() } else { b };
            voci.push((nome, b));
        }
        let rif: Vec<(&str, &[u8])> = voci.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        zip_di(&rif)
    }

    #[test]
    fn il_pacchetto_base_contiene_l_inglese_e_lingua_toml() {
        let base = pacchetto::pacchetto_base("Leggimi di prova");
        let mut a = zip::ZipArchive::new(Cursor::new(base)).unwrap();
        assert_eq!(a.len(), 7);
        let mut leggi = |n: &str| {
            let mut s = String::new();
            a.by_name(n).unwrap().read_to_string(&mut s).unwrap();
            s
        };
        let en = cs_i18n::SOURCES.iter().find(|(l, _)| *l == "en").unwrap().1;
        for (nome, testo) in en {
            assert_eq!(&leggi(nome), testo, "{nome}");
        }
        assert_eq!(leggi("LEGGIMI.txt"), "Leggimi di prova");
        // README.txt: le stesse istruzioni, sempre in inglese.
        assert_eq!(leggi("README.txt"), cs_i18n::tr_in("en", "lang-base-leggimi", None));
        assert!(leggi("README.txt").contains("HOW TO TRANSLATE SCRIVISTORIE"));
        let t = leggi("lingua.toml");
        assert!(t.contains("lingua = \"\""), "{t}");
        assert!(t.contains(&format!("riferimento = \"{}\"", env!("CARGO_PKG_VERSION"))), "{t}");
        // Il base non compilato non si legge: manca la lingua, e l'errore la nomina.
        let e = pacchetto::da_zip(&pacchetto::pacchetto_base("x")).unwrap_err();
        assert!(matches!(e, ErrorePacchetto::LinguaToml(_)), "{e:?}");
        assert!(e.to_string().contains("lingua"), "{e}");
    }

    #[test]
    fn base_compilato_si_rilegge_e_si_installa() {
        let _p = Pulisci("qzb");
        let c = pacchetto::da_zip(&base_compilato("qzb")).unwrap();
        assert_eq!(c.formato, 1);
        assert_eq!(c.lingua, "qzb");
        assert_eq!(c.nome, "Prova");
        assert_eq!(c.file.len(), 4);
        let json = serde_json::to_vec(&serde_json::json!({ "contenuto": serde_json::to_string(&c).unwrap() })).unwrap();
        let l = pacchetto::leggi(&json).unwrap();
        assert_eq!(l.info.completezza, 100);
        assert!(!l.info.ufficiale);
    }

    #[test]
    fn zip_dentro_una_cartella_e_voci_di_sistema() {
        let z = zip_di(&[
            ("traduzione/", b""),
            ("traduzione/lingua.toml", TOML.as_bytes()),
            ("traduzione/web.ftl", FTL),
            ("__MACOSX/traduzione/._web.ftl", b"x"),
            ("traduzione/.DS_Store", b"x"),
        ]);
        let c = pacchetto::da_zip(&z).unwrap();
        assert_eq!(c.lingua, "qzb");
        assert_eq!(c.versione, 2);
        assert_eq!(c.file.keys().collect::<Vec<_>>(), ["web.ftl"]);
        // Con le barre rovesciate (zip fatti a mano da Windows) è lo stesso.
        let z = zip_di(&[("traduzione\\lingua.toml", TOML.as_bytes()), ("traduzione\\web.ftl", FTL)]);
        assert!(pacchetto::da_zip(&z).is_ok());
    }

    #[test]
    fn zip_rifiuti() {
        let err = |z: Vec<u8>| pacchetto::da_zip(&z).unwrap_err();
        // Troppo grande sui byte grezzi.
        assert_eq!(err(vec![b'P'; 4 * 1024 * 1024 + 1]), ErrorePacchetto::ZipTroppoGrande);
        // Compresso piccolo, decompresso oltre 4 MB.
        let grosso = vec![b'a'; 5 * 1024 * 1024];
        let z = zip_di(&[("lingua.toml", TOML.as_bytes()), ("web.ftl", &grosso)]);
        assert!(z.len() < 1024 * 1024);
        assert_eq!(err(z), ErrorePacchetto::ZipTroppoGrande);
        // 65 voci in tutto (il tetto è 64, cartelle e file di sistema compresi).
        let nomi: Vec<String> = (0..65).map(|i| format!("d{i}/")).collect();
        let voci: Vec<(&str, &[u8])> = nomi.iter().map(|n| (n.as_str(), &b""[..])).collect();
        assert_eq!(err(zip_di(&voci)), ErrorePacchetto::ZipTroppeVoci);
        // Nomi non ammessi: l'errore nomina la voce.
        for nome in ["altro.txt", "../web.ftl", "/web.ftl", "a/b/web.ftl", "C:/web.ftl", "traduzione/../web.ftl"] {
            let e = err(zip_di(&[("lingua.toml", TOML.as_bytes()), (nome, FTL)]));
            assert!(matches!(&e, ErrorePacchetto::ZipVoce(n) if n == nome), "{nome}: {e:?}");
            assert!(e.to_string().contains(nome), "{e}");
        }
        // Radice e cartella mescolate, o due cartelle diverse.
        assert!(matches!(err(zip_di(&[("lingua.toml", TOML.as_bytes()), ("t/web.ftl", FTL)])), ErrorePacchetto::ZipVoce(_)));
        assert!(matches!(err(zip_di(&[("a/lingua.toml", TOML.as_bytes()), ("b/web.ftl", FTL)])), ErrorePacchetto::ZipVoce(_)));
        // Non è uno zip.
        assert!(matches!(err(b"PK\x03\x04 rotto".to_vec()), ErrorePacchetto::Zip(_)));
        // lingua.toml: manca, nome vuoto, chiave sconosciuta, etichetta non valida.
        assert_eq!(err(zip_di(&[("web.ftl", FTL)])), ErrorePacchetto::ZipSenzaToml);
        let e = err(zip_di(&[("lingua.toml", b"lingua = \"qzb\"\nnome = \"\"\n")]));
        assert!(e.to_string().contains("nome") && e.to_string().contains("lingua.toml"), "{e}");
        let e = err(zip_di(&[("lingua.toml", b"lingua = \"qzb\"\nnome = \"P\"\nstrana = 1\n")]));
        assert!(matches!(e, ErrorePacchetto::LinguaToml(_)) && e.to_string().contains("strana"), "{e}");
        let e = err(zip_di(&[("lingua.toml", b"lingua = \"../x\"\nnome = \"P\"\n")]));
        assert!(matches!(e, ErrorePacchetto::LinguaToml(_)) && e.to_string().contains("lingua"), "{e}");
        let e = err(zip_di(&[("lingua.toml", b"lingua = \"qzb\"\nnome = \"P\"\nversione = 0\n")]));
        assert!(matches!(e, ErrorePacchetto::LinguaToml(_)) && e.to_string().contains("versione"), "{e}");
        // .ftl non UTF-8.
        let e = err(zip_di(&[("lingua.toml", TOML.as_bytes()), ("web.ftl", &[0xff, 0xfe, 0x41])]));
        assert_eq!(e, ErrorePacchetto::ZipNonUtf8("web.ftl".into()));
    }


    /// Cambia un campo (due byte) di tutte le intestazioni con quella firma: `locale` (PK\x03\x04,
    /// campo a +6 flag, +8 metodo) o `centrale` (PK\x01\x02, flag a +8, metodo a +10).
    fn tocca(z: &mut [u8], firma: &[u8; 4], offset: usize, valore: u16) -> usize {
        let mut n = 0;
        for i in 0..z.len().saturating_sub(offset + 2) {
            if &z[i..i + 4] == firma {
                z[i + offset..i + offset + 2].copy_from_slice(&valore.to_le_bytes());
                n += 1;
            }
        }
        n
    }

    #[test]
    fn zip_limite_decompresso_cumulativo() {
        // Due file da 2,5 MB: ognuno sotto il limite di 4 MB, insieme sopra.
        let meta = vec![b'a'; 2_500_000];
        let z = zip_di(&[("lingua.toml", TOML.as_bytes()), ("web.ftl", &meta), ("server.ftl", &meta)]);
        assert!(z.len() < 1024 * 1024);
        assert_eq!(pacchetto::da_zip(&z).unwrap_err(), ErrorePacchetto::ZipTroppoGrande);
        // Uno solo dei due, sotto il limite, non è un errore di dimensione.
        let z = zip_di(&[("lingua.toml", TOML.as_bytes()), ("web.ftl", &meta)]);
        assert_ne!(pacchetto::da_zip(&z).err(), Some(ErrorePacchetto::ZipTroppoGrande));
    }

    #[test]
    fn zip_metodo_non_ammesso_e_voce_cifrata() {
        let base = zip_di(&[("lingua.toml", TOML.as_bytes()), ("web.ftl", FTL)]);
        assert!(pacchetto::da_zip(&base).is_ok());
        // Metodo 12 (bzip2) o 99 (AES) nella directory centrale, anche insieme all'intestazione locale.
        for metodo in [12u16, 99] {
            for (locale, centrale) in [(false, true), (true, true)] {
                let mut z = base.clone();
                if locale {
                    assert!(tocca(&mut z, b"PK\x03\x04", 8, metodo) >= 2);
                }
                if centrale {
                    assert!(tocca(&mut z, b"PK\x01\x02", 10, metodo) >= 2);
                }
                let e = pacchetto::da_zip(&z).unwrap_err();
                // Il 99 (AES) lo ferma già la libreria zip, con un suo errore: conta che non si legga.
                let ok = if metodo == 12 { matches!(e, ErrorePacchetto::ZipMetodo(_)) } else { matches!(e, ErrorePacchetto::ZipMetodo(_) | ErrorePacchetto::Zip(_)) };
                assert!(ok, "metodo {metodo} locale {locale}: {e:?}");
            }
        }
        // Solo nell'intestazione locale: vale la directory centrale (la libreria non guarda l'altra),
        // quindi si legge come prima oppure si rifiuta, mai un contenuto diverso.
        let atteso = pacchetto::da_zip(&base).unwrap();
        for metodo in [12u16, 99] {
            let mut z = base.clone();
            tocca(&mut z, b"PK\x03\x04", 8, metodo);
            if let Ok(c) = pacchetto::da_zip(&z) {
                assert_eq!(c, atteso, "metodo {metodo} solo locale");
            }
        }
        // Voce cifrata (bit 0 dei flag), nella centrale e/o nella locale: rifiutata, niente letto.
        for (locale, centrale) in [(false, true), (true, true)] {
            let mut z = base.clone();
            if locale {
                tocca(&mut z, b"PK\x03\x04", 6, 1);
            }
            tocca(&mut z, b"PK\x01\x02", 8, 1);
            assert!(matches!(pacchetto::da_zip(&z), Err(ErrorePacchetto::Zip(_))), "cifrata locale {locale} centrale {centrale}");
        }
        // Solo la locale: vale la centrale, stesso contenuto o rifiuto.
        let mut z = base.clone();
        tocca(&mut z, b"PK\x03\x04", 6, 1);
        if let Ok(c) = pacchetto::da_zip(&z) {
            assert_eq!(c, atteso);
        }
    }

    #[test]
    fn zip_nomi_doppi_dopo_la_normalizzazione() {
        let e = pacchetto::da_zip(&zip_di(&[("t/lingua.toml", TOML.as_bytes()), ("t/web.ftl", FTL), ("t\\web.ftl", FTL)])).unwrap_err();
        assert!(matches!(&e, ErrorePacchetto::ZipVoce(n) if n == "t\\web.ftl"), "{e:?}");
        // Lo stesso nome due volte alla radice: il writer non lo permette, si cambia un byte dopo.
        let mut z = zip_di(&[("lingua.toml", TOML.as_bytes()), ("web.ftl", FTL), ("web.ftX", FTL)]);
        for i in 0..z.len() - 7 {
            if &z[i..i + 7] == b"web.ftX" {
                z[i + 6] = b'l';
            }
        }
        // La libreria zip fonde in silenzio i nomi uguali: lo si vede dal conteggio della directory centrale.
        let e = pacchetto::da_zip(&z).unwrap_err();
        assert!(matches!(&e, ErrorePacchetto::Zip(m) if !m.is_empty()), "{e:?}");
    }

    #[test]
    fn zip_toglie_il_bom_dei_file() {
        let con_bom = |t: &str| [b"\xEF\xBB\xBF".as_slice(), t.as_bytes()].concat();
        let z = zip_di(&[("lingua.toml", &con_bom(TOML)), ("web.ftl", &con_bom("web-ruolo-editor = can write\n"))]);
        let c = pacchetto::da_zip(&z).unwrap();
        assert_eq!(c.lingua, "qzb");
        assert_eq!(c.file["web.ftl"], "web-ruolo-editor = can write\n");
    }

    #[test]
    fn zip_voci_di_sistema_non_contano_nel_limite_dei_file() {
        let nomi: Vec<String> = (0..10).map(|i| format!("__MACOSX/._f{i}")).collect();
        let mut voci: Vec<(&str, &[u8])> = vec![("lingua.toml", TOML.as_bytes()), ("web.ftl", FTL), ("server.ftl", FTL), ("schema.ftl", FTL), ("interfaccia.ftl", FTL), ("LEGGIMI.txt", b"x")];
        voci.extend(nomi.iter().map(|n| (n.as_str(), &b"x"[..])));
        assert_eq!(voci.len(), 16);
        let mut piu = voci.clone();
        piu.push((".DS_Store", b"x"));
        piu.push(("cartella/", b""));
        assert!(pacchetto::da_zip(&zip_di(&piu)).is_ok());
        // 6 file e 10 voci di sistema: accettato.
        assert!(pacchetto::da_zip(&zip_di(&voci)).is_ok());
        // Più di 64 voci in tutto: rifiutato, anche se ignorabili.
        let tante: Vec<String> = (0..65).map(|i| format!("__MACOSX/._g{i}")).collect();
        let voci: Vec<(&str, &[u8])> = tante.iter().map(|n| (n.as_str(), &b"x"[..])).collect();
        assert_eq!(pacchetto::da_zip(&zip_di(&voci)).unwrap_err(), ErrorePacchetto::ZipTroppeVoci);
    }

    #[test]
    fn riconosce_zip_dai_primi_byte() {
        assert!(pacchetto::e_zip(&pacchetto::pacchetto_base("x")));
        assert!(!pacchetto::e_zip(b"{\"contenuto\":\"\"}"));
        assert!(!pacchetto::e_zip(b""));
        assert!(!pacchetto::e_zip(b"PK"));
    }
}

mod leggimi_e_tag {
    use cs_i18n::pacchetto;
    use std::io::{Cursor, Write};

    #[test]
    fn il_leggimi_ha_le_graffe_letterali() {
        for lingua in ["it", "en"] {
            let t = cs_i18n::tr_in(lingua, "lang-base-leggimi", None);
            assert!(t.contains("{ $nome }"), "{lingua}: {t}");
            // Le chiavi delle varianti escono letterali, parentesi quadre e asterisco compresi.
            assert!(t.contains("[one]") && t.contains("*[other]") && t.contains("[0]"), "{lingua}: {t}");
        }
    }

    #[test]
    fn da_zip_normalizza_l_etichetta() {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        z.start_file("lingua.toml", zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b"lingua = \"pt_br\"\nnome = \"P\"\n").unwrap();
        let c = pacchetto::da_zip(&z.finish().unwrap().into_inner()).unwrap();
        assert_eq!(c.lingua, "pt-BR");
    }
}
