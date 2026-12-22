//! Suggestions: proposed changes to a text, to accept or reject (see `docs/revisione.md`).
//!
//! A suggestion is a comment anchored to a block with the `proposta` field: so it inherits
//! the comments' replies, permissions, status and cache, and is discussed like any comment.
//! A proposal concerns a top-level block:
//! - `modifica` (edit): the block as it should be;
//! - `eliminazione` (deletion): removing the block, or a range of consecutive blocks;
//! - `inserimento` (insertion): new blocks after a block (or at the beginning);
//! - `spostamento` (move): one or more consecutive blocks (for example a chapter with its
//!   text) to move after another block (or to the beginning);
//! - `campo` (field): a new value for a field of the document (with the starting value);
//! - `oggetto` (object): a new element (for example a character sheet), created only on
//!   acceptance.
//!
//! Field and object proposals have no block: they live on the document.
//!
//! A proposal keeps the block it started from (`prima`, with its fingerprint): if the text
//! changes before someone accepts it, the app merges it three-way instead of applying it
//! blindly. Each person has at most one open proposal per block: resubmitting updates it.

use cs_model::{
    Block, BlockHash, Object, Uuid, COMMENT_AUTHOR, COMMENT_BLOCK, COMMENT_DECIDED_AT, COMMENT_DECIDED_BY,
    COMMENT_OBJECT, COMMENT_PROPOSAL, COMMENT_STATUS, COMMENT_TYPE, STATUS_ACCEPTED, STATUS_OPEN, STATUS_REJECTED,
};
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::time::now_rfc3339;
use crate::{lock, Actor, Core, CoreError, Event, ObjectView, Op, Permission, Result};

/// What a suggestion proposes to do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalKind {
    #[default]
    /// Change a block to the proposed version.
    Modifica,
    /// Remove a block, or a range of consecutive blocks.
    Eliminazione,
    /// Insert new blocks into the text.
    Inserimento,
    /// Blocks to move to another point of the text.
    Spostamento,
    /// The value of a field of the document.
    Campo,
    /// A new element, created on acceptance.
    Oggetto,
}

impl ProposalKind {
    /// Whether the proposal is about text (a block) rather than the whole document: one of
    /// `Modifica`, `Eliminazione`, `Inserimento` or `Spostamento`.
    pub fn on_text(self) -> bool {
        matches!(self, ProposalKind::Modifica | ProposalKind::Eliminazione | ProposalKind::Inserimento | ProposalKind::Spostamento)
    }
}

/// The proposal stored in the suggestion, describing the intended change precisely enough
/// to apply, merge or reject it later.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Proposal {
    /// What the proposal does.
    pub azione: ProposalKind,
    /// The block it started from (edit, deletion): the base of a three-way merge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prima: Option<Block>,
    /// The fingerprint of `prima`, to notice the text changed before accepting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prima_hash: Option<BlockHash>,
    /// The proposed block (edit).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dopo: Option<Block>,
    /// The blocks to insert (insertion), after `dopo_il_blocco` (at the start if it's
    /// missing).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nuovi: Vec<Block>,
    /// The block after which the new or moved blocks go (`None`: at the start).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dopo_il_blocco: Option<Uuid>,
    /// The blocks to move (a move), in order: they go after `dopo_il_blocco`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocchi: Vec<Uuid>,
    /// The start of the first block to move, or the title of a range to delete, to describe
    /// the proposal even when the text has changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etichetta: Option<String>,
    /// The start of the block after which the moved blocks go (see `etichetta`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etichetta_dove: Option<String>,
    /// The field (a field proposal).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub campo: Option<String>,
    /// The field's value when the proposal was made (`null` if empty): if it changed,
    /// accepting asks for confirmation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valore_prima: Option<Value>,
    /// The proposed value (`null` to empty the field).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valore: Option<Value>,
    /// The new element's type (an object proposal); its text is in `nuovi`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tipo: Option<String>,
    /// The new element's fields.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub campi: BTreeMap<String, Value>,
    /// Where to put the new element in the tree (`None`: at the first level).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genitore: Option<Uuid>,
    /// The element created, after the acceptance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creato: Option<Uuid>,
    /// A range deletion (`Eliminazione` with `blocchi`, 6 dicembre 2026): the blocks as
    /// they were when proposed, to notice a change before accepting. `prima` stays empty, so
    /// an older app that only knows single-block deletions refuses it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prime: Vec<Block>,
    /// A range deletion made by «Dividi…»: the child that holds the copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copiati_in: Option<Uuid>,
}

/// A proposal as the editor sends it in revision mode: the action, the anchor and the data
/// the action needs.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct NewProposal {
    /// What the proposal does.
    pub azione: ProposalKind,
    /// The block to modify or delete.
    #[serde(default)]
    pub blocco: Option<Uuid>,
    /// The fingerprint of the block the editor started from.
    #[serde(default)]
    pub base: Option<BlockHash>,
    /// The block as it was in the editor before the proposal.
    #[serde(default)]
    pub prima: Option<Block>,
    /// The proposed block (for an edit).
    #[serde(default)]
    pub dopo: Option<Block>,
    /// The blocks to insert (for an insertion), after `dopo_il_blocco`.
    #[serde(default)]
    pub nuovi: Vec<Block>,
    /// The block the new or moved blocks go after (`None`: at the start).
    #[serde(default)]
    pub dopo_il_blocco: Option<Uuid>,
    /// A move: the blocks to move, consecutive and in order.
    #[serde(default)]
    pub blocchi: Vec<Uuid>,
    /// A field proposal: the field (`null` value empties it).
    #[serde(default)]
    pub campo: Option<String>,
    /// The proposed value (`null` to empty the field).
    #[serde(default)]
    pub valore: Option<Value>,
    /// An object proposal: the new element's type (its text is in `nuovi`).
    #[serde(default)]
    pub tipo: Option<String>,
    /// An object proposal: the new element's fields.
    #[serde(default)]
    pub campi: BTreeMap<String, Value>,
    /// An object proposal: where to put it in the tree (`None`: first level).
    #[serde(default)]
    pub genitore: Option<Uuid>,
    /// A range deletion made by «Dividi…»: the child that holds the copy.
    #[serde(default)]
    pub copiati_in: Option<Uuid>,
    /// A range deletion made by «Dividi…»: the blocks as the children copied them (the
    /// snapshot), so a change arrived in between asks for confirmation. Set only inside the
    /// core, never from a request (`serde(skip)`); empty: the current text.
    #[serde(skip)]
    pub prime: Vec<Block>,
    /// A range deletion made by «Dividi…»: the child's title, for the label (a scene break has
    /// no text to take it from). Set only inside the core (`serde(skip)`).
    #[serde(skip)]
    pub etichetta: Option<String>,
}

/// The outcome of "accept all" / "reject all" on a document.
#[derive(Debug, Clone, Default, Serialize)]
pub struct BulkOutcome {
    /// How many suggestions were decided.
    pub done: usize,
    /// Suggestions not accepted because the text changed: they need merging one by one.
    pub conflicts: Vec<Uuid>,
}

/// The start of a block's text, to describe a move: at most 60 characters, with whitespace
/// collapsed and a `…` appended when it was cut.
fn block_label(b: &Block) -> String {
    let text = crate::history::block_text(b);
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = text.chars().take(60).collect();
    if text.chars().count() > 60 {
        out.push('…');
    }
    out
}

impl Core {
    /// The proposal stored in a suggestion comment, if it has one: reads and parses the
    /// `proposta` field; `None` when the field is missing or unparsable.
    fn proposal_of(o: &Object) -> Option<Proposal> {
        serde_json::from_value(o.fields.get(COMMENT_PROPOSAL)?.clone()).ok()
    }

    /// Sends proposals made in revision mode on a document: creates the suggestions, or
    /// updates the same person's open ones on the same blocks.
    ///
    /// Requires the comment permission on the document. Returns the ids of the created or
    /// updated suggestions, in the order of the proposals.
    pub fn suggest(&self, actor: &Actor, space: Uuid, object: Uuid, proposals: Vec<NewProposal>) -> Result<Vec<Uuid>> {
        self.suggest_via(actor, space, object, proposals, None)
    }

    /// Suggestions, including ones written by the AI on the user's behalf (`via`). AI ones
    /// don't replace hand-written suggestions, nor those of another dialog.
    ///
    /// Like [`Core::suggest`], but the new comments also record the AI dialog they come
    /// from; the "same person, same block" update only matches suggestions of the same
    /// dialog. All the proposals are checked before writing any: one that is not valid refuses
    /// them all. Emits [`Event::CommentsChanged`] for the document.
    pub fn suggest_via(
        &self,
        actor: &Actor,
        space: Uuid,
        object: Uuid,
        proposals: Vec<NewProposal>,
        via: Option<&crate::comment::ViaAi>,
    ) -> Result<Vec<Uuid>> {
        // Suggerire è commentare: basta il permesso di commentare il documento.
        self.authorize_on(actor, space, Some(object), Permission::Comment)?;
        let mut ids = Vec::new();
        {
            let _w = lock(&self.writer);
            self.require_writable(space)?;
            let doc = self.load(space, object)?;
            let mine: Vec<(Uuid, Object)> = lock(&self.index)
                .comments_for_object(space, object)?
                .into_iter()
                .filter(|c| c.author.is_some_and(|a| actor.is(a)) && c.status == STATUS_OPEN && c.parent.is_none())
                .filter_map(|c| self.store.read_object(space, c.id).ok().map(|s| (c.id, s.object)))
                .filter(|(_, o)| o.fields.contains_key(COMMENT_PROPOSAL))
                .filter(|(_, o)| {
                    o.fields.get(cs_model::COMMENT_AI_DIALOG).and_then(|v| v.as_str()) == via.map(|v| v.dialogo.to_string()).as_deref()
                })
                .collect();
            // Prima si controllano tutte: o si salvano tutte o nessuna (6 dicembre 2026).
            let checked = proposals
                .into_iter()
                .map(|p| {
                    if p.azione.on_text() {
                        let body = doc.body.as_deref().ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-questo-elemento-non-ha-testo-2")))?;
                        let (a, q) = self.check_proposal(body, p)?;
                        Ok((Some(a), q))
                    } else {
                        Ok((None, self.check_object_proposal(space, &doc, p)?))
                    }
                })
                .collect::<Result<Vec<_>>>()?;
            for (anchor, proposal) in checked {
                // La stessa persona, lo stesso blocco (o lo stesso primo blocco inserito, o lo
                // stesso campo): si aggiorna. Un elemento nuovo è sempre una proposta a sé.
                let key = |q: &Proposal, a: Option<Uuid>| match q.azione {
                    ProposalKind::Inserimento => Some((q.azione, q.nuovi.first().map(|b| b.id.to_string()))),
                    ProposalKind::Spostamento => Some((q.azione, q.blocchi.first().map(|b| b.to_string()))),
                    ProposalKind::Campo => Some((q.azione, q.campo.clone())),
                    ProposalKind::Oggetto => None,
                    // Un intervallo non si confonde con l'eliminazione del suo primo blocco.
                    ProposalKind::Eliminazione if !q.blocchi.is_empty() => Some((q.azione, q.blocchi.first().map(|b| format!("intervallo:{b}")))),
                    _ => Some((q.azione, a.map(|a| a.to_string()))),
                };
                let existing = mine.iter().find(|(_, o)| {
                    let k = key(&proposal, anchor);
                    k.is_some() && Self::proposal_of(o).is_some_and(|q| key(&q, o.comment_block()) == k)
                });
                let value = serde_json::to_value(&proposal).map_err(|e| CoreError::Invalid(e.to_string()))?;
                match existing {
                    Some((id, _)) => {
                        self.apply_ops_locked(
                            actor,
                            space,
                            *id,
                            vec![
                                Op::SetField { field: COMMENT_PROPOSAL.into(), value: Some(value) },
                                Op::SetField { field: COMMENT_BLOCK.into(), value: anchor.map(|a| json!(a.to_string())) },
                            ],
                            true,
                        )?;
                        ids.push(*id);
                    }
                    None => {
                        let mut c = Object::with_body(COMMENT_TYPE);
                        if let Some(a) = anchor {
                            c.fields.insert(COMMENT_BLOCK.into(), json!(a.to_string()));
                        }
                        c.fields.insert(COMMENT_STATUS.into(), json!(STATUS_OPEN));
                        c.fields.insert(COMMENT_AUTHOR.into(), json!(actor.author.to_string()));
                        c.fields.insert(COMMENT_OBJECT.into(), json!(object.to_string()));
                        c.fields.insert(COMMENT_PROPOSAL.into(), value);
                        if let Some(v) = via {
                            v.scrivi(&mut c.fields);
                        }
                        c.body = Some(Vec::new());
                        self.persist(actor, space, &mut c)?;
                        ids.push(c.id);
                    }
                }
            }
        }
        self.emit(Event::CommentsChanged { space, object });
        Ok(ids)
    }

    /// Checks a proposal against the current text; returns the block to anchor it to.
    ///
    /// For an edit/deletion finds the target block (missing: `NotFound`), normalizes the
    /// blocks, and keeps the editor's base (or the current block) with its fingerprint. An
    /// insertion validates the new blocks (no duplicate ids) and picks the anchor; a move
    /// validates that the blocks exist, aren't repeated, don't include the destination, and
    /// that moving isn't a no-op; a range deletion wants consecutive blocks, in order, and
    /// keeps a snapshot of them. Field/object proposals are rejected here.
    fn check_proposal(&self, body: &[Block], p: NewProposal) -> Result<(Uuid, Proposal)> {
        let find = |id: Uuid| body.iter().find(|b| b.id == id);
        match p.azione {
            ProposalKind::Eliminazione if !p.blocchi.is_empty() => {
                // Un intervallo: blocchi consecutivi del testo, in ordine, senza ripetizioni.
                let start = body
                    .iter()
                    .position(|b| b.id == p.blocchi[0])
                    .ok_or_else(|| CoreError::NotFound(cs_i18n::tr!("core-blocco", id = p.blocchi[0])))?;
                for (i, id) in p.blocchi.iter().enumerate() {
                    if body.get(start + i).map(|b| b.id) != Some(*id) {
                        if find(*id).is_none() {
                            return Err(CoreError::NotFound(cs_i18n::tr!("core-blocco", id = id)));
                        }
                        return Err(CoreError::Invalid(cs_i18n::tr!("core-intervallo-non-consecutivo")));
                    }
                }
                // I blocchi com'erano: quelli dell'istantanea di «Dividi…» (ciò che i figli hanno
                // copiato), se ci sono e sono gli stessi; se no quelli di adesso.
                let current = &body[start..start + p.blocchi.len()];
                let same_ids = p.prime.len() == current.len() && p.prime.iter().zip(current).all(|(a, b)| a.id == b.id);
                let prime = if same_ids { p.prime } else { current.to_vec() };
                // L'etichetta: il titolo del figlio (da «Dividi…»), se no l'inizio del primo blocco.
                let etichetta = p.etichetta.or_else(|| prime.first().map(block_label)).filter(|e| !e.is_empty());
                Ok((p.blocchi[0], Proposal { azione: p.azione, blocchi: p.blocchi, prime, copiati_in: p.copiati_in, etichetta, ..Proposal::default() }))
            }
            ProposalKind::Modifica | ProposalKind::Eliminazione => {
                let id = p.blocco.ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-manca-blocco-proposta")))?;
                let current = find(id).ok_or_else(|| CoreError::NotFound(cs_i18n::tr!("core-blocco", id = id)))?;
                let dopo = match p.azione {
                    ProposalKind::Modifica => {
                        let mut d = p.dopo.ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-manca-testo-proposto")))?;
                        if d.id != id {
                            return Err(CoreError::Invalid(cs_i18n::tr!("core-blocco-proposto-ha-altro-id")));
                        }
                        d.normalize();
                        Some(d)
                    }
                    _ => None,
                };
                // La base: il blocco da cui è partito l'editor, o quello attuale.
                let prima = p.prima.map(|mut b| {
                    b.normalize();
                    b
                });
                let prima = prima.filter(|b| b.id == id).unwrap_or_else(|| current.clone());
                let prima_hash = Some(p.base.unwrap_or_else(|| prima.hash()));
                Ok((id, Proposal { azione: p.azione, prima: Some(prima), prima_hash, dopo, ..Proposal::default() }))
            }
            ProposalKind::Inserimento => {
                if p.nuovi.is_empty() {
                    return Err(CoreError::Invalid(cs_i18n::tr!("core-niente-inserire")));
                }
                let mut nuovi = p.nuovi;
                for b in &mut nuovi {
                    b.normalize();
                    if find(b.id).is_some() {
                        return Err(CoreError::Invalid(cs_i18n::tr!("core-blocco-inserire-c-gia")));
                    }
                }
                // Ancorato al blocco dopo cui va, o al primo del testo se va all'inizio.
                let anchor = match p.dopo_il_blocco {
                    Some(a) if find(a).is_some() => a,
                    Some(a) => return Err(CoreError::NotFound(cs_i18n::tr!("core-blocco", id = a))),
                    None => body
                        .first()
                        .map(|b| b.id)
                        .ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-testo-vuoto-non-c-dove")))?,
                };
                Ok((anchor, Proposal { azione: p.azione, nuovi, dopo_il_blocco: p.dopo_il_blocco, ..Proposal::default() }))
            }
            ProposalKind::Spostamento => {
                let first = *p.blocchi.first().ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-niente-spostare")))?;
                let mut seen = std::collections::HashSet::new();
                for b in &p.blocchi {
                    if find(*b).is_none() {
                        return Err(CoreError::NotFound(cs_i18n::tr!("core-blocco", id = b)));
                    }
                    if !seen.insert(*b) {
                        return Err(CoreError::Invalid(cs_i18n::tr!("core-blocco-spostare-ripetuto")));
                    }
                }
                let dove = match p.dopo_il_blocco {
                    Some(a) if p.blocchi.contains(&a) => return Err(CoreError::Invalid(cs_i18n::tr!("core-blocco-non-sposta-dopo-se"))),
                    Some(a) => Some(find(a).ok_or_else(|| CoreError::NotFound(cs_i18n::tr!("core-blocco", id = a)))?),
                    None => None,
                };
                // Uno spostamento che lascia tutto com'è non è una proposta.
                let pos = |id: Uuid| body.iter().position(|b| b.id == id);
                let before_first = pos(first).and_then(|i| i.checked_sub(1)).map(|i| body[i].id);
                let consecutive = p.blocchi.windows(2).all(|w| pos(w[1]) == pos(w[0]).map(|i| i + 1));
                if consecutive && before_first == p.dopo_il_blocco {
                    return Err(CoreError::Invalid(cs_i18n::tr!("core-blocchi-sono-gia-quel-punto")));
                }
                Ok((
                    first,
                    Proposal {
                        azione: p.azione,
                        etichetta: find(first).map(block_label),
                        etichetta_dove: dove.map(block_label),
                        blocchi: p.blocchi,
                        dopo_il_blocco: p.dopo_il_blocco,
                        ..Proposal::default()
                    },
                ))
            }
            ProposalKind::Campo | ProposalKind::Oggetto => Err(CoreError::Invalid(cs_i18n::tr!("core-questa-proposta-non-riguarda-testo"))),
        }
    }

    /// The values of the fields, checked and normalized against the type's schema.
    ///
    /// Each key must be a declared field of `type_key` (else [`CoreError::Invalid`]);
    /// `null` values are skipped, and values are normalized to the field's kind. Returns
    /// the map of non-empty values.
    fn normalized_fields(&self, space: Uuid, type_key: &str, fields: BTreeMap<String, Value>) -> Result<BTreeMap<String, Value>> {
        let schema = self.schema_for(space);
        let ty = schema.type_def(type_key);
        let mut out = BTreeMap::new();
        for (k, v) in fields {
            let def = ty.and_then(|t| t.field(&k)).ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-tipo-non-ha-campo", type_key = type_key, k = k)))?;
            if v.is_null() {
                continue;
            }
            let v = cs_schema::normalize_value(&def.kind, &v).map_err(|e| CoreError::Invalid(format!("«{}»: {e}", def.label)))?;
            if let Some(v) = v {
                out.insert(k, v);
            }
        }
        Ok(out)
    }

    /// Checks a field or object proposal against the document `doc`.
    ///
    /// A field proposal normalizes the value if the field is schema-declared, handles the
    /// special `Lingua` ("language") field, keeps free fields as-is, and records the value
    /// before the proposal; proposing the current value is an error. An object proposal
    /// validates the type, normalizes the fields (at least one non-empty), normalizes the
    /// body, and checks the parent still loads.
    fn check_object_proposal(&self, space: Uuid, doc: &Object, p: NewProposal) -> Result<Proposal> {
        match p.azione {
            ProposalKind::Campo => {
                let campo = p.campo.filter(|c| !c.trim().is_empty()).ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-manca-campo")))?;
                let valore = p.valore.unwrap_or(Value::Null);
                let declared = self.schema_for(space).type_def(&doc.type_key).is_some_and(|t| t.field(&campo).is_some());
                // Un campo che lo schema non dichiara: «Quando» (che hanno tutti i tipi) o un
                // campo libero che l'elemento ha già; il valore resta com'è.
                let valore = if !declared && campo == crate::OBJECT_LANG_FIELD {
                    // «Lingua», che hanno tutti i tipi: un'etichetta di lingua, o niente (eredita).
                    crate::lingua::normalize_field(Some(valore))?.unwrap_or(Value::Null)
                } else if declared || !(campo == crate::OBJECT_DATE_FIELD || doc.fields.contains_key(&campo)) {
                    let mut norm = self.normalized_fields(space, &doc.type_key, BTreeMap::from([(campo.clone(), valore)]))?;
                    norm.remove(&campo).unwrap_or(Value::Null)
                } else {
                    match valore {
                        Value::String(s) if s.trim().is_empty() => Value::Null,
                        v => v,
                    }
                };
                let valore_prima = doc.fields.get(&campo).cloned().unwrap_or(Value::Null);
                if valore == valore_prima {
                    return Err(CoreError::Invalid(cs_i18n::tr!("core-campo-ha-gia-questo-valore", campo = campo)));
                }
                Ok(Proposal { azione: p.azione, campo: Some(campo), valore_prima: Some(valore_prima), valore: Some(valore), ..Proposal::default() })
            }
            ProposalKind::Oggetto => {
                let tipo = p.tipo.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()).ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-manca-tipo")))?;
                let schema = self.schema_for(space);
                let def = schema.type_def(&tipo).ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-tipo-non-esiste", tipo = tipo)))?;
                let has_body = def.body;
                let campi = self.normalized_fields(space, &tipo, p.campi)?;
                if campi.is_empty() {
                    return Err(CoreError::Invalid(cs_i18n::tr!("core-elemento-nuovo-non-ha-nessun")));
                }
                let mut nuovi = if has_body { p.nuovi } else { Vec::new() };
                for b in &mut nuovi {
                    b.normalize();
                }
                if let Some(g) = p.genitore {
                    self.load(space, g)?;
                }
                Ok(Proposal { azione: p.azione, tipo: Some(tipo), campi, nuovi, genitore: p.genitore, ..Proposal::default() })
            }
            _ => Err(CoreError::Invalid(cs_i18n::tr!("core-questa-proposta-riguarda-testo"))),
        }
    }

    /// The open suggestion, its document and its proposal.
    ///
    /// Loads the comment's info from the index: missing comment or wrong space is
    /// [`CoreError::NotFound`]; no `proposta` field or a decided status is
    /// [`CoreError::Invalid`]. Returns (the comment object, its document, the proposal).
    fn open_suggestion(&self, space: Uuid, id: Uuid) -> Result<(Object, Uuid, Proposal)> {
        let info = lock(&self.index).comment_info(id)?.filter(|c| c.space == space).ok_or_else(|| CoreError::NotFound(cs_i18n::tr!("core-suggerimento", id = id)))?;
        let o = self.store.read_object(space, id)?.object;
        let proposal = Self::proposal_of(&o).ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-questo-commento-non-suggerimento")))?;
        if info.status != STATUS_OPEN {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-suggerimento-gia", v0 = info.status)));
        }
        let object = info.object.ok_or_else(|| CoreError::NotFound(cs_i18n::tr!("core-documento-suggerimento")))?;
        Ok((o, object, proposal))
    }

    /// Accepts a suggestion: applies the proposal to the text.
    ///
    /// As-is, the proposal is applied straight from its base: if the block has changed in the
    /// meantime, that's a conflict. Then the app merges and sends back `block` (the merged
    /// block, for an edit) and `base` (the current block's fingerprint); for a deletion, `base`
    /// is enough ("delete anyway"). For a field or a range of blocks that changed in the
    /// meantime ([`CoreError::Changed`]), `forza` is needed
    /// ("accept anyway").
    ///
    /// Requires text-editing permission on the document ([`Permission`] via `authorize_text`).
    /// Applies the operations, credits the accepted blocks' author(s), and marks the
    /// suggestion accepted ([`STATUS_ACCEPTED`]). A field or object proposal goes to
    /// `accept_object_proposal`. Returns the resulting object view.
    pub fn accept_suggestion(
        &self,
        actor: &Actor,
        space: Uuid,
        id: Uuid,
        block: Option<Block>,
        base: Option<BlockHash>,
        forza: bool,
    ) -> Result<ObjectView> {
        let (c, object, p) = self.open_suggestion(space, id)?;
        self.authorize_text(actor, space, object)?;
        if !p.azione.on_text() {
            return self.accept_object_proposal(actor, space, id, object, p, forza);
        }
        let suggester = c.fields.get(COMMENT_AUTHOR).and_then(|v| v.as_str()).and_then(|s| s.parse::<Uuid>().ok());
        let mut touched = Vec::new();
        let ops = match p.azione {
            ProposalKind::Modifica => {
                let mut block = block.or_else(|| p.dopo.clone()).ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-proposta-senza-testo")))?;
                block.normalize();
                let base = base.or(p.prima_hash).ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-proposta-senza-base")))?;
                if p.dopo.as_ref().is_some_and(|d| d.id != block.id) {
                    return Err(CoreError::Invalid(cs_i18n::tr!("core-blocco-unito-ha-altro-id")));
                }
                touched.push(block.id);
                vec![Op::UpdateBlock { id: block.id, base, block }]
            }
            ProposalKind::Eliminazione if !p.blocchi.is_empty() => {
                // I blocchi che ci sono ancora; cambiati dopo la proposta: solo con `forza`.
                let doc = self.load(space, object)?;
                let body = doc.body.unwrap_or_default();
                let left: Vec<&Block> = p.blocchi.iter().filter_map(|id| body.iter().find(|b| b.id == *id)).collect();
                let changed = left
                    .iter()
                    .filter(|b| p.prime.iter().find(|x| x.id == b.id).is_none_or(|x| x.hash() != b.hash()))
                    .count();
                if changed > 0 && !forza {
                    return Err(CoreError::Changed(cs_i18n::tr!("core-intervallo-cambiato", n = changed)));
                }
                left.iter().map(|b| Op::DeleteBlock { id: b.id, base: b.hash() }).collect()
            }
            ProposalKind::Eliminazione => {
                let prima = p.prima.as_ref().ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-proposta-senza-base")))?;
                vec![Op::DeleteBlock { id: prima.id, base: base.or(p.prima_hash).unwrap_or_else(|| prima.hash()) }]
            }
            ProposalKind::Inserimento => {
                // Dopo il blocco indicato, se c'è ancora; se no in fondo.
                let doc = self.load(space, object)?;
                let body = doc.body.unwrap_or_default();
                let mut after = match p.dopo_il_blocco {
                    Some(a) if body.iter().any(|b| b.id == a) => Some(a),
                    Some(_) => body.last().map(|b| b.id),
                    None => None,
                };
                let mut ops = Vec::new();
                for b in &p.nuovi {
                    if body.iter().any(|x| x.id == b.id) {
                        return Err(CoreError::Invalid(cs_i18n::tr!("core-blocchi-proposti-sono-gia-testo")));
                    }
                    touched.push(b.id);
                    ops.push(Op::InsertBlock { after, block: b.clone() });
                    after = Some(b.id);
                }
                ops
            }
            ProposalKind::Spostamento => {
                // I blocchi che ci sono ancora, uno dopo l'altro, dopo il blocco indicato.
                let doc = self.load(space, object)?;
                let body = doc.body.unwrap_or_default();
                let has = |id: Uuid| body.iter().any(|b| b.id == id);
                let blocchi: Vec<Uuid> = p.blocchi.iter().copied().filter(|b| has(*b)).collect();
                if blocchi.is_empty() {
                    return Err(CoreError::Invalid(cs_i18n::tr!("core-blocchi-spostare-non-ci-sono")));
                }
                let mut after = match p.dopo_il_blocco {
                    Some(a) if has(a) => Some(a),
                    Some(_) => {
                        return Err(CoreError::Invalid(
                            cs_i18n::tr!("core-punto-cui-spostarli-non-c"),
                        ))
                    }
                    None => None,
                };
                let mut ops = Vec::new();
                for b in blocchi {
                    ops.push(Op::MoveBlock { id: b, after });
                    after = Some(b);
                }
                ops
            }
            ProposalKind::Campo | ProposalKind::Oggetto => unreachable!("gestite sopra"),
        };
        // Un intervallo i cui blocchi sono già stati tolti a mano: niente da fare, si chiude.
        let view = if ops.is_empty() { self.get_object(actor, space, object)? } else { self.apply_ops(actor, space, object, ops)? };
        // Il testo accettato è di chi l'ha proposto.
        if let Some(s) = suggester {
            let _w = lock(&self.writer);
            if let Err(e) = self.credit_blocks(space, object, &touched, s) {
                tracing::warn!("autori del suggerimento non aggiornati: {e}");
            }
        }
        self.decide(actor, space, id, STATUS_ACCEPTED)?;
        Ok(view)
    }

    /// Accepts a field or object proposal.
    ///
    /// A field proposal applies if the current value still equals `valore_prima`, or when
    /// `forza` is given (otherwise [`CoreError::Changed`]); a `null` proposed value empties
    /// the field. An object proposal creates the new element with the stored fields and
    /// body (the parent only if it still exists), then records the created id back in the
    /// suggestion. Both mark the suggestion accepted (see [`Core::decide`]).
    fn accept_object_proposal(&self, actor: &Actor, space: Uuid, id: Uuid, object: Uuid, p: Proposal, forza: bool) -> Result<ObjectView> {
        let view = match p.azione {
            ProposalKind::Campo => {
                let campo = p.campo.clone().ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-proposta-senza-campo")))?;
                let doc = self.load(space, object)?;
                let ora = doc.fields.get(&campo).cloned().unwrap_or(Value::Null);
                if !forza && Some(&ora) != p.valore_prima.as_ref() {
                    return Err(CoreError::Changed(cs_i18n::tr!("core-campo-cambiato-dopo-proposta", campo = campo)));
                }
                let valore = p.valore.clone().filter(|v| !v.is_null());
                self.apply_ops(actor, space, object, vec![Op::SetField { field: campo, value: valore }])?
            }
            _ => {
                let tipo = p.tipo.clone().ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-proposta-senza-tipo")))?;
                let fields = self.normalized_fields(space, &tipo, p.campi.clone())?;
                let has_body = self.schema_for(space).type_def(&tipo).is_none_or(|t| t.body);
                // Il genitore, se c'è ancora; se no al primo livello.
                let parent = p.genitore.filter(|g| self.load(space, *g).is_ok());
                let nuovo = self.create_object(
                    actor,
                    space,
                    crate::NewObject {
                        type_key: tipo,
                        parent,
                        position: None,
                        fields,
                        body: has_body.then(|| p.nuovi.clone()),
                        has_body,
                    },
                )?;
                // La proposta ricorda che cosa ha creato.
                let creato = Proposal { creato: Some(nuovo.object.id), ..p };
                let value = serde_json::to_value(&creato).map_err(|e| CoreError::Invalid(e.to_string()))?;
                let _w = lock(&self.writer);
                self.apply_ops_locked(actor, space, id, vec![Op::SetField { field: COMMENT_PROPOSAL.into(), value: Some(value) }], true)?;
                nuovo
            }
        };
        self.decide(actor, space, id, STATUS_ACCEPTED)?;
        Ok(view)
    }

    /// Rejects a suggestion: it stays, with status `rifiutato`.
    ///
    /// Requires text-editing permission on the suggestion's document; nothing is applied to
    /// the text, only the status, who decided and when are written.
    pub fn reject_suggestion(&self, actor: &Actor, space: Uuid, id: Uuid) -> Result<()> {
        let (_, object, _) = self.open_suggestion(space, id)?;
        self.authorize_text(actor, space, object)?;
        self.decide(actor, space, id, STATUS_REJECTED)
    }

    /// Marks a suggestion as decided, with who decided and when.
    ///
    /// Writes the status, the decider's id and the current timestamp to the comment,
    /// requiring the space to be writable, and emits a comments-changed event.
    fn decide(&self, actor: &Actor, space: Uuid, id: Uuid, status: &str) -> Result<()> {
        {
            let _w = lock(&self.writer);
            self.require_writable(space)?;
            self.apply_ops_locked(
                actor,
                space,
                id,
                vec![
                    Op::SetField { field: COMMENT_STATUS.into(), value: Some(json!(status)) },
                    Op::SetField { field: COMMENT_DECIDED_BY.into(), value: Some(json!(actor.author.to_string())) },
                    Op::SetField { field: COMMENT_DECIDED_AT.into(), value: Some(json!(now_rfc3339())) },
                ],
                true,
            )?;
        }
        self.emit_comments_changed(space, id)
    }

    /// The open suggestions of a document, in the order of the text.
    ///
    /// Takes the document's comments (which requires reading the document) and keeps the
    /// top-level, still-open ones that carry a proposal.
    pub fn open_suggestions(&self, actor: &Actor, space: Uuid, object: Uuid) -> Result<Vec<Uuid>> {
        let views = self.comments_for_object(actor, space, object)?;
        Ok(views
            .into_iter()
            .filter(|v| v.info.status == STATUS_OPEN && v.info.parent.is_none() && v.proposta.is_some())
            .map(|v| v.info.id)
            .collect())
    }

    /// Accepts (or rejects) all the open suggestions of a document. Those in conflict with the
    /// current text stay open, to merge one by one.
    ///
    /// While accepting, a conflict ([`CoreError::Conflict`]), a changed value
    /// ([`CoreError::Changed`]), or a missing/invalid suggestion is counted as a conflict
    /// rather than aborting; any other error stops the run. Returns the [`BulkOutcome`].
    pub fn decide_all(&self, actor: &Actor, space: Uuid, object: Uuid, accept: bool) -> Result<BulkOutcome> {
        self.authorize_text(actor, space, object)?;
        let mut out = BulkOutcome::default();
        for id in self.open_suggestions(actor, space, object)? {
            let r = if accept {
                self.accept_suggestion(actor, space, id, None, None, false).map(|_| ())
            } else {
                self.reject_suggestion(actor, space, id)
            };
            match r {
                Ok(()) => out.done += 1,
                Err(CoreError::Conflict(_)) | Err(CoreError::Changed(_)) | Err(CoreError::NotFound(_)) | Err(CoreError::Invalid(_)) if accept => out.conflicts.push(id),
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }
}
