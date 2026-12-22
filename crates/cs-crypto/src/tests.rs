//! Tests: known vectors of the primitives, envelopes moved or tampered with, the keyring, the
//! slots, and the post-quantum sharing (X-Wing, per-object keys, shared spaces and hybrid
//! signatures).

use uuid::Uuid;

use crate::*;

/// Parses a whitespace-separated hex string into bytes, for the cryptographic test vectors
/// (the spaces are removed, then each pair of hex digits becomes one byte). Panics on an odd
/// or invalid length.
fn hex(s: &str) -> Vec<u8> {
    let s: String = s.split_whitespace().collect();
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

// --- vettori noti -------------------------------------------------------------------------

/// XChaCha20-Poly1305: the known vector of draft-irtf-cfrg-xchacha-03, appendix A.3.1. It
/// checks both the library directly and our own [`Envelope`] sealing and opening with the same
/// key and nonce.
#[test]
fn vettore_xchacha20_poly1305() {
    use chacha20poly1305::aead::{Aead, KeyInit, Payload};
    use chacha20poly1305::{XChaCha20Poly1305, XNonce};
    let key = hex("808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f");
    let nonce = hex("404142434445464748494a4b4c4d4e4f5051525354555657");
    let aad = hex("50515253c0c1c2c3c4c5c6c7");
    let plain = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
    let expected = hex(concat!(
        "bd6d179d3e83d43b9576579493c0e939572a1700252bfaccbed2902c21396cbb",
        "731c7f1b0b4aa6440bf3a82f4eda7e39ae64c6708c54c216cb96b72e1213b452",
        "2f8c9ba40db5d945b11b69b982c1bb9e3f3fac2bc369488f76b2383565d3fff9",
        "21f9664c97637da9768812f615c68b13b52e",
        "c0875924c1c7987947deafd8780acf49"
    ));
    let c = XChaCha20Poly1305::new(key.as_slice().try_into().unwrap());
    let ct = c.encrypt(&XNonce::try_from(nonce.as_slice()).unwrap(), Payload { msg: plain, aad: &aad }).unwrap();
    assert_eq!(ct, expected);
    // E con le nostre funzioni (stessa chiave e nonce).
    let k = Key::from_bytes(key.try_into().unwrap());
    let e = Envelope { nonce: nonce.clone(), ciphertext: ct };
    assert_eq!(&e.open(&k, &aad).unwrap()[..], plain);
}

/// HKDF-SHA256: the known vector of RFC 5869, test case 1 (a 22-byte input key, the given
/// salt and info, and the expected 42-byte output).
#[test]
fn vettore_hkdf() {
    use hkdf::Hkdf;
    let ikm = [0x0bu8; 22];
    let salt = hex("000102030405060708090a0b0c");
    let info = hex("f0f1f2f3f4f5f6f7f8f9");
    let mut okm = [0u8; 42];
    Hkdf::<sha2::Sha256>::new(Some(&salt), &ikm).expand(&info, &mut okm).unwrap();
    assert_eq!(okm.to_vec(), hex("3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"));
}

/// Argon2id: the known vector of RFC 9106, §5.3 (with secret and associated data, which we
/// don't use in production: here the library is exercised in the same configuration, version
/// 0x13).
#[test]
fn vettore_argon2id() {
    let params = argon2::ParamsBuilder::new()
        .m_cost(32)
        .t_cost(3)
        .p_cost(4)
        .output_len(32)
        .data(argon2::AssociatedData::new(&[0x04; 12]).unwrap())
        .build()
        .unwrap();
    let a = argon2::Argon2::new_with_secret(&[0x03; 8], argon2::Algorithm::Argon2id, argon2::Version::V0x13, params).unwrap();
    let mut out = [0u8; 32];
    a.hash_password_into(&[0x01; 32], &[0x02; 16], &mut out).unwrap();
    assert_eq!(out.to_vec(), hex("0d640df58d78766c08c037a34a8b53c9d01ef0452d75b65eb52520e96b01e659"));
}

/// Keyed BLAKE3: the official test vector over the empty input, with the fix-word key.
#[test]
fn vettore_blake3_con_chiave() {
    let key: [u8; 32] = *b"whats the Elvish word for friend";
    assert_eq!(
        blake3::keyed_hash(&key, b"").to_hex().as_str(),
        "92b2b75604ed3c761f9d6f62392c8a9227ad0ea3f09573e783f1498a4ed60d26"
    );
}

// --- buste ----------------------------------------------------------------------------------

/// Envelopes are bound to their place (block/object/space) and to the key: an envelope moved
/// to another place, tampered with, or opened with the wrong key does not open. Also checks
/// the JSON shape (only `"c"` and `"n"`), the round-trip and that the key prints redacted.
#[test]
fn buste_legate_al_posto() {
    let k = Key::random();
    let (s, o, b) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    let here = aad(s, Some(o), &b.to_string());
    let e = Envelope::seal(&k, &here, "Il lupo e la volpe".as_bytes());
    assert_eq!(&*e.open_string(&k, &here).unwrap(), "Il lupo e la volpe");
    // Due cifrature dello stesso testo sono diverse (nonce casuale).
    assert_ne!(Envelope::seal(&k, &here, b"x").ciphertext, Envelope::seal(&k, &here, b"x").ciphertext);
    // Spostata in un altro blocco, oggetto o spazio: non si apre.
    for other in [
        aad(s, Some(o), &Uuid::now_v7().to_string()),
        aad(s, Some(Uuid::now_v7()), &b.to_string()),
        aad(Uuid::now_v7(), Some(o), &b.to_string()),
        aad(s, None, &b.to_string()),
        aad(s, Some(o), "meta"),
    ] {
        assert!(matches!(e.open(&k, &other), Err(CryptoError::Tampered)));
    }
    // Un byte cambiato, un'altra chiave: non si apre.
    let mut bad = e.clone();
    bad.ciphertext[3] ^= 1;
    assert!(matches!(bad.open(&k, &here), Err(CryptoError::Tampered)));
    assert!(e.open(&Key::random(), &here).is_err());
    let mut short = e.clone();
    short.nonce.pop();
    assert!(short.open(&k, &here).is_err());
    // JSON: {"n": …, "c": …}.
    let j = serde_json::to_value(&e).unwrap();
    assert_eq!(j.as_object().unwrap().keys().collect::<Vec<_>>(), ["c", "n"]);
    let back: Envelope = serde_json::from_value(j).unwrap();
    assert_eq!(back, e);
    assert_eq!(back.fingerprint(), e.fingerprint());
    // Nessuna chiave nei messaggi di debug.
    assert_eq!(format!("{k:?}"), "Key(***)");
}

/// The authenticated extra data (AAD, from [`aad`]) is unambiguous: different combinations of
/// space, object and purpose yield different values even when one string is a prefix-extension
/// of another.
#[test]
fn aad_senza_ambiguita() {
    let s = Uuid::now_v7();
    // Parti diverse, anche se una è il prolungamento dell'altra.
    assert_ne!(aad(s, None, "ab"), aad(s, None, "a"));
    assert_ne!(aad(s, None, ""), aad(s, Some(Uuid::nil()), ""));
}

/// JSON envelopes ([`Envelope::seal_json`]/`open_json`) and the sealed-blob format
/// ([`seal_blob`]/[`open_blob`]): the blob layout, the magic, the round-trip, and the
/// rejection of tampered or misplaced data.
#[test]
fn json_e_blob() {
    let k = Key::random();
    let s = Uuid::now_v7();
    let here = aad(s, None, "meta");
    let e = Envelope::seal_json(&k, &here, &serde_json::json!({ "titolo": "Capitolo uno" }));
    let v: serde_json::Value = e.open_json(&k, &here).unwrap();
    assert_eq!(v["titolo"], "Capitolo uno");

    let img = vec![7u8; 10_000];
    let at = aad(s, None, "immagine");
    let blob = seal_blob(&k, &at, &img);
    assert_eq!(&blob[..4], BLOB_MAGIC);
    assert_eq!(blob.len(), 4 + 24 + img.len() + 16);
    assert_eq!(&open_blob(&k, &at, &blob).unwrap()[..], &img[..]);
    assert!(open_blob(&k, &aad(s, None, "indice"), &blob).is_err());
    assert!(matches!(open_blob(&k, &at, b"PNG fake data that is long enough to pass the length check"), Err(CryptoError::Format(_))));
    assert!(open_blob(&k, &at, &blob[..20]).is_err());
}

// --- chiavi -------------------------------------------------------------------------------

/// Subkeys derived from the space key ([`SpaceKey::subkeys`]): distinct per use (text, media,
/// names, fingerprints, index), equal for the same space and different across spaces, and the
/// image names are stable but not plain hashes.
#[test]
fn sottochiavi() {
    let dek = SpaceKey(Key::random());
    let (s1, s2) = (Uuid::now_v7(), Uuid::now_v7());
    let a = dek.subkeys(s1);
    let all = [&a.testo, &a.media, &a.nomi, &a.impronte, &a.indice];
    for (i, x) in all.iter().enumerate() {
        for y in &all[i + 1..] {
            assert_ne!(x, y, "ogni uso la sua chiave");
        }
        assert_ne!(*x, dek.key());
    }
    // Stessa DEK, altro spazio: altre chiavi; stessa DEK e spazio: le stesse.
    assert_ne!(dek.subkeys(s2).testo, a.testo);
    assert_eq!(dek.subkeys(s1).testo, a.testo);
    // Nomi delle immagini: stabili, con chiave, non l'impronta semplice.
    assert_eq!(a.media_name(b"img"), a.media_name(b"img"));
    assert_ne!(a.media_name(b"img"), blake3::hash(b"img").to_hex().to_string());
    assert_ne!(a.media_name(b"img"), dek.subkeys(s2).media_name(b"img"));
    assert_ne!(a.media_name(b"img"), a.fingerprint(b"img"));
}

/// Argon2 KDF parameters ([`KdfParams`]): the defaults pass [`KdfParams::check`], derivations
/// are deterministic per salt (and differ with a different salt or password), and out-of-range
/// or unknown-`alg` parameters are rejected.
#[test]
fn parametri_argon2() {
    let p = KdfParams::new();
    assert!(p.check().is_ok());
    let k1 = p.derive("una baita in quota").unwrap();
    assert_eq!(k1, p.derive("una baita in quota").unwrap());
    assert_ne!(k1, p.derive("una baita in quotA").unwrap());
    assert_ne!(k1, KdfParams::new().derive("una baita in quota").unwrap(), "sale diverso");
    for bad in [
        KdfParams { memoria_kib: 8, ..p.clone() },
        KdfParams { memoria_kib: 4 * 1024 * 1024, ..p.clone() },
        KdfParams { passaggi: 0, ..p.clone() },
        KdfParams { sale: vec![1; 4], ..p.clone() },
        KdfParams { alg: "scrypt".into(), ..p.clone() },
    ] {
        assert!(bad.check().is_err() && bad.derive("x").is_err(), "{bad:?}");
    }
}

/// The recovery key ([`RecoveryKey`]): the display format (13 groups of 4 with check digits),
/// forgiving hand-written parsing (lowercase, spaces, letter substitutions for `0`/`1`), and
/// the detection of typing errors.
#[test]
fn chiave_di_recupero() {
    let r = RecoveryKey::random();
    let shown = r.display();
    assert_eq!(shown.len(), 13 * 4 + 12);
    assert_eq!(shown.split('-').count(), 13);
    assert!(shown.chars().all(|c| c == '-' || "0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(c)));
    assert_eq!(RecoveryKey::parse(&shown).unwrap(), r);
    // Scritta a mano: minuscole, spazi, O al posto di 0, I e L al posto di 1.
    let sloppy = shown.replace('-', " ").to_lowercase().replace('0', "o").replace('1', "l");
    assert_eq!(RecoveryKey::parse(&sloppy).unwrap(), r);
    // Errori di battitura: il controllo li vede (quasi sempre: 4 bit, 1 su 16 passa).
    let mut caught = 0;
    for i in 0..13 {
        let mut chars: Vec<char> = shown.chars().collect();
        let pos = i * 5;
        chars[pos] = if chars[pos] == 'A' { 'B' } else { 'A' };
        let typo: String = chars.into_iter().collect();
        match RecoveryKey::parse(&typo) {
            Err(CryptoError::Recovery(_)) => caught += 1,
            Ok(k) => assert_ne!(k, r),
            Err(e) => panic!("{e}"),
        }
    }
    assert!(caught >= 8, "il controllo trova gli errori: {caught}/13");
    assert!(matches!(RecoveryKey::parse("1234"), Err(CryptoError::Recovery(_))));
    assert!(matches!(RecoveryKey::parse(&shown.replace('-', "U")), Err(CryptoError::Recovery(_))));
}

// --- portachiavi e slot -------------------------------------------------------------------

/// The keyring ([`Keyring`]): create, save and load, unlock with a password or the recovery
/// key, password change with the master key or the recovery key, a new recovery key, the
/// `0600` permissions of the saved file, and the rejection of tampered or weakened files.
#[test]
fn portachiavi() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(KEYRING_FILE);
    assert!(Keyring::load(&path).unwrap().is_none());
    let (mut kr, mk, recovery) = Keyring::create("una baita in quota").unwrap();
    kr.save(&path).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains(&mk.key().bytes().iter().map(|b| format!("{b:02x}")).collect::<String>()));
    let loaded = Keyring::load(&path).unwrap().unwrap();
    assert_eq!(loaded, kr);

    assert_eq!(loaded.unlock("una baita in quota").unwrap(), mk);
    assert!(matches!(loaded.unlock("una baita in quot"), Err(CryptoError::WrongPassword)));
    assert_eq!(loaded.unlock_with_recovery(&recovery).unwrap(), mk);
    assert!(matches!(loaded.unlock_with_recovery(&RecoveryKey::random()), Err(CryptoError::WrongPassword)));

    // Uno spazio cifrato con questo portachiavi.
    let space = Uuid::now_v7();
    let (slots, dek) = SpaceSlots::create(space, &mk, kr.id);

    // Cambio password: la MK non cambia, lo spazio si apre ancora senza toccarlo.
    let mk2 = kr.change_password_from("una baita in quota", "il rifugio sotto il passo").unwrap();
    assert_eq!(mk2, mk);
    assert!(kr.unlock("una baita in quota").is_err());
    let mk3 = kr.unlock("il rifugio sotto il passo").unwrap();
    assert_eq!(slots.open_with_keyring(space, &mk3, kr.id).unwrap(), dek);
    assert!(kr.change_password_from("sbagliata", "x").is_err());

    // Password dimenticata: con la chiave di recupero si sceglie una password nuova.
    let mk4 = kr.unlock_with_recovery(&recovery).unwrap();
    kr.change_password(&mk4, "terza password").unwrap();
    assert_eq!(kr.unlock("terza password").unwrap(), mk);
    // Chiave di recupero nuova: la vecchia non vale più.
    let r2 = kr.new_recovery(&mk);
    assert!(kr.unlock_with_recovery(&recovery).is_err());
    assert_eq!(kr.unlock_with_recovery(&r2).unwrap(), mk);

    // Un portachiavi manomesso.
    let mut j: serde_json::Value = serde_json::from_str(&kr.to_json()).unwrap();
    j["id"] = serde_json::json!(Uuid::now_v7());
    let moved = Keyring::from_json(&j.to_string()).unwrap();
    assert!(moved.unlock("terza password").is_err(), "le buste sono legate all'id");
    j["formato"] = serde_json::json!(9);
    assert!(Keyring::from_json(&j.to_string()).is_err());
    let mut weak: serde_json::Value = serde_json::from_str(&kr.to_json()).unwrap();
    weak["kdf"]["memoria_kib"] = serde_json::json!(8);
    assert!(Keyring::from_json(&weak.to_string()).is_err(), "parametri indeboliti");
    assert!(Keyring::create("").is_err());
}

/// The keyring authenticated with the master key (revision of 30 November 2026, N1): without
/// the MK nobody can build a file with the same id that the app would accept — any field a
/// server could change (the password, the recovery envelope, the KDF, the public key, the MAC
/// or the version) breaks the authentication.
#[test]
fn portachiavi_autenticato() {
    let (mut kr, mk, recovery) = Keyring::create("una baita in quota").unwrap();
    assert!(kr.verify(&mk), "nasce autenticato");
    let (_, altra, _) = Keyring::create("un altro portachiavi").unwrap();
    assert!(!kr.verify(&altra));
    // Dopo ogni cambiamento resta autenticato, e passa dal JSON.
    kr.change_password(&mk, "il rifugio sotto il passo").unwrap();
    assert!(kr.verify(&mk));
    kr.new_recovery(&mk);
    assert!(kr.verify(&mk));
    assert_eq!(kr.versione, 2, "cresce a ogni cambio");
    let back = Keyring::from_json(&kr.to_json()).unwrap();
    assert!(back.verify(&mk));
    assert!(kr.unlock_with_recovery(&recovery).is_err());
    // Ciò che un server può cambiare senza la MK: ogni cosa rompe l'autenticazione.
    let base: serde_json::Value = serde_json::from_str(&kr.to_json()).unwrap();
    let guasta = Envelope::seal(&Key::random(), b"guasto", &[0u8; 32]);
    let mut cambi: Vec<serde_json::Value> = Vec::new();
    for campo in ["password", "recupero"] {
        let mut j = base.clone();
        j[campo] = serde_json::to_value(&guasta).unwrap();
        cambi.push(j);
    }
    let mut j = base.clone();
    j["kdf"]["passaggi"] = serde_json::json!(4);
    cambi.push(j);
    let mut j = base.clone();
    j["coppia"]["pubblica"] = serde_json::to_value(UserKeys::generate().public()).unwrap();
    cambi.push(j);
    let mut j = base.clone();
    j.as_object_mut().unwrap().remove("mac");
    cambi.push(j);
    let mut j = base.clone();
    j["versione"] = serde_json::json!(99);
    cambi.push(j);
    for j in cambi {
        assert!(!Keyring::from_json(&j.to_string()).unwrap().verify(&mk), "{j}");
    }
    // Un file di prima, senza `mac`: lo prende con la MK.
    let mut vecchio = Keyring::from_json(&base.to_string()).unwrap();
    vecchio.mac = None;
    vecchio.seal(&mk);
    assert!(vecchio.verify(&mk));
    // Troppo grande, o con una chiave pubblica che non è una chiave: rifiutato alla lettura.
    assert!(Keyring::from_json(&" ".repeat(MAX_KEYRING_BYTES + 1)).is_err());
    let mut j = base.clone();
    j["coppia"]["pubblica"] = serde_json::json!("AAAA");
    assert!(Keyring::from_json(&j.to_string()).is_err());
    // Parametri gonfiati (il server non li indebolisce, ma potrebbe bloccare l'app): rifiutati.
    let mut j = base.clone();
    j["kdf"]["memoria_kib"] = serde_json::json!(1024 * 1024);
    assert!(Keyring::from_json(&j.to_string()).is_err());
    let mut j = base;
    j["kdf"]["thread"] = serde_json::json!(16);
    assert!(Keyring::from_json(&j.to_string()).is_err());
    assert!(RecoveryKey::parse(&"A".repeat(5000)).is_err());
}

/// Space slots ([`SpaceSlots`]): opening with the keyring, adding another keyring, the
/// space password (set, changed, removed), and the JSON round-trip that preserves unknown
/// slot types.
#[test]
fn slot_degli_spazi() {
    let (kr, mk, _) = Keyring::create("pw del portachiavi").unwrap();
    let (s1, s2) = (Uuid::now_v7(), Uuid::now_v7());
    let (mut slots, dek) = SpaceSlots::create(s1, &mk, kr.id);
    assert!(slots.check().is_ok());
    assert_eq!(slots.open_with_keyring(s1, &mk, kr.id).unwrap(), dek);
    // Gli slot copiati in un altro spazio non si aprono.
    assert!(slots.open_with_keyring(s2, &mk, kr.id).is_err());
    // Un altro portachiavi (o un'altra MK) non apre.
    let (kr2, mk2, _) = Keyring::create("altra").unwrap();
    assert!(slots.open_with_keyring(s1, &mk2, kr.id).is_err());
    assert!(slots.open_with_keyring(s1, &mk, kr2.id).is_err());
    // Il secondo portachiavi si aggiunge (per esempio un altro computer con un suo
    // portachiavi): tutti e due aprono.
    slots.add_keyring(s1, &dek, &mk2, kr2.id);
    assert_eq!(slots.open_with_keyring(s1, &mk2, kr2.id).unwrap(), dek);
    assert_eq!(slots.open_with_keyring(s1, &mk, kr.id).unwrap(), dek);

    // La password dello spazio.
    assert!(!slots.has_password());
    assert!(matches!(slots.open_with_password(s1, "x"), Err(CryptoError::WrongPassword)));
    slots.set_password(s1, &dek, "password dello spazio").unwrap();
    assert_eq!(slots.open_with_password(s1, "password dello spazio").unwrap(), dek);
    assert!(matches!(slots.open_with_password(s1, "Password dello spazio"), Err(CryptoError::WrongPassword)));
    slots.set_password(s1, &dek, "un'altra").unwrap();
    assert_eq!(slots.slot.iter().filter(|s| s.tipo == "password").count(), 1);
    assert!(slots.open_with_password(s1, "password dello spazio").is_err());
    slots.remove_password();
    assert!(!slots.has_password());

    // Nel JSON di space.json, con uno slot di un tipo futuro che si conserva.
    let mut j = serde_json::to_value(&slots).unwrap();
    j["slot"].as_array_mut().unwrap().push(serde_json::json!({ "tipo": "futuro", "chiave": "abc", "busta": { "n": "AAAA", "c": "AAAA" } }));
    let back: SpaceSlots = serde_json::from_value(j.clone()).unwrap();
    assert!(back.check().is_ok());
    assert_eq!(serde_json::to_value(&back).unwrap(), j, "gli slot sconosciuti restano come sono");
    assert_eq!(back.open_with_keyring(s1, &mk, kr.id).unwrap(), dek);
}

/// How long Argon2id takes with the real parameters (64 MiB, 3 passes), the blob cipher and
/// the X-Wing envelopes. Run with `cargo test -p cs-crypto misura -- --ignored --nocapture`.
#[test]
#[ignore]
fn misura_argon2_vero() {
    let p = KdfParams { memoria_kib: 64 * 1024, ..KdfParams::new() };
    let t = std::time::Instant::now();
    for _ in 0..3 {
        p.derive("una baita in quota").unwrap();
    }
    println!("Argon2id 64 MiB, 3 passaggi: {:?} a sblocco", t.elapsed() / 3);
    let k = Key::random();
    let at = aad(uuid::Uuid::now_v7(), None, "x");
    let data = vec![0u8; 16 << 20];
    let t = std::time::Instant::now();
    let blob = seal_blob(&k, &at, &data);
    let enc = t.elapsed();
    open_blob(&k, &at, &blob).unwrap();
    println!("XChaCha20-Poly1305, 16 MiB: cifra {enc:?}, decifra {:?}", t.elapsed() - enc);
    let keys = UserKeys::generate();
    let t = std::time::Instant::now();
    let envs: Vec<_> = (0..100).map(|_| SharedEnvelope::seal(keys.public(), &at, &[0u8; 32]).unwrap()).collect();
    let enc = t.elapsed();
    for e in &envs {
        keys.open(&at, e).unwrap();
    }
    println!("X-Wing: busta per una persona {:?}, apertura {:?}", enc / 100, (t.elapsed() - enc) / 100);
}

// --- condivisione post-quantistica ---------------------------------------------------------

/// X-Wing (ML-KEM-768 + X25519): the known vector of draft-connolly-cfrg-xwing-kem-11,
/// appendix C, first case — checks the library's key encapsulation, decapsulation and
/// shared-secret derivation, and that our [`UserKeys`] public key matches.
#[test]
fn vettore_x_wing() {
    use x_wing::{Decapsulate, Decapsulator, DecapsulationKey, KeyExport};
    let seed: [u8; 32] = hex("7f9c2ba4e88f827d616045507605853ed73b8093f6efbc88eb1a6eacfa66ef26").try_into().unwrap();
    let pk = hex("
        e2236b35a8c24b39b10aa1323a96a919a2ced88400633a7b07131713fc14b2b5b19cfc3d
        a5fa1a92c49f25513e0fd30d6b1611c9ab9635d7086727a4b7d21d34244e66969cf15b3b
        2a785329f61b096b277ea037383479a6b556de7231fe4b7fa9c9ac24c0699a0018a52534
        01bacfa905ca816573e56a2d2e067e9b7287533ba13a937dedb31fa44baced4076992361
        0034ae31e619a170245199b3c5c39864859fe1b4c9717a07c30495bdfb98a0a002ccf56c
        1286cef5041dede3c44cf16bf562c7448518026b3d8b9940680abd38a1575fd27b58da06
        3bfac32c39c30869374c05c1aeb1898b6b303cc68be455346ee0af699636224a148ca2ae
        a10463111c709f69b69c70ce8538746698c4c60a9aef0030c7924ceec42a5d36816f545e
        ae13293460b3acb37ea0e13d70e4aa78686da398a8397c08eaf96882113fe4f7bad4da40
        b0501e1c753efe73053c87014e8661c33099afe8bede414a5b1aa27d8392b3e131e9a70c
        1055878240cad0f40d5fe3cdf85236ead97e2a97448363b2808caafd516cd25052c5c362
        543c2517e4acd0e60ec07163009b6425fc32277acee71c24bab53ed9f29e74c66a0a3564
        955998d76b96a9a8b50d1635a4d7a67eb42df5644d330457293a8042f53cc7a69288f17e
        d55827e82b28e82665a86a14fbd96645eca8172c044f83bc0d8c0b4c8626985631ca87af
        829068f1358963cb333664ca482763ba3b3bb208577f9ba6ac62c25f76592743b64be519
        317714cb4102cb7b2f9a25b2b4f0615de31decd9ca55026d6da0b65111b16fe52feed8a4
        87e144462a6dba93728f500b6ffc49e515569ef25fed17aff520507368253525860f58be
        3be61c964604a6ac814e6935596402a520a4670b3d284318866593d15a4bb01c35e3e587
        ee0c67d2880d6f2407fb7a70712b838deb96c5d7bf2b44bcf6038ccbe33fbcf51a54a584
        fe90083c91c7a6d43d4fb15f48c60c2fd66e0a8aad4ad64e5c42bb8877c0ebec2b5e387c
        8a988fdc23beb9e16c8757781e0a1499c61e138c21f216c29d076979871caa6942bafc09
        0544bee99b54b16cb9a9a364d6246d9f42cce53c66b59c45c8f9ae9299a75d15180c3c95
        2151a91b7a10772429dc4cbae6fcc622fa8018c63439f890630b9928db6bb7f9438ae406
        5ed34d73d486f3f52f90f0807dc88dfdd8c728e954f1ac35c06c000ce41a0582580e3bb5
        7b672972890ac5e7988e7850657116f1b57d0809aaedec0bede1ae148148311c6f7e3173
        46e5189fb8cd635b986f8c0bdd27641c584b778b3a911a80be1c9692ab8e1bbb12839573
        cce19df183b45835bbb55052f9fc66a1678ef2a36dea78411e6c8d60501b4e60592d1369
        8a943b509185db912e2ea10be06171236b327c71716094c964a68b03377f513a05bcd99c
        1f346583bb052977a10a12adfc758034e5617da4c1276585e5774e1f3b9978b09d0e9c44
        d3bc86151c43aad185712717340223ac381d21150a04294e97bb13bbda21b5a182b6da96
        9e19a7fd072737fa8e880a53c2428e3d049b7d2197405296ddb361912a7bcf4827ced611
        d0c7a7da104dde4322095339f64a61d5bb108ff0bf4d780cae509fb22c256914193ff734
        9042581237d522828824ee3bdfd07fb03f1f942d2ea179fe722f06cc03de5b69859edb06
        eff389b27dce59844570216223593d4ba32d9abac8cd049040ef6534");
    let eseed: [u8; 64] = hex("3cb1eea988004b93103cfb0aeefd2a686e01fa4a58e8a3639ca8a1e3f9ae57e235b8cc87
        3c23dc62b8d260169afa2f75ab916a58d974918835d25e6a435085b2").try_into().unwrap();
    let ct = hex("
        b83aa828d4d62b9a83ceffe1d3d3bb1ef31264643c070c5798927e41fb07914a273f8f96
        e7826cd5375a283d7da885304c5de0516a0f0654243dc5b97f8bfeb831f68251219aabdd
        723bc6512041acbaef8af44265524942b902e68ffd23221cda70b1b55d776a92d1143ea3
        a0c475f63ee6890157c7116dae3f62bf72f60acd2bb8cc31ce2ba0de364f52b8ed38c79d
        719715963a5dd3842d8e8b43ab704e4759b5327bf027c63c8fa857c4908d5a8a7b88ac7f
        2be394d93c3706ddd4e698cc6ce370101f4d0213254238b4a2e8821b6e414a1cf20f6c12
        44b699046f5a01caa0a1a55516300b40d2048c77cc73afba79afeea9d2c0118bdf2adb88
        70dc328c5516cc45b1a2058141039e2c90a110a9e16b318dfb53bd49a126d6b73f215787
        517b8917cc01cabd107d06859854ee8b4f9861c226d3764c87339ab16c3667d2f49384e5
        5456dd40414b70a6af841585f4c90c68725d57704ee8ee7ce6e2f9be582dbee985e038ff
        c346ebfb4e22158b6c84374a9ab4a44e1f91de5aac5197f89bc5e5442f51f9a5937b102b
        a3beaebf6e1c58380a4a5fedce4a4e5026f88f528f59ffd2db41752b3a3d90efabe46389
        9b7d40870c530c8841e8712b733668ed033adbfafb2d49d37a44d4064e5863eb0af0a08d
        47b3cc888373bc05f7a33b841bc2587c57eb69554e8a3767b7506917b6b70498727f16ea
        c1a36ec8d8cfaf751549f2277db277e8a55a9a5106b23a0206b4721fa9b3048552c5bd5b
        594d6e247f38c18c591aea7f56249c72ce7b117afcc3a8621582f9cf71787e183dee0936
        7976e98409ad9217a497df888042384d7707a6b78f5f7fb8409e3b535175373461b77600
        2d799cbad62860be70573ecbe13b246e0da7e93a52168e0fb6a9756b895ef7f0147a0dc8
        1bfa644b088a9228160c0f9acf1379a2941cd28c06ebc80e44e17aa2f8177010afd78a97
        ce0868d1629ebb294c5151812c583daeb88685220f4da9118112e07041fcc24d5564a99f
        dbde28869fe0722387d7a9a4d16e1cc8555917e09944aa5ebaaaec2cf62693afad42a3f5
        18fce67d273cc6c9fb5472b380e8573ec7de06a3ba2fd5f931d725b493026cb0acbd3fe6
        2d00e4c790d965d7a03a3c0b4222ba8c2a9a16e2ac658f572ae0e746eafc4feba023576f
        08942278a041fb82a70a595d5bacbf297ce2029898a71e5c3b0d1c6228b485b1ade509b3
        5fbca7eca97b2132e7cb6bc465375146b7dceac969308ac0c2ac89e7863eb8943015b243
        14cafb9c7c0e85fe543d56658c213632599efabfc1ec49dd8c88547bb2cc40c9d38cbd30
        99b4547840560531d0188cd1e9c23a0ebee0a03d5577d66b1d2bcb4baaf21cc7fef1e038
        06ca96299df0dfbc56e1b2b43e4fc20c37f834c4af62127e7dae86c3c25a2f696ac8b589
        dec71d595bfbe94b5ed4bc07d800b330796fda89edb77be0294136139354eb8cd3759157
        8f9c600dd9be8ec6219fdd507adf3397ed4d68707b8d13b24ce4cd8fb22851bfe9d63240
        7f31ed6f7cb1600de56f17576740ce2a32fc5145030145cfb97e63e0e41d354274a079d3
        e6fb2e15");
    let ss = hex("d2df0522128f09dd8e2c92b1e905c793d8f57a54c3da25861f10bf4ca613e384");
    let dk = DecapsulationKey::from(seed);
    assert_eq!(dk.encapsulation_key().to_bytes().to_vec(), pk);
    let (c, k) = dk.encapsulation_key().encapsulate_deterministic(&eseed.into());
    assert_eq!(c.to_vec(), ct);
    assert_eq!(k.to_vec(), ss);
    assert_eq!(dk.decapsulate(&c).to_vec(), ss);
    // E con il nostro tipo.
    assert_eq!(UserKeys::from_seed(seed).public().bytes(), &pk[..]);
}

/// Envelopes for one person ([`SharedEnvelope`]): only the recipient opens them, and only in
/// the expected place — a tampered KEM or ciphertext, the wrong person or a different place
/// all fail. Also checks the JSON round-trip and the public-key fingerprint format.
#[test]
fn buste_per_una_persona() {
    let anna = UserKeys::generate();
    let bruno = UserKeys::generate();
    let (s, o) = (Uuid::now_v7(), Uuid::now_v7());
    let at = aad(s, Some(o), "chiave/0/anna");
    let env = SharedEnvelope::seal(anna.public(), &at, b"la chiave del capitolo").unwrap();
    assert_eq!(env.kem.len(), 1120);
    assert_eq!(&anna.open(&at, &env).unwrap()[..], b"la chiave del capitolo");
    // Bruno non la apre; altro posto, kem o busta cambiati: niente.
    assert!(matches!(bruno.open(&at, &env), Err(CryptoError::Tampered)));
    assert!(anna.open(&aad(s, Some(o), "chiave/1/anna"), &env).is_err());
    let mut bad = env.clone();
    bad.kem[10] ^= 1;
    assert!(anna.open(&at, &bad).is_err());
    bad = env.clone();
    bad.kem.pop();
    assert!(anna.open(&at, &bad).is_err());
    bad = env.clone();
    bad.busta.ciphertext[0] ^= 1;
    assert!(anna.open(&at, &bad).is_err());
    // Due buste per la stessa persona sono diverse (incapsulamento casuale).
    assert_ne!(SharedEnvelope::seal(anna.public(), &at, b"x").unwrap().kem, env.kem);
    // JSON e chiave pubblica.
    let j = serde_json::to_value(&env).unwrap();
    assert_eq!(serde_json::from_value::<SharedEnvelope>(j).unwrap(), env);
    let pj = serde_json::to_value(anna.public()).unwrap();
    assert!(pj.is_string());
    assert_eq!(&serde_json::from_value::<PublicKey>(pj).unwrap(), anna.public());
    assert!(PublicKey::from_bytes(&[0u8; 10]).is_err());
    assert_eq!(&PublicKey::from_bytes(anna.public().bytes()).unwrap(), anna.public());
    // Impronta: 10 gruppi di 4, stabile, diversa per chiavi diverse.
    let f = anna.public().fingerprint();
    assert_eq!(f.len(), 49);
    assert_eq!(f.split('-').count(), 10);
    assert_eq!(f, PublicKey::from_bytes(anna.public().bytes()).unwrap().fingerprint());
    assert_ne!(f, bruno.public().fingerprint());
    assert!(format!("{anna:?}").contains(&f) && !format!("{anna:?}").contains("seed"));
}

/// The key pair in the keyring ([`Keyring::user_keys`]): the same pair derives from the same
/// master key on every computer, the secret seed is never stored in the clear, and a swapped
/// public key in the file is rejected at read time.
#[test]
fn coppia_nel_portachiavi() {
    let (kr, mk, recovery) = Keyring::create("una baita in quota").unwrap();
    let keys = kr.user_keys(&mk).unwrap();
    assert_eq!(keys.public(), kr.public_key());
    // Il portachiavi riletto e aperto con la chiave di recupero dà la stessa coppia.
    let back = Keyring::from_json(&kr.to_json()).unwrap();
    let mk2 = back.unlock_with_recovery(&recovery).unwrap();
    assert_eq!(back.user_keys(&mk2).unwrap().public(), kr.public_key());
    // Il seme privato non è nel file in chiaro.
    let seed_hex: String = keys.seed().iter().map(|b| format!("{b:02x}")).collect();
    assert!(!kr.to_json().contains(&seed_hex));
    // Una chiave pubblica sostituita nel file: la coppia non si apre.
    let mut j: serde_json::Value = serde_json::from_str(&kr.to_json()).unwrap();
    j["coppia"]["pubblica"] = serde_json::to_value(UserKeys::generate().public()).unwrap();
    let swapped = Keyring::from_json(&j.to_string()).unwrap();
    assert!(matches!(swapped.user_keys(&mk), Err(CryptoError::Tampered)));
    j["coppia"]["alg"] = serde_json::json!("rsa");
    assert!(Keyring::from_json(&j.to_string()).is_err());
}

/// Per-object keys for sharing ([`SpaceKey::object_key`]): derived and stable per object and
/// generation, they rotate when the generation changes, are bound to the specific object and
/// generation, and are sealed for a recipient (X-Wing) so only the intended person and object
/// can open them.
#[test]
fn chiavi_per_oggetto_e_condivisione() {
    let dek = SpaceKey(Key::random());
    let (s, o1, o2) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    let k = dek.object_key(s, o1, 0);
    assert_eq!(k, dek.object_key(s, o1, 0), "derivata: sempre la stessa");
    assert_ne!(k, dek.object_key(s, o1, 1), "generazione nuova, chiave nuova");
    assert_ne!(k, dek.object_key(s, o2, 0));
    assert_ne!(k, dek.object_key(Uuid::now_v7(), o1, 0));
    assert_ne!(k.key(), &dek.subkeys(s).testo);
    assert_ne!(dek.image_key(s, "abc"), dek.image_key(s, "abd"));

    // Anna condivide un documento con Bruno: solo la chiave di quell'oggetto.
    let (anna, bruno) = (Uuid::now_v7(), Uuid::now_v7());
    let bruno_keys = UserKeys::generate();
    let env = k.seal_for(bruno_keys.public(), s, o1, 0, bruno).unwrap();
    let got = ObjectKey::open_shared(&bruno_keys, &env, s, o1, 0, bruno).unwrap();
    assert_eq!(got, k);
    let at = aad(s, Some(o1), "meta/campi");
    let meta = Envelope::seal(k.key(), &at, b"{\"titolo\":\"Uno\"}");
    assert_eq!(&meta.open(got.key(), &at).unwrap()[..], b"{\"titolo\":\"Uno\"}");
    // La busta non vale per un altro oggetto, generazione o persona.
    assert!(ObjectKey::open_shared(&bruno_keys, &env, s, o2, 0, bruno).is_err());
    assert!(ObjectKey::open_shared(&bruno_keys, &env, s, o1, 1, bruno).is_err());
    assert!(ObjectKey::open_shared(&bruno_keys, &env, s, o1, 0, anna).is_err());
    // Tolto l'accesso: generazione nuova, la chiave che Bruno ha non apre il nuovo testo.
    let k1 = dek.object_key(s, o1, 1);
    let meta1 = Envelope::seal(k1.key(), &at, b"nuovo");
    assert!(meta1.open(got.key(), &at).is_err());
}

/// The share key of a document share ([`SpaceKey::share_key`]): recomputable by anyone who
/// holds the space key, usable only by the intended person, and able to wrap and unwrap the
/// per-object keys within the share (bound to object and generation).
#[test]
fn chiave_della_condivisione_di_documenti() {
    let dek = SpaceKey(Key::random());
    let (s, share, o1, bruno) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    let sk = dek.share_key(s, share);
    assert_eq!(sk, dek.share_key(s, share), "chi ha la chiave dello spazio la ricalcola");
    assert_ne!(sk, dek.share_key(s, Uuid::now_v7()));
    // Le chiavi degli oggetti creati da chi riceve non sono quelle dello spazio.
    assert_ne!(sk.object_key(s, o1, 0), dek.object_key(s, o1, 0));
    assert_ne!(sk.image_key(s, "a"), dek.image_key(s, "a"));
    assert_ne!(&sk.names_key(s), &dek.subkeys(s).nomi);
    // Per Bruno, e solo per lui.
    let bk = UserKeys::generate();
    let env = sk.seal_for(bk.public(), s, share, bruno).unwrap();
    assert_eq!(ShareKey::open_shared(&bk, &env, s, share, bruno).unwrap(), sk);
    assert!(ShareKey::open_shared(&bk, &env, s, share, Uuid::now_v7()).is_err());
    assert!(ShareKey::open_shared(&bk, &env, s, Uuid::now_v7(), bruno).is_err());
    // Le chiavi degli oggetti dello spazio passano in buste piccole, con la chiave della
    // condivisione: legate a oggetto e generazione.
    let k = dek.object_key(s, o1, 2);
    let w = sk.wrap_object_key(s, o1, 2, &k);
    assert_eq!(sk.unwrap_object_key(s, o1, 2, &w).unwrap(), k);
    assert!(sk.unwrap_object_key(s, o1, 1, &w).is_err());
    assert!(sk.unwrap_object_key(s, Uuid::now_v7(), 2, &w).is_err());
    assert!(dek.share_key(s, Uuid::now_v7()).unwrap_object_key(s, o1, 2, &w).is_err());
}

/// A shared space: the per-user slots ([`SpaceSlots::add_user`]) open the space key for their
/// own person only, round-trip through the `space.json` JSON, and removing a user revokes
/// their access.
#[test]
fn spazio_condiviso() {
    let (kr, mk, _) = Keyring::create("pw").unwrap();
    let s = Uuid::now_v7();
    let (mut slots, dek) = SpaceSlots::create(s, &mk, kr.id);
    let (bruno, carla) = (Uuid::now_v7(), Uuid::now_v7());
    let (bk, ck) = (UserKeys::generate(), UserKeys::generate());
    slots.add_user(s, &dek, bruno, bk.public()).unwrap();
    slots.add_user(s, &dek, carla, ck.public()).unwrap();
    assert_eq!(slots.users(), vec![bruno, carla]);
    assert_eq!(slots.open_as_user(s, bruno, &bk).unwrap(), dek);
    assert_eq!(slots.open_as_user(s, carla, &ck).unwrap(), dek);
    // Lo slot di Bruno non lo apre Carla, né in un altro spazio.
    assert!(slots.open_as_user(s, bruno, &ck).is_err());
    assert!(slots.open_as_user(Uuid::now_v7(), bruno, &bk).is_err());
    // Nel JSON di space.json e ritorno.
    let j = serde_json::to_value(&slots).unwrap();
    let u = j["slot"].as_array().unwrap().iter().find(|x| x["tipo"] == "utente").unwrap().clone();
    assert!(u["utente"].is_string() && u["kem"].is_string() && u["busta"].is_object());
    let back: SpaceSlots = serde_json::from_value(j).unwrap();
    assert_eq!(back.open_as_user(s, bruno, &bk).unwrap(), dek);
    // Carla tolta (e, nella 10.8, DEK nuova).
    slots.remove_user(carla);
    assert_eq!(slots.users(), vec![bruno]);
    assert!(slots.open_as_user(s, carla, &ck).is_err());
}

/// Hardening (revision of 30 November 2026, step 6): NFC password normalization (composed and
/// decomposed «è» unlock the same keyring and space password), secret files written with
/// `0600` permissions and no leftovers, public keys checked on read, and constant-time key
/// comparisons.
#[test]
fn irrobustimento() {
    // B5: «caffè» con la «è» composta o scomposta apre lo stesso portachiavi e la stessa password
    // dello spazio.
    let (composta, scomposta) = ("un caff\u{e8} in baita", "un caffe\u{300} in baita");
    let (kr, mk, _) = Keyring::create(scomposta).unwrap();
    assert_eq!(kr.unlock(composta).unwrap(), mk);
    assert_eq!(kr.unlock(scomposta).unwrap(), mk);
    let s = Uuid::now_v7();
    let (mut slots, dek) = SpaceSlots::create(s, &mk, kr.id);
    slots.set_password(s, &dek, composta).unwrap();
    assert_eq!(slots.open_with_password(s, scomposta).unwrap(), dek);
    // Un portachiavi di prima, con la password scomposta così com'era: si apre ancora.
    let mut vecchio = kr.clone();
    let kek = vecchio.kdf.derive(scomposta).unwrap();
    vecchio.password = Envelope::seal(&kek, &aad(vecchio.id, None, "portachiavi/password"), mk.key().bytes());
    assert_eq!(vecchio.unlock(scomposta).unwrap(), mk);
    assert!(matches!(vecchio.unlock("un'altra password"), Err(CryptoError::WrongPassword)));

    // B3: un file di segreti sovrascritto prende i permessi 0600, e nessun temporaneo resta.
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("sotto").join("chiave");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, b"vecchia").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    write_secret(&p, b"nuova").unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), b"nuova");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
    }
    assert_eq!(std::fs::read_dir(p.parent().unwrap()).unwrap().count(), 1, "nessun temporaneo");

    // B1: una chiave pubblica non valida non si legge dal JSON.
    let pk = UserKeys::generate().public().clone();
    let j = serde_json::to_value(&pk).unwrap();
    assert_eq!(serde_json::from_value::<PublicKey>(j).unwrap(), pk);
    assert!(serde_json::from_value::<PublicKey>(serde_json::json!("AAAA")).is_err());

    // B2: i confronti a tempo costante danno gli stessi risultati di prima.
    let k = Key::random();
    assert_eq!(k, k.clone());
    assert_ne!(k, Key::random());
    let r = RecoveryKey::random();
    assert_eq!(RecoveryKey::parse(&r.display()).unwrap(), r);
    assert_ne!(r, RecoveryKey::random());
}

/// Duplicate or broken slots placed before the real one (revision of 30 November 2026, M4):
/// `check` rejects the duplicates, while opening tries past the first slot and still finds the
/// good one. Slots of different people or unknown types are not duplicates.
#[test]
fn slot_doppi_e_slot_guasti() {
    let (kr, mk, _) = Keyring::create("pw").unwrap();
    let s = Uuid::now_v7();
    let (mut slots, dek) = SpaceSlots::create(s, &mk, kr.id);
    let bruno = Uuid::now_v7();
    let bk = UserKeys::generate();
    slots.add_user(s, &dek, bruno, bk.public()).unwrap();
    slots.set_password(s, &dek, "password dello spazio").unwrap();
    slots.check().unwrap();
    // Uno slot guasto davanti a ognuno di quelli veri.
    let mut guasti = slots.clone();
    for tipo in ["portachiavi", "utente", "password"] {
        let mut s2 = guasti.slot.iter().find(|x| x.tipo == tipo).unwrap().clone();
        s2.busta = Some(Envelope::seal(&Key::random(), b"guasto", &[0u8; 32]));
        guasti.slot.insert(0, s2);
    }
    assert!(guasti.check().is_err(), "doppi: rifiutati");
    assert_eq!(guasti.open_with_keyring(s, &mk, kr.id).unwrap(), dek, "si prova anche il secondo");
    assert_eq!(guasti.open_as_user(s, bruno, &bk).unwrap(), dek);
    assert_eq!(guasti.open_with_password(s, "password dello spazio").unwrap(), dek);
    assert!(matches!(guasti.open_with_password(s, "sbagliata"), Err(CryptoError::WrongPassword)));
    // Slot di persone diverse, o di tipi sconosciuti, non sono doppi.
    let mut altri = slots.clone();
    altri.add_user(s, &dek, Uuid::now_v7(), UserKeys::generate().public()).unwrap();
    let mut ignoto = altri.slot[0].clone();
    ignoto.tipo = "futuro".into();
    altri.slot.push(ignoto.clone());
    altri.slot.push(ignoto);
    altri.check().unwrap();
}

/// Hybrid signatures (Ed25519 + ML-DSA, [`SigningKey`]): deterministic, verified against the
/// usage and the key, and invalidated by damage to either half — including a signature made of
/// the Ed25519 half of one signature and the ML-DSA half of another.
#[test]
fn firme_ibride() {
    use crate::{SigningKey, SigningPublicKey, SIGNATURE_LEN, SIGNING_PUBLIC_LEN};
    let (kr, mk, _) = Keyring::create("una frase abbastanza lunga").unwrap();
    // La stessa chiave principale dà la stessa chiave di firma (su ogni computer).
    let a = SigningKey::from_master(&mk);
    let mk2 = kr.unlock("una frase abbastanza lunga").unwrap();
    assert_eq!(SigningKey::from_master(&mk2).public(), a.public());
    let pubkey = a.public();
    assert_eq!(pubkey.bytes().len(), SIGNING_PUBLIC_LEN);
    assert_eq!(SigningPublicKey::from_bytes(pubkey.bytes()).unwrap(), pubkey);
    assert!(SigningPublicKey::from_bytes(&pubkey.bytes()[1..]).is_err());

    let sig = a.sign("versione", b"objects/x.json");
    assert_eq!(sig.len(), SIGNATURE_LEN);
    assert!(pubkey.verify("versione", b"objects/x.json", &sig));
    // Firma deterministica: la stessa per gli stessi dati.
    assert_eq!(a.sign("versione", b"objects/x.json"), sig);
    // Dati, uso o chiave diversi: non vale.
    assert!(!pubkey.verify("versione", b"objects/y.json", &sig));
    assert!(!pubkey.verify("registro", b"objects/x.json", &sig));
    let (_, other, _) = Keyring::create("un'altra frase lunga lunga").unwrap();
    let b = SigningKey::from_master(&other);
    assert_ne!(b.public(), pubkey);
    assert_ne!(b.public().fingerprint(), pubkey.fingerprint());
    assert!(!b.public().verify("versione", b"objects/x.json", &sig));
    // Basta rovinare una delle due parti (Ed25519 o ML-DSA) perché non valga.
    for i in [3, 64 + 100, SIGNATURE_LEN - 1] {
        let mut bad = sig.clone();
        bad[i] ^= 1;
        assert!(!pubkey.verify("versione", b"objects/x.json", &bad), "byte {i}");
    }
    // Ibrida davvero: la parte Ed25519 di una firma con la parte ML-DSA di un'altra no.
    let other_sig = b.sign("versione", b"objects/x.json");
    let mut mixed = sig[..64].to_vec();
    mixed.extend_from_slice(&other_sig[64..]);
    assert!(!pubkey.verify("versione", b"objects/x.json", &mixed));
    assert!(!pubkey.verify("versione", b"objects/x.json", &sig[..100]));
}

/// How much signing and verifying costs, as a throughput benchmark. Run with
/// `cargo test --release -p cs-crypto misura_firme -- --ignored --nocapture`.
#[test]
#[ignore]
fn misura_firme() {
    let k = crate::SigningKey::from_seed(&[3u8; 64]);
    let p = k.public();
    let n = 200;
    let t = std::time::Instant::now();
    let sigs: Vec<_> = (0..n).map(|i| k.sign("versione", format!("objects/{i}.json").as_bytes())).collect();
    let sign = t.elapsed() / n;
    let t = std::time::Instant::now();
    for (i, s) in sigs.iter().enumerate() {
        assert!(p.verify("versione", format!("objects/{i}.json").as_bytes(), s));
    }
    println!("firma {:?}, verifica {:?}", sign, t.elapsed() / n);
}
