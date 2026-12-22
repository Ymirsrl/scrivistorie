//! Importing Markdown folders, in three steps:
//!
//! 1. analysis: the server reads the files, prepares the plan and keeps it for an hour;
//!    answers with the plan id, the tree preview and the report. The files arrive in one go
//!    (`POST /api/import` with `{files: [{path, text}]}`) or in batches, for large folders:
//!    `POST /api/import/uploads` gives an id, `POST /api/import/uploads/{id}` adds a batch,
//!    `POST /api/import/uploads/{id}/analyze` analyzes;
//! 2. images: the analysis lists the image files cited by the texts (`images`); the browser
//!    sends them one by one with `POST /api/import/{id}/images` (body = file, path in the
//!    `X-File-Path` header). They stay in a temporary folder until the confirmation;
//! 3. `POST /api/import/{id}` with the destination and the choices: creates the objects; the
//!    received images go into the `media/` folder of the space, the others stay missing.
//!
//! This way the files are uploaded only once, even if the user changes the choices after the
//! preview.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use cs_core::{Actor, ImportNode};
use cs_import::{Node, Plan, PreviewNode, Report, SourceFile};
use cs_model::Object;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::routes::blocking;
use crate::{ApiError, AppState};

/// How long an unconfirmed plan stays in memory.
const KEEP: Duration = Duration::from_secs(3600);
/// How many plans are kept at most.
const MAX_PLANS: usize = 4;

/// Analyzed plans waiting to be confirmed, and batched uploads in progress.
#[derive(Default)]
pub struct ImportSessions {
    /// The confirmed-pending plans: plan id → (last touch, plan).
    plans: Mutex<HashMap<Uuid, (Instant, Plan)>>,
    /// The in-progress batched uploads: id → (last touch, files).
    uploads: Mutex<HashMap<Uuid, (Instant, Vec<SourceFile>)>>,
    /// The images received for a plan: import path → temporary file.
    images: Mutex<HashMap<Uuid, HashMap<String, PathBuf>>>,
}

/// The temporary folder of a plan's images.
///
/// The path is under the system temp dir and keyed by the plan id, so each plan gets its own
/// stash.
fn stash_dir(id: Uuid) -> PathBuf {
    std::env::temp_dir().join(format!("scrivistorie-import-{id}"))
}

impl ImportSessions {
    /// Forgets all the ongoing imports (for example when changing folder).
    ///
    /// Clears the plans and the uploads and prunes the stashed images of the removed plans.
    pub fn clear(&self) {
        self.plans.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.uploads.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.prune_images();
    }

    /// Removes the images of plans that no longer exist.
    ///
    /// Keeps only the image stashes whose plan id is still alive, deleting the temporary
    /// folders of the others.
    fn prune_images(&self) {
        let alive: Vec<Uuid> = self.plans.lock().unwrap_or_else(|e| e.into_inner()).keys().copied().collect();
        let mut images = self.images.lock().unwrap_or_else(|e| e.into_inner());
        images.retain(|id, _| {
            let keep = alive.contains(id);
            if !keep {
                let _ = std::fs::remove_dir_all(stash_dir(*id));
            }
            keep
        });
    }

    /// Stores an image of plan `id`, if the plan cites it. `Ok(false)` if it doesn't.
    ///
    /// Refuses (`404`) plans that no longer exist; writes the bytes to the plan's stash
    /// (the folder is restricted to `0700` on unix) and records the
    /// import path. `Ok(false)` when the plan exists but does not cite this path.
    fn stash_image(&self, id: Uuid, path: &str, bytes: &[u8]) -> Result<bool, ApiError> {
        let wanted = {
            let plans = self.plans.lock().unwrap_or_else(|e| e.into_inner());
            let Some((_, plan)) = plans.get(&id) else {
                return Err(ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-anteprima-scaduta-scegli-nuovo-cartella")));
            };
            plan.images.contains(path)
        };
        if !wanted {
            return Ok(false);
        }
        let dir = stash_dir(id);
        std::fs::create_dir_all(&dir).map_err(internal)?;
        // In `/tmp`, la cartella delle immagini importate è solo di chi usa l'app (30 novembre
        // 2026, 4.1).
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        }
        let mut images = self.images.lock().unwrap_or_else(|e| e.into_inner());
        let files = images.entry(id).or_default();
        let file = dir.join(format!("{}", files.len()));
        cs_crypto::write_secret(&file, bytes).map_err(internal)?;
        files.insert(path.to_owned(), file);
        Ok(true)
    }

    /// The images received for a plan, keyed by import path.
    fn images_of(&self, id: Uuid) -> HashMap<String, PathBuf> {
        self.images.lock().unwrap_or_else(|e| e.into_inner()).get(&id).cloned().unwrap_or_default()
    }

    /// Starts a new batched upload and returns its id.
    ///
    /// Prunes the expired uploads first, then registers a fresh (now, empty) upload with a
    /// new v4 id.
    fn new_upload(&self) -> Uuid {
        let mut uploads = self.uploads.lock().unwrap_or_else(|e| e.into_inner());
        uploads.retain(|_, (t, _)| t.elapsed() < KEEP);
        let id = Uuid::new_v4();
        uploads.insert(id, (Instant::now(), Vec::new()));
        id
    }

    /// Adds a batch of files to an upload; returns how many files it has now, or `None`
    /// if it is not there anymore.
    fn append(&self, id: Uuid, files: Vec<SourceFile>) -> Option<usize> {
        let mut uploads = self.uploads.lock().unwrap_or_else(|e| e.into_inner());
        let (t, list) = uploads.get_mut(&id)?;
        *t = Instant::now();
        list.extend(files);
        Some(list.len())
    }

    /// Takes the files of a finished upload, removing it.
    ///
    /// Returns the collected files of the upload, or `None` when the id is unknown
    /// (expired uploads are dropped when a new one starts, see [`ImportSessions::new_upload`]).
    fn finish_upload(&self, id: Uuid) -> Option<Vec<SourceFile>> {
        let mut uploads = self.uploads.lock().unwrap_or_else(|e| e.into_inner());
        uploads.remove(&id).map(|(_, f)| f)
    }

    /// Keeps a plan until it is confirmed, evicting the oldest when at capacity.
    ///
    /// Prunes the expired plans and, while at `MAX_PLANS`, removes the least recently
    /// touched one; then stashes the plan under a new v4 id and prunes the orphaned image
    /// stashes.
    fn insert(&self, plan: Plan) -> Uuid {
        let mut plans = self.plans.lock().unwrap_or_else(|e| e.into_inner());
        plans.retain(|_, (t, _)| t.elapsed() < KEEP);
        while plans.len() >= MAX_PLANS {
            let oldest = plans.iter().min_by_key(|(_, (t, _))| *t).map(|(id, _)| *id);
            match oldest {
                Some(id) => plans.remove(&id),
                None => break,
            };
        }
        let id = Uuid::new_v4();
        plans.insert(id, (Instant::now(), plan));
        drop(plans);
        self.prune_images();
        id
    }

    /// Removes and returns the plan, if it is still kept.
    ///
    /// Removes the plan from the map; `None` when the id is unknown or no longer kept (the
    /// frontend then asks the user to re-upload).
    fn take(&self, id: Uuid) -> Option<Plan> {
        let mut plans = self.plans.lock().unwrap_or_else(|e| e.into_inner());
        plans.remove(&id).map(|(_, p)| p)
    }

    /// A copy of the plan, if it is still kept (the plan stays): for the preview of a split.
    fn peek(&self, id: Uuid) -> Option<Plan> {
        let plans = self.plans.lock().unwrap_or_else(|e| e.into_inner());
        plans.get(&id).map(|(_, p)| p.clone())
    }

    /// Restores a plan after a failed commit, so it can be retried.
    ///
    /// Puts the plan back with a fresh timestamp; used when [`commit`] fails so the user can
    /// correct the choices without re-uploading the files.
    fn put_back(&self, id: Uuid, plan: Plan) {
        let mut plans = self.plans.lock().unwrap_or_else(|e| e.into_inner());
        plans.insert(id, (Instant::now(), plan));
    }
}

/// The body of `POST /api/import`: one batch of source files.
#[derive(Deserialize)]
pub(crate) struct Upload {
    /// The files of the batch, as (relative path, text content).
    files: Vec<SourceFile>,
}

/// The answer of an analysis: the plan id, the preview and the report.
#[derive(Serialize)]
pub(crate) struct Analysis {
    /// The id of the plan, to commit it later.
    id: Uuid,
    /// The tree preview of the imported folder.
    root: PreviewNode,
    /// The report of the analysis (files, headers, conversions).
    report: Report,
    /// How many elements the plan has, files and folders (excluding the root folder).
    total: usize,
    /// The image files cited by the texts (paths like the ones of the uploaded files).
    images: Vec<String>,
}

/// Wraps an error as an internal server error.
fn internal(e: impl std::fmt::Display) -> ApiError {
    ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string())
}

/// `POST /api/import`: analyzes the files and returns the preview.
///
/// Delegates to [`analyze_files`] with the batch of the body.
pub(crate) async fn analyze(
    State(st): State<AppState>,
    Json(upload): Json<Upload>,
) -> Result<Json<Analysis>, ApiError> {
    analyze_files(st, upload.files).await
}

/// The answer of `POST /api/import/uploads`: the id of the new batched upload.
#[derive(Serialize)]
pub(crate) struct UploadStarted {
    /// The id to send the batches to.
    id: Uuid,
}

/// `POST /api/import/uploads`: starts a batched upload.
pub(crate) async fn start_upload(State(st): State<AppState>) -> Json<UploadStarted> {
    Json(UploadStarted { id: st.imports.new_upload() })
}

/// The answer of `POST /api/import/uploads/{id}`: how many files have been received so far.
#[derive(Serialize)]
pub(crate) struct UploadProgress {
    /// The total number of files received for the upload.
    received: usize,
}

/// `POST /api/import/uploads/{id}`: adds a batch of files.
///
/// Appends the batch to the upload and answers the cumulative file count; `404` when the
/// upload expired or never existed.
pub(crate) async fn add_files(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    Json(upload): Json<Upload>,
) -> Result<Json<UploadProgress>, ApiError> {
    let received = st.imports.append(id, upload.files).ok_or_else(|| {
        ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-caricamento-scaduto-scegli-nuovo-cartella"))
    })?;
    Ok(Json(UploadProgress { received }))
}

/// `POST /api/import/uploads/{id}/analyze`: analyzes the uploaded files.
///
/// Takes the finished upload (removing it) and analyzes it like a single-shot import;
/// `404` when the upload expired or never existed.
pub(crate) async fn analyze_upload(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Analysis>, ApiError> {
    let files = st.imports.finish_upload(id).ok_or_else(|| {
        ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-caricamento-scaduto-scegli-nuovo-cartella"))
    })?;
    analyze_files(st, files).await
}

/// Builds the import plan for `files` and returns the preview with the plan id.
///
/// Refuses an empty batch and folders nested too deeply; otherwise builds the plan on a
/// blocking thread (the analysis is CPU-heavy), returns the preview and the cited images,
/// and keeps the plan under a fresh id for the later commit.
async fn analyze_files(st: AppState, files: Vec<SourceFile>) -> Result<Json<Analysis>, ApiError> {
    if files.is_empty() {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-nessun-file-importare")));
    }
    if cs_import::too_deep(&files) {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-importazione-troppo-profonda", max = cs_model::PROFONDITA_MASSIMA)));
    }
    let plan = cs_i18n::spawn_blocking(move || cs_import::plan(files)).await.map_err(internal)?;
    let analysis = Analysis {
        id: Uuid::nil(),
        root: plan.root.preview(),
        report: plan.report.clone(),
        total: plan.root.count() - 1,
        images: plan.images.iter().cloned().collect(),
    };
    let id = st.imports.insert(plan);
    Ok(Json(Analysis { id, ..analysis }))
}

/// Where the imported objects go: a new space, or an existing one.
#[derive(Deserialize)]
#[serde(tag = "target", rename_all = "snake_case")]
pub(crate) enum Target {
    /// A new space: the folder content goes to its first level.
    NewSpace {
        /// The name of the new space.
        name: String,
    },
    /// An existing space, at the first level or inside `parent`; with `wrap` an object is
    /// created for the folder and the content goes inside it.
    Existing {
        /// The space.
        space: Uuid,
        /// The object that receives the content (absent: the first level).
        #[serde(default)]
        parent: Option<Uuid>,
        /// Whether to create an object for the folder itself.
        #[serde(default)]
        wrap: bool,
    },
}

/// The choices of the commit: destination, types and the field mapping.
#[derive(Deserialize)]
pub(crate) struct Commit {
    /// The destination (a new or an existing space).
    #[serde(flatten)]
    target: Target,
    /// The type of the imported folders.
    #[serde(default = "default_folder_type")]
    folder_type: String,
    /// The type of the imported files.
    #[serde(default = "default_file_type")]
    file_type: String,
    /// The keys of the nodes not to import (with all their content).
    #[serde(default)]
    exclude: Vec<String>,
    /// The YAML header fields not to import (for example dates generated by the program).
    #[serde(default)]
    drop_fields: Vec<String>,
    /// What each header key becomes, in the files (type `file_type`): `""` free field (as
    /// it is), `"-"` not imported, `"+"` a new field of the type with its kind guessed,
    /// otherwise the key of a field of the type, into which the value is converted.
    #[serde(default)]
    field_map: std::collections::BTreeMap<String, String>,
    /// Divide every file at this break (`"titolo:2"`, `"scena"`; 6 dicembre 2026): the pieces
    /// become its children.
    #[serde(default)]
    dividi: Option<String>,
    /// The type of the pieces; by default the first child type of `file_type` with a text.
    #[serde(default)]
    tipo_pezzi: Option<String>,
}

/// Default type for imported folders.
fn default_folder_type() -> String {
    "progetto".into()
}
/// Default type for imported files.
fn default_file_type() -> String {
    "appunto".into()
}

/// The outcome of a committed import, for the client.
#[derive(Serialize)]
pub(crate) struct Imported {
    /// The id of the space the objects went into.
    space: Uuid,
    /// How many objects were created.
    created: usize,
    /// How many images were placed into the space.
    images: usize,
    /// How many images are left missing (file not found, or not an accepted image).
    images_missing: usize,
    /// New fields created in the schema for the import.
    fields_created: usize,
    /// Values that could not be converted to the field kind: they stay as text.
    fields_unconverted: usize,
}

/// `POST /api/import/{id}/images`: an image file cited by the plan's texts.
///
/// The path travels percent-encoded in the `X-File-Path` header (missing → 400; backslashes
/// normalized to `/`). The image is stashed only when the plan cites it: the answer is
/// `{"kept": true|false}`.
pub(crate) async fn add_image(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Result<Json<Value>, ApiError> {
    let path = headers
        .get("x-file-path")
        .and_then(|v| v.to_str().ok())
        .map(cs_import::percent_decode)
        .ok_or_else(|| ApiError::bad_request(cs_i18n::tr!("web-manca-percorso-file-x-file")))?;
    let path = path.replace('\\', "/");
    let st2 = st.clone();
    let kept = cs_i18n::spawn_blocking(move || st2.imports.stash_image(id, &path, &body)).await.map_err(internal)??;
    Ok(Json(serde_json::json!({ "kept": kept })))
}

/// Puts the received images into the space and updates the blocks. Returns (placed, missing).
///
/// Walks every image of the tree: files already imported are read back from the stash, put
/// into the space media via `Core::put_media` (each file read and saved once) and the block
/// rewritten with the new `src` and size; web addresses and missing files are left in place
/// and counted as missing.
fn place_images(
    core: &cs_core::Core,
    actor: &Actor,
    space: Uuid,
    nodes: &mut [Node],
    files: &HashMap<String, PathBuf>,
) -> (usize, usize) {
    // Lo stesso file citato più volte si legge e si salva una volta sola.
    let mut done: HashMap<String, Option<cs_core::MediaInfo>> = HashMap::new();
    let (mut placed, mut missing) = (0, 0);
    /// Applies `f` to every image of every block in the tree, recursively (the children
    /// visited after each node's own body).
    fn walk(nodes: &mut [Node], f: &mut impl FnMut(&mut cs_model::Image)) {
        for n in nodes {
            for b in n.body.iter_mut().flatten() {
                cs_import::visit_images(b, f);
            }
            walk(&mut n.children, f);
        }
    }
    walk(nodes, &mut |img| {
        let Some(source) = img.source.clone() else {
            // Indirizzo web: resta com'è, mancante.
            missing += 1;
            return;
        };
        let info = done
            .entry(source.clone())
            .or_insert_with(|| {
                let bytes = std::fs::read(files.get(&source)?).ok()?;
                core.put_media(actor, space, &bytes).ok()
            })
            .clone();
        match info {
            Some(info) => {
                img.src = info.src;
                img.width = img.width.or(info.width);
                img.height = img.height.or(info.height);
                img.source = None;
                placed += 1;
            }
            None => missing += 1,
        }
    });
    (placed, missing)
}

/// Turns a snake_case key into a capitalized human label: "data_di_nascita" → "Data di nascita".
///
/// Replaces underscores and dashes with spaces and capitalizes the first letter; the empty
/// key stays as it is.
fn humanize(key: &str) -> String {
    let words = key.replace(['_', '-'], " ");
    let mut chars = words.trim().chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => key.to_owned(),
    }
}

/// Moves the values of the chosen keys into the fields of the files' type, converted to the
/// field kind (also from the Italian forms, and options by label). Those that don't convert
/// stay as text in the field, marked invalid later in the panel: counts them.
///
/// Walks all the file nodes (folders skipped), moves each mapped header key into the target
/// field, converting the value to the field kind — select options are matched by key or by
/// label, and a failed strict conversion falls back to `parse_input`. The number of values
/// left as unconverted text is returned.
fn map_fields(nodes: &mut [Node], targets: &HashMap<String, String>, def: &cs_schema::TypeDef) -> usize {
    use cs_schema::FieldKind;
    let mut unconverted = 0;
    let option_key = |kind: &FieldKind, v: &Value| -> Value {
        let find = |s: &str| {
            kind.options()
                .iter()
                .find(|o| o.key == s || o.label.to_lowercase() == s.trim().to_lowercase())
                .map_or_else(|| Value::String(s.to_owned()), |o| Value::String(o.key.clone()))
        };
        match v {
            Value::String(s) => find(s),
            Value::Array(a) => Value::Array(a.iter().map(|x| x.as_str().map_or_else(|| x.clone(), find)).collect()),
            other => other.clone(),
        }
    };
    /// Applies `f` to every node in the tree, pre-order.
    fn walk(nodes: &mut [Node], f: &mut impl FnMut(&mut Node)) {
        for n in nodes {
            f(n);
            walk(&mut n.children, f);
        }
    }
    walk(nodes, &mut |n| {
        if n.is_folder {
            return;
        }
        for (key, target) in targets {
            let Some(field) = def.field(target) else { continue };
            let Some(v) = n.fields.remove(key) else { continue };
            let v = if field.kind.options().is_empty() { v } else { option_key(&field.kind, &v) };
            let converted = match cs_schema::normalize_value(&field.kind, &v) {
                Ok(x) => Ok(x),
                Err(e) => match &v {
                    Value::String(s) => cs_schema::parse_input(&field.kind, std::slice::from_ref(s)),
                    _ => Err(e),
                },
            };
            match converted {
                Ok(Some(x)) => {
                    n.fields.insert(target.clone(), x);
                }
                Ok(None) => {}
                Err(_) => {
                    unconverted += 1;
                    let text = match &v {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    n.fields.insert(target.clone(), Value::String(text));
                }
            }
        }
    });
    unconverted
}

/// The plan node as an object to write, with the chosen type and the title in the right field.
///
/// Chooses the type by `is_folder`, builds the [`Object`] (with or without the body), keeps
/// the node id and fields and puts the title into the schema's title field of the type;
/// recurses over the children.
fn to_import(schema: &cs_core::Schema, node: Node, folder_type: &str, file_type: &str) -> ImportNode {
    let type_key = node.type_key.as_deref().unwrap_or(if node.is_folder { folder_type } else { file_type });
    let mut object = match node.body {
        Some(body) => Object { body: Some(body), ..Object::with_body(type_key) },
        None => Object::new(type_key),
    };
    object.id = node.id;
    object.fields = node.fields;
    object.fields.insert(schema.title_field(type_key).to_owned(), Value::String(node.title));
    ImportNode {
        object,
        children: node.children.into_iter().map(|c| to_import(schema, c, folder_type, file_type)).collect(),
    }
}

/// A break as the import receives it (`"titolo:2"`, `"scena"`; empty or missing: no split).
fn parse_marker(d: Option<&str>) -> Result<Option<cs_model::Marker>, ApiError> {
    match d.filter(|d| !d.is_empty()) {
        Some(d) => cs_model::Marker::parse(d).map(Some).ok_or_else(|| ApiError::bad_request(cs_i18n::tr!("web-marcatore-non-valido"))),
        None => Ok(None),
    }
}

/// The body of `POST /api/import/{id}/dividi`.
#[derive(Deserialize)]
pub(crate) struct SplitPreview {
    /// The break, as in [`Commit::dividi`].
    #[serde(default)]
    dividi: Option<String>,
}

/// `POST /api/import/{id}/dividi`: the preview tree with every file divided at the break, for
/// the dialog (6 dicembre 2026). The plan is not consumed: the split is done on a copy.
pub(crate) async fn split_preview(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    Json(b): Json<SplitPreview>,
) -> Result<Json<cs_import::PreviewNode>, ApiError> {
    let marker = parse_marker(b.dividi.as_deref())?;
    let Some(mut plan) = st.imports.peek(id) else {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-anteprima-scaduta-scegli-nuovo-cartella")));
    };
    if let Some(marker) = marker {
        plan.root.split(marker, "", &|n| cs_i18n::tr!("core-scena-n", n = n));
    }
    Ok(Json(plan.root.preview()))
}

/// `POST /api/import/{id}`: creates the plan's objects.
///
/// Applies the commit choices to the plan (exclusions, dropped fields, split of the files), creates the new
/// schema fields for the mapped `+` keys (only the space owner may), moves the field values,
/// places the stashed images, converts the nodes to objects and imports them into the space.
/// On failure the plan is put back so it can be retried without re-uploading the files, and a
/// space created for it is removed.
pub(crate) async fn commit(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<Uuid>,
    Json(c): Json<Commit>,
) -> Result<Json<Imported>, ApiError> {
    let (folder_type, file_type) = (c.folder_type.trim().to_owned(), c.file_type.trim().to_owned());
    if folder_type.is_empty() || file_type.is_empty() {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-scegli-tipi-cartelle-file")));
    }
    // Stacco e tipo dei pezzi si controllano prima di prendere il piano: un errore non lo consuma.
    let split = match parse_marker(c.dividi.as_deref())? {
        Some(marker) => {
            // Lo schema della destinazione: quello dello spazio scelto, o il proprio per uno nuovo.
            let schema = match &c.target {
                Target::Existing { space, .. } => st.core().schema_for(*space),
                Target::NewSpace { .. } => st.core().schema_of(actor.user),
            };
            let with_body = |k: &str| schema.type_def(k).is_some_and(|t| t.body && !t.hidden);
            let piece_type = match c.tipo_pezzi.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
                Some(t) if with_body(t) => t.to_owned(),
                Some(t) => return Err(ApiError::bad_request(cs_i18n::tr!("core-tipo-figli-non-valido", tipo = t))),
                None => schema.children_of(&file_type).into_iter().find(|k| with_body(k)).unwrap_or(&file_type).to_owned(),
            };
            Some((marker, piece_type))
        }
        None => None,
    };
    let Some(mut plan) = st.imports.take(id) else {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "not_found",
            cs_i18n::tr!("web-anteprima-scaduta-scegli-nuovo-cartella"),
        ));
    };
    let backup = plan.clone();
    plan.root.prune(&c.exclude);
    let mut drop = c.drop_fields.clone();
    drop.extend(c.field_map.iter().filter(|(_, t)| t.as_str() == "-").map(|(k, _)| k.clone()));
    plan.root.drop_fields(&drop);
    if let Some((marker, piece_type)) = split {
        plan.root.split(marker, &piece_type, &|n| cs_i18n::tr!("core-scena-n", n = n));
    }
    let guesses = plan.report.field_guess.clone();
    let field_map = c.field_map.clone();
    let root = plan.root;
    let st2 = st.clone();
    let images = st.imports.images_of(id);
    let result = blocking(move || {
        let core = st2.core();
        let mut new_space = None;
        let run = || {
            // Il testo della cartella radice (un suo index.md) diventa un oggetto anche quando la
            // cartella non ne ha uno suo.
            let mut top: Vec<Node> = Vec::new();
            let (space, parent, nodes) = match c.target {
                Target::NewSpace { name } => {
                    let meta = core.create_space(&actor, &name)?;
                    new_space = Some(meta.id);
                    if root.body.as_ref().is_some_and(|b| !b.is_empty()) {
                        top.push(Node { children: Vec::new(), is_folder: false, ..root.clone() });
                    }
                    top.extend(root.children);
                    (meta.id, None, top)
                }
                Target::Existing { space, parent, wrap } => {
                    if wrap {
                        (space, parent, vec![root])
                    } else {
                        if root.body.as_ref().is_some_and(|b| !b.is_empty()) {
                            top.push(Node { children: Vec::new(), is_folder: false, ..root.clone() });
                        }
                        top.extend(root.children);
                        (space, parent, top)
                    }
                }
            };
            let mut nodes = nodes;
            // I campi nuovi, nello schema dell'utente, prima di scrivere gli elementi.
            let mut targets: HashMap<String, String> = HashMap::new();
            let mut fields_created = 0;
            for (key, to) in &field_map {
                match to.as_str() {
                    "" | "-" => {}
                    "+" => {
                        // I campi nuovi vanno nello schema del proprietario, che lo spazio usa.
                        if core.role(&actor, space) != Some(cs_core::Role::Owner) {
                            return Err(cs_core::CoreError::Invalid(
                                cs_i18n::tr!("web-solo-proprietario-dello-spazio-aggiunge"),
                            ));
                        }
                        let g = guesses.get(key).cloned().unwrap_or_default();
                        let label = humanize(key);
                        let adopt = cs_schema::is_valid_user_key(key).then(|| key.clone());
                        let field = cs_core::NewField {
                            label,
                            kind: if g.kind.is_empty() { "text".into() } else { g.kind.clone() },
                            decimals: g.decimals,
                            unit: None,
                            options: g.options.clone(),
                            help: None,
                            adopt,
                        };
                        let def = core.add_field(&actor, &file_type, field)?;
                        fields_created += 1;
                        targets.insert(key.clone(), def.key);
                    }
                    field => {
                        targets.insert(key.clone(), field.to_owned());
                    }
                }
            }
            let schema = core.schema_for(space);
            let fields_unconverted = match schema.type_def(&file_type) {
                Some(def) if !targets.is_empty() => map_fields(&mut nodes, &targets, def),
                _ => 0,
            };
            let (placed, missing) = place_images(&core, &actor, space, &mut nodes, &images);
            let nodes: Vec<ImportNode> =
                nodes.into_iter().map(|n| to_import(&schema, n, &folder_type, &file_type)).collect();
            let created = core.import_tree(&actor, space, parent, nodes)?;
            Ok(Imported { space, created, images: placed, images_missing: missing, fields_created, fields_unconverted })
        };
        let result = run();
        // Lo spazio fatto per questa importazione non resta lì, vuoto o a metà: riprovando se ne
        // farebbe un altro.
        if let (Err(_), Some(space)) = (&result, new_space) {
            if let Err(e) = core.purge_received_space(space) {
                tracing::warn!(%space, "importazione non riuscita, ma lo spazio nuovo non si elimina: {e}");
            }
        }
        result
    })
    .await;
    if result.is_err() {
        // Si può correggere e riprovare senza ricaricare i file.
        st.imports.put_back(id, backup);
    } else {
        st.imports.prune_images();
    }
    Ok(Json(result?))
}
