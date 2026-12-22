//! Declared schema relations and how an element's relations panel is built: the sections
//! (outbound, inbound, symmetric, tree: parent and children) and the link with the type and
//! cardinality checks.
//!
//! The cardinality rule (see `docs/schema.md`, "Cardinalità"): if, to respect a limit, a link
//! only needs to be removed from the file of the element being edited, it is replaced
//! without asking; if it must be removed from another element's file, a confirmation is
//! required. With the confirmation the new link is written first and the old ones are
//! removed after: an interruption leaves one link too many, never one too few.

use std::collections::{BTreeMap, HashMap};

use cs_model::{Anchors, Bookmark, Object, RelTarget, Uuid, REL_CHILDREN};
use serde_json::Value;
use cs_schema::{Cardinality, RelationDef, Schema};
use serde::Serialize;

use crate::{lock, order_roots, Actor, Core, CoreError, Op, Permission, Result};

/// Which side of a relation a panel section looks from: the direction determines where the
/// link is stored, which label is shown and whether ordering is possible from there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// The element owns the link: it lives in its file.
    Out,
    /// The element is the far end: the link lives in the other element's file.
    In,
    /// A symmetric relation: the links of both directions together.
    Sym,
    /// A tree relation: the element's children (for example a book's chapters).
    Children,
    /// A tree relation: the element's parent (the book of a chapter).
    Parent,
}

impl Side {
    /// The `snake_case` string form of the side: `"out"`, `"in"`, `"sym"`, `"children"`,
    /// `"parent"`. Never fails; use [`Side::parse`] for the inverse mapping.
    pub fn as_str(self) -> &'static str {
        match self {
            Side::Out => "out",
            Side::In => "in",
            Side::Sym => "sym",
            Side::Children => "children",
            Side::Parent => "parent",
        }
    }

    /// Parses a side from its `snake_case` string form; returns `None` for any other string.
    pub fn parse(s: &str) -> Option<Side> {
        Some(match s {
            "out" => Side::Out,
            "in" => Side::In,
            "sym" => Side::Sym,
            "children" => Side::Children,
            "parent" => Side::Parent,
            _ => return None,
        })
    }
}

/// A link as seen from one element, with everything the relations panel needs to render it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RelItem {
    /// The other element.
    pub id: Uuid,
    /// Who holds the link in its file.
    pub owner: Uuid,
    /// The other element's title; `None` if it no longer exists (a broken reference).
    pub title: Option<String>,
    /// The other element's type key.
    #[serde(rename = "type")]
    pub type_key: Option<String>,
    /// The other element is in the trash (or otherwise outside the space): it doesn't
    /// count towards the cardinality limits.
    pub trashed: bool,
    /// The other element's type is one the relation does not allow.
    pub wrong_type: bool,
    /// The link's attributes (a character's `ruolo` in a scene), as stored in the owner's
    /// file.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub attrs: BTreeMap<String, Value>,
    /// The bookmark in the text of the element open in the panel where the link starts or
    /// arrives, if the link has an end there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qui: Option<BookmarkRef>,
    /// The bookmark in the other element's text, if the link has an end there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub altro: Option<BookmarkRef>,
}

impl RelItem {
    /// The bookmark where the link starts, in the file that holds it (`""` without one): the
    /// other element's when it holds the link, otherwise the open element's.
    pub fn da(&self) -> &str {
        let b = if self.owner == self.id { &self.altro } else { &self.qui };
        b.as_ref().map_or("", |b| b.id.as_str())
    }

    /// The bookmark where the link arrives, in the target's text (`""` without one).
    pub fn a(&self) -> &str {
        let b = if self.owner == self.id { &self.qui } else { &self.altro };
        b.as_ref().map_or("", |b| b.id.as_str())
    }

    /// The link's ends as stored in the holder's file.
    fn ends(&self) -> Anchors {
        let some = |s: &str| (!s.is_empty()).then(|| s.to_owned());
        Anchors { da: some(self.da()), a: some(self.a()) }
    }

    /// The item with the link's `ends` (as in the holder's file) placed on the two sides:
    /// still unresolved (only the ids), see [`BookmarkRef::resolve`].
    fn with_ends(mut self, ends: &Anchors) -> RelItem {
        let (here, there) = if self.owner == self.id { (&ends.a, &ends.da) } else { (&ends.da, &ends.a) };
        self.qui = here.as_deref().map(BookmarkRef::unresolved);
        self.altro = there.as_deref().map(BookmarkRef::unresolved);
        self
    }
}

/// A bookmark at one end of a link, as the relations panel shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BookmarkRef {
    /// The bookmark's id.
    pub id: String,
    /// The bookmark's title, or its text when the title is empty, or the generic name
    /// (`det-bookmark-point`) when both are empty; `None` when the bookmark
    /// is no longer in the text (a missing bookmark).
    pub title: Option<String>,
    /// The color key ([`Bookmark::color_key`]); `""` when the bookmark is missing.
    pub color: String,
}

impl BookmarkRef {
    /// A reference not yet looked up in the text (shown as missing until resolved).
    fn unresolved(id: &str) -> BookmarkRef {
        BookmarkRef { id: id.to_owned(), title: None, color: String::new() }
    }

    /// Fills title and color from the bookmarks of the text that should contain it.
    fn resolve(&mut self, bookmarks: &[Bookmark]) {
        if let Some(b) = bookmarks.iter().find(|b| b.id == self.id) {
            // Il titolo, altrimenti il testo, altrimenti (un punto senza testo intorno) il
            // nome generico, come nell'elenco dei segnalibri.
            self.title = Some(if !b.title.is_empty() {
                b.title.clone()
            } else if !b.text.is_empty() {
                b.text.clone()
            } else {
                cs_i18n::tr!("det-bookmark-point")
            });
            self.color = b.color_key().to_owned();
        }
    }
}

/// A panel section: a relation seen from one side, with its label, limits and items.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RelSection {
    /// The relation key.
    pub key: String,
    /// Which side this section looks from (see [`Side`]).
    pub side: Side,
    /// The relation's name as shown from this side.
    pub label: String,
    /// `false` for relations the schema doesn't know (free relations).
    pub declared: bool,
    /// A single place only (cardinality `one` from this side).
    pub one: bool,
    /// Ordering can be changed from here (the owner's side of an ordered or free
    /// relation).
    pub reorder: bool,
    /// Types allowed for the other element (empty: any type).
    pub types: Vec<String>,
    /// The linked elements.
    pub items: Vec<RelItem>,
    /// A warning: limit exceeded, type not expected, archived relation.
    pub warning: Option<String>,
    /// Whether links can be added from here.
    pub can_add: bool,
}

/// An element's relations, as the details panel shows them.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct RelationsView {
    /// The sections, tree ones first, then the declared outbound, symmetric, inbound and
    /// finally the free ones (see [`Core::relation_view`]).
    pub sections: Vec<RelSection>,
}

/// A link that must be removed to respect a limit, as shown in a confirmation question.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Removal {
    /// The file it is removed from.
    pub holder: Uuid,
    /// The holder's title (for the confirmation text).
    pub holder_title: String,
    /// The element linked in `holder`'s file.
    pub held: Uuid,
    /// The linked element's title (for the confirmation text).
    pub held_title: String,
    /// The link's ends, as stored in `holder`'s file.
    pub ends: Anchors,
    /// The sentence for the confirmation question.
    pub text: String,
}

/// A link request that needs to remove links from other elements' files: the confirmation
/// question to show ([`CoreError::Cardinality`] carries it).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LinkConflict {
    /// The relation key.
    pub relation: String,
    /// The element the new link is written in.
    pub owner: Uuid,
    /// The element the link goes to.
    pub target: Uuid,
    /// The links to remove, one per exceeding limit.
    pub removals: Vec<Removal>,
    /// The message to show: how the limits would be respected.
    pub message: String,
}

/// An element in the relations graph.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GraphNode {
    /// The element's id.
    pub id: Uuid,
    /// The element's title.
    pub title: String,
    /// The element's type key.
    #[serde(rename = "type")]
    pub type_key: String,
    /// The type's name as in the schema (translated).
    pub type_label: String,
    /// Outside the requested group: drawn here because it's linked to a group element.
    pub external: bool,
}

/// A link in the graph: from the owner (where the link lives) to the far end.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GraphEdge {
    /// The element that holds the link.
    pub source: Uuid,
    /// The linked element.
    pub target: Uuid,
    /// The relation key.
    pub rel: String,
    /// The name seen from the owner ("Personaggi", "Capitoli"); the key for free ones.
    pub label: String,
    /// The name seen from the other side ("Appare in", "Libro").
    pub inverse_label: String,
    /// A tree relation (`figli`).
    pub structural: bool,
    /// A symmetric relation (both directions).
    pub symmetric: bool,
    /// Declared in the schema.
    pub declared: bool,
}

/// The relations graph of a space, or of an element's group.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Graph {
    /// The element the group starts from; `None` for the whole space.
    pub root: Option<Uuid>,
    /// The graph's elements.
    pub nodes: Vec<GraphNode>,
    /// The links between them, owner to far end.
    pub edges: Vec<GraphEdge>,
}

/// The plan for a new link: whether it's already there, and which links must give way.
struct LinkPlan {
    /// The same link, with the same ends, exists already: nothing to do.
    already: bool,
    /// The links to remove to respect the limits.
    removals: Vec<Removal>,
}

/// The name of a type, or "any type" when the list is empty. Joins the type labels (as in
/// the schema, lowercased) with " o " ("or") before the last one; used in the error and
/// warning messages about which types a relation allows.
fn types_text(schema: &Schema, types: &[String]) -> String {
    if types.is_empty() {
        return cs_i18n::tr!("core-qualsiasi-tipo");
    }
    let labels: Vec<String> = types.iter().map(|t| schema.type_label(t).to_lowercase()).collect();
    match labels.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} o {last}", rest.join(", ")),
        _ => labels.join(""),
    }
}

impl Core {
    /// The bookmarks in an element's text, in text order (to choose the end of a link).
    ///
    /// Same checks as [`Core::relation_view`]: reading permission on the element, and an
    /// error (not an empty list) when the caller cannot read that document.
    pub fn bookmarks_of(&self, actor: &Actor, space: Uuid, id: Uuid) -> Result<Vec<Bookmark>> {
        self.authorize_on(actor, space, Some(id), Permission::SpaceRead)?;
        let readable = self.readable_set(actor, space)?;
        if !readable.as_ref().is_none_or(|r| r.contains(&id)) {
            return Err(CoreError::NotFound(id.to_string()));
        }
        Ok(self.load(space, id)?.bookmarks())
    }

    /// An element's relations for the panel: first the tree ones (parent and children),
    /// then the declared outbound, symmetric and inbound, finally the free ones.
    ///
    /// Requires reading permission on the element ([`Permission::SpaceRead`]); errors
    /// ([`CoreError::NotFound`], denied) if the element can't be read. Incoming links are
    /// taken from the index cache and shown in the tree reading order; links held by other
    /// elements (inbound, symmetric) also carry their attributes, read from those files.
    /// When the caller sees only some documents, links to the others are left out.
    pub fn relation_view(&self, actor: &Actor, space: Uuid, id: Uuid) -> Result<RelationsView> {
        self.authorize_on(actor, space, Some(id), Permission::SpaceRead)?;
        let readable = self.readable_set(actor, space)?;
        let object = self.load(space, id)?;
        let schema = self.schema_for(space);
        let ty = object.type_key.as_str();
        // Legami in entrata, per relazione (dalla cache), uno per legame con i capi come
        // stanno nel file di chi lo tiene, in ordine di lettura.
        let mut incoming: HashMap<String, Vec<(Uuid, Anchors)>> = HashMap::new();
        {
            let index = lock(&self.index);
            let mut rels: Vec<String> =
                index.backlinks(id)?.relations.into_iter().map(|b| b.rel).filter(|r| r != REL_CHILDREN).collect();
            rels.sort();
            rels.dedup();
            for rel in rels {
                for (src, ends) in index.incoming(id, &rel)? {
                    if index.space_of(src)? == Some(space) {
                        incoming.entry(rel.clone()).or_default().push((src, ends));
                    }
                }
            }
        }
        if incoming.values().any(|v| v.len() > 1) {
            let rank = self.reading_order(space)?;
            for list in incoming.values_mut() {
                // Stabile: i legami dello stesso file restano nel loro ordine.
                list.sort_by_key(|(x, _)| rank.get(x).copied().unwrap_or(usize::MAX));
            }
        }
        let index = lock(&self.index);
        let info = |x: Uuid| index.object(x).ok().flatten();
        let item = |other: Uuid, owner: Uuid, allowed: &[String]| {
            let i = info(other);
            RelItem {
                id: other,
                owner,
                trashed: i.as_ref().is_some_and(|i| i.space != space),
                wrong_type: i.as_ref().is_some_and(|i| !allowed.is_empty() && !allowed.contains(&i.type_key)),
                title: i.as_ref().map(|i| i.title.clone()),
                type_key: i.map(|i| i.type_key),
                attrs: BTreeMap::new(),
                qui: None,
                altro: None,
            }
        };
        let attrs = |t: &RelTarget| match t {
            RelTarget::WithAttrs(r) => r.attrs.clone(),
            RelTarget::Id(_) => BTreeMap::new(),
        };
        // Un legame tenuto da questo elemento, con i suoi capi e attributi.
        let own = |t: &RelTarget, allowed: &[String]| RelItem { attrs: attrs(t), ..item(t.id(), id, allowed).with_ends(&t.anchors()) };
        let mut sections = Vec::new();

        // Albero: il genitore, se la coppia di tipi corrisponde a una relazione strutturale.
        let parent = index.parent_of(id)?;
        if let Some(p) = parent.and_then(|p| info(p).filter(|i| i.space == space)) {
            if let Some(r) = schema.structural_between(&p.type_key, ty) {
                sections.push(RelSection {
                    key: r.key.clone(),
                    side: Side::Parent,
                    label: r.inverse_label.clone(),
                    declared: true,
                    one: true,
                    reorder: false,
                    types: r.from.clone(),
                    items: vec![item(p.id, p.id, &r.from)],
                    warning: None,
                    can_add: true,
                });
            }
        } else if parent.is_none() {
            // Nessun genitore: si può metterlo dentro un elemento di un tipo previsto.
            for r in schema.relations().iter().filter(|r| r.structural && !r.deprecated && r.to.iter().any(|t| t == ty)) {
                sections.push(RelSection {
                    key: r.key.clone(),
                    side: Side::Parent,
                    label: r.inverse_label.clone(),
                    declared: true,
                    one: true,
                    reorder: false,
                    types: r.from.clone(),
                    items: Vec::new(),
                    warning: None,
                    can_add: true,
                });
            }
        }
        // Albero: i figli, divisi per relazione strutturale.
        let structural_from: Vec<&RelationDef> =
            schema.relations().iter().filter(|r| r.structural && !r.deprecated && r.from.iter().any(|t| t == ty)).collect();
        if !structural_from.is_empty() {
            let children = index.children(space, Some(id))?;
            for r in structural_from {
                let items = children
                    .iter()
                    .filter(|c| r.to.contains(&c.info.type_key))
                    .map(|c| item(c.info.id, id, &r.to))
                    .collect();
                sections.push(RelSection {
                    key: r.key.clone(),
                    side: Side::Children,
                    label: r.label.clone(),
                    declared: true,
                    one: false,
                    reorder: false,
                    types: r.to.clone(),
                    items,
                    warning: None,
                    can_add: true,
                });
            }
        }

        // Relazioni dichiarate in uscita (e simmetriche): quelle previste per il tipo, più quelle
        // già nel file anche se il tipo non le prevede o sono archiviate.
        let mut out_keys: Vec<&RelationDef> = schema.relations_from(ty).collect();
        for key in object.rel.keys() {
            if let Some(r) = schema.relation(key).filter(|r| !r.structural) {
                if !out_keys.iter().any(|x| x.key == r.key) {
                    out_keys.push(r);
                }
            }
        }
        // Simmetriche anche solo dal lato di arrivo.
        for r in schema.relations_to(ty).filter(|r| r.symmetric) {
            if !out_keys.iter().any(|x| x.key == r.key) {
                out_keys.push(r);
            }
        }
        for r in out_keys {
            let side = if r.symmetric { Side::Sym } else { Side::Out };
            let held: Vec<&RelTarget> = object.rel.get(&r.key).into_iter().flatten().collect();
            let mut items: Vec<RelItem> = held.iter().map(|t| own(t, &r.to)).collect();
            if r.symmetric {
                for (src, ends) in incoming.remove(&r.key).unwrap_or_default() {
                    // Lo stesso legame scritto nei due file (capi scambiati) si mostra una volta.
                    if !held.iter().any(|t| t.is(src, &ends.swapped())) {
                        items.push(item(src, src, &r.from).with_ends(&ends));
                    }
                }
            }
            let one = r.cardinality == Cardinality::One;
            let live = items.iter().filter(|i| !i.trashed && i.title.is_some()).count();
            let allowed = r.allows_from(ty) || (r.symmetric && r.allows_to(ty));
            let warning = if r.deprecated {
                Some(cs_i18n::tr!("core-relazione-archiviata-collegamenti-restano-ma"))
            } else if !allowed {
                Some(cs_i18n::tr!("core-relazione-prevista", v0 = types_text(&schema, &r.from)))
            } else if one && live > 1 {
                Some(cs_i18n::tr!("core-relazione-ammette-solo-elemento-ce", live = live))
            } else {
                None
            };
            sections.push(RelSection {
                key: r.key.clone(),
                side,
                label: r.label.clone(),
                declared: true,
                one,
                reorder: r.ordered && side == Side::Out,
                types: r.to.clone(),
                items,
                can_add: !r.deprecated && allowed && !(one && live > 1),
                warning,
            });
        }

        // Relazioni dichiarate in entrata.
        let mut in_keys: Vec<&RelationDef> = schema.relations_to(ty).filter(|r| !r.symmetric).collect();
        for key in incoming.keys() {
            if let Some(r) = schema.relation(key).filter(|r| !r.structural && !r.symmetric) {
                if !in_keys.iter().any(|x| x.key == r.key) {
                    in_keys.push(r);
                }
            }
        }
        for r in in_keys {
            let items: Vec<RelItem> = incoming
                .remove(&r.key)
                .unwrap_or_default()
                .into_iter()
                .map(|(src, ends)| item(src, src, &r.from).with_ends(&ends))
                .collect();
            let one = r.inverse_cardinality == Cardinality::One;
            let live = items.len();
            let allowed = r.allows_to(ty);
            let warning = if r.deprecated {
                Some(cs_i18n::tr!("core-relazione-archiviata-collegamenti-restano-ma"))
            } else if !allowed {
                Some(cs_i18n::tr!("core-relazione-arriva", v0 = types_text(&schema, &r.to)))
            } else if one && live > 1 {
                Some(cs_i18n::tr!("core-ammette-solo-elemento-collegato-ce", live = live))
            } else {
                None
            };
            sections.push(RelSection {
                key: r.key.clone(),
                side: Side::In,
                label: r.inverse_label.clone(),
                declared: true,
                one,
                reorder: false,
                types: r.from.clone(),
                items,
                can_add: !r.deprecated && allowed && !(one && live > 1),
                warning,
            });
        }

        // Relazioni libere: in uscita una sezione per nome, in entrata una sezione per nome.
        for (key, targets) in &object.rel {
            if key == REL_CHILDREN || schema.relation(key).is_some() {
                continue;
            }
            sections.push(RelSection {
                key: key.clone(),
                side: Side::Out,
                label: key.clone(),
                declared: false,
                one: false,
                reorder: true,
                types: Vec::new(),
                items: targets.iter().map(|t| own(t, &[])).collect(),
                warning: None,
                can_add: true,
            });
        }
        let mut free_in: Vec<(String, Vec<(Uuid, Anchors)>)> =
            incoming.into_iter().filter(|(k, _)| schema.relation(k).is_none()).collect();
        free_in.sort_by(|a, b| a.0.cmp(&b.0));
        for (key, srcs) in free_in {
            sections.push(RelSection {
                label: key.clone(),
                key,
                side: Side::In,
                declared: false,
                one: false,
                reorder: false,
                types: Vec::new(),
                items: srcs.into_iter().map(|(s, ends)| item(s, s, &[]).with_ends(&ends)).collect(),
                warning: None,
                can_add: true,
            });
        }
        drop(index);
        // Chi vede solo alcuni documenti non vede i collegamenti verso gli altri. Si filtra
        // prima di leggere gli altri file (attributi, segnalibri): di un documento che non si
        // legge non arriva niente nella vista.
        if let Some(r) = readable {
            for sec in &mut sections {
                sec.items.retain(|i| r.contains(&i.id));
            }
        }
        // Gli altri file, letti una volta sola (`None`: non si apre).
        let mut others: HashMap<Uuid, Option<Object>> = HashMap::new();
        let mut other = |x: Uuid| others.entry(x).or_insert_with(|| self.load(space, x).ok()).clone();
        // Attributi dei collegamenti tenuti da altri elementi (in entrata, simmetriche).
        for sec in &mut sections {
            let Some(def) = schema.relation(&sec.key).filter(|d| !d.attributes.is_empty()) else { continue };
            for it in sec.items.iter_mut().filter(|i| i.owner != id && i.title.is_some()) {
                if let Some(o) = other(it.owner) {
                    let ends = it.ends();
                    if let Some(t) = o.rel.get(&def.key).into_iter().flatten().find(|t| t.is(id, &ends)) {
                        it.attrs = attrs(t);
                    }
                }
            }
        }
        // I segnalibri ai capi: quelli di qui dal testo aperto, gli altri dal file dell'altro
        // elemento, letto solo se un legame ha un capo da quella parte.
        let here = object.bookmarks();
        let mut there: HashMap<Uuid, Vec<Bookmark>> = HashMap::new();
        for it in sections.iter_mut().flat_map(|sec| sec.items.iter_mut()) {
            if let Some(q) = it.qui.as_mut() {
                q.resolve(&here);
            }
            let x = it.id;
            if let Some(a) = it.altro.as_mut() {
                let bms = there.entry(x).or_insert_with(|| other(x).map(|o| o.bookmarks()).unwrap_or_default());
                a.resolve(bms);
            }
        }
        Ok(RelationsView { sections })
    }

    /// The relations graph, with the schema's names. Comments do not appear.
    ///
    /// - Without `root`: the whole space, with all the links (tree included).
    /// - With `root`: its **group**, i.e. the element and everything it contains in the tree,
    ///   with the links between them and those towards external elements, which appear as
    ///   `external`. The other space elements stay out: so a group loads fast even in a
    ///   large space.
    ///
    /// Requires entering the space without `root`, or reading permission on it with one;
    /// [`CoreError::NotFound`] if the element isn't in the space. When the caller reads only
    /// some documents, nodes and edges touching the others are removed.
    pub fn graph(&self, actor: &Actor, space: Uuid, root: Option<Uuid>) -> Result<Graph> {
        match root {
            Some(r) => self.authorize_on(actor, space, Some(r), Permission::SpaceRead)?,
            None => self.authorize_enter(actor, space)?,
        }
        let readable = self.readable_set(actor, space)?;
        self.require_space(space)?;
        let schema = self.schema_for(space);
        let index = lock(&self.index);
        let info = |id: Uuid| {
            index.object(id).ok().flatten().filter(|o| o.space == space && o.type_key != cs_model::COMMENT_TYPE)
        };
        let mut objects: HashMap<Uuid, (cs_index::ObjectInfo, bool)> = HashMap::new();
        let triples: Vec<(Uuid, String, Uuid)> = match root {
            None => {
                for o in index.objects_in_space(space)? {
                    if o.type_key != cs_model::COMMENT_TYPE {
                        objects.insert(o.id, (o, false));
                    }
                }
                index.relations_in_space(space)?
            }
            Some(root) => {
                let Some(r) = info(root) else {
                    return Err(CoreError::NotFound(cs_i18n::tr!("core-elemento-nello-spazio", root = root)));
                };
                // Il gruppo: la radice e i suoi discendenti.
                objects.insert(root, (r, false));
                let mut stack = vec![root];
                while let Some(id) = stack.pop() {
                    for c in index.children(space, Some(id))? {
                        if c.info.type_key != cs_model::COMMENT_TYPE && !objects.contains_key(&c.info.id) {
                            stack.push(c.info.id);
                            objects.insert(c.info.id, (c.info, false));
                        }
                    }
                }
                let group: Vec<Uuid> = objects.keys().copied().collect();
                let mut seen = std::collections::HashSet::new();
                let mut triples = Vec::new();
                for id in group {
                    for t in index.relations_of(id)? {
                        if seen.insert(t.clone()) {
                            triples.push(t);
                        }
                    }
                }
                // Gli elementi esterni ai capi dei collegamenti.
                for (src, _, dst) in &triples {
                    for x in [*src, *dst] {
                        if let std::collections::hash_map::Entry::Vacant(slot) = objects.entry(x) {
                            if let Some(o) = info(x) {
                                slot.insert((o, true));
                            }
                        }
                    }
                }
                triples.sort();
                triples
            }
        };
        let mut edges = Vec::new();
        for (src, rel, dst) in triples {
            let (Some((s, _)), Some((d, _))) = (objects.get(&src), objects.get(&dst)) else { continue };
            let edge = if rel == REL_CHILDREN {
                let r = schema.structural_between(&s.type_key, &d.type_key);
                GraphEdge {
                    source: src,
                    target: dst,
                    label: r.map_or_else(|| cs_i18n::tr!("core-contiene"), |r| r.label.clone()),
                    inverse_label: r.map_or_else(|| cs_i18n::tr!("core-dentro"), |r| r.inverse_label.clone()),
                    rel: r.map_or_else(|| REL_CHILDREN.to_owned(), |r| r.key.clone()),
                    structural: true,
                    symmetric: false,
                    declared: r.is_some(),
                }
            } else {
                let r = schema.relation(&rel);
                GraphEdge {
                    source: src,
                    target: dst,
                    label: r.map_or_else(|| rel.clone(), |r| r.label.clone()),
                    inverse_label: r.map_or_else(|| rel.clone(), |r| r.inverse_label.clone()),
                    rel,
                    structural: false,
                    symmetric: r.is_some_and(|r| r.symmetric),
                    declared: r.is_some(),
                }
            };
            edges.push(edge);
        }
        let mut nodes: Vec<GraphNode> = objects
            .into_values()
            .map(|(o, external)| GraphNode {
                id: o.id,
                type_label: schema.type_label(&o.type_key).to_owned(),
                title: o.title,
                type_key: o.type_key,
                external,
            })
            .collect();
        nodes.sort_by_key(|n| n.id);
        let (mut nodes, mut edges) = (nodes, edges);
        if let Some(r) = readable {
            nodes.retain(|n| r.contains(&n.id));
            edges.retain(|e| r.contains(&e.source) && r.contains(&e.target));
        }
        Ok(Graph { root, nodes, edges })
    }

    /// Position of every space element in the tree reading order: roots follow the space's
    /// `root_order`, then parents come before their children, depth-first. An
    /// element missing from the map is put last by the caller. Used to present incoming relations
    /// in the reading order.
    fn reading_order(&self, space: Uuid) -> Result<HashMap<Uuid, usize>> {
        let meta = self.require_space(space)?;
        let index = lock(&self.index);
        let mut roots = index.children(space, None)?;
        order_roots(&mut roots, &meta.root_order);
        let mut out = HashMap::new();
        let mut stack: Vec<Uuid> = roots.iter().rev().map(|n| n.info.id).collect();
        while let Some(id) = stack.pop() {
            if out.contains_key(&id) {
                continue;
            }
            out.insert(id, out.len());
            let children = index.children(space, Some(id))?;
            stack.extend(children.iter().rev().map(|n| n.info.id));
        }
        Ok(out)
    }

    /// What linking `owner` to `target` with a declared relation and the `ends` (as stored in
    /// `owner`'s file) needs: whether that link is already there, and which links must be
    /// removed to respect the limits. Checks types, space and limits already exceeded (which
    /// block additions).
    ///
    /// `target` must be in `space` and different from `owner`, the relation not deprecated,
    /// and the type pair must fit (for a symmetric relation, either direction fits):
    /// otherwise [`CoreError::Invalid`]. A `one` cardinality already holding more than one
    /// live link is an error. Returns `already: true` with no removals when the same link
    /// (target and ends) exists, possibly stored in the target's file with the ends swapped
    /// for a symmetric relation. Every link counts once for the limits, also several links
    /// between the same two elements with different ends. Must be called holding the write
    /// lock.
    fn plan_link(&self, space: Uuid, owner: &Object, def: &RelationDef, target: Uuid, ends: &Anchors) -> Result<LinkPlan> {
        let schema = self.schema_for(space);
        // Il file dell'altro elemento: i legami simmetrici che tiene lui, con i capi.
        let target_obj = if def.symmetric { self.load(space, target).ok() } else { None };
        let index = lock(&self.index);
        let info = |x: Uuid| index.object(x).ok().flatten();
        let Some(t) = info(target).filter(|i| i.space == space) else {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-oggetto-non-questo-spazio", target = target)));
        };
        if def.deprecated {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-relazione-archiviata", v0 = def.label)));
        }
        if target == owner.id {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-elemento-non-collega-se-stesso")));
        }
        let fits = |a: &str, b: &str| def.allows_from(a) && def.allows_to(b);
        if !(fits(&owner.type_key, &t.type_key) || (def.symmetric && fits(&t.type_key, &owner.type_key))) {
            return Err(CoreError::Invalid(format!(
                "«{}» collega {} a {}",
                def.label,
                types_text(&schema, &def.from),
                types_text(&schema, &def.to)
            )));
        }
        let key = def.key.as_str();
        let live = |x: &Uuid| index.space_of(*x).ok().flatten() == Some(space);
        let title = |x: Uuid| info(x).map(|i| i.title).filter(|t| !t.is_empty()).unwrap_or_else(|| cs_i18n::tr!("core-senza-titolo"));
        let held: Vec<&RelTarget> = owner.rel.get(key).into_iter().flatten().collect();
        let towards_owner = if def.symmetric { index.incoming(owner.id, key)? } else { Vec::new() };
        let held_by_target = towards_owner.iter().any(|(src, e)| *src == target && *e == ends.swapped());
        if held.iter().any(|t| t.is(target, ends)) || held_by_target {
            return Ok(LinkPlan { already: true, removals: Vec::new() });
        }
        // Legami come (file che lo tiene, elemento collegato in quel file, capi in quel file).
        let mut owner_links: Vec<(Uuid, Uuid, Anchors)> =
            held.iter().filter(|t| live(&t.id())).map(|t| (owner.id, t.id(), t.anchors())).collect();
        let mut target_links: Vec<(Uuid, Uuid, Anchors)> =
            index.incoming(target, key)?.into_iter().filter(|(x, _)| live(x)).map(|(x, e)| (x, target, e)).collect();
        if def.symmetric {
            owner_links.extend(towards_owner.into_iter().filter(|(x, _)| live(x)).map(|(x, e)| (x, owner.id, e)));
            let target_held = target_obj.as_ref().and_then(|o| o.rel.get(key)).into_iter().flatten();
            target_links.extend(target_held.filter(|r| live(&r.id())).map(|r| (target, r.id(), r.anchors())));
        }
        let (owner_t, target_t) = (title(owner.id), title(target));
        let inverse = if def.symmetric { &def.label } else { &def.inverse_label };
        let mut removals: Vec<Removal> = Vec::new();
        if def.cardinality == Cardinality::One {
            match owner_links.as_slice() {
                [] => {}
                [(holder, held, e)] => {
                    let partner = if *holder == owner.id { *held } else { *holder };
                    removals.push(Removal {
                        holder: *holder,
                        holder_title: title(*holder),
                        held: *held,
                        held_title: title(*held),
                        ends: e.clone(),
                        text: cs_i18n::tr!("core-passa", owner_t = owner_t, v1 = def.label, v2 = title(partner), target_t = target_t),
                    });
                }
                many => {
                    return Err(CoreError::Invalid(cs_i18n::tr!("core-ha-gia-collegamenti-ne-ammette", owner_t = owner_t, v1 = many.len(), v2 = def.label)))
                }
            }
        }
        if def.inverse_cardinality == Cardinality::One {
            match target_links.as_slice() {
                [] => {}
                [(holder, held, e)] => {
                    let partner = if *holder == target { *held } else { *holder };
                    if !removals.iter().any(|r| r.holder == *holder && r.held == *held && r.ends == *e) {
                        removals.push(Removal {
                            holder: *holder,
                            holder_title: title(*holder),
                            held: *held,
                            held_title: title(*held),
                            ends: e.clone(),
                            text: cs_i18n::tr!("core-passa-2", target_t = target_t, inverse = inverse, v2 = title(partner), owner_t = owner_t),
                        });
                    }
                }
                many => {
                    return Err(CoreError::Invalid(cs_i18n::tr!("core-ha-gia-collegamenti-ne-ammette-2", target_t = target_t, v1 = many.len(), inverse = inverse)))
                }
            }
        }
        Ok(LinkPlan { already: false, removals })
    }

    /// Checks a batch's declared-relation operations (for `apply_ops`): types and limits for
    /// `AddRelation`, with silent replacement when only this file changes; types and limits
    /// for `SetRelation`. Tree relations only change by moving.
    ///
    /// Unknown relation names pass through untouched (they are free relations). An
    /// `AddRelation` whose plan needs removals from another element's file returns a
    /// [`CoreError::Cardinality`] conflict; a silent plan rewrites the removals as
    /// `RemoveRelation` ops followed by the `AddRelation`. Returns the checked op list.
    pub(crate) fn check_relations(&self, space: Uuid, object: &Object, ops: Vec<Op>) -> Result<Vec<Op>> {
        let schema = self.schema_for(space);
        let mut out = Vec::with_capacity(ops.len());
        for op in ops {
            match op {
                Op::AddRelation { rel, target, da, a } => {
                    let Some(def) = schema.relation(rel.trim()) else {
                        out.push(Op::AddRelation { rel, target, da, a });
                        continue;
                    };
                    if def.structural {
                        return Err(CoreError::Invalid(cs_i18n::tr!("core-cambia-spostando-elementi-nell-albero", v0 = def.label)));
                    }
                    let plan = self.plan_link(space, object, def, target, &Anchors { da: da.clone(), a: a.clone() })?;
                    if plan.already {
                        continue;
                    }
                    if plan.removals.iter().any(|r| r.holder != object.id) {
                        return Err(self.link_conflict(def, object.id, target, plan.removals));
                    }
                    for r in plan.removals {
                        out.push(Op::RemoveRelation { rel: def.key.clone(), target: r.held, da: r.ends.da, a: r.ends.a });
                    }
                    out.push(Op::AddRelation { rel: def.key.clone(), target, da, a });
                }
                Op::SetRelation { rel, targets } => {
                    if let Some(def) = schema.relation(rel.trim()) {
                        self.check_set_relation(space, object, def, &targets)?;
                    }
                    out.push(Op::SetRelation { rel, targets });
                }
                other => out.push(other),
            }
        }
        Ok(out)
    }

    /// Validates a `SetRelation` on a declared relation: tree relations, cardinality, types and
    /// the inverse `one` limit.
    ///
    /// Structural relations are rejected ([`CoreError::Invalid`]: they change by moving).
    /// `one` from the owner's side rejects more than one target when at least one is new;
    /// every new target must exist in `space`, fit the types, and (with inverse `one`) not
    /// already be linked from another element. Nothing is written.
    fn check_set_relation(&self, space: Uuid, object: &Object, def: &RelationDef, targets: &[RelTarget]) -> Result<()> {
        if def.structural {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-cambia-spostando-elementi-nell-albero", v0 = def.label)));
        }
        let before: Vec<Uuid> = object.rel.get(&def.key).into_iter().flatten().map(RelTarget::id).collect();
        let new: Vec<Uuid> = targets.iter().map(RelTarget::id).filter(|t| !before.contains(t)).collect();
        if def.cardinality == Cardinality::One && targets.len() > 1 && !new.is_empty() {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-ammette-solo-elemento", v0 = def.label)));
        }
        let schema = self.schema_for(space);
        let index = lock(&self.index);
        for t in new {
            let info = index.object(t)?.filter(|i| i.space == space);
            let Some(info) = info else {
                return Err(CoreError::Invalid(cs_i18n::tr!("core-oggetto-non-questo-spazio-2", t = t)));
            };
            if !def.allows_to(&info.type_key) || !def.allows_from(&object.type_key) {
                return Err(CoreError::Invalid(format!(
                    "«{}» collega {} a {}",
                    def.label,
                    types_text(&schema, &def.from),
                    types_text(&schema, &def.to)
                )));
            }
            if def.inverse_cardinality == Cardinality::One
                && index.owners_of(t, &def.key)?.iter().any(|o| *o != object.id && index.space_of(*o).ok().flatten() == Some(space))
            {
                return Err(CoreError::Invalid(cs_i18n::tr!("core-gia-collegato-altro-elemento", v0 = info.title, v1 = def.label)));
            }
        }
        Ok(())
    }

    /// Builds the [`CoreError::Cardinality`] asking to confirm removing links from other files:
    /// carries a [`LinkConflict`] with the relation, the two elements and the `removals`; the
    /// message joins each removal's question text with "; ".
    fn link_conflict(&self, def: &RelationDef, owner: Uuid, target: Uuid, removals: Vec<Removal>) -> CoreError {
        let lines: Vec<&str> = removals.iter().map(|r| r.text.as_str()).collect();
        CoreError::Cardinality(Box::new(LinkConflict {
            relation: def.key.clone(),
            owner,
            target,
            message: cs_i18n::tr!("core-rispettare-limiti", v0 = def.label, v1 = lines.join("; ")),
            removals,
        }))
    }

    /// Links `owner` to `target` with the relation `rel`, writing in `owner`'s file: the plain
    /// link, without ends (see [`Core::link_ends`]).
    #[allow(clippy::too_many_arguments)]
    pub fn link(
        &self,
        actor: &Actor,
        space: Uuid,
        owner: Uuid,
        rel: &str,
        target: Uuid,
        view: Option<Uuid>,
        replace: bool,
    ) -> Result<()> {
        self.link_ends(actor, space, owner, rel, target, &Anchors::default(), view, replace)
    }

    /// Links `owner` to `target` with the relation `rel` and the `ends` (`da` a bookmark in
    /// `owner`'s text, `a` one in `target`'s), writing in `owner`'s file. A link with the
    /// same target and ends already there (or, for a symmetric relation, in `target`'s file
    /// with the ends swapped) is left as it is.
    ///
    /// `view` is the element open in the panel (usually one of the two). If a link must be
    /// removed from a different element's file to respect the limits, without `replace`
    /// nothing changes and [`CoreError::Cardinality`] is returned with the question to ask;
    /// with `replace` the new link is written first, then the old ones are removed.
    ///
    /// Requires edit permission on `owner` (and on any other holder whose file a removal
    /// touches), and reading permission on `target` when `ends.a` is given. An empty `rel`
    /// means the core's plain link (`collegamento`); an unknown `rel` adds the link as a free
    /// relation; a structural relation moves the element in the tree instead (see
    /// `link_structural`), and takes no ends.
    /// [`CoreError::Invalid`] when a bookmark of `ends` is not in its text.
    #[allow(clippy::too_many_arguments)]
    pub fn link_ends(
        &self,
        actor: &Actor,
        space: Uuid,
        owner: Uuid,
        rel: &str,
        target: Uuid,
        ends: &Anchors,
        view: Option<Uuid>,
        replace: bool,
    ) -> Result<()> {
        // Il collegamento si scrive nel file di `owner` (le altre scritture si controllano dove avvengono).
        self.authorize_on(actor, space, Some(owner), Permission::ObjectEdit)?;
        let schema = self.schema_for(space);
        // Senza un nome di relazione si fa un collegamento semplice, quello del nucleo.
        let rel = rel.trim();
        let rel = if rel.is_empty() { cs_schema::REL_COLLEGAMENTO } else { rel };
        let def = schema.relation(rel);
        if let Some(def) = def.filter(|d| d.structural) {
            if !ends.is_empty() {
                return Err(CoreError::Invalid(cs_i18n::tr!("core-capi-nell-albero", v0 = def.label)));
            }
            return self.link_structural(actor, space, owner, def, target);
        }
        let Some(def) = def else {
            self.check_ends(actor, space, &self.load(space, owner)?, target, ends)?;
            let op = Op::AddRelation { rel: rel.to_owned(), target, da: ends.da.clone(), a: ends.a.clone() };
            self.apply_ops(actor, space, owner, vec![op])?;
            return Ok(());
        };
        let _w = lock(&self.writer);
        self.require_writable(space)?;
        let owner_obj = self.load(space, owner)?;
        self.check_ends(actor, space, &owner_obj, target, ends)?;
        let plan = self.plan_link(space, &owner_obj, def, target, ends)?;
        if plan.already {
            return Ok(());
        }
        for r in plan.removals.iter().filter(|r| r.holder != owner) {
            self.authorize_on(actor, space, Some(r.holder), Permission::ObjectEdit)?;
        }
        let view = view.unwrap_or(owner);
        if !replace && plan.removals.iter().any(|r| r.holder != view) {
            return Err(self.link_conflict(def, owner, target, plan.removals));
        }
        let key = def.key.clone();
        let remove = |r: &Removal| Op::RemoveRelation { rel: key.clone(), target: r.held, da: r.ends.da.clone(), a: r.ends.a.clone() };
        let mut ops: Vec<Op> = plan.removals.iter().filter(|r| r.holder == owner).map(remove).collect();
        ops.push(Op::AddRelation { rel: key.clone(), target, da: ends.da.clone(), a: ends.a.clone() });
        self.apply_ops_locked(actor, space, owner, ops, false)?;
        for r in plan.removals.iter().filter(|r| r.holder != owner) {
            self.apply_ops_locked(actor, space, r.holder, vec![remove(r)], false)?;
        }
        Ok(())
    }

    /// Checks that the bookmarks of `ends` are in the texts: `da` in `owner`'s, `a` in
    /// `target`'s (which the actor must be able to read). [`CoreError::Invalid`] otherwise.
    fn check_ends(&self, actor: &Actor, space: Uuid, owner: &Object, target: Uuid, ends: &Anchors) -> Result<()> {
        let missing = |id: &str| CoreError::Invalid(cs_i18n::tr!("core-segnalibro-non-trovato", id = id));
        if let Some(da) = &ends.da {
            if !owner.bookmarks().iter().any(|b| b.id == *da) {
                return Err(missing(da));
            }
        }
        if let Some(a) = &ends.a {
            self.authorize_on(actor, space, Some(target), Permission::SpaceRead)?;
            let found = self.load(space, target).is_ok_and(|t| t.bookmarks().iter().any(|b| b.id == *a));
            if !found {
                return Err(missing(a));
            }
        }
        Ok(())
    }

    /// Tree relations: `parent` is the parent and `child` the child. The child leaves its old
    /// parent and goes to the end of the new one's children, like dragging it in the tree.
    ///
    /// Errors ([`CoreError::Invalid`]) if either element isn't in `space` or the type pair
    /// doesn't fit the relation. Does nothing when the child already has that parent.
    fn link_structural(&self, actor: &Actor, space: Uuid, parent: Uuid, def: &RelationDef, child: Uuid) -> Result<()> {
        let (p, c) = {
            let index = lock(&self.index);
            (index.object(parent)?, index.object(child)?)
        };
        let (Some(p), Some(c)) = (p.filter(|i| i.space == space), c.filter(|i| i.space == space)) else {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-elementi-devono-essere-questo-spazio")));
        };
        if !def.allows_from(&p.type_key) || !def.allows_to(&c.type_key) {
            let schema = self.schema_for(space);
            return Err(CoreError::Invalid(cs_i18n::tr!("core-mette-dentro", v0 = def.label, v1 = types_text(&schema, &def.to), v2 = types_text(&schema, &def.from))));
        }
        if lock(&self.index).parent_of(child)? == Some(parent) {
            return Ok(());
        }
        self.move_object(actor, space, child, Some(parent), None)
    }

    /// Removes the plain link (without ends) between `a` and `b` (see [`Core::unlink_ends`]).
    pub fn unlink(&self, actor: &Actor, space: Uuid, a: Uuid, rel: &str, b: Uuid) -> Result<()> {
        self.unlink_ends(actor, space, a, rel, b, &Anchors::default())
    }

    /// Removes the link between `a` and `b` with the `ends` as seen from `a` (`da` in `a`'s
    /// text, `a` in `b`'s): from `a`'s file, or, for a symmetric relation, from `b`'s (with
    /// the ends swapped) if that is where it lives. Other links between the two, with other
    /// ends, stay. If there is no such link, does nothing (no error).
    ///
    /// Requires entering the space and edit permission on the element whose file the link is
    /// removed from. A structural relation is rejected: tree links change by moving.
    pub fn unlink_ends(&self, actor: &Actor, space: Uuid, a: Uuid, rel: &str, b: Uuid, ends: &Anchors) -> Result<()> {
        self.authorize_enter(actor, space)?;
        let schema = self.schema_for(space);
        let rel = rel.trim();
        if schema.relation(rel).is_some_and(|r| r.structural) {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-collegamenti-dell-albero-cambiano-spostando")));
        }
        let _w = lock(&self.writer);
        self.require_writable(space)?;
        let holds = |o: &Object, x: Uuid, e: &Anchors| o.rel.get(rel).is_some_and(|l| l.iter().any(|t| t.is(x, e)));
        let remove = |x: Uuid, e: Anchors| vec![Op::RemoveRelation { rel: rel.to_owned(), target: x, da: e.da, a: e.a }];
        let obj_a = self.load(space, a)?;
        let swapped = ends.swapped();
        if holds(&obj_a, b, ends) {
            self.authorize_on(actor, space, Some(a), Permission::ObjectEdit)?;
            self.apply_ops_locked(actor, space, a, remove(b, ends.clone()), false)?;
        } else if schema.relation(rel).is_some_and(|r| r.symmetric) && holds(&self.load(space, b)?, a, &swapped) {
            self.authorize_on(actor, space, Some(b), Permission::ObjectEdit)?;
            self.apply_ops_locked(actor, space, b, remove(a, swapped), false)?;
        }
        Ok(())
    }

    /// Changes an attribute of the plain link `owner` → `target` (see
    /// [`Core::set_relation_attr_ends`]).
    #[allow(clippy::too_many_arguments)]
    pub fn set_relation_attr(
        &self,
        actor: &Actor,
        space: Uuid,
        owner: Uuid,
        rel: &str,
        target: Uuid,
        attr: &str,
        value: Option<Value>,
    ) -> Result<()> {
        self.set_relation_attr_ends(actor, space, owner, rel, target, &Anchors::default(), attr, value)
    }

    /// Changes an attribute of the link `owner` → `target` with the `ends` (in `owner`'s
    /// file): `None` removes it. The value is checked against the attribute kind declared by the relation.
    ///
    /// Requires edit permission on `owner`. Errors with [`CoreError::Invalid`] if the
    /// relation is not declared or has no such attribute, or the value doesn't fit its kind;
    /// [`CoreError::NotFound`] if the link doesn't exist. Setting a value already there (or
    /// removing one that is absent) does nothing. A target whose attributes become empty is
    /// stored back as a plain `Id`.
    #[allow(clippy::too_many_arguments)]
    pub fn set_relation_attr_ends(
        &self,
        actor: &Actor,
        space: Uuid,
        owner: Uuid,
        rel: &str,
        target: Uuid,
        ends: &Anchors,
        attr: &str,
        value: Option<Value>,
    ) -> Result<()> {
        self.authorize_on(actor, space, Some(owner), Permission::ObjectEdit)?;
        let schema = self.schema_for(space);
        let Some(def) = schema.relation(rel) else {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-relazione-non-dichiarata-non-ha", rel = rel)));
        };
        let Some(adef) = def.attributes.iter().find(|a| a.key == attr) else {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-non-ha-attributo", v0 = def.label, attr = attr)));
        };
        let value = match value {
            Some(v) => cs_schema::normalize_value(&adef.kind, &v)
                .map_err(|e| CoreError::Invalid(format!("«{}»: {e}", adef.label)))?,
            None => None,
        };
        let _w = lock(&self.writer);
        self.require_writable(space)?;
        let object = self.load(space, owner)?;
        let mut targets = object.rel.get(&def.key).cloned().unwrap_or_default();
        let Some(t) = targets.iter_mut().find(|t| t.is(target, ends)) else {
            return Err(CoreError::NotFound(cs_i18n::tr!("core-collegamento", target = target)));
        };
        let mut attrs = match t {
            RelTarget::WithAttrs(r) => std::mem::take(&mut r.attrs),
            _ => BTreeMap::new(),
        };
        match value {
            Some(v) => {
                if attrs.get(attr) == Some(&v) {
                    return Ok(());
                }
                attrs.insert(attr.to_owned(), v);
            }
            None => {
                if attrs.remove(attr).is_none() {
                    return Ok(());
                }
            }
        }
        *t = RelTarget::build(target, ends.clone(), attrs);
        self.apply_ops_locked(actor, space, owner, vec![Op::SetRelation { rel: def.key.clone(), targets }], false)?;
        Ok(())
    }

    /// Moves the plain link `owner` → `target` (see [`Core::reorder_relation_ends`]).
    pub fn reorder_relation(&self, actor: &Actor, space: Uuid, owner: Uuid, rel: &str, target: Uuid, delta: i32) -> Result<()> {
        self.reorder_relation_ends(actor, space, owner, rel, target, &Anchors::default(), delta)
    }

    /// Moves the link to `target` with the `ends` by `delta` places in the owner's list (`-1`
    /// up, `+1` down); the position is clamped to the list. Does nothing when the link is
    /// already there.
    ///
    /// Requires edit permission on `owner`. Rejects [`REL_CHILDREN`] ([`CoreError::Invalid`]:
    /// children order changes by moving in the tree) and [`CoreError::NotFound`] when the
    /// link isn't in the list.
    #[allow(clippy::too_many_arguments)]
    pub fn reorder_relation_ends(
        &self,
        actor: &Actor,
        space: Uuid,
        owner: Uuid,
        rel: &str,
        target: Uuid,
        ends: &Anchors,
        delta: i32,
    ) -> Result<()> {
        self.authorize_on(actor, space, Some(owner), Permission::ObjectEdit)?;
        if rel == REL_CHILDREN {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-ordine-figli-cambia-nell-albero")));
        }
        let _w = lock(&self.writer);
        self.require_writable(space)?;
        let object = self.load(space, owner)?;
        let mut targets = object.rel.get(rel).cloned().unwrap_or_default();
        let Some(from) = targets.iter().position(|t| t.is(target, ends)) else {
            return Err(CoreError::NotFound(cs_i18n::tr!("core-collegamento", target = target)));
        };
        let to = (from as i64 + i64::from(delta)).clamp(0, targets.len() as i64 - 1) as usize;
        if to == from {
            return Ok(());
        }
        let t = targets.remove(from);
        targets.insert(to, t);
        self.apply_ops_locked(actor, space, owner, vec![Op::SetRelation { rel: rel.to_owned(), targets }], false)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un segnalibro puntuale senza titolo né testo intorno non si mostra come «§ » vuoto:
    /// prende il nome generico, come nell'elenco dei segnalibri.
    #[test]
    fn segnalibro_puntuale_senza_testo_ha_un_nome() {
        let b = Bookmark {
            id: "bm1".into(),
            block: cs_model::new_id(),
            title: String::new(),
            color: String::new(),
            point: true,
            text: String::new(),
        };
        let mut r = BookmarkRef::unresolved("bm1");
        r.resolve(std::slice::from_ref(&b));
        assert_eq!(r.title, Some(cs_i18n::tr!("det-bookmark-point")));
        assert!(!r.title.as_deref().unwrap_or_default().is_empty());
        // Con un testo intorno vale il testo.
        let mut r = BookmarkRef::unresolved("bm1");
        r.resolve(&[Bookmark { text: "prima e dopo".into(), ..b }]);
        assert_eq!(r.title.as_deref(), Some("prima e dopo"));
    }
}
