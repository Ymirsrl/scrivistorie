//! Pacchetti Scrivistorie (vedi `cs_core::Package`): esportare in chiaro un elemento o uno
//! spazio nel formato JSON della piattaforma, e importarlo in un altro spazio.

use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use cs_core::{Actor, Package};
use serde::Deserialize;
use uuid::Uuid;

use crate::routes::blocking;
use crate::{ApiError, AppState};

/// Query parameters of the package export.
#[derive(Deserialize)]
pub(crate) struct ExportQuery {
    /// The object to export; without it, the whole space.
    object: Option<Uuid>,
    /// `tree` (with the children, the default) or `single`.
    scope: Option<String>,
}

/// Exports an object or a whole space as a platform JSON package for download.
///
/// Parses the scope: `tree` (or absent/empty) includes the descendants, `single` exports only
/// the object; any other value is a 400. The export runs on the blocking pool and the package
/// is returned as a JSON file whose name derives from the object or the space (extension
/// [`cs_core::PACKAGE_EXT`]), with the right `Content-Type` and `Content-Disposition`. The count of exported objects and images
/// is logged. Returns the package as the response body.
pub(crate) async fn export(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
    Query(q): Query<ExportQuery>,
) -> Result<Response, ApiError> {
    let descendants = match q.scope.as_deref() {
        None | Some("") | Some("tree") => true,
        Some("single") => false,
        Some(s) => return Err(ApiError::bad_request(cs_i18n::tr!("web-ambito-sconosciuto", s = s))),
    };
    let core = st.core();
    let package = blocking(move || core.export_package(&actor, space, q.object, descendants)).await?;
    let name = format!("{}.{}", package.file_stem(), cs_core::PACKAGE_EXT);
    let body = serde_json::to_vec_pretty(&package).map_err(|e| ApiError::bad_request(e.to_string()))?;
    tracing::info!(%space, oggetti = package.oggetti.len(), immagini = package.immagini.len(), "pacchetto esportato");
    Ok((
        [
            (header::CONTENT_TYPE, "application/json".to_owned()),
            (header::CONTENT_DISPOSITION, crate::export::content_disposition(&name)),
        ],
        body,
    )
        .into_response())
}

/// Query parameters of the package import.
#[derive(Deserialize)]
pub(crate) struct ImportQuery {
    /// Inside which element; without it, at the first level of the space.
    parent: Option<Uuid>,
}

/// Imports a platform JSON package into the space, returning the number of created objects.
///
/// The package comes as the JSON body; the import runs on the blocking pool, inside `parent`
/// (or at the first level when absent), and the response is `{"creati": <n>}` with the number
/// of objects created.
pub(crate) async fn import(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
    Query(q): Query<ImportQuery>,
    Json(package): Json<Package>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let core = st.core();
    let n = blocking(move || core.import_package(&actor, space, q.parent, package)).await?;
    Ok(Json(serde_json::json!({ "creati": n })))
}
