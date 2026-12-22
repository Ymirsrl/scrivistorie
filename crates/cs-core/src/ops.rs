//! Operazioni su un oggetto e rilevamento dei conflitti.
//!
//! Un lotto di operazioni si applica per intero o per niente. Ogni operazione
//! che modifica o elimina un blocco porta l'hash del blocco su cui il client
//! ha lavorato (`base`): se nel frattempo il blocco è cambiato, il lotto viene
//! rifiutato con l'elenco dei conflitti e la versione attuale dei blocchi.

use std::collections::HashMap;

use cs_model::{Anchors, Block, BlockHash, Object, RelTarget, Uuid, REL_CHILDREN};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// An operation on an object.
///
/// A batch of these is applied atomically by [`apply`]: either the whole batch lands (against a
/// `base` hash of every changed block, so stale edits conflict) or nothing changes. Serialized
/// with an `op` tag, `snake_case` (e.g. `set_field`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    /// Inserts a top-level block right after `after` (at the head when `None`).
    InsertBlock {
        /// The block after which to insert; the head when `None`.
        #[serde(default)]
        after: Option<Uuid>,
        /// The block to insert (duplicate ids in the body are rejected).
        block: Block,
    },
    /// Replaces a top-level block; `block.id` must equal `id`.
    UpdateBlock {
        /// The id of the block to replace.
        id: Uuid,
        /// The hash the client worked from; a mismatch conflicts.
        base: BlockHash,
        /// The replacement block.
        block: Block,
    },
    /// Deletes a top-level block.
    DeleteBlock {
        /// The id of the block to delete.
        id: Uuid,
        /// The hash the client worked from; a mismatch conflicts.
        base: BlockHash,
    },
    /// Moves a top-level block right after `after` (to the head when `None`).
    MoveBlock {
        /// The id of the block to move.
        id: Uuid,
        /// The block to move it after; the head when `None`.
        #[serde(default)]
        after: Option<Uuid>,
    },
    /// Sets a field; a `null` (or missing) value removes it.
    SetField {
        /// The field key.
        field: String,
        /// The new value; `None` or `null` removes the field.
        #[serde(default)]
        value: Option<Value>,
    },
    /// Changes the object's type. Fields, relations and text stay as they were.
    SetType {
        /// The type key; must not be empty.
        #[serde(rename = "type")]
        type_key: String,
    },
    /// Appends `target` to the end of relation `rel`, unless it is already there.
    AddRelation {
        /// The relation key (not the tree relation and not the object itself).
        rel: String,
        /// The object to add.
        target: Uuid,
        /// The bookmark in this object's text where the link starts, if any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        da: Option<String>,
        /// The bookmark in the target's text where the link ends, if any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        a: Option<String>,
    },
    /// Removes from relation `rel` only the link to `target` with exactly these ends (without
    /// ends, only the plain link); a relation left empty disappears.
    RemoveRelation {
        /// The relation key.
        rel: String,
        /// The object to remove.
        target: Uuid,
        /// The bookmark in this object's text where the link starts, if any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        da: Option<String>,
        /// The bookmark in the target's text where the link ends, if any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        a: Option<String>,
    },
    /// Replaces the targets of a typed relation; an empty list removes it.
    /// The tree relation (`figli`) changes only by moving the objects.
    SetRelation {
        /// The relation key.
        rel: String,
        /// The new targets, in order.
        targets: Vec<RelTarget>,
    },
    /// Puts the object in a category.
    AddCategory {
        /// The category to add.
        category: Uuid,
    },
    /// Removes the object from a category.
    RemoveCategory {
        /// The category to remove.
        category: Uuid,
    },
}

impl Op {
    /// Whether the operation changes the text (the blocks): insert, update, delete or move.
    pub fn touches_body(&self) -> bool {
        matches!(self, Op::InsertBlock { .. } | Op::UpdateBlock { .. } | Op::DeleteBlock { .. } | Op::MoveBlock { .. })
    }
}

/// A block the client worked on from an outdated version.
///
/// The batch is rejected as a whole when any of its operations conflicts; each [`Conflict`]
/// tells the client which hash it started from (`base`) and what the block looks like now, so
/// it can refresh and retry.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Conflict {
    /// The id of the block.
    pub id: Uuid,
    /// The hash the client worked from.
    pub base: BlockHash,
    /// The block as it is now; `None` if it was deleted.
    pub current: Option<Block>,
    /// The current hash of the block; `None` if it was deleted.
    pub current_hash: Option<BlockHash>,
}

/// The failure of applying a batch of operations.
#[derive(Debug)]
pub(crate) enum ApplyError {
    /// One or more blocks changed since the client worked on them; nothing was applied.
    Conflict(Vec<Conflict>),
    /// A malformed operation (unknown id, empty name, forbidden change): the batch is refused.
    Invalid(String),
}

/// Builds an `ApplyError::Invalid` with the given message.
///
/// Convenience for the validation errors of [`apply`]; the type parameter lets it be used as
/// the return value of any `Result<T, ApplyError>`.
fn invalid<T>(msg: impl Into<String>) -> Result<T, ApplyError> {
    Err(ApplyError::Invalid(msg.into()))
}

/// Applies operations to `object` (which must be normalized).
///
/// First checks every edit/delete against its `base` hash, all at once against the state before
/// the batch; then applies the batch in order. On an error `object` can be left half-changed: the
/// caller throws it away, since nothing has been written yet. Returns the ids of the top-level blocks touched (sorted, deduplicated), or an
/// [`ApplyError`].
pub(crate) fn apply(object: &mut Object, ops: Vec<Op>) -> Result<Vec<Uuid>, ApplyError> {
    // 1. Conflitti: confronto con lo stato precedente al lotto, tutti insieme.
    let before: HashMap<Uuid, (BlockHash, Block)> =
        object.body.iter().flatten().map(|b| (b.id, (b.hash(), b.clone()))).collect();
    let mut inserted_in_batch = std::collections::HashSet::new();
    let mut conflicts = Vec::new();
    for op in &ops {
        match op {
            Op::InsertBlock { block, .. } => {
                inserted_in_batch.insert(block.id);
            }
            Op::UpdateBlock { id, base, .. } | Op::DeleteBlock { id, base } => match before.get(id) {
                Some((hash, _)) if hash == base => {}
                Some((hash, block)) => conflicts.push(Conflict {
                    id: *id,
                    base: *base,
                    current: Some(block.clone()),
                    current_hash: Some(*hash),
                }),
                None if inserted_in_batch.contains(id) => {}
                None => conflicts.push(Conflict { id: *id, base: *base, current: None, current_hash: None }),
            },
            _ => {}
        }
    }
    if !conflicts.is_empty() {
        return Err(ApplyError::Conflict(conflicts));
    }

    // 2. Applicazione in sequenza.
    let mut changed = Vec::new();
    for op in ops {
        match op {
            Op::SetField { field, value } => match value {
                Some(Value::Null) | None => {
                    object.fields.remove(&field);
                }
                Some(v) => {
                    object.fields.insert(field, v);
                }
            },
            Op::AddCategory { category } => {
                if !object.categorie.contains(&category) {
                    object.categorie.push(category);
                }
            }
            Op::RemoveCategory { category } => object.categorie.retain(|c| *c != category),
            Op::SetType { type_key } => {
                let type_key = type_key.trim();
                if type_key.is_empty() {
                    return invalid(cs_i18n::tr!("core-tipo-dell-oggetto-vuoto"));
                }
                object.type_key = type_key.to_owned();
            }
            Op::AddRelation { rel, target, da, a } => {
                let rel = rel.trim();
                if rel.is_empty() {
                    return invalid(cs_i18n::tr!("core-nome-relazione-vuoto"));
                }
                if rel == REL_CHILDREN {
                    return invalid(cs_i18n::tr!("core-relazione-dell-albero-cambia-spostando"));
                }
                if target == object.id {
                    return invalid(cs_i18n::tr!("core-oggetto-non-collega-se-stesso"));
                }
                let ends = Anchors { da, a };
                if let Some(id) = &ends.da {
                    if !object.bookmarks().iter().any(|b| b.id == *id) {
                        return invalid(cs_i18n::tr!("core-segnalibro-non-trovato", id = id));
                    }
                }
                let list = object.rel.entry(rel.to_owned()).or_default();
                if !list.iter().any(|t| t.is(target, &ends)) {
                    list.push(RelTarget::build(target, ends, Default::default()));
                }
            }
            Op::RemoveRelation { rel, target, da, a } => {
                let ends = Anchors { da, a };
                if rel == REL_CHILDREN {
                    return invalid(cs_i18n::tr!("core-relazione-dell-albero-cambia-spostando"));
                }
                if let Some(list) = object.rel.get_mut(rel.trim()) {
                    list.retain(|t| !t.is(target, &ends));
                    if list.is_empty() {
                        object.rel.remove(rel.trim());
                    }
                }
            }
            Op::SetRelation { rel, targets } => {
                if rel == REL_CHILDREN {
                    return invalid(cs_i18n::tr!("core-relazione-dell-albero-cambia-spostando"));
                }
                if targets.is_empty() {
                    object.rel.remove(&rel);
                } else {
                    object.rel.insert(rel, targets);
                }
            }
            block_op => {
                let Some(body) = object.body.as_mut() else {
                    return invalid(cs_i18n::tr!("core-questo-oggetto-non-ha-corpo"));
                };
                changed.push(apply_block_op(body, block_op)?);
            }
        }
    }
    changed.sort();
    changed.dedup();
    Ok(changed)
}

/// The index to insert a block at, right after the block `after` (0 when `None`).
///
/// Fails with `Invalid` when `after` names a block that is not in `body`.
fn position_after(body: &[Block], after: Option<Uuid>) -> Result<usize, ApplyError> {
    match after {
        None => Ok(0),
        Some(a) => match body.iter().position(|b| b.id == a) {
            Some(i) => Ok(i + 1),
            None => invalid(cs_i18n::tr!("core-blocco-non-esiste", a = a)),
        },
    }
}

/// The index of the block with the given `id`.
///
/// Fails with `Invalid` when the block is not in `body`.
fn index_of(body: &[Block], id: Uuid) -> Result<usize, ApplyError> {
    body.iter()
        .position(|b| b.id == id)
        .ok_or_else(|| ApplyError::Invalid(cs_i18n::tr!("core-blocco-non-esiste-2", id = id)))
}

/// Applies a block operation (insert, update, delete or move) to the body, returning its id.
///
/// The other `Op` variants are handled in [`apply`] and panic here (`unreachable!`). Update and
/// delete re-check the `base` hash against the current block, catching stale edits of blocks
/// created earlier in the same batch.
fn apply_block_op(body: &mut Vec<Block>, op: Op) -> Result<Uuid, ApplyError> {
    match op {
        Op::InsertBlock { after, mut block } => {
            let mut exists = false;
            for b in body.iter() {
                b.walk(&mut |id, _| exists |= id == block.id);
            }
            if exists {
                return invalid(cs_i18n::tr!("core-esiste-gia-blocco-id", v0 = block.id));
            }
            block.normalize();
            let at = position_after(body, after)?;
            let id = block.id;
            body.insert(at, block);
            Ok(id)
        }
        Op::UpdateBlock { id, base, mut block } => {
            if block.id != id {
                return invalid(cs_i18n::tr!("core-id-blocco-non-corrisponde-all"));
            }
            let at = index_of(body, id)?;
            // Per i blocchi creati nello stesso lotto il controllo avviene qui.
            if body[at].hash() != base {
                return Err(ApplyError::Conflict(vec![Conflict {
                    id,
                    base,
                    current: Some(body[at].clone()),
                    current_hash: Some(body[at].hash()),
                }]));
            }
            block.normalize();
            body[at] = block;
            Ok(id)
        }
        Op::DeleteBlock { id, base } => {
            let at = index_of(body, id)?;
            if body[at].hash() != base {
                return Err(ApplyError::Conflict(vec![Conflict {
                    id,
                    base,
                    current: Some(body[at].clone()),
                    current_hash: Some(body[at].hash()),
                }]));
            }
            body.remove(at);
            Ok(id)
        }
        Op::MoveBlock { id, after } => {
            if after == Some(id) {
                return invalid(cs_i18n::tr!("core-blocco-non-puo-spostare-dopo"));
            }
            let from = index_of(body, id)?;
            let block = body.remove(from);
            let at = position_after(body, after)?;
            body.insert(at, block);
            Ok(id)
        }
        Op::SetField { .. }
        | Op::SetType { .. }
        | Op::AddRelation { .. }
        | Op::RemoveRelation { .. }
        | Op::SetRelation { .. }
        | Op::AddCategory { .. }
        | Op::RemoveCategory { .. } => unreachable!("gestite in apply"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_model::Segment;

    /// A prepared "appunto" object with two paragraphs, and their ids.
    fn doc() -> (Object, Uuid, Uuid) {
        let mut o = Object::with_body("appunto");
        let a = Block::paragraph(vec![Segment::text("primo")]);
        let b = Block::paragraph(vec![Segment::text("secondo")]);
        let (ia, ib) = (a.id, b.id);
        o.body = Some(vec![a, b]);
        o.prepare().unwrap();
        (o, ia, ib)
    }

    /// The plain text of each top-level paragraph, in order.
    fn texts(o: &Object) -> Vec<String> {
        o.body
            .iter()
            .flatten()
            .map(|b| {
                cs_model::plain_text(match &b.kind {
                    cs_model::BlockKind::Paragraph { content } => content,
                    _ => &[],
                })
            })
            .collect()
    }

    /// The current hash of the block with the given id.
    fn hash(o: &Object, id: Uuid) -> BlockHash {
        o.body.iter().flatten().find(|b| b.id == id).unwrap().hash()
    }

    /// Inserting, updating, moving and deleting blocks in order.
    #[test]
    fn inserisce_modifica_sposta_elimina() {
        let (mut o, a, b) = doc();
        let nuovo = Block::paragraph(vec![Segment::text("terzo")]);
        let n = nuovo.id;
        let mut a2 = o.body.as_ref().unwrap()[0].clone();
        a2.kind = cs_model::BlockKind::Paragraph { content: vec![Segment::text("primo!")] };
        let ops = vec![
            Op::InsertBlock { after: Some(b), block: nuovo },
            Op::UpdateBlock { id: a, base: hash(&o, a), block: a2 },
            Op::MoveBlock { id: n, after: None },
        ];
        let changed = apply(&mut o, ops).unwrap();
        assert_eq!(texts(&o), vec!["terzo", "primo!", "secondo"]);
        assert_eq!(changed.len(), 2);
        let ops = vec![Op::DeleteBlock { id: b, base: hash(&o, b) }];
        apply(&mut o, ops).unwrap();
        assert_eq!(texts(&o), vec!["terzo", "primo!"]);
    }

    /// An outdated `base` produces a conflict and changes nothing.
    #[test]
    fn base_superata_produce_un_conflitto_e_non_cambia_nulla() {
        let (mut o, a, b) = doc();
        let vecchio = hash(&o, a);
        let mut a2 = o.body.as_ref().unwrap()[0].clone();
        a2.kind = cs_model::BlockKind::Paragraph { content: vec![Segment::text("modificato da altri")] };
        apply(&mut o, vec![Op::UpdateBlock { id: a, base: vecchio, block: a2.clone() }]).unwrap();

        let prima = o.clone();
        let ops = vec![
            Op::DeleteBlock { id: b, base: hash(&o, b) },
            Op::UpdateBlock { id: a, base: vecchio, block: a2 },
        ];
        let Err(ApplyError::Conflict(c)) = apply(&mut o, ops) else { panic!("atteso un conflitto") };
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].id, a);
        assert_eq!(c[0].current_hash, Some(hash(&prima, a)));
        assert_eq!(o, prima);
    }

    /// Independent blocks do not conflict with each other.
    #[test]
    fn blocchi_diversi_non_sono_in_conflitto() {
        let (mut o, a, b) = doc();
        let base_b = hash(&o, b);
        let mut a2 = o.body.as_ref().unwrap()[0].clone();
        a2.kind = cs_model::BlockKind::Paragraph { content: vec![Segment::text("A")] };
        let base_a = hash(&o, a);
        apply(&mut o, vec![Op::UpdateBlock { id: a, base: base_a, block: a2 }]).unwrap();
        // Un altro client parte dalla versione vecchia ma tocca solo `b`.
        assert!(apply(&mut o, vec![Op::DeleteBlock { id: b, base: base_b }]).is_ok());
    }

    /// Deleting a block someone else already deleted is a conflict with no current block.
    #[test]
    fn blocco_eliminato_da_altri_e_un_conflitto() {
        let (mut o, a, _) = doc();
        let base = hash(&o, a);
        apply(&mut o, vec![Op::DeleteBlock { id: a, base }]).unwrap();
        let Err(ApplyError::Conflict(c)) = apply(&mut o, vec![Op::DeleteBlock { id: a, base }]) else {
            panic!("atteso un conflitto")
        };
        assert_eq!(c[0].current, None);
    }

    /// Setting and removing fields and relations; the tree relation cannot be set directly.
    #[test]
    fn campi_e_relazioni() {
        let (mut o, _, _) = doc();
        let t = cs_model::new_id();
        apply(
            &mut o,
            vec![
                Op::SetField { field: "titolo".into(), value: Some(Value::from("Appunti")) },
                Op::SetRelation { rel: "personaggi".into(), targets: vec![RelTarget::Id(t)] },
            ],
        )
        .unwrap();
        assert_eq!(o.title(), "Appunti");
        apply(&mut o, vec![Op::SetField { field: "titolo".into(), value: None }]).unwrap();
        assert!(!o.fields.contains_key("titolo"));
        let figli = Op::SetRelation { rel: REL_CHILDREN.into(), targets: vec![] };
        assert!(matches!(apply(&mut o, vec![figli]), Err(ApplyError::Invalid(_))));
    }

    /// Malformed operations are rejected with `ApplyError::Invalid`.
    #[test]
    fn errori_di_forma() {
        let (mut o, a, _) = doc();
        let dup = o.body.as_ref().unwrap()[0].clone();
        assert!(matches!(
            apply(&mut o, vec![Op::InsertBlock { after: None, block: dup }]),
            Err(ApplyError::Invalid(_))
        ));
        let ghost = Some(cs_model::new_id());
        let p = Block::paragraph(vec![]);
        assert!(matches!(
            apply(&mut o, vec![Op::InsertBlock { after: ghost, block: p }]),
            Err(ApplyError::Invalid(_))
        ));
        assert!(matches!(
            apply(&mut o, vec![Op::MoveBlock { id: a, after: Some(a) }]),
            Err(ApplyError::Invalid(_))
        ));
        let mut senza = Object::new("fazione");
        let p = Block::paragraph(vec![]);
        assert!(matches!(
            apply(&mut senza, vec![Op::InsertBlock { after: None, block: p }]),
            Err(ApplyError::Invalid(_))
        ));
    }

    /// Operations round-trip through their JSON form.
    #[test]
    fn json_delle_operazioni() {
        let json = r#"[{"op":"set_field","field":"titolo","value":"X"},{"op":"move_block","id":"01a19e06-26cd-708d-9cc6-700617cd735b"}]"#;
        let ops: Vec<Op> = serde_json::from_str(json).unwrap();
        assert!(matches!(&ops[1], Op::MoveBlock { after: None, .. }));
        let insert = r#"{"op":"insert_block","block":{"id":"01a19e06-26cd-708d-9cc6-700617cd735b","type":"paragraph","content":[{"text":"ciao"}]}}"#;
        assert!(matches!(serde_json::from_str::<Op>(insert).unwrap(), Op::InsertBlock { after: None, .. }));
    }
}
