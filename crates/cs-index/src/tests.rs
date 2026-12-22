use super::*;
use cs_model::{new_id, Block, Mark, RelTarget, Segment};
use serde_json::json;

/// The file hash of an object.
///
/// Computes [`FileHash::of`] over the object's serialized file bytes, so the index can be
/// populated exactly as the store's sync would. Panic-free for any prepared object.
fn hash_of(o: &Object) -> FileHash {
    FileHash::of(&o.to_file_bytes())
}

/// A `personaggio` object with the given name.
///
/// Also `prepare()`s it, so it carries an id and valid hashes; panics if the preparation
/// fails.
fn personaggio(nome: &str) -> Object {
    let mut o = Object::with_body("personaggio");
    o.fields.insert("nome".into(), json!(nome));
    o.prepare().unwrap();
    o
}

/// A `scena` object with the given title, a heading and a paragraph mentioning `anna`.
///
/// The body references `anna` as a relative target and mentions her by name — both are
/// relied on by the backlink tests. Panics if the preparation fails.
fn scena(titolo: &str, anna: Uuid) -> Object {
    let mut o = Object::with_body("scena");
    o.fields.insert("titolo".into(), json!(titolo));
    o.rel.insert("personaggi".into(), vec![RelTarget::Id(anna)]);
    o.body = Some(vec![
        Block::heading(2, vec![Segment::text("Il rifugio")]),
        Block::paragraph(vec![
            Segment::text("Quando "),
            Segment::reference(anna, "Anna"),
            Segment::text(" entrò, il fuoco era "),
            Segment::marked("già spento", vec![Mark::Em]),
            Segment::text("."),
        ]),
    ]);
    o.prepare().unwrap();
    o
}

/// Indexes an object in a space.
///
/// Uses the object's own file hash ([`hash_of`]); panics if the insertion fails.
fn add(index: &mut Index, space: Uuid, o: &Object) {
    index.index_object(space, o, hash_of(o), None).unwrap();
}

/// Backlinks come from both mentions and relations, and outgoing links resolve the target title.
#[test]
fn backlink_da_menzione_e_da_relazione() {
    let mut idx = Index::open_in_memory().unwrap();
    let space = new_id();
    let anna = personaggio("Anna");
    let s = scena("L'arrivo", anna.id);
    add(&mut idx, space, &anna);
    add(&mut idx, space, &s);

    let b = idx.backlinks(anna.id).unwrap();
    assert_eq!(b.mentions.len(), 1);
    assert_eq!(b.mentions[0].src_object, s.id);
    assert_eq!(b.mentions[0].src_title, "L'arrivo");
    assert_eq!(b.mentions[0].anchor, "Anna");
    assert_eq!(
        b.relations,
        vec![IncomingRelation { src: s.id, src_title: "L'arrivo".into(), rel: "personaggi".into() }]
    );

    let out = idx.outgoing(s.id).unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].dst_title.as_deref(), Some("Anna"));
}

/// Più legami fra gli stessi due oggetti (capi diversi) danno una sola relazione in entrata.
#[test]
fn backlink_una_volta_per_relazione_anche_con_piu_legami() {
    let mut idx = Index::open_in_memory().unwrap();
    let space = new_id();
    let anna = personaggio("Anna");
    let mut s = scena("L'arrivo", anna.id);
    let capi = |da: &str| cs_model::Anchors { da: Some(da.into()), a: None };
    s.rel.insert(
        "personaggi".into(),
        vec![
            RelTarget::Id(anna.id),
            RelTarget::build(anna.id, capi("bm1"), Default::default()),
            RelTarget::build(anna.id, capi("bm2"), Default::default()),
        ],
    );
    s.prepare().unwrap();
    add(&mut idx, space, &anna);
    add(&mut idx, space, &s);
    let b = idx.backlinks(anna.id).unwrap();
    assert_eq!(
        b.relations,
        vec![IncomingRelation { src: s.id, src_title: "L'arrivo".into(), rel: "personaggi".into() }]
    );
}

/// Re-indexing an object replaces its rows: stale backlinks disappear and removals are idempotent.
#[test]
fn reindicizzare_sostituisce_le_righe() {
    let mut idx = Index::open_in_memory().unwrap();
    let space = new_id();
    let anna = personaggio("Anna");
    let mut s = scena("L'arrivo", anna.id);
    add(&mut idx, space, &s);
    s.body = Some(vec![Block::paragraph(vec![Segment::text("Nessuno.")])]);
    s.rel.clear();
    s.prepare().unwrap();
    add(&mut idx, space, &s);
    assert_eq!(idx.backlinks(anna.id).unwrap(), Backlinks::default());
    assert_eq!(idx.block_hashes(s.id).unwrap(), s.block_hashes());
    assert!(idx.remove_object(s.id).unwrap());
    assert!(idx.object(s.id).unwrap().is_none());
    assert!(!idx.remove_object(s.id).unwrap());
}

/// Backlinks point at a specific block and follow the aliases of absorbed objects.
#[test]
fn backlink_verso_un_blocco_e_attraverso_un_alias() {
    let mut idx = Index::open_in_memory().unwrap();
    let space = new_id();
    let target = scena("Bersaglio", new_id());
    let block_id = target.body.as_ref().unwrap()[1].id;
    let assorbito = new_id();

    let mut nota = Object::with_body("appunto");
    nota.body = Some(vec![Block::paragraph(vec![
        Segment::reference(block_id, "quel paragrafo"),
        Segment::text(" e "),
        Segment::reference(assorbito, "quello unito"),
    ])]);
    nota.prepare().unwrap();
    add(&mut idx, space, &target);
    add(&mut idx, space, &nota);

    let broken_from_nota =
        |idx: &Index| idx.broken_refs(space).unwrap().into_iter().filter(|b| b.src_object == nota.id).count();
    assert_eq!(idx.backlinks(target.id).unwrap().mentions.len(), 1);
    assert_eq!(broken_from_nota(&idx), 1);

    idx.add_block_alias(assorbito, block_id).unwrap();
    assert_eq!(idx.backlinks(target.id).unwrap().mentions.len(), 2);
    assert_eq!(broken_from_nota(&idx), 0);
}

/// The tree keeps roots and children in the desired order, independent of creation order.
#[test]
fn albero_con_radici_e_figli_in_ordine() {
    let mut idx = Index::open_in_memory().unwrap();
    let space = new_id();
    let c1 = personaggio("Capitolo 1");
    let c2 = personaggio("Capitolo 2");
    let mut libro = Object::new("progetto");
    libro.fields.insert("titolo".into(), json!("Il rifugio"));
    // Ordine voluto diverso dall'ordine di creazione.
    libro.rel.insert(REL_CHILDREN.into(), vec![RelTarget::Id(c2.id), RelTarget::Id(c1.id)]);
    libro.prepare().unwrap();
    let appunto = personaggio("Appunto sciolto");
    for o in [&c1, &c2, &libro, &appunto] {
        add(&mut idx, space, o);
    }

    let roots = idx.children(space, None).unwrap();
    let titles: Vec<_> = roots.iter().map(|n| n.info.title.as_str()).collect();
    assert_eq!(titles, vec!["Il rifugio", "Appunto sciolto"]);
    assert!(roots[0].has_children);
    assert!(!roots[1].has_children);

    let kids = idx.children(space, Some(libro.id)).unwrap();
    let titles: Vec<_> = kids.iter().map(|n| n.info.title.as_str()).collect();
    assert_eq!(titles, vec!["Capitolo 2", "Capitolo 1"]);
    assert_eq!(idx.parent_of(c1.id).unwrap(), Some(libro.id));
}

/// Search ignores accents, uses prefixes, indexes titles, and tolerates the user's operators.
#[test]
fn ricerca_ignora_accenti_e_usa_i_prefissi() {
    let mut idx = Index::open_in_memory().unwrap();
    let space = new_id();
    let anna = personaggio("Anna");
    let s = scena("L'arrivo", anna.id);
    add(&mut idx, space, &anna);
    add(&mut idx, space, &s);

    let hits = idx.search(space, "entro", 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].object, s.id);
    assert_eq!(hits[0].title, "L'arrivo");
    assert!(hits[0].snippet.contains("**entrò**"), "{}", hits[0].snippet);

    assert_eq!(idx.search(space, "rifu", 10).unwrap().len(), 1);
    // Il titolo è indicizzato, senza blocco.
    let by_title = idx.search(space, "arrivo", 10).unwrap();
    assert_eq!(by_title[0].block, None);
    // Le virgolette e gli operatori dell'utente non rompono la query.
    assert!(idx.search(space, "\"fuoco OR", 10).is_ok());
    assert!(idx.search(space, "   ", 10).unwrap().is_empty());
    // Altri spazi non vedono nulla.
    assert!(idx.search(new_id(), "entro", 10).unwrap().is_empty());
}

/// A document yields a single result even when the word appears many times.
#[test]
fn un_risultato_per_documento() {
    let mut idx = Index::open_in_memory().unwrap();
    let space = new_id();
    // Un documento con la parola in 40 paragrafi, un altro in uno solo.
    let mut tanti = Object::with_body("capitolo");
    tanti.fields.insert("titolo".into(), json!("Il conciatore"));
    tanti.body = Some((0..40).map(|i| Block::paragraph(vec![Segment::text(format!("La pelle numero {i}, conciata."))])).collect());
    tanti.prepare().unwrap();
    let mut uno = Object::with_body("capitolo");
    uno.fields.insert("titolo".into(), json!("Stella rossa"));
    uno.body = Some(vec![
        Block::paragraph(vec![Segment::text("Il vento sul passo.")]),
        Block::paragraph(vec![Segment::text("Aveva la pelle bruciata dal sole.")]),
    ]);
    uno.prepare().unwrap();
    add(&mut idx, space, &tanti);
    add(&mut idx, space, &uno);

    let hits = idx.search(space, "pelle", 30).unwrap();
    assert_eq!(hits.len(), 2, "tutti e due i documenti: {hits:?}");
    let t = hits.iter().find(|h| h.object == tanti.id).unwrap();
    assert_eq!(t.occorrenze, 40);
    assert_eq!(t.altri.len(), MAX_ESTRATTI);
    let u = hits.iter().find(|h| h.object == uno.id).unwrap();
    assert_eq!(u.occorrenze, 1);
    assert_eq!(u.block, Some(uno.body.as_ref().unwrap()[1].id), "il blocco giusto, per arrivarci");
    assert!(u.snippet.contains("**pelle**"), "{}", u.snippet);
    // Titolo e testo: un solo risultato, che porta al testo.
    let hits = idx.search(space, "stella", 30).unwrap();
    assert_eq!(hits.len(), 1);
    // Il limite conta i documenti.
    assert_eq!(idx.search(space, "pelle", 1).unwrap().len(), 1);
}

/// Syncing with the store indexes, updates, reports broken files and removes deleted ones.
#[test]
fn sincronizzazione_con_i_file() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let space = new_id();
    store.create_space(space).unwrap();
    let mut anna = personaggio("Anna");
    let mut s = scena("L'arrivo", anna.id);
    store.write_object(space, &mut anna).unwrap();
    store.write_object(space, &mut s).unwrap();

    let mut idx = Index::open_in_memory().unwrap();
    let r = idx.sync_all(&store).unwrap();
    assert_eq!(r.indexed.len(), 2);

    let r = idx.sync_all(&store).unwrap();
    assert_eq!((r.indexed.len(), r.unchanged), (0, 2));

    // Modifica fatta fuori dall'app.
    anna.fields.insert("nome".into(), json!("Anna Rossi"));
    store.write_object(space, &mut anna).unwrap();
    let r = idx.sync_space(&store, space).unwrap();
    assert_eq!(r.indexed, vec![anna.id]);
    assert_eq!(idx.object(anna.id).unwrap().unwrap().title, "Anna Rossi");

    // File rovinato: segnalato e tolto dalla cache.
    std::fs::write(store.object_path(space, anna.id), "{ non json").unwrap();
    let r = idx.sync_space(&store, space).unwrap();
    assert_eq!(r.errors.len(), 1);
    assert!(idx.object(anna.id).unwrap().is_none());

    // File eliminato.
    store.delete_object(space, s.id).unwrap();
    let r = idx.sync_space(&store, space).unwrap();
    assert_eq!(r.removed, vec![s.id]);

    // Spazio scomparso.
    std::fs::remove_file(store.object_path(space, anna.id)).unwrap();
    let mut b = personaggio("Bruno");
    store.write_object(space, &mut b).unwrap();
    idx.sync_all(&store).unwrap();
    std::fs::remove_dir_all(store.space_dir(space)).unwrap();
    let r = idx.sync_all(&store).unwrap();
    assert_eq!(r.removed, vec![b.id]);
}

/// A different cache version forces a full rebuild.
#[test]
fn versione_della_cache_diversa_forza_la_ricostruzione() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cache.db");
    let space = new_id();
    {
        let (mut idx, fresh) = Index::open(&path).unwrap();
        assert!(fresh);
        add(&mut idx, space, &personaggio("Anna"));
    }
    {
        let (idx, fresh) = Index::open(&path).unwrap();
        assert!(!fresh);
        assert_eq!(idx.children(space, None).unwrap().len(), 1);
        idx.conn.execute("UPDATE meta SET value = '0' WHERE key = 'version'", []).unwrap();
    }
    let (idx, fresh) = Index::open(&path).unwrap();
    assert!(fresh);
    assert!(idx.children(space, None).unwrap().is_empty());
}

/// Syncing a single object reports the indexed / unchanged / removed states.
#[test]
fn sincronizzazione_di_un_solo_oggetto() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let space = new_id();
    store.create_space(space).unwrap();
    let mut idx = Index::open_in_memory().unwrap();
    let mut a = personaggio("Anna");
    store.write_object(space, &mut a).unwrap();
    assert_eq!(idx.sync_object(&store, space, a.id).unwrap(), ObjectSync::Indexed);
    assert_eq!(idx.sync_object(&store, space, a.id).unwrap(), ObjectSync::Unchanged);
    store.delete_object(space, a.id).unwrap();
    assert_eq!(idx.sync_object(&store, space, a.id).unwrap(), ObjectSync::Removed);
    assert_eq!(idx.sync_object(&store, space, a.id).unwrap(), ObjectSync::Unchanged);
}

/// Objects are listed by type and both object and block ids resolve.
#[test]
fn oggetti_per_tipo_e_risoluzione_degli_id() {
    let mut idx = Index::open_in_memory().unwrap();
    let space = new_id();
    let anna = personaggio("Anna");
    let bruno = personaggio("bruno");
    let s = scena("L'arrivo", anna.id);
    for o in [&bruno, &s, &anna] {
        add(&mut idx, space, o);
    }
    let all: Vec<_> = idx.objects_in_space(space).unwrap().into_iter().map(|o| o.title).collect();
    assert_eq!(all, vec!["Anna", "bruno", "L'arrivo"]);

    let block = s.body.as_ref().unwrap()[1].id;
    assert_eq!(idx.resolve(s.id).unwrap(), Some((s.id, None)));
    assert_eq!(idx.resolve(block).unwrap(), Some((s.id, Some(block))));
    let old = new_id();
    idx.add_block_alias(old, block).unwrap();
    assert_eq!(idx.resolve(old).unwrap(), Some((s.id, Some(block))));
    assert_eq!(idx.resolve(new_id()).unwrap(), None);
}

/// Aliases are found like the title when searching.
#[test]
fn gli_alias_si_trovano_come_il_titolo() {
    let mut idx = Index::open_in_memory().unwrap();
    let space = new_id();
    let mut john = personaggio("John Smith");
    john.fields.insert("alias".into(), serde_json::json!("John; il signor Smith, John"));
    add(&mut idx, space, &john);
    let hits = idx.search(space, "signor", 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].title, "John Smith");
    assert_eq!(hits[0].block, None, "corrispondenza nel nome, non nel testo");
    assert_eq!(hits[0].aliases, vec!["John", "il signor Smith"]);
}

/// A missing file of an object that moved to another space leaves the cache unchanged.
#[test]
fn file_sparito_di_un_oggetto_passato_ad_altro_spazio() {
    let dir = tempfile::tempdir().unwrap();
    let store = cs_store::Store::open(dir.path()).unwrap();
    let mut idx = Index::open_in_memory().unwrap();
    let (a, b) = (new_id(), new_id());
    let mut o = personaggio("Anna");
    store.write_object(b, &mut o).unwrap();
    add(&mut idx, b, &o);
    // Il file nello spazio `a` non c'è (è stato spostato in `b`): la cache non cambia.
    assert_eq!(idx.sync_object(&store, a, o.id).unwrap(), ObjectSync::Unchanged);
    assert_eq!(idx.space_of(o.id).unwrap(), Some(b));
}

// --- spazi cifrati (fase 10.5) -----------------------------------------------------------

/// A folder with one clear and one encrypted (open) space, and the cache on file.
///
/// Creates a keyring, a sealed space with its slots under the master key, and writes both
/// `SpaceMeta` entries. Returns the temp dir (kept alive), the store, the two space ids and
/// the data-encryption key of the sealed space.
fn cifrato() -> (tempfile::TempDir, Store, Uuid, Uuid, cs_crypto::SpaceKey) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let (_kr, mk, _) = cs_crypto::Keyring::create("pw").unwrap();
    let (plain, sealed) = (Uuid::now_v7(), Uuid::now_v7());
    let (slots, dek) = cs_crypto::SpaceSlots::create(sealed, &mk, Uuid::now_v7());
    store.unlock_space(sealed, dek.clone());
    for (id, c) in [(plain, None), (sealed, Some(cs_store::SpaceCrypt { slots, nome: None, ai: None }))] {
        store
            .write_space_meta(&cs_store::SpaceMeta {
                format: 1,
                id,
                name: "x".into(),
                owner: Uuid::nil(),
                root_order: vec![],
                kind: cs_store::SpaceKind::Normal,
                trash: vec![],
                members: vec![],
                grants: vec![],
                ai: Default::default(),
                cifratura: c,
            })
            .unwrap();
    }
    (dir, store, plain, sealed, dek)
}

/// All the files under `dir` whose contents contain `needle`.
///
/// Recurses into subdirectories and answers with the paths (as strings) of the matching
/// files; used by the tests to prove that nothing of a sealed space lands in clear text on
/// disk. Panics on any read error.
fn grep_dir(dir: &std::path::Path, needle: &str) -> Vec<String> {
    let mut hits = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            hits.extend(grep_dir(&p, needle));
        } else if std::fs::read(&p).unwrap().windows(needle.len()).any(|w| w == needle.as_bytes()) {
            hits.push(p.display().to_string());
        }
    }
    hits
}

/// The cache of encrypted spaces stays in memory: on disk nothing is stored in clear text.
#[test]
fn cache_degli_spazi_cifrati_in_memoria() {
    let (dir, store, plain, sealed, dek) = cifrato();
    let anna = personaggio("Anna Lisetta");
    let mut segreta = scena("La grotta segreta", anna.id);
    let mut chiara = scena("Il prato aperto", anna.id);
    let mut anna_s = anna.clone();
    store.write_object(sealed, &mut anna_s).unwrap();
    store.write_object(sealed, &mut segreta).unwrap();
    store.write_object(plain, &mut chiara).unwrap();

    let path = dir.path().join("cache.db");
    let (mut idx, _) = Index::open(&path).unwrap();
    idx.sync_all(&store).unwrap();
    // Tutto si trova, da tutti e due gli spazi.
    assert_eq!(idx.search(sealed, "grotta", 10).unwrap().len(), 1);
    assert_eq!(idx.search(plain, "prato", 10).unwrap().len(), 1);
    assert_eq!(idx.object(segreta.id).unwrap().unwrap().title, "La grotta segreta");
    assert_eq!(idx.children(sealed, None).unwrap().len(), 2);
    assert_eq!(idx.backlinks(anna.id).unwrap().mentions.len(), 2, "menzioni da tutti e due gli spazi");
    assert_eq!(idx.sealed_spaces(), vec![sealed]);
    // Su disco (cache.db e il suo WAL) niente dello spazio cifrato.
    drop(idx);
    for secret in ["grotta", "Lisetta", "spento"] {
        let hits: Vec<_> = grep_dir(dir.path(), secret).into_iter().filter(|p| !p.contains("/spaces/")).collect();
        if secret == "spento" {
            // «spento» c'è anche nella scena in chiaro: in cache.db sì, ma non per la grotta.
            continue;
        }
        assert!(hits.is_empty(), "«{secret}» in chiaro in {hits:?}");
    }
    assert!(!grep_dir(dir.path(), "prato").is_empty(), "lo spazio in chiaro è in cache.db");

    // Riaperta: lo spazio cifrato bloccato non c'è (e non dà errori).
    let fresh = Store::open(dir.path()).unwrap();
    let (mut idx, _) = Index::open(&path).unwrap();
    let report = idx.sync_all(&fresh).unwrap();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert!(idx.object(segreta.id).unwrap().is_none());
    assert_eq!(idx.search(plain, "prato", 10).unwrap().len(), 1);

    // Sbloccato: si ricostruisce; l'istantanea riapre senza rileggere i file.
    fresh.unlock_space(sealed, dek.clone());
    idx.attach_sealed(sealed, None).unwrap();
    let r = idx.sync_space(&fresh, sealed).unwrap();
    assert_eq!(r.indexed.len(), 2);
    let snap = idx.sealed_snapshot(sealed).unwrap().unwrap();
    assert!(idx.detach_sealed(sealed));
    assert!(idx.object(segreta.id).unwrap().is_none(), "bloccato: sparito dalla cache");
    assert!(idx.attach_sealed(sealed, Some(&snap)).unwrap(), "istantanea valida");
    let r = idx.sync_space(&fresh, sealed).unwrap();
    assert_eq!((r.indexed.len(), r.unchanged), (0, 2), "niente da rileggere");
    assert_eq!(idx.search(sealed, "grotta", 10).unwrap().len(), 1);
    // Un'istantanea rovinata: si riparte vuota.
    assert!(!idx.attach_sealed(sealed, Some(b"rovinata")).unwrap());
    assert_eq!(idx.sync_space(&fresh, sealed).unwrap().indexed.len(), 2);
}

/// Cost of opening an encrypted space of 5000 objects: rebuilding the cache (A) or starting
/// from the snapshot (B). Run with `cargo test --release -p cs-index misura -- --ignored --nocapture`
#[test]
#[ignore]
fn misura_cache_cifrata() {
    let (_dir, store, _plain, sealed, dek) = cifrato();
    let anna = personaggio("Anna");
    let t = std::time::Instant::now();
    let mut words = 0;
    for i in 0..5000 {
        let mut o = scena(&format!("Scena {i}"), anna.id);
        let text = format!("Paragrafo {i} con un po' di testo per fare peso, come in un capitolo vero. ").repeat(12);
        o.body.as_mut().unwrap().push(Block::paragraph(vec![Segment::text(text.clone())]));
        words += text.split_whitespace().count();
        store.write_object_deferred(sealed, &mut o).unwrap();
    }
    println!("scrittura cifrata di 5000 oggetti ({words} parole): {:?}", t.elapsed());
    let fresh = Store::open(store.root()).unwrap();
    fresh.unlock_space(sealed, dek);
    let mut idx = Index::open_in_memory().unwrap();
    let t = std::time::Instant::now();
    idx.attach_sealed(sealed, None).unwrap();
    idx.sync_space(&fresh, sealed).unwrap();
    println!("A, ricostruzione: {:?}", t.elapsed());
    let snap = idx.sealed_snapshot(sealed).unwrap().unwrap();
    let keys = fresh.with_space_keys(sealed, |k| k.indice.clone()).unwrap();
    let at = cs_crypto::aad(sealed, None, "indice");
    let t = std::time::Instant::now();
    let blob = cs_crypto::seal_blob(&keys, &at, &snap);
    println!("istantanea: {} MB, cifrata in {:?}", snap.len() / 1_000_000, t.elapsed());
    idx.detach_sealed(sealed);
    let t = std::time::Instant::now();
    let plain = cs_crypto::open_blob(&keys, &at, &blob).unwrap();
    idx.attach_sealed(sealed, Some(&plain)).unwrap();
    let r = idx.sync_space(&fresh, sealed).unwrap();
    println!("B, istantanea e controllo dei file: {:?} ({} invariati)", t.elapsed(), r.unchanged);
}

/// I legami entranti restano uno per legame, con i capi come stanno nel file del proprietario.
#[test]
fn legami_entranti_con_capi() {
    let mut idx = Index::open_in_memory().unwrap();
    let space = new_id();
    let b = personaggio("B");
    let mut a = Object::with_body("scena");
    a.fields.insert("titolo".into(), json!("A"));
    let da = |s: &str| Anchors { da: Some(s.into()), a: None };
    a.rel.insert(
        "cita".into(),
        vec![
            RelTarget::build(b.id, da("bm1"), Default::default()),
            RelTarget::build(b.id, da("bm2"), Default::default()),
            RelTarget::Id(b.id),
        ],
    );
    a.prepare().unwrap();
    add(&mut idx, space, &b);
    add(&mut idx, space, &a);

    let v = idx.incoming(b.id, "cita").unwrap();
    assert_eq!(v, vec![(a.id, da("bm1")), (a.id, da("bm2")), (a.id, Anchors::default())]);
    assert!(idx.incoming(b.id, "altra").unwrap().is_empty());
}
