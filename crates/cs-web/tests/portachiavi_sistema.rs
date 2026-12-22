//! The secrets of the link kept in the system keyring, with a fake one (in memory): the real
//! keyring of whoever runs the tests is never touched.
#![cfg(feature = "ai")]

use std::path::Path;
use std::sync::{Arc, OnceLock};

use cs_web::collegamento::{LinkState, LINK_FILE};
use keyring_core::{mock, Entry, Error};
use serde_json::{json, Value};

const CHIAVE: &str = "cs_chiave-di-prova";
const SEME: &str = "c2VtZSBkaSBwcm92YQ==";

/// The names of the two entries of the configuration folder `dir`: link key and signing seed.
fn voci(dir: &Path) -> [Entry; 2] {
    static FINTO: OnceLock<Arc<mock::Store>> = OnceLock::new();
    FINTO.get_or_init(|| {
        let s = mock::Store::new().unwrap();
        keyring_core::set_default_store(s.clone());
        s
    });
    let nome = format!("sincronizzazione {}", dir.display());
    [Entry::new("scrivistorie", &nome).unwrap(), Entry::new("scrivistorie", &format!("{nome} firma")).unwrap()]
}

/// A configuration folder linked when the secrets went into files.
fn collegata_con_i_file() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let id = "01a299fd-cf34-7576-848b-39dd5a30a8e0";
    let link = json!({
        "server": "https://esempio.it", "utente": { "id": id, "username": "anna" }, "dispositivo": "Telefono",
        "chiave_id": id, "chiave_in": "file", "collegato": 1,
    });
    std::fs::write(dir.path().join(LINK_FILE), link.to_string()).unwrap();
    std::fs::write(dir.path().join("sincronizzazione.chiave"), CHIAVE).unwrap();
    std::fs::write(dir.path().join("firma.chiave"), SEME).unwrap();
    dir
}

/// Where the saved link says the key is.
fn chiave_in(dir: &Path) -> Value {
    serde_json::from_slice::<Value>(&std::fs::read(dir.join(LINK_FILE)).unwrap()).unwrap()["chiave_in"].clone()
}

/// The secrets go into the keyring, the files disappear and the link says so; doing it again
/// changes nothing.
#[test]
fn i_segreti_passano_dai_file_al_portachiavi() {
    let dir = collegata_con_i_file();
    let d = dir.path();
    let [chiave, seme] = voci(d);
    let stato = LinkState::new(d.into(), true).separate();
    for _ in 0..2 {
        stato.sposta_nel_portachiavi();
        assert_eq!(chiave.get_password().unwrap(), CHIAVE);
        assert_eq!(seme.get_password().unwrap(), SEME);
        assert_eq!(chiave_in(d), "portachiavi");
        assert!(!d.join("sincronizzazione.chiave").exists());
        assert!(!d.join("firma.chiave").exists());
    }
}

/// The keyring fails: nothing is lost, and the next start tries again.
#[test]
fn se_il_portachiavi_non_va_restano_i_file() {
    let dir = collegata_con_i_file();
    let d = dir.path();
    let voci = voci(d);
    for v in &voci {
        v.as_any().downcast_ref::<mock::Cred>().unwrap().set_error(Error::NoDefaultStore);
    }
    let stato = LinkState::new(d.into(), true).separate();
    stato.sposta_nel_portachiavi();
    assert_eq!(chiave_in(d), "file");
    assert_eq!(std::fs::read_to_string(d.join("sincronizzazione.chiave")).unwrap(), CHIAVE);
    assert_eq!(std::fs::read_to_string(d.join("firma.chiave")).unwrap(), SEME);

    stato.sposta_nel_portachiavi();
    assert_eq!(chiave_in(d), "portachiavi");
    assert!(!d.join("sincronizzazione.chiave").exists());
}

/// Interrupted between saving the link and deleting the file: the next start deletes it.
#[test]
fn un_file_rimasto_indietro_si_toglie() {
    let dir = collegata_con_i_file();
    let d = dir.path();
    let [chiave, _] = voci(d);
    let stato = LinkState::new(d.into(), true).separate();
    stato.sposta_nel_portachiavi();
    std::fs::write(d.join("sincronizzazione.chiave"), CHIAVE).unwrap();
    stato.sposta_nel_portachiavi();
    assert!(!d.join("sincronizzazione.chiave").exists());
    assert_eq!(chiave.get_password().unwrap(), CHIAVE);
}

/// Without a system keyring everything stays in the files.
#[test]
fn senza_portachiavi_del_sistema_non_si_tocca_niente() {
    let dir = collegata_con_i_file();
    let d = dir.path();
    let [chiave, _] = voci(d);
    LinkState::new(d.into(), false).separate().sposta_nel_portachiavi();
    assert_eq!(chiave_in(d), "file");
    assert!(d.join("sincronizzazione.chiave").exists() && d.join("firma.chiave").exists());
    assert!(matches!(chiave.get_password(), Err(Error::NoEntry)));
}
