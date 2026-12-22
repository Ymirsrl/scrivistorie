//! Scrivistorie packages: an element (with its children) or a whole space exported **in
//! clear**, in the JSON format of the platform's objects, to carry them to another space
//! (for example from an encrypted space to a clear one, or to another working folder).
//!
//! A package is a single JSON file, with the extension `.scst` (`<name>.scst`; until November
//! 23, 2026 it was `<name>.scrivistorie.json`, which is still imported):
//!
//! ```text
//! {"formato": "scrivistorie-pacchetto", "versione": 1, "esportato": "<RFC 3339>",
//!  "spazio": "<name of the originating space>", "radici": [id, …],
//!  "oggetti": [<object as in objects/<id>.json>, …],
//!  "immagini": {"<file name>": "<base64>", …}}
//! ```
//!
//! On import every object and block receives a new id (rewritten also in the relations and
//! internal references of the package): the same package can be imported several times, even
//! next to the originals. References to objects outside the package stay as they are.
//! History, comments and suggestions do not enter the package.

use std::collections::{BTreeMap, HashMap, HashSet};

use base64::Engine as _;
use cs_model::{Object, RelTarget, Uuid, REL_CHILDREN};
use serde::{Deserialize, Serialize};

use crate::auth::Permission;
use crate::media::media_refs;
use crate::time::now_rfc3339;
use crate::{lock, order_roots, Actor, Core, CoreError, ImportNode, Result};

/// The value of `formato` in a package file.
pub const PACKAGE_FORMAT: &str = "scrivistorie-pacchetto";
/// The extension of package files (ScRiviSTorie, STorie): a single one, so the double click
/// works even where only the last extension counts (Windows, macOS).
pub const PACKAGE_EXT: &str = "scst";
/// The previous extension, still recognized.
pub const PACKAGE_EXT_OLD: &str = "scrivistorie.json";
/// The version of the package format written here; a higher one is refused on import.
pub const PACKAGE_VERSION: u64 = 1;

/// A package file: the exported objects, their roots, and the referenced images in base64.
#[derive(Serialize, Deserialize)]
pub struct Package {
    /// Always [`PACKAGE_FORMAT`].
    pub formato: String,
    /// The package format version ([`PACKAGE_VERSION`]).
    pub versione: u64,
    /// Export timestamp in RFC 3339.
    #[serde(default)]
    pub esportato: String,
    /// The name of the originating space.
    #[serde(default)]
    pub spazio: String,
    /// The ids of the exported top-level elements.
    pub radici: Vec<Uuid>,
    /// The objects, each as in `objects/<id>.json`.
    pub oggetti: Vec<serde_json::Value>,
    /// The referenced images: file name → base64 content.
    #[serde(default)]
    pub immagini: BTreeMap<String, String>,
}

impl Package {
    /// The proposed file name: the title of the first root (or of the space).
    ///
    /// Uses the `titolo`, `nome` or `title` field of the first object (with a single root),
    /// else the space name; keeps only letters, digits, spaces, `-` and `_`, collapsing
    /// whitespace, and falls back to "Scrivistorie".
    pub fn file_stem(&self) -> String {
        let title = self
            .oggetti
            .first()
            .and_then(|o| o.get("fields"))
            .and_then(|f| f.as_object())
            .and_then(|f| ["titolo", "nome", "title"].iter().find_map(|k| f.get(*k)?.as_str().map(str::to_owned)));
        let name = if self.radici.len() == 1 { title.unwrap_or_default() } else { self.spazio.clone() };
        let clean: String = name
            .chars()
            .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' { c } else { ' ' })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if clean.is_empty() { "Scrivistorie".into() } else { clean }
    }
}

impl Core {
    /// Exports an element in clear (with its descendants when `descendants`) or, with `id`
    /// `None`, the whole space. An encrypted space must be open.
    ///
    /// Requires the `SpaceRead` permission. Children not included in the package are pruned,
    /// missing images stay missing, and the images actually readable are base64-encoded into
    /// the package. Errors with `Locked` if the space is encrypted and closed.
    pub fn export_package(&self, actor: &Actor, space: Uuid, id: Option<Uuid>, descendants: bool) -> Result<Package> {
        self.require_exportable(space)?;
        self.authorize_on(actor, space, id, Permission::SpaceRead)?;
        if self.store.is_encrypted(space) && !self.store.is_unlocked(space) {
            return Err(CoreError::Locked(space));
        }
        let meta = self.require_space(space)?;
        let roots: Vec<Uuid> = match id {
            Some(id) => vec![id],
            None => {
                let mut nodes = lock(&self.index).children(space, None)?;
                order_roots(&mut nodes, &meta.root_order);
                nodes.iter().map(|n| n.info.id).collect()
            }
        };
        let mut objects = Vec::new();
        for r in &roots {
            objects.extend(self.collect(actor, space, *r, descendants || id.is_none())?.into_iter().map(|(_, o)| o));
        }
        let included: HashSet<Uuid> = objects.iter().map(|o| o.id).collect();
        let mut images = BTreeMap::new();
        let mut oggetti = Vec::with_capacity(objects.len());
        for mut o in objects {
            // Solo i figli che sono nel pacchetto (con «solo questo elemento» non ce n'è).
            if let Some(children) = o.rel.get_mut(REL_CHILDREN) {
                children.retain(|c| included.contains(&c.id()));
                if children.is_empty() {
                    o.rel.remove(REL_CHILDREN);
                }
            }
            for name in media_refs(&o) {
                if images.contains_key(&name) {
                    continue;
                }
                // Un'immagine che manca resta mancante, come nello spazio.
                if let Some((_, bytes)) = self.store.read_media(space, &name)? {
                    images.insert(name, base64::engine::general_purpose::STANDARD.encode(bytes));
                }
            }
            oggetti.push(serde_json::to_value(&o).map_err(|e| CoreError::Invalid(e.to_string()))?);
        }
        Ok(Package {
            formato: PACKAGE_FORMAT.into(),
            versione: PACKAGE_VERSION,
            esportato: now_rfc3339(),
            spazio: meta.name,
            radici: roots,
            oggetti,
            immagini: images,
        })
    }

    /// Imports a package into the space, under `parent` or at the top level. Returns the
    /// number of objects created.
    pub fn import_package(&self, actor: &Actor, space: Uuid, parent: Option<Uuid>, package: Package) -> Result<usize> {
        Ok(self.import_package_at(actor, space, parent, None, package)?.1)
    }

    /// Like `import_package`, at `position` among the children of `parent` (at the end when
    /// `None`). Returns the ids of the created top-level elements and the number of objects.
    ///
    /// Validates the format and version of the package, reassigns every object and block
    /// id (rewriting relations and string references in a single pass), imports the images
    /// before the objects that use them, and rebuilds the tree from the saved children —
    /// roots first, then the remaining parentless objects in creation order. Fails with
    /// `Invalid` on a wrong format, a newer version, an invalid object, a tree too deep or an
    /// empty package (an image that cannot be imported is only logged); requires
    /// the `ObjectCreate` permission on `parent`.
    pub(crate) fn import_package_at(
        &self,
        actor: &Actor,
        space: Uuid,
        parent: Option<Uuid>,
        position: Option<usize>,
        package: Package,
    ) -> Result<(Vec<Uuid>, usize)> {
        if package.formato != PACKAGE_FORMAT {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-non-pacchetto-scrivistorie")));
        }
        if package.versione > PACKAGE_VERSION {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-pacchetto-versione-serve-versione-piu", v0 = package.versione)));
        }
        self.authorize_on(actor, space, parent, Permission::ObjectCreate)?;
        // Gli oggetti come sono, per sapere quali id cambiare.
        let mut objects = Vec::with_capacity(package.oggetti.len());
        for raw in package.oggetti {
            let (o, _) = Object::from_json_value(raw).map_err(|e| CoreError::Invalid(cs_i18n::tr!("core-oggetto-non-valido", e = e)))?;
            objects.push(o);
        }
        // Id nuovi per oggetti e blocchi, riscritti ovunque compaiano (relazioni, riferimenti).
        let mut map: HashMap<String, String> = HashMap::new();
        /// Collects every `id` string in a JSON value (nested blocks included).
        ///
        /// Walks the whole value recursively and collects any string-valued `id` field that
        /// parses as a UUID, so every block reference can be remapped too.
        fn block_ids(v: &serde_json::Value, out: &mut Vec<String>) {
            match v {
                serde_json::Value::Object(m) => {
                    if let Some(serde_json::Value::String(id)) = m.get("id") {
                        if id.parse::<Uuid>().is_ok() {
                            out.push(id.clone());
                        }
                    }
                    m.values().for_each(|x| block_ids(x, out));
                }
                serde_json::Value::Array(a) => a.iter().for_each(|x| block_ids(x, out)),
                _ => {}
            }
        }
        for o in &objects {
            map.insert(o.id.to_string(), cs_model::new_id().to_string());
            let mut ids = Vec::new();
            block_ids(&serde_json::to_value(&o.body).unwrap_or_default(), &mut ids);
            for id in ids {
                map.entry(id).or_insert_with(|| cs_model::new_id().to_string());
            }
        }
        let text = serde_json::to_string(&objects).map_err(|e| CoreError::Invalid(e.to_string()))?;
        let text = remap_ids(&text, &map);
        let objects: Vec<Object> = serde_json::from_str(&text).map_err(|e| CoreError::Invalid(e.to_string()))?;
        let roots: Vec<Uuid> = package
            .radici
            .iter()
            .filter_map(|r| map.get(&r.to_string()).and_then(|n| n.parse().ok()))
            .collect();

        // Le immagini prima degli oggetti che le usano (il nome è l'impronta del contenuto).
        for (name, b64) in &package.immagini {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(b64)
                .map_err(|_| CoreError::Invalid(cs_i18n::tr!("core-immagine-non-valida", name = name)))?;
            match self.put_media(actor, space, &bytes) {
                Ok(info) if cs_store::media_file_of_src(&info.src) != Some(name.as_str()) => {
                    tracing::warn!(%name, nuovo = %info.src, "immagine del pacchetto con un nome diverso dal contenuto");
                }
                Ok(_) => {}
                Err(e) => tracing::warn!(%name, "immagine del pacchetto non importata: {e}"),
            }
        }

        // L'albero: dai figli salvati in ogni oggetto; ciò che non ha genitore nel pacchetto
        // va in cima, dopo le radici dichiarate.
        let mut by_id: HashMap<Uuid, Object> = objects.into_iter().map(|o| (o.id, o)).collect();
        let mut has_parent = HashSet::new();
        for o in by_id.values() {
            for c in o.rel.get(REL_CHILDREN).into_iter().flatten() {
                has_parent.insert(c.id());
            }
        }
        let mut top: Vec<Uuid> = roots.into_iter().filter(|r| by_id.contains_key(r)).collect();
        let mut rest: Vec<Uuid> = by_id.keys().filter(|id| !has_parent.contains(id) && !top.contains(id)).copied().collect();
        rest.sort(); // gli id v7 seguono l'ordine di creazione
        top.extend(rest);
        /// Removes and builds the object with its children subtree (an import node).
        ///
        /// Pops `id` from `by_id`, detaches its saved children and recursively builds their
        /// nodes; returns `None` when the id is absent.
        /// Beyond [`cs_model::PROFONDITA_MASSIMA`] levels it stops with an error (F8): a very
        /// long chain of children in a package must not exhaust the stack.
        fn build(id: Uuid, by_id: &mut HashMap<Uuid, Object>, livello: usize) -> Result<Option<ImportNode>> {
            if livello > cs_model::PROFONDITA_MASSIMA {
                return Err(crate::albero_troppo_profondo());
            }
            let Some(mut object) = by_id.remove(&id) else { return Ok(None) };
            let children: Vec<Uuid> =
                object.rel.remove(REL_CHILDREN).unwrap_or_default().iter().map(RelTarget::id).collect();
            let mut figli = Vec::with_capacity(children.len());
            for c in children {
                figli.extend(build(c, by_id, livello + 1)?);
            }
            Ok(Some(ImportNode { object, children: figli }))
        }
        let mut nodes: Vec<ImportNode> = Vec::new();
        for id in top {
            nodes.extend(build(id, &mut by_id, 1)?);
        }
        // Oggetti rimasti: un ciclo di figli, che nessuna radice raggiunge (un file scritto a
        // mano o rovinato). Non si perdono: vanno in cima, e il ciclo si apre lì.
        while let Some(id) = by_id.keys().min().copied() {
            nodes.extend(build(id, &mut by_id, 1)?);
        }
        if nodes.is_empty() {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-pacchetto-vuoto")));
        }
        self.import_tree_at(actor, space, parent, position, nodes)
    }
}

/// Replaces the UUID-string ids in `text` according to `map`, in a single pass.
///
/// Scans the UTF-8 string once: at every position that starts a 36-character UUID-shaped
/// window it looks up the map and, on a hit, emits the replacement and skips those bytes;
/// otherwise the next character is copied. Only valid code points are consumed.
fn remap_ids(text: &str, map: &HashMap<String, String>) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        if i + 36 <= bytes.len() && text.is_char_boundary(i) && text.is_char_boundary(i + 36) {
            if let Some(new) = map.get(&text[i..i + 36]) {
                out.push_str(new);
                i += 36;
                continue;
            }
        }
        let ch = text[i..].chars().next().expect("confine di carattere");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}
