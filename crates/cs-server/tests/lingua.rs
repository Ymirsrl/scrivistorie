//! Prove dei comandi `scrivistorie-server lingua …`: lanciano il binario vero.

use std::path::Path;
use std::process::{Command, Output};

fn lancia(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_scrivistorie-server")).args(args).env_remove("SCRIVISTORIE_DATA").env_remove("SCRIVISTORIE_CONFIG").output().unwrap()
}

fn testo(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

fn ftl_en() -> String {
    format!("{}/../../locales/en", env!("CARGO_MANIFEST_DIR"))
}

/// Crea una chiave e un pacchetto `en-GB` firmato; dà il percorso del pacchetto.
fn pacchetto_firmato(dir: &Path) -> std::path::PathBuf {
    let chiave = dir.join("chiave.txt");
    let o = lancia(&["lingua", "chiave-nuova", "--out", s(&chiave)]);
    assert!(o.status.success(), "{}", testo(&o));
    let pacc = dir.join("en-GB.json");
    let o = lancia(&["lingua", "pacchetto", &ftl_en(), "--lingua", "en-GB", "--nome", "English (UK)", "--versione", "1", "--firma", s(&chiave), "--out", s(&pacc)]);
    assert!(o.status.success(), "{}", testo(&o));
    pacc
}

#[test]
fn chiave_pacchetto_controlla() {
    let t = tempfile::tempdir().unwrap();
    let pacc = pacchetto_firmato(t.path());
    let o = lancia(&["lingua", "controlla", s(&pacc)]);
    let out = testo(&o);
    assert!(o.status.success(), "{out}");
    assert!(out.contains("en-GB"), "{out}");
    assert!(out.contains("non ufficiale"), "{out}");
}

#[test]
fn controlla_rifiuta_un_file_rotto() {
    let t = tempfile::tempdir().unwrap();
    let f = t.path().join("x.json");
    std::fs::write(&f, "non è json").unwrap();
    let o = lancia(&["lingua", "controlla", s(&f)]);
    assert!(!o.status.success());
}

#[test]
fn installa_elenco_togli() {
    let t = tempfile::tempdir().unwrap();
    let pacc = pacchetto_firmato(t.path());
    let dati = t.path().join("dati");
    let d = s(&dati);
    let o = lancia(&["--data", d, "lingua", "installa", s(&pacc)]);
    assert!(o.status.success(), "{}", testo(&o));
    assert!(dati.join("lingue/en-GB.lingua.json").is_file());
    let o = lancia(&["--data", d, "lingua", "elenco"]);
    assert!(testo(&o).contains("en-GB"), "{}", testo(&o));
    let o = lancia(&["--data", d, "lingua", "togli", "en-GB"]);
    assert!(o.status.success(), "{}", testo(&o));
    assert!(!dati.join("lingue/en-GB.lingua.json").exists());
    let o = lancia(&["--data", d, "lingua", "elenco"]);
    assert!(!testo(&o).contains("en-GB"), "{}", testo(&o));
    // Un tag non valido non tocca niente e dà errore.
    let o = lancia(&["--data", d, "lingua", "togli", "../x"]);
    assert!(!o.status.success());
}

#[test]
fn installa_senza_file_dice_catalogo_non_configurato() {
    let t = tempfile::tempdir().unwrap();
    let o = lancia(&["--data", s(t.path()), "lingua", "installa", "fr"]);
    assert!(!o.status.success());
    assert!(testo(&o).contains("catalogo non configurato"), "{}", testo(&o));
}

#[test]
fn chiave_nuova_non_sovrascrive() {
    let t = tempfile::tempdir().unwrap();
    let k = t.path().join("k.txt");
    let o = lancia(&["lingua", "chiave-nuova", "--out", s(&k)]);
    assert!(o.status.success(), "{}", testo(&o));
    let prima = std::fs::read_to_string(&k).unwrap();
    let o = lancia(&["lingua", "chiave-nuova", "--out", s(&k)]);
    assert!(!o.status.success());
    assert_eq!(std::fs::read_to_string(&k).unwrap(), prima);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&k).unwrap().permissions().mode() & 0o777, 0o600);
    }
}

#[test]
fn catalogo_firmato_dalla_cartella_dei_pacchetti() {
    use base64::Engine;
    let t = tempfile::tempdir().unwrap();
    let pacc = pacchetto_firmato(t.path());
    let cartella = t.path().join("pacchetti");
    std::fs::create_dir(&cartella).unwrap();
    std::fs::copy(&pacc, cartella.join("en-GB.lingua.json")).unwrap();
    let chiave = t.path().join("chiave.txt");
    let out = t.path().join("catalogo.json");
    let o = lancia(&["lingua", "catalogo", s(&cartella), "--base", "https://esempio.it/lingue", "--firma", s(&chiave), "--id-chiave", "mia", "--out", s(&out)]);
    assert!(o.status.success(), "{}", testo(&o));
    let seme: [u8; 32] = base64::engine::general_purpose::STANDARD.decode(std::fs::read_to_string(&chiave).unwrap().trim()).unwrap().try_into().unwrap();
    let pubblica = ed25519_dalek::SigningKey::from_bytes(&seme).verifying_key().to_bytes();
    let c = cs_i18n::pacchetto::leggi_catalogo(&std::fs::read(&out).unwrap(), &[("mia", pubblica)]).unwrap();
    assert_eq!(c.lingue.len(), 1);
    let v = &c.lingue[0];
    assert_eq!((v.lingua.as_str(), v.nome.as_str(), v.versione), ("en-GB", "English (UK)", 1));
    assert_eq!(v.url, "https://esempio.it/lingue/en-GB.lingua.json");
    use sha2::{Digest, Sha256};
    let sha: String = Sha256::digest(std::fs::read(&pacc).unwrap()).iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(v.sha256, sha);
}

#[test]
fn installa_un_tag_senza_catalogo_dice_non_configurato() {
    let t = tempfile::tempdir().unwrap();
    let o = lancia(&["--data", s(t.path()), "lingua", "installa", "fr"]);
    assert!(!o.status.success());
    assert!(testo(&o).contains("catalogo non configurato"), "{}", testo(&o));
}

#[test]
fn installa_dal_catalogo_configurato_rifiuta_un_catalogo_senza_chiavi_note() {
    use std::io::{Read, Write};
    let t = tempfile::tempdir().unwrap();
    let ascolto = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let porta = ascolto.local_addr().unwrap().port();
    let corpo = serde_json::json!({ "contenuto": "{\"formato\":1,\"lingue\":[]}" }).to_string();
    std::thread::spawn(move || {
        if let Ok((mut c, _)) = ascolto.accept() {
            let mut buf = [0u8; 2048];
            let _ = c.read(&mut buf);
            let _ = write!(c, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{corpo}", corpo.len());
        }
    });
    let conf = t.path().join("server.toml");
    std::fs::write(&conf, format!("[lingue]\ncatalogo = \"http://127.0.0.1:{porta}/catalogo.json\"\n")).unwrap();
    let o = lancia(&["--config", s(&conf), "--data", s(t.path()), "lingua", "installa", "fr"]);
    assert!(!o.status.success());
    assert!(testo(&o).contains("firmato"), "{}", testo(&o));
}

// ---- Dallo .zip compilato e il pacchetto base ----

/// Uno `.zip` con `lingua.toml` e un `web.ftl` (come lo rimette insieme chi traduce).
fn zip_compilato(dir: &Path, toml: &str) -> std::path::PathBuf {
    use std::io::Write;
    let f = dir.join("traduzione.zip");
    let mut z = zip::ZipWriter::new(std::fs::File::create(&f).unwrap());
    let opz = zip::write::SimpleFileOptions::default();
    z.start_file("lingua.toml", opz).unwrap();
    z.write_all(toml.as_bytes()).unwrap();
    z.start_file("web.ftl", opz).unwrap();
    z.write_all(b"web-ruolo-editor = can write\n").unwrap();
    z.finish().unwrap();
    f
}

#[test]
fn pacchetto_da_zip_compilato() {
    let t = tempfile::tempdir().unwrap();
    let z = zip_compilato(t.path(), "lingua = \"QZB\"\nnome = \"Prova\"\nversione = 4\ndirezione = \"rtl\"\n");
    let out = t.path().join("p.json");
    let o = lancia(&["lingua", "pacchetto", s(&z), "--out", s(&out)]);
    assert!(o.status.success(), "{}", testo(&o));
    let o = lancia(&["lingua", "controlla", s(&out)]);
    let r = testo(&o);
    assert!(o.status.success(), "{r}");
    assert!(r.contains("Lingua: qzb") && r.contains("Nome: Prova") && r.contains("Versione: 4"), "{r}");
    let busta: serde_json::Value = serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
    let c: serde_json::Value = serde_json::from_str(busta["contenuto"].as_str().unwrap()).unwrap();
    assert_eq!(c["direzione"], "rtl");
    assert_eq!(c["lingua"], "qzb");
}

#[test]
fn pacchetto_da_zip_la_riga_di_comando_vince() {
    let t = tempfile::tempdir().unwrap();
    // Il toml ha i campi vuoti: la riga di comando li dà, e non è un errore.
    let z = zip_compilato(t.path(), "lingua = \"\"\nnome = \"\"\nversione = 1\ndirezione = \"ltr\"\n");
    let out = t.path().join("p.json");
    let o = lancia(&["lingua", "pacchetto", s(&z), "--lingua", "qzc", "--nome", "Dalla riga", "--versione", "7", "--direzione", "rtl", "--out", s(&out)]);
    assert!(o.status.success(), "{}", testo(&o));
    let busta: serde_json::Value = serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
    let c: serde_json::Value = serde_json::from_str(busta["contenuto"].as_str().unwrap()).unwrap();
    assert_eq!((c["lingua"].as_str(), c["nome"].as_str(), c["versione"].as_u64(), c["direzione"].as_str()), (Some("qzc"), Some("Dalla riga"), Some(7), Some("rtl")));
    // Un valore dato vince anche su uno compilato.
    let z = zip_compilato(t.path(), "lingua = \"qzb\"\nnome = \"Nel toml\"\nversione = 2\n");
    let out2 = t.path().join("p2.json");
    let o = lancia(&["lingua", "pacchetto", s(&z), "--nome", "Dalla riga", "--out", s(&out2)]);
    assert!(o.status.success(), "{}", testo(&o));
    let busta: serde_json::Value = serde_json::from_slice(&std::fs::read(&out2).unwrap()).unwrap();
    let c: serde_json::Value = serde_json::from_str(busta["contenuto"].as_str().unwrap()).unwrap();
    assert_eq!((c["lingua"].as_str(), c["nome"].as_str(), c["versione"].as_u64()), (Some("qzb"), Some("Dalla riga"), Some(2)));
}

#[test]
fn pacchetto_senza_nome_da_nessuna_parte() {
    let t = tempfile::tempdir().unwrap();
    let z = zip_compilato(t.path(), "lingua = \"qzb\"\nnome = \"\"\n");
    let out = t.path().join("p.json");
    let o = lancia(&["lingua", "pacchetto", s(&z), "--out", s(&out)]);
    let r = testo(&o);
    assert!(!o.status.success(), "{r}");
    assert!(r.contains("nome") && r.contains("--nome"), "{r}");
    assert!(!out.exists());
    // Una cartella senza lingua.toml e senza opzioni: l'errore nomina la prima che manca.
    let cart = t.path().join("c");
    std::fs::create_dir(&cart).unwrap();
    std::fs::write(cart.join("web.ftl"), "web-ruolo-editor = can write\n").unwrap();
    let o = lancia(&["lingua", "pacchetto", s(&cart), "--out", s(&out)]);
    let r = testo(&o);
    assert!(!o.status.success() && r.contains("--lingua"), "{r}");
    // Una cartella con lingua.toml compilato non ha bisogno delle opzioni.
    std::fs::write(cart.join("lingua.toml"), "lingua = \"qzb\"\nnome = \"Dalla cartella\"\nversione = 3\n").unwrap();
    let o = lancia(&["lingua", "pacchetto", s(&cart), "--out", s(&out)]);
    assert!(o.status.success(), "{}", testo(&o));
    assert!(testo(&lancia(&["lingua", "controlla", s(&out)])).contains("Versione: 3"));
}

#[test]
fn base_scrive_lo_zip() {
    let t = tempfile::tempdir().unwrap();
    let f = t.path().join("base.zip");
    let o = lancia(&["lingua", "base", "--out", s(&f)]);
    assert!(o.status.success(), "{}", testo(&o));
    let bytes = std::fs::read(&f).unwrap();
    assert!(cs_i18n::pacchetto::e_zip(&bytes));
    let mut a = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut leggimi = String::new();
    std::io::Read::read_to_string(&mut a.by_name("LEGGIMI.txt").unwrap(), &mut leggimi).unwrap();
    assert!(leggimi.contains("COME TRADURRE"), "{leggimi}");
    assert!(leggimi.contains("{ $"), "{leggimi}");
    // Un file che esiste non si tocca.
    std::fs::write(&f, "mio").unwrap();
    let o = lancia(&["lingua", "base", "--out", s(&f)]);
    assert!(!o.status.success(), "{}", testo(&o));
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "mio");
}

/// Il contenuto del pacchetto scritto da `lingua pacchetto`.
fn contenuto_di(out: &Path) -> serde_json::Value {
    let busta: serde_json::Value = serde_json::from_slice(&std::fs::read(out).unwrap()).unwrap();
    serde_json::from_str(busta["contenuto"].as_str().unwrap()).unwrap()
}

#[test]
fn pacchetto_da_zip_senza_riferimento_prende_la_versione_del_programma() {
    let t = tempfile::tempdir().unwrap();
    let z = zip_compilato(t.path(), "lingua = \"qzb\"\nnome = \"Prova\"\n");
    let out = t.path().join("p.json");
    let o = lancia(&["lingua", "pacchetto", s(&z), "--out", s(&out)]);
    assert!(o.status.success(), "{}", testo(&o));
    assert_eq!(contenuto_di(&out)["riferimento"], env!("CARGO_PKG_VERSION"));
}

#[test]
fn pacchetto_da_cartella_normalizza_l_etichetta() {
    let t = tempfile::tempdir().unwrap();
    let cart = t.path().join("c");
    std::fs::create_dir(&cart).unwrap();
    std::fs::write(cart.join("web.ftl"), "web-ruolo-editor = can write\n").unwrap();
    let out = t.path().join("p.json");
    // Dalla riga di comando.
    let o = lancia(&["lingua", "pacchetto", s(&cart), "--lingua", "pt_br", "--nome", "P", "--versione", "1", "--out", s(&out)]);
    assert!(o.status.success(), "{}", testo(&o));
    assert_eq!(contenuto_di(&out)["lingua"], "pt-BR");
    // Da lingua.toml.
    std::fs::write(cart.join("lingua.toml"), "lingua = \"QZB\"\nnome = \"P\"\nversione = 1\n").unwrap();
    let out2 = t.path().join("p2.json");
    let o = lancia(&["lingua", "pacchetto", s(&cart), "--out", s(&out2)]);
    assert!(o.status.success(), "{}", testo(&o));
    assert_eq!(contenuto_di(&out2)["lingua"], "qzb");
}

#[test]
fn pacchetto_da_cartella_toglie_il_bom() {
    let t = tempfile::tempdir().unwrap();
    let cart = t.path().join("c");
    std::fs::create_dir(&cart).unwrap();
    std::fs::write(cart.join("web.ftl"), "\u{feff}web-ruolo-editor = can write\n").unwrap();
    std::fs::write(cart.join("lingua.toml"), "\u{feff}lingua = \"qzb\"\nnome = \"P\"\nversione = 1\n").unwrap();
    let out = t.path().join("p.json");
    let o = lancia(&["lingua", "pacchetto", s(&cart), "--out", s(&out)]);
    assert!(o.status.success(), "{}", testo(&o));
    assert_eq!(contenuto_di(&out)["file"]["web.ftl"], "web-ruolo-editor = can write\n");
}

/// `lingua installa` accetta direttamente lo `.zip` compilato (come «Installa da file…»):
/// diventa un pacchetto non firmato, con il tag normalizzato; uno `.zip` sbagliato non installa niente.
#[test]
fn installa_uno_zip_compilato() {
    let t = tempfile::tempdir().unwrap();
    let z = zip_compilato(t.path(), "lingua = \"QZB\"\nnome = \"Prova\"\nversione = 3\n");
    let dati = t.path().join("dati");
    let o = lancia(&["--data", s(&dati), "lingua", "installa", s(&z)]);
    assert!(o.status.success(), "{}", testo(&o));
    let f = dati.join("lingue/qzb.lingua.json");
    assert!(f.is_file(), "{}", testo(&o));
    let busta: serde_json::Value = serde_json::from_slice(&std::fs::read(&f).unwrap()).unwrap();
    assert!(busta["firma"].is_null(), "{busta}");
    let o = lancia(&["--data", s(&dati), "lingua", "elenco"]);
    assert!(testo(&o).contains("qzb"), "{}", testo(&o));

    // Senza nome: errore che lo dice, niente installato.
    let t2 = tempfile::tempdir().unwrap();
    let z = zip_compilato(t2.path(), "lingua = \"qzc\"\nnome = \"\"\n");
    let dati = t2.path().join("dati");
    let o = lancia(&["--data", s(&dati), "lingua", "installa", s(&z)]);
    assert!(!o.status.success());
    assert!(testo(&o).contains("nome"), "{}", testo(&o));
    assert!(!dati.join("lingue/qzc.lingua.json").exists());
}
