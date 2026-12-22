//! `scrivistorie-server`: the Scrivistorie server for multiple people. It keeps the accounts
//! (registration, login, administration: see `docs/utenti.md`) and the sync of the apps,
//! which only sees encrypted envelopes (`docs/sincronizzazione.md`). The spaces are written
//! in the app: in the browser there is only the account page.
//!
//! ```text
//! scrivistorie-server                                   # with /etc/scrivistorie/server.toml
//! scrivistorie-server --config ./server.toml
//! scrivistorie-server --data /srv/scrivistorie --bind 0.0.0.0:4321 --url https://storie.esempio.it
//! scrivistorie-server --data /srv/scrivistorie utenti elenco
//! scrivistorie-server --data /srv/scrivistorie utenti invito --admin
//! scrivistorie-server --data /srv/scrivistorie utenti reimposta anna
//! ```
//!
//! Command-line options take precedence over the file. In the network a HTTPS proxy must be
//! put in front: the passwords travel in the login form.

mod config;
mod lingua;
mod posta;

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::{Parser, Subcommand};
use cs_web::{AppState, AuthConfig, Users};
use tracing_subscriber::EnvFilter;

use crate::config::ServerConfig;

/// The server's command-line arguments.
#[derive(Parser)]
#[command(name = "scrivistorie-server", version, about = "Scrivistorie per più persone")]
struct Args {
    // Le quattro opzioni di base si leggono anche dall'ambiente (2 dicembre 2026): nel
    // container le fissa l'immagine, e `docker exec … utenti invito --admin` le trova da solo.
    // La riga di comando vale più della variabile, la variabile più del file.
    /// Configuration file. Default: /etc/scrivistorie/server.toml, if present.
    #[arg(long, global = true, env = "SCRIVISTORIE_CONFIG")]
    config: Option<PathBuf>,

    /// Data folder (accounts, sync).
    #[arg(long, global = true, env = "SCRIVISTORIE_DATA")]
    data: Option<PathBuf>,

    /// Listening address. Default: 127.0.0.1:4321.
    #[arg(long, env = "SCRIVISTORIE_BIND")]
    bind: Option<SocketAddr>,

    /// Public address (for example https://storie.esempio.it), for the full links: the first
    /// invitation at startup, those of the command line.
    #[arg(long, global = true, env = "SCRIVISTORIE_URL")]
    url: Option<String>,

    /// Additional allowed origin (repeatable), in addition to that of --url.
    #[arg(long = "allow-origin")]
    allow_origin: Vec<String>,

    #[command(subcommand)]
    command: Option<Command>,
}

/// The commands: without one, the program starts the server.
#[derive(Subcommand)]
enum Command {
    /// Account management.
    Utenti {
        #[command(subcommand)]
        action: UsersCmd,
    },
    /// Pacchetti di lingua: chiavi, preparazione, controllo, installazione.
    Lingua {
        #[command(subcommand)]
        action: lingua::LinguaCmd,
    },
}

/// The account subcommands.
#[derive(Subcommand)]
enum UsersCmd {
    /// Lists the accounts.
    Elenco,
    /// Creates an invite for a new account.
    Invito {
        /// The account will be an administrator.
        #[arg(long)]
        admin: bool,
    },
    /// Creates a link to choose a new password.
    Reimposta {
        /// Username.
        username: String,
    },
    /// Copies the accounts database (system.db) into a new file, even while the server runs.
    Copia {
        /// The backup file (it must not exist).
        file: PathBuf,
    },
}

/// The full link if the server address is known; otherwise just the path.
///
/// Joins `base` (trailing slash stripped) and `path`; without a base it prints a
/// placeholder `<indirizzo del server>` before the path.
fn full_link(base: Option<&str>, path: &str) -> String {
    match base {
        Some(b) => format!("{}{path}", b.trim_end_matches('/')),
        None => format!("<indirizzo del server>{path}"),
    }
}

/// Runs an account-management subcommand: list, invite, reset password, backup.
///
/// Opens the users database at `data` and executes `action`, printing the results (invite and
/// reset links use `base` to build a full URL). Errors surface as `Box<dyn Error>` from the
/// users store or the subcommand.
fn users_command(data: &Path, base: Option<&str>, action: UsersCmd) -> Result<(), Box<dyn std::error::Error>> {
    let users = Users::open(data)?;
    match action {
        UsersCmd::Elenco => {
            if users.is_empty() {
                println!("Nessun account. Al prossimo avvio si stampa l'invito per il primo amministratore.");
            }
            for u in users.list() {
                let mut tags = Vec::new();
                if u.admin {
                    tags.push("amministratore");
                }
                if u.disabled {
                    tags.push("disattivato");
                }
                let tags = if tags.is_empty() { String::new() } else { format!(" ({})", tags.join(", ")) };
                let email = u.email.as_deref().unwrap_or("-");
                println!("{:<20} {:<32} {}{tags}", u.username, email, u.name);
            }
        }
        UsersCmd::Invito { admin } => {
            let token = users.create_invite(None, admin)?;
            println!("Invito{}, valido {} giorni:", if admin { " per un amministratore" } else { "" }, cs_users::INVITE_DAYS);
            println!("{}", full_link(base, &format!("/invito/{token}")));
        }
        UsersCmd::Reimposta { username } => {
            let user = users.find(&username).ok_or_else(|| format!("non c'è nessun utente «{username}»"))?;
            let token = users.create_reset(None, user.id)?;
            println!("Link per una password nuova di {}, valido {} giorni:", user.username, cs_users::INVITE_DAYS);
            println!("{}", full_link(base, &format!("/invito/{token}")));
        }
        UsersCmd::Copia { file } => {
            users.backup(&file)?;
            println!("Copia degli account in {}.", file.display());
        }
    }
    Ok(())
}

/// Program entry point: starts the server or runs a subcommand, printing errors in
/// full rather than in Debug form.
///
/// Returns a non-zero exit code when startup or the subcommand fails.
#[tokio::main]
async fn main() -> std::process::ExitCode {
    // Gli errori per esteso, non nella forma di Debug (con le virgolette e i \n).
    match run(Args::parse()).await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Errore: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// Runs the subcommand, if there is one; otherwise starts the server: tracing, configuration,
/// accounts, mail, captcha, trusted proxies, the sync store, and then serves until shutdown.
///
/// Resolves the configuration (file overridden by `--data`/`--bind`/`--url`), opens the
/// accounts database and prints the first-admin invite or the reset hint, builds the mail
/// sender, the captcha options and the trusted-proxy list, opens the sync store, and passes
/// everything to `cs_web::run::serve`. Errors either abort before serving or surface from
/// serving itself.
async fn run(args: Args) -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();
    let file = ServerConfig::load(args.config.as_deref())?;
    let cfg = file.with_args(args.data.clone(), args.bind, args.url.clone());
    // I comandi `lingua` che non toccano la cartella dei dati (chiave, pacchetto, controlla) la
    // chiedono solo quando serve.
    if let Some(Command::Lingua { action }) = args.command {
        return lingua::esegui(cfg.data.as_deref(), cfg.lingue.catalogo.as_deref(), action);
    }
    let data = cfg.data.clone().ok_or("manca la cartella dei dati: --data, o `data` nel file di configurazione")?;

    if let Some(Command::Utenti { action }) = args.command {
        return users_command(&data, cfg.url.as_deref(), action);
    }

    let bind = cfg.bind;
    if !bind.ip().is_loopback() {
        tracing::warn!("in ascolto su {bind}: le password viaggiano in rete, metti davanti un proxy HTTPS");
    }
    let listener = tokio::net::TcpListener::bind(bind).await?;
    let addr = listener.local_addr()?;

    // Origini ammesse: l'indirizzo pubblico, quelli locali (per chi apre da 127.0.0.1) e
    // quelli in più dalla riga di comando.
    let mut allowed_origins = AuthConfig::local_origins(addr.port());
    allowed_origins.extend(cfg.url.iter().map(|u| u.trim_end_matches('/').to_owned()));
    allowed_origins.extend(args.allow_origin);

    let mut state = AppState::with_workspace(None, Arc::new(AuthConfig { token: None, allowed_origins }), None, false);
    state.build = Arc::from(cs_web::build_id().as_str());
    let users = Arc::new(Users::open(&data)?);
    // Senza account, il primo si crea con un invito da amministratore stampato qui.
    if users.is_empty() {
        let token = users.create_invite(None, true)?;
        let base = cfg.url.clone().unwrap_or_else(|| format!("http://{addr}"));
        println!("Nessun account: crea quello dell'amministratore da questo link (valido {} giorni):", cs_users::INVITE_DAYS);
        println!("{}", full_link(Some(&base), &format!("/invito/{token}")));
    } else {
        // Chi resta fuori (password dimenticata, prima che arrivino le mail) rientra da qui.
        let exe = std::env::args().next().unwrap_or_else(|| "scrivistorie-server".into());
        println!("Password dimenticata? Un link per sceglierne una nuova: {exe} --data {} utenti reimposta <nome-utente>", data.display());
    }
    // Le mail e le iscrizioni.
    let postino = match &cfg.mail {
        Some(m) => {
            let p = posta::Postino::new(m)?;
            println!("{}.", p.describe());
            if cfg.url.is_none() {
                println!(
                    "Attenzione: manca l'indirizzo pubblico del server (--url, o url nel file): i link nelle mail useranno {}, che fuori da questo computer non funziona.",
                    format_args!("http://{addr}")
                );
            }
            if let Err(e) = p.check_dns().await {
                println!("Attenzione: {e}.");
            }
            Some(Arc::new(p))
        }
        None => None,
    };
    let mode_locked = cfg.iscrizioni.modalita.as_deref().and_then(cs_users::iscrizione::Mode::parse);
    // La verifica automatica dei moduli pubblici.
    let captcha = cfg.captcha.options()?;
    match (&captcha.esterno, captcha.attivo) {
        (_, false) => println!("Attenzione: verifica automatica dei moduli pubblici spenta ([captcha] attivo = false)."),
        (None, true) => println!("Verifica automatica dei moduli pubblici: prova di lavoro (difficoltà {}).", captcha.difficolta),
        (Some(e), true) => println!("Verifica automatica dei moduli pubblici: prova di lavoro (difficoltà {}) e {:?}.", captcha.difficolta, e.servizio),
    }
    // Da quali proxy si accetta l'indirizzo vero di chi si collega.
    let proxy_fidati = cfg.rete.proxy_fidati()?;
    if proxy_fidati.is_empty() {
        if !addr.ip().is_loopback() {
            println!("Proxy fidati: nessuno, solo loopback. Dietro un proxy in un container (Traefik) indica la sua rete con SCRIVISTORIE_PROXY_FIDATI, o il server vede tutti con l'indirizzo del proxy.");
        }
    } else {
        println!("Proxy fidati: {}.", proxy_fidati.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(", "));
    }
    let options = cs_web::ServerOptions {
        url: cfg.url.clone(),
        mail: postino.is_some(),
        mode_locked,
        termini: cfg.iscrizioni.termini.clone(),
        privacy: cfg.iscrizioni.privacy.clone(),
        pagine: Some(data.join("pagine")),
        clausole: cfg.iscrizioni.clausole.iter().map(|c| c.trim().to_owned()).filter(|c| !c.is_empty()).collect(),
        domini: cfg.iscrizioni.domini.clone(),
        captcha: captcha.clone(),
        proxy_fidati: proxy_fidati.clone(),
    };
    let mode = mode_locked.unwrap_or_else(|| users.mode());
    match (postino.is_some(), mode.open()) {
        (true, _) => println!("Iscrizioni: {} (si cambia da Utenti…{}).", mode.as_str(), if mode_locked.is_some() { ", ma è fissata nel file" } else { "" }),
        (false, true) => println!("Iscrizioni: solo su invito, perché il server non spedisce mail (manca [mail] nel file di configurazione)."),
        (false, false) => {}
    }
    // I testi che l'iscrizione chiede di accettare: un indirizzo nel file o un file qui.
    for (name, url) in [("termini", &cfg.iscrizioni.termini), ("privacy", &cfg.iscrizioni.privacy)] {
        let file = data.join("pagine").join(format!("{name}.md"));
        if url.is_none() && !file.exists() && mode.open() && postino.is_some() {
            println!("Attenzione: manca il testo «{name}» per l'iscrizione: scrivilo in {} (Markdown) o indica [iscrizioni] {name} = \"https://…\".", file.display());
        }
    }
    posta::spawn(Arc::clone(&users), postino);
    // La sincronizzazione: solo buste, in <dati>/sync.
    let sync = {
        let (dir, limiti) = (data.join("sync"), cfg.sincronizzazione.limiti());
        tokio::task::spawn_blocking(move || cs_sync::SyncStore::open(&dir, limiti)).await??
    };
    println!(
        "Sincronizzazione: {} per persona, file fino a {} MB.",
        match cfg.sincronizzazione.quota_mb {
            0 => "spazio senza limite".to_owned(),
            q => format!("{q} MB"),
        },
        cfg.sincronizzazione.max_file_mb
    );
    // I pacchetti di lingua: in <dati>/lingue, osservata (anche `scrivistorie-server lingua …`).
    let state = state
        .with_users(users)
        .with_server_options(options)
        .with_sync(Arc::new(sync))
        .with_lingue_dir(data.join(cs_web::LINGUE_DIR))
        .with_lingue_catalogo(cfg.lingue.catalogo.as_deref());
    cs_web::run::spawn_maintenance(&state);

    tracing::info!(cartella = %data.display(), "Scrivistorie (server) in ascolto su http://{addr}");
    println!("Apri: {}", cfg.url.clone().unwrap_or_else(|| format!("http://{addr}/")));
    cs_web::run::serve(listener, state).await?;
    println!("Scrivistorie è spento.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    /// The environment variables the Docker image uses (`Dockerfile`, `deploy/`): renaming
    /// them here would break the containers already in the wild.
    #[test]
    fn opzioni_dall_ambiente() {
        let cmd = Args::command();
        let env = |name: &str| {
            let a = cmd.get_arguments().find(|a| a.get_id() == name).unwrap();
            a.get_env().map(|e| e.to_string_lossy().into_owned())
        };
        assert_eq!(env("config").as_deref(), Some("SCRIVISTORIE_CONFIG"));
        assert_eq!(env("data").as_deref(), Some("SCRIVISTORIE_DATA"));
        assert_eq!(env("bind").as_deref(), Some("SCRIVISTORIE_BIND"));
        assert_eq!(env("url").as_deref(), Some("SCRIVISTORIE_URL"));
        // La riga di comando vince comunque (clap): basta che si possa ancora darle.
        let a = Args::try_parse_from(["scrivistorie-server", "--data", "/x", "utenti", "elenco"]).unwrap();
        assert_eq!(a.data.as_deref(), Some(Path::new("/x")));
    }
}
