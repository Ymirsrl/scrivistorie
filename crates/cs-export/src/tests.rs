use cs_model::{Block, BlockKind, ListItem, Mark, Object, Segment};
use serde_json::json;

use crate::markdown::inline_for_tests as md;
use crate::{export, ExportDoc, Format, Options};

/// A plain-text segment.
fn t(s: &str) -> Segment {
    Segment::text(s)
}
/// A segment with the given marks.
fn m(s: &str, marks: &[Mark]) -> Segment {
    Segment::marked(s, marks.to_vec())
}
/// A paragraph block from segments.
fn p(segs: Vec<Segment>) -> Block {
    Block::paragraph(segs)
}

/// An object of the given type with title and body, normalized: the `titolo` field is set,
/// the body attached, and `normalize()` fills the generated fields the way the store would.
fn obj(type_key: &str, title: &str, body: Vec<Block>) -> Object {
    let mut o = Object::with_body(type_key);
    o.fields.insert("titolo".into(), json!(title));
    o.body = Some(body);
    o.normalize();
    o
}

/// Exports the objects to Markdown and returns it as a string; panics if the export or the
/// UTF-8 conversion fails.
fn md_doc(objects: Vec<(usize, Object)>, options: &Options) -> String {
    String::from_utf8(export(&ExportDoc::new(objects), Format::Markdown, options, "").unwrap()).unwrap()
}

/// Inline formatting becomes the expected Markdown: bold, italic and their overlaps, strike,
/// underline, sub/superscript, highlight, code (with doubled backticks when the text contains
/// one), links with spaces (in angle brackets) and marks that CommonMark would not recognize
/// become HTML tags. Special characters are escaped; references render as plain text.
#[test]
fn formattazione_inline() {
    use Mark::*;
    assert_eq!(md(&[t("a "), m("forte", &[Strong]), t(" b")]), "a **forte** b");
    // Gli spazi ai bordi escono dai delimitatori.
    assert_eq!(md(&[t("a"), m(" forte ", &[Strong]), t("b")]), "a **forte** b");
    // Grassetto e corsivo che si sovrappongono in parte.
    assert_eq!(md(&[m("uno ", &[Strong]), m("due", &[Strong, Em]), t(" tre")]), "**uno *due*** tre");
    // Il corsivo continua dopo la fine del grassetto: nessun "****" ambiguo.
    assert_eq!(md(&[m("a", &[Strong, Em]), m("b", &[Em])]), "***a***<em>b</em>");
    assert_eq!(md(&[m("via", &[Strike]), t(" e "), m("sotto", &[Underline])]), "~~via~~ e <u>sotto</u>");
    assert_eq!(
        md(&[t("H"), m("2", &[Subscript]), t("O e x"), m("2", &[Superscript])]),
        "H<sub>2</sub>O e x<sup>2</sup>"
    );
    assert_eq!(md(&[m("nota", &[Highlight])]), "<mark>nota</mark>");
    assert_eq!(md(&[m("a`b", &[Code])]), "``a`b``");
    assert_eq!(md(&[m("**", &[Code])]), "`**`");
    let link = Link { href: "https://example.org/a b".into() };
    assert_eq!(
        md(&[t("vedi "), m("qui", std::slice::from_ref(&link)), t(".")]),
        "vedi [qui](<https://example.org/a b>)."
    );
    assert_eq!(
        md(&[m("il ", std::slice::from_ref(&link)), m("sito", &[link, Strong])]),
        "[il **sito**](<https://example.org/a b>)"
    );
    // Delimitatori che CommonMark non riconoscerebbe: tag HTML.
    assert_eq!(md(&[t("parola"), m("«ciao»", &[Strong]), t(" fine")]), "parola<strong>«ciao»</strong> fine");
    assert_eq!(md(&[m("«ciao»", &[Strong]), t("parola")]), "<strong>«ciao»</strong>parola");
    assert_eq!(md(&[t("dell'"), m("anima", &[Em])]), "dell'*anima*");
    // Caratteri speciali e riferimenti.
    assert_eq!(md(&[t("2*3 = [x] <b> _a_ ~s~ \\")]), r"2\*3 = \[x\] \<b\> \_a\_ \~s\~ \\");
    assert_eq!(
        md(&[t("Quando "), Segment::reference(cs_model::new_id(), "Anna"), t(" entrò")]),
        "Quando Anna entrò"
    );
}

/// A note with lists, quotes, headings and scene breaks exports to the expected Markdown
/// (escaped list markers, `>` quote lines, nested indentation, `* * *` scene break).
#[test]
fn una_nota() {
    let body = vec![
        p(vec![t("1. non è un elenco")]),
        Block::heading(1, vec![t("Parte")]),
        p(vec![]),
        Block::new(BlockKind::Quote { children: vec![p(vec![t("riga uno")]), p(vec![t("riga due")])] }),
        Block::new(BlockKind::List {
            ordered: true,
            items: vec![
                ListItem {
                    id: cs_model::new_id(),
                    content: vec![t("primo")],
                    children: vec![Block::new(BlockKind::List {
                        ordered: false,
                        items: vec![ListItem {
                            id: cs_model::new_id(),
                            content: vec![t("sotto")],
                            children: vec![],
                        }],
                    })],
                },
                ListItem {
                    id: cs_model::new_id(),
                    content: vec![t("secondo")],
                    children: vec![p(vec![t("nota")])],
                },
            ],
        }),
        Block::new(BlockKind::SceneBreak),
        p(vec![t("- e # all'inizio")]),
    ];
    let out = md_doc(vec![(0, obj("appunto", "La nota", body))], &Options::default());
    assert_eq!(
        out,
        "# La nota\n\n1\\. non è un elenco\n\n## Parte\n\n> riga uno\n>\n> riga due\n\n\
         1. primo\n   - sotto\n2. secondo\n\n   nota\n\n* * *\n\n\\- e # all'inizio\n"
    );
}

/// A small project: a book with two chapters and their scenes, as (depth, object) pairs.
/// Used by several tests as a compact sample document.
fn romanzo() -> Vec<(usize, Object)> {
    let mut libro = obj("libro", "Neve", vec![p(vec![t("Dedica.")])]);
    libro.fields.insert("autore".into(), json!("F. L."));
    libro.fields.insert("anno di uscita".into(), json!(2027));
    vec![
        (0, libro),
        (1, obj("capitolo", "Il ritorno", vec![Block::heading(1, vec![t("Prima parte")])])),
        (2, obj("scena", "Stazione", vec![p(vec![t("Treno.")])])),
        (2, obj("scena", "Casa", vec![p(vec![t("Porta.")])])),
        (1, obj("capitolo", "La partenza", vec![])),
        (2, obj("scena", "Alba", vec![p(vec![t("Luce.")])])),
    ]
}

/// A project exports with the expected chapter/scene structure (headings, scene breaks
/// between untitled sisters, titled scenes when requested).
#[test]
fn un_progetto() {
    let out = md_doc(romanzo(), &Options::default());
    // Scene senza titolo: un cambio di scena tra sorelle, non dopo il titolo del capitolo.
    assert_eq!(
        out,
        "# Neve\n\nDedica.\n\n## Il ritorno\n\n### Prima parte\n\nTreno.\n\n* * *\n\nPorta.\n\n\
         ## La partenza\n\nLuce.\n"
    );
    // Con i titoli delle scene.
    let o = Options { untitled_types: vec![], ..Options::default() };
    assert!(md_doc(romanzo(), &o)
        .contains("## Il ritorno\n\n### Prima parte\n\n### Stazione\n\nTreno.\n\n### Casa"));
}

/// With `metadata` the export starts with a YAML header like pandoc (title, type and the
/// remaining fields).
#[test]
fn metadati_alla_pandoc() {
    let o = Options { metadata: true, ..Options::default() };
    let out = md_doc(romanzo(), &o);
    assert!(out.starts_with(
        "---\ntitle: \"Neve\"\ntype: \"libro\"\n\"anno di uscita\": 2027\nautore: \"F. L.\"\n---\n\nDedica.\n\n# Il ritorno\n\n## Prima parte\n"
    ), "{out}");
}

/// File names come from titles, sanitized and never empty (a blank title yields "senza
/// titolo").
#[test]
fn nome_del_file() {
    let doc = ExportDoc::new(vec![(0, obj("appunto", "Neve: atto 1/2?", vec![]))]);
    assert_eq!(doc.file_name(Format::Markdown), "Neve_ atto 1_2_.md");
    let doc = ExportDoc::new(vec![(0, obj("appunto", " ", vec![]))]);
    assert_eq!(doc.file_name(Format::Markdown), "senza titolo.md");
}

/// The produced Markdown, read by a CommonMark parser (with GFM strikethrough), gives the
/// expected HTML: a round-trip check that inline formatting really matches the Markdown spec.
#[test]
fn letto_da_un_parser_commonmark() {
    use Mark::*;
    let html = |segs: &[Segment]| {
        let src = md(segs);
        let parser = pulldown_cmark::Parser::new_ext(&src, pulldown_cmark::Options::ENABLE_STRIKETHROUGH);
        let mut out = String::new();
        pulldown_cmark::html::push_html(&mut out, parser);
        out.trim().trim_start_matches("<p>").trim_end_matches("</p>").to_owned()
    };
    let link = Link { href: "https://example.org".into() };
    let cases: Vec<(Vec<Segment>, &str)> = vec![
        (vec![t("a "), m("forte", &[Strong]), t(" b")], "a <strong>forte</strong> b"),
        (
            vec![m("uno ", &[Strong]), m("due", &[Strong, Em]), t(" tre")],
            "<strong>uno <em>due</em></strong> tre",
        ),
        (vec![m("a", &[Strong, Em]), m("b", &[Em])], "<em><strong>a</strong></em><em>b</em>"),
        (vec![t("par"), m("ola", &[Em]), t("ccia")], "par<em>ola</em>ccia"),
        (vec![t("dell'"), m("anima", &[Em]), t(",")], "dell'<em>anima</em>,"),
        (vec![t("parola"), m("«ciao»", &[Strong]), t("altra")], "parola<strong>«ciao»</strong>altra"),
        (
            vec![m("«ciao»", &[Em]), t(" e "), m("“sì”", &[Strong]), t("!")],
            "<em>«ciao»</em> e <strong>“sì”</strong>!",
        ),
        (vec![m("via", &[Strike]), m("ancora", &[Strike, Strong])], "<del>via<strong>ancora</strong></del>"),
        (
            vec![m("il ", std::slice::from_ref(&link)), m("sito", &[link, Strong])],
            "<a href=\"https://example.org\">il <strong>sito</strong></a>",
        ),
        (vec![t("2*3*4 e _x_ e [a](b)")], "2*3*4 e _x_ e [a](b)"),
        (vec![m("x*y", &[Code])], "<code>x*y</code>"),
    ];
    for (segs, want) in cases {
        assert_eq!(html(&segs), want, "Markdown: {}", md(&segs));
    }
}

// --- Typst -------------------------------------------------------------------------

mod typst_out {
    use super::*;
    use crate::typst::inline_for_tests as ty;

    /// Inline formatting becomes the expected Typst markup: `#strong`, `#emph` and nested
    /// combinations, `#sub`, `#link(...)[...]`, `#raw(...)` for code, and escaped special
    /// characters; a `;` after a `]` when a plain dot would break the expression.
    #[test]
    fn formattazione_inline() {
        use Mark::*;
        assert_eq!(ty(&[t("a "), m("forte", &[Strong]), t(" b")]), "a #strong[forte] b");
        assert_eq!(
            ty(&[m("uno ", &[Strong]), m("due", &[Strong, Em]), t(" tre")]),
            "#strong[uno #emph[due]] tre"
        );
        assert_eq!(ty(&[m("a", &[Strong, Em]), m("b", &[Em])]), "#strong[#emph[a]]#emph[b]");
        // Dopo `]` un punto chiuderebbe male l'espressione: serve il punto e virgola.
        assert_eq!(ty(&[m("forte", &[Strong]), t(". Poi")]), "#strong[forte];. Poi");
        assert_eq!(ty(&[t("H"), m("2", &[Subscript]), t("O")]), "H#sub[2]O");
        let link = Link { href: "https://example.org/\"x\"".into() };
        assert_eq!(
            ty(&[m("qui", std::slice::from_ref(&link))]),
            "#link(\"https://example.org/\\\"x\\\"\")[qui]"
        );
        assert_eq!(ty(&[m("a\"b", &[Code])]), "#raw(\"a\\\"b\");");
        assert_eq!(
            ty(&[t("#x *y* _z_ $w$ <a> @b [c] ~ // /* e\\")]),
            r"\#x \*y\* \_z\_ \$w\$ \<a\> \@b \[c\] \~ \/\/ \/\* e\\"
        );
    }

    /// Exporting with a template produces the expected Typst source: the header and the
    /// `#show: documento.with(...)` call (with title, type, metadata and language), then the
    /// content with headings and scene breaks.
    #[test]
    fn documento_con_modello() {
        let out = crate::to_typst(&ExportDoc::new(romanzo()), &Options::default(), "// modello");
        assert!(out.starts_with("// modello\n\n// --- Contenuto esportato da Scrivistorie ---\n\n#show: documento.with(\n  titolo: \"Neve\",\n  tipo: \"libro\",\n  metadati: (\"lingua\": \"it\", \"anno di uscita\": 2027, \"autore\": \"F. L.\", \"autori\": (\"F. L.\",),),\n)\n#set text(lang: \"it\")\n"), "{out}");
        assert!(out.ends_with("\nDedica.\n\n= Il ritorno\n\n== Prima parte\n\nTreno.\n\n#cambio-scena()\n\nPorta.\n\n= La partenza\n\nLuce.\n"), "{out}");
    }

    #[cfg(feature = "pdf")]
    mod compilati {
        use super::*;
        use crate::pdf::Engine;
        use std::sync::OnceLock;

        /// The shared (and lazily built, once) PDF engine for tests, since compiling is
        /// expensive: every test that needs it reuses the same instance.
        fn engine() -> &'static Engine {
            static E: OnceLock<Engine> = OnceLock::new();
            E.get_or_init(|| Engine::new(&[], false))
        }

        /// A minimal template, for checking the text without a title page and headers: a
        /// wide page, no numbering, no hyphenation.
        const NUDO: &str = "#let cambio-scena() = [===]\n#let documento(titolo: \"\", tipo: \"\", metadati: (:), body) = { set page(width: 30cm, height: auto, margin: 1cm, numbering: none); set text(hyphenate: false); body }";

        /// Typesets a single paragraph with the bare template and returns the laid-out text
        /// of all its pages; panics (with the source) if layout fails.
        fn testo(segs: Vec<Segment>) -> String {
            let doc = ExportDoc::new(vec![(0, obj("appunto", "T", vec![p(segs)]))]);
            let src = crate::to_typst(&doc, &Options::default(), NUDO);
            engine().layout_text(&src).unwrap_or_else(|e| panic!("{e}\n{src}")).concat()
        }

        /// Special characters (markup-looking input) stay as text in the compiled PDF: only
        /// an unprotected `~` becomes a non-breaking space.
        #[test]
        fn i_caratteri_speciali_restano_testo() {
            let s = "#x *y* _z_ $w$ <a> @b [c] e/o // /* commento */ \\ fine 1. = - +";
            // `~` diventa uno spazio non separabile se non è protetto; qui deve restare `~`.
            assert_eq!(testo(vec![t(s), t(" ~")]).replace(['\u{a0}'], " "), format!("{s} ~"));
            assert_eq!(testo(vec![t("1. non è un elenco")]), "1. non è un elenco");
            assert_eq!(testo(vec![t("= non è un titolo")]), "= non è un titolo");
            assert_eq!(testo(vec![m("forte", &[Mark::Strong]), t(".poi (x) [y]")]), "forte.poi (x) [y]");
            assert_eq!(testo(vec![m("a.b", &[Mark::Code]), t("(c)")]), "a.b(c)");
        }

        /// Every built-in template compiles the sample document to PDF: the output starts
        /// with `%PDF`, and the laid-out text contains the title and the sample line.
        #[test]
        fn tutti_i_modelli_predefiniti_compilano() {
            let mut objects = romanzo();
            objects[1].1.body.as_mut().unwrap().push(Block::new(BlockKind::Quote {
                children: vec![p(vec![
                    m("Citazione", &[Mark::Em]),
                    t(" con "),
                    m("link", &[Mark::Link { href: "https://example.org".into() }]),
                ])],
            }));
            let doc = ExportDoc::new(objects);
            for (key, source) in crate::template::DEFAULTS {
                let src = crate::to_typst(&doc, &Options::default(), source);
                let pdf = engine().compile(&src).unwrap_or_else(|e| panic!("modello {key}: {e}"));
                assert!(pdf.starts_with(b"%PDF"), "modello {key}");
                let pages = engine().layout_text(&src).unwrap();
                assert!(
                    pages.iter().any(|p| p.to_lowercase().contains("neve")),
                    "modello {key}: manca il titolo"
                );
                assert!(pages.iter().any(|p| p.contains("Treno.")), "modello {key}: manca il testo");
            }
        }

        /// The table of contents appears with every built-in template, with a heading styled
        /// like the chapters, all the entries, and page numbers.
        #[test]
        fn indice_con_ogni_modello() {
            let doc = super::romanzo_con_scene();
            let opts = Options { toc: true, untitled_types: vec![], ..Options::default() };
            for (key, source) in crate::template::DEFAULTS {
                let src = crate::to_typst(&doc, &opts, source);
                let pages = engine().layout_text(&src).unwrap_or_else(|e| panic!("modello {key}: {e}"));
                // Il titolo dell'indice ha lo stile dei capitoli (nel manoscritto, in maiuscolo).
                let toc = pages
                    .iter()
                    .map(|p| p.to_lowercase())
                    .find(|p| p.contains("indice"))
                    .unwrap_or_else(|| panic!("modello {key}: manca l'indice"));
                // Le voci, con i numeri di pagina.
                for voce in ["il ritorno", "stazione", "casa", "la partenza"] {
                    assert!(toc.contains(voce), "modello {key}: manca {voce} in {toc}");
                }
                assert!(toc.chars().any(|c| c.is_ascii_digit()), "modello {key}: senza numeri di pagina");
            }
        }

        /// A template error reports the line of the Typst source where it happened.
        #[test]
        fn errori_del_modello_con_la_riga() {
            let src = crate::to_typst(
                &ExportDoc::new(romanzo()),
                &Options::default(),
                "#let documento(body) = body",
            );
            let err = engine().compile(&src).unwrap_err();
            assert!(err.messages.iter().any(|m| m.starts_with("riga ")), "{err}");
        }
    }
}

// --- DOCX ------------------------------------------------------------------------------

/// Reads a zip archive written by `crate::zip` — a sequence of local file headers — back
/// into a name → content map. Supports stored and deflated (method 8) entries, verifies the
/// CRC of each, and panics on malformed input. The inverse of the zip writer, for the tests.
pub(crate) fn unzip(data: &[u8]) -> std::collections::BTreeMap<String, Vec<u8>> {
    use std::io::Read as _;
    let mut out = std::collections::BTreeMap::new();
    let mut i = 0;
    let u16_at = |i: usize| u16::from_le_bytes([data[i], data[i + 1]]) as usize;
    let u32_at = |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as usize;
    while data[i..].starts_with(&[0x50, 0x4b, 0x03, 0x04]) {
        let method = u16_at(i + 8);
        let crc = u32_at(i + 14) as u32;
        let size = u32_at(i + 18);
        let name_len = u16_at(i + 26);
        let extra = u16_at(i + 28);
        let name = String::from_utf8(data[i + 30..i + 30 + name_len].to_vec()).unwrap();
        let start = i + 30 + name_len + extra;
        let raw = &data[start..start + size];
        let content = if method == 8 {
            let mut v = Vec::new();
            flate2::read::DeflateDecoder::new(raw).read_to_end(&mut v).unwrap();
            v
        } else {
            raw.to_vec()
        };
        assert_eq!(crc32fast::hash(&content), crc, "crc di {name}");
        out.insert(name, content);
        i = start + size;
    }
    out
}

/// A small novel with everything the format can express: every mark, lists with a nested
/// list, quotes, headings, links, references, tab and newline, metadata fields and an
/// untitled-then-titled pair of scenes. Used by the wide format tests.
pub(crate) fn romanzo_completo() -> ExportDoc {
    use Mark::*;
    let mut libro = obj("libro", "La valle & la neve", vec![p(vec![m("A chi aspetta.", &[Em])])]);
    libro.fields.insert("autore".into(), json!("Francesco L."));
    libro.fields.insert("parole_chiave".into(), json!(["neve", "attesa"]));
    let link = Link { href: "https://example.org/?a=1&b=2".into() };
    let elenco = Block::new(BlockKind::List {
        ordered: true,
        items: vec![
            ListItem {
                id: cs_model::new_id(),
                content: vec![t("primo")],
                children: vec![Block::new(BlockKind::List {
                    ordered: false,
                    items: vec![ListItem { id: cs_model::new_id(), content: vec![t("sotto")], children: vec![] }],
                })],
            },
            ListItem { id: cs_model::new_id(), content: vec![t("secondo")], children: vec![p(vec![t("continua")])] },
        ],
    });
    ExportDoc::new(vec![
        (0, libro),
        (1, obj("capitolo", "Il ritorno", vec![])),
        (
            2,
            obj(
                "scena",
                "Stazione",
                vec![
                    p(vec![
                        t("Anna "),
                        m("arrivò", &[Strong]),
                        t(" "),
                        m("tardi", &[Em, Underline]),
                        t(", H"),
                        m("2", &[Subscript]),
                        t("O, x"),
                        m("2", &[Superscript]),
                        t(" e "),
                        m("via", &[Strike]),
                        t(" "),
                        m("nota", &[Highlight]),
                        t(" "),
                        m("cod<e>", &[Code]),
                        t(" "),
                        m("il sito", std::slice::from_ref(&link)),
                        t(" con "),
                        Segment::reference(cs_model::new_id(), "Marco"),
                        t(".\tFine\nriga"),
                    ]),
                    Block::new(BlockKind::Quote { children: vec![p(vec![t("una citazione")])] }),
                ],
            ),
        ),
        (2, obj("scena", "Casa", vec![p(vec![t("Seconda scena.")]), elenco])),
        (1, obj("capitolo", "La partenza", vec![Block::heading(1, vec![t("Interno")]), p(vec![t("Fine.")])])),
    ])
}

/// The DOCX has the expected structure, styles and character formatting: the required
/// parts, the paragraph styles in order, every mark mapped to the right run properties,
/// the numbered list with a nested bullet list, the metadata in the core and custom
/// properties, and the same input producing always the same bytes.
#[test]
fn docx_struttura_e_stili() {
    let doc = romanzo_completo();
    let opts = Options { metadata: true, ..Options::default() };
    let bytes = export(&doc, Format::Docx, &opts, "").unwrap();
    if let Some(dir) = std::env::var_os("CS_EXPORT_DUMP") {
        std::fs::write(std::path::Path::new(&dir).join("romanzo.docx"), &bytes).unwrap();
    }
    let files = unzip(&bytes);
    let names: Vec<&str> = files.keys().map(String::as_str).collect();
    for needed in ["[Content_Types].xml", "_rels/.rels", "word/document.xml", "word/styles.xml", "word/numbering.xml"] {
        assert!(names.contains(&needed), "{needed} in {names:?}");
    }
    let xml = String::from_utf8(files["word/document.xml"].clone()).unwrap();
    // Struttura: titolo dell'opera, capitoli al livello 1, scene senza titolo separate dal cambio di scena.
    let styles: Vec<&str> = xml.split("<w:pStyle w:val=\"").skip(1).map(|s| &s[..s.find('"').unwrap()]).collect();
    assert_eq!(
        styles,
        [
            "Title", "Author", "Normal", "Heading1", "Normal", "Quote", "SceneBreak", "Normal", "ListParagraph", "ListParagraph",
            "ListParagraph", "ListParagraph", "Heading1", "Heading2", "Normal"
        ]
    );
    assert!(xml.contains("La valle &amp; la neve"));
    // Formattazione dei caratteri, nell'ordine voluto dallo schema.
    assert!(xml.contains("<w:rPr><w:b/><w:bCs/></w:rPr><w:t xml:space=\"preserve\">arrivò"));
    assert!(xml.contains("<w:rPr><w:i/><w:iCs/><w:u w:val=\"single\"/></w:rPr><w:t xml:space=\"preserve\">tardi"));
    assert!(xml.contains("<w:vertAlign w:val=\"subscript\"/>"));
    assert!(xml.contains("<w:vertAlign w:val=\"superscript\"/>"));
    assert!(xml.contains("<w:strike/>"));
    assert!(xml.contains("<w:highlight w:val=\"yellow\"/>"));
    assert!(xml.contains("<w:rStyle w:val=\"Codice\"/></w:rPr><w:t xml:space=\"preserve\">cod&lt;e&gt;"));
    assert!(xml.contains("<w:hyperlink r:id=\"rLink1\""));
    assert!(xml.contains(">Marco<"), "il riferimento diventa testo");
    assert!(xml.contains("<w:tab/>") && xml.contains("<w:br/>"));
    assert!(xml.contains(&format!(">{}<", crate::docx::SCENE_BREAK_TEXT)));
    // Elenco numerato con un elenco puntato annidato.
    assert!(xml.contains("<w:ilvl w:val=\"0\"/><w:numId w:val=\"2\"/>"));
    assert!(xml.contains("<w:ilvl w:val=\"1\"/><w:numId w:val=\"1\"/>"));
    let rels = String::from_utf8(files["word/_rels/document.xml.rels"].clone()).unwrap();
    assert!(rels.contains("Target=\"https://example.org/?a=1&amp;b=2\" TargetMode=\"External\""));
    let core = String::from_utf8(files["docProps/core.xml"].clone()).unwrap();
    assert!(core.contains("<dc:title>La valle &amp; la neve</dc:title>"));
    let custom = String::from_utf8(files["docProps/custom.xml"].clone()).unwrap();
    assert!(core.contains("<dc:creator>Francesco L.</dc:creator>"), "l'autore nelle proprietà principali");
    assert!(custom.contains("<vt:lpwstr>neve, attesa</vt:lpwstr>"));
    // Stili con i nomi interni di Word.
    let st = String::from_utf8(files["word/styles.xml"].clone()).unwrap();
    for s in ["\"heading 1\"", "\"Title\"", "\"Quote\"", "\"List Paragraph\"", "\"Cambio di scena\"", "\"Codice\""] {
        assert!(st.contains(s), "{s}");
    }

    // Senza metadati la radice è il titolo di primo livello e i capitoli scendono di uno.
    let bytes = export(&doc, Format::Docx, &Options::default(), "").unwrap();
    let xml = String::from_utf8(unzip(&bytes)["word/document.xml"].clone()).unwrap();
    assert!(!xml.contains("\"Title\""));
    let first: Vec<&str> = xml.split("<w:pStyle w:val=\"").skip(1).take(3).map(|s| &s[..s.find('"').unwrap()]).collect();
    assert_eq!(first, ["Heading1", "Normal", "Heading2"]);
    // Lo stesso documento dà sempre lo stesso file.
    assert_eq!(bytes, export(&doc, Format::Docx, &Options::default(), "").unwrap());
}

// --- HTML ed EPUB -------------------------------------------------------------------------

/// The HTML has the expected structure and metadata handling: doctype and `lang`, the
/// title, the header with author, per-object headings (with ids), inline marks merged
/// across segments, quotes, lists, scene breaks, and the index omitted without the option.
#[test]
fn html_struttura() {
    let doc = romanzo_completo();
    let html = String::from_utf8(export(&doc, Format::Html, &Options { metadata: true, ..Options::default() }, "").unwrap()).unwrap();
    if let Some(dir) = std::env::var_os("CS_EXPORT_DUMP") {
        std::fs::write(std::path::Path::new(&dir).join("romanzo.html"), &html).unwrap();
    }
    assert!(html.starts_with("<!DOCTYPE html>\n<html lang=\"it\">"));
    assert!(html.contains("<title>La valle &amp; la neve</title>"));
    assert!(html.contains("<header class=\"opera\">\n<h1>La valle &amp; la neve</h1>"));
    assert!(html.contains("<h1>La valle &amp; la neve</h1>\n<p class=\"autore\">Francesco L.</p>"), "{html}");
    assert!(!html.contains("<dt>autore</dt>"), "l'autore ha il suo posto, non sta tra i metadati");
    assert!(html.contains("<dt>parole chiave</dt><dd>neve, attesa</dd>"));
    let ritorno = format!("<h1 id=\"s-{}\">Il ritorno</h1>", doc.sections[1].id);
    assert!(html.contains(&ritorno) && html.contains("<h2>Interno</h2>"), "{html}");
    assert!(!html.contains("nav class=\"indice\""), "senza l'opzione niente indice");
    assert!(html.contains("Anna <strong>arrivò</strong> <em><u>tardi</u></em>, H<sub>2</sub>O, x<sup>2</sup> e <s>via</s> <mark>nota</mark> <code>cod&lt;e&gt;</code> <a href=\"https://example.org/?a=1&amp;b=2\">il sito</a> con Marco.\tFine<br/>riga"));
    assert!(html.contains("<blockquote>\n<p>una citazione</p>\n</blockquote>"));
    assert!(html.contains("<p class=\"cambio-scena\">* * *</p>"));
    assert!(html.contains("<ol>\n<li>primo\n<ul>\n<li>sotto</li>\n</ul>\n</li>\n<li>secondo\n<p>continua</p>\n</li>\n</ol>"));
    // Un mark che continua sopra due segmenti resta un tag solo.
    use Mark::*;
    let one = ExportDoc::new(vec![(0, obj("nota", "N", vec![p(vec![m("a", &[Strong]), m("b", &[Strong, Em]), m("c", &[Strong])])]))]);
    let h = String::from_utf8(export(&one, Format::Html, &Options::default(), "").unwrap()).unwrap();
    assert!(h.contains("<p><strong>a<em>b</em>c</strong></p>"), "{h}");
}

/// The EPUB has the chapters, index and metadata in the expected places: `mimetype` first
/// and uncompressed, one file per chapter, the manifest with `dc:` metadata and a valid
/// modification date.
#[test]
fn epub_capitoli_indice_metadati() {
    let doc = romanzo_completo();
    let bytes = crate::epub::to_epub_at(&doc, &Options::default(), "2026-11-05T10:00:00Z");
    if let Some(dir) = std::env::var_os("CS_EXPORT_DUMP") {
        std::fs::write(std::path::Path::new(&dir).join("romanzo.epub"), &bytes).unwrap();
    }
    // `mimetype` per primo e non compresso, come vuole EPUB.
    assert_eq!(&bytes[30..38], b"mimetype");
    assert_eq!(u16::from_le_bytes([bytes[8], bytes[9]]), 0);
    let files = unzip(&bytes);
    let names: Vec<&str> = files.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "META-INF/container.xml",
            "OEBPS/capitolo-001.xhtml",
            "OEBPS/capitolo-002.xhtml",
            "OEBPS/content.opf",
            "OEBPS/frontespizio.xhtml",
            "OEBPS/nav.xhtml",
            "OEBPS/stile.css",
            "mimetype"
        ]
    );
    let s = |n: &str| String::from_utf8(files[n].clone()).unwrap();
    let opf = s("OEBPS/content.opf");
    assert!(opf.contains("<dc:title>La valle &amp; la neve</dc:title>"));
    assert!(opf.contains("<dc:creator>Francesco L.</dc:creator>"));
    assert!(opf.contains(&format!("urn:uuid:{}", doc.sections[0].id)));
    assert!(opf.contains("<meta property=\"dcterms:modified\">2026-11-05T10:00:00Z</meta>"));
    let nav = s("OEBPS/nav.xhtml");
    assert!(nav.contains("<a href=\"capitolo-001.xhtml\">Il ritorno</a>") && nav.contains("<a href=\"capitolo-002.xhtml\">La partenza</a>"));
    let front = s("OEBPS/frontespizio.xhtml");
    assert!(front.contains("<h1>La valle &amp; la neve</h1>") && front.contains("A chi aspetta."));
    let c1 = s("OEBPS/capitolo-001.xhtml");
    assert!(c1.contains("Il ritorno</h1>") && c1.contains("Seconda scena.") && !c1.contains("La partenza"));
    // Data attuale ben formata.
    let now = crate::epub::utc_now_for_tests();
    assert_eq!(now.len(), 20);
    assert!(now.starts_with("20") && now.ends_with('Z') && now.as_bytes()[10] == b'T');
}

// --- indice e parti ------------------------------------------------------------------------

use crate::{to_docx, to_html, to_markdown, to_typst, zip_files};

/// A novel with two chapters and titled scenes: the index has four entries on two levels
/// (two chapters, each with two named scenes it can list).
fn romanzo_con_scene() -> ExportDoc {
    ExportDoc::new(vec![
        (0, obj("libro", "Neve", vec![p(vec![t("Dedica.")])])),
        (1, obj("capitolo", "Il ritorno", vec![])),
        (2, obj("scena", "Stazione", vec![p(vec![t("Treno.")])])),
        (2, obj("scena", "Casa", vec![p(vec![t("Porta.")])])),
        (1, obj("capitolo", "La partenza", vec![p(vec![t("Fine.")])])),
    ])
}

/// Options with the table of contents enabled and titled scenes, for the index tests.
fn con_indice() -> Options {
    Options { toc: true, untitled_types: vec![], ..Options::default() }
}

/// The table of contents appears in Markdown (slug links), HTML (the `<nav>` with nested
/// entries, after the root text and before the first chapter) and Typst (`#outline`); a
/// single object or a single-title document gets no index.
#[test]
fn indice_markdown_html_typst() {
    let doc = romanzo_con_scene();
    let md = to_markdown(&doc, &con_indice());
    assert!(
        md.starts_with(
            "# Neve\n\nDedica.\n\n**Indice**\n\n- [Il ritorno](#il-ritorno)\n  - [Stazione](#stazione)\n  - [Casa](#casa)\n- [La partenza](#la-partenza)\n\n## Il ritorno"
        ),
        "{md}"
    );
    assert_eq!(crate::markdown::slug("L'attesa: città, 2ª parte!"), "lattesa-città-2ª-parte");

    let html = to_html(&doc, &con_indice());
    let id = |i: usize| format!("#s-{}", doc.sections[i].id);
    let nav = format!(
        "<nav class=\"indice\" aria-label=\"Indice\">\n<h2>Indice</h2>\n<ol>\n<li><a href=\"{}\">Il ritorno</a>\n<ol>\n<li><a href=\"{}\">Stazione</a></li>\n<li><a href=\"{}\">Casa</a></li>\n</ol>\n</li>\n<li><a href=\"{}\">La partenza</a></li>\n</ol>\n</nav>",
        id(1), id(2), id(3), id(4)
    );
    assert!(html.contains(&nav), "{html}");
    // L'indice sta dopo il testo della radice, prima del primo capitolo.
    assert!(html.find("Dedica.").unwrap() < html.find("<nav").unwrap());
    assert!(html.find("<nav").unwrap() < html.find("Il ritorno</h2>").unwrap());

    let typ = to_typst(&doc, &con_indice(), "");
    assert!(typ.contains("#outline(title: [Indice], depth: 2)"), "{typ}");
    assert!(typ.find("Dedica.").unwrap() < typ.find("#outline").unwrap());

    // Un oggetto solo, o un solo titolo: niente indice.
    let solo = ExportDoc::new(vec![(0, obj("nota", "N", vec![p(vec![t("x")])]))]);
    assert!(!to_markdown(&solo, &con_indice()).contains("Indice"));
    let uno = ExportDoc::new(vec![(0, obj("libro", "L", vec![])), (1, obj("capitolo", "C", vec![]))]);
    assert!(!to_html(&uno, &con_indice()).contains("<nav"));
    assert!(!to_typst(&uno, &con_indice(), "").contains("#outline"));
}

/// The table of contents appears in DOCX (a real Word `TOC` field with bookmarks and
/// hyperlinks) and EPUB (a `nav`, visible with the option, hidden for the reader without it).
#[test]
fn indice_docx_ed_epub() {
    let doc = romanzo_con_scene();
    let bytes = to_docx(&doc, &con_indice());
    if let Some(dir) = std::env::var_os("CS_EXPORT_DUMP") {
        std::fs::write(std::path::Path::new(&dir).join("indice.docx"), &bytes).unwrap();
    }
    let xml = String::from_utf8(unzip(&bytes)["word/document.xml"].clone()).unwrap();
    let styles: Vec<&str> = xml.split("<w:pStyle w:val=\"").skip(1).map(|s| &s[..s.find('"').unwrap()]).collect();
    assert_eq!(
        styles,
        ["Heading1", "Normal", "TOCHeading", "TOC1", "TOC2", "TOC2", "TOC1", "Heading2", "Heading3", "Normal", "Heading3", "Normal", "Heading2", "Normal"]
    );
    assert!(xml.contains("<w:instrText xml:space=\"preserve\"> TOC \\o \"2-3\" \\h \\z \\u </w:instrText>"), "{xml}");
    assert!(xml.contains("<w:hyperlink w:anchor=\"_Toc2\""));
    assert!(xml.contains("<w:bookmarkStart w:id=\"2\" w:name=\"_Toc2\"/>"));
    assert_eq!(xml.matches("w:fldCharType=\"begin\"").count(), 1);
    assert_eq!(xml.matches("w:fldCharType=\"end\"").count(), 1);

    let bytes = crate::epub::to_epub_at(&doc, &con_indice(), "2026-11-07T10:00:00Z");
    if let Some(dir) = std::env::var_os("CS_EXPORT_DUMP") {
        std::fs::write(std::path::Path::new(&dir).join("indice.epub"), &bytes).unwrap();
    }
    let files = unzip(&bytes);
    let nav = String::from_utf8(files["OEBPS/nav.xhtml"].clone()).unwrap();
    // Capitoli e scene, annidati; le scene puntano al loro titolo dentro il file del capitolo.
    assert!(nav.contains("<li><a href=\"capitolo-001.xhtml\">Il ritorno</a>\n<ol>\n<li><a href=\"capitolo-001.xhtml#s-"), "{nav}");
    assert!(!nav.contains("<nav epub:type=\"toc\" id=\"toc\" hidden"), "con l'opzione l'indice è visibile");
    let opf = String::from_utf8(files["OEBPS/content.opf"].clone()).unwrap();
    assert!(opf.contains("<itemref idref=\"c0\"/>\n<itemref idref=\"nav\"/>\n<itemref idref=\"c1\"/>"), "{opf}");
    // Senza l'opzione l'indice resta solo per il lettore.
    let files = unzip(&crate::epub::to_epub_at(&doc, &Options::default(), "2026-11-07T10:00:00Z"));
    let opf = String::from_utf8(files["OEBPS/content.opf"].clone()).unwrap();
    assert!(!opf.contains("idref=\"nav\""));
    assert!(String::from_utf8(files["OEBPS/nav.xhtml"].clone()).unwrap().contains("id=\"toc\" hidden=\"hidden\""));
}

/// Splitting into parts (the root first when it has text, then one part per chapter) and
/// zipping files with unique names (case-insensitive, numbered duplicates).
#[test]
fn parti_e_zip() {
    let doc = romanzo_con_scene();
    let parts = doc.split();
    let titles: Vec<(&str, Vec<usize>)> =
        parts.iter().map(|d| (d.title(), d.sections.iter().map(|s| s.depth).collect())).collect();
    // La radice ha del testo (la dedica): è la prima parte; poi un capitolo per parte.
    assert_eq!(titles, vec![("Neve", vec![0]), ("Il ritorno", vec![0, 1, 1]), ("La partenza", vec![0])]);
    // Senza testo nella radice, niente parte per lei; senza figli, il documento intero.
    let senza = ExportDoc::new(vec![(0, obj("raccolta", "Condizionati", vec![])), (1, obj("racconto", "La cascata", vec![])), (1, obj("racconto", "Il barista", vec![]))]);
    assert_eq!(senza.split().iter().map(|d| d.title().to_owned()).collect::<Vec<_>>(), ["La cascata", "Il barista"]);
    let solo = ExportDoc::new(vec![(0, obj("nota", "N", vec![p(vec![t("x")])]))]);
    assert_eq!(solo.split(), vec![solo.clone()]);

    let z = zip_files(&[("a.md".into(), b"uno".to_vec()), ("A.md".into(), b"due".to_vec()), ("b".into(), b"tre".to_vec()), ("b".into(), vec![])]);
    let files = unzip(&z);
    assert_eq!(files.keys().map(String::as_str).collect::<Vec<_>>(), ["A (2).md", "a.md", "b", "b (2)"]);
    assert_eq!(files["A (2).md"], b"due");
}

/// Excluded types are removed from the document (with their children), keeping the root even
/// when it is of an excluded type; no exclusions change nothing.
#[test]
fn contenuti_esclusi_per_tipo() {
    let objects = vec![
        (0, obj("raccolta", "Condizionati", vec![])),
        (1, obj("racconto", "La cascata", vec![])),
        (2, obj("appunto", "Idee", vec![])),
        (3, obj("scena", "Sotto l'appunto", vec![])),
        (2, obj("scena", "Acqua", vec![])),
        (1, obj("appunto", "Da rivedere", vec![])),
        (1, obj("racconto", "Il barista", vec![])),
    ];
    let titles = |v: &[(usize, Object)]| v.iter().map(|(d, o)| format!("{d}:{}", o.title())).collect::<Vec<_>>();
    let kept = crate::exclude_types(objects.clone(), &["appunto".into()]);
    assert_eq!(titles(&kept), ["0:Condizionati", "1:La cascata", "2:Acqua", "1:Il barista"]);
    // La radice resta anche se è di un tipo escluso; senza esclusioni non cambia nulla.
    let kept = crate::exclude_types(objects.clone(), &["raccolta".into()]);
    assert_eq!(kept.len(), objects.len());
    assert_eq!(titles(&crate::exclude_types(objects.clone(), &[])), titles(&objects));
}

/// The file index document renders in Markdown and HTML, localized ("Indice dei file",
/// "Contents of the files").
#[test]
fn documento_indice_dei_file() {
    let idx = crate::index_doc("Condizionati", &[("La cascata".into(), "1 - La cascata.md".into()), ("Il barista".into(), "2 - Il barista.md".into())], "it");
    let md = to_markdown(&idx, &Options::default());
    assert_eq!(md, "# Condizionati\n\nIndice dei file:\n\n- [La cascata](1%20-%20La%20cascata.md)\n- [Il barista](2%20-%20Il%20barista.md)\n");
    let html = to_html(&idx, &Options::default());
    assert!(html.contains("<li><a href=\"1%20-%20La%20cascata.md\">La cascata</a></li>"));
    let en = crate::index_doc("Conditioned", &[("The falls".into(), "1 - The falls.md".into())], "en-GB");
    assert!(to_markdown(&en, &Options::default()).contains("Contents of the files:"));
}

// --- Lingua -------------------------------------------------------------------------------

/// Sets the `lingua` field of an object.
fn con_lingua(mut o: Object, lang: &str) -> Object {
    o.fields.insert("lingua".into(), serde_json::Value::from(lang));
    o
}

/// The document and section languages are computed and exported correctly (a root language,
/// sections inheriting from their ancestors, explicit wins over inherited) across HTML,
/// Typst, LaTeX and the split parts.
#[test]
fn lingua_del_documento_e_delle_sezioni() {
    // Senza lingua: l'italiano, o quella ereditata dagli antenati.
    let doc = romanzo_con_scene();
    assert_eq!(doc.lang, "it");
    assert_eq!(doc.clone().with_lang("de").lang, "de");
    let html = to_html(&doc, &con_indice());
    assert!(html.contains("<html lang=\"it\">"), "{html}");
    assert!(html.contains("<h2>Indice</h2>"));

    // Un libro in inglese con un capitolo in francese: la scena del capitolo è in francese.
    let doc = ExportDoc::new(vec![
        (0, con_lingua(obj("libro", "Snow", vec![p(vec![t("For A.")])]), "en-GB")),
        (1, con_lingua(obj("capitolo", "Le retour", vec![]), "fr")),
        (2, obj("scena", "Gare", vec![p(vec![t("Train.")])])),
        (1, obj("capitolo", "", vec![p(vec![t("End.")])])),
    ]);
    assert_eq!(doc.lang, "en-GB");
    assert_eq!(doc.clone().with_lang("de").lang, "en-GB", "la sua vince su quella ereditata");
    assert_eq!(doc.section_langs(), ["en-GB", "fr", "fr", "en-GB"]);

    let html = to_html(&doc, &con_indice());
    assert!(html.contains("<html lang=\"en-GB\">"), "{html}");
    assert!(html.contains("<h2>Contents</h2>"), "{html}");
    assert!(html.contains("<div lang=\"fr\">"), "{html}");

    let typ = to_typst(&doc, &con_indice(), "// modello");
    assert!(typ.contains("#set text(lang: \"en\", region: \"gb\")"), "{typ}");
    assert!(typ.contains("#set text(lang: \"fr\")"), "{typ}");
    assert!(typ.contains("#outline(title: [Contents]"), "{typ}");

    let tex = crate::to_latex(&doc, &con_indice());
    assert!(tex.contains("\\usepackage[british]{babel}"), "{tex}");

    // Le parti di un documento diviso: ognuna nella sua lingua.
    let parts = doc.split();
    let langs: Vec<&str> = parts.iter().map(|p| p.lang.as_str()).collect();
    assert_eq!(langs, ["en-GB", "fr", "en-GB"]);
}


// --- LaTeX --------------------------------------------------------------------------------

/// The LaTeX has the expected structure and escaped special characters: the document class,
/// the `\title` with a subtitle, `\tableofcontents`, `\chapter`/`\section` (starred, with
/// the `\addcontentsline`), inlines mapped to LaTeX commands, and `\escape` handling.
#[test]
fn latex_struttura_e_caratteri_speciali() {
    let doc = romanzo_completo();
    let opts = Options { toc: true, untitled_types: vec![], ..Options::default() };
    let tex = crate::to_latex(&doc, &opts);
    if let Some(dir) = std::env::var_os("CS_EXPORT_DUMP") {
        std::fs::write(std::path::Path::new(&dir).join("romanzo.tex"), &tex).unwrap();
    }
    assert!(tex.contains("\\documentclass[11pt,a4paper,openany]{book}"));
    assert!(tex.contains("\\title{La valle \\& la neve}") && tex.contains("\\author{Francesco L.}"));
    assert!(tex.contains("\\maketitle\n\n\\emph{A chi aspetta.}"), "la dedica subito dopo il titolo");
    assert!(tex.contains("\\tableofcontents"));
    assert!(tex.contains("\\chapter*{Il ritorno}\n\\addcontentsline{toc}{chapter}{Il ritorno}"));
    assert!(tex.contains("\\section*{Stazione}"));
    assert!(tex.contains("Anna \\textbf{arrivò} \\emph{\\sottolineato{tardi}}, H\\textsubscript{2}O, x\\textsuperscript{2} e \\barrato{via} \\evidenziato{nota} \\texttt{cod<e>} \\href{https://example.org/?a=1&b=2}{il sito} con Marco.\\quad{}Fine\\newline{}\nriga"), "{tex}");
    assert!(tex.contains("\\begin{quote}\nuna citazione\n\\end{quote}"));
    assert!(tex.contains("\\begin{enumerate}\n  \\item primo\n\n\\begin{itemize}\n  \\item sotto\n\\end{itemize}\n  \\item secondo\n\ncontinua\n\\end{enumerate}"), "{tex}");
    assert_eq!(crate::latex::escape("50% & #1 $x_y^2 {a} ~ \\ --"), "50\\% \\& \\#1 \\$x\\_y\\textasciicircum{}2 \\{a\\} \\textasciitilde{} \\textbackslash{} -{}-");
    // Un oggetto solo: articolo, senza indice.
    let solo = ExportDoc::new(vec![(0, obj("nota", "Nota", vec![p(vec![t("Testo.")])]))]);
    let tex = crate::to_latex(&solo, &opts);
    assert!(tex.contains("{article}") && !tex.contains("tableofcontents"));
}

/// The source really compiles, if LaTeX is installed (otherwise the test is skipped): each
/// working engine typesets the document twice (the second pass writes the index) and the
/// resulting PDF and `.toc` are checked.
#[test]
fn latex_si_compila() {
    let doc = romanzo_completo();
    let tex = crate::to_latex(&doc, &Options { toc: true, untitled_types: vec![], ..Options::default() });
    for engine in ["pdflatex", "xelatex", "lualatex"] {
        // Il motore c'è e funziona? (Un'installazione di TeX può essere incompleta: per
        // esempio LuaLaTeX senza i caratteri OpenType non compila neanche un documento vuoto.)
        let dir = tempfile::tempdir().unwrap();
        // Con XeLaTeX e LuaLaTeX il preambolo usa fontspec: la prova lo usa anche lei.
        let fonts = if engine == "pdflatex" { "" } else { "\\usepackage{fontspec}" };
        std::fs::write(dir.path().join("m.tex"), format!("\\documentclass{{article}}{fonts}\\begin{{document}}x\\end{{document}}\n")).unwrap();
        let works = std::process::Command::new(engine)
            .args(["-interaction=nonstopmode", "-halt-on-error", "m.tex"])
            .current_dir(dir.path())
            .output()
            .is_ok_and(|o| o.status.success());
        if !works {
            eprintln!("{engine} assente o non funzionante: prova saltata");
            continue;
        }
        std::fs::write(dir.path().join("r.tex"), &tex).unwrap();
        // Due passate: la seconda scrive l'indice.
        for _ in 0..2 {
            let out = std::process::Command::new(engine)
                .args(["-interaction=nonstopmode", "-halt-on-error", "r.tex"])
                .current_dir(dir.path())
                .output()
                .unwrap();
            assert!(out.status.success(), "{engine}: {}", String::from_utf8_lossy(&out.stdout).lines().rev().take(25).collect::<Vec<_>>().join("\n"));
        }
        assert!(dir.path().join("r.pdf").exists());
        let toc = std::fs::read_to_string(dir.path().join("r.toc")).unwrap();
        assert!(toc.contains("Il ritorno") && toc.contains("La partenza"), "{engine}: indice {toc}");
    }
}

mod immagini {
    use super::*;
    use crate::ImageData;
    use cs_model::{Image, ImageSize};

    /// A valid `w`×`h` PNG, all gray: a full file with `IHDR`, one `IDAT` (zlib) and `IEND`.
    pub(crate) fn png(w: u32, h: u32) -> Vec<u8> {
        use std::io::Write as _;
        /// Writes one PNG chunk (length, type, data, CRC).
        fn chunk(out: &mut Vec<u8>, kind: &[u8], data: &[u8]) {
            out.extend((data.len() as u32).to_be_bytes());
            let mut c = crc32fast::Hasher::new();
            c.update(kind);
            c.update(data);
            out.extend(kind);
            out.extend(data);
            out.extend(c.finalize().to_be_bytes());
        }
        let mut ihdr = w.to_be_bytes().to_vec();
        ihdr.extend(h.to_be_bytes());
        ihdr.extend([8, 2, 0, 0, 0]);
        let mut raw = Vec::new();
        for _ in 0..h {
            raw.push(0);
            raw.extend(std::iter::repeat_n(128u8, w as usize * 3));
        }
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(&raw).unwrap();
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        chunk(&mut out, b"IHDR", &ihdr);
        chunk(&mut out, b"IDAT", &z.finish().unwrap());
        chunk(&mut out, b"IEND", &[]);
        out
    }

    const GIF: &[u8] = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\xff\xff\xff\x00\x00\x00!\xf9\x04\x01\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";
    const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 20"><rect width="40" height="20" fill="blue"/></svg>"#;

    /// An image block with the given attributes (source, alt, name, caption, size).
    fn img(src: &str, alt: &str, name: &str, caption: Vec<Segment>, size: ImageSize) -> Block {
        Block::new(BlockKind::Image(Image {
            src: src.into(),
            alt: alt.into(),
            caption,
            size,
            name: Some(name.into()),
            ..Image::default()
        }))
    }

    /// A short story with four images: a PNG (with a caption, reused in the second chapter),
    /// a GIF, an SVG and a missing one.
    pub(crate) fn racconto() -> ExportDoc {
        let a = "media/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.png";
        let objects = vec![
            (0, obj("libro", "Valle", vec![p(vec![t("Prima.")])])),
            (
                1,
                obj(
                    "capitolo",
                    "Uno",
                    vec![
                        img(a, "Mappa della valle", "Mappa valle.png", vec![t("La valle di "), m("Fassa", &[Mark::Em])], ImageSize::Medium),
                        p(vec![t("Testo.")]),
                        img("media/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.gif", "Punto", "punto.gif", vec![], ImageSize::Small),
                        img("media/cccccccccccccccccccccccccccccccc.svg", "Schema", "schema.svg", vec![t("Schema")], ImageSize::Full),
                        img("Pictures/perduta.jpg", "Foto perduta", "perduta.jpg", vec![], ImageSize::Medium),
                    ],
                ),
            ),
            (1, obj("capitolo", "Due", vec![img(a, "Mappa della valle", "Mappa valle.png", vec![], ImageSize::Full)])),
        ];
        ExportDoc::with_images(objects, |src| {
            let (ext, bytes, w, h) = match src.rsplit_once('.').unwrap().1 {
                "png" => ("png", png(300, 200), 300, 200),
                "gif" => ("gif", GIF.to_vec(), 1, 1),
                "svg" if src.starts_with("media/") => ("svg", SVG.as_bytes().to_vec(), 40, 20),
                _ => return None,
            };
            Some(ImageData { ext: ext.into(), bytes, width: Some(w), height: Some(h) })
        })
    }

    /// Un'immagine con larghezza o altezza dichiarata a zero non fa dividere per zero: ODT e
    /// DOCX restano ben formati, senza `inf` né `NaN` nelle misure.
    #[test]
    fn dimensioni_a_zero_non_rompono_odt_e_docx() {
        let doc = ExportDoc::with_images(
            vec![(0, obj("capitolo", "Uno", vec![img("media/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.png", "Mappa", "m.png", vec![], ImageSize::Medium)]))],
            |_| Some(ImageData { ext: "png".into(), bytes: png(300, 200), width: Some(0), height: Some(0) }),
        );
        let odt = unzip(&export(&doc, Format::Odt, &Options::default(), "").unwrap());
        let xml = String::from_utf8(odt["content.xml"].clone()).unwrap();
        super::odt::ben_formato(&xml);
        assert!(xml.contains("<draw:frame ") && !xml.contains("inf") && !xml.contains("NaN") && !xml.contains("width=\"0.0000in\""), "{xml}");
        let docx = unzip(&export(&doc, Format::Docx, &Options::default(), "").unwrap());
        let xml = String::from_utf8(docx["word/document.xml"].clone()).unwrap();
        assert!(xml.contains("<wp:extent ") && !xml.contains("cx=\"0\"") && !xml.contains("cy=\"0\"") && !xml.contains("NaN"), "{xml}");
        // Le misure sono finite: si ripiega sulle dimensioni del PNG (300x200).
        assert!(xml.contains("cy=\""), "{xml}");
    }

    /// Image files are resolved, renamed and tracked, and missing ones are reported (as a
    /// placeholder without bytes).
    #[test]
    fn risoluzione_nomi_e_mancanti() {
        let doc = racconto();
        assert!(doc.has_images());
        assert_eq!(doc.images.keys().cloned().collect::<Vec<_>>(), ["images/Mappa-valle.png", "images/punto.gif", "images/schema.svg"]);
        let mut srcs = Vec::new();
        for s in &doc.sections {
            for b in &s.body {
                if let BlockKind::Image(i) = &b.kind {
                    srcs.push((i.src.clone(), i.source.clone(), i.width));
                }
            }
        }
        assert_eq!(srcs[0], ("images/Mappa-valle.png".into(), None, Some(300)));
        assert_eq!(srcs[3], (String::new(), Some("Pictures/perduta.jpg".into()), None));
        assert_eq!(srcs[4].0, "images/Mappa-valle.png");
        // Senza lettore di immagini, tutte mancanti.
        assert!(!ExportDoc::new(vec![(0, obj("nota", "N", vec![img("media/x.png", "", "x.png", vec![], ImageSize::Small)]))]).has_images());
    }

    /// HTML, Markdown and Typst link the exported images correctly (figure/`![]`/`#figure`),
    /// report the missing ones, and list the files to copy in order.
    #[test]
    fn html_markdown_typst_collegano_le_immagini() {
        let doc = racconto();
        let html = crate::to_html(&doc, &Options::default());
        assert!(html.contains("<figure class=\"immagine\">\n<img src=\"images/Mappa-valle.png\" alt=\"Mappa della valle\" style=\"width: 67%; max-width: 192px\"/>\n<figcaption>La valle di <em>Fassa</em></figcaption>\n</figure>"), "{html}");
        assert!(html.contains("<img src=\"images/schema.svg\" alt=\"Schema\" style=\"width: 100%\"/>"), "{html}");
        assert!(html.contains("<p class=\"immagine-mancante\"><em>[Foto perduta]</em></p>"));
        let md = String::from_utf8(export(&doc, Format::Markdown, &Options::default(), "").unwrap()).unwrap();
        assert!(md.contains("![Mappa della valle](images/Mappa-valle.png)\\\nLa valle di *Fassa*"), "{md}");
        assert!(md.contains("![Punto](images/punto.gif)\n"));
        assert!(md.contains("*\\[Foto perduta\\]*"), "{md}");
        let typ = crate::to_typst(&doc, &Options::default(), "");
        assert!(typ.contains("#figure(\n  layout(size => image(\"images/Mappa-valle.png\", width: calc.min(size.width * 0.6667, 2.000in), alt: \"Mappa della valle\")),\n  numbering: none,\n  caption: [La valle di #emph[Fassa]],\n)"), "{typ}");
        assert!(typ.contains("#align(center, emph(\"[Foto perduta]\"))"));
        // Le immagini da mettere accanto, una volta sola, nell'ordine in cui compaiono.
        let files: Vec<String> = doc.linked_images(Format::Html).into_iter().map(|(n, _)| n).collect();
        assert_eq!(files, ["images/Mappa-valle.png", "images/punto.gif", "images/schema.svg"]);
        assert!(crate::links_images(Format::Markdown) && !crate::links_images(Format::Docx));
    }

    /// The EPUB embeds the images and declares them in the manifest with ids and media types.
    #[test]
    fn epub_incorpora_e_dichiara() {
        let doc = racconto();
        let files = unzip(&crate::to_epub(&doc, &Options::default()));
        assert_eq!(files["OEBPS/images/punto.gif"], GIF);
        assert!(files.contains_key("OEBPS/images/Mappa-valle.png") && files.contains_key("OEBPS/images/schema.svg"));
        let opf = String::from_utf8(files["OEBPS/content.opf"].clone()).unwrap();
        assert!(opf.contains("<item id=\"img2\" href=\"images/schema.svg\" media-type=\"image/svg+xml\"/>"), "{opf}");
    }

    /// A book with the core schema: cover, subtitle, author, and a user field with options.
    fn libro_con_schema() -> ExportDoc {
        let mut libro = obj("libro", "Valle", vec![p(vec![t("Prima.")])]);
        libro.fields.insert("copertina".into(), json!("media/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.png"));
        libro.fields.insert("sottotitolo".into(), json!("Un inverno"));
        libro.fields.insert("autore".into(), json!("Francesco L."));
        libro.fields.insert("stato".into(), json!("in_revisione"));
        libro.fields.insert("data_di_uscita".into(), json!("2026-03"));
        libro.fields.insert("nota_libera".into(), json!("a mano"));
        let user = r#"{"format": 1, "id": "01a1b7c0-0000-7000-8000-0000000c0001", "extends": "libro", "fields": [
                {"id": "01a1b7c0-0000-7000-8000-0000000c0002", "key": "stato", "label": "Stato", "kind": "select",
                  "options": [ {"id": "01a1b7c0-0000-7000-8000-0000000c0003", "key": "in_revisione", "label": "In revisione"} ]},
                {"id": "01a1b7c0-0000-7000-8000-0000000c0004", "key": "data_di_uscita", "label": "Uscita", "kind": "date"}
            ]}"#;
        let schema = cs_schema::Schema::load(&[], &[("types/01a1b7c0-0000-7000-8000-0000000c0001.json", user)]);
        assert!(schema.warnings().is_empty(), "{:?}", schema.warnings());
        ExportDoc::with_schema(vec![(0, libro), (1, obj("capitolo", "Uno", vec![p(vec![t("Testo.")])]))], &schema, |_| {
            Some(ImageData { ext: "png".into(), bytes: png(300, 200), width: Some(300), height: Some(200) })
        })
    }

    /// The title page uses the schema labels (select options, localized dates), and the cover
    /// is declared everywhere (HTML, EPUB manifest, DOCX, LaTeX).
    #[test]
    fn frontespizio_con_lo_schema() {
        let doc = libro_con_schema();
        let html = String::from_utf8(export(&doc, Format::Html, &Options { metadata: true, ..Options::default() }, "").unwrap()).unwrap();
        // Copertina prima del titolo, poi sottotitolo e autore; i metadati con le etichette e le opzioni.
        let cover = html.find("<figure class=\"immagine copertina").expect("copertina");
        assert!(cover < html.find("<h1>Valle</h1>").unwrap());
        assert!(html.contains("<h1>Valle</h1>\n<p class=\"sottotitolo\">Un inverno</p>\n<p class=\"autore\">Francesco L.</p>"), "{html}");
        assert!(html.contains("<dt>Stato</dt><dd>In revisione</dd>\n<dt>Uscita</dt><dd>marzo 2026</dd>\n<dt>nota libera</dt><dd>a mano</dd>"), "{html}");
        assert!(!html.contains("<dt>copertina") && !html.contains("<dt>sottotitolo"));
        // EPUB: la copertina segnata nel manifest; autore nei metadati.
        let epub = crate::to_epub(&doc, &Options::default());
        if let Some(dir) = std::env::var_os("CS_EXPORT_DUMP") {
            std::fs::write(std::path::Path::new(&dir).join("copertina.epub"), &epub).unwrap();
        }
        let files = unzip(&epub);
        let opf = String::from_utf8(files["OEBPS/content.opf"].clone()).unwrap();
        assert!(opf.contains("href=\"images/copertina.png\" media-type=\"image/png\" properties=\"cover-image\""), "{opf}");
        assert!(opf.contains("<meta name=\"cover\" content=\"img0\"/>") && opf.contains("<dc:creator>Francesco L.</dc:creator>"));
        // DOCX: copertina, titolo, sottotitolo, autore; proprietà con le etichette.
        let files = unzip(&crate::to_docx(&doc, &Options { metadata: true, ..Options::default() }));
        let xml = String::from_utf8(files["word/document.xml"].clone()).unwrap();
        let styles: Vec<&str> = xml.split("<w:pStyle w:val=\"").skip(1).map(|s| &s[..s.find('"').unwrap()]).take(4).collect();
        assert_eq!(styles, ["Figura", "Title", "Subtitle", "Author"]);
        assert!(xml.find("<w:drawing>").unwrap() < xml.find("w:val=\"Title\"").unwrap(), "la copertina prima del titolo");
        let core = String::from_utf8(files["docProps/core.xml"].clone()).unwrap();
        assert!(core.contains("<dc:creator>Francesco L.</dc:creator>"));
        let custom = String::from_utf8(files["docProps/custom.xml"].clone()).unwrap();
        assert!(custom.contains("name=\"Stato\"") && custom.contains("In revisione") && custom.contains("name=\"Sottotitolo\""), "{custom}");
        // LaTeX: sottotitolo nel titolo, copertina su una pagina sua prima.
        let tex = crate::to_latex(&doc, &Options::default());
        assert!(tex.contains("\\title{Valle\\\\[.5em]\\large Un inverno}") && tex.contains("\\author{Francesco L.}"), "{tex}");
        assert!(tex.find("\\begin{titlepage}").unwrap() < tex.find("\\maketitle").unwrap());
    }

    /// The DOCX embeds images and converts SVG to PNG (sizing them in EMU), embedding a
    /// repeated image only once.
    #[cfg(feature = "pdf")]
    #[test]
    fn docx_incorpora_e_converte() {
        let doc = racconto();
        let files = unzip(&crate::to_docx(&doc, &Options::default()));
        // PNG, GIF così come sono; SVG convertito in PNG. La mappa ripetuta, una volta sola.
        let media: Vec<&String> = files.keys().filter(|k| k.starts_with("word/media/")).collect();
        assert_eq!(media, ["word/media/image1.png", "word/media/image2.gif", "word/media/image3.png"]);
        assert!(files["word/media/image3.png"].starts_with(b"\x89PNG"));
        let xml = String::from_utf8(files["word/document.xml"].clone()).unwrap();
        assert_eq!(xml.matches("<w:drawing>").count(), 4);
        assert_eq!(xml.matches("r:embed=\"rImg1\"").count(), 2);
        // 300 px a 150 dpi = 2 pollici = 1828800 EMU (meno dei due terzi del testo).
        assert!(xml.contains("<wp:extent cx=\"1828800\" cy=\"1219200\"/>"), "{xml}");
        assert!(xml.contains("<w:pStyle w:val=\"Caption\"/>"));
        assert!(xml.contains("[Foto perduta]"));
        let rels = String::from_utf8(files["word/_rels/document.xml.rels"].clone()).unwrap();
        assert!(rels.contains("Id=\"rImg3\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/image3.png\""));
    }

    /// LaTeX converts GIF and SVG images to PNG (a small placeholder for the GIF) and
    /// compiles with the images next to the source.
    #[cfg(feature = "pdf")]
    #[test]
    fn latex_converte_gif_e_svg() {
        let doc = racconto();
        let tex = crate::to_latex(&doc, &Options::default());
        assert!(tex.contains("\\IfFileExists{images/punto.png}{\\includegraphics[width=0.001\\linewidth]{images/punto.png}}"), "{tex}");
        assert!(tex.contains("{\\small La valle di \\emph{Fassa}}"));
        let files: Vec<String> = doc.linked_images(Format::Latex).into_iter().map(|(n, _)| n).collect();
        assert_eq!(files, ["images/Mappa-valle.png", "images/punto.png", "images/schema.png"]);
        // Si compila con le immagini accanto (se c'è pdfLaTeX).
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("images")).unwrap();
        for (name, bytes) in doc.linked_images(Format::Latex) {
            std::fs::write(dir.path().join(name), bytes).unwrap();
        }
        std::fs::write(dir.path().join("r.tex"), &tex).unwrap();
        match std::process::Command::new("pdflatex").args(["-interaction=nonstopmode", "-halt-on-error", "r.tex"]).current_dir(dir.path()).output() {
            Ok(out) => assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout).lines().rev().take(20).collect::<Vec<_>>().join("\n")),
            Err(_) => eprintln!("pdflatex assente: compilazione saltata"),
        }
    }

    /// Large images get screen-size copies (downscaled JPEG); small ones keep the original.
    #[cfg(feature = "pdf")]
    #[test]
    fn copie_ridotte_per_lo_schermo() {
        let (bytes, ext) = crate::screen_copy(&png(3000, 2000), "png", 1600).expect("ridotta");
        let img = image::load_from_memory(&bytes).unwrap();
        assert_eq!((ext, img.width(), img.height()), ("jpg", 1600, 1067));
        // Già piccola, GIF, SVG: l'originale.
        assert!(crate::screen_copy(&png(1200, 800), "png", 1600).is_none());
        assert!(crate::screen_copy(GIF, "gif", 1).is_none());
        assert!(crate::screen_copy(b"<svg/>", "svg", 1).is_none());
    }

    /// The cover image is included in the PDF except in the manuscript template (which leaves
    /// it out).
    #[cfg(feature = "pdf")]
    #[test]
    fn pdf_con_la_copertina() {
        let doc = libro_con_schema();
        let engine = crate::pdf::Engine::new(&[], false);
        for (key, template) in crate::template::DEFAULTS {
            let src = crate::to_typst(&doc, &Options::default(), template);
            assert!(src.contains("\"copertina\": \"images/copertina.png\""), "{src}");
            let pdf = engine.compile_with(&src, &doc.images).unwrap_or_else(|e| panic!("{key}: {e}"));
            // Nel libro l'unica immagine è la copertina; il manoscritto non la mette.
            if let Some(dir) = std::env::var_os("CS_EXPORT_DUMP") {
                std::fs::write(std::path::Path::new(&dir).join(format!("copertina-{key}.pdf")), &pdf).unwrap();
            }
            let image = String::from_utf8_lossy(&pdf).contains("/Subtype/Image");
            assert_eq!(image, *key != "manoscritto-a4", "{key}");
        }
    }

    /// A book without a cover, with two chapters: the second has a cover of its own.
    fn capitolo_con_copertina() -> ExportDoc {
        let libro = obj("libro", "Valle", vec![]);
        let mut due = obj("capitolo", "Due", vec![p(vec![t("Dopo.")])]);
        due.fields.insert("copertina".into(), json!("media/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.png"));
        let schema = cs_schema::Schema::core();
        for t in ["capitolo", "racconto"] {
            let f = schema.type_def(t).and_then(|d| d.field("copertina")).expect("copertina nel nucleo");
            assert!(matches!(f.kind, cs_schema::FieldKind::Image), "{t}");
        }
        ExportDoc::with_schema(vec![(0, libro), (1, obj("capitolo", "Uno", vec![p(vec![t("Prima.")])])), (1, due)], &schema, |_| {
            Some(ImageData { ext: "png".into(), bytes: png(300, 400), width: Some(300), height: Some(400) })
        })
    }

    /// The cover of a chapter goes before its title in every format, and is no book cover.
    #[test]
    fn copertina_del_capitolo() {
        let doc = capitolo_con_copertina();
        assert_eq!(doc.cover, None, "non è la copertina del libro");
        let meta = Options { metadata: true, ..Options::default() };
        // HTML: la figura dopo il primo capitolo, subito prima del titolo del secondo.
        let html = String::from_utf8(export(&doc, Format::Html, &meta, "").unwrap()).unwrap();
        let cover = html.find("<figure class=\"immagine copertina").expect("copertina");
        assert!(html.find("Prima.").unwrap() < cover && cover < html.find(">Due</h1>").unwrap(), "{html}");
        assert_eq!(html.matches("<figure").count(), 1);
        // EPUB: nel file del secondo capitolo, non segnata come copertina del libro.
        let files = unzip(&crate::to_epub(&doc, &Options::default()));
        let opf = String::from_utf8(files["OEBPS/content.opf"].clone()).unwrap();
        assert!(opf.contains("href=\"images/copertina.png\"") && !opf.contains("cover-image"), "{opf}");
        let cap: Vec<String> = files.iter().filter(|(k, _)| k.ends_with(".xhtml")).map(|(_, v)| String::from_utf8(v.clone()).unwrap()).collect();
        assert!(cap.iter().any(|c| c.contains("copertina.png") && c.contains("Due") && !c.contains("Prima.")), "{cap:?}");
        // Markdown: l'immagine prima del titolo.
        let md = String::from_utf8(export(&doc, Format::Markdown, &meta, "").unwrap()).unwrap();
        assert!(md.find("copertina.png").unwrap() < md.find("# Due").unwrap(), "{md}");
        // DOCX e ODT: l'immagine prima del titolo del capitolo.
        let files = unzip(&crate::to_docx(&doc, &meta));
        let xml = String::from_utf8(files["word/document.xml"].clone()).unwrap();
        let drawing = xml.find("<w:drawing>").expect("immagine");
        assert!(xml.find("Prima.").unwrap() < drawing && drawing < xml.find(">Due<").unwrap(), "{xml}");
        let files = unzip(&crate::odt::to_odt(&doc, &meta));
        let xml = String::from_utf8(files["content.xml"].clone()).unwrap();
        let frame = xml.find("<draw:frame").expect("immagine");
        assert!(xml.find("Prima.").unwrap() < frame && frame < xml.find(">Due<").unwrap(), "{xml}");
        // LaTeX: una pagina sua prima del capitolo, senza `titlepage` (che ricomincia le pagine).
        let tex = crate::to_latex(&doc, &Options::default());
        let img = tex.find("\\includegraphics").expect("immagine");
        assert!(tex[..img].rfind("\\clearpage") > tex[..img].rfind("Prima."), "{tex}");
        assert!(img < tex.find("\\chapter*{Due}").unwrap() && !tex.contains("titlepage"), "{tex}");
        // Esportata a parte (un file per capitolo), è la copertina della sua parte.
        let parts = doc.split();
        assert_eq!(parts.last().unwrap().cover.as_deref(), Some("images/copertina.png"));
    }

    /// In the PDF the chapter cover is an image of its own before the chapter title, except in
    /// the manuscript, which leaves it out.
    #[cfg(feature = "pdf")]
    #[test]
    fn pdf_con_la_copertina_del_capitolo() {
        let doc = capitolo_con_copertina();
        let engine = crate::pdf::Engine::new(&[], false);
        for (key, template) in crate::template::DEFAULTS {
            let src = crate::to_typst(&doc, &Options::default(), template);
            let fig = src.find("#figure(kind: \"copertina\"").expect("copertina");
            assert!(src.find("Prima.").unwrap() < fig && fig < src.find("= Due").unwrap(), "{src}");
            assert!(!src.contains("\"copertina\": "), "non è la copertina del libro: {src}");
            let pdf = engine.compile_with(&src, &doc.images).unwrap_or_else(|e| panic!("{key}: {e}"));
            if let Some(dir) = std::env::var_os("CS_EXPORT_DUMP") {
                std::fs::write(std::path::Path::new(&dir).join(format!("copertina-capitolo-{key}.pdf")), &pdf).unwrap();
            }
            let image = String::from_utf8_lossy(&pdf).contains("/Subtype/Image");
            assert_eq!(image, *key != "manoscritto-a4", "{key}");
        }
    }

    /// The report lists a missing image with the section it belongs to.
    #[test]
    fn resoconto_immagini_mancanti() {
        let doc = racconto();
        let r = doc.resoconto();
        assert_eq!(r.avvisi.len(), 1, "{r:?}");
        let a = &r.avvisi[0];
        assert_eq!(a.genere, "immagine_mancante");
        assert_eq!(a.sezione, "Uno");
        assert!(a.testo.contains("Foto perduta"), "{}", a.testo);
    }

    /// Resolution is measured on the composed page: the 300-pixel PNG, which does not scale
    /// beyond 150 dpi, is below the printing threshold (and reported once even when placed
    /// twice); the SVG does not count.
    #[cfg(feature = "pdf")]
    #[test]
    fn resoconto_risoluzione_del_pdf() {
        let doc = racconto();
        let engine = crate::pdf::Engine::new(&[], false);
        let src = crate::to_typst(&doc, &Options::default(), crate::template::builtin("romanzo-a5").unwrap());
        let c = engine.compile_full(&src, &doc.images).unwrap();
        let mappa: Vec<_> = c.placed.iter().filter(|p| p.path == "images/Mappa-valle.png").collect();
        assert_eq!(mappa.len(), 2, "{:?}", c.placed);
        for p in &mappa {
            assert_eq!((p.px_width, p.px_height), (300, 200));
            assert!(p.dpi() >= 149.0 && p.dpi() < 200.0, "{}", p.dpi());
        }
        assert!(c.placed.iter().all(|p| p.path != "images/schema.svg"));
        let misure: Vec<_> = c.placed.iter().map(|p| crate::report::Misura { path: p.path.clone(), page: p.page, dpi: p.dpi() }).collect();
        let r = doc.resolution_report(&misure);
        let a = r.avvisi.iter().find(|a| a.testo.contains("La valle di Fassa")).expect("avviso per la mappa");
        assert_eq!(a.genere, "risoluzione_insufficiente");
        assert_eq!(a.sezione, "Uno");
        assert!(!a.pagine.is_empty());
        assert!(a.dpi.unwrap() < 200);
        // Una volta sola, anche se la mappa compare due volte.
        assert_eq!(r.avvisi.iter().filter(|a| a.testo.contains("La valle di Fassa")).count(), 1);
    }

    /// Every built-in template embeds the images in the PDF.
    #[cfg(feature = "pdf")]
    #[test]
    fn pdf_con_le_immagini() {
        let doc = racconto();
        let engine = crate::pdf::Engine::new(&[], false);
        for (key, template) in crate::template::DEFAULTS {
            let src = crate::to_typst(&doc, &Options::default(), template);
            let pdf = engine.compile_with(&src, &doc.images).unwrap_or_else(|e| panic!("{key}: {e}"));
            let text = String::from_utf8_lossy(&pdf);
            assert!(text.contains("/Image"), "{key}: nessuna immagine nel PDF");
        }
    }
}

mod modelli {
    use crate::template::{self, Template};

    /// Model headers are parsed, updated and added when missing.
    #[test]
    fn intestazione_del_modello() {
        let src = "// nome: Vecchio\n// descrizione: prima\n\n#let x = 1\n// nome: non questa\n";
        let out = template::with_header(src, "Nuovo  nome", "dopo\nsu due righe");
        assert!(out.starts_with("// nome: Nuovo nome\n// descrizione: dopo su due righe\n\n#let x = 1\n// nome: non questa\n"), "{out}");
        let t = Template::parse("x", out);
        assert_eq!((t.name.as_str(), t.description.as_str()), ("Nuovo nome", "dopo su due righe"));
        // Senza intestazione: si aggiunge in testa.
        let out = template::with_header("#let x = 1", "Solo nome", "");
        assert_eq!(out, "// nome: Solo nome\n#let x = 1\n");
    }

    /// New keys, saving, restoring and deleting templates behave correctly (built-in ones
    /// cannot be deleted; unsafe file and font names are rejected; the command must be
    /// validated).
    #[test]
    fn chiavi_nuove_salvare_ripristinare() {
        let dir = tempfile::tempdir().unwrap();
        template::seed(dir.path()).unwrap();
        assert_eq!(template::new_key(dir.path(), "Il mio A5 è bello!"), "il-mio-a5-e-bello");
        assert_eq!(template::new_key(dir.path(), "Romanzo A5"), "romanzo-a5-2");
        assert_eq!(template::new_key(dir.path(), "…"), "modello");
        template::save(dir.path(), "mio", "// nome: Mio\n").unwrap();
        assert_eq!(template::new_key(dir.path(), "mio"), "mio-2");
        let t = template::load(dir.path(), "mio").unwrap();
        assert!(!t.builtin && !t.modified);
        // I modelli forniti: modificati, ripristinati, non eliminabili.
        template::save(dir.path(), "tascabile", "// nome: Cambiato\n").unwrap();
        let t = template::load(dir.path(), "tascabile").unwrap();
        assert!(t.builtin && t.modified);
        assert!(template::delete(dir.path(), "tascabile").is_err());
        let t = template::restore(dir.path(), "tascabile").unwrap();
        assert!(t.builtin && !t.modified);
        template::delete(dir.path(), "mio").unwrap();
        assert!(template::load(dir.path(), "mio").is_none());
        assert!(template::save(dir.path(), "../fuori", "x").is_err());
        assert!(template::valid_font_name("Garamond Bold.otf"));
        assert!(!template::valid_font_name("../x.ttf") && !template::valid_font_name("x.exe") && !template::valid_font_name(".x.ttf"));
    }

    /// The sample document previews with all built-in templates (three SVG pages), and a
    /// broken template reports its error with the source line.
    #[cfg(feature = "pdf")]
    #[test]
    fn anteprima_del_documento_d_esempio() {
        let engine = crate::pdf::Engine::new(&[], false);
        let doc = crate::ExportDoc::new(template::sample_objects());
        for (key, source) in template::DEFAULTS {
            let src = crate::to_typst(&doc, &crate::Options { toc: true, ..crate::Options::default() }, source);
            let p = engine.preview(&src, &doc.images, 3).unwrap_or_else(|e| panic!("{key}: {e}"));
            assert!(p.total >= 3, "{key}: {} pagine", p.total);
            assert_eq!(p.pages.len(), 3);
            assert!(p.pages[0].starts_with("<svg"), "{key}");
        }
        // Un modello con un errore: il messaggio dice la riga.
        let src = crate::to_typst(&doc, &crate::Options::default(), "#let documento(titolo: \"\", tipo: \"\", metadati: (:), body) = body\n#let cambio-scena() = [x]\n#nonesiste()");
        let e = engine.preview(&src, &doc.images, 1).unwrap_err();
        assert!(e.messages[0].starts_with("riga 3:"), "{e}");
    }
}

/// Dangerous links (javascript:, data:, vbscript:, file:) never reach the exported files;
/// safe ones (http(s), mailto, fragments, relative) do.
#[test]
fn link_pericolosi_non_arrivano_nei_file_esportati() {
    for (href, ok) in [
        ("https://esempio.it/a", true),
        ("HTTP://esempio.it", true),
        ("mailto:anna@esempio.it", true),
        ("#capitolo-1", true),
        ("capitolo.html", true),
        ("../a:b", true),
        ("javascript:alert(1)", false),
        (" JavaScript:alert(1)", false),
        ("java\tscript:alert(1)", false),
        ("data:text/html,<script>x</script>", false),
        ("vbscript:x", false),
        ("file:///etc/passwd", false),
    ] {
        assert_eq!(crate::safe_href(href).is_some(), ok, "{href:?}");
    }
    let doc = || {
        ExportDoc::new(vec![(
            0,
            obj("capitolo", "Uno", vec![p(vec![m("clic", &[Mark::Link { href: "javascript:alert(1)".into() }]), t(" e "), m("sito", &[Mark::Link { href: "https://esempio.it".into() }])])]),
        )])
    };
    let html = String::from_utf8(export(&doc(), Format::Html, &Options::default(), "").unwrap()).unwrap();
    assert!(!html.contains("javascript:"), "{html}");
    assert!(html.contains("clic") && html.contains("<a href=\"https://esempio.it\">sito</a>"), "{html}");
    // Markdown e LaTeX: resta il testo, senza il link.
    let md = String::from_utf8(export(&doc(), Format::Markdown, &Options::default(), "").unwrap()).unwrap();
    assert!(!md.contains("javascript:") && md.contains("clic e [sito](https://esempio.it)"), "{md}");
    let tex = String::from_utf8(export(&doc(), Format::Latex, &Options::default(), "").unwrap()).unwrap();
    assert!(!tex.contains("javascript:") && tex.contains("clic e \\href{https://esempio.it}{sito}"), "{tex}");
    // Anche ODT (content.xml) e DOCX (document.xml e relazioni): niente `javascript:`, il link sicuro c'è.
    let odt = unzip(&export(&doc(), Format::Odt, &Options::default(), "").unwrap());
    let xml = String::from_utf8(odt["content.xml"].clone()).unwrap();
    assert!(!xml.contains("javascript:") && xml.contains("https://esempio.it"), "{xml}");
    let docx = unzip(&export(&doc(), Format::Docx, &Options::default(), "").unwrap());
    for (name, bytes) in &docx {
        if name.ends_with(".xml") || name.ends_with(".rels") {
            assert!(!String::from_utf8_lossy(bytes).contains("javascript:"), "{name}");
        }
    }
    let rels = String::from_utf8(docx["word/_rels/document.xml.rels"].clone()).unwrap();
    assert!(rels.contains("https://esempio.it"), "{rels}");
}

// --- ODT ------------------------------------------------------------------------------------

mod odt {
    use super::*;
    use crate::odt::to_odt;
    use cs_model::{Table, TableCell};

    /// A table block from rows of plain-text cells, the first row as header when `header`.
    fn tabella(header: bool, rows: &[&[&str]]) -> Block {
        Block::new(BlockKind::Table(Table {
            header,
            rows: rows
                .iter()
                .map(|r| r.iter().map(|c| TableCell { id: cs_model::new_id(), content: vec![t(c)] }).collect())
                .collect(),
        }))
    }

    /// The full novel plus a table (with a header and `&`/`<` in the cells) at the end of
    /// the last chapter: titles on three levels, every mark, nested lists, a quote, a scene
    /// break and a link.
    fn romanzo_con_tabella() -> ExportDoc {
        let mut doc = romanzo_completo();
        doc.sections.last_mut().unwrap().body.push(tabella(true, &[&["Nome", "Età"], &["Anna & Marco", "<30"]]));
        doc
    }

    /// Checks that `xml` is well-formed enough for an XML parser: one root, every tag closed
    /// in the right order, attributes quoted, no raw `<` or bare `&` in the text, only the
    /// five predefined entities and numeric references. Panics with the position on error.
    pub(crate) fn ben_formato(xml: &str) {
        let mut stack: Vec<&str> = Vec::new();
        let mut roots = 0;
        let mut i = 0;
        let b = xml.as_bytes();
        let entita = |s: &str, at: usize| {
            let end = s.find(';').unwrap_or_else(|| panic!("& senza ; a {at}"));
            let e = &s[1..end];
            assert!(
                ["amp", "lt", "gt", "quot", "apos"].contains(&e) || (e.starts_with('#') && e.len() > 1),
                "entità sconosciuta &{e}; a {at}"
            );
        };
        while i < b.len() {
            if b[i] == b'<' {
                let end = xml[i..].find('>').unwrap_or_else(|| panic!("tag non chiuso a {i}")) + i;
                let tag = &xml[i + 1..end];
                if tag.starts_with('?') {
                    assert!(tag.ends_with('?'), "istruzione a {i}");
                } else if let Some(name) = tag.strip_prefix('/') {
                    let open = stack.pop().unwrap_or_else(|| panic!("</{name}> senza apertura a {i}"));
                    assert_eq!(open, name.trim(), "chiusura sbagliata a {i}");
                } else {
                    let self_closing = tag.ends_with('/');
                    let inner = tag.trim_end_matches('/');
                    let name = inner.split(|c: char| c.is_whitespace()).next().unwrap();
                    assert!(!name.is_empty() && !name.contains(['<', '"', '&']), "nome del tag a {i}: {name:?}");
                    // Attributi: nome="valore", con le entità a posto.
                    let mut rest = inner[name.len()..].trim();
                    let mut names = Vec::new();
                    while !rest.is_empty() {
                        let eq = rest.find("=\"").unwrap_or_else(|| panic!("attributo senza virgolette a {i}: {rest}"));
                        let attr = rest[..eq].trim();
                        assert!(!names.contains(&attr), "attributo ripetuto {attr} a {i}");
                        names.push(attr);
                        let val_end = rest[eq + 2..].find('"').unwrap_or_else(|| panic!("valore non chiuso a {i}")) + eq + 2;
                        let val = &rest[eq + 2..val_end];
                        assert!(!val.contains('<'), "< in un attributo a {i}");
                        for (k, _) in val.match_indices('&') {
                            entita(&val[k..], i);
                        }
                        rest = rest[val_end + 1..].trim_start();
                    }
                    if stack.is_empty() {
                        roots += 1;
                    }
                    if !self_closing {
                        stack.push(name);
                    }
                }
                i = end + 1;
            } else {
                if b[i] == b'&' {
                    entita(&xml[i..], i);
                } else if b[i] == b'>' {
                    // ammesso, ma lo scriviamo sempre come &gt;
                    panic!("> nudo nel testo a {i}");
                } else if !b[i].is_ascii_whitespace() {
                    assert!(!stack.is_empty(), "testo fuori dalla radice a {i}");
                }
                i += 1;
            }
        }
        assert!(stack.is_empty(), "tag non chiusi: {stack:?}");
        assert_eq!(roots, 1, "una radice sola");
    }

    /// The paragraph and heading style names of `content.xml`, in order.
    fn stili(xml: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut rest = xml;
        while let Some(k) = rest.find(['<']) {
            rest = &rest[k + 1..];
            if rest.starts_with("text:p ") || rest.starts_with("text:h ") {
                let tag = &rest[..rest.find('>').unwrap()];
                if let Some(s) = tag.split("text:style-name=\"").nth(1) {
                    out.push(s[..s.find('"').unwrap()].to_owned());
                }
            }
        }
        out
    }

    /// The definition of the automatic style of the span that holds exactly `text`.
    fn stile_del_testo(xml: &str, text: &str) -> String {
        let at = xml.find(&format!(">{text}</text:span>")).unwrap_or_else(|| panic!("{text} in {xml}"));
        let open = xml[..at].rfind("<text:span text:style-name=\"").unwrap();
        let name = &xml[open + 28..];
        let name = &name[..name.find('"').unwrap()];
        let def = xml.find(&format!("<style:style style:name=\"{name}\"")).unwrap_or_else(|| panic!("stile {name}"));
        xml[def..def + xml[def..].find("</style:style>").unwrap()].to_owned()
    }

    fn testo(files: &std::collections::BTreeMap<String, Vec<u8>>, name: &str) -> String {
        String::from_utf8(files[name].clone()).unwrap()
    }

    /// The ODT is a zip with `mimetype` first and stored, the manifest listing every file
    /// (images included), and the XML parts present.
    #[test]
    fn odt_struttura_dello_zip() {
        let doc = super::immagini::racconto();
        let bytes = export(&doc, Format::Odt, &Options::default(), "").unwrap();
        assert_eq!(Format::Odt.extension(), "odt");
        assert_eq!(Format::Odt.mime(), "application/vnd.oasis.opendocument.text");
        assert_eq!(Format::from_key("odt"), Some(Format::Odt));
        assert_eq!(serde_json::to_string(&Format::Odt).unwrap(), "\"odt\"");
        // Prima voce: «mimetype», non compressa (metodo 0), senza campo extra.
        assert_eq!(&bytes[0..4], &[0x50, 0x4b, 0x03, 0x04]);
        assert_eq!(u16::from_le_bytes([bytes[8], bytes[9]]), 0, "mimetype salvato senza compressione");
        assert_eq!(u16::from_le_bytes([bytes[26], bytes[27]]), 8);
        assert_eq!(u16::from_le_bytes([bytes[28], bytes[29]]), 0);
        assert_eq!(&bytes[30..38], b"mimetype");
        assert_eq!(&bytes[38..38 + 39], b"application/vnd.oasis.opendocument.text");
        let files = unzip(&bytes);
        assert_eq!(files["mimetype"], b"application/vnd.oasis.opendocument.text");
        for needed in ["META-INF/manifest.xml", "content.xml", "styles.xml", "meta.xml"] {
            assert!(files.contains_key(needed), "{needed} in {:?}", files.keys());
        }
        let manifest = testo(&files, "META-INF/manifest.xml");
        ben_formato(&manifest);
        assert!(manifest.contains("<manifest:file-entry manifest:full-path=\"/\" manifest:version=\"1.3\" manifest:media-type=\"application/vnd.oasis.opendocument.text\"/>"), "{manifest}");
        for name in files.keys().filter(|n| *n != "mimetype" && *n != "META-INF/manifest.xml") {
            assert!(manifest.contains(&format!("manifest:full-path=\"{name}\"")), "{name} nel manifest: {manifest}");
        }
        assert!(files.keys().any(|k| k.starts_with("Pictures/")), "le immagini");
        // Lo stesso documento dà sempre lo stesso file.
        assert_eq!(bytes, export(&doc, Format::Odt, &Options::default(), "").unwrap());
    }

    /// Text and styles: headings with their outline level, the named styles in order, every
    /// mark as an automatic text style, links, code, tabs and line breaks, nested lists,
    /// table with header; `content.xml` and `styles.xml` are well-formed.
    #[test]
    fn odt_testo_e_stili() {
        let doc = romanzo_con_tabella();
        let files = unzip(&to_odt(&doc, &Options::default()));
        let xml = testo(&files, "content.xml");
        ben_formato(&xml);
        ben_formato(&testo(&files, "styles.xml"));
        ben_formato(&testo(&files, "meta.xml"));
        assert_eq!(
            stili(&xml),
            [
                "Heading_20_1", "Standard", "Heading_20_2", "Standard", "Quotations", "Cambio_20_di_20_scena", "Standard",
                "List_20_Paragraph", "List_20_Paragraph", "List_20_Paragraph", "List_20_Paragraph", "Heading_20_2",
                "Heading_20_3", "Standard", "Table_20_Heading", "Table_20_Heading", "Table_20_Contents", "Table_20_Contents"
            ]
        );
        assert!(xml.contains("<text:h text:style-name=\"Heading_20_1\" text:outline-level=\"1\">La valle &amp; la neve</text:h>"), "{xml}");
        assert!(xml.contains("<text:h text:style-name=\"Heading_20_3\" text:outline-level=\"3\">Interno</text:h>"));
        // Segni: uno stile automatico per combinazione.
        assert!(stile_del_testo(&xml, "arrivò").contains("fo:font-weight=\"bold\""));
        let tardi = stile_del_testo(&xml, "tardi");
        assert!(tardi.contains("fo:font-style=\"italic\"") && tardi.contains("style:text-underline-style=\"solid\""), "{tardi}");
        assert!(stile_del_testo(&xml, "via").contains("style:text-line-through-style=\"solid\""));
        assert!(stile_del_testo(&xml, "nota").contains("fo:background-color=\"#ffff00\""));
        let pedice = xml.find("H<text:span").map(|k| &xml[k..]).unwrap();
        assert!(pedice.starts_with("H<text:span text:style-name=\""), "{pedice}");
        assert!(xml.contains("style:text-position=\"sub 58%\"") && xml.contains("style:text-position=\"super 58%\""));
        assert!(xml.contains("<text:span text:style-name=\"Source_20_Text\">cod&lt;e&gt;</text:span>"), "{xml}");
        assert!(xml.contains("<text:a xlink:type=\"simple\" xlink:href=\"https://example.org/?a=1&amp;b=2\" text:style-name=\"Internet_20_link\" text:visited-style-name=\"Visited_20_Internet_20_Link\">il sito</text:a>"), "{xml}");
        assert!(xml.contains(" con Marco."), "il riferimento diventa testo");
        assert!(xml.contains("<text:tab/>Fine<text:line-break/>riga"));
        assert!(xml.contains(&format!(">{}</text:p>", crate::docx::SCENE_BREAK_TEXT)));
        // Elenco numerato con un elenco puntato annidato dentro la prima voce.
        assert!(xml.contains(
            "<text:list text:style-name=\"Numbering_20_123\"><text:list-item><text:p text:style-name=\"List_20_Paragraph\">primo</text:p>\
<text:list text:style-name=\"List_20_1\"><text:list-item><text:p text:style-name=\"List_20_Paragraph\">sotto</text:p></text:list-item></text:list></text:list-item>"
        ), "{xml}");
        // Tabella con l'intestazione ripetuta e il testo escapato.
        assert!(xml.contains("<table:table-header-rows><table:table-row>"));
        assert!(xml.contains("<table:table-column table:style-name=\"Colonne2\" table:number-columns-repeated=\"2\"/>"), "{xml}");
        assert!(xml.contains(">Anna &amp; Marco</text:p>") && xml.contains(">&lt;30</text:p>"));
        // Stili con nome in styles.xml.
        let st = testo(&files, "styles.xml");
        for s in ["Heading_20_1", "Heading_20_6", "Title", "Quotations", "List_20_Paragraph", "Cambio_20_di_20_scena", "Source_20_Text", "Internet_20_link", "Table_20_Heading", "Figure", "Caption", "Contents_20_1", "List_20_1", "Numbering_20_123"] {
            assert!(st.contains(&format!("style:name=\"{s}\"")), "{s}");
        }
        assert!(st.contains("style:display-name=\"Cambio di scena\""));
        // Spazi multipli e iniziali restano.
        let doc = ExportDoc::new(vec![(0, obj("nota", "N", vec![p(vec![t("  a   b")])]))]);
        let xml = testo(&unzip(&to_odt(&doc, &Options::default())), "content.xml");
        assert!(xml.contains("<text:s/><text:s/>a <text:s/><text:s/>b</text:p>"), "{xml}");
    }

    /// The table of contents is a `text:table-of-content` already filled in (entries linked to
    /// bookmarks on the headings) after the root text; title, author, language and the other
    /// fields go in `meta.xml`; the front matter uses `Title` and `Autore`.
    #[test]
    fn odt_indice_e_metadati() {
        let doc = romanzo_con_scene();
        let bytes = to_odt(&doc, &con_indice());
        if let Some(dir) = std::env::var_os("CS_EXPORT_DUMP") {
            std::fs::write(std::path::Path::new(&dir).join("indice.odt"), &bytes).unwrap();
        }
        let xml = testo(&unzip(&bytes), "content.xml");
        ben_formato(&xml);
        assert_eq!(
            stili(&xml),
            [
                "Heading_20_1", "Standard", "Contents_20_Heading", "Contents_20_1", "Contents_20_2", "Contents_20_2", "Contents_20_1",
                "Heading_20_2", "Heading_20_3", "Standard", "Heading_20_3", "Standard", "Heading_20_2", "Standard"
            ]
        );
        assert_eq!(xml.matches("<text:table-of-content ").count(), 1);
        assert!(xml.find("Dedica.").unwrap() < xml.find("<text:table-of-content ").unwrap());
        assert!(xml.contains("<text:index-source-styles text:outline-level=\"1\"><text:index-source-style text:style-name=\"Heading_20_2\"/></text:index-source-styles>"), "{xml}");
        assert!(xml.contains("<text:index-source-styles text:outline-level=\"2\"><text:index-source-style text:style-name=\"Heading_20_3\"/></text:index-source-styles>"));
        assert!(xml.contains("<text:p text:style-name=\"Contents_20_2\"><text:a xlink:type=\"simple\" xlink:href=\"#_Toc2\">Stazione</text:a></text:p>"), "{xml}");
        assert!(xml.contains("<text:h text:style-name=\"Heading_20_3\" text:outline-level=\"3\"><text:bookmark text:name=\"_Toc2\"/>Stazione</text:h>"), "{xml}");
        // Senza l'opzione, niente indice.
        assert!(!testo(&unzip(&to_odt(&doc, &Options::default())), "content.xml").contains("table-of-content"));

        // Metadati.
        let doc = romanzo_completo();
        let files = unzip(&to_odt(&doc, &Options { metadata: true, ..Options::default() }));
        let meta = testo(&files, "meta.xml");
        ben_formato(&meta);
        assert!(meta.contains("<dc:title>La valle &amp; la neve</dc:title>"), "{meta}");
        assert!(meta.contains("<meta:initial-creator>Francesco L.</meta:initial-creator>") && meta.contains("<dc:creator>Francesco L.</dc:creator>"));
        assert!(meta.contains("<dc:language>it-IT</dc:language>"));
        assert!(meta.contains(">neve, attesa</meta:user-defined>"), "{meta}");
        let xml = testo(&files, "content.xml");
        assert_eq!(stili(&xml)[..4], ["Title", "Autore", "Standard", "Heading_20_1"]);
        assert!(testo(&files, "styles.xml").contains("fo:language=\"it\" fo:country=\"IT\""));
        // Un'altra lingua.
        let mut doc = romanzo_completo();
        doc.lang = "en".into();
        let files = unzip(&to_odt(&doc, &Options::default()));
        assert!(testo(&files, "meta.xml").contains("<dc:language>en-US</dc:language>"));
        assert!(testo(&files, "styles.xml").contains("fo:language=\"en\" fo:country=\"US\""));
    }

    /// Images go in `Pictures/` (SVG converted to PNG, a repeated image once), in a frame as
    /// large as in the DOCX, with the caption after; a missing image leaves its alt text.
    #[cfg(feature = "pdf")]
    #[test]
    fn odt_immagini() {
        let doc = super::immagini::racconto();
        let files = unzip(&to_odt(&doc, &Options::default()));
        let pics: Vec<&String> = files.keys().filter(|k| k.starts_with("Pictures/")).collect();
        assert_eq!(pics, ["Pictures/image1.png", "Pictures/image2.gif", "Pictures/image3.png"]);
        assert!(files["Pictures/image3.png"].starts_with(b"\x89PNG"));
        let xml = testo(&files, "content.xml");
        ben_formato(&xml);
        assert_eq!(xml.matches("<draw:frame ").count(), 4);
        assert_eq!(xml.matches("xlink:href=\"Pictures/image1.png\"").count(), 2);
        // 300 px a 150 dpi = 2 pollici (meno dei due terzi del testo), come nel DOCX.
        assert!(xml.contains("svg:width=\"2.0000in\" svg:height=\"1.3333in\""), "{xml}");
        assert!(xml.contains("<svg:desc>Mappa della valle</svg:desc>"));
        assert!(xml.contains("<text:p text:style-name=\"Caption\">La valle di <text:span"));
        assert!(xml.contains("[Foto perduta]"));
        let manifest = testo(&files, "META-INF/manifest.xml");
        assert!(manifest.contains("<manifest:file-entry manifest:full-path=\"Pictures/image2.gif\" manifest:media-type=\"image/gif\"/>"), "{manifest}");
    }

    /// LibreOffice opens a complete ODT (titles, nested lists, table, images, index, special
    /// characters, emoji and right-to-left text) and converts it to PDF. Skipped when
    /// `soffice` is not installed.
    #[test]
    fn odt_si_apre_con_libreoffice() {
        let Some(soffice) = std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join("soffice")).find(|f| f.is_file())) else {
            eprintln!("soffice non c'è: prova saltata");
            return;
        };
        let mut doc = romanzo_con_tabella();
        let extra = super::immagini::racconto();
        doc.images.extend(extra.images.clone());
        doc.sections.extend(extra.sections.into_iter().skip(1));
        doc.sections[1].body.push(p(vec![t("Emoji 😀 e una frase ebraica: שלום עולם, fine.")]));
        let bytes = to_odt(&doc, &Options { toc: true, metadata: true, untitled_types: vec![], ..Options::default() });
        let dir = tempfile::tempdir().unwrap();
        let odt = dir.path().join("completo.odt");
        std::fs::write(&odt, &bytes).unwrap();
        if let Some(d) = std::env::var_os("CS_EXPORT_DUMP") {
            std::fs::write(std::path::Path::new(&d).join("completo.odt"), &bytes).unwrap();
        }
        let out = std::process::Command::new(soffice)
            .arg(format!("-env:UserInstallation=file://{}/profilo", dir.path().display()))
            .args(["--headless", "--convert-to", "pdf", "--outdir"])
            .arg(dir.path())
            .arg(&odt)
            .output()
            .unwrap();
        let pdf = dir.path().join("completo.pdf");
        let len = std::fs::metadata(&pdf).map(|m| m.len()).unwrap_or(0);
        assert!(len > 1000, "PDF di LibreOffice: {len} byte; {}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }
}

/// Several authors (the `autore` field is a list): one line on the title page, one entry per
/// author in the file metadata.
mod autori {
    use super::*;

    /// A book by two authors, with the core schema.
    fn libro_a_due_mani() -> ExportDoc {
        let mut libro = obj("libro", "Valle", vec![p(vec![t("Prima.")])]);
        libro.fields.insert("autore".into(), json!(["Anna Rossi", "Bruno Bianchi"]));
        ExportDoc::with_schema(vec![(0, libro), (1, obj("capitolo", "Uno", vec![p(vec![t("Testo.")])]))], &cs_schema::Schema::core(), |_| None)
    }

    /// Every type of the core has the field as a list, except the comment (whose `autore` is
    /// who wrote it).
    #[test]
    fn autore_su_tutti_i_tipi() {
        let schema = cs_schema::Schema::core();
        for t in ["appunto", "progetto", "libro", "capitolo", "scena", "racconto", "articolo", "personaggio", "luogo", "oggetto", "calendario"] {
            let f = schema.type_def(t).and_then(|d| d.field("autore")).unwrap_or_else(|| panic!("{t}: manca autore"));
            assert!(matches!(f.kind, cs_schema::FieldKind::Tags), "{t}");
        }
        assert!(matches!(schema.type_def("commento").and_then(|d| d.field("autore")).map(|f| &f.kind), Some(cs_schema::FieldKind::Text)));
        // Un testo scritto quando il campo era uno solo resta valido: è un elenco di uno.
        let kind = cs_schema::FieldKind::Tags;
        assert_eq!(cs_schema::normalize_value(&kind, &json!("Anna Rossi")).unwrap(), Some(json!(["Anna Rossi"])));
        assert_eq!(cs_schema::normalize_value(&kind, &json!("Anna Rossi, Bruno Bianchi")).unwrap(), Some(json!(["Anna Rossi", "Bruno Bianchi"])));
    }

    #[test]
    fn piu_autori_in_ogni_formato() {
        let doc = libro_a_due_mani();
        assert_eq!(doc.sections[0].meta.authors, ["Anna Rossi", "Bruno Bianchi"]);
        let meta = Options { metadata: true, ..Options::default() };
        // Nel frontespizio una riga; non anche tra gli altri metadati.
        let html = String::from_utf8(export(&doc, Format::Html, &meta, "").unwrap()).unwrap();
        assert!(html.contains("<p class=\"autore\">Anna Rossi, Bruno Bianchi</p>") && !html.contains("<dt>Autore"), "{html}");
        // EPUB: un `dc:creator` per autore.
        let files = super::unzip(&crate::to_epub(&doc, &Options::default()));
        let opf = String::from_utf8(files["OEBPS/content.opf"].clone()).unwrap();
        assert!(opf.contains("<dc:creator>Anna Rossi</dc:creator>\n<dc:creator>Bruno Bianchi</dc:creator>"), "{opf}");
        // DOCX e ODT: nelle proprietà separati da `;`, come li scrive Word.
        let files = super::unzip(&crate::to_docx(&doc, &meta));
        let core = String::from_utf8(files["docProps/core.xml"].clone()).unwrap();
        assert!(core.contains("<dc:creator>Anna Rossi; Bruno Bianchi</dc:creator>"), "{core}");
        let xml = String::from_utf8(files["word/document.xml"].clone()).unwrap();
        assert!(xml.contains("Anna Rossi, Bruno Bianchi"), "{xml}");
        let files = super::unzip(&crate::odt::to_odt(&doc, &meta));
        let m = String::from_utf8(files["meta.xml"].clone()).unwrap();
        assert!(m.contains("<dc:creator>Anna Rossi; Bruno Bianchi</dc:creator>"), "{m}");
        // LaTeX: `\and` tra gli autori.
        let tex = crate::to_latex(&doc, &Options::default());
        assert!(tex.contains("\\author{Anna Rossi \\and Bruno Bianchi}"), "{tex}");
        // Markdown: l'elenco nell'intestazione YAML, che l'importazione rilegge.
        let md = String::from_utf8(export(&doc, Format::Markdown, &meta, "").unwrap()).unwrap();
        assert!(md.contains("autore: [\"Anna Rossi\",\"Bruno Bianchi\"]"), "{md}");
        // Typst: la riga e l'elenco.
        let src = crate::to_typst(&doc, &Options::default(), "");
        assert!(src.contains("\"autore\": \"Anna Rossi, Bruno Bianchi\", \"autori\": (\"Anna Rossi\", \"Bruno Bianchi\",)"), "{src}");
    }

    /// The PDF compiles with every template, with the authors in the file's metadata.
    #[cfg(feature = "pdf")]
    #[test]
    fn pdf_con_piu_autori() {
        let doc = libro_a_due_mani();
        let engine = crate::pdf::Engine::new(&[], false);
        for (key, template) in crate::template::DEFAULTS {
            let src = crate::to_typst(&doc, &Options::default(), template);
            engine.compile_with(&src, &doc.images).unwrap_or_else(|e| panic!("{key}: {e}"));
        }
    }
}
