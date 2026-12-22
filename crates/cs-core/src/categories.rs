//! Categories and tags of the objects, for the whole workspace (all its spaces).
//!
//! - **Categories**: a tree, in the workspace's `categorie.json`. Three kinds:
//!   - **system**: come with Scrivistorie (`data/categorie-sistema.json`, copied into the file
//!     the first time it is written); everyone sees them, an administrator manages them;
//!   - **public**: created by an administrator; everyone sees them, an administrator manages
//!     them (locally: the user);
//!   - **personal**: with an author; the author sees them, and so do the people with access to
//!     their spaces (editors, commenters, readers); only the author manages them.
//!
//!   An object keeps the list of its categories (`Object::categorie`); the ones the viewer
//!   cannot see (other people's personal ones, deleted ones) are not shown but not lost.
//! - **Tags**: free and **personal**: each user has their own, in the workspace's
//!   `tag/<user>.json`, and others do not see them. They are put on objects one can read; the
//!   tags of encrypted spaces stay sealed in one envelope per space.
//!
//! Groupings and counts go through the cache, and keep only the objects the requester can
//! read.

use std::collections::{BTreeMap, HashMap, HashSet};

use cs_model::Uuid;
use serde::{Deserialize, Serialize};

use crate::{lock, Actor, Core, CoreError, Event, Result};

/// The kind of a category, which determines who sees and who manages it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CategoryKind {
    /// A system category, shipped with Scrivistorie; managed by an administrator.
    Sistema,
    /// A public category, created and managed by an administrator; seen by everyone.
    Pubblica,
    /// A personal category of one author, seen only by the author and the viewers of their
    /// spaces, and managed only by the author.
    Personale,
}

/// A category as it is stored in the workspace file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Category {
    /// The category's id.
    pub id: Uuid,
    /// The display name (whitespace-collapsed, non-empty, at most [`NOME_MAX`] characters).
    pub nome: String,
    /// The parent category, when nested; `None` is the first level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genitore: Option<Uuid>,
    /// The kind of the category; defaults to [`CategoryKind::Pubblica`] when the field is
    /// absent.
    #[serde(default = "pubblica")]
    pub tipo: CategoryKind,
    /// Who created it (present on personal categories).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub autore: Option<Uuid>,
    /// An optional description.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub descrizione: String,
}

/// The default kind for a category when none is given: [`CategoryKind::Pubblica`].
fn pubblica() -> CategoryKind {
    CategoryKind::Pubblica
}

/// The workspace's `categorie.json` file.
#[derive(Debug, Default, Serialize, Deserialize)]
struct CategoryFile {
    /// The file format version.
    #[serde(default = "uno")]
    format: u32,
    /// Whether the system categories have already been copied into the file (from there they
    /// are changed and deleted).
    #[serde(default)]
    sistema_caricate: bool,
    /// The categories in the file.
    #[serde(default)]
    categorie: Vec<Category>,
}

/// A user's personal tags: per object, in the order the user put them. The tags of the objects
/// of encrypted spaces live in `cifrati`: one envelope per space, sealed with the space's text
/// key (tag names say a lot about the content).
#[derive(Default, Serialize, Deserialize)]
pub(crate) struct TagFile {
    /// The file format version.
    #[serde(default = "uno")]
    format: u32,
    /// Tags by object id, in the order they were added.
    #[serde(default)]
    oggetti: BTreeMap<Uuid, Vec<String>>,
    /// Sealed tags of encrypted spaces: one [`cs_crypto::Envelope`] per space.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    cifrati: BTreeMap<Uuid, cs_crypto::Envelope>,
}

/// The AAD (additional authenticated data) of a user's personal-tags envelope in a space:
/// binds the sealed tags to the space and the user's tag file.
fn tags_aad(space: Uuid, user: Uuid) -> Vec<u8> {
    cs_crypto::aad(space, None, &format!("tag/{user}"))
}

/// The default `1` for the `format` fields of the category and tag files, when the field is
/// absent (older files).
fn uno() -> u32 {
    1
}

/// A category as shown to a viewer: the category itself, the count of its readable objects
/// and whether the viewer can change it.
#[derive(Debug, Clone, Serialize)]
pub struct CategoryView {
    /// The category details, flattened into the same JSON object.
    #[serde(flatten)]
    pub category: Category,
    /// Objects readable by the viewer, directly in this category (descendants excluded).
    pub oggetti: usize,
    /// Whether the viewer can manage the category.
    pub modificabile: bool,
}

/// A new category, as sent by the client.
#[derive(Debug, Clone, Deserialize)]
pub struct NewCategory {
    /// The category name.
    pub nome: String,
    /// The parent category, when nested.
    #[serde(default)]
    pub genitore: Option<Uuid>,
    /// `pubblica` or `personale` (the default is personal; system categories cannot be
    /// created).
    #[serde(default)]
    pub tipo: Option<CategoryKind>,
    /// An optional description.
    #[serde(default)]
    pub descrizione: String,
}

/// The changes to a category; absent fields stay unchanged.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct CategoryPatch {
    /// The new name.
    #[serde(default)]
    pub nome: Option<String>,
    /// The new description.
    #[serde(default)]
    pub descrizione: Option<String>,
    /// The new parent (`null`: to the first level); see [`doppia_opzione`].
    #[serde(default, with = "doppia_opzione")]
    pub genitore: Option<Option<Uuid>>,
    /// Move among the siblings: `su` or `giu`.
    #[serde(default)]
    pub sposta: Option<String>,
}

/// `genitore` absent means «unchanged», `null` means «to the first level».
mod doppia_opzione {
    use serde::{Deserialize, Deserializer};
    /// Deserializes a double-option field: an absent field becomes `None` (unchanged), a
    /// `null` value `Some(None)` (to the first level), any other value `Some(Some(v))`.
    pub fn deserialize<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
    where
        D: Deserializer<'de>,
        T: Deserialize<'de>,
    {
        Ok(Some(Option::deserialize(d)?))
    }
}

/// A tag with how many readable objects carry it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TagCount {
    /// The tag text.
    pub tag: String,
    /// How many readable objects carry the tag.
    pub oggetti: usize,
}

/// An object inside a grouping (a category or a tag), with its space.
#[derive(Debug, Clone, Serialize)]
pub struct GroupedObject {
    /// The object's id.
    pub id: Uuid,
    /// The id of the space the object lives in.
    pub space: Uuid,
    /// The space's name, for the grouping views.
    pub space_name: String,
    /// The object's type key (serialized as `type`).
    #[serde(rename = "type")]
    pub type_key: String,
    /// The object's title.
    pub title: String,
}

/// The maximum length of a category name, in characters.
const NOME_MAX: usize = 80;

/// The built-in system categories, read from the bundled `data/categorie-sistema.json`; every
/// one is stamped as [`CategoryKind::Sistema`]. Panics if the bundled file is malformed.
pub fn system_categories() -> Vec<Category> {
    let f: CategoryFile = serde_json::from_str(include_str!("../data/categorie-sistema.json")).expect("categorie di sistema");
    f.categorie.into_iter().map(|c| Category { tipo: CategoryKind::Sistema, ..c }).collect()
}

impl Core {
    /// The path of the workspace's `categorie.json` file (in the store root).
    fn categories_path(&self) -> std::path::PathBuf {
        self.store.root().join("categorie.json")
    }

    /// All the categories: those in the file and, the first time, the system ones merged in.
    /// Errors `Invalid` when the file exists but cannot be parsed.
    fn read_categories(&self) -> Result<Vec<Category>> {
        let f: CategoryFile = match std::fs::read(self.categories_path()) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| CoreError::Invalid(format!("categorie.json: {e}")))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => CategoryFile::default(),
            Err(e) => return Err(CoreError::Invalid(format!("categorie.json: {e}"))),
        };
        if f.sistema_caricate {
            return Ok(f.categorie);
        }
        let mut out = system_categories();
        out.extend(f.categorie);
        Ok(out)
    }

    /// Writes the categories as pretty JSON (marking the system ones as loaded) and emits
    /// [`Event::CategoriesChanged`].
    fn write_categories(&self, c: Vec<Category>) -> Result<()> {
        let f = CategoryFile { format: 1, sistema_caricate: true, categorie: c };
        let mut bytes = serde_json::to_vec_pretty(&f).map_err(|e| CoreError::Invalid(e.to_string()))?;
        bytes.push(b'\n');
        cs_store::atomic_write(&self.categories_path(), &bytes)?;
        self.emit(Event::CategoriesChanged);
        Ok(())
    }

    /// The authors of the personal categories `actor` sees: themself and the owners of the
    /// spaces they can list.
    fn known_authors(&self, actor: &Actor) -> Result<HashSet<Uuid>> {
        let mut out: HashSet<Uuid> = self.list_spaces(actor)?.into_iter().map(|s| s.owner).collect();
        out.insert(actor.user);
        Ok(out)
    }

    /// Whether `c` is visible to someone who knows the given authors of personal categories:
    /// system and public categories always, personal only when its author is known.
    fn visible(autori: &HashSet<Uuid>, c: &Category) -> bool {
        match c.tipo {
            CategoryKind::Sistema | CategoryKind::Pubblica => true,
            CategoryKind::Personale => c.autore.is_some_and(|a| autori.contains(&a)),
        }
    }

    /// Whether `actor` can manage `c`: administrators manage system and public categories, the
    /// author manages personal ones.
    fn manageable(actor: &Actor, c: &Category) -> bool {
        match c.tipo {
            CategoryKind::Sistema | CategoryKind::Pubblica => actor.admin,
            CategoryKind::Personale => c.autore == Some(actor.user),
        }
    }

    /// All the categories `actor` can see, in file order; a category whose parent is not
    /// visible is lifted to the first level.
    pub fn visible_categories(&self, actor: &Actor) -> Result<Vec<Category>> {
        let autori = self.known_authors(actor)?;
        let mut out: Vec<Category> = self.read_categories()?.into_iter().filter(|c| Self::visible(&autori, c)).collect();
        // Una categoria il cui genitore non si vede sale al primo livello.
        let ids: HashSet<Uuid> = out.iter().map(|c| c.id).collect();
        for c in &mut out {
            if c.genitore.is_some_and(|g| !ids.contains(&g)) {
                c.genitore = None;
            }
        }
        Ok(out)
    }

    /// The visible categories with a count of the readable objects in each and whether `actor`
    /// can change them. Counts come from the cache over the readable spaces.
    pub fn categories(&self, actor: &Actor) -> Result<Vec<CategoryView>> {
        let mut conti: HashMap<Uuid, usize> = HashMap::new();
        for (sp, readable) in self.readable_spaces(actor)? {
            for (c, o) in lock(&self.index).categories_in_space(sp)? {
                if readable.as_ref().is_none_or(|r| r.contains(&o)) {
                    *conti.entry(c).or_default() += 1;
                }
            }
        }
        Ok(self
            .visible_categories(actor)?
            .into_iter()
            .map(|c| CategoryView { oggetti: conti.get(&c.id).copied().unwrap_or(0), modificabile: Self::manageable(actor, &c), category: c })
            .collect())
    }

    /// The spaces `actor` can read (the trash excluded), each with the set of readable objects
    /// when only some of them are shared, or `None` when all are readable.
    fn readable_spaces(&self, actor: &Actor) -> Result<Vec<(Uuid, Option<HashSet<Uuid>>)>> {
        let mut out = Vec::new();
        for s in self.list_spaces(actor)? {
            if s.kind == cs_store::SpaceKind::Trash {
                continue;
            }
            out.push((s.id, self.readable_set(actor, s.id)?));
        }
        Ok(out)
    }

    /// Normalizes and validates a category name: whitespace collapsed, non-empty, at most
    /// [`NOME_MAX`] characters; errors `Invalid` otherwise.
    fn check_name(nome: &str) -> Result<String> {
        let n = nome.split_whitespace().collect::<Vec<_>>().join(" ");
        if n.is_empty() {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-nome-categoria-vuoto")));
        }
        if n.chars().count() > NOME_MAX {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-nome-categoria-troppo-lungo-massimo", NOME_MAX = NOME_MAX)));
        }
        Ok(n)
    }

    /// Checks that `genitore` is a valid parent for a category of the given kind: it must be
    /// visible; a public category cannot sit under a personal one, and a personal parent must
    /// belong to the person creating the category.
    fn check_parent(autori: &HashSet<Uuid>, all: &[Category], tipo: CategoryKind, autore: Option<Uuid>, genitore: Option<Uuid>) -> Result<()> {
        let Some(g) = genitore else { return Ok(()) };
        let p = all
            .iter()
            .find(|c| c.id == g && Self::visible(autori, c))
            .ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-categoria-madre-non-esiste")))?;
        match (tipo, p.tipo) {
            (CategoryKind::Pubblica | CategoryKind::Sistema, CategoryKind::Personale) => {
                Err(CoreError::Invalid(cs_i18n::tr!("core-categoria-pubblica-non-puo-stare")))
            }
            (CategoryKind::Personale, CategoryKind::Personale) if p.autore != autore => {
                Err(CoreError::Invalid(cs_i18n::tr!("core-categoria-personale-puo-stare-solo")))
            }
            _ => Ok(()),
        }
    }

    /// Checks that no other visible category under the same parent already has this name
    /// (case-insensitively), other than `tranne`.
    fn check_unique(autori: &HashSet<Uuid>, all: &[Category], nome: &str, genitore: Option<Uuid>, tranne: Option<Uuid>) -> Result<()> {
        let k = nome.to_lowercase();
        if all
            .iter()
            .any(|c| Some(c.id) != tranne && c.genitore == genitore && Self::visible(autori, c) && c.nome.to_lowercase() == k)
        {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-c-gia-categoria-qui", nome = nome)));
        }
        Ok(())
    }

    /// Creates a new category (personal by default) after checking the caller's permissions
    /// and the validation rules, appending it to the file and notifying; returns it.
    ///
    /// Errors `Invalid` for a system kind, `Forbidden` for a public category without admin
    /// rights, and the usual name/parent/duplicate errors.
    pub fn create_category(&self, actor: &Actor, n: NewCategory) -> Result<Category> {
        let tipo = n.tipo.unwrap_or(CategoryKind::Personale);
        match tipo {
            CategoryKind::Sistema => return Err(CoreError::Invalid(cs_i18n::tr!("core-categorie-sistema-vengono-scrivistorie"))),
            CategoryKind::Pubblica if !actor.admin => return Err(CoreError::Forbidden),
            _ => {}
        }
        let nome = Self::check_name(&n.nome)?;
        let autori = self.known_authors(actor)?;
        let _w = lock(&self.writer);
        let mut file = self.read_categories()?;
        let autore = (tipo == CategoryKind::Personale).then_some(actor.user);
        Self::check_parent(&autori, &file, tipo, autore, n.genitore)?;
        Self::check_unique(&autori, &file, &nome, n.genitore, None)?;
        let c = Category { id: cs_model::new_id(), nome, genitore: n.genitore, tipo, autore, descrizione: n.descrizione.trim().to_string() };
        file.push(c.clone());
        self.write_categories(file)?;
        Ok(c)
    }

    /// Updates a category's name, description, parent or sibling order, checking permissions
    /// and rules (no cycles, parent kind, unique names); returns the updated category.
    pub fn update_category(&self, actor: &Actor, id: Uuid, p: CategoryPatch) -> Result<Category> {
        let autori = self.known_authors(actor)?;
        let _w = lock(&self.writer);
        let mut file = self.read_categories()?;
        let all = file.clone();
        let Some(i) = file.iter().position(|c| c.id == id && Self::visible(&autori, c)) else {
            return Err(CoreError::NotFound(cs_i18n::tr!("core-categoria", id = id)));
        };
        if !Self::manageable(actor, &file[i]) {
            return Err(CoreError::Forbidden);
        }
        let mut c = file[i].clone();
        if let Some(n) = &p.nome {
            c.nome = Self::check_name(n)?;
        }
        if let Some(d) = &p.descrizione {
            c.descrizione = d.trim().to_string();
        }
        if let Some(g) = p.genitore {
            // Niente cicli: il genitore nuovo non è la categoria né una sua discendente.
            // Con i visitati: un ciclo già nel file (scritto a mano) non fa girare per sempre (F8).
            let mut cur = g;
            let mut visitati = HashSet::new();
            while let Some(x) = cur {
                if x == id {
                    return Err(CoreError::Invalid(cs_i18n::tr!("core-categoria-non-puo-stare-dentro")));
                }
                if !visitati.insert(x) {
                    break;
                }
                cur = all.iter().find(|c| c.id == x).and_then(|c| c.genitore);
            }
            Self::check_parent(&autori, &all, c.tipo, c.autore, g)?;
            if c.genitore != g {
                c.genitore = g;
                // In fondo alle sorelle nuove.
                file.remove(i);
                file.push(c.clone());
            }
        }
        Self::check_unique(&autori, &all, &c.nome, c.genitore, Some(id))?;
        let i = file.iter().position(|x| x.id == id).expect("c'è");
        file[i] = c.clone();
        if let Some(dir) = p.sposta.as_deref() {
            let sorelle: Vec<usize> = file.iter().enumerate().filter(|(_, x)| x.genitore == c.genitore).map(|(j, _)| j).collect();
            let k = sorelle.iter().position(|j| *j == i).expect("c'è");
            let altra = match dir {
                "su" if k > 0 => Some(sorelle[k - 1]),
                "giu" if k + 1 < sorelle.len() => Some(sorelle[k + 1]),
                "su" | "giu" => None,
                _ => return Err(CoreError::Invalid(cs_i18n::tr!("core-sposta-giu"))),
            };
            if let Some(j) = altra {
                file.swap(i, j);
            }
        }
        self.write_categories(file)?;
        Ok(c)
    }

    /// Deletes a category and its descendants. The objects' files are not touched: the ids of
    /// the deleted categories stay there, but are no longer shown. Returns how many categories were removed (only if all of them, descendants
    /// included, are manageable).
    pub fn delete_category(&self, actor: &Actor, id: Uuid) -> Result<usize> {
        let autori = self.known_authors(actor)?;
        let _w = lock(&self.writer);
        let file = self.read_categories()?;
        let Some(c) = file.iter().find(|c| c.id == id && Self::visible(&autori, c)) else {
            return Err(CoreError::NotFound(cs_i18n::tr!("core-categoria", id = id)));
        };
        if !Self::manageable(actor, c) {
            return Err(CoreError::Forbidden);
        }
        let mut via: HashSet<Uuid> = HashSet::from([id]);
        loop {
            let prima = via.len();
            for x in &file {
                if x.genitore.is_some_and(|g| via.contains(&g)) {
                    via.insert(x.id);
                }
            }
            if via.len() == prima {
                break;
            }
        }
        if let Some(x) = file.iter().find(|x| via.contains(&x.id) && !Self::manageable(actor, x)) {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-dentro-c-non-puoi-eliminare", v0 = x.nome)));
        }
        let n = via.len();
        self.write_categories(file.into_iter().filter(|x| !via.contains(&x.id)).collect())?;
        Ok(n)
    }

    /// Checks that `actor` can put an object in the given category (the category must be
    /// visible to them); errors `Invalid` otherwise. Used when saving an object's categories.
    pub(crate) fn check_category_visible(&self, actor: &Actor, id: Uuid) -> Result<()> {
        if self.visible_categories(actor)?.iter().any(|c| c.id == id) {
            Ok(())
        } else {
            Err(CoreError::Invalid(cs_i18n::tr!("core-categoria-non-esiste")))
        }
    }

    /// The readable objects in a category (and, with `sotto`, in its descendants) across all
    /// spaces, as [`GroupedObject`]s. Errors `NotFound` when the category is not visible.
    pub fn category_objects(&self, actor: &Actor, id: Uuid, sotto: bool) -> Result<Vec<GroupedObject>> {
        let cats = self.visible_categories(actor)?;
        if !cats.iter().any(|c| c.id == id) {
            return Err(CoreError::NotFound(cs_i18n::tr!("core-categoria", id = id)));
        }
        let mut ids: HashSet<Uuid> = HashSet::from([id]);
        if sotto {
            loop {
                let prima = ids.len();
                for c in &cats {
                    if c.genitore.is_some_and(|g| ids.contains(&g)) {
                        ids.insert(c.id);
                    }
                }
                if ids.len() == prima {
                    break;
                }
            }
        }
        self.grouped(actor, |sp| {
            Ok(lock(&self.index).categories_in_space(sp)?.into_iter().filter(|(c, _)| ids.contains(c)).map(|(_, o)| o).collect())
        })
    }

    // --- tag personali ---------------------------------------------------------

    /// The path of a user's personal-tags file (`tag/<user>.json` in the store root).
    fn tags_path(&self, user: Uuid) -> std::path::PathBuf {
        self.store.root().join("tag").join(format!("{user}.json"))
    }

    /// Reads a user's tags file, also merging the tags of encrypted spaces that are currently
    /// **open** (the envelopes of locked spaces stay sealed in `cifrati`). Errors `Invalid`
    /// when the file cannot be parsed.
    fn read_tags(&self, user: Uuid) -> Result<TagFile> {
        let mut f: TagFile = match std::fs::read(self.tags_path(user)) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| CoreError::Invalid(format!("tag: {e}")))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => TagFile::default(),
            Err(e) => return Err(CoreError::Invalid(format!("tag: {e}"))),
        };
        let spaces: Vec<Uuid> = f.cifrati.keys().copied().collect();
        for space in spaces {
            let opened = self.store.with_space_keys(space, |k| {
                f.cifrati[&space].open_json::<BTreeMap<Uuid, Vec<String>>>(&k.testo, &tags_aad(space, user))
            });
            match opened {
                Ok(Ok(map)) => {
                    f.cifrati.remove(&space);
                    f.oggetti.extend(map);
                }
                Ok(Err(e)) => tracing::warn!(%space, "tag cifrati che non si aprono: {e}"),
                Err(_) => {} // spazio bloccato
            }
        }
        Ok(f)
    }

    /// Writes a user's tags file: tags of objects in open encrypted spaces are sealed into one
    /// envelope per space, those of locked spaces stay as they were, and stale envelopes of
    /// cleared spaces are removed.
    fn write_tags(&self, user: Uuid, mut f: TagFile) -> Result<()> {
        let mut sealed: BTreeMap<Uuid, BTreeMap<Uuid, Vec<String>>> = BTreeMap::new();
        {
            let index = lock(&self.index);
            let ids: Vec<Uuid> = f.oggetti.keys().copied().collect();
            for o in ids {
                if let Some(sp) = index.space_of(o)? {
                    // Nel cestino conta lo spazio d'origine (l'oggetto resta cifrato con le sue chiavi).
                    let sp = self.store.origin_of(sp, o).unwrap_or(sp);
                    if self.store.is_encrypted(sp) {
                        let tags = f.oggetti.remove(&o).expect("chiave appena letta");
                        sealed.entry(sp).or_default().insert(o, tags);
                    }
                }
            }
        }
        // Gli spazi cifrati aperti senza più tag: la loro busta vecchia si toglie.
        f.cifrati.retain(|sp, _| !self.store.is_unlocked(*sp));
        for (sp, map) in sealed {
            let env = self
                .store
                .with_space_keys(sp, |k| cs_crypto::Envelope::seal_json(&k.testo, &tags_aad(sp, user), &map))?;
            f.cifrati.insert(sp, env);
        }
        f.format = 1;
        let mut bytes = serde_json::to_vec_pretty(&f).map_err(|e| CoreError::Invalid(e.to_string()))?;
        bytes.push(b'\n');
        let path = self.tags_path(user);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| CoreError::Invalid(format!("tag: {e}")))?;
        }
        cs_store::atomic_write(&path, &bytes)?;
        Ok(())
    }

    /// All users' tags files, opened (see [`Core::read_tags`]); to be called before
    /// encrypting or decrypting a space, so they can be rewritten afterwards with
    /// [`Core::write_all_tags`].
    pub(crate) fn read_all_tags(&self) -> Result<Vec<(Uuid, TagFile)>> {
        let dir = self.store.root().join("tag");
        let Ok(entries) = std::fs::read_dir(&dir) else { return Ok(Vec::new()) };
        let mut out = Vec::new();
        for e in entries.flatten() {
            let name = e.file_name();
            let Some(user) = name.to_str().and_then(|n| n.strip_suffix(".json")).and_then(|n| n.parse::<Uuid>().ok()) else {
                continue;
            };
            out.push((user, self.read_tags(user)?));
        }
        Ok(out)
    }

    /// Rewrites all the given tags files ([`Core::read_all_tags`]), sealing the tags of
    /// encrypted spaces and keeping the rest in the clear.
    pub(crate) fn write_all_tags(&self, files: Vec<(Uuid, TagFile)>) -> Result<()> {
        for (user, f) in files {
            self.write_tags(user, f)?;
        }
        Ok(())
    }

    /// The objects tagged by `actor` that they can still read, as `(object, space, tags)`; the
    /// tags of objects no longer readable are left out.
    fn readable_tagged(&self, actor: &Actor) -> Result<Vec<(Uuid, Uuid, Vec<String>)>> {
        let f = self.read_tags(actor.user)?;
        if f.oggetti.is_empty() {
            return Ok(Vec::new());
        }
        let spazi: HashMap<Uuid, Option<HashSet<Uuid>>> = self.readable_spaces(actor)?.into_iter().collect();
        let index = lock(&self.index);
        let mut out = Vec::new();
        for (o, tags) in f.oggetti {
            let Some(sp) = index.space_of(o)? else { continue };
            match spazi.get(&sp) {
                Some(r) if r.as_ref().is_none_or(|r| r.contains(&o)) => out.push((o, sp, tags)),
                _ => {}
            }
        }
        Ok(out)
    }

    /// The tags `actor` has on an object they can read, in the order they were added (an empty
    /// list when the object has none). Requires the object to be readable.
    pub fn object_tags(&self, actor: &Actor, space: Uuid, id: Uuid) -> Result<Vec<String>> {
        self.get_object(actor, space, id)?;
        Ok(self.read_tags(actor.user)?.oggetti.remove(&id).unwrap_or_default())
    }

    /// Adds and removes `actor`'s tags on a readable object (new tags are normalized and put
    /// at the end); returns the object's tags afterwards. Requires the object to be readable.
    pub fn change_tags(&self, actor: &Actor, space: Uuid, id: Uuid, add: &[String], remove: &[String]) -> Result<Vec<String>> {
        self.get_object(actor, space, id)?;
        let _w = lock(&self.writer);
        let mut f = self.read_tags(actor.user)?;
        let mut tags = f.oggetti.remove(&id).unwrap_or_default();
        let via: HashSet<String> = remove.iter().filter_map(|t| cs_model::normalize_tag(t)).map(|t| cs_model::tag_key(&t)).collect();
        tags.retain(|t| !via.contains(&cs_model::tag_key(t)));
        for t in add.iter().filter_map(|t| cs_model::normalize_tag(t)) {
            if !tags.iter().any(|x| cs_model::tag_key(x) == cs_model::tag_key(&t)) {
                tags.push(t);
            }
        }
        if !tags.is_empty() {
            f.oggetti.insert(id, tags.clone());
        }
        self.write_tags(actor.user, f)?;
        Ok(tags)
    }

    /// `actor`'s tags with how many readable documents carry each, most used first (ties by
    /// tag name).
    pub fn tags(&self, actor: &Actor) -> Result<Vec<TagCount>> {
        let mut per: BTreeMap<String, (String, usize)> = BTreeMap::new();
        for (_, _, tags) in self.readable_tagged(actor)? {
            for t in tags {
                per.entry(cs_model::tag_key(&t)).or_insert_with(|| (t.clone(), 0)).1 += 1;
            }
        }
        let mut out: Vec<TagCount> = per.into_values().map(|(tag, oggetti)| TagCount { tag, oggetti }).collect();
        out.sort_by(|a, b| b.oggetti.cmp(&a.oggetti).then_with(|| a.tag.to_lowercase().cmp(&b.tag.to_lowercase())));
        Ok(out)
    }

    /// The readable objects bearing one of `actor`'s tags, across all spaces, as
    /// [`GroupedObject`]s; a blank tag errors `Invalid`.
    pub fn tag_objects(&self, actor: &Actor, tag: &str) -> Result<Vec<GroupedObject>> {
        let k = cs_model::normalize_tag(tag).map(|t| cs_model::tag_key(&t)).ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-tag-vuoto")))?;
        let con: Vec<(Uuid, Uuid)> = self
            .readable_tagged(actor)?
            .into_iter()
            .filter(|(_, _, tags)| tags.iter().any(|t| cs_model::tag_key(t) == k))
            .map(|(o, sp, _)| (o, sp))
            .collect();
        self.grouped(actor, |sp| Ok(con.iter().filter(|(_, s)| *s == sp).map(|(o, _)| *o).collect()))
    }

    /// The objects in a space with a tag of `actor` containing `query` (for search), as
    /// `(object, matched tag)`.
    pub fn tag_matches(&self, actor: &Actor, space: Uuid, query: &str) -> Result<Vec<(Uuid, String)>> {
        let q = query.trim().trim_start_matches('#').to_lowercase();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        Ok(self
            .readable_tagged(actor)?
            .into_iter()
            .filter(|(_, sp, _)| *sp == space)
            .filter_map(|(o, _, tags)| tags.into_iter().find(|t| t.to_lowercase().contains(&q)).map(|t| (o, t)))
            .collect())
    }

    /// Collects the objects returned per space by `ids_in` in the shape of [`GroupedObject`],
    /// keeping only those `actor` can read (no duplicates) and sorting by space name then
    /// title.
    fn grouped(&self, actor: &Actor, ids_in: impl Fn(Uuid) -> Result<Vec<Uuid>>) -> Result<Vec<GroupedObject>> {
        let nomi: HashMap<Uuid, String> = self.list_spaces(actor)?.into_iter().map(|s| (s.id, s.name)).collect();
        let mut out = Vec::new();
        let mut visti = HashSet::new();
        for (sp, readable) in self.readable_spaces(actor)? {
            for o in ids_in(sp)? {
                if !visti.insert(o) || readable.as_ref().is_some_and(|r| !r.contains(&o)) {
                    continue;
                }
                if let Some(info) = lock(&self.index).object(o)? {
                    out.push(GroupedObject {
                        id: o,
                        space: sp,
                        space_name: nomi.get(&sp).cloned().unwrap_or_default(),
                        type_key: info.type_key,
                        title: info.title,
                    });
                }
            }
        }
        out.sort_by(|a, b| a.space_name.cmp(&b.space_name).then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase())));
        Ok(out)
    }
}
