//! Scrive una scena e un personaggio in una cartella dati e stampa il file della scena.
//!
//! ```text
//! cargo run -p cs-store --example scena -- /tmp/scrivistorie-demo
//! ```

use cs_model::{new_id, Block, Mark, Object, RelTarget, Segment};
use cs_store::Store;
use serde_json::json;

/// Writes a sample scene and character into a data folder and prints the scene file with its
/// block hashes.
///
/// Opens the store at the folder given on the command line (`scrivistorie-demo` by default),
/// creates a fresh space, writes a character ("Anna") and a scene that references her (fields,
/// a `personaggi` relation and a body with a heading, a reference and emphasized text), then
/// prints the path of the scene file, its content and every block hash. Any store or I/O
/// error is returned as a `Box<dyn Error>` and aborts the example.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::args().nth(1).unwrap_or_else(|| "scrivistorie-demo".into());
    let store = Store::open(&root)?;
    let space = new_id();
    store.create_space(space)?;

    let mut anna = Object::with_body("personaggio");
    anna.fields.insert("nome".into(), json!("Anna"));
    store.write_object(space, &mut anna)?;

    let mut scena = Object::with_body("scena");
    scena.fields.insert("titolo".into(), json!("L'arrivo al rifugio"));
    scena.rel.insert("personaggi".into(), vec![RelTarget::Id(anna.id)]);
    scena.body = Some(vec![
        Block::heading(2, vec![Segment::text("Il rifugio")]),
        Block::paragraph(vec![
            Segment::text("Quando "),
            Segment::reference(anna.id, "Anna"),
            Segment::text(" entrò, il fuoco era "),
            Segment::marked("già spento", vec![Mark::Em]),
            Segment::text("."),
        ]),
    ]);
    store.write_object(space, &mut scena)?;

    let path = store.object_path(space, scena.id);
    println!("{}\n", path.display());
    print!("{}", std::fs::read_to_string(&path)?);
    for (id, hash) in scena.block_hashes() {
        println!("blocco {id}  hash {hash}");
    }
    Ok(())
}
