//! Endpoint JSON.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{delete, get, post};
use axum::{Extension, Json, Router};
use cs_core::{Actor, NewComment, NewObject, Op};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{ApiError, AppState};

/// The result type used by the JSON endpoints: [`ApiError`] on failure.
type ApiResult<T> = Result<T, ApiError>;

/// What `scrivistorie-server` serves beyond the account endpoints: the initial page (which
/// points to the app), who is logged in (`/api/me`), the version, the static files and the
/// administrator-only shutdown. Returns the [`Router`] with those routes.
pub(crate) fn server_router() -> Router<AppState> {
    Router::new()
        .route("/", get(crate::accounts::server_home))
        .route("/api/me", get(me))
        .route("/api/version", get(version))
        .route("/api/shutdown", post(shutdown))
        .route("/static/{file}", get(crate::assets::serve))
        .merge(crate::lingue::router())
}

/// The router with all the JSON endpoints of the API.
///
/// Covers spaces and their trees, objects (create, read, move, copy, rename, trash), the
/// trash, relations and the graph, media, search, resolution, comments, operations
/// ([`apply_ops`]), the schema, import/export, the work folders and the WebSocket. It also
/// merges the UI and schema-UI routers; the other areas of the app (sync, keyring, AI…) have
/// routers of their own, merged by [`crate::app_router`]. `state` serves the routes with a
/// large body, which pass through [`crate::grandi::limita`].
pub(crate) fn router(state: AppState) -> Router<AppState> {
    // Revisione EN 1.1: le route con un corpo grande prendono un posto prima di leggerlo.
    let grandi = || axum::middleware::from_fn_with_state(state.clone(), crate::grandi::limita);
    Router::new()
        .merge(crate::lingue::router())
        .route("/api/me", get(me))
        .route("/api/spaces", get(list_spaces).post(create_space))
        .route("/api/spaces/{space}", get(get_space).delete(delete_space))
        .route("/api/spaces/{space}/rename", post(rename_space))
        .route("/api/spaces/{space}/path", get(space_path))
        .route("/api/spaces/{space}/reveal", post(reveal_space))
        .route("/api/spaces/{space}/objects/{id}/path", get(object_path))
        .route("/api/spaces/{space}/objects/{id}/antenati", get(object_ancestors))
        .route("/api/spaces/{space}/objects/{id}/reveal", post(reveal_object))
        .route("/api/spaces/{space}/tree", get(tree))
        .route("/api/schema", get(schema))
        .route(
            "/api/spaces/{space}/media",
            post(crate::media::upload)
                .layer(axum::extract::DefaultBodyLimit::max(cs_core::MEDIA_MAX_BYTES + 1024 * 1024))
                .layer(grandi()),
        )
        .route("/api/spaces/{space}/media/copy", post(crate::media::copy))
        .route("/api/spaces/{space}/media/scarica", post(crate::media::download))
        .route("/api/spaces/{space}/media/{file}", get(crate::media::get))
        .route("/api/spaces/{space}/media/{file}/path", get(crate::media::path))
        .route("/api/spaces/{space}/media/{file}/reveal", post(crate::media::reveal))
        .route("/api/spaces/{space}/objects", post(create_object))
        .route("/api/spaces/{space}/objects/{id}", get(get_object).delete(delete_object))
        .route("/api/spaces/{space}/objects/{id}/move", post(move_object))
        .route("/api/spaces/{space}/objects/{id}/copy", post(copy_object))
        .route("/api/spaces/{space}/objects/{id}/dividi", post(split_object))
        .route("/api/spaces/{space}/objects/{id}/rename", post(rename_object))
        .route("/api/spaces/{space}/objects/{id}/trash", post(trash_object))
        .route("/api/trash", get(get_trash))
        .route("/api/trash/empty", post(empty_trash))
        .route("/api/trash/{id}/restore", post(restore_object))
        .route("/api/trash/{id}", axum::routing::delete(purge_object))
        .route("/api/spaces/{space}/objects/{id}/backlinks", get(backlinks))
        .route("/api/spaces/{space}/objects/{id}/relations", get(relations))
        .route("/api/spaces/{space}/objects/{id}/relation-view", get(relation_view))
        .route("/api/spaces/{space}/objects/{id}/bookmarks", get(bookmarks_of))
        .route("/api/spaces/{space}/graph", get(graph))
        .route("/api/spaces/{space}/link", post(link))
        .route("/api/spaces/{space}/unlink", post(unlink))
        .route("/api/spaces/{space}/objects/{id}/export", get(crate::export::export))
        .route("/api/spaces/{space}/objects/{id}/export/types", get(crate::export::export_types))
        .route("/api/export/templates", get(crate::export::templates).post(crate::modelli::create_template))
        .route(
            "/api/export/templates/{key}",
            get(crate::modelli::get_template).put(crate::modelli::save_template).delete(crate::modelli::delete_template),
        )
        .route("/api/export/templates/{key}/ripristina", post(crate::modelli::restore_template))
        .route("/api/export/anteprima", post(crate::modelli::preview))
        .route(
            "/api/export/caratteri",
            get(crate::modelli::fonts).post(crate::modelli::add_font).layer(axum::extract::DefaultBodyLimit::max(41 * 1024 * 1024)).layer(grandi()),
        )
        .route("/api/export/caratteri/{name}", axum::routing::delete(crate::modelli::delete_font))
        // Pacchetti Scrivistorie: JSON in chiaro, con le immagini dentro.
        .route(
            "/api/spaces/{space}/pacchetto",
            get(crate::pacchetto::export)
                .post(crate::pacchetto::import)
                .layer(axum::extract::DefaultBodyLimit::max(512 * 1024 * 1024))
                .layer(grandi()),
        )
        // Una cartella intera di testi può pesare decine di MB.
        .route(
            "/api/import",
            post(crate::import::analyze).layer(axum::extract::DefaultBodyLimit::max(512 * 1024 * 1024)).layer(grandi()),
        )
        .route("/api/import/uploads", post(crate::import::start_upload))
        .route(
            "/api/import/uploads/{id}",
            post(crate::import::add_files).layer(axum::extract::DefaultBodyLimit::max(64 * 1024 * 1024)).layer(grandi()),
        )
        .route("/api/import/uploads/{id}/analyze", post(crate::import::analyze_upload))
        .route("/api/import/{id}", post(crate::import::commit))
        .route("/api/import/{id}/dividi", post(crate::import::split_preview))
        .route(
            "/api/import/{id}/images",
            post(crate::import::add_image)
                .layer(axum::extract::DefaultBodyLimit::max(cs_core::MEDIA_MAX_BYTES + 1024 * 1024))
                .layer(grandi()),
        )
        .route("/api/spaces/{space}/ops", post(apply_ops))
        .route("/api/spaces/{space}/search", get(search))
        .route("/api/spaces/{space}/resolve/{id}", get(resolve))
        // Commenti: ancorati a un blocco, visti per oggetto o per blocco.
        .route("/api/spaces/{space}/comments", post(create_comment))
        .route("/api/spaces/{space}/objects/{id}/comments", get(object_comments))
        .route("/api/spaces/{space}/blocks/{block}/comments", get(block_comments))
        .route("/api/spaces/{space}/comments/{cid}/status", post(set_comment_status))
        .route("/api/spaces/{space}/comments/{cid}", delete(delete_comment))
        // Cartelle di lavoro (raggiungibili anche senza una cartella aperta).
        .route("/api/workspace", get(crate::workspace::info))
        .route("/api/workspace/open", post(crate::workspace::open))
        .route("/api/workspace/forget", post(crate::workspace::forget))
        .route("/api/fs/dirs", get(crate::workspace::dirs))
        .route("/api/shutdown", post(shutdown))
        .route("/api/version", get(version))
        .route("/api/ws", get(crate::ws::handler))
        .route("/static/{file}", get(crate::assets::serve))
        .merge(crate::ui::router())
        .merge(crate::schema_ui::router())
}

/// Runs a synchronous `cs-core` call outside the async runtime.
///
/// Off-loads `f` onto a blocking-pool thread via [`cs_i18n::spawn_blocking`]. A join error of
/// the pool becomes a 500 `internal` [`ApiError`]; a `cs_core::Result` error inside `f` is
/// converted with [`ApiError::from`]. Returns the closure's value as [`ApiResult`].
///
/// Invariants: `f` must complete without blocking the async runtime longer than necessary;
/// it captures its arguments by move because it runs on another thread.
pub(crate) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> cs_core::Result<T> + Send + 'static,
) -> ApiResult<T> {
    cs_i18n::spawn_blocking(f)
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
        .map_err(ApiError::from)
}

/// The identity of the caller and the server mode, as returned by `/api/me`.
#[derive(Serialize)]
struct Me {
    /// Who is asking (flattened into the answer).
    #[serde(flatten)]
    actor: Actor,
    /// `standalone` (local app) or `server` (shared service).
    mode: &'static str,
}

/// Who the user is and in which mode the server runs (`standalone` or `server`).
///
/// The mode is `server` when a [`cs_users::Users`] service is configured, `standalone`
/// otherwise. Serializes the `actor` extension set by authentication into a [`Me`] response.
async fn me(State(st): State<AppState>, Extension(actor): Extension<Actor>) -> Json<Me> {
    let mode = if st.users.is_some() { "server" } else { "standalone" };
    Json(Me { actor, mode })
}

/// A space as the browser sees it: the metadata without the encryption-slot fields, plus
/// whether the space is encrypted and currently open.
///
/// Built by [`space_view`]; serialized with the metadata flattened into the JSON object.
#[derive(Serialize)]
pub(crate) struct SpaceView {
    /// The space metadata, with the encryption slots stripped out before serialization.
    #[serde(flatten)]
    meta: cs_store::SpaceMeta,
    /// Whether the space is encrypted (has ciphertext slots).
    cifrato: bool,
    /// Whether the space is currently open (unlocked).
    aperto: bool,
}

/// Builds a space's browser view: the metadata without the encryption slots, plus whether it
/// is encrypted and open.
///
/// Asks the core for the encryption state of the space ([`cs_core::Core::seal_state`]) and
/// removes the `cifratura` field from `meta` so the slots are never served to the browser.
/// Returns a [`SpaceView`] carrying the flags.
pub(crate) fn space_view(core: &cs_core::Core, mut meta: cs_store::SpaceMeta) -> SpaceView {
    let s = core.seal_state(meta.id);
    meta.cifratura = None;
    SpaceView { meta, cifrato: s.cifrato, aperto: s.aperto }
}

/// The spaces of the user, for the browser.
///
/// Lists the spaces visible to `actor` ([`cs_core::Core::list_spaces`]), converts each with
/// [`space_view`] and returns them as a JSON array. Runs against the core on the blocking
/// pool via [`blocking`].
async fn list_spaces(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
) -> ApiResult<impl IntoResponse> {
    let core = st.core();
    let list = blocking(move || {
        let spaces = core.list_spaces(&actor)?;
        Ok(spaces.into_iter().map(|m| space_view(&core, m)).collect::<Vec<_>>())
    })
    .await?;
    Ok(Json(list))
}

/// The body of a create-space request.
#[derive(Deserialize)]
struct CreateSpace {
    /// The name of the new space.
    name: String,
    /// An encrypted space (only within the app; requires the keyring open).
    #[serde(default)]
    cifrato: bool,
}

/// Creates a space (possibly encrypted) and returns its view.
///
/// An encrypted space goes through [`crate::cifratura::create_encrypted`], which needs the
/// keyring unlocked; a plain one goes through [`cs_core::Core::create_space`] on the blocking
/// pool. Answers `201 Created` with the resulting [`SpaceView`].
async fn create_space(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Json(body): Json<CreateSpace>,
) -> ApiResult<impl IntoResponse> {
    let meta = if body.cifrato {
        crate::cifratura::create_encrypted(&st, actor, body.name).await?
    } else {
        let core = st.core();
        blocking(move || core.create_space(&actor, &body.name)).await?
    };
    let view = space_view(&st.core(), meta);
    Ok((StatusCode::CREATED, Json(view)))
}

/// Which executable is answering (see `AppState::build`).
///
/// Answers `{"app": "scrivistorie", "build": …, "modo": "server"|"app"}`. The mode tells the
/// UI which program it is talking to; the server and the app can share the default port, so
/// the app must not mistake the server for itself (see the comment in the body).
async fn version(State(st): State<AppState>) -> impl IntoResponse {
    // `modo`: l'app (un utente) o `scrivistorie-server` (più persone), che possono stare sulla
    // stessa porta predefinita: l'app non deve scambiare il server per sé stessa.
    let modo = if st.users.is_some() { "server" } else { "app" };
    Json(serde_json::json!({ "app": "scrivistorie", "build": &*st.build, "modo": modo }))
}

/// Shuts the server down (Scrivistorie menu → Shut down). The response is sent before the
/// shutdown. Every save is already on disk when its request answered, so there is nothing to
/// complete: the browser saves what is pending before calling this.
///
/// Answers `202 Accepted` immediately; a spawned task notifies the shutdown signal after a
/// short delay so the reply can leave first. On the server only an administrator gets here:
/// the authentication middleware (`crate::auth`) refuses the others.
async fn shutdown(State(st): State<AppState>) -> impl IntoResponse {
    tracing::info!("spegnimento richiesto dall'app");
    let signal = std::sync::Arc::clone(&st.shutdown);
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        signal.notify_one();
    });
    StatusCode::ACCEPTED
}

// --- file sul disco -------------------------------------------------------------

/// The on-disk path of an object's file, for the browser.
///
/// Resolves the absolute path of the object's file on the computer running the app
/// ([`cs_core::Core::object_file`]) and returns it as `{"path": …}`. Errors (missing object,
/// forbidden) are converted through [`blocking`].
async fn object_path(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
) -> ApiResult<impl IntoResponse> {
    let path = blocking(move || st.core().object_file(&actor, space, id)).await?;
    Ok(Json(serde_json::json!({ "path": path })))
}

/// The ancestors of an object, from the first level down to its parent: the client opens
/// them to show the object in the tree («Nell'albero»).
async fn object_ancestors(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
) -> ApiResult<impl IntoResponse> {
    let ids = blocking(move || st.core().ancestors(&actor, space, id)).await?;
    Ok(Json(serde_json::json!({ "antenati": ids })))
}

/// The on-disk folder of a space, for the browser.
///
/// Resolves the absolute path of the space's directory ([`cs_core::Core::space_dir`]) and
/// returns it as `{"path": …}`.
async fn space_path(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
) -> ApiResult<impl IntoResponse> {
    let path = blocking(move || st.core().space_dir(&actor, space)).await?;
    Ok(Json(serde_json::json!({ "path": path })))
}

/// Opens the file manager: only if the server runs on the computer of the person using it.
///
/// Guards on [`AppState::reveal`]: when the server does not run on this computer it answers
/// 403 `not_local`. Otherwise `path` is revealed by [`crate::reveal::reveal`] on the blocking
/// pool; a failed reveal answers 500 `reveal_failed`, and any join error 500 `internal`.
/// Returns `{"revealed": "selected"}` or `"folder"` ([`crate::reveal::Revealed`]).
pub(crate) async fn reveal_path(st: &AppState, path: std::path::PathBuf) -> ApiResult<axum::Json<serde_json::Value>> {
    if !st.reveal {
        return Err(ApiError::new(
            axum::http::StatusCode::FORBIDDEN,
            "not_local",
            cs_i18n::tr!("web-server-non-gira-questo-computer"),
        ));
    }
    let how = cs_i18n::spawn_blocking(move || crate::reveal::reveal(&path))
        .await
        .map_err(|e| ApiError::new(axum::http::StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
        .map_err(|e| ApiError::new(axum::http::StatusCode::INTERNAL_SERVER_ERROR, "reveal_failed", e.to_string()))?;
    Ok(Json(serde_json::json!({ "revealed": how })))
}

/// Reveals an object's file in the file manager.
///
/// Resolves the object's file ([`cs_core::Core::object_file`]) and hands it to
/// [`reveal_path`] for the platform reveal.
async fn reveal_object(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
) -> ApiResult<impl IntoResponse> {
    let core = st.core();
    let path = blocking(move || core.object_file(&actor, space, id)).await?;
    reveal_path(&st, path).await
}

/// Reveals a space's folder in the file manager.
///
/// Resolves the space directory ([`cs_core::Core::space_dir`]) and hands it to
/// [`reveal_path`] for the platform reveal.
async fn reveal_space(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
) -> ApiResult<impl IntoResponse> {
    let core = st.core();
    let path = blocking(move || core.space_dir(&actor, space)).await?;
    reveal_path(&st, path).await
}

/// The body of a rename-space request.
#[derive(Deserialize)]
struct RenameSpace {
    /// The new name of the space.
    name: String,
}

/// Renames a space.
///
/// Sets the new name ([`cs_core::Core::rename_space`], which checks that `actor` may manage
/// the space) on the blocking pool and returns the resulting space metadata.
async fn rename_space(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
    Json(body): Json<RenameSpace>,
) -> ApiResult<impl IntoResponse> {
    Ok(Json(blocking(move || st.core().rename_space(&actor, space, &body.name)).await?))
}

/// Deletes the space: the content goes to the trash, from which it can be restored.
///
/// Calls [`cs_core::Core::delete_space`] on the blocking pool and answers `{"trashed": n}`,
/// how many objects moved to the trash.
async fn delete_space(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
) -> ApiResult<impl IntoResponse> {
    let trashed = blocking(move || st.core().delete_space(&actor, space)).await?;
    Ok(Json(serde_json::json!({ "trashed": trashed })))
}

/// The space with its metadata, for the browser.
///
/// Loads one space ([`cs_core::Core::space`]), converts it with [`space_view`] and returns it
/// as JSON. Errors if the space does not exist or is not readable by `actor`.
async fn get_space(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
) -> ApiResult<impl IntoResponse> {
    let core = st.core();
    Ok(Json(blocking(move || core.space(&actor, space).map(|m| space_view(&core, m))).await?))
}

/// The query of a tree request: the parent to expand from.
#[derive(Deserialize)]
struct TreeQuery {
    /// The parent object; the root of the space is used when omitted.
    parent: Option<Uuid>,
}

/// The object tree of a space, from the given parent (the root if none).
///
/// Returns the subtree rooted at `parent` ([`cs_core::Core::tree`]), or the whole tree when no
/// parent is given, built on the blocking pool and sent as JSON.
async fn tree(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
    Query(q): Query<TreeQuery>,
) -> ApiResult<impl IntoResponse> {
    Ok(Json(blocking(move || st.core().tree(&actor, space, q.parent)).await?))
}

/// Creates an object in a space.
///
/// Uses the [`NewObject`] body to create the object on behalf of `actor` on the blocking pool
/// ([`cs_core::Core::create_object`]) and answers `201 Created` with its view.
async fn create_object(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
    Json(req): Json<NewObject>,
) -> ApiResult<impl IntoResponse> {
    let view = blocking(move || st.core().create_object(&actor, space, req)).await?;
    Ok((StatusCode::CREATED, Json(view)))
}

/// An object for the editor, with the user's role and edit permissions.
///
/// Returns the object view loaded by [`cs_core::Core::get_object`], enriched with three extra
/// fields: `role` (the caller's role on the document, via [`crate::ui::role_name`]),
/// `can_edit_text` (whether the text can be edited directly — the author — or must be
/// proposed, see `docs/revisione.md`), and the language of the text — its own or inherited,
/// `docs/lingua.md` — as `lang` (or `null`) plus `lang_from`.
async fn get_object(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
) -> ApiResult<impl IntoResponse> {
    // Con il ruolo dell'utente sul documento: l'editor sa se si modifica o si legge soltanto.
    let view = blocking(move || {
        let view = st.core().get_object(&actor, space, id)?;
        let role = crate::ui::role_name(st.core().role_on(&actor, space, id));
        let text = st.core().can_edit_text(&actor, space, id);
        let lang = st.core().language_of(space, id).ok().flatten();
        Ok((view, role, text, lang))
    })
    .await?;
    let mut json = serde_json::to_value(&view.0).unwrap_or_default();
    json["role"] = view.1.into();
    // Cambia il testo direttamente (l'autore) o lo propone (vedi docs/revisione.md).
    json["can_edit_text"] = view.2.into();
    // La lingua del testo, sua o ereditata (docs/lingua.md): l'editor la usa per il controllo
    // ortografico. Senza lingua indicata, `null`.
    json["lang"] = view.3.as_ref().map(|l| l.tag.clone()).into();
    json["lang_from"] = view.3.map(|l| l.from.to_string()).into();
    Ok(Json(json))
}

/// Deletes an object from a space.
///
/// Permanently removes the object, without the trash ([`cs_core::Core::delete_object`]), on the
/// blocking pool; its children move to the top level. Answers `204 No Content`. Errors when the object does not exist or the caller lacks rights.
async fn delete_object(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    blocking(move || st.core().delete_object(&actor, space, id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The body of a rename-object request.
#[derive(Deserialize)]
struct RenameBody {
    /// The new title of the object.
    title: String,
}

/// Renames an object.
///
/// Sets the new title ([`cs_core::Core::rename`]) on the blocking pool and returns the
/// updated object.
async fn rename_object(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
    Json(body): Json<RenameBody>,
) -> ApiResult<impl IntoResponse> {
    Ok(Json(blocking(move || st.core().rename(&actor, space, id, &body.title)).await?))
}

/// Moves the object, with its descendants, to the trash.
///
/// Trashes the object and everything under it ([`cs_core::Core::trash_object`]); returns the
/// outcome as JSON. From the trash it can be restored or purged.
async fn trash_object(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
) -> ApiResult<impl IntoResponse> {
    Ok(Json(blocking(move || st.core().trash_object(&actor, space, id)).await?))
}

/// The trash with its entries (where each object comes from and when it was deleted).
///
/// Returns the trash of the `actor` ([`cs_core::Core::trash`]), from which objects can be
/// restored ([`restore_object`]) or purged ([`purge_object`]).
async fn get_trash(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
) -> ApiResult<impl IntoResponse> {
    Ok(Json(blocking(move || st.core().trash(&actor)).await?))
}

/// The answer of a restore request: the space the object went back to.
#[derive(Serialize)]
struct Restored {
    /// The space the object is in again.
    space: Uuid,
}

/// Restores an object from the trash, returning its space.
///
/// Puts the object back into its original space ([`cs_core::Core::restore_object`], by trash
/// id) and answers `{"space": …}` with the space it was restored into.
async fn restore_object(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<Uuid>,
) -> ApiResult<impl IntoResponse> {
    let space = blocking(move || st.core().restore_object(&actor, id)).await?;
    Ok(Json(Restored { space }))
}

/// The answer of a purge or of emptying the trash: how many objects were deleted.
#[derive(Serialize)]
struct Purged {
    /// How many objects were deleted, descendants included.
    deleted: usize,
}

/// Permanently deletes a trashed object.
///
/// Removes the object for good, with its descendants and comments
/// ([`cs_core::Core::purge_object`]), and answers `{"deleted": n}`. This cannot be undone.
async fn purge_object(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<Uuid>,
) -> ApiResult<impl IntoResponse> {
    let deleted = blocking(move || st.core().purge_object(&actor, id)).await?;
    Ok(Json(Purged { deleted }))
}

/// The body of an empty-trash request: optionally limited to one space.
#[derive(Deserialize, Default)]
struct EmptyBody {
    /// Only what comes from this space (even if already deleted).
    #[serde(default)]
    spazio: Option<Uuid>,
}

/// Empties the trash (optionally only what comes from one space).
///
/// With `spazio` set, only the entries of that space are purged
/// ([`cs_core::Core::empty_trash_from`]); otherwise the whole trash goes
/// ([`cs_core::Core::empty_trash`]). Returns `{"deleted": n}` of purged objects.
async fn empty_trash(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    body: Option<Json<EmptyBody>>,
) -> ApiResult<impl IntoResponse> {
    let from = body.and_then(|b| b.0.spazio);
    let deleted = blocking(move || match from {
        Some(s) => st.core().empty_trash_from(&actor, s),
        None => st.core().empty_trash(&actor),
    })
    .await?;
    Ok(Json(Purged { deleted }))
}

/// The body of a move request: where the object goes.
#[derive(Deserialize)]
struct MoveBody {
    /// The new parent; the first level when omitted.
    #[serde(default)]
    parent: Option<Uuid>,
    /// The position among the siblings (index); the end when omitted.
    #[serde(default)]
    position: Option<usize>,
    /// Another space: the object is moved there with its children (and `parent` belongs to
    /// that space).
    #[serde(default)]
    spazio: Option<Uuid>,
}

/// Moves an object within a space, or to another space (with its children).
///
/// With `spazio` set to a different space the subtree is moved via
/// [`cs_core::Core::move_to_space`], otherwise within the same space via
/// [`cs_core::Core::move_object`]. Answers `204 No Content`.
async fn move_object(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
    Json(body): Json<MoveBody>,
) -> ApiResult<StatusCode> {
    blocking(move || match body.spazio {
        Some(to) if to != space => st.core().move_to_space(&actor, space, id, to, body.parent, body.position),
        _ => st.core().move_object(&actor, space, id, body.parent, body.position),
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The body of «Dividi…»: the break (`"titolo:2"`, `"scena"`), the children's type, and
/// whether it is only the preview.
#[derive(Deserialize)]
struct SplitBody {
    /// The break; in the preview, `None` means the default one.
    #[serde(default)]
    marcatore: Option<String>,
    /// The type of the children (required to split).
    #[serde(default)]
    tipo: Option<String>,
    /// Only the preview: nothing is written.
    #[serde(default)]
    anteprima: bool,
}

/// `POST /api/spaces/{space}/objects/{id}/dividi` (6 dicembre 2026): the preview of a split
/// (`anteprima: true`) or the split itself — the children and the range-deletion proposals in
/// the parent (`cs_core::Core::split_object`).
async fn split_object(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
    Json(body): Json<SplitBody>,
) -> ApiResult<Json<serde_json::Value>> {
    let invalid = || ApiError::bad_request(cs_i18n::tr!("web-marcatore-non-valido"));
    let marker = match body.marcatore.as_deref() {
        Some(m) => Some(cs_model::Marker::parse(m).ok_or_else(invalid)?),
        None => None,
    };
    if body.anteprima {
        let v = blocking(move || st.core().split_preview(&actor, space, id, marker)).await?;
        return Ok(Json(serde_json::to_value(v).map_err(crate::sincro::internal)?));
    }
    let marker = marker.ok_or_else(invalid)?;
    let tipo = body.tipo.filter(|t| !t.trim().is_empty()).ok_or_else(|| ApiError::bad_request(cs_i18n::tr!("web-tipo-figli-mancante")))?;
    let v = blocking(move || st.core().split_object(&actor, space, id, marker, tipo.trim())).await?;
    Ok(Json(serde_json::to_value(v).map_err(crate::sincro::internal)?))
}

/// The body of a copy request: destination and whether the children go along.
#[derive(Deserialize)]
struct CopyBody {
    /// The destination space (this one when omitted).
    #[serde(default)]
    spazio: Option<Uuid>,
    /// Inside this element (at the end); without `parent` or `after`, at the first level.
    #[serde(default)]
    parent: Option<Uuid>,
    /// Immediately after this element (to duplicate: the element itself).
    #[serde(default)]
    after: Option<Uuid>,
    /// Also everything the element contains.
    #[serde(default)]
    figli: bool,
}

/// Copies an element (with its children if `figli`) to a point of the same space or another.
///
/// Builds a [`cs_core::CopyPlace`] from `after`/`parent`, then calls
/// [`cs_core::Core::copy_object`] on the blocking pool and returns where the copy is
/// ([`cs_core::Copied`]).
async fn copy_object(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
    Json(body): Json<CopyBody>,
) -> ApiResult<impl IntoResponse> {
    let to = body.spazio.unwrap_or(space);
    let place = match body.after {
        Some(after) => cs_core::CopyPlace::After(after),
        None => cs_core::CopyPlace::Inside(body.parent),
    };
    Ok(Json(blocking(move || st.core().copy_object(&actor, space, id, to, place, body.figli)).await?))
}

/// The backlinks of an object.
///
/// Returns the objects that reference the given one ([`cs_core::Core::backlinks`]), i.e. the
/// incoming links, as JSON.
async fn backlinks(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
) -> ApiResult<impl IntoResponse> {
    Ok(Json(blocking(move || st.core().backlinks(&actor, space, id)).await?))
}

/// The outgoing relations of an object.
///
/// Returns the links leaving the given object ([`cs_core::Core::outgoing`]) as JSON.
async fn relations(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
) -> ApiResult<impl IntoResponse> {
    Ok(Json(blocking(move || st.core().outgoing(&actor, space, id)).await?))
}

/// The relations of an element by sections, as in the panel: declared outgoing, incoming,
/// symmetric, of the tree, and the free ones.
///
/// Assembles the grouped relation list ([`cs_core::Core::relation_view`]) that the relations
/// panel of the UI shows.
async fn relation_view(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
) -> ApiResult<impl IntoResponse> {
    Ok(Json(blocking(move || st.core().relation_view(&actor, space, id)).await?))
}

/// The bookmarks in an element's text, in text order: to choose the end of a link.
///
/// Calls [`cs_core::Core::bookmarks_of`] (same read checks as the relations panel).
async fn bookmarks_of(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
) -> ApiResult<impl IntoResponse> {
    Ok(Json(blocking(move || st.core().bookmarks_of(&actor, space, id)).await?))
}

/// The query of a graph request.
#[derive(Deserialize)]
struct GraphQuery {
    /// The element whose group to show; without it, the whole space.
    #[serde(default)]
    root: Option<Uuid>,
}

/// The relation graph: the group of an element (`?root=`), with the links to the outside, or
/// the whole space.
///
/// Returns the connected group around `root` (including the links leading out of it) or the
/// entire graph of the space when no root is given ([`cs_core::Core::graph`]).
async fn graph(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
    Query(q): Query<GraphQuery>,
) -> ApiResult<impl IntoResponse> {
    Ok(Json(blocking(move || st.core().graph(&actor, space, q.root)).await?))
}

/// The body of a link request: the relation to add.
#[derive(Deserialize)]
struct LinkBody {
    /// The element that owns the relation.
    owner: Uuid,
    /// The name of the relation.
    rel: String,
    /// The element the relation points to.
    target: Uuid,
    /// The element open in the interface (defaults to `owner`): decides when confirmation is
    /// needed.
    #[serde(default)]
    view: Option<Uuid>,
    /// Whether to go ahead even if links must be removed from other elements' files.
    #[serde(default)]
    replace: bool,
    /// The bookmark in `owner`'s text where the link starts (none: the whole element).
    #[serde(default)]
    da: Option<String>,
    /// The bookmark in `target`'s text where the link arrives (none: the whole element).
    #[serde(default)]
    a: Option<String>,
}

/// Links `owner` to `target`. If respecting the cardinality requires removing links from the
/// files of other elements and `replace` is not set, it answers 409 with `error: "cardinality"`
/// and the details in `link`; repeating with `replace: true` confirms.
///
/// Calls [`cs_core::Core::link_ends`] on the blocking pool; on success it answers `204 No Content`.
async fn link(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
    Json(b): Json<LinkBody>,
) -> ApiResult<impl IntoResponse> {
    let ends = cs_model::Anchors { da: b.da.filter(|s| !s.is_empty()), a: b.a.filter(|s| !s.is_empty()) };
    blocking(move || st.core().link_ends(&actor, space, b.owner, &b.rel, b.target, &ends, b.view, b.replace)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The body of an unlink request: the two ends of the relation.
#[derive(Deserialize)]
struct UnlinkBody {
    /// One end of the relation.
    a: Uuid,
    /// The name of the relation to remove.
    rel: String,
    /// The other end.
    b: Uuid,
    /// The bookmark in `a`'s text where the link starts (none: a link without ends).
    #[serde(default)]
    capo_da: Option<String>,
    /// The bookmark in `b`'s text where the link arrives (none: a link without ends).
    #[serde(default)]
    capo_a: Option<String>,
}

/// Removes the link between `a` and `b` (from the file of `a`, or of `b` for a symmetric one
/// written there).
///
/// Calls [`cs_core::Core::unlink_ends`] on the blocking pool and answers `204 No Content`.
async fn unlink(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
    Json(b): Json<UnlinkBody>,
) -> ApiResult<impl IntoResponse> {
    let ends = cs_model::Anchors { da: b.capo_da.filter(|s| !s.is_empty()), a: b.capo_a.filter(|s| !s.is_empty()) };
    blocking(move || st.core().unlink_ends(&actor, space, b.a, &b.rel, b.b, &ends)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The body of an apply-ops request: the operations to apply to an object.
#[derive(Deserialize)]
struct OpsBody {
    /// The object the operations edit.
    object: Uuid,
    /// The ordered list of [`Op`] operations.
    ops: Vec<Op>,
}

/// Applies a list of operations to an object.
///
/// Sends the ordered [`Op`] list to [`cs_core::Core::apply_ops`] on the blocking pool and
/// returns the resulting object view.
async fn apply_ops(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
    Json(body): Json<OpsBody>,
) -> ApiResult<impl IntoResponse> {
    Ok(Json(blocking(move || st.core().apply_ops(&actor, space, body.object, body.ops)).await?))
}

/// The query of a search request.
#[derive(Deserialize)]
struct SearchQuery {
    /// The text to search for.
    q: String,
    /// Maximum number of results ([`default_limit`] when omitted).
    #[serde(default = "default_limit")]
    limit: usize,
}

/// The default search limit, used by [`SearchQuery`] when no `limit` is given.
fn default_limit() -> usize {
    30
}

/// Searches a space for the given query.
///
/// A blank query is rejected with 400 (`web-ricerca-vuota`); otherwise the space is searched
/// with [`cs_core::Core::search`] on the blocking pool, limited to at most `limit` results.
async fn search(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
    Query(q): Query<SearchQuery>,
) -> ApiResult<impl IntoResponse> {
    if q.q.trim().is_empty() {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-ricerca-vuota")));
    }
    Ok(Json(blocking(move || st.core().search(&actor, space, &q.q, q.limit)).await?))
}

/// Resolves the id a reference points to: an object, or a block.
///
/// Returns the object, the block (if it was one) and the current title
/// ([`cs_core::Core::resolve`]), which the editor shows as the text of the reference.
async fn resolve(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
) -> ApiResult<impl IntoResponse> {
    Ok(Json(blocking(move || st.core().resolve(&actor, space, id)).await?))
}

// --- commenti -------------------------------------------------------------------

/// Creates a comment anchored to a block of the space.
///
/// Uses the [`NewComment`] body ([`cs_core::Core::create_comment`]) on the blocking pool and
/// answers `201 Created` with the comment view.
async fn create_comment(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
    Json(req): Json<NewComment>,
) -> ApiResult<impl IntoResponse> {
    let view = blocking(move || st.core().create_comment(&actor, space, req)).await?;
    Ok((StatusCode::CREATED, Json(view)))
}

/// The comments of an object, in the order of the document's blocks.
///
/// Loads the comments of the object ([`cs_core::Core::comments_for_object`]) and enriches each
/// with two extra fields: `mio` (whether the comment belongs to the caller) and `autore_nome`
/// (the display name of the author), which the editor uses for in-text suggestions.
async fn object_comments(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
) -> ApiResult<impl IntoResponse> {
    let st2 = st.clone();
    let me = actor.user;
    let views = blocking(move || st2.core().comments_for_object(&actor, space, id)).await?;
    // Con il nome dell'autore e se è di chi chiede, per l'editor (suggerimenti nel testo).
    let out: Vec<serde_json::Value> = views
        .into_iter()
        .map(|v| {
            let name = v.info.author.map(|a| crate::history::display_name(&st, a));
            let mut j = serde_json::to_value(&v).unwrap_or_default();
            j["mio"] = (v.info.author == Some(me)).into();
            if let Some(n) = name {
                j["autore_nome"] = n.into();
            }
            j
        })
        .collect();
    Ok(Json(out))
}

/// The comments anchored to a block.
///
/// Returns the comments of one block ([`cs_core::Core::comments_for_block`]) as JSON.
async fn block_comments(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, block)): Path<(Uuid, Uuid)>,
) -> ApiResult<impl IntoResponse> {
    Ok(Json(blocking(move || st.core().comments_for_block(&actor, space, block)).await?))
}

/// The body of a set-comment-status request.
#[derive(Deserialize)]
struct StatusBody {
    /// The new status: `aperto` or `risolto`.
    stato: String,
}

/// Changes the status of a comment (`aperto` / `risolto`).
///
/// Calls [`cs_core::Core::set_comment_status`] on the blocking pool and returns the updated
/// comment view.
async fn set_comment_status(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, cid)): Path<(Uuid, Uuid)>,
    Json(body): Json<StatusBody>,
) -> ApiResult<impl IntoResponse> {
    Ok(Json(blocking(move || st.core().set_comment_status(&actor, space, cid, &body.stato)).await?))
}

/// Permanently deletes a comment and its replies.
///
/// Removes the comment with all its replies ([`cs_core::Core::delete_comment`]) and answers
/// `204 No Content`.
async fn delete_comment(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, cid)): Path<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    blocking(move || st.core().delete_comment(&actor, space, cid)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The query of a schema request.
#[derive(Deserialize)]
struct SchemaQuery {
    /// The space whose schema to return (that of its owner); the caller's own when omitted.
    #[serde(default)]
    space: Option<Uuid>,
}

/// The effective schema: types, fields, relations (with the level of each) and the loading
/// warnings. With `?space=` the one of the space (of its owner), otherwise the one of the user.
///
/// For a requested space the caller must be able to read it, or the answer is 403
/// ([`cs_core::CoreError::Forbidden`]); without `space`, the schema of the caller's own user
/// is returned.
async fn schema(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Query(q): Query<SchemaQuery>,
) -> ApiResult<Json<serde_json::Value>> {
    let core = st.core();
    let schema = match q.space {
        Some(space) if core.can_read(&actor, space) => core.schema_for(space),
        Some(_) => return Err(ApiError::from(cs_core::CoreError::Forbidden)),
        None => core.schema_of(actor.user),
    };
    Ok(Json(serde_json::to_value(&*schema).unwrap_or_default()))
}
