//! Anteprima dei modelli: un breve romanzo di prova esportato in PDF con ogni modello.
//!
//! ```sh
//! cargo run -p cs-export --features pdf --example anteprima -- <cartella-di-uscita> [cartella-modelli]
//! ```
//! Senza cartella dei modelli usa quelli predefiniti.

use cs_export::{pdf::Engine, template, to_typst, ExportDoc, Options};
use cs_model::{Block, BlockKind, Mark, Object, Segment};
use serde_json::json;

/// Builds an object with the given type, title field and body, normalized.
///
/// Creates an [`Object`] of `type_key` whose `titolo` field is `title`, sets the body, and
/// runs `normalize` so the object is in its canonical stored form before exporting.
fn obj(type_key: &str, title: &str, body: Vec<Block>) -> Object {
    let mut o = Object::with_body(type_key);
    o.fields.insert("titolo".into(), json!(title));
    o.body = Some(body);
    o.normalize();
    o
}

/// Builds a paragraph block with a plain text segment.
fn par(text: &str) -> Block {
    Block::paragraph(vec![Segment::text(text)])
}

/// Exports a sample short novel with every installed template: writes the Typst source and,
/// when the PDF engine is available, the compiled PDF.
///
/// Reads the output folder and an optional templates folder from the arguments; fonts are
/// looked up under each templates folder (or the defaults are used). A small novel is built
/// (book, chapters, scenes, with marked text, a quote and an author) and exported with every
/// template: the Typst source goes to `<out>/<key>.typ` and, when the engine compiles it, the
/// PDF to `<out>/<key>.pdf`. Template failures are printed, not fatal. Panics when the output
/// folder cannot be created or the templates cannot be listed.
fn main() {
    let mut args = std::env::args().skip(1);
    let out = std::path::PathBuf::from(args.next().expect("cartella di uscita"));
    let dir = args.next().map(std::path::PathBuf::from);
    std::fs::create_dir_all(&out).unwrap();

    let lungo = "La neve cadeva da tre giorni sulla valle, e nessuno ricordava un inverno così. \
        Le strade erano sparite sotto un unico manto bianco, i tetti si piegavano, e la sera \
        le finestre accese sembravano lanterne sospese nel nulla. Anna guardava fuori senza \
        dire niente: aspettava un rumore di passi che non arrivava.";
    let mut libro =
        obj("libro", "Neve", vec![Block::paragraph(vec![Segment::marked("A chi aspetta.", vec![Mark::Em])])]);
    libro.fields.insert("autore".into(), json!("Francesco L."));
    let objects = vec![
        (0, libro),
        (1, obj("capitolo", "Il ritorno", vec![])),
        (2, obj("scena", "Stazione", (0..4).map(|_| par(lungo)).collect())),
        (
            2,
            obj(
                "scena",
                "Casa",
                vec![
                    Block::paragraph(vec![
                        Segment::text("«Sei tornato» disse, e la parola "),
                        Segment::marked("tornato", vec![Mark::Strong]),
                        Segment::text(" le sembrò enorme."),
                    ]),
                    Block::new(BlockKind::Quote {
                        children: vec![par("Ogni ritorno è una partenza al contrario.")],
                    }),
                    par(lungo),
                ],
            ),
        ),
        (1, obj("capitolo", "La partenza", (0..6).map(|_| par(lungo)).collect())),
    ];
    let doc = ExportDoc::new(objects);
    let fonts: Vec<_> = dir.iter().map(|d| d.join(template::FONTS_DIR)).collect();
    let engine = Engine::new(&fonts, true);
    let templates = match &dir {
        Some(d) => template::list(d).unwrap(),
        None => {
            template::DEFAULTS.iter().map(|(k, s)| template::Template::parse(k, (*s).to_owned())).collect()
        }
    };
    for t in templates {
        let src = to_typst(&doc, &Options::default(), &t.source);
        std::fs::write(out.join(format!("{}.typ", t.key)), &src).unwrap();
        match engine.compile(&src) {
            Ok(pdf) => {
                std::fs::write(out.join(format!("{}.pdf", t.key)), pdf).unwrap();
                println!("{}: {} — ok", t.key, t.name);
            }
            Err(e) => println!("{}: {} — ERRORE {e}", t.key, t.name),
        }
    }
}
