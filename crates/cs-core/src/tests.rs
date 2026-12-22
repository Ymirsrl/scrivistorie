use super::*;
use cs_model::{BlockKind, RelTarget, Segment};
use cs_schema::Cardinality;
use serde_json::json;

/// A ready-made test environment: a temp folder (kept alive by `_dir`), a `Core` opened with
/// an `AllowAll` authorizer, a local actor and a fresh normal space.
struct Env {
    /// The temp folder backing the store; `TempDir` deletes it when `Env` is dropped.
    _dir: tempfile::TempDir,
    /// The core under test, shared behind an `Arc` as in the app.
    core: Arc<Core>,
    /// The local actor that performs the calls on `core`.
    me: Actor,
    /// The fresh space created by [`env`].
    space: Uuid,
}

/// Builds a test environment: a temp dir, a `Core` with `AllowAll`, a local actor and a fresh
/// space. Panics on any store error (the tests expect the setup to succeed).
fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path(), Box::new(AllowAll)).unwrap();
    let me = Actor::local();
    let space = core.create_space(&me, "Il rifugio").unwrap().id;
    Env { _dir: dir, core, me, space }
}

/// Builds a `NewObject` request with the given type, a title in the `titolo` field and an
/// optional parent; the request has `has_body` set and no body, so most tests add the text
/// with `apply_ops` afterwards.
fn new(type_key: &str, titolo: &str, parent: Option<Uuid>) -> NewObject {
    NewObject {
        type_key: type_key.into(),
        parent,
        position: None,
        fields: [("titolo".to_string(), json!(titolo))].into_iter().collect(),
        body: None,
        has_body: true,
    }
}

/// The titles of the given tree nodes, in their order.
fn titles(nodes: &[cs_index::TreeNode]) -> Vec<String> {
    nodes.iter().map(|n| n.info.title.clone()).collect()
}

/// Spaces are listed with the trash space last; a blank name and unknown requests fail with
/// `CoreError::Invalid` / `CoreError::NotFound`.
#[test]
fn spazi() {
    let e = env();
    let spaces = e.core.list_spaces(&e.me).unwrap();
    assert_eq!(spaces.len(), 2);
    assert_eq!(spaces[0].name, "Il rifugio");
    assert_eq!(
        (spaces[1].name.as_str(), spaces[1].kind),
        ("Cestino", SpaceKind::Trash),
        "il cestino in fondo"
    );
    assert!(matches!(e.core.create_space(&e.me, "  "), Err(CoreError::Invalid(_))));
    assert!(matches!(e.core.tree(&e.me, cs_model::new_id(), None), Err(CoreError::NotFound(_))));
}

/// Creating, moving and deleting objects updates the tree, prevents cycles and reorders
/// siblings; deleting a parent promotes its children to top level.
#[test]
fn albero_creazione_spostamento_eliminazione() {
    let e = env();
    let (c, s) = (&e.core, e.space);
    let libro = c.create_object(&e.me, s, new("progetto", "Il rifugio", None)).unwrap().object.id;
    let c1 = c.create_object(&e.me, s, new("capitolo", "Capitolo 1", Some(libro))).unwrap().object.id;
    let c2 = c.create_object(&e.me, s, new("capitolo", "Capitolo 2", Some(libro))).unwrap().object.id;
    let mut primo = new("capitolo", "Prologo", Some(libro));
    primo.position = Some(0);
    c.create_object(&e.me, s, primo).unwrap();
    let sc = c.create_object(&e.me, s, new("scena", "Scena 1", Some(c1))).unwrap().object.id;

    assert_eq!(titles(&c.tree(&e.me, s, None).unwrap()), vec!["Il rifugio"]);
    assert_eq!(titles(&c.tree(&e.me, s, Some(libro)).unwrap()), vec!["Prologo", "Capitolo 1", "Capitolo 2"]);
    // Gli antenati, dal primo livello al genitore («Nell'albero»).
    assert_eq!(c.ancestors(&e.me, s, sc).unwrap(), vec![libro, c1]);
    assert!(c.ancestors(&e.me, s, libro).unwrap().is_empty());

    // Sposta la scena nel capitolo 2, poi prova a creare un ciclo.
    c.move_object(&e.me, s, sc, Some(c2), None).unwrap();
    assert!(c.tree(&e.me, s, Some(c1)).unwrap().is_empty());
    assert_eq!(titles(&c.tree(&e.me, s, Some(c2)).unwrap()), vec!["Scena 1"]);
    assert!(matches!(c.move_object(&e.me, s, libro, Some(sc), None), Err(CoreError::Invalid(_))));

    // Riordina dentro lo stesso genitore.
    c.move_object(&e.me, s, c2, Some(libro), Some(0)).unwrap();
    assert_eq!(titles(&c.tree(&e.me, s, Some(libro)).unwrap()), vec!["Capitolo 2", "Prologo", "Capitolo 1"]);

    // Eliminare il capitolo 2 rende la scena un oggetto di primo livello.
    c.delete_object(&e.me, s, c2).unwrap();
    assert_eq!(titles(&c.tree(&e.me, s, Some(libro)).unwrap()), vec!["Prologo", "Capitolo 1"]);
    assert_eq!(titles(&c.tree(&e.me, s, None).unwrap()), vec!["Il rifugio", "Scena 1"]);
    assert!(matches!(c.get_object(&e.me, s, c2), Err(CoreError::NotFound(_))));
}

/// Stale updates conflict with the current version (exposing the latest hash), backlinks
/// follow mentions after edits/removals, events are published in order, and the file on disk
/// carries a date while the author stays unset when the app is not linked.
#[test]
fn operazioni_conflitti_e_backlink() {
    let e = env();
    let (c, s) = (&e.core, e.space);
    let mut rx = c.subscribe();
    let anna = c.create_object(&e.me, s, new("personaggio", "Anna", None)).unwrap().object.id;
    let view = c.create_object(&e.me, s, new("scena", "L'arrivo", None)).unwrap();
    let scena = view.object.id;

    let par = Block::paragraph(vec![
        Segment::text("Quando "),
        Segment::reference(anna, "Anna"),
        Segment::text(" entrò"),
    ]);
    let pid = par.id;
    let v = c.apply_ops(&e.me, s, scena, vec![Op::InsertBlock { after: None, block: par.clone() }]).unwrap();
    let base = v.hashes[&pid];

    let b = c.backlinks(&e.me, s, anna).unwrap();
    assert_eq!(b.mentions.len(), 1);
    assert_eq!(b.mentions[0].src_title, "L'arrivo");
    assert_eq!(c.search(&e.me, s, "entro", 10).unwrap().len(), 1);

    // Primo client modifica il paragrafo.
    let mut p1 = par.clone();
    p1.kind = BlockKind::Paragraph { content: vec![Segment::text("Anna entrò di corsa")] };
    let v1 = c.apply_ops(&e.me, s, scena, vec![Op::UpdateBlock { id: pid, base, block: p1 }]).unwrap();

    // Secondo client parte dalla versione vecchia: conflitto, con la versione attuale.
    let mut p2 = par.clone();
    p2.kind = BlockKind::Paragraph { content: vec![Segment::text("altro")] };
    match c.apply_ops(&e.me, s, scena, vec![Op::UpdateBlock { id: pid, base, block: p2 }]) {
        Err(CoreError::Conflict(conf)) => {
            assert_eq!(conf[0].current_hash, Some(v1.hashes[&pid]));
        }
        other => panic!("atteso un conflitto, ottenuto {other:?}"),
    }
    // La menzione è sparita insieme al vecchio testo.
    assert!(c.backlinks(&e.me, s, anna).unwrap().mentions.is_empty());

    // Il file su disco ha la data; l'autore no: l'app non collegata non firma.
    let o = c.get_object(&e.me, s, scena).unwrap().object;
    assert_eq!(o.updated_by, None);
    assert!(o.updated.unwrap().ends_with('Z'));

    // Eventi pubblicati, nell'ordine.
    let mut kinds = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        kinds.push(serde_json::to_value(&ev).unwrap()["event"].as_str().unwrap().to_owned());
    }
    assert_eq!(
        kinds,
        vec![
            "object_created",
            "tree_changed",
            "object_created",
            "tree_changed",
            "object_changed",
            "object_changed"
        ]
    );
}

/// An external change to a file produces an `ObjectChanged` event and refreshes the cache,
/// while the app's own writes (seen by the watcher) do not.
#[test]
fn modifica_esterna_genera_un_evento_e_aggiorna_la_cache() {
    let e = env();
    let (c, s) = (&e.core, e.space);
    let id = c.create_object(&e.me, s, new("appunto", "Prima", None)).unwrap().object.id;
    let mut rx = c.subscribe();

    // La scrittura dell'app stessa, vista dal watcher, non produce eventi.
    c.handle_file_change(FileChange { space: s, id });
    assert!(rx.try_recv().is_err());

    // Un editor esterno cambia il titolo.
    let path = c.store.object_path(s, id);
    let text = std::fs::read_to_string(&path).unwrap().replace("Prima", "Dopo");
    std::fs::write(&path, text).unwrap();
    c.handle_file_change(FileChange { space: s, id });
    assert!(matches!(rx.try_recv().unwrap(), Event::ObjectChanged { by: None, .. }));
    assert_eq!(titles(&c.tree(&e.me, s, None).unwrap()), vec!["Dopo"]);
}

/// With a read-only authorizer, creating a space is forbidden and only the app-made trash
/// space is listed.
#[test]
fn permessi_negati() {
    /// An authorizer that allows only the `SpaceRead` permission, for the denied-permissions
    /// test.
    struct ReadOnly;
    impl Authorizer for ReadOnly {
        /// Reports to the caller that this authorizer does not use roles.
        fn uses_roles(&self) -> bool {
            false
        }
        /// Allows only the `SpaceRead` permission, whatever the actor, space and role.
        fn allows(&self, _: &Actor, _: Option<Uuid>, _: Option<Role>, p: Permission) -> bool {
            p == Permission::SpaceRead
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path(), Box::new(ReadOnly)).unwrap();
    let me = Actor::local();
    assert!(matches!(core.create_space(&me, "x"), Err(CoreError::Forbidden)));
    // C'è solo il cestino, creato dall'app.
    let spaces = core.list_spaces(&me).unwrap();
    assert_eq!(spaces.len(), 1);
    assert_eq!(spaces[0].kind, SpaceKind::Trash);
}

/// Members and roles in a space: readers, commenters, editors and the owner each get exactly
/// what they may do (reading, comments, edits, trash, space administration, AI instructions).
#[test]
fn ruoli_negli_spazi() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path(), Box::new(Roles)).unwrap();
    let anna = Actor::user(Uuid::now_v7(), "anna", false);
    let bruno = Actor::user(Uuid::now_v7(), "bruno", false);
    let carla = Actor::user(Uuid::now_v7(), "carla", false);
    let s = core.create_space(&anna, "Romanzo").unwrap().id;
    let cap = core.create_object(&anna, s, new("capitolo", "Uno", None)).unwrap().object.id;
    // Gli altri non vedono lo spazio.
    assert!(core.list_spaces(&bruno).unwrap().iter().all(|m| m.id != s));
    assert!(matches!(core.get_object(&bruno, s, cap), Err(CoreError::Forbidden)));
    // Bruno lettore, Carla commentatrice.
    let mut rx = core.subscribe();
    core.set_members(&anna, s, vec![
        Member { user: bruno.user, role: Role::Reader },
        Member { user: carla.user, role: Role::Commenter },
    ]).unwrap();
    assert!(matches!(rx.try_recv().unwrap(), Event::SpaceMembersChanged { users, .. } if users.len() == 2));
    assert!(core.list_spaces(&bruno).unwrap().iter().any(|m| m.id == s));
    assert_eq!(core.role(&bruno, s), Some(Role::Reader));
    assert!(core.get_object(&bruno, s, cap).is_ok());
    assert!(matches!(core.rename(&bruno, s, cap, "Due"), Err(CoreError::Forbidden)));
    assert!(matches!(core.set_members(&bruno, s, vec![]), Err(CoreError::Forbidden)));
    // La commentatrice commenta, risolve ed elimina il suo commento, ma non modifica il testo.
    let block = cs_model::Block::paragraph(vec![Segment::text("testo")]);
    let bid = block.id;
    core.apply_ops(&anna, s, cap, vec![Op::InsertBlock { after: None, block }]).unwrap();
    let nc = |body: &str| NewComment {
        blocco: bid,
        da: None,
        a: None,
        citazione: None,
        in_risposta_a: None,
        body: vec![cs_model::Block::paragraph(vec![Segment::text(body)])],
    };
    assert!(matches!(core.create_comment(&bruno, s, nc("no")), Err(CoreError::Forbidden)));
    let c = core.create_comment(&carla, s, nc("bello")).unwrap().object.id;
    core.set_comment_status(&carla, s, c, "risolto").unwrap();
    assert!(matches!(core.rename(&carla, s, cap, "Due"), Err(CoreError::Forbidden)));
    let mine = core.create_comment(&anna, s, nc("grazie")).unwrap().object.id;
    assert!(matches!(core.delete_comment(&carla, s, mine), Err(CoreError::Forbidden)));
    core.delete_comment(&carla, s, c).unwrap();
    // Un editor non elimina documenti; la proprietaria sì, e l'oggetto va nel suo cestino.
    core.set_members(&anna, s, vec![Member { user: bruno.user, role: Role::Editor }]).unwrap();
    assert!(core.can_read(&bruno, s) && !core.can_read(&carla, s));
    assert!(matches!(core.trash_object(&bruno, s, cap), Err(CoreError::Forbidden)));
    core.trash_object(&anna, s, cap).unwrap();
    assert!(core.trash(&bruno).unwrap().trash.is_empty());
    assert_eq!(core.trash(&anna).unwrap().trash.len(), 1);
    assert!(matches!(core.restore_object(&bruno, cap), Err(CoreError::NotFound(_))));
    core.restore_object(&anna, cap).unwrap();
    // Ognuno vede solo il proprio cestino.
    let trashes = |a: &Actor| core.list_spaces(a).unwrap().iter().filter(|m| m.kind == SpaceKind::Trash).count();
    assert_eq!((trashes(&anna), trashes(&bruno)), (1, 1));
    // Rinominare ed eliminare lo spazio è della proprietaria.
    assert!(matches!(core.rename_space(&bruno, s, "X"), Err(CoreError::Forbidden)));
    assert!(matches!(core.delete_space(&bruno, s), Err(CoreError::Forbidden)));
    assert!(core.set_members(&anna, s, vec![Member { user: anna.user, role: Role::Editor }]).is_err());
    // Istruzioni per l'AI: le scrive la proprietaria, le legge chi usa l'AI (dall'editor in su).
    core.set_ai_instructions(&anna, s, "  Prima persona, passato remoto. ").unwrap();
    assert_eq!(core.ai_instructions(&bruno, s).unwrap(), "Prima persona, passato remoto.");
    assert!(matches!(core.set_ai_instructions(&bruno, s, "x"), Err(CoreError::Forbidden)));
    core.set_members(&anna, s, vec![Member { user: carla.user, role: Role::Commenter }]).unwrap();
    assert!(matches!(core.ai_instructions(&carla, s), Err(CoreError::Forbidden)));
}

/// Roles granted on a document are inherited by its descendants but never leak out of the
/// branch (trees, lists, searches and creation stay inside it); roles stack with the space
/// role; events for unseen documents do not arrive.
#[test]
fn ruoli_sui_documenti_ereditati() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path(), Box::new(Roles)).unwrap();
    let anna = Actor::user(Uuid::now_v7(), "anna", false);
    let bruno = Actor::user(Uuid::now_v7(), "bruno", false);
    let carla = Actor::user(Uuid::now_v7(), "carla", false);
    let s = core.create_space(&anna, "Romanzo").unwrap().id;
    let mk = |t: &str, title: &str, parent| {
        let mut n = new(t, title, None);
        n.parent = parent;
        core.create_object(&anna, s, n).unwrap().object.id
    };
    let libro = mk("libro", "Libro", None);
    let parte = mk("parte", "Parte prima", Some(libro));
    let cap = mk("capitolo", "Uno", Some(parte));
    let altro = mk("capitolo", "Due", Some(libro));
    let note = mk("nota", "Appunti", None);
    // Bruno editor della Parte prima: modifica lei e i suoi discendenti, non il resto.
    core.set_object_members(&anna, s, parte, vec![Member { user: bruno.user, role: Role::Editor }]).unwrap();
    assert!(core.can_read(&bruno, s));
    assert!(core.list_spaces(&bruno).unwrap().iter().any(|m| m.id == s));
    assert_eq!(core.role(&bruno, s), None);
    assert_eq!(core.role_on(&bruno, s, cap), Some(Role::Editor));
    assert_eq!(core.role_on(&bruno, s, libro), None);
    core.rename(&bruno, s, cap, "Uno bis").unwrap();
    assert!(matches!(core.get_object(&bruno, s, altro), Err(CoreError::Forbidden)));
    assert!(matches!(core.rename(&bruno, s, libro, "X"), Err(CoreError::Forbidden)));
    // L'albero di Bruno parte dalla Parte prima; la ricerca e l'elenco vedono solo lei e i figli.
    let roots: Vec<Uuid> = core.tree(&bruno, s, None).unwrap().iter().map(|n| n.info.id).collect();
    assert_eq!(roots, vec![parte]);
    assert_eq!(core.tree(&bruno, s, Some(parte)).unwrap().len(), 1);
    assert!(core.tree(&bruno, s, Some(libro)).is_err());
    let listed: Vec<Uuid> = core.list_objects(&bruno, s).unwrap().iter().map(|o| o.id).collect();
    assert_eq!(listed.len(), 2);
    assert!(listed.contains(&cap) && !listed.contains(&note));
    // Crea dentro la sua parte, non al primo livello.
    let mut n = new("scena", "Nuova", None);
    n.parent = Some(cap);
    let scena = core.create_object(&bruno, s, n).unwrap().object.id;
    assert_eq!(core.role_on(&bruno, s, scena), Some(Role::Editor), "anche i figli nuovi ereditano");
    assert!(matches!(core.create_object(&bruno, s, new("nota", "Mia", None)), Err(CoreError::Forbidden)));
    // Non sposta fuori dalla sua parte.
    assert!(matches!(core.move_object(&bruno, s, cap, Some(libro), None), Err(CoreError::Forbidden)));
    // Lettore dello spazio, commentatore di un documento: il più forte vale lì e sotto.
    core.set_members(&anna, s, vec![Member { user: carla.user, role: Role::Reader }]).unwrap();
    core.set_object_members(&anna, s, altro, vec![Member { user: carla.user, role: Role::Commenter }]).unwrap();
    assert_eq!(core.role_on(&carla, s, altro), Some(Role::Commenter));
    assert_eq!(core.role_on(&carla, s, cap), Some(Role::Reader));
    assert_eq!(core.tree(&carla, s, None).unwrap().len(), 2, "lettrice dello spazio: lo vede tutto");
    // Chi ha accesso al capitolo: i ruoli ereditati dalla parte.
    let acc = core.object_access(&anna, s, cap).unwrap();
    assert_eq!(acc.inherited.len(), 1);
    assert_eq!(acc.inherited[0].object, parte);
    // Solo il proprietario dà ruoli.
    assert!(matches!(core.set_object_members(&bruno, s, cap, vec![]), Err(CoreError::Forbidden)));
    // Gli eventi di documenti che Bruno non vede non gli arrivano.
    let ev_other = Event::ObjectChanged { space: s, id: note, blocks: vec![], by: None };
    let ev_mine = Event::ObjectChanged { space: s, id: cap, blocks: vec![], by: None };
    assert!(!core.event_visible(&bruno, &ev_other) && core.event_visible(&bruno, &ev_mine));
    // Tolto il ruolo, lo spazio sparisce.
    core.set_object_members(&anna, s, parte, vec![]).unwrap();
    assert!(!core.can_read(&bruno, s));
}

/// Reopening the data folder rebuilds the whole tree from the files, even when the in-memory
/// cache (and `cache.db`) is gone.
#[test]
fn riapertura_ricostruisce_dalla_cartella() {
    let dir = tempfile::tempdir().unwrap();
    let me = Actor::local();
    let space = {
        let core = Core::open(dir.path(), Box::new(AllowAll)).unwrap();
        let s = core.create_space(&me, "S").unwrap().id;
        core.create_object(&me, s, new("appunto", "Persistente", None)).unwrap();
        s
    };
    std::fs::remove_file(dir.path().join("cache.db")).unwrap();
    let core = Core::open(dir.path(), Box::new(AllowAll)).unwrap();
    assert_eq!(titles(&core.tree(&me, space, None).unwrap()), vec!["Persistente"]);
}

/// Reordering children and roots persists the order (in the parent's file or in `space.json`)
/// and new objects go to the end; deleting an object does not break the order, and moving an
/// object back to the roots takes it out of the previous order.
#[test]
fn riordino_dei_figli_e_delle_radici() {
    let e = env();
    let (c, s) = (&e.core, e.space);
    let libro = c.create_object(&e.me, s, new("progetto", "Neve", None)).unwrap().object.id;
    let ids: Vec<Uuid> = ["Uno", "Due", "Tre"]
        .iter()
        .map(|t| c.create_object(&e.me, s, new("capitolo", t, Some(libro))).unwrap().object.id)
        .collect();
    // "Tre" in testa, poi "Uno" in fondo: un solo file cambia, quello del genitore.
    c.move_object(&e.me, s, ids[2], Some(libro), Some(0)).unwrap();
    c.move_object(&e.me, s, ids[0], Some(libro), Some(2)).unwrap();
    assert_eq!(titles(&c.tree(&e.me, s, Some(libro)).unwrap()), vec!["Tre", "Due", "Uno"]);

    // Radici: di default per creazione; dopo un riordino, l'ordine sta in space.json.
    let b = c.create_object(&e.me, s, new("appunto", "B", None)).unwrap().object.id;
    let a = c.create_object(&e.me, s, new("appunto", "A", None)).unwrap().object.id;
    assert_eq!(titles(&c.tree(&e.me, s, None).unwrap()), vec!["Neve", "B", "A"]);
    c.move_object(&e.me, s, a, None, Some(0)).unwrap();
    assert_eq!(titles(&c.tree(&e.me, s, None).unwrap()), vec!["A", "Neve", "B"]);
    // Un oggetto nuovo va in coda; uno eliminato sparisce senza rompere l'ordine.
    c.create_object(&e.me, s, new("appunto", "C", None)).unwrap();
    c.delete_object(&e.me, s, b).unwrap();
    assert_eq!(titles(&c.tree(&e.me, s, None).unwrap()), vec!["A", "Neve", "C"]);
    // Spostato dentro un genitore, esce dall'ordine delle radici.
    c.move_object(&e.me, s, a, Some(libro), None).unwrap();
    assert_eq!(titles(&c.tree(&e.me, s, None).unwrap()), vec!["Neve", "C"]);
    assert!(!c.space(&e.me, s).unwrap().root_order.contains(&a));
    // E tornato al primo livello in una posizione precisa.
    c.move_object(&e.me, s, a, None, Some(1)).unwrap();
    assert_eq!(titles(&c.tree(&e.me, s, None).unwrap()), vec!["Neve", "A", "C"]);
}

/// Changing an object's type keeps the title and the text and updates the tree and the cache;
/// a blank type is rejected and two events (`object_changed`, `tree_changed`) are emitted.
#[test]
fn cambio_di_tipo() {
    let e = env();
    let (c, s) = (&e.core, e.space);
    let id = c.create_object(&e.me, s, new("progetto", "Neve", None)).unwrap().object.id;
    let par = Block::paragraph(vec![Segment::text("testo")]);
    c.apply_ops(&e.me, s, id, vec![Op::InsertBlock { after: None, block: par }]).unwrap();
    let mut rx = c.subscribe();
    let op: Op = serde_json::from_value(json!({"op": "set_type", "type": "libro"})).unwrap();
    let v = c.apply_ops(&e.me, s, id, vec![op]).unwrap();
    assert_eq!(v.object.type_key, "libro");
    // Titolo e testo restano; la cache vede il tipo nuovo.
    assert_eq!(v.object.title(), "Neve");
    assert_eq!(v.object.body.as_ref().unwrap().len(), 1);
    assert_eq!(c.tree(&e.me, s, None).unwrap()[0].info.type_key, "libro");
    let kinds: Vec<String> = std::iter::from_fn(|| rx.try_recv().ok())
        .map(|ev| serde_json::to_value(&ev).unwrap()["event"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(kinds, vec!["object_changed", "tree_changed"]);
    let vuoto = Op::SetType { type_key: " ".into() };
    assert!(matches!(c.apply_ops(&e.me, s, id, vec![vuoto]), Err(CoreError::Invalid(_))));
}

/// Collecting a project returns it in reading order, with the depth of each item, reflecting
/// a previous reorder; collecting without including the root returns only its descendants.
#[test]
fn raccolta_di_un_progetto_in_ordine_di_lettura() {
    let e = env();
    let (c, s) = (&e.core, e.space);
    let libro = c.create_object(&e.me, s, new("libro", "Neve", None)).unwrap().object.id;
    let c1 = c.create_object(&e.me, s, new("capitolo", "Uno", Some(libro))).unwrap().object.id;
    let c2 = c.create_object(&e.me, s, new("capitolo", "Due", Some(libro))).unwrap().object.id;
    c.create_object(&e.me, s, new("scena", "1a", Some(c1))).unwrap();
    c.create_object(&e.me, s, new("scena", "2a", Some(c2))).unwrap();
    c.create_object(&e.me, s, new("scena", "1b", Some(c1))).unwrap();
    c.move_object(&e.me, s, c2, Some(libro), Some(0)).unwrap();
    let got: Vec<(usize, String)> =
        c.collect(&e.me, s, libro, true).unwrap().into_iter().map(|(d, o)| (d, o.title())).collect();
    let want = [(0, "Neve"), (1, "Due"), (2, "2a"), (1, "Uno"), (2, "1a"), (2, "1b")];
    assert_eq!(got, want.map(|(d, t)| (d, t.to_owned())));
    assert_eq!(c.collect(&e.me, s, c1, false).unwrap().len(), 1);
}

/// Adding and removing relations keeps `outgoing`, backlinks, relation names and the
/// `RelationsChanged` event in sync (events name the source and its targets); relations
/// towards oneself or a nonexistent object, with a blank name, or into the tree (`figli`)
/// are rejected.
#[test]
fn collegamenti_aggiunti_e_tolti() {
    let e = env();
    let (c, s) = (&e.core, e.space);
    let scena = c.create_object(&e.me, s, new("scena", "Stazione", None)).unwrap().object.id;
    let anna = c.create_object(&e.me, s, new("personaggio", "Anna", None)).unwrap().object.id;
    let bruno = c.create_object(&e.me, s, new("personaggio", "Bruno", None)).unwrap().object.id;
    let mut rx = c.subscribe();
    let add = |t| Op::AddRelation { rel: " personaggi ".into(), target: t, da: None, a: None };
    c.apply_ops(&e.me, s, scena, vec![add(anna), add(bruno), add(anna)]).unwrap();
    let out = c.outgoing(&e.me, s, scena).unwrap();
    assert_eq!(
        out.iter().map(|r| (r.rel.as_str(), r.dst)).collect::<Vec<_>>(),
        vec![("personaggi", anna), ("personaggi", bruno)]
    );
    assert_eq!(c.backlinks(&e.me, s, anna).unwrap().relations[0].src, scena);
    assert_eq!(c.relation_names(&e.me, s).unwrap(), vec!["personaggi"]);
    // L'evento nomina la scena e i due personaggi.
    let ev = std::iter::from_fn(|| rx.try_recv().ok())
        .find_map(|ev| match ev {
            Event::RelationsChanged { ids, .. } => Some(ids),
            _ => None,
        })
        .unwrap();
    assert_eq!(ev, vec![scena, anna, bruno]);

    c.apply_ops(&e.me, s, scena, vec![Op::RemoveRelation { rel: "personaggi".into(), target: anna, da: None, a: None }])
        .unwrap();
    assert_eq!(c.outgoing(&e.me, s, scena).unwrap().len(), 1);
    c.apply_ops(&e.me, s, scena, vec![Op::RemoveRelation { rel: "personaggi".into(), target: bruno, da: None, a: None }])
        .unwrap();
    assert!(c.get_object(&e.me, s, scena).unwrap().object.rel.is_empty(), "relazione vuota tolta dal file");

    // Verso sé stesso, verso un oggetto inesistente, con un nome vuoto o verso l'albero: no.
    for op in [
        Op::AddRelation { rel: "x".into(), target: scena, da: None, a: None },
        Op::AddRelation { rel: "x".into(), target: cs_model::new_id(), da: None, a: None },
        Op::AddRelation { rel: " ".into(), target: anna, da: None, a: None },
        Op::AddRelation { rel: "figli".into(), target: anna, da: None, a: None },
    ] {
        assert!(matches!(c.apply_ops(&e.me, s, scena, vec![op]), Err(CoreError::Invalid(_))));
    }
}

/// Relation attributes are validated against the declared options and the link returns to a
/// plain id when the last attribute is removed; the attributes are visible from both sides of
/// the relation.
#[test]
fn attributi_dei_collegamenti() {
    let e = env();
    let (c, s) = (&e.core, e.space);
    let scena = c.create_object(&e.me, s, new("scena", "Stazione", None)).unwrap().object.id;
    let anna = c.create_object(&e.me, s, new("personaggio", "Anna", None)).unwrap().object.id;
    c.link(&e.me, s, scena, "personaggi", anna, Some(scena), false).unwrap();
    c.set_relation_attr(&e.me, s, scena, "personaggi", anna, "ruolo", Some(json!("protagonista"))).unwrap();
    let o = c.get_object(&e.me, s, scena).unwrap().object;
    assert!(matches!(&o.rel["personaggi"][0], RelTarget::WithAttrs(r) if r.attrs["ruolo"] == json!("protagonista")));
    // Visto dai due lati.
    let attrs = |id: Uuid| {
        c.relation_view(&e.me, s, id)
            .unwrap()
            .sections
            .into_iter()
            .find(|x| x.key == "personaggi")
            .unwrap()
            .items[0]
            .attrs
            .clone()
    };
    assert_eq!(attrs(scena)["ruolo"], json!("protagonista"));
    assert_eq!(attrs(anna)["ruolo"], json!("protagonista"));
    // Un'opzione che non c'è, un attributo che non c'è: no.
    assert!(c.set_relation_attr(&e.me, s, scena, "personaggi", anna, "ruolo", Some(json!("eroe"))).is_err());
    assert!(c.set_relation_attr(&e.me, s, scena, "personaggi", anna, "umore", Some(json!("x"))).is_err());
    // Tolto l'ultimo attributo, il collegamento torna un id semplice.
    c.set_relation_attr(&e.me, s, scena, "personaggi", anna, "ruolo", None).unwrap();
    let o = c.get_object(&e.me, s, scena).unwrap().object;
    assert_eq!(o.rel["personaggi"], vec![RelTarget::Id(anna)]);
}

/// Dynamic references follow the current title in the export (the anchor is rewritten at
/// collection time), while static references stay exactly as written.
#[test]
fn riferimenti_che_seguono_il_titolo_nell_esportazione() {
    let e = env();
    let (c, s) = (&e.core, e.space);
    let john = c.create_object(&e.me, s, new("personaggio", "John Smith", None)).unwrap().object.id;
    let scena = c.create_object(&e.me, s, new("scena", "Porto", None)).unwrap().object.id;
    let mut dinamico = cs_model::RefSegment {
        target: john,
        anchor: "John Smith".into(),
        display: cs_model::RefDisplay::Dynamic,
    };
    let statico = Segment::reference(john, "Smith");
    let par = Block::paragraph(vec![Segment::Ref(dinamico.clone()), Segment::text(" e "), statico]);
    c.apply_ops(&e.me, s, scena, vec![Op::InsertBlock { after: None, block: par }]).unwrap();
    c.apply_ops(
        &e.me,
        s,
        john,
        vec![Op::SetField { field: "titolo".into(), value: Some(json!("Jack Smith")) }],
    )
    .unwrap();
    assert_eq!(c.resolve(&e.me, s, john).unwrap().title, "Jack Smith");
    let got = c.collect(&e.me, s, scena, false).unwrap().remove(0).1;
    let BlockKind::Paragraph { content } = &got.body.as_ref().unwrap()[0].kind else { panic!() };
    dinamico.anchor = "Jack Smith".into();
    assert_eq!(content[0], Segment::Ref(dinamico), "il dinamico prende il titolo attuale");
    assert_eq!(cs_model::plain_text(content), "Jack Smith e Smith", "lo statico resta com'è");
}

/// Bulk import creates the given tree exactly once (a single `tree_changed` event), resolving
/// references among imported objects, and refuses a second import of the same ids without
/// writing anything.
#[test]
fn importazione_in_blocco() {
    let e = env();
    let (c, s) = (&e.core, e.space);
    let esistente = c.create_object(&e.me, s, new("appunto", "Già qui", None)).unwrap().object.id;
    let obj = |t: &str, title: &str| {
        let mut o = Object::with_body(t);
        o.fields.insert("titolo".into(), json!(title));
        o
    };
    let mut b = obj("appunto", "B");
    let a = obj("appunto", "A");
    // B (creato prima) va dopo A: conta l'ordine dato, non quello degli id.
    b.body = Some(vec![Block::paragraph(vec![Segment::reference(a.id, "A")])]);
    let tree = vec![
        ImportNode {
            object: obj("progetto", "Raccolta"),
            children: vec![
                ImportNode { object: a.clone(), children: vec![] },
                ImportNode { object: b, children: vec![] },
            ],
        },
        ImportNode { object: obj("appunto", "Sciolto"), children: vec![] },
    ];
    let mut rx = c.subscribe();
    assert_eq!(c.import_tree(&e.me, s, None, tree.clone()).unwrap(), 4);
    assert_eq!(titles(&c.tree(&e.me, s, None).unwrap()), vec!["Già qui", "Raccolta", "Sciolto"]);
    let raccolta = c.tree(&e.me, s, None).unwrap()[1].info.id;
    assert_eq!(titles(&c.tree(&e.me, s, Some(raccolta)).unwrap()), vec!["A", "B"]);
    assert_eq!(c.backlinks(&e.me, s, a.id).unwrap().mentions.len(), 1, "riferimento tra importati");
    let kinds: Vec<String> = std::iter::from_fn(|| rx.try_recv().ok())
        .map(|ev| serde_json::to_value(&ev).unwrap()["event"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(kinds, vec!["tree_changed"], "un solo evento");
    // Una seconda volta con gli stessi id: rifiutata senza scrivere nulla.
    assert!(matches!(c.import_tree(&e.me, s, Some(esistente), tree), Err(CoreError::Invalid(_))));
    assert!(c.tree(&e.me, s, Some(esistente)).unwrap().is_empty());
}

/// Trash, restore, purge, 30-day expiry and empty-trash behave as expected (restore keeps the
/// original parent and position or falls back to the roots), and the trash space stays the
/// same across reopens. Nothing can be written into the trash.
#[test]
fn cestino_sposta_ripristina_elimina() {
    let e = env();
    let (c, s) = (&e.core, e.space);
    let trash = c.trash(&e.me).unwrap().id;
    let libro = c.create_object(&e.me, s, new("libro", "Neve", None)).unwrap().object.id;
    let ids: Vec<Uuid> = ["Uno", "Due", "Tre"]
        .iter()
        .map(|t| c.create_object(&e.me, s, new("capitolo", t, Some(libro))).unwrap().object.id)
        .collect();
    let scena = c.create_object(&e.me, s, new("scena", "Scena", Some(ids[1]))).unwrap().object.id;

    // "Due" con la sua scena va nel cestino; il libro perde il figlio, i file si spostano.
    let entry = c.trash_object(&e.me, s, ids[1]).unwrap();
    assert_eq!((entry.from_parent, entry.position, entry.count), (Some(libro), Some(1), 2));
    assert_eq!(titles(&c.tree(&e.me, s, Some(libro)).unwrap()), vec!["Uno", "Tre"]);
    assert_eq!(titles(&c.tree(&e.me, trash, None).unwrap()), vec!["Due"]);
    assert_eq!(titles(&c.tree(&e.me, trash, Some(ids[1])).unwrap()), vec!["Scena"]);
    assert!(c.get_object(&e.me, s, scena).is_err() && c.get_object(&e.me, trash, scena).is_ok());
    // Nel cestino non si scrive.
    assert!(matches!(c.rename(&e.me, trash, ids[1], "x"), Err(CoreError::Invalid(_))));
    assert!(matches!(c.create_object(&e.me, trash, new("appunto", "x", None)), Err(CoreError::Invalid(_))));
    assert!(matches!(c.trash_object(&e.me, trash, ids[1]), Err(CoreError::Invalid(_))));

    // Ripristino: stesso genitore, stessa posizione, con la scena.
    assert_eq!(c.restore_object(&e.me, ids[1]).unwrap(), s);
    assert_eq!(titles(&c.tree(&e.me, s, Some(libro)).unwrap()), vec!["Uno", "Due", "Tre"]);
    assert_eq!(titles(&c.tree(&e.me, s, Some(ids[1])).unwrap()), vec!["Scena"]);
    assert!(c.trash(&e.me).unwrap().trash.is_empty());

    // Il genitore nel frattempo è sparito: si torna al primo livello, in fondo.
    c.trash_object(&e.me, s, ids[0]).unwrap();
    c.trash_object(&e.me, s, libro).unwrap();
    c.purge_object(&e.me, libro).unwrap();
    assert_eq!(titles(&c.tree(&e.me, trash, None).unwrap()), vec!["Uno"]);
    let altro = c.create_object(&e.me, s, new("appunto", "Altro", None)).unwrap().object.id;
    c.restore_object(&e.me, ids[0]).unwrap();
    assert_eq!(titles(&c.tree(&e.me, s, None).unwrap()), vec!["Altro", "Uno"]);
    assert!(
        c.get_object(&e.me, s, scena).is_err() && c.get_object(&e.me, trash, scena).is_err(),
        "eliminato con il libro"
    );

    // Rinomina nel campo giusto.
    c.rename(&e.me, s, altro, "Altro titolo").unwrap();
    assert_eq!(c.get_object(&e.me, s, altro).unwrap().object.fields["titolo"], json!("Altro titolo"));

    // Scadenza: dopo 30 giorni si elimina; prima no.
    c.trash_object(&e.me, s, altro).unwrap();
    let at = c.trash(&e.me).unwrap().trash[0].trashed_at;
    assert_eq!(c.purge_older_than(at).unwrap(), 0);
    assert_eq!(c.purge_older_than(at + 1).unwrap(), 1);
    assert!(c.tree(&e.me, trash, None).unwrap().is_empty());

    // Svuota.
    c.trash_object(&e.me, s, ids[0]).unwrap();
    assert_eq!(c.empty_trash(&e.me).unwrap(), 1);
    assert!(c.tree(&e.me, trash, None).unwrap().is_empty() && c.tree(&e.me, s, None).unwrap().is_empty());

    // Il cestino resta lo stesso alla riapertura.
    assert_eq!(c.trash(&e.me).unwrap().id, trash);
}

/// Renaming, deleting and restoring a space: objects go to the trash (with the space name),
/// the space is reborn with the same id and name, and other spaces are untouched; renaming a
/// blank name or deleting the trash is rejected.
#[test]
fn spazio_rinominato_eliminato_e_ripristinato() {
    let e = env();
    let (c, s) = (&e.core, e.space);
    let trash = c.trash(&e.me).unwrap().id;
    let mut rx = c.subscribe();
    c.rename_space(&e.me, s, "  Rifugio nuovo ").unwrap();
    assert_eq!(c.space(&e.me, s).unwrap().name, "Rifugio nuovo");
    assert!(matches!(c.rename_space(&e.me, s, " "), Err(CoreError::Invalid(_))));
    assert!(matches!(c.rename_space(&e.me, trash, "x"), Err(CoreError::Invalid(_))));
    assert!(matches!(c.delete_space(&e.me, trash), Err(CoreError::Invalid(_))));

    let ids: Vec<Uuid> = ["A", "B", "C"]
        .iter()
        .map(|t| c.create_object(&e.me, s, new("appunto", t, None)).unwrap().object.id)
        .collect();
    c.create_object(&e.me, s, new("scena", "Figlia di B", Some(ids[1]))).unwrap();
    // Un altro spazio resta com'è.
    let altro = c.create_space(&e.me, "Altro").unwrap().id;
    c.create_object(&e.me, altro, new("appunto", "Fuori", None)).unwrap();

    assert_eq!(c.delete_space(&e.me, s).unwrap(), 4);
    assert!(c.space(&e.me, s).is_err());
    assert!(!e._dir.path().join("spaces").join(s.to_string()).exists());
    let names: Vec<String> = c.list_spaces(&e.me).unwrap().into_iter().map(|m| m.name).collect();
    assert_eq!(names, vec!["Altro", "Cestino"]);
    let mut nel_cestino = titles(&c.tree(&e.me, trash, None).unwrap());
    nel_cestino.sort();
    assert_eq!(nel_cestino, vec!["A", "B", "C"]);
    assert!(c.trash(&e.me).unwrap().trash.iter().all(|t| t.from_space_name == "Rifugio nuovo"));
    assert_eq!(titles(&c.tree(&e.me, altro, None).unwrap()), vec!["Fuori"]);
    let evs: Vec<Event> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    assert!(evs.contains(&Event::SpaceRenamed { space: s }));
    assert_eq!(evs.last(), Some(&Event::SpaceDeleted { space: s }));

    // Ripristinando, lo spazio rinasce con lo stesso id e nome; gli altri tornano in ordine.
    assert_eq!(c.restore_object(&e.me, ids[2]).unwrap(), s);
    assert_eq!(c.space(&e.me, s).unwrap().name, "Rifugio nuovo");
    c.restore_object(&e.me, ids[0]).unwrap();
    c.restore_object(&e.me, ids[1]).unwrap();
    assert_eq!(titles(&c.tree(&e.me, s, None).unwrap()), vec!["A", "B", "C"]);
    assert_eq!(titles(&c.tree(&e.me, s, Some(ids[1])).unwrap()), vec!["Figlia di B"]);

    // Uno spazio vuoto si elimina e basta.
    let vuoto = c.create_space(&e.me, "Vuoto").unwrap().id;
    assert_eq!(c.delete_space(&e.me, vuoto).unwrap(), 0);
    assert!(c.space(&e.me, vuoto).is_err());
}

/// Images travel with their object to the trash (and back), a fresh upload is never purged,
/// and unused media is cleaned up without touching still-referenced files.
#[test]
fn immagini_caricate_spostate_col_cestino_e_pulite() {
    let e = env();
    let (c, s) = (&e.core, e.space);
    let gif = b"GIF89a\x02\x00\x03\x00\x80\x00\x00\xff\xff\xff\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";
    let info = c.put_media(&e.me, s, gif).unwrap();
    assert_eq!((info.width, info.height), (Some(2), Some(3)));
    assert!(matches!(c.put_media(&e.me, s, b"testo"), Err(CoreError::Invalid(_))));
    let name = info.src.strip_prefix("media/").unwrap().to_owned();
    assert_eq!(c.read_media(&e.me, s, &name).unwrap().1, gif);

    let mut req = new("nota", "Con immagine", None);
    req.body = Some(vec![cs_model::Block::new(BlockKind::Image(cs_model::Image {
        src: info.src.clone(),
        alt: "punto".into(),
        ..Default::default()
    }))]);
    let id = c.create_object(&e.me, s, req).unwrap().object.id;
    // Nel cestino l'immagine va con l'oggetto (copiata), e torna con il ripristino.
    let trash = c.trash(&e.me).unwrap().id;
    c.trash_object(&e.me, s, id).unwrap();
    assert!(c.read_media(&e.me, trash, &name).is_ok());
    c.restore_object(&e.me, id).unwrap();
    assert!(c.read_media(&e.me, s, &name).is_ok());

    // Pulizia: usata nello spazio resta; nel cestino non la usa più nessuno e va via.
    let future = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
    assert_eq!(c.purge_unused_media_older_than(future).unwrap(), 1);
    assert!(c.read_media(&e.me, s, &name).is_ok());
    assert!(c.read_media(&e.me, trash, &name).is_err());
    // Un'immagine caricata e non (ancora) usata, appena caricata: non si tocca.
    let png = c.put_media(&e.me, s, b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01\x08\x02\0\0\0").unwrap();
    assert_eq!(c.purge_unused_media().unwrap(), 0);
    assert!(c.read_media_src(&e.me, s, &png.src).is_some());
}

/// Declared fields are validated and normalized (text trims and collapses whitespace, image
/// fields only accept files under `media/`, blank values remove the field), while a free
/// field accepts any value.
#[test]
fn campi_dichiarati_controllati_campi_liberi_no() {
    let e = env();
    let (c, s) = (&e.core, e.space);
    let id = c.create_object(&e.me, s, new("libro", "Valle", None)).unwrap().object.id;
    let set = |field: &str, v: serde_json::Value| {
        c.apply_ops(&e.me, s, id, vec![Op::SetField { field: field.into(), value: Some(v) }])
    };
    // Elenco (gli autori): spazi e a capo normalizzati; un testo diventa un elenco, diviso
    // dalle virgole.
    let o = set("autore", serde_json::json!("  Anna \n Rossi ")).unwrap().object;
    assert_eq!(o.fields["autore"], serde_json::json!(["Anna Rossi"]));
    let o = set("autore", serde_json::json!("Anna Rossi, Bruno Bianchi")).unwrap().object;
    assert_eq!(o.fields["autore"], serde_json::json!(["Anna Rossi", "Bruno Bianchi"]));
    // Testo: spazi e a capo normalizzati.
    let o = set("sottotitolo", serde_json::json!("  Un \n inverno ")).unwrap().object;
    assert_eq!(o.fields["sottotitolo"], "Un inverno");
    // Immagine: solo un file della cartella media/.
    assert!(matches!(set("copertina", serde_json::json!("Pictures/x.jpg")), Err(CoreError::Invalid(m)) if m.contains("Copertina")));
    let src = format!("media/{}.jpg", "b".repeat(32));
    assert_eq!(set("copertina", serde_json::json!(src)).unwrap().object.fields["copertina"], src.as_str());
    // Un valore vuoto toglie il campo.
    assert!(!set("autore", serde_json::json!("   ")).unwrap().object.fields.contains_key("autore"));
    // Campo libero: qualsiasi valore.
    assert_eq!(set("umore", serde_json::json!(42)).unwrap().object.fields["umore"], 42);
    // Il campo immagine conta per la pulizia dei file.
    let o = c.get_object(&e.me, s, id).unwrap().object;
    assert_eq!(crate::media_refs(&o), ["b".repeat(32) + ".jpg"]);
}

/// User-defined types and fields are created from the UI, extended (adopting free fields),
/// validated, modified, deprecated and reloaded identically from disk; the core types accept
/// extensions but cannot be directly changed.
#[test]
fn schema_utente_dall_interfaccia() {
    let e = env();
    let c = &e.core;
    let mut events = c.subscribe();
    // Un tipo nuovo, con il titolo chiamato "Nome" e un campo a scelta.
    let fazione = c
        .create_type(&e.me, "Fazione", Some("Fazioni"), true, Some("Nome"), vec![NewField {
            label: "Allineamento".into(),
            kind: "select".into(),
            options: vec!["Buona".into(), "Malvagia".into(), "buona".into()],
            ..Default::default()
        }])
        .unwrap();
    assert_eq!((fazione.key.as_str(), fazione.title_field.as_str(), fazione.level), ("fazione", "titolo", cs_schema::Level::User));
    assert_eq!(fazione.fields[0].label, "Nome");
    assert_eq!(fazione.fields[1].kind.options().iter().map(|o| o.key.as_str()).collect::<Vec<_>>(), ["buona", "malvagia"]);
    assert!(matches!(events.try_recv(), Ok(Event::SchemaChanged)));
    assert!(c.create_type(&e.me, "fazione", None, true, None, vec![]).is_err(), "nome già usato");
    // Il file sta nella cartella dell'utente, con l'id come nome.
    let dir = c.schema_user_dir(Uuid::nil());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);

    // Campi su un tipo del nucleo: un file di estensione, uno solo per tipo.
    c.add_field(&e.me, "personaggio", NewField { label: "Data di nascita".into(), kind: "date".into(), ..Default::default() }).unwrap();
    c.add_field(&e.me, "personaggio", NewField { label: "Età".into(), kind: "number".into(), decimals: Some(0), unit: Some("anni".into()), ..Default::default() }).unwrap();
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    let p = c.schema_of(Uuid::nil()).type_def("personaggio").unwrap().clone();
    let keys: Vec<&str> = p.fields.iter().map(|f| f.key.as_str()).collect();
    assert_eq!(&keys[keys.len() - 2..], ["data_di_nascita", "eta"]);
    assert!(c.add_field(&e.me, "personaggio", NewField { label: "età".into(), kind: "text".into(), ..Default::default() }).is_err());
    assert!(c.add_field(&e.me, "personaggio", NewField { label: "X".into(), kind: "formula".into(), ..Default::default() }).is_err());
    // Adozione di un campo libero: stessa chiave.
    c.add_field(&e.me, "personaggio", NewField { label: "Umore".into(), kind: "text".into(), adopt: Some("umore".into()), ..Default::default() }).unwrap();
    assert!(c.schema_of(Uuid::nil()).type_def("personaggio").unwrap().field("umore").is_some());
    // Una chiave non valida da adottare: il file non si accetta e non resta niente.
    assert!(c.add_field(&e.me, "personaggio", NewField { label: "Brutto".into(), kind: "text".into(), adopt: Some("Brutto Nome".into()), ..Default::default() }).is_err());
    assert!(c.schema_of(Uuid::nil()).warnings().is_empty());

    // Modifiche: etichetta, opzioni, ordine, allargamento, archiviazione; il nucleo non si tocca.
    c.update_field(&e.me, "fazione", "allineamento", FieldChange {
        label: Some("Schieramento".into()),
        add_options: vec!["Neutrale".into()],
        rename_options: vec![("buona".into(), "Del bene".into())],
        deprecate_options: vec![("malvagia".into(), true)],
        widen_to: Some("multi_select".into()),
        ..Default::default()
    })
    .unwrap();
    let f = c.schema_of(Uuid::nil()).type_def("fazione").unwrap().field("allineamento").unwrap().clone();
    assert_eq!((f.label.as_str(), f.kind.name()), ("Schieramento", "multi_select"));
    let opts: Vec<(&str, &str, bool)> = f.kind.options().iter().map(|o| (o.key.as_str(), o.label.as_str(), o.deprecated)).collect();
    assert_eq!(opts, [("buona", "Del bene", false), ("malvagia", "Malvagia", true), ("neutrale", "Neutrale", false)]);
    assert!(c.update_field(&e.me, "fazione", "allineamento", FieldChange { widen_to: Some("text".into()), ..Default::default() }).is_err());
    c.update_field(&e.me, "personaggio", "eta", FieldChange { move_by: Some(-1), ..Default::default() }).unwrap();
    let keys: Vec<String> = c.schema_of(Uuid::nil()).type_def("personaggio").unwrap().fields.iter().map(|f| f.key.clone()).collect();
    assert!(keys.iter().position(|k| k == "eta") < keys.iter().position(|k| k == "data_di_nascita"));
    assert!(c.update_field(&e.me, "personaggio", "nome", FieldChange { label: Some("X".into()), ..Default::default() }).is_err());
    assert!(c.update_field(&e.me, "fazione", "titolo", FieldChange { deprecated: Some(true), ..Default::default() }).is_err());
    c.update_type(&e.me, "fazione", TypeChange { label: Some("Clan".into()), deprecated: Some(true), ..Default::default() }).unwrap();
    let t = c.schema_of(Uuid::nil()).type_def("fazione").unwrap().clone();
    assert_eq!((t.label.as_str(), t.deprecated), ("Clan", true));
    assert!(!c.schema_of(Uuid::nil()).creatable().any(|x| x.key == "fazione"));
    assert!(c.update_type(&e.me, "scena", TypeChange { label: Some("X".into()), ..Default::default() }).is_err());

    // Lo schema si rilegge uguale da una nuova apertura della cartella.
    let reopened = cs_schema::load_dir(c.store.root(), Actor::local().user);
    assert_eq!(reopened.type_def("fazione").unwrap().label, "Clan");
    // E i valori dei campi nuovi si controllano.
    let id = c.create_object(&e.me, e.space, new("personaggio", "Anna", None)).unwrap().object.id;
    assert!(c.apply_ops(&e.me, e.space, id, vec![Op::SetField { field: "eta".into(), value: Some(json!("tanti")) }]).is_err());
    assert_eq!(c.apply_ops(&e.me, e.space, id, vec![Op::SetField { field: "eta".into(), value: Some(json!(34.2)) }]).unwrap().object.fields["eta"], 34);
}


// --- relazioni dichiarate (fase 6.3) -------------------------------------------------

/// A user-defined relation between characters, created and returned with its key; panics on
/// any validation error (the tests pass valid definitions).
fn relazione(c: &Core, me: &Actor, label: &str, inverse: &str, card: Cardinality, inv: Cardinality, symmetric: bool) -> String {
    c.create_relation(me, NewRelation {
        label: label.into(),
        inverse_label: Some(inverse.into()),
        from: vec!["personaggio".into()],
        to: vec!["personaggio".into()],
        cardinality: card,
        inverse_cardinality: inv,
        symmetric,
        ..Default::default()
    })
    .unwrap_or_else(|e| panic!("{e}"))
    .key
}

/// The ids of the targets of a relation on an object, as read from its `rel` map.
fn collegati(c: &Core, e: &Env, id: Uuid, rel: &str) -> Vec<Uuid> {
    c.get_object(&e.me, e.space, id).unwrap().object.rel.get(rel).into_iter().flatten().map(RelTarget::id).collect()
}

/// The requested section (`rel` and `side`) of an object's relation view, panicking with the
/// missing relation's name if the view does not contain it.
fn sezione(c: &Core, e: &Env, id: Uuid, rel: &str, side: Side) -> RelSection {
    c.relation_view(&e.me, e.space, id)
        .unwrap()
        .sections
        .into_iter()
        .find(|s| s.key == rel && s.side == side)
        .unwrap_or_else(|| panic!("nessuna sezione {rel} {side:?}"))
}

/// One-to-many cardinality: replacing from the holder's panel is silent (only its file
/// changes, also through the raw API ops), while doing it from the other side asks for
/// confirmation and never changes anything without it; trashed targets do not count against
/// the limit.
#[test]
fn cardinalita_dal_proprietario_e_dall_altro_lato() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let madre = relazione(c, me, "Madre", "Figli", Cardinality::One, Cardinality::Many, false);
    assert_eq!(madre, "madre");
    let p = |t| c.create_object(me, s, new("personaggio", t, None)).unwrap().object.id;
    let (anna, lucia, rosa, mario) = (p("Anna"), p("Lucia"), p("Rosa"), p("Mario"));

    // A. Dal pannello di Anna: la madre si sostituisce senza domande (cambia solo il suo file).
    c.link(me, s, anna, &madre, lucia, Some(anna), false).unwrap();
    c.link(me, s, anna, &madre, rosa, Some(anna), false).unwrap();
    assert_eq!(collegati(c, &e, anna, &madre), vec![rosa]);
    // Anche con le operazioni dell'API, che riguardano solo il file di Anna.
    c.apply_ops(me, s, anna, vec![Op::AddRelation { rel: madre.clone(), target: lucia, da: None, a: None }]).unwrap();
    assert_eq!(collegati(c, &e, anna, &madre), vec![lucia]);
    let sec = sezione(c, &e, anna, &madre, Side::Out);
    assert!(sec.one && sec.can_add && sec.warning.is_none());
    assert_eq!(sezione(c, &e, lucia, &madre, Side::In).label, "Figli");

    // B. Dal pannello di Rosa ("Figli"): il file che cambia è quello di Anna, quindi si chiede.
    let err = c.link(me, s, anna, &madre, rosa, Some(rosa), false).unwrap_err();
    let CoreError::Cardinality(conflict) = err else { panic!("serve una conferma: {err:?}") };
    assert_eq!(conflict.removals.len(), 1);
    assert_eq!((conflict.removals[0].holder, conflict.removals[0].held), (anna, lucia));
    assert!(conflict.message.contains("Anna: «Madre» passa da Lucia a Rosa"), "{}", conflict.message);
    assert_eq!(collegati(c, &e, anna, &madre), vec![lucia], "senza conferma non cambia niente");
    c.link(me, s, anna, &madre, rosa, Some(rosa), true).unwrap();
    assert_eq!(collegati(c, &e, anna, &madre), vec![rosa]);

    // F. Un collegamento verso un elemento nel cestino non conta per il limite e resta.
    c.trash_object(me, s, rosa).unwrap();
    c.link(me, s, anna, &madre, lucia, Some(anna), false).unwrap();
    assert_eq!(collegati(c, &e, anna, &madre), vec![rosa, lucia]);
    let sec = sezione(c, &e, anna, &madre, Side::Out);
    assert_eq!(sec.items.iter().map(|i| i.trashed).collect::<Vec<_>>(), [true, false]);
    assert!(sec.warning.is_none(), "l'elemento nel cestino non conta");

    // E. Limite già superato nel file: si vede, con l'avviso; si toglie, non si aggiunge.
    c.apply_ops_locked(me, s, mario, vec![Op::SetRelation { rel: madre.clone(), targets: vec![RelTarget::Id(lucia), RelTarget::Id(anna)] }], false)
        .unwrap();
    let sec = sezione(c, &e, mario, &madre, Side::Out);
    assert_eq!(sec.warning.as_deref(), Some("La relazione ammette un solo elemento: ce ne sono 2"));
    assert!(!sec.can_add);
    let ada = p("Ada");
    assert!(matches!(c.link(me, s, mario, &madre, ada, Some(mario), false), Err(CoreError::Invalid(_))));
    c.unlink(me, s, mario, &madre, anna).unwrap();
    assert!(sezione(c, &e, mario, &madre, Side::Out).can_add);
}

/// Inverse-side cardinality writes both files with confirmation, the new link first (as shown
/// by the event order), rejects it without confirmation, and reads the same way from the other
/// participant's panel.
#[test]
fn cardinalita_lato_inverso_doppia_scrittura() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let comanda = relazione(c, me, "Comanda", "Comandato da", Cardinality::Many, Cardinality::One, false);
    let p = |t| c.create_object(me, s, new("personaggio", t, None)).unwrap().object.id;
    let (marco, giulia, luca) = (p("Marco"), p("Giulia"), p("Luca"));
    c.link(me, s, marco, &comanda, luca, None, false).unwrap();

    // C. Dal pannello di Giulia: Luca va tolto dal file di Marco, quindi si chiede.
    let err = c.link(me, s, giulia, &comanda, luca, Some(giulia), false).unwrap_err();
    let CoreError::Cardinality(conflict) = err else { panic!("serve una conferma") };
    assert!(conflict.message.contains("Luca: «Comandato da» passa da Marco a Giulia"), "{}", conflict.message);
    // Le operazioni dell'API rispondono allo stesso modo: il file di Marco non si tocca da lì.
    assert!(matches!(
        c.apply_ops(me, s, giulia, vec![Op::AddRelation { rel: comanda.clone(), target: luca, da: None, a: None }]),
        Err(CoreError::Cardinality(_))
    ));
    // Con la conferma: prima il file di Giulia, poi quello di Marco.
    let mut rx = c.subscribe();
    c.link(me, s, giulia, &comanda, luca, Some(giulia), true).unwrap();
    let written: Vec<Uuid> = std::iter::from_fn(|| rx.try_recv().ok())
        .filter_map(|ev| match ev {
            Event::ObjectChanged { id, .. } => Some(id),
            _ => None,
        })
        .collect();
    assert_eq!(written, vec![giulia, marco], "il collegamento nuovo si scrive prima");
    assert_eq!(collegati(c, &e, giulia, &comanda), vec![luca]);
    assert!(collegati(c, &e, marco, &comanda).is_empty());
    // Dal pannello di Luca: un posto solo, con Giulia.
    let sec = sezione(c, &e, luca, &comanda, Side::In);
    assert!(sec.one);
    assert_eq!(sec.label, "Comandato da");
    assert_eq!(sec.items.iter().map(|i| (i.id, i.owner)).collect::<Vec<_>>(), [(giulia, giulia)]);
    // Cambiarlo da lì scrive nei file di Marco (nuovo) e Giulia (vecchio): si chiede.
    assert!(matches!(c.link(me, s, marco, &comanda, luca, Some(luca), false), Err(CoreError::Cardinality(_))));
}

/// A symmetric one-to-one relation is stored once and removed from the file that owns it;
/// confirming a replacement unlinks both old pairs.
#[test]
fn simmetrica_uno_a_uno() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let coniuge = relazione(c, me, "Coniuge", "", Cardinality::One, Cardinality::One, true);
    let p = |t| c.create_object(me, s, new("personaggio", t, None)).unwrap().object.id;
    let (anna, marco, paolo, lucia) = (p("Anna"), p("Marco"), p("Paolo"), p("Lucia"));
    c.link(me, s, anna, &coniuge, marco, None, false).unwrap();
    c.link(me, s, lucia, &coniuge, paolo, None, false).unwrap();
    // Il collegamento c'è già, scritto dall'altra parte: niente doppioni.
    c.link(me, s, paolo, &coniuge, lucia, None, false).unwrap();
    assert!(collegati(c, &e, paolo, &coniuge).is_empty());
    let sec = sezione(c, &e, paolo, &coniuge, Side::Sym);
    assert_eq!(sec.items.iter().map(|i| (i.id, i.owner)).collect::<Vec<_>>(), [(lucia, lucia)]);

    // D. Anna sposa Paolo: vanno tolti Anna–Marco (file di Anna) e Paolo–Lucia (file di Lucia).
    let err = c.link(me, s, anna, &coniuge, paolo, Some(anna), false).unwrap_err();
    let CoreError::Cardinality(conflict) = err else { panic!("serve una conferma") };
    assert_eq!(conflict.removals.iter().map(|r| (r.holder, r.held)).collect::<Vec<_>>(), [(anna, marco), (lucia, paolo)]);
    c.link(me, s, anna, &coniuge, paolo, Some(anna), true).unwrap();
    assert_eq!(collegati(c, &e, anna, &coniuge), vec![paolo]);
    assert!(collegati(c, &e, lucia, &coniuge).is_empty());
    // Togliere dal pannello di Paolo toglie dal file di Anna, dove sta.
    c.unlink(me, s, paolo, &coniuge, anna).unwrap();
    assert!(collegati(c, &e, anna, &coniuge).is_empty());
}

/// Declared relations check the allowed types (and the tree structure is never written into
/// `rel`), tree relations move objects into place, and the order of the related items follows
/// the book rather than the creation order.
#[test]
fn tipi_ammessi_albero_e_ordine() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let libro = c.create_object(me, s, new("libro", "Il rifugio", None)).unwrap().object.id;
    let cap1 = c.create_object(me, s, new("capitolo", "Uno", None)).unwrap().object.id;
    let cap2 = c.create_object(me, s, new("capitolo", "Due", Some(libro))).unwrap().object.id;
    let sc1 = c.create_object(me, s, new("scena", "Stazione", Some(cap2))).unwrap().object.id;
    let sc2 = c.create_object(me, s, new("scena", "Binario", Some(cap1))).unwrap().object.id;
    let anna = c.create_object(me, s, new("personaggio", "Anna", None)).unwrap().object.id;
    let bruno = c.create_object(me, s, new("personaggio", "Bruno", None)).unwrap().object.id;
    let bar = c.create_object(me, s, new("luogo", "Bar", None)).unwrap().object.id;

    // Tipi: un luogo non è un personaggio; un personaggio non ha personaggi.
    let add = |owner, rel: &str, t| c.apply_ops(me, s, owner, vec![Op::AddRelation { rel: rel.into(), target: t, da: None, a: None }]);
    let err = add(sc1, "personaggi", bar).unwrap_err();
    assert!(err.to_string().contains("«Personaggi» collega scena, capitolo o racconto a personaggio"), "{err}");
    assert!(matches!(add(anna, "personaggi", bruno), Err(CoreError::Invalid(_))));
    // L'albero non si scrive in `rel`.
    assert!(matches!(add(libro, "libro_capitolo", cap1), Err(CoreError::Invalid(_))));

    // Relazioni dell'albero: aggiungere un capitolo al libro lo sposta dentro, in fondo.
    let sec = sezione(c, &e, cap1, "libro_capitolo", Side::Parent);
    assert!(sec.items.is_empty() && sec.label == "Libro");
    c.link(me, s, libro, "libro_capitolo", cap1, Some(libro), false).unwrap();
    assert_eq!(titles(&c.tree(me, s, Some(libro)).unwrap()), ["Due", "Uno"]);
    assert!(matches!(c.link(me, s, libro, "libro_capitolo", sc1, None, false), Err(CoreError::Invalid(_))));
    let sec = sezione(c, &e, libro, "libro_capitolo", Side::Children);
    assert_eq!(sec.label, "Capitoli");
    assert_eq!(sec.items.iter().map(|i| i.id).collect::<Vec<_>>(), [cap2, cap1]);
    assert_eq!(sezione(c, &e, cap1, "libro_capitolo", Side::Parent).items[0].id, libro);

    // Ordine: le scene di Anna nell'ordine del libro (Due, poi Uno), non di creazione.
    add(sc2, "personaggi", anna).unwrap();
    add(sc1, "personaggi", anna).unwrap();
    add(sc1, "personaggi", bruno).unwrap();
    let sec = sezione(c, &e, anna, "personaggi", Side::In);
    assert_eq!(sec.label, "Appare in");
    assert_eq!(sec.items.iter().map(|i| i.id).collect::<Vec<_>>(), [sc1, sc2]);
    // Riordino dal lato della scena.
    assert!(sezione(c, &e, sc1, "personaggi", Side::Out).reorder);
    c.reorder_relation(me, s, sc1, "personaggi", bruno, -1).unwrap();
    assert_eq!(collegati(c, &e, sc1, "personaggi"), vec![bruno, anna]);
    // Una scena senza personaggi ha comunque la sezione, vuota, per aggiungerli.
    let sec = sezione(c, &e, sc2, "luogo", Side::Out);
    assert!(sec.items.is_empty() && sec.can_add && sec.types == ["luogo"]);
    // Le relazioni libere restano possibili e hanno la loro sezione.
    add(sc1, "atmosfera", bar).unwrap();
    assert!(!sezione(c, &e, sc1, "atmosfera", Side::Out).declared);
    assert!(!sezione(c, &e, bar, "atmosfera", Side::In).declared);
}

/// User-defined relations are saved without the level (which is recomputed), validated
/// (inverse name, symmetry with matching types, existing types, unique keys) and updateable
/// — labels, target types, widening, ordering, attributes — until deprecated.
#[test]
fn relazioni_dell_utente_nello_schema() {
    let e = env();
    let (c, me) = (&e.core, &e.me);
    let mut events = c.subscribe();
    let r = c
        .create_relation(me, NewRelation {
            label: "Mentore".into(),
            inverse_label: Some("Allievi".into()),
            from: vec!["personaggio".into()],
            to: vec!["personaggio".into()],
            cardinality: Cardinality::One,
            ..Default::default()
        })
        .unwrap();
    assert_eq!((r.key.as_str(), r.level, r.cardinality, r.inverse_cardinality), ("mentore", cs_schema::Level::User, Cardinality::One, Cardinality::Many));
    assert!(matches!(events.try_recv(), Ok(Event::SchemaChanged)));
    // Il file nella cartella delle relazioni, senza il livello (che si calcola).
    let dir = c.schema_dir().join("users").join(Uuid::nil().to_string()).join("relations");
    let file = std::fs::read_to_string(dir.join(format!("{}.json", r.id))).unwrap();
    assert!(!file.contains("level"), "{file}");
    // Errori: senza nome inverso, simmetrica con tipi diversi, tipo inesistente, nome già usato.
    let bad = |n: NewRelation| c.create_relation(me, n).is_err();
    assert!(bad(NewRelation { label: "Rivale".into(), ..Default::default() }));
    assert!(bad(NewRelation { label: "Gemello".into(), symmetric: true, from: vec!["personaggio".into()], to: vec!["luogo".into()], ..Default::default() }));
    assert!(bad(NewRelation { label: "Patria".into(), inverse_label: Some("Patrioti".into()), to: vec!["nazione".into()], ..Default::default() }));
    assert!(bad(NewRelation { label: "mentore".into(), inverse_label: Some("x".into()), ..Default::default() }));

    // Modifiche ammesse: nomi, tipi in più, da uno a molti, ordine, archiviazione.
    let r = c
        .update_relation(me, "mentore", RelationChange {
            label: Some("Maestro".into()),
            add_to: vec!["oggetto".into()],
            widen: true,
            ordered: Some(true),
            ..Default::default()
        })
        .unwrap();
    assert_eq!((r.label.as_str(), r.key.as_str(), r.cardinality, r.ordered), ("Maestro", "mentore", Cardinality::Many, true));
    assert_eq!(r.to, ["personaggio", "oggetto"]);
    // Un attributo per ogni collegamento, con le sue opzioni; due con lo stesso nome no.
    let attr = |label: &str| RelationChange {
        add_attribute: Some(NewField { label: label.into(), kind: "select".into(), options: vec!["Severo".into(), "Gentile".into()], ..Default::default() }),
        ..Default::default()
    };
    let r = c.update_relation(me, "mentore", attr("Modo")).unwrap();
    assert_eq!((r.attributes[0].key.as_str(), r.attributes[0].kind.options().len()), ("modo", 2));
    assert!(c.update_relation(me, "mentore", attr("modo")).is_err());
    // Non ammesse: restringere "qualsiasi tipo", toccare una relazione del nucleo.
    let any = c.create_relation(me, NewRelation { label: "Ricordo".into(), inverse_label: Some("Ricordato da".into()), ..Default::default() }).unwrap();
    assert!(c.update_relation(me, &any.key, RelationChange { add_from: vec!["luogo".into()], ..Default::default() }).is_err());
    assert!(c.update_relation(me, "personaggi", RelationChange { label: Some("Gente".into()), ..Default::default() }).is_err());
    c.update_relation(me, "mentore", RelationChange { deprecated: Some(true), ..Default::default() }).unwrap();
    assert!(c.schema_of(Uuid::nil()).relations_from("personaggio").all(|r| r.key != "mentore"), "archiviata: non si propone");
}

/// A schema file written by hand is picked up by the watcher and reloads with a single
/// `SchemaChanged` event; unrelated files and no-op reloads emit nothing.
#[test]
fn schema_cambiato_a_mano_si_ricarica() {
    let e = env();
    let c = &e.core;
    let _w = c.start_schema_watcher().unwrap();
    let mut rx = c.subscribe();
    assert!(c.schema_of(Uuid::nil()).type_def("veicolo").is_none()); // già letto, come nell'app
    // Un tipo scritto a mano nella cartella dell'utente, come farebbe un editor di testo.
    let dir = c.schema_user_dir(Uuid::nil());
    std::fs::create_dir_all(&dir).unwrap();
    let id = Uuid::now_v7();
    let field = Uuid::now_v7();
    let file = format!(
        r#"{{"format": 1, "id": "{id}", "key": "veicolo", "label": "Veicolo",
             "fields": [{{"id": "{field}", "key": "titolo", "label": "Nome", "kind": "text"}}]}}"#
    );
    std::fs::write(dir.join(format!("{id}.json")), file).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while c.schema_of(Uuid::nil()).type_def("veicolo").is_none() {
        assert!(std::time::Instant::now() < deadline, "lo schema non si è ricaricato: {:?} {:?}", c.schema_of(Uuid::nil()).warnings(), c.schema_of(Uuid::nil()).types().iter().map(|t| (t.key.clone(), t.level)).collect::<Vec<_>>());
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    std::thread::sleep(std::time::Duration::from_millis(200));
    let events: Vec<Event> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    assert!(events.iter().any(|e| matches!(e, Event::SchemaChanged)), "{events:?}");
    // Un file che non c'entra (temporaneo, nascosto) non fa niente; la ricarica senza cambiamenti
    // non manda eventi.
    c.schema_files_changed();
    assert!(rx.try_recv().is_err());
}

/// The space graph shows structural and declared relations with their labels, in both
/// directions, distinguishing tree relations from declared and free ones.
#[test]
fn grafo_dello_spazio() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let libro = c.create_object(me, s, new("libro", "Il rifugio", None)).unwrap().object.id;
    let cap = c.create_object(me, s, new("capitolo", "Uno", Some(libro))).unwrap().object.id;
    let anna = c.create_object(me, s, new("personaggio", "Anna", None)).unwrap().object.id;
    let nota = c.create_object(me, s, new("appunto", "Idea", Some(cap))).unwrap().object.id;
    c.link(me, s, cap, "personaggi", anna, None, false).unwrap();
    c.apply_ops(me, s, nota, vec![Op::AddRelation { rel: "ispira".into(), target: anna, da: None, a: None }]).unwrap();
    let g = c.graph(me, s, None).unwrap();
    assert_eq!(g.nodes.len(), 4);
    assert_eq!(g.nodes.iter().find(|n| n.id == anna).unwrap().type_label, "Personaggio");
    let edge = |src, dst| g.edges.iter().find(|e| e.source == src && e.target == dst).unwrap();
    let tree = edge(libro, cap);
    assert!(tree.structural && tree.declared);
    assert_eq!((tree.rel.as_str(), tree.label.as_str(), tree.inverse_label.as_str()), ("libro_capitolo", "Capitoli", "Libro"));
    let p = edge(cap, anna);
    assert_eq!((p.label.as_str(), p.inverse_label.as_str(), p.structural), ("Personaggi", "Appare in", false));
    // Un appunto dentro un capitolo: nessuna relazione dell'albero prevista, ma il legame c'è.
    let dentro = edge(cap, nota);
    assert!(dentro.structural && !dentro.declared && dentro.label == "Contiene");
    let libera = edge(nota, anna);
    assert!(!libera.declared && libera.label == "ispira");
}

/// The graph of an element stays within its group (its connected component), marking the
/// external nodes it touches with `external` and leaving the rest of the other groups out.
#[test]
fn grafo_del_gruppo_di_un_elemento() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    // Due gruppi separati: «Condizionati» (con due note collegate tra loro) e «Teoria narrativa».
    let cond = c.create_object(me, s, new("progetto", "Condizionati", None)).unwrap().object.id;
    let a = c.create_object(me, s, new("appunto", "Pavlov", Some(cond))).unwrap().object.id;
    let b = c.create_object(me, s, new("appunto", "Skinner", Some(a))).unwrap().object.id;
    let teoria = c.create_object(me, s, new("progetto", "Teoria narrativa", None)).unwrap().object.id;
    let arco = c.create_object(me, s, new("appunto", "Arco", Some(teoria))).unwrap().object.id;
    let altro = c.create_object(me, s, new("appunto", "Altro", Some(teoria))).unwrap().object.id;
    let add = |o, t| c.apply_ops(me, s, o, vec![Op::AddRelation { rel: "vedi".into(), target: t, da: None, a: None }]).unwrap();
    add(a, b);
    add(b, arco); // verso l'esterno
    add(arco, altro); // tutto dentro l'altro gruppo: non deve comparire

    let g = c.graph(me, s, Some(cond)).unwrap();
    assert_eq!(g.root, Some(cond));
    let mut titles: Vec<(&str, bool)> = g.nodes.iter().map(|n| (n.title.as_str(), n.external)).collect();
    titles.sort();
    assert_eq!(titles, [("Arco", true), ("Condizionati", false), ("Pavlov", false), ("Skinner", false)]);
    let pairs: Vec<(Uuid, Uuid)> = g.edges.iter().map(|e| (e.source, e.target)).collect();
    assert!(pairs.contains(&(cond, a)) && pairs.contains(&(a, b)) && pairs.contains(&(b, arco)));
    assert!(!pairs.contains(&(teoria, arco)), "l'albero dell'altro gruppo resta fuori");
    assert!(!pairs.contains(&(arco, altro)));
    // Una nota senza figli: lei e i suoi vicini (anche il genitore, con l'albero).
    let g = c.graph(me, s, Some(arco)).unwrap();
    let mut titles: Vec<&str> = g.nodes.iter().map(|n| n.title.as_str()).collect();
    titles.sort();
    assert_eq!(titles, ["Altro", "Arco", "Skinner", "Teoria narrativa"]);
    // Tutto lo spazio.
    assert_eq!(c.graph(me, s, None).unwrap().nodes.len(), 6);
}

/// Replacing the standard package validates the contract (version grows, no removed fields,
/// no key clashes with user types) and only then applies it, leaving everything untouched when
/// the replacement is refused.
#[test]
fn pacchetto_standard_sostituito_con_i_controlli() {
    let e = env();
    let (c, me) = (&e.core, &e.me);
    assert_eq!(c.standard_info().version, None);
    let id = |n: u32| format!("01a1b7c0-0000-7000-8000-0000000a{n:04}");
    let pkg = |version: u64, extra_field: bool, key: &str| {
        let mut fields = vec![serde_json::json!({ "id": id(2), "key": "titolo", "label": "Titolo", "kind": "text" })];
        if extra_field {
            fields.push(serde_json::json!({ "id": id(3), "key": "anno", "label": "Anno", "kind": "number", "decimals": 0 }));
        }
        serde_json::json!({ "format": 1, "version": version, "types": [
            { "format": 1, "id": id(1), "key": key, "label": "Episodio", "plural": "Episodi", "fields": fields },
            { "format": 1, "id": id(4), "extends": "personaggio", "fields": [ { "id": id(5), "key": "epoca", "label": "Epoca", "kind": "text" } ] }
        ] })
        .to_string()
    };
    let mut rx = c.subscribe();
    let info = c.replace_standard(me, &pkg(1, true, "episodio")).unwrap();
    assert_eq!((info.version, info.types, info.fields), (Some(1), 1, 3));
    assert!(matches!(rx.try_recv(), Ok(Event::SchemaChanged)));
    assert_eq!(c.schema_of(Uuid::nil()).type_def("episodio").unwrap().label, "Episodio");
    assert!(c.schema_of(Uuid::nil()).type_def("personaggio").unwrap().field("epoca").is_some());
    assert!(c.standard_text().unwrap().contains("\"version\":1"));

    let refused = |text: &str| match c.replace_standard(me, text) {
        Err(CoreError::Contract(reasons)) => reasons.join("\n"),
        other => panic!("doveva essere rifiutato: {other:?}"),
    };
    assert!(refused("{ non è json").contains("JSON non valido"));
    assert!(refused(&pkg(1, true, "episodio")).contains("la versione deve crescere"));
    assert!(refused(&pkg(2, false, "episodio")).contains("manca il campo «Anno»"));
    // Un tipo dell'utente con la chiave che il pacchetto nuovo vorrebbe.
    c.create_type(me, "Battaglia", Some("Battaglie"), true, None, vec![]).unwrap();
    let mut clash: serde_json::Value = serde_json::from_str(&pkg(2, true, "episodio")).unwrap();
    clash["types"].as_array_mut().unwrap().push(serde_json::json!({ "format": 1, "id": id(6), "key": "battaglia", "label": "Scontro", "fields": [ { "id": id(7), "key": "titolo", "label": "Titolo", "kind": "text" } ] }));
    let text = refused(&clash.to_string());
    assert!(text.contains("non si caricherebbe più"), "{text}");
    // Niente è cambiato.
    assert_eq!(c.standard_info().version, Some(1));
    assert!(c.schema_of(Uuid::nil()).type_def("battaglia").unwrap().level == cs_schema::Level::User);
    // Una versione che aggiunge soltanto: accettata.
    let mut more: serde_json::Value = serde_json::from_str(&pkg(2, true, "episodio")).unwrap();
    more["types"][0]["fields"].as_array_mut().unwrap().push(serde_json::json!({ "id": id(8), "key": "luogo_evento", "label": "Dove", "kind": "text" }));
    assert_eq!(c.replace_standard(me, &more.to_string()).unwrap().version, Some(2));
    assert!(c.schema_of(Uuid::nil()).type_def("episodio").unwrap().field("luogo_evento").is_some());
}

/// A paragraph of `n` words ("p0 p1 …"), each word made of the prefix and an index, so
/// paragraphs built for different sizes are easy to tell apart in the assertions.
fn para(prefix: &str, n: usize) -> cs_model::Block {
    let text: Vec<String> = (0..n).map(|i| format!("{prefix}{i}")).collect();
    cs_model::Block::paragraph(vec![Segment::text(text.join(" "))])
}

/// History records automatic and named versions, diffs revisions and restores only the text
/// (fields and relations stay), with word counts and per-block authors, surviving
/// trash/restore.
#[test]
fn cronologia_versioni_e_ripristino() {
    let e = env();
    let (c, me, s) = (&e.core, &e.me, e.space);
    let id = c.create_object(me, s, new("capitolo", "Uno", None)).unwrap().object.id;
    // Poche parole: nessuna revisione, ma l'autore del blocco c'è.
    let p = para("a", 10);
    let pid = p.id;
    c.apply_ops(me, s, id, vec![Op::InsertBlock { after: None, block: p }]).unwrap();
    assert!(c.history(me, s, id).unwrap().is_empty());
    assert_eq!(c.block_authors(me, s, id).unwrap()[&pid].by, me.user);
    // Un'aggiunta sostanziale (oltre 100 parole): una revisione automatica.
    c.apply_ops(me, s, id, vec![Op::InsertBlock { after: Some(pid), block: para("b", 150) }]).unwrap();
    let h = c.history(me, s, id).unwrap();
    assert_eq!(h.len(), 1);
    assert_eq!((h[0].kind, h[0].words, h[0].changed), (RevisionKind::Auto, 160, 160));
    // Una versione con nome, poi una piccola modifica.
    let v = c.save_version(me, s, id, "Prima stesura", Some("prima della revisione")).unwrap();
    assert!(c.save_version(me, s, id, "  ", None).is_err());
    let base = c.get_object(me, s, id).unwrap().hashes[&pid];
    let mut changed = para("a", 10);
    changed.id = pid;
    if let cs_model::BlockKind::Paragraph { content } = &mut changed.kind {
        *content = vec![Segment::text("a0 a1 nuovo a3 a4 a5 a6 a7 a8 a9")];
    }
    c.apply_ops(me, s, id, vec![Op::UpdateBlock { id: pid, base, block: changed }]).unwrap();
    assert_eq!(c.history(me, s, id).unwrap().len(), 2, "una parola non fa una revisione");
    // Confronto con il testo attuale: il paragrafo cambiato, una parola tolta e una aggiunta.
    let d = c.diff_revisions(me, s, id, v.rev, None).unwrap();
    assert_eq!((d.added_words, d.removed_words), (1, 1));
    let b = d.blocks.iter().find(|b| b.id == pid).unwrap();
    assert_eq!(b.status, "changed");
    assert!(b.segments.iter().any(|x| x.op == "ins" && x.text.contains("nuovo")));
    assert!(d.blocks.iter().filter(|b| b.id != pid).all(|b| b.status == "equal"));
    // Ripristino: torna il testo della versione, e il testo di prima resta nella cronologia.
    c.apply_ops(me, s, id, vec![Op::SetField { field: "titolo".into(), value: Some(json!("Uno bis")) }]).unwrap();
    let restored = c.restore_revision(me, s, id, v.rev).unwrap();
    assert_eq!(restored.object.fields["titolo"], json!("Uno bis"), "campi e relazioni non si ripristinano");
    let (_, old) = c.revision(me, s, id, v.rev).unwrap();
    assert_eq!(restored.object.body, old.body);
    let h = c.history(me, s, id).unwrap();
    assert_eq!(h[0].kind, RevisionKind::Restore);
    assert_eq!(h.iter().find(|r| r.kind == RevisionKind::Version).unwrap().name.as_deref(), Some("Prima stesura"));
    // Il cestino porta la cronologia con sé, il ripristino la riporta.
    c.trash_object(me, s, id).unwrap();
    c.restore_object(me, id).unwrap();
    assert_eq!(c.history(me, s, id).unwrap().len(), h.len());
}

/// Daily revisions close the pending changes of the previous day, per-block authors follow
/// who proposed what, and readers cannot see history or block authors; deleting an object
/// removes its history.
#[test]
fn cronologia_giornaliera_autori_e_permessi() {
    let dir = tempfile::tempdir().unwrap();
    let c = Core::open(dir.path(), Box::new(Roles)).unwrap();
    let anna = Actor::user(Uuid::now_v7(), "anna", false);
    let bruno = Actor::user(Uuid::now_v7(), "bruno", false);
    let lia = Actor::user(Uuid::now_v7(), "lia", false);
    let s = c.create_space(&anna, "Romanzo").unwrap().id;
    c.set_members(&anna, s, vec![
        Member { user: bruno.user, role: Role::Editor },
        Member { user: lia.user, role: Role::Reader },
    ]).unwrap();
    let id = c.create_object(&anna, s, new("capitolo", "Uno", None)).unwrap().object.id;
    let p1 = para("a", 20);
    let p1id = p1.id;
    c.apply_ops(&anna, s, id, vec![Op::InsertBlock { after: None, block: p1 }]).unwrap();
    let p2 = para("b", 20);
    let p2id = p2.id;
    use crate::{NewProposal, ProposalKind};
    // L'editor non cambia il testo direttamente: lo propone, e l'autrice accetta.
    assert!(matches!(
        c.apply_ops(&bruno, s, id, vec![Op::InsertBlock { after: Some(p1id), block: p2.clone() }]),
        Err(CoreError::Forbidden)
    ));
    let ids = c
        .suggest(&bruno, s, id, vec![NewProposal { azione: ProposalKind::Inserimento, blocco: None, base: None, prima: None, dopo: None, nuovi: vec![p2], dopo_il_blocco: Some(p1id), ..Default::default() }])
        .unwrap();
    assert!(matches!(c.accept_suggestion(&bruno, s, ids[0], None, None, false), Err(CoreError::Forbidden)), "decide l'autrice");
    c.accept_suggestion(&anna, s, ids[0], None, None, false).unwrap();
    // Campi e relazioni restano dell'editor.
    c.apply_ops(&bruno, s, id, vec![Op::SetField { field: "titolo".into(), value: Some(serde_json::json!("Uno bis")) }]).unwrap();
    // Nei documenti che crea, invece, l'editor è l'autore: scrive e decide sui suggerimenti.
    let suo = c.create_object(&bruno, s, new("capitolo", "Due", None)).unwrap().object.id;
    let d = para("d", 3);
    let did = d.id;
    c.apply_ops(&bruno, s, suo, vec![Op::InsertBlock { after: None, block: d }]).unwrap();
    let h = c.get_object(&bruno, s, suo).unwrap().hashes[&did];
    c.apply_ops(&bruno, s, suo, vec![Op::DeleteBlock { id: did, base: h }]).unwrap();
    assert!(c.can_edit_text(&bruno, s, suo) && !c.can_edit_text(&bruno, s, id));
    // Ma non elimina documenti interi, nemmeno i suoi.
    assert!(matches!(c.trash_object(&bruno, s, suo), Err(CoreError::Forbidden)));
    // Autori per blocco.
    let authors = c.block_authors(&anna, s, id).unwrap();
    assert_eq!((authors[&p1id].by, authors[&p2id].by), (anna.user, bruno.user));
    // Il lettore non vede la cronologia né gli autori.
    assert!(matches!(c.history(&lia, s, id), Err(CoreError::Forbidden)));
    assert!(matches!(c.block_authors(&lia, s, id), Err(CoreError::Forbidden)));
    // Modifiche in sospeso da ieri: il primo salvataggio di oggi le chiude in una revisione.
    let store = cs_store::Store::open(dir.path()).unwrap();
    let mut st = store.read_history_state(s, id).unwrap();
    st.pending_since = Some("2000-01-01T10:00:00Z".into());
    store.write_history_state(s, id, &st).unwrap();
    c.apply_ops(&anna, s, id, vec![Op::InsertBlock { after: None, block: para("c", 3) }]).unwrap();
    let h = c.history(&anna, s, id).unwrap();
    assert_eq!(h.len(), 1);
    assert_eq!(h[0].kind, RevisionKind::Daily);
    assert_eq!(h[0].words, 40, "la revisione del giorno prima non ha il paragrafo di oggi");
    assert!(h[0].by.contains(&anna.user) && h[0].by.contains(&bruno.user));
    // Eliminato per sempre: la cronologia sparisce con l'oggetto.
    c.trash_object(&anna, s, id).unwrap();
    let trash = c.trash(&anna).unwrap().id;
    c.purge_object(&anna, id).unwrap();
    assert!(!store.history_dir(trash, id).exists() && !store.history_dir(s, id).exists());
}

/// Initial text (from an import, or written before history existed) is saved as a start
/// revision and kept as the base for diffs and restores.
#[test]
fn testo_iniziale_nella_cronologia() {
    let e = env();
    let (c, me, s) = (&e.core, &e.me, e.space);
    // Un oggetto nato con un testo (come da un'importazione): il testo iniziale è una revisione.
    let mut n = new("capitolo", "Importato", None);
    n.body = Some(vec![para("v", 30)]);
    let id = c.create_object(me, s, n).unwrap().object.id;
    let h = c.history(me, s, id).unwrap();
    assert_eq!((h.len(), h[0].kind, h[0].words), (1, RevisionKind::Start, 30));
    c.apply_ops(me, s, id, vec![Op::InsertBlock { after: None, block: para("n", 2) }]).unwrap();
    assert_eq!(c.history(me, s, id).unwrap().len(), 1);
    // Un testo scritto prima che ci fosse la cronologia: si salva alla prima modifica.
    let mut n = new("capitolo", "Vecchio", None);
    n.body = Some(vec![para("w", 40)]);
    let old = c.create_object(me, s, n).unwrap().object.id;
    let store = cs_store::Store::open(e._dir.path()).unwrap();
    store.delete_history(s, old).unwrap();
    let c = Core::open(e._dir.path(), Box::new(AllowAll)).unwrap(); // senza ricordi in memoria
    c.apply_ops(me, s, old, vec![Op::InsertBlock { after: None, block: para("x", 2) }]).unwrap();
    let h = c.history(me, s, old).unwrap();
    assert_eq!((h.len(), h[0].kind, h[0].words), (1, RevisionKind::Start, 40));
}

/// Suggestions by a commenter: re-sent updates merge into the same proposal, acceptance
/// applies and attributes the change to the author, conflicts are resolved with a three-way
/// merge, and every decision is stored on the comment.
#[test]
fn suggerimenti_proposti_accettati_rifiutati() {
    use crate::{NewProposal, ProposalKind};
    let dir = tempfile::tempdir().unwrap();
    let c = Core::open(dir.path(), Box::new(Roles)).unwrap();
    let anna = Actor::user(Uuid::now_v7(), "anna", false);
    let carla = Actor::user(Uuid::now_v7(), "carla", false);
    let lia = Actor::user(Uuid::now_v7(), "lia", false);
    let s = c.create_space(&anna, "Romanzo").unwrap().id;
    c.set_members(&anna, s, vec![
        Member { user: carla.user, role: Role::Commenter },
        Member { user: lia.user, role: Role::Reader },
    ]).unwrap();
    let text = |t: &str| cs_model::Block::paragraph(vec![Segment::text(t)]);
    let (b1, b2) = (text("Il fuoco era spento."), text("Fuori nevicava."));
    let (id1, id2) = (b1.id, b2.id);
    let mut n = new("capitolo", "Uno", None);
    n.body = Some(vec![b1.clone(), b2.clone()]);
    let doc = c.create_object(&anna, s, n).unwrap().object.id;
    let h1 = c.get_object(&anna, s, doc).unwrap().hashes[&id1];
    let modifica = |t: &str| {
        let mut d = text(t);
        d.id = id1;
        NewProposal { azione: ProposalKind::Modifica, blocco: Some(id1), base: Some(h1), prima: Some(b1.clone()), dopo: Some(d), nuovi: vec![], dopo_il_blocco: None, ..Default::default() }
    };
    // Il lettore non suggerisce; la commentatrice sì, e rimandare aggiorna la stessa proposta.
    assert!(matches!(c.suggest(&lia, s, doc, vec![modifica("x")]), Err(CoreError::Forbidden)));
    let first = c.suggest(&carla, s, doc, vec![modifica("Il fuoco era acceso.")]).unwrap();
    let again = c.suggest(&carla, s, doc, vec![modifica("Il fuoco era quasi spento.")]).unwrap();
    assert_eq!(first, again);
    let elimina = NewProposal { azione: ProposalKind::Eliminazione, blocco: Some(id2), base: None, prima: None, dopo: None, nuovi: vec![], dopo_il_blocco: None, ..Default::default() };
    let nuovo = text("Era sera.");
    let inserisci = NewProposal { azione: ProposalKind::Inserimento, blocco: None, base: None, prima: None, dopo: None, nuovi: vec![nuovo.clone()], dopo_il_blocco: Some(id1), ..Default::default() };
    let ids = c.suggest(&carla, s, doc, vec![elimina, inserisci]).unwrap();
    assert_eq!(c.open_suggestions(&anna, s, doc).unwrap().len(), 3);
    let views = c.comments_for_object(&anna, s, doc).unwrap();
    assert!(views.iter().all(|v| v.proposta.is_some()));
    // Chi commenta non accetta.
    assert!(matches!(c.accept_suggestion(&carla, s, first[0], None, None, false), Err(CoreError::Forbidden)));
    // Anna accetta la modifica: il testo cambia ed è attribuito a Carla.
    c.accept_suggestion(&anna, s, first[0], None, None, false).unwrap();
    let body = c.get_object(&anna, s, doc).unwrap().object.body.unwrap();
    assert_eq!(crate::history::texts(&body)[&id1], "Il fuoco era quasi spento.");
    assert_eq!(c.block_authors(&anna, s, doc).unwrap()[&id1].by, carla.user);
    assert!(c.accept_suggestion(&anna, s, first[0], None, None, false).is_err(), "già accettato");
    // Rifiuta l'eliminazione: resta archiviata.
    c.reject_suggestion(&anna, s, ids[0]).unwrap();
    let st = c.comments_for_object(&anna, s, doc).unwrap();
    let rejected = st.iter().find(|v| v.info.id == ids[0]).unwrap();
    assert_eq!((rejected.info.status.as_str(), rejected.deciso_da), ("rifiutato", Some(anna.user)));
    // Accetta l'inserimento: il paragrafo nuovo va dopo il primo.
    c.accept_suggestion(&anna, s, ids[1], None, None, false).unwrap();
    let body = c.get_object(&anna, s, doc).unwrap().object.body.unwrap();
    assert_eq!(body.iter().map(|b| b.id).collect::<Vec<_>>(), vec![id1, nuovo.id, id2]);
    // Una proposta su un blocco cambiato nel frattempo: conflitto, poi accettata con l'unione.
    let h1 = c.get_object(&anna, s, doc).unwrap().hashes[&id1];
    let mut d = text("Il fuoco era spento del tutto.");
    d.id = id1;
    let p = NewProposal { azione: ProposalKind::Modifica, blocco: Some(id1), base: Some(h1), prima: None, dopo: Some(d), nuovi: vec![], dopo_il_blocco: None, ..Default::default() };
    let sug = c.suggest(&carla, s, doc, vec![p]).unwrap()[0];
    let mut changed = text("Il fuoco, ormai, era quasi spento.");
    changed.id = id1;
    c.apply_ops(&anna, s, doc, vec![Op::UpdateBlock { id: id1, base: h1, block: changed }]).unwrap();
    assert!(matches!(c.accept_suggestion(&anna, s, sug, None, None, false), Err(CoreError::Conflict(_))));
    let current = c.get_object(&anna, s, doc).unwrap().hashes[&id1];
    let mut merged = text("Il fuoco, ormai, era spento del tutto.");
    merged.id = id1;
    c.accept_suggestion(&anna, s, sug, Some(merged), Some(current), false).unwrap();
    // Accetta tutti: quelli che si applicano; gli altri restano aperti.
    let mut d = text("Uno.");
    d.id = id1;
    let h1 = c.get_object(&anna, s, doc).unwrap().hashes[&id1];
    c.suggest(&carla, s, doc, vec![NewProposal { azione: ProposalKind::Modifica, blocco: Some(id1), base: Some(h1), prima: None, dopo: Some(d), nuovi: vec![], dopo_il_blocco: None, ..Default::default() }]).unwrap();
    let out = c.decide_all(&anna, s, doc, true).unwrap();
    assert_eq!((out.done, out.conflicts.len()), (1, 0));
    assert!(c.open_suggestions(&anna, s, doc).unwrap().is_empty());
}

/// Named versions can be renamed (with a note) and deleted, while unnamed revisions cannot;
/// an external edit turns into an unsigned "external" revision with no block authors.
#[test]
fn versioni_rinominate_eliminate_e_modifiche_esterne() {
    let e = env();
    let (c, me, s) = (&e.core, &e.me, e.space);
    let mut n = new("capitolo", "Uno", None);
    n.body = Some(vec![para("a", 20)]);
    let id = c.create_object(me, s, n).unwrap().object.id;
    let v = c.save_version(me, s, id, "Bozza", None).unwrap();
    // Rinomina, con nota.
    let r = c.rename_version(me, s, id, v.rev, "Prima stesura", Some("per l'editore")).unwrap();
    assert_eq!((r.name.as_deref(), r.note.as_deref()), (Some("Prima stesura"), Some("per l'editore")));
    assert!(c.rename_version(me, s, id, v.rev, " ", None).is_err());
    // Una revisione che non è una versione con nome non si rinomina né si elimina.
    let start = c.history(me, s, id).unwrap().into_iter().find(|r| r.kind == RevisionKind::Start).unwrap();
    assert!(c.delete_version(me, s, id, start.rev).is_err());
    c.delete_version(me, s, id, v.rev).unwrap();
    assert!(c.history(me, s, id).unwrap().iter().all(|r| r.kind != RevisionKind::Version));
    // Il testo iniziale si legge ancora (i suoi blocchi sono rimasti nell'archivio).
    assert!(c.revision(me, s, id, start.rev).is_ok());
    // Un file cambiato fuori dall'app: una revisione "esterna" senza autore.
    let store = cs_store::Store::open(e._dir.path()).unwrap();
    let mut o = store.read_object(s, id).unwrap().object;
    o.body = Some(vec![para("z", 5)]);
    store.write_object(s, &mut o).unwrap();
    c.handle_file_change(cs_store::FileChange { space: s, id });
    let h = c.history(me, s, id).unwrap();
    assert_eq!((h[0].kind, h[0].words), (RevisionKind::External, 5));
    assert!(c.block_authors(me, s, id).unwrap().is_empty(), "chi ha scritto fuori dall'app non si sa");
}

/// «Elimina la cronologia…» (5 dicembre 2026): solo l'elemento o anche ciò che contiene; il
/// testo e i suoi autori restano, la modifica dopo fa ripartire la cronologia.
#[test]
fn cronologia_eliminata_di_un_elemento_o_dell_albero() {
    let e = env();
    let (c, me, s) = (&e.core, &e.me, e.space);
    let mut n = new("capitolo", "Uno", None);
    n.body = Some(vec![para("a", 20)]);
    let cap = c.create_object(me, s, n).unwrap().object.id;
    let mut n = new("scena", "Scena", Some(cap));
    n.body = Some(vec![para("b", 20)]);
    let scena = c.create_object(me, s, n).unwrap().object.id;
    c.save_version(me, s, cap, "Bozza", None).unwrap();
    c.save_version(me, s, scena, "Bozza", None).unwrap();
    let all = c.history_usage(me, s, cap, true).unwrap();
    assert_eq!((all.objects.len(), all.contained), (2, 1));
    assert!(all.revisions >= 2 && all.bytes > 0);
    let solo = c.history_usage(me, s, cap, false).unwrap();
    assert_eq!((solo.objects, solo.contained), (vec![cap], 1));
    // Solo l'elemento: la scena tiene la sua.
    let freed = c.clear_history(me, s, cap, false).unwrap();
    assert_eq!(freed.revisions, solo.revisions);
    assert!(c.history(me, s, cap).unwrap().is_empty());
    assert!(!c.history(me, s, scena).unwrap().is_empty());
    assert_eq!(c.get_object(me, s, cap).unwrap().object.body.as_ref().map(Vec::len), Some(1), "il testo resta");
    // Una modifica dopo: la cronologia riparte.
    c.save_version(me, s, cap, "Dopo", None).unwrap();
    assert_eq!(c.history(me, s, cap).unwrap().len(), 1);
    // Tutto l'albero.
    c.clear_history(me, s, cap, true).unwrap();
    assert!(c.history(me, s, cap).unwrap().is_empty() && c.history(me, s, scena).unwrap().is_empty());
    assert_eq!(c.history_usage(me, s, cap, true).unwrap().bytes, 0);
}

/// Move proposals are anchored to the first moved block, re-sent as the same proposal and
/// applied only on acceptance (the author decides); a destination deleted before the decision
/// makes the proposal un-appliable.
#[test]
fn proposte_di_spostamento() {
    use crate::{NewProposal, ProposalKind};
    let dir = tempfile::tempdir().unwrap();
    let c = Core::open(dir.path(), Box::new(Roles)).unwrap();
    let anna = Actor::user(Uuid::now_v7(), "anna", false);
    let carla = Actor::user(Uuid::now_v7(), "carla", false);
    let s = c.create_space(&anna, "Romanzo").unwrap().id;
    c.set_members(&anna, s, vec![Member { user: carla.user, role: Role::Commenter }]).unwrap();
    let text = |t: &str| cs_model::Block::paragraph(vec![Segment::text(t)]);
    let h1 = cs_model::Block::heading(2, vec![Segment::text("Primo")]);
    let h2 = cs_model::Block::heading(2, vec![Segment::text("Secondo capitolo")]);
    let (a, b, z) = (text("Testo uno."), text("Testo due."), text("Fine."));
    let ids = [h1.id, a.id, h2.id, b.id, z.id];
    let mut n = new("capitolo", "Libro", None);
    n.body = Some(vec![h1.clone(), a.clone(), h2.clone(), b.clone(), z.clone()]);
    let doc = c.create_object(&anna, s, n).unwrap().object.id;
    let sposta = |blocchi: Vec<Uuid>, dopo: Option<Uuid>| NewProposal { azione: ProposalKind::Spostamento, blocchi, dopo_il_blocco: dopo, ..Default::default() };
    // Nessuno spostamento, o un blocco dopo sé stesso: non sono proposte.
    assert!(matches!(c.suggest(&carla, s, doc, vec![sposta(vec![h2.id, b.id], Some(a.id))]), Err(CoreError::Invalid(_))));
    assert!(matches!(c.suggest(&carla, s, doc, vec![sposta(vec![h2.id, b.id], Some(b.id))]), Err(CoreError::Invalid(_))));
    assert!(matches!(c.suggest(&carla, s, doc, vec![sposta(vec![Uuid::now_v7()], None)]), Err(CoreError::NotFound(_))));
    // Il secondo capitolo, con il suo testo, all'inizio; rimandarla aggiorna la stessa proposta.
    let first = c.suggest(&carla, s, doc, vec![sposta(vec![h2.id, b.id], Some(z.id))]).unwrap();
    let again = c.suggest(&carla, s, doc, vec![sposta(vec![h2.id, b.id], None)]).unwrap();
    assert_eq!(first, again);
    let views = c.comments_for_object(&anna, s, doc).unwrap();
    let v = views.iter().find(|v| v.info.id == first[0]).unwrap();
    assert_eq!(v.info.block, Some(h2.id), "ancorata al primo blocco spostato");
    let p = v.proposta.as_ref().unwrap();
    assert_eq!((p.etichetta.as_deref(), p.etichetta_dove.as_deref(), p.blocchi.len()), (Some("Secondo capitolo"), None, 2));
    assert!(matches!(c.accept_suggestion(&carla, s, first[0], None, None, false), Err(CoreError::Forbidden)));
    c.accept_suggestion(&anna, s, first[0], None, None, false).unwrap();
    let order = |c: &Core| c.get_object(&anna, s, doc).unwrap().object.body.unwrap().iter().map(|b| b.id).collect::<Vec<_>>();
    assert_eq!(order(&c), vec![ids[2], ids[3], ids[0], ids[1], ids[4]]);
    // Il punto d'arrivo eliminato prima della decisione: non si applica, si rifiuta.
    let p = c.suggest(&carla, s, doc, vec![sposta(vec![z.id], Some(h2.id))]).unwrap();
    let hz = c.get_object(&anna, s, doc).unwrap().hashes[&h2.id];
    c.apply_ops(&anna, s, doc, vec![Op::DeleteBlock { id: h2.id, base: hz }]).unwrap();
    assert!(matches!(c.accept_suggestion(&anna, s, p[0], None, None, false), Err(CoreError::Invalid(_))));
    c.reject_suggestion(&anna, s, p[0]).unwrap();
}

/// Field proposals remember the old value and accept only when it still matches (or is forced);
/// new-element proposals create the object only at acceptance, next to the document.
#[test]
fn proposte_di_campo_e_di_elemento_nuovo() {
    use crate::{NewProposal, ProposalKind};
    let dir = tempfile::tempdir().unwrap();
    let c = Core::open(dir.path(), Box::new(Roles)).unwrap();
    let anna = Actor::user(Uuid::now_v7(), "anna", false);
    let carla = Actor::user(Uuid::now_v7(), "carla", false);
    let s = c.create_space(&anna, "Romanzo").unwrap().id;
    c.set_members(&anna, s, vec![Member { user: carla.user, role: Role::Commenter }]).unwrap();
    let cap = c.create_object(&anna, s, new("capitolo", "Uno", None)).unwrap().object.id;
    let doc = c.create_object(&anna, s, new("scena", "Il rifugio", Some(cap))).unwrap().object.id;
    // Un campo: la proposta ricorda il valore di partenza.
    let campo = |v: Value| NewProposal { azione: ProposalKind::Campo, campo: Some("titolo".into()), valore: Some(v), ..Default::default() };
    assert!(matches!(c.suggest(&carla, s, doc, vec![campo(json!("Il rifugio"))]), Err(CoreError::Invalid(_))), "nessun cambiamento");
    let sconosciuto = NewProposal { azione: ProposalKind::Campo, campo: Some("colore".into()), valore: Some(json!("rosso")), ..Default::default() };
    assert!(matches!(c.suggest(&carla, s, doc, vec![sconosciuto]), Err(CoreError::Invalid(_))));
    let first = c.suggest(&carla, s, doc, vec![campo(json!("La baita"))]).unwrap();
    let again = c.suggest(&carla, s, doc, vec![campo(json!("Il rifugio alpino"))]).unwrap();
    assert_eq!(first, again, "stesso campo, stessa proposta");
    let views = c.comments_for_object(&anna, s, doc).unwrap();
    let v = views.iter().find(|v| v.info.id == first[0]).unwrap();
    assert!(v.info.block.is_none() && !v.info.detached, "sul documento, non staccata");
    let p = v.proposta.as_ref().unwrap();
    assert_eq!((p.valore_prima.clone(), p.valore.clone()), (Some(json!("Il rifugio")), Some(json!("Il rifugio alpino"))));
    // Il campo cambia prima della decisione: si accetta solo forzando.
    c.apply_ops(&anna, s, doc, vec![Op::SetField { field: "titolo".into(), value: Some(json!("Rifugio")) }]).unwrap();
    assert!(matches!(c.accept_suggestion(&anna, s, first[0], None, None, false), Err(CoreError::Changed(_))));
    assert!(matches!(c.accept_suggestion(&carla, s, first[0], None, None, true), Err(CoreError::Forbidden)));
    c.accept_suggestion(&anna, s, first[0], None, None, true).unwrap();
    assert_eq!(c.get_object(&anna, s, doc).unwrap().object.title(), "Il rifugio alpino");
    // Un elemento nuovo: si crea solo all'accettazione, accanto al documento.
    let text = |t: &str| cs_model::Block::paragraph(vec![Segment::text(t)]);
    let persona = NewProposal {
        azione: ProposalKind::Oggetto,
        tipo: Some("personaggio".into()),
        campi: [("nome".to_string(), json!("Mario"))].into(),
        nuovi: vec![text("La guida del rifugio.")],
        genitore: Some(cap),
        ..Default::default()
    };
    let senza_tipo = NewProposal { azione: ProposalKind::Oggetto, tipo: Some("drago".into()), campi: [("nome".to_string(), json!("X"))].into(), ..Default::default() };
    assert!(matches!(c.suggest(&carla, s, doc, vec![senza_tipo]), Err(CoreError::Invalid(_))));
    let a = c.suggest(&carla, s, doc, vec![persona.clone()]).unwrap();
    let b = c.suggest(&carla, s, doc, vec![persona]).unwrap();
    assert_ne!(a, b, "ogni elemento nuovo è una proposta a sé");
    assert_eq!(c.tree(&anna, s, Some(cap)).unwrap().len(), 1, "niente prima dell'accettazione");
    c.accept_suggestion(&anna, s, a[0], None, None, false).unwrap();
    let figli = c.tree(&anna, s, Some(cap)).unwrap();
    assert_eq!(figli.len(), 2);
    let views = c.comments_for_object(&anna, s, doc).unwrap();
    let creato = views.iter().find(|v| v.info.id == a[0]).unwrap().proposta.as_ref().unwrap().creato.unwrap();
    let o = c.get_object(&anna, s, creato).unwrap().object;
    assert_eq!((o.type_key.as_str(), o.title().as_str()), ("personaggio", "Mario"));
    assert_eq!(crate::history::texts(o.body.as_ref().unwrap()).values().next().unwrap(), "La guida del rifugio.");
    c.reject_suggestion(&anna, s, b[0]).unwrap();
}

/// A commenter cannot change the protected fields of a comment (author, status, decision,
/// anchor, type) — neither herself nor anyone else — but can edit its text.
#[test]
fn chi_commenta_non_falsifica_i_campi_del_suo_commento() {
    use cs_model::{COMMENT_AUTHOR, COMMENT_BLOCK, COMMENT_DECIDED_BY, COMMENT_OBJECT, COMMENT_STATUS, COMMENT_TYPE};
    let dir = tempfile::tempdir().unwrap();
    let c = Core::open(dir.path(), Box::new(Roles)).unwrap();
    let anna = Actor::user(Uuid::now_v7(), "anna", false);
    let carla = Actor::user(Uuid::now_v7(), "carla", false);
    let s = c.create_space(&anna, "Romanzo").unwrap().id;
    c.set_members(&anna, s, vec![Member { user: carla.user, role: Role::Commenter }]).unwrap();
    let doc = c.create_object(&anna, s, new("scena", "Il rifugio", None)).unwrap().object.id;
    scrivi(&c, &anna, s, doc, "La neve cadeva sul rifugio.");
    let blocco = c.get_object(&anna, s, doc).unwrap().object.body.unwrap()[0].id;
    let req = crate::NewComment {
        blocco,
        da: None,
        a: None,
        citazione: None,
        in_risposta_a: None,
        body: vec![Block::paragraph(vec![Segment::text("Bello.")])],
    };
    let commento = c.create_comment(&carla, s, req).unwrap().object.id;
    let autore = c.get_object(&anna, s, commento).unwrap().object.fields.get(COMMENT_AUTHOR).cloned();
    let campo = |f: &str, v: Value| vec![Op::SetField { field: f.into(), value: Some(v) }];
    // Autore, stato, decisione, ancora, tipo: per chi commenta non si toccano con le operazioni.
    for ops in [
        campo(COMMENT_AUTHOR, json!(anna.user.to_string())),
        campo(COMMENT_STATUS, json!("accettato")),
        campo(COMMENT_DECIDED_BY, json!(anna.user.to_string())),
        campo(COMMENT_OBJECT, json!(Uuid::now_v7().to_string())),
        campo(COMMENT_BLOCK, json!(Uuid::now_v7().to_string())),
        vec![Op::SetType { type_key: "capitolo".into() }],
    ] {
        assert!(matches!(c.apply_ops(&carla, s, commento, ops.clone()), Err(CoreError::Forbidden)), "{ops:?}");
    }
    let o = c.get_object(&anna, s, commento).unwrap().object;
    assert_eq!(o.type_key, COMMENT_TYPE);
    assert_eq!(o.fields.get(COMMENT_AUTHOR), autore.as_ref());
    assert_eq!(o.fields.get(COMMENT_STATUS).and_then(Value::as_str), Some("aperto"));
    // Il testo del suo commento invece sì.
    let corpo = o.body.unwrap()[0].clone();
    let mut nuovo = Block::paragraph(vec![Segment::text("Molto bello.")]);
    nuovo.id = corpo.id;
    c.apply_ops(&carla, s, commento, vec![Op::UpdateBlock { id: corpo.id, base: corpo.hash(), block: nuovo }]).unwrap();
    // Nemmeno chi modifica il documento cambia l'autore o il tipo di un commento.
    assert!(matches!(c.apply_ops(&anna, s, commento, campo(COMMENT_AUTHOR, json!(anna.user.to_string()))), Err(CoreError::Forbidden)));
    assert!(matches!(c.apply_ops(&anna, s, commento, vec![Op::SetType { type_key: "capitolo".into() }]), Err(CoreError::Forbidden)));
}

/// System, public and personal categories: who can create, change and delete them, object
/// assignment, moving and ordering; personal tags are visible and searchable by their owner
/// only, and deleting a category lets its children go while the objects stay.
#[test]
fn categorie_e_tag() {
    use crate::{CategoryKind, CategoryPatch, NewCategory};
    let dir = tempfile::tempdir().unwrap();
    let c = Core::open(dir.path(), Box::new(Roles)).unwrap();
    let admin = Actor::user(Uuid::now_v7(), "admin", true);
    let anna = Actor::user(Uuid::now_v7(), "anna", false);
    let bruno = Actor::user(Uuid::now_v7(), "bruno", false);
    let carla = Actor::user(Uuid::now_v7(), "carla", false);
    let s = c.create_space(&anna, "Romanzo").unwrap().id;
    c.set_members(&anna, s, vec![Member { user: bruno.user, role: Role::Commenter }]).unwrap();
    let doc = c.create_object(&anna, s, new("scena", "Il rifugio", None)).unwrap().object.id;
    let altro = c.create_object(&anna, s, new("scena", "La valle", None)).unwrap().object.id;
    let nuova = |nome: &str, genitore, tipo| NewCategory { nome: nome.into(), genitore, tipo: Some(tipo), descrizione: String::new() };
    let rinomina = |n: &str| CategoryPatch { nome: Some(n.into()), ..Default::default() };

    // Le categorie di sistema ci sono subito; le cambia solo un amministratore.
    let sistema = c.categories(&anna).unwrap();
    let stato = sistema.iter().find(|v| v.category.nome == "Stato del lavoro").unwrap().category.id;
    assert!(sistema.iter().all(|v| v.category.tipo == CategoryKind::Sistema && !v.modificabile));
    assert!(matches!(c.update_category(&anna, stato, rinomina("X")), Err(CoreError::Forbidden)));
    c.update_category(&admin, stato, rinomina("Stato")).unwrap();
    assert!(c.categories(&carla).unwrap().iter().any(|v| v.category.id == stato && v.category.nome == "Stato"));
    let idea = sistema.iter().find(|v| v.category.nome == "Idea").unwrap().category.id;
    c.delete_category(&admin, idea).unwrap();
    assert!(!c.categories(&anna).unwrap().iter().any(|v| v.category.id == idea), "eliminata, e non torna");
    // Le pubbliche le crea un amministratore.
    assert!(matches!(c.create_category(&anna, nuova("Luoghi", None, CategoryKind::Pubblica)), Err(CoreError::Forbidden)));
    let luoghi = c.create_category(&admin, nuova("Luoghi", None, CategoryKind::Pubblica)).unwrap().id;
    let monti = c.create_category(&admin, nuova("Montagna", Some(luoghi), CategoryKind::Pubblica)).unwrap().id;
    assert!(matches!(c.create_category(&admin, nuova("montagna", Some(luoghi), CategoryKind::Pubblica)), Err(CoreError::Invalid(_))), "nome doppio");
    // Le personali: le vedono l'autore e chi accede ai suoi spazi; le cambia solo l'autore.
    let mie = c.create_category(&anna, nuova("Da rileggere", None, CategoryKind::Personale)).unwrap().id;
    let viste = |a: &Actor| c.categories(a).unwrap().into_iter().map(|v| v.category.id).collect::<Vec<_>>();
    assert!(viste(&anna).contains(&mie) && viste(&bruno).contains(&mie) && !viste(&carla).contains(&mie));
    assert!(matches!(c.update_category(&bruno, mie, rinomina("Mia")), Err(CoreError::Forbidden)));
    assert!(matches!(c.update_category(&admin, mie, rinomina("Mia")), Err(CoreError::NotFound(_))), "l'amministratore non la vede");
    assert!(matches!(c.create_category(&bruno, nuova("Dentro", Some(mie), CategoryKind::Personale)), Err(CoreError::Invalid(_))));
    // Niente cicli; spostare tra le sorelle.
    assert!(matches!(c.update_category(&admin, luoghi, CategoryPatch { genitore: Some(Some(monti)), ..Default::default() }), Err(CoreError::Invalid(_))));
    let mare = c.create_category(&admin, nuova("Mare", Some(luoghi), CategoryKind::Pubblica)).unwrap().id;
    c.update_category(&admin, mare, CategoryPatch { sposta: Some("su".into()), ..Default::default() }).unwrap();
    let ordine: Vec<Uuid> = c.categories(&admin).unwrap().into_iter().filter(|v| v.category.genitore == Some(luoghi)).map(|v| v.category.id).collect();
    assert_eq!(ordine, [mare, monti]);

    // Categorie sugli oggetti: solo quelle che si vedono.
    c.apply_ops(&anna, s, doc, vec![Op::AddCategory { category: monti }, Op::AddCategory { category: mie }, Op::AddCategory { category: stato }]).unwrap();
    assert_eq!(c.get_object(&anna, s, doc).unwrap().object.categorie, [monti, mie, stato]);
    assert_eq!(c.category_objects(&anna, monti, false).unwrap().len(), 1);
    assert_eq!(c.category_objects(&bruno, luoghi, true).unwrap()[0].title, "Il rifugio");
    assert!(c.category_objects(&anna, luoghi, false).unwrap().is_empty());
    assert!(c.category_objects(&carla, mie, false).is_err());
    assert_eq!(c.categories(&anna).unwrap().iter().find(|v| v.category.id == monti).unwrap().oggetti, 1);

    // Tag personali: di chi li mette, sugli oggetti che legge.
    assert_eq!(c.change_tags(&anna, s, doc, &["  #Montagna  innevata ".into(), "montagna innevata".into()], &[]).unwrap(), ["Montagna innevata"]);
    c.change_tags(&anna, s, altro, &["Montagna innevata".into(), "valle".into()], &[]).unwrap();
    c.change_tags(&bruno, s, doc, &["da discutere".into()], &[]).unwrap();
    assert!(c.change_tags(&carla, s, doc, &["x".into()], &[]).is_err(), "non lo legge");
    assert_eq!(c.tags(&anna).unwrap()[0], crate::TagCount { tag: "Montagna innevata".into(), oggetti: 2 });
    assert_eq!(c.tags(&bruno).unwrap(), [crate::TagCount { tag: "da discutere".into(), oggetti: 1 }]);
    assert_eq!(c.object_tags(&bruno, s, doc).unwrap(), ["da discutere"]);
    assert_eq!(c.tag_objects(&anna, "MONTAGNA innevata").unwrap().len(), 2);
    assert!(c.tag_objects(&bruno, "montagna innevata").unwrap().is_empty());
    assert_eq!(c.search(&anna, s, "innevata", 10).unwrap().len(), 2, "i propri tag si cercano");
    assert!(c.search(&bruno, s, "innevata", 10).unwrap().is_empty());
    assert_eq!(c.change_tags(&anna, s, doc, &[], &["montagna INNEVATA".into()]).unwrap(), Vec::<String>::new());

    // Eliminare una categoria: le sue figlie se ne vanno, gli oggetti restano.
    assert_eq!(c.delete_category(&admin, luoghi).unwrap(), 3);
    assert!(c.category_objects(&anna, monti, false).is_err());
    c.apply_ops(&anna, s, doc, vec![Op::RemoveCategory { category: mie }]).unwrap();
    assert!(!c.get_object(&anna, s, doc).unwrap().object.categorie.contains(&mie));
}

// --- spazi cifrati (fase 10.5) -----------------------------------------------------------

/// Recursively searches the files under `dir` for the given bytes, returning the paths of the
/// files that contain them. Used by the encryption tests to assert that no plaintext secret is
/// left on disk.
fn grep_tree(dir: &std::path::Path, needle: &str) -> Vec<String> {
    let mut hits = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            hits.extend(grep_tree(&p, needle));
        } else if std::fs::read(&p).unwrap_or_default().windows(needle.len()).any(|w| w == needle.as_bytes()) {
            hits.push(p.display().to_string());
        }
    }
    hits
}

/// Inserts one paragraph with the given text into an object, unwrapping the `apply_ops`
/// result (it must succeed).
fn scrivi(c: &Core, me: &Actor, s: Uuid, id: Uuid, testo: &str) {
    let par = Block::paragraph(vec![Segment::text(testo)]);
    c.apply_ops(me, s, id, vec![Op::InsertBlock { after: None, block: par }]).unwrap();
}

/// Encrypted spaces: nothing plaintext on disk while locked (`cache.db` and the encrypted
/// cache included), read/write after unlocking, reopening with the right keyring, and space
/// passwords.
#[test]
fn spazio_cifrato_dal_nucleo() {
    let dir = tempfile::tempdir().unwrap();
    let c = Core::open(dir.path(), Box::new(AllowAll)).unwrap();
    let me = Actor::local();
    let (kr, mk, _) = cs_crypto::Keyring::create("pw").unwrap();
    let s = c.create_encrypted_space(&me, "Il quaderno nero", &mk, kr.id).unwrap().id;
    assert_eq!(c.seal_state(s), cifratura::SealState { cifrato: true, aperto: true });
    let cap = c.create_object(&me, s, new("capitolo", "Il pozzo dei desideri", None)).unwrap().object.id;
    scrivi(&c, &me, s, cap, "La chiave era sotto il melograno.");
    c.save_version(&me, s, cap, "Versione del bosco", None).unwrap();
    assert_eq!(c.search(&me, s, "melograno", 10).unwrap().len(), 1);
    assert_eq!(c.list_spaces(&me).unwrap().iter().find(|m| m.id == s).unwrap().name, "Il quaderno nero");

    // Bloccato: il nome non si vede, le letture rispondono «bloccato».
    c.lock_space(s).unwrap();
    assert_eq!(c.seal_state(s), cifratura::SealState { cifrato: true, aperto: false });
    assert_eq!(c.list_spaces(&me).unwrap().iter().find(|m| m.id == s).unwrap().name, cs_store::LOCKED_NAME);
    assert!(matches!(c.get_object(&me, s, cap), Err(CoreError::Locked(x)) if x == s));
    assert!(c.search(&me, s, "melograno", 10).unwrap_or_default().is_empty());
    // Su disco, nessun testo in chiaro (cache.db compreso).
    for secret in ["quaderno", "pozzo", "melograno", "bosco"] {
        assert!(grep_tree(dir.path(), secret).is_empty(), "«{secret}»: {:?}", grep_tree(dir.path(), secret));
    }
    assert!(dir.path().join("spaces").join(s.to_string()).join("cache.cifrata").exists());

    // Riaperto (dall'istantanea): tutto torna.
    let (kr2, mk2, _) = cs_crypto::Keyring::create("altro").unwrap();
    assert!(c.unlock_space(&me, s, &mk2, kr2.id).is_err(), "un altro portachiavi non apre");
    c.unlock_space(&me, s, &mk, kr.id).unwrap();
    assert_eq!(c.search(&me, s, "melograno", 10).unwrap().len(), 1);
    assert_eq!(c.get_object(&me, s, cap).unwrap().object.fields["titolo"], json!("Il pozzo dei desideri"));
    // Anche dopo un riavvio dell'app.
    c.lock_all();
    drop(c);
    let c = Core::open(dir.path(), Box::new(AllowAll)).unwrap();
    assert!(matches!(c.get_object(&me, s, cap), Err(CoreError::Locked(_))));
    c.unlock_space(&me, s, &mk, kr.id).unwrap();
    assert_eq!(c.search(&me, s, "melograno", 10).unwrap().len(), 1);
    // Password dello spazio.
    c.set_space_password(&me, s, Some("pw dello spazio")).unwrap();
    c.lock_space(s).unwrap();
    assert!(c.unlock_space_with_password(&me, s, "sbagliata").is_err());
    c.unlock_space_with_password(&me, s, "pw dello spazio").unwrap();
    assert_eq!(c.search(&me, s, "melograno", 10).unwrap().len(), 1);
}

/// Encrypting and decrypting an existing space rewrites everything (history and trash
/// included, so nothing plaintext is left), and only the right keyring opens it again.
#[test]
fn cifrare_e_decifrare_uno_spazio_esistente() {
    let e = env();
    let (c, me, s) = (&e.core, &e.me, e.space);
    let cap = c.create_object(me, s, new("capitolo", "La torre di sale", None)).unwrap().object.id;
    scrivi(c, me, s, cap, "Il guardiano contava le onde.");
    c.save_version(me, s, cap, "Prima marea", None).unwrap();
    let vecchio = c.create_object(me, s, new("capitolo", "La barca rovesciata", None)).unwrap().object.id;
    scrivi(c, me, s, vecchio, "Remi spezzati sulla sabbia.");
    c.trash_object(me, s, vecchio).unwrap();
    let dir = e._dir.path();
    assert!(!grep_tree(dir, "guardiano").is_empty(), "prima: in chiaro");

    let (kr, mk, _) = cs_crypto::Keyring::create("pw").unwrap();
    assert_eq!(c.encrypt_space(me, s, &mk, kr.id).unwrap(), 1);
    c.lock_space(s).unwrap();
    for secret in ["torre", "guardiano", "marea", "rifugio", "barca", "Remi"] {
        let hits = grep_tree(dir, secret);
        assert!(hits.is_empty(), "«{secret}» resta in chiaro: {hits:?}");
    }
    // Riaperto: c'è tutto, anche la cronologia e il cestino.
    c.unlock_space(me, s, &mk, kr.id).unwrap();
    assert_eq!(c.search(me, s, "guardiano", 10).unwrap().len(), 1);
    assert_eq!(c.get_object(me, s, cap).unwrap().object.fields["titolo"], json!("La torre di sale"));
    let trash = c.trash(me).unwrap();
    assert_eq!(trash.trash.len(), 1);
    c.restore_object(me, vecchio).unwrap();
    assert_eq!(c.search(me, s, "Remi", 10).unwrap().len(), 1);
    assert!(c.encrypt_space(me, s, &mk, kr.id).is_err(), "già cifrato");

    // E di nuovo in chiaro.
    assert_eq!(c.decrypt_space(me, s).unwrap(), 2);
    assert_eq!(c.seal_state(s), cifratura::SealState { cifrato: false, aperto: false });
    assert!(!grep_tree(dir, "guardiano").is_empty());
    assert!(!dir.join("spaces").join(s.to_string()).join("cache.cifrata").exists());
    assert_eq!(c.search(me, s, "guardiano", 10).unwrap().len(), 1);
    assert_eq!(c.list_spaces(me).unwrap().iter().find(|m| m.id == s).unwrap().name, "Il rifugio");
}

/// Images in the trash and their reduced copies are encrypted too when the space is sealed,
/// and come back in clear on restore.
#[test]
fn cifrando_le_immagini_del_cestino_e_le_copie_ridotte_non_restano_in_chiaro() {
    let e = env();
    let (c, me, s) = (&e.core, &e.me, e.space);
    let dir = e._dir.path();
    let gif = |segno: &str| {
        let mut b = b"GIF89a\x02\x00\x03\x00\x80\x00\x00\xff\xff\xff\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;".to_vec();
        b.extend_from_slice(segno.as_bytes());
        b
    };
    let con_immagine = |titolo: &str, segno: &str| {
        let info = c.put_media(me, s, &gif(segno)).unwrap();
        let mut req = new("nota", titolo, None);
        req.body = Some(vec![cs_model::Block::new(BlockKind::Image(cs_model::Image { src: info.src.clone(), ..Default::default() }))]);
        (c.create_object(me, s, req).unwrap().object.id, info.src.strip_prefix("media/").unwrap().to_owned())
    };
    let (nel_cestino, img_cestino) = con_immagine("Via", "SEGNOCESTINO");
    let (_, img_viva) = con_immagine("Resta", "SEGNOVIVA");
    c.trash_object(me, s, nel_cestino).unwrap();
    c.read_media_variant(me, s, &img_viva, "240", |b, k| Some(([b, b"COPIARIDOTTA"].concat(), k))).unwrap();
    assert!(!grep_tree(dir, "COPIARIDOTTA").is_empty() && !grep_tree(dir, "SEGNOCESTINO").is_empty());

    let (kr, mk, _) = cs_crypto::Keyring::create("pw").unwrap();
    c.encrypt_space(me, s, &mk, kr.id).unwrap();
    c.lock_space(s).unwrap();
    for segno in ["SEGNOCESTINO", "SEGNOVIVA", "COPIARIDOTTA"] {
        let hits = grep_tree(dir, segno);
        assert!(hits.is_empty(), "«{segno}» resta in chiaro: {hits:?}");
    }
    // Aperto, l'immagine torna con l'oggetto.
    c.unlock_space(me, s, &mk, kr.id).unwrap();
    c.restore_object(me, nel_cestino).unwrap();
    assert_eq!(c.read_media(me, s, &img_cestino).unwrap().1, gif("SEGNOCESTINO"));
    // Decifrato con l'immagine nel cestino: dopo si ripristina e si legge.
    c.trash_object(me, s, nel_cestino).unwrap();
    c.store.delete_media(s, &img_cestino).unwrap();
    c.decrypt_space(me, s).unwrap();
    c.restore_object(me, nel_cestino).unwrap();
    assert_eq!(c.read_media(me, s, &img_cestino).unwrap().1, gif("SEGNOCESTINO"));
}

/// An interrupted decryption (one file already rewritten in clear, another still sealed)
/// resumes from the snapshot on the next open and converts everything anyway.
#[test]
fn decifrare_interrotto_a_meta_si_riprende() {
    let dir = tempfile::tempdir().unwrap();
    let me = Actor::local();
    let (kr, mk, _) = cs_crypto::Keyring::create("pw").unwrap();
    let (s, uno, due);
    {
        let c = Core::open(dir.path(), Box::new(AllowAll)).unwrap();
        s = c.create_encrypted_space(&me, "Il quaderno nero", &mk, kr.id).unwrap().id;
        uno = c.create_object(&me, s, new("capitolo", "Uno", None)).unwrap().object.id;
        scrivi(&c, &me, s, uno, "Il guardiano contava le onde.");
        due = c.create_object(&me, s, new("capitolo", "Due", None)).unwrap().object.id;
        scrivi(&c, &me, s, due, "Remi spezzati sulla sabbia.");
        // Come un'interruzione a metà: un file già riscritto in chiaro, l'altro ancora cifrato,
        // e `space.json` con i suoi slot.
        let mut o = c.get_object(&me, s, uno).unwrap().object;
        o.prepare().unwrap();
        c.lock_all();
        std::fs::write(c.store.object_path(s, uno), o.to_file_bytes()).unwrap();
    }
    let c = Core::open(dir.path(), Box::new(AllowAll)).unwrap();
    c.unlock_space(&me, s, &mk, kr.id).unwrap();
    assert_eq!(c.decrypt_space(&me, s).unwrap(), 2, "la conversione si riprende");
    assert_eq!(c.seal_state(s), cifratura::SealState { cifrato: false, aperto: false });
    assert_eq!(c.search(&me, s, "guardiano", 10).unwrap().len(), 1);
    assert_eq!(c.search(&me, s, "Remi", 10).unwrap().len(), 1);
    assert_eq!(c.list_spaces(&me).unwrap().iter().find(|m| m.id == s).unwrap().name, "Il quaderno nero");
}

/// If the clear rewrite fails midway, `space.json` keeps its encryption slots, so the space
/// can be reopened and the conversion retried from where it stopped.
#[test]
fn decifrare_toglie_gli_slot_solo_alla_fine() {
    // Se la riscrittura in chiaro si ferma per un errore, `space.json` tiene gli slot: lo
    // spazio si riapre e la conversione si rifà.
    let dir = tempfile::tempdir().unwrap();
    let me = Actor::local();
    let (kr, mk, _) = cs_crypto::Keyring::create("pw").unwrap();
    let c = Core::open(dir.path(), Box::new(AllowAll)).unwrap();
    let s = c.create_encrypted_space(&me, "Il quaderno nero", &mk, kr.id).unwrap().id;
    let uno = c.create_object(&me, s, new("capitolo", "Uno", None)).unwrap().object.id;
    scrivi(&c, &me, s, uno, "Il guardiano contava le onde.");
    let path = c.store.object_path(s, uno);
    let objects = path.parent().unwrap().to_owned();
    // Il guasto: la cartella degli oggetti non si scrive più, così la riscrittura fallisce. Da
    // root (la CI gira in un container) i permessi non fermano nessuno: allora l'oggetto
    // diventa illeggibile, e la conversione si ferma lo stesso.
    let original = std::fs::read(&path).unwrap();
    #[cfg(unix)]
    let read_only = {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&objects, std::fs::Permissions::from_mode(0o500)).unwrap();
        let probe = objects.join(".prova-permessi");
        let enforced = std::fs::write(&probe, b"x").is_err();
        if !enforced {
            let _ = std::fs::remove_file(&probe);
            std::fs::set_permissions(&objects, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        enforced
    };
    #[cfg(not(unix))]
    let read_only = false;
    if !read_only {
        std::fs::write(&path, b"{ non e' un oggetto").unwrap();
    }
    assert!(c.decrypt_space(&me, s).is_err());
    #[cfg(unix)]
    if read_only {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&objects, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    std::fs::write(&path, &original).unwrap();
    let meta: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("spaces").join(s.to_string()).join("space.json")).unwrap()).unwrap();
    assert!(meta.get("cifratura").is_some(), "gli slot sono stati tolti prima dei file");
    assert!(c.seal_state(s).cifrato);
    c.decrypt_space(&me, s).unwrap();
    assert_eq!(c.search(&me, s, "guardiano", 10).unwrap().len(), 1);
}

/// A deleted encrypted space is restored still encrypted — in the same session and, after a
/// restart, closed and unlocked again with the keyring.
#[test]
fn spazio_cifrato_eliminato_si_ripristina_cifrato() {
    let dir = tempfile::tempdir().unwrap();
    let me = Actor::local();
    let (kr, mk, _) = cs_crypto::Keyring::create("pw").unwrap();
    let (s, cap, altro);
    {
        let c = Core::open(dir.path(), Box::new(AllowAll)).unwrap();
        s = c.create_encrypted_space(&me, "Il quaderno nero", &mk, kr.id).unwrap().id;
        cap = c.create_object(&me, s, new("capitolo", "La torre di sale", None)).unwrap().object.id;
        scrivi(&c, &me, s, cap, "Il guardiano contava le onde.");
        altro = c.create_object(&me, s, new("capitolo", "La barca", None)).unwrap().object.id;
        scrivi(&c, &me, s, altro, "Remi spezzati sulla sabbia.");
        c.delete_space(&me, s).unwrap();
        // Nella stessa sessione (chiavi ancora in memoria): torna cifrato, con il suo nome.
        assert_eq!(c.restore_object(&me, cap).unwrap(), s);
        assert_eq!(c.seal_state(s), cifratura::SealState { cifrato: true, aperto: true });
        assert_eq!(c.list_spaces(&me).unwrap().iter().find(|m| m.id == s).unwrap().name, "Il quaderno nero");
        assert_eq!(c.search(&me, s, "guardiano", 10).unwrap().len(), 1);
        assert!(grep_tree(dir.path(), "guardiano").is_empty(), "ripristinato in chiaro");
        c.delete_space(&me, s).unwrap();
        c.lock_all();
    }
    // Dopo un riavvio: lo spazio torna chiuso, si apre con il portachiavi e il cestino si legge.
    let c = Core::open(dir.path(), Box::new(AllowAll)).unwrap();
    assert!(matches!(c.restore_object(&me, cap), Err(CoreError::Locked(x)) if x == s));
    assert_eq!(c.seal_state(s), cifratura::SealState { cifrato: true, aperto: false });
    c.unlock_space(&me, s, &mk, kr.id).unwrap();
    assert_eq!(c.restore_object(&me, cap).unwrap(), s);
    assert_eq!(c.restore_object(&me, altro).unwrap(), s);
    assert_eq!(c.list_spaces(&me).unwrap().iter().find(|m| m.id == s).unwrap().name, "Il quaderno nero");
    assert_eq!(c.search(&me, s, "Remi", 10).unwrap().len(), 1);
    c.lock_all();
    for segreto in ["guardiano", "Remi", "quaderno"] {
        assert!(grep_tree(dir.path(), segreto).is_empty(), "«{segreto}» in chiaro");
    }
}

/// Exporting from an encrypted space and importing into a plaintext one rewrites ids and
/// internal references and copies images, keeping the originals; a locked space does not
/// export.
#[test]
fn pacchetto_da_uno_spazio_cifrato_a_uno_in_chiaro() {
    let dir = tempfile::tempdir().unwrap();
    let c = Core::open(dir.path(), Box::new(AllowAll)).unwrap();
    let me = Actor::local();
    let (kr, mk, _) = cs_crypto::Keyring::create("pw").unwrap();
    let segreto = c.create_encrypted_space(&me, "Segreto", &mk, kr.id).unwrap().id;
    let romanzo = c.create_object(&me, segreto, new("romanzo", "La valle", None)).unwrap().object.id;
    let cap = c.create_object(&me, segreto, new("capitolo", "Uno", Some(romanzo))).unwrap().object.id;
    let cap2 = c.create_object(&me, segreto, new("capitolo", "Due", Some(romanzo))).unwrap().object.id;
    let gif = b"GIF89a\x02\x00\x03\x00\x80\x00\x00\xff\xff\xff\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";
    let img = c.put_media(&me, segreto, gif).unwrap();
    // Nel capitolo uno: un riferimento al capitolo due (dentro il pacchetto) e un'immagine.
    let par = Block::paragraph(vec![Segment::text("Vedi "), Segment::reference(cap2, "Due"), Segment::text(" e il ghiacciaio.")]);
    let image = Block::new(BlockKind::Image(cs_model::Image { src: img.src.clone(), alt: "punto".into(), ..Default::default() }));
    c.apply_ops(&me, segreto, cap, vec![Op::InsertBlock { after: None, block: par }]).unwrap();
    let first = c.get_object(&me, segreto, cap).unwrap().object.body.unwrap()[0].id;
    c.apply_ops(&me, segreto, cap, vec![Op::InsertBlock { after: Some(first), block: image }]).unwrap();

    let pkg = c.export_package(&me, segreto, Some(romanzo), true).unwrap();
    assert_eq!((pkg.oggetti.len(), pkg.immagini.len(), pkg.radici.clone()), (3, 1, vec![romanzo]));
    let json = serde_json::to_string(&pkg).unwrap();
    assert!(json.contains("ghiacciaio"), "in chiaro");
    let pkg: crate::Package = serde_json::from_str(&json).unwrap();

    // Importato in uno spazio in chiaro: tre oggetti nuovi, stesso albero, riferimento interno
    // riscritto, immagine copiata; gli originali restano.
    let chiaro = c.create_space(&me, "Chiaro").unwrap().id;
    assert_eq!(c.import_package(&me, chiaro, None, pkg).unwrap(), 3);
    let roots = c.tree(&me, chiaro, None).unwrap();
    assert_eq!(titles(&roots), ["La valle"]);
    let new_romanzo = roots[0].info.id;
    assert_ne!(new_romanzo, romanzo);
    let kids = c.tree(&me, chiaro, Some(new_romanzo)).unwrap();
    assert_eq!(titles(&kids), ["Uno", "Due"]);
    let uno = c.get_object(&me, chiaro, kids[0].info.id).unwrap().object;
    let body = serde_json::to_string(&uno.body).unwrap();
    assert!(body.contains(&kids[1].info.id.to_string()), "il riferimento punta al «Due» nuovo");
    assert!(!body.contains(&cap2.to_string()));
    assert_ne!(uno.body.as_ref().unwrap()[0].id, first, "blocchi con id nuovi");
    let name = img.src.strip_prefix("media/").unwrap();
    assert_eq!(c.read_media(&me, chiaro, name).unwrap().1, gif);
    assert!(!grep_tree(&dir.path().join("spaces").join(chiaro.to_string()), "ghiacciaio").is_empty(), "in chiaro su disco");
    assert_eq!(c.search(&me, chiaro, "ghiacciaio", 10).unwrap().len(), 1);
    // Gli originali ci sono ancora; lo stesso pacchetto si può importare di nuovo.
    assert!(c.get_object(&me, segreto, cap).is_ok());
    let again = c.export_package(&me, segreto, None, true).unwrap();
    assert_eq!(c.import_package(&me, chiaro, None, again).unwrap(), 3);
    // Uno spazio bloccato non si esporta.
    c.lock_space(segreto).unwrap();
    assert!(matches!(c.export_package(&me, segreto, None, true), Err(CoreError::Locked(_))));
}

/// Tags of encrypted spaces live in sealed envelopes (also after locking, and after a new
/// seal), while plaintext spaces keep them readable; decrypting puts them back in clear.
#[test]
fn tag_degli_spazi_cifrati_in_busta() {
    let dir = tempfile::tempdir().unwrap();
    let c = Core::open(dir.path(), Box::new(AllowAll)).unwrap();
    let me = Actor::local();
    let (kr, mk, _) = cs_crypto::Keyring::create("pw").unwrap();
    let chiaro = c.create_space(&me, "Chiaro").unwrap().id;
    let nota = c.create_object(&me, chiaro, new("nota", "Lista", None)).unwrap().object.id;
    c.change_tags(&me, chiaro, nota, &["spesa".into()], &[]).unwrap();
    let s = c.create_encrypted_space(&me, "Segreto", &mk, kr.id).unwrap().id;
    let cap = c.create_object(&me, s, new("capitolo", "Uno", None)).unwrap().object.id;
    c.change_tags(&me, s, cap, &["tradimento".into()], &[]).unwrap();
    let tags_dir = dir.path().join("tag");
    assert!(grep_tree(&tags_dir, "tradimento").is_empty(), "il tag dello spazio cifrato è in busta");
    assert!(!grep_tree(&tags_dir, "spesa").is_empty(), "quello dello spazio in chiaro no");
    assert_eq!(c.object_tags(&me, s, cap).unwrap(), ["tradimento"]);
    assert_eq!(c.tags(&me).unwrap().len(), 2);
    // Bloccato: il tag non si vede, e cambiare i tag di «Chiaro» non perde la busta.
    c.lock_space(s).unwrap();
    assert_eq!(c.tags(&me).unwrap().len(), 1);
    c.change_tags(&me, chiaro, nota, &["casa".into()], &[]).unwrap();
    c.unlock_space(&me, s, &mk, kr.id).unwrap();
    assert_eq!(c.object_tags(&me, s, cap).unwrap(), ["tradimento"]);
    // Decifrato: il tag torna in chiaro; cifrato di nuovo: in busta.
    c.decrypt_space(&me, s).unwrap();
    assert!(!grep_tree(&tags_dir, "tradimento").is_empty());
    assert_eq!(c.object_tags(&me, s, cap).unwrap(), ["tradimento"]);
    c.encrypt_space(&me, s, &mk, kr.id).unwrap();
    assert!(grep_tree(&tags_dir, "tradimento").is_empty());
    assert_eq!(c.object_tags(&me, s, cap).unwrap(), ["tradimento"]);
}

/// Moving an object into another space carries its children, history and comments with it, and
/// the tree, search and trash stay coherent; moving into the trash or under a foreign parent
/// is refused.
#[test]
fn spostare_in_un_altro_spazio() {
    let e = env();
    let (c, me, a) = (&e.core, &e.me, e.space);
    let b = c.create_space(me, "Il bivacco").unwrap().id;
    let gia = c.create_object(me, b, new("capitolo", "Già lì", None)).unwrap().object.id;
    let dentro = c.create_object(me, b, new("capitolo", "Contenitore", None)).unwrap().object.id;
    // In A: un capitolo con una scena figlia, un commento e una versione salvata.
    let cap = c.create_object(me, a, new("capitolo", "La frana", None)).unwrap().object.id;
    let scena = c.create_object(me, a, new("scena", "Sotto i sassi", Some(cap))).unwrap().object.id;
    scrivi(c, me, a, cap, "Il ghiaione si mosse di notte.");
    c.save_version(me, a, cap, "Prima stesura", None).unwrap();
    let blocco = c.get_object(me, a, cap).unwrap().object.body.unwrap()[0].id;
    let commento: comment::NewComment = serde_json::from_value(json!({ "blocco": blocco, "body": [Block::paragraph(vec![Segment::text("Di notte?")])] })).unwrap();
    let com = c.create_comment(me, a, commento).unwrap().object.id;
    let resta = c.create_object(me, a, new("capitolo", "Resta qui", None)).unwrap().object.id;

    // In fondo al primo livello di B.
    c.move_to_space(me, a, cap, b, None, None).unwrap();
    assert_eq!(titles(&c.tree(me, a, None).unwrap()), ["Resta qui"]);
    assert_eq!(titles(&c.tree(me, b, None).unwrap()), ["Già lì", "Contenitore", "La frana"]);
    assert_eq!(titles(&c.tree(me, b, Some(cap)).unwrap()), ["Sotto i sassi"]);
    assert!(matches!(c.get_object(me, a, cap), Err(CoreError::NotFound(_))));
    assert_eq!(c.search(me, b, "ghiaione", 10).unwrap().len(), 1);
    assert!(c.search(me, a, "ghiaione", 10).unwrap().is_empty());
    let names: Vec<_> = c.history(me, b, cap).unwrap().into_iter().filter_map(|r| r.name).collect();
    assert_eq!(names, ["Prima stesura"], "la cronologia va con l'oggetto");
    assert!(c.comments_for_object(me, b, cap).unwrap().iter().any(|x| x.info.id == com), "il commento anche");
    let _ = (scena, resta, gia);
    // Dentro un oggetto di A, nella prima posizione; e dentro sé stesso no.
    c.move_to_space(me, b, cap, a, Some(resta), Some(0)).unwrap();
    assert_eq!(titles(&c.tree(me, a, Some(resta)).unwrap()), ["La frana"]);
    assert!(c.move_to_space(me, a, cap, b, Some(cap), None).is_err());
    assert!(c.move_to_space(me, a, resta, b, Some(Uuid::now_v7()), None).is_err(), "genitore che non è nello spazio di arrivo");
    // Nello stesso spazio è un normale spostamento.
    c.move_to_space(me, a, cap, a, None, Some(0)).unwrap();
    assert_eq!(titles(&c.tree(me, a, None).unwrap()), ["La frana", "Resta qui"]);
    // Nel cestino no.
    let trash = c.trash(me).unwrap().id;
    assert!(c.move_to_space(me, a, cap, trash, None, None).is_err());
    let _ = dentro;
}

/// Moving between an encrypted and a plaintext space leaves nothing in the clear on disk (and
/// vice versa), with the history carried along and readable without keys after the move back.
#[test]
fn spostare_tra_spazio_cifrato_e_in_chiaro() {
    let e = env();
    let (c, me, chiaro) = (&e.core, &e.me, e.space);
    let (kr, mk, _) = cs_crypto::Keyring::create("pw").unwrap();
    let cifrato = c.create_encrypted_space(me, "Il quaderno nero", &mk, kr.id).unwrap().id;
    let cap = c.create_object(me, chiaro, new("capitolo", "La lettera", None)).unwrap().object.id;
    scrivi(c, me, chiaro, cap, "Il segreto del mugnaio.");
    c.save_version(me, chiaro, cap, "Versione del mulino", None).unwrap();
    let dir = e._dir.path();

    // Nel cifrato: sul disco niente più in chiaro, e si legge con la cronologia.
    c.move_to_space(me, chiaro, cap, cifrato, None, None).unwrap();
    for secret in ["mugnaio", "mulino", "La lettera"] {
        assert!(grep_tree(dir, secret).is_empty(), "«{secret}» in chiaro: {:?}", grep_tree(dir, secret));
    }
    let names: Vec<_> = c.history(me, cifrato, cap).unwrap().into_iter().filter_map(|r| r.name).collect();
    assert_eq!(names, ["Versione del mulino"]);
    // Bloccato: non si sposta né dentro né fuori.
    c.lock_space(cifrato).unwrap();
    assert!(matches!(c.move_to_space(me, cifrato, cap, chiaro, None, None), Err(CoreError::Locked(_))));
    c.unlock_space(me, cifrato, &mk, kr.id).unwrap();
    // E ritorno: in chiaro, cronologia compresa (le righe si rileggono senza chiavi).
    c.move_to_space(me, cifrato, cap, chiaro, None, None).unwrap();
    c.lock_space(cifrato).unwrap();
    let names: Vec<_> = c.history(me, chiaro, cap).unwrap().into_iter().filter_map(|r| r.name).collect();
    assert_eq!(names, ["Versione del mulino"]);
    let (_, old) = c.revision(me, chiaro, cap, c.history(me, chiaro, cap).unwrap()[0].rev).unwrap();
    assert!(old.body.is_some());
    assert_eq!(c.search(me, chiaro, "mugnaio", 10).unwrap().len(), 1);
}

/// Trash archives of other accounts found on disk merge into the single local trash, and the
/// trash can be emptied per origin space.
#[test]
fn cestini_uniti_in_uno_e_svuotati_per_spazio() {
    use cs_store::{SpaceKind, SpaceMeta, Store};
    let dir = tempfile::tempdir().unwrap();
    let me = Actor::local();
    let (alfa, beta, da_alfa, da_beta, altro_alfa);
    {
        let c = Core::open(dir.path(), Box::new(AllowAll)).unwrap();
        alfa = c.create_space(&me, "Alfa").unwrap().id;
        beta = c.create_space(&me, "Beta").unwrap().id;
        da_alfa = c.create_object(&me, alfa, new("capitolo", "Da alfa", None)).unwrap().object.id;
        altro_alfa = c.create_object(&me, alfa, new("capitolo", "Altro da alfa", None)).unwrap().object.id;
        da_beta = c.create_object(&me, beta, new("capitolo", "Da beta", None)).unwrap().object.id;
        scrivi(&c, &me, beta, da_beta, "Il testo di beta.");
        c.trash_object(&me, alfa, da_alfa).unwrap();
        c.trash_object(&me, alfa, altro_alfa).unwrap();
        c.delete_space(&me, beta).unwrap();
    }
    // Come in una cartella usata prima con gli account: la voce di Beta in un cestino di un
    // altro proprietario, e un terzo cestino vuoto di un altro ancora.
    {
        let store = Store::open(dir.path()).unwrap();
        let mut main: SpaceMeta = store
            .list_spaces()
            .unwrap()
            .into_iter()
            .filter_map(|id| store.read_space_meta(id).unwrap())
            .find(|m| m.kind == SpaceKind::Trash)
            .unwrap();
        let mut other = main.clone();
        other.id = Uuid::now_v7();
        other.owner = Uuid::now_v7();
        other.trash = main.trash.iter().filter(|e| e.from_space == beta).cloned().collect();
        other.root_order = vec![da_beta];
        main.trash.retain(|e| e.from_space != beta);
        main.root_order.retain(|r| *r != da_beta);
        store.create_space(other.id).unwrap();
        store.move_object_raw(main.id, other.id, da_beta).unwrap();
        store.move_history(main.id, other.id, da_beta).unwrap();
        store.write_space_meta(&main).unwrap();
        store.write_space_meta(&other).unwrap();
        let mut empty = other.clone();
        empty.id = Uuid::now_v7();
        empty.owner = Uuid::now_v7();
        empty.trash.clear();
        empty.root_order.clear();
        store.create_space(empty.id).unwrap();
        store.write_space_meta(&empty).unwrap();
        let n = store.list_spaces().unwrap().into_iter().filter_map(|id| store.read_space_meta(id).unwrap()).filter(|m| m.kind == SpaceKind::Trash).count();
        assert_eq!(n, 3);
    }
    // Riaperta: un cestino solo, con tutto.
    let c = Core::open(dir.path(), Box::new(AllowAll)).unwrap();
    let trashes: Vec<_> = c.list_spaces(&me).unwrap().into_iter().filter(|s| s.kind == cs_store::SpaceKind::Trash).collect();
    assert_eq!(trashes.len(), 1, "{trashes:?}");
    let t = c.trash(&me).unwrap();
    assert_eq!(t.id, trashes[0].id);
    let sorted = |v: Vec<String>| { let mut v = v; v.sort(); v };
    assert_eq!(sorted(titles(&c.tree(&me, t.id, None).unwrap())), ["Altro da alfa", "Da alfa", "Da beta"]);
    assert!(c.get_object(&me, t.id, da_beta).is_ok(), "il file è arrivato nel cestino che resta");
    // Svuotare solo ciò che viene da Beta.
    assert_eq!(c.empty_trash_from(&me, beta).unwrap(), 1);
    assert_eq!(sorted(titles(&c.tree(&me, t.id, None).unwrap())), ["Altro da alfa", "Da alfa"]);
    assert_eq!(c.empty_trash_from(&me, beta).unwrap(), 0);
    // Ciò che si elimina dopo va lì; e una riapertura non cambia niente.
    let x = c.create_object(&me, alfa, new("capitolo", "Dopo", None)).unwrap().object.id;
    c.trash_object(&me, alfa, x).unwrap();
    drop(c);
    let c = Core::open(dir.path(), Box::new(AllowAll)).unwrap();
    let sorted = |v: Vec<String>| { let mut v = v; v.sort(); v };
    assert_eq!(sorted(titles(&c.tree(&me, t.id, None).unwrap())), ["Altro da alfa", "Da alfa", "Dopo"]);
    assert_eq!(c.restore_object(&me, da_alfa).unwrap(), alfa);
}

/// Merging two paragraphs moves the references to the deleted block onto the surviving one,
/// and backlinks keep pointing at the right target.
#[test]
fn paragrafi_uniti_i_riferimenti_al_secondo_vanno_sul_primo() {
    let e = env();
    let (c, s) = (&e.core, e.space);
    let scena = c.create_object(&e.me, s, new("scena", "La baita", None)).unwrap().object.id;
    let p1 = Block::paragraph(vec![Segment::text("Il fuoco era spento. ")]);
    let p2 = Block::paragraph(vec![Segment::text("Fuori nevicava.")]);
    let (id1, id2) = (p1.id, p2.id);
    let v = c
        .apply_ops(&e.me, s, scena, vec![Op::InsertBlock { after: None, block: p1.clone() }, Op::InsertBlock { after: Some(id1), block: p2 }])
        .unwrap();
    let (h1, h2) = (v.hashes[&id1], v.hashes[&id2]);
    // Un appunto che cita il secondo paragrafo.
    let nota = c.create_object(&e.me, s, new("appunto", "Nota", None)).unwrap().object.id;
    let cita = Block::paragraph(vec![Segment::text("Vedi "), Segment::reference(id2, "la neve")]);
    c.apply_ops(&e.me, s, nota, vec![Op::InsertBlock { after: None, block: cita }]).unwrap();
    assert_eq!(c.backlinks(&e.me, s, scena).unwrap().mentions.len(), 1);

    // Canc alla fine del primo: il secondo sparisce, il suo testo va in fondo al primo.
    let mut unito = p1.clone();
    unito.kind = BlockKind::Paragraph { content: vec![Segment::text("Il fuoco era spento. Fuori nevicava.")] };
    c.apply_ops(&e.me, s, scena, vec![Op::UpdateBlock { id: id1, base: h1, block: unito }, Op::DeleteBlock { id: id2, base: h2 }])
        .unwrap();

    let got = c.get_object(&e.me, s, nota).unwrap().object;
    let BlockKind::Paragraph { content } = &got.body.as_ref().unwrap()[0].kind else { panic!() };
    assert!(matches!(&content[1], Segment::Ref(r) if r.target == id1 && r.anchor == "la neve"), "{content:?}");
    let b = c.backlinks(&e.me, s, scena).unwrap();
    assert_eq!((b.mentions.len(), b.mentions[0].target), (1, id1));
}

/// When the app is linked, the account signs every change (author, block authors, versions,
/// comments' ownership) while the local user keeps its own schema, tags and folder.
#[test]
fn le_modifiche_le_firma_l_account_del_collegamento() {
    let e = env();
    let (c, s) = (&e.core, e.space);
    // Senza collegamento: nessuna firma nei file.
    let libero = c.create_object(&e.me, s, new("appunto", "Libero", None)).unwrap().object;
    assert_eq!((libero.created_by, libero.updated_by), (None, None));
    // Collegata: l'utente resta quello locale (schema, tag), le modifiche le firma l'account.
    let anna = Uuid::now_v7();
    let me = Actor::local().signing_as(anna);
    let id = c.create_object(&me, s, new("scena", "La baita", None)).unwrap().object.id;
    let p = Block::paragraph(vec![Segment::text("Il fuoco era spento.")]);
    let pid = p.id;
    c.apply_ops(&me, s, id, vec![Op::InsertBlock { after: None, block: p }]).unwrap();
    let o = c.get_object(&me, s, id).unwrap().object;
    assert_eq!((o.created_by, o.updated_by), (Some(anna), Some(anna)));
    assert_eq!(c.block_authors(&me, s, id).unwrap()[&pid].by, anna);
    let v = c.save_version(&me, s, id, "Prima stesura", None).unwrap();
    assert_eq!(v.by, vec![anna]);
    // I commenti sono suoi: li cancella come suoi.
    let nc: crate::NewComment = serde_json::from_value(json!({ "blocco": pid, "body": [Block::paragraph(vec![Segment::text("Più legna.")])] })).unwrap();
    let cid = c.create_comment(&me, s, nc).unwrap().object.id;
    let info = c.comments_for_object(&me, s, id).unwrap().into_iter().find(|x| x.info.id == cid).unwrap();
    assert_eq!(info.info.author, Some(anna));
    c.delete_comment(&me, s, cid).unwrap();
    // Lo schema dell'utente resta quello dell'utente locale.
    assert!(!e._dir.path().join("schema").join("users").join(anna.to_string()).exists());
}

/// Story dates on calendars: parsing, the timeline (with parallel lines for additional
/// calendars and era marks), the per-paragraph dates and the scene table sorted by date axis.
#[test]
fn calendari_date_della_storia_e_linea_del_tempo() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let calendario = |nome: &str, parent: Option<Uuid>, campi: serde_json::Value| {
        let mut fields: std::collections::BTreeMap<String, serde_json::Value> = serde_json::from_value(campi).unwrap();
        fields.insert("nome".into(), json!(nome));
        let o = NewObject { type_key: "calendario".into(), parent, position: None, fields, body: None, has_body: true };
        c.create_object(me, s, o).unwrap().object.id
    };
    // Senza calendari una data non si scrive.
    assert!(c.parse_story_date(s, None, None, "312").is_err());
    // In cima allo spazio: il fondamentale della Terra, con dentro quello degli Elfi.
    let terra = calendario("Calendario della Terra", None, json!({ "ultimo_anno": 10000 }));
    let elfi = calendario("Calendario degli Elfi", Some(terra), json!({ "mesi": "Brina 100\nFoglia 100", "ere": "Era del Sole 1", "inizio": 1000, "fine": 3000 }));
    // Un progetto con il suo calendario: fondamentale per ciò che sta nel progetto.
    let progetto = c.create_object(me, s, new("progetto", "Condizionati", None)).unwrap().object.id;
    let marte = calendario("Calendario di Marte", Some(progetto), json!({ "mesi": "Sol 668" }));
    let cals = c.calendars(s).unwrap();
    assert_eq!(cals.families.len(), 2);
    assert_eq!(cals.family_of(elfi).unwrap().fundamental, terra);
    assert!(cals.calendar(terra).unwrap().fundamental && !cals.calendar(elfi).unwrap().fundamental);
    assert_eq!(cals.family_of(marte).unwrap().scope, Some(progetto));

    let scena = |titolo: &str, parent: Option<Uuid>, testo: &[&str]| {
        let body = testo.iter().map(|t| cs_model::Block::paragraph(vec![Segment::text(*t)])).collect();
        let o = NewObject { body: Some(body), ..new("scena", titolo, parent) };
        c.create_object(me, s, o).unwrap().object
    };
    let a = scena("Il bosco", None, &["Gli elfi cantavano.", "La luna era alta.", "Terza riga."]);
    let v = c.parse_story_date(s, Some(a.id), Some(elfi), "3 Foglia 5 dell'Era del Sole").unwrap();
    c.apply_ops(me, s, a.id, vec![Op::SetField { field: "quando".into(), value: v }]).unwrap();
    let b = scena("Il porto", None, &["Le navi partivano."]);
    // Senza calendario: il fondamentale più vicino, scritto nel valore.
    let v = c.parse_story_date(s, Some(b.id), None, "1 gennaio 1000").unwrap();
    assert_eq!(v, Some(json!({ "calendario": terra.to_string(), "anno": 1000, "mese": 1, "giorno": 1 })));
    c.set_object_date(me, s, b.id, v).unwrap();
    let p = b.body.as_ref().unwrap()[0].id;
    let v = c.parse_story_date(s, Some(b.id), None, "marzo 1500").unwrap();
    c.set_block_date(me, s, b.id, p, v).unwrap();
    assert_eq!(c.block_dates(me, s, b.id).unwrap()[0].2, "marzo 1500");
    // Un personaggio con la data dell'elemento intero (anche lui ha «Quando»).
    let anna = c.create_object(me, s, new("personaggio", "Anna", None)).unwrap().object.id;
    let v = c.parse_story_date(s, Some(anna), None, "1200").unwrap();
    c.set_object_date(me, s, anna, v).unwrap();
    assert_eq!(c.object_date(me, s, anna).unwrap().unwrap().1, "1200");
    // Nel progetto la data va sul calendario di Marte; i mesi della Terra lì non ci sono.
    let m = scena("Atterraggio", Some(progetto), &["Polvere rossa."]);
    let v = c.parse_story_date(s, Some(m.id), None, "12 Sol 3").unwrap();
    assert_eq!(v.as_ref().unwrap()["calendario"], json!(marte.to_string()));
    c.set_object_date(me, s, m.id, v).unwrap();
    assert!(c.parse_story_date(s, Some(m.id), None, "3 gennaio 3").is_err());

    // La linea del tempo della Terra (la prima): niente di Marte.
    let t = c.timeline(me, s, None, None).unwrap();
    assert_eq!((t.families.len(), t.family), (2, Some(terra)));
    let order: Vec<(&str, &str)> = t.items.iter().map(|i| (i.title.as_str(), i.field.as_str())).collect();
    assert_eq!(order, vec![("Il porto", "Quando"), ("Il bosco", "Quando"), ("Anna", "Quando"), ("Il porto", "Paragrafo")]);
    let bosco = &t.items[1];
    assert_eq!(bosco.date, "3 Foglia 5 (Era del Sole)");
    assert_eq!(bosco.excerpt, "Gli elfi cantavano.\nLa luna era alta.");
    assert_eq!(bosco.main, "22 giugno 1002", "nel fondamentale");
    assert_eq!(bosco.year, "1002");
    // Sulla linea parallela degli Elfi: la data com'è scritta.
    assert_eq!(bosco.parallel.len(), 1);
    assert!(bosco.parallel[0].own && bosco.parallel[0].calendar == elfi);
    // Una data della Terra dentro il periodo degli Elfi si legge anche sulla loro linea.
    let porto_par = &t.items[3].parallel;
    assert!(!porto_par[0].own && porto_par[0].date.contains("Era del Sole"), "{porto_par:?}");
    assert_eq!(t.items[3].main, "marzo 1500");
    // Inizio e fine degli Elfi sulla linea.
    let marks: Vec<(&str, &str)> = t.marks.iter().map(|m| (m.kind, m.main.as_str())).collect();
    assert_eq!(marks, vec![("start", "1000"), ("end", "3000")]);
    assert!(t.marks[0].date.contains("Era del Sole"), "{:?}", t.marks[0]);
    let t = c.timeline(me, s, Some(elfi), None).unwrap();
    assert_eq!(t.family, Some(terra), "un aggiuntivo porta alla linea del suo fondamentale");
    // Quella del progetto, anche chiedendola dalla scena del progetto.
    let t = c.timeline(me, s, None, Some(m.id)).unwrap();
    assert_eq!(t.family, Some(marte));
    assert_eq!(t.items.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), vec!["Atterraggio"]);

    // Una data fuori dal periodo degli Elfi non trova posto.
    assert!(c.parse_story_date(s, Some(a.id), Some(elfi), "5000").is_err());

    // La tabella delle scene ha la colonna «Quando», ordinata per asse.
    let tab = c.type_table(me, s, "scena").unwrap();
    assert!(tab.columns.iter().any(|c| c.key == "quando"));
    assert!(!tab.columns.iter().any(|c| c.key == crate::BLOCK_DATES_FIELD), "il campo interno non è una colonna");
    let pos = |id: Uuid| tab.rows.iter().find(|r| r.id == id).unwrap().cells["quando"].sort.as_f64().unwrap();
    assert!(pos(b.id) < pos(a.id));
    assert_eq!(tab.rows.iter().find(|r| r.id == a.id).unwrap().cells["quando"].text, "3 Foglia 5 (Era del Sole)");
    assert_eq!(tab.rows.iter().find(|r| r.id == m.id).unwrap().cells["quando"].text, "12 Sol 3");
    // Togliere la data del paragrafo e quella dell'elemento.
    c.set_block_date(me, s, b.id, p, None).unwrap();
    c.set_object_date(me, s, b.id, None).unwrap();
    let o = c.get_object(me, s, b.id).unwrap().object;
    assert!(!o.fields.contains_key(crate::BLOCK_DATES_FIELD) && !o.fields.contains_key("quando"));
}


/// An additional calendar appears on the main line of its fundamental, mapping its years onto
/// the principal axis, with a mark for its own start.
#[test]
fn calendario_aggiuntivo_sulla_linea_principale() {
    // Un libro con il suo calendario (2000–2046) e un aggiuntivo che comincia nel 2034 con
    // l'anno 0: il 2 luglio 3 dell'aggiuntivo è il 2 luglio 2037 sulla linea principale.
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let libro = c.create_object(me, s, new("libro", "Condizionati", None)).unwrap().object.id;
    let cal = |nome: &str, parent: Option<Uuid>, campi: serde_json::Value| {
        let mut fields: std::collections::BTreeMap<String, serde_json::Value> = serde_json::from_value(campi).unwrap();
        fields.insert("nome".into(), json!(nome));
        let o = NewObject { type_key: "calendario".into(), parent, position: None, fields, body: None, has_body: true };
        c.create_object(me, s, o).unwrap().object.id
    };
    let base = cal("Calendario base", Some(libro), json!({ "primo_anno": 2000, "ultimo_anno": 2046 }));
    let due = cal("Calendario due", Some(base), json!({ "inizio": 2034, "primo_anno": 0 }));
    let r = c.create_object(me, s, new("racconto", "The corporation", Some(libro))).unwrap().object.id;
    let v = c.parse_story_date(s, Some(r), Some(due), "2 luglio 3").unwrap();
    c.set_object_date(me, s, r, v).unwrap();
    let t = c.timeline(me, s, None, Some(r)).unwrap();
    assert_eq!(t.family, Some(base));
    let i = &t.items[0];
    assert_eq!((i.main.as_str(), i.year.as_str(), i.date.as_str()), ("2 luglio 2037", "2037", "2 luglio 3"));
    assert_eq!(i.parallel.len(), 1);
    assert!(i.parallel[0].own);
    assert_eq!(i.parallel[0].year, "3");
    assert_eq!(t.marks.len(), 1);
    assert_eq!((t.marks[0].main.as_str(), t.marks[0].date.as_str()), ("2034", "0"));
}

/// An object inherits its language from the nearest ancestor that declares one, and can
/// override it or go back to inheriting; invalid language values are rejected.
#[test]
fn lingua_ereditata_dagli_antenati() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let libro = c.create_object(me, s, new("progetto", "Il rifugio", None)).unwrap().object.id;
    let cap = c.create_object(me, s, new("capitolo", "Capitolo 1", Some(libro))).unwrap().object.id;
    let scena = c.create_object(me, s, new("scena", "Scena 1", Some(cap))).unwrap().object.id;
    let set = |id: Uuid, v: Option<serde_json::Value>| c.apply_ops(me, s, id, vec![Op::SetField { field: "lingua".into(), value: v }]);

    // Nessuno la indica.
    assert_eq!(c.language_of(s, scena).unwrap(), None);

    // Il libro in italiano: la scena la eredita (attraverso il capitolo).
    set(libro, Some(json!("Italiano"))).unwrap();
    assert_eq!(c.get_object(me, s, libro).unwrap().object.fields["lingua"], json!("it"), "il nome diventa l'etichetta");
    assert_eq!(c.language_of(s, scena).unwrap(), Some(Language { tag: "it".into(), from: libro }));

    // Il capitolo in inglese britannico: vale per lui e per la scena, non per il libro.
    set(cap, Some(json!("en_gb"))).unwrap();
    assert_eq!(c.language_of(s, scena).unwrap(), Some(Language { tag: "en-GB".into(), from: cap }));
    assert_eq!(c.language_of(s, libro).unwrap().unwrap().tag, "it");

    // La scena ne indica un'altra ancora.
    set(scena, Some(json!("français"))).unwrap();
    assert_eq!(c.language_of(s, scena).unwrap(), Some(Language { tag: "fr".into(), from: scena }));

    // Vuota: si torna a ereditare.
    set(scena, Some(json!(" "))).unwrap();
    assert!(!c.get_object(me, s, scena).unwrap().object.fields.contains_key("lingua"));
    assert_eq!(c.language_of(s, scena).unwrap().unwrap().from, cap);

    // Spostata sotto il libro, eredita la lingua del libro.
    c.move_object(me, s, scena, Some(libro), None).unwrap();
    assert_eq!(c.language_of(s, scena).unwrap().unwrap().tag, "it");

    // Un valore che non è una lingua.
    assert!(matches!(set(cap, Some(json!("klingonese antico"))), Err(CoreError::Invalid(_))));
    assert!(matches!(set(cap, Some(json!(3))), Err(CoreError::Invalid(_))));
}

/// Language names normalize to canonical tags and display names follow the interface language
/// (the thread language is switched during the test and restored at the end).
#[test]
fn nomi_ed_etichette_di_lingua() {
    assert_eq!(normalize_language("inglese").as_deref(), Some("en"));
    assert_eq!(normalize_language("Deutsch").as_deref(), Some("de"));
    assert_eq!(normalize_language("pt_br").as_deref(), Some("pt-BR"));
    assert_eq!(normalize_language("sr-latn-rs").as_deref(), Some("sr-Latn-RS"));
    assert_eq!(normalize_language("es-419").as_deref(), Some("es-419"));
    assert_eq!(normalize_language("ladin").as_deref(), Some("lld"));
    assert_eq!(normalize_language("x"), None);
    assert_eq!(normalize_language("en-GBR-zz"), None);
    assert_eq!(language_name("en-GB"), "Inglese (Regno Unito)");
    assert_eq!(language_name("en-AU"), "Inglese (en-AU)");
    // Con l'interfaccia in inglese, il nome nella lingua stessa.
    cs_i18n::set_thread_lang(Some("en"));
    assert_eq!(language_name("en-GB"), "English (UK)");
    assert_eq!(language_name("de-AT"), "Deutsch (de-AT)");
    assert_eq!(cs_store::display_space_name(cs_store::LOCKED_NAME), "Encrypted space");
    assert!(cs_store::is_locked_name("Encrypted space"));
    cs_i18n::set_thread_lang(None);
}

/// A localized schema is cached once per language (the same `Arc` is returned twice) while the
/// raw schema stays in the original language.
#[tokio::test]
async fn schema_con_i_nomi_nella_lingua_dell_interfaccia() {
    let e = env();
    let it = e.core.schema_for(e.space);
    assert_eq!(it.type_def("personaggio").unwrap().label, "Personaggio");
    let (en, en2) = cs_i18n::with_lang("en", async { (e.core.schema_for(e.space), e.core.schema_for(e.space)) }).await;
    let p = en.type_def("personaggio").unwrap();
    assert_eq!((p.label.as_str(), p.plural.as_str()), ("Character", "Characters"));
    assert_eq!(p.field("nome").unwrap().label, "Name");
    assert!(Arc::ptr_eq(&en, &en2), "una copia sola per lingua");
    assert_eq!(en.relation("personaggi").unwrap().inverse_label, "Appears in");
    // Lo schema originale resta in italiano.
    assert_eq!(e.core.schema_for(e.space).type_def("personaggio").unwrap().label, "Personaggio");
}

/// Duplicating and copying objects gives them new ids for objects and blocks, re-points
/// internal references (to the copies when they are included), skips comments, keeps the
/// originals untouched, and validates the destination.
#[test]
fn duplicare_e_copiare() {
    let e = env();
    let (c, me, a) = (&e.core, &e.me, e.space);
    let b = c.create_space(me, "Il bivacco").unwrap().id;
    let contenitore = c.create_object(me, b, new("capitolo", "Contenitore", None)).unwrap().object.id;
    // In A: un capitolo con due scene; il testo del capitolo rimanda alla prima scena.
    let cap = c.create_object(me, a, new("capitolo", "La frana", None)).unwrap().object.id;
    let scena = c.create_object(me, a, new("scena", "Sotto i sassi", Some(cap))).unwrap().object.id;
    c.create_object(me, a, new("scena", "Il soccorso", Some(cap))).unwrap();
    let par = Block::paragraph(vec![Segment::text("Vedi "), Segment::reference(scena, "Sotto i sassi")]);
    c.apply_ops(me, a, cap, vec![Op::InsertBlock { after: None, block: par }]).unwrap();
    c.create_object(me, a, new("capitolo", "Dopo", None)).unwrap();
    let blocco = c.get_object(me, a, cap).unwrap().object.body.unwrap()[0].id;
    let commento: comment::NewComment = serde_json::from_value(json!({ "blocco": blocco, "body": [Block::paragraph(vec![Segment::text("Ok?")])] })).unwrap();
    c.create_comment(me, a, commento).unwrap();

    // Duplicare con tutto il contenuto: subito dopo l'originale, «(copia)» nel titolo.
    let d = c.copy_object(me, a, cap, a, CopyPlace::After(cap), true).unwrap();
    assert_eq!((d.count, d.parent), (3, None));
    assert_eq!(titles(&c.tree(me, a, None).unwrap()), ["La frana", "La frana (copia)", "Dopo"]);
    assert_eq!(titles(&c.tree(me, a, Some(d.id)).unwrap()), ["Sotto i sassi", "Il soccorso"]);
    // Id nuovi per oggetti e blocchi; il rimando punta alla scena copiata.
    let copia = c.get_object(me, a, d.id).unwrap().object;
    let nuova_scena = c.tree(me, a, Some(d.id)).unwrap()[0].info.id;
    assert_ne!(nuova_scena, scena);
    assert_ne!(copia.body.as_ref().unwrap()[0].id, blocco);
    assert_eq!(copia.refs().iter().map(|r| r.target).collect::<Vec<_>>(), [nuova_scena]);
    assert!(c.comments_for_object(me, a, d.id).unwrap().is_empty(), "i commenti non si copiano");
    // L'originale non cambia.
    assert_eq!(c.get_object(me, a, cap).unwrap().object.refs()[0].target, scena);

    // Solo l'elemento, dentro un elemento di un altro spazio: titolo com'era, senza figli.
    let solo = c.copy_object(me, a, cap, b, CopyPlace::Inside(Some(contenitore)), false).unwrap();
    assert_eq!((solo.count, solo.space, solo.parent), (1, b, Some(contenitore)));
    assert_eq!(titles(&c.tree(me, b, Some(contenitore)).unwrap()), ["La frana"]);
    assert!(c.tree(me, b, Some(solo.id)).unwrap().is_empty());
    // Il rimando verso la scena non copiata resta verso l'originale.
    assert_eq!(c.get_object(me, b, solo.id).unwrap().object.refs()[0].target, scena);

    // Una scena dopo un'altra (dentro il capitolo), e al primo livello di B.
    c.copy_object(me, a, scena, a, CopyPlace::After(scena), true).unwrap();
    assert_eq!(titles(&c.tree(me, a, Some(cap)).unwrap()), ["Sotto i sassi", "Sotto i sassi (copia)", "Il soccorso"]);
    c.copy_object(me, a, scena, b, CopyPlace::Inside(None), true).unwrap();
    assert_eq!(titles(&c.tree(me, b, None).unwrap()), ["Contenitore", "Sotto i sassi"]);
    // Un elemento dentro sé stesso: la copia va tra i suoi figli (in fondo).
    let dentro = c.copy_object(me, a, cap, a, CopyPlace::Inside(Some(cap)), true).unwrap();
    assert_eq!(dentro.count, 4);
    assert_eq!(titles(&c.tree(me, a, Some(cap)).unwrap()).last().unwrap(), "La frana");
    // Un punto di arrivo che non è nello spazio.
    assert!(c.copy_object(me, a, cap, b, CopyPlace::After(cap), true).is_err());
}

/// Setup for the range-deletion tests: Anna's document with five paragraphs; returns the
/// core, the actor, the space, the document and the paragraph ids.
fn testo_di_cinque() -> (tempfile::TempDir, std::sync::Arc<Core>, Actor, Uuid, Uuid, Vec<Uuid>) {
    let dir = tempfile::tempdir().unwrap();
    let c = Core::open(dir.path(), Box::new(Roles)).unwrap();
    let anna = Actor::user(Uuid::now_v7(), "anna", false);
    let s = c.create_space(&anna, "Romanzo").unwrap().id;
    let blocks: Vec<_> = (1..=5).map(|i| cs_model::Block::paragraph(vec![Segment::text(format!("p{i}"))])).collect();
    let ids = blocks.iter().map(|b| b.id).collect();
    let mut n = new("capitolo", "Libro", None);
    n.body = Some(blocks);
    let doc = c.create_object(&anna, s, n).unwrap().object.id;
    (dir, c, anna, s, doc, ids)
}

/// A deletion of blocks `ids` as one proposal (a range).
fn elimina_intervallo(ids: &[Uuid]) -> crate::NewProposal {
    crate::NewProposal { azione: crate::ProposalKind::Eliminazione, blocchi: ids.to_vec(), ..Default::default() }
}

/// The ids of the document's blocks, in order.
fn ids_del_testo(c: &Core, a: &Actor, s: Uuid, doc: Uuid) -> Vec<Uuid> {
    c.get_object(a, s, doc).unwrap().object.body.unwrap().iter().map(|b| b.id).collect()
}

/// A range deletion (6 dicembre 2026, «Dividi…»): one proposal anchored to the first block,
/// without `prima` (an older app cannot mistake it for a single-block deletion), that deletes
/// the whole range when accepted.
#[test]
fn eliminare_un_intervallo() {
    let (_d, c, anna, s, doc, p) = testo_di_cinque();
    let sid = c.suggest(&anna, s, doc, vec![elimina_intervallo(&p[1..4])]).unwrap()[0];
    let views = c.comments_for_object(&anna, s, doc).unwrap();
    let v = views.iter().find(|v| v.info.id == sid).unwrap();
    assert_eq!(v.info.block, Some(p[1]), "ancorata al primo blocco");
    let q = v.proposta.as_ref().unwrap();
    assert_eq!((q.prima.is_none(), q.prima_hash.is_none(), q.prime.len()), (true, true, 3));
    assert_eq!(ids_del_testo(&c, &anna, s, doc), p, "prima di accettare il testo è intero");
    c.accept_suggestion(&anna, s, sid, None, None, false).unwrap();
    assert_eq!(ids_del_testo(&c, &anna, s, doc), vec![p[0], p[4]]);
    assert!(c.open_suggestions(&anna, s, doc).unwrap().is_empty());
}

/// The saved proposal has no `prima` nor `prima_hash`: an older app, which deletes from
/// `prima`, stops with «proposta senza base» instead of deleting one block.
#[test]
fn intervallo_senza_prima() {
    let (_d, c, anna, s, doc, p) = testo_di_cinque();
    let sid = c.suggest(&anna, s, doc, vec![elimina_intervallo(&p[1..4])]).unwrap()[0];
    let views = c.comments_for_object(&anna, s, doc).unwrap();
    let q = views.iter().find(|v| v.info.id == sid).unwrap().proposta.clone().unwrap();
    let json = serde_json::to_value(&q).unwrap();
    assert!(json.get("prima").is_none() && json.get("prima_hash").is_none(), "{json}");
    assert_eq!(json["blocchi"].as_array().map(Vec::len), Some(3), "{json}");
}

/// A block of the range changed after the proposal: accepting asks for confirmation (`forza`).
#[test]
fn intervallo_cambiato_chiede_conferma() {
    let (_d, c, anna, s, doc, p) = testo_di_cinque();
    let sid = c.suggest(&anna, s, doc, vec![elimina_intervallo(&p[1..4])]).unwrap()[0];
    let h = c.get_object(&anna, s, doc).unwrap().hashes[&p[2]];
    let mut b = cs_model::Block::paragraph(vec![Segment::text("p3 cambiato")]);
    b.id = p[2];
    c.apply_ops(&anna, s, doc, vec![Op::UpdateBlock { id: p[2], base: h, block: b }]).unwrap();
    assert!(matches!(c.accept_suggestion(&anna, s, sid, None, None, false), Err(CoreError::Changed(_))));
    assert_eq!(ids_del_testo(&c, &anna, s, doc), p, "testo intatto");
    c.accept_suggestion(&anna, s, sid, None, None, true).unwrap();
    assert_eq!(ids_del_testo(&c, &anna, s, doc), vec![p[0], p[4]]);
}

/// Blocks of the range already deleted by hand are skipped; with none left the proposal
/// closes as accepted without touching the text.
#[test]
fn intervallo_con_blocchi_gia_tolti() {
    let (_d, c, anna, s, doc, p) = testo_di_cinque();
    let sid = c.suggest(&anna, s, doc, vec![elimina_intervallo(&p[1..4])]).unwrap()[0];
    let h = c.get_object(&anna, s, doc).unwrap().hashes[&p[2]];
    c.apply_ops(&anna, s, doc, vec![Op::DeleteBlock { id: p[2], base: h }]).unwrap();
    c.accept_suggestion(&anna, s, sid, None, None, false).unwrap();
    assert_eq!(ids_del_testo(&c, &anna, s, doc), vec![p[0], p[4]]);

    let sid = c.suggest(&anna, s, doc, vec![elimina_intervallo(&[p[4]])]).unwrap()[0];
    let h = c.get_object(&anna, s, doc).unwrap().hashes[&p[4]];
    c.apply_ops(&anna, s, doc, vec![Op::DeleteBlock { id: p[4], base: h }]).unwrap();
    c.accept_suggestion(&anna, s, sid, None, None, false).unwrap();
    assert_eq!(ids_del_testo(&c, &anna, s, doc), vec![p[0]]);
    assert!(c.open_suggestions(&anna, s, doc).unwrap().is_empty());
}

/// A range must be consecutive blocks of the text, in order, without repetitions.
#[test]
fn intervallo_non_consecutivo_rifiutato() {
    let (_d, c, anna, s, doc, p) = testo_di_cinque();
    for r in [vec![p[1], p[3]], vec![p[2], p[1]], vec![p[1], p[1]]] {
        assert!(matches!(c.suggest(&anna, s, doc, vec![elimina_intervallo(&r)]), Err(CoreError::Invalid(_))), "{r:?}");
    }
    assert!(matches!(c.suggest(&anna, s, doc, vec![elimina_intervallo(&[Uuid::now_v7()])]), Err(CoreError::NotFound(_))));
}

/// A book with `[p"intro", h2"Uno", p"a", h2"Due", p"b"]` and one child already there;
/// returns the core, the actor, the space, the book, the existing child and the blocks.
fn libro_da_dividere() -> (tempfile::TempDir, std::sync::Arc<Core>, Actor, Uuid, Uuid, Uuid, Vec<cs_model::Block>) {
    let dir = tempfile::tempdir().unwrap();
    let c = Core::open(dir.path(), Box::new(Roles)).unwrap();
    let anna = Actor::user(Uuid::now_v7(), "anna", false);
    let s = c.create_space(&anna, "Romanzo").unwrap().id;
    let p = |t: &str| cs_model::Block::paragraph(vec![Segment::text(t)]);
    let h = |t: &str| cs_model::Block::heading(2, vec![Segment::text(t)]);
    let blocks = vec![p("intro"), h("Uno"), p("a"), h("Due"), p("b")];
    let mut n = new("libro", "Il libro", None);
    n.body = Some(blocks.clone());
    let doc = c.create_object(&anna, s, n).unwrap().object.id;
    let old = c.create_object(&anna, s, new("capitolo", "Già qui", Some(doc))).unwrap().object.id;
    (dir, c, anna, s, doc, old, blocks)
}

/// The plain text of each top-level block of an object.
fn testi_di(c: &Core, a: &Actor, s: Uuid, id: Uuid) -> Vec<String> {
    c.get_object(a, s, id).unwrap().object.body.unwrap_or_default().iter().map(|b| {
        let mut t = String::new();
        b.walk(&mut |_, seg| t.push_str(&cs_model::plain_text(seg.unwrap_or_default())));
        t
    }).collect()
}

/// «Dividi…» (6 dicembre 2026): one child per piece, after the existing children, with a copy
/// of the text (new block ids) and the title from the heading; the parent keeps its whole
/// text, with one range-deletion proposal per child.
#[test]
fn dividere_crea_figli_e_proposte() {
    let (_d, c, anna, s, doc, old, b) = libro_da_dividere();
    let out = c.split_object(&anna, s, doc, cs_model::Marker::Heading(2), "capitolo").unwrap();
    assert_eq!((out.figli.len(), out.proposte.len()), (2, 2));
    let tree = c.tree(&anna, s, Some(doc)).unwrap();
    assert_eq!(tree.iter().map(|n| n.info.id).collect::<Vec<_>>(), vec![old, out.figli[0], out.figli[1]]);
    let uno = c.get_object(&anna, s, out.figli[0]).unwrap().object;
    assert_eq!((uno.type_key.as_str(), uno.fields["titolo"].as_str()), ("capitolo", Some("Uno")));
    assert_eq!(testi_di(&c, &anna, s, out.figli[0]), ["a"]);
    assert_ne!(uno.body.as_ref().unwrap()[0].id, b[2].id, "id di blocco nuovi");
    assert_eq!(testi_di(&c, &anna, s, out.figli[1]), ["b"]);
    assert_eq!(testi_di(&c, &anna, s, doc), ["intro", "Uno", "a", "Due", "b"], "il padre resta intero");
    let views = c.comments_for_object(&anna, s, doc).unwrap();
    let q = views.iter().find(|v| v.info.id == out.proposte[0]).unwrap().proposta.clone().unwrap();
    assert_eq!((q.blocchi.clone(), q.copiati_in), (vec![b[1].id, b[2].id], Some(out.figli[0])));
    assert_eq!(q.etichetta.as_deref(), Some("Uno"), "l'etichetta è il titolo del figlio");
    // Accettata la prima: nel padre resta l'introduzione e il secondo capitolo.
    c.accept_suggestion(&anna, s, out.proposte[0], None, None, false).unwrap();
    assert_eq!(testi_di(&c, &anna, s, doc), ["intro", "Due", "b"]);
}

/// The split works on the current text, not on what the preview showed.
#[test]
fn dividere_usa_il_testo_attuale() {
    let (_d, c, anna, s, doc, _, _) = libro_da_dividere();
    let pre = c.split_preview(&anna, s, doc, None).unwrap();
    assert_eq!(pre.pezzi.len(), 2);
    let h = cs_model::Block::heading(2, vec![Segment::text("Tre")]);
    c.apply_ops(&anna, s, doc, vec![Op::InsertBlock { after: None, block: h }]).unwrap();
    let out = c.split_object(&anna, s, doc, cs_model::Marker::Heading(2), "capitolo").unwrap();
    assert_eq!(out.figli.len(), 3);
}

/// Scene breaks: the children are «Scena 1», «Scena 2».
#[test]
fn scene_numerate() {
    let (_d, c, anna, s, _, _, _) = libro_da_dividere();
    let p = |t: &str| cs_model::Block::paragraph(vec![Segment::text(t)]);
    let sc = || cs_model::Block::new(cs_model::BlockKind::SceneBreak);
    let mut n = new("capitolo", "Cap", None);
    n.body = Some(vec![p("a"), sc(), p("b"), sc(), p("c")]);
    let doc = c.create_object(&anna, s, n).unwrap().object.id;
    let out = c.split_object(&anna, s, doc, cs_model::Marker::Scene, "scena").unwrap();
    let titles: Vec<_> = out.figli.iter().map(|f| c.get_object(&anna, s, *f).unwrap().object.fields["titolo"].clone()).collect();
    assert_eq!(titles, [serde_json::json!("Scena 1"), serde_json::json!("Scena 2")]);
    // L'etichetta della proposta è il titolo del figlio, anche per le scene (lo stacco non ha testo).
    let views = c.comments_for_object(&anna, s, doc).unwrap();
    let label = |id| views.iter().find(|v| v.info.id == id).unwrap().proposta.clone().unwrap().etichetta;
    assert_eq!(label(out.proposte[1]).as_deref(), Some("Scena 2"));
}

/// A child type that does not exist or has no text, or no break of that kind: an error before
/// anything is created.
#[test]
fn divisione_fallita_non_lascia_niente() {
    let (_d, c, anna, s, doc, old, _) = libro_da_dividere();
    for tipo in ["inesistente", "commento"] {
        assert!(matches!(c.split_object(&anna, s, doc, cs_model::Marker::Heading(2), tipo), Err(CoreError::Invalid(_))), "{tipo}");
    }
    assert!(matches!(c.split_object(&anna, s, doc, cs_model::Marker::Heading(1), "capitolo"), Err(CoreError::Invalid(_))));
    assert_eq!(c.tree(&anna, s, Some(doc)).unwrap().iter().map(|n| n.info.id).collect::<Vec<_>>(), vec![old]);
    assert!(c.open_suggestions(&anna, s, doc).unwrap().is_empty());
}

/// The preview: the breaks present, the blocks that stay, the pieces with their words, the
/// proposed child types (default first).
#[test]
fn anteprima() {
    let (_d, c, anna, s, doc, _, _) = libro_da_dividere();
    let pre = c.split_preview(&anna, s, doc, None).unwrap();
    assert_eq!(pre.marcatori, vec![("titolo:2".to_string(), 2)]);
    assert_eq!(pre.prima, 1);
    assert_eq!(pre.pezzi, vec![("Uno".to_string(), 1), ("Due".to_string(), 1)]);
    let keys: Vec<&str> = pre.tipi.iter().map(|(k, _)| k.as_str()).collect();
    assert!(keys.contains(&"capitolo"), "{:?}", pre.tipi);
    assert!(!keys.contains(&"commento"));
    assert!(pre.tipi.iter().any(|(k, l)| k == "capitolo" && l == "Capitolo"), "{:?}", pre.tipi);
}

/// Review, point 1: several proposals are saved all or none — one that does not check out
/// leaves none of the others behind.
#[test]
fn proposte_tutte_o_nessuna() {
    let (_d, c, anna, s, doc, p) = testo_di_cinque();
    let r = c.suggest(&anna, s, doc, vec![elimina_intervallo(&p[0..2]), elimina_intervallo(&[p[2], p[4]])]);
    assert!(matches!(r, Err(CoreError::Invalid(_))), "{r:?}");
    assert!(c.open_suggestions(&anna, s, doc).unwrap().is_empty(), "nessuna proposta a metà");
}

/// Review, point 2: the range's `prime` can come from a snapshot (what the children copied);
/// a block changed since then asks for confirmation when accepting.
#[test]
fn intervallo_con_prime_dall_istantanea() {
    let (_d, c, anna, s, doc, p) = testo_di_cinque();
    let snap = c.get_object(&anna, s, doc).unwrap().object.body.unwrap();
    let h = c.get_object(&anna, s, doc).unwrap().hashes[&p[2]];
    let mut b = cs_model::Block::paragraph(vec![Segment::text("p3 cambiato prima della proposta")]);
    b.id = p[2];
    c.apply_ops(&anna, s, doc, vec![Op::UpdateBlock { id: p[2], base: h, block: b }]).unwrap();
    let np = crate::NewProposal { prime: snap[1..4].to_vec(), ..elimina_intervallo(&p[1..4]) };
    let sid = c.suggest(&anna, s, doc, vec![np]).unwrap()[0];
    assert!(matches!(c.accept_suggestion(&anna, s, sid, None, None, false), Err(CoreError::Changed(_))));
    assert_eq!(ids_del_testo(&c, &anna, s, doc), p, "testo intatto");
}

/// Review, point 4: a range deletion and a single-block deletion of its first block, by the
/// same person, are two proposals: neither overwrites the other.
#[test]
fn intervallo_e_blocco_singolo_non_si_sovrascrivono() {
    let (_d, c, anna, s, doc, p) = testo_di_cinque();
    let r = c.suggest(&anna, s, doc, vec![elimina_intervallo(&p[1..4])]).unwrap()[0];
    let one = crate::NewProposal { azione: crate::ProposalKind::Eliminazione, blocco: Some(p[1]), ..Default::default() };
    let s1 = c.suggest(&anna, s, doc, vec![one]).unwrap()[0];
    assert_ne!(r, s1);
    let views = c.comments_for_object(&anna, s, doc).unwrap();
    let q = views.iter().find(|v| v.info.id == r).unwrap().proposta.clone().unwrap();
    assert_eq!(q.blocchi.len(), 3, "l'intervallo è rimasto com'era");
    // Rimandare lo stesso intervallo aggiorna la stessa proposta.
    assert_eq!(c.suggest(&anna, s, doc, vec![elimina_intervallo(&p[1..4])]).unwrap()[0], r);
}

/// Un blocco con due segnalibri puntuali, `bm1` e `bm2`.
fn testo_con_segnalibri() -> Block {
    let punto = |id: &str| Segment::Other(json!({"type": cs_model::BOOKMARK_TYPE, "id": id}).as_object().unwrap().clone());
    Block::paragraph(vec![Segment::text("Uno "), punto("bm1"), Segment::text(" due "), punto("bm2")])
}

/// Un legame con capi si aggiunge accanto a quello semplice; ripetuto non raddoppia; un
/// segnalibro `da` che non è nel testo è un errore.
#[test]
fn aggiungere_legame_con_capi() {
    let e = env();
    let (c, s) = (&e.core, e.space);
    let scena = c.create_object(&e.me, s, new("scena", "Stazione", None)).unwrap().object.id;
    let anna = c.create_object(&e.me, s, new("personaggio", "Anna", None)).unwrap().object.id;
    c.apply_ops(&e.me, s, scena, vec![Op::InsertBlock { after: None, block: testo_con_segnalibri() }]).unwrap();
    let add = |da: Option<&str>| Op::AddRelation { rel: "vedi".into(), target: anna, da: da.map(Into::into), a: None };
    c.apply_ops(&e.me, s, scena, vec![add(None), add(Some("bm1")), add(Some("bm2")), add(Some("bm1"))]).unwrap();
    let obj = c.get_object(&e.me, s, scena).unwrap().object;
    assert_eq!(obj.rel["vedi"].len(), 3);
    assert!(matches!(c.apply_ops(&e.me, s, scena, vec![add(Some("assente"))]), Err(CoreError::Invalid(_))));
    assert_eq!(c.get_object(&e.me, s, scena).unwrap().object.rel["vedi"].len(), 3);
}

/// Togliere un legame con capi lascia gli altri verso lo stesso oggetto.
#[test]
fn togliere_legame_con_capi_tocca_solo_quello() {
    let e = env();
    let (c, s) = (&e.core, e.space);
    let scena = c.create_object(&e.me, s, new("scena", "Stazione", None)).unwrap().object.id;
    let anna = c.create_object(&e.me, s, new("personaggio", "Anna", None)).unwrap().object.id;
    c.apply_ops(&e.me, s, scena, vec![Op::InsertBlock { after: None, block: testo_con_segnalibri() }]).unwrap();
    let add = |da: Option<&str>| Op::AddRelation { rel: "vedi".into(), target: anna, da: da.map(Into::into), a: None };
    c.apply_ops(&e.me, s, scena, vec![add(None), add(Some("bm1")), add(Some("bm2"))]).unwrap();
    let rem = |da: Option<&str>| Op::RemoveRelation { rel: "vedi".into(), target: anna, da: da.map(Into::into), a: None };
    c.apply_ops(&e.me, s, scena, vec![rem(Some("bm1"))]).unwrap();
    let obj = c.get_object(&e.me, s, scena).unwrap().object;
    let da: Vec<Option<String>> = obj.rel["vedi"].iter().map(|t| t.anchors().da).collect();
    assert_eq!(da, vec![None, Some("bm2".to_owned())]);
    c.apply_ops(&e.me, s, scena, vec![rem(None)]).unwrap();
    assert_eq!(c.get_object(&e.me, s, scena).unwrap().object.rel["vedi"].len(), 1);
}

// --- legami tra segnalibri: collegare, togliere, pannello ----------------------------

/// Un blocco con un segnalibro puntuale per ogni (id, titolo), separati da un po' di testo.
fn blocco_segnalibri(bm: &[(&str, &str)]) -> Block {
    let mut segs = vec![Segment::text("Inizio ")];
    for (id, titolo) in bm {
        let v = json!({"type": cs_model::BOOKMARK_TYPE, "id": id, "titolo": titolo, "colore": "verde"});
        segs.push(Segment::Other(v.as_object().unwrap().clone()));
        segs.push(Segment::text(" poi "));
    }
    Block::paragraph(segs)
}

/// Un capitolo con i segnalibri dati nel testo.
fn testo_con(c: &Core, e: &Env, titolo: &str, bm: &[(&str, &str)]) -> Uuid {
    let id = c.create_object(&e.me, e.space, new("capitolo", titolo, None)).unwrap().object.id;
    c.apply_ops(&e.me, e.space, id, vec![Op::InsertBlock { after: None, block: blocco_segnalibri(bm) }]).unwrap();
    id
}

/// Una relazione dichiarata fra capitoli.
fn relazione_testi(c: &Core, me: &Actor, label: &str, card: Cardinality, symmetric: bool) -> String {
    c.create_relation(me, NewRelation {
        label: label.into(),
        inverse_label: Some(format!("{label} (inversa)")),
        from: vec!["capitolo".into()],
        to: vec!["capitolo".into()],
        cardinality: card,
        inverse_cardinality: Cardinality::Many,
        symmetric,
        ..Default::default()
    })
    .unwrap_or_else(|e| panic!("{e}"))
    .key
}

/// I capi da/a.
fn capi(da: Option<&str>, a: Option<&str>) -> cs_model::Anchors {
    cs_model::Anchors { da: da.map(Into::into), a: a.map(Into::into) }
}

/// Il titolo di un capo di un elemento del pannello (`None` se manca il capo o il segnalibro).
fn titolo_capo(b: &Option<BookmarkRef>) -> Option<String> {
    b.as_ref().and_then(|b| b.title.clone())
}

/// B(bm-b) → A(bm-a): il pannello di B mostra i due segnalibri risolti; quello di A (lato
/// «in entrata») li mostra scambiati.
#[test]
fn collegare_segnalibro_a_segnalibro() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let cita = relazione_testi(c, me, "Cita", Cardinality::Many, false);
    let a = testo_con(c, &e, "A", &[("bm-a", "Punto di A")]);
    let b = testo_con(c, &e, "B", &[("bm-b", "Punto di B")]);
    c.link_ends(me, s, b, &cita, a, &capi(Some("bm-b"), Some("bm-a")), Some(b), false).unwrap();
    let sec = sezione(c, &e, b, &cita, Side::Out);
    assert_eq!(sec.items.len(), 1);
    let it = &sec.items[0];
    assert_eq!((titolo_capo(&it.qui).as_deref(), titolo_capo(&it.altro).as_deref()), (Some("Punto di B"), Some("Punto di A")));
    assert_eq!(it.qui.as_ref().unwrap().color, "verde");
    assert_eq!((it.da(), it.a()), ("bm-b", "bm-a"));
    let sec = sezione(c, &e, a, &cita, Side::In);
    assert_eq!(sec.items.len(), 1);
    let it = &sec.items[0];
    assert_eq!((it.id, it.owner), (b, b));
    assert_eq!((it.qui.as_ref().unwrap().id.as_str(), it.altro.as_ref().unwrap().id.as_str()), ("bm-a", "bm-b"));
    assert_eq!((titolo_capo(&it.qui).as_deref(), titolo_capo(&it.altro).as_deref()), (Some("Punto di A"), Some("Punto di B")));
    assert_eq!((it.da(), it.a()), ("bm-b", "bm-a"), "capi relativi al file che tiene il legame");
}

/// Tre legami B→A con capi diversi sono tre legami: si tolgono, si riordinano e si
/// annotano uno per uno; ripetere un legame che c'è già non aggiunge niente.
#[test]
fn legami_con_capi_diversi_sono_distinti() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let scena = c.create_object(me, s, new("scena", "Stazione", None)).unwrap().object.id;
    c.apply_ops(me, s, scena, vec![Op::InsertBlock { after: None, block: blocco_segnalibri(&[("bm1", "Uno"), ("bm2", "Due")]) }])
        .unwrap();
    let anna = c.create_object(me, s, new("personaggio", "Anna", None)).unwrap().object.id;
    let rel = "personaggi";
    c.link(me, s, scena, rel, anna, Some(scena), false).unwrap();
    c.link_ends(me, s, scena, rel, anna, &capi(Some("bm1"), None), Some(scena), false).unwrap();
    c.link_ends(me, s, scena, rel, anna, &capi(Some("bm2"), None), Some(scena), false).unwrap();
    let da = || -> Vec<Option<String>> {
        c.get_object(me, s, scena).unwrap().object.rel[rel].iter().map(|t| t.anchors().da).collect()
    };
    assert_eq!(da(), [None, Some("bm1".into()), Some("bm2".into())]);
    assert_eq!(sezione(c, &e, scena, rel, Side::Out).items.len(), 3);
    assert_eq!(sezione(c, &e, anna, rel, Side::In).items.len(), 3, "uno per legame anche dall'altra parte");
    // Di nuovo da=bm2: c'è già.
    c.link_ends(me, s, scena, rel, anna, &capi(Some("bm2"), None), Some(scena), false).unwrap();
    assert_eq!(da().len(), 3);
    // Riordinare e annotare toccano solo il legame indicato.
    c.reorder_relation_ends(me, s, scena, rel, anna, &capi(Some("bm2"), None), -2).unwrap();
    assert_eq!(da(), [Some("bm2".into()), None, Some("bm1".into())]);
    c.set_relation_attr_ends(me, s, scena, rel, anna, &capi(Some("bm1"), None), "ruolo", Some(json!("protagonista"))).unwrap();
    let o = c.get_object(me, s, scena).unwrap().object;
    let ruoli: Vec<Option<serde_json::Value>> = o.rel[rel]
        .iter()
        .map(|t| match t {
            RelTarget::WithAttrs(r) => r.attrs.get("ruolo").cloned(),
            RelTarget::Id(_) => None,
        })
        .collect();
    assert_eq!(ruoli, [None, None, Some(json!("protagonista"))]);
    assert!(o.rel[rel][2].is(anna, &capi(Some("bm1"), None)), "l'attributo conserva i capi");
    // Dal pannello di Anna l'attributo sta sul legame giusto.
    let sec = sezione(c, &e, anna, rel, Side::In);
    let con: Vec<(&str, Option<&serde_json::Value>)> = sec.items.iter().map(|i| (i.da(), i.attrs.get("ruolo"))).collect();
    assert!(con.contains(&("bm1", Some(&json!("protagonista")))) && con.contains(&("", None)), "{con:?}");
    // Togliere da=bm1 lascia gli altri due.
    c.unlink_ends(me, s, scena, rel, anna, &capi(Some("bm1"), None)).unwrap();
    assert_eq!(da(), [Some("bm2".into()), None]);
    c.unlink(me, s, scena, rel, anna).unwrap();
    assert_eq!(da(), [Some("bm2".into())], "unlink senza capi toglie solo il legame semplice");
}

/// Le operazioni dell'API su una relazione dichiarata: un legame con capi verso un elemento
/// già collegato si aggiunge (non è «già presente»), uno uguale no.
#[test]
fn operazioni_con_capi_su_relazione_dichiarata() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let scena = c.create_object(me, s, new("scena", "Stazione", None)).unwrap().object.id;
    c.apply_ops(me, s, scena, vec![Op::InsertBlock { after: None, block: blocco_segnalibri(&[("bm1", "Uno")]) }]).unwrap();
    let anna = c.create_object(me, s, new("personaggio", "Anna", None)).unwrap().object.id;
    let add = |da: Option<&str>| Op::AddRelation { rel: "personaggi".into(), target: anna, da: da.map(Into::into), a: None };
    c.apply_ops(me, s, scena, vec![add(None)]).unwrap();
    c.apply_ops(me, s, scena, vec![add(Some("bm1"))]).unwrap();
    c.apply_ops(me, s, scena, vec![add(Some("bm1")), add(None)]).unwrap();
    let ends: Vec<cs_model::Anchors> =
        c.get_object(me, s, scena).unwrap().object.rel["personaggi"].iter().map(RelTarget::anchors).collect();
    assert_eq!(ends, [capi(None, None), capi(Some("bm1"), None)]);
}

/// Con `cardinality: one` ogni legame conta: il secondo legame B→A (da=bm2) toglie il primo
/// (da=bm1) senza domande, perché cambia solo il file di B; e la domanda, quando serve,
/// porta i capi del legame da togliere.
#[test]
fn cardinalita_conta_i_legami() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let uno = relazione_testi(c, me, "Unico", Cardinality::One, false);
    let a = testo_con(c, &e, "A", &[("bm-a", "Punto di A")]);
    let b = testo_con(c, &e, "B", &[("bm1", "Uno"), ("bm2", "Due")]);
    c.link_ends(me, s, b, &uno, a, &capi(Some("bm1"), None), Some(b), false).unwrap();
    c.link_ends(me, s, b, &uno, a, &capi(Some("bm2"), None), Some(b), false).unwrap();
    let ends: Vec<cs_model::Anchors> = c.get_object(me, s, b).unwrap().object.rel[&uno].iter().map(RelTarget::anchors).collect();
    assert_eq!(ends, [capi(Some("bm2"), None)]);
    // Dal pannello di A si chiede, e la rimozione porta i capi.
    let err = c.link_ends(me, s, b, &uno, a, &capi(Some("bm1"), Some("bm-a")), Some(a), false).unwrap_err();
    let CoreError::Cardinality(conflict) = err else { panic!("serve una conferma: {err:?}") };
    assert_eq!(conflict.removals.len(), 1);
    let r = &conflict.removals[0];
    assert_eq!((r.holder, r.held, r.ends.clone()), (b, a, capi(Some("bm2"), None)));
    c.link_ends(me, s, b, &uno, a, &capi(Some("bm1"), Some("bm-a")), Some(a), true).unwrap();
    let ends: Vec<cs_model::Anchors> = c.get_object(me, s, b).unwrap().object.rel[&uno].iter().map(RelTarget::anchors).collect();
    assert_eq!(ends, [capi(Some("bm1"), Some("bm-a"))]);
    // Anche con le operazioni dell'API: la sostituzione silenziosa toglie il legame con capi.
    c.apply_ops(me, s, b, vec![Op::AddRelation { rel: uno.clone(), target: a, da: Some("bm2".into()), a: None }]).unwrap();
    let ends: Vec<cs_model::Anchors> = c.get_object(me, s, b).unwrap().object.rel[&uno].iter().map(RelTarget::anchors).collect();
    assert_eq!(ends, [capi(Some("bm2"), None)]);
}

/// Un legame simmetrico tenuto da B (da=bm-b, a=bm-a) visto da A: i capi scambiati; si toglie
/// dal pannello di A con i capi di A; ricollegarlo da A con i capi scambiati non lo raddoppia.
#[test]
fn simmetrica_vista_dall_altro_capo() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let sim = relazione_testi(c, me, "Rima", Cardinality::Many, true);
    let a = testo_con(c, &e, "A", &[("bm-a", "Punto di A")]);
    let b = testo_con(c, &e, "B", &[("bm-b", "Punto di B")]);
    c.link_ends(me, s, b, &sim, a, &capi(Some("bm-b"), Some("bm-a")), Some(b), false).unwrap();
    // Da A, con i capi visti da A: c'è già (tenuto da B).
    c.link_ends(me, s, a, &sim, b, &capi(Some("bm-a"), Some("bm-b")), Some(a), false).unwrap();
    assert!(collegati(c, &e, a, &sim).is_empty(), "niente doppioni");
    let sec = sezione(c, &e, a, &sim, Side::Sym);
    assert_eq!(sec.items.len(), 1);
    let it = &sec.items[0];
    assert_eq!((it.id, it.owner), (b, b));
    assert_eq!((titolo_capo(&it.qui).as_deref(), titolo_capo(&it.altro).as_deref()), (Some("Punto di A"), Some("Punto di B")));
    assert_eq!((it.da(), it.a()), ("bm-b", "bm-a"));
    c.unlink_ends(me, s, a, &sim, b, &capi(Some("bm-a"), Some("bm-b"))).unwrap();
    assert!(collegati(c, &e, b, &sim).is_empty());
}

/// Tolto il segnalibro dal testo di A, il legame resta: il pannello di B lo mostra
/// «mancante» (titolo assente) e si può togliere.
#[test]
fn segnalibro_tolto_lascia_il_legame() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let cita = relazione_testi(c, me, "Cita", Cardinality::Many, false);
    let a = testo_con(c, &e, "A", &[("bm-a", "Punto di A")]);
    let b = testo_con(c, &e, "B", &[("bm-b", "Punto di B")]);
    let ends = capi(Some("bm-b"), Some("bm-a"));
    c.link_ends(me, s, b, &cita, a, &ends, Some(b), false).unwrap();
    let blocco = c.get_object(me, s, a).unwrap().object.body.unwrap()[0].clone();
    let nuovo = Block { id: blocco.id, ..Block::paragraph(vec![Segment::text("Senza segnalibri")]) };
    c.apply_ops(me, s, a, vec![Op::UpdateBlock { id: blocco.id, base: blocco.hash(), block: nuovo }]).unwrap();
    let sec = sezione(c, &e, b, &cita, Side::Out);
    assert_eq!(sec.items.len(), 1);
    let altro = sec.items[0].altro.as_ref().expect("il capo resta");
    assert_eq!((altro.id.as_str(), altro.title.as_deref(), altro.color.as_str()), ("bm-a", None, ""));
    assert_eq!(titolo_capo(&sec.items[0].qui).as_deref(), Some("Punto di B"));
    c.unlink_ends(me, s, b, &cita, a, &ends).unwrap();
    assert!(collegati(c, &e, b, &cita).is_empty());
}

/// Un segnalibro che non c'è (da una parte o dall'altra) non si collega; i capi sulle
/// relazioni dell'albero nemmeno.
#[test]
fn segnalibro_inesistente_non_si_collega() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let cita = relazione_testi(c, me, "Cita", Cardinality::Many, false);
    let a = testo_con(c, &e, "A", &[("bm-a", "Punto di A")]);
    let b = testo_con(c, &e, "B", &[("bm-b", "Punto di B")]);
    for ends in [capi(Some("bm-b"), Some("nessuno")), capi(Some("nessuno"), Some("bm-a"))] {
        let err = c.link_ends(me, s, b, &cita, a, &ends, Some(b), false).unwrap_err();
        assert!(matches!(err, CoreError::Invalid(_)), "{err:?}");
    }
    let err = c.link_ends(me, s, b, "vedi", a, &capi(None, Some("nessuno")), Some(b), false).unwrap_err();
    assert!(matches!(err, CoreError::Invalid(_)), "anche le relazioni libere: {err:?}");
    assert!(collegati(c, &e, b, &cita).is_empty());
    let libro = c.create_object(me, s, new("libro", "Libro", None)).unwrap().object.id;
    let err = c.link_ends(me, s, libro, "libro_capitolo", a, &capi(None, Some("bm-a")), None, false).unwrap_err();
    assert!(matches!(err, CoreError::Invalid(_)), "{err:?}");
}

/// Chi vede solo alcuni documenti (ruoli sui documenti) non vede i legami verso gli altri,
/// e nessun segnalibro dei documenti che non legge finisce nella vista.
#[test]
fn capi_verso_documenti_illeggibili_non_si_vedono() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path(), Box::new(Roles)).unwrap();
    let anna = Actor::user(Uuid::now_v7(), "anna", false);
    let bruno = Actor::user(Uuid::now_v7(), "bruno", false);
    let s = core.create_space(&anna, "Romanzo").unwrap().id;
    let mk = |titolo: &str, bm: (&str, &str)| {
        let id = core.create_object(&anna, s, new("capitolo", titolo, None)).unwrap().object.id;
        core.apply_ops(&anna, s, id, vec![Op::InsertBlock { after: None, block: blocco_segnalibri(&[bm]) }]).unwrap();
        id
    };
    let a = mk("A", ("bm-a", "segreto"));
    let b = mk("B", ("bm-b", "visibile"));
    core.link_ends(&anna, s, b, "vedi", a, &capi(Some("bm-b"), Some("bm-a")), Some(b), false).unwrap();
    core.link_ends(&anna, s, a, "vedi", b, &capi(Some("bm-a"), Some("bm-b")), Some(a), false).unwrap();
    core.set_object_members(&anna, s, b, vec![Member { user: bruno.user, role: Role::Reader }]).unwrap();
    // Anna vede tutto.
    let v = serde_json::to_string(&core.relation_view(&anna, s, b).unwrap()).unwrap();
    assert!(v.contains("segreto"), "{v}");
    // Bruno no: nessun elemento verso A, e «segreto» in nessun campo.
    let view = core.relation_view(&bruno, s, b).unwrap();
    assert!(view.sections.iter().all(|sec| sec.items.iter().all(|i| i.id != a)), "{view:?}");
    let v = serde_json::to_string(&view).unwrap();
    assert!(!v.contains("segreto"), "{v}");
}

/// L'elenco dei segnalibri di un documento lo ottiene solo chi lo legge: per gli altri è un
/// errore, non un elenco vuoto.
#[test]
fn segnalibri_di_un_documento_solo_a_chi_lo_legge() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path(), Box::new(Roles)).unwrap();
    let anna = Actor::user(Uuid::now_v7(), "anna", false);
    let bruno = Actor::user(Uuid::now_v7(), "bruno", false);
    let s = core.create_space(&anna, "Romanzo").unwrap().id;
    let mk = |titolo: &str, bm: (&str, &str)| {
        let id = core.create_object(&anna, s, new("capitolo", titolo, None)).unwrap().object.id;
        core.apply_ops(&anna, s, id, vec![Op::InsertBlock { after: None, block: blocco_segnalibri(&[bm]) }]).unwrap();
        id
    };
    let a = mk("A", ("bm-a", "segreto"));
    let b = mk("B", ("bm-b", "visibile"));
    core.set_object_members(&anna, s, b, vec![Member { user: bruno.user, role: Role::Reader }]).unwrap();
    let ids = |v: Vec<cs_model::Bookmark>| v.into_iter().map(|x| x.id).collect::<Vec<_>>();
    assert_eq!(ids(core.bookmarks_of(&anna, s, a).unwrap()), ["bm-a"]);
    assert_eq!(ids(core.bookmarks_of(&bruno, s, b).unwrap()), ["bm-b"]);
    assert!(core.bookmarks_of(&bruno, s, a).is_err(), "Bruno non legge A");
}

/// Collegare senza dare un nome di relazione (vuoto o di soli spazi) crea un collegamento del
/// nucleo: simmetrico, visto da tutte e due le parti, senza doppioni.
#[test]
fn collegare_senza_nome_crea_un_collegamento() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let a = c.create_object(me, s, new("scena", "A", None)).unwrap().object.id;
    let b = c.create_object(me, s, new("personaggio", "B", None)).unwrap().object.id;
    c.link(me, s, b, "", a, None, false).unwrap();
    assert_eq!(collegati(c, &e, b, "collegamento"), vec![a]);
    // Ripetere, anche dall'altra parte e con nomi di soli spazi, non aggiunge nulla.
    c.link(me, s, b, "  ", a, None, false).unwrap();
    c.link(me, s, a, "", b, None, false).unwrap();
    assert_eq!(collegati(c, &e, b, "collegamento"), vec![a]);
    assert!(collegati(c, &e, a, "collegamento").is_empty());
    for (x, y) in [(a, b), (b, a)] {
        let sec = sezione(c, &e, x, "collegamento", Side::Sym);
        assert!(sec.declared);
        assert_eq!(sec.items.iter().map(|i| i.id).collect::<Vec<_>>(), [y]);
    }
}

/// Un legame libero «collegamento» scritto prima della relazione del nucleo si vede nella
/// sezione dichiarata da tutte e due le parti, una volta sola (niente sezione libera a parte).
#[test]
fn collegamenti_liberi_esistenti_diventano_dichiarati() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let a = c.create_object(me, s, new("appunto", "A", None)).unwrap().object.id;
    let b = c.create_object(me, s, new("luogo", "B", None)).unwrap().object.id;
    c.apply_ops(me, s, b, vec![Op::AddRelation { rel: "collegamento".into(), target: a, da: None, a: None }]).unwrap();
    for (x, y) in [(a, b), (b, a)] {
        let view = c.relation_view(me, s, x).unwrap();
        let con: Vec<_> = view.sections.iter().filter(|sec| sec.key == "collegamento").collect();
        assert_eq!(con.len(), 1, "una sola sezione");
        assert!(con[0].declared && con[0].side == Side::Sym);
        assert_eq!(con[0].items.iter().map(|i| i.id).collect::<Vec<_>>(), [y]);
    }
}

/// F8 (14 dicembre 2026): un intervallo di commento enorme si rifiuta, e un file con un
/// offset già enorme non manda in overflow lo spostamento di quando due paragrafi si uniscono.
#[test]
fn commento_con_offset_enorme_rifiutato() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let scena = c.create_object(me, s, new("scena", "La baita", None)).unwrap().object.id;
    let p1 = Block::paragraph(vec![Segment::text("Il fuoco era spento. ")]);
    let p2 = Block::paragraph(vec![Segment::text("Fuori nevicava.")]);
    let (id1, id2) = (p1.id, p2.id);
    let v = c
        .apply_ops(me, s, scena, vec![Op::InsertBlock { after: None, block: p1.clone() }, Op::InsertBlock { after: Some(id1), block: p2 }])
        .unwrap();
    let (h1, h2) = (v.hashes[&id1], v.hashes[&id2]);
    let nuovo = |da: Option<i64>, a: Option<i64>| crate::NewComment {
        blocco: id2,
        da,
        a,
        citazione: None,
        in_risposta_a: None,
        body: vec![Block::paragraph(vec![Segment::text("Mah.")])],
    };
    for (da, a) in [(Some(0), Some(i64::MAX)), (Some(i64::MAX - 1), Some(i64::MAX)), (Some(i64::MAX), None), (None, Some(i64::MAX)), (Some(-1), None), (None, Some(-1))] {
        assert!(matches!(c.create_comment(me, s, nuovo(da, a)), Err(CoreError::Invalid(_))), "{da:?} {a:?}");
    }
    assert!(c.create_comment(me, s, nuovo(Some(0), Some(5))).is_ok());
    // Un file modificato a mano con un offset al limite: unire i paragrafi non va in overflow.
    let cid = c.create_comment(me, s, nuovo(Some(0), Some(5))).unwrap().object.id;
    let mut o = c.load(s, cid).unwrap();
    o.fields.insert(cs_model::COMMENT_FROM.into(), json!(i64::MAX - 1));
    o.fields.insert(cs_model::COMMENT_TO.into(), json!(i64::MAX));
    c.persist(me, s, &mut o).unwrap();
    let mut unito = p1.clone();
    unito.kind = BlockKind::Paragraph { content: vec![Segment::text("Il fuoco era spento. Fuori nevicava.")] };
    c.apply_ops(me, s, scena, vec![Op::UpdateBlock { id: id1, base: h1, block: unito }, Op::DeleteBlock { id: id2, base: h2 }]).unwrap();
    let o = c.load(s, cid).unwrap();
    assert_eq!(o.fields[cs_model::COMMENT_TO], json!(i64::MAX));
}

/// F8: numeri enormi o strani in una data non mandano in panico e non si troncano.
#[test]
fn calendario_numeri_fuori_scala() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let mut fields: std::collections::BTreeMap<String, serde_json::Value> = std::collections::BTreeMap::new();
    fields.insert("nome".into(), json!("Calendario della Terra"));
    fields.insert("ore".into(), json!(4_294_967_297_i64));
    let o = NewObject { type_key: "calendario".into(), parent: None, position: None, fields, body: None, has_body: true };
    let terra = c.create_object(me, s, o).unwrap().object.id;
    let cals = c.calendars(s).unwrap();
    let cal = cals.calendar(terra).unwrap();
    assert!(cal.hours >= 1 && cal.hours <= 1_000_000, "le ore non si troncano a 1: {}", cal.hours);
    // Giorno e mese oltre u32 non si troncano in uno valido.
    for t in ["4294967297/1/312", "1/4294967297/312", "1/1/9223372036854775807", "9223372036854775807", "-9223372036854775808", "312 ore nan", "312 ore inf", "312 ore -3"] {
        assert!(c.parse_story_date(s, None, None, t).is_err(), "{t}");
    }
    // Una data già nel file, con numeri al limite: nessun panico.
    let fam = &cals.families[0];
    for (year, month, day, hour) in [(i64::MAX, Some(1), Some(1), None), (i64::MIN, None, None, None), (0, Some(0), Some(0), None), (5, Some(u32::MAX), Some(u32::MAX), Some(f64::NAN)), (0, None, None, Some(f64::INFINITY))] {
        let d = crate::StoryDate { calendar: None, year, month, day, hour };
        let _ = cal.show(&d);
        let _ = fam.calendars.position(&d);
    }
    let _ = fam.calendars.date_in(cal, f64::MAX);
    let _ = fam.calendars.date_in(cal, f64::NAN);
    let _ = cal.year_text(i64::MIN);
    let _ = cal.year_text(i64::MAX);
}

/// F8: un `categorie.json` con un ciclo (scritto a mano) non blocca le modifiche: prima la
/// camminata verso l'alto non finiva mai e teneva il blocco di scrittura.
#[test]
fn categorie_con_ciclo_non_bloccano() {
    use crate::{CategoryPatch, NewCategory};
    let dir = tempfile::tempdir().unwrap();
    let c = Core::open(dir.path(), Box::new(Roles)).unwrap();
    let admin = Actor::user(Uuid::now_v7(), "admin", true);
    let (a, b) = (Uuid::now_v7(), Uuid::now_v7());
    let cat = |id: Uuid, nome: &str, genitore: Uuid| json!({ "id": id, "nome": nome, "genitore": genitore, "tipo": "pubblica" });
    let file = json!({ "format": 1, "sistema_caricate": true, "categorie": [cat(a, "A", b), cat(b, "B", a)] });
    std::fs::write(dir.path().join("categorie.json"), serde_json::to_vec(&file).unwrap()).unwrap();
    let libera = c.create_category(&admin, NewCategory { nome: "Libera".into(), genitore: None, tipo: Some(crate::CategoryKind::Pubblica), descrizione: String::new() }).unwrap().id;
    let (tx, rx) = std::sync::mpsc::channel();
    let c2 = c.clone();
    let admin2 = admin.clone();
    std::thread::spawn(move || {
        // Sotto una categoria dentro il ciclo: la camminata passa dal ciclo.
        let r = c2.update_category(&admin2, libera, CategoryPatch { genitore: Some(Some(a)), ..Default::default() });
        let _ = tx.send(r.is_ok() || r.is_err());
    });
    assert!(rx.recv_timeout(std::time::Duration::from_secs(10)).is_ok(), "la modifica non finisce: ciclo infinito");
    // Spostare una categoria del ciclo dentro sé stessa resta un errore.
    assert!(matches!(c.update_category(&admin, a, CategoryPatch { genitore: Some(Some(a)), ..Default::default() }), Err(CoreError::Invalid(_))));
}

/// Una catena di `n` oggetti, ognuno figlio del precedente, come file di un pacchetto.
fn catena_di_oggetti(n: usize) -> Vec<Object> {
    let mut v: Vec<Object> = (0..n).map(|_| Object::with_body("appunto")).collect();
    for i in 0..n.saturating_sub(1) {
        let figlio = v[i + 1].id;
        v[i].rel.insert(REL_CHILDREN.into(), vec![RelTarget::Id(figlio)]);
    }
    v
}

/// F8: un pacchetto con una catena di figli troppo profonda si rifiuta con un errore (senza
/// ricorsione senza limite); uno al limite si importa.
#[test]
fn pacchetto_troppo_profondo() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let pacchetto = |n: usize| {
        let oggetti = catena_di_oggetti(n);
        crate::Package {
            formato: crate::PACKAGE_FORMAT.into(),
            versione: crate::PACKAGE_VERSION,
            esportato: String::new(),
            spazio: "X".into(),
            radici: vec![oggetti[0].id],
            oggetti: oggetti.iter().map(|o| serde_json::to_value(o).unwrap()).collect(),
            immagini: Default::default(),
        }
    };
    let giu = cs_model::PROFONDITA_MASSIMA;
    assert!(matches!(c.import_package(me, s, None, pacchetto(giu + 1)), Err(CoreError::Invalid(_))));
    assert!(matches!(c.import_package(me, s, None, pacchetto(100_000)), Err(CoreError::Invalid(_))));
    assert_eq!(c.import_package(me, s, None, pacchetto(giu)).unwrap(), giu);
}

/// Un pacchetto con un ciclo di figli che nessuna radice raggiunge: gli oggetti si importano lo
/// stesso, e il ciclo si apre.
#[test]
fn pacchetto_con_un_ciclo_di_figli() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let mut oggetti = catena_di_oggetti(3);
    // Il primo è la radice, da solo; gli altri due sono figli l'uno dell'altro.
    oggetti[0].rel.clear();
    let secondo = oggetti[1].id;
    oggetti[2].rel.insert(REL_CHILDREN.into(), vec![RelTarget::Id(secondo)]);
    let p = crate::Package {
        formato: crate::PACKAGE_FORMAT.into(),
        versione: crate::PACKAGE_VERSION,
        esportato: String::new(),
        spazio: "X".into(),
        radici: vec![oggetti[0].id],
        oggetti: oggetti.iter().map(|o| serde_json::to_value(o).unwrap()).collect(),
        immagini: Default::default(),
    };
    assert_eq!(c.import_package(me, s, None, p).unwrap(), 3);
}

/// Un documento di uno spazio ricevuto senza il permesso di esportare non si sposta; se il
/// proprietario lo cede, sì.
#[test]
fn un_documento_ceduto_si_sposta_senza_il_permesso_di_esportare() {
    let e = env();
    let (c, me, a) = (&e.core, &e.me, e.space);
    let b = c.create_space(me, "Mio").unwrap().id;
    let cap = c.create_object(me, a, new("capitolo", "La frana", None)).unwrap().object.id;
    c.set_remote_export(a, false);
    assert!(c.move_to_space(me, a, cap, b, None, None).is_err());
    c.move_handed_over(me, a, cap, b).unwrap();
    assert_eq!(titles(&c.tree(me, b, None).unwrap()), ["La frana"]);
}

/// F8: `import_tree` rifiuta un albero più profondo del limite, prima di scrivere niente.
#[test]
fn importazione_troppo_profonda() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let catena = |n: usize| {
        let mut nodo: Option<ImportNode> = None;
        for _ in 0..n {
            nodo = Some(ImportNode { object: Object::with_body("appunto"), children: nodo.into_iter().collect() });
        }
        nodo.unwrap()
    };
    let giu = cs_model::PROFONDITA_MASSIMA;
    assert!(matches!(c.import_tree(me, s, None, vec![catena(giu + 1)]), Err(CoreError::Invalid(_))));
    assert!(c.tree(me, s, None).unwrap().is_empty(), "non ha scritto niente");
    assert_eq!(c.import_tree(me, s, None, vec![catena(giu)]).unwrap(), giu);
}

// --- F9–F11: scritture sicure e corse (14 dicembre 2026) ------------------------------

/// F9: rimettere uno spazio da una cartella la cui copia non riesce (un file illeggibile) lascia
/// lo spazio di prima com'era, senza cartelle a metà accanto.
#[cfg(unix)]
#[test]
fn sostituzione_spazio_fallita_lascia_il_vecchio() {
    use std::os::unix::fs::PermissionsExt;
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    // La cartella da rimettere: lo spazio com'era prima di Anna, più un file che non si legge.
    let fuori = tempfile::tempdir().unwrap();
    let src = fuori.path().join("spazio");
    archivio::copy_dir(&c.space_dir_for_archive(me, s).unwrap(), &src).unwrap();
    let illeggibile = src.join("objects").join(format!("{}.json", cs_model::new_id()));
    std::fs::create_dir_all(illeggibile.parent().unwrap()).unwrap();
    std::fs::write(&illeggibile, "{}").unwrap();
    std::fs::set_permissions(&illeggibile, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&illeggibile).is_ok() {
        return; // da root i permessi non fermano la lettura: il caso non si prova
    }
    let anna = c.create_object(me, s, new("personaggio", "Anna", None)).unwrap().object.id;

    assert!(matches!(c.import_space_dir(me, &src), Err(CoreError::Invalid(_))));
    // Lo spazio di prima c'è ancora, con Anna, sul disco e nella cache.
    assert!(c.store.objects_dir(s).join(format!("{anna}.json")).exists(), "il file di Anna è sparito");
    assert_eq!(c.get_object(me, s, anna).unwrap().object.title(), "Anna");
    assert_eq!(titles(&c.tree(me, s, None).unwrap()), ["Anna"]);
    // Nessuna copia a metà accanto agli spazi.
    let spazi = c.store.space_dir(s).parent().unwrap().to_path_buf();
    let avanzi: Vec<String> = std::fs::read_dir(&spazi)
        .unwrap()
        .map(|d| d.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with('.'))
        .collect();
    assert!(avanzi.is_empty(), "cartelle rimaste: {avanzi:?}");

    // Con un file che si legge la sostituzione riesce e toglie la cartella vecchia.
    std::fs::remove_file(&illeggibile).unwrap();
    c.import_space_dir(me, &src).unwrap();
    assert!(c.tree(me, s, None).unwrap().is_empty(), "lo spazio è quello rimesso");
    let avanzi = std::fs::read_dir(&spazi).unwrap().filter(|d| d.as_ref().unwrap().file_name().to_string_lossy().starts_with('.')).count();
    assert_eq!(avanzi, 0);
}

/// F11: un file dello schema che lo schema rifiuta non resta sul disco (si rimette quello di
/// prima, o sparisce se era nuovo), e una scrittura che non riesce non lascia temporanei.
#[test]
fn schema_non_valido_non_resta_su_disco() {
    let e = env();
    let c = &e.core;
    let user = e.me.user;
    c.create_type(&e.me, "Fazione", None, true, None, vec![]).unwrap();
    let dir = c.schema_user_dir(user);
    let nomi = || {
        let mut v: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|d| d.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    };
    let prima = nomi();
    assert_eq!(prima.len(), 1);
    let path = dir.join(&prima[0]);
    let testo = std::fs::read(&path).unwrap();
    let file: cs_schema::TypeFile = serde_json::from_slice(&testo).unwrap();

    // Un tipo che prende la chiave di uno del nucleo: rifiutato, il file torna com'era.
    let mut rotto = file.clone();
    rotto.key = "personaggio".into();
    assert!(matches!(c.write_schema_file(user, &path, &rotto), Err(CoreError::Invalid(_))));
    assert_eq!(std::fs::read(&path).unwrap(), testo);
    assert_eq!(nomi(), prima);
    // Un file nuovo rifiutato non resta.
    let id = cs_model::new_id();
    let mut nuovo = rotto.clone();
    nuovo.id = id;
    assert!(c.write_schema_file(user, &dir.join(format!("{id}.json")), &nuovo).is_err());
    assert_eq!(nomi(), prima);
    assert!(c.schema_of(user).warnings().is_empty());

    // Una scrittura che non riesce (al posto del file c'è una cartella): errore, e niente
    // temporanei rimasti nella cartella dello schema.
    let id = cs_model::new_id();
    let cartella = dir.join(format!("{id}.json"));
    std::fs::create_dir(&cartella).unwrap();
    std::fs::write(cartella.join("dentro"), "x").unwrap();
    let mut altro = file.clone();
    altro.id = id;
    altro.key = "clan".into();
    altro.label = Some("Clan".into());
    assert!(c.write_schema_file(user, &cartella, &altro).is_err());
    let mut atteso = prima.clone();
    atteso.push(format!("{id}.json"));
    atteso.sort();
    assert_eq!(nomi(), atteso, "temporanei rimasti");
}

/// The log of [`Spia`]: (permission, writer lock held, local limit of the space) per check.
type RegistroSpia = Arc<std::sync::Mutex<Vec<(Permission, bool, Option<Role>)>>>;

/// An authorizer for the F10 tests that allows everything (as in the app) and records, for each
/// check of a permission on a space, whether the writer lock was held at that moment and the
/// reader/commenter limit the space had then.
struct Spia {
    /// The core being watched, set right after it is opened.
    core: Arc<std::sync::OnceLock<std::sync::Weak<Core>>>,
    /// (permission, writer lock held, local limit of the space) for every check.
    log: RegistroSpia,
}

impl Authorizer for Spia {
    /// Like the app: no roles.
    fn uses_roles(&self) -> bool {
        false
    }
    /// Allows everything, recording the state of the lock and of the limit.
    fn allows(&self, _: &Actor, space: Option<Uuid>, _: Option<Role>, p: Permission) -> bool {
        if let (Some(s), Some(core)) = (space, self.core.get().and_then(|w| w.upgrade())) {
            let held = core.writer.try_lock().is_err();
            self.log.lock().unwrap().push((p, held, core.local_cap(s)));
        }
        true
    }
}

/// A `Core` with the [`Spia`] authorizer, a local actor and a fresh space, plus the log.
fn env_spia() -> (Env, RegistroSpia) {
    let dir = tempfile::tempdir().unwrap();
    let cell = Arc::new(std::sync::OnceLock::new());
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let core = Core::open(dir.path(), Box::new(Spia { core: Arc::clone(&cell), log: Arc::clone(&log) })).unwrap();
    cell.set(Arc::downgrade(&core)).unwrap();
    let me = Actor::local();
    let space = core.create_space(&me, "Il rifugio").unwrap().id;
    (Env { _dir: dir, core, me, space }, log)
}

/// F10: un permesso tolto mentre un lotto aspetta il blocco di scrittura vale. La corsa non si
/// riproduce senza affidarsi ai tempi, così il test prova la condizione che la chiude: in
/// `apply_ops`, `move_object` e `trash_object` il permesso che decide si controlla con il blocco
/// dello scrittore già preso (prima si controllava fuori, e la revoca arrivata nel frattempo non
/// fermava il lotto).
#[test]
fn permesso_tolto_durante_il_lotto() {
    let (e, log) = env_spia();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let a = c.create_object(me, s, new("personaggio", "Anna", None)).unwrap().object.id;
    let b = c.create_object(me, s, new("personaggio", "Bruno", None)).unwrap().object.id;
    // Gli ultimi controlli di ogni chiamata (quelli che decidono) vanno fatti sotto il blocco.
    let sotto_il_blocco = |cosa: &str, permessi: &[Permission]| {
        let l = log.lock().unwrap();
        let visti: Vec<&(Permission, bool, Option<Role>)> = l.iter().filter(|(p, _, _)| permessi.contains(p)).collect();
        assert!(!visti.is_empty(), "{cosa}: nessun controllo");
        for p in permessi {
            let ultimo = visti.iter().rev().find(|(q, _, _)| q == p).unwrap_or_else(|| panic!("{cosa}: {p:?} non controllato"));
            assert!(ultimo.1, "{cosa}: {p:?} controllato senza il blocco dello scrittore");
        }
    };

    log.lock().unwrap().clear();
    c.apply_ops(me, s, a, vec![Op::SetField { field: "titolo".into(), value: Some(json!("Anna Bianchi")) }]).unwrap();
    sotto_il_blocco("apply_ops", &[Permission::ObjectEdit]);

    log.lock().unwrap().clear();
    c.move_object(me, s, b, Some(a), None).unwrap();
    sotto_il_blocco("move_object", &[Permission::ObjectEdit, Permission::ObjectCreate]);

    log.lock().unwrap().clear();
    c.trash_object(me, s, b).unwrap();
    sotto_il_blocco("trash_object", &[Permission::ObjectDelete]);

    // E con il ruolo tolto (lettore), il lotto si rifiuta.
    c.set_remote_role(s, Some(Role::Reader));
    assert!(matches!(
        c.apply_ops(me, s, a, vec![Op::SetField { field: "titolo".into(), value: Some(json!("X")) }]),
        Err(CoreError::Forbidden)
    ));
}

/// F10: un oggetto eliminato su un altro computer va nel cestino anche in uno spazio ricevuto in
/// sola lettura, senza togliere (nemmeno per un momento) il limite di lettore: prima lo si
/// toglieva e rimetteva fuori dal blocco, e nel frattempo una modifica da qui passava (e un ruolo
/// cambiato da un altro giro tornava quello di prima).
#[test]
fn eliminazione_sincronizzata_non_toglie_la_sola_lettura() {
    let (e, log) = env_spia();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let a = c.create_object(me, s, new("personaggio", "Anna", None)).unwrap().object.id;
    c.set_remote_role(s, Some(Role::Reader));
    log.lock().unwrap().clear();
    assert!(c.apply_synced_deletion(me, s, a).unwrap());
    let l = log.lock().unwrap().clone();
    assert!(!l.is_empty());
    for (p, _, cap) in &l {
        assert_eq!(*cap, Some(Role::Reader), "durante l'eliminazione ({p:?}) lo spazio non era più in sola lettura");
    }
    assert_eq!(c.local_cap(s), Some(Role::Reader));
    assert!(c.tree(me, s, None).unwrap().is_empty(), "Anna è nel cestino");
}

/// F10: il segno «arrivato dalla sincronizzazione» si toglie anche quando il file arrivato è
/// uguale a quello che c'era (cache invariata): altrimenti la prossima modifica fatta fuori
/// dall'app sarebbe presa per una arrivata dalla sincronizzazione.
#[test]
fn synced_writes_pulito_se_invariato() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let a = c.create_object(me, s, new("personaggio", "Anna", None)).unwrap().object.id;
    let o = c.get_object(me, s, a).unwrap().object;
    c.apply_synced_object(s, o.clone()).unwrap();
    assert!(!lock(&c.synced_writes).contains_key(&a));
    // Di nuovo lo stesso: il file non cambia, la cache resta com'era.
    let o = c.store.read_object(s, a).unwrap().object;
    c.apply_synced_object(s, o).unwrap();
    assert!(!lock(&c.synced_writes).contains_key(&a), "segno rimasto con un file invariato");
}

// --- F9–F11, fix round 1 ----------------------------------------------------------------

/// F10: se la scrittura di un oggetto arrivato dalla sincronizzazione non riesce, il segno
/// «arrivato dalla sincronizzazione» non resta (altrimenti la prossima modifica esterna dello
/// stesso oggetto passerebbe per sincronizzata, attribuita a chi aveva firmato).
#[test]
fn synced_writes_pulito_se_la_scrittura_fallisce() {
    let e = env();
    let (c, s) = (&e.core, e.space);
    // Al posto della cartella degli oggetti c'è un file: nessun oggetto si scrive.
    let objects = c.store.objects_dir(s);
    if objects.exists() {
        std::fs::remove_dir_all(&objects).unwrap();
    }
    std::fs::write(&objects, "non una cartella").unwrap();
    let o = Object::with_body("appunto");
    let id = o.id;
    assert!(c.apply_synced_object_signed(s, o, Some(cs_model::new_id())).is_err());
    assert!(!lock(&c.synced_writes).contains_key(&id), "segno rimasto dopo una scrittura fallita");
}

/// F9: un'interruzione fra i due rinomina della sostituzione (la cartella dello spazio già da
/// parte, la copia non ancora al suo posto) si ripara alla prossima apertura: lo spazio di prima
/// torna, e le cartelle temporanee rimaste si tolgono.
#[test]
fn sostituzione_interrotta_si_ripara_all_apertura() {
    let e = env();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let anna = c.create_object(me, s, new("personaggio", "Anna", None)).unwrap().object.id;
    let dst = c.store.space_dir(s);
    let spazi = dst.parent().unwrap().to_path_buf();
    // Come dopo il primo rinomina: lo spazio da parte, la copia (a metà) accanto.
    std::fs::rename(&dst, spazi.join(format!(".{s}.vecchio-{}.tmp", cs_model::new_id()))).unwrap();
    let copia = spazi.join(format!(".{s}.importa-{}.tmp", cs_model::new_id()));
    std::fs::create_dir_all(copia.join("objects")).unwrap();
    std::fs::write(copia.join("space.json"), "{").unwrap();
    // Una copia rimasta da un'interruzione durante la copia di un altro spazio.
    std::fs::create_dir_all(spazi.join(format!(".{}.importa-{}.tmp", cs_model::new_id(), cs_model::new_id()))).unwrap();

    let riaperto = Core::open(e._dir.path(), Box::new(AllowAll)).unwrap();
    assert!(dst.join("space.json").exists(), "lo spazio di prima non è tornato");
    assert_eq!(riaperto.get_object(me, s, anna).unwrap().object.title(), "Anna");
    let avanzi: Vec<String> = std::fs::read_dir(&spazi)
        .unwrap()
        .map(|d| d.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with('.'))
        .collect();
    assert!(avanzi.is_empty(), "cartelle rimaste: {avanzi:?}");
}

/// F9: la riparazione guarda che la voce sia una cartella e che lo spazio ci sia davvero
/// (`space.json`). (a) Una `.vecchio` accanto a uno spazio valido si toglie e lo spazio resta
/// intatto. (b) I nomi simili ma non suoi, e un file con un nome valido, non si toccano (e un
/// file non prende il posto di uno spazio mancante). (c) Se `spaces/<id>` esiste senza
/// `space.json` e c'è una `.vecchio`, non si cancella e non si sposta niente.
#[test]
fn sostituzione_interrotta_tocca_solo_le_cartelle_sue() {
    let dir = tempfile::tempdir().unwrap();
    let spazi = dir.path();
    let id = cs_model::new_id();
    // (a)
    let valido = spazi.join(id.to_string());
    std::fs::create_dir_all(&valido).unwrap();
    std::fs::write(valido.join("space.json"), "{}").unwrap();
    let vecchia = spazi.join(format!(".{id}.vecchio-1.tmp"));
    std::fs::create_dir_all(vecchia.join("objects")).unwrap();
    // (b)
    let simile = spazi.join(".pippo.vecchio-x.tmp");
    std::fs::create_dir_all(&simile).unwrap();
    let altro_id = cs_model::new_id();
    let senza_prefisso = spazi.join(format!("{altro_id}.vecchio-1.tmp"));
    std::fs::create_dir_all(&senza_prefisso).unwrap();
    let file_vecchio = spazi.join(format!(".{altro_id}.vecchio-2.tmp"));
    std::fs::write(&file_vecchio, "non una cartella").unwrap();
    let file_copia = spazi.join(format!(".{altro_id}.importa-2.tmp"));
    std::fs::write(&file_copia, "non una cartella").unwrap();
    // (c)
    let id_c = cs_model::new_id();
    let senza_json = spazi.join(id_c.to_string());
    std::fs::create_dir_all(senza_json.join("objects")).unwrap();
    let vecchia_c = spazi.join(format!(".{id_c}.vecchio-1.tmp"));
    std::fs::create_dir_all(vecchia_c.join("objects")).unwrap();
    std::fs::write(vecchia_c.join("space.json"), "{}").unwrap();

    archivio::recover_swaps(spazi);

    assert!(!vecchia.exists(), "la copia vecchia accanto a uno spazio valido resta");
    assert!(valido.join("space.json").is_file(), "lo spazio valido è stato toccato");
    assert!(simile.is_dir() && senza_prefisso.is_dir(), "un nome non suo è stato toccato");
    assert!(file_vecchio.is_file() && file_copia.is_file(), "un file è stato toccato");
    assert!(!spazi.join(altro_id.to_string()).exists(), "un file ha preso il posto di uno spazio");
    assert!(senza_json.join("objects").is_dir() && !senza_json.join("space.json").exists(), "lo spazio senza space.json è stato toccato");
    assert!(vecchia_c.join("space.json").is_file(), "la .vecchio accanto a uno spazio dubbio è stata toccata");
}

/// F10: `create_synced_space` guarda se lo spazio c'è già con il blocco dello scrittore preso.
/// Il test tiene il blocco, fa partire la creazione, scrive nel frattempo lo spazio e lascia il
/// blocco: la creazione deve rifiutare («c'è già») e lo spazio scritto resta com'era. Con il
/// controllo fuori dal blocco la creazione lo sovrascriveva.
#[test]
fn spazio_sincronizzato_creato_due_volte() {
    let e = env();
    let c = Arc::clone(&e.core);
    let id = cs_model::new_id();
    let mut meta = c.store.read_space_meta(e.space).unwrap().unwrap();
    meta.id = id;
    meta.name = "Scritto prima".into();
    let w = lock(&c.writer);
    let c2 = Arc::clone(&c);
    let t = std::thread::spawn(move || c2.create_synced_space(&Actor::local(), id, "Dal server", None).map(|m| m.name));
    // Il tempo serve solo a far arrivare la creazione al blocco (per vedere il vecchio errore):
    // con il controllo sotto il blocco il risultato è lo stesso qualunque sia l'ordine.
    std::thread::sleep(std::time::Duration::from_millis(100));
    c.store.write_space_meta(&meta).unwrap();
    drop(w);
    assert!(matches!(t.join().unwrap(), Err(CoreError::Invalid(_))), "lo spazio che c'era è stato sovrascritto");
    assert_eq!(c.store.read_space_meta(id).unwrap().unwrap().name, "Scritto prima");
}

/// F10: `import_space_dir` ricontrolla il permesso sullo spazio con il blocco dello scrittore
/// preso (un permesso tolto mentre aspettava il blocco vale).
#[test]
fn importazione_della_cartella_autorizzata_sotto_il_blocco() {
    let (e, log) = env_spia();
    let (c, s, me) = (&e.core, e.space, &e.me);
    let fuori = tempfile::tempdir().unwrap();
    let src = fuori.path().join("spazio");
    archivio::copy_dir(&c.space_dir_for_archive(me, s).unwrap(), &src).unwrap();
    log.lock().unwrap().clear();
    c.import_space_dir(me, &src).unwrap();
    let l = log.lock().unwrap();
    let ultimo = l.iter().rev().find(|(p, _, _)| *p == Permission::SpaceManage).expect("SpaceManage non controllato");
    assert!(ultimo.1, "SpaceManage controllato senza il blocco dello scrittore");
}
