//! Comments anchored to blocks (see `docs/scrivistorie-formato.md`, "Revisione e
//! commenti").
//!
//! A comment is an object of type `commento` living in the same space as the block it
//! points to: the link lives only in the comment's own file, and the per-block view
//! comes from the cache.
//!
//! Each comment carries a reply thread (`in_risposta_a`), a status (`aperto` /
//! `risolto`, i.e. open/resolved) and an optional anchored range over the block's
//! text. Comments are not part of the object tree and never go to the trash:
//! deletion is permanent and removes the whole reply thread.

use cs_index::CommentInfo;
use cs_model::{
    Block, Object, Uuid, COMMENT_AUTHOR, COMMENT_BLOCK, COMMENT_FROM, COMMENT_OBJECT, COMMENT_PARENT,
    COMMENT_QUOTE, COMMENT_STATUS, COMMENT_TO, COMMENT_TYPE, STATUS_OPEN, STATUS_RESOLVED,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{lock, Actor, Core, CoreError, Event, ObjectView, Op, Permission, Result, Role};

/// Il numero più grande che `da`/`a` di un commento possono avere (caratteri dall'inizio del
/// blocco): oltre è un errore, e sommare lo spostamento di una fusione non va in overflow.
const COMMENT_OFFSET_MAX: i64 = i32::MAX as i64;

/// A request to create a comment anchored to a block.
///
/// The caller may pick an optional range over the block's text (in Unicode code
/// points, from index 0), a quote of the original text to keep the anchor findable
/// after edits, and an optional parent for the reply thread. All fields except
/// [`blocco`](NewComment::blocco) default to empty.
#[derive(Debug, Clone, Deserialize)]
pub struct NewComment {
    /// The block the comment is anchored to.
    pub blocco: Uuid,
    /// Start of the commented range (Unicode code points, first character 0).
    #[serde(default)]
    pub da: Option<i64>,
    /// End (exclusive) of the commented range.
    #[serde(default)]
    pub a: Option<i64>,
    /// Quote of the original text: if the block changes, it helps find the spot again.
    #[serde(default)]
    pub citazione: Option<String>,
    /// The comment this one replies to (thread).
    #[serde(default)]
    pub in_risposta_a: Option<Uuid>,
    /// The comment's text body.
    #[serde(default)]
    pub body: Vec<Block>,
}

/// A comment together with the text rendered for viewing.
#[derive(Debug, Clone, Serialize)]
pub struct CommentView {
    /// The comment's identity and anchoring info, flattened into the JSON.
    #[serde(flatten)]
    pub info: CommentInfo,
    /// The comment's text: the body blocks in plain text, joined with spaces.
    pub testo: String,
    /// For a suggestion, the proposed change (see `suggestion.rs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proposta: Option<crate::suggestion::Proposal>,
    /// Who accepted or rejected the suggestion.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deciso_da: Option<Uuid>,
    /// Written by the AI on the user's behalf: the model name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub via_ai: Option<String>,
    /// The AI dialogue it comes from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dialogo_ai: Option<Uuid>,
    /// A reply that resolves or reopens the comment (`risolto`, `aperto`): a note, not text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imposta_stato: Option<String>,
}

/// A comment or suggestion written by the AI on behalf of the user: the author stays
/// the user (with their permissions), and the model and the originating dialogue are
/// recorded alongside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViaAi {
    /// The model, as displayed ("Claude Sonnet (OpenRouter)").
    pub etichetta: String,
    /// The AI dialogue the content comes from.
    pub dialogo: Uuid,
}

impl ViaAi {
    /// Writes the AI model and dialog fields into the comment's field map.
    ///
    /// `fields` is the map that will be serialized on disk for the comment object: the
    /// two keys ([`COMMENT_VIA_AI`](cs_model::COMMENT_VIA_AI) and
    /// [`COMMENT_AI_DIALOG`](cs_model::COMMENT_AI_DIALOG)) are inserted or overwritten.
    /// Infallible.
    pub(crate) fn scrivi(&self, fields: &mut std::collections::BTreeMap<String, serde_json::Value>) {
        fields.insert(cs_model::COMMENT_VIA_AI.into(), json!(self.etichetta));
        fields.insert(cs_model::COMMENT_AI_DIALOG.into(), json!(self.dialogo.to_string()));
    }
}

/// Plain text of a comment's body blocks, joined with spaces.
///
/// Walks every block of `o`'s body, collects each non-empty plain-text run trimmed of
/// its surrounding whitespace, and joins the parts with single spaces. Empty bodies
/// yield the empty string.
fn comment_text(o: &Object) -> String {
    let mut parts = Vec::new();
    for b in o.body.iter().flatten() {
        b.walk(&mut |_, content| {
            let t = cs_model::plain_text(content.unwrap_or_default());
            if !t.trim().is_empty() {
                parts.push(t.trim().to_string());
            }
        });
    }
    parts.join(" ")
}

impl Core {
    /// Creates a comment anchored to a block of the space.
    ///
    /// Convenience wrapper over [`Self::create_comment_via`] with no AI authorship.
    /// The actor must have [`Permission::Comment`] on the anchor block's object.
    /// Returns the created comment's view.
    pub fn create_comment(&self, actor: &Actor, space: Uuid, req: NewComment) -> Result<ObjectView> {
        self.create_comment_via(actor, space, req, None)
    }

    /// Creates a comment, possibly written by the AI on behalf of the user (`via`).
    ///
    /// Validates that the anchor block exists in `space` and belongs to a commentable
    /// object (the text of a comment itself cannot be commented), that the range is
    /// well-formed (no negative start, end not before start), and that a reply's
    /// parent is a comment on the same block in the same space. Returns
    /// [`CoreError::Invalid`] for malformed requests and [`CoreError::NotFound`] for a
    /// missing block or parent. Persists the comment (with the write lock) and emits
    /// [`Event::CommentsChanged`] for the anchor object.
    pub fn create_comment_via(&self, actor: &Actor, space: Uuid, req: NewComment, via: Option<&ViaAi>) -> Result<ObjectView> {
        self.authorize_enter(actor, space)?;
        // Ogni estremo da solo è un numero ragionevole (F8): niente negativi, niente offset enormi.
        if [req.da, req.a].into_iter().flatten().any(|n| !(0..=COMMENT_OFFSET_MAX).contains(&n)) {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-intervallo-commento-non-valido")));
        }
        if let (Some(da), Some(a)) = (req.da, req.a) {
            if a < da {
                return Err(CoreError::Invalid(cs_i18n::tr!("core-intervallo-commento-non-valido")));
            }
        }
        let _w = lock(&self.writer);
        self.require_writable(space)?;
        // Il blocco deve esistere e appartenere a un oggetto dello stesso spazio.
        let target_object = {
            let index = lock(&self.index);
            match index.resolve(req.blocco)? {
                // Non si commenta il testo di un commento.
                Some((obj, Some(_)))
                    if index.object(obj)?.is_some_and(|o| o.type_key == COMMENT_TYPE) =>
                {
                    return Err(CoreError::Invalid(cs_i18n::tr!("core-non-commenta-testo-commento")))
                }
                Some((obj, Some(_))) if index.space_of(obj)? == Some(space) => obj,
                Some(_) => {
                    return Err(CoreError::Invalid(
                        cs_i18n::tr!("core-commento-va-ancorato-blocco-non"),
                    ))
                }
                _ => return Err(CoreError::NotFound(cs_i18n::tr!("core-blocco", id = req.blocco))),
            }
        };
        // Si commenta un documento che si può commentare (per ruolo nello spazio o sul documento).
        self.authorize_on(actor, space, Some(target_object), Permission::Comment)?;
        if let Some(parent) = req.in_risposta_a {
            let index = lock(&self.index);
            match index.comment_info(parent)? {
                // La risposta sta nello stesso thread, quindi sullo stesso blocco.
                Some(ci) if ci.space == space && ci.block != Some(req.blocco) => {
                    return Err(CoreError::Invalid(
                        cs_i18n::tr!("core-risposta-va-sullo-stesso-blocco"),
                    ))
                }
                Some(ci) if ci.space == space => {}
                _ => return Err(CoreError::NotFound(cs_i18n::tr!("core-commento", parent = parent))),
            }
        }
        let mut object = Object::with_body(COMMENT_TYPE);
        object.fields.insert(COMMENT_BLOCK.into(), json!(req.blocco.to_string()));
        object.fields.insert(COMMENT_STATUS.into(), json!(STATUS_OPEN));
        object.fields.insert(COMMENT_AUTHOR.into(), json!(actor.author.to_string()));
        object.fields.insert(COMMENT_OBJECT.into(), json!(target_object.to_string()));
        if let Some(da) = req.da {
            object.fields.insert(COMMENT_FROM.into(), json!(da));
        }
        if let Some(a) = req.a {
            object.fields.insert(COMMENT_TO.into(), json!(a));
        }
        if let Some(q) = req.citazione.filter(|q| !q.trim().is_empty()) {
            object.fields.insert(COMMENT_QUOTE.into(), json!(q));
        }
        if let Some(p) = req.in_risposta_a {
            object.fields.insert(COMMENT_PARENT.into(), json!(p.to_string()));
        }
        if let Some(v) = via {
            v.scrivi(&mut object.fields);
        }
        object.body = Some(req.body);
        self.persist(actor, space, &mut object)?;
        self.emit(Event::CommentsChanged { space, object: target_object });
        Ok(ObjectView::new(space, object))
    }

    /// Two paragraphs merged (Del at the end of the first, or ← at the start of the second):
    /// the second disappears and its text ends up at the end of the first. Comments anchored to
    /// the second move onto the first, with the range shifted by the first's length, and
    /// `[[…]]` references to the second elsewhere in the space point to the first: nothing is
    /// left detached. Runs with the write lock held.
    ///
    /// `before`/`after` are the object bodies before and after the merge
    /// ([`merged_blocks`] finds the vanished blocks). Records block aliases for the
    /// vanished ids (for open editors) and retargets `[[…]]` references inside texts
    /// the merging actor may edit. Emits [`Event::CommentsChanged`] and
    /// [`Event::ObjectChanged`] as needed; index and store failures propagate.
    pub(crate) fn reanchor_merged(&self, actor: &Actor, space: Uuid, object: Uuid, before: Option<&[Block]>, after: Option<&[Block]>) -> Result<()> {
        let merged = merged_blocks(before, after);
        if merged.is_empty() {
            return Ok(());
        }
        for &(vanished, target, len_t) in &merged {
            let ids: Vec<Uuid> = lock(&self.index).comments_for_block(vanished)?.into_iter().map(|c| c.id).collect();
            let mut touched = None;
            for cid in ids {
                let Ok(mut c) = self.load(space, cid) else { continue };
                c.fields.insert(COMMENT_BLOCK.into(), json!(target.to_string()));
                for k in [COMMENT_FROM, COMMENT_TO] {
                    if let Some(n) = c.fields.get(k).and_then(serde_json::Value::as_i64) {
                        c.fields.insert(k.into(), json!(n.saturating_add(i64::try_from(len_t).unwrap_or(i64::MAX))));
                    }
                }
                self.persist(actor, space, &mut c)?;
                touched = c.fields.get(COMMENT_OBJECT).and_then(|v| v.as_str()).and_then(|v| v.parse().ok());
            }
            if let Some(object) = touched {
                self.emit(Event::CommentsChanged { space, object });
            }
        }
        // I riferimenti. Il documento stesso no: l'editor aperto lo riscriverebbe com'era (e un
        // riferimento a un blocco dello stesso documento è raro); per lui, e finché la cache
        // non si ricostruisce, c'è l'alias del blocco.
        let mut sources = Vec::new();
        {
            let mut index = lock(&self.index);
            for &(vanished, target, _) in &merged {
                index.add_block_alias(vanished, target)?;
                for src in index.ref_sources(vanished)? {
                    if src != object && !sources.contains(&src) && index.space_of(src)? == Some(space) {
                        sources.push(src);
                    }
                }
            }
        }
        for src in sources {
            // Solo nei testi che chi ha unito può cambiare.
            if !(self.allows_on(actor, space, Some(src), Permission::ObjectEdit) && self.can_edit_text(actor, space, src)) {
                continue;
            }
            let Ok(mut o) = self.load(space, src) else { continue };
            let mut changed = false;
            o.refs_mut(&mut |r| {
                if let Some(&(_, target, _)) = merged.iter().find(|m| m.0 == r.target) {
                    r.target = target;
                    changed = true;
                }
            });
            if changed {
                self.persist(actor, space, &mut o)?;
                self.emit(Event::ObjectChanged { space, id: src, blocks: vec![], by: Some(actor.user) });
            }
        }
        Ok(())
    }

    /// All the comments of an object, in the order of the document's blocks.
    ///
    /// Requires [`Permission::SpaceRead`] on the object and an existing space. Returns
    /// the comments rendered as [`CommentView`]s (text, suggestions, AI fields);
    /// detached comments come last.
    pub fn comments_for_object(&self, actor: &Actor, space: Uuid, object: Uuid) -> Result<Vec<CommentView>> {
        self.authorize_on(actor, space, Some(object), Permission::SpaceRead)?;
        self.require_space(space)?;
        let infos = lock(&self.index).comments_for_object(space, object)?;
        self.comment_views(space, infos)
    }

    /// The comments anchored to a block.
    ///
    /// Authorization is on the block's owner object, or on the space itself when the
    /// block has no owner. Only comments living in `space` are returned; an unknown
    /// block simply has none.
    pub fn comments_for_block(&self, actor: &Actor, space: Uuid, block: Uuid) -> Result<Vec<CommentView>> {
        let object = lock(&self.index).block_object(block)?;
        match object {
            Some(o) => self.authorize_on(actor, space, Some(o), Permission::SpaceRead)?,
            None => self.authorize(actor, Some(space), Permission::SpaceRead)?,
        }
        let infos = lock(&self.index).comments_for_block(block)?;
        let infos = infos.into_iter().filter(|i| i.space == space).collect();
        self.comment_views(space, infos)
    }

    /// Builds the comment views (text, suggestion and AI fields) for the given infos.
    ///
    /// Reads each comment object from the store by its space and id (a missing object
    /// propagates the store error). The fields that may be absent (`proposta`,
    /// `deciso_da`, «via AI», `imposta_stato`) are turned into `None`.
    fn comment_views(&self, space: Uuid, infos: Vec<CommentInfo>) -> Result<Vec<CommentView>> {
        let mut out = Vec::with_capacity(infos.len());
        for info in infos {
            let o = self.store.read_object(space, info.id)?.object;
            let proposta = o.fields.get(cs_model::COMMENT_PROPOSAL).and_then(|v| serde_json::from_value(v.clone()).ok());
            let deciso_da = o.fields.get(cs_model::COMMENT_DECIDED_BY).and_then(|v| v.as_str()).and_then(|s| s.parse().ok());
            let via_ai = o.fields.get(cs_model::COMMENT_VIA_AI).and_then(|v| v.as_str()).map(str::to_string);
            let dialogo_ai = o.fields.get(cs_model::COMMENT_AI_DIALOG).and_then(|v| v.as_str()).and_then(|s| s.parse().ok());
            let imposta_stato = o.fields.get(cs_model::COMMENT_SETS_STATUS).and_then(|v| v.as_str()).map(str::to_string);
            out.push(CommentView { testo: comment_text(&o), info, proposta, deciso_da, via_ai, dialogo_ai, imposta_stato });
        }
        Ok(out)
    }

    /// Changes a comment's status (`aperto` / `risolto`, i.e. open / resolved).
    ///
    /// `status` must be one of the two known values ([`CoreError::Invalid`] otherwise)
    /// and `comment` must be a comment in `space` ([`CoreError::NotFound`] otherwise).
    /// Requires [`Permission::Comment`] on the anchor object. In the app, when a
    /// commenter resolves or reopens a comment of someone else, a separate status-note reply is written for the
    /// editors to apply. Emits [`Event::CommentsChanged`] and returns the updated view.
    pub fn set_comment_status(&self, actor: &Actor, space: Uuid, comment: Uuid, status: &str) -> Result<ObjectView> {
        if status != STATUS_OPEN && status != STATUS_RESOLVED {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-stato-non-valido", status = status)));
        }
        // Solo i commenti hanno uno stato: un altro oggetto non riceve il campo.
        match lock(&self.index).comment_info(comment)? {
            Some(ci) if ci.space == space => {}
            _ => return Err(CoreError::NotFound(cs_i18n::tr!("core-commento-2", comment = comment))),
        }
        // Risolvere e riaprire è di chi commenta, non solo di chi modifica.
        let target = self.comment_target(comment);
        self.authorize_on(actor, space, target, Permission::Comment)?;
        let view = {
            let _w = lock(&self.writer);
            self.require_writable(space)?;
            let view = self.apply_ops_locked(
                actor,
                space,
                comment,
                vec![Op::SetField { field: COMMENT_STATUS.into(), value: Some(json!(status)) }],
                true,
            )?;
            // Nell'app, da commentatore in uno spazio di altri, sul server si scrivono solo i
            // propri commenti: per un commento di un'altra persona si lascia anche una nota
            // («risolto da Bruno»), che le app di chi modifica applicano.
            let author = view.object.fields.get(COMMENT_AUTHOR).and_then(|v| v.as_str()).and_then(|s| s.parse::<Uuid>().ok());
            let commenter = target.map_or(self.local_cap(space), |t| self.local_object_cap(space, t).or(self.local_cap(space)));
            if commenter == Some(Role::Commenter) && !author.is_some_and(|a| actor.is(a)) {
                let mut note = Object::with_body(COMMENT_TYPE);
                for k in [COMMENT_BLOCK, COMMENT_OBJECT] {
                    if let Some(v) = view.object.fields.get(k) {
                        note.fields.insert(k.into(), v.clone());
                    }
                }
                note.fields.insert(COMMENT_STATUS.into(), json!(STATUS_OPEN));
                note.fields.insert(COMMENT_AUTHOR.into(), json!(actor.author.to_string()));
                note.fields.insert(COMMENT_PARENT.into(), json!(comment.to_string()));
                note.fields.insert(cs_model::COMMENT_SETS_STATUS.into(), json!(status));
                note.body = Some(Vec::new());
                self.persist(actor, space, &mut note)?;
            }
            view
        };
        self.emit_comments_changed(space, comment)?;
        Ok(view)
    }

    /// A «resolved» / «reopened» note arriving from sync (see
    /// [`COMMENT_SETS_STATUS`](cs_model::COMMENT_SETS_STATUS)): the comment it replies to
    /// takes that status, if it hasn't changed after the note. Someone who can modify the
    /// space then sends it to the server, and everyone receives it.
    ///
    /// Runs with the write lock, as a local actor. A silent no-op when the note carries
    /// no status, an unknown one, a missing parent, a non-comment parent, an already
    /// matching status, or an edit of the comment newer than the note. Emits
    /// [`Event::CommentsChanged`] when the status changes.
    pub(crate) fn apply_status_note(&self, space: Uuid, note: &Object) -> Result<()> {
        let Some(status) = note.fields.get(cs_model::COMMENT_SETS_STATUS).and_then(|v| v.as_str()) else { return Ok(()) };
        if status != STATUS_OPEN && status != STATUS_RESOLVED {
            return Ok(());
        }
        let Some(parent) = note.fields.get(COMMENT_PARENT).and_then(|v| v.as_str()).and_then(|s| s.parse::<Uuid>().ok()) else { return Ok(()) };
        let _w = lock(&self.writer);
        let Ok(root) = self.load(space, parent) else { return Ok(()) };
        if root.type_key != COMMENT_TYPE || root.fields.get(COMMENT_STATUS).and_then(|v| v.as_str()) == Some(status) {
            return Ok(());
        }
        // Una modifica del commento dopo la nota vale di più.
        if root.updated.as_deref().unwrap_or("") > note.updated.as_deref().unwrap_or("") {
            return Ok(());
        }
        let actor = Actor::local();
        self.apply_ops_locked(&actor, space, parent, vec![Op::SetField { field: COMMENT_STATUS.into(), value: Some(json!(status)) }], false)?;
        drop(_w);
        self.emit_comments_changed(space, parent)?;
        Ok(())
    }

    /// Permanently deletes a comment and all its replies.
    ///
    /// Requires [`Permission::Comment`] on the anchor object; deleting someone else's
    /// comment additionally needs [`Permission::ObjectDelete`]. The whole reply thread
    /// is collected in cascade from the index and removed from disk and index. Emits
    /// [`Event::CommentsChanged`] for the anchor object. Unknown ids
    /// ([`CoreError::NotFound`]) and missing permissions ([`CoreError::Forbidden`]) fail.
    pub fn delete_comment(&self, actor: &Actor, space: Uuid, comment: Uuid) -> Result<()> {
        let target = self.comment_target(comment);
        self.authorize_on(actor, space, target, Permission::Comment)?;
        let _w = lock(&self.writer);
        self.require_writable(space)?;
        let info = lock(&self.index).comment_info(comment)?.ok_or_else(|| CoreError::NotFound(cs_i18n::tr!("core-commento-2", comment = comment)))?;
        if info.space != space {
            return Err(CoreError::NotFound(cs_i18n::tr!("core-commento-2", comment = comment)));
        }
        // Il proprio commento lo elimina chi l'ha scritto; quelli degli altri chi può eliminare.
        if !info.author.is_some_and(|a| actor.is(a)) && !self.allows_on(actor, space, target, Permission::ObjectDelete) {
            return Err(CoreError::Forbidden);
        }
        // Il thread: il commento e tutte le risposte, in cascata.
        let mut ids = vec![comment];
        let mut i = 0;
        while i < ids.len() {
            for child in lock(&self.index).comment_children(space, ids[i])? {
                ids.push(child);
            }
            i += 1;
        }
        let target = self.comment_target(comment);
        for id in &ids {
            self.store.delete_object(space, *id)?;
            lock(&self.index).remove_object(*id)?;
        }
        if let Some(object) = target {
            self.emit(Event::CommentsChanged { space, object });
        }
        Ok(())
    }

    /// Emits the event for the object whose blocks have a changed comment.
    ///
    /// Resolves `comment`'s anchor object through the index and emits
    /// [`Event::CommentsChanged`]; nothing is emitted when there is no anchor object.
    pub(crate) fn emit_comments_changed(&self, space: Uuid, comment: Uuid) -> Result<()> {
        if let Some(object) = self.comment_target(comment) {
            self.emit(Event::CommentsChanged { space, object });
        }
        Ok(())
    }
}

/// The blocks that disappeared because they were merged into the block before them:
/// `(gone, the one that absorbed it, length of the text that one had before)`.
///
/// Compares two bodies (`before` and `after`): a block present before but not after is
/// a candidate; it counts only when its text now reads as the continuation of the
/// block immediately before it (concatenated plain text and matching inline length).
/// Vanished blocks with empty content are skipped. Called with the write lock held.
pub(crate) fn merged_blocks(before: Option<&[Block]>, after: Option<&[Block]>) -> Vec<(Uuid, Uuid, usize)> {
    /// The (block id, inline content) pairs of every block in a body.
    ///
    /// Walks each block with [`Block::walk`] and keeps only those that carry inline
    /// content; blocks without content (e.g. scene breaks) are skipped.
    fn contents(body: Option<&[Block]>) -> Vec<(Uuid, Vec<cs_model::Segment>)> {
        let mut out = Vec::new();
        for b in body.unwrap_or_default() {
            b.walk(&mut |id, c| {
                if let Some(c) = c {
                    out.push((id, c.to_vec()));
                }
            });
        }
        out
    }
    let old = contents(before);
    let new = contents(after);
    let new_ids: std::collections::HashMap<Uuid, &Vec<cs_model::Segment>> = new.iter().map(|(i, c)| (*i, c)).collect();
    let mut out = Vec::new();
    for (pos, (vanished, vc)) in old.iter().enumerate() {
        if new_ids.contains_key(vanished) || vc.is_empty() {
            continue;
        }
        // Il blocco prima, sopravvissuto, che ora finisce con il testo di quello sparito.
        let Some((target, tc)) = old[..pos].last() else { continue };
        let Some(now) = new_ids.get(target) else { continue };
        let joined = format!("{}{}", cs_model::plain_text(tc), cs_model::plain_text(vc));
        let len_t = cs_model::inline_len(tc);
        if cs_model::plain_text(now) != joined || cs_model::inline_len(now) != len_t + cs_model::inline_len(vc) {
            continue;
        }
        out.push((*vanished, *target, len_t));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AllowAll, Core};
    use cs_model::{Block, Segment};
    use serde_json::json;
    use std::sync::Arc;

    /// A test environment: a core, its temp dir, and a local actor with a space.
    struct Env {
        /// Kept alive for the whole test.
        _dir: tempfile::TempDir,
        /// The core under test.
        core: Arc<Core>,
        /// The local actor sending the requests.
        me: Actor,
        /// A fresh space for the test.
        space: Uuid,
    }

    /// A test environment: a core with a fresh space and a local actor.
    ///
    /// Opens a `Core` on a fresh temporary directory with `AllowAll` permissions and
    /// creates a space named «Il rifugio».
    fn env() -> Env {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path(), Box::new(AllowAll)).unwrap();
        let me = Actor::local();
        let space = core.create_space(&me, "Il rifugio").unwrap().id;
        Env { _dir: dir, core, me, space }
    }

    /// A scene object with one paragraph; returns the scene and paragraph ids.
    ///
    /// Creates a `scena` object (title «L'arrivo», with a body) and inserts a single
    /// paragraph «Quando Anna entrò, il fuoco era spento.» into it.
    fn scena_con_paragrafo(e: &Env) -> (Uuid, Uuid) {
        let c = &e.core;
        let view = c
            .create_object(
                &e.me,
                e.space,
                crate::NewObject {
                    type_key: "scena".into(),
                    parent: None,
                    position: None,
                    fields: [("titolo".to_string(), json!("L'arrivo"))].into_iter().collect(),
                    body: None,
                    has_body: true,
                },
            )
            .unwrap();
        let scena = view.object.id;
        let par = Block::paragraph(vec![Segment::text("Quando Anna entrò, il fuoco era spento.")]);
        let pid = par.id;
        c.apply_ops(&e.me, e.space, scena, vec![Op::InsertBlock { after: None, block: par }]).unwrap();
        (scena, pid)
    }

    /// Merging two paragraphs moves the comments of the vanished paragraph onto the survivor
    /// and shifts their range by the first paragraph's length.
    #[test]
    fn paragrafi_uniti_tengono_i_commenti() {
        let e = env();
        let (scena, primo) = scena_con_paragrafo(&e);
        let secondo = Block::paragraph(vec![Segment::text("Fuori, Anna aspettava.")]);
        let sid = secondo.id;
        e.core.apply_ops(&e.me, e.space, scena, vec![Op::InsertBlock { after: Some(primo), block: secondo }]).unwrap();
        // «Anna» nel secondo paragrafo: caratteri 7..11.
        let c = e.core.create_comment(&e.me, e.space, req(sid)).unwrap().object.id;
        // Canc alla fine del primo: il secondo sparisce, il suo testo va in fondo al primo.
        let o = e.core.get_object(&e.me, e.space, scena).unwrap().object;
        let first = o.body.as_ref().unwrap()[0].clone();
        let second = o.body.as_ref().unwrap()[1].clone();
        let len_primo = "Quando Anna entrò, il fuoco era spento.".chars().count() as i64;
        let joined = Block { id: first.id, ..Block::paragraph(vec![Segment::text("Quando Anna entrò, il fuoco era spento.Fuori, Anna aspettava.")]) };
        e.core
            .apply_ops(&e.me, e.space, scena, vec![
                Op::UpdateBlock { id: first.id, base: first.hash(), block: joined },
                Op::DeleteBlock { id: second.id, base: second.hash() },
            ])
            .unwrap();
        let comments = e.core.comments_for_object(&e.me, e.space, scena).unwrap();
        let cv = comments.iter().find(|x| x.info.id == c).expect("il commento c'è ancora");
        assert_eq!(cv.info.block, Some(primo));
        assert_eq!((cv.info.from, cv.info.to), (Some(7 + len_primo), Some(11 + len_primo)));
        assert!(!cv.info.detached, "{cv:?}");
        // Un paragrafo cancellato davvero (non unito): il commento resta staccato.
        let o = e.core.get_object(&e.me, e.space, scena).unwrap().object;
        let only = o.body.as_ref().unwrap()[0].clone();
        let terzo = Block::paragraph(vec![Segment::text("Il vento.")]);
        let tid = terzo.id;
        e.core.apply_ops(&e.me, e.space, scena, vec![Op::InsertBlock { after: Some(only.id), block: terzo }]).unwrap();
        let c3 = e.core.create_comment(&e.me, e.space, NewComment { da: None, a: None, citazione: None, ..req(tid) }).unwrap().object.id;
        let t = e.core.get_object(&e.me, e.space, scena).unwrap().object.body.unwrap()[1].clone();
        e.core.apply_ops(&e.me, e.space, scena, vec![Op::DeleteBlock { id: tid, base: t.hash() }]).unwrap();
        let comments = e.core.comments_for_object(&e.me, e.space, scena).unwrap();
        let cv = comments.iter().find(|x| x.info.id == c3).unwrap();
        assert_eq!(cv.info.block, Some(tid));
    }

    /// A `NewComment` anchored to the block, spanning characters 7..11 with the quote
    /// «Anna» and a sample body text.
    fn req(blocco: Uuid) -> NewComment {
        NewComment {
            blocco,
            da: Some(7),
            a: Some(11),
            citazione: Some("Anna".into()),
            in_risposta_a: None,
            body: vec![Block::paragraph(vec![Segment::text("Controlla il tempo verbale.")])],
        }
    }

    /// Comment lifecycle: create, list by object and block, resolve, and delete.
    #[test]
    fn crea_elenca_risolve_elimina() {
        let e = env();
        let (scena, blocco) = scena_con_paragrafo(&e);
        let mut rx = e.core.subscribe();

        let view = e.core.create_comment(&e.me, e.space, req(blocco)).unwrap();
        let cid = view.object.id;
        assert!(view.object.is_comment());
        assert_eq!(view.object.comment_block(), Some(blocco));
        assert_eq!(view.object.comment_status(), STATUS_OPEN);

        // Evento CommentsChanged con l'oggetto target.
        let mut got = None;
        while let Ok(ev) = rx.try_recv() {
            if let Event::CommentsChanged { object, .. } = ev {
                got = Some(object);
            }
        }
        assert_eq!(got, Some(scena));

        // La vista per oggetto lo contiene, con il testo.
        let list = e.core.comments_for_object(&e.me, e.space, scena).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].info.id, cid);
        assert_eq!(list[0].info.block, Some(blocco));
        assert_eq!(list[0].info.quote.as_deref(), Some("Anna"));
        assert_eq!(list[0].testo, "Controlla il tempo verbale.");

        // Anche la vista per blocco.
        assert_eq!(e.core.comments_for_block(&e.me, e.space, blocco).unwrap().len(), 1);

        // I commenti non sono nell'albero né nell'elenco per tipo.
        assert!(e.core.tree(&e.me, e.space, None).unwrap().iter().all(|n| n.info.id != cid));
        assert!(e.core.list_objects(&e.me, e.space).unwrap().iter().all(|o| o.id != cid));

        // Risolvi.
        e.core.set_comment_status(&e.me, e.space, cid, STATUS_RESOLVED).unwrap();
        let list = e.core.comments_for_object(&e.me, e.space, scena).unwrap();
        assert_eq!(list[0].info.status, STATUS_RESOLVED);
        assert!(matches!(
            e.core.set_comment_status(&e.me, e.space, cid, "boh"),
            Err(CoreError::Invalid(_))
        ));

        // Elimina: via il commento.
        e.core.delete_comment(&e.me, e.space, cid).unwrap();
        assert!(e.core.comments_for_object(&e.me, e.space, scena).unwrap().is_empty());
        assert!(matches!(
            e.core.delete_comment(&e.me, e.space, cid),
            Err(CoreError::NotFound(_))
        ));
    }

    /// Replies form a thread, and deleting the root deletes the whole thread.
    #[test]
    fn thread_di_risposte() {
        let e = env();
        let (scena, blocco) = scena_con_paragrafo(&e);
        let c1 = e.core.create_comment(&e.me, e.space, req(blocco)).unwrap().object.id;
        let mut r2 = req(blocco);
        r2.in_risposta_a = Some(c1);
        r2.body = vec![Block::paragraph(vec![Segment::text("Sono d'accordo.")])];
        let c2 = e.core.create_comment(&e.me, e.space, r2).unwrap().object.id;
        let mut r3 = req(blocco);
        r3.in_risposta_a = Some(c2);
        let c3 = e.core.create_comment(&e.me, e.space, r3).unwrap().object.id;

        let list = e.core.comments_for_object(&e.me, e.space, scena).unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list.iter().find(|c| c.info.id == c2).unwrap().info.parent, Some(c1));

        // Eliminare il primo toglie tutto il thread.
        e.core.delete_comment(&e.me, e.space, c1).unwrap();
        assert!(e.core.comments_for_object(&e.me, e.space, scena).unwrap().is_empty());
        assert!(matches!(
            e.core.get_object(&e.me, e.space, c3),
            Err(CoreError::NotFound(_))
        ));
    }

    /// Detached comments, status change only on comments, replies on the same block, and
    /// comments follow the object into the trash and back.
    #[test]
    fn staccati_controlli_e_cestino() {
        let e = env();
        let (scena, blocco) = scena_con_paragrafo(&e);
        let c1 = e.core.create_comment(&e.me, e.space, req(blocco)).unwrap().object;
        assert_eq!(c1.comment_object(), Some(scena));

        // Lo stato si cambia solo ai commenti.
        assert!(matches!(
            e.core.set_comment_status(&e.me, e.space, scena, STATUS_RESOLVED),
            Err(CoreError::NotFound(_))
        ));
        assert!(!e.core.get_object(&e.me, e.space, scena).unwrap().object.fields.contains_key(COMMENT_STATUS));

        // Non si commenta il testo di un commento.
        let cblock = c1.body.as_ref().unwrap()[0].id;
        assert!(matches!(e.core.create_comment(&e.me, e.space, req(cblock)), Err(CoreError::Invalid(_))));

        // La risposta sta sul blocco del commento a cui risponde.
        let altro = Block::paragraph(vec![Segment::text("Altro paragrafo.")]);
        let altro_id = altro.id;
        e.core.apply_ops(&e.me, e.space, scena, vec![Op::InsertBlock { after: Some(blocco), block: altro }]).unwrap();
        let mut r = req(altro_id);
        r.in_risposta_a = Some(c1.id);
        assert!(matches!(e.core.create_comment(&e.me, e.space, r), Err(CoreError::Invalid(_))));
        let mut r = req(blocco);
        r.in_risposta_a = Some(c1.id);
        let c2 = e.core.create_comment(&e.me, e.space, r).unwrap().object.id;
        let c3 = e.core.create_comment(&e.me, e.space, req(altro_id)).unwrap().object.id;

        // Il paragrafo commentato sparisce: i commenti restano, staccati, in fondo.
        let base = e.core.get_object(&e.me, e.space, scena).unwrap().hashes[&blocco];
        e.core.apply_ops(&e.me, e.space, scena, vec![Op::DeleteBlock { id: blocco, base }]).unwrap();
        let list = e.core.comments_for_object(&e.me, e.space, scena).unwrap();
        let ids: Vec<(Uuid, bool)> = list.iter().map(|c| (c.info.id, c.info.detached)).collect();
        assert_eq!(ids, vec![(c3, false), (c1.id, true), (c2, true)]);

        // Nel cestino i commenti vanno con l'oggetto e tornano con lui; il conteggio è degli oggetti.
        let entry = e.core.trash_object(&e.me, e.space, scena).unwrap();
        assert_eq!(entry.count, 1);
        let trash = e.core.trash(&e.me).unwrap().id;
        assert!(e.core.comments_for_object(&e.me, e.space, scena).unwrap().is_empty());
        assert_eq!(e.core.comments_for_object(&e.me, trash, scena).unwrap().len(), 3);
        e.core.restore_object(&e.me, scena).unwrap();
        assert_eq!(e.core.comments_for_object(&e.me, e.space, scena).unwrap().len(), 3);

        // Eliminato per sempre: via anche i commenti.
        e.core.trash_object(&e.me, e.space, scena).unwrap();
        assert_eq!(e.core.purge_object(&e.me, scena).unwrap(), 1);
        assert!(e.core.get_object(&e.me, trash, c3).is_err());
        assert!(e.core.get_object(&e.me, e.space, c3).is_err());
    }

    /// A comment file deleted outside the app is noticed and the comment is dropped.
    #[test]
    fn file_del_commento_cancellato_fuori_dall_app() {
        let e = env();
        let (scena, blocco) = scena_con_paragrafo(&e);
        let cid = e.core.create_comment(&e.me, e.space, req(blocco)).unwrap().object.id;
        let mut rx = e.core.subscribe();
        let path = e.core.object_file(&e.me, e.space, cid).unwrap();
        std::fs::remove_file(path).unwrap();
        e.core.handle_file_change(cs_store::FileChange { space: e.space, id: cid });
        let evs: Vec<Event> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert!(evs.contains(&Event::CommentsChanged { space: e.space, object: scena }), "{evs:?}");
        assert!(e.core.comments_for_object(&e.me, e.space, scena).unwrap().is_empty());
    }

    /// Creating a comment validates the block, the same space, the range and the parent.
    #[test]
    fn blocco_valido_e_stesso_spazio() {
        let e = env();
        let (scena, blocco) = scena_con_paragrafo(&e);
        // Blocco inesistente.
        assert!(matches!(
            e.core.create_comment(&e.me, e.space, req(Uuid::now_v7())),
            Err(CoreError::NotFound(_))
        ));
        // Un oggetto intero non è un blocco.
        assert!(matches!(
            e.core.create_comment(&e.me, e.space, req(scena)),
            Err(CoreError::Invalid(_))
        ));
        // Intervallo assurdo.
        let mut bad = req(blocco);
        bad.da = Some(10);
        bad.a = Some(2);
        assert!(matches!(e.core.create_comment(&e.me, e.space, bad), Err(CoreError::Invalid(_))));
        // Genitore inesistente.
        let mut bad = req(blocco);
        bad.in_risposta_a = Some(Uuid::now_v7());
        assert!(matches!(e.core.create_comment(&e.me, e.space, bad), Err(CoreError::NotFound(_))));
        // Un altro spazio non vede il blocco.
        let other = e.core.create_space(&e.me, "Altro").unwrap().id;
        assert!(matches!(
            e.core.create_comment(&e.me, other, req(blocco)),
            Err(CoreError::NotFound(_)) | Err(CoreError::Invalid(_))
        ));
    }
}

