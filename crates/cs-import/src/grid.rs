//! Tabelle a griglia di Pandoc, quelle che restano nel Markdown convertito da Word:
//!
//! ```text
//! +------+--------------+
//! | STEP | CHARACTER    |
//! +======+==============+
//! | 1    | Self         |
//! |      | -revelation  |
//! +------+--------------+
//! ```
//!
//! Le colonne si leggono dalle posizioni dei `+` nel bordo; il testo di una cella può andare
//! a capo su più righe (si riunisce) e contenere paragrafi (una riga vuota nella cella).
//! - Se ogni cella è un paragrafo al più, la tabella diventa un **blocco tabella** (con la
//!   riga d'intestazione se c'è il bordo `+===+`).
//! - Se qualche cella ha più paragrafi (due versioni di un testo affiancate), la tabella
//!   diventa i paragrafi delle sue celle, una cella dopo l'altra: nelle celle di una tabella
//!   sarebbero illeggibili.

use cs_model::{Block, BlockKind, Table, TableCell};

use crate::markdown::{Converted, Resolver};
use crate::Report;

/// One piece of the split of a Markdown text: either plain Markdown or a grid table.
pub(crate) enum Chunk {
    /// A run of lines that is not part of a grid table, kept as-is.
    Markdown(String),
    /// A whole grid table: the lines, without trailing whitespace, from the opening border to the closing one.
    Table(Vec<String>),
}

/// Whether the line is a grid table border (`+---+`, also with `=` separators).
fn is_border(line: &str) -> bool {
    let t = line.trim_end();
    t.len() >= 3
        && t.starts_with('+')
        && t.ends_with('+')
        && t.chars().all(|c| matches!(c, '+' | '-' | '=' | ':'))
        && t.contains(['-', '='])
}

/// Splits the text into Markdown parts and grid tables (which start at the beginning of a line).
///
/// Scans the lines from the start; when a line is a border, the table is extended while the
/// following lines begin with `|` or `+`, remembering the last border seen. If a closing
/// border is found, the pending text is flushed as a [`Chunk::Markdown`] and the table lines
/// (trimmed of trailing whitespace) become a [`Chunk::Table`]; otherwise the border line is
/// kept as text. Incomplete tables at the end of the text fall back to plain Markdown.
pub(crate) fn split(md: &str) -> Vec<Chunk> {
    let mut out = Vec::new();
    let mut text = String::new();
    let lines: Vec<&str> = md.split_inclusive('\n').collect();
    let mut i = 0;
    while i < lines.len() {
        if is_border(lines[i]) {
            // La tabella continua finché le righe iniziano con `|` o `+`, e finisce con un bordo.
            let mut j = i + 1;
            let mut last_border = i;
            while j < lines.len() && (lines[j].starts_with('|') || lines[j].starts_with('+')) {
                if is_border(lines[j]) {
                    last_border = j;
                }
                j += 1;
            }
            if last_border > i {
                if !text.is_empty() {
                    out.push(Chunk::Markdown(std::mem::take(&mut text)));
                }
                out.push(Chunk::Table(
                    lines[i..=last_border].iter().map(|l| l.trim_end().to_owned()).collect(),
                ));
                i = last_border + 1;
                continue;
            }
        }
        text.push_str(lines[i]);
        i += 1;
    }
    if !text.is_empty() {
        out.push(Chunk::Markdown(text));
    }
    out
}

/// The cells of each row: for every cell, its text with the wrapped lines joined.
///
/// The column cuts are read from the position of the `+` of the first (border) line. Every
/// non-border line after it fills the corresponding cell pieces of the current row; a border
/// line closes the row. Within a cell, wrapped lines are joined with a newline, and an empty
/// line becomes a blank line separating paragraphs; the whole cell is trimmed. Empty rows
/// (all cells blank) are dropped.
fn rows(table: &[String]) -> Vec<Vec<String>> {
    let border: Vec<char> = table[0].chars().collect();
    let cuts: Vec<usize> = border.iter().enumerate().filter(|(_, c)| **c == '+').map(|(i, _)| i).collect();
    let mut out = Vec::new();
    let mut current: Vec<Vec<String>> = Vec::new(); // per cella, le righe
    let flush = |current: &mut Vec<Vec<String>>, out: &mut Vec<Vec<String>>| {
        if current.iter().any(|c| c.iter().any(|l| !l.trim().is_empty())) {
            out.push(
                current
                    .iter()
                    .map(|lines| {
                        // Righe vuote nella cella: separano i paragrafi.
                        let mut text = String::new();
                        for l in lines {
                            let l = l.trim();
                            if l.is_empty() {
                                if !text.ends_with("\n\n") && !text.is_empty() {
                                    text.push_str("\n\n");
                                }
                            } else {
                                if !text.is_empty() && !text.ends_with('\n') {
                                    text.push('\n');
                                }
                                text.push_str(l);
                            }
                        }
                        text.trim().to_owned()
                    })
                    .collect(),
            );
        }
        current.clear();
    };
    for line in &table[1..] {
        if is_border(line) {
            flush(&mut current, &mut out);
            continue;
        }
        let chars: Vec<char> = line.chars().collect();
        if current.is_empty() {
            current = vec![Vec::new(); cuts.len().saturating_sub(1)];
        }
        for (k, w) in cuts.windows(2).enumerate() {
            let (a, b) = (w[0] + 1, w[1].min(chars.len()));
            let cell: String = if a < b { chars[a..b].iter().collect() } else { String::new() };
            current[k].push(cell);
        }
    }
    flush(&mut current, &mut out);
    out
}

/// Converts a grid table into blocks.
///
/// Every cell is parsed as Markdown (so emphasis, links and references survive) and its
/// paragraphs become blocks. If every cell is at most one paragraph, the table becomes a
/// single [`BlockKind::Table`] block — with the header row if a `+===+` border is present —
/// and the [`Report`] counts one table. Otherwise (cells with several paragraphs, e.g. two
/// side-by-side versions of a text) the paragraphs of the cells are emitted one after another
/// in row order, and the table count stays 1 anyway. The report of the cell conversions is
/// merged into the returned one.
pub(crate) fn convert(table: &[String], resolver: &dyn Resolver) -> Converted {
    let mut report = Report { tables: 1, ..Report::default() };
    // Ogni cella è Markdown: corsivi, link e riferimenti restano; le righe di una cella si
    // riuniscono come in un paragrafo.
    let rows: Vec<Vec<Vec<Block>>> = rows(table)
        .iter()
        .map(|row| {
            row.iter()
                .map(|text| {
                    let c = crate::markdown::convert(text, resolver);
                    report.add(&Report { tables: 0, ..c.report });
                    c.blocks
                })
                .collect()
        })
        .collect();
    let short = rows
        .iter()
        .flatten()
        .all(|c| c.len() <= 1 && c.iter().all(|b| matches!(b.kind, BlockKind::Paragraph { .. })));
    if short {
        let header = table.iter().skip(1).any(|l| l.trim_start().starts_with("+=") || l.trim_start().starts_with("+:="));
        let rows: Vec<Vec<TableCell>> = rows
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|cell| {
                        let content = match cell.into_iter().next() {
                            Some(Block { kind: BlockKind::Paragraph { content }, .. }) => content,
                            _ => Vec::new(),
                        };
                        TableCell::new(content)
                    })
                    .collect()
            })
            .collect();
        let blocks = if rows.is_empty() { vec![] } else { vec![Block::new(BlockKind::Table(Table { header, rows }))] };
        return Converted { blocks, report };
    }
    let mut blocks = Vec::new();
    for row in rows {
        for cell in row {
            blocks.extend(cell);
        }
    }
    Converted { blocks, report }
}
