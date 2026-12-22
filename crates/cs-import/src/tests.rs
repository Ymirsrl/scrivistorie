use cs_model::{plain_text, Block, BlockKind, Mark, Segment};
use serde_json::json;

use crate::markdown::{convert, NoLinks};
use crate::{plan, SourceFile};

/// Converts markdown text to blocks.
///
/// Runs the markdown pipeline with [`NoLinks`] (no link resolution) and returns only the
/// resulting blocks, dropping the report.
fn md(text: &str) -> Vec<Block> {
    convert(text, &NoLinks).blocks
}

/// Renders blocks to one string each, for assertions.
///
/// Serializes every [`BlockKind`] into a compact single line — `# ` headings, `⁂` scene
/// breaks, `> ` quotes, `-`/`1.` lists with nested items in `{}`, `|…|` for tables,
/// `<image …>` for images — so whole documents can be compared with one equality.
fn texts(blocks: &[Block]) -> Vec<String> {
    blocks
        .iter()
        .map(|b| match &b.kind {
            BlockKind::Paragraph { content } => plain_text(content),
            BlockKind::Heading { level, content } => {
                format!("{} {}", "#".repeat(*level as usize), plain_text(content))
            }
            BlockKind::SceneBreak => "⁂".into(),
            BlockKind::Table(t) => format!(
                "|{}|{}",
                if t.header { "h" } else { "" },
                t.rows.iter().map(|r| r.iter().map(|c| plain_text(&c.content)).collect::<Vec<_>>().join(",")).collect::<Vec<_>>().join(";")
            ),
            BlockKind::Quote { children } => format!("> {}", texts(children).join(" / ")),
            BlockKind::List { ordered, items } => format!(
                "{}[{}]",
                if *ordered { "1." } else { "-" },
                items
                    .iter()
                    .map(|i| format!(
                        "{}{}",
                        plain_text(&i.content),
                        if i.children.is_empty() {
                            String::new()
                        } else {
                            format!("{{{}}}", texts(&i.children).join(" / "))
                        }
                    ))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            BlockKind::Image(img) => format!("<image {}>", img.src),
            BlockKind::Unknown { type_name, fields } => {
                format!("<{type_name} {}>", fields.get("src").and_then(|v| v.as_str()).unwrap_or(""))
            }
        })
        .collect()
}

/// A source file for tests.
///
/// Builds a [`SourceFile`] from a path and its text — the shape the [`plan`] and the import
/// pipeline consume.
fn file(path: &str, text: &str) -> SourceFile {
    SourceFile { path: path.into(), text: text.into() }
}

/// Main block kinds: headings, paragraphs, scene breaks, quotes and nested lists.
///
/// Feeding a document with all the main SiYuan/Markdown constructs must produce the expected
/// block sequence, including a merged two-line paragraph, a quote of two lines, a nested item
/// under a bullet list and an ordered list with a continuation paragraph.
#[test]
fn blocchi_principali() {
    let b = md("# Titolo\n\nRiga uno\nriga due.\n\n***\n\n> citata\n> ancora\n\n- a\n- b\n  - b1\n\n1. uno\n\n   seguito\n2. due\n\n## Sotto\n");
    assert_eq!(
        texts(&b),
        vec![
            "# Titolo",
            "Riga uno riga due.",
            "⁂",
            "> citata ancora",
            "-[a, b{-[b1]}]",
            "1.[uno{seguito}, due]",
            "## Sotto"
        ]
    );
}

/// Formatting marks, links, sub/superscript and Pandoc escape removal.
///
/// Asserts the inline marks on each token (`**`, `*`, `~~`, backticks, links, `<u>`,
/// `<mark>`, `<sub>`, `<sup>`, `==`) and that Pandoc's escaped apostrophe (`\`'\``) becomes
/// a plain `'`.
#[test]
fn formattazione_e_html() {
    let b = md("**forte** *corsivo* ~~via~~ `x*y` [sito](https://example.org) <u>sotto</u> <mark>evid</mark> H<sub>2</sub>O x<sup>2</sup> ==qui== l\\'aria");
    let BlockKind::Paragraph { content } = &b[0].kind else { panic!() };
    let marked = |t: &str| {
        content.iter().find_map(|s| match s {
            Segment::Text(x) if x.text == t => Some(x.marks.clone()),
            _ => None,
        })
    };
    assert_eq!(marked("forte"), Some(vec![Mark::Strong]));
    assert_eq!(marked("corsivo"), Some(vec![Mark::Em]));
    assert_eq!(marked("via"), Some(vec![Mark::Strike]));
    assert_eq!(marked("x*y"), Some(vec![Mark::Code]));
    assert_eq!(marked("sito"), Some(vec![Mark::Link { href: "https://example.org".into() }]));
    assert_eq!(marked("sotto"), Some(vec![Mark::Underline]));
    assert_eq!(marked("evid"), Some(vec![Mark::Highlight]));
    let sub = content
        .iter()
        .any(|s| matches!(s, Segment::Text(x) if x.text == "2" && x.marks == vec![Mark::Subscript]));
    let sup = content
        .iter()
        .any(|s| matches!(s, Segment::Text(x) if x.text == "2" && x.marks == vec![Mark::Superscript]));
    assert!(sub && sup);
    assert_eq!(marked("qui"), Some(vec![Mark::Highlight]));
    assert!(plain_text(content).ends_with("l'aria"), "le barre di Pandoc spariscono");
}

/// Forced line breaks, tables, code fences, images and Pandoc leftovers.
///
/// Covers the two-space and backslash line breaks (each a paragraph of its own), a markdown
/// table with marks in the cells, a plain code fence, an image split between its surroundings,
/// the invisible SiYuan placeholder not leaving empty paragraphs, and Pandoc leftovers
/// (anchors, classes) being stripped.
#[test]
fn a_capo_tabelle_codice_immagini() {
    // A capo forzato: due paragrafi (versi di una poesia).
    assert_eq!(
        texts(&md("primo verso  \nsecondo verso\\\nterzo<br>quarto")),
        vec!["primo verso", "secondo verso", "terzo", "quarto"]
    );
    assert_eq!(texts(&md("| a | *b* |\n|---|---|\n| 1 | 2 |\n")), vec!["|h|a,b;1,2"]);
    assert_eq!(texts(&md("```\nlet x = 1;\n\nlet y = 2;\n```")), vec!["let x = 1;", "let y = 2;"]);
    assert_eq!(
        texts(&md("Prima ![foto](Pictures/a.png) dopo")),
        vec!["Prima", "<image Pictures/a.png>", "dopo"]
    );
    // Il segnaposto invisibile di SiYuan non lascia paragrafi vuoti.
    assert!(md("\u{200d}\n").is_empty());
    assert_eq!(texts(&md("<div><p>Uno</p><p>Due &amp; tre</p></div>\n")), vec!["Uno", "Due & tre"]);
    // Residui di Pandoc.
    assert_eq!(
        texts(&md("# []{#anchor}Prologo\n\nNota[]{#anchor-1} qui {.grassetto} e {graffe vere}.")),
        vec!["# Prologo", "Nota qui  e {graffe vere}."]
    );
}

/// The SiYuan folder layout becomes a tree: natural order, front-matter fields, aliases,
/// links resolved by title or relative path, and a correct report.
///
/// Builds a plan from a folder-shaped file list and asserts: the root title, the natural
/// ordering of numbered titles, `index.md` as the folder body, aliases from the front matter,
/// `[[…]]` and relative-path links resolved (the unresolved one stays as text), an empty
/// folder as a container without body, and the counters of the report (notes, skipped files,
/// resolved/unresolved links, node count).
#[test]
fn struttura_alla_siyuan() {
    let p = plan(vec![
        file("testi/Best of.md", "---\ntitle: Best of\ndate: 2026-10-15\ntags:\n  - racconti\n  - scelti\n---\n\n# Best of\n\n\u{200d}\n"),
        file("testi/Best of/Clima.md", "---\ntitle: Clima\n---\n\n# Clima\n\nSi chinò.\n"),
        file("testi/Best of/10 Inverno.md", "Testo senza intestazione.\n"),
        file("testi/Best of/2 Autunno.md", "# Un altro titolo\n\nCorpo.\n"),
        file("testi/Note sparse/index.md", "---\ntitle: Raccolta\naliases: [Sparse, Varie]\n---\nIntro\n"),
        file("testi/Note sparse/Una.md", "Vedi [[Clima]] e [[Inesistente]] e [l'autunno](../Best%20of/2%20Autunno.md)."),
        file("testi/Vuota/Sotto/Foglia.md", "foglia"),
        file("testi/AGENTS.md", "agenti"),
        file("testi/.obsidian/app.json", "{}"),
        file("testi/assets/a.png", ""),
        file("testi/Best of/foto.png", ""),
    ]);
    let r = &p.root;
    assert_eq!(r.title, "testi");
    let titles = |n: &crate::Node| n.children.iter().map(|c| c.title.clone()).collect::<Vec<_>>();
    assert_eq!(titles(r), vec!["AGENTS", "Best of", "Raccolta", "Vuota"]);
    let best = &r.children[1];
    assert!(best.is_folder);
    assert_eq!(best.fields.get("date"), Some(&json!("2026-10-15")));
    assert_eq!(best.fields.get("tags"), Some(&json!(["racconti", "scelti"])));
    assert!(best.body.as_ref().unwrap().is_empty(), "titolo ripetuto e segnaposto tolti");
    // Ordine naturale: "2 Autunno" prima di "10 Inverno"; il titolo viene dal primo #.
    assert_eq!(titles(best), vec!["Un altro titolo", "10 Inverno", "Clima"]);
    let order: Vec<&str> = best.children.iter().map(|c| c.key.as_str()).collect();
    assert_eq!(order, vec!["Best of/2 Autunno.md", "Best of/10 Inverno.md", "Best of/Clima.md"]);
    assert_eq!(texts(best.children[2].body.as_ref().unwrap()), vec!["Si chinò."]);
    // index.md è il testo della cartella; gli alias arrivano dal front matter.
    let raccolta = &r.children[2];
    assert_eq!(raccolta.fields.get("alias"), Some(&json!("Sparse, Varie")));
    assert_eq!(texts(raccolta.body.as_ref().unwrap()), vec!["Intro"]);
    assert_eq!(titles(raccolta), vec!["Una"]);
    // Collegamenti: per titolo e per percorso relativo; quello senza destinazione resta testo.
    let una = raccolta.children[0].body.as_ref().unwrap();
    let BlockKind::Paragraph { content } = &una[0].kind else { panic!() };
    let refs: Vec<(cs_model::Uuid, &str)> = content
        .iter()
        .filter_map(|s| match s {
            Segment::Ref(r) => Some((r.target, r.anchor.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(refs, vec![(best.children[2].id, "Clima"), (best.children[0].id, "l'autunno")]);
    assert_eq!(plain_text(content), "Vedi Clima e Inesistente e l'autunno.");
    // Cartella senza file: contenitore senza testo, con la sua sottocartella.
    let vuota = &r.children[3];
    assert!(
        vuota.body.is_none()
            && vuota.children[0].title == "Sotto"
            && vuota.children[0].children[0].title == "Foglia"
    );
    // Resoconto.
    assert_eq!(p.report.notes, 8);
    assert_eq!(p.report.skipped_count, 3);
    assert_eq!(p.report.links_resolved, 2);
    assert_eq!(p.report.links_unresolved, 1);
    assert_eq!(r.count(), 1 + 4 + 3 + 1 + 2);
}

/// Natural ordering of titles and file names.
///
/// Numbered titles (`2` before `10`), numbers after words (`Capitolo 9` before `capitolo 10`)
/// and the comparator used by the tree module on mixed values (accents and case handled
/// there).
#[test]
fn ordine_naturale() {
    use std::cmp::Ordering::*;
    let c = crate::tree::natural_for_tests;
    assert_eq!(c("2 a", "10 a"), Less);
    assert_eq!(c("Capitolo 9", "capitolo 10"), Less);
    assert_eq!(c("Ètica", "etica b"), Less);
    assert_eq!(c("012-B", "12-A"), Greater);
}

/// Pandoc grid tables (also side by side, with paragraphs), with marks kept in the cells.
///
/// A grid table with a header and multi-line cells (`-revelation,`, `*need*`) keeps the
/// emphasis marks inside the cells and counts one table in the report; two tables side by
/// side are read column after column, and a lone `+---+` without a following row is not a
/// table.
#[test]
fn tabelle_a_griglia_di_pandoc() {
    let truby = "Prima.\n\n+------+--------------+-------------+\n| STEP | CHARACTER    | STORY WORLD |\n|      |              |             |\n+======+==============+=============+\n| 1    | Self         |             |\n|      | -revelation, |             |\n|      | *need*       |             |\n+------+--------------+-------------+\n| 2    | Ghost        | Story world |\n+------+--------------+-------------+\n\nDopo.\n";
    let c = convert(truby, &NoLinks);
    assert_eq!(
        texts(&c.blocks),
        vec![
            "Prima.",
            "|h|STEP,CHARACTER,STORY WORLD;1,Self -revelation, need,;2,Ghost,Story world",
            "Dopo."
        ]
    );
    assert_eq!(c.report.tables, 1);
    // Il corsivo dentro una cella resta.
    let BlockKind::Table(t) = &c.blocks[1].kind else { panic!() };
    assert!(t.rows[1][1]
        .content
        .iter()
        .any(|s| matches!(s, Segment::Text(t) if t.text == "need" && t.marks == vec![Mark::Em])));

    // Due versioni affiancate, con paragrafi: una cella dopo l'altra.
    let parallel = "+---------------------+---------------------+\n| Dear mr. President, | Dear Mr President,  |\n| welcome.            | welcome!            |\n|                     |                     |\n| Italy was first.    | Italy was the first.|\n+---------------------+---------------------+\n";
    assert_eq!(
        texts(&convert(parallel, &NoLinks).blocks),
        vec![
            "Dear mr. President, welcome.",
            "Italy was first.",
            "Dear Mr President, welcome!",
            "Italy was the first."
        ]
    );
    // Una riga di `+` e `-` senza seguito non è una tabella.
    assert_eq!(texts(&md("+---+\n\ntesto")), vec!["+---+", "testo"]);
}

/// Unpaired SiYuan fences are repaired and don't swallow the rest of the text.
///
/// Three ``` lines under the title would make CommonMark treat the third as the start of a
/// code block running to the end of the document; the converter repairs them (report:
/// `fences_repaired`) so the following paragraphs and their marks survive.
#[test]
fn recinti_spaiati_di_siyuan() {
    // Tre "```" sotto il titolo: per CommonMark il terzo apre codice fino in fondo.
    let c = convert("# Alla morgue\n\n```\n```\n```\n\n«Che *diavolo* succede?»\n\nAltro.\n", &NoLinks);
    assert_eq!(texts(&c.blocks), ["# Alla morgue", "«Che diavolo succede?»", "Altro."]);
    assert_eq!(c.report.fences_repaired, 3);
    assert_eq!(c.report.code_blocks, 0);
    let BlockKind::Paragraph { content } = &c.blocks[1].kind else { panic!() };
    assert!(content.iter().any(|s| matches!(s, Segment::Text(t) if t.marks.contains(&Mark::Em))));
}

/// Closed fences stay code blocks, even with a stray fence inside.
///
/// A properly fenced code block stays a code block, and a stray ``` inside a `~~~` block is
/// just content — only genuinely unpaired fences get repaired.
#[test]
fn recinti_chiusi_restano_codice() {
    let c = convert("```rust\nlet a = 1;\n```\n\n~~~\n```\nnon chiude\n~~~\n", &NoLinks);
    assert_eq!(texts(&c.blocks), ["let a = 1;", "```", "non chiude"]);
    assert_eq!(c.report.fences_repaired, 0);
    assert_eq!(c.report.code_blocks, 2);
}

/// Indented lines are prose, not code blocks.
///
/// Markdown's four-space indented code is too easy to hit by accident in prose, so indented
/// lines are kept as paragraphs (and reported as `indented_as_text`).
#[test]
fn righe_rientrate_sono_prosa() {
    let c = convert("Inizio.\n\n\tteneva appoggiato sulla *scrivania*.\n\taltra riga\n\n    nuovo paragrafo\n", &NoLinks);
    assert_eq!(texts(&c.blocks), ["Inizio.", "teneva appoggiato sulla scrivania. altra riga", "nuovo paragrafo"]);
    assert_eq!(c.report.code_blocks, 0);
    assert!(c.report.indented_as_text >= 1);
}

/// Images resolve relative to their file; remote and quoted ones are counted, not skipped.
///
/// A relative `Pictures/…` path resolves against the file's folder (URL-decoded), a quoted
/// title lands in `name`, remote URLs are counted as `images_remote` and never added to the
/// skipped files.
#[test]
fn immagini_risolte_rispetto_al_file() {
    let p = plan(vec![
        file("Libro/Capitolo uno.md", "Testo.\n\n![La valle](Pictures/valle%20alta.jpg)\n\n![](https://example.org/x.png)\n"),
        file("Libro/Note/Appunto.md", "![schema](../assets/schema.png \"titolo\")\n"),
        file("Libro/assets/schema.png", ""),
    ]);
    assert_eq!(p.images.iter().cloned().collect::<Vec<_>>(), ["Libro/Pictures/valle alta.jpg", "Libro/assets/schema.png"]);
    assert_eq!((p.report.images, p.report.images_remote), (3, 1));
    // Le immagini citate non contano tra i file ignorati.
    assert_eq!(p.report.skipped_count, 0);
    let cap = p.root.children.iter().find(|n| n.title == "Capitolo uno").unwrap();
    let BlockKind::Image(img) = &cap.body.as_ref().unwrap()[1].kind else { panic!("non è un'immagine") };
    assert_eq!(img.src, "Pictures/valle%20alta.jpg");
    assert_eq!((img.alt.as_str(), img.name.as_deref(), img.source.as_deref()), ("La valle", Some("valle alta.jpg"), Some("Libro/Pictures/valle alta.jpg")));
    let BlockKind::Image(remote) = &cap.body.as_ref().unwrap()[2].kind else { panic!() };
    assert_eq!((remote.src.as_str(), remote.source.as_deref()), ("https://example.org/x.png", None));
}

/// Fields are guessed as boolean, number, tags, date, url, long_text or select.
///
/// All-equal scalars and homogeneous lists map to the matching kinds (decimals carried for
/// numbers, options and samples for selects); all-different or mixed values fall back to
/// plain text.
#[test]
fn genere_indovinato_dei_campi() {
    use serde_json::json;
    let g = |vals: Vec<serde_json::Value>| {
        let refs: Vec<&serde_json::Value> = vals.iter().collect();
        crate::guess(&refs)
    };
    assert_eq!(g(vec![json!(true), json!(false)]).kind, "boolean");
    let n = g(vec![json!(3), json!(4.25)]);
    assert_eq!((n.kind.as_str(), n.decimals), ("number", Some(2)));
    assert_eq!(g(vec![json!(["a", "b"]), json!(["c"])]).kind, "tags");
    assert_eq!(g(vec![json!("2024-05-01"), json!("3 marzo 1952"), json!("1999")]).kind, "date");
    assert_eq!(g(vec![json!("https://example.org"), json!("http://a.it/x")]).kind, "url");
    assert_eq!(g(vec![json!("riga\naltra")]).kind, "long_text");
    let s = g(vec![json!("bozza"), json!("finale"), json!("bozza"), json!("bozza")]);
    assert_eq!((s.kind.as_str(), s.options.clone()), ("select", vec!["bozza".to_owned(), "finale".to_owned()]));
    assert_eq!(s.samples, ["bozza", "finale"]);
    // Valori tutti diversi, o misti: testo.
    assert_eq!(g(vec![json!("Anna"), json!("Bruno"), json!("Carla")]).kind, "text");
    assert_eq!(g(vec![json!("12"), json!(true)]).kind, "text");
}

/// A file node with the given title and body, for the split tests.
fn file_node(title: &str, body: Vec<Block>) -> crate::Node {
    crate::Node {
        key: "Libro.md".into(),
        id: cs_model::new_id(),
        title: title.into(),
        is_folder: false,
        fields: Default::default(),
        body: Some(body),
        children: Vec::new(),
        type_key: None,
        title_heading: None,
    }
}

/// Dividing in the import (6 dicembre 2026): the pieces become children of the file, with the
/// chosen type; the text before the first break stays in the file.
#[test]
fn dividere_un_nodo() {
    let mut n = file_node("Il libro", md("# Il libro\n\nintro\n\n## A\n\na\n\n## B\n"));
    let old = file_node("Vecchio", vec![]);
    n.children.push(old.clone());
    n.split(cs_model::Marker::Heading(2), "capitolo", &|i| format!("Scena {i}"));
    assert_eq!(texts(n.body.as_ref().unwrap()), ["# Il libro", "intro"]);
    let kids: Vec<_> = n.children.iter().map(|c| (c.title.as_str(), c.type_key.as_deref(), c.is_folder)).collect();
    assert_eq!(kids, [("A", Some("capitolo"), false), ("B", Some("capitolo"), false), ("Vecchio", None, false)]);
    assert_eq!(texts(n.children[0].body.as_ref().unwrap()), ["a"]);
    assert_eq!((n.children[0].key.as_str(), n.children[1].key.as_str()), ("Libro.md#1", "Libro.md#2"));
}

/// At level 1, a first `#` that is already the file's title is not a break.
#[test]
fn il_titolo_del_file_non_e_uno_stacco() {
    let mut n = file_node("Il libro", md("# Il libro\n\nintro\n\n# Uno\n\nu\n\n# Due\n\nd\n"));
    n.split(cs_model::Marker::Heading(1), "capitolo", &|i| format!("Scena {i}"));
    assert_eq!(texts(n.body.as_ref().unwrap()), ["# Il libro", "intro"]);
    assert_eq!(n.children.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["Uno", "Due"]);
}

/// Scene breaks get numbered titles; children of folders are split too; a file without
/// breaks stays as it is.
#[test]
fn scene_e_figli_delle_cartelle() {
    let mut folder = file_node("Cartella", vec![]);
    folder.is_folder = true;
    folder.body = None;
    folder.children.push(file_node("Cap", md("a\n\n***\n\nb\n\n***\n\nc\n")));
    folder.children.push(file_node("Senza", md("solo testo\n")));
    folder.split(cs_model::Marker::Scene, "scena", &|i| format!("Scena {i}"));
    let cap = &folder.children[0];
    assert_eq!(cap.children.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["Scena 1", "Scena 2"]);
    assert_eq!(texts(cap.body.as_ref().unwrap()), ["a"]);
    assert!(folder.children[1].children.is_empty());
}

/// Review, point 5: a manuscript with only `# Capitolo N` (no front matter), split at level 1:
/// every chapter is a child, and the file takes its name from the file (not «Capitolo 1»).
#[test]
fn manoscritto_diviso_al_livello_uno() {
    let files = vec![SourceFile { path: "testi/Romanzo.md".into(), text: "# Capitolo 1\n\nuno\n\n# Capitolo 2\n\ndue\n\n# Capitolo 3\n\ntre\n".into() }];
    let mut root = plan(files).root;
    root.split(cs_model::Marker::Heading(1), "capitolo", &|i| format!("Scena {i}"));
    let file = &root.children[0];
    assert_eq!(file.title, "Romanzo");
    assert_eq!(file.children.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["Capitolo 1", "Capitolo 2", "Capitolo 3"]);
    assert!(file.body.as_ref().unwrap().is_empty());
    assert_eq!(texts(file.children[0].body.as_ref().unwrap()), ["uno"]);
}

/// With the title in the front matter, a first `#` equal to it stays the file's title (it is
/// not a chapter); without splitting nothing changes.
#[test]
fn titolo_dall_intestazione_e_senza_dividere() {
    let text = "---\ntitle: Romanzo\n---\n# Romanzo\n\nintro\n\n# Uno\n\nu\n";
    let mut root = plan(vec![SourceFile { path: "testi/R.md".into(), text: text.into() }]).root;
    root.split(cs_model::Marker::Heading(1), "capitolo", &|i| format!("Scena {i}"));
    let file = &root.children[0];
    assert_eq!(file.title, "Romanzo");
    assert_eq!(file.children.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["Uno"]);
    let root = plan(vec![SourceFile { path: "testi/Romanzo.md".into(), text: "# Capitolo 1\n\nuno\n\n# Capitolo 2\n".into() }]).root;
    assert_eq!(root.children[0].title, "Capitolo 1", "senza dividere il titolo resta il primo #");
}

/// F8: un percorso più profondo del limite lo riconosce `too_deep`, e un albero al limite si
/// costruisce (la camminata ricorsiva dei nodi non finisce lo stack).
#[test]
fn percorsi_troppo_profondi() {
    let percorso = |n: usize| format!("{}nota.md", "a/".repeat(n - 1));
    let file = |p: String| SourceFile { path: p, text: "Testo.\n".into() };
    let max = cs_model::PROFONDITA_MASSIMA;
    assert!(!crate::too_deep(&[file(percorso(max))]));
    assert!(crate::too_deep(&[file(percorso(max + 1))]));
    assert!(crate::too_deep(&[file(percorso(100_000))]));
    assert!(crate::too_deep(&[file("a\\".repeat(max) + "nota.md")]));
    let p = plan(vec![file(percorso(max)), file("b.md".into())]);
    assert!(p.root.count() > max);
}
