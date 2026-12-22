use base64::Engine as _;
use serde_json::json;
use uuid::Uuid;

use crate::{Limiti, Ruolo, SyncError, SyncStore};

/// Base64 of `n` bytes, each of value 7.
///
/// Deterministic filler bytes (all 7) so the encoded length depends only on `n`.
fn b64(n: usize) -> String {
    base64::engine::general_purpose::STANDARD.encode(vec![7u8; n])
}

/// An envelope value (nonce + ciphertext), like the app encrypts.
///
/// A JSON object with a 24-byte `n` (nonce) and a 40-byte `c` (ciphertext), the shape the
/// validation expects on every encrypted field.
fn busta() -> serde_json::Value {
    json!({ "n": b64(24), "c": b64(40) })
}

/// A serialized encrypted object JSON with `blocchi` body blocks.
///
/// Each body block is an envelope with its own id, nonce and ciphertext; the meta fields
/// and the cifrato header are filled so the object passes the envelope-only validation.
fn oggetto(spazio: Uuid, id: Uuid, blocchi: usize) -> Vec<u8> {
    let body: Vec<_> = (0..blocchi).map(|_| json!({ "id": Uuid::now_v7(), "n": b64(24), "c": b64(30) })).collect();
    serde_json::to_vec(&json!({
        "cifrato": { "spazio": spazio, "generazione": 0 },
        "format": 2,
        "id": id,
        "meta": { "campi": busta(), "relazioni": busta(), "figli": busta() },
        "body": body,
    }))
    .unwrap()
}

/// A serialized encrypted `space.json` for the given space.
///
/// Carries a `cifratura` section with a keychain slot, a password slot (argon2id) and an
/// encrypted name, as the app writes for an encrypted space.
fn space_json(spazio: Uuid) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "format": 2, "id": spazio, "name": "", "owner": Uuid::nil(),
        "cifratura": {
            "formato": 1, "alg": "xchacha20poly1305",
            "slot": [
                { "tipo": "portachiavi", "portachiavi": Uuid::now_v7(), "busta": busta() },
                { "tipo": "password", "kdf": { "alg": "argon2id", "memoria_kib": 65536, "passaggi": 3, "thread": 1, "sale": b64(16) }, "busta": busta() },
            ],
            "nome": busta(),
        }
    }))
    .unwrap()
}

/// A serialized encrypted image file for the given space.
///
/// A `SCN1` header with the envelope head length and the head itself, a `SCM1` section with
/// the space id and a `SCB1` body of 124 filler bytes, the file format written for media.
fn immagine(spazio: Uuid) -> Vec<u8> {
    let head = serde_json::to_vec(&busta()).unwrap();
    let mut v = b"SCN1".to_vec();
    v.extend_from_slice(&(head.len() as u32).to_be_bytes());
    v.extend_from_slice(&head);
    v.extend_from_slice(b"SCM1");
    v.extend_from_slice(spazio.as_bytes());
    v.extend_from_slice(b"SCB1");
    v.extend_from_slice(&[9u8; 24 + 100]);
    v
}

/// A temporary directory with a default-limit sync store.
///
/// Opens a [`SyncStore`] with [`Limiti::default`] in a fresh temp dir and returns both (so
/// the dir outlives the store for the whole test).
fn store() -> (tempfile::TempDir, SyncStore) {
    let dir = tempfile::tempdir().unwrap();
    let s = SyncStore::open(&dir.path().join("sync"), Limiti::default()).unwrap();
    (dir, s)
}

/// The object file key for `id`.
fn chiave(id: Uuid) -> String {
    format!("objects/{id}.json")
}

/// Only encrypted envelopes are accepted: plain objects, extra fields, fake envelopes and
/// bad file names are refused; the correct shapes pass.
#[test]
fn solo_buste() {
    let (_d, s) = store();
    let (anna, sp) = (Uuid::now_v7(), Uuid::now_v7());
    s.crea_spazio(anna, sp).unwrap();
    let id = Uuid::now_v7();
    let rifiuto = |dati: &[u8], k: &str| match s.scrivi(anna, sp, k, 0, Some(dati)) {
        Err(SyncError::Rifiutato(m)) => m,
        r => panic!("{k}: accettato? {r:?}"),
    };
    // Un oggetto in chiaro, come lo scrive cs-store per uno spazio normale.
    let chiaro = serde_json::to_vec(&json!({ "format": 2, "id": id, "type": "capitolo", "fields": { "titolo": "Uno" } })).unwrap();
    println!("{}", rifiuto(&chiaro, &chiave(id)));
    // Un campo in più accanto alle buste (un titolo «dimenticato»).
    let mut v: serde_json::Value = serde_json::from_slice(&oggetto(sp, id, 1)).unwrap();
    v["meta"]["titolo"] = json!("Uno");
    assert!(rifiuto(&serde_json::to_vec(&v).unwrap(), &chiave(id)).contains("titolo"));
    // Un blocco con il testo.
    let mut v: serde_json::Value = serde_json::from_slice(&oggetto(sp, id, 1)).unwrap();
    v["body"][0]["text"] = json!("C'era una volta");
    rifiuto(&serde_json::to_vec(&v).unwrap(), &chiave(id));
    // Busta finta (testo in «c» non base64).
    let mut v: serde_json::Value = serde_json::from_slice(&oggetto(sp, id, 1)).unwrap();
    v["meta"]["campi"]["c"] = json!("C'era una volta");
    rifiuto(&serde_json::to_vec(&v).unwrap(), &chiave(id));
    // Cifrato per un altro spazio, o con un altro id.
    rifiuto(&oggetto(Uuid::now_v7(), id, 1), &chiave(id));
    rifiuto(&oggetto(sp, Uuid::now_v7(), 1), &chiave(id));
    // Nomi di file.
    for k in ["objects/../x.json", "objects/ABC.json", "space.json.bak", "media/../space.json", "media/.x", "media/0a1b2c.png", "history/x"] {
        rifiuto(b"{}", k);
    }
    let maiuscolo = format!("objects/{}.json", id.to_string().to_uppercase());
    rifiuto(&oggetto(sp, id, 1), &maiuscolo);
    // space.json con il nome in chiaro, o con i membri.
    let mut v: serde_json::Value = serde_json::from_slice(&space_json(sp)).unwrap();
    v["name"] = json!("Romanzo");
    rifiuto(&serde_json::to_vec(&v).unwrap(), "space.json");
    let mut v: serde_json::Value = serde_json::from_slice(&space_json(sp)).unwrap();
    v["members"] = json!([]);
    rifiuto(&serde_json::to_vec(&v).unwrap(), "space.json");
    // Immagine in chiaro.
    rifiuto(b"\x89PNG\r\n\x1a\n0000000000000000000000000000000000000000000000000000000000", "media/abababababababababababababababababababababababababababababababab");

    // Una revisione della cronologia: solo la busta, con gli id del nome del file.
    let rev = Uuid::now_v7();
    let storia = format!("history/{id}/{rev}.json");
    let rv = |sp: Uuid, o: Uuid, r: Uuid| serde_json::to_vec(&json!({ "spazio": sp, "oggetto": o, "rev": r, "busta": busta() })).unwrap();
    rifiuto(&rv(sp, Uuid::now_v7(), rev), &storia);
    let mut v: serde_json::Value = serde_json::from_slice(&rv(sp, id, rev)).unwrap();
    v["nome"] = json!("Prima stesura");
    assert!(rifiuto(&serde_json::to_vec(&v).unwrap(), &storia).contains("nome"));
    rifiuto(&rv(sp, id, rev), &format!("history/{id}/{}.json", rev.to_string().to_uppercase()));
    s.scrivi(anna, sp, &storia, 0, Some(&rv(sp, id, rev))).unwrap();

    // Le forme giuste passano.
    s.scrivi(anna, sp, &chiave(id), 0, Some(&oggetto(sp, id, 3))).unwrap();
    s.scrivi(anna, sp, "space.json", 0, Some(&space_json(sp))).unwrap();
    s.scrivi(anna, sp, "media/abababababababababababababababababababababababababababababababab", 0, Some(&immagine(sp))).unwrap();
}

/// Versions, cursors, conflicts and tombstones: writes on a stale base conflict, deletions
/// leave tombstones that later expire, and paging works with `max`/`altre`.
#[test]
fn versioni_cursore_conflitti_tombstone() {
    let (dir, s) = store();
    let (anna, sp) = (Uuid::now_v7(), Uuid::now_v7());
    s.crea_spazio(anna, sp).unwrap();
    let (a, b) = (Uuid::now_v7(), Uuid::now_v7());
    let w1 = s.scrivi(anna, sp, &chiave(a), 0, Some(&oggetto(sp, a, 1))).unwrap();
    let w2 = s.scrivi(anna, sp, &chiave(b), 0, Some(&oggetto(sp, b, 1))).unwrap();
    assert!(w2.rev > w1.rev);
    // Da zero: tutte e due; il cursore è l'ultimo seq.
    let m = s.modifiche(anna, sp, 0, 100).unwrap();
    assert_eq!(m.voci.iter().map(|v| v.chiave.clone()).collect::<Vec<_>>(), [chiave(a), chiave(b)]);
    let cursor = m.seq;
    assert!(s.modifiche(anna, sp, cursor, 100).unwrap().voci.is_empty());

    // Scrittura su una base vecchia: conflitto con la versione attuale.
    let w3 = s.scrivi(anna, sp, &chiave(a), w1.rev, Some(&oggetto(sp, a, 2))).unwrap();
    match s.scrivi(anna, sp, &chiave(a), w1.rev, Some(&oggetto(sp, a, 3))) {
        Err(SyncError::Conflitto(r)) => assert_eq!(r, w3.rev),
        r => panic!("{r:?}"),
    }
    // Creare ciò che c'è già: conflitto.
    assert!(matches!(s.scrivi(anna, sp, &chiave(a), 0, Some(&oggetto(sp, a, 1))), Err(SyncError::Conflitto(_))));
    // Stesso contenuto: nessuna versione nuova.
    let same = s.leggi(anna, sp, &chiave(a)).unwrap();
    assert_eq!(s.scrivi(anna, sp, &chiave(a), w3.rev, Some(&same.dati)).unwrap().rev, w3.rev);

    // Dopo il cursore: solo «a», una volta sola.
    let m = s.modifiche(anna, sp, cursor, 100).unwrap();
    assert_eq!((m.voci.len(), m.voci[0].rev), (1, w3.rev));

    // Eliminazione: tombstone; il contenuto che nessuno usa più se ne va.
    let blobs = || walk(&dir.path().join("sync").join("blob")).len();
    let before = blobs();
    let del = s.scrivi(anna, sp, &chiave(b), w2.rev, None).unwrap();
    assert_eq!(blobs(), before - 1);
    let m = s.modifiche(anna, sp, w3.rev, 100).unwrap();
    assert_eq!((m.voci.len(), m.voci[0].eliminato, m.voci[0].rev), (1, true, del.rev));
    assert!(matches!(s.leggi(anna, sp, &chiave(b)), Err(SyncError::NonTrovato(_))));
    // Ricrearlo: base = la tombstone.
    assert!(matches!(s.scrivi(anna, sp, &chiave(b), 0, Some(&oggetto(sp, b, 1))), Err(SyncError::Conflitto(r)) if r == del.rev));
    let back = s.scrivi(anna, sp, &chiave(b), del.rev, Some(&oggetto(sp, b, 1))).unwrap();
    let del2 = s.scrivi(anna, sp, &chiave(b), back.rev, None).unwrap();

    // Le tombstone vecchie si cancellano: un cursore più vecchio ricomincia da capo.
    let future = crate::archivio::now() + 200 * 86_400;
    assert_eq!(s.pulisci_tombstone(future).unwrap(), 1);
    let m = s.modifiche(anna, sp, cursor, 100).unwrap();
    assert!(m.ricomincia && m.orizzonte == del2.rev, "{m:?}");
    assert_eq!(m.voci.iter().map(|v| v.chiave.clone()).collect::<Vec<_>>(), [chiave(a)]);
    assert!(!s.modifiche(anna, sp, m.seq, 100).unwrap().ricomincia);

    // A pezzi: `max` e `altre`.
    for _ in 0..5 {
        let id = Uuid::now_v7();
        s.scrivi(anna, sp, &chiave(id), 0, Some(&oggetto(sp, id, 1))).unwrap();
    }
    let (mut da, mut tutte) = (0, 0);
    loop {
        let m = s.modifiche(anna, sp, da, 2).unwrap();
        tutte += m.voci.len();
        da = m.seq;
        if !m.altre {
            break;
        }
    }
    assert_eq!(tutte, 6);
}

/// All the file paths under `d`, recursively.
///
/// Walks the directory tree and returns every file path, in readdir order; used to assert
/// on the files on disk (e.g. that the blobs were cleared).
fn walk(d: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(d).unwrap().flatten() {
        if e.path().is_dir() {
            out.extend(walk(&e.path()));
        } else {
            out.push(e.path());
        }
    }
    out
}

/// Roles on the space metadata: members and their limits on files, `space.json`, the
/// registry and the space itself.
#[test]
fn ruoli_sui_metadati() {
    let (_d, s) = store();
    let (anna, bruno, carla, dario) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    let sp = Uuid::now_v7();
    s.crea_spazio(anna, sp).unwrap();
    assert!(matches!(s.crea_spazio(bruno, sp), Err(SyncError::Vietato(_))));
    let a = Uuid::now_v7();
    let wa = s.scrivi(anna, sp, &chiave(a), 0, Some(&oggetto(sp, a, 1))).unwrap();
    s.imposta_membro(anna, sp, bruno, Ruolo::Editor).unwrap();
    s.imposta_membro(anna, sp, carla, Ruolo::Commentatore).unwrap();
    s.imposta_membro(anna, sp, dario, Ruolo::Lettore).unwrap();
    assert!(matches!(s.imposta_membro(bruno, sp, dario, Ruolo::Editor), Err(SyncError::Vietato(_))));

    // Chi non è membro non vede niente (nemmeno che lo spazio esiste).
    let estraneo = Uuid::now_v7();
    assert!(matches!(s.modifiche(estraneo, sp, 0, 10), Err(SyncError::NonTrovato(_))));
    assert!(s.stato(estraneo).unwrap().spazi.is_empty());
    let st = s.stato(carla).unwrap();
    assert_eq!((st.spazi.len(), st.spazi[0].ruolo), (1, Ruolo::Commentatore));

    // Editor: oggetti sì, space.json no.
    let wb = s.scrivi(bruno, sp, &chiave(a), wa.rev, Some(&oggetto(sp, a, 2))).unwrap();
    assert!(matches!(s.scrivi(bruno, sp, "space.json", 0, Some(&space_json(sp))), Err(SyncError::Vietato(_))));
    // Commentatore: crea i suoi, non tocca quelli degli altri.
    let c = Uuid::now_v7();
    let wc = s.scrivi(carla, sp, &chiave(c), 0, Some(&oggetto(sp, c, 1))).unwrap();
    s.scrivi(carla, sp, &chiave(c), wc.rev, Some(&oggetto(sp, c, 2))).unwrap();
    assert!(matches!(s.scrivi(carla, sp, &chiave(a), wb.rev, Some(&oggetto(sp, a, 3))), Err(SyncError::Vietato(_))));
    assert!(matches!(s.scrivi(carla, sp, &chiave(a), wb.rev, None), Err(SyncError::Vietato(_))));
    assert!(matches!(s.scrivi(carla, sp, "media/abababababababababababababababababababababababababababababababab", 0, Some(&immagine(sp))), Err(SyncError::Vietato(_))));
    // Lettore: legge, non scrive.
    assert!(s.leggi(dario, sp, &chiave(a)).is_ok());
    let d = Uuid::now_v7();
    assert!(matches!(s.scrivi(dario, sp, &chiave(d), 0, Some(&oggetto(sp, d, 1))), Err(SyncError::Vietato(_))));
    // Il registro: solo una busta; lo aggiornano editor e commentatori, non i lettori; lo
    // elimina solo il proprietario.
    let reg = |n: usize| serde_json::to_vec(&serde_json::json!({ "formato": 1, "busta": { "n": b64(24), "c": b64(16 + n) } })).unwrap();
    assert!(matches!(s.scrivi(bruno, sp, "registro.json", 0, Some(br#"{"formato":1,"file":{}}"#)), Err(SyncError::Rifiutato(_))));
    assert!(matches!(s.scrivi(bruno, sp, "registro.json", 0, Some(br#"{"formato":2,"busta":{}}"#)), Err(SyncError::Rifiutato(_))));
    let r1 = s.scrivi(bruno, sp, "registro.json", 0, Some(&reg(1))).unwrap();
    let r2 = s.scrivi(carla, sp, "registro.json", r1.rev, Some(&reg(2))).unwrap();
    assert!(matches!(s.scrivi(dario, sp, "registro.json", r2.rev, Some(&reg(3))), Err(SyncError::Vietato(_))));
    assert!(matches!(s.scrivi(bruno, sp, "registro.json", r2.rev, None), Err(SyncError::Vietato(_))));
    assert!(matches!(s.scrivi(carla, sp, "registro.json", r2.rev, None), Err(SyncError::Vietato(_))));
    assert!(matches!(s.scrivi(bruno, sp, "registro.json", r1.rev, Some(&reg(4))), Err(SyncError::Conflitto(_))));
    // Il proprietario scrive space.json; solo lui elimina lo spazio.
    s.scrivi(anna, sp, "space.json", 0, Some(&space_json(sp))).unwrap();
    assert!(matches!(s.elimina_spazio(bruno, sp), Err(SyncError::Vietato(_))));
    // Un membro esce da solo; il proprietario lo vede.
    s.togli_membro(dario, sp, dario).unwrap();
    assert_eq!(s.membri(anna, sp).unwrap().len(), 3);
    s.elimina_spazio(anna, sp).unwrap();
    assert!(s.stato(bruno).unwrap().spazi.is_empty());
}

/// Quota and file-size limits: oversized or over-quota writes are refused, shrinking frees
/// space.
#[test]
fn quota_e_dimensioni() {
    let dir = tempfile::tempdir().unwrap();
    let s = SyncStore::open(dir.path(), Limiti { quota: 3000, max_file: 2500, tombstone_giorni: 1 }).unwrap();
    let (anna, sp) = (Uuid::now_v7(), Uuid::now_v7());
    s.crea_spazio(anna, sp).unwrap();
    let a = Uuid::now_v7();
    assert!(matches!(s.scrivi(anna, sp, &chiave(a), 0, Some(&oggetto(sp, a, 30))), Err(SyncError::TroppoGrande(2500))));
    let w = s.scrivi(anna, sp, &chiave(a), 0, Some(&oggetto(sp, a, 8))).unwrap();
    let b = Uuid::now_v7();
    assert!(matches!(s.scrivi(anna, sp, &chiave(b), 0, Some(&oggetto(sp, b, 8))), Err(SyncError::Quota { .. })));
    // Rimpicciolire si può sempre; eliminando si libera posto.
    s.scrivi(anna, sp, &chiave(a), w.rev, Some(&oggetto(sp, a, 1))).unwrap();
    s.scrivi(anna, sp, &chiave(b), 0, Some(&oggetto(sp, b, 8))).unwrap();
    assert!(s.stato(anna).unwrap().usato <= 3000);
}

/// Per-person quota overrides; deleted accounts leave no quota behind.
#[test]
fn quota_scelta_per_una_persona() {
    let dir = tempfile::tempdir().unwrap();
    let s = SyncStore::open(dir.path(), Limiti { quota: 3000, max_file: 2500, tombstone_giorni: 1 }).unwrap();
    let (anna, bruno, sp) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    s.crea_spazio(anna, sp).unwrap();
    let (a, b) = (Uuid::now_v7(), Uuid::now_v7());
    s.scrivi(anna, sp, &chiave(a), 0, Some(&oggetto(sp, a, 8))).unwrap();
    assert!(matches!(s.scrivi(anna, sp, &chiave(b), 0, Some(&oggetto(sp, b, 8))), Err(SyncError::Quota { quota: 3000, .. })));
    // Più posto ad Anna: scrive; Bruno resta con quella del server.
    s.imposta_quota(anna, Some(10_000)).unwrap();
    assert_eq!(s.quota_personale(anna).unwrap(), Some(10_000));
    assert_eq!(s.stato(anna).unwrap().quota, 10_000);
    assert_eq!(s.stato(bruno).unwrap().quota, 3000);
    s.scrivi(anna, sp, &chiave(b), 0, Some(&oggetto(sp, b, 8))).unwrap();
    // Meno posto: i file restano, ma non si cresce più.
    s.imposta_quota(anna, Some(100)).unwrap();
    let c = Uuid::now_v7();
    assert!(matches!(s.scrivi(anna, sp, &chiave(c), 0, Some(&oggetto(sp, c, 1))), Err(SyncError::Quota { quota: 100, .. })));
    // Senza limite.
    s.imposta_quota(anna, Some(0)).unwrap();
    s.scrivi(anna, sp, &chiave(c), 0, Some(&oggetto(sp, c, 8))).unwrap();
    // Di nuovo quella del server.
    s.imposta_quota(anna, None).unwrap();
    assert_eq!(s.quota_personale(anna).unwrap(), None);
    let (quota, usato) = s.occupazione(anna).unwrap();
    assert_eq!(quota, 3000);
    assert!(usato > 3000);
    // L'account eliminato non lascia la quota.
    s.imposta_quota(bruno, Some(5)).unwrap();
    s.elimina_utente(bruno).unwrap();
    assert_eq!(s.quota_personale(bruno).unwrap(), None);
}

/// Keychains, public keys and deleted accounts: uniqueness across accounts and full cleanup
/// on deletion.
#[test]
fn portachiavi_chiavi_e_account_eliminato() {
    let (dir, s) = store();
    let anna = Uuid::now_v7();
    assert!(s.portachiavi(anna).unwrap().is_none());
    let r1 = s.scrivi_portachiavi(anna, 0, br#"{"formato":1}"#).unwrap();
    assert!(matches!(s.scrivi_portachiavi(anna, 0, br#"{"formato":2}"#), Err(SyncError::Conflitto(r)) if r == r1));
    s.scrivi_portachiavi(anna, r1, br#"{"formato":2}"#).unwrap();
    assert_eq!(s.portachiavi(anna).unwrap().unwrap().dati, br#"{"formato":2}"#);
    assert!(matches!(s.scrivi_portachiavi(anna, 0, b"non json"), Err(SyncError::Rifiutato(_))));
    assert!(s.pubblica_chiave(anna, "x25519", &[1; 32]).is_err());
    s.pubblica_chiave(anna, "x-wing", &[1; 1216]).unwrap();
    assert_eq!(s.chiave_pubblica(anna).unwrap().unwrap().chiave.len(), 1216);
    // Lo stesso portachiavi (o la stessa chiave pubblica) su un altro account: no.
    let bruno = Uuid::now_v7();
    let kr = |id: &str, k: &str| format!(r#"{{"formato":1,"id":"{id}","coppia":{{"pubblica":"{k}"}}}}"#).into_bytes();
    let r = s.portachiavi(anna).unwrap().unwrap().rev;
    s.scrivi_portachiavi(anna, r, &kr("kr-anna", "pub-anna")).unwrap();
    assert!(matches!(s.scrivi_portachiavi(bruno, 0, &kr("kr-anna", "pub-bruno")), Err(SyncError::Rifiutato(m)) if m.contains("--config-dir")));
    assert!(matches!(s.scrivi_portachiavi(bruno, 0, &kr("kr-bruno", "pub-anna")), Err(SyncError::Rifiutato(_))));
    s.scrivi_portachiavi(bruno, 0, &kr("kr-bruno", "pub-bruno")).unwrap();
    assert!(matches!(s.pubblica_chiave(bruno, "x-wing", &[1; 1216]), Err(SyncError::Rifiutato(_))));
    s.pubblica_chiave(bruno, "x-wing", &[2; 1216]).unwrap();
    // Il proprio, di nuovo: sì.
    s.pubblica_chiave(anna, "x-wing", &[1; 1216]).unwrap();

    let sp = Uuid::now_v7();
    s.crea_spazio(anna, sp).unwrap();
    s.scrivi(anna, sp, "media/abababababababababababababababababababababababababababababababab", 0, Some(&immagine(sp))).unwrap();
    // Attesa: il seq cresce a ogni scrittura.
    let mut rx = s.subscribe();
    let prima = *rx.borrow_and_update();
    s.elimina_utente(anna).unwrap();
    assert!(*rx.borrow() > prima);
    assert!(s.portachiavi(anna).unwrap().is_none() && s.chiave_pubblica(anna).unwrap().is_none());
    assert!(s.stato(anna).unwrap().spazi.is_empty());
    assert!(walk(&dir.path().join("sync").join("blob")).is_empty(), "contenuti cancellati");
}

/// Signatures are kept with the versions (by the signer's name), removed by a new unsigned
/// version, and old archives open with the new columns.
#[test]
fn firme_conservate_con_le_versioni() {
    let (dir, s) = store();
    let (anna, bruno) = (Uuid::now_v7(), Uuid::now_v7());
    let sp = Uuid::now_v7();
    s.crea_spazio(anna, sp).unwrap();
    s.imposta_membro(anna, sp, bruno, Ruolo::Editor).unwrap();
    let id = Uuid::now_v7();
    let k = chiave(id);
    // Senza firma: niente firma nella versione.
    let w = s.scrivi(anna, sp, &k, 0, Some(&oggetto(sp, id, 1))).unwrap();
    let v = s.leggi(bruno, sp, &k).unwrap();
    assert_eq!((v.firma, v.firmatario), (None, None));
    // Con la firma: si conserva, a nome di chi scrive (il server non la controlla).
    let w = s.scrivi_firmato(bruno, sp, &k, w.rev, Some(&oggetto(sp, id, 2)), Some(&[9u8; 3373])).unwrap();
    let v = s.leggi(anna, sp, &k).unwrap();
    assert_eq!((v.rev, v.firma.as_deref().map(<[u8]>::len), v.firmatario), (w.rev, Some(3373), Some(bruno)));
    // Una versione nuova senza firma toglie quella di prima.
    s.scrivi(anna, sp, &k, w.rev, Some(&oggetto(sp, id, 3))).unwrap();
    assert_eq!(s.leggi(bruno, sp, &k).unwrap().firma, None);
    // Firme vuote o troppo grandi: no.
    let cur = s.leggi(anna, sp, &k).unwrap().rev;
    for bad in [&[][..], &[1u8; 5000][..]] {
        assert!(matches!(s.scrivi_firmato(anna, sp, &k, cur, Some(&oggetto(sp, id, 1)), Some(bad)), Err(SyncError::Rifiutato(_))));
    }

    // Chiavi di firma: una per persona, non quella di un altro.
    let key = vec![5u8; crate::archivio::FIRMA_PUBLIC_LEN];
    s.pubblica_chiave_firma(anna, crate::archivio::FIRMA_ALG, &key).unwrap();
    assert_eq!(s.chiave_firma(anna).unwrap().unwrap().chiave, key);
    assert!(s.chiave_firma(bruno).unwrap().is_none());
    assert!(matches!(s.pubblica_chiave_firma(bruno, crate::archivio::FIRMA_ALG, &key), Err(SyncError::Rifiutato(_))));
    assert!(s.pubblica_chiave_firma(bruno, "ed25519", &key).is_err());
    assert!(s.pubblica_chiave_firma(bruno, crate::archivio::FIRMA_ALG, &key[1..]).is_err());
    s.elimina_utente(anna).unwrap();
    assert!(s.chiave_firma(anna).unwrap().is_none());

    // Un archivio di prima delle firme si apre e prende le colonne nuove.
    drop(s);
    let old = tempfile::tempdir().unwrap();
    let conn = rusqlite::Connection::open(old.path().join("sync.db")).unwrap();
    conn.execute_batch(
        "CREATE TABLE file (spazio BLOB NOT NULL, chiave TEXT NOT NULL, rev INTEGER NOT NULL, impronta TEXT,
           dimensione INTEGER NOT NULL DEFAULT 0, eliminato INTEGER NOT NULL DEFAULT 0, autore BLOB NOT NULL,
           creatore BLOB NOT NULL, quando INTEGER NOT NULL, PRIMARY KEY (spazio, chiave));",
    )
    .unwrap();
    drop(conn);
    let s = SyncStore::open(old.path(), Limiti::default()).unwrap();
    let sp = Uuid::now_v7();
    s.crea_spazio(anna, sp).unwrap();
    s.scrivi_firmato(anna, sp, &k, 0, Some(&oggetto(sp, id, 1)), Some(&[1u8; 10])).unwrap();
    assert_eq!(s.leggi(anna, sp, &k).unwrap().firmatario, Some(anna));
    drop(dir);
}

/// The server's rejections come in the language of whoever asks (the app sends it in
/// `Accept-Language`).
#[test]
fn i_rifiuti_nella_lingua_dell_interfaccia() {
    let sp = Uuid::now_v7();
    let id = Uuid::now_v7();
    let altro = oggetto(Uuid::now_v7(), id, 1);
    let chiave = crate::Chiave::parse(&format!("objects/{id}.json")).unwrap();
    let msg = |lang| {
        cs_i18n::set_thread_lang(Some(lang));
        let m = match crate::controlli::verifica(sp, &chiave, &altro) {
            Err(SyncError::Rifiutato(m)) => m,
            other => panic!("{other:?}"),
        };
        cs_i18n::set_thread_lang(None);
        m
    };
    assert_eq!(msg("it"), "oggetto: cifrato per un altro spazio");
    assert_eq!(msg("en"), "object: encrypted for another space");
    cs_i18n::set_thread_lang(Some("en"));
    let m = match crate::controlli::verifica(sp, &chiave, b"[]") {
        Err(SyncError::Rifiutato(m)) => m,
        other => panic!("{other:?}"),
    };
    cs_i18n::set_thread_lang(None);
    assert_eq!(m, "object: not a JSON object");
}

/// A serialized sharing file for `utente`, granting `ruolo` on the given objects and images.
///
/// Fills the `condivisioni/<utente>.json` shape: the sharing ids, the root, the public key
/// envelope, the encrypted name and one entry per object/image with its key envelope.
fn condivisione(utente: Uuid, ruolo: &str, oggetti: &[Uuid], immagini: &[String]) -> Vec<u8> {
    let ogg: serde_json::Map<String, serde_json::Value> = oggetti.iter().map(|id| (id.to_string(), json!({ "g": 0, "k": busta() }))).collect();
    let img: serde_json::Map<String, serde_json::Value> = immagini.iter().map(|n| (n.clone(), busta())).collect();
    serde_json::to_vec(&json!({
        "formato": 1, "condivisione": Uuid::now_v7(), "utente": utente, "ruolo": ruolo, "modo": "chiaro",
        "radici": [oggetti[0]], "chiave": { "kem": b64(1120), "busta": busta() }, "nome": busta(),
        "oggetti": ogg, "immagini": img,
    }))
    .unwrap()
}

/// Shared documents (phase 10.8b): a recipient sees and writes only the shared files, with
/// their role, and loses them when leaving.
#[test]
fn documenti_condivisi() {
    // Fase 10.8b: Anna condivide due oggetti (e un'immagine) del suo spazio con Bruno.
    let (_d, s) = store();
    let (anna, bruno, carla, sp) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    s.crea_spazio(anna, sp).unwrap();
    let (cap, scena, altro) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    for id in [cap, scena, altro] {
        s.scrivi(anna, sp, &chiave(id), 0, Some(&oggetto(sp, id, 1))).unwrap();
    }
    s.scrivi(anna, sp, "space.json", 0, Some(&space_json(sp))).unwrap();
    let (img, img_altra) = ("a".repeat(64), "b".repeat(64));
    s.scrivi(anna, sp, &format!("media/{img}"), 0, Some(&immagine(sp))).unwrap();
    s.scrivi(anna, sp, &format!("media/{img_altra}"), 0, Some(&immagine(sp))).unwrap();
    // Prima del file di condivisione Bruno non vede lo spazio.
    assert!(s.stato(bruno).unwrap().spazi.is_empty());
    assert!(matches!(s.modifiche(bruno, sp, 0, 100), Err(SyncError::NonTrovato(_))));
    // Un file di condivisione malformato, o per un'altra persona, si rifiuta.
    let k = format!("condivisioni/{bruno}.json");
    let mut v: serde_json::Value = serde_json::from_slice(&condivisione(bruno, "editor", &[cap], &[])).unwrap();
    v["titolo"] = json!("Capitolo 3");
    assert!(matches!(s.scrivi(anna, sp, &k, 0, Some(&serde_json::to_vec(&v).unwrap())), Err(SyncError::Rifiutato(_))));
    assert!(matches!(s.scrivi(anna, sp, &k, 0, Some(&condivisione(carla, "editor", &[cap], &[]))), Err(SyncError::Rifiutato(_))));
    assert!(matches!(s.scrivi(anna, sp, &k, 0, Some(&condivisione(bruno, "proprietario", &[cap], &[]))), Err(SyncError::Rifiutato(_))));
    let w = s.scrivi(anna, sp, &k, 0, Some(&condivisione(bruno, "editor", &[cap, scena], std::slice::from_ref(&img)))).unwrap();

    // Bruno vede lo spazio (solo dei documenti) e solo quei file.
    let st = s.stato(bruno).unwrap();
    assert_eq!(st.spazi.len(), 1);
    assert!(st.spazi[0].documenti && st.spazi[0].ruolo == Ruolo::Editor);
    let mut vede: Vec<String> = s.modifiche(bruno, sp, 0, 100).unwrap().voci.into_iter().map(|v| v.chiave).collect();
    vede.sort();
    let mut atteso = vec![chiave(cap), chiave(scena), format!("media/{img}"), k.clone()];
    atteso.sort();
    assert_eq!(vede, atteso);
    assert!(s.leggi(bruno, sp, &chiave(cap)).is_ok());
    for no in [chiave(altro), "space.json".into(), format!("media/{img_altra}")] {
        assert!(matches!(s.leggi(bruno, sp, &no), Err(SyncError::NonTrovato(_))), "{no}");
    }
    // Da editor: scrive gli oggetti che vede e ne crea di nuovi, non gli altri, né space.json,
    // né la cronologia, né il proprio file di condivisione.
    let rev = s.leggi(bruno, sp, &chiave(cap)).unwrap().rev;
    s.scrivi(bruno, sp, &chiave(cap), rev, Some(&oggetto(sp, cap, 2))).unwrap();
    let altro_rev = s.modifiche(anna, sp, 0, 100).unwrap().voci.iter().find(|v| v.chiave == chiave(altro)).unwrap().rev;
    assert!(matches!(s.scrivi(bruno, sp, &chiave(altro), altro_rev, Some(&oggetto(sp, altro, 2))), Err(SyncError::Vietato(_))));
    assert!(matches!(s.scrivi(bruno, sp, "space.json", 0, Some(&space_json(sp))), Err(SyncError::Vietato(_)) | Err(SyncError::Conflitto(_))));
    let nuovo = Uuid::now_v7();
    s.scrivi(bruno, sp, &chiave(nuovo), 0, Some(&oggetto(sp, nuovo, 1))).unwrap();
    assert!(s.modifiche(bruno, sp, 0, 100).unwrap().voci.iter().any(|v| v.chiave == chiave(nuovo)), "ciò che ha creato lo vede");
    let r = Uuid::now_v7();
    let h = format!("history/{cap}/{r}.json");
    let storia = serde_json::to_vec(&json!({ "spazio": sp, "oggetto": cap, "rev": r, "busta": busta() })).unwrap();
    assert!(matches!(s.scrivi(bruno, sp, &h, 0, Some(&storia)), Err(SyncError::Vietato(_))));
    assert!(matches!(s.scrivi(bruno, sp, &k, w.rev, Some(&condivisione(bruno, "editor", &[cap, altro], &[]))), Err(SyncError::Vietato(_))));
    let mia = "c".repeat(64);
    s.scrivi(bruno, sp, &format!("media/{mia}"), 0, Some(&immagine(sp))).unwrap();
    // Un editor dello spazio non scrive i file di condivisione.
    s.imposta_membro(anna, sp, carla, Ruolo::Editor).unwrap();
    assert!(matches!(s.scrivi(carla, sp, &format!("condivisioni/{carla}.json"), 0, Some(&condivisione(carla, "editor", &[cap], &[]))), Err(SyncError::Vietato(_))));

    // Da commentatore: solo oggetti nuovi (i commenti) e i propri.
    let rev = s.modifiche(anna, sp, 0, 100).unwrap().voci.iter().find(|v| v.chiave == k).unwrap().rev;
    s.scrivi(anna, sp, &k, rev, Some(&condivisione(bruno, "commentatore", &[cap, scena], &[]))).unwrap();
    let rev = s.leggi(bruno, sp, &chiave(cap)).unwrap().rev;
    assert!(matches!(s.scrivi(bruno, sp, &chiave(cap), rev, Some(&oggetto(sp, cap, 3))), Err(SyncError::Vietato(_))));
    let commento = Uuid::now_v7();
    s.scrivi(bruno, sp, &chiave(commento), 0, Some(&oggetto(sp, commento, 1))).unwrap();
    assert!(matches!(s.leggi(bruno, sp, &format!("media/{img}")), Err(SyncError::NonTrovato(_))), "l'immagine non è più nella condivisione");

    // Bruno esce: elimina il proprio file di condivisione, e non vede più niente.
    let rev = s.leggi(bruno, sp, &k).unwrap().rev;
    s.scrivi(bruno, sp, &k, rev, None).unwrap();
    assert!(s.stato(bruno).unwrap().spazi.is_empty());
    assert!(matches!(s.leggi(bruno, sp, &chiave(cap)), Err(SyncError::NonTrovato(_))));
    // Anna vede tutto, anche ciò che ha scritto Bruno.
    let tutto = s.modifiche(anna, sp, 0, 100).unwrap().voci;
    assert!(tutto.iter().any(|v| v.chiave == chiave(commento)) && tutto.iter().any(|v| v.chiave == k && v.eliminato));
}

/// Resending the same version signed adds the signature without creating a new version.
///
/// A version sent unsigned (as before signatures existed) and resent with the same content
/// but signed gets no new version: the server just stores the signature, as the app's
/// registry will report.
#[test]
fn la_stessa_versione_rimandata_firmata_prende_la_firma() {
    // Una versione mandata senza firma (prima delle firme) e rimandata uguale con la firma:
    // nessuna versione nuova, ma il server la ridà firmata (come dirà il registro dell'app).
    let (_d, s) = store();
    let (anna, sp, id) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    s.crea_spazio(anna, sp).unwrap();
    let dati = oggetto(sp, id, 1);
    let w = s.scrivi(anna, sp, &chiave(id), 0, Some(&dati)).unwrap();
    assert!(s.leggi(anna, sp, &chiave(id)).unwrap().firma.is_none());
    let again = s.scrivi_firmato(anna, sp, &chiave(id), w.rev, Some(&dati), Some(&[5u8; 64])).unwrap();
    assert_eq!(again.rev, w.rev, "stesso contenuto, stessa versione");
    let r = s.leggi(anna, sp, &chiave(id)).unwrap();
    assert_eq!((r.firma.as_deref(), r.firmatario), (Some(&[5u8; 64][..]), Some(anna)));
}

/// Different roles per document: the same user can be editor of one chapter and reader of
/// another in the same space, and per-document roles may not exceed the file's role.
///
/// The sharing file can give a role per object; a role higher than the file-level role is
/// refused.
#[test]
fn ruoli_diversi_per_documento() {
    // Lo stesso Bruno: editor del primo capitolo, lettore del secondo (stesso spazio).
    let (_d, s) = store();
    let (anna, bruno, sp) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    s.crea_spazio(anna, sp).unwrap();
    let (uno, due) = (Uuid::now_v7(), Uuid::now_v7());
    for id in [uno, due] {
        s.scrivi(anna, sp, &chiave(id), 0, Some(&oggetto(sp, id, 1))).unwrap();
    }
    let k = format!("condivisioni/{bruno}.json");
    let file = |ruolo: &str, ruoli: serde_json::Value, r_uno: &str, r_due: &str| {
        serde_json::to_vec(&json!({
            "formato": 1, "condivisione": Uuid::now_v7(), "utente": bruno, "ruolo": ruolo, "radici": [uno, due],
            "ruoli": ruoli, "chiave": { "kem": b64(1120), "busta": busta() },
            "oggetti": { uno.to_string(): { "g": 0, "r": r_uno, "k": busta() }, due.to_string(): { "g": 0, "r": r_due, "k": busta() } },
        }))
        .unwrap()
    };
    // Un ruolo per documento più alto di quello del file: rifiutato.
    let bad = file("lettore", json!({ uno.to_string(): "editor" }), "editor", "lettore");
    assert!(matches!(s.scrivi(anna, sp, &k, 0, Some(&bad)), Err(SyncError::Rifiutato(_))));
    let ok = file("editor", json!({ uno.to_string(): "editor", due.to_string(): "lettore" }), "editor", "lettore");
    s.scrivi(anna, sp, &k, 0, Some(&ok)).unwrap();
    let rev = |id| s.leggi(bruno, sp, &chiave(id)).unwrap().rev;
    s.scrivi(bruno, sp, &chiave(uno), rev(uno), Some(&oggetto(sp, uno, 2))).unwrap();
    assert!(matches!(s.scrivi(bruno, sp, &chiave(due), rev(due), Some(&oggetto(sp, due, 2))), Err(SyncError::Vietato(_))), "lettore del secondo");
}

/// Share requests: only with the sharing permission can a reader ask for more sharing; the
/// request is an opaque envelope the owner reads and deletes.
#[test]
fn richieste_di_condivisione() {
    // 29 novembre 2026: Bruno, con il permesso di condividere, chiede ad Anna di condividere
    // un documento con altri; senza il permesso no. Carla, editor dello spazio, neanche.
    let (_d, s) = store();
    let (anna, bruno, carla, sp) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    s.crea_spazio(anna, sp).unwrap();
    let cap = Uuid::now_v7();
    s.scrivi(anna, sp, &chiave(cap), 0, Some(&oggetto(sp, cap, 1))).unwrap();
    let k = format!("condivisioni/{bruno}.json");
    let w = s.scrivi(anna, sp, &k, 0, Some(&condivisione(bruno, "lettore", &[cap], &[]))).unwrap();
    let req = format!("richieste/{bruno}.json");
    let dati = serde_json::to_vec(&json!({ "formato": 1, "busta": busta() })).unwrap();
    assert!(matches!(s.scrivi(bruno, sp, &req, 0, Some(&dati)), Err(SyncError::Vietato(_))), "senza il permesso");
    let mut v: serde_json::Value = serde_json::from_slice(&condivisione(bruno, "lettore", &[cap], &[])).unwrap();
    v["permessi"] = json!({ "condivide": true });
    v["esiti"] = busta();
    s.scrivi(anna, sp, &k, w.rev, Some(&serde_json::to_vec(&v).unwrap())).unwrap();
    // In chiaro no: solo la busta.
    let chiaro = serde_json::to_vec(&json!({ "formato": 1, "busta": busta(), "nome": "carla" })).unwrap();
    assert!(matches!(s.scrivi(bruno, sp, &req, 0, Some(&chiaro)), Err(SyncError::Rifiutato(_))));
    let r = s.scrivi(bruno, sp, &req, 0, Some(&dati)).unwrap();
    assert!(s.modifiche(bruno, sp, 0, 100).unwrap().voci.iter().any(|v| v.chiave == req), "la vede");
    // Non quella di un altro, né da editor dello spazio.
    let altra = format!("richieste/{carla}.json");
    assert!(matches!(s.scrivi(bruno, sp, &altra, 0, Some(&dati)), Err(SyncError::Vietato(_))));
    s.imposta_membro(anna, sp, carla, Ruolo::Editor).unwrap();
    assert!(matches!(s.scrivi(carla, sp, &altra, 0, Some(&dati)), Err(SyncError::Vietato(_))));
    // Anna la legge e la elimina.
    assert!(s.leggi(anna, sp, &req).is_ok());
    s.scrivi(anna, sp, &req, r.rev, None).unwrap();
}

/// Handing over a space: the owner offers it to a member, who accepts; roles swap, and
/// handing over on exit removes the giver.
#[test]
fn cedere_uno_spazio() {
    // 29 novembre 2026: Anna cede lo spazio a Bruno (membro) e resta lettrice; Carla, che non
    // lo vede, non può riceverlo.
    let (_d, s) = store();
    let (anna, bruno, carla, sp) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    s.crea_spazio(anna, sp).unwrap();
    s.scrivi(anna, sp, "space.json", 0, Some(&space_json(sp))).unwrap();
    s.imposta_membro(anna, sp, bruno, Ruolo::Editor).unwrap();
    assert!(matches!(s.offri_cessione(anna, sp, carla, "lettore"), Err(SyncError::Rifiutato(_))), "non è membro");
    assert!(matches!(s.offri_cessione(bruno, sp, bruno, "lettore"), Err(SyncError::Vietato(_))), "non è il proprietario");
    assert!(matches!(s.offri_cessione(anna, sp, bruno, "proprietario"), Err(SyncError::Rifiutato(_))));
    assert!(matches!(s.accetta_cessione(bruno, sp), Err(SyncError::NonTrovato(_))), "nessuna offerta");
    s.offri_cessione(anna, sp, bruno, "lettore").unwrap();
    let c = s.stato(bruno).unwrap().spazi[0].cessione.clone().expect("Bruno la vede");
    assert_eq!((c.da, c.a, c.resta.as_str()), (anna, bruno, "lettore"));
    assert!(s.stato(anna).unwrap().spazi[0].cessione.is_some(), "anche Anna");
    // Rifiutata, poi offerta di nuovo e accettata.
    s.annulla_cessione(bruno, sp).unwrap();
    assert!(s.stato(bruno).unwrap().spazi[0].cessione.is_none());
    s.offri_cessione(anna, sp, bruno, "lettore").unwrap();
    s.accetta_cessione(bruno, sp).unwrap();
    let b = &s.stato(bruno).unwrap().spazi[0];
    assert_eq!((b.ruolo, b.proprietario), (Ruolo::Proprietario, bruno));
    let a = &s.stato(anna).unwrap().spazi[0];
    assert_eq!((a.ruolo, a.proprietario), (Ruolo::Lettore, bruno));
    // Anna non scrive più space.json; Bruno sì.
    let rev = s.leggi(bruno, sp, "space.json").unwrap().rev;
    assert!(matches!(s.scrivi(anna, sp, "space.json", rev, Some(&space_json(sp))), Err(SyncError::Vietato(_))));
    s.scrivi(bruno, sp, "space.json", rev, Some(&space_json(sp))).unwrap();
    // Cedere uscendo: Anna non c'è più.
    s.imposta_membro(bruno, sp, carla, Ruolo::Editor).unwrap();
    s.offri_cessione(bruno, sp, carla, "esce").unwrap();
    s.accetta_cessione(carla, sp).unwrap();
    assert!(s.stato(bruno).unwrap().spazi.is_empty());
    assert_eq!(s.stato(carla).unwrap().spazi[0].ruolo, Ruolo::Proprietario);
}

/// Handing over a document: a sharee can accept a shared document into their own space; only
/// the giver can withdraw the offer.
#[test]
fn cedere_un_documento() {
    // Anna cede a Bruno un documento che gli ha condiviso; Bruno lo porta nel suo spazio.
    let (_d, s) = store();
    let (anna, bruno, carla, sp, suo) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    s.crea_spazio(anna, sp).unwrap();
    s.crea_spazio(bruno, suo).unwrap();
    let cap = Uuid::now_v7();
    s.scrivi(anna, sp, &chiave(cap), 0, Some(&oggetto(sp, cap, 1))).unwrap();
    assert!(matches!(s.offri_cessione_doc(anna, sp, cap, bruno, "lettore"), Err(SyncError::Rifiutato(_))), "non condiviso");
    s.scrivi(anna, sp, &format!("condivisioni/{bruno}.json"), 0, Some(&condivisione(bruno, "editor", &[cap], &[]))).unwrap();
    assert!(matches!(s.offri_cessione_doc(anna, sp, cap, bruno, "proprietario"), Err(SyncError::Rifiutato(_))));
    s.offri_cessione_doc(anna, sp, cap, bruno, "lettore").unwrap();
    let c = s.stato(bruno).unwrap().spazi.into_iter().find(|x| x.id == sp).unwrap().cessioni_documenti;
    assert_eq!((c.len(), c[0].oggetto, c[0].spazio_nuovo), (1, cap, None));
    // Solo in uno spazio suo.
    assert!(s.accetta_cessione_doc(bruno, sp, cap, sp).is_err());
    assert!(s.accetta_cessione_doc(carla, sp, cap, suo).is_err());
    s.accetta_cessione_doc(bruno, sp, cap, suo).unwrap();
    let c = s.stato(anna).unwrap().spazi.into_iter().find(|x| x.id == sp).unwrap().cessioni_documenti;
    assert_eq!(c[0].spazio_nuovo, Some(suo));
    // Accettata: Bruno non la ritira più; Anna la chiude.
    assert!(matches!(s.annulla_cessione_doc(bruno, sp, cap), Err(SyncError::Vietato(_))));
    s.annulla_cessione_doc(anna, sp, cap).unwrap();
    assert!(s.stato(anna).unwrap().spazi.iter().all(|x| x.cessioni_documenti.is_empty()));
}

/// Someone who had documents and later became a full member, once removed from the space,
/// must not keep the documents (check of the 30 November 2026 fixes, 2.1): before,
/// `togli_membro` only cleared `membri` and `accesso` fell back on `condivisi`.
#[test]
fn togliere_un_membro_toglie_i_documenti() {
    let (_d, s) = store();
    let (anna, bruno, sp, cap) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    s.crea_spazio(anna, sp).unwrap();
    s.scrivi(anna, sp, &chiave(cap), 0, Some(&oggetto(sp, cap, 1))).unwrap();
    s.scrivi(anna, sp, &format!("condivisioni/{bruno}.json"), 0, Some(&condivisione(bruno, "editor", &[cap], &[]))).unwrap();
    s.imposta_membro(anna, sp, bruno, Ruolo::Editor).unwrap();
    assert!(s.leggi(bruno, sp, &chiave(cap)).is_ok());
    s.togli_membro(anna, sp, bruno).unwrap();
    assert!(matches!(s.leggi(bruno, sp, &chiave(cap)), Err(SyncError::NonTrovato(_))), "niente documenti");
    assert!(s.stato(bruno).unwrap().spazi.is_empty(), "lo spazio non c'è più per lui");
}

/// The server archive is only for the owner: the folder and `sync.db` (check of the 30
/// November 2026 fixes, 2.3).
///
/// After reopening a store created with laxer permissions, the folder is `0700` and the
/// database files `0600` on unix.
#[cfg(unix)]
#[test]
fn permessi_dell_archivio() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("sync");
    drop(SyncStore::open(&dir, Limiti::default()).unwrap());
    std::fs::set_permissions(dir.join("sync.db"), std::fs::Permissions::from_mode(0o644)).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let _s = SyncStore::open(&dir, Limiti::default()).unwrap();
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(mode(&dir.join("sync.db")), 0o600);
    if dir.join("sync.db-wal").exists() {
        assert_eq!(mode(&dir.join("sync.db-wal")), 0o600);
    }
}

/// The confirmed version of an object in the sharing file (`v`: number and hash, 30 November
/// 2026): accepted when well-formed, rejected otherwise.
#[test]
fn versione_degli_oggetti_nel_file_di_condivisione() {
    let (_d, s) = store();
    let (anna, bruno, sp, cap) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    s.crea_spazio(anna, sp).unwrap();
    s.scrivi(anna, sp, &chiave(cap), 0, Some(&oggetto(sp, cap, 1))).unwrap();
    let k = format!("condivisioni/{bruno}.json");
    let with_v = |v: serde_json::Value| {
        let mut f: serde_json::Value = serde_json::from_slice(&condivisione(bruno, "lettore", &[cap], &[])).unwrap();
        f["oggetti"][cap.to_string()]["v"] = v;
        serde_json::to_vec(&f).unwrap()
    };
    for bad in [json!({ "rev": 3 }), json!({ "rev": "3", "i": "a".repeat(64) }), json!({ "rev": 3, "i": "corta" }), json!({ "rev": 3, "i": "a".repeat(64), "altro": 1 })] {
        assert!(matches!(s.scrivi(anna, sp, &k, 0, Some(&with_v(bad.clone()))), Err(SyncError::Rifiutato(_))), "{bad}");
    }
    s.scrivi(anna, sp, &k, 0, Some(&with_v(json!({ "rev": 3, "i": "a".repeat(64) })))).unwrap();
}
