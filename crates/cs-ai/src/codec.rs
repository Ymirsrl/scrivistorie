//! Il testo di un oggetto come lo legge il modello, e le modifiche del modello come
//! suggerimenti della fase 9 (vedi docs/ai-piano.md, §3 e decisione D12).
//!
//! **Lettura.** Ogni blocco porta un id breve (`b1`, `b2`…), gli oggetti `o1`…, i riferimenti
//! `r1`…: il modello non vede mai gli UUID né le impronte. Il [`Registro`] del dialogo ricorda
//! a che cosa corrisponde ogni id breve e il blocco com'era quando il modello l'ha letto: è
//! quella la base della proposta, non ciò che dichiara il modello. Lo stesso blocco riletto
//! tiene il suo id breve.
//!
//! ```text
//! === oggetto o1 · scena · «Il rifugio» ===
//! campi:
//!   luogo: Rifugio
//! testo:
//! [b1] Anna entrò nel **rifugio**. Fuori [[r1|Mario]] aspettava.
//! [b2] ## Arrivo
//! [b3] ***
//! [b4 · sola lettura · elenco] uno · due
//! === fine o1 ===
//! ```
//!
//! **Formato del testo.** Un blocco per riga: `#`…`######` e uno spazio per i titoli, `***`
//! per il cambio di scena, altrimenti un paragrafo. In linea: `**grassetto**`, `*corsivo*`,
//! `~~barrato~~`, `` `codice` ``, `[testo](indirizzo)`, `<u>`, `<sup>`, `<sub>`, `<mark>`,
//! `<br>` per andare a capo nel paragrafo, `[[r1|…]]` per un riferimento già presente. I
//! caratteri speciali si scrivono con `\` davanti. Elenchi, citazioni, immagini e blocchi con
//! contenuto che il formato non rappresenta sono di **sola lettura**: si possono eliminare, ma
//! non riscrivere, così niente si perde nella conversione.
//!
//! **Modifiche.** Il modello manda una lista di [`ModificaAi`] (modifica, elimina, inserisci)
//! su un oggetto; [`proposte`] le controlla e le trasforma in `NewProposal` per
//! `Core::suggest`. Gli errori ([`ErroreCodec`]) sono scritti per il modello, che li riceve e
//! può correggersi.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use cs_core::{NewProposal, ProposalKind};
use cs_model::{
    plain_text, Block, BlockHash, BlockKind, Mark, Object, RefSegment, Segment, TextSegment, Uuid,
};
use serde::{Deserialize, Serialize};

/// An entry of the registry of the short ids, saved with the dialogue.
///
/// The registry entries are what let the model refer to objects, spaces, blocks and
/// references with short ids (`o1`, `b1`, `r1`) instead of UUIDs, and what pins the
/// proposals to the blocks as they were read. They are serialized (as `genere`) so the
/// registry can be rebuilt when the dialogue is re-read from disk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "genere", rename_all = "snake_case")]
pub enum VoceRegistro {
    /// An object; `spazio` is present when it was read in another space.
    Oggetto {
        breve: String,
        id: Uuid,
        /// The space, if it is not that of the dialogue (reads in other spaces).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spazio: Option<Uuid>,
    },
    /// A space (reads across all the spaces).
    Spazio {
        breve: String,
        id: Uuid,
    },
    /// A top-level block as it was at reading: the registry keeps the block and its hash so
    /// the proposals are based on what the model read, not on what it declares.
    Blocco {
        breve: String,
        oggetto: Uuid,
        blocco: Block,
        impronta: BlockHash,
        modificabile: bool,
    },
    /// A reference to another object, as it was at reading.
    Riferimento {
        breve: String,
        segmento: RefSegment,
    },
}

/// The in-memory value of a block entry of the registry: the block as it was read, with the
/// object it belongs to and whether it can be rewritten.
#[derive(Debug, Clone, PartialEq)]
struct VoceBlocco {
    /// The object the block belongs to.
    oggetto: Uuid,
    /// The block as it was read from the object.
    blocco: Block,
    /// The hash of the block at reading: the base of any proposal over it.
    impronta: BlockHash,
    /// Whether the block can be rewritten (see `modificabile`).
    modificabile: bool,
}

/// The short ids of a dialogue: the correspondence between the `o1`/`s2`/`b3`/`r4` ids the
/// model sees and the real objects, spaces, blocks and references.
///
/// It grows as objects are read (the new entries are returned to be saved with the
/// dialogue); reading the same block again reuses its short id. It is rebuilt from the saved
/// entries when the dialogue is re-read from disk.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Registro {
    /// Short id → object.
    oggetti: BTreeMap<String, Uuid>,
    /// The space of the objects that are not in that of the dialogue (reads in other spaces).
    spazi_oggetti: HashMap<Uuid, Uuid>,
    /// Short id → space.
    spazi: BTreeMap<String, Uuid>,
    /// Short id → the block read.
    blocchi: BTreeMap<String, VoceBlocco>,
    /// Short id → reference.
    riferimenti: BTreeMap<String, RefSegment>,
    /// UUID of an object, space or block → its short id.
    brevi: HashMap<Uuid, String>,
    /// Reference (in JSON form, see `rif_key`) → its short id.
    brevi_rif: HashMap<String, String>,
}

impl Registro {
    /// Applies a registry entry to this registry: used both while reading and when re-reading
    /// the dialogue from disk (the saved entries).
    pub fn aggiungi(&mut self, v: VoceRegistro) {
        match v {
            VoceRegistro::Oggetto { breve, id, spazio } => {
                self.brevi.insert(id, breve.clone());
                self.oggetti.insert(breve, id);
                if let Some(s) = spazio {
                    self.spazi_oggetti.insert(id, s);
                }
            }
            VoceRegistro::Spazio { breve, id } => {
                self.brevi.insert(id, breve.clone());
                self.spazi.insert(breve, id);
            }
            VoceRegistro::Blocco { breve, oggetto, blocco, impronta, modificabile } => {
                self.brevi.insert(blocco.id, breve.clone());
                self.blocchi.insert(breve, VoceBlocco { oggetto, blocco, impronta, modificabile });
            }
            VoceRegistro::Riferimento { breve, segmento } => {
                self.brevi_rif.insert(rif_key(&segmento), breve.clone());
                self.riferimenti.insert(breve, segmento);
            }
        }
    }

    /// The object of a short id (`None` when the short id is not an object).
    pub fn oggetto(&self, breve: &str) -> Option<Uuid> {
        self.oggetti.get(breve).copied()
    }

    /// The blocks read, as `(short id, object, block id)`.
    ///
    /// Used by the app to show next to the text the ids the model uses, and to jump to a
    /// block quoted in a response.
    pub fn blocchi_letti(&self) -> impl Iterator<Item = (&str, Uuid, Uuid)> {
        self.blocchi.iter().map(|(b, v)| (b.as_str(), v.oggetto, v.blocco.id))
    }

    /// The block of a short id: its object and the block as it was at reading (the proposal
    /// base).
    pub fn blocco(&self, breve: &str) -> Option<(Uuid, &Block)> {
        self.blocchi.get(breve).map(|v| (v.oggetto, &v.blocco))
    }

    /// The short id of an object or block already read (`None` for one never registered).
    pub fn breve(&self, id: Uuid) -> Option<&str> {
        self.brevi.get(&id).map(String::as_str)
    }

    /// The space of an object read in another space; `None` when it was read in the space of
    /// the dialogue.
    pub fn spazio_di(&self, oggetto: Uuid) -> Option<Uuid> {
        self.spazi_oggetti.get(&oggetto).copied()
    }

    /// The space of a short id like «s2» (`None` when the short id is not a space).
    pub fn spazio(&self, breve: &str) -> Option<Uuid> {
        self.spazi.get(breve).copied()
    }

    /// The short id of an object, creating `o<n>` (and adding the entry to `nuove`) when it
    /// did not exist; `spazio` is the space of the object when it is not that of the
    /// dialogue.
    pub fn registra_oggetto(
        &mut self,
        id: Uuid,
        spazio: Option<Uuid>,
        nuove: &mut Vec<VoceRegistro>,
    ) -> String {
        if let Some(b) = self.brevi.get(&id) {
            return b.clone();
        }
        let breve = format!("o{}", self.oggetti.len() + 1);
        self.registra(VoceRegistro::Oggetto { breve: breve.clone(), id, spazio }, nuove);
        breve
    }

    /// The short id of a space, creating `s<n>` (and adding the entry to `nuove`) when it did
    /// not exist.
    pub fn registra_spazio(&mut self, id: Uuid, nuove: &mut Vec<VoceRegistro>) -> String {
        if let Some(b) = self.brevi.get(&id) {
            return b.clone();
        }
        let breve = format!("s{}", self.spazi.len() + 1);
        self.registra(VoceRegistro::Spazio { breve: breve.clone(), id }, nuove);
        breve
    }

    /// Adds an entry both to this registry and to the list of the new ones to save with the
    /// dialogue.
    fn registra(&mut self, v: VoceRegistro, nuove: &mut Vec<VoceRegistro>) {
        self.aggiungi(v.clone());
        nuove.push(v);
    }

    /// The short id of an object of the dialogue's own space (see `registra_oggetto`).
    fn id_oggetto(&mut self, id: Uuid, nuove: &mut Vec<VoceRegistro>) -> String {
        self.registra_oggetto(id, None, nuove)
    }

    /// The short id of a block: the existing one when the block was already read, a new
    /// `b<n>` otherwise. A new entry is saved for a new block and for one that has changed
    /// since the last reading (its hash differs).
    fn id_blocco(
        &mut self,
        oggetto: Uuid,
        b: &Block,
        modificabile: bool,
        nuove: &mut Vec<VoceRegistro>,
    ) -> String {
        let impronta = b.hash();
        let breve = match self.brevi.get(&b.id) {
            Some(x) => {
                // Già letto e non cambiato: niente di nuovo da salvare.
                if self.blocchi.get(x).is_some_and(|v| v.impronta == impronta) {
                    return x.clone();
                }
                x.clone()
            }
            None => format!("b{}", self.blocchi.len() + 1),
        };
        self.registra(
            VoceRegistro::Blocco { breve: breve.clone(), oggetto, blocco: b.clone(), impronta, modificabile },
            nuove,
        );
        breve
    }

    /// The short id of a reference: the existing one for a reference already seen (its JSON
    /// form), a new `r<n>` otherwise.
    fn id_rif(&mut self, r: &RefSegment, nuove: &mut Vec<VoceRegistro>) -> String {
        if let Some(b) = self.brevi_rif.get(&rif_key(r)) {
            return b.clone();
        }
        let breve = format!("r{}", self.riferimenti.len() + 1);
        self.registra(VoceRegistro::Riferimento { breve: breve.clone(), segmento: r.clone() }, nuove);
        breve
    }
}

/// The JSON form of a reference, used as its registry key: two identical references share a
/// short id even across readings.
fn rif_key(r: &RefSegment) -> String {
    serde_json::to_string(r).unwrap_or_default()
}

/// An error to send back to the model: the text is written for the model, which receives it
/// and can correct itself.
///
/// It is a newtype over the message string; display and `Error` show the message as-is.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ErroreCodec(pub String);

/// Builds an `ErroreCodec` error from a message, as the early-return helper of the codec
/// functions.
fn err<T>(s: impl Into<String>) -> Result<T, ErroreCodec> {
    Err(ErroreCodec(s.into()))
}

/// The text read for the model and the new registry entries, to save with the dialogue.
#[derive(Debug, Clone, PartialEq)]
pub struct Lettura {
    /// The text of the object for the model (see the module documentation for the format).
    pub testo: String,
    /// The new entries of the registry produced by this reading.
    pub voci: Vec<VoceRegistro>,
}

/// The header lines at the top of the reading of an object: the type and the fields to show,
/// resolved by whoever knows the schema.
#[derive(Debug, Clone, Default)]
pub struct Intestazione {
    /// The name of the type (`"scena"`).
    pub tipo: String,
    /// The title of the object.
    pub titolo: String,
    /// The fields to show: name and value, already written out.
    pub campi: Vec<(String, String)>,
}

/// The text of an object for the model: header line (`=== oggetto o1 … ===`), the fields,
/// then the text of the body blocks with their short ids.
///
/// Blocks that cannot be rewritten are shown as «sola lettura» with a preview. It mutates
/// `reg` with the entries of the object and of its blocks, and returns them as `Lettura::voci`.
pub fn leggi_oggetto(reg: &mut Registro, o: &Object, int: &Intestazione) -> Lettura {
    let mut nuove = Vec::new();
    let ob = reg.id_oggetto(o.id, &mut nuove);
    let mut t = format!("=== oggetto {ob} · {} · «{}» ===\n", int.tipo, int.titolo);
    if !int.campi.is_empty() {
        t.push_str("campi:\n");
        for (k, v) in &int.campi {
            let _ = writeln!(t, "  {k}: {}", v.replace('\n', " "));
        }
    }
    match &o.body {
        None => t.push_str("(nessun testo)\n"),
        Some(body) if body.is_empty() => t.push_str("testo:\n(vuoto)\n"),
        Some(body) => {
            t.push_str("testo:\n");
            for b in body {
                t.push_str(&riga_blocco(reg, o.id, b, &mut nuove));
                t.push('\n');
            }
        }
    }
    let _ = writeln!(t, "=== fine {ob} ===");
    Lettura { testo: t, voci: nuove }
}

/// Whether the block can be rewritten without losing anything: a paragraph, heading or scene
/// break whose inline content is fully representable in the model's text format.
///
/// Lists, quotes, images, tables and any unknown or `Other` content are read-only: they can
/// be deleted but not rewritten, so nothing is lost in the conversion.
fn modificabile(b: &Block) -> bool {
    let inline_ok = |c: &[Segment]| {
        c.iter().all(|s| match s {
            Segment::Text(t) => t.marks.iter().all(|m| !matches!(m, Mark::Other(_))),
            Segment::Ref(_) => true,
            Segment::Other(_) => false,
        })
    };
    match &b.kind {
        BlockKind::Paragraph { content } => inline_ok(content),
        BlockKind::Heading { level, content } => (1..=6).contains(level) && inline_ok(content),
        BlockKind::SceneBreak => true,
        _ => false,
    }
}

/// The line of a block in the reading text: `[id] …`, with a «sola lettura» note and a
/// preview when the block cannot be rewritten.
///
/// It registers the block (see `Registro::id_blocco`) and writes the content in the model
/// format (headings with `#`, `***` for a scene break); a paragraph starting with `#` is
/// escaped so it is not read back as a heading.
fn riga_blocco(reg: &mut Registro, oggetto: Uuid, b: &Block, nuove: &mut Vec<VoceRegistro>) -> String {
    let m = modificabile(b);
    let id = reg.id_blocco(oggetto, b, m, nuove);
    if !m {
        let (nome, anteprima) = match &b.kind {
            BlockKind::List { items, .. } => {
                ("elenco", items.iter().map(|i| plain_text(&i.content)).collect::<Vec<_>>().join(" · "))
            }
            BlockKind::Quote { children } => {
                ("citazione", children.iter().map(testo_piano).collect::<Vec<_>>().join(" / "))
            }
            BlockKind::Image(img) => ("immagine", plain_text(&img.caption)),
            BlockKind::Table(t) => (
                "tabella",
                t.rows
                    .iter()
                    .map(|r| r.iter().map(|c| plain_text(&c.content)).collect::<Vec<_>>().join(" | "))
                    .collect::<Vec<_>>()
                    .join(" / "),
            ),
            BlockKind::Unknown { type_name, .. } => (type_name.as_str(), String::new()),
            _ => ("formato non rappresentabile", testo_piano(b)),
        };
        return format!("[{id} · sola lettura · {nome}] {}", anteprima.replace('\n', " "));
    }
    match &b.kind {
        BlockKind::Paragraph { content } => {
            let mut s = scrivi_inline(reg, content, nuove);
            if s.starts_with('#') {
                s.insert(0, '\\');
            }
            format!("[{id}] {s}")
        }
        BlockKind::Heading { level, content } => {
            format!("[{id}] {} {}", "#".repeat(*level as usize), scrivi_inline(reg, content, nuove))
        }
        BlockKind::SceneBreak => format!("[{id}] ***"),
        _ => unreachable!("controllato da modificabile"),
    }
}

/// The plain text of a block, joined from its content across quotes and children: used for
/// the read-only previews.
fn testo_piano(b: &Block) -> String {
    let mut out = Vec::new();
    b.walk(&mut |_, c| {
        if let Some(c) = c {
            out.push(plain_text(c));
        }
    });
    out.join(" / ")
}

// --- formattazione in linea --------------------------------------------------------

/// The simple marks with their open and close text, indexed by `semplice` and in the order in
/// which they open.
const SEMPLICI: [(&str, &str); 7] = [
    ("**", "**"),
    ("*", "*"),
    ("~~", "~~"),
    ("<u>", "</u>"),
    ("<sup>", "</sup>"),
    ("<sub>", "</sub>"),
    ("<mark>", "</mark>"),
];

/// The index in `SEMPLICI` of the open/close pair of a simple mark, if it has one: `None`
/// for the marks that are not written as a pair (code, links…).
fn semplice(m: &Mark) -> Option<usize> {
    Some(match m {
        Mark::Strong => 0,
        Mark::Em => 1,
        Mark::Strike => 2,
        Mark::Underline => 3,
        Mark::Superscript => 4,
        Mark::Subscript => 5,
        Mark::Highlight => 6,
        _ => return None,
    })
}

/// The href of the `Link` mark of a segment, if the segment has one (the first link mark
/// found in its marks).
fn link_of(s: &Segment) -> Option<&str> {
    match s {
        Segment::Text(t) => t.marks.iter().find_map(|m| match m {
            Mark::Link { href } => Some(href.as_str()),
            _ => None,
        }),
        _ => None,
    }
}

/// Writes inline content to the model's text, grouping the consecutive segments that share a
/// link into one `[text](href)` and writing the others in a run.
fn scrivi_inline(reg: &mut Registro, content: &[Segment], nuove: &mut Vec<VoceRegistro>) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < content.len() {
        let href = link_of(&content[i]).map(str::to_string);
        let mut j = i + 1;
        while j < content.len() && link_of(&content[j]).map(str::to_string) == href {
            j += 1;
        }
        match href {
            Some(h) => {
                out.push('[');
                scrivi_segmenti(reg, &content[i..j], &mut out, nuove);
                let h = h.replace(' ', "%20").replace(')', "%29").replace('(', "%28");
                let _ = write!(out, "]({h})");
            }
            None => scrivi_segmenti(reg, &content[i..j], &mut out, nuove),
        }
        i = j;
    }
    out
}

/// Writes a run of segments (all with the same link or none) to `out`, keeping the marks
/// balanced: only the marks no longer wanted are closed (from the last opened) and only the
/// missing ones opened, because `*` and `**` side by side would be read in another way.
fn scrivi_segmenti(reg: &mut Registro, segs: &[Segment], out: &mut String, nuove: &mut Vec<VoceRegistro>) {
    let mut aperti: Vec<usize> = Vec::new();
    for s in segs {
        match s {
            Segment::Text(t) => {
                let mut voluti: Vec<usize> = t.marks.iter().filter_map(semplice).collect();
                voluti.sort_unstable();
                // Si chiudono (dall'ultimo aperto) solo i mark non più voluti, senza chiudere e
                // riaprire gli altri: `*` e `**` attaccati si leggerebbero in un altro modo.
                for k in (0..aperti.len()).rev() {
                    if !voluti.contains(&aperti[k]) {
                        out.push_str(SEMPLICI[aperti.remove(k)].1);
                    }
                }
                for m in voluti {
                    if !aperti.contains(&m) {
                        out.push_str(SEMPLICI[m].0);
                        aperti.push(m);
                    }
                }
                if t.marks.contains(&Mark::Code) {
                    out.push_str(&codice(&t.text));
                } else {
                    escape(&t.text, out);
                }
            }
            Segment::Ref(r) => {
                let id = reg.id_rif(r, nuove);
                let _ = write!(out, "[[{id}|{}]]", r.anchor.replace("]]", "] ]").replace('\n', " "));
            }
            Segment::Other(_) => {}
        }
    }
    while let Some(m) = aperti.pop() {
        out.push_str(SEMPLICI[m].1);
    }
}

/// Writes text to `out`, escaping the special characters of the model's format (`` \ ` * [
/// ] ~ < ``) with a leading `\`; newlines become `<br>`.
fn escape(t: &str, out: &mut String) {
    for c in t.chars() {
        match c {
            '\\' | '*' | '`' | '[' | ']' | '~' | '<' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str("<br>"),
            c => out.push(c),
        }
    }
}

/// Writes code inside backticks, choosing a fence long enough that the content (up to its
/// longest run of backticks) never closes it.
///
/// Code that starts or ends with a backtick, or both starts and ends with a space (without
/// being all spaces), is padded with a space on each side: the reader removes it.
fn codice(t: &str) -> String {
    let mut run = 0;
    let mut max = 0;
    for c in t.chars() {
        if c == '`' {
            run += 1;
            max = max.max(run);
        } else {
            run = 0;
        }
    }
    let fence = "`".repeat(max + 1);
    if t.starts_with('`')
        || t.ends_with('`')
        || (t.starts_with(' ') && t.ends_with(' ') && !t.trim().is_empty())
    {
        format!("{fence} {t} {fence}")
    } else {
        format!("{fence}{t}{fence}")
    }
}

/// Parses the inline model text into segments, toggling the simple marks, code, links and
/// the `<br>`/`<u>`-style tags. `base` are the marks already active (inside a link).
///
/// The text is scanned left to right: `\x` writes `x` literally, `**`/`*`/`~~` toggle the
/// marks, a backtick run opens and closes code, `[[r1|…]]` maps to the registered
/// reference, `[text](href)` opens a link (parsing its text with the link's mark active). It
/// returns the segments, or an `ErroreCodec` for a reference that was not registered.
fn leggi_inline(reg: &Registro, s: &str, base: &[Mark]) -> Result<Vec<Segment>, ErroreCodec> {
    let c: Vec<char> = s.chars().collect();
    let mut out: Vec<Segment> = Vec::new();
    let mut cur = String::new();
    let mut attivi: Vec<Mark> = base.to_vec();
    let starts = |i: usize, p: &str| p.chars().enumerate().all(|(k, ch)| c.get(i + k) == Some(&ch));
    let flush = |cur: &mut String, out: &mut Vec<Segment>, attivi: &[Mark]| {
        if !cur.is_empty() {
            out.push(Segment::Text(TextSegment { text: std::mem::take(cur), marks: attivi.to_vec() }));
        }
    };
    let toggle = |attivi: &mut Vec<Mark>, m: Mark| match attivi.iter().position(|x| *x == m) {
        Some(p) => {
            attivi.remove(p);
        }
        None => attivi.push(m),
    };
    let mut i = 0;
    'scan: while i < c.len() {
        let ch = c[i];
        if ch == '\\' && i + 1 < c.len() {
            cur.push(c[i + 1]);
            i += 2;
            continue;
        }
        if starts(i, "**") {
            flush(&mut cur, &mut out, &attivi);
            toggle(&mut attivi, Mark::Strong);
            i += 2;
            continue;
        }
        if ch == '*' {
            flush(&mut cur, &mut out, &attivi);
            toggle(&mut attivi, Mark::Em);
            i += 1;
            continue;
        }
        if starts(i, "~~") {
            flush(&mut cur, &mut out, &attivi);
            toggle(&mut attivi, Mark::Strike);
            i += 2;
            continue;
        }
        if ch == '`' {
            let n = c[i..].iter().take_while(|x| **x == '`').count();
            // La chiusura: una sequenza di esattamente n accenti gravi.
            let mut k = i + n;
            while k < c.len() {
                if c[k] == '`' {
                    let m = c[k..].iter().take_while(|x| **x == '`').count();
                    if m == n {
                        let mut inner: String = c[i + n..k].iter().collect();
                        if inner.len() >= 2
                            && inner.starts_with(' ')
                            && inner.ends_with(' ')
                            && !inner.trim().is_empty()
                        {
                            inner = inner[1..inner.len() - 1].to_string();
                        }
                        flush(&mut cur, &mut out, &attivi);
                        let mut marks = attivi.clone();
                        marks.push(Mark::Code);
                        out.push(Segment::Text(TextSegment { text: inner, marks }));
                        i = k + n;
                        continue 'scan;
                    }
                    k += m;
                } else {
                    k += 1;
                }
            }
            cur.extend(&c[i..i + n]);
            i += n;
            continue;
        }
        if starts(i, "[[") {
            if let Some(end) = (i + 2..c.len().saturating_sub(1)).find(|&k| c[k] == ']' && c[k + 1] == ']') {
                let inner: String = c[i + 2..end].iter().collect();
                let key = inner.split('|').next().unwrap_or("").trim();
                let Some(r) = reg.riferimenti.get(key) else {
                    return err(format!(
                        "il riferimento [[{key}]] non esiste: si possono solo tenere o togliere i riferimenti già presenti nel testo letto"
                    ));
                };
                flush(&mut cur, &mut out, &attivi);
                out.push(Segment::Ref(r.clone()));
                i = end + 2;
                continue;
            }
        }
        if ch == '[' {
            // Un link: [testo](indirizzo), con il testo che può contenere altra formattazione.
            if let Some((fine_testo, fine)) = trova_link(&c, i) {
                let testo: String = c[i + 1..fine_testo].iter().collect();
                let href: String = c[fine_testo + 2..fine].iter().collect();
                let href = href.trim().replace("%20", " ").replace("%28", "(").replace("%29", ")");
                flush(&mut cur, &mut out, &attivi);
                let mut marks = attivi.clone();
                marks.push(Mark::Link { href });
                out.extend(leggi_inline(reg, &testo, &marks)?);
                i = fine + 1;
                continue;
            }
        }
        if ch == '<' {
            for (tag, effetto) in [
                ("<br>", None),
                ("<br/>", None),
                ("<br />", None),
                ("<u>", Some((Mark::Underline, true))),
                ("</u>", Some((Mark::Underline, false))),
                ("<sup>", Some((Mark::Superscript, true))),
                ("</sup>", Some((Mark::Superscript, false))),
                ("<sub>", Some((Mark::Subscript, true))),
                ("</sub>", Some((Mark::Subscript, false))),
                ("<mark>", Some((Mark::Highlight, true))),
                ("</mark>", Some((Mark::Highlight, false))),
            ] {
                if starts(i, tag) {
                    match effetto {
                        None => cur.push('\n'),
                        Some((m, apri)) => {
                            flush(&mut cur, &mut out, &attivi);
                            attivi.retain(|x| *x != m);
                            if apri {
                                attivi.push(m);
                            }
                        }
                    }
                    i += tag.chars().count();
                    continue 'scan;
                }
            }
        }
        cur.push(ch);
        i += 1;
    }
    flush(&mut cur, &mut out, &attivi);
    Ok(out)
}

/// The end of the text (`]`) and of the address (`)`) of a link `[text](address)` that starts
/// at `i`, nesting the brackets of the text.
///
/// `None` when the shape is not a link (no `]` followed by `(`), or the address never
/// closes.
fn trova_link(c: &[char], i: usize) -> Option<(usize, usize)> {
    let mut k = i + 1;
    let mut depth = 0;
    while k < c.len() {
        match c[k] {
            '\\' => k += 1,
            '[' => depth += 1,
            ']' if depth > 0 => depth -= 1,
            ']' => {
                if c.get(k + 1) != Some(&'(') {
                    return None;
                }
                let fine = (k + 2..c.len()).find(|&j| c[j] == ')')?;
                return Some((k, fine));
            }
            _ => {}
        }
        k += 1;
    }
    None
}

/// New blocks from model-format texts (paragraphs separated by a blank line, also inside a
/// single text), for the text of a new element.
///
/// Each split part becomes a block (heading, scene break or paragraph); the errors of the
/// inline parsing are returned as `ErroreCodec`.
pub fn blocchi_nuovi(reg: &Registro, testi: &[String]) -> Result<Vec<Block>, ErroreCodec> {
    testi.iter().flat_map(|t| parti(t)).map(|t| blocco_da_testo(reg, &t, None)).collect()
}

/// A block from the text of a line, keeping `id` when given (a modified block) or creating a
/// new one: `***`/`* * *`/`---` is a scene break, a `#`-prefixed line a heading, otherwise a
/// paragraph.
///
/// The resulting block is normalized.
fn blocco_da_testo(reg: &Registro, testo: &str, id: Option<Uuid>) -> Result<Block, ErroreCodec> {
    let t = testo.trim();
    let kind = if matches!(t, "***" | "* * *" | "---") {
        BlockKind::SceneBreak
    } else if let Some((level, rest)) = titolo(t) {
        BlockKind::Heading { level, content: leggi_inline(reg, rest, &[])? }
    } else {
        BlockKind::Paragraph { content: leggi_inline(reg, t, &[])? }
    };
    let mut b = Block { id: id.unwrap_or_else(cs_model::new_id), kind };
    b.normalize();
    Ok(b)
}

/// The heading level (1–6) and content of a line starting with `#` followed by a space, if
/// it is a heading; otherwise `None`.
fn titolo(t: &str) -> Option<(u8, &str)> {
    let n = t.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&n) && t[n..].starts_with(' ') {
        Some((n as u8, t[n + 1..].trim()))
    } else {
        None
    }
}

/// The blocks of a model text: the lines separated by a blank line; inside a block the lines
/// are joined with a space, so a simple newline does not split the paragraph (`<br>` is the
/// only real line break inside a block).
fn parti(testo: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    for l in testo.lines() {
        if l.trim().is_empty() {
            if !cur.is_empty() {
                out.push(cur.join(" "));
                cur.clear();
            }
        } else {
            cur.push(l.trim());
        }
    }
    if !cur.is_empty() {
        out.push(cur.join(" "));
    }
    out
}

// --- modifiche del modello ----------------------------------------------------------

/// An edit as the model sends it (the arguments of the `proponi_modifica` tool).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "azione", rename_all = "snake_case")]
pub enum ModificaAi {
    /// Rewrites a block. Several paragraphs separated by a blank line: the first replaces the
    /// block, the others are inserted after it.
    Modifica { blocco: String, testo: String },
    /// Removes a block.
    Elimina { blocco: String },
    /// New blocks after a block (at the beginning when `dopo` is missing or is "inizio").
    Inserisci {
        /// The short id of the block the new ones come after; `None` for the beginning.
        #[serde(default)]
        dopo: Option<String>,
        /// The texts of the new blocks.
        testi: Vec<String>,
    },
}

/// The proposals ready for `Core::suggest`, and the notes for the model (the edits that
/// changed nothing).
#[derive(Debug, Clone)]
pub struct Proposte {
    /// The object the proposals apply to.
    pub oggetto: Uuid,
    /// The built proposals, in the order of the edits.
    pub proposte: Vec<NewProposal>,
    /// Notes for the model: the edits that were no-ops, with the short ids involved.
    pub note: Vec<String>,
}

/// Checks the model's edits on a read object and turns them into `NewProposal`s for
/// `Core::suggest`.
///
/// The object must have been read (its short id in `reg`); every block id must exist and
/// belong to that object, and a block can be rewritten or deleted only once. A rewritten block is based on the block and the
/// hash read (not on what the model declares); an edit that changes nothing produces a note
/// instead of a proposal; the insertions after the same block are merged in one proposal.
/// The errors are written for the model.
pub fn proposte(reg: &Registro, oggetto: &str, modifiche: &[ModificaAi]) -> Result<Proposte, ErroreCodec> {
    let Some(oid) = reg.oggetto(oggetto) else {
        return err(format!("l'oggetto {oggetto} non è stato letto: leggilo prima di proporre modifiche"));
    };
    let blocco = |b: &str| -> Result<&VoceBlocco, ErroreCodec> {
        match reg.blocchi.get(b) {
            None => err(format!("il blocco {b} non esiste: usa gli id tra parentesi quadre del testo letto")),
            Some(v) if v.oggetto != oid => err(format!("il blocco {b} non appartiene a {oggetto}")),
            Some(v) => Ok(v),
        }
    };
    let mut out: Vec<NewProposal> = Vec::new();
    let mut note = Vec::new();
    let mut usati: Vec<String> = Vec::new();
    let mut usa = |b: &str| -> Result<(), ErroreCodec> {
        if usati.iter().any(|x| x == b) {
            return err(format!("il blocco {b} compare in più modifiche: mettile in una sola"));
        }
        usati.push(b.to_string());
        Ok(())
    };
    // Gli inserimenti dopo lo stesso blocco vanno in una proposta sola, nell'ordine dato.
    let inserisci = |out: &mut Vec<NewProposal>, dopo: Option<Uuid>, nuovi: Vec<Block>| {
        if let Some(p) =
            out.iter_mut().find(|p| p.azione == ProposalKind::Inserimento && p.dopo_il_blocco == dopo)
        {
            p.nuovi.extend(nuovi);
        } else {
            out.push(NewProposal {
                azione: ProposalKind::Inserimento,
                blocco: None,
                base: None,
                prima: None,
                dopo: None,
                nuovi,
                dopo_il_blocco: dopo,
                ..Default::default()
            });
        }
    };
    for m in modifiche {
        match m {
            ModificaAi::Modifica { blocco: b, testo } => {
                usa(b)?;
                let v = blocco(b)?;
                if !v.modificabile {
                    return err(format!("il blocco {b} è di sola lettura: si può eliminare, non riscrivere"));
                }
                let parti = parti(testo);
                let Some((prima_parte, resto)) = parti.split_first() else {
                    return err(format!("il testo per {b} è vuoto: per togliere il blocco usa \"elimina\""));
                };
                let nuovo = blocco_da_testo(reg, prima_parte, Some(v.blocco.id))?;
                if nuovo.hash() == v.impronta {
                    note.push(format!("{b}: il testo proposto è uguale a quello attuale, nessuna modifica"));
                } else {
                    out.push(NewProposal {
                        azione: ProposalKind::Modifica,
                        blocco: Some(v.blocco.id),
                        base: Some(v.impronta),
                        prima: Some(v.blocco.clone()),
                        dopo: Some(nuovo),
                        nuovi: Vec::new(),
                        dopo_il_blocco: None,
                        ..Default::default()
                    });
                }
                if !resto.is_empty() {
                    let nuovi =
                        resto.iter().map(|t| blocco_da_testo(reg, t, None)).collect::<Result<Vec<_>, _>>()?;
                    inserisci(&mut out, Some(v.blocco.id), nuovi);
                }
            }
            ModificaAi::Elimina { blocco: b } => {
                usa(b)?;
                let v = blocco(b)?;
                out.push(NewProposal {
                    azione: ProposalKind::Eliminazione,
                    blocco: Some(v.blocco.id),
                    base: Some(v.impronta),
                    prima: Some(v.blocco.clone()),
                    dopo: None,
                    nuovi: Vec::new(),
                    dopo_il_blocco: None,
                    ..Default::default()
                });
            }
            ModificaAi::Inserisci { dopo, testi } => {
                let dopo = match dopo.as_deref().map(str::trim) {
                    None | Some("") | Some("inizio") => None,
                    Some(b) => Some(blocco(b)?.blocco.id),
                };
                let nuovi = testi
                    .iter()
                    .flat_map(|t| parti(t))
                    .map(|t| blocco_da_testo(reg, &t, None))
                    .collect::<Result<Vec<_>, _>>()?;
                if nuovi.is_empty() {
                    return err("niente da inserire: \"testi\" è vuoto");
                }
                inserisci(&mut out, dopo, nuovi);
            }
        }
    }
    Ok(Proposte { oggetto: oid, proposte: out, note })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_model::RefDisplay;

    /// A text segment with marks, for tests.
    fn t(s: &str, marks: Vec<Mark>) -> Segment {
        Segment::marked(s, marks)
    }

    /// A normalized block, for tests.
    fn norm(b: Block) -> Block {
        let mut b = b;
        b.normalize();
        b
    }

    /// A reference segment, for tests.
    fn rif() -> RefSegment {
        RefSegment { target: cs_model::new_id(), anchor: "Mario".into(), display: RefDisplay::Static }
    }

    /// Writes and re-reads some content: it must come back equal.
    fn andata_e_ritorno(content: Vec<Segment>) {
        let b = norm(Block::paragraph(content));
        let mut reg = Registro::default();
        let mut nuove = Vec::new();
        let BlockKind::Paragraph { content } = &b.kind else { unreachable!() };
        let s = scrivi_inline(&mut reg, content, &mut nuove);
        let back = blocco_da_testo(&reg, &s, Some(b.id)).unwrap();
        assert_eq!(back, b, "testo: {s}");
        assert_eq!(back.hash(), b.hash());
    }

    /// Test: formatting survives a write/read round-trip.
    #[test]
    fn formattazione_andata_e_ritorno() {
        andata_e_ritorno(vec![Segment::text("Anna entrò nel rifugio.")]);
        andata_e_ritorno(vec![
            Segment::text("Il "),
            t("fuoco", vec![Mark::Strong]),
            t(" era ", vec![Mark::Strong, Mark::Em]),
            t("spento", vec![Mark::Em]),
            Segment::text(". "),
            t("Via", vec![Mark::Strike, Mark::Underline]),
            Segment::text(" H"),
            t("2", vec![Mark::Subscript]),
            Segment::text("O e x"),
            t("2", vec![Mark::Superscript]),
            Segment::text(" "),
            t("evidenziato", vec![Mark::Highlight]),
        ]);
        // Caratteri speciali, a capo, codice con accenti gravi.
        andata_e_ritorno(vec![
            Segment::text("Due * stelle, [quadre], ~tilde, <tag>, \\barra\ne a capo "),
            t("let `x` = 1", vec![Mark::Code]),
            Segment::text(" e "),
            t("`", vec![Mark::Code, Mark::Strong]),
        ]);
        // Link con formattazione dentro e accanto.
        andata_e_ritorno(vec![
            t("Vedi ", vec![Mark::Strong]),
            t("la ", vec![Mark::Strong, Mark::Link { href: "https://esempio.it/a b(c)".into() }]),
            t("mappa", vec![Mark::Link { href: "https://esempio.it/a b(c)".into() }]),
            Segment::text(" qui."),
        ]);
    }

    /// Test: existing references are kept and invented ones are rejected.
    #[test]
    fn riferimenti_tenuti_e_inventati() {
        let r = rif();
        let b = norm(Block::paragraph(vec![
            Segment::text("Fuori "),
            Segment::Ref(r.clone()),
            Segment::text(" aspettava."),
        ]));
        let mut reg = Registro::default();
        let mut nuove = Vec::new();
        let BlockKind::Paragraph { content } = &b.kind else { unreachable!() };
        let s = scrivi_inline(&mut reg, content, &mut nuove);
        assert_eq!(s, "Fuori [[r1|Mario]] aspettava.");
        assert_eq!(blocco_da_testo(&reg, &s, Some(b.id)).unwrap(), b);
        // Il modello cambia l'ancora: il riferimento resta quello originale.
        assert_eq!(blocco_da_testo(&reg, "Fuori [[r1|Marietto]] aspettava.", Some(b.id)).unwrap(), b);
        let e = blocco_da_testo(&reg, "Fuori [[r7|Luigi]] aspettava.", None).unwrap_err();
        assert!(e.0.contains("r7"), "{e}");
    }

    /// Test: headings, scene breaks and paragraphs starting with `#`.
    #[test]
    fn titoli_scene_e_paragrafi_con_cancelletto() {
        let reg = Registro::default();
        let h = blocco_da_testo(&reg, "## Arrivo", None).unwrap();
        assert!(matches!(h.kind, BlockKind::Heading { level: 2, .. }));
        assert_eq!(blocco_da_testo(&reg, "***", None).unwrap().kind, BlockKind::SceneBreak);
        // Un paragrafo che comincia con # si scrive con \ e torna paragrafo.
        let p = norm(Block::paragraph(vec![Segment::text("#hashtag e ***")]));
        let mut reg = Registro::default();
        let mut nuove = Vec::new();
        let line = riga_blocco(&mut reg, cs_model::new_id(), &p, &mut nuove);
        assert_eq!(line, r"[b1] \#hashtag e \*\*\*");
        assert_eq!(blocco_da_testo(&reg, &line[5..], Some(p.id)).unwrap(), p);
    }

    /// An example scene object, for tests.
    fn oggetto() -> Object {
        let mut o = Object::with_body("scena");
        o.body = Some(vec![
            norm(Block::paragraph(vec![Segment::text("Anna entrò nel rifugio.")])),
            norm(Block::heading(2, vec![Segment::text("Arrivo")])),
            norm(Block::new(BlockKind::SceneBreak)),
            norm(Block::new(BlockKind::List {
                ordered: false,
                items: vec![cs_model::ListItem {
                    id: cs_model::new_id(),
                    content: vec![Segment::text("uno")],
                    children: vec![],
                }],
            })),
            norm(Block::paragraph(vec![Segment::text("Il fuoco era spento.")])),
        ]);
        o
    }

    /// An example header (type, title, fields), for tests.
    fn intestazione() -> Intestazione {
        Intestazione {
            tipo: "scena".into(),
            titolo: "Il rifugio".into(),
            campi: vec![("luogo".into(), "Rifugio".into())],
        }
    }

    /// Test: reading an object produces the expected text and registry entries.
    #[test]
    fn lettura_di_un_oggetto_e_registro() {
        let o = oggetto();
        let mut reg = Registro::default();
        let l = leggi_oggetto(&mut reg, &o, &intestazione());
        assert_eq!(
            l.testo,
            "=== oggetto o1 · scena · «Il rifugio» ===\ncampi:\n  luogo: Rifugio\ntesto:\n\
             [b1] Anna entrò nel rifugio.\n[b2] ## Arrivo\n[b3] ***\n[b4 · sola lettura · elenco] uno\n\
             [b5] Il fuoco era spento.\n=== fine o1 ===\n"
        );
        assert_eq!(l.voci.len(), 6);
        // Riletto senza cambiamenti: stessi id, niente di nuovo da salvare.
        let l2 = leggi_oggetto(&mut reg, &o, &intestazione());
        assert_eq!(l2.testo, l.testo);
        assert!(l2.voci.is_empty());
        // Il registro si ricostruisce dalle voci salvate.
        let mut r2 = Registro::default();
        l.voci.iter().cloned().for_each(|v| r2.aggiungi(v));
        assert_eq!(r2, reg);
        // Un blocco cambiato riletto tiene il suo id e aggiorna la base.
        let mut o2 = o.clone();
        o2.body.as_mut().unwrap()[0] = norm(Block {
            id: o.body.as_ref().unwrap()[0].id,
            kind: BlockKind::Paragraph { content: vec![Segment::text("Anna entrò.")] },
        });
        let l3 = leggi_oggetto(&mut reg, &o2, &intestazione());
        assert!(l3.testo.contains("[b1] Anna entrò.\n"));
        assert_eq!(l3.voci.len(), 1);
    }

    /// Test: model edits become proposals, with notes for no-op edits and errors for the model.
    #[test]
    fn modifiche_del_modello_in_proposte() {
        let o = oggetto();
        let body = o.body.clone().unwrap();
        let mut reg = Registro::default();
        leggi_oggetto(&mut reg, &o, &intestazione());
        let m = |v: serde_json::Value| -> Vec<ModificaAi> { serde_json::from_value(v).unwrap() };
        let p = proposte(
            &reg,
            "o1",
            &m(serde_json::json!([
                { "azione": "modifica", "blocco": "b1", "testo": "Anna entrò **piano** nel rifugio.\n\nFuori nevicava." },
                { "azione": "modifica", "blocco": "b2", "testo": "## Arrivo" },
                { "azione": "elimina", "blocco": "b4" },
                { "azione": "inserisci", "testi": ["# Capitolo primo"] },
                { "azione": "inserisci", "dopo": "b5", "testi": ["Mario non c'era.", "Nessuno."] }
            ])),
        )
        .unwrap();
        assert_eq!(p.oggetto, o.id);
        assert_eq!(p.note.len(), 1, "b2 non cambia: {:?}", p.note);
        let kinds: Vec<_> = p.proposte.iter().map(|x| x.azione).collect();
        use ProposalKind::*;
        assert_eq!(kinds, vec![Modifica, Inserimento, Eliminazione, Inserimento, Inserimento]);
        let modifica = &p.proposte[0];
        assert_eq!(modifica.blocco, Some(body[0].id));
        assert_eq!(modifica.base, Some(body[0].hash()), "la base è quella letta dal server");
        assert_eq!(modifica.dopo.as_ref().unwrap().id, body[0].id);
        assert_eq!(p.proposte[1].dopo_il_blocco, Some(body[0].id));
        assert_eq!(
            plain_text(match &p.proposte[1].nuovi[0].kind {
                BlockKind::Paragraph { content } => content,
                _ => unreachable!(),
            }),
            "Fuori nevicava."
        );
        assert_eq!(p.proposte[3].dopo_il_blocco, None, "all'inizio");
        assert_eq!(p.proposte[4].nuovi.len(), 2);

        // Errori per il modello.
        let e = |v| proposte(&reg, "o1", &m(v)).unwrap_err().0;
        assert!(e(serde_json::json!([{ "azione": "modifica", "blocco": "b9", "testo": "x" }])).contains("b9"));
        assert!(e(serde_json::json!([{ "azione": "modifica", "blocco": "b4", "testo": "x" }]))
            .contains("sola lettura"));
        assert!(e(serde_json::json!([{ "azione": "modifica", "blocco": "b1", "testo": "  " }]))
            .contains("elimina"));
        assert!(e(serde_json::json!([
            { "azione": "modifica", "blocco": "b1", "testo": "x" },
            { "azione": "elimina", "blocco": "b1" }
        ]))
        .contains("più modifiche"));
        assert!(proposte(&reg, "o2", &[]).unwrap_err().0.contains("non è stato letto"));
    }
}
