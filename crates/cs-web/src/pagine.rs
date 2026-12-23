//! Le pagine HTML: da un modello askama alla risposta. Comune all'app e al server.

use askama::Template;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};

use crate::ApiError;

/// La risposta di una pagina o di un frammento HTML.
pub(crate) type UiResult = Result<Response, ApiError>;

/// Renders a template into an HTML response, converting a template failure into a 500
/// `ApiError` labeled `"template"`.
pub(crate) fn render(t: impl Template) -> UiResult {
    let html = t
        .render()
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "template", e.to_string()))?;
    Ok(Html(html).into_response())
}
