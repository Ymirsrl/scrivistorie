//! File statici dell'interfaccia, incorporati nel binario: l'app funziona offline
//! e non dipende da file accanto all'eseguibile. Si rigenerano con `npm run build`
//! nella cartella `web/`.

use axum::extract::Path;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};

/// The JavaScript bundle of the interface, embedded at compile time.
const APP_JS: &str = include_str!("../../../web/dist/app.js");
/// The stylesheet of the interface, embedded at compile time.
const APP_CSS: &str = include_str!("../../../web/dist/app.css");
/// The htmx library, embedded at compile time.
const HTMX_JS: &str = include_str!("../../../web/dist/htmx.min.js");
/// The captcha script, embedded at compile time.
const CAPTCHA_JS: &str = include_str!("../../../web/dist/captcha.js");
/// The logo (29 November 2026): the favicon. The icons of the native app come from the same
/// file (`crates/cs-app/icons/`, with `cargo tauri icon`).
const LOGO_SVG: &str = include_str!("../../../web/logo.svg");

/// Serves an embedded static file by name, with its content type; 404 for unknown names.
///
/// Maps a request path segment to one of the embedded assets and answers with the right
/// `Content-Type` and no caching. Unknown names (or a missing file, e.g. a directory request)
/// answer 404.
pub(crate) async fn serve(Path(file): Path<String>) -> Response {
    let (body, mime) = match file.as_str() {
        "app.js" => (APP_JS, "text/javascript; charset=utf-8"),
        "app.css" => (APP_CSS, "text/css; charset=utf-8"),
        "htmx.min.js" => (HTMX_JS, "text/javascript; charset=utf-8"),
        "captcha.js" => (CAPTCHA_JS, "text/javascript; charset=utf-8"),
        "logo.svg" => (LOGO_SVG, "image/svg+xml"),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    ([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "no-cache")], body).into_response()
}
