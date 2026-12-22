//! Sends the mails of the queue (`outbox` in `system.db`): every few seconds it takes the due
//! ones, sends them via SMTP (TLS in Rust, no OpenSSL) or writes them in a folder (tests and
//! development), and records how it went. Every hour it removes the never-confirmed
//! registrations and the old mails.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cs_users::outbox::Mail;
use cs_users::Users;
use lettre::message::header::ContentType;
use lettre::message::Mailbox;
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

use crate::config::{MailConfig, Sicurezza};

/// How the mails are sent.
pub enum Postino {
    /// Over SMTP, with a prebuilt transport for the server.
    Smtp { from: Mailbox, server: String, transport: AsyncSmtpTransport<Tokio1Executor> },
    /// A text file per mail: for the tests.
    Cartella { from: Mailbox, dir: PathBuf },
}

impl Postino {
    /// Builds the mailer from the configuration: a folder that writes text files for tests and
    /// development, or an SMTP transport.
    ///
    /// Parses the `mittente` address and, when no folder is configured, resolves the SMTP
    /// endpoint and builds the transport with the chosen security (starttls, tls or none),
    /// the 30-second timeout and the configured credentials. Fails with a descriptive string
    /// on a bad address, a missing SMTP endpoint or password, or a transport build error.
    pub fn new(cfg: &MailConfig) -> Result<Postino, String> {
        let from: Mailbox = cfg.mittente.parse().map_err(|e| format!("[mail] mittente «{}»: {e}", cfg.mittente))?;
        if let Some(dir) = &cfg.cartella {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            return Ok(Postino::Cartella { from, dir: dir.clone() });
        }
        let (host, port, security) = cfg.endpoint()?.ok_or("[mail]: manca smtp")?;
        let mut builder = match security {
            Sicurezza::Starttls => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&host),
            Sicurezza::Tls => AsyncSmtpTransport::<Tokio1Executor>::relay(&host),
            Sicurezza::Nessuna => Ok(AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&host)),
        }
        .map_err(|e| format!("[mail] smtp «{host}»: {e}"))?;
        builder = builder.port(port).timeout(Some(Duration::from_secs(30)));
        if let Some(user) = &cfg.utente {
            let password = cfg.password()?.ok_or("[mail]: c'è utente ma manca la password (SCRIVISTORIE_SMTP_PASSWORD o password_file)")?;
            builder = builder.credentials(Credentials::new(user.clone(), password));
        }
        Ok(Postino::Smtp { from, server: format!("{host}:{port}"), transport: builder.build() })
    }

    /// At startup: can the SMTP server name be resolved? (It does not block: it just says.)
    ///
    /// Resolves the server host once; a failed lookup returns an informative error string.
    /// For the folder mode there is nothing to check and it always succeeds.
    pub async fn check_dns(&self) -> Result<(), String> {
        match self {
            Postino::Smtp { server, .. } => match tokio::net::lookup_host(server.as_str()).await.map(|mut a| a.next().is_some()) {
                Ok(true) => Ok(()),
                _ => Err(format!(
                    "il server SMTP «{server}» non si trova (DNS): controlla [mail] smtp nel file di configurazione e la rete"
                )),
            },
            Postino::Cartella { .. } => Ok(()),
        }
    }

    /// A description for the startup log.
    ///
    /// `"mail via SMTP (host:port), da <from>"`, or `"mail scritte in <dir> (prova: non
    /// partono)"` for the folder mode.
    pub fn describe(&self) -> String {
        match self {
            Postino::Smtp { from, server, .. } => format!("mail via SMTP ({server}), da {from}"),
            Postino::Cartella { dir, .. } => format!("mail scritte in {} (prova: non partono)", dir.display()),
        }
    }

    /// Sends one mail: over SMTP, or written as a text file in the test folder.
    ///
    /// Parses the recipient, builds a plain-text message (SMTP mode) and sends it; in the
    /// folder mode writes `Da:/A:/Oggetto:` + body into `<dir>/<id>.txt`. Returns a
    /// descriptive error string on failure.
    async fn send(&self, m: &Mail) -> Result<(), String> {
        let to: Mailbox = m.recipient.parse().map_err(|e| format!("destinatario «{}»: {e}", m.recipient))?;
        match self {
            Postino::Smtp { from, server, transport } => {
                let msg = Message::builder()
                    .from(from.clone())
                    .to(to)
                    .subject(m.subject.clone())
                    .header(ContentType::TEXT_PLAIN)
                    .body(m.body.clone())
                    .map_err(|e| e.to_string())?;
                transport.send(msg).await.map(|_| ()).map_err(|e| format!("server SMTP {server}: {e}"))
            }
            Postino::Cartella { from, dir } => {
                let text = format!("Da: {from}\nA: {to}\nOggetto: {}\n\n{}", m.subject, m.body);
                let path = dir.join(format!("{:06}.txt", m.id));
                std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
            }
        }
    }
}

/// Starts the periodic mail sending and the hourly cleanup of unconfirmed registrations and old
/// mails.
///
/// With a `postino`, spawns a loop that every 3 seconds takes up to 20 due mails, sends them
/// one after the other and records how it went, so that the failed ones are tried again later
/// (the queue is read and updated on a blocking thread). A second loop, always
/// started, runs hourly and calls `purge_unconfirmed` and `purge_sent_mail` on a blocking
/// thread.
pub fn spawn(users: Arc<Users>, postino: Option<Arc<Postino>>) {
    if let Some(postino) = postino {
        let users = Arc::clone(&users);
        tokio::spawn(async move {
            loop {
                let u = Arc::clone(&users);
                let due = tokio::task::spawn_blocking(move || u.due_mail(20)).await.unwrap_or_default();
                for m in due {
                    let result = postino.send(&m).await;
                    let u = Arc::clone(&users);
                    let _ = tokio::task::spawn_blocking(move || match result {
                        Ok(()) => {
                            tracing::info!(a = %m.recipient, oggetto = %m.subject, "mail spedita");
                            u.mail_sent(m.id)
                        }
                        Err(e) => {
                            tracing::warn!(a = %m.recipient, "mail non spedita, si riprova più tardi: {e}");
                            u.mail_failed(m.id, &e)
                        }
                    })
                    .await;
                }
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
        });
    }
    tokio::spawn(async move {
        let mut every = tokio::time::interval(Duration::from_secs(3600));
        loop {
            every.tick().await;
            let u = Arc::clone(&users);
            let _ = tokio::task::spawn_blocking(move || {
                match u.purge_unconfirmed() {
                    Ok(n) if n > 0 => tracing::info!(eliminati = n, "iscrizioni mai confermate eliminate"),
                    Err(e) => tracing::warn!("pulizia delle iscrizioni non riuscita: {e}"),
                    _ => {}
                }
                let _ = u.purge_sent_mail();
            })
            .await;
        }
    });
}
