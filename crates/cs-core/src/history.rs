//! The objects' history: automatic revisions, named versions, diff, text restore, block
//! authors. The plan is in `docs/revisione.md`.
//!
//! When a revision is born:
//! - **at the start**: the first time a text changes it is saved as it was (`start`);
//! - **by quantity**: when the words added and removed since the last revision exceed the
//!   threshold ([`threshold`]): 5% of the text's words, between 100 and 500 (`auto`);
//! - **once a day**: the first save of a day closes the still-pending changes of the day
//!   before (`daily`);
//! - **by hand**: "Save a version…" with a name (`version`);
//! - **before a restore**: the text about to be replaced (`restore`);
//! - **from outside**: a file changed by another program (`external`).
//!
//! Revisions are not thinned out over time: they are born already only for substantial
//! changes. Moving blocks does not count as a change; words count.

use std::collections::{BTreeMap, HashMap, HashSet};

use cs_model::{plain_text, Block, BlockKind, Object, Uuid, COMMENT_TYPE};
use cs_store::{BlockAuthor, HistoryState, Revision, RevisionKind};
use serde::Serialize;

use crate::time::now_rfc3339;
use crate::{lock, Actor, Core, CoreError, Event, ObjectView, Permission, Result};

/// The threshold of changed words above which an edit is "substantial" and creates a revision.
///
/// Five percent of the current word count, clamped to the `100..=500` range: small texts need
/// at least 100 changed words, large ones at most 500.
pub fn threshold(words: u64) -> u64 {
    (words / 20).clamp(100, 500)
}

/// The text of every unit (paragraph, heading, list item, caption), by id.
///
/// Walks each block and collects, for every content-bearing unit, its plain text (marks
/// stripped). The ids are the units' own: moving a unit does not change its id, so moves do
/// not count as changes.
pub(crate) fn texts(body: &[Block]) -> BTreeMap<Uuid, String> {
    let mut out = BTreeMap::new();
    for b in body {
        b.walk(&mut |id, content| {
            if let Some(c) = content {
                out.insert(id, plain_text(c));
            }
        });
    }
    out
}

/// The whitespace-separated words of a string.
fn words(s: &str) -> impl Iterator<Item = &str> {
    s.split_whitespace()
}

/// The total word count of the texts in the map.
fn word_count(t: &BTreeMap<Uuid, String>) -> u64 {
    t.values().map(|s| words(s).count() as u64).sum()
}

/// Words added plus words removed between two texts, unit by unit (moves do not count).
///
/// For each id present in either map whose text differs, computes the multiset difference of
/// the words and adds the absolute counts of the surplus and missing words. The order of the
/// units is not considered, so only word changes — not moves or reorders — count.
pub(crate) fn changed_words(a: &BTreeMap<Uuid, String>, b: &BTreeMap<Uuid, String>) -> u64 {
    let empty = String::new();
    let ids: HashSet<&Uuid> = a.keys().chain(b.keys()).collect();
    let mut n = 0u64;
    for id in ids {
        let (x, y) = (a.get(id).unwrap_or(&empty), b.get(id).unwrap_or(&empty));
        if x == y {
            continue;
        }
        let mut bag: HashMap<&str, i64> = HashMap::new();
        for w in words(x) {
            *bag.entry(w).or_default() += 1;
        }
        for w in words(y) {
            *bag.entry(w).or_default() -= 1;
        }
        n += bag.values().map(|v| v.unsigned_abs()).sum::<u64>();
    }
    n
}

/// The last revision of an object, kept in memory: its text is needed at every save.
///
/// Cached in `Core.history_last` so subsequent saves do not re-read the archive; `exists` says
/// whether there is at least one revision yet.
#[derive(Clone, Default)]
pub(crate) struct LastRevision {
    /// The unit texts of the last revision.
    pub texts: BTreeMap<Uuid, String>,
    /// There is at least one revision.
    pub exists: bool,
}

/// A revision in the list (without the text).
///
/// The list-entry form returned to the UI, most recent first; `words` and `changed` give the
/// size and the difference from the previous revision.
#[derive(Debug, Clone, Serialize)]
pub struct RevisionInfo {
    /// The revision's id.
    pub rev: Uuid,
    /// The moment the revision was written, RFC 3339.
    pub at: String,
    /// The authors who wrote the changed blocks.
    pub by: Vec<Uuid>,
    /// How the revision was born (see the module docs).
    pub kind: RevisionKind,
    /// The version's name, if it is a named version.
    pub name: Option<String>,
    /// The version's note, if any.
    pub note: Option<String>,
    /// The total words of the object at this revision.
    pub words: u64,
    /// The words changed relative to the previous revision.
    pub changed: u64,
    /// The computer it was born on (with synced history).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub da: Option<String>,
}

/// Converts a stored revision into its list-entry form.
impl From<&Revision> for RevisionInfo {
    /// Builds the list entry from a revision.
    fn from(r: &Revision) -> Self {
        RevisionInfo {
            rev: r.rev,
            at: r.at.clone(),
            by: r.by.clone(),
            kind: r.kind,
            name: r.name.clone(),
            note: r.note.clone(),
            words: r.words,
            changed: r.changed,
            da: r.da.clone(),
        }
    }
}

/// A piece of text in the word-by-word diff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiffSegment {
    /// `eq`, `ins` or `del`: unchanged, added, removed.
    pub op: &'static str,
    /// The text of this segment.
    pub text: String,
}

/// A block in the diff.
#[derive(Debug, Clone, Serialize)]
pub struct BlockDiff {
    /// The block's id.
    pub id: Uuid,
    /// `equal`, `changed`, `added`, `removed`, `moved` (moved, maybe also changed).
    pub status: &'static str,
    /// Kind of the block (`paragraph`, `heading`, `list`, …).
    pub kind: &'static str,
    /// The heading level, for headings only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<u8>,
    /// The segments of the diff inside this block.
    pub segments: Vec<DiffSegment>,
}

/// The comparison between two states of a text.
#[derive(Debug, Clone, Serialize)]
pub struct TextDiff {
    /// The block-by-block comparison, in reading order.
    pub blocks: Vec<BlockDiff>,
    /// Words added across all the segments.
    pub added_words: u64,
    /// Words removed across all the segments.
    pub removed_words: u64,
}

/// The display kind of a block (`paragraph`, `heading`, …) and, for headings, its level.
fn kind_of(b: &Block) -> (&'static str, Option<u8>) {
    match &b.kind {
        BlockKind::Paragraph { .. } => ("paragraph", None),
        BlockKind::Heading { level, .. } => ("heading", Some(*level)),
        BlockKind::List { .. } => ("list", None),
        BlockKind::Quote { .. } => ("quote", None),
        BlockKind::Image(_) => ("image", None),
        BlockKind::Table(_) => ("table", None),
        _ => ("other", None),
    }
}

/// The text of a top-level block (list items one per line).
///
/// Joins the plain text of all its content-bearing units with newlines, so a list renders as
/// one line per item.
pub(crate) fn block_text(b: &Block) -> String {
    let mut parts = Vec::new();
    b.walk(&mut |_, content| {
        if let Some(c) = content {
            parts.push(plain_text(c));
        }
    });
    parts.join("\n")
}

/// Words and spaces, for the word-by-word comparison.
///
/// Splits a string into alternating word and whitespace runs, keeping the whitespace as
/// separate tokens so that spacing changes show in the diff too. Returns the token slices in
/// order: joined, they give the string back.
fn tokens(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut space = None;
    for (i, c) in s.char_indices() {
        let is_space = c.is_whitespace();
        if space.is_some_and(|sp| sp != is_space) {
            out.push(&s[start..i]);
            start = i;
        }
        space = Some(is_space);
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// The longest common subsequence of two sequences as aligned index pairs; `None` when the DP
/// table would be too large.
///
/// Classic dynamic programming with a bottom-up table, returning the aligned pairs of equal
/// elements. The table is capped at ~4 million cells; beyond that `None` is returned and the
/// caller falls back to "everything removed, everything added".
fn lcs<T: PartialEq>(a: &[T], b: &[T]) -> Option<Vec<(usize, usize)>> {
    let (n, m) = (a.len(), b.len());
    if n.saturating_mul(m) > 4_000_000 {
        return None; // troppo grande: chi chiama ripiega su "tutto tolto, tutto aggiunto"
    }
    let mut t = vec![0u32; (n + 1) * (m + 1)];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            t[i * (m + 1) + j] = if a[i] == b[j] {
                t[(i + 1) * (m + 1) + j + 1] + 1
            } else {
                t[(i + 1) * (m + 1) + j].max(t[i * (m + 1) + j + 1])
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < n && j < m {
        if a[i] == b[j] {
            out.push((i, j));
            i += 1;
            j += 1;
        } else if t[(i + 1) * (m + 1) + j] >= t[i * (m + 1) + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    Some(out)
}

/// Word-by-word comparison of two texts.
///
/// Runs [`lcs`] on the tokenizations [`tokens`] of both texts (falling back to a full
/// remove/add when the alignment would be too costly) and walks the token streams, pushing a
/// `del` segment for the removed part, an `ins` segment for the added part and an `eq` segment
/// for each aligned pair. Adjacent segments of the same `op` are merged, and empty segments
/// dropped, so the result is a minimal list of runs covering the differences.
pub(crate) fn word_diff(old: &str, new: &str) -> Vec<DiffSegment> {
    let (a, b) = (tokens(old), tokens(new));
    let mut out: Vec<DiffSegment> = Vec::new();
    let mut push = |op: &'static str, text: &str| {
        if text.is_empty() {
            return;
        }
        match out.last_mut() {
            Some(last) if last.op == op => last.text.push_str(text),
            _ => out.push(DiffSegment { op, text: text.to_owned() }),
        }
    };
    let Some(pairs) = lcs(&a, &b) else {
        push("del", old);
        push("ins", new);
        return out;
    };
    let (mut i, mut j) = (0, 0);
    for (pi, pj) in pairs {
        a[i..pi].iter().for_each(|t| push("del", t));
        b[j..pj].iter().for_each(|t| push("ins", t));
        push("eq", a[pi]);
        i = pi + 1;
        j = pj + 1;
    }
    a[i..].iter().for_each(|t| push("del", t));
    b[j..].iter().for_each(|t| push("ins", t));
    out
}

/// A current block in the comparison: equal, changed or new relative to the old body.
///
/// `moved` marks a block whose position changed (its status is `moved` even when its content
/// also changed — the status says it moved, the segments show the change). Blocks with an
/// identical hash are `equal`/`moved` with a single `eq` segment; changed ones carry the
/// word diff; new ones a single `ins`.
fn compare_block(nb: &Block, old: Option<&&Block>, moved: bool) -> BlockDiff {
    let (kind, level) = kind_of(nb);
    let new_text = block_text(nb);
    let (status, segments) = match old {
        Some(ob) if ob.hash() == nb.hash() => (if moved { "moved" } else { "equal" }, vec![DiffSegment { op: "eq", text: new_text }]),
        Some(ob) => (if moved { "moved" } else { "changed" }, word_diff(&block_text(ob), &new_text)),
        None => ("added", vec![DiffSegment { op: "ins", text: new_text }]),
    };
    BlockDiff { id: nb.id, status, kind, level, segments }
}

/// Comparison of two bodies, block by block (by id), with word diffs inside changed blocks.
/// Removed blocks appear where they were; moved ones where they are now.
///
/// Aligns the two id sequences with [`lcs`] (falling back to an empty alignment when too
/// large), walks the aligned blocks, and emits: removed blocks in their old positions, moved
/// blocks (with their new content) in their new positions, and equal aligned pairs.
/// `added_words`/`removed_words` total the words over all `ins`/`del` segments.
pub fn diff_bodies(old: &[Block], new: &[Block]) -> TextDiff {
    let old_ids: Vec<Uuid> = old.iter().map(|b| b.id).collect();
    let new_ids: Vec<Uuid> = new.iter().map(|b| b.id).collect();
    let old_by_id: HashMap<Uuid, &Block> = old.iter().map(|b| (b.id, b)).collect();
    let new_set: HashSet<Uuid> = new_ids.iter().copied().collect();
    let pairs = lcs(&old_ids, &new_ids).unwrap_or_default();
    let mut blocks = Vec::new();
    let (mut i, mut j) = (0, 0);
    let ends = pairs.iter().map(|&(a, b)| (a, b, true)).chain(std::iter::once((old.len(), new.len(), false)));
    for (pi, pj, aligned) in ends {
        for ob in &old[i..pi] {
            if !new_set.contains(&ob.id) {
                let (kind, level) = kind_of(ob);
                blocks.push(BlockDiff {
                    id: ob.id,
                    status: "removed",
                    kind,
                    level,
                    segments: vec![DiffSegment { op: "del", text: block_text(ob) }],
                });
            }
        }
        for nb in &new[j..pj] {
            blocks.push(compare_block(nb, old_by_id.get(&nb.id), true));
        }
        if aligned {
            blocks.push(compare_block(&new[pj], old_by_id.get(&new[pj].id), false));
            i = pi + 1;
            j = pj + 1;
        }
    }
    let (mut added_words, mut removed_words) = (0u64, 0u64);
    for s in blocks.iter().flat_map(|b| &b.segments) {
        let n = words(&s.text).count() as u64;
        match s.op {
            "ins" => added_words += n,
            "del" => removed_words += n,
            _ => {}
        }
    }
    TextDiff { blocks, added_words, removed_words }
}

/// The history of an object (and of what it contains) on this computer.
#[derive(Debug, Clone, Default, Serialize)]
pub struct HistoryUsage {
    /// The objects counted (those with a text).
    pub objects: Vec<Uuid>,
    /// Their revisions.
    pub revisions: usize,
    /// Bytes on disk (revisions and blocks).
    pub bytes: u64,
    /// How many objects with a text the object contains.
    pub contained: usize,
}

impl Core {
    /// The objects with a history: those with a body, except comments.
    pub(crate) fn tracks_history(object: &Object) -> bool {
        object.body.is_some() && object.type_key != COMMENT_TYPE
    }

    /// The last revision (from memory, or from the archive the first time).
    ///
    /// Reads the memory cache first; on a miss, loads the archive's last revision (or an empty
    /// `LastRevision` when there is none) and stores it in the cache for the next saves.
    fn last_revision(&self, space: Uuid, id: Uuid) -> Result<LastRevision> {
        if let Some(l) = lock(&self.history_last).get(&id) {
            return Ok(l.clone());
        }
        let revs = self.store.read_revisions(space, id)?;
        let last = match revs.last() {
            Some(r) => LastRevision { texts: texts(&self.revision_body(space, id, r)?), exists: true },
            None => LastRevision::default(),
        };
        lock(&self.history_last).insert(id, last.clone());
        Ok(last)
    }

    /// The body of a revision, from the archive blocks.
    ///
    /// Reads exactly the history blocks a revision references; a block that is missing from the
    /// archive is a `NotFound` error naming the block.
    fn revision_body(&self, space: Uuid, id: Uuid, r: &Revision) -> Result<Vec<Block>> {
        let wanted: HashSet<_> = r.blocks.iter().copied().collect();
        let found = self.store.read_history_blocks(space, id, &wanted)?;
        r.blocks
            .iter()
            .map(|h| found.get(h).cloned().ok_or_else(|| CoreError::NotFound(cs_i18n::tr!("core-blocco-cronologia", v0 = h.to_hex()))))
            .collect()
    }

    /// Writes a revision of `object`'s state and updates what is remembered.
    ///
    /// Snapshots body, fields and relations (the hash list of the body's blocks), computes word
    /// count and change relative to `previous`, stamps it with the device name, and appends it
    /// to the archive. Afterwards the in-memory last revision is updated to this one.
    #[allow(clippy::too_many_arguments)]
    fn write_revision(
        &self,
        space: Uuid,
        object: &Object,
        kind: RevisionKind,
        by: Vec<Uuid>,
        name: Option<String>,
        note: Option<String>,
        previous: &BTreeMap<Uuid, String>,
    ) -> Result<Revision> {
        let body = object.body.clone().unwrap_or_default();
        let t = texts(&body);
        let rev = Revision {
            rev: Uuid::now_v7(),
            at: now_rfc3339(),
            by,
            kind,
            name,
            note,
            type_key: object.type_key.clone(),
            fields: object.fields.clone(),
            rel: object.rel.clone(),
            blocks: body.iter().map(|b| b.hash()).collect(),
            words: word_count(&t),
            changed: changed_words(previous, &t),
            da: self.device_name(),
        };
        self.store.append_revision(space, object.id, &rev, &body)?;
        lock(&self.history_last).insert(object.id, LastRevision { texts: t, exists: true });
        Ok(rev)
    }

    /// After a save: records the block authors and, if needed, a revision. `before` is the
    /// object as it was on disk (`None` if new). Called with the write lock held.
    ///
    /// Implements the rules of the module docs: the `start` revision for an object born
    /// with a text or whose text has no history yet, a `daily` revision when the pending changes cross a day boundary, then the
    /// `auto` revision when the changed words exceed [`threshold`]. Block authorship is updated
    /// for every changed unit and pending authors are collected for the next revision. Returns
    /// early (without writing anything) when the text is unchanged.
    pub(crate) fn record_history(&self, actor: &Actor, space: Uuid, before: Option<&Object>, after: &Object) -> Result<()> {
        let empty = Vec::new();
        let old_texts = texts(before.and_then(|b| b.body.as_ref()).unwrap_or(&empty));
        let new_texts = texts(after.body.as_ref().unwrap_or(&empty));
        if old_texts == new_texts {
            return Ok(()); // il testo non è cambiato (campi, relazioni, figli), o nasce vuoto
        }
        let now = now_rfc3339();
        let id = after.id;
        let mut state = self.store.read_history_state(space, id)?;
        let mut last = self.last_revision(space, id)?;

        // Il testo iniziale: un oggetto nato con un testo (importazione), o scritto prima che
        // ci fosse la cronologia (nessuna traccia di lui nell'archivio).
        if !last.exists {
            let start = match before {
                None => Some((after, vec![actor.author])),
                Some(b) if state == HistoryState::default() && !old_texts.is_empty() => {
                    Some((b, b.updated_by.into_iter().collect()))
                }
                Some(_) => None,
            };
            if let Some((o, by)) = start {
                self.write_revision(space, o, RevisionKind::Start, by, None, None, &BTreeMap::new())?;
                if before.is_none() {
                    // Appena creato: tutti i blocchi sono suoi, e non c'è altro da fare.
                    for bid in new_texts.keys() {
                        state.authors.insert(*bid, BlockAuthor { by: actor.author, at: now.clone() });
                    }
                    self.store.write_history_state(space, id, &state)?;
                    return Ok(());
                }
                last = self.last_revision(space, id)?;
            }
        }
        // Il primo salvataggio di un giorno (nel fuso orario del computer) chiude le modifiche
        // ancora in sospeso dei giorni prima.
        if let (Some(since), Some(b)) = (&state.pending_since, before) {
            if crate::time::local_day(since) < crate::time::local_day(&now) && old_texts != last.texts {
                let by = std::mem::take(&mut state.pending_by);
                self.write_revision(space, b, RevisionKind::Daily, by, None, None, &last.texts)?;
                state.pending_since = None;
                last = self.last_revision(space, id)?;
            }
        }
        // Chi ha scritto i blocchi cambiati.
        for (bid, text) in &new_texts {
            if old_texts.get(bid) != Some(text) {
                state.authors.insert(*bid, BlockAuthor { by: actor.author, at: now.clone() });
            }
        }
        state.authors.retain(|bid, _| new_texts.contains_key(bid));
        if !state.pending_by.contains(&actor.author) {
            state.pending_by.push(actor.author);
        }
        state.pending_since.get_or_insert(now);
        // Modifiche sostanziali dall'ultima revisione: una revisione nuova.
        if changed_words(&last.texts, &new_texts) >= threshold(word_count(&new_texts)) {
            let by = std::mem::take(&mut state.pending_by);
            self.write_revision(space, after, RevisionKind::Auto, by, None, None, &last.texts)?;
            state.pending_since = None;
        }
        self.store.write_history_state(space, id, &state)?;
        Ok(())
    }

    /// The objects whose history «Delete the history…» touches: the object, and with
    /// `descendants` everything it contains (comments excluded: they have no history).
    ///
    /// Deleting a whole history is like deleting a version: it is for whoever manages the
    /// space (`SpaceManage`).
    pub fn history_scope(&self, actor: &Actor, space: Uuid, id: Uuid, descendants: bool) -> Result<Vec<Uuid>> {
        self.authorize(actor, Some(space), Permission::SpaceManage)?;
        let objects = if descendants { self.subtree(space, id)? } else { vec![self.load(space, id)?] };
        Ok(objects.into_iter().filter(Self::tracks_history).map(|o| o.id).collect())
    }

    /// How much history the objects of [`Self::history_scope`] have here: revisions and bytes
    /// on disk, and how many objects (with a text) the object contains.
    pub fn history_usage(&self, actor: &Actor, space: Uuid, id: Uuid, descendants: bool) -> Result<HistoryUsage> {
        let objects = self.history_scope(actor, space, id, descendants)?;
        let contained = if descendants {
            objects.iter().filter(|o| **o != id).count()
        } else {
            self.subtree(space, id)?.iter().filter(|o| o.id != id && Self::tracks_history(o)).count()
        };
        let mut out = HistoryUsage { contained, ..Default::default() };
        for o in &objects {
            let (r, b) = self.store.history_usage(space, *o);
            out.revisions += r;
            out.bytes += b;
        }
        out.objects = objects;
        Ok(out)
    }

    /// Deletes the revisions of the objects of [`Self::history_scope`] on this computer (the
    /// text and its authors stay; the next change starts a new history). Returns what was
    /// freed. Whether the server copy goes too is up to the synchronization (`cs-web`).
    pub fn clear_history(&self, actor: &Actor, space: Uuid, id: Uuid, descendants: bool) -> Result<HistoryUsage> {
        let objects = self.history_scope(actor, space, id, descendants)?;
        let _w = lock(&self.writer);
        self.require_writable(space)?;
        let mut out = HistoryUsage::default();
        for o in &objects {
            let (r, b) = self.store.history_usage(space, *o);
            self.store.clear_revisions(space, *o)?;
            lock(&self.history_last).remove(o);
            out.revisions += r;
            out.bytes += b;
        }
        out.objects = objects;
        tracing::info!(%space, oggetto = %id, revisioni = out.revisions, byte = out.bytes, "cronologia eliminata");
        Ok(out)
    }

    /// Loads an object the caller may edit that tracks history, for the history APIs.
    ///
    /// Requires the `ObjectEdit` permission (history shows even deleted text, which is for
    /// editors), loads the object, and rejects objects that do not track history.
    fn require_history_object(&self, actor: &Actor, space: Uuid, id: Uuid) -> Result<Object> {
        // La cronologia mostra anche il testo cancellato: è di chi può modificare.
        self.authorize_on(actor, space, Some(id), Permission::ObjectEdit)?;
        let object = self.load(space, id)?;
        if !Self::tracks_history(&object) {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-questo-elemento-non-ha-testo")));
        }
        Ok(object)
    }

    /// An object's revisions, most recent first.
    pub fn history(&self, actor: &Actor, space: Uuid, id: Uuid) -> Result<Vec<RevisionInfo>> {
        self.require_history_object(actor, space, id)?;
        let mut out: Vec<RevisionInfo> = self.store.read_revisions(space, id)?.iter().map(RevisionInfo::from).collect();
        out.reverse();
        Ok(out)
    }

    /// Finds a revision by id, or returns `NotFound`.
    fn find_revision(&self, space: Uuid, id: Uuid, rev: Uuid) -> Result<Revision> {
        self.store
            .read_revisions(space, id)?
            .into_iter()
            .find(|r| r.rev == rev)
            .ok_or_else(|| CoreError::NotFound(cs_i18n::tr!("core-revisione", rev = rev)))
    }

    /// The object as it was in a revision.
    ///
    /// Returns the list entry plus a full [`Object`] whose body, fields, relations and type are
    /// those of the revision (the current object is used as the shell for ids and metadata).
    pub fn revision(&self, actor: &Actor, space: Uuid, id: Uuid, rev: Uuid) -> Result<(RevisionInfo, Object)> {
        let current = self.require_history_object(actor, space, id)?;
        let r = self.find_revision(space, id, rev)?;
        let mut o = current;
        o.type_key = r.type_key.clone();
        o.fields = r.fields.clone();
        o.rel = r.rel.clone();
        o.body = Some(self.revision_body(space, id, &r)?);
        Ok((RevisionInfo::from(&r), o))
    }

    /// Comparison between two revisions, or between a revision and the current text (`to = None`).
    ///
    /// The `from` revision must exist; `to` may be another revision or the current body.
    /// Returns the [`TextDiff`] between them.
    pub fn diff_revisions(&self, actor: &Actor, space: Uuid, id: Uuid, from: Uuid, to: Option<Uuid>) -> Result<TextDiff> {
        let current = self.require_history_object(actor, space, id)?;
        let old = self.revision_body(space, id, &self.find_revision(space, id, from)?)?;
        let new = match to {
            Some(t) => self.revision_body(space, id, &self.find_revision(space, id, t)?)?,
            None => current.body.unwrap_or_default(),
        };
        Ok(diff_bodies(&old, &new))
    }

    /// Saves the current text as a named version.
    ///
    /// The name is trimmed and must be non-empty; the note is optional. Runs while holding the
    /// write lock and requiring a writable space; the pending authors are attached to the new
    /// revision and pending state is cleared. Returns the new list entry.
    pub fn save_version(&self, actor: &Actor, space: Uuid, id: Uuid, name: &str, note: Option<&str>) -> Result<RevisionInfo> {
        let name = name.trim();
        if name.is_empty() {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-dai-nome-versione")));
        }
        let _w = lock(&self.writer);
        self.require_writable(space)?;
        let object = self.require_history_object(actor, space, id)?;
        let last = self.last_revision(space, id)?;
        let mut state = self.store.read_history_state(space, id)?;
        let mut by = std::mem::take(&mut state.pending_by);
        if !by.contains(&actor.author) {
            by.push(actor.author);
        }
        let note = note.map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned);
        let rev = self.write_revision(space, &object, RevisionKind::Version, by, Some(name.to_owned()), note, &last.texts)?;
        state.pending_since = None;
        self.store.write_history_state(space, id, &state)?;
        Ok(RevisionInfo::from(&rev))
    }

    /// Renames a named version (and changes its note).
    ///
    /// Finds the revision by id among the named `Version` revisions, applies the new name and
    /// note, and rewrites the revision list. The name must not be empty; a missing or
    /// automatic revision is a `NotFound` error.
    pub fn rename_version(&self, actor: &Actor, space: Uuid, id: Uuid, rev: Uuid, name: &str, note: Option<&str>) -> Result<RevisionInfo> {
        let name = name.trim();
        if name.is_empty() {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-dai-nome-versione")));
        }
        let _w = lock(&self.writer);
        self.require_writable(space)?;
        self.require_history_object(actor, space, id)?;
        let mut revs = self.store.read_revisions(space, id)?;
        let r = revs
            .iter_mut()
            .find(|r| r.rev == rev && r.kind == RevisionKind::Version)
            .ok_or_else(|| CoreError::NotFound(cs_i18n::tr!("core-versione", rev = rev)))?;
        r.name = Some(name.to_owned());
        r.note = note.map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned);
        let info = RevisionInfo::from(&*r);
        self.store.rewrite_revisions(space, id, &revs)?;
        Ok(info)
    }

    /// Deletes a named version (only the space owner). Automatic revisions cannot be deleted
    /// one by one: they are the history.
    ///
    /// Requires `SpaceManage`, holds the write lock, and removes the revision if it is a
    /// `Version`. A missing or non-version revision is a `NotFound` error. The cached last
    /// revision is discarded, as the archive's head may have changed.
    pub fn delete_version(&self, actor: &Actor, space: Uuid, id: Uuid, rev: Uuid) -> Result<()> {
        self.authorize(actor, Some(space), Permission::SpaceManage)?;
        let _w = lock(&self.writer);
        self.require_writable(space)?;
        self.require_history_object(actor, space, id)?;
        let mut revs = self.store.read_revisions(space, id)?;
        let before = revs.len();
        revs.retain(|r| !(r.rev == rev && r.kind == RevisionKind::Version));
        if revs.len() == before {
            return Err(CoreError::NotFound(cs_i18n::tr!("core-versione", rev = rev)));
        }
        self.store.rewrite_revisions(space, id, &revs)?;
        // L'ultima revisione potrebbe essere cambiata: si rilegge alla prossima occasione.
        lock(&self.history_last).remove(&id);
        Ok(())
    }

    /// Restores the text of a revision. Fields and relations stay current. The current text
    /// goes into the history first (`restore`) so the restore can be undone.
    ///
    /// Runs while holding the write lock and requires `ObjectEdit` (through
    /// [`Self::require_history_object`]) plus text authorization; the chosen revision must
    /// exist. The `restore` revision is written first (with the pending authors), then the
    /// object is saved with the old body, and an `ObjectChanged` event is emitted for all its
    /// blocks.
    pub fn restore_revision(&self, actor: &Actor, space: Uuid, id: Uuid, rev: Uuid) -> Result<ObjectView> {
        let view = {
            let _w = lock(&self.writer);
            self.require_writable(space)?;
            let mut object = self.require_history_object(actor, space, id)?;
            // Ripristinare cambia il testo: è dell'autore.
            self.authorize_text(actor, space, id)?;
            let r = self.find_revision(space, id, rev)?;
            let body = self.revision_body(space, id, &r)?;
            let last = self.last_revision(space, id)?;
            let mut state = self.store.read_history_state(space, id)?;
            let mut by = std::mem::take(&mut state.pending_by);
            if !by.contains(&actor.author) {
                by.push(actor.author);
            }
            self.write_revision(space, &object, RevisionKind::Restore, by, None, None, &last.texts)?;
            state.pending_since = None;
            self.store.write_history_state(space, id, &state)?;
            object.body = Some(body);
            object.normalize();
            self.persist(actor, space, &mut object)?;
            ObjectView::new(space, object)
        };
        let blocks = view.hashes.keys().copied().collect();
        self.emit(Event::ObjectChanged { space, id, blocks, by: Some(actor.user) });
        Ok(view)
    }

    /// A file changed outside the app: if the text differs from the last revision, an
    /// `external` revision (signed only by the authors still pending, if any), and the changed blocks keep no known author.
    /// With the write lock.
    ///
    /// Called by the file watcher: loads the object, normalizes it, and when the text changed
    /// since the last revision writes an `external` revision and clears the authorship of every changed block.
    pub(crate) fn record_external(&self, space: Uuid, id: Uuid) -> Result<()> {
        let mut object = self.load(space, id)?;
        object.normalize();
        if !Self::tracks_history(&object) {
            return Ok(());
        }
        let last = self.last_revision(space, id)?;
        let new_texts = texts(object.body.as_ref().map_or(&[][..], |b| b));
        if last.exists && last.texts == new_texts {
            return Ok(());
        }
        let mut state = self.store.read_history_state(space, id)?;
        let by = std::mem::take(&mut state.pending_by);
        self.write_revision(space, &object, RevisionKind::External, by, None, None, &last.texts)?;
        state.pending_since = None;
        state.authors.retain(|bid, _| new_texts.contains_key(bid));
        for (bid, t) in &new_texts {
            if last.texts.get(bid) != Some(t) {
                state.authors.remove(bid);
            }
        }
        self.store.write_history_state(space, id, &state)?;
        Ok(())
    }

    /// An object that arrived from sync: no revision (they come from the other computer); the
    /// changed blocks are attributed to whoever signed the version (`signer`, a signature
    /// checked by the app), or, unsigned, to whoever the file says (`updated_by`), at
    /// `updated`'s time. To no one when unknown.
    ///
    /// `prev` is the last text seen for this object on this computer. Only authorship changes:
    /// no revision is written, and state is saved only if it actually changed.
    pub(crate) fn record_synced(&self, space: Uuid, id: Uuid, prev: &BTreeMap<Uuid, String>, signer: Option<Uuid>) -> Result<()> {
        let object = self.load(space, id)?;
        if !Self::tracks_history(&object) {
            return Ok(());
        }
        let new_texts = texts(object.body.as_ref().map_or(&[][..], |b| b));
        let mut state = self.store.read_history_state(space, id)?;
        let before = state.clone();
        state.authors.retain(|bid, _| new_texts.contains_key(bid));
        let by = signer.or(object.updated_by).filter(|u| !u.is_nil());
        let at = object.updated.clone().unwrap_or_else(now_rfc3339);
        for (bid, t) in &new_texts {
            if prev.get(bid) != Some(t) {
                match by {
                    Some(by) => {
                        state.authors.insert(*bid, BlockAuthor { by, at: at.clone() });
                    }
                    None => {
                        state.authors.remove(bid);
                    }
                }
            }
        }
        if state != before {
            self.store.write_history_state(space, id, &state)?;
        }
        Ok(())
    }

    /// Attributes the current version of some blocks (and the list items they contain) to
    /// `user`, and counts them among the contributors to the next revision: for an accepted
    /// suggestion, the text belongs to whoever proposed it. With the write lock.
    pub(crate) fn credit_blocks(&self, space: Uuid, object: Uuid, blocks: &[Uuid], user: Uuid) -> Result<()> {
        let o = self.load(space, object)?;
        let mut state = self.store.read_history_state(space, object)?;
        let now = now_rfc3339();
        for b in o.body.iter().flatten().filter(|b| blocks.contains(&b.id)) {
            b.walk(&mut |id, content| {
                if content.is_some() {
                    state.authors.insert(id, BlockAuthor { by: user, at: now.clone() });
                }
            });
        }
        if !state.pending_by.contains(&user) {
            state.pending_by.push(user);
        }
        self.store.write_history_state(space, object, &state)?;
        Ok(())
    }

    /// Who wrote the current version of each block.
    pub fn block_authors(&self, actor: &Actor, space: Uuid, id: Uuid) -> Result<BTreeMap<Uuid, BlockAuthor>> {
        self.require_history_object(actor, space, id)?;
        Ok(self.store.read_history_state(space, id)?.authors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Word tokenization and the `word_diff`, `changed_words` and `threshold` helpers.
    #[test]
    fn parole_e_confronto() {
        assert_eq!(tokens("a  bb c"), vec!["a", "  ", "bb", " ", "c"]);
        let d = word_diff("il gatto nero dorme", "il cane nero dorme sempre");
        let pick = |op: &str| -> Vec<String> {
            d.iter().filter(|s| s.op == op).flat_map(|s| s.text.split_whitespace()).map(str::to_owned).collect()
        };
        assert_eq!(pick("ins"), vec!["cane", "sempre"]);
        assert_eq!(pick("del"), vec!["gatto"]);
        let mut a = BTreeMap::new();
        let mut b = BTreeMap::new();
        let id = Uuid::now_v7();
        a.insert(id, "uno due tre".to_string());
        b.insert(id, "uno tre quattro".to_string());
        assert_eq!(changed_words(&a, &b), 2);
        assert_eq!(threshold(1000), 100);
        assert_eq!(threshold(4000), 200);
        assert_eq!(threshold(100_000), 500);
    }
}
