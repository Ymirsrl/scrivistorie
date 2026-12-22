//! Le richieste con un corpo grande (revisione EN 1.1, docs/utenti.md «Richieste grandi»).
//!
//! Le route che accettano decine o centinaia di MB (importazioni, pacchetti, caratteri,
//! immagini nell'app; i lotti della sincronizzazione sul server) leggono tutto il corpo in
//! memoria. Senza un limite, tante richieste insieme esaurirebbero la memoria del processo. Qui
//! un semaforo condiviso: al più [`RICHIESTE_GRANDI`] richieste grandi alla volta; le altre
//! aspettano fino a [`ATTESA`] e poi ricevono 503 con un messaggio tradotto.
//!
//! Il posto si prende **prima** di leggere il corpo (il middleware [`limita`] sta sulle sole
//! route grandi, dentro l'autenticazione) e si tiene finché il gestore non ha risposto. Una
//! richiesta con un corpo di lunghezza nota fino a [`SOGLIA`] non aspetta: così i giri piccoli
//! della sincronizzazione o un'immagine leggera non fanno la coda dietro a un'importazione.

use std::sync::Arc;
use std::time::Duration;

use axum::body::HttpBody as _;
use axum::extract::{Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use tokio::sync::Semaphore;

use crate::{ApiError, AppState};

/// Quante richieste grandi alla volta, di regola.
pub const RICHIESTE_GRANDI: usize = 4;

/// Quanto aspetta una richiesta grande che non trova posto, prima del 503. Sta sotto il
/// timeout complessivo del client di sincronizzazione dell'app (30 s, `collegamento::Remote`):
/// così l'app riceve il 503 con il messaggio invece di scadere da sola («server irraggiungibile»).
pub const ATTESA: Duration = Duration::from_secs(20);

/// Sopra questa lunghezza (o senza lunghezza dichiarata) una richiesta conta come grande.
pub const SOGLIA: u64 = 1024 * 1024;

/// I posti per le richieste grandi, condivisi da tutte le copie dello stato.
#[derive(Debug)]
pub struct RichiesteGrandi {
    /// Un permesso per ogni richiesta grande in corso.
    posti: Arc<Semaphore>,
    /// L'attesa massima per un posto.
    attesa: Duration,
}

impl RichiesteGrandi {
    /// `posti` richieste grandi alla volta (zero: nessuna, utile nelle prove), con `attesa` al
    /// massimo per un posto.
    pub fn new(posti: usize, attesa: Duration) -> Self {
        RichiesteGrandi { posti: Arc::new(Semaphore::new(posti)), attesa }
    }
}

impl Default for RichiesteGrandi {
    /// [`RICHIESTE_GRANDI`] posti, [`ATTESA`] di attesa.
    fn default() -> Self {
        RichiesteGrandi::new(RICHIESTE_GRANDI, ATTESA)
    }
}

/// Il middleware delle route grandi: prende un posto prima che il gestore legga il corpo, lo
/// lascia quando il gestore ha risposto. Una richiesta il cui corpo ha una lunghezza nota fino a
/// [`SOGLIA`] passa senza posto (la lunghezza dichiarata la fa rispettare hyper). Senza posto
/// entro l'attesa: 503 `busy` con `Retry-After`.
pub(crate) async fn limita(State(st): State<AppState>, req: Request, next: Next) -> Response {
    if req.body().size_hint().upper().is_some_and(|n| n <= SOGLIA) {
        return next.run(req).await;
    }
    let g = &st.grandi;
    let posto = match tokio::time::timeout(g.attesa, Arc::clone(&g.posti).acquire_owned()).await {
        Ok(Ok(p)) => p,
        // Scaduta l'attesa (il semaforo non si chiude mai).
        _ => {
            tracing::warn!("richiesta grande rifiutata, troppe in corso: {} {}", req.method(), req.uri().path());
            let mut r = ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "busy", cs_i18n::tr!("web-troppe-richieste-grandi"))
                .into_response();
            r.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static("20"));
            return r;
        }
    };
    let resp = next.run(req).await;
    drop(posto);
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    /// L'attesa del posto sta sotto il timeout complessivo del client di sincronizzazione (30 s):
    /// altrimenti l'app scade prima di ricevere il 503 con il messaggio.
    #[test]
    fn attesa_sotto_il_timeout_del_client() {
        assert!(ATTESA < Duration::from_secs(30) - Duration::from_secs(5), "{ATTESA:?}");
    }
}
