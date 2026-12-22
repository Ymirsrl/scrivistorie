//! Export: `GET /api/spaces/{s}/objects/{id}/export` returns the file to download.
//!
//! All parameters are optional:
//! - `format`: `md` (default), `docx`, `odt`, `epub`, `html`, `tex` (LaTeX), `typ` (Typst) or `pdf`;
//! - `template`: key of the layout template for Typst and PDF (default `romanzo-a5`);
//! - `scope`: `single` only the object, `tree` (default) the object with all its descendants;
//! - `metadata`: `1` for the metadata at the top (title in the metadata, chapters from the
//!   first level);
//! - `section_titles`: `0` to drop the child sections' titles;
//! - `untitled`: types without a title, comma separated (default `scena`; empty for none);
//! - `exclude`: types not to export, comma separated: those objects are removed together
//!   with all their descendants (for example `appunto` in a story collection);
//! - `toc`: `0` to skip the index (default: present, when there are at least two titled
//!   sections and the format allows it);
//! - `split`: `1` for one file per direct child (plus one for the root's own text, when it
//!   has one), collected in a zip archive with an index file first;
//! - `rev`: id of a revision in the history, exported instead of the current text (only the
//!   element, without descendants).
//!
//! Images: DOCX, ODT, EPUB and PDF embed them. HTML, Markdown, LaTeX and Typst link them: when
//! the exported text contains any, the result is a zip with the file(s) and the `images/`
//! folder, even for a single object.

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use cs_core::Actor;
use cs_export::pdf::Engine;
use cs_export::template::{self, Template};
use cs_export::report::{Misura, Resoconto};
use cs_export::{ExportDoc, Format, ImageData, Options};
use serde::Deserialize;
use uuid::Uuid;

use crate::routes::blocking;
use crate::{ApiError, AppState};

/// Where the layout templates live, and the lazy Typst engine: prepared on first use, and
/// again when the fonts in the `caratteri/` folder change.
pub struct ExportConfig {
    /// The folder with the Typst templates (`modelli/`).
    pub templates_dir: PathBuf,
    /// Whether system fonts are also used, besides the bundled ones and those in the folder.
    system_fonts: bool,
    /// The compiled Typst engine (fonts loaded), or `None` until first needed or after a
    /// font change.
    engine: RwLock<Option<Arc<Engine>>>,
}

impl ExportConfig {
    /// Creates the config for the templates in `templates_dir`. With `system_fonts` set,
    /// besides the bundled fonts and those in `modelli/caratteri` the system-installed
    /// fonts are also used. The engine starts unloaded.
    pub fn new(templates_dir: PathBuf, system_fonts: bool) -> ExportConfig {
        ExportConfig { templates_dir, system_fonts, engine: RwLock::new(None) }
    }

    /// The Typst engine, loading it (and the fonts) on the first call, which takes a
    /// moment. The result is shared: later calls return the same `Arc`. When the fonts
    /// changed (see [`ExportConfig::reload_fonts`]), the next call rebuilds it.
    pub fn engine(&self) -> Arc<Engine> {
        if let Some(e) = self.engine.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
            return Arc::clone(e);
        }
        let mut slot = self.engine.write().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = slot.as_ref() {
            return Arc::clone(e);
        }
        let started = std::time::Instant::now();
        let engine = Arc::new(Engine::new(&[self.templates_dir.join(template::FONTS_DIR)], self.system_fonts));
        tracing::info!(famiglie = engine.font_count(), ms = started.elapsed().as_millis() as u64, "motore Typst pronto");
        *slot = Some(Arc::clone(&engine));
        engine
    }

    /// Fonts have changed: the engine reloads at the next compilation.
    ///
    /// Drops the cached engine, so the next [`ExportConfig::engine`] call rebuilds it from
    /// the current `caratteri/` folder (takes a moment).
    pub fn reload_fonts(&self) {
        *self.engine.write().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// `GET /api/export/templates`: the available templates.
///
/// Lists the templates in the templates folder (or the built-ins), read in a blocking
/// thread; a failed read becomes an internal error.
pub(crate) async fn templates(State(st): State<AppState>) -> Result<Json<Vec<Template>>, ApiError> {
    let dir = st.export().templates_dir.clone();
    let list = cs_i18n::spawn_blocking(move || template::list(&dir))
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?;
    Ok(Json(list))
}

/// A type present among the descendants of the object to export.
#[derive(serde::Serialize)]
pub(crate) struct TypeCount {
    /// The type key.
    #[serde(rename = "type")]
    type_key: String,
    /// The type's label (translated).
    label: String,
    /// How many descendants have this type.
    count: usize,
}

/// `GET /api/spaces/{s}/objects/{id}/export/types`: the types among the object's descendants,
/// in the order they're read, with how many objects each has. The dialog uses them to choose
/// which types get their title printed. The root doesn't count: its title is always printed.
///
/// Requires only reading permission on the object; the object walk runs in a blocking thread.
pub(crate) async fn export_types(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Vec<TypeCount>>, ApiError> {
    let schema = st.core().schema_for(space);
    let objects = blocking(move || st.core().collect(&actor, space, id, true)).await?;
    let mut out: Vec<TypeCount> = Vec::new();
    for (_, o) in objects.into_iter().skip(1) {
        match out.iter_mut().find(|t| t.type_key == o.type_key) {
            Some(t) => t.count += 1,
            None => out.push(TypeCount {
                label: schema.type_label(&o.type_key).to_owned(),
                type_key: o.type_key,
                count: 1,
            }),
        }
    }
    Ok(Json(out))
}

/// The export query parameters: all optional strings, parsed per-format (see the module
/// docs for what each means).
#[derive(Deserialize)]
pub(crate) struct ExportQuery {
    /// `md` (default), `docx`, `odt`, `epub`, `html`, `tex`, `typ` or `pdf`.
    #[serde(default)]
    format: Option<String>,
    /// Key of the layout template (Typst and PDF only).
    #[serde(default)]
    template: Option<String>,
    /// `single` (only the object) or `tree` (default, with descendants).
    #[serde(default)]
    scope: Option<String>,
    /// `1` to put the metadata at the top.
    #[serde(default)]
    metadata: Option<String>,
    /// `0` to drop the child sections' titles.
    #[serde(default)]
    section_titles: Option<String>,
    /// Comma-separated types without a title (default `scena`; empty for none).
    #[serde(default)]
    untitled: Option<String>,
    /// Comma-separated types to leave out, together with their descendants.
    #[serde(default)]
    exclude: Option<String>,
    /// `0` to skip the index.
    #[serde(default)]
    toc: Option<String>,
    /// `1` for one file per direct child, in a zip.
    #[serde(default)]
    split: Option<String>,
    /// A history revision instead of the current text (only the element, without
    /// descendants).
    #[serde(default)]
    rev: Option<uuid::Uuid>,
}

/// Parses a boolean query value; on a missing value returns `default`.
///
/// `"1"`, `"true"`, `"on"`, `"sì"` and `"si"` are true; any other value is false.
fn flag(v: &Option<String>, default: bool) -> bool {
    match v.as_deref() {
        None => default,
        Some(s) => matches!(s, "1" | "true" | "on" | "sì" | "si"),
    }
}

/// `GET /api/spaces/{s}/objects/{id}/export`: builds the export document and returns it
/// with the right content type and download headers.
///
/// Parses the format, scope and options from the query (unknown format/scope/template is a
/// bad request), builds the document with `build_doc`, renders it — PDF through the Typst
/// engine — and returns the response with `Content-Type`, `Content-Disposition` and, when
/// present, the `x-resoconto` report header. `split` produces a zip with one file per part
/// plus the index file first; linked images are collected in a single `images/` folder.
pub(crate) async fn export(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
    Query(q): Query<ExportQuery>,
) -> Result<Response, ApiError> {
    let format = match q.format.as_deref() {
        None | Some("") => Format::Markdown,
        Some(f) => {
            Format::from_key(f).ok_or_else(|| ApiError::bad_request(cs_i18n::tr!("web-formato-sconosciuto", f = f)))?
        }
    };
    let rev = q.rev;
    let descendants = rev.is_none() && match q.scope.as_deref() {
        None | Some("") | Some("tree") => true,
        Some("single") => false,
        Some(s) => return Err(ApiError::bad_request(cs_i18n::tr!("web-ambito-sconosciuto", s = s))),
    };
    let defaults = Options::default();
    let options = Options {
        metadata: flag(&q.metadata, defaults.metadata),
        section_titles: flag(&q.section_titles, defaults.section_titles),
        untitled_types: match &q.untitled {
            None => defaults.untitled_types,
            Some(s) => s.split(',').map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned).collect(),
        },
        toc: flag(&q.toc, true),
    };
    let split = flag(&q.split, false) && descendants;
    let tpl = if format.uses_template() {
        let key = q.template.as_deref().filter(|k| !k.is_empty()).unwrap_or(template::DEFAULT_KEY).to_owned();
        let dir = st.export().templates_dir.clone();
        let found = cs_i18n::spawn_blocking(move || template::load(&dir, &key).ok_or(key)).await.ok();
        match found {
            Some(Ok(t)) => Some(t),
            Some(Err(key)) => return Err(ApiError::bad_request(cs_i18n::tr!("web-modello-sconosciuto", key = key))),
            None => {
                return Err(ApiError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal",
                    cs_i18n::tr!("web-lettura-modello"),
                ))
            }
        }
    } else {
        None
    };
    let exclude: Vec<String> = q
        .exclude
        .as_deref()
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect();
    let doc = build_doc(&st, actor, space, id, descendants, rev, exclude).await?;
    let linked = cs_export::links_images(format) && doc.has_images();
    let source = tpl.as_ref().map_or("", |t| t.source.as_str()).to_owned();
    let tpl_name = tpl.as_ref().map_or(String::new(), |t| t.name.clone());
    let parts = if split { doc.split() } else { vec![doc.clone()] };
    let mut report = Resoconto::default();
    let (name, mime, bytes) = if parts.len() > 1 {
        // Un file per parte, numerati nell'ordine di lettura, in un archivio zip.
        let width = parts.len().to_string().len();
        let mut files = Vec::with_capacity(parts.len() + 1);
        for (i, part) in parts.iter().enumerate() {
            let (bytes, r) = render(&st, part, format, &options, &source, &tpl_name).await?;
            report.extend(r);
            files.push((format!("{:0width$} - {}", i + 1, part.file_name(format)), bytes));
        }
        // Per primo, il file indice: le parti con il collegamento al loro file.
        let entries: Vec<(String, String)> =
            parts.iter().zip(&files).map(|(p, (name, _))| (p.title().to_owned(), name.clone())).collect();
        let index = cs_export::index_doc(doc.title(), &entries, &doc.lang);
        let index_options = Options { toc: false, metadata: false, ..options.clone() };
        let (bytes, _) = render(&st, &index, format, &index_options, &source, &tpl_name).await?;
        files.insert(0, (format!("{:0width$} - Indice.{}", 0, format.extension()), bytes));
        // Una sola cartella `images/` per tutte le parti.
        if linked {
            files.extend(doc.linked_images(format));
        }
        (format!("{}.zip", doc.file_stem()), "application/zip".to_owned(), zip(files).await?)
    } else if linked {
        // Il file con accanto la cartella delle immagini che collega.
        let (bytes, r) = render(&st, &doc, format, &options, &source, &tpl_name).await?;
        report = r;
        let mut files = vec![(doc.file_name(format), bytes)];
        files.extend(doc.linked_images(format));
        (format!("{}.zip", doc.file_stem()), "application/zip".to_owned(), zip(files).await?)
    } else {
        let (bytes, r) = render(&st, &doc, format, &options, &source, &tpl_name).await?;
        report = r;
        (doc.file_name(format), format.mime().to_owned(), bytes)
    };
    let mut resp =
        ([(header::CONTENT_TYPE, mime), (header::CONTENT_DISPOSITION, content_disposition(&name))], bytes).into_response();
    if let Some((k, v)) = report_header(&report) {
        if let Ok(v) = axum::http::HeaderValue::from_str(&v) {
            resp.headers_mut().insert(k, v);
        }
    }
    Ok(resp)
}

/// The document to export: the element (with its descendants if `descendants`) or one of its
/// revisions, without the excluded types, with story dates written as they're read.
///
/// Requires the space to be exportable (a received space without that permission — phase
/// 10.8). Removes the block dates, renders the story dates through the calendars' names,
/// embeds the images read from media, and sets the root's language (inherited when not
/// stated). Runs in a blocking thread.
pub(crate) async fn build_doc(
    st: &AppState,
    actor: Actor,
    space: Uuid,
    id: Uuid,
    descendants: bool,
    rev: Option<Uuid>,
    exclude: Vec<String>,
) -> Result<ExportDoc, ApiError> {
    // Uno spazio ricevuto senza il permesso di esportare (fase 10.8).
    st.core().require_exportable(space)?;
    let core = st.core();
    blocking(move || {
        let objects = match rev {
            Some(rev) => vec![(0, core.revision(&actor, space, id, rev)?.1)],
            None => core.collect(&actor, space, id, descendants)?,
        };
        let schema = core.schema_for(space);
        // Le date della storia si esportano come si leggono, con i nomi del calendario; le date
        // dei paragrafi restano fuori.
        let calendars = core.calendars(space).unwrap_or_default();
        let objects = objects
            .into_iter()
            .map(|(d, mut o)| {
                o.fields.remove(cs_core::BLOCK_DATES_FIELD);
                let fam = core.default_family(&calendars, o.id);
                let keys: Vec<String> = o
                    .fields
                    .keys()
                    .filter(|k| cs_core::calendario::story_date_label(schema.type_def(&o.type_key), k).is_some())
                    .cloned()
                    .collect();
                for k in keys {
                    if let Some(text) = o.fields.get(&k).and_then(|v| calendars.show_value(v, fam)) {
                        o.fields.insert(k, serde_json::Value::from(text));
                    }
                }
                (d, o)
            })
            .collect();
        Ok(ExportDoc::with_schema(cs_export::exclude_types(objects, &exclude), &schema, |src| {
            let (kind, bytes) = core.read_media_src(&actor, space, src)?;
            let (width, height) = cs_core::media_dimensions(&bytes, kind).unzip();
            Some(ImageData { ext: kind.extension().to_owned(), bytes, width, height })
        })
        // Se la radice non indica la sua lingua, quella ereditata dagli antenati.
        .with_lang(&core.language_of(space, id).ok().flatten().map(|l| l.tag).unwrap_or_default()))
    })
    .await
}

/// Zips the files in a blocking thread, to keep compressed bytes out of the async runtime.
async fn zip(files: Vec<(String, Vec<u8>)>) -> Result<Vec<u8>, ApiError> {
    cs_i18n::spawn_blocking(move || cs_export::zip_files(&files))
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))
}

/// A document in one format; PDF is compiled from the Typst output. With the file, the
/// report: missing images and, for PDF, image resolution and template warnings.
///
/// Renders `doc` directly when the format is supported without Typst; otherwise converts it
/// to Typst source and compiles it with the engine (in a blocking thread). The output's
/// `misure` and warnings extend the report. Errors become a 422 with the located message.
async fn render(
    st: &AppState,
    doc: &ExportDoc,
    format: Format,
    options: &Options,
    source: &str,
    tpl_name: &str,
) -> Result<(Vec<u8>, Resoconto), ApiError> {
    let mut report = doc.resoconto();
    if let Some(bytes) = cs_export::export(doc, format, options, source) {
        return Ok((bytes, report));
    }
    let typ = cs_export::to_typst(doc, options, source);
    let export = st.export();
    let name = tpl_name.to_owned();
    let template_lines = source.trim_end().lines().count();
    let images = doc.images.clone();
    let compiled = cs_i18n::spawn_blocking(move || export.engine().compile_full(&typ, &images))
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
        .map_err(|e| {
            let msgs: Vec<String> = e.messages.iter().map(|m| locate(m, &name, template_lines)).collect();
            ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "typst",
                cs_i18n::tr!("web-pdf-non-puo-comporre", v0 = msgs.join("; ")),
            )
        })?;
    let misure: Vec<Misura> =
        compiled.placed.iter().map(|p| Misura { path: p.path.clone(), page: p.page, dpi: p.dpi() }).collect();
    report.extend(doc.resolution_report(&misure));
    let warnings: Vec<String> = compiled.warnings.iter().map(|m| locate(m, tpl_name, template_lines)).collect();
    report.extend(cs_export::report::template_warnings(&warnings));
    Ok((compiled.pdf, report))
}

/// The report in a response header: JSON encoded as a URL (headers only allow ASCII).
///
/// Returns the `x-resoconto` header key and the percent-encoded JSON of a non-empty
/// report, or `None` when the report is empty.
pub(crate) fn report_header(report: &Resoconto) -> Option<(&'static str, String)> {
    if report.is_empty() {
        return None;
    }
    let json = serde_json::to_string(report).ok()?;
    Some(("x-resoconto", percent_encode(&json)))
}

/// Percent-encodes a string for a header value: alphanumerics and `-_.~` stay as they are,
/// every other byte becomes `%XX`.
fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Refers the line of a Typst error to the template or the content: the compiled source is
/// the template followed by the content.
///
/// Parses a `riga N: messaggio` error and, when `N` falls within the template's lines,
/// reports it as a template line; otherwise it means the content used something the
/// template doesn't define. Non-parsable messages pass through unchanged.
pub(crate) fn locate(message: &str, template_name: &str, template_lines: usize) -> String {
    let parsed = message
        .strip_prefix("riga ")
        .and_then(|rest| rest.split_once(": "))
        .and_then(|(n, msg)| n.parse::<usize>().ok().map(|n| (n, msg)));
    match parsed {
        Some((n, msg)) if n <= template_lines => cs_i18n::tr!("web-modello-riga", template_name = template_name, n = n, msg = msg),
        // Il contenuto è generato dall'app: un errore lì di solito vuol dire che il modello
        // non definisce ciò che il contenuto usa.
        Some((_, msg)) => cs_i18n::tr!("web-modello-deve-definire-documento-titolo", msg = msg, template_name = template_name),
        None => message.to_owned(),
    }
}

/// `attachment` with an ASCII name for old clients and the real name in UTF-8 (RFC 6266).
///
/// Builds the `Content-Disposition` header value: an ASCII-only fallback filename
/// (characters outside printable ASCII, plus `"` and `\`, become `_`) followed by
/// `filename*=UTF-8''…` with the true, percent-encoded name.
pub(crate) fn content_disposition(name: &str) -> String {
    let ascii: String = name
        .chars()
        .map(|c| if c.is_ascii_graphic() && c != '"' && c != '\\' || c == ' ' { c } else { '_' })
        .collect();
    let mut encoded = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            encoded.push(b as char);
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}

#[cfg(test)]
mod tests {
    /// `content_disposition` keeps an ASCII fallback name and the real one in UTF-8.
    #[test]
    fn nome_del_file_nell_intestazione() {
        assert_eq!(
            super::content_disposition("Città \"vecchia\".md"),
            "attachment; filename=\"Citt_ _vecchia_.md\"; filename*=UTF-8''Citt%C3%A0%20%22vecchia%22.md"
        );
    }
}
