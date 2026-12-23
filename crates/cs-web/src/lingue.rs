//! I pacchetti di lingua (docs/lingua.md): la cartella `lingue/` e la sua API.
//!
//! La cartella sta nella configurazione dell'app (`lingue/`, o in quella di `--config-dir`) e,
//! sul server, in `<dati>/lingue`. Si carica all'avvio e si osserva ([`avvia`]): un file messo
//! o tolto a mano, o da `scrivistorie-server lingua …` in un altro processo, arriva da solo.
//!
//! - `GET /api/lingue`: le lingue disponibili, i file della cartella che non si caricano
//!   (`guasti`, solo per chi può gestire le lingue) e se c'è un catalogo da cui scaricarne;
//! - `POST /api/lingue` (il corpo è il file del pacchetto): installa. Un pacchetto non
//!   ufficiale (non firmato con una chiave di Scrivistorie) chiede `?conferma=1`, altrimenti
//!   la risposta è 409 con l'anteprima e non si scrive niente;
//!   Il corpo può essere anche uno `.zip` compilato dal pacchetto base: si legge con
//!   `pacchetto::da_zip` e prosegue come un pacchetto non firmato;
//! - `GET /api/lingue/base.zip`: il pacchetto base per tradurre (aperto a chiunque veda il
//!   dialogo), con il LEGGIMI nella lingua della richiesta;
//! - `DELETE /api/lingue/{tag}`: toglie il file e la lingua;
//! - `GET /api/lingue/catalogo` e `POST /api/lingue/catalogo/{tag}`: il catalogo firmato
//!   (sottomodulo [`catalogo`]), solo se c'è un indirizzo configurato.
//!
//! Installare e togliere, come per i dizionari: nell'app per una persona sola sempre, sul
//! server solo l'amministratore.

use std::collections::HashMap;
use std::path::{Path as FsPath, PathBuf};
use std::sync::{mpsc, Mutex};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Extension, Json, Router};
use cs_core::Actor;
use cs_i18n::pacchetto::{self, ErrorePacchetto, Provenienza};
use notify::{RecommendedWatcher, RecursiveMode, Watcher as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub mod catalogo;

use crate::{ApiError, AppState};

/// La sezione `[lingue]` della configurazione (dell'app e del server). Come il resto della
/// configurazione dell'app, le voci sconosciute si tengono così come sono (`other`); il server
/// le rifiuta con la sua sezione (`cs-server`, `config::LingueServer`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LingueConfig {
    /// L'indirizzo del catalogo firmato delle lingue; vuoto o assente: quello incorporato
    /// (oggi nessuno, dunque «non configurato»).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalogo: Option<String>,
    /// Le voci sconosciute, tenute così come sono.
    #[serde(flatten)]
    pub other: toml::Table,
}

#[cfg(feature = "app")]
impl LingueConfig {
    /// Niente da scrivere: nessun catalogo scelto e nessuna voce sconosciuta.
    pub(crate) fn is_default(&self) -> bool {
        self.catalogo.is_none() && self.other.is_empty()
    }
}

/// Quanto si aspetta dopo un cambiamento nella cartella prima di ricaricarla: gli eventi di
/// una stessa scrittura (file temporaneo, rinomina) si raggruppano in un solo giro.
const RITARDO: Duration = Duration::from_millis(300);

/// Il router dell'API delle lingue (nell'app e nel server).
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/lingue",
            get(elenco).post(installa).layer(DefaultBodyLimit::max(pacchetto::DIMENSIONE_MASSIMA + 64 * 1024)),
        )
        // Una route fissa vale più di `/api/lingue/{tag}` (che è solo DELETE).
        .route("/api/lingue/base.zip", get(base_zip))
        .route("/api/lingue/catalogo", get(catalogo::elenco))
        .route("/api/lingue/catalogo/{tag}", post(catalogo::installa))
        .route("/api/lingue/{tag}", delete(togli))
}

/// I file della cartella che all'ultimo caricamento non si sono caricati, per cartella:
/// (nome del file, errore). L'errore si traduce quando lo si mostra.
static GUASTI: Mutex<Option<HashMap<PathBuf, Vec<Guasto>>>> = Mutex::new(None);

/// Un file che non si carica: il nome (senza la cartella) e l'errore.
type Guasto = (String, ErrorePacchetto);

/// Un caricamento della cartella alla volta (l'osservatore e l'avvio).
static CARICAMENTO: Mutex<()> = Mutex::new(());

/// Carica (o ricarica) la cartella delle lingue: registra i pacchetti validi, toglie le lingue
/// i cui file non ci sono più e ricorda i file che non si caricano. Sincrona.
pub fn ricarica(dir: &FsPath) {
    let _uno = CARICAMENTO.lock().unwrap_or_else(|e| e.into_inner());
    let mut guasti = Vec::new();
    for (file, esito) in pacchetto::carica_cartella(dir) {
        let nome = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match esito {
            Ok(tag) => tracing::debug!("lingua «{tag}» caricata da {}", file.display()),
            Err(e) => {
                tracing::warn!("pacchetto di lingua {} non caricato: {e}", file.display());
                guasti.push((nome, e));
            }
        }
    }
    GUASTI.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(dir.to_path_buf(), guasti);
}

/// Un cambiamento che riguarda i pacchetti: un `*.lingua.json` (i `*.tmp` no).
fn riguarda(path: &FsPath) -> bool {
    path.file_name().is_some_and(|n| n.to_string_lossy().ends_with(".lingua.json"))
}

/// Crea la cartella se manca, comincia a osservarla, la carica e poi la ricarica a ogni
/// cambiamento (dopo [`RITARDO`], per raggruppare gli eventi). L'osservazione dura finché vive
/// l'osservatore restituito; se non parte, la cartella si carica lo stesso una volta, con un
/// avviso nel registro, e si restituisce `None`.
pub fn avvia(dir: PathBuf) -> Option<RecommendedWatcher> {
    if let Err(e) = std::fs::create_dir_all(&dir) {
        tracing::warn!("cartella delle lingue {}: {e}", dir.display());
    }
    let (tx, rx) = mpsc::channel::<()>();
    let osservatore = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(ev) = res {
            if !ev.kind.is_access() && ev.paths.iter().any(|p| riguarda(p)) {
                let _ = tx.send(());
            }
        }
    })
    .and_then(|mut w| w.watch(&dir, RecursiveMode::NonRecursive).map(|()| w));
    let osservatore = match osservatore {
        Ok(w) => {
            let d = dir.clone();
            let partito = std::thread::Builder::new().name("lingue".into()).spawn(move || {
                // Finisce quando l'osservatore è stato lasciato (il canale si chiude).
                while rx.recv().is_ok() {
                    loop {
                        match rx.recv_timeout(RITARDO) {
                            Ok(()) => continue,
                            Err(mpsc::RecvTimeoutError::Timeout) => break,
                            Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        }
                    }
                    ricarica(&d);
                }
            });
            match partito {
                Ok(_) => Some(w),
                Err(e) => {
                    tracing::warn!("cartella delle lingue {}: non si osserva ({e})", dir.display());
                    None
                }
            }
        }
        Err(e) => {
            tracing::warn!("cartella delle lingue {}: non si osserva ({e}); caricata una volta sola", dir.display());
            None
        }
    };
    ricarica(&dir);
    osservatore
}

/// La cartella delle lingue, se è configurata (l'app e il server la danno all'avvio; uno stato
/// fatto a mano, come nelle prove, non ne ha una e non scrive mai in quella dell'utente).
fn cartella(st: &AppState) -> Result<PathBuf, ApiError> {
    if st.lingue_dir.as_os_str().is_empty() {
        Err(ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "unavailable", cs_i18n::tr!("lang-cat-lingue-non-configurate")))
    } else {
        Ok(st.lingue_dir.clone())
    }
}

/// Installare e togliere lingue: nell'app per una persona sola sempre (l'utente locale è
/// amministratore), sul server solo l'amministratore.
fn puo_gestire(actor: &Actor) -> Result<(), ApiError> {
    if actor.admin {
        Ok(())
    } else {
        Err(ApiError::new(StatusCode::FORBIDDEN, "forbidden", cs_i18n::tr!("web-serve-amministratore")))
    }
}

/// `GET /api/lingue`: le lingue, i file guasti (solo a chi gestisce le lingue: hanno i nomi
/// dei file), se c'è un catalogo configurato (nessuna chiamata in rete) e se chi chiede può
/// installare e togliere (`gestione`).
async fn elenco(State(st): State<AppState>, Extension(actor): Extension<Actor>) -> Json<Value> {
    let guasti: Vec<Value> = if actor.admin {
        GUASTI
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .and_then(|m| m.get(&st.lingue_dir))
            .map(|v| v.iter().map(|(file, e)| json!({ "file": file, "errore": e.to_string() })).collect())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    Json(json!({ "lingue": cs_i18n::lingue(), "guasti": guasti, "catalogo": st.lingue_catalogo.is_some(), "gestione": actor.admin }))
}

/// `GET /api/lingue/base.zip`: lo `.zip` per chi traduce (i testi inglesi, `lingua.toml` da
/// compilare e un LEGGIMI nella lingua della richiesta). Non scrive niente: lo vede chiunque
/// apra il dialogo, anche chi non può installare.
async fn base_zip() -> Response {
    let bytes = cs_i18n::spawn_blocking(|| pacchetto::pacchetto_base(&cs_i18n::tr!("lang-base-leggimi"))).await;
    let Ok(bytes) = bytes else {
        return ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", "pacchetto base").into_response();
    };
    (
        [
            (header::CONTENT_TYPE, "application/zip".to_owned()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"scrivistorie-lingua-base-{}.zip\"", env!("CARGO_PKG_VERSION"))),
        ],
        bytes,
    )
        .into_response()
}

/// La conferma di un pacchetto non ufficiale: `?conferma=1`.
#[derive(Deserialize)]
struct Conferma {
    /// `1` o `true`: chi usa l'app ha letto l'avviso e installa lo stesso.
    #[serde(default)]
    conferma: Option<String>,
}

/// Un pacchetto rifiutato: 422 con il motivo tradotto (500 per un errore del disco).
fn rifiutato(e: ErrorePacchetto) -> ApiError {
    match e {
        ErrorePacchetto::Io(_) => ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()),
        _ => ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_pack", e.to_string()),
    }
}

/// `POST /api/lingue`: controlla il pacchetto; se non è ufficiale e manca la conferma, 409 con
/// l'anteprima (`non_ufficiale`, `lingua`, `nome`, `versione`, `completezza`, `avvisi`) senza
/// scrivere niente; altrimenti lo scrive nella cartella, lo registra subito e risponde con la
/// lingua installata.
async fn installa(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Query(q): Query<Conferma>,
    body: Bytes,
) -> Result<Response, ApiError> {
    puo_gestire(&actor)?;
    let confermato = q.conferma.as_deref().is_some_and(|c| matches!(c, "1" | "true"));
    let cartella_ok = cartella(&st);
    let dir = cartella_ok.as_ref().ok().cloned();
    // Lettura (fino a 4 MiB di Fluent) e scrittura fuori dall'esecutore asincrono. Con il blocco
    // del caricamento: l'osservatore non ricarica la cartella a metà (e non toglie la lingua
    // appena registrata).
    /// Com'è andata la lettura del pacchetto.
    enum Esito {
        /// Non ufficiale e senza conferma: si mostra l'anteprima, niente è scritto.
        Anteprima(pacchetto::Letto),
        /// La cartella delle lingue non è configurata.
        SenzaCartella,
        /// Scritto nella cartella e registrato.
        Installato(pacchetto::Letto),
    }
    let esito = cs_i18n::spawn_blocking(move || -> Result<Esito, ErrorePacchetto> {
        // Uno `.zip` compilato diventa un pacchetto non firmato, poi la strada è la stessa.
        let body = if pacchetto::e_zip(&body) {
            let contenuto = pacchetto::da_zip(&body)?;
            let busta = pacchetto::Busta {
                contenuto: serde_json::to_string(&contenuto).map_err(|e| ErrorePacchetto::Io(e.to_string()))?,
                firma: None,
            };
            Bytes::from(serde_json::to_vec(&busta).map_err(|e| ErrorePacchetto::Io(e.to_string()))?)
        } else {
            body
        };
        let letto = pacchetto::leggi(&body)?;
        if letto.provenienza == Provenienza::NonUfficiale && !confermato {
            return Ok(Esito::Anteprima(letto));
        }
        let Some(dir) = dir else { return Ok(Esito::SenzaCartella) };
        let _uno = CARICAMENTO.lock().unwrap_or_else(|e| e.into_inner());
        pacchetto::installa(&dir, &body).map(Esito::Installato)
    })
    .await
    .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
    .map_err(rifiutato)?;
    let letto = match esito {
        Esito::Installato(l) => l,
        Esito::SenzaCartella => return Err(cartella_ok.expect_err("senza cartella")),
        Esito::Anteprima(letto) => {
            let tag = cs_i18n::normalizza_tag(&letto.contenuto.lingua).unwrap_or_else(|| letto.contenuto.lingua.clone());
            let anteprima = json!({
                "error": "non_ufficiale",
                "message": cs_i18n::tr!("lang-pack-non-ufficiale", nome = letto.contenuto.nome.clone()),
                "non_ufficiale": true,
                "lingua": tag,
                "nome": letto.contenuto.nome,
                "versione": letto.info.versione,
                "completezza": letto.info.completezza,
                "avvisi": letto.info.avvisi,
            });
            return Ok((StatusCode::CONFLICT, Json(anteprima)).into_response());
        }
    };
    let tag = cs_i18n::normalizza_tag(&letto.contenuto.lingua).unwrap_or_else(|| letto.contenuto.lingua.clone());
    let lingua = cs_i18n::lingue().into_iter().find(|l| l.tag == tag).ok_or_else(|| {
        ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", cs_i18n::tr!("lang-cat-mancante-dopo", tag = tag.clone()))
    })?;
    Ok(Json(lingua).into_response())
}

/// `DELETE /api/lingue/{tag}`: cancella il file del pacchetto e toglie la lingua (per `it` ed
/// `en` restano le incorporate). Un'etichetta non valida è 400.
async fn togli(State(st): State<AppState>, Extension(actor): Extension<Actor>, Path(tag): Path<String>) -> Result<StatusCode, ApiError> {
    puo_gestire(&actor)?;
    let dir = cartella(&st)?;
    let t = tag.clone();
    cs_i18n::spawn_blocking(move || {
        let _uno = CARICAMENTO.lock().unwrap_or_else(|e| e.into_inner());
        pacchetto::togli_file(&dir, &t)
    })
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::InvalidInput => ApiError::bad_request(cs_i18n::tr!("lang-pack-err-tag", tag = tag.clone())),
            _ => ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()),
        })?;
    Ok(StatusCode::NO_CONTENT)
}
