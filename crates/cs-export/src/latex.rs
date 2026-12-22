//! LaTeX: a self-contained source, compilable with pdfLaTeX, XeLaTeX or LuaLaTeX.
//!
//! - Class `book` (several objects) or `article` (a single object). The work's title goes in
//!   `\maketitle`, with the author when there is an `autore` field; the chapters are
//!   `\chapter*`, the sections `\section*` and so on, without numbers (as in novels) but
//!   present in the index (`\addcontentsline`), which is `\tableofcontents`.
//! - Paragraphs, quotes (`quote`), nested lists (`itemize`, `enumerate`), scene changes
//!   (`\cambioscena`, redefinable in the preamble).
//! - Images with `\includegraphics` from the `images/` folder (WebP, GIF and SVG converted to
//!   PNG, which pdfLaTeX accepts), centered at their point in the text, with the caption
//!   below.
//! - Bold, italics, superscript, subscript, code, links (`hyperref`); underline and
//!   strikethrough with `ulem`, highlights with `\colorbox`. The optional packages (`ulem`,
//!   the document language for `babel`) load only when present: the file compiles even with a
//!   minimal TeX installation.
//! - Special characters protected; with pdfLaTeX the characters outside Western European
//!   (emoji, non-Latin alphabets) require LuaLaTeX or XeLaTeX.

use std::fmt::Write as _;

use cs_model::{Block, BlockKind, ListItem, Mark, Segment};
use serde_json::Value;

use crate::text::mark_rank;
use crate::{layouts, toc_entries, ExportDoc, Options};

/// The fixed part of the preamble: fonts for each engine, packages, and the commands the
/// content uses (`\sottolineato`, `\barrato`, `\evidenziato`, `\cambioscena`).
const PREAMBLE: &str = r"\usepackage{iftex}
\ifPDFTeX
  \usepackage[utf8]{inputenc}
  \usepackage[T1]{fontenc}
  \usepackage{lmodern}
\else
  \usepackage{fontspec}
\fi
\usepackage{xcolor}
\usepackage{graphicx}
% Sottolineato e barrato che vanno a capo, se c'è ulem; altrimenti sottolineato semplice e
% barrato ignorato.
\IfFileExists{ulem.sty}{\usepackage[normalem]{ulem}\let\sottolineato\uline\let\barrato\sout}%
  {\let\sottolineato\underline\let\barrato\relax}
\newcommand{\evidenziato}[1]{\colorbox{yellow!40}{#1}}
\usepackage[hidelinks]{hyperref}
% Cambio di scena: si può ridefinire qui, per esempio con un fregio.
\newcommand{\cambioscena}{\par\bigskip\begin{center}* * *\end{center}\bigskip\par}
";

/// Exports the whole document to a self-contained LaTeX source: the title page, the table of
/// contents, the sections with their unnumbered headings and body blocks. Uses the `book`
/// class when there is more than one section, `article` otherwise. Rendering cannot fail:
/// anything that cannot be produced (e.g. a missing image) degrades gracefully.
pub fn to_latex(doc: &ExportDoc, options: &Options) -> String {
    // Il titolo dell'opera va in \maketitle: come per il PDF, i capitoli partono dal primo livello.
    let options = Options { metadata: true, ..options.clone() };
    let book = doc.sections.len() > 1;
    let root = doc.sections.first();
    let title = root.map(|r| r.title.trim()).filter(|t| !t.is_empty()).unwrap_or(crate::lingua::untitled(&doc.lang));
    let authors = root.map(|r| r.meta.authors.clone()).unwrap_or_default();
    let subtitle = root.and_then(|r| r.meta.subtitle.clone());

    let mut out = String::from("% Esportato da Scrivistorie.\n");
    let class = if book { "\\documentclass[11pt,a4paper,openany]{book}" } else { "\\documentclass[11pt,a4paper]{article}" };
    let _ = writeln!(out, "{class}");
    // La lingua del documento con babel, se c'è; il titolo dell'indice nella lingua anche senza.
    if let Some(b) = crate::lingua::babel(&doc.lang) {
        let _ = writeln!(out, "\\IfFileExists{{{b}.ldf}}{{\\usepackage[{b}]{{babel}}}}{{}}");
    }
    out.push_str(PREAMBLE);
    let _ = writeln!(out, "\\AtBeginDocument{{\\renewcommand{{\\contentsname}}{{{}}}}}", escape(crate::toc_title(doc)));
    match &subtitle {
        Some(sub) => {
            let _ = writeln!(out, "\\title{{{}\\\\[.5em]\\large {}}}", escape(title), escape(sub));
        }
        None => {
            let _ = writeln!(out, "\\title{{{}}}", escape(title));
        }
    }
    // Più autori separati da `\and`, come vuole `\maketitle`.
    let _ = writeln!(out, "\\author{{{}}}", authors.iter().map(|a| escape(a)).collect::<Vec<_>>().join(" \\and "));
    out.push_str("\\date{}\n\n\\begin{document}\n");
    // La copertina prima del titolo, su una pagina sua.
    if let Some(cover) = root.and_then(|r| r.meta.cover.first()).and_then(|b| block(b, 0, book)) {
        let _ = writeln!(out, "\\begin{{titlepage}}\n{cover}\n\\end{{titlepage}}");
    }
    out.push_str("\\maketitle\n");

    let lays = layouts(doc, &options);
    let toc = toc_entries(doc, &options, &lays);
    for (i, (s, layout)) in doc.sections.iter().zip(lays).enumerate() {
        if i == 1 && !toc.is_empty() {
            out.push_str("\n\\tableofcontents\n");
        }
        if layout.scene_break_before {
            out.push_str("\n\\cambioscena\n");
        }
        // La copertina di un capitolo o di un racconto: una pagina sua, senza intestazioni,
        // prima del titolo (senza `titlepage`, che ricomincerebbe la numerazione).
        if let Some(cover) = s.inner_cover().and_then(|b| block(b, 0, book)) {
            let _ = writeln!(out, "\n\\clearpage\n\\thispagestyle{{empty}}\n\\vspace*{{\\fill}}\n{cover}\n\\vspace*{{\\fill}}\n\\clearpage");
        }
        if let Some(level) = layout.heading {
            let t = if s.title.trim().is_empty() { crate::lingua::untitled(&doc.lang) } else { s.title.trim() };
            out.push('\n');
            out.push_str(&heading(level, &escape(&t.replace('\n', " ")), book, !toc.is_empty()));
        }
        for b in &s.body {
            if let Some(t) = block(b, layout.shift, book) {
                out.push('\n');
                out.push_str(&t);
                out.push('\n');
            }
        }
    }
    out.push_str("\n\\end{document}\n");
    out
}

/// An unnumbered heading (`\chapter*`/`\section*`/…), choosing the right command for the
/// class and level, clamped to the six standard levels. With a table of contents, levels up
/// to 3 are also added to it via `\addcontentsline`, and chapter headings get a `\markboth`
/// for the page headers.
fn heading(level: u8, text: &str, book: bool, toc: bool) -> String {
    let names = if book {
        ["chapter", "section", "subsection", "subsubsection", "paragraph", "subparagraph"]
    } else {
        ["section", "subsection", "subsubsection", "paragraph", "subparagraph", "subparagraph"]
    };
    let name = names[(level.clamp(1, 6) - 1) as usize];
    let mut out = format!("\\{name}*{{{text}}}\n");
    if toc && level <= 3 {
        let _ = writeln!(out, "\\addcontentsline{{toc}}{{{name}}}{{{text}}}");
    }
    if book && name == "chapter" {
        let _ = writeln!(out, "\\markboth{{{text}}}{{{text}}}");
    }
    out
}

/// Renders one block and its children as LaTeX, or `None` when it renders nothing visible
/// (an empty paragraph, an unknown block). Nesting shifts heading levels by `shift`.
fn block(b: &Block, shift: u8, book: bool) -> Option<String> {
    match &b.kind {
        BlockKind::Paragraph { content } => {
            let t = inline(content);
            (!t.trim().is_empty()).then_some(t)
        }
        BlockKind::Heading { level, content } => {
            let level = (*level as usize + shift as usize).clamp(1, 6) as u8;
            Some(heading(level, &inline(content), book, false).trim_end().to_owned())
        }
        BlockKind::Quote { children } => {
            let inner: Vec<String> = children.iter().filter_map(|c| block(c, shift, book)).collect();
            (!inner.is_empty()).then(|| format!("\\begin{{quote}}\n{}\n\\end{{quote}}", inner.join("\n\n")))
        }
        BlockKind::List { ordered, items } => Some(list(*ordered, items, shift, book)),
        BlockKind::SceneBreak => Some("\\cambioscena".into()),
        BlockKind::Image(img) => Some(image(img)),
        BlockKind::Table(t) => (!t.rows.is_empty()).then(|| table(t)),
        BlockKind::Unknown { .. } => None,
    }
}

/// A `tabular` table inside a centered environment: equal-width wrapped columns with rules
/// and the header row in bold. Uses only standard packages.
fn table(t: &cs_model::Table) -> String {
    let cols = t.columns().max(1);
    let width = 0.95 / cols as f64;
    let spec: String = (0..cols).map(|_| format!("p{{{width:.3}\\linewidth}}|")).collect();
    let mut out = format!("\\begin{{center}}\n\\begin{{tabular}}{{|{spec}}}\n\\hline\n");
    for (r, cells) in t.rows.iter().enumerate() {
        let head = t.header && r == 0;
        let parts: Vec<String> = (0..cols)
            .map(|i| {
                let text = cells.get(i).map(|c| inline(&c.content).trim().to_owned()).unwrap_or_default();
                if head && !text.is_empty() {
                    format!("\\textbf{{{text}}}")
                } else {
                    text
                }
            })
            .collect();
        let _ = writeln!(out, "{} \\\\ \\hline", parts.join(" & "));
    }
    out.push_str("\\end{tabular}\n\\end{center}");
    out
}

/// The assumed text width in inches, used so that small images are never enlarged: about the
/// width of the `book` and `article` classes in A4.
const TEXT_WIDTH_IN: f64 = 5.0;

/// A centered image at its point in the text (deliberately no `figure`, which would move it
/// out of place), with the caption below in small type. The width is a fraction of the text
/// width, never enlarging small images. If the converted file is missing (e.g. a failed
/// conversion) the source still compiles, showing the alternative text in place of the
/// `\includegraphics`.
fn image(img: &cs_model::Image) -> String {
    let missing = format!("\\emph{{{}}}", escape(&crate::images::missing_text(img)));
    if img.src.is_empty() {
        return format!("\\begin{{center}}\n{missing}\n\\end{{center}}");
    }
    let path = crate::images::output_path(&img.src, crate::Format::Latex);
    let width = crate::images::width_fraction(img, TEXT_WIDTH_IN);
    let mut out = format!(
        "\\begin{{center}}\n\\IfFileExists{{{path}}}{{\\includegraphics[width={width:.3}\\linewidth]{{{path}}}}}{{{missing}}}"
    );
    let caption = inline(&img.caption);
    if !caption.trim().is_empty() {
        let _ = write!(out, "\\par\\smallskip\n{{\\small {}}}", caption.trim());
    }
    out.push_str("\n\\end{center}");
    out
}

/// An `itemize` (unordered) or `enumerate` (ordered) list; the nested blocks of every item
/// are rendered recursively after the item text.
fn list(ordered: bool, items: &[ListItem], shift: u8, book: bool) -> String {
    let env = if ordered { "enumerate" } else { "itemize" };
    let mut out = format!("\\begin{{{env}}}\n");
    for item in items {
        let _ = write!(out, "  \\item {}", inline(&item.content));
        for c in &item.children {
            if let Some(t) = block(c, shift, book) {
                out.push_str("\n\n");
                out.push_str(&t);
            }
        }
        out.push('\n');
    }
    let _ = write!(out, "\\end{{{env}}}");
    out
}

/// Renders inline segments to LaTeX: each segment's text is wrapped in the commands of its
/// marks, applied from the innermost to the outermost (`\textbf{\emph{…}}`). Code renders
/// with `\texttt` over the escaped text; references and unknown segments fall back to their
/// text. Links keep their address whatever its scheme.
fn inline(segments: &[Segment]) -> String {
    let mut out = String::new();
    for seg in segments {
        let (text, mut marks): (&str, Vec<Mark>) = match seg {
            Segment::Text(t) => (&t.text, t.marks.clone()),
            Segment::Ref(r) => (&r.anchor, Vec::new()),
            Segment::Other(map) => match map.get("text") {
                Some(Value::String(s)) => (s.as_str(), Vec::new()),
                _ => continue,
            },
        };
        marks.sort_by_key(mark_rank);
        let code = marks.contains(&Mark::Code);
        let mut t = if code { format!("\\texttt{{{}}}", escape(text)) } else { escape_text(text) };
        // Dall'interno verso l'esterno.
        for m in marks.iter().rev() {
            t = match m {
                Mark::Strong => format!("\\textbf{{{t}}}"),
                Mark::Em => format!("\\emph{{{t}}}"),
                Mark::Underline => format!("\\sottolineato{{{t}}}"),
                Mark::Strike => format!("\\barrato{{{t}}}"),
                Mark::Highlight => format!("\\evidenziato{{{t}}}"),
                Mark::Superscript => format!("\\textsuperscript{{{t}}}"),
                Mark::Subscript => format!("\\textsubscript{{{t}}}"),
                Mark::Link { href } => match crate::safe_href(href) {
                    Some(href) => format!("\\href{{{}}}{{{t}}}", escape_url(href)),
                    None => t,
                },
                Mark::Code | Mark::Other(_) => t,
            };
        }
        out.push_str(&t);
    }
    out
}

/// Escapes paragraph text like [`escape`], and additionally turns line breaks into
/// `\newline{}` and tabs into `\quad{}`.
fn escape_text(s: &str) -> String {
    let lines: Vec<String> = s.split('\n').map(|l| escape(l).replace('\t', "\\quad{}")).collect();
    lines.join("\\newline{}\n")
}

/// Escapes the LaTeX special characters (`\ { } $ & # % _ ^ ~`), protects a double hyphen
/// from ligatures, turns a non-breaking space into `~` and drops other control characters.
/// Used everywhere text from the document ends up in the source, so the output stays
/// compilable for the given input.
pub(crate) fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\textbackslash{}"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            '$' => out.push_str("\\$"),
            '&' => out.push_str("\\&"),
            '#' => out.push_str("\\#"),
            '%' => out.push_str("\\%"),
            '_' => out.push_str("\\_"),
            '^' => out.push_str("\\textasciicircum{}"),
            '~' => out.push_str("\\textasciitilde{}"),
            // Con T1 `<` e `>` si stampano, ma `--`, `''` e `,,` diventerebbero legature.
            '-' if out.ends_with('-') => out.push_str("{}-"),
            '\u{a0}' => out.push('~'),
            c if (c as u32) < 0x20 && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

/// A URL for `\href`: backslashes become slashes, `%` and `#` are escaped and braces are
/// stripped; everything else hyperref handles itself.
fn escape_url(s: &str) -> String {
    s.replace('\\', "/").replace('%', "\\%").replace('#', "\\#").replace(['{', '}'], "")
}
