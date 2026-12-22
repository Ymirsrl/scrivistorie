//! `scrivistorie`: the desktop app, one of the three executables of the workspace (with
//! `scrivistorie-server`, crate `cs-server`, for multiple people, and the native window
//! `scrivistorie-app`, crate `cs-app`). One user, on their own computer: the HTTP server runs
//! on localhost and the interface opens in the browser.
//!
//! The binary wraps the `cs_desktop` library (which prepares the port, the token, the data
//! folder and the configuration) and the HTTP machinery of `cs-web`: `cs-web` provides the
//! router, the config format, the WebSocket events and `cs_web::run::serve`, which this
//! program drives.
//!
//! Without arguments it uses the configuration file (`~/.config/scrivistorie/config.toml` on
//! Linux; see `cs_web::config`): fixed port 4321, the work folder chosen last time, the
//! browser opened on the app. On first opening the page asks for the folder.
//!
//! ```text
//! scrivistorie                         # come un'applicazione
//! scrivistorie --data ~/Scrivistorie   # una cartella fissa, senza configurazione
//! ```
//!
//! With `--data` the folder cannot be changed from the app, the default port is random and the
//! token lives in the data folder (handy for development and tests).
//!
//! With `--config-dir` the instance has its own configuration (work folders, token, link to
//! the server, keyrings of the encrypted spaces, people, AI): two instances on the same
//! computer synchronize with two different accounts.
//!
//! ```text
//! scrivistorie --config-dir ~/scrivistorie-bruno       # un'altra istanza, con le sue cartelle
//! scrivistorie --config-dir ~/prova/config --data ~/prova/dati
//! ```
//!
//! The multi-user server is another executable, `scrivistorie-server` (crate `cs-server`).

use clap::Parser;
use cs_desktop::{Args, Avvio, Command, Errore};

/// Program entry point: handles git credentials, then runs the desktop app, printing errors in
/// full rather than in Debug form.
///
/// If the process was started by git to ask for the archive credentials ([`cs_web::git_askpass`])
/// it answers and exits successfully without starting the app. Otherwise the [`Args`] are
/// parsed from the command line and [`run`] is awaited; on success the process exits with
/// success, on failure the error is printed in full on stderr and the exit code is `FAILURE`.
#[tokio::main]
async fn main() -> std::process::ExitCode {
    // Avviato da git per chiedere le credenziali dell'archivio git: risponde e basta.
    if cs_web::git_askpass() {
        return std::process::ExitCode::SUCCESS;
    }
    // Gli errori per esteso, non nella forma di Debug (con le virgolette e i \n).
    match run(Args::parse()).await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Errore: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// Starts the app: the MCP bridge, preparation (or reporting an already running instance), the
/// test-window hooks, maintenance, opening the browser, and serving until shutdown.
///
/// The `mcp-ponte` command hands control to the MCP bridge (which speaks on stdout, so no logs
/// there) and returns. Otherwise logging is initialized and [`cs_desktop::prepara`] runs: if
/// an instance is already running the URL is printed (and opened, if asked) and the function
/// returns; otherwise the prepared state may be fitted with the test window (`FinestraDiProva`)
/// when the `SCRIVISTORIE_FINESTRA_PROVA` variable is set, which also "opens" the files listed
/// in `SCRIVISTORIE_FINESTRA_APRI`. Then the hourly maintenance is spawned, the URL is printed
/// (and opened in the browser when requested), and the HTTP server runs until
/// [`cs_web::run::serve`] returns. A non-empty `file_token` is announced so the user knows the
/// token is stable across launches.
async fn run(args: Args) -> Result<(), Errore> {
    // Il ponte MCP parla su stdout: niente log lì.
    if let Some(Command::McpPonte) = args.command {
        return cs_desktop::mcp_ponte().await;
    }
    cs_desktop::init_log();
    let p = match cs_desktop::prepara(args).await? {
        Avvio::Pronto(p) => p,
        Avvio::GiaInEsecuzione { url, scrivistorie, apri_browser } => {
            if scrivistorie {
                println!("Scrivistorie è già in esecuzione.");
                println!("Apri: {url}");
            } else {
                println!("L'indirizzo è già in uso da un altro programma, o da Scrivistorie avviato con un altro token.");
                println!("Prova ad aprire: {url}");
            }
            if apri_browser {
                let _ = cs_web::reveal::open_url(&url);
            }
            return Ok(());
        }
    };
    let mut p = p;
    // Per le prove nel browser delle funzioni della finestra (docs/app.md): «salva con nome»
    // senza finestra di dialogo, nella cartella data.
    if let Some(dir) = std::env::var_os("SCRIVISTORIE_FINESTRA_PROVA") {
        p.state = p.state.clone().with_finestra(Box::new(FinestraDiProva(dir.into())));
        // I file «aperti con l'app», come li darebbe la finestra (separati da a capo).
        if let (Some(f), Some(list)) = (&p.state.finestra, std::env::var_os("SCRIVISTORIE_FINESTRA_APRI")) {
            for path in list.to_string_lossy().lines().filter(|l| !l.trim().is_empty()) {
                f.apri(path.trim().into());
            }
        }
    }
    cs_web::run::spawn_maintenance(&p.state);
    println!("Apri: {}", p.url);
    if let Some(f) = &p.file_token {
        println!("(il token resta lo stesso ai prossimi avvii; per cambiarlo cancella {})", f.display());
    }
    if p.apri_browser {
        if let Err(e) = cs_web::reveal::open_url(&p.url) {
            tracing::warn!("browser non aperto: {e}");
        }
    }
    cs_web::run::serve(p.listener, p.state).await?;
    println!("Scrivistorie è spento.");
    Ok(())
}

/// The test window: "save as" always answers a file of the given folder, with the proposed
/// name; "choose a folder" answers `<folder>/cartella-scelta`.
///
/// Stubbed window used by the browser tests of the window functions (see docs/app.md): it
/// implements [`cs_web::finestra::Finestra`] without any real dialog. It holds the
/// folder given with `SCRIVISTORIE_FINESTRA_PROVA`.
struct FinestraDiProva(std::path::PathBuf);

impl cs_web::finestra::Finestra for FinestraDiProva {
    /// "Save as": answers the proposed name inside the test folder.
    ///
    /// Creates the folder if needed and returns `<folder>/<name>`; `None` only when the folder
    /// cannot be created. The suggested folder argument is ignored.
    fn salva_con_nome(&self, nome: &str, _cartella: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
        std::fs::create_dir_all(&self.0).ok()?;
        Some(self.0.join(nome))
    }

    /// "Choose a folder": answers `<folder>/cartella-scelta`.
    ///
    /// Always returns `Some(self.0 / "cartella-scelta")` regardless of the starting folder, so
    /// the tests have a predictable answer.
    fn scegli_cartella(&self, _inizio: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
        Some(self.0.join("cartella-scelta"))
    }
}
