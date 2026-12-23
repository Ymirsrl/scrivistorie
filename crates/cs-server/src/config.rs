//! Il file di configurazione del server (`/etc/scrivistorie/server.toml`, o `--config`).
//!
//! ```toml
//! data = "/srv/scrivistorie"            # cartella dei dati
//! bind = "127.0.0.1:4321"               # indirizzo di ascolto
//! url  = "https://storie.esempio.it"    # indirizzo pubblico, per i link
//!
//! [iscrizioni]
//! modalita = "approvazione"             # facoltativa: invito | libera | approvazione;
//!                                       # se c'è vale questa, altrimenti la sceglie
//!                                       # l'amministratore da Utenti…
//! termini = "https://…/termini"         # facoltativi: senza, il server serve i testi di
//! privacy = "https://…/privacy"         # <data>/pagine/termini.md e privacy.md
//! clausole = ["Modifica unilaterale del servizio", "Limitazione di responsabilità",
//!             "Sospensione account", "Deroga al foro competente"]
//!                                       # da approvare specificamente (artt. 1341-1342
//!                                       # c.c.); senza: queste quattro
//! domini = ["scuola.it"]                # facoltativo: solo mail di questi domini
//!
//! [mail]
//! mittente = "Scrivistorie <noreply@esempio.it>"
//! smtp = "smtp.esempio.it"
//! porta = 587                           # predefinita: 587 starttls, 465 tls, 25 nessuna
//! sicurezza = "starttls"                # starttls | tls | nessuna (solo per un relay locale)
//! utente = "noreply@esempio.it"
//! password_file = "/etc/scrivistorie/smtp-password"   # o SCRIVISTORIE_SMTP_PASSWORD
//! # cartella = "/tmp/posta"             # al posto di smtp: scrive le mail in file (prove)
//!
//! [rete]                                # facoltativa
//! proxy_fidati = ["10.0.0.0/8"]         # i proxy davanti al server (Traefik in Docker), o
//!                                       # SCRIVISTORIE_PROXY_FIDATI; loopback lo è sempre
//!
//! [sincronizzazione]                    # facoltativa (docs/sincronizzazione.md)
//! quota_mb = 1024                       # per persona; 0 = senza limite
//! max_file_mb = 50                      # il file più grande
//! tombstone_giorni = 180                # per quanto si ricordano i file eliminati
//!
//! [lingue]                              # facoltativa
//! catalogo = "https://esempio.it/lingue/catalogo.json"   # il catalogo firmato delle lingue
//!
//! [captcha]                             # tutta facoltativa (docs/utenti.md, «Captcha»)
//! attivo = true                         # la prova di lavoro sui moduli pubblici (predefinito)
//! difficolta = 100000                   # quanto lavora il browser (in media la metà)
//! servizio = "turnstile"                # in più: turnstile | hcaptcha
//! chiave_sito = "0x4AAAA…"
//! chiave_segreta_file = "/etc/scrivistorie/captcha-segreta"   # o SCRIVISTORIE_CAPTCHA_SEGRETA
//! ```
//!
//! La password SMTP e la chiave segreta del captcha non stanno mai nel file: in una variabile
//! d'ambiente o in un file a parte.
//! Una chiave sconosciuta è un errore: meglio fermarsi che ignorare una riga scritta male.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// Where the file is looked for when there is no `--config`.
pub const DEFAULT_PATH: &str = "/etc/scrivistorie/server.toml";

/// The server configuration, as read from the TOML file.
///
/// Every field is optional because the command line and the defaults can fill in what the
/// file leaves out; unknown keys or values in the file are rejected rather than ignored, so
/// a mistyped line stops the start instead of silently changing the behaviour.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerConfig {
    /// The data folder (`data`); relative paths are resolved against the file.
    pub data: Option<PathBuf>,
    /// The address to listen on (`bind`).
    pub bind: Option<SocketAddr>,
    /// The public address of the server, used for the links in the mail (`url`).
    pub url: Option<String>,
    /// The registration section ([`Iscrizioni`]).
    #[serde(default)]
    pub iscrizioni: Iscrizioni,
    /// The mail section ([`MailConfig`]), if outgoing mail is configured.
    pub mail: Option<MailConfig>,
    /// The synchronization limits ([`Sincronizzazione`]).
    #[serde(default)]
    pub sincronizzazione: Sincronizzazione,
    /// The captcha (proof of work and external service) options ([`CaptchaConfig`]).
    #[serde(default)]
    pub captcha: CaptchaConfig,
    /// Which proxies are trusted for `X-Forwarded-For` ([`Rete`]).
    #[serde(default)]
    pub rete: Rete,
    /// I pacchetti di lingua (`[lingue]`, `catalogo`).
    #[serde(default)]
    pub lingue: LingueServer,
}

/// La sezione `[lingue]` del server: come le altre, una chiave sconosciuta è un errore
/// (l'app invece la tiene, `cs_web::lingue::LingueConfig`).
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LingueServer {
    /// L'indirizzo del catalogo firmato delle lingue.
    pub catalogo: Option<String>,
}

/// In front of the server (3 December 2026): from which proxies `X-Forwarded-For` is
/// accepted (`cs_web::indirizzo`).
///
/// Without a trusted proxy only loopback is accepted; in a container the proxy arrives from
/// the Docker network and has to be listed here, or the server sees everyone with its own
/// address. The `SCRIVISTORIE_PROXY_FIDATI` environment variable overrides the file.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rete {
    /// The trusted proxy networks, in CIDR form.
    #[serde(default)]
    pub proxy_fidati: Vec<String>,
}

impl Rete {
    /// The networks, from the `SCRIVISTORIE_PROXY_FIDATI` variable (comma separated) if set,
    /// otherwise from the file.
    ///
    /// Returns the parsed networks, or an error naming the source (`SCRIVISTORIE_PROXY_FIDATI`
    /// or `[rete]`) when an entry is not a valid network.
    pub fn proxy_fidati(&self) -> Result<Vec<cs_web::indirizzo::IpNet>, String> {
        match std::env::var("SCRIVISTORIE_PROXY_FIDATI") {
            Ok(v) if !v.trim().is_empty() => {
                cs_web::indirizzo::proxy_fidati(&v.split(',').collect::<Vec<_>>()).map_err(|e| format!("SCRIVISTORIE_PROXY_FIDATI: {e}"))
            }
            _ => cs_web::indirizzo::proxy_fidati(&self.proxy_fidati).map_err(|e| format!("[rete] {e}")),
        }
    }
}

/// The automatic check of the public forms (`cs_web::captcha`).
///
/// The proof of work is on by default; an external service (`turnstile` or `hcaptcha`) can
/// be added on top. The secret key never lives in the file: it is read from the
/// `SCRIVISTORIE_CAPTCHA_SEGRETA` variable or from the file named by `chiave_segreta_file`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptchaConfig {
    /// Whether the proof of work on the public forms is enabled (default: yes).
    #[serde(default = "si")]
    pub attivo: bool,
    /// The proof-of-work difficulty (default: [`cs_web::captcha::DIFFICOLTA`]).
    pub difficolta: Option<u64>,
    /// `turnstile` or `hcaptcha`, in addition to the proof of work.
    pub servizio: Option<String>,
    /// The public site key of the external service.
    pub chiave_sito: Option<String>,
    /// The file with the secret key (or the `SCRIVISTORIE_CAPTCHA_SEGRETA` variable).
    pub chiave_segreta_file: Option<PathBuf>,
}

/// `true`, default value for `captcha.attivo`.
fn si() -> bool {
    true
}

/// Default value: proof of work enabled, no external service.
impl Default for CaptchaConfig {
    /// Returns the captcha configuration with only the defaults.
    fn default() -> CaptchaConfig {
        CaptchaConfig { attivo: true, difficolta: None, servizio: None, chiave_sito: None, chiave_segreta_file: None }
    }
}

impl CaptchaConfig {
    /// The options for `cs_web`, with the secret key read from the environment variable or
    /// from the file.
    ///
    /// Validates the difficulty (from 1000 to 100,000,000, default
    /// [`cs_web::captcha::DIFFICOLTA`]), parses the service name and loads its secret key.
    /// An external service requires `chiave_sito` and a secret (via variable or file), and
    /// is rejected together with `attivo = false`. Returns a `String` error describing the
    /// problem in the file.
    pub fn options(&self) -> Result<cs_web::captcha::CaptchaOptions, String> {
        let difficolta = self.difficolta.unwrap_or(cs_web::captcha::DIFFICOLTA);
        if !(1_000..=100_000_000).contains(&difficolta) {
            return Err(format!("[captcha] difficolta = {difficolta}: va da 1000 a 100000000 (predefinita {})", cs_web::captcha::DIFFICOLTA));
        }
        let esterno = match &self.servizio {
            None => None,
            Some(s) => {
                let servizio = cs_web::captcha::Servizio::parse(s).ok_or_else(|| format!("[captcha] servizio = \"{s}\": vale turnstile o hcaptcha"))?;
                let chiave_sito = self.chiave_sito.clone().filter(|k| !k.trim().is_empty()).ok_or("[captcha]: con servizio serve chiave_sito")?;
                let segreta = match std::env::var("SCRIVISTORIE_CAPTCHA_SEGRETA").ok().filter(|v| !v.is_empty()) {
                    Some(v) => v,
                    None => match &self.chiave_segreta_file {
                        Some(f) => std::fs::read_to_string(f).map_err(|e| format!("[captcha] chiave_segreta_file {}: {e}", f.display()))?.trim().to_owned(),
                        None => return Err("[captcha]: con servizio serve la chiave segreta (SCRIVISTORIE_CAPTCHA_SEGRETA o chiave_segreta_file)".into()),
                    },
                };
                if segreta.is_empty() {
                    return Err("[captcha]: la chiave segreta è vuota".into());
                }
                Some(cs_web::captcha::Esterno { servizio, chiave_sito: chiave_sito.trim().to_owned(), chiave_segreta: segreta })
            }
        };
        if !self.attivo && esterno.is_some() {
            return Err("[captcha]: il servizio esterno va con la prova di lavoro (attivo = true)".into());
        }
        Ok(cs_web::captcha::CaptchaOptions { attivo: self.attivo, difficolta, esterno })
    }
}

/// The synchronization limits (`docs/sincronizzazione.md`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sincronizzazione {
    /// MB per person (of the spaces they own); 0 = no limit. The admin changes it for a
    /// person from the «Utenti…» dialog (`cs_sync::SyncStore::imposta_quota`).
    #[serde(default = "quota_mb")]
    pub quota_mb: u64,
    /// The maximum size of one file, in MB.
    #[serde(default = "max_file_mb")]
    pub max_file_mb: u64,
    /// How long the tombstones of deleted files are kept, in days.
    #[serde(default = "tombstone_giorni")]
    pub tombstone_giorni: u32,
}

/// Default quota in MB: 1024.
fn quota_mb() -> u64 {
    1024
}
/// Default maximum file size in MB: 50.
fn max_file_mb() -> u64 {
    50
}
/// Default tombstone retention in days: 180.
fn tombstone_giorni() -> u32 {
    180
}

/// Default value: quota of 1024 MB, max file of 50 MB, tombstones kept 180 days.
impl Default for Sincronizzazione {
    /// Returns the synchronization limits with only the defaults.
    fn default() -> Self {
        Sincronizzazione { quota_mb: quota_mb(), max_file_mb: max_file_mb(), tombstone_giorni: tombstone_giorni() }
    }
}

impl Sincronizzazione {
    /// The limits for `cs_sync`, in bytes and clamped to sensible values.
    ///
    /// The quota is `quota_mb` times one MiB (saturating; 0 stays 0 = unlimited), the max
    /// file is clamped to 1–1024 MB, and the tombstone retention to at least 1 day.
    pub fn limiti(&self) -> cs_sync::Limiti {
        const MB: u64 = 1024 * 1024;
        cs_sync::Limiti {
            quota: self.quota_mb.saturating_mul(MB),
            max_file: self.max_file_mb.clamp(1, 1024) * MB,
            tombstone_giorni: self.tombstone_giorni.max(1),
        }
    }
}

/// The registration settings of the server: the mode and the legal texts.
///
/// `modalita` fixes the registration mode from the file (then the interface cannot change
/// it); without it the admin chooses the mode from the «Utenti…» dialog.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Iscrizioni {
    /// The registration mode (`invito`, `libera` or `approvazione`), if the file fixes it.
    pub modalita: Option<String>,
    /// The URL of the terms of service (served from the data folder if absent).
    pub termini: Option<String>,
    /// The URL of the privacy policy (served from the data folder if absent).
    pub privacy: Option<String>,
    /// The clauses to approve specifically (arts. 1341–1342 c.c.); without: the default ones.
    #[serde(default)]
    pub clausole: Vec<String>,
    /// If set, only the mail addresses of these domains may register.
    #[serde(default)]
    pub domini: Vec<String>,
}



/// The security of the SMTP connection to the mail server.
///
/// Serialized lowercase in the TOML file (`starttls`, `tls`, `nessuna`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Sicurezza {
    /// Upgrade the plain connection with STARTTLS (default; port 587).
    #[default]
    Starttls,
    /// Direct TLS from the start (port 465).
    Tls,
    /// No encryption (only for a local relay; port 25).
    Nessuna,
}

/// The mail section: how the outgoing mail is delivered.
///
/// Either an SMTP server (`smtp` plus `porta` and `sicurezza`) or a folder (`cartella`) that
/// receives the messages as text files (tests, development). The password never lives in the
/// file.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MailConfig {
    /// The sender, for example «Scrivistorie <noreply@esempio.it>».
    pub mittente: String,
    /// The SMTP server: a name, or `host:port`, `smtp://host`, `smtps://host`.
    pub smtp: Option<String>,
    /// The SMTP port (the default follows `sicurezza`: 587, 465 or 25).
    pub porta: Option<u16>,
    /// The security of the connection (default: STARTTLS).
    #[serde(default)]
    pub sicurezza: Sicurezza,
    /// The SMTP user, if the server needs authentication.
    pub utente: Option<String>,
    /// The file with the SMTP password (or the `SCRIVISTORIE_SMTP_PASSWORD` variable).
    pub password_file: Option<PathBuf>,
    /// Instead of SMTP: the mail becomes a text file in this folder (tests, development).
    pub cartella: Option<PathBuf>,
}

impl MailConfig {
    /// The SMTP server and port, from `smtp` (and `porta`, `sicurezza`).
    ///
    /// Also accepts `host:port`, `smtp://host` and `smtps://host` (direct TLS); the spaces
    /// are trimmed and a port given both in `smtp` and in `porta` must agree. Returns
    /// `Ok(None)` without an `smtp` entry, the `(host, port, security)` triple otherwise, or
    /// a `String` error for the invalid forms (a mail address, whitespace or a slash inside
    /// the host, a non-numeric port).
    pub fn endpoint(&self) -> Result<Option<(String, u16, Sicurezza)>, String> {
        let Some(raw) = self.smtp.as_deref() else { return Ok(None) };
        let mut s = raw.trim();
        let mut security = self.sicurezza;
        if let Some(rest) = s.strip_prefix("smtps://") {
            s = rest;
            security = Sicurezza::Tls;
        } else if let Some(rest) = s.strip_prefix("smtp://") {
            s = rest;
        }
        let s = s.trim_end_matches('/');
        let (host, port_in_host) = match s.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') => {
                let p: u16 = p.trim().parse().map_err(|_| format!("[mail] smtp = \"{raw}\": la porta dopo i due punti non è un numero"))?;
                (h.trim(), Some(p))
            }
            _ => (s, None),
        };
        if host.is_empty() || host.contains(char::is_whitespace) || host.contains('/') || host.contains('@') {
            return Err(format!("[mail] smtp = \"{raw}\": serve solo il nome del server, per esempio \"smtp.esempio.it\""));
        }
        if let (Some(a), Some(b)) = (port_in_host, self.porta) {
            if a != b {
                return Err(format!("[mail]: la porta è {a} in smtp e {b} in porta: tienine una"));
            }
        }
        let port = port_in_host.or(self.porta).unwrap_or(match security {
            Sicurezza::Starttls => 587,
            Sicurezza::Tls => 465,
            Sicurezza::Nessuna => 25,
        });
        Ok(Some((host.to_owned(), port, security)))
    }

    /// Checks that the section makes sense: a valid sender and a way to send.
    ///
    /// Fails if the endpoint is invalid, if the sender has no `@` (or is empty), or unless
    /// exactly one of `smtp` and `cartella` is given.
    pub fn check(&self) -> Result<(), String> {
        self.endpoint()?;
        if self.mittente.trim().is_empty() || !self.mittente.contains('@') {
            return Err("[mail] mittente: serve un indirizzo, per esempio \"Scrivistorie <noreply@esempio.it>\"".into());
        }
        match (&self.smtp, &self.cartella) {
            (None, None) => Err("[mail]: serve smtp (il server di posta) oppure cartella (per le prove)".into()),
            (Some(_), Some(_)) => Err("[mail]: smtp e cartella insieme non hanno senso: scegline uno".into()),
            _ => Ok(()),
        }
    }

    /// The SMTP password: from the environment variable or from the file indicated.
    ///
    /// `SCRIVISTORIE_SMTP_PASSWORD` wins when set and non-empty; otherwise `password_file`
    /// is read, with the trailing newline stripped. Returns `Ok(None)` when neither is
    /// configured, or a `String` error when the file cannot be read.
    pub fn password(&self) -> Result<Option<String>, String> {
        if let Ok(p) = std::env::var("SCRIVISTORIE_SMTP_PASSWORD") {
            if !p.is_empty() {
                return Ok(Some(p));
            }
        }
        match &self.password_file {
            Some(f) => std::fs::read_to_string(f).map(|s| Some(s.trim_end_matches(['\n', '\r']).to_owned())).map_err(|e| format!("{}: {e}", f.display())),
            None => Ok(None),
        }
    }
}

/// The configuration that actually applies: the file plus the command line.
///
/// Produced by [`ServerConfig::with_args`]: the values that neither the file nor the
/// command line set keep their defaults (for instance `bind` becomes `127.0.0.1:4321`).
#[derive(Debug)]
pub struct Effective {
    /// The data folder, if one was chosen.
    pub data: Option<PathBuf>,
    /// The resolved address to listen on.
    pub bind: SocketAddr,
    /// The public address, without a trailing slash, for the links in the mail.
    pub url: Option<String>,
    /// The registration settings.
    pub iscrizioni: Iscrizioni,
    /// The mail configuration, if any.
    pub mail: Option<MailConfig>,
    /// The synchronization limits.
    pub sincronizzazione: Sincronizzazione,
    /// The captcha options.
    pub captcha: CaptchaConfig,
    /// The trusted proxies.
    pub rete: Rete,
    /// The language packages section.
    pub lingue: cs_web::lingue::LingueConfig,
}

impl ServerConfig {
    /// Reads the configuration from the file.
    ///
    /// An explicit `path` must exist; without one, the default file ([`DEFAULT_PATH`]) is
    /// used if present, otherwise an empty default configuration. Relative paths in the file
    /// are resolved against the file's folder, and the values are validated (mail section,
    /// captcha options, trusted proxies, registration mode) before returning. The `String`
    /// error says what is wrong and where.
    pub fn load(path: Option<&Path>) -> Result<ServerConfig, String> {
        let path = match path {
            Some(p) => p.to_path_buf(),
            None if Path::new(DEFAULT_PATH).is_file() => PathBuf::from(DEFAULT_PATH),
            None => return Ok(ServerConfig::default()),
        };
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut cfg: ServerConfig = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        // Una cartella relativa nel file è relativa al file, non alla cartella da cui si lancia.
        if let Some(dir) = path.parent() {
            let rel = |p: &mut PathBuf| {
                if p.is_relative() {
                    *p = dir.join(&*p);
                }
            };
            if let Some(d) = cfg.data.as_mut() {
                rel(d);
            }
            if let Some(f) = cfg.captcha.chiave_segreta_file.as_mut() {
                rel(f);
            }
            if let Some(m) = cfg.mail.as_mut() {
                if let Some(c) = m.cartella.as_mut() {
                    rel(c);
                }
                if let Some(f) = m.password_file.as_mut() {
                    rel(f);
                }
            }
        }
        if let Some(m) = &cfg.mail {
            m.check().map_err(|e| format!("{}: {e}", path.display()))?;
        }
        cfg.captcha.options().map_err(|e| format!("{}: {e}", path.display()))?;
        cs_web::indirizzo::proxy_fidati(&cfg.rete.proxy_fidati).map_err(|e| format!("{}: [rete] {e}", path.display()))?;
        if let Some(m) = &cfg.iscrizioni.modalita {
            if cs_users::iscrizione::Mode::parse(m).is_none() {
                return Err(format!("{}: [iscrizioni] modalita = \"{m}\": vale invito, libera o approvazione", path.display()));
            }
        }
        Ok(cfg)
    }

    /// Overlays the command-line overrides on the file configuration: command-line values win
    /// over the file ones, then the defaults.
    ///
    /// Consumes the file configuration. `url` is kept without a trailing slash; a missing
    /// `bind` falls back to `127.0.0.1:4321` and a missing `data` stays `None`.
    pub fn with_args(self, data: Option<PathBuf>, bind: Option<SocketAddr>, url: Option<String>) -> Effective {
        Effective {
            data: data.or(self.data),
            bind: bind.or(self.bind).unwrap_or(([127, 0, 0, 1], 4321).into()),
            url: url.or(self.url).map(|u| u.trim_end_matches('/').to_owned()),
            iscrizioni: self.iscrizioni,
            mail: self.mail,
            sincronizzazione: self.sincronizzazione,
            captcha: self.captcha,
            rete: self.rete,
            lingue: cs_web::lingue::LingueConfig { catalogo: self.lingue.catalogo, ..Default::default() },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The trusted proxies are read from the file, and a malformed network stops the load.
    #[test]
    fn proxy_fidati_nel_file() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("server.toml");
        std::fs::write(&p, "[rete]\nproxy_fidati = [\"10.0.0.0/8\", \"172.18.0.5\"]\n").unwrap();
        let c = ServerConfig::load(Some(&p)).unwrap();
        assert_eq!(c.rete.proxy_fidati, ["10.0.0.0/8", "172.18.0.5"]);
        // Una rete scritta male ferma l'avvio, invece di lasciare il server senza proxy fidati.
        std::fs::write(&p, "[rete]\nproxy_fidati = [\"traefik\"]\n").unwrap();
        let e = ServerConfig::load(Some(&p)).unwrap_err();
        assert!(e.contains("[rete]") && e.contains("traefik"), "{e}");
    }

    /// The command line wins over the file, and without a file the defaults are used.
    #[test]
    fn file_e_riga_di_comando() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("server.toml");
        std::fs::write(&p, "data = \"dati\"\nbind = \"0.0.0.0:8080\"\nurl = \"https://storie.esempio.it/\"\n").unwrap();
        let c = ServerConfig::load(Some(&p)).unwrap();
        assert_eq!(c.data.as_deref(), Some(t.path().join("dati").as_path()), "relativa al file");
        let e = c.with_args(None, None, None);
        assert_eq!(e.bind.to_string(), "0.0.0.0:8080");
        assert_eq!(e.url.as_deref(), Some("https://storie.esempio.it"));
        // La riga di comando vince.
        let c = ServerConfig::load(Some(&p)).unwrap();
        let e = c.with_args(Some("/srv/x".into()), Some("127.0.0.1:9".parse().unwrap()), None);
        assert_eq!((e.data.unwrap(), e.bind.port()), (PathBuf::from("/srv/x"), 9));
        // Senza file: valori predefiniti.
        let e = ServerConfig::default().with_args(None, None, None);
        assert_eq!(e.bind.to_string(), "127.0.0.1:4321");
    }

    /// Registration mode and mail folders load and validate, and secrets do not go in the file.
    #[test]
    fn iscrizioni_e_mail() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("server.toml");
        std::fs::write(&p, "[iscrizioni]\nmodalita = \"approvazione\"\ndomini = [\"scuola.it\"]\n[mail]\nmittente = \"S <noreply@esempio.it>\"\ncartella = \"posta\"\n").unwrap();
        let c = ServerConfig::load(Some(&p)).unwrap();
        assert_eq!(c.iscrizioni.modalita.as_deref(), Some("approvazione"));
        assert_eq!(c.mail.unwrap().cartella.unwrap(), t.path().join("posta"));
        std::fs::write(&p, "[iscrizioni]\nmodalita = \"aperta\"\n").unwrap();
        assert!(ServerConfig::load(Some(&p)).unwrap_err().contains("invito, libera o approvazione"));
        std::fs::write(&p, "[mail]\nmittente = \"noreply@esempio.it\"\n").unwrap();
        assert!(ServerConfig::load(Some(&p)).unwrap_err().contains("serve smtp"));
        std::fs::write(&p, "[mail]\nmittente = \"noreply@esempio.it\"\nsmtp = \"x\"\npassword = \"segreta\"\n").unwrap();
        assert!(ServerConfig::load(Some(&p)).unwrap_err().contains("unknown field `password`"), "la password non va nel file");
    }

    /// The SMTP host/port/scheme forms are parsed, and conflicting or invalid ones rejected.
    #[test]
    fn indirizzo_smtp() {
        let m = |smtp: &str, porta: Option<u16>| MailConfig {
            mittente: "a@b.it".into(),
            smtp: Some(smtp.into()),
            porta,
            sicurezza: Sicurezza::Starttls,
            utente: None,
            password_file: None,
            cartella: None,
        };
        let e = |smtp: &str, porta| m(smtp, porta).endpoint();
        assert_eq!(e("mail.esempio.it ", None).unwrap().unwrap(), ("mail.esempio.it".into(), 587, Sicurezza::Starttls), "spazio finale");
        assert_eq!(e("mail.esempio.it:2525", None).unwrap().unwrap().1, 2525);
        assert_eq!(e("smtps://mail.esempio.it", None).unwrap().unwrap(), ("mail.esempio.it".into(), 465, Sicurezza::Tls));
        assert_eq!(e("smtp://mail.esempio.it/", Some(25)).unwrap().unwrap().1, 25);
        assert!(e("mail.esempio.it:587", Some(465)).is_err(), "due porte diverse");
        assert!(e("mail.esempio.it:abc", None).is_err());
        assert!(e("info@esempio.it", None).is_err(), "una mail al posto del server");
        assert!(e("mail esempio.it", None).is_err());
    }

    /// The captcha options validate the difficulty, the service and the secret key.
    #[test]
    fn captcha() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("server.toml");
        // Senza sezione: la prova di lavoro accesa, con la difficoltà predefinita.
        std::fs::write(&p, "").unwrap();
        let o = ServerConfig::load(Some(&p)).unwrap().captcha.options().unwrap();
        assert!(o.attivo && o.esterno.is_none());
        assert_eq!(o.difficolta, cs_web::captcha::DIFFICOLTA);
        std::fs::write(&p, "[captcha]\nattivo = false\n").unwrap();
        assert!(!ServerConfig::load(Some(&p)).unwrap().captcha.options().unwrap().attivo);
        std::fs::write(&p, "[captcha]\ndifficolta = 10\n").unwrap();
        assert!(ServerConfig::load(Some(&p)).is_err(), "troppo facile");
        std::fs::write(&p, "[captcha]\nservizio = \"recaptcha\"\nchiave_sito = \"x\"\n").unwrap();
        assert!(ServerConfig::load(Some(&p)).unwrap_err().contains("turnstile o hcaptcha"));
        std::fs::write(&p, "[captcha]\nservizio = \"turnstile\"\nchiave_sito = \"x\"\n").unwrap();
        assert!(ServerConfig::load(Some(&p)).unwrap_err().contains("chiave segreta"));
        std::fs::write(t.path().join("segreta"), "s3greta\n").unwrap();
        std::fs::write(&p, "[captcha]\nservizio = \"hcaptcha\"\nchiave_sito = \"sito\"\nchiave_segreta_file = \"segreta\"\n").unwrap();
        let o = ServerConfig::load(Some(&p)).unwrap().captcha.options().unwrap();
        let e = o.esterno.unwrap();
        assert_eq!((e.servizio, e.chiave_sito.as_str(), e.chiave_segreta.as_str()), (cs_web::captcha::Servizio::HCaptcha, "sito", "s3greta"), "file relativo al file del server");
    }

    /// An unknown key stops the load, and a missing explicit file is an error.
    #[test]
    fn chiavi_sconosciute_e_file_mancante() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("server.toml");
        std::fs::write(&p, "dati = \"x\"\n").unwrap();
        assert!(ServerConfig::load(Some(&p)).unwrap_err().contains("unknown field"), "chiave sconosciuta");
        std::fs::write(&p, "[lingue]\ncatalgo = \"x\"\n").unwrap();
        assert!(ServerConfig::load(Some(&p)).unwrap_err().contains("unknown field"), "chiave sconosciuta in [lingue]");
        assert!(ServerConfig::load(Some(&t.path().join("non-c-e.toml"))).is_err());
    }
}
