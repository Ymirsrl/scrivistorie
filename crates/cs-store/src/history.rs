//! La cronologia degli oggetti: revisioni e versioni dei blocchi, accanto agli oggetti.
//!
//! ```text
//! spaces/<space>/history/<id>/
//!   revisions.jsonl   una riga per revisione, solo aggiunte
//!   blocks.jsonl      una riga per versione di blocco: {"h": impronta, "b": blocco}
//!   state.json        chi ha scritto ogni blocco attuale e da quando ci sono modifiche
//!                     non ancora in una revisione
//! ```
//!
//! Un blocco si salva una volta sola per impronta (BLAKE3 del JSON canonico, id compreso):
//! una revisione che cambia un paragrafo aggiunge un paragrafo, non una copia del testo.
//! La cartella non è sotto `objects/`: indice, watcher, albero e grafo non la vedono.
//! Chi decide quando nasce una revisione è `cs-core`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;

use cs_model::{Block, BlockHash, RelTarget, Uuid};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::sigillo::{open_line, seal_line, Unlocked};
use crate::{atomic_write, io_err, Result, Store};

/// The keys for the history of an encrypted object (origin space and keys), or `None` for a
/// clear one.
type Seal = Option<(Uuid, std::sync::Arc<Unlocked>)>;

/// Name of the history folder inside a space.
pub const HISTORY_DIR: &str = "history";

/// Where a revision comes from.
///
/// Determines how the history is shown (daily snapshots, hand-saved versions) and what the
/// next revision is measured against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RevisionKind {
    /// The text as it was before the first recorded modification.
    Start,
    /// Substantial changes since the last revision.
    Auto,
    /// The changes of a day, closed at the first save of the day after.
    Daily,
    /// A version saved by hand, with a name.
    Version,
    /// The text as it was before a restore.
    Restore,
    /// The text changed outside the app (a text editor, a synchronization).
    External,
}

/// A revision of an object.
///
/// One row of `revisions.jsonl`: the object's meta (type, fields, relations), its top-level
/// blocks and its statistics as of that moment. Read oldest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Revision {
    /// The id of the revision.
    pub rev: Uuid,
    /// When it was made, RFC 3339 in UTC.
    pub at: String,
    /// Who contributed since the previous revision (for `version` and `restore`: who saved it).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub by: Vec<Uuid>,
    /// Where the revision comes from ([`RevisionKind`]).
    pub kind: RevisionKind,
    /// The name of a hand-saved version ([`RevisionKind::Version`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The note of a hand-saved version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The object type (`personaggio`, `scena`, …; the JSON key is `type`).
    #[serde(rename = "type")]
    pub type_key: String,
    /// The object's typed fields as of this revision.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, Value>,
    /// The object's relations as of this revision.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rel: BTreeMap<String, Vec<RelTarget>>,
    /// The imprints of the top-level blocks, in order.
    pub blocks: Vec<BlockHash>,
    /// Words of the text.
    #[serde(default)]
    pub words: u64,
    /// Words added plus words removed compared with the previous revision.
    #[serde(default)]
    pub changed: u64,
    /// The computer it was born on (the name given when linking to the server), if the app
    /// is linked: with the synchronized history (phase 10.9) revisions come from several
    /// computers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub da: Option<String>,
}

/// Who wrote the current version of a block, and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockAuthor {
    /// The user who last wrote the block.
    pub by: Uuid,
    /// When it was written, RFC 3339 in UTC.
    pub at: String,
}

/// The state of an object's history between one revision and the next.
///
/// Persisted in `state.json`; rebuilt by `cs-core` as the text changes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryState {
    /// Since when there are changes not yet closed in a revision (RFC 3339).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_since: Option<String>,
    /// Who contributed to the changes not yet closed in a revision.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_by: Vec<Uuid>,
    /// The last author of every block (list items included), by block id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub authors: BTreeMap<Uuid, BlockAuthor>,
}

/// One row of `blocks.jsonl`: the hash and the block it identifies.
#[derive(Serialize, Deserialize)]
struct BlockLine {
    h: BlockHash,
    b: Block,
}

impl Store {
    /// Whether the object's history is sealed, and with the keys of which space.
    ///
    /// A history moved out of an encrypted space yields its origin plus the unlocked keys of
    /// that space; a clear one yields `None`. Errors if the keys of the origin are missing.
    fn history_seal(&self, space: Uuid, id: Uuid) -> Result<Seal> {
        match self.origin_for(space, id) {
            Some(origin) => Ok(Some((origin, self.keys_of(origin)?))),
            None => Ok(None),
        }
    }

    /// A history line to write: plain, or sealed in an envelope.
    ///
    /// For a sealed history the plain bytes are encrypted into an envelope line with
    /// [`seal_line`]; otherwise the bytes get a trailing newline as they are.
    fn history_line(seal: &Seal, id: Uuid, what: &str, plain: Vec<u8>) -> Vec<u8> {
        match seal {
            Some((origin, k)) => seal_line(k, *origin, id, what, &plain),
            None => {
                let mut v = plain;
                v.push(b'\n');
                v
            }
        }
    }

    /// A read line, plain or opened (`None` when it cannot be opened: it is skipped).
    ///
    /// Decrypts a sealed line with [`open_line`] and converts it to UTF-8; any failure (or a
    /// plain line inside a sealed history) yields `None` and the caller skips the line.
    fn history_read(seal: &Seal, id: Uuid, what: &str, line: &str) -> Option<String> {
        match seal {
            Some((origin, k)) => open_line(k, *origin, id, what, line).and_then(|b| String::from_utf8(b).ok()),
            None => Some(line.to_owned()),
        }
    }

    /// The history directory of an object.
    ///
    /// `spaces/<space>/history/<id>` — not under `objects/`, so index, watcher, tree and
    /// graph do not see it.
    pub fn history_dir(&self, space: Uuid, id: Uuid) -> PathBuf {
        self.space_dir(space).join(HISTORY_DIR).join(id.to_string())
    }

    /// The revisions of an object, oldest first.
    ///
    /// `Ok(Vec::new())` if the object has no history yet. Lines that do not decrypt or do
    /// not parse are logged and skipped (for instance the last, interrupted one); a history
    /// too broken to be read at all is an error.
    pub fn read_revisions(&self, space: Uuid, id: Uuid) -> Result<Vec<Revision>> {
        let path = self.history_dir(space, id).join("revisions.jsonl");
        let file = match fs::File::open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(io_err(&path)(e)),
        };
        let seal = self.history_seal(space, id)?;
        let mut out = Vec::new();
        for line in BufReader::new(file).lines() {
            let line = line.map_err(io_err(&path))?;
            if line.trim().is_empty() {
                continue;
            }
            let Some(line) = Self::history_read(&seal, id, "revisione", &line) else {
                tracing::warn!(file = %path.display(), "revisione cifrata che non si apre");
                continue;
            };
            match serde_json::from_str::<Revision>(&line) {
                Ok(r) => out.push(r),
                Err(e) if !line.trim().is_empty() => tracing::warn!(file = %path.display(), "revisione illeggibile: {e}"),
                Err(_) => {}
            }
        }
        Ok(out)
    }

    /// Appends a revision, together with the blocks the archive does not have yet.
    ///
    /// Deduplicates the new blocks by hash (each block is stored once per imprint) and
    /// writes them to `blocks.jsonl` *before* the revision row, so an interruption leaves at
    /// most extra blocks, never a revision without its blocks. Appends and syncs both files.
    pub fn append_revision(&self, space: Uuid, id: Uuid, rev: &Revision, blocks: &[Block]) -> Result<()> {
        let dir = self.history_dir(space, id);
        fs::create_dir_all(&dir).map_err(io_err(&dir))?;
        let seal = self.history_seal(space, id)?;
        let known = self.history_hashes(space, id)?;
        let mut new_lines = Vec::new();
        let mut added = HashSet::new();
        for b in blocks {
            let h = b.hash();
            if !known.contains(&h) && added.insert(h) {
                let plain = serde_json::to_vec(&BlockLine { h, b: b.clone() }).expect("JSON di un blocco");
                new_lines.extend(Self::history_line(&seal, id, "blocco", plain));
            }
        }
        // Prima i blocchi, poi la revisione che li usa: un'interruzione lascia al più blocchi
        // in più, mai una revisione senza blocchi.
        if !new_lines.is_empty() {
            append(&dir.join("blocks.jsonl"), &new_lines)?;
        }
        let line = Self::history_line(&seal, id, "revisione", serde_json::to_vec(rev).expect("JSON di una revisione"));
        append(&dir.join("revisions.jsonl"), &line)
    }

    /// Rewrites the revision list (renaming or deleting a version) and drops from the
    /// archive the blocks no revision uses anymore.
    ///
    /// Writes `revisions.jsonl` atomically with the given list, then rebuilds
    /// `blocks.jsonl` with only the used hashes, in first-use order and without duplicates.
    pub fn rewrite_revisions(&self, space: Uuid, id: Uuid, revs: &[Revision]) -> Result<()> {
        let dir = self.history_dir(space, id);
        let seal = self.history_seal(space, id)?;
        let mut text = Vec::new();
        for r in revs {
            text.extend(Self::history_line(&seal, id, "revisione", serde_json::to_vec(r).expect("JSON di una revisione")));
        }
        atomic_write(&dir.join("revisions.jsonl"), &text)?;
        let used: HashSet<BlockHash> = revs.iter().flat_map(|r| r.blocks.iter().copied()).collect();
        let kept = self.read_history_blocks(space, id, &used)?;
        let mut out = Vec::new();
        let mut written = HashSet::new();
        // Nell'ordine delle revisioni, senza doppioni.
        for h in revs.iter().flat_map(|r| r.blocks.iter()) {
            if let (Some(b), true) = (kept.get(h), written.insert(*h)) {
                let plain = serde_json::to_vec(&BlockLine { h: *h, b: b.clone() }).expect("JSON di un blocco");
                out.extend(Self::history_line(&seal, id, "blocco", plain));
            }
        }
        atomic_write(&dir.join("blocks.jsonl"), &out)
    }

    /// Rewrites the whole history of an object (revisions and blocks), sealed or plain as the
    /// space wants now: used to seal or unseal an existing space.
    ///
    /// Blocks are written in the order the revisions use them; an empty history is left
    /// untouched. Each file is replaced atomically.
    pub fn replace_history(&self, space: Uuid, id: Uuid, revs: &[Revision], blocks: &HashMap<BlockHash, Block>) -> Result<()> {
        if revs.is_empty() && blocks.is_empty() {
            return Ok(());
        }
        let dir = self.history_dir(space, id);
        fs::create_dir_all(&dir).map_err(io_err(&dir))?;
        let seal = self.history_seal(space, id)?;
        let mut out = Vec::new();
        let mut written = HashSet::new();
        for h in revs.iter().flat_map(|r| r.blocks.iter()) {
            if let (Some(b), true) = (blocks.get(h), written.insert(*h)) {
                let plain = serde_json::to_vec(&BlockLine { h: *h, b: b.clone() }).expect("JSON di un blocco");
                out.extend(Self::history_line(&seal, id, "blocco", plain));
            }
        }
        atomic_write(&dir.join("blocks.jsonl"), &out)?;
        let mut text = Vec::new();
        for r in revs {
            text.extend(Self::history_line(&seal, id, "revisione", serde_json::to_vec(r).expect("JSON di una revisione")));
        }
        atomic_write(&dir.join("revisions.jsonl"), &text)
    }

    /// The objects that have a history directory in this space.
    ///
    /// Sorted by id; folders whose name is not a UUID are ignored.
    pub fn history_ids(&self, space: Uuid) -> Result<Vec<Uuid>> {
        let dir = self.space_dir(space).join(HISTORY_DIR);
        let rd = match fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(io_err(&dir)(e)),
        };
        let mut out: Vec<Uuid> = rd.flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).collect();
        out.sort();
        Ok(out)
    }

    /// The modification time (in nanoseconds) and size of `revisions.jsonl`: if they are
    /// unchanged, the revisions are the same.
    ///
    /// Lets the sync skip rewriting when the remote revisions match the stamp; `None` when
    /// there is no file yet or the metadata cannot be read.
    pub fn revisions_stamp(&self, space: Uuid, id: Uuid) -> Option<(u64, u64)> {
        let md = fs::metadata(self.history_dir(space, id).join("revisions.jsonl")).ok()?;
        let mtime = md.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos() as u64;
        Some((mtime, md.len()))
    }

    /// Adds (or replaces, by id) revisions that arrived from another computer, with their
    /// blocks, and removes others (`remove`).
    ///
    /// Revisions stay in date (then id) order; revisions from several computers add up, so
    /// an incoming copy of an existing revision replaces its row. Appends when only trailing
    /// additions happened, otherwise rewrites the files (removing the history when nothing
    /// is left). Returns `false` when nothing changed; file errors propagate.
    pub fn merge_revisions(&self, space: Uuid, id: Uuid, incoming: Vec<(Revision, Vec<Block>)>, remove: &[Uuid]) -> Result<bool> {
        let mut revs = self.read_revisions(space, id)?;
        let before = revs.clone();
        let mut new_blocks: HashMap<BlockHash, Block> = HashMap::new();
        for (r, blocks) in incoming {
            for b in blocks {
                new_blocks.insert(b.hash(), b);
            }
            match revs.iter_mut().find(|x| x.rev == r.rev) {
                Some(x) => *x = r,
                None => revs.push(r),
            }
        }
        revs.retain(|r| !remove.contains(&r.rev));
        revs.sort_by(|a, b| a.at.cmp(&b.at).then(a.rev.cmp(&b.rev)));
        if revs == before {
            return Ok(false);
        }
        // Solo aggiunte in fondo: si aggiunge, senza riscrivere.
        if revs.len() > before.len() && revs[..before.len()] == before[..] {
            for r in &revs[before.len()..] {
                let blocks: Vec<Block> = r.blocks.iter().filter_map(|h| new_blocks.get(h).cloned()).collect();
                self.append_revision(space, id, r, &blocks)?;
            }
            return Ok(true);
        }
        let wanted: HashSet<BlockHash> = revs.iter().flat_map(|r| r.blocks.iter().copied()).collect();
        let mut blocks = self.read_history_blocks(space, id, &wanted)?;
        blocks.extend(new_blocks);
        if revs.is_empty() {
            self.delete_history(space, id)?;
            return Ok(true);
        }
        self.replace_history(space, id, &revs, &blocks)?;
        Ok(true)
    }

    /// The hashes of the blocks already in the archive.
    ///
    /// Reads `blocks.jsonl` (skipping lines that do not decrypt or parse); a missing file
    /// means an empty set.
    fn history_hashes(&self, space: Uuid, id: Uuid) -> Result<HashSet<BlockHash>> {
        /// A single history-file row mapped to the block hash it seals.
        #[derive(Deserialize)]
        struct H {
            h: BlockHash,
        }
        let path = self.history_dir(space, id).join("blocks.jsonl");
        let file = match fs::File::open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(HashSet::new()),
            Err(e) => return Err(io_err(&path)(e)),
        };
        let seal = self.history_seal(space, id)?;
        let mut out = HashSet::new();
        for line in BufReader::new(file).lines() {
            let line = line.map_err(io_err(&path))?;
            let Some(line) = Self::history_read(&seal, id, "blocco", &line) else { continue };
            if let Ok(h) = serde_json::from_str::<H>(&line) {
                out.insert(h.h);
            }
        }
        Ok(out)
    }

    /// The archive blocks with the requested hashes.
    ///
    /// Filters `blocks.jsonl` by `wanted`; blocks that do not decrypt or parse are skipped,
    /// and a missing file yields an empty map.
    pub fn read_history_blocks(&self, space: Uuid, id: Uuid, wanted: &HashSet<BlockHash>) -> Result<HashMap<BlockHash, Block>> {
        let path = self.history_dir(space, id).join("blocks.jsonl");
        let file = match fs::File::open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(HashMap::new()),
            Err(e) => return Err(io_err(&path)(e)),
        };
        let seal = self.history_seal(space, id)?;
        let mut out = HashMap::new();
        for line in BufReader::new(file).lines() {
            let line = line.map_err(io_err(&path))?;
            let Some(line) = Self::history_read(&seal, id, "blocco", &line) else { continue };
            if let Ok(l) = serde_json::from_str::<BlockLine>(&line) {
                if wanted.contains(&l.h) {
                    out.insert(l.h, l.b);
                }
            }
        }
        Ok(out)
    }

    /// Reads the history state (authors and pending changes) of an object's history.
    ///
    /// A missing `state.json` gives the default (empty) state; a corrupt one is logged and
    /// also gives the default.
    pub fn read_history_state(&self, space: Uuid, id: Uuid) -> Result<HistoryState> {
        let path = self.history_dir(space, id).join("state.json");
        match fs::read(&path) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                tracing::warn!(file = %path.display(), "stato della cronologia illeggibile: {e}");
                HistoryState::default()
            })),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(HistoryState::default()),
            Err(e) => Err(io_err(&path)(e)),
        }
    }

    /// Writes the history state of an object's history.
    ///
    /// Creates the history folder if missing and replaces `state.json` atomically.
    pub fn write_history_state(&self, space: Uuid, id: Uuid, state: &HistoryState) -> Result<()> {
        let dir = self.history_dir(space, id);
        fs::create_dir_all(&dir).map_err(io_err(&dir))?;
        atomic_write(&dir.join("state.json"), &serde_json::to_vec_pretty(state).expect("JSON dello stato"))
    }

    /// Moves the history of an object to another space (trash, restore).
    ///
    /// A missing source is a no-op; an existing destination is removed first so the move
    /// never mixes two histories. The folder is renamed (same filesystem).
    pub fn move_history(&self, from: Uuid, to: Uuid, id: Uuid) -> Result<()> {
        let src = self.history_dir(from, id);
        if !src.exists() {
            return Ok(());
        }
        let dst = self.history_dir(to, id);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(io_err(parent))?;
        }
        if dst.exists() {
            fs::remove_dir_all(&dst).map_err(io_err(&dst))?;
        }
        fs::rename(&src, &dst).map_err(io_err(&dst))
    }

    /// How many revisions an object's history has and how many bytes its revisions and
    /// blocks take on disk (`state.json`, a few bytes, does not count).
    ///
    /// A missing history is `(0, 0)`. The revisions are counted by lines, without opening
    /// them: an encrypted history counts the same.
    pub fn history_usage(&self, space: Uuid, id: Uuid) -> (usize, u64) {
        let dir = self.history_dir(space, id);
        let revs = fs::read(dir.join("revisions.jsonl")).map_or(0, |b| b.split(|c| *c == b'\n').filter(|l| !l.is_empty()).count());
        let bytes = ["revisions.jsonl", "blocks.jsonl"].iter().filter_map(|f| fs::metadata(dir.join(f)).ok()).map(|m| m.len()).sum();
        (revs, bytes)
    }

    /// Deletes the revisions and the old blocks of an object, keeping `state.json` (who wrote
    /// each current block, and the changes not yet in a revision): the authors of the text
    /// stay, the next change starts a new history (`start`).
    ///
    /// Missing files are not an error.
    pub fn clear_revisions(&self, space: Uuid, id: Uuid) -> Result<()> {
        let dir = self.history_dir(space, id);
        for f in ["revisions.jsonl", "blocks.jsonl"] {
            let p = dir.join(f);
            match fs::remove_file(&p) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(io_err(&p)(e)),
            }
        }
        Ok(())
    }

    /// Deletes the history of an object (permanent deletion).
    ///
    /// A missing folder is not an error.
    pub fn delete_history(&self, space: Uuid, id: Uuid) -> Result<()> {
        let dir = self.history_dir(space, id);
        match fs::remove_dir_all(&dir) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(io_err(&dir)(e)),
        }
    }
}

/// Appends bytes to a file and syncs it to disk.
///
/// Opens with create-and-append and calls `sync_data`, so an interrupted writer never loses
/// a completed line; errors are wrapped with the file path.
fn append(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    let mut f = fs::OpenOptions::new().create(true).append(true).open(path).map_err(io_err(path))?;
    f.write_all(bytes).map_err(io_err(path))?;
    f.sync_data().map_err(io_err(path))
}
