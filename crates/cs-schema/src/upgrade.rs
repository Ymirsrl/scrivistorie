//! Confronto tra due versioni del pacchetto standard: la nuova può solo aggiungere.
//!
//! I file degli elementi usano le chiavi del pacchetto; se una versione nuova togliesse un
//! tipo, un campo, un'opzione o una relazione, o ne cambiasse il genere, i dati già scritti
//! diventerebbero sbagliati senza che nessuno li abbia toccati. Quindi, rispetto alla versione
//! in uso:
//! - la versione cresce;
//! - ogni tipo, campo, opzione e relazione c'è ancora, con lo stesso id e la stessa chiave (si
//!   archivia con `deprecated`, non si toglie);
//! - il genere di un campo resta, o si allarga senza perdite (testo → testo lungo, scelta →
//!   scelta multipla, numero con più decimali o senza limite);
//! - una relazione può ammettere più tipi e passare da `one` a `many`, non il contrario, e non
//!   cambia simmetria né il fatto di essere dell'albero.

use std::collections::HashMap;

use crate::def::{Cardinality, FieldDef, FieldKind, Package, RelationDef};

/// The errors of going from `old` to `new`; empty if the upgrade is allowed.
///
/// Checks that `new` is a strict, lossless upgrade of `old` following the module rules: the
/// version grows; every type, field, option and relation of `old` still exists with the same
/// id and key (or the same extension target for types); a field kind widens (see [`widens`]);
/// a relation may accept more types and go from `one` to `many`, not the contrary, and keeps
/// its symmetry and tree-ness. Every violation becomes one localized message; the returned
/// list is empty exactly when the upgrade is permitted.
pub fn check_upgrade(old: &Package, new: &Package) -> Vec<String> {
    let mut errors = Vec::new();
    if new.version <= old.version {
        errors.push(cs_i18n::tr!("schema-versione-deve-crescere-uso-pacchetto", v0 = old.version, v1 = new.version));
    }
    // Tipi: per id, con la loro chiave (o il tipo che estendono).
    let new_types: HashMap<_, _> = new.types.iter().map(|t| (t.id, t)).collect();
    let name = |t: &crate::def::TypeFile| t.extends.clone().map_or_else(|| t.key.clone(), |e| cs_i18n::tr!("schema-estensione", e = e));
    for t in &old.types {
        match new_types.get(&t.id) {
            None => errors.push(cs_i18n::tr!("schema-manca-tipo-archivia-non-toglie", v0 = name(t), v1 = t.id)),
            Some(n) if n.key != t.key || n.extends != t.extends => {
                errors.push(cs_i18n::tr!("schema-tipo-cambia-chiave", v0 = t.id, v1 = name(t), v2 = name(n)))
            }
            Some(_) => {}
        }
    }
    // Campi: per id, ovunque stiano (tipi ed estensioni).
    let fields = |p: &Package| -> HashMap<uuid::Uuid, FieldDef> {
        p.types.iter().flat_map(|t| t.fields.iter().cloned()).map(|f| (f.id, f)).collect()
    };
    let new_fields = fields(new);
    let mut old_fields: Vec<FieldDef> = fields(old).into_values().collect();
    old_fields.sort_by_key(|f| f.id);
    for f in &old_fields {
        let Some(n) = new_fields.get(&f.id) else {
            errors.push(cs_i18n::tr!("schema-manca-campo-archivia-non-toglie", v0 = f.label, v1 = f.id));
            continue;
        };
        if n.key != f.key {
            errors.push(cs_i18n::tr!("schema-campo-cambia-chiave", v0 = f.label, v1 = f.key, v2 = n.key));
        }
        if !widens(&f.kind, &n.kind) {
            errors.push(cs_i18n::tr!("schema-campo-cambia-genere", v0 = f.label, v1 = f.kind.name(), v2 = n.kind.name()));
        }
        for o in f.kind.options() {
            match n.kind.options().iter().find(|x| x.id == o.id) {
                None => errors.push(cs_i18n::tr!("schema-campo-perde-opzione-archivia-non", v0 = f.label, v1 = o.label)),
                Some(x) if x.key != o.key => {
                    errors.push(cs_i18n::tr!("schema-opzione-campo-cambia-chiave", v0 = o.label, v1 = f.label, v2 = o.key, v3 = x.key))
                }
                Some(_) => {}
            }
        }
    }
    // Relazioni.
    let new_rels: HashMap<_, _> = new.relations.iter().map(|r| (r.id, r)).collect();
    for r in &old.relations {
        let Some(n) = new_rels.get(&r.id) else {
            errors.push(cs_i18n::tr!("schema-manca-relazione-archivia-non-toglie", v0 = r.label, v1 = r.id));
            continue;
        };
        errors.extend(relation_changes(r, n));
    }
    errors
}

/// Does the `new` kind read all values valid for `old`?
///
/// `Text` widens to `Text` or `LongText`; `Select` to `Select` or `MultiSelect`;
/// `MultiSelect` stays `MultiSelect`; `Number` keeps or grows the decimal digits, where
/// `None` means "no limit" (so `None` → `Some(_)` is a restriction and is rejected). Every
/// other kind must keep the same discriminant. Returns `false` when a widening would lose
/// information.
fn widens(old: &FieldKind, new: &FieldKind) -> bool {
    use FieldKind::*;
    match (old, new) {
        (Text, Text | LongText) | (LongText, LongText) => true,
        (Select { .. }, Select { .. } | MultiSelect { .. }) | (MultiSelect { .. }, MultiSelect { .. }) => true,
        (Number { decimals: a, .. }, Number { decimals: b, .. }) => match (a, b) {
            (_, None) => true,
            (None, Some(_)) => false,
            (Some(a), Some(b)) => b >= a,
        },
        (a, b) => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

/// The errors of changing relation `r` into `n`.
///
/// Reports a key change, a change of symmetry or tree-nature, a narrowing of the `from` or
/// `to` type lists (an empty list means "any type" and may be reached, not left), and a
/// change of cardinality from `many` to `one` on either side. Each violation becomes a
/// localized message, returned in a list.
fn relation_changes(r: &RelationDef, n: &RelationDef) -> Vec<String> {
    let mut errors = Vec::new();
    let label = &r.label;
    if n.key != r.key {
        errors.push(cs_i18n::tr!("schema-relazione-cambia-chiave", label = label, v1 = r.key, v2 = n.key));
    }
    if n.symmetric != r.symmetric || n.structural != r.structural {
        errors.push(cs_i18n::tr!("schema-relazione-cambia-natura-simmetrica-dell", label = label));
    }
    // Una lista vuota vuol dire "qualsiasi tipo": si può arrivare lì, non partire da lì.
    let narrows = |old: &[String], new: &[String]| !new.is_empty() && (old.is_empty() || old.iter().any(|t| !new.contains(t)));
    if narrows(&r.from, &n.from) {
        errors.push(cs_i18n::tr!("schema-relazione-ammette-meno-tipi-partenza", label = label));
    }
    if narrows(&r.to, &n.to) {
        errors.push(cs_i18n::tr!("schema-relazione-ammette-meno-tipi-arrivo", label = label));
    }
    if r.cardinality == Cardinality::Many && n.cardinality == Cardinality::One
        || r.inverse_cardinality == Cardinality::Many && n.inverse_cardinality == Cardinality::One
    {
        errors.push(cs_i18n::tr!("schema-relazione-passa-molti", label = label));
    }
    errors
}
