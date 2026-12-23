//! Le parti dell'avvio comuni all'app (`scrivistorie`) e al server (`scrivistorie-server`):
//! la manutenzione periodica e il servizio HTTP con lo spegnimento ordinato.

use std::sync::Arc;

use crate::{router, AppState};

/// Objects in the trash for more than 30 days and unused images are deleted: at startup (in
/// `Core::open`) and then every hour, in the folder open at that moment.
///
/// In the desktop app (no users) it also starts the autolock of the encrypted spaces and the
/// synchronization loop. The periodic work runs in a separate tokio task, one tick per hour:
/// accounts whose grace period after a deletion request is over are deleted, old synchronization tombstones are cleaned,
/// and — for the folder open at that moment — the expired trash and the unused media are
/// deleted. Every step runs on the blocking pool and logs its outcome; a failure never
/// aborts the loop.
pub fn spawn_maintenance(state: &AppState) {
    let state = state.clone();
    #[cfg(feature = "app")]
    if state.users.is_none() {
        // Nell'app: gli spazi cifrati si bloccano da soli dopo un po' senza attività, e la
        // sincronizzazione con il server.
        crate::cifratura::spawn_autolock(&state);
        crate::sincro::spawn(&state);
    }
    tokio::spawn(async move {
        let mut every = tokio::time::interval(std::time::Duration::from_secs(3600));
        every.tick().await;
        loop {
            every.tick().await;
            // Gli account il cui tempo per ripensarci è finito.
            let s2 = state.clone();
            let _ = cs_i18n::spawn_blocking(move || crate::profilo::purge_due(&s2)).await;
            // Le tombstone della sincronizzazione più vecchie del limite.
            if let Some(sync) = state.sync.clone() {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                match cs_i18n::spawn_blocking(move || sync.pulisci_tombstone(now)).await {
                    Ok(Ok(n)) if n > 0 => tracing::info!(tombstone = n, "sincronizzazione: tombstone vecchie cancellate"),
                    Ok(Err(e)) => tracing::warn!("pulizia delle tombstone non riuscita: {e}"),
                    _ => {}
                }
            }
            #[cfg(feature = "app")]
            pulisci_cartella(&state).await;
        }
    });
}

/// Nella cartella aperta in quel momento, se c'è: il cestino scaduto e le immagini non più usate.
#[cfg(feature = "app")]
async fn pulisci_cartella(state: &AppState) {
    let Some(ws) = state.workspace() else { return };
    let core = Arc::clone(&ws.core);
    let media = Arc::clone(&core);
    match cs_i18n::spawn_blocking(move || core.purge_expired_trash()).await {
        Ok(Ok(n)) if n > 0 => tracing::info!(eliminati = n, "cestino: oggetti scaduti eliminati"),
        Ok(Err(e)) => tracing::warn!("pulizia del cestino non riuscita: {e}"),
        _ => {}
    }
    match cs_i18n::spawn_blocking(move || media.purge_unused_media()).await {
        Ok(Ok(n)) if n > 0 => tracing::info!(eliminate = n, "immagini non più usate eliminate"),
        Ok(Err(e)) => tracing::warn!("pulizia delle immagini non riuscita: {e}"),
        _ => {}
    }
}

/// Serves the app until Ctrl+C (or SIGTERM) or the shutdown command arrives.
///
/// Builds the router and serves it on the given listener, recording the connecting address
/// (used by the limit on the public modules, like signup). The shutdown is graceful: it waits
/// for Ctrl+C, SIGTERM or the broadcast `state.shutdown` (used by the shutdown command of the
/// HTTP API), then locks the open encrypted spaces (so the cache snapshot is saved encrypted)
/// and gives the still-open connections (the WebSockets of the panels) three seconds to close
/// before forcing the exit. Returns the [`std::io::Result`] of the serve loop.
pub async fn serve(listener: tokio::net::TcpListener, state: AppState) -> std::io::Result<()> {
    let shutdown = Arc::clone(&state.shutdown);
    #[cfg(feature = "app")]
    let before_exit = state.clone();
    let app = router(state);
    // L'indirizzo di chi si collega serve al limite sui moduli pubblici (iscrizione).
    axum::serve(listener, app.into_make_service_with_connect_info::<std::net::SocketAddr>())
        .with_graceful_shutdown(async move {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = terminate() => {}
                _ = shutdown.notified() => {}
            }
            tracing::info!("arresto");
            // Gli spazi cifrati aperti si bloccano: l'istantanea della cache si salva cifrata.
            #[cfg(feature = "app")]
            crate::cifratura::lock_all(&before_exit).await;
            // Le connessioni ancora aperte (le WebSocket delle schede) hanno qualche istante
            // per chiudersi; poi si esce comunque.
            tokio::spawn(async {
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                tracing::info!("connessioni ancora aperte: uscita");
                std::process::exit(0);
            });
        })
        .await
}

/// SIGTERM (systemd, containers); elsewhere it never arrives.
///
/// On unix, waits for one SIGTERM signal and returns; on other platforms (or when the signal
/// registration fails) it stays pending forever, so the shutdown select only resolves on the
/// other two branches.
async fn terminate() {
    #[cfg(unix)]
    {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
            return;
        }
    }
    std::future::pending::<()>().await
}
