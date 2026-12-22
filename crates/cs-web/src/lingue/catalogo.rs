//! Il catalogo delle lingue (docs/lingua.md, «Il catalogo»): l'elenco firmato dei pacchetti
//! scaricabili, lo scaricamento con il controllo dell'impronta SHA-256 e l'installazione.
//!
//! Non si va in rete se non per un gesto della persona (`GET /api/lingue/catalogo`,
//! `POST /api/lingue/catalogo/{tag}`, `scrivistorie-server lingua catalogo|installa`). Nella
//! prima versione l'indirizzo del catalogo e le chiavi ufficiali sono vuoti: senza un indirizzo
//! in `[lingue] catalogo` il catalogo è «non configurato» (503).
//!
//! Il catalogo è una busta come quella dei pacchetti ma deve essere **firmato** con una chiave
//! nota; solo `https://` (e `http://` su questo computer, quando è il catalogo stesso a stare
//! lì: le prove); niente rinvii; massimo [`pacchetto::DIMENSIONE_MASSIMA`] byte per pacchetto.

use std::path::Path as FsPath;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use cs_core::Actor;
use cs_i18n::pacchetto::{self, Catalogo, ErrorePacchetto, VoceCatalogo};
use reqwest::Url;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::{puo_gestire, CARICAMENTO};
use crate::{ApiError, AppState};

/// Un errore del catalogo, con il messaggio tradotto.
#[derive(Debug)]
pub enum ErroreCatalogo {
    /// Nessun indirizzo del catalogo.
    NonConfigurato,
    /// Un indirizzo che non si può usare (vedi [`controlla_url`]).
    UrlNonAmmesso(String),
    /// La rete o il server non rispondono come dovrebbero: il dettaglio.
    Rete(String),
    /// La risposta supera la dimensione massima.
    TroppoGrande,
    /// L'impronta SHA-256 del pacchetto non è quella della voce.
    Sha,
    /// Il catalogo non ha questa lingua.
    Assente(String),
    /// La versione offerta è quella già installata.
    GiaInstallata { tag: String, versione: u64 },
    /// La versione offerta è più vecchia di quella installata.
    Vecchia { tag: String, installata: u64, offerta: u64 },
    /// Il pacchetto scaricato ha un'altra lingua o versione rispetto alla voce.
    Incoerente,
    /// Il pacchetto non è firmato con una chiave ufficiale: il catalogo ne offre solo di ufficiali.
    NonUfficiale,
    /// Il catalogo o il pacchetto non si leggono, o la scrittura non riesce.
    Pacchetto(ErrorePacchetto),
}

impl std::fmt::Display for ErroreCatalogo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let t = match self {
            Self::NonConfigurato => cs_i18n::tr!("lang-cat-non-configurato"),
            Self::UrlNonAmmesso(u) => cs_i18n::tr!("lang-cat-url-non-ammesso", url = u.clone()),
            Self::Rete(d) => cs_i18n::tr!("lang-cat-rete", dettaglio = d.clone()),
            Self::TroppoGrande => cs_i18n::tr!("lang-cat-troppo-grande"),
            Self::Sha => cs_i18n::tr!("lang-cat-sha"),
            Self::Assente(t) => cs_i18n::tr!("lang-cat-assente", tag = t.clone()),
            Self::GiaInstallata { tag, versione } => cs_i18n::tr!("lang-cat-gia-installata", tag = tag.clone(), versione = *versione),
            Self::Vecchia { tag, installata, offerta } => cs_i18n::tr!("lang-cat-vecchia", tag = tag.clone(), installata = *installata, offerta = *offerta),
            Self::Incoerente => cs_i18n::tr!("lang-cat-incoerente"),
            Self::NonUfficiale => cs_i18n::tr!("lang-cat-non-ufficiale"),
            Self::Pacchetto(e) => e.to_string(),
        };
        f.write_str(&t)
    }
}

impl std::error::Error for ErroreCatalogo {}

impl From<ErrorePacchetto> for ErroreCatalogo {
    fn from(e: ErrorePacchetto) -> Self {
        Self::Pacchetto(e)
    }
}

impl ErroreCatalogo {
    /// L'errore come risposta dell'API: stato HTTP, codice e messaggio tradotto.
    fn api(self) -> ApiError {
        let (stato, codice) = match &self {
            Self::NonConfigurato => (StatusCode::SERVICE_UNAVAILABLE, "catalog_unconfigured"),
            Self::UrlNonAmmesso(_) => (StatusCode::BAD_GATEWAY, "catalog_url"),
            Self::Rete(_) | Self::TroppoGrande => (StatusCode::BAD_GATEWAY, "download_failed"),
            Self::Sha | Self::Incoerente | Self::NonUfficiale => (StatusCode::UNPROCESSABLE_ENTITY, "invalid_pack"),
            Self::Assente(_) => (StatusCode::NOT_FOUND, "not_found"),
            Self::GiaInstallata { .. } => (StatusCode::CONFLICT, "already_installed"),
            Self::Vecchia { .. } => (StatusCode::CONFLICT, "version_older"),
            Self::Pacchetto(ErrorePacchetto::Io(_)) => (StatusCode::INTERNAL_SERVER_ERROR, "internal"),
            Self::Pacchetto(ErrorePacchetto::CatalogoNonFirmato | ErrorePacchetto::FirmaNonValida) => (StatusCode::BAD_GATEWAY, "catalog_signature"),
            Self::Pacchetto(_) => (StatusCode::UNPROCESSABLE_ENTITY, "invalid_pack"),
        };
        ApiError::new(stato, codice, self.to_string())
    }
}

/// L'indirizzo effettivo del catalogo: quello della configurazione se c'è, altrimenti
/// [`pacchetto::CATALOGO`]. Vuoto: `None` (non configurato).
pub fn indirizzo_effettivo(configurato: Option<&str>) -> Option<String> {
    configurato.map(str::trim).filter(|s| !s.is_empty()).or(Some(pacchetto::CATALOGO).filter(|s| !s.is_empty())).map(str::to_owned)
}

/// Un indirizzo su questo computer (per `http://` nelle prove).
fn locale(u: &Url) -> bool {
    matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
}

/// Ammesso: `https://`; `http://` solo su questo computer e solo se anche il catalogo (`base`)
/// sta su questo computer, con `http://`.
fn controlla_url(u: &Url, base: &Url) -> Result<(), ErroreCatalogo> {
    let ok = u.scheme() == "https" || (u.scheme() == "http" && locale(u) && base.scheme() == "http" && locale(base));
    if ok {
        Ok(())
    } else {
        Err(ErroreCatalogo::UrlNonAmmesso(u.to_string()))
    }
}

/// Scarica un indirizzo, senza rinvii e con un tetto alla dimensione (controllato mentre arriva).
async fn scarica(url: &Url, massimo: usize) -> Result<Vec<u8>, ErroreCatalogo> {
    let rete = |e: reqwest::Error| ErroreCatalogo::Rete(e.to_string());
    let http = reqwest::Client::builder().timeout(Duration::from_secs(60)).redirect(reqwest::redirect::Policy::none()).build().map_err(rete)?;
    let mut r = http.get(url.clone()).send().await.map_err(rete)?;
    if !r.status().is_success() {
        return Err(ErroreCatalogo::Rete(format!("{url}: {}", r.status())));
    }
    if r.content_length().is_some_and(|n| n > massimo as u64) {
        return Err(ErroreCatalogo::TroppoGrande);
    }
    let mut dati = Vec::new();
    while let Some(pezzo) = r.chunk().await.map_err(rete)? {
        if dati.len() + pezzo.len() > massimo {
            return Err(ErroreCatalogo::TroppoGrande);
        }
        dati.extend_from_slice(&pezzo);
    }
    Ok(dati)
}

/// L'indirizzo del catalogo, letto e controllato ([`controlla_url`]).
fn base(catalogo_url: &str) -> Result<Url, ErroreCatalogo> {
    let u = Url::parse(catalogo_url).map_err(|_| ErroreCatalogo::UrlNonAmmesso(catalogo_url.to_owned()))?;
    controlla_url(&u, &u)?;
    Ok(u)
}

/// Scarica il catalogo e lo verifica con le chiavi date: non firmato o firma sbagliata è un
/// errore.
pub async fn scarica_catalogo(catalogo_url: &str, chiavi: &[(String, [u8; 32])]) -> Result<Catalogo, ErroreCatalogo> {
    let url = base(catalogo_url)?;
    let bytes = scarica(&url, pacchetto::DIMENSIONE_MASSIMA_CATALOGO).await?;
    let chiavi: Vec<(&str, [u8; 32])> = chiavi.iter().map(|(i, k)| (i.as_str(), *k)).collect();
    Ok(pacchetto::leggi_catalogo(&bytes, &chiavi)?)
}

/// Scarica il pacchetto di una voce (l'indirizzo può essere relativo a quello del catalogo) e
/// ne controlla l'impronta SHA-256: se non torna, niente.
pub async fn scarica_pacchetto(catalogo_url: &str, voce: &VoceCatalogo) -> Result<Vec<u8>, ErroreCatalogo> {
    let base = base(catalogo_url)?;
    let url = base.join(&voce.url).map_err(|_| ErroreCatalogo::UrlNonAmmesso(voce.url.clone()))?;
    controlla_url(&url, &base)?;
    let bytes = scarica(&url, pacchetto::DIMENSIONE_MASSIMA).await?;
    let sha: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    if !sha.eq_ignore_ascii_case(voce.sha256.trim()) {
        return Err(ErroreCatalogo::Sha);
    }
    Ok(bytes)
}

/// La versione installata di un pacchetto (le lingue incorporate non ne hanno), per l'elenco
/// del catalogo: dal registro del processo.
fn versione_registrata(tag: &str) -> Option<u64> {
    cs_i18n::lingue().into_iter().find(|l| l.tag == tag).and_then(|l| l.pacchetto.map(|p| p.versione))
}

/// La versione del file `<tag>.lingua.json` nella cartella (niente registro: la riga di comando
/// non lo carica). Un file che manca o non si legge conta come non installato.
fn versione_in_cartella(dir: &FsPath, tag: &str) -> Option<u64> {
    let bytes = std::fs::read(dir.join(format!("{tag}.lingua.json"))).ok()?;
    pacchetto::leggi_con(&bytes, &[]).ok().map(|l| l.contenuto.versione)
}

/// Cerca la voce di una lingua nel catalogo (le etichette si confrontano normalizzate).
pub fn trova<'a>(catalogo: &'a Catalogo, tag: &str) -> Result<(&'a VoceCatalogo, String), ErroreCatalogo> {
    let tag = cs_i18n::normalizza_tag(tag).ok_or_else(|| ErroreCatalogo::Assente(tag.to_owned()))?;
    catalogo
        .lingue
        .iter()
        .find(|v| cs_i18n::normalizza_tag(&v.lingua).as_deref() == Some(tag.as_str()))
        .map(|v| (v, tag.clone()))
        .ok_or(ErroreCatalogo::Assente(tag))
}

/// Il confronto con la versione installata: pari è «già installata», più bassa è un errore.
/// La versione installata si legge dal file nella cartella, così vale uguale per l'API e per
/// la riga di comando.
pub fn controlla_versione(dir: &FsPath, tag: &str, offerta: u64) -> Result<(), ErroreCatalogo> {
    match versione_in_cartella(dir, tag) {
        Some(v) if v == offerta => Err(ErroreCatalogo::GiaInstallata { tag: tag.to_owned(), versione: v }),
        Some(v) if v > offerta => Err(ErroreCatalogo::Vecchia { tag: tag.to_owned(), installata: v, offerta }),
        _ => Ok(()),
    }
}

/// Dal catalogo alla cartella: cerca la lingua, scarica, controlla impronta e versione,
/// installa, tenendo il blocco della cartella. Per l'API e per la riga di comando. Dà il
/// pacchetto installato.
pub async fn installa_da_catalogo(catalogo_url: &str, tag: &str, dir: &FsPath, chiavi: &[(String, [u8; 32])]) -> Result<pacchetto::Letto, ErroreCatalogo> {
    let catalogo = scarica_catalogo(catalogo_url, chiavi).await?;
    let (voce, tag) = trova(&catalogo, tag)?;
    controlla_versione(dir, &tag, voce.versione)?;
    let bytes = scarica_pacchetto(catalogo_url, voce).await?;
    let (voce, dir, chiavi) = (voce.clone(), dir.to_path_buf(), chiavi.to_vec());
    cs_i18n::spawn_blocking(move || installa_bytes(&dir, &bytes, &voce, &tag, &chiavi)).await.map_err(|e| ErroreCatalogo::Pacchetto(ErrorePacchetto::Io(e.to_string())))?
}

/// Controlla che il pacchetto sia quello della voce e lo installa, tenendo il blocco della
/// cartella (come fa l'osservatore quando la ricarica).
fn installa_bytes(dir: &FsPath, bytes: &[u8], voce: &VoceCatalogo, tag: &str, chiavi: &[(String, [u8; 32])]) -> Result<pacchetto::Letto, ErroreCatalogo> {
    let chiavi: Vec<(&str, [u8; 32])> = chiavi.iter().map(|(i, k)| (i.as_str(), *k)).collect();
    let _uno = CARICAMENTO.lock().unwrap_or_else(|e| e.into_inner());
    let letto = pacchetto::leggi_con(bytes, &chiavi)?;
    // Il catalogo elenca solo pacchetti ufficiali: uno senza firma (o con una chiave che non si
    // conosce) non si installa da qui, anche se l'impronta torna.
    if !matches!(letto.provenienza, pacchetto::Provenienza::Ufficiale(_)) {
        return Err(ErroreCatalogo::NonUfficiale);
    }
    let tag_letto = cs_i18n::normalizza_tag(&letto.contenuto.lingua);
    if tag_letto.as_deref() != Some(tag) || letto.contenuto.versione != voce.versione {
        return Err(ErroreCatalogo::Incoerente);
    }
    controlla_versione(dir, tag, letto.contenuto.versione)?;
    Ok(pacchetto::installa_con(dir, bytes, &chiavi)?)
}

/// Le chiavi ufficiali per il catalogo: quelle di prova (`AppState::with_chiavi_lingue`) se ci
/// sono, altrimenti [`pacchetto::CHIAVI_UFFICIALI`]. Le chiavi di prova valgono solo qui (firma
/// del catalogo, pacchetto ufficiale scaricato): `POST /api/lingue` e il ricaricamento della
/// cartella usano sempre `CHIAVI_UFFICIALI`, così un pacchetto installato dal catalogo con una
/// chiave di prova diventa «non ufficiale» al ricaricamento. Riguarda solo le prove.
fn chiavi_di(st: &AppState) -> Vec<(String, [u8; 32])> {
    match &st.lingue_chiavi {
        Some(c) => c.to_vec(),
        None => pacchetto::CHIAVI_UFFICIALI.iter().map(|(i, k)| ((*i).to_owned(), *k)).collect(),
    }
}

/// L'indirizzo del catalogo, o 503 se non è configurato.
fn indirizzo(st: &AppState) -> Result<Arc<str>, ApiError> {
    st.lingue_catalogo.clone().ok_or_else(|| ErroreCatalogo::NonConfigurato.api())
}


/// `GET /api/lingue/catalogo`: scarica e verifica il catalogo; le voci con la versione
/// installata (`installata`, `null` se non c'è). 503 se non c'è un indirizzo.
pub(super) async fn elenco(State(st): State<AppState>, Extension(actor): Extension<Actor>) -> Result<Json<Value>, ApiError> {
    puo_gestire(&actor)?;
    let url = indirizzo(&st)?;
    let catalogo = scarica_catalogo(&url, &chiavi_di(&st)).await.map_err(ErroreCatalogo::api)?;
    let voci: Vec<Value> = catalogo
        .lingue
        .iter()
        .map(|v| {
            let tag = cs_i18n::normalizza_tag(&v.lingua).unwrap_or_else(|| v.lingua.clone());
            json!({
                "lingua": tag, "nome": v.nome, "versione": v.versione, "completezza": v.completezza,
                "installata": versione_registrata(&tag),
            })
        })
        .collect();
    Ok(Json(json!({ "lingue": voci })))
}

/// `POST /api/lingue/catalogo/{tag}`: scarica il pacchetto, ne controlla l'impronta e lo
/// installa. 409 se la versione è uguale o più vecchia di quella installata.
pub(super) async fn installa(State(st): State<AppState>, Extension(actor): Extension<Actor>, Path(tag): Path<String>) -> Result<Json<Value>, ApiError> {
    puo_gestire(&actor)?;
    if st.lingue_dir.as_os_str().is_empty() {
        return Err(ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "unavailable", cs_i18n::tr!("lang-cat-lingue-non-configurate")));
    }
    let url = indirizzo(&st)?;
    let chiavi = chiavi_di(&st);
    let letto = installa_da_catalogo(&url, &tag, &st.lingue_dir, &chiavi).await.map_err(ErroreCatalogo::api)?;
    let tag = cs_i18n::normalizza_tag(&letto.contenuto.lingua).unwrap_or(letto.contenuto.lingua);
    let lingua = cs_i18n::lingue().into_iter().find(|l| l.tag == tag).ok_or_else(|| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", cs_i18n::tr!("lang-cat-mancante-dopo", tag = tag.clone())))?;
    Ok(Json(json!(lingua)))
}
