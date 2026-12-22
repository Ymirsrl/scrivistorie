//! The application service of Scrivistorie, the novel-writing app.
//!
//! `cs-core` is the single point every modification goes through: it checks permissions
//! ([`Authorizer`]), applies the operations ([`Op`]) to objects, writes the files via
//! `cs-store`, keeps the search and tree cache of `cs-index` in step with them, and
//! publishes the resulting [`Event`]s to subscribers. It knows nothing about HTTP:
//! `cs-web` drives it, and so could any other transport; its pages call the
//! same functions as the JSON APIs, so permissions live in one place only.
//!
//! The crate re-exports the public types of its helper crates where useful: the model and
//! block types from `cs-model`, the schema from `cs-schema`, the storage types from
//! `cs-store` and the index types from `cs-index`. Inside, the code covers the object
//! tree and the spaces (this file), operations (`ops`), comments (`comment`), events (`event`),
//! relations (`relations`), schema editing (`schema_edit`), media (`media`), history
//! (`history`), synchronization (`sincro`), calendars (`calendario`), categories,
//! the language of the texts (`lingua`), the spaces copied to and from a git archive
//! (`archivio`), and everything else (trash, packages, copy,
//! suggestions…).
//!
//! The API is synchronous: async callers run it from `spawn_blocking`. All writes go
//! through a single writer lock, so files and cache change one modification at a time and
//! events arrive in order. The main type is [`Core`]; errors are the [`CoreError`] enum,
//! already shaped to become HTTP codes and to carry the extra data the variants need
//! (conflicts, link cardinality, locked spaces…).

mod dividi;
mod access;
pub mod ambiente;
pub mod lingua;
pub mod archivio;
mod cifratura;
mod categories;
mod history;
mod suggestion;
mod auth;
mod comment;
mod event;
mod media;
mod ops;
mod pacchetto;
mod copia;
pub mod unione;
mod sincro;
mod relations;
mod schema_edit;
mod standard;
mod time;
mod trash;
pub mod calendario;
mod viste;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use cs_index::{Index, IndexError, ObjectSync};
use cs_model::{Block, BlockHash, Object, RelTarget, Uuid, CURRENT_FORMAT, REL_CHILDREN};
use cs_store::{FileChange, Store, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::broadcast;

/// The fields of a comment that [`Core::apply_ops`] does not change: who wrote it (also via
/// the AI), which document and thread it belongs to, the proposal and how it was decided.
/// Only creation, `set_comment_status` and the acceptance of suggestions write them.
const PROTECTED_COMMENT_FIELDS: &[&str] = &[
    cs_model::COMMENT_AUTHOR,
    cs_model::COMMENT_OBJECT,
    cs_model::COMMENT_PARENT,
    cs_model::COMMENT_STATUS,
    cs_model::COMMENT_PROPOSAL,
    cs_model::COMMENT_DECIDED_BY,
    cs_model::COMMENT_DECIDED_AT,
    cs_model::COMMENT_VIA_AI,
    cs_model::COMMENT_AI_DIALOG,
    cs_model::COMMENT_SETS_STATUS,
];

pub use auth::{Actor, AllowAll, Authorizer, Permission, Roles};
pub use suggestion::{BulkOutcome, NewProposal, Proposal, ProposalKind};
pub use history::{diff_bodies, threshold, BlockDiff, DiffSegment, HistoryUsage, RevisionInfo, TextDiff};
pub use cs_store::{BlockAuthor, RevisionKind};
pub use comment::{CommentView, NewComment, ViaAi};
pub use event::Event;
pub use dividi::{SplitOutcome, SplitPreview};
pub use cifratura::SealState;
pub use categories::{system_categories, Category, CategoryKind, CategoryPatch, CategoryView, GroupedObject, NewCategory, TagCount};
pub use relations::{BookmarkRef, Graph, GraphEdge, GraphNode, LinkConflict, RelItem, RelSection, RelationsView, Removal, Side};
pub use standard::StandardInfo;
pub use viste::{TableCell, TableColumn, TableRow, TypeTable};
pub use calendario::{
    Calendar, CalendarInfo, Calendars, Family, FamilyInfo, ParallelDate, SpaceCalendars, StoryDate, Timeline, TimelineItem, TimelineMark, TimelineProblem, BLOCK_DATES_FIELD,
    CALENDAR_TYPE, OBJECT_DATE_FIELD,
};
pub use schema_edit::{FieldChange, NewField, NewRelation, RelationChange, TypeChange, USER_KINDS};
pub use media::{media_refs, MEDIA_MAX_BYTES, MEDIA_UNUSED_DAYS};
pub use ops::{Conflict, Op};
pub use copia::{Copied, CopyPlace};
pub use pacchetto::{Package, PACKAGE_EXT, PACKAGE_EXT_OLD, PACKAGE_FORMAT, PACKAGE_VERSION};
pub use time::{format_unix, now_rfc3339};
pub use lingua::{language_name, normalize_language, own_language, Language, LANGUAGES, OBJECT_LANG_FIELD};
pub use trash::{TRASH_DAYS, TRASH_NAME};

pub use cs_index::{Backlinks, IncomingRelation, Usage, Mention, ObjectInfo, OutgoingRelation, SearchHit, TreeNode};
pub use cs_schema::{check_standard, Schema};
pub use cs_store::{dimensions as media_dimensions, Grant, Member, MediaInfo, MediaKind, Role, SpaceKind, SpaceMeta, TrashEntry, Watcher};

/// The service's errors, already shaped to become HTTP codes (see `cs-web`).
#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    /// The actor does not hold the required permission on the space or object.
    #[error("{}", cs_i18n::tr!("err-forbidden"))]
    Forbidden,
    /// The requested object, space or file does not exist, or is not visible to the actor.
    #[error("{}", cs_i18n::tr!("err-not-found", what = .0))]
    NotFound(String),
    /// An operation batch was not applied: `n` blocks conflict with their base version.
    #[error("{}", cs_i18n::tr!("err-conflict", n = .0.len()))]
    Conflict(Vec<Conflict>),
    /// Invalid input (empty name, unknown type, bad value…), with the reason.
    #[error("{}", cs_i18n::tr!("err-invalid", message = .0))]
    Invalid(String),
    /// A value changed after the request started (a proposed field): the change needs
    /// confirmation.
    #[error("{0}")]
    Changed(String),
    /// A link would remove links from other objects' files, so a confirmation is needed
    /// (see [`Core::link`]).
    #[error("{}", .0.message)]
    Cardinality(Box<LinkConflict>),
    /// A standard package was rejected; the reasons, one per entry.
    #[error("{}", cs_i18n::tr!("err-contract", reasons = .0.join("; ")))]
    Contract(Vec<String>),
    /// The space is encrypted and locked: it must be opened with the keyring.
    #[error("{}", cs_i18n::tr!("err-locked"))]
    Locked(Uuid),
    /// The space was shared without the permission to export, copy and duplicate.
    #[error("{}", cs_i18n::tr!("err-not-exportable"))]
    NotExportable(Uuid),
    /// A storage error passed through from `cs-store`.
    #[error(transparent)]
    Store(StoreError),
    /// A cache/index error passed through from `cs-index`; store errors are unwrapped.
    #[error(transparent)]
    Index(IndexError),
}

/// Converts an index error into a core error, unwrapping the store errors it wraps (so a
/// missing file becomes [`CoreError::NotFound`] rather than a generic index failure).
impl From<IndexError> for CoreError {
    /// Converts an index error into a core error.
    fn from(e: IndexError) -> Self {
        match e {
            IndexError::Store(s) => s.into(),
            other => CoreError::Index(other),
        }
    }
}

/// Converts a store error into a core error, mapping the cases the service wants to expose
/// as-is: not-found becomes [`CoreError::NotFound`], locked spaces [`CoreError::Locked`],
/// and model errors (duplicate block ids, invalid heading levels)
/// [`CoreError::Invalid`] with a localized message.
impl From<StoreError> for CoreError {
    /// Converts a store error into a core error.
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::NotFound { space, id } => {
                CoreError::NotFound(cs_i18n::tr!("core-oggetto-nello-spazio", id = id, space = space))
            }
            StoreError::Model { source: cs_model::ModelError::DuplicateBlockId(id), .. } => {
                CoreError::Invalid(cs_i18n::tr!("core-id-blocco-duplicato", id = id))
            }
            StoreError::Model { source: cs_model::ModelError::InvalidHeadingLevel { level, .. }, .. } => {
                CoreError::Invalid(cs_i18n::tr!("core-livello-titolo-non-valido", level = level))
            }
            StoreError::Locked { space } => CoreError::Locked(space),
            other => CoreError::Store(other),
        }
    }
}

/// Converts an operation-apply error into a core error: a conflict keeps the current
/// versions of the conflicting blocks ([`CoreError::Conflict`]), any invalid operation
/// becomes [`CoreError::Invalid`].
impl From<ops::ApplyError> for CoreError {
    /// Converts an operation-apply error into a core error.
    fn from(e: ops::ApplyError) -> Self {
        match e {
            ops::ApplyError::Conflict(c) => CoreError::Conflict(c),
            ops::ApplyError::Invalid(m) => CoreError::Invalid(m),
        }
    }
}

/// The result type of the whole service: [`CoreError`] on failure.
pub type Result<T> = std::result::Result<T, CoreError>;

/// An object with the current versions of its top-level blocks: what [`Core::get_object`]
/// and the write operations return.
#[derive(Debug, Clone, Serialize)]
pub struct ObjectView {
    /// The space the object belongs to.
    pub space: Uuid,
    /// The normalized object, as read or written.
    pub object: Object,
    /// The hash of each top-level block, to use as the `base` version in operations.
    pub hashes: BTreeMap<Uuid, BlockHash>,
}

impl ObjectView {
    /// Builds a view with the hashes of the object's top-level blocks (used internally by
    /// the read and write paths).
    fn new(space: Uuid, object: Object) -> Self {
        let hashes = object.block_hashes().into_iter().collect();
        ObjectView { space, object, hashes }
    }
}

/// Where a reference points: the object (and block) a reference id resolves to, plus its
/// current title so the reference can render inline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Resolved {
    /// The referenced object.
    pub object: Uuid,
    /// The block, if the reference pointed to one.
    pub block: Option<Uuid>,
    /// The object's current title: used as the text of references that follow the title.
    pub title: String,
}

/// An object to import with its children, already in order (each node holds the object and
/// its subtree). The object's id is chosen by whoever imports (so references between
/// imported objects are already correct) and must be new: [`Core::import_tree`] rejects
/// ids that already exist.
#[derive(Debug, Clone)]
pub struct ImportNode {
    /// The object to write, with the id and type chosen by the caller.
    pub object: Object,
    /// Its children, in the order in which they are appended to the parent.
    pub children: Vec<ImportNode>,
}

impl ImportNode {
    /// Total number of objects in this node, including all its descendants (1 plus the sum
    /// of its children's counts); used to pre-size buffers and report the batch size.
    fn count(&self) -> usize {
        1 + self.children.iter().map(ImportNode::count).sum::<usize>()
    }
}

/// L'errore di un albero (un pacchetto, un'importazione) più profondo di
/// [`cs_model::PROFONDITA_MASSIMA`] livelli.
pub(crate) fn albero_troppo_profondo() -> CoreError {
    CoreError::Invalid(cs_i18n::tr!("core-albero-troppo-profondo", max = cs_model::PROFONDITA_MASSIMA))
}

/// A request to create an object, as sent by the JSON APIs and the web forms.
#[derive(Debug, Clone, Deserialize)]
pub struct NewObject {
    /// The type key (`personaggio`, `romanzo`…), from the schema or free-form.
    #[serde(rename = "type")]
    pub type_key: String,
    /// The parent in the tree; `None` for a top-level object.
    #[serde(default)]
    pub parent: Option<Uuid>,
    /// The position among the parent's children; appended at the end when absent.
    #[serde(default)]
    pub position: Option<usize>,
    /// The initial field values, saved as they arrive: only the language field is put in its
    /// canonical form.
    #[serde(default)]
    pub fields: BTreeMap<String, Value>,
    /// The initial body; when absent and `has_body` is true, the body is empty.
    #[serde(default)]
    pub body: Option<Vec<Block>>,
    /// Whether the object has a body: distinguishes an empty body from none.
    #[serde(default = "yes")]
    pub has_body: bool,
}

/// Default value for [`NewObject::has_body`] (`true`), used by serde's `default`.
fn yes() -> bool {
    true
}

/// An object that arrived from synchronization: the previous texts of its blocks (a map
/// from block id to text, for the history to record what changed) and who signed the
/// arrived version (the signer, when known and verified by the app).
type SyncedWrite = (std::collections::BTreeMap<Uuid, String>, Option<Uuid>);

/// The service: the entry point of the whole application logic, an `Arc`-shared handle over
/// the store, the index cache, the authorizer and the state needed by synchronization and
/// the server mode.
pub struct Core {
    /// The object store on disk (`cs-store`): reads and writes of spaces and objects.
    store: Store,
    /// The search/tree cache (`cs-index`), kept in step with the files.
    index: Mutex<Index>,
    /// The single writer lock: every modification holds it, so files and cache change one
    /// at a time.
    writer: Mutex<()>,
    /// The authorizer deciding the permissions on each space (single-user or server mode).
    auth: Box<dyn Authorizer>,
    /// The broadcast channel of the events the rest of the app subscribes to.
    events: broadcast::Sender<Event>,
    /// The effective schema (core, standard package and user files) of each user, read at
    /// first request. A space uses the schema of its owner.
    schemas: RwLock<HashMap<Uuid, Arc<Schema>>>,
    /// The schemas with translated names, one cached copy per schema and language
    /// (`Core::localized`).
    #[allow(clippy::type_complexity)]
    localized_schemas: Mutex<Vec<((Arc<Schema>, &'static str, u64), Arc<Schema>)>>,
    /// The owner and members of each space, for permissions without re-reading
    /// `space.json` at every check. It also stays after the space is deleted: the last
    /// events must still reach whoever was using it.
    access: RwLock<HashMap<Uuid, access::SpaceAccess>>,
    /// The last revision of each touched object, to decide at every save whether a new one is
    /// needed without re-reading the archive.
    history_last: Mutex<HashMap<Uuid, history::LastRevision>>,
    /// The name of this computer (when linked to a server): it goes in new revisions.
    device: RwLock<Option<String>>,
    /// Objects just arrived from synchronization: their change is not an «external
    /// modification» (the history comes from the other computer). The value is the
    /// previous text of every block, and who signed the arrived version (verified by
    /// the app), when known.
    synced_writes: Mutex<HashMap<Uuid, SyncedWrite>>,
    /// In the app: the role (reader, commenter) in spaces shared by other people.
    remote_caps: RwLock<HashMap<Uuid, Role>>,
    /// In the app, for received documents (phase 10.8b): the role on each document, which
    /// can change from one document to another of the same space.
    remote_object_caps: RwLock<HashMap<Uuid, HashMap<Uuid, Role>>>,
    /// In the app: the spaces received from someone who does not allow export, copy and
    /// duplication.
    no_export: RwLock<HashSet<Uuid>>,
}

/// Locks a mutex, recovering from a poisoned lock (a panic while it was held): the data may
/// be in a broken state, but the service keeps working instead of failing forever.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Core {
    /// Opens the data folder (or creates it): opens the store, aligns the cache
    /// (`cache.db`) with the files, merges the local trashes in single-user mode, creates
    /// the trash when needed and purges expired trash and unused media.
    ///
    /// Returns a `Core` inside an `Arc`. Errors come from the store or the index opening.
    pub fn open(data_dir: impl Into<PathBuf>, auth: Box<dyn Authorizer>) -> Result<Arc<Core>> {
        let data_dir = data_dir.into();
        // Una sostituzione di spazio (archivio git) interrotta si ripara prima che deposito,
        // cache e osservatore vedano gli spazi.
        archivio::recover_swaps(&data_dir.join("spaces"));
        let store = Store::open(&data_dir)?;
        // In locale un cestino solo: quelli in più (una cartella usata prima con gli account)
        // si uniscono prima di allineare la cache.
        if !auth.uses_roles() {
            trash::merge_trashes(&store)?;
        }
        let (mut index, fresh) = Index::open(data_dir.join("cache.db"))?;
        let report = index.sync_all(&store)?;
        tracing::info!(
            fresh,
            indicizzati = report.indexed.len(),
            rimossi = report.removed.len(),
            invariati = report.unchanged,
            errori = report.errors.len(),
            "cache allineata ai file"
        );
        for (id, err) in &report.errors {
            tracing::warn!(%id, %err, "file non leggibile");
        }
        let core = Self::with_parts(store, index, auth);
        // In locale il cestino c'è da subito; in modalità server ognuno ha il suo, creato
        // quando serve.
        if !core.auth.uses_roles() {
            core.ensure_trash(Uuid::nil())?;
        }
        let purged = core.purge_expired_trash()?;
        if purged > 0 {
            tracing::info!(eliminati = purged, "cestino: oggetti scaduti eliminati");
        }
        let unused = core.purge_unused_media()?;
        if unused > 0 {
            tracing::info!(eliminate = unused, "immagini non più usate eliminate");
        }
        Ok(core)
    }

    /// Builds a `Core` from already-open parts (used by `open`, and by tests that set up
    /// their own store and index): opens an empty event channel and initializes every
    /// cache empty.
    pub fn with_parts(store: Store, index: Index, auth: Box<dyn Authorizer>) -> Arc<Core> {
        let (events, _) = broadcast::channel(1024);
        Arc::new(Core {
            store,
            index: Mutex::new(index),
            writer: Mutex::new(()),
            auth,
            events,
            schemas: RwLock::new(HashMap::new()),
            localized_schemas: Mutex::new(Vec::new()),
            access: RwLock::new(HashMap::new()),
            history_last: Mutex::new(HashMap::new()),
            device: RwLock::new(None),
            synced_writes: Mutex::new(HashMap::new()),
            remote_caps: RwLock::new(HashMap::new()),
            remote_object_caps: RwLock::new(HashMap::new()),
            no_export: RwLock::new(HashSet::new()),
        })
    }

    /// The effective schema for a user (core, standard package and their files), with the
    /// standard type and field names translated into the interface language.
    pub fn schema_of(&self, user: Uuid) -> Arc<Schema> {
        let raw = self.schema_raw_of(user);
        self.localized(raw)
    }

    /// The schema as it is in the files (Italian names), cached per user and read at first
    /// request; used for comparisons and writing, where the raw names matter.
    pub fn schema_raw_of(&self, user: Uuid) -> Arc<Schema> {
        if let Some(s) = self.schemas.read().unwrap_or_else(|e| e.into_inner()).get(&user) {
            return Arc::clone(s);
        }
        let schema = Arc::new(cs_schema::load_dir(self.store.root(), user));
        self.schemas.write().unwrap_or_else(|e| e.into_inner()).insert(user, Arc::clone(&schema));
        schema
    }

    /// The schema with the standard type and field names in the interface language
    /// (`Schema::localized`): one cached copy per schema and language, kept until the
    /// schema changes (old schemas leave the cache when nothing holds them).
    fn localized(&self, raw: Arc<Schema>) -> Arc<Schema> {
        let lang = cs_i18n::current();
        if lang == cs_i18n::DEFAULT_LANG {
            return raw;
        }
        // Un pacchetto di lingua installato, aggiornato o tolto cambia la generazione del
        // registro: le copie tradotte prima non valgono più.
        let generazione = cs_i18n::generazione();
        let mut cache = lock(&self.localized_schemas);
        if let Some((_, s)) = cache.iter().find(|(k, _)| Arc::ptr_eq(&k.0, &raw) && k.1 == lang && k.2 == generazione) {
            return Arc::clone(s);
        }
        // Gli schemi vecchi (ricaricati) e le traduzioni di registri passati escono dalla cache.
        cache.retain(|(k, _)| Arc::strong_count(&k.0) > 1 && k.2 == generazione);
        let s = Arc::new(raw.localized(lang));
        cache.push(((Arc::clone(&raw), lang, generazione), Arc::clone(&s)));
        s
    }

    /// The schema used to read and write a space's objects: the owner's schema (a space
    /// always follows its owner; without known access, the global default).
    pub fn schema_for(&self, space: Uuid) -> Arc<Schema> {
        let owner = self.access_of(space).map(|a| a.owner).unwrap_or_else(Uuid::nil);
        self.schema_of(owner)
    }

    /// Reloads the already-read schemas from the data folder (`schema/`); schemas not yet
    /// read are loaded on first request. Called when the schema files change on disk.
    pub fn reload_schema(&self) {
        let mut schemas = self.schemas.write().unwrap_or_else(|e| e.into_inner());
        for (user, schema) in schemas.iter_mut() {
            *schema = Arc::new(cs_schema::load_dir(self.store.root(), *user));
        }
    }

    /// Subscribes to the events published from now on. Returns a `tokio::sync::broadcast`
    /// receiver; events published before the subscription are not delivered.
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    /// Publishes an event to all current subscribers, ignoring the error when nobody is
    /// listening.
    fn emit(&self, event: Event) {
        let _ = self.events.send(event);
    }

    /// Checks that `actor` holds permission `p` on `space` (or globally, when `space` is
    /// `None`), returning `Ok(())` or `Err(CoreError::Forbidden)`.
    fn authorize(&self, actor: &Actor, space: Option<Uuid>, p: Permission) -> Result<()> {
        if self.allows(actor, space, p) {
            Ok(())
        } else {
            Err(CoreError::Forbidden)
        }
    }

    // --- modifiche esterne ------------------------------------------------

    /// Starts watching the files: changes made outside the app update the cache and
    /// generate events. The returned `Watcher` must be kept alive; it runs
    /// [`Core::handle_file_change`] for every change. Errors come from the store watch.
    pub fn start_watcher(self: &Arc<Self>) -> Result<Watcher> {
        let core = Arc::clone(self);
        Ok(self.store.watch(move |change| core.handle_file_change(change))?)
    }

    /// Watches the schema folder: a file changed by hand (or by another program) reloads
    /// the schemas, and an event fires only if something really changed. Bursts are
    /// coalesced: the reload runs once, a quarter of a second after the first change, so
    /// freshly-written files are included. Returns a `cs-store` error if the watch cannot start.
    pub fn start_schema_watcher(self: &Arc<Self>) -> Result<Watcher> {
        // Gli eventi arrivano a raffiche (file temporaneo, rinomina, cartelle nuove): si rilegge
        // una volta sola, poco dopo l'ultima, così anche i file appena scritti ci sono.
        let core = Arc::downgrade(self);
        let pending = Arc::new(std::sync::atomic::AtomicBool::new(false));
        Ok(cs_store::watch_dir(&self.schema_dir(), move || {
            if pending.swap(true, std::sync::atomic::Ordering::SeqCst) {
                return;
            }
            let (core, pending) = (core.clone(), Arc::clone(&pending));
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(250));
                pending.store(false, std::sync::atomic::Ordering::SeqCst);
                if let Some(core) = core.upgrade() {
                    core.schema_files_changed();
                }
            });
        })?)
    }

    /// Reloads the schemas after a change to their files, comparing each reloaded schema
    /// to what was cached and emitting [`Event::SchemaChanged`] only when something really
    /// changed. The app's own writes are already reloaded by the writer and produce no
    /// second event here.
    pub fn schema_files_changed(&self) {
        let _w = lock(&self.writer);
        let loaded: Vec<(Uuid, Arc<Schema>)> =
            self.schemas.read().unwrap_or_else(|e| e.into_inner()).iter().map(|(u, s)| (*u, Arc::clone(s))).collect();
        self.reload_schema();
        let changed = loaded.iter().any(|(user, before)| {
            serde_json::to_value(&**before).ok() != serde_json::to_value(&*self.schema_of(*user)).ok()
        });
        if changed {
            tracing::info!("schema cambiato fuori dall'app");
            self.emit(Event::SchemaChanged);
        }
    }

    /// Re-aligns the cache and history with a file that changed on disk: re-indexes the
    /// object, records the change in the history (as external, unless it came from
    /// synchronization) and emits the matching events. The app's own writes come out
    /// unchanged and generate no events. Errors are logged, not returned.
    pub fn handle_file_change(&self, FileChange { space, id }: FileChange) {
        let _w = lock(&self.writer);
        // Se è un commento, l'oggetto a cui era ancorato prima del cambiamento: anche lui va
        // avvisato (il commento può essere stato cancellato o spostato su un altro blocco).
        let before = self.comment_target(id);
        let result = lock(&self.index).sync_object(&self.store, space, id);
        // Il segno «arrivato dalla sincronizzazione» vale per questo cambiamento solo, qualunque
        // sia l'esito: se restasse (per esempio con un file invariato), la prossima modifica
        // fatta fuori dall'app passerebbe per una arrivata dalla sincronizzazione (F10).
        let synced = lock(&self.synced_writes).remove(&id);
        match result {
            Ok(ObjectSync::Indexed) => {
                if synced.is_some() {
                    tracing::debug!(%space, %id, "file arrivato dalla sincronizzazione");
                } else {
                    tracing::info!(%space, %id, "file modificato fuori dall'app");
                }
                // Nella cronologia, come modifica esterna (la cronologia non blocca mai). Ciò
                // che arriva dalla sincronizzazione ha già la sua cronologia, dall'altro
                // computer.
                if let Some((prev, signer)) = synced {
                    if let Err(e) = self.record_synced(space, id, &prev, signer) {
                        tracing::warn!(%id, "autori dei blocchi arrivati non aggiornati: {e}");
                    }
                } else if let Err(e) = self.record_external(space, id) {
                    tracing::warn!(%id, "cronologia della modifica esterna non scritta: {e}");
                }
                self.emit(Event::ObjectChanged { space, id, blocks: vec![], by: None });
                let after = self.comment_target(id);
                for object in before.into_iter().chain(after.filter(|a| Some(*a) != before)) {
                    self.emit(Event::CommentsChanged { space, object });
                }
                self.emit(Event::TreeChanged { space, parent: None });
            }
            Ok(ObjectSync::Removed) => {
                tracing::info!(%space, %id, "file eliminato fuori dall'app");
                self.emit(Event::ObjectDeleted { space, id, parent: None });
                if let Some(object) = before {
                    self.emit(Event::CommentsChanged { space, object });
                }
                self.emit(Event::TreeChanged { space, parent: None });
            }
            Ok(ObjectSync::Unchanged) => {}
            Ok(ObjectSync::Error(err)) => tracing::warn!(%space, %id, %err, "file non leggibile"),
            Err(err) => tracing::error!(%space, %id, %err, "errore della cache"),
        }
    }

    /// For a comment, the object whose comments change with it: the object holding its
    /// block, or — if the block is gone — the object the comment was written in. Returns
    /// `None` when the comment (or a target) cannot be found.
    pub(crate) fn comment_target(&self, id: Uuid) -> Option<Uuid> {
        let index = lock(&self.index);
        let info = index.comment_info(id).ok().flatten()?;
        info.block.and_then(|b| index.block_object(b).ok().flatten()).or(info.object)
    }

    // --- spazi ---------------------------------------------------------------

    /// Lists the spaces readable by `actor` (their metadata), with the trash space always
    /// last. Spaces without metadata are skipped; a store error is returned.
    pub fn list_spaces(&self, actor: &Actor) -> Result<Vec<SpaceMeta>> {
        let mut out = Vec::new();
        for id in self.store.list_spaces()? {
            if !self.can_read(actor, id) {
                continue;
            }
            if let Some(meta) = self.store.read_space_meta(id)? {
                out.push(meta);
            }
        }
        // Il cestino sempre in fondo.
        out.sort_by_key(|m| m.kind == SpaceKind::Trash);
        Ok(out)
    }

    /// Creates a new, non-trash space with the given name (trimmed; must not be empty or
    /// [`CoreError::Invalid`] is returned). Requires [`Permission::SpaceCreate`]; emits
    /// [`Event::SpaceCreated`] and returns the new space's metadata.
    pub fn create_space(&self, actor: &Actor, name: &str) -> Result<SpaceMeta> {
        self.authorize(actor, None, Permission::SpaceCreate)?;
        let name = name.trim();
        if name.is_empty() {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-nome-dello-spazio-vuoto")));
        }
        let meta = SpaceMeta {
            format: CURRENT_FORMAT,
            id: cs_model::new_id(),
            name: name.into(),
            owner: actor.user,
            root_order: Vec::new(),
            kind: SpaceKind::Normal,
            trash: Vec::new(),
            members: Vec::new(),
            grants: Vec::new(),
            ai: Default::default(),
            cifratura: None,
        };
        {
            let _w = lock(&self.writer);
            self.store.write_space_meta(&meta)?;
            self.remember_access(&meta);
        }
        self.emit(Event::SpaceCreated { space: meta.id });
        Ok(meta)
    }

    /// Renames a space (not the trash): requires [`Permission::SpaceManage`] and a
    /// non-empty trimmed name, writes the metadata and emits [`Event::SpaceRenamed`].
    /// Returns the updated metadata.
    pub fn rename_space(&self, actor: &Actor, space: Uuid, name: &str) -> Result<SpaceMeta> {
        self.authorize(actor, Some(space), Permission::SpaceManage)?;
        let name = name.trim();
        if name.is_empty() {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-nome-dello-spazio-vuoto")));
        }
        let meta = {
            let _w = lock(&self.writer);
            let mut meta = self.require_writable(space)?;
            meta.name = name.into();
            self.store.write_space_meta(&meta)?;
            meta
        };
        self.emit(Event::SpaceRenamed { space });
        Ok(meta)
    }

    /// The space's AI instructions, for whoever may use the AI
    /// ([`Permission::AiUse`]). Returns `NotFound` when the space does not exist.
    pub fn ai_instructions(&self, actor: &Actor, space: Uuid) -> Result<String> {
        self.authorize(actor, Some(space), Permission::AiUse)?;
        Ok(self.require_space(space)?.ai.istruzioni)
    }

    /// Changes the space's AI instructions (trimmed). Requires [`Permission::SpaceManage`]:
    /// only the owner, because the instructions apply to everyone and travel with the
    /// synchronization. Writes the metadata and emits [`Event::SpaceRenamed`].
    pub fn set_ai_instructions(&self, actor: &Actor, space: Uuid, text: &str) -> Result<()> {
        self.authorize(actor, Some(space), Permission::SpaceManage)?;
        {
            let _w = lock(&self.writer);
            let mut meta = self.require_writable(space)?;
            meta.ai.istruzioni = text.trim().to_string();
            self.store.write_space_meta(&meta)?;
        }
        self.emit(Event::SpaceRenamed { space });
        Ok(())
    }

    /// Returns the space's metadata, authorizing entry to the space first; `NotFound`
    /// when the space does not exist.
    pub fn space(&self, actor: &Actor, space: Uuid) -> Result<SpaceMeta> {
        self.authorize_enter(actor, space)?;
        self.require_space(space)
    }

    /// Reads the space metadata, returning [`CoreError::NotFound`] (localized) when the
    /// space does not exist. Does not check permissions.
    fn require_space(&self, space: Uuid) -> Result<SpaceMeta> {
        self.store.read_space_meta(space)?.ok_or_else(|| CoreError::NotFound(cs_i18n::tr!("core-spazio", space = space)))
    }

    // --- letture -------------------------------------------------------------

    /// The parent of an object in the tree (`None` at the top level), after checking the
    /// object can be read; an index error when the parent cannot be determined.
    pub fn parent_of(&self, actor: &Actor, space: Uuid, id: Uuid) -> Result<Option<Uuid>> {
        self.get_object(actor, space, id)?;
        Ok(lock(&self.index).parent_of(id)?)
    }

    /// The children of an object in the order saved in the parent; with `parent = None`,
    /// the top-level objects in the order saved in `space.json`. Requires reading
    /// permission on the parent, or entry to the space for the top level.
    ///
    /// A viewer of only some documents gets those documents as the top level (the highest
    /// ones, if one is below another) and everything under them.
    pub fn tree(&self, actor: &Actor, space: Uuid, parent: Option<Uuid>) -> Result<Vec<TreeNode>> {
        self.authorize_on(actor, space, parent, Permission::SpaceRead).or_else(|e| match parent {
            None => self.authorize_enter(actor, space),
            Some(_) => Err(e),
        })?;
        let meta = self.require_space(space)?;
        if parent.is_none() && self.role(actor, space).is_none() && self.auth.uses_roles() {
            let roots = self.shared_roots(actor, space);
            let index = lock(&self.index);
            let mut out = Vec::new();
            for id in roots {
                if let Some(node) = index.node(id)? {
                    out.push(node);
                }
            }
            return Ok(out);
        }
        let mut nodes = lock(&self.index).children(space, parent)?;
        if parent.is_none() {
            order_roots(&mut nodes, &meta.root_order);
        }
        Ok(nodes)
    }

    /// An object and, if `descendants`, all its descendants in reading order (each parent
    /// before its children, children in the saved order), each with its depth (0 for the
    /// starting object). Cyclic trees written by hand are cut by a visited set, and dynamic
    /// anchors are filled with current titles. Used when exporting a whole project.
    /// Requires reading permission on the starting object.
    pub fn collect(
        &self,
        actor: &Actor,
        space: Uuid,
        id: Uuid,
        descendants: bool,
    ) -> Result<Vec<(usize, Object)>> {
        self.authorize_on(actor, space, Some(id), Permission::SpaceRead)?;
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        // Pila di (profondità, id): i figli si inseriscono al contrario per uscire nell'ordine giusto.
        let mut stack = vec![(0usize, id)];
        while let Some((depth, id)) = stack.pop() {
            if !seen.insert(id) {
                continue; // un ciclo nei file modificati a mano non blocca l'esportazione
            }
            let mut object = self.store.read_object(space, id)?.object;
            object.normalize();
            self.fill_dynamic_anchors(space, &mut object)?;
            if descendants {
                let children = lock(&self.index).children(space, Some(id))?;
                stack.extend(children.iter().rev().map(|c| (depth + 1, c.info.id)));
            }
            out.push((depth, object));
        }
        Ok(out)
    }

    /// Puts the current title of the target into the references that follow the title
    /// (`display: dynamic`) and live in the same space; references to objects that no
    /// longer exist (or are in another space) keep their saved text. An index error on
    /// one reference stops the filling and is returned.
    fn fill_dynamic_anchors(&self, space: Uuid, object: &mut Object) -> Result<()> {
        let index = lock(&self.index);
        let mut err = None;
        object.refs_mut(&mut |r| {
            if r.display != cs_model::RefDisplay::Dynamic || err.is_some() {
                return;
            }
            let title = index.resolve(r.target).and_then(|found| match found {
                Some((obj, _)) if index.space_of(obj)? == Some(space) => {
                    Ok(index.object(obj)?.map(|o| o.title))
                }
                _ => Ok(None),
            });
            match title {
                Ok(Some(t)) if !t.is_empty() => r.anchor = t,
                Ok(_) => {}
                Err(e) => err = Some(e),
            }
        });
        match err {
            Some(e) => Err(e.into()),
            None => Ok(()),
        }
    }

    /// The opened data folder: the store's root, where the spaces and `cache.db` live.
    pub fn data_dir(&self) -> &std::path::Path {
        self.store.root()
    }

    /// Full canonical path of an object's file on disk, after checking reading permission.
    /// `NotFound` when the file does not exist.
    pub fn object_file(&self, actor: &Actor, space: Uuid, id: Uuid) -> Result<std::path::PathBuf> {
        self.authorize_on(actor, space, Some(id), Permission::SpaceRead)?;
        self.store
            .object_path(space, id)
            .canonicalize()
            .map_err(|_| CoreError::NotFound(cs_i18n::tr!("core-file-dell-oggetto", id = id)))
    }

    /// The ancestors of an object in the tree, from the first level down to its parent
    /// (empty for an object on the first level): to show it in the tree («Nell'albero»,
    /// 6 December 2026). Only those the actor may read (a received document may have
    /// ancestors that are not shared). Cycles in the files stop the climb.
    pub fn ancestors(&self, actor: &Actor, space: Uuid, id: Uuid) -> Result<Vec<Uuid>> {
        self.authorize_on(actor, space, Some(id), Permission::SpaceRead)?;
        let chain = {
            let index = lock(&self.index);
            let mut chain = Vec::new();
            let mut seen = std::collections::HashSet::from([id]);
            let mut current = index.parent_of(id).ok().flatten();
            while let Some(p) = current {
                if !seen.insert(p) {
                    break;
                }
                chain.push(p);
                current = index.parent_of(p).ok().flatten();
            }
            chain
        };
        let mut out: Vec<Uuid> = chain.into_iter().filter(|p| self.allows_on(actor, space, Some(*p), Permission::SpaceRead)).collect();
        out.reverse();
        Ok(out)
    }

    /// Full canonical path of a space's folder, after checking reading permission.
    /// `NotFound` when the folder does not exist.
    pub fn space_dir(&self, actor: &Actor, space: Uuid) -> Result<std::path::PathBuf> {
        self.authorize(actor, Some(space), Permission::SpaceRead)?;
        self.store
            .space_dir(space)
            .canonicalize()
            .map_err(|_| CoreError::NotFound(cs_i18n::tr!("core-cartella-dello-spazio", space = space)))
    }

    /// Reads an object (normalized, with the hashes of its top-level blocks for later
    /// operations) after checking reading permission; `NotFound` when it is missing.
    pub fn get_object(&self, actor: &Actor, space: Uuid, id: Uuid) -> Result<ObjectView> {
        self.authorize_on(actor, space, Some(id), Permission::SpaceRead)?;
        let mut object = self.store.read_object(space, id)?.object;
        object.normalize();
        Ok(ObjectView::new(space, object))
    }

    /// The backlinks to an object (mentions and relations), restricted to sources in the
    /// same space and readable by the actor (when the actor sees only some documents).
    /// Requires reading permission on the object.
    pub fn backlinks(&self, actor: &Actor, space: Uuid, id: Uuid) -> Result<Backlinks> {
        self.authorize_on(actor, space, Some(id), Permission::SpaceRead)?;
        let readable = self.readable_set(actor, space)?;
        let mut b = lock(&self.index).backlinks(id)?;
        // Solo ciò che sta nello stesso spazio (gli altri spazi possono avere altri permessi)
        // e che l'utente può leggere.
        let index = lock(&self.index);
        let visible = |src: Uuid| {
            index.space_of(src).ok().flatten() == Some(space) && readable.as_ref().is_none_or(|r| r.contains(&src))
        };
        b.mentions.retain(|m| visible(m.src_object));
        b.relations.retain(|r| visible(r.src));
        Ok(b)
    }

    /// The names of the relations already used in the space, as suggestions for a new
    /// relation. Requires entry to the space.
    pub fn relation_names(&self, actor: &Actor, space: Uuid) -> Result<Vec<String>> {
        self.authorize_enter(actor, space)?;
        Ok(lock(&self.index).relation_names(space)?)
    }

    /// The outgoing relations of an object, after checking reading permission on it.
    pub fn outgoing(&self, actor: &Actor, space: Uuid, id: Uuid) -> Result<Vec<OutgoingRelation>> {
        self.authorize_on(actor, space, Some(id), Permission::SpaceRead)?;
        Ok(lock(&self.index).outgoing(id)?)
    }

    /// All the objects of a space, by type and title. Comments do not appear — they are
    /// anchored to blocks and seen from the details panel. For a viewer of only some
    /// documents, only the readable ones are returned. Requires entry to the space.
    pub fn list_objects(&self, actor: &Actor, space: Uuid) -> Result<Vec<ObjectInfo>> {
        self.authorize_enter(actor, space)?;
        self.require_space(space)?;
        let readable = self.readable_set(actor, space)?;
        let objects = lock(&self.index).objects_in_space(space)?;
        Ok(objects
            .into_iter()
            .filter(|o| o.type_key != cs_model::COMMENT_TYPE)
            .filter(|o| readable.as_ref().is_none_or(|r| r.contains(&o.id)))
            .collect())
    }

    /// Resolves a reference id (object, block or absorbed block) to its object (and block)
    /// in the given space, with the current title. Requires entry to the space; if the
    /// object is not readable by the actor or is not in this space, returns `NotFound`.
    pub fn resolve(&self, actor: &Actor, space: Uuid, id: Uuid) -> Result<Resolved> {
        self.authorize_enter(actor, space)?;
        let found = {
            let index = lock(&self.index);
            match index.resolve(id)? {
                Some((object, block)) if index.space_of(object)? == Some(space) => {
                    let title = index.object(object)?.map(|o| o.title).unwrap_or_default();
                    Some(Resolved { object, block, title })
                }
                _ => None,
            }
        };
        // Un documento che l'utente non legge è, per lui, un riferimento che non porta da nessuna parte.
        match found {
            Some(r) if self.allows_on(actor, space, Some(r.object), Permission::SpaceRead) => Ok(r),
            _ => Err(CoreError::NotFound(cs_i18n::tr!("core-riferimento", id = id))),
        }
    }

    /// Searches the space: documents with a matching personal tag first (highlighted with
    /// the tag), then full-text hits, merged and limited to `limit` (clamped to 1..=500)
    /// and to what the actor can read. Requires entry to the space.
    pub fn search(&self, actor: &Actor, space: Uuid, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
        self.authorize_enter(actor, space)?;
        let limit = limit.clamp(1, 500);
        // Prima i documenti con un tag personale che corrisponde.
        let mut out: Vec<SearchHit> = Vec::new();
        for (o, tag) in self.tag_matches(actor, space, query)? {
            if let Some(info) = lock(&self.index).object(o)? {
                out.push(SearchHit { object: o, title: info.title, block: None, aliases: Vec::new(), type_key: info.type_key, snippet: format!("**#{tag}**"), occorrenze: 0, altri: Vec::new() });
            }
        }
        let hits = match self.readable_set(actor, space)? {
            None => lock(&self.index).search(space, query, limit)?,
            // Chi vede solo alcuni documenti: si cerca più largo e si tengono i suoi.
            Some(readable) => lock(&self.index).search(space, query, 1000)?.into_iter().filter(|h| readable.contains(&h.object)).collect(),
        };
        // Un documento una volta sola: se c'è già per un tag, prende i punti del testo.
        for h in hits {
            match out.iter_mut().find(|x| x.object == h.object) {
                Some(x) => {
                    x.block = h.block;
                    x.snippet = h.snippet;
                    x.occorrenze = h.occorrenze;
                    x.altri = h.altri;
                }
                None => out.push(h),
            }
        }
        out.truncate(limit);
        Ok(out)
    }

    // --- scritture -----------------------------------------------------------

    /// Writes an object and re-indexes it; must be called while holding the writer lock.
    /// Records the change in the history as best-effort: a failure there is logged and
    /// never fails a save.
    fn persist(&self, actor: &Actor, space: Uuid, object: &mut Object) -> Result<()> {
        // Com'era prima, per la cronologia (autori dei blocchi, revisioni).
        let before = if Self::tracks_history(object) {
            self.store.read_object(space, object.id).ok().map(|s| {
                let mut o = s.object;
                o.normalize();
                o
            })
        } else {
            None
        };
        object.updated = Some(now_rfc3339());
        object.updated_by = Some(actor.author).filter(|a| !a.is_nil());
        let outcome = self.store.write_object(space, object)?;
        lock(&self.index).index_object(space, object, outcome.file_hash, outcome.sealed)?;
        if Self::tracks_history(object) {
            // La cronologia non deve mai far fallire un salvataggio.
            if let Err(e) = self.record_history(actor, space, before.as_ref(), object) {
                tracing::warn!(oggetto = %object.id, "cronologia non aggiornata: {e}");
            }
        }
        Ok(())
    }

    /// Reads and normalizes the object with the given id. No permissions checked; for
    /// internal use by the write operations.
    fn load(&self, space: Uuid, id: Uuid) -> Result<Object> {
        let mut o = self.store.read_object(space, id)?.object;
        o.normalize();
        Ok(o)
    }

    /// Creates an object and, if it has a parent, appends it to the parent's children at
    /// `position` (or at the end). The object is written before the parent is updated, so
    /// an interrupted process leaves a top-level object, never a broken reference. Type
    /// key, language field and body are canonicalized; the other fields are saved as they
    /// arrive, without checking them against the schema. Emits `ObjectCreated` and `TreeChanged`.
    pub fn create_object(&self, actor: &Actor, space: Uuid, req: NewObject) -> Result<ObjectView> {
        // Dentro un documento basta poterlo modificare; al primo livello serve il ruolo nello spazio.
        self.authorize_on(actor, space, req.parent, Permission::ObjectCreate)?;
        if req.type_key.trim().is_empty() {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-tipo-dell-oggetto-vuoto")));
        }
        let _w = lock(&self.writer);
        self.require_writable(space)?;
        let mut parent = req.parent.map(|p| self.load(space, p)).transpose()?;

        let mut object = Object::new(req.type_key.trim());
        object.fields = req.fields;
        // La lingua, se il tipo non la dichiara a modo suo: in forma canonica (`docs/lingua.md`).
        if object.fields.contains_key(lingua::OBJECT_LANG_FIELD)
            && !self.schema_for(space).type_def(&object.type_key).is_some_and(|t| t.field(lingua::OBJECT_LANG_FIELD).is_some())
        {
            if let Some(v) = lingua::normalize_field(object.fields.remove(lingua::OBJECT_LANG_FIELD))? {
                object.fields.insert(lingua::OBJECT_LANG_FIELD.to_owned(), v);
            }
        }
        object.created_by = Self::creator(actor);
        object.body = match (req.body, req.has_body) {
            (Some(body), _) => Some(body),
            (None, true) => Some(Vec::new()),
            (None, false) => None,
        };
        // Il nuovo oggetto si scrive per primo: se il processo si fermasse prima di
        // aggiornare il genitore, resterebbe un oggetto di primo livello, non un riferimento rotto.
        self.persist(actor, space, &mut object)?;

        if let Some(p) = parent.as_mut() {
            let children = p.rel.entry(REL_CHILDREN.into()).or_default();
            let at = req.position.unwrap_or(children.len()).min(children.len());
            children.insert(at, RelTarget::Id(object.id));
            self.persist(actor, space, p)?;
        }
        self.emit(Event::ObjectCreated { space, id: object.id, parent: req.parent });
        self.emit(Event::TreeChanged { space, parent: req.parent });
        Ok(ObjectView::new(space, object))
    }

    /// Imports a tree of objects in bulk: inside `parent` (at the end of its children) or
    /// at the space's top level (at the end, in the given order). Each object is written
    /// once, children before parents, so if the process stops halfway only top-level
    /// objects remain — never broken references. All files hit the disk together before
    /// the parent is linked, and the whole import ends with a single tree event. Returns
    /// the number of objects written.
    pub fn import_tree(
        &self,
        actor: &Actor,
        space: Uuid,
        parent: Option<Uuid>,
        nodes: Vec<ImportNode>,
    ) -> Result<usize> {
        Ok(self.import_tree_at(actor, space, parent, None, nodes)?.1)
    }

    /// Like [`import_tree`](Self::import_tree), but the top-level nodes go in the
    /// `position` slot among `parent`'s children (or among the roots), at the end if
    /// `None`. Returns the ids of the top-level nodes and the total number of objects
    /// created. Existing ids and empty type keys are rejected before anything is written.
    pub fn import_tree_at(
        &self,
        actor: &Actor,
        space: Uuid,
        parent: Option<Uuid>,
        position: Option<usize>,
        nodes: Vec<ImportNode>,
    ) -> Result<(Vec<Uuid>, usize)> {
        self.authorize_on(actor, space, parent, Permission::ObjectCreate)?;
        let _w = lock(&self.writer);
        let mut meta = self.require_writable(space)?;
        let mut parent_obj = parent.map(|p| self.load(space, p)).transpose()?;
        {
            let index = lock(&self.index);
            /// Recursively checks the nodes to import: not too deep, with a type, and with an
            /// id the index does not know yet.
            fn check(n: &ImportNode, index: &cs_index::Index, livello: usize) -> Result<()> {
                // Prima di scendere: un albero più profondo del limite non si visita (F8).
                if livello > cs_model::PROFONDITA_MASSIMA {
                    return Err(albero_troppo_profondo());
                }
                if n.object.type_key.trim().is_empty() {
                    return Err(CoreError::Invalid(cs_i18n::tr!("core-tipo-dell-oggetto-vuoto")));
                }
                if index.space_of(n.object.id)?.is_some() {
                    return Err(CoreError::Invalid(cs_i18n::tr!("core-oggetto-esiste-gia", v0 = n.object.id)));
                }
                n.children.iter().try_for_each(|c| check(c, index, livello + 1))
            }
            nodes.iter().try_for_each(|n| check(n, &index, 1))?;
        }
        let count = nodes.iter().map(ImportNode::count).sum();
        let mut top = Vec::with_capacity(nodes.len());
        let mut written = Vec::with_capacity(count);
        for node in nodes {
            top.push(self.write_import(actor, space, node, &mut written)?);
        }
        // I file nuovi sul disco tutti insieme, prima di collegarli al genitore.
        self.store.sync_objects(space, &written)?;
        match parent_obj.as_mut() {
            Some(p) => {
                let children = p.rel.entry(REL_CHILDREN.into()).or_default();
                let at = position.unwrap_or(children.len()).min(children.len());
                children.splice(at..at, top.iter().map(|id| RelTarget::Id(*id)));
                self.persist(actor, space, p)?;
            }
            None => {
                // Le radici esistenti nel loro ordine attuale, con le nuove nel punto dato.
                let mut roots = lock(&self.index).children(space, None)?;
                order_roots(&mut roots, &meta.root_order);
                let mut order: Vec<Uuid> =
                    roots.iter().map(|n| n.info.id).filter(|id| !top.contains(id)).collect();
                let at = position.unwrap_or(order.len()).min(order.len());
                order.splice(at..at, top.iter().copied());
                meta.root_order = order;
                self.store.write_space_meta(&meta)?;
            }
        }
        self.emit(Event::TreeChanged { space, parent });
        Ok((top, count))
    }

    /// Recursively writes an imported node (children first, so their ids are known before
    /// the parent links them), deferred to disk, indexes it and returns its id. `written`
    /// collects every written id for the bulk disk sync.
    fn write_import(
        &self,
        actor: &Actor,
        space: Uuid,
        node: ImportNode,
        written: &mut Vec<Uuid>,
    ) -> Result<Uuid> {
        let mut object = node.object;
        object.created_by = Self::creator(actor);
        let mut children = Vec::with_capacity(node.children.len());
        for c in node.children {
            children.push(RelTarget::Id(self.write_import(actor, space, c, written)?));
        }
        if !children.is_empty() {
            object.rel.insert(REL_CHILDREN.into(), children);
        }
        object.normalize();
        object.updated = Some(now_rfc3339());
        object.updated_by = Some(actor.author).filter(|a| !a.is_nil());
        let outcome = self.store.write_object_deferred(space, &mut object)?;
        lock(&self.index).index_object(space, &object, outcome.file_hash, outcome.sealed)?;
        written.push(object.id);
        Ok(object.id)
    }

    /// Applies a batch of operations to an object after checking the caller may edit it
    /// (comments have special rules: without object-edit permission only the author's
    /// text changes, and the protected fields of [`PROTECTED_COMMENT_FIELDS`] can never
    /// be set here). On conflict nothing changes and it returns [`CoreError::Conflict`]
    /// with the current versions of the blocks. Category operations only target visible
    /// categories; an empty batch just re-reads the object.
    ///
    /// The permission is checked with the writer lock already held (F10, 14 dicembre 2026):
    /// a role taken away while the batch waited for the lock is seen, so the batch is
    /// refused instead of being written with the permission of before.
    pub fn apply_ops(&self, actor: &Actor, space: Uuid, id: Uuid, ops: Vec<Op>) -> Result<ObjectView> {
        let w = lock(&self.writer);
        let info = lock(&self.index).comment_info(id)?;
        let allowed = match info {
            // Un commento: lo modifica il suo autore, se può commentare il documento; gli altri
            // se possono modificare il documento.
            // Il tipo e i campi che dicono chi l'ha scritto, a cosa si riferisce e com'è stato
            // deciso non si cambiano così (lo stato passa da `set_comment_status`); l'autore
            // che può solo commentare cambia solo il testo.
            Some(c) => {
                let target = self.comment_target(id);
                let on = |p| self.allows_on(actor, space, target.or(Some(id)), p);
                let protected = ops.iter().any(|op| match op {
                    Op::SetType { .. } => true,
                    Op::SetField { field, .. } => PROTECTED_COMMENT_FIELDS.contains(&field.as_str()),
                    _ => false,
                });
                !protected
                    && ((c.author.is_some_and(|a| actor.is(a)) && on(Permission::Comment) && ops.iter().all(Op::touches_body))
                        || on(Permission::ObjectEdit))
            }
            // Il testo lo cambia l'autore; l'editor cambia campi e relazioni e propone il testo.
            None => {
                self.allows_on(actor, space, Some(id), Permission::ObjectEdit)
                    && (!ops.iter().any(Op::touches_body) || self.can_edit_text(actor, space, id))
            }
        };
        if !allowed {
            return Err(CoreError::Forbidden);
        }
        // Si mette un oggetto solo nelle categorie che si vedono.
        for op in &ops {
            if let Op::AddCategory { category } = op {
                self.check_category_visible(actor, *category)?;
            }
        }
        if ops.is_empty() {
            drop(w);
            return self.get_object(actor, space, id);
        }
        self.require_writable(space)?;
        self.apply_ops_locked(actor, space, id, ops, true)
    }

    /// The body of [`Core::apply_ops`], to be called with the write lock already held.
    /// Fields are validated and written in canonical form against the schema; with
    /// `check_relations` the declared relations are also checked (types, limits, same
    /// space), without it the caller has already done the checks (confirmed links,
    /// reordering). Emits the events for the blocks, the language, the relations and the
    /// tree that actually changed.
    pub(crate) fn apply_ops_locked(
        &self,
        actor: &Actor,
        space: Uuid,
        id: Uuid,
        ops: Vec<Op>,
        check_relations: bool,
    ) -> Result<ObjectView> {
        let mut object = self.load(space, id)?;
        // Un collegamento va verso un oggetto che esiste, nello stesso spazio.
        for op in &ops {
            if let Op::AddRelation { target, .. } = op {
                if lock(&self.index).space_of(*target)? != Some(space) {
                    return Err(CoreError::Invalid(cs_i18n::tr!("core-oggetto-non-questo-spazio", target = target)));
                }
            }
        }
        // I campi dichiarati dallo schema per il tipo si controllano e si scrivono nella forma
        // canonica; i campi liberi restano come arrivano.
        let ops = self.check_fields(space, &object.type_key, ops)?;
        let ops = if check_relations { self.check_relations(space, &object, ops)? } else { ops };
        let title_before = object.title();
        let lang_before = object.fields.get(lingua::OBJECT_LANG_FIELD).cloned();
        let type_before = object.type_key.clone();
        let rel_before = object.rel.clone();
        let body_before = object.body.clone();
        let changed = ops::apply(&mut object, ops)?;
        self.persist(actor, space, &mut object)?;
        if object.type_key != cs_model::COMMENT_TYPE {
            if let Err(e) = self.reanchor_merged(actor, space, id, body_before.as_deref(), object.body.as_deref()) {
                tracing::warn!(%id, "commenti dei paragrafi uniti non spostati: {e}");
            }
        }
        self.emit(Event::ObjectChanged { space, id, blocks: changed, by: Some(actor.user) });
        if object.fields.get(lingua::OBJECT_LANG_FIELD) != lang_before.as_ref() {
            self.emit(Event::LangChanged { space, id });
        }
        if object.rel != rel_before {
            let mut ids = vec![id];
            for t in rel_before.values().chain(object.rel.values()).flatten() {
                if !ids.contains(&t.id()) {
                    ids.push(t.id());
                }
            }
            self.emit(Event::RelationsChanged { space, ids });
        }
        // L'albero mostra titolo e tipo.
        if object.title() != title_before || object.type_key != type_before {
            let parent = lock(&self.index).parent_of(id)?;
            self.emit(Event::TreeChanged { space, parent });
        }
        Ok(ObjectView::new(space, object))
    }

    /// Validates the declared field values (`SetField`) against the type's schema and
    /// writes them in canonical form; free fields stay as they arrive. If the batch
    /// changes the type, the new type applies to the following operations. The
    /// language field of the element is normalized when the type does not declare it.
    fn check_fields(&self, space: Uuid, type_key: &str, ops: Vec<Op>) -> Result<Vec<Op>> {
        let schema = self.schema_for(space);
        let mut type_key = type_key.to_owned();
        let mut out = Vec::with_capacity(ops.len());
        for op in ops {
            match op {
                Op::SetType { type_key: t } => {
                    type_key = t.trim().to_owned();
                    out.push(Op::SetType { type_key: t });
                }
                Op::SetField { field, value } => {
                    let def = schema.type_def(&type_key).and_then(|t| t.field(&field));
                    let value = match (def, value) {
                        (Some(def), Some(v)) => cs_schema::normalize_value(&def.kind, &v)
                            .map_err(|e| CoreError::Invalid(format!("«{}»: {e}", def.label)))?,
                        // La lingua, se il tipo non la dichiara: un'etichetta di lingua.
                        (None, v) if field == lingua::OBJECT_LANG_FIELD => lingua::normalize_field(v)?,
                        (_, v) => v,
                    };
                    out.push(Op::SetField { field, value });
                }
                other => out.push(other),
            }
        }
        Ok(out)
    }

    /// Changes the title of an object (trimmed; empty is [`CoreError::Invalid`]): it sets
    /// the field that currently holds the title (`titolo`, `nome`…), or — if none does —
    /// the type's title field per the schema, applying a single `SetField` operation.
    pub fn rename(&self, actor: &Actor, space: Uuid, id: Uuid, title: &str) -> Result<ObjectView> {
        let title = title.trim();
        if title.is_empty() {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-titolo-vuoto")));
        }
        let object = self.get_object(actor, space, id)?.object;
        let schema = self.schema_for(space);
        let field = cs_model::TITLE_FIELDS
            .iter()
            .find(|k| object.fields.get(**k).and_then(|v| v.as_str()).is_some_and(|v| !v.trim().is_empty()))
            .copied()
            .unwrap_or(schema.title_field(&object.type_key));
        self.apply_ops(
            actor,
            space,
            id,
            vec![Op::SetField {
                field: field.to_owned(),
                value: Some(serde_json::Value::String(title.to_owned())),
            }],
        )
    }

    /// Deletes an object and removes it from its parent's children, after checking
    /// [`Permission::ObjectDelete`]. Its children become top-level objects (they are not
    /// deleted) and the parent is rewritten. References that pointed to the object remain
    /// and come out broken. Emits `ObjectDeleted` and the `TreeChanged` events.
    pub fn delete_object(&self, actor: &Actor, space: Uuid, id: Uuid) -> Result<()> {
        self.authorize_on(actor, space, Some(id), Permission::ObjectDelete)?;
        let _w = lock(&self.writer);
        self.require_writable(space)?;
        self.load(space, id)?; // esiste?
        let parent = lock(&self.index).parent_of(id)?;
        if let Some(pid) = parent {
            let mut p = self.load(space, pid)?;
            remove_child(&mut p, id);
            self.persist(actor, space, &mut p)?;
        }
        self.store.delete_object(space, id)?;
        lock(&self.index).remove_object(id)?;
        self.emit(Event::ObjectDeleted { space, id, parent });
        self.emit(Event::TreeChanged { space, parent });
        self.emit(Event::TreeChanged { space, parent: None });
        Ok(())
    }

    /// Moves an object under another parent (or to the top level), in the given position
    /// or at the end. Needs object-edit on the object and object-create where it lands;
    /// cycles are rejected (the new parent cannot be the object or one of its
    /// descendants). Moving to the top level rewrites the root order in `space.json`;
    /// emits `TreeChanged` for the old and the new parent. The permissions are checked under
    /// the writer lock (F10).
    pub fn move_object(
        &self,
        actor: &Actor,
        space: Uuid,
        id: Uuid,
        new_parent: Option<Uuid>,
        position: Option<usize>,
    ) -> Result<()> {
        // L'oggetto si modifica, e dove arriva si deve poter creare: lo si controlla con il
        // blocco di scrittura già preso, così un permesso tolto nel frattempo vale.
        let _w = lock(&self.writer);
        self.authorize_on(actor, space, Some(id), Permission::ObjectEdit)?;
        self.authorize_on(actor, space, new_parent, Permission::ObjectCreate)?;
        self.require_writable(space)?;
        self.load(space, id)?;
        // Niente cicli: il nuovo genitore non può essere l'oggetto né un suo discendente.
        let mut cursor = new_parent;
        while let Some(c) = cursor {
            if c == id {
                return Err(CoreError::Invalid(cs_i18n::tr!("core-oggetto-non-puo-stare-dentro")));
            }
            cursor = lock(&self.index).parent_of(c)?;
        }
        let old_parent = lock(&self.index).parent_of(id)?;

        if let Some(op) = old_parent.filter(|op| Some(*op) != new_parent) {
            let mut p = self.load(space, op)?;
            remove_child(&mut p, id);
            self.persist(actor, space, &mut p)?;
        }
        match new_parent {
            Some(np) => {
                let mut p = self.load(space, np)?;
                remove_child(&mut p, id);
                let children = p.rel.entry(REL_CHILDREN.into()).or_default();
                let at = position.unwrap_or(children.len()).min(children.len());
                children.insert(at, RelTarget::Id(id));
                self.persist(actor, space, &mut p)?;
                // Non è più di primo livello: lo si toglie dall'ordine delle radici.
                let mut meta = self.require_space(space)?;
                if meta.root_order.contains(&id) {
                    meta.root_order.retain(|r| *r != id);
                    self.store.write_space_meta(&meta)?;
                }
            }
            None => {
                // Primo livello: l'ordine diventa esplicito in space.json.
                let mut meta = self.require_space(space)?;
                let mut roots = lock(&self.index).children(space, None)?;
                order_roots(&mut roots, &meta.root_order);
                let mut order: Vec<Uuid> = roots.iter().map(|n| n.info.id).filter(|r| *r != id).collect();
                let at = position.unwrap_or(order.len()).min(order.len());
                order.insert(at, id);
                meta.root_order = order;
                self.store.write_space_meta(&meta)?;
            }
        }
        self.emit(Event::TreeChanged { space, parent: old_parent });
        if new_parent != old_parent {
            self.emit(Event::TreeChanged { space, parent: new_parent });
        }
        Ok(())
    }
}

/// Orders the top-level nodes according to `order` (the explicit order from `space.json`);
/// ones not listed keep their relative arrival (creation) order, at the end. The sort is
/// stable, so the unlisted nodes never get reordered among themselves.
fn order_roots(nodes: &mut [TreeNode], order: &[Uuid]) {
    if order.is_empty() {
        return;
    }
    let rank = |id: &Uuid| order.iter().position(|o| o == id).unwrap_or(usize::MAX);
    nodes.sort_by_key(|n| rank(&n.info.id)); // stabile: le non elencate restano in ordine di creazione
}

/// Removes `id` from the parent's `children` relation, dropping the relation entirely
/// when it becomes empty (a parent with no children left stores none).
fn remove_child(parent: &mut Object, id: Uuid) {
    if let Some(children) = parent.rel.get_mut(REL_CHILDREN) {
        children.retain(|t| t.id() != id);
        if children.is_empty() {
            parent.rel.remove(REL_CHILDREN);
        }
    }
}

#[cfg(test)]
mod tests;
