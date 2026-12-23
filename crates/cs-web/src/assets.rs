//! File statici dell'interfaccia, incorporati nel binario: l'app funziona offline
//! e non dipende da file accanto all'eseguibile. Si rigenerano con `npm run build`
//! nella cartella `web/`.

use axum::extract::Path;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};

/// The JavaScript bundle of the interface, embedded at compile time.
#[cfg(feature = "app")]
const APP_JS: &str = include_str!("../../../web/dist/app.js");
/// The stylesheet of the interface, embedded at compile time.
const APP_CSS: &str = include_str!("../../../web/dist/app.css");
/// The htmx library, embedded at compile time.
#[cfg(feature = "app")]
const HTMX_JS: &str = include_str!("../../../web/dist/htmx.min.js");
/// The captcha script, embedded at compile time.
const CAPTCHA_JS: &str = include_str!("../../../web/dist/captcha.js");
/// Il pacchetto delle pagine dell'account sul server (`web/src/account-pagina.js`): senza editor.
const ACCOUNT_JS: &str = include_str!("../../../web/dist/account.js");
/// The logo (29 November 2026): the favicon. The icons of the native app come from the same
/// file (`crates/cs-app/icons/`, with `cargo tauri icon`).
const LOGO_SVG: &str = include_str!("../../../web/logo.svg");

/// JavaScript, con la codifica.
const JS: &str = "text/javascript; charset=utf-8";

/// Risponde con un file incorporato e il suo tipo, senza cache; 404 se manca.
fn file(trovato: Option<(&'static str, &'static str)>) -> Response {
    let Some((body, mime)) = trovato else {
        return StatusCode::NOT_FOUND.into_response();
    };
    ([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "no-cache")], body).into_response()
}

/// I file comuni all'app e al server: lo stile e il logo.
fn comune(name: &str) -> Option<(&'static str, &'static str)> {
    match name {
        "app.css" => Some((APP_CSS, "text/css; charset=utf-8")),
        "logo.svg" => Some((LOGO_SVG, "image/svg+xml")),
        _ => None,
    }
}

/// I file statici dell'app: l'interfaccia con l'editor.
#[cfg(feature = "app")]
pub(crate) async fn serve(Path(name): Path<String>) -> Response {
    file(match name.as_str() {
        "app.js" => Some((APP_JS, JS)),
        "htmx.min.js" => Some((HTMX_JS, JS)),
        n => comune(n),
    })
}

/// I file statici di `scrivistorie-server`: solo quelli delle pagine dell'account.
pub(crate) async fn serve_account(Path(name): Path<String>) -> Response {
    file(match name.as_str() {
        "account.js" => Some((ACCOUNT_JS, JS)),
        "captcha.js" => Some((CAPTCHA_JS, JS)),
        n => comune(n),
    })
}
