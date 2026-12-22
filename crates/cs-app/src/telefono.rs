//! Scrivistorie on a phone (`docs/mobile.md`): the same local server as on the computer, in the
//! app's process, shown by the system web view.
//!
//! What differs from the computer:
//!
//! - **everything stays in the app's private folder**: configuration and working folder. There
//!   is no folder to choose, and no command line;
//! - **the system keyring is the Android Keystore** (`cs_ai::chiavi`): the secrets are in a
//!   private file, encrypted by a key that never leaves the Keystore. Everything else in the
//!   private folder is left out of the backups by the manifest;
//! - **the port may be taken by another app**, which must not receive the token: the port is
//!   tried before, and if it is taken a free one is used;
//! - **the system suspends the app** in the background: when it comes back a sync round starts
//!   at once, instead of waiting for a connection that died in the meantime to time out.

use std::net::{SocketAddr, TcpListener};
use std::path::Path;
use std::sync::Arc;

use clap::Parser;
use cs_desktop::{Args, Avvio, Errore, Pronto};
use cs_web::config::{Config, CONFIG_FILE};
use cs_web::sincro::SyncEngine;
use tauri::{AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_opener::OpenerExt;

/// The label of the only window.
const FINESTRA: &str = "principale";

/// Entry point, called by the system activity: starts the server and opens the page on it.
#[tauri::mobile_entry_point]
pub fn avvia() {
    let esito = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let dati = app.path().app_data_dir()?;
            // Il registro in un file: sul telefono l'uscita standard non va da nessuna parte. Si
            // legge con `adb shell run-as <pacchetto> cat files/scrivistorie.log` (APK di prova).
            let _ = std::fs::create_dir_all(&dati);
            cs_desktop::init_log_file(&dati.join("scrivistorie.log"));
            let (url, sincro) = tauri::async_runtime::block_on(avvia_server(&dati)).map_err(|e| {
                tracing::error!("Scrivistorie non si avvia: {e}");
                e as Box<dyn std::error::Error>
            })?;
            app.manage(sincro);
            apri_finestra(app.handle(), &url)
        })
        .build(tauri::generate_context!());
    match esito {
        Ok(app) => app.run(|app, evento| {
            if matches!(evento, RunEvent::WindowEvent { event: WindowEvent::Resumed, .. }) {
                if let Some(sincro) = app.try_state::<Arc<SyncEngine>>() {
                    tracing::debug!("di nuovo in primo piano: giro di sincronizzazione");
                    sincro.wake();
                }
            }
        }),
        Err(e) => tracing::error!("Scrivistorie: {e}"),
    }
}

/// The model of the phone («Pixel 7»), for the name proposed when linking to a server.
///
/// `None` when the system does not tell it (or is not Android).
fn modello() -> Option<String> {
    let out = std::process::Command::new("getprop").arg("ro.product.model").output().ok()?;
    let nome = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (!nome.is_empty()).then_some(nome)
}

/// Starts the server on the folders inside `dati` and returns the address to open, with the
/// token, and the sync engine to wake when the app comes back.
///
/// The first time it creates the working folder and the configuration that points to it.
/// Errors when the folders cannot be written or the server does not start.
async fn avvia_server(dati: &Path) -> Result<(String, Arc<SyncEngine>), Errore> {
    // `HOME` manca, o è la radice del sistema.
    std::env::set_var("HOME", dati);
    // Il nome del computer, che su Android non c'è («localhost»): quello del telefono.
    if let Some(nome) = modello() {
        std::env::set_var("HOSTNAME", nome);
    }

    let config_dir = dati.join("config");
    std::fs::create_dir_all(&config_dir)?;
    let file = config_dir.join(CONFIG_FILE);
    let nuova = !file.exists();
    let mut cfg = Config::load(&file)?;
    if !cfg.current.as_deref().is_some_and(Path::is_dir) {
        let cartella = dati.join("Scrivistorie");
        std::fs::create_dir_all(&cartella)?;
        cfg.use_folder(&cartella);
    }
    if nuova {
        cfg.bind = porta_libera()?;
    }
    cfg.save(&file)?;

    let mut args = Args::parse_from(["scrivistorie", "--no-browser"]);
    args.config_dir = Some(config_dir);
    // La porta resta la stessa finché si può (la pagina ricorda le sue scelte per indirizzo).
    // Se la tiene un'altra app non le si parla: `prepara` le manderebbe il token.
    if TcpListener::bind(cfg.bind).is_err() {
        tracing::warn!("la porta {} è occupata: ne uso un'altra", cfg.bind.port());
        args.bind = Some(([127, 0, 0, 1], 0).into());
    }
    let Avvio::Pronto(pronto) = cs_desktop::prepara(args).await? else {
        return Err("la porta di Scrivistorie è occupata".into());
    };
    let Pronto { listener, state, url, .. } = *pronto;
    // Le versioni di prova di prima tenevano le chiavi in file.
    let link = Arc::clone(&state.link);
    cs_i18n::spawn_blocking(move || link.sposta_nel_portachiavi()).await?;
    cs_web::run::spawn_maintenance(&state);
    let sincro = Arc::clone(&state.sincro);
    tokio::spawn(async move {
        if let Err(e) = cs_web::run::serve(listener, state).await {
            tracing::error!("server: {e}");
        }
    });
    Ok((url, sincro))
}

/// A loopback address with a port that is free now.
fn porta_libera() -> std::io::Result<SocketAddr> {
    TcpListener::bind(("127.0.0.1", 0))?.local_addr()
}

/// Opens the page of the server; links to other sites go to the system's browser.
///
/// Only `http`, `https` and `mailto` leave the app; any other scheme is blocked.
fn apri_finestra(app: &AppHandle, url: &str) -> Result<(), Box<dyn std::error::Error>> {
    let url: Url = url.parse()?;
    let origine = url.origin();
    let fuori = app.clone();
    WebviewWindowBuilder::new(app, FINESTRA, WebviewUrl::External(url))
        // La pagina sa di essere sul telefono (`web/src/telefono.js`).
        .initialization_script("window.__SCRIVISTORIE_TELEFONO__ = true;")
        .on_navigation(move |u| {
            if u.origin() == origine || u.as_str() == "about:blank" {
                return true;
            }
            if matches!(u.scheme(), "http" | "https" | "mailto") {
                // In un altro thread: qui siamo in quello dell'interfaccia, che `open_url`
                // aspetta. Chiamato da qui, l'app si blocca.
                let (fuori, u) = (fuori.clone(), u.clone());
                std::thread::spawn(move || {
                    if let Err(e) = fuori.opener().open_url(u.as_str(), None::<&str>) {
                        tracing::warn!("link non aperto: {e}");
                    }
                });
            } else {
                tracing::info!(schema = u.scheme(), "navigazione fuori dall'app bloccata");
            }
            false
        })
        .build()?;
    Ok(())
}
