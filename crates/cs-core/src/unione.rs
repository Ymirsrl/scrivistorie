//! Unione a tre vie di un oggetto cambiato su due computer (sincronizzazione, fase 10.7).
//!
//! `base` è l'ultima versione che i due avevano in comune, `local` quella di questo computer,
//! `remote` quella arrivata dal server. Si confronta **parte per parte**: ogni campo, le
//! categorie, ogni relazione, ogni blocco di primo livello (le stesse parti che hanno una
//! busta ciascuna). Una parte cambiata da una sola delle due versioni prende quella
//! modifica; cambiata da tutte e due nello stesso modo, va bene; cambiata in modi diversi è
//! un **conflitto**:
//!
//! - un campo: vale la versione di questo computer (quella arrivata resta nella cronologia
//!   del server e, nel caso del testo, qui sotto);
//! - un blocco: si tengono **tutte e due**: quello di questo computer e, subito dopo, una
//!   copia di quello arrivato, preceduta da un paragrafo che lo segnala. Nessun testo si
//!   perde; chi scrive sceglie e cancella.
//!
//! Un blocco eliminato da una parte e cambiato dall'altra resta (cambiato). Senza `base`
//! (la versione comune non c'è più) ciò che c'è da una parte sola si tiene, e ogni altra
//! differenza è un conflitto.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::Hash;

use cs_model::{Anchors, Block, Object, RelTarget, Segment};
use serde_json::Value;
use cs_model::Uuid;

/// The note placed between the two versions of a conflicting paragraph, in the interface language.
///
/// Localized via `cs_i18n` (the `sync-conflict-mark` key). [`merge3`] writes it into the text,
/// so the language is that of the computer that merges.
pub fn conflict_mark() -> String {
    cs_i18n::tr!("sync-conflict-mark")
}

/// The result of a three-way merge.
#[derive(Debug, Clone)]
pub struct Merged {
    /// The merged object, ready to be saved (block ids are unique and the body stays valid).
    pub object: Object,
    /// How many parts were changed differently by the two versions (the conflicts).
    pub conflicts: usize,
}

/// The three versions of a part: which one to take. Returns the value and whether it conflicts.
///
/// Takes the local value when both sides agree, the remote value when only it changed, the
/// local value when only it changed, and — without a `base` — a value present on exactly one
/// side. Any other situation is a conflict: the local value wins (the remote one is kept in
/// the server's history), or the remote one when the local side removed the part.
fn pick<'a, T: PartialEq>(base: Option<&'a T>, local: Option<&'a T>, remote: Option<&'a T>) -> (Option<&'a T>, bool) {
    if local == remote {
        return (local, false);
    }
    if base.is_some() && local == base {
        return (remote, false);
    }
    if base.is_some() && remote == base {
        return (local, false);
    }
    // Senza base: ciò che c'è da una parte sola si tiene (aggiunto da quella parte).
    match (local, remote) {
        (Some(_), None) | (None, Some(_)) if base.is_none() => (local.or(remote), false),
        _ => (local.or(remote), true),
    }
}

/// Merges an object changed on two computers, given the last common `base`.
///
/// Compares each part (type, fields, categories, relations and every top-level block) of
/// `local` and `remote` against `base` and takes the changes that do not clash; conflicting
/// text blocks are both kept, separated by [`conflict_mark`], and the arrived copy gets fresh ids
/// so the merged object remains valid. Returns the [`Merged`] object with the count of conflicts.
pub fn merge3(base: Option<&Object>, local: &Object, remote: &Object) -> Merged {
    let mut conflicts = 0;
    let mut out = local.clone();

    // Tipo.
    let (t, c) = pick(base.map(|b| &b.type_key), Some(&local.type_key), Some(&remote.type_key));
    out.type_key = t.cloned().unwrap_or_default();
    conflicts += usize::from(c);

    // Campi, uno per uno.
    let keys: BTreeSet<&String> = local.fields.keys().chain(remote.fields.keys()).chain(base.into_iter().flat_map(|b| b.fields.keys())).collect();
    let mut fields = BTreeMap::new();
    for k in keys {
        let (v, c) = pick::<Value>(base.and_then(|b| b.fields.get(k)), local.fields.get(k), remote.fields.get(k));
        conflicts += usize::from(c);
        if let Some(v) = v {
            fields.insert(k.clone(), v.clone());
        }
    }
    out.fields = fields;

    // Categorie: come insiemi (aggiunte e tolte da tutte e due le parti).
    out.categorie = merge_sets(base.map(|b| b.categorie.as_slice()), &local.categorie, &remote.categorie);

    // Relazioni: ognuna intera; se cambiata da tutte e due, come insiemi (figli compresi:
    // un figlio aggiunto su un computer e uno sull'altro ci sono tutti e due).
    let names: BTreeSet<&String> = local.rel.keys().chain(remote.rel.keys()).chain(base.into_iter().flat_map(|b| b.rel.keys())).collect();
    let mut rel = BTreeMap::new();
    for n in names {
        let (b, l, r) = (base.and_then(|b| b.rel.get(n)), local.rel.get(n), remote.rel.get(n));
        let (v, c) = pick(b, l, r);
        let merged = if c {
            // L'identità di un legame è (target, capi): due legami verso lo stesso oggetto
            // con capi diversi sono distinti.
            let key = |t: &RelTarget| (t.id(), t.anchors());
            let keys = |v: Option<&Vec<RelTarget>>| v.map(|v| v.iter().map(key).collect::<Vec<_>>()).unwrap_or_default();
            let by_key: HashMap<(Uuid, Anchors), &RelTarget> = r.into_iter().flatten().chain(l.into_iter().flatten()).map(|t| (key(t), t)).collect();
            let order = merge_sets(b.map(|_| keys(b)).as_deref(), &keys(l), &keys(r));
            Some(order.into_iter().filter_map(|k| by_key.get(&k).map(|t| (*t).clone())).collect::<Vec<_>>())
        } else {
            v.cloned()
        };
        if let Some(v) = merged.filter(|v| !v.is_empty()) {
            rel.insert(n.clone(), v);
        }
    }
    out.rel = rel;

    // Il corpo, blocco per blocco.
    out.body = match (base.and_then(|b| b.body.as_ref()), local.body.as_ref(), remote.body.as_ref()) {
        (_, Some(l), Some(r)) => {
            let (body, c) = merge_blocks(base.and_then(|b| b.body.as_deref()), l, r);
            conflicts += c;
            Some(body)
        }
        (_, l, r) => l.or(r).cloned(),
    };

    // L'ultima modifica: la più recente delle due.
    if remote.updated > local.updated {
        out.updated.clone_from(&remote.updated);
        out.updated_by = remote.updated_by;
    }
    Merged { object: out, conflicts }
}

/// Merges two lists as ordered sets: `remote`'s order first, then `local`'s additions;
/// anything either side removed since `base` is dropped.
///
/// Without a `base` nothing counts as removed. Duplicates are dropped, keeping the first
/// occurrence. Used for the categories (ids) and for relation targets, including the tree's
/// children (keyed by target and bookmark ends).
fn merge_sets<T: Eq + Hash + Clone>(base: Option<&[T]>, local: &[T], remote: &[T]) -> Vec<T> {
    let base: HashSet<&T> = base.unwrap_or_default().iter().collect();
    let (l, r): (HashSet<&T>, HashSet<&T>) = (local.iter().collect(), remote.iter().collect());
    let keep = |id: &T| {
        let removed = base.contains(id) && (!l.contains(id) || !r.contains(id));
        !removed
    };
    let mut seen = HashSet::new();
    remote.iter().chain(local).filter(|id| keep(id) && seen.insert(*id)).cloned().collect()
}

/// A block with fresh ids (its own and those inside), to keep a copy next to the original.
///
/// Serializes the block and renews every `id` field that holds a UUID, so the two conflicting versions can
/// live in the same object; falls back to cloning the block when the round-trip fails
/// (effectively unreachable).
pub(crate) fn fresh_copy(block: &Block) -> Block {
    /// Gives a new value to every `id` field that holds a UUID, through objects and arrays.
    fn renew(v: &mut Value) {
        match v {
            Value::Object(m) => {
                if m.get("id").and_then(Value::as_str).is_some_and(|s| s.parse::<Uuid>().is_ok()) {
                    m.insert("id".into(), Value::String(cs_model::new_id().to_string()));
                }
                m.values_mut().for_each(renew);
            }
            Value::Array(a) => a.iter_mut().for_each(renew),
            _ => {}
        }
    }
    let mut v = serde_json::to_value(block).expect("un blocco si serializza");
    renew(&mut v);
    serde_json::from_value(v).unwrap_or_else(|_| block.clone())
}

/// The top-level blocks: `remote`'s order, with the ones added here in place (after the
/// block that precedes them in `local`). Returns the merged blocks and the conflict count.
///
/// A block deleted on one side and unchanged on the other goes away; deleted on one side but
/// changed on the other it stays (changed). A block changed on both sides is kept twice — this
/// computer's version, then a fresh copy of the arrived one — separated by a [`conflict_mark`]
/// paragraph, so no text is lost.
fn merge_blocks(base: Option<&[Block]>, local: &[Block], remote: &[Block]) -> (Vec<Block>, usize) {
    let index = |v: &[Block]| v.iter().map(|b| (b.id, b.clone())).collect::<HashMap<Uuid, Block>>();
    let (bi, li, ri) = (base.map(index), index(local), index(remote));
    let mut conflicts = 0;
    // Quale versione di ogni blocco, e se va tenuta.
    let mut decided: HashMap<Uuid, (Block, Option<Block>)> = HashMap::new();
    let all: Vec<Uuid> = remote.iter().chain(local).map(|b| b.id).collect();
    for id in &all {
        if decided.contains_key(id) {
            continue;
        }
        let b = bi.as_ref().and_then(|m| m.get(id));
        let (l, r) = (li.get(id), ri.get(id));
        let chosen = match (b, l, r) {
            // Tolto da una parte, invariato dall'altra: via.
            (Some(b), None, Some(r)) if r == b => None,
            (Some(b), Some(l), None) if l == b => None,
            // Tolto da una parte, cambiato dall'altra: resta, cambiato.
            (Some(_), None, Some(r)) => Some((r.clone(), None)),
            (Some(_), Some(l), None) => Some((l.clone(), None)),
            (_, Some(l), Some(r)) => {
                let (v, c) = pick(b, Some(l), Some(r));
                if c {
                    conflicts += 1;
                    Some((l.clone(), Some(fresh_copy(r))))
                } else {
                    v.map(|v| (v.clone(), None))
                }
            }
            (None, Some(x), None) | (None, None, Some(x)) => Some((x.clone(), None)),
            _ => None,
        };
        if let Some(c) = chosen {
            decided.insert(*id, c);
        }
    }
    // L'ordine: quello arrivato, con le aggiunte di questo computer dopo il loro predecessore.
    let mut order: Vec<Uuid> = remote.iter().map(|b| b.id).filter(|id| decided.contains_key(id)).collect();
    let mut prev: Option<Uuid> = None;
    for b in local {
        if !decided.contains_key(&b.id) {
            continue;
        }
        if !order.contains(&b.id) {
            let at = prev.and_then(|p| order.iter().position(|x| *x == p)).map_or(0, |i| i + 1);
            order.insert(at, b.id);
        }
        prev = Some(b.id);
    }
    let mut out = Vec::with_capacity(order.len());
    for id in order {
        let (block, other) = decided.remove(&id).expect("deciso");
        out.push(block);
        if let Some(other) = other {
            out.push(Block::paragraph(vec![Segment::text(conflict_mark())]));
            out.push(other);
        }
    }
    (out, conflicts)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A paragraph block with the given text.
    fn para(t: &str) -> Block {
        Block::paragraph(vec![Segment::text(t)])
    }

    /// The block `b` with its text replaced by `t`.
    fn with(b: &Block, t: &str) -> Block {
        Block { id: b.id, ..para(t) }
    }

    /// The plain text of every segment, in order.
    fn texts(o: &Object) -> Vec<String> {
        o.body
            .iter()
            .flatten()
            .map(|b| {
                let mut s = String::new();
                b.walk(&mut |_, seg| s.push_str(&cs_model::plain_text(seg.unwrap_or_default())));
                s
            })
            .collect()
    }

    /// A "capitolo" object with the given body and a `titolo` field.
    fn doc(blocks: Vec<Block>) -> Object {
        let mut o = Object::with_body("capitolo");
        o.fields.insert("titolo".into(), "Uno".into());
        o.body = Some(blocks);
        o
    }

    /// Different edits from both sides merge without conflicts.
    #[test]
    fn modifiche_diverse_si_sommano() {
        let (a, b, c) = (para("Alfa."), para("Beta."), para("Gamma."));
        let base = doc(vec![a.clone(), b.clone(), c.clone()]);
        // Qui: Alfa cambiato, un paragrafo nuovo dopo Beta, titolo cambiato.
        let mut local = base.clone();
        let nuovo = para("Nuovo qui.");
        local.body = Some(vec![with(&a, "Alfa, riscritto qui."), b.clone(), nuovo.clone(), c.clone()]);
        local.fields.insert("titolo".into(), "Uno (qui)".into());
        // Là: Gamma cambiato, Beta tolto, un campo nuovo.
        let mut remote = base.clone();
        remote.body = Some(vec![a.clone(), with(&c, "Gamma, riscritto là.")]);
        remote.fields.insert("pov".into(), "Anna".into());
        let m = merge3(Some(&base), &local, &remote);
        assert_eq!(m.conflicts, 0);
        assert_eq!(texts(&m.object), ["Alfa, riscritto qui.", "Nuovo qui.", "Gamma, riscritto là."]);
        assert_eq!(m.object.fields["titolo"], "Uno (qui)");
        assert_eq!(m.object.fields["pov"], "Anna");
        let mut o = m.object.clone();
        o.prepare().unwrap();
    }

    /// A block changed on both sides keeps both versions, separated by a conflict mark.
    #[test]
    fn stesso_blocco_cambiato_due_volte_si_tengono_entrambi() {
        let a = para("Alfa.");
        let base = doc(vec![a.clone()]);
        let mut local = base.clone();
        local.body = Some(vec![with(&a, "Versione di qui.")]);
        let mut remote = base.clone();
        remote.body = Some(vec![with(&a, "Versione di là.")]);
        remote.fields.insert("titolo".into(), "Titolo di là".into());
        local.fields.insert("titolo".into(), "Titolo di qui".into());
        let m = merge3(Some(&base), &local, &remote);
        assert_eq!(m.conflicts, 2);
        assert_eq!(texts(&m.object), ["Versione di qui.", conflict_mark().as_str(), "Versione di là."]);
        assert_eq!(m.object.fields["titolo"], "Titolo di qui");
        // Id tutti diversi: l'oggetto è valido.
        let mut o = m.object.clone();
        o.prepare().unwrap();
    }

    /// A block deleted on one side but changed on the other stays (changed).
    #[test]
    fn tolto_da_una_parte_cambiato_dall_altra_resta() {
        let (a, b) = (para("Alfa."), para("Beta."));
        let base = doc(vec![a.clone(), b.clone()]);
        let mut local = base.clone();
        local.body = Some(vec![a.clone()]);
        let mut remote = base.clone();
        remote.body = Some(vec![a.clone(), with(&b, "Beta cambiato.")]);
        assert_eq!(texts(&merge3(Some(&base), &local, &remote).object), ["Alfa.", "Beta cambiato."]);
        // Tolto e invariato: via.
        let remote2 = base.clone();
        assert_eq!(texts(&merge3(Some(&base), &local, &remote2).object), ["Alfa."]);
    }

    /// Children added by both sides are all kept in the merged tree relation.
    #[test]
    fn figli_aggiunti_da_tutte_e_due_le_parti() {
        let base = doc(vec![]);
        let (x, y, z) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
        let mut b = base.clone();
        b.rel.insert(cs_model::REL_CHILDREN.into(), vec![RelTarget::Id(x)]);
        let mut local = b.clone();
        local.rel.get_mut(cs_model::REL_CHILDREN).unwrap().push(RelTarget::Id(y));
        let mut remote = b.clone();
        remote.rel.get_mut(cs_model::REL_CHILDREN).unwrap().push(RelTarget::Id(z));
        let m = merge3(Some(&b), &local, &remote);
        let ids: Vec<Uuid> = m.object.rel[cs_model::REL_CHILDREN].iter().map(RelTarget::id).collect();
        assert_eq!(ids, [x, z, y]);
    }

    /// Un legame con capi.
    fn legame(id: Uuid, da: &str) -> RelTarget {
        RelTarget::build(id, cs_model::Anchors { da: Some(da.into()), a: None }, BTreeMap::new())
    }

    /// I legami con lo stesso target ma capi diversi sono legami distinti anche nella fusione.
    #[test]
    fn fusione_tiene_i_legami_con_capi_diversi() {
        let base = doc(vec![]);
        let (a, c) = (Uuid::now_v7(), Uuid::now_v7());
        let mut b = base.clone();
        b.rel.insert("cita".into(), vec![legame(a, "bm1")]);
        // Qui si aggiunge un altro legame verso A, con un altro capo; là un legame verso C.
        let mut local = b.clone();
        local.rel.get_mut("cita").unwrap().push(legame(a, "bm2"));
        let mut remote = b.clone();
        remote.rel.get_mut("cita").unwrap().push(RelTarget::Id(c));
        let m = merge3(Some(&b), &local, &remote);
        assert_eq!(m.object.rel["cita"], [legame(a, "bm1"), RelTarget::Id(c), legame(a, "bm2")]);

        // Una parte toglie il legame con bm2, l'altra no: sparisce solo quello.
        let mut b2 = base.clone();
        b2.rel.insert("cita".into(), vec![legame(a, "bm1"), legame(a, "bm2")]);
        let mut local = b2.clone();
        local.rel.insert("cita".into(), vec![legame(a, "bm1")]);
        let mut remote = b2.clone();
        remote.rel.get_mut("cita").unwrap().push(RelTarget::Id(c));
        let m = merge3(Some(&b2), &local, &remote);
        assert_eq!(m.object.rel["cita"], [legame(a, "bm1"), RelTarget::Id(c)]);
    }

    /// Without a `base`, every difference is a conflict.
    #[test]
    fn senza_base_ogni_differenza_e_un_conflitto() {
        let a = para("Alfa.");
        let local = doc(vec![with(&a, "Qui.")]);
        let remote = doc(vec![with(&a, "Là.")]);
        let m = merge3(None, &local, &remote);
        assert_eq!(m.conflicts, 1);
        assert_eq!(texts(&m.object).len(), 3);
    }
}
