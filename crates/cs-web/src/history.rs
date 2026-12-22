//! Cronologia, versioni con nome, confronto, ripristino del testo e autori dei blocchi.
//! Tutto è di chi può modificare il documento (vedi `docs/revisione.md`).

use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use cs_core::{Actor, RevisionInfo, TextDiff};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::routes::blocking;
use crate::{ApiError, AppState};

/// A convenient alias for the handlers' result type (an [`ApiError`] on the error side).
type ApiResult<T> = Result<T, ApiError>;

/// The axum router for the history, versions and suggestions endpoints.
///
/// All routes live under `/api/spaces/{space}/objects/{id}` (or `/api/spaces/{space}` for the
/// bulk suggestions) and require the actor to be able to edit the document; proposing
/// and clearing the history have rules of their own, checked in the core.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/spaces/{space}/objects/{id}/history", get(list))
        .route("/api/spaces/{space}/objects/{id}/history/versions", post(save_version))
        .route("/api/spaces/{space}/objects/{id}/history/uso", get(usage))
        .route("/api/spaces/{space}/objects/{id}/history/elimina", post(clear))
        .route("/api/spaces/{space}/objects/{id}/history/{rev}", get(revision).patch(rename_version).delete(delete_version))
        .route("/api/spaces/{space}/objects/{id}/history/{rev}/diff", get(diff))
        .route("/api/spaces/{space}/objects/{id}/history/{rev}/restore", post(restore))
        .route("/api/spaces/{space}/objects/{id}/authors", get(authors))
        .route("/api/spaces/{space}/objects/{id}/suggestions", post(suggest))
        .route("/api/spaces/{space}/objects/{id}/suggestions/accept-all", post(accept_all))
        .route("/api/spaces/{space}/objects/{id}/suggestions/reject-all", post(reject_all))
        .route("/api/spaces/{space}/suggestions/{sid}/accept", post(accept))
        .route("/api/spaces/{space}/suggestions/{sid}/reject", post(reject))
}

/// A user name to display: the localized "You" for whoever uses the app (the local user or the
/// linked account), otherwise the name of the other person in the shared spaces
/// (`crate::persone`).
pub(crate) fn display_name(st: &AppState, id: Uuid) -> String {
    crate::persone::nome(st, id).unwrap_or_else(|| cs_i18n::tr!("you"))
}

/// A person shown in a revision's author list: id and display name.
#[derive(Serialize)]
struct Person {
    /// The account id (the signer's, for revisions born before the app linked up).
    id: Uuid,
    /// The name as it should be shown.
    name: String,
}

/// A revision as returned by the API: the [`RevisionInfo`] plus display names and signatures.
#[derive(Serialize)]
struct RevisionOut {
    /// The revision itself (its fields are flattened into the JSON).
    #[serde(flatten)]
    info: RevisionInfo,
    /// The authors of the revision, with display names.
    people: Vec<Person>,
    /// For a revision that arrived from another computer: who signed it (`firme.rs`).
    /// `verificata` is true when the signature is valid and from one of the revision's people.
    #[serde(skip_serializing_if = "Option::is_none")]
    firma: Option<Value>,
}

/// Decorates a [`RevisionInfo`] with display names and, for synced revisions, signature data.
///
/// For a revision that arrived from another computer, looks up in the sync state (`sync`) who signed it
/// (`firma`), verified when the signer is one of the revision's authors (or the revision is
/// local and the sender signed it). Revisions from before the app linked up get the sender as
/// their author.
fn revision_out(st: &AppState, sync: Option<&crate::sincro::SpaceState>, object: Uuid, info: RevisionInfo) -> RevisionOut {
    let signed = sync.filter(|_| info.da.is_some()).and_then(|s| s.voci.get(&format!("history/{object}/{}.json", info.rev)));
    let signer = signed.and_then(|e| e.firmato);
    // Una revisione nata su un'app non ancora collegata (autore: l'utente implicito) è di chi
    // l'ha poi mandata e firmata.
    let local_only = !info.by.is_empty() && info.by.iter().all(Uuid::is_nil);
    let people = info
        .by
        .iter()
        .map(|&id| {
            let id = if id.is_nil() { signer.unwrap_or(id) } else { id };
            Person { id, name: display_name(st, id) }
        })
        .collect();
    let firma = signed.map(|e| {
        let verificata = e.firmato.is_some_and(|u| info.by.contains(&u) || local_only);
        json!({ "verificata": verificata, "nome": e.firmato.map(|u| display_name(st, u)) })
    });
    RevisionOut { info, people, firma }
}

/// The answer of `GET .../history`: the revisions and the context to show them.
#[derive(Serialize)]
struct HistoryOut {
    /// The revisions of the object, most recent first.
    revisions: Vec<RevisionOut>,
    /// Words changed beyond which an automatic revision is created, for the current text.
    threshold: u64,
    /// The name of this computer (when the app is linked to a server): revisions born
    /// elsewhere say where they come from.
    #[serde(skip_serializing_if = "Option::is_none")]
    dispositivo: Option<String>,
}

/// `GET .../history`: the revisions with people, the auto-revision threshold and this device.
async fn list(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<HistoryOut>> {
    let st2 = st.clone();
    let (revs, words) = blocking(move || {
        let revs = st2.core().history(&actor, space, id)?;
        let words = st2.core().get_object(&actor, space, id)?.object.stats.map(|s| s.words).unwrap_or(0);
        Ok((revs, words))
    })
    .await?;
    let sync = crate::sincro::load_state(&st.core(), space);
    Ok(Json(HistoryOut {
        revisions: revs.into_iter().map(|r| revision_out(&st, sync.as_ref(), id, r)).collect(),
        threshold: cs_core::threshold(words),
        dispositivo: st.core().device_name(),
    }))
}

/// One revision with the object as it was then.
#[derive(Serialize)]
struct RevisionView {
    /// The revision, with people and signature.
    revision: RevisionOut,
    /// The object as it was at that revision.
    object: cs_model::Object,
}

/// `GET .../history/{rev}`: one revision with its object as it was then.
async fn revision(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id, rev)): Path<(Uuid, Uuid, Uuid)>,
) -> ApiResult<Json<RevisionView>> {
    let st2 = st.clone();
    let (info, object) = blocking(move || st2.core().revision(&actor, space, id, rev)).await?;
    let sync = crate::sincro::load_state(&st.core(), space);
    Ok(Json(RevisionView { revision: revision_out(&st, sync.as_ref(), id, info), object }))
}

/// The query of `GET .../history/{rev}/diff`.
#[derive(Deserialize)]
struct DiffQuery {
    /// Another revision to compare against; without it, the current text.
    #[serde(default)]
    to: Option<Uuid>,
}

/// `GET .../history/{rev}/diff`: the text diff against another revision or the current text.
async fn diff(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id, rev)): Path<(Uuid, Uuid, Uuid)>,
    Query(q): Query<DiffQuery>,
) -> ApiResult<Json<TextDiff>> {
    Ok(Json(blocking(move || st.core().diff_revisions(&actor, space, id, rev, q.to)).await?))
}

/// The body of a version save or rename: a name and an optional note.
#[derive(Deserialize)]
struct VersionBody {
    /// The name of the version (or the new name, on rename).
    name: String,
    /// An optional note to store or update along with the name.
    #[serde(default)]
    note: Option<String>,
}

/// `POST .../history/versions`: saves the current text as a named version.
async fn save_version(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
    Json(b): Json<VersionBody>,
) -> ApiResult<Json<RevisionOut>> {
    let st2 = st.clone();
    let info = blocking(move || st2.core().save_version(&actor, space, id, &b.name, b.note.as_deref())).await?;
    Ok(Json(revision_out(&st, None, Uuid::nil(), info)))
}

/// `PATCH .../history/{rev}`: renames a version and/or changes its note.
async fn rename_version(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id, rev)): Path<(Uuid, Uuid, Uuid)>,
    Json(b): Json<VersionBody>,
) -> ApiResult<Json<RevisionOut>> {
    let st2 = st.clone();
    let info = blocking(move || st2.core().rename_version(&actor, space, id, rev, &b.name, b.note.as_deref())).await?;
    Ok(Json(revision_out(&st, None, Uuid::nil(), info)))
}

/// `DELETE .../history/{rev}`: deletes a named version.
async fn delete_version(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id, rev)): Path<(Uuid, Uuid, Uuid)>,
) -> ApiResult<axum::http::StatusCode> {
    blocking(move || st.core().delete_version(&actor, space, id, rev)).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// The object alone or with what it contains («Delete the history…»).
#[derive(Deserialize)]
struct Scope {
    /// Whether to include what the object contains.
    #[serde(default)]
    figli: bool,
}

/// What «Delete the history…» would delete: revisions and bytes here, revisions on the
/// server (if the space syncs), how many objects with a text the object contains.
async fn usage(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
    Query(q): Query<Scope>,
) -> ApiResult<Json<Value>> {
    let core = st.core();
    let u = blocking(move || core.history_usage(&actor, space, id, q.figli)).await?;
    let state = st.link.link().and_then(|l| crate::sincro::linked_state(&st.core(), space, &l));
    let objects: std::collections::HashSet<Uuid> = u.objects.iter().copied().collect();
    let server = state.as_ref().map(|s| crate::sincro::server_history_keys(s, &objects).len());
    Ok(Json(json!({
        "oggetti": u.objects.len(),
        "revisioni": u.revisions,
        "byte": u.bytes,
        "contenuti": u.contained,
        "sincronizzato": state.is_some(),
        "revisioni_server": server.unwrap_or(0),
    })))
}

/// The body of `POST .../history/elimina`.
#[derive(Deserialize)]
struct ClearBody {
    /// Where to delete: here, on the server, or both.
    dove: crate::sincro::DoveStoria,
    /// Whether to include what the object contains.
    #[serde(default)]
    figli: bool,
}

/// `POST .../history/elimina`: deletes the history of the object (and, with `figli`, of
/// what it contains) here, on the server, or both. Only for whoever manages the space. The
/// deletions on the server leave with the next round (woken at once).
async fn clear(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
    Json(b): Json<ClearBody>,
) -> ApiResult<Json<Value>> {
    use crate::sincro::DoveStoria;
    // Nessun giro di sincronizzazione nel mezzo: lo stato si cambia insieme ai file.
    let _giro = st.sincro.running.lock().await;
    let core = st.core();
    let state = st.link.link().and_then(|l| crate::sincro::linked_state(&core, space, &l));
    if b.dove != DoveStoria::Qui && state.is_none() {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-spazio-non-sincronizza")));
    }
    let (c, a) = (core.clone(), actor.clone());
    let scope = blocking(move || c.history_scope(&a, space, id, b.figli)).await?;
    let objects: std::collections::HashSet<Uuid> = scope.iter().copied().collect();
    // Le revisioni che ci sono qui (per tenerle solo qui).
    let mut local = Vec::new();
    for o in &scope {
        for r in core.revisions_for_sync(space, *o)? {
            local.push(format!("history/{o}/{}.json", r.rev));
        }
    }
    let freed = if b.dove == DoveStoria::Server {
        cs_core::HistoryUsage::default()
    } else {
        let (c, a) = (core.clone(), actor.clone());
        blocking(move || c.clear_history(&a, space, id, b.figli)).await?
    };
    let mut server = 0;
    if let Some(mut state) = state {
        if b.dove != DoveStoria::Qui {
            server = crate::sincro::server_history_keys(&state, &objects).len();
        }
        crate::sincro::detach_history(&mut state, &objects, &local, b.dove);
        crate::sincro::save_state_pub(&core, space, &state)?;
        st.sincro.wake();
    }
    tracing::info!(%space, oggetto = %id, dove = ?b.dove, revisioni = freed.revisions, server, "cronologia eliminata");
    Ok(Json(json!({ "revisioni": freed.revisions, "byte": freed.bytes, "revisioni_server": server })))
}

/// `POST .../history/{rev}/restore`: restores the text of a revision.
async fn restore(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id, rev)): Path<(Uuid, Uuid, Uuid)>,
) -> ApiResult<Json<cs_core::ObjectView>> {
    Ok(Json(blocking(move || st.core().restore_revision(&actor, space, id, rev)).await?))
}

/// The last author of a block: who, with name and when.
#[derive(Serialize)]
struct AuthorOut {
    /// The account (or person) that wrote the block.
    by: Uuid,
    /// The name to display.
    name: String,
    /// When the block was last written (RFC 3339, UTC).
    at: String,
}

/// The last author of every block, keyed by block id.
#[derive(Serialize)]
struct AuthorsOut {
    /// By block id (including the entries of lists).
    blocks: BTreeMap<Uuid, AuthorOut>,
}

/// `GET .../authors`: the last author of every block, with names.
async fn authors(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<AuthorsOut>> {
    let st2 = st.clone();
    let map = blocking(move || st2.core().block_authors(&actor, space, id)).await?;
    let blocks = map
        .into_iter()
        .map(|(bid, a)| (bid, AuthorOut { name: display_name(&st, a.by), by: a.by, at: a.at }))
        .collect();
    Ok(Json(AuthorsOut { blocks }))
}

// --- suggerimenti ------------------------------------------------------------------

/// The body of `POST .../suggestions`: the text-change proposals to store.
#[derive(Deserialize)]
struct SuggestBody {
    /// The proposals, each replacing (part of) a block.
    proposte: Vec<cs_core::NewProposal>,
}

/// The answer of `POST .../suggestions`: the ids of the stored suggestions.
#[derive(Serialize)]
struct SuggestOut {
    /// The suggestion ids, in the order they were sent.
    ids: Vec<Uuid>,
}

/// `POST .../suggestions`: stores text-change suggestions and returns their ids.
async fn suggest(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
    Json(b): Json<SuggestBody>,
) -> ApiResult<Json<SuggestOut>> {
    let ids = blocking(move || st.core().suggest(&actor, space, id, b.proposte)).await?;
    Ok(Json(SuggestOut { ids }))
}

/// The body of `POST .../suggestions/{sid}/accept`.
#[derive(Deserialize, Default)]
struct AcceptBody {
    /// The block merged by the app, when the text changed after the proposal.
    #[serde(default)]
    block: Option<cs_model::Block>,
    /// The fingerprint of the current block the merged version sits on.
    #[serde(default)]
    base: Option<cs_model::BlockHash>,
    /// Accept anyway, even if a field changed after the proposal.
    #[serde(default)]
    forza: bool,
}

/// `POST .../suggestions/{sid}/accept`: accepts a suggestion, merging the app-provided block.
async fn accept(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, sid)): Path<(Uuid, Uuid)>,
    body: Option<Json<AcceptBody>>,
) -> ApiResult<Json<cs_core::ObjectView>> {
    let b = body.map(|Json(b)| b).unwrap_or_default();
    Ok(Json(blocking(move || st.core().accept_suggestion(&actor, space, sid, b.block, b.base, b.forza)).await?))
}

/// `POST .../suggestions/{sid}/reject`: rejects a suggestion.
async fn reject(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, sid)): Path<(Uuid, Uuid)>,
) -> ApiResult<axum::http::StatusCode> {
    blocking(move || st.core().reject_suggestion(&actor, space, sid)).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// `POST .../suggestions/accept-all`: accepts every suggestion of an object.
async fn accept_all(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<cs_core::BulkOutcome>> {
    Ok(Json(blocking(move || st.core().decide_all(&actor, space, id, true)).await?))
}

/// `POST .../suggestions/reject-all`: rejects every suggestion of an object.
async fn reject_all(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<cs_core::BulkOutcome>> {
    Ok(Json(blocking(move || st.core().decide_all(&actor, space, id, false)).await?))
}
