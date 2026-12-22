//! I modelli di impaginazione dall'app: crearli, modificarli, provarli, eliminarli, e i
//! caratteri della cartella `modelli/caratteri/` (vedi `docs/esportazione.md`, «Modelli
//! dall'app»).
//!
//! I modelli sono file `.typ` nella cartella dei modelli e si rileggono a ogni esportazione:
//! niente da ricaricare. I caratteri invece li carica il motore Typst: aggiungendone o
//! togliendone uno, il motore si prepara di nuovo alla prossima composizione.
//!
//! Ci sono solo nell'app (il server non ha più l'editor). Le modifiche chiedono un
//! amministratore, e nell'app chi la usa lo è sempre.

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::{Extension, Json};
use cs_core::Actor;
use cs_export::template::{self, Template};
use cs_export::{ExportDoc, Options};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::export::{build_doc, locate};
use crate::{ApiError, AppState};

/// The maximum number of preview pages.
const MAX_PREVIEW_PAGES: usize = 12;
/// The maximum size of a font file.
const MAX_FONT_BYTES: usize = 40 * 1024 * 1024;

/// Returns an error unless the actor is an administrator.
///
/// The templates are served only by the app, where the user is always an administrator: the
/// check is a safeguard. The error is `FORBIDDEN`.
fn require_admin(actor: &Actor) -> Result<(), ApiError> {
    if actor.admin {
        Ok(())
    } else {
        Err(ApiError::new(StatusCode::FORBIDDEN, "forbidden", cs_i18n::tr!("web-modelli-li-cambia-amministratore")))
    }
}

/// An internal-server-error [`ApiError`] from a displayable message.
///
/// Keeps the message readable for the client under the `internal` error key.
fn internal(e: impl std::fmt::Display) -> ApiError {
    ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string())
}

/// Runs a blocking I/O closure off the async runtime, mapping errors to HTTP responses.
///
/// The mapping: `NotFound` → 404, `PermissionDenied` → 409 `builtin`, `InvalidInput` → 400,
/// anything else → 500. A panic inside the closure becomes a 500 as well (via `spawn_blocking`).
async fn io<T: Send + 'static>(f: impl FnOnce() -> std::io::Result<T> + Send + 'static) -> Result<T, ApiError> {
    cs_i18n::spawn_blocking(f).await.map_err(internal)?.map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => ApiError::new(StatusCode::NOT_FOUND, "not_found", e.to_string()),
        std::io::ErrorKind::PermissionDenied => ApiError::new(StatusCode::CONFLICT, "builtin", e.to_string()),
        std::io::ErrorKind::InvalidInput => ApiError::bad_request(e.to_string()),
        _ => internal(e),
    })
}

/// A template with its source code.
///
/// Sent to the app so it can show or edit the source; the [`Template`] fields are flattened
/// into the JSON, with `source` next to them.
#[derive(Serialize)]
pub(crate) struct TemplateFull {
    /// The parsed template (its public fields are flattened into the JSON).
    #[serde(flatten)]
    template: Template,
    /// The raw Typst source code.
    source: String,
}

/// Adds the source to a template loaded from disk.
impl From<Template> for TemplateFull {
    /// Wraps a template together with its source code.
    fn from(t: Template) -> Self {
        TemplateFull { source: t.source.clone(), template: t }
    }
}

/// `GET /api/export/templates/{key}`: the template with its source.
///
/// Reads the template from disk (no caching: re-read at every export) and wraps it in a
/// [`TemplateFull`]; 404 when the template does not exist.
pub(crate) async fn get_template(State(st): State<AppState>, Path(key): Path<String>) -> Result<Json<TemplateFull>, ApiError> {
    let dir = st.export().templates_dir.clone();
    let t = io(move || template::load(&dir, &key).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, cs_i18n::tr!("web-modello-sconosciuto", key = key)))).await?;
    Ok(Json(t.into()))
}

/// The body of `PUT /api/export/templates/{key}`.
#[derive(Deserialize)]
pub(crate) struct SaveBody {
    /// The template name (goes in the header lines).
    name: String,
    /// An optional short description.
    #[serde(default)]
    description: String,
    /// The Typst source code to save.
    source: String,
}

/// The result of a template save: the template, and whether it composes with the example.
#[derive(Serialize)]
pub(crate) struct Saved {
    /// The template as saved, with its source.
    template: TemplateFull,
    /// Errors of the trial composition (the template is saved anyway).
    errors: Vec<String>,
    /// Warnings of the trial composition.
    warnings: Vec<String>,
}

/// Tries a template by composing the example document: errors and warnings, line-referenced.
///
/// Composes the sample objects with `t`'s source in a spawned blocking task; the Typst errors
/// and warnings are located to source lines via [`crate::export::locate`]. The template gets
/// saved even when the composition fails — the errors come back in the response.
async fn check(st: &AppState, t: &Template) -> (Vec<String>, Vec<String>) {
    let doc = ExportDoc::new(template::sample_objects());
    let typ = cs_export::to_typst(&doc, &Options { toc: true, ..Options::default() }, &t.source);
    let export = st.export();
    let lines = t.source.trim_end().lines().count();
    let name = t.name.clone();
    let res = cs_i18n::spawn_blocking(move || export.engine().preview(&typ, &doc.images, 0)).await;
    match res {
        Ok(Ok(p)) => (Vec::new(), p.warnings.iter().map(|m| locate(m, &name, lines)).collect()),
        Ok(Err(e)) => (e.messages.iter().map(|m| locate(m, &name, lines)).collect(), Vec::new()),
        Err(e) => (vec![e.to_string()], Vec::new()),
    }
}

/// `PUT /api/export/templates/{key}` `{name, description, source}`: saves the template (name
/// and description go in the header lines) and tries it.
///
/// Writes the source (with the header rebuilt) to disk and immediately composes the example
/// document with [`check`]; the saved template is returned together with any errors or warnings.
pub(crate) async fn save_template(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(key): Path<String>,
    Json(body): Json<SaveBody>,
) -> Result<Json<Saved>, ApiError> {
    require_admin(&actor)?;
    if !template::valid_key(&key) {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-nome-modello-non-valido")));
    }
    if body.name.trim().is_empty() {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-dai-nome-modello")));
    }
    let source = template::with_header(&body.source, body.name.trim(), body.description.trim());
    let dir = st.export().templates_dir.clone();
    let (d, k, s) = (dir.clone(), key.clone(), source.clone());
    io(move || template::save(&d, &k, &s)).await?;
    let t = Template::parse(&key, source);
    let (errors, warnings) = check(&st, &t).await;
    tracing::info!(modello = %key, errori = errors.len(), "modello salvato");
    Ok(Json(Saved { template: t.into(), errors, warnings }))
}

/// The body of `POST /api/export/templates`.
#[derive(Deserialize)]
pub(crate) struct CreateBody {
    /// The name of the new template (the key derives from it).
    name: String,
    /// An optional description.
    #[serde(default)]
    description: String,
    /// The template to start from (default: the built-in default).
    #[serde(default)]
    from: Option<String>,
}

/// `POST /api/export/templates` `{name, description, from}`: a new template, a copy of
/// another one; the key derives from the name.
///
/// Copies the source of the `from` template (the built-in default when omitted), rebuilds the
/// header with the new name and description, picks an unused key from the name and saves it.
pub(crate) async fn create_template(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Json(body): Json<CreateBody>,
) -> Result<(StatusCode, Json<TemplateFull>), ApiError> {
    require_admin(&actor)?;
    let name = body.name.trim().to_owned();
    if name.is_empty() {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-dai-nome-modello")));
    }
    let dir = st.export().templates_dir.clone();
    let from = body.from.filter(|k| !k.is_empty()).unwrap_or_else(|| template::DEFAULT_KEY.to_owned());
    let description = body.description.trim().to_owned();
    let t = io(move || {
        let base = template::load(&dir, &from)
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, cs_i18n::tr!("web-modello-sconosciuto-2", from = from)))?;
        let key = template::new_key(&dir, &name);
        let source = template::with_header(&base.source, &name, &description);
        template::save(&dir, &key, &source)?;
        Ok(Template::parse(&key, source))
    })
    .await?;
    tracing::info!(modello = %t.key, "modello creato");
    Ok((StatusCode::CREATED, Json(t.into())))
}

/// `DELETE /api/export/templates/{key}`: deletes a template (not one shipped with the app).
///
/// The built-in templates are refused (see [`template::delete`]); returns 204 on success.
pub(crate) async fn delete_template(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(key): Path<String>,
) -> Result<StatusCode, ApiError> {
    require_admin(&actor)?;
    let dir = st.export().templates_dir.clone();
    io(move || template::delete(&dir, &key)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/export/templates/{key}/ripristina`: restores a template shipped with the app.
///
/// Replaces the user-edited template on disk with the built-in one and returns it with source.
pub(crate) async fn restore_template(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(key): Path<String>,
) -> Result<Json<TemplateFull>, ApiError> {
    require_admin(&actor)?;
    let dir = st.export().templates_dir.clone();
    let t = io(move || template::restore(&dir, &key)).await?;
    Ok(Json(t.into()))
}

/// The body of `POST /api/export/anteprima`.
#[derive(Deserialize)]
pub(crate) struct PreviewBody {
    /// The Typst source to compose (not saved).
    source: String,
    /// The name, for the error messages.
    #[serde(default)]
    name: String,
    /// An element to compose instead of the example document (with its children).
    #[serde(default)]
    space: Option<Uuid>,
    /// The object inside `space` to compose.
    #[serde(default)]
    object: Option<Uuid>,
    /// The number of first pages to render.
    #[serde(default)]
    pages: Option<usize>,
}

/// The result of a preview: the first pages and the composition outcome.
#[derive(Serialize)]
pub(crate) struct PreviewOut {
    /// The first pages, as SVG.
    pages: Vec<String>,
    /// The number of pages of the whole document.
    total: usize,
    /// Composition errors, line-referenced (an empty list when it worked).
    errors: Vec<String>,
    /// Composition warnings, line-referenced.
    warnings: Vec<String>,
}

/// `POST /api/export/anteprima` `{source, name, space?, object?, pages?}`: composes the
/// example document (or an element with its children) with un-saved source and returns the
/// first pages as SVG. Composition errors are not a request error: they come back in `errors`.
pub(crate) async fn preview(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Json(body): Json<PreviewBody>,
) -> Result<Json<PreviewOut>, ApiError> {
    let doc = match (body.space, body.object) {
        (Some(space), Some(id)) => build_doc(&st, actor, space, id, true, None, Vec::new()).await?,
        _ => ExportDoc::new(template::sample_objects()),
    };
    let typ = cs_export::to_typst(&doc, &Options { toc: true, ..Options::default() }, &body.source);
    let pages = body.pages.unwrap_or(6).clamp(1, MAX_PREVIEW_PAGES);
    let lines = body.source.trim_end().lines().count();
    let name = if body.name.trim().is_empty() { cs_i18n::tr!("web-senza-nome") } else { body.name.trim().to_owned() };
    let export = st.export();
    let res = cs_i18n::spawn_blocking(move || export.engine().preview(&typ, &doc.images, pages)).await.map_err(internal)?;
    Ok(Json(match res {
        Ok(p) => PreviewOut { pages: p.pages, total: p.total, errors: Vec::new(), warnings: p.warnings.iter().map(|m| locate(m, &name, lines)).collect() },
        Err(e) => PreviewOut { pages: Vec::new(), total: 0, errors: e.messages.iter().map(|m| locate(m, &name, lines)).collect(), warnings: Vec::new() },
    }))
}

/// A font file in the `caratteri/` folder.
#[derive(Serialize)]
pub(crate) struct FontFile {
    /// The file name.
    name: String,
    /// The file size in bytes.
    size: u64,
}

/// The fonts known to the engine and the files in the fonts folder.
#[derive(Serialize)]
pub(crate) struct Fonts {
    /// The families the templates can use (embedded, system and from the folder).
    families: Vec<String>,
    /// The files in the `caratteri/` folder.
    files: Vec<FontFile>,
}

/// The font families available and the files in the fonts folder, computed now.
///
/// Runs in a spawned blocking task: lists the `caratteri/` folder and asks the Typst engine
/// which families it knows (embedded, system and from the folder). Errors map via [`internal`].
async fn fonts_now(st: &AppState) -> Result<Fonts, ApiError> {
    let export = st.export();
    cs_i18n::spawn_blocking(move || {
        let files = template::font_files(&export.templates_dir)?;
        Ok::<_, std::io::Error>(Fonts {
            families: export.engine().families(),
            files: files.into_iter().map(|(name, size)| FontFile { name, size }).collect(),
        })
    })
    .await
    .map_err(internal)?
    .map_err(internal)
}

/// `GET /api/export/caratteri`: the available families and the files in the folder.
///
/// Both are computed at request time, so a change on disk shows up immediately.
pub(crate) async fn fonts(State(st): State<AppState>) -> Result<Json<Fonts>, ApiError> {
    Ok(Json(fonts_now(&st).await?))
}

/// `POST /api/export/caratteri` (the file in the body, the name in `X-File-Name`): adds a
/// font file (TTF, OTF, TTC) to the folder and reloads the engine.
///
/// The name is percent-decoded from the header and validated; the bytes must parse as a font
/// (checked before saving) and fit in [`MAX_FONT_BYTES`]. Returns the updated [`Fonts`].
pub(crate) async fn add_font(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Json<Fonts>, ApiError> {
    require_admin(&actor)?;
    let raw = headers.get("x-file-name").and_then(|v| v.to_str().ok()).unwrap_or("");
    let name = percent_decode(raw);
    let name = name.rsplit(['/', '\\']).next().unwrap_or("").trim().to_owned();
    if !template::valid_font_name(&name) {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-serve-file-caratteri-ttf-otf")));
    }
    if bytes.is_empty() || bytes.len() > MAX_FONT_BYTES {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-file-vuoto-troppo-grande-massimo")));
    }
    // Un file che Typst non legge come carattere non entra nella cartella.
    let data = bytes.to_vec();
    let ok = cs_i18n::spawn_blocking({
        let data = data.clone();
        move || cs_export::pdf::font_names(&data)
    })
    .await
    .map_err(internal)?;
    if ok.is_empty() {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-non-sembra-file-caratteri", name = name)));
    }
    let dir = st.export().templates_dir.join(template::FONTS_DIR);
    io(move || {
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join(&name), &data)
    })
    .await?;
    st.export().reload_fonts();
    Ok(Json(fonts_now(&st).await?))
}

/// `DELETE /api/export/caratteri/{name}`: removes a font file.
///
/// The name is validated, the file removed from the folder and the engine reloaded; returns
/// the updated [`Fonts`].
pub(crate) async fn delete_font(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(name): Path<String>,
) -> Result<Json<Fonts>, ApiError> {
    require_admin(&actor)?;
    if !template::valid_font_name(&name) {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-nome-file-non-valido")));
    }
    let path = st.export().templates_dir.join(template::FONTS_DIR).join(&name);
    io(move || std::fs::remove_file(path)).await?;
    st.export().reload_fonts();
    Ok(Json(fonts_now(&st).await?))
}

/// Decodes `%XX` percent escapes (used for file names in headers).
///
/// A triple with two valid hex digits becomes the byte; everything else stays literal. The
/// result is UTF-8-lossy (invalid bytes become U+FFFD).
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = s.get(i + 1..i + 3).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit())).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::percent_decode;

    /// Escapes are decoded; what is not an escape stays, also next to multi-byte characters.
    #[test]
    fn decodifica_dei_nomi() {
        assert_eq!(percent_decode("perch%C3%A9.ttf"), "perché.ttf");
        assert_eq!(percent_decode("%+f%zz%4"), "%+f%zz%4");
        assert_eq!(percent_decode("%aé%é1"), "%aé%é1");
    }
}
