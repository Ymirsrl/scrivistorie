//! The synchronization APIs (`/api/sync`, only `scrivistorie-server`): see
//! `docs/sincronizzazione.md` and `cs_sync`. The server keeps envelopes; the caller is the
//! person of the device's API key (or of the session).

use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use base64::Engine as _;
use cs_core::Actor;
use cs_sync::{Ruolo, SyncError, SyncStore};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{ApiError, AppState};

/// A batch (send, download) is at most this large: 64 MiB of clear data.
pub const MAX_LOTTO: usize = 64 * 1024 * 1024;

/// At most this many bytes of files in one `scarica` answer (21 dicembre 2026; prima valeva
/// [`MAX_LOTTO`]): the answer is held in memory in base64, twice, on the server and on the
/// phone that reads it. A single bigger file still goes, alone.
pub const MAX_RISPOSTA: usize = 16 * 1024 * 1024;
/// The longest long-poll wait, in seconds.
const MAX_ATTESA: u64 = 60;

/// The sync router with all `/api/sync` routes and the lot-size body limit.
///
/// Mounts the status, spaces, files, members, ownership-transfer and keyring (portachiavi,
/// public keys) routes, and caps the request body at the base64-expanded [`MAX_LOTTO`].
/// Requests with a large body go through a few at a time ([`crate::grandi::limita`]).
pub(crate) fn router(state: AppState) -> Router<AppState> {
    Router::new()
        .route("/api/sync/stato", get(stato))
        .route("/api/sync/spazi", post(crea_spazio))
        .route("/api/sync/spazi/{id}", axum::routing::delete(elimina_spazio))
        .route("/api/sync/spazi/{id}/modifiche", get(modifiche))
        .route("/api/sync/spazi/{id}/file", get(leggi).put(scrivi).delete(elimina))
        .route("/api/sync/spazi/{id}/invia", post(invia))
        .route("/api/sync/spazi/{id}/scarica", post(scarica))
        .route("/api/sync/spazi/{id}/membri", get(membri))
        .route("/api/sync/spazi/{id}/membri/{utente}", put(imposta_membro).delete(togli_membro))
        .route("/api/sync/spazi/{id}/cessione", put(offri_cessione).delete(annulla_cessione))
        .route("/api/sync/spazi/{id}/cessione/accetta", post(accetta_cessione))
        .route("/api/sync/spazi/{id}/cessioni/{oggetto}", put(offri_cessione_doc).delete(annulla_cessione_doc))
        .route("/api/sync/spazi/{id}/cessioni/{oggetto}/accetta", post(accetta_cessione_doc))
        .route("/api/sync/portachiavi", get(portachiavi).put(scrivi_portachiavi))
        .route("/api/sync/chiave-pubblica", put(pubblica_chiave))
        .route("/api/sync/chiavi/{utente}", get(chiave_pubblica))
        .route("/api/sync/chiave-firma", put(pubblica_chiave_firma))
        .route("/api/sync/chiavi/{utente}/firma", get(chiave_firma))
        .route("/api/sync/persone/{nome}", get(persona))
        // Base64 e JSON intorno al lotto.
        .layer(DefaultBodyLimit::max(MAX_LOTTO * 4 / 3 + 1024 * 1024))
        // Revisione EN 1.1: il posto si prende prima di leggere il corpo.
        .layer(axum::middleware::from_fn_with_state(state, crate::grandi::limita))
}

/// Converts a sync-store error into an API error with the matching status and message.
impl From<SyncError> for ApiError {
    /// Maps each `SyncError` variant to the corresponding `ApiError`.
    ///
    /// `NonTrovato`→404 `not_found`; `Vietato`→403 `forbidden`; `Conflitto`→409 `conflict` with
    /// the conflicting revision in `details`; `Rifiutato`→422 `rejected`; `Quota`→507 `quota`;
    /// `TroppoGrande`→413 `too_large`; `Db`/`Io`→500 `internal`, logged and reported with a
    /// generic message so that internal paths are not leaked.
    fn from(e: SyncError) -> Self {
        let message = e.to_string();
        match e {
            SyncError::NonTrovato(_) => ApiError::new(StatusCode::NOT_FOUND, "not_found", message),
            SyncError::Vietato(_) => ApiError::new(StatusCode::FORBIDDEN, "forbidden", message),
            SyncError::Conflitto(rev) => {
                let mut e = ApiError::new(StatusCode::CONFLICT, "conflict", message);
                e.details = vec![rev.to_string()];
                e
            }
            SyncError::Rifiutato(_) => ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "rejected", message),
            SyncError::Quota { .. } => ApiError::new(StatusCode::INSUFFICIENT_STORAGE, "quota", message),
            SyncError::TroppoGrande(_) => ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", message),
            SyncError::Db(_) | SyncError::Io(_) => {
                tracing::error!("sincronizzazione: {message}");
                ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", cs_i18n::tr!("web-errore-dell-archivio-sincronizzazione"))
            }
        }
    }
}

/// The app's sync store, or a `NotFound` API error when this server has no sync.
///
/// `AppState::sync` is `None` in the app, and in a server started without the archive.
fn store(st: &AppState) -> Result<Arc<SyncStore>, ApiError> {
    st.sync
        .clone()
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "no_sync", cs_i18n::tr!("web-questo-server-non-ha-sincronizzazione")))
}

/// Calls the archive off the request thread.
async fn run<T: Send + 'static>(
    st: &AppState,
    f: impl FnOnce(&SyncStore) -> cs_sync::Result<T> + Send + 'static,
) -> Result<T, ApiError> {
    let s = store(st)?;
    cs_i18n::spawn_blocking(move || f(&s))
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
        .map_err(ApiError::from)
}

/// Waits (at most `secs`) for the server's counter to pass `dopo`.
///
/// Used for long polling. `secs` is clamped to [`MAX_ATTESA`]; `0` returns immediately. The
/// timeout is not an error: the caller re-checks itself.
async fn wait_after(st: &AppState, dopo: u64, secs: u64) -> Result<(), ApiError> {
    if secs == 0 {
        return Ok(());
    }
    let mut rx = store(st)?.subscribe();
    let _ = tokio::time::timeout(Duration::from_secs(secs.min(MAX_ATTESA)), rx.wait_for(|s| *s > dopo)).await;
    Ok(())
}

/// Decodes a base64 string, or returns a `bad_request` API error.
fn b64d(s: &str) -> Result<Vec<u8>, ApiError> {
    base64::engine::general_purpose::STANDARD.decode(s).map_err(|_| ApiError::bad_request(cs_i18n::tr!("web-dati-non-base64")))
}

/// Encodes bytes to standard base64.
fn b64e(v: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(v)
}

// --- stato e spazi ---------------------------------------------------------------------

/// Query parameters of `GET /api/sync/stato`.
#[derive(Deserialize)]
struct StatoQuery {
    /// Wait until the server's counter passes this value (long polling).
    dopo: Option<u64>,
    /// How long to wait at most, in seconds (`0`: answer right away).
    #[serde(default)]
    attesa: u64,
}

/// `GET /api/sync/stato`: the user's sync state, enriched with the people's names.
///
/// When `dopo` is given, long-polls first ([`wait_after`]). The store's state is then enriched
/// with the usernames of each space's owner and of the people involved in ongoing ownership
/// transfers, and a `persone` object lists the usernames and display names of the members
/// of the user's spaces and of those who received documents of them.
async fn stato(State(st): State<AppState>, Extension(a): Extension<Actor>, Query(q): Query<StatoQuery>) -> Result<Json<Value>, ApiError> {
    if let Some(dopo) = q.dopo {
        wait_after(&st, dopo, q.attesa).await?;
    }
    let user = a.user;
    let s = run(&st, move |s| s.stato(user)).await?;
    let mut v = serde_json::to_value(s).unwrap_or_default();
    // Chi ha condiviso uno spazio con noi: il suo nome utente.
    if let (Some(users), Some(spazi)) = (st.users.as_ref(), v["spazi"].as_array_mut()) {
        for x in spazi {
            let owner = x["proprietario"].as_str().and_then(|o| o.parse::<Uuid>().ok());
            x["proprietario_nome"] = json!(owner.and_then(|o| users.get(o)).map(|u| u.username));
            // Una cessione in corso: i nomi di chi cede e di chi riceve.
            for who in ["da", "a"] {
                let id = x["cessione"][who].as_str().and_then(|o| o.parse::<Uuid>().ok());
                if let Some(u) = id.and_then(|o| users.get(o)) {
                    x["cessione"][format!("{who}_nome")] = json!(u.username);
                }
                if let Some(list) = x["cessioni_documenti"].as_array_mut() {
                    for c in list {
                        let id = c[who].as_str().and_then(|o| o.parse::<Uuid>().ok());
                        if let Some(u) = id.and_then(|o| users.get(o)) {
                            c[format!("{who}_nome")] = json!(u.username);
                        }
                    }
                }
            }
        }
    }
    // Le persone degli spazi dell'account (proprietari e membri), con il nome: l'app le
    // mostra come autori delle modifiche e dei commenti.
    if let Some(users) = st.users.clone() {
        let spazi: Vec<Uuid> = v["spazi"].as_array().into_iter().flatten().filter_map(|x| x["id"].as_str()?.parse().ok()).collect();
        let persone = run(&st, move |s| {
            let mut ids = std::collections::BTreeSet::new();
            for sp in spazi {
                ids.extend(s.membri(user, sp)?.into_iter().map(|m| m.utente));
                ids.extend(s.condivisi(user, sp)?.into_iter().map(|m| m.utente));
            }
            Ok(ids)
        })
        .await?;
        let map: serde_json::Map<String, Value> = persone
            .into_iter()
            .filter_map(|id| users.get(id).map(|u| (id.to_string(), json!({ "username": u.username, "nome": u.name }))))
            .collect();
        v["persone"] = Value::Object(map);
    }
    Ok(Json(v))
}

/// The body of `POST /api/sync/spazi`.
#[derive(Deserialize)]
struct NewSpace {
    /// The id the client chose for the space.
    id: Uuid,
}

/// `POST /api/sync/spazi`: creates a space on the server.
///
/// Registers a space owned by the user on the server, then logs the event. Returns `201`.
async fn crea_spazio(State(st): State<AppState>, Extension(a): Extension<Actor>, Json(b): Json<NewSpace>) -> Result<StatusCode, ApiError> {
    let user = a.user;
    run(&st, move |s| s.crea_spazio(user, b.id)).await?;
    tracing::info!(spazio = %b.id, utente = %a.user, "sincronizzazione: spazio creato");
    Ok(StatusCode::CREATED)
}

/// `DELETE /api/sync/spazi/{id}`: removes a space from the server.
async fn elimina_spazio(State(st): State<AppState>, Extension(a): Extension<Actor>, Path(id): Path<Uuid>) -> Result<StatusCode, ApiError> {
    let user = a.user;
    run(&st, move |s| s.elimina_spazio(user, id)).await?;
    tracing::info!(spazio = %id, utente = %a.user, "sincronizzazione: spazio eliminato");
    Ok(StatusCode::NO_CONTENT)
}

// --- file --------------------------------------------------------------------------------

/// Query parameters of `GET …/modifiche`.
#[derive(Deserialize)]
struct ChangesQuery {
    /// The server sequence to fetch changes after.
    #[serde(default)]
    da: u64,
    /// How long to long-poll when there is nothing new (seconds).
    #[serde(default)]
    attesa: u64,
    /// The maximum number of change entries to return.
    max: Option<usize>,
}

/// `GET /api/sync/spazi/{id}/modifiche`: the changes after `da`, waiting (with `attesa`)
/// when there is nothing new.
///
/// Fetches up to `max` change entries. When the result is empty and the stream has not
/// restarted, long-polls for `attesa` seconds and re-fetches once before answering.
async fn modifiche(
    State(st): State<AppState>,
    Extension(a): Extension<Actor>,
    Path(id): Path<Uuid>,
    Query(q): Query<ChangesQuery>,
) -> Result<Json<Value>, ApiError> {
    let (user, max) = (a.user, q.max.unwrap_or(1000));
    let m = run(&st, move |s| s.modifiche(user, id, q.da, max)).await?;
    // Niente di nuovo: si aspetta, poi si guarda di nuovo.
    let m = if m.voci.is_empty() && !m.ricomincia && q.attesa > 0 {
        wait_after(&st, m.seq, q.attesa).await?;
        run(&st, move |s| s.modifiche(user, id, q.da, max)).await?
    } else {
        m
    };
    Ok(Json(serde_json::to_value(m).unwrap_or_default()))
}

/// Query parameters of the single-file endpoints.
#[derive(Deserialize)]
struct FileQuery {
    /// The file's key (for example `objects/<id>.json`).
    chiave: String,
    /// The base revision the write expects (`0` or absent for the first write).
    #[serde(default)]
    base: u64,
}

/// `GET /api/sync/spazi/{id}/file`: reads one file, returning it with its ETag (the revision)
/// and `no-store` caching.
async fn leggi(
    State(st): State<AppState>,
    Extension(a): Extension<Actor>,
    Path(id): Path<Uuid>,
    Query(q): Query<FileQuery>,
) -> Result<Response, ApiError> {
    let user = a.user;
    let v = run(&st, move |s| s.leggi(user, id, &q.chiave)).await?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_owned()),
            (header::ETAG, format!("\"{}\"", v.rev)),
            (header::CACHE_CONTROL, "no-store".to_owned()),
        ],
        v.dati,
    )
        .into_response())
}

/// `PUT /api/sync/spazi/{id}/file`: writes one file.
async fn scrivi(
    State(st): State<AppState>,
    Extension(a): Extension<Actor>,
    Path(id): Path<Uuid>,
    Query(q): Query<FileQuery>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let user = a.user;
    let w = run(&st, move |s| s.scrivi(user, id, &q.chiave, q.base, Some(&body))).await?;
    Ok(Json(json!(w)))
}

/// `DELETE /api/sync/spazi/{id}/file`: deletes one file.
async fn elimina(
    State(st): State<AppState>,
    Extension(a): Extension<Actor>,
    Path(id): Path<Uuid>,
    Query(q): Query<FileQuery>,
) -> Result<Json<Value>, ApiError> {
    let user = a.user;
    let w = run(&st, move |s| s.scrivi(user, id, &q.chiave, q.base, None)).await?;
    Ok(Json(json!(w)))
}

/// The body of `POST …/invia`: a batch of per-file writes.
#[derive(Deserialize)]
struct Invio {
    /// The writes, applied in this order.
    voci: Vec<VoceInvio>,
}

/// One write of an `invia` batch.
#[derive(Deserialize)]
struct VoceInvio {
    /// The file's key.
    chiave: String,
    /// The base revision the write expects.
    #[serde(default)]
    base: u64,
    /// The new contents (base64), or `None` when deleting.
    dati: Option<String>,
    /// Whether the file is to be deleted (then without `dati`).
    #[serde(default)]
    eliminato: bool,
    /// The signature of whoever writes (base64): the apps check it, the server keeps it.
    #[serde(default)]
    firma: Option<String>,
}

/// A batch of writes, each on its own (one conflicting does not stop the others).
///
/// Decodes every entry (base64 data and signature are validated, each write must be
/// delete-without-data or data-without-delete), checks the batch against [`MAX_LOTTO`], then
/// applies them one by one. A conflict, refusal, quota or size rejection is reported per entry;
/// only missing spaces or archive failures stop the whole batch. Returns the new server
/// sequence and a per-entry outcome.
async fn invia(
    State(st): State<AppState>,
    Extension(a): Extension<Actor>,
    Path(id): Path<Uuid>,
    Json(b): Json<Invio>,
) -> Result<Json<Value>, ApiError> {
    let mut voci = Vec::with_capacity(b.voci.len());
    let mut total = 0usize;
    for v in b.voci {
        let dati = match (&v.dati, v.eliminato) {
            (Some(d), false) => Some(b64d(d)?),
            (None, true) => None,
            _ => return Err(ApiError::bad_request(cs_i18n::tr!("web-dati-eliminato", v0 = v.chiave))),
        };
        total += dati.as_ref().map_or(0, Vec::len);
        if total > MAX_LOTTO {
            return Err(ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", cs_i18n::tr!("web-lotto-troppo-grande-dividilo")));
        }
        let firma = v.firma.as_deref().map(b64d).transpose()?;
        voci.push((v.chiave, v.base, dati, firma));
    }
    let user = a.user;
    let (seq, esiti) = run(&st, move |s| {
        let mut esiti = Vec::with_capacity(voci.len());
        for (chiave, base, dati, firma) in voci {
            let e = match s.scrivi_firmato(user, id, &chiave, base, dati.as_deref(), firma.as_deref()) {
                Ok(w) => json!({ "chiave": chiave, "esito": "ok", "rev": w.rev }),
                Err(SyncError::Conflitto(rev)) => json!({ "chiave": chiave, "esito": "conflitto", "rev": rev }),
                Err(e @ (SyncError::Rifiutato(_) | SyncError::Vietato(_) | SyncError::Quota { .. } | SyncError::TroppoGrande(_))) => {
                    json!({ "chiave": chiave, "esito": "rifiutato", "messaggio": e.to_string() })
                }
                // Spazio sparito, archivio rotto: si ferma tutto.
                Err(e) => return Err(e),
            };
            esiti.push(e);
        }
        Ok((s.seq(), esiti))
    })
    .await?;
    Ok(Json(json!({ "seq": seq, "esiti": esiti })))
}

/// The body of `POST …/scarica`: the keys of the files wanted.
#[derive(Deserialize)]
struct Richiesta {
    /// The server keys of the files.
    chiavi: Vec<String>,
}

/// Several files in one request (at most [`MAX_LOTTO`] bytes: those that do not fit are
/// requested again, `altre: true`). A file that is no longer there does not appear.
///
/// Reads each requested key and packs it (with its revision and, when present, signature and
/// signer) until the batch would exceed [`MAX_LOTTO`]; the remaining keys go into the next
/// round (`altre: true`). Missing or rejected files are silently skipped, other errors abort.
async fn scarica(
    State(st): State<AppState>,
    Extension(a): Extension<Actor>,
    Path(id): Path<Uuid>,
    Json(b): Json<Richiesta>,
) -> Result<Json<Value>, ApiError> {
    let user = a.user;
    let (voci, altre) = run(&st, move |s| {
        let (mut out, mut total, mut altre) = (Vec::new(), 0usize, false);
        for chiave in b.chiavi {
            match s.leggi(user, id, &chiave) {
                Ok(v) => {
                    if total + v.dati.len() > MAX_RISPOSTA && !out.is_empty() {
                        altre = true;
                        break;
                    }
                    total += v.dati.len();
                    let mut voce = json!({ "chiave": chiave, "rev": v.rev, "dati": b64e(&v.dati) });
                    if let (Some(f), Some(da)) = (&v.firma, v.firmatario) {
                        voce["firma"] = json!(b64e(f));
                        voce["firmatario"] = json!(da);
                    }
                    out.push(voce);
                }
                Err(SyncError::NonTrovato(_)) | Err(SyncError::Rifiutato(_)) => {}
                Err(e) => return Err(e),
            }
        }
        Ok((out, altre))
    })
    .await?;
    Ok(Json(json!({ "voci": voci, "altre": altre })))
}

// --- membri ------------------------------------------------------------------------------

/// `GET /api/sync/spazi/{id}/membri`: the space's members with their usernames.
async fn membri(State(st): State<AppState>, Extension(a): Extension<Actor>, Path(id): Path<Uuid>) -> Result<Json<Value>, ApiError> {
    let user = a.user;
    let list = run(&st, move |s| s.membri(user, id)).await?;
    let users = st.users.clone();
    let out: Vec<Value> = list
        .into_iter()
        .map(|m| {
            let name = users.as_ref().and_then(|u| u.get(m.utente)).map(|u| u.username);
            json!({ "utente": m.utente, "ruolo": m.ruolo, "nome": name, "esporta": m.esporta })
        })
        .collect();
    Ok(Json(json!(out)))
}

/// The body of `PUT …/membri/{utente}`: role and export permission.
#[derive(Deserialize)]
struct RoleBody {
    /// The role name, as [`Ruolo::parse`] accepts it (`lettore`, `commentatore`, `editor`…).
    ruolo: String,
    /// The permission to export, copy and duplicate (absent: leave as is).
    #[serde(default)]
    esporta: Option<bool>,
}

/// `PUT /api/sync/spazi/{id}/membri/{utente}`: sets a member's role (and export permission).
async fn imposta_membro(
    State(st): State<AppState>,
    Extension(a): Extension<Actor>,
    Path((id, altro)): Path<(Uuid, Uuid)>,
    Json(b): Json<RoleBody>,
) -> Result<StatusCode, ApiError> {
    let ruolo = Ruolo::parse(&b.ruolo).ok_or_else(|| ApiError::bad_request(cs_i18n::tr!("web-ruolo-sconosciuto", v0 = b.ruolo)))?;
    if st.users.as_ref().and_then(|u| u.get(altro)).is_none() {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-persona-non-trovata")));
    }
    let user = a.user;
    let esporta = b.esporta;
    run(&st, move |s| s.imposta_membro_con(user, id, altro, ruolo, esporta)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /api/sync/spazi/{id}/membri/{utente}`: removes a member from the space
/// (the owner removes anyone, the others only themselves, to leave).
async fn togli_membro(
    State(st): State<AppState>,
    Extension(a): Extension<Actor>,
    Path((id, altro)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let user = a.user;
    run(&st, move |s| s.togli_membro(user, id, altro)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The body of the space-ownership offer endpoints.
#[derive(Deserialize)]
struct CessioneBody {
    /// The member who receives the space.
    a: Uuid,
    /// How the owner stays: as a member, or leaves.
    resta: String,
}

/// The owner offers the space to a member (29 November 2026).
async fn offri_cessione(State(st): State<AppState>, Extension(a): Extension<Actor>, Path(id): Path<Uuid>, Json(b): Json<CessioneBody>) -> Result<StatusCode, ApiError> {
    let user = a.user;
    run(&st, move |s| s.offri_cessione(user, id, b.a, &b.resta)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The owner withdraws the offer, or the recipient refuses it.
async fn annulla_cessione(State(st): State<AppState>, Extension(a): Extension<Actor>, Path(id): Path<Uuid>) -> Result<StatusCode, ApiError> {
    let user = a.user;
    run(&st, move |s| s.annulla_cessione(user, id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The recipient accepts the offer and becomes the owner.
async fn accetta_cessione(State(st): State<AppState>, Extension(a): Extension<Actor>, Path(id): Path<Uuid>) -> Result<Json<Value>, ApiError> {
    let user = a.user;
    let c = run(&st, move |s| s.accetta_cessione(user, id)).await?;
    tracing::info!(spazio = %id, da = %c.da, a = %c.a, resta = %c.resta, "spazio ceduto");
    Ok(Json(json!(c)))
}

/// The body of the single-document ownership-offer endpoints.
#[derive(Deserialize)]
struct CessioneDocBody {
    /// The person who receives the document.
    a: Uuid,
    /// How the owner keeps receiving the document, if at all.
    resta: String,
}

/// The owner offers a document to the person who received it (29 November 2026).
async fn offri_cessione_doc(
    State(st): State<AppState>,
    Extension(a): Extension<Actor>,
    Path((id, oggetto)): Path<(Uuid, Uuid)>,
    Json(b): Json<CessioneDocBody>,
) -> Result<StatusCode, ApiError> {
    let user = a.user;
    run(&st, move |s| s.offri_cessione_doc(user, id, oggetto, b.a, &b.resta)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Withdraws or refuses an offered document.
async fn annulla_cessione_doc(State(st): State<AppState>, Extension(a): Extension<Actor>, Path((id, oggetto)): Path<(Uuid, Uuid)>) -> Result<StatusCode, ApiError> {
    let user = a.user;
    run(&st, move |s| s.annulla_cessione_doc(user, id, oggetto)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The body of the document-acceptance endpoint.
#[derive(Deserialize)]
struct AcceptDocBody {
    /// The space the accepted document is moved into.
    spazio_nuovo: Uuid,
}

/// The recipient accepts an offered document, moving it into the given new space.
async fn accetta_cessione_doc(
    State(st): State<AppState>,
    Extension(a): Extension<Actor>,
    Path((id, oggetto)): Path<(Uuid, Uuid)>,
    Json(b): Json<AcceptDocBody>,
) -> Result<Json<Value>, ApiError> {
    let user = a.user;
    let c = run(&st, move |s| s.accetta_cessione_doc(user, id, oggetto, b.spazio_nuovo)).await?;
    tracing::info!(spazio = %id, %oggetto, a = %c.a, "documento ceduto");
    Ok(Json(json!(c)))
}

// --- portachiavi e chiavi pubbliche ------------------------------------------------------

/// `GET /api/sync/portachiavi`: the user's stored keyring envelope, or `NotFound`.
async fn portachiavi(State(st): State<AppState>, Extension(a): Extension<Actor>) -> Result<Response, ApiError> {
    let user = a.user;
    match run(&st, move |s| s.portachiavi(user)).await? {
        Some(v) => Ok((
            [
                (header::CONTENT_TYPE, "application/json".to_owned()),
                (header::ETAG, format!("\"{}\"", v.rev)),
                (header::CACHE_CONTROL, "no-store".to_owned()),
            ],
            v.dati,
        )
            .into_response()),
        None => Err(ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-nessun-portachiavi-sul-server"))),
    }
}

/// Query parameters of `PUT /api/sync/portachiavi`.
#[derive(Deserialize)]
struct BaseQuery {
    /// The base revision for the write (`0` or absent for the first write).
    #[serde(default)]
    base: u64,
}

/// `PUT /api/sync/portachiavi`: stores the user's keyring envelope and returns its revision.
async fn scrivi_portachiavi(
    State(st): State<AppState>,
    Extension(a): Extension<Actor>,
    Query(q): Query<BaseQuery>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let user = a.user;
    let rev = run(&st, move |s| s.scrivi_portachiavi(user, q.base, &body)).await?;
    Ok(Json(json!({ "rev": rev })))
}

/// The body of the public-key publishing endpoints.
#[derive(Deserialize)]
struct KeyBody {
    /// The key algorithm (for example `x25519` or `ed25519`).
    alg: String,
    /// The key itself, base64-encoded.
    chiave: String,
}

/// `PUT /api/sync/chiave-pubblica`: publishes the user's encryption public key.
async fn pubblica_chiave(
    State(st): State<AppState>,
    Extension(a): Extension<Actor>,
    Json(b): Json<KeyBody>,
) -> Result<StatusCode, ApiError> {
    let key = b64d(&b.chiave)?;
    let user = a.user;
    run(&st, move |s| s.pubblica_chiave(user, &b.alg, &key)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/sync/chiavi/{utente}`: a person's encryption public key, or `NotFound`.
async fn chiave_pubblica(
    State(st): State<AppState>,
    Extension(_a): Extension<Actor>,
    Path(utente): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    match run(&st, move |s| s.chiave_pubblica(utente)).await? {
        Some(k) => Ok(Json(json!({ "utente": utente, "alg": k.alg, "chiave": b64e(&k.chiave), "quando": k.quando }))),
        None => Err(ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-questa-persona-non-ha-chiave-2"))),
    }
}

/// `PUT /api/sync/chiave-firma`: publishes the user's signing public key.
///
/// The key is decoded from base64 before storing; a wrong encoding is a `bad_request` error.
async fn pubblica_chiave_firma(
    State(st): State<AppState>,
    Extension(a): Extension<Actor>,
    Json(b): Json<KeyBody>,
) -> Result<StatusCode, ApiError> {
    let key = b64d(&b.chiave)?;
    let user = a.user;
    run(&st, move |s| s.pubblica_chiave_firma(user, &b.alg, &key)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A person's signing public key (to check who wrote what).
///
/// Returns the algorithm, key (base64) and publication time, or a `NotFound` error when the
/// person never published one.
async fn chiave_firma(
    State(st): State<AppState>,
    Extension(_a): Extension<Actor>,
    Path(utente): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    match run(&st, move |s| s.chiave_firma(utente)).await? {
        Some(k) => Ok(Json(json!({ "utente": utente, "alg": k.alg, "chiave": b64e(&k.chiave), "quando": k.quando }))),
        None => Err(ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-questa-persona-non-ha-chiave-3"))),
    }
}

/// A person to share with: by **exact username** (or e-mail, if already known), not by
/// partial names, so the account list is not scanned. With their public key, if they
/// published one (the app publishes it when linking).
async fn persona(State(st): State<AppState>, Extension(a): Extension<Actor>, Path(nome): Path<String>) -> Result<Json<Value>, ApiError> {
    let users = st.users.clone().ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-persona-non-trovata")))?;
    let u = users
        .find_login(&nome)
        .filter(|u| !u.disabled && u.status == cs_users::Status::Attivo && u.id != a.user)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-nessuna-persona-questo-server", v0 = nome.trim())))?;
    let id = u.id;
    let key = run(&st, move |s| s.chiave_pubblica(id)).await?;
    Ok(Json(json!({
        "utente": u.id,
        "username": u.username,
        "nome": u.name,
        "chiave": key.map(|k| json!({ "alg": k.alg, "chiave": b64e(&k.chiave) })),
    })))
}
