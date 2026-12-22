//! The model's edits, produced by the codec, become phase-9 suggestions; once accepted they
//! change the text like a normal edit.

use cs_ai::codec::{leggi_oggetto, proposte, Intestazione, ModificaAi, Registro};
use cs_core::{Actor, AllowAll, Core, NewObject};
use cs_model::{plain_text, Block, BlockKind, Segment};

/// The body of the object as plain text, one string per block (paragraphs and headings via
/// [`plain_text`], other kinds formatted with their debug representation).
fn testo(core: &Core, space: cs_model::Uuid, id: cs_model::Uuid) -> Vec<String> {
    core.get_object(&Actor::local(), space, id)
        .unwrap()
        .object
        .body
        .unwrap()
        .iter()
        .map(|b| match &b.kind {
            BlockKind::Paragraph { content } | BlockKind::Heading { content, .. } => plain_text(content),
            other => format!("{other:?}"),
        })
        .collect()
}

/// A model proposal, once accepted, changes the text like a normal edit (each accepted
/// suggestion applies its change in order); a proposal on a block changed after the model
/// read it is refused instead of applied blindly, because a three-way merge is required.
#[test]
fn proposta_del_modello_accettata_e_superata() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path(), Box::new(AllowAll)).unwrap();
    let me = Actor::local();
    let space = core.create_space(&me, "Romanzo").unwrap().id;
    let body = vec![
        Block::paragraph(vec![Segment::text("Anna entrò nel rifugio.")]),
        Block::paragraph(vec![Segment::text("Il fuoco era spento.")]),
    ];
    let obj = core
        .create_object(
            &me,
            space,
            NewObject {
                type_key: "scena".into(),
                parent: None,
                position: None,
                fields: Default::default(),
                body: Some(body),
                has_body: true,
            },
        )
        .unwrap()
        .object;

    // Il modello legge e propone.
    let mut reg = Registro::default();
    let l = leggi_oggetto(
        &mut reg,
        &obj,
        &Intestazione { tipo: "scena".into(), titolo: "Il rifugio".into(), campi: vec![] },
    );
    assert!(l.testo.contains("[b2] Il fuoco era spento."));
    let mods: Vec<ModificaAi> = serde_json::from_value(serde_json::json!([
        { "azione": "modifica", "blocco": "b1", "testo": "Anna entrò *piano* nel rifugio." },
        { "azione": "inserisci", "dopo": "b2", "testi": ["Fuori nevicava."] }
    ]))
    .unwrap();
    let p = proposte(&reg, "o1", &mods).unwrap();
    let ids = core.suggest(&me, space, p.oggetto, p.proposte).unwrap();
    assert_eq!(ids.len(), 2);
    // Il testo non cambia finché non si accetta.
    assert_eq!(testo(&core, space, obj.id), ["Anna entrò nel rifugio.", "Il fuoco era spento."]);

    core.accept_suggestion(&me, space, ids[1], None, None, false).unwrap();
    assert_eq!(
        testo(&core, space, obj.id),
        ["Anna entrò nel rifugio.", "Il fuoco era spento.", "Fuori nevicava."]
    );
    core.accept_suggestion(&me, space, ids[0], None, None, false).unwrap();
    assert_eq!(
        testo(&core, space, obj.id),
        ["Anna entrò piano nel rifugio.", "Il fuoco era spento.", "Fuori nevicava."]
    );

    // Una proposta su un blocco cambiato dopo la lettura del modello: il server non la
    // applica alla cieca (l'app la unisce a tre vie, vedi docs/revisione.md).
    let mods: Vec<ModificaAi> = serde_json::from_value(
        serde_json::json!([{ "azione": "modifica", "blocco": "b2", "testo": "Il fuoco era acceso." }]),
    )
    .unwrap();
    let view = core.get_object(&me, space, obj.id).unwrap();
    let b2 = view.object.body.as_ref().unwrap()[1].clone();
    let changed = Block {
        id: b2.id,
        kind: BlockKind::Paragraph { content: vec![Segment::text("Il fuoco era morto.")] },
    };
    core.apply_ops(
        &me,
        space,
        obj.id,
        vec![cs_core::Op::UpdateBlock { id: b2.id, base: view.hashes[&b2.id], block: changed }],
    )
    .unwrap();
    let p = proposte(&reg, "o1", &mods).unwrap();
    let ids = core.suggest(&me, space, p.oggetto, p.proposte).unwrap();
    assert!(
        core.accept_suggestion(&me, space, ids[0], None, None, false).is_err(),
        "superata: serve l'unione"
    );
    assert_eq!(testo(&core, space, obj.id)[1], "Il fuoco era morto.");
}
