//! Categories and tags (for the whole folder): the API, the «Categories» sheet in the left
//! column, and the lists by category and by tag. See `cs_core::categories` for the domain
//! logic behind these routes.

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::routing::{get, patch};
use axum::{Extension, Json, Router};
use cs_core::{Actor, Category, CategoryPatch, CategoryView, GroupedObject, NewCategory, TagCount};
use serde::Deserialize;
use uuid::Uuid;

use crate::error::ApiError;

/// The result of the API handlers of this module.
type ApiResult<T> = Result<T, ApiError>;
use crate::routes::blocking;
use crate::ui::{category_paths, render, UiResult};
use crate::AppState;
#[allow(unused_imports)] // i filtri dei modelli (`t`, `ui_lang`…)
use crate::i18n::filters;

/// The categories and tags routes (API and UI): the `/api/categorie*` and `/api/tag*`
/// endpoints, the per-object tag routes and the `/ui/categorie*` pages.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/categorie", get(elenco).post(crea))
        .route("/api/categorie/{id}", patch(cambia).delete(elimina))
        .route("/api/categorie/{id}/oggetti", get(oggetti_categoria))
        .route("/api/tag", get(tag))
        .route("/api/tag/oggetti", get(oggetti_tag))
        .route("/api/spaces/{space}/objects/{id}/tag", get(tag_oggetto).post(cambia_tag))
        .route("/ui/categorie", get(scheda))
        .route("/ui/categorie/{id}", get(gruppo_categoria))
        .route("/ui/tag", get(gruppo_tag))
}

/// What the categories listing shows: the visible categories, and whether public ones can be
/// created (only administrators).
#[derive(serde::Serialize)]
struct Elenco {
    /// The visible categories.
    categorie: Vec<CategoryView>,
    /// Whether the caller is an administrator.
    amministratore: bool,
}

/// The visible categories and whether public ones can be created (administrators).
///
/// `GET /api/categorie`: returns the visible [`CategoryView`]s and the admin flag; the
/// query runs in a blocking thread.
async fn elenco(State(st): State<AppState>, Extension(actor): Extension<Actor>) -> ApiResult<Json<Elenco>> {
    let amministratore = actor.admin;
    let categorie = blocking(move || st.core().categories(&actor)).await?;
    Ok(Json(Elenco { categorie, amministratore }))
}

/// Creates a category.
///
/// `POST /api/categorie`: creates a category from the body and returns the created one.
async fn crea(State(st): State<AppState>, Extension(actor): Extension<Actor>, Json(n): Json<NewCategory>) -> ApiResult<Json<Category>> {
    Ok(Json(blocking(move || st.core().create_category(&actor, n)).await?))
}

/// Updates a category (patch).
///
/// `PATCH /api/categorie/{id}`: applies the patch and returns the updated category.
async fn cambia(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<Uuid>,
    Json(p): Json<CategoryPatch>,
) -> ApiResult<Json<Category>> {
    Ok(Json(blocking(move || st.core().update_category(&actor, id, p)).await?))
}

/// Deletes a category with its subcategories; returns how many categories were removed.
///
/// `DELETE /api/categorie/{id}`: deletes the category and answers `{ "eliminate": n }`
/// with how many categories it removed.
async fn elimina(State(st): State<AppState>, Extension(actor): Extension<Actor>, Path(id): Path<Uuid>) -> ApiResult<Json<serde_json::Value>> {
    let n = blocking(move || st.core().delete_category(&actor, id)).await?;
    Ok(Json(serde_json::json!({ "eliminate": n })))
}

/// The `oggetti_categoria` query: whether to also include the descendant categories' objects.
#[derive(Deserialize)]
struct SottoQuery {
    /// Also the objects of the categories inside (the descendants).
    #[serde(default)]
    sotto: bool,
}

/// The objects of a category (including those of its descendants when `sotto`).
///
/// `GET /api/categorie/{id}/oggetti`: returns the grouped objects, also from the
/// descendant categories when `sotto` is true.
async fn oggetti_categoria(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<Uuid>,
    Query(q): Query<SottoQuery>,
) -> ApiResult<Json<Vec<GroupedObject>>> {
    Ok(Json(blocking(move || st.core().category_objects(&actor, id, q.sotto)).await?))
}

/// The tags with their counts.
///
/// `GET /api/tag`: returns every tag with how many objects carry it.
async fn tag(State(st): State<AppState>, Extension(actor): Extension<Actor>) -> ApiResult<Json<Vec<TagCount>>> {
    Ok(Json(blocking(move || st.core().tags(&actor)).await?))
}

/// The personal tags of an object.
///
/// `GET /api/spaces/{space}/objects/{id}/tag`: returns the object's personal tags.
async fn tag_oggetto(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Vec<String>>> {
    Ok(Json(blocking(move || st.core().object_tags(&actor, space, id)).await?))
}

/// The personal tags to add and to remove.
#[derive(Deserialize)]
struct CambiaTag {
    /// Tags to add to the object.
    #[serde(default)]
    aggiungi: Vec<String>,
    /// Tags to remove from the object.
    #[serde(default)]
    togli: Vec<String>,
}

/// Adds and removes an object's personal tags; returns the result.
///
/// `POST /api/spaces/{space}/objects/{id}/tag`: applies the additions and removals and
/// returns the object's resulting tag list.
async fn cambia_tag(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
    Json(b): Json<CambiaTag>,
) -> ApiResult<Json<Vec<String>>> {
    Ok(Json(blocking(move || st.core().change_tags(&actor, space, id, &b.aggiungi, &b.togli)).await?))
}

/// The tag query: which tag the tag endpoints are asked about.
#[derive(Deserialize)]
struct TagQuery {
    /// The tag's name.
    tag: String,
}

/// The objects with the given tag.
///
/// `GET /api/tag/oggetti`: returns the grouped objects tagged with `q.tag`.
async fn oggetti_tag(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Query(q): Query<TagQuery>,
) -> ApiResult<Json<Vec<GroupedObject>>> {
    Ok(Json(blocking(move || st.core().tag_objects(&actor, &q.tag)).await?))
}

/// A row of the category tree in the sheet.
struct RigaCategoria {
    /// The category's id.
    id: Uuid,
    /// The category's name.
    nome: String,
    /// How deep it is in the tree.
    profondita: usize,
    /// Objects in the category and in the ones inside it.
    totale: usize,
    /// `sistema`, `pubblica` or `personale`.
    tipo: &'static str,
}

/// The «Categories» page template: the tree rows and the tag counts.
#[derive(Template)]
#[template(path = "categorie.html")]
struct Scheda {
    /// The categories, in tree order.
    righe: Vec<RigaCategoria>,
    /// The tags with how many objects use them.
    tags: Vec<TagCount>,
}

/// The "Categories" page: the category tree and the tags.
///
/// `GET /ui/categorie`: renders the sheet, one row per category with its depth, type and
/// object total (including the descendants'), plus the tag counts.
async fn scheda(State(st): State<AppState>, Extension(actor): Extension<Actor>) -> UiResult {
    let (cats, tags) = blocking(move || Ok((st.core().categories(&actor)?, st.core().tags(&actor)?))).await?;
    let plain: Vec<Category> = cats.iter().map(|v| v.category.clone()).collect();
    let righe = category_paths(&plain)
        .into_iter()
        .map(|(id, path, profondita)| {
            // Il totale con le discendenti: le righe che hanno questa nel percorso.
            let totale = sotto(&plain, id).iter().map(|x| cats.iter().find(|v| v.category.id == *x).map_or(0, |v| v.oggetti)).sum();
            let c = cats.iter().find(|v| v.category.id == id).expect("c'è");
            RigaCategoria {
                id,
                nome: path.rsplit(" › ").next().unwrap_or(&path).to_string(),
                profondita,
                totale,
                tipo: match c.category.tipo {
                    cs_core::CategoryKind::Sistema => "sistema",
                    cs_core::CategoryKind::Pubblica => "pubblica",
                    cs_core::CategoryKind::Personale => "personale",
                },
            }
        })
        .collect();
    render(Scheda { righe, tags })
}

/// A category and its descendants.
///
/// Starts from `id` and walks the `genitore` (parent) links breadth-first, collecting every
/// descendant; the result always contains `id` itself.
fn sotto(cats: &[Category], id: Uuid) -> Vec<Uuid> {
    let mut out = vec![id];
    let mut i = 0;
    while i < out.len() {
        let p = out[i];
        out.extend(cats.iter().filter(|c| c.genitore == Some(p)).map(|c| c.id));
        i += 1;
    }
    out
}

/// A group page template: a title and the grouped objects.
#[derive(Template)]
#[template(path = "gruppo.html")]
struct Gruppo {
    /// The heading: the category's path or `#tag`.
    titolo: String,
    /// The objects of the group.
    oggetti: Vec<GroupedObject>,
}

/// The page of a category and its objects.
///
/// `GET /ui/categorie/{id}`: renders the page with the category's full path as the title
/// and its objects (including the descendants').
async fn gruppo_categoria(State(st): State<AppState>, Extension(actor): Extension<Actor>, Path(id): Path<Uuid>) -> UiResult {
    let (nome, oggetti) = blocking(move || {
        let core = st.core();
        let cats = core.visible_categories(&actor)?;
        let nome = category_paths(&cats).into_iter().find(|p| p.0 == id).map(|p| p.1).unwrap_or_default();
        Ok((nome, core.category_objects(&actor, id, true)?))
    })
    .await?;
    render(Gruppo { titolo: nome, oggetti })
}

/// The page of a tag and its objects.
///
/// `GET /ui/tag?tag=…`: renders the page of the objects with the given tag, titled
/// `#<tag>` (trimmed, with any leading `#` dropped).
async fn gruppo_tag(State(st): State<AppState>, Extension(actor): Extension<Actor>, Query(q): Query<TagQuery>) -> UiResult {
    let t = q.tag.clone();
    let oggetti = blocking(move || st.core().tag_objects(&actor, &t)).await?;
    render(Gruppo { titolo: format!("#{}", q.tag.trim().trim_start_matches('#')), oggetti })
}
