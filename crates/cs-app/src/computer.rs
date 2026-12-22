//! `scrivistorie-app` on a computer: Scrivistorie in a native window (phase 7, `docs/app.md`).
//!
//! It is the same app as `scrivistorie` (crate `cs-desktop`): same arguments, same
//! configuration, same local HTTP server, in the same process. Instead of the browser it
//! opens a window (Tauri: WebKitGTK on Linux, WebKit on macOS, WebView2 on Windows) on the
//! server. The interface is the same; the window adds:
//!
//! - **a single instance**: a second launch brings the existing window to the front;
//! - **remembered window position and size**;
//! - **external links in the system browser** (the window only shows the app);
//! - **save-as** for exports and packages (`cs_web::finestra`);
//! - **closing the window** saves the pending text and shuts down the server;
//! - **`.scst` packages** opened with a double click (or given as an argument, or opened
//!   while the app is already running): the page asks in which space to import them;
//! - **choosing the working folder** with the system dialog.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use cs_desktop::{Args, Avvio, Command, Pronto};
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

/// The label of the main window.
const FINESTRA: &str = "principale";

/// What opens the window.
enum Modo {
    /// This app's server, to start.
    Server(Box<Pronto>),
    /// Scrivistorie is already running (same version, in the browser): the window opens on
    /// that, and closing it does not shut it down.
    Ospite(String),
    /// Do not start: the reason, in a message window.
    Errore(String),
}

/// The system dialogs: "Save", "Choose a folder".
struct SalvaConNome(AppHandle);

impl cs_web::finestra::Finestra for SalvaConNome {
    /// The system "Save" dialog, as `Finestra::salva_con_nome`.
    ///
    /// Opens a blocking save dialog titled with the app's translation, given name and
    /// optional starting folder, parented to the main window; returns the chosen path or
    /// `None` if the user cancelled.
    fn salva_con_nome(&self, nome: &str, cartella: Option<&Path>) -> Option<PathBuf> {
        let mut d = self.0.dialog().file().set_title(cs_i18n::tr("app-dialog-save")).set_file_name(nome);
        // Il filtro del tipo: con questo i dialoghi del portale (flatpak, KDE) aggiungono
        // l'estensione a un nome cambiato.
        if let Some(ext) = Path::new(nome).extension().and_then(|e| e.to_str()).filter(|e| !e.is_empty()) {
            d = d.add_filter(ext.to_uppercase(), &[ext]);
        }
        if let Some(c) = cartella {
            d = d.set_directory(c);
        }
        if let Some(w) = self.0.get_webview_window(FINESTRA) {
            d = d.set_parent(&w);
        }
        d.blocking_save_file()?.into_path().ok()
    }

    /// The system "Choose a folder" dialog, as `Finestra::scegli_cartella`.
    ///
    /// Opens a blocking folder picker, optionally from a starting folder, parented to the
    /// main window; returns the chosen path or `None` if the user cancelled.
    fn scegli_cartella(&self, inizio: Option<&Path>) -> Option<PathBuf> {
        let mut d = self.0.dialog().file().set_title(cs_i18n::tr("app-dialog-folder"));
        if let Some(c) = inizio {
            d = d.set_directory(c);
        }
        if let Some(w) = self.0.get_webview_window(FINESTRA) {
            d = d.set_parent(&w);
        }
        d.blocking_pick_folder()?.into_path().ok()
    }
}

/// The arguments without the files to open (`*.scst` packages), and the files, with their
/// path made absolute against `cwd`.
fn separa_file(argv: impl IntoIterator<Item = OsString>, cwd: &Path) -> (Vec<OsString>, Vec<PathBuf>) {
    let (mut args, mut files) = (Vec::new(), Vec::new());
    for (i, a) in argv.into_iter().enumerate() {
        let p = PathBuf::from(&a);
        if i > 0 && !a.to_string_lossy().starts_with('-') && cs_web::finestra::file_da_aprire(&p) {
            files.push(if p.is_absolute() { p } else { cwd.join(p) });
        } else {
            args.push(a);
        }
    }
    (args, files)
}

/// Queues the opened files and notifies the page (which asks where to import them).
///
/// No-op when there are no files or when this window has no server state. Files are queued
/// in the given order; afterwards the page hook `window.__scrivistorieAperti` is invoked, if
/// present.
fn apri_file(app: &AppHandle, files: Vec<PathBuf>) {
    if files.is_empty() {
        return;
    }
    let Some(f) = app.try_state::<Arc<cs_web::finestra::FinestraState>>() else {
        tracing::warn!("file non aperti: questa finestra non ha il suo server");
        return;
    };
    for p in files {
        f.apri(p);
    }
    if let Some(w) = app.get_webview_window(FINESTRA) {
        let _ = w.eval("window.__scrivistorieAperti && window.__scrivistorieAperti()");
    }
}

/// Entry point: handles git-askpass, parses the arguments, builds the runtime, prepares
/// the window, and returns the app's exit code.
///
/// Exits early (success) for the git-askpass case, and runs the MCP bridge to completion
/// when the `mcp-ponte` command is given. On Linux it disables the WebKitGTK DMA-BUF
/// renderer unless the environment overrides it, which avoids blank windows on some GPUs.
/// Returns a non-zero [`ExitCode`](std::process::ExitCode) when the runtime or the UI fails to start.
pub fn avvia() -> std::process::ExitCode {
    // Avviato da git per chiedere le credenziali dell'archivio git: risponde e basta.
    if cs_web::git_askpass() {
        return std::process::ExitCode::SUCCESS;
    }
    let cwd = std::env::current_dir().unwrap_or_default();
    let (argv, aperti) = separa_file(std::env::args_os(), &cwd);
    let args = Args::parse_from(argv);
    let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("Errore: {e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    // Il ponte MCP per gli agenti AI (lo avvia il server con questo stesso eseguibile).
    if let Some(Command::McpPonte) = args.command {
        return match rt.block_on(cs_desktop::mcp_ponte()) {
            Ok(()) => std::process::ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("Errore: {e}");
                std::process::ExitCode::FAILURE
            }
        };
    }
    cs_desktop::init_log();
    // WebKitGTK con alcuni driver (NVIDIA, certe configurazioni Wayland) disegna una finestra
    // vuota con il rendering DMA-BUF: lo si spegne, se chi avvia non ha deciso altro.
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }
    tauri::async_runtime::set(rt.handle().clone());

    // Una sola istanza, tranne con una cartella o una configurazione date a mano (prove, più
    // istanze con account diversi).
    let unica = args.data.is_none() && args.config.is_none() && args.config_dir.is_none();
    let modo = match rt.block_on(cs_desktop::prepara(Args { no_browser: true, ..args })) {
        Ok(Avvio::Pronto(p)) => Modo::Server(p),
        Ok(Avvio::GiaInEsecuzione { url, scrivistorie: true, .. }) => Modo::Ospite(url),
        Ok(Avvio::GiaInEsecuzione { url, scrivistorie: false, .. }) => Modo::Errore(format!(
            "L'indirizzo di Scrivistorie è già usato da un altro programma, o da Scrivistorie avviato con un altro token.\n\n{}",
            url.split('?').next().unwrap_or(&url)
        )),
        Err(e) => Modo::Errore(cs_i18n::tr!("app-not-started", e = e)),
    };
    // Il thread dell'interfaccia dentro il runtime: il server e la manutenzione partono da lì.
    let _dentro = rt.enter();
    match esegui(modo, unica, aperti) {
        Ok(code) => std::process::ExitCode::from(code),
        Err(e) => {
            eprintln!("Errore: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// Opens the window and runs the UI until exit; returns the exit code.
///
/// Registers the single-instance and window-state plugins, starts the server if this app
/// owns it, and intercepts the window close to save pending text and shut the server down
/// (with a timed fallback). On macOS, files opened through the system arrive as `RunEvent`
/// events and are queued here. Returns `Ok(code)` with the code from `ExitRequested`, or
/// `Err` when the Tauri context cannot be built.
fn esegui(modo: Modo, unica: bool, aperti: Vec<PathBuf>) -> Result<u8, Box<dyn std::error::Error>> {
    let mut builder = tauri::Builder::default();
    if unica {
        // Un secondo avvio (anche un doppio clic su un pacchetto): la finestra che c'è, in primo
        // piano, con i suoi file.
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            if let Some(w) = app.get_webview_window(FINESTRA) {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
            let (_, files) = separa_file(args.into_iter().map(OsString::from), Path::new(&cwd));
            apri_file(app, files);
        }));
    }
    // Il server (se è di questa app) e il segnale per spegnerlo.
    let shutdown = match &modo {
        Modo::Server(p) => Some(Arc::clone(&p.state.shutdown)),
        _ => None,
    };
    let chiusura = Arc::new(AtomicBool::new(false));
    let app = builder
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            let handle = app.handle().clone();
            let (url, server) = match modo {
                Modo::Errore(msg) => {
                    tracing::error!("{msg}");
                    let h = handle.clone();
                    handle.dialog().message(msg).title("Scrivistorie").kind(MessageDialogKind::Error).show(move |_| h.exit(1));
                    return Ok(());
                }
                Modo::Ospite(url) => (url, false),
                Modo::Server(p) => {
                    let Pronto { listener, state, url, .. } = *p;
                    let state = state.with_finestra(Box::new(SalvaConNome(handle.clone())));
                    if let Some(f) = &state.finestra {
                        for p in aperti {
                            f.apri(p);
                        }
                        app.manage(Arc::clone(f));
                    }
                    cs_web::run::spawn_maintenance(&state);
                    let h = handle.clone();
                    tauri::async_runtime::spawn(async move {
                        if let Err(e) = cs_web::run::serve(listener, state).await {
                            tracing::error!("server: {e}");
                        }
                        tracing::info!("server spento: chiudo la finestra");
                        h.exit(0);
                    });
                    (url, true)
                }
            };
            apri_finestra(app, &url, server)?;
            Ok(())
        })
        .on_window_event(move |window, event| {
            let WindowEvent::CloseRequested { api, .. } = event else { return };
            if window.label() != FINESTRA {
                return;
            }
            // Una seconda richiesta mentre si chiude: si chiude e basta.
            if chiusura.swap(true, Ordering::SeqCst) {
                return;
            }
            api.prevent_close();
            // La pagina salva il testo in sospeso e (se il server è suo) lo spegne: allo
            // spegnimento l'app esce. Se la pagina non risponde, si esce lo stesso.
            if let Some(w) = window.app_handle().get_webview_window(FINESTRA) {
                let _ = w.eval("window.__scrivistorieEsci ? window.__scrivistorieEsci() : null");
            }
            let h = window.app_handle().clone();
            let shutdown = shutdown.clone();
            tauri::async_runtime::spawn(async move {
                match shutdown {
                    Some(s) => {
                        tokio::time::sleep(Duration::from_secs(6)).await;
                        tracing::warn!("la pagina non ha spento il server: lo spengo io");
                        s.notify_waiters();
                        tokio::time::sleep(Duration::from_secs(4)).await;
                    }
                    None => tokio::time::sleep(Duration::from_millis(1500)).await,
                }
                h.exit(0);
            });
        })
        .build(tauri::generate_context!())?;
    let code = Arc::new(std::sync::atomic::AtomicI32::new(0));
    let c2 = Arc::clone(&code);
    app.run(move |_app, event| {
        // macOS: i file aperti con l'app arrivano come evento.
        #[cfg(target_os = "macos")]
        if let RunEvent::Opened { urls } = &event {
            apri_file(_app, urls.iter().filter_map(|u| u.to_file_path().ok()).filter(|p| cs_web::finestra::file_da_aprire(p)).collect());
        }
        if let RunEvent::Exit = event {
            tracing::info!("Scrivistorie è chiuso");
        }
        if let RunEvent::ExitRequested { code: Some(c), .. } = event {
            c2.store(c, Ordering::SeqCst);
        }
    });
    Ok(u8::try_from(code.load(Ordering::SeqCst)).unwrap_or(1))
}

/// The main window on the server's address.
///
/// Sets title, size and centering, an initialization script exposing
/// `window.__SCRIVISTORIE_APP__`, and navigation rules: document-title changes update the
/// window title, and any navigation outside the app's origin (`about:blank` aside) is opened
/// externally instead. Errors when the URL does not parse or the window cannot be built.
fn apri_finestra(app: &tauri::App, url: &str, server: bool) -> Result<(), Box<dyn std::error::Error>> {
    let url: Url = url.parse()?;
    let origine = url.origin();
    let interna = {
        let origine = origine.clone();
        move |u: &Url| u.origin() == origine || u.as_str() == "about:blank"
    };
    let interna2 = interna.clone();
    WebviewWindowBuilder::new(app, FINESTRA, WebviewUrl::External(url))
        .title("Scrivistorie")
        .inner_size(1280.0, 860.0)
        .min_inner_size(640.0, 420.0)
        .center()
        // La pagina sa di essere nella finestra (salva con nome, link, chiusura).
        .initialization_script(format!("window.__SCRIVISTORIE_APP__ = {{ server: {server} }};"))
        .on_document_title_changed(|w, title| {
            let _ = w.set_title(if title.trim().is_empty() { "Scrivistorie" } else { &title });
        })
        // Fuori dall'app: nel browser del sistema.
        .on_navigation(move |u| {
            if interna(u) {
                return true;
            }
            apri_fuori(u);
            false
        })
        .on_new_window(move |u, _features| {
            if !interna2(&u) {
                apri_fuori(&u);
            }
            NewWindowResponse::Deny
        })
        .build()?;
    Ok(())
}

/// Opens a web or mail link in the system's browser (or mail program).
///
/// Only `http`, `https` and `mailto` are relayed to [`cs_web::reveal::open_url`]; any other
/// scheme (for example `file:` or a custom protocol) is logged as blocked navigation.
fn apri_fuori(u: &Url) {
    if matches!(u.scheme(), "http" | "https" | "mailto") {
        if let Err(e) = cs_web::reveal::open_url(u.as_str()) {
            tracing::warn!("link non aperto: {e}");
        }
    } else {
        tracing::info!(url = %u, "navigazione fuori dall'app bloccata");
    }
}
