//! Modello serde compatibile con i file .sy di SiYuan (Spec "2").
//! Lossless: i campi non modellati finiscono in `extra` e vengono riscritti.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Un nodo dell'AST (blocco o inline). Il documento è la radice.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Node {
    #[serde(rename = "ID", default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<String>,
    #[serde(rename = "Type")]
    pub kind: String, // "NodeDocument", "NodeParagraph", "NodeTextMark", ...
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
    /// IAL: id, updated, title, custom-* ...
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub properties: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_mark_type: Option<String>, // "block-ref", "a", "tag", "strong code"...
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(rename = "TextMarkBlockRefID")]
    pub text_mark_block_ref_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_mark_block_ref_subtype: Option<String>, // "s" statico, "d" dinamico
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_mark_text_content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<Node>>, // Option: preserva anche "Children": []
    /// Tutto il resto (HeadingLevel, ListData, CodeBlockInfo, ...)
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug)]
pub struct Ref { pub from_block: String, pub to_block: String, pub anchor: String, pub dynamic: bool }

/// Ricava le relazioni (block-ref) camminando l'albero: è ciò che SiYuan
/// mette nella tabella `refs` di SQLite, che è un indice derivato.
pub fn collect_refs(n: &Node, current_block: &str, out: &mut Vec<Ref>) {
    let block = n.id.as_deref().unwrap_or(current_block);
    if n.kind == "NodeTextMark" {
        if let (Some(t), Some(to)) = (&n.text_mark_type, &n.text_mark_block_ref_id) {
            if t.split(' ').any(|m| m == "block-ref") {
                out.push(Ref {
                    from_block: block.to_string(),
                    to_block: to.clone(),
                    anchor: n.text_mark_text_content.clone().unwrap_or_default(),
                    dynamic: n.text_mark_block_ref_subtype.as_deref() == Some("d"),
                });
            }
        }
    }
    for c in n.children.iter().flatten() { collect_refs(c, block, out); }
}

fn main() {
    let root = std::env::args().nth(1).expect("percorso cartella");
    let (mut docs, mut ok, mut refs) = (0, 0, Vec::new());
    for e in walkdir::WalkDir::new(&root).into_iter().flatten() {
        if e.path().extension().map_or(true, |x| x != "sy") { continue; }
        let raw = std::fs::read_to_string(e.path()).unwrap();
        let orig: Value = serde_json::from_str(&raw).unwrap();
        let doc: Node = serde_json::from_str(&raw).expect("parse");
        docs += 1;
        if serde_json::to_value(&doc).unwrap() == orig { ok += 1; }
        else { eprintln!("round-trip diverso: {}", e.path().display()); }
        collect_refs(&doc, doc.id.as_deref().unwrap_or(""), &mut refs);
    }
    println!("documenti: {docs}, round-trip identici: {ok}, block-ref: {}", refs.len());
    for r in refs.iter().take(3) { println!("{r:?}"); }
}
