//! The spell checker (docs/ortografia.md): the API over `cs_spell`.
//!
//! - `POST /api/spell/check` `{lang, texts}`: the wrong words of every text (UTF-16
//!   positions) and the dictionary used (`null`: none for that language);
//! - `POST /api/spell/suggest` `{lang, word}`: the suggestions;
//! - `GET /api/spell/words`, `POST /api/spell/words` `{word, add}`: the personal dictionary
//!   of whoever is signed in;
//! - `GET /api/spell/dictionaries`: the available dictionaries and the LibreOffice catalogue;
//! - `POST /api/spell/dictionaries/{name}/download`: downloads a catalogue dictionary into
//!   the app's folder; `DELETE /api/spell/dictionaries/{name}` removes it.
//!
//! Only in the app: the multi-person server has no editor, hence no spell checker.

use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Extension, Json, Router};
use cs_core::Actor;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{ApiError, AppState};

/// At most this many texts per request.
const MAX_TEXTS: usize = 2000;
/// At most this many bytes of text (UTF-8) in total per request.
const MAX_CHARS: usize = 2_000_000;

/// Builds the router for the spell-check API: check, suggest, personal words, and the
/// dictionary catalogue with download and removal.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/spell/check", post(check))
        .route("/api/spell/suggest", post(suggest))
        .route("/api/spell/words", get(words).post(set_word))
        .route("/api/spell/dictionaries", get(dictionaries))
        .route("/api/spell/dictionaries/{name}/download", post(download))
        .route("/api/spell/dictionaries/{name}", delete(remove))
}

/// Wraps a displayable error into an internal `ApiError` (code `internal`).
fn internal(e: impl std::fmt::Display) -> ApiError {
    ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string())
}

/// Body of `POST /api/spell/check`: the language and the texts to check.
#[derive(Deserialize)]
struct CheckBody {
    /// The language tag of the texts.
    lang: String,
    /// The texts, one per block or field.
    texts: Vec<String>,
}

/// Spell-checks the given texts for a language, rejecting requests with more than
/// [`MAX_TEXTS`] texts or more than [`MAX_CHARS`] bytes in total. The check runs on the
/// blocking pool and returns every text's wrong words with their UTF-16 positions.
async fn check(State(st): State<AppState>, Extension(actor): Extension<Actor>, Json(b): Json<CheckBody>) -> Result<Json<cs_spell::Checked>, ApiError> {
    if b.texts.len() > MAX_TEXTS || b.texts.iter().map(String::len).sum::<usize>() > MAX_CHARS {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-spell-too-much")));
    }
    let spell = st.spell.clone();
    let res = cs_i18n::spawn_blocking(move || spell.check(actor.user, &b.lang, &b.texts)).await.map_err(internal)?;
    Ok(Json(res))
}

/// Body of `POST /api/spell/suggest`: the language and the word to give suggestions for.
#[derive(Deserialize)]
struct SuggestBody {
    /// The language tag.
    lang: String,
    /// The misspelled word.
    word: String,
}

/// Returns up to 8 spelling suggestions for a word, or an empty list when the word is longer
/// than 60 characters (where suggestions would be meaningless). Runs on the blocking pool.
async fn suggest(State(st): State<AppState>, Json(b): Json<SuggestBody>) -> Result<Json<Value>, ApiError> {
    if b.word.chars().count() > 60 {
        return Ok(Json(json!({ "suggestions": [] })));
    }
    let spell = st.spell.clone();
    let s = cs_i18n::spawn_blocking(move || spell.suggest(&b.lang, &b.word, 8)).await.map_err(internal)?;
    Ok(Json(json!({ "suggestions": s })))
}

/// `GET /api/spell/words`: returns the caller's personal dictionary words.
async fn words(State(st): State<AppState>, Extension(actor): Extension<Actor>) -> Json<Value> {
    let w: Vec<String> = st.spell.personal(actor.user).iter().cloned().collect();
    Json(json!({ "words": w }))
}

/// Body of `POST /api/spell/words`: the word and whether to add (true) or remove (false) it.
#[derive(Deserialize)]
struct WordBody {
    /// The word.
    word: String,
    /// `true` (the default) adds it, `false` removes it.
    #[serde(default = "yes")]
    add: bool,
}

/// Serde default for `WordBody::add`: always true.
fn yes() -> bool {
    true
}

/// Adds or removes a word from the caller's personal dictionary, returning `204` on success.
/// An invalid word is rejected with a bad request; other failures become internal errors.
async fn set_word(State(st): State<AppState>, Extension(actor): Extension<Actor>, Json(b): Json<WordBody>) -> Result<StatusCode, ApiError> {
    st.spell.set_word(actor.user, &b.word, b.add).map_err(|e| match e.kind() {
        std::io::ErrorKind::InvalidInput => ApiError::bad_request(cs_i18n::tr!("web-spell-bad-word")),
        _ => internal(e),
    })?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/spell/dictionaries`: the installed dictionaries (with their source) and every
/// catalogue entry of LibreOffice marked as installed or not, plus the app's dictionary
/// folder.
async fn dictionaries(State(st): State<AppState>) -> Json<Value> {
    let available = st.spell.available();
    let catalogue: Vec<Value> = cs_spell::LIBREOFFICE
        .iter()
        .map(|d| {
            let installed = available.iter().find(|a| a.name == d.name).map(|a| a.source);
            json!({ "name": d.name, "label": d.label, "installed": installed })
        })
        .collect();
    Json(json!({
        "available": available,
        "catalogue": catalogue,
        "dir": st.spell.dir().to_string_lossy(),
    }))
}

/// Where dictionaries are downloaded from: the LibreOffice repository, or the
/// `SCRIVISTORIE_DIZIONARI_URL` environment variable override (used in tests).
fn download_base() -> String {
    std::env::var("SCRIVISTORIE_DIZIONARI_URL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| cs_spell::LIBREOFFICE_BASE.to_owned())
}

/// Downloads a URL with the given client, erroring on a non-success status or a payload
/// larger than 50 MiB. Returns the raw bytes.
async fn fetch(http: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
    let r = http.get(url).send().await.map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        return Err(format!("{url}: {}", r.status()));
    }
    let bytes = r.bytes().await.map_err(|e| e.to_string())?;
    if bytes.len() > 50 * 1024 * 1024 {
        return Err(format!("{url}: troppo grande"));
    }
    Ok(bytes.to_vec())
}

/// `POST /api/spell/dictionaries/{name}/download`: fetches the `.aff` and `.dic` files of a
/// catalogue entry (with a 120 s timeout) and installs them, returning the installed name.
/// Unknown names are `404`; network failures `502 download_failed`; dictionaries the engine
/// cannot use `422 bad_dictionary`.
async fn download(State(st): State<AppState>, Path(name): Path<String>) -> Result<Json<Value>, ApiError> {
    let Some(entry) = cs_spell::LIBREOFFICE.iter().find(|d| d.name == name) else {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-spell-unknown-dictionary", name = name)));
    };
    let http = reqwest::Client::builder().timeout(Duration::from_secs(120)).build().map_err(internal)?;
    let base = download_base();
    let failed = |e: String| ApiError::new(StatusCode::BAD_GATEWAY, "download_failed", cs_i18n::tr!("web-spell-download-failed", e = e));
    let aff = fetch(&http, &format!("{base}{}.aff", entry.path)).await.map_err(failed)?;
    let dic = fetch(&http, &format!("{base}{}.dic", entry.path)).await.map_err(failed)?;
    let spell = st.spell.clone();
    let n = entry.name;
    cs_i18n::spawn_blocking(move || spell.install(n, &aff, &dic))
        .await
        .map_err(internal)?
        .map_err(|e| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "bad_dictionary", cs_i18n::tr!("web-spell-download-failed", e = e)))?;
    Ok(Json(json!({ "installed": entry.name })))
}

/// `DELETE /api/spell/dictionaries/{name}`: uninstalls the dictionary from the app's folder,
/// returning `204`. An unknown name is a bad request.
async fn remove(State(st): State<AppState>, Path(name): Path<String>) -> Result<StatusCode, ApiError> {
    st.spell.uninstall(&name).map_err(ApiError::bad_request)?;
    Ok(StatusCode::NO_CONTENT)
}
