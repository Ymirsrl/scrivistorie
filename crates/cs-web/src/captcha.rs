//! Automatic verification of the server's public forms (registration, sign-in, forgotten
//! password, new confirmation mail): `docs/utenti.md`, «Captcha».
//!
//! **Proof of work**, always on (only switched off with `[captcha] attivo = false`). The
//! server gives the page a signed challenge (like the ALTCHA protocol):
//!
//! ```text
//! salt      = <16 random bytes in hex>?m=<form>&c=<created, s>&e=<expires, s>
//! challenge = SHA-256(salt ‖ number)   (in hex; a random number between 0 and maxnumber)
//! signature = keyed BLAKE3(server key, challenge ‖ maxnumber)
//! ```
//!
//! The browser tries the numbers from 0 until it finds the one that yields `challenge` (on
//! average `maxnumber / 2` hashes: a few tenths of a second, in the background while the user
//! types) and sends it with the form (`captcha`: base64 of `{algorithm, challenge, number,
//! salt, signature, maxnumber}`). The server checks the signature, the form, the expiry (10
//! minutes), the minimum age (registration cannot be submitted in less than 2 seconds), the
//! hash and that the challenge was not already used. No external services and no cookies:
//! nothing goes to third parties.
//!
//! The difficulty grows for whoever requests many challenges (×4 beyond 20 in 10 minutes, ×16
//! beyond 60) and for the access to an account under attack (×16, `accounts`). This stops the
//! programs that try in bulk; a patient, targeted one, no — that is what the external service
//! is for.
//!
//! **External service**, optional (`[captcha] servizio = "turnstile" | "hcaptcha"`): the form
//! also shows its box, and the server verifies the widget's response with the service. If the
//! service does not answer, sign-in passes with the proof of work alone (so nobody is locked
//! out, administrators included); registration and recovery do not.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::Digest as _;

/// How long a challenge stays valid, in seconds (10 minutes).
const DURATA: u64 = 10 * 60;

/// The captcha settings (`[captcha]` in the server's file).
#[derive(Clone, Debug)]
pub struct CaptchaOptions {
    /// The proof of work on the public forms. On by default in the server, off in the
    /// computer app and in the tests.
    pub attivo: bool,
    /// The highest number to search among (a solver tests half of them, on average).
    pub difficolta: u64,
    /// Turnstile or hCaptcha, in addition to the proof of work.
    pub esterno: Option<Esterno>,
}

/// Default captcha options: captcha disabled, standard difficulty, no external service.
impl Default for CaptchaOptions {
    /// Returns the default options: `attivo` off, `difficolta` at the standard [`DIFFICOLTA`],
    /// no external service.
    fn default() -> CaptchaOptions {
        CaptchaOptions { attivo: false, difficolta: DIFFICOLTA, esterno: None }
    }
}

/// The default difficulty: with the page's script (about 180 000 hashes per second on a
/// computer) a third of a second on average; on a phone, one or two seconds.
pub const DIFFICOLTA: u64 = 100_000;

/// An external captcha service, configured in `[captcha]` (`servizio` and its two keys).
#[derive(Clone, Debug)]
pub struct Esterno {
    /// The service to use.
    pub servizio: Servizio,
    /// The site key for the widget in the page.
    pub chiave_sito: String,
    /// The secret key used to verify the response with the service.
    pub chiave_segreta: String,
}

/// The external services the module can use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Servizio {
    /// Cloudflare Turnstile.
    Turnstile,
    /// hCaptcha.
    HCaptcha,
}

impl Servizio {
    /// Parses a service name (or alias) into a `Servizio`: `"turnstile"`/`"cloudflare"` and
    /// `"hcaptcha"` (case-insensitive, trimmed); `None` if unrecognized.
    pub fn parse(s: &str) -> Option<Servizio> {
        match s.trim().to_ascii_lowercase().as_str() {
            "turnstile" | "cloudflare" => Some(Servizio::Turnstile),
            "hcaptcha" => Some(Servizio::HCaptcha),
            _ => None,
        }
    }
    /// The URL of the service's client script for the widget in the page.
    fn script(self) -> &'static str {
        match self {
            Servizio::Turnstile => "https://challenges.cloudflare.com/turnstile/v0/api.js",
            Servizio::HCaptcha => "https://js.hcaptcha.com/1/api.js",
        }
    }
    /// The widget class name that the service's script looks for in the page.
    fn classe(self) -> &'static str {
        match self {
            Servizio::Turnstile => "cf-turnstile",
            Servizio::HCaptcha => "h-captcha",
        }
    }
    /// The siteverify URL where the server validates the widget's response.
    fn verifica(self) -> &'static str {
        match self {
            Servizio::Turnstile => "https://challenges.cloudflare.com/turnstile/v0/siteverify",
            Servizio::HCaptcha => "https://api.hcaptcha.com/siteverify",
        }
    }
    /// The display name of the service (`"Turnstile"`, `"hCaptcha"`), for logs and messages.
    fn nome(self) -> &'static str {
        match self {
            Servizio::Turnstile => "Turnstile",
            Servizio::HCaptcha => "hCaptcha",
        }
    }
}

/// The captcha fields of a form, as submitted by the page: the proof-of-work solution and the
/// widget responses of the external services.
#[derive(Deserialize, Default, Debug)]
pub(crate) struct CampiCaptcha {
    /// The base64 proof-of-work solution.
    #[serde(default)]
    pub captcha: String,
    /// The Turnstile widget response (`cf-turnstile-response`).
    #[serde(default, rename = "cf-turnstile-response")]
    pub turnstile: String,
    /// The hCaptcha widget response (`h-captcha-response`).
    #[serde(default, rename = "h-captcha-response")]
    pub hcaptcha: String,
}

/// What a form asks of the verification.
#[derive(Clone, Copy, Default)]
pub(crate) struct Requisiti {
    /// The minimum difficulty (raised for an account under attack).
    pub min_max: u64,
    /// The minimum seconds between the page and the submission (registration).
    pub eta_minima: u64,
    /// Whether to pass when the external service does not answer (sign-in).
    pub apri_se_esterno_giu: bool,
}

/// A challenge, as the page receives it.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Sfida {
    /// The hash algorithm: `"SHA-256"`.
    pub algorithm: String,
    /// The `SHA-256(salt ‖ number)` hash the solver must invert (hex).
    pub challenge: String,
    /// The highest number the solver may try.
    pub maxnumber: u64,
    /// The challenge salt (with the `?m=…&c=…&e=…` parameters).
    pub salt: String,
    /// The keyed BLAKE3 signature over the challenge and `maxnumber`.
    pub signature: String,
}

/// The solution that comes back with the form.
#[derive(Deserialize, Serialize, Debug)]
pub struct Soluzione {
    /// The hash algorithm: `"SHA-256"`.
    pub algorithm: String,
    /// The challenge being solved.
    pub challenge: String,
    /// The number the solver found.
    pub number: u64,
    /// The challenge salt.
    pub salt: String,
    /// The signature from the challenge.
    pub signature: String,
    /// The max number of the challenge (checked against the signature).
    #[serde(default)]
    pub maxnumber: u64,
}

/// What the page's model (`captcha.html`) needs to render the verification.
#[derive(Default, Clone)]
pub(crate) struct CaptchaView {
    /// Whether the captcha is active (when off, an empty default view).
    pub attivo: bool,
    /// The challenge as JSON, for the `data-captcha` attribute.
    pub sfida: String,
    /// The external service: script, widget class, site key (empty when there is none).
    pub script: String,
    /// The widget class the service's script looks for.
    pub classe: String,
    /// The site key of the external service.
    pub chiave_sito: String,
}

/// Why a verification failed — logged, while the page gets a single generic message.
#[derive(Debug, PartialEq, Eq)]
pub enum Errore {
    /// The captcha field is empty or missing.
    Mancante,
    /// The field is not base64 JSON, or the algorithm is unknown.
    Malformata,
    /// The signature does not match the challenge and its max number.
    Firma,
    /// The challenge was issued for another form.
    Modulo,
    /// The challenge has expired (default 10 minutes).
    Scaduta,
    /// The form was submitted too soon after the challenge was issued.
    TroppoPresto,
    /// The number does not solve the challenge.
    Sbagliata,
    /// The challenge was already used.
    GiaUsata,
    /// The declared difficulty is below what the form requires.
    TroppoFacile,
    /// The external service refused, or did not answer and the form requires it.
    Esterno,
}

/// The localized message of the error, for the logs and the interface.
impl std::fmt::Display for Errore {
    /// Writes the localized message for this error (the messages are in the current language).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&match self {
            Errore::Mancante => cs_i18n::tr!("web-manca-verifica"),
            Errore::Malformata => cs_i18n::tr!("web-verifica-malformata"),
            Errore::Firma => cs_i18n::tr!("web-firma-sfida-non-valida"),
            Errore::Modulo => cs_i18n::tr!("web-sfida-altro-modulo"),
            Errore::Scaduta => cs_i18n::tr!("web-sfida-scaduta"),
            Errore::TroppoPresto => cs_i18n::tr!("web-modulo-spedito-troppo-presto"),
            Errore::Sbagliata => cs_i18n::tr!("web-soluzione-sbagliata"),
            Errore::GiaUsata => cs_i18n::tr!("web-sfida-gia-usata"),
            Errore::TroppoFacile => cs_i18n::tr!("web-sfida-troppo-facile-questo-account"),
            Errore::Esterno => cs_i18n::tr!("web-verifica-servizio-esterno-non-riuscita"),
        })
    }
}

/// The server's captcha state: the key used to sign the challenges (new at every start), the
/// challenges already used and how many each address requests. One instance per server,
/// shared by all the forms.
pub struct Captcha {
    /// The 32-byte key used to sign the challenges, random at every start.
    chiave: [u8; 32],
    /// The challenges already used, by challenge hash, with their expiry time.
    usate: Mutex<HashMap<String, u64>>,
    /// How many challenges each address asked for in the last window, with the first request
    /// time.
    richieste: Mutex<HashMap<String, (u32, Instant)>>,
    /// The HTTP client for the external services (10-second timeout).
    http: reqwest::Client,
}

/// Default captcha state: a fresh signing key and empty caches.
impl Default for Captcha {
    /// A captcha verifier with a random per-run signing key, empty caches, and an HTTP client
    /// with a 10-second timeout (falling back to `reqwest`'s default if it cannot be built).
    fn default() -> Captcha {
        let mut chiave = [0u8; 32];
        chiave[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        chiave[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        Captcha {
            chiave,
            usate: Mutex::default(),
            richieste: Mutex::default(),
            http: reqwest::Client::builder().timeout(Duration::from_secs(10)).build().unwrap_or_default(),
        }
    }
}

/// The current time as Unix seconds.
fn ora() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// SHA-256 of `s`, as lowercase hex. Used for the challenge and exposed for the browser-side
/// script and the tests.
pub fn sha256_hex(s: &str) -> String {
    let d = sha2::Sha256::digest(s.as_bytes());
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// A secret random number between 0 and `max` inclusive, from the first 8 bytes of a UUID v4 (60
/// random bits: the other four are the version).
fn a_caso(max: u64) -> u64 {
    let b = uuid::Uuid::new_v4().into_bytes();
    let n = u64::from_le_bytes(b[..8].try_into().unwrap_or_default());
    n % (max + 1)
}

/// A query parameter (`m`, `c`, `e`) of the challenge salt, or `None` when absent.
fn parametro<'a>(salt: &'a str, nome: &str) -> Option<&'a str> {
    let (_, q) = salt.split_once('?')?;
    q.split('&').find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == nome).map(|(_, v)| v))
}

impl Captcha {
    /// The keyed BLAKE3 signature of a challenge and its max number, using the server key:
    /// `BLAKE3(server key, "{challenge}|{max}")`, in hex.
    fn firma(&self, challenge: &str, max: u64) -> String {
        blake3::keyed_hash(&self.chiave, format!("{challenge}|{max}").as_bytes()).to_hex().to_string()
    }

    /// How much harder an address must work: 1, 4 or 16 times, depending on how many
    /// challenges it asked in the last 10 minutes (up to 20 → ×1, up to 60 → ×4, beyond → ×16).
    /// The counters are pruned when the table grows past 20 000 entries.
    fn fattore(&self, ip: &str) -> u64 {
        let mut map = self.richieste.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > 20_000 {
            map.retain(|_, (_, at)| at.elapsed().as_secs() < DURATA);
        }
        let e = map.entry(crate::indirizzo::chiave_limite(ip)).or_insert((0, Instant::now()));
        if e.1.elapsed().as_secs() >= DURATA {
            *e = (0, Instant::now());
        }
        e.0 += 1;
        match e.0 {
            0..=20 => 1,
            21..=60 => 4,
            _ => 16,
        }
    }

    /// A new challenge for the form `modulo`, asked by `ip`: the max number is the configured
    /// difficulty (at least 1) times the address's [`Captcha::fattore`] and `piu_dura`
    /// (a multiplier for an account under attack). The salt carries the form, the creation
    /// and the expiry times.
    pub fn sfida(&self, opts: &CaptchaOptions, modulo: &str, ip: &str, piu_dura: u64) -> Sfida {
        let max = opts.difficolta.max(1).saturating_mul(self.fattore(ip)).saturating_mul(piu_dura.max(1));
        let now = ora();
        let r = uuid::Uuid::new_v4().simple().to_string();
        let salt = format!("{}?m={modulo}&c={now}&e={}", &r[..32], now + DURATA);
        let challenge = sha256_hex(&format!("{salt}{}", a_caso(max)));
        let signature = self.firma(&challenge, max);
        Sfida { algorithm: "SHA-256".into(), challenge, maxnumber: max, salt, signature }
    }

    /// What the page needs for the form `modulo` (an empty default view when the captcha is
    /// off): a fresh challenge plus, when an external service is configured, its script,
    /// widget class and site key.
    pub(crate) fn view(&self, opts: &CaptchaOptions, modulo: &str, ip: &str, piu_dura: u64) -> CaptchaView {
        if !opts.attivo {
            return CaptchaView::default();
        }
        let s = self.sfida(opts, modulo, ip, piu_dura);
        let (script, classe, chiave_sito) = match &opts.esterno {
            Some(e) => (e.servizio.script().to_owned(), e.servizio.classe().to_owned(), e.chiave_sito.clone()),
            None => Default::default(),
        };
        CaptchaView { attivo: true, sfida: serde_json::to_string(&s).unwrap_or_default(), script, classe, chiave_sito }
    }

    /// Checks the proof of work for the form `modulo`: the field must be base64 JSON with a
    /// valid signature, the right form, a not-yet-expired challenge issued at least
    /// `eta_minima` seconds ago, a difficulty at least `min_max` and a number that solves the
    /// challenge. A correct challenge is marked as used, so it cannot be replayed. Returns
    /// [`Errore`] on failure.
    pub fn verifica(&self, modulo: &str, campo: &str, min_max: u64, eta_minima: u64) -> Result<(), Errore> {
        let campo = campo.trim();
        if campo.is_empty() {
            return Err(Errore::Mancante);
        }
        let json = base64::engine::general_purpose::STANDARD.decode(campo).map_err(|_| Errore::Malformata)?;
        let s: Soluzione = serde_json::from_slice(&json).map_err(|_| Errore::Malformata)?;
        if s.algorithm != "SHA-256" || s.challenge.len() != 64 {
            return Err(Errore::Malformata);
        }
        if self.firma(&s.challenge, s.maxnumber) != s.signature {
            return Err(Errore::Firma);
        }
        if parametro(&s.salt, "m") != Some(modulo) {
            return Err(Errore::Modulo);
        }
        let (c, e) = match (parametro(&s.salt, "c").and_then(|v| v.parse::<u64>().ok()), parametro(&s.salt, "e").and_then(|v| v.parse::<u64>().ok())) {
            (Some(c), Some(e)) => (c, e),
            _ => return Err(Errore::Malformata),
        };
        let now = ora();
        if now > e {
            return Err(Errore::Scaduta);
        }
        if now < c + eta_minima {
            return Err(Errore::TroppoPresto);
        }
        if s.maxnumber < min_max {
            return Err(Errore::TroppoFacile);
        }
        if s.number > s.maxnumber || sha256_hex(&format!("{}{}", s.salt, s.number)) != s.challenge {
            return Err(Errore::Sbagliata);
        }
        let mut usate = self.usate.lock().unwrap_or_else(|e| e.into_inner());
        usate.retain(|_, scade| *scade >= now);
        if usate.insert(s.challenge, e).is_some() {
            return Err(Errore::GiaUsata);
        }
        Ok(())
    }

    /// Checks the response of the external service with its siteverify endpoint, sending the
    /// secret key, the response and (when it is an IP) the `remoteip`; hCaptcha also gets the
    /// `sitekey`. `Ok(false)`: response rejected (or empty); `Err(message)`: the service did
    /// not answer.
    async fn verifica_esterno(&self, e: &Esterno, risposta: &str, ip: &str) -> Result<bool, String> {
        if risposta.trim().is_empty() {
            return Ok(false);
        }
        let mut form = vec![("secret", e.chiave_segreta.as_str()), ("response", risposta.trim())];
        if ip.parse::<std::net::IpAddr>().is_ok() {
            form.push(("remoteip", ip));
        }
        if e.servizio == Servizio::HCaptcha {
            form.push(("sitekey", e.chiave_sito.as_str()));
        }
        let resp = self.http.post(e.servizio.verifica()).form(&form).send().await.map_err(|x| x.to_string())?;
        let v: serde_json::Value = resp.json().await.map_err(|x| x.to_string())?;
        Ok(v.get("success").and_then(serde_json::Value::as_bool).unwrap_or(false))
    }

    /// Full verification of a form: the proof of work and, when an external service is
    /// configured, its response. When the captcha is off it always passes. A failed
    /// proof of work returns its own error, a failed or unreachable external service
    /// [`Errore::Esterno`]; if the service does not answer and `req.apri_se_esterno_giu`, the form passes with the proof of work alone (sign-in).
    pub(crate) async fn controlla(&self, opts: &CaptchaOptions, modulo: &str, campi: &CampiCaptcha, ip: &str, req: Requisiti) -> Result<(), Errore> {
        if !opts.attivo {
            return Ok(());
        }
        let Requisiti { min_max, eta_minima, apri_se_esterno_giu } = req;
        let r = self.verifica(modulo, &campi.captcha, min_max, eta_minima);
        if let Err(e) = r {
            tracing::warn!(%ip, modulo, motivo = %e, "verifica automatica non riuscita");
            return Err(e);
        }
        if let Some(est) = &opts.esterno {
            let risposta = match est.servizio {
                Servizio::Turnstile => &campi.turnstile,
                Servizio::HCaptcha => &campi.hcaptcha,
            };
            match self.verifica_esterno(est, risposta, ip).await {
                Ok(true) => {}
                Ok(false) => {
                    tracing::warn!(%ip, modulo, servizio = est.servizio.nome(), "verifica del servizio esterno respinta");
                    return Err(Errore::Esterno);
                }
                Err(x) if apri_se_esterno_giu => {
                    tracing::error!(%ip, modulo, servizio = est.servizio.nome(), "il servizio esterno non risponde ({x}): passa con la sola prova di lavoro");
                }
                Err(x) => {
                    tracing::error!(%ip, modulo, servizio = est.servizio.nome(), "il servizio esterno non risponde: {x}");
                    return Err(Errore::Esterno);
                }
            }
        }
        Ok(())
    }
}

/// Solves a challenge the way the page's script does (for the tests): finds the number that
/// produces the challenge from the salt, then returns the base64 of the filled-in
/// [`Soluzione`].
pub fn risolvi(s: &Sfida) -> String {
    let n = (0..=s.maxnumber).find(|n| sha256_hex(&format!("{}{n}", s.salt)) == s.challenge).unwrap_or(u64::MAX);
    let sol = Soluzione {
        algorithm: s.algorithm.clone(),
        challenge: s.challenge.clone(),
        number: n,
        salt: s.salt.clone(),
        signature: s.signature.clone(),
        maxnumber: s.maxnumber,
    };
    base64::engine::general_purpose::STANDARD.encode(serde_json::to_vec(&sol).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Captcha options with the captcha active at a given difficulty, no external service.
    fn opts(d: u64) -> CaptchaOptions {
        CaptchaOptions { attivo: true, difficolta: d, esterno: None }
    }

    /// Challenges are signed and usable only once, for the right form, difficulty and age; a
    /// second use or a missing/malformed field is rejected.
    #[test]
    fn sfide_firmate_una_volta_sola() {
        let c = Captcha::default();
        let s = c.sfida(&opts(1000), "iscrizione", "1.2.3.4", 1);
        assert_eq!(s.maxnumber, 1000);
        assert!(s.salt.contains("?m=iscrizione&c="));
        let sol = risolvi(&s);
        // Troppo presto per l'iscrizione (età minima 2 s); per l'accesso va bene.
        assert_eq!(c.verifica("iscrizione", &sol, 1, 2), Err(Errore::TroppoPresto));
        assert_eq!(c.verifica("accesso", &sol, 1, 0), Err(Errore::Modulo));
        assert_eq!(c.verifica("iscrizione", &sol, 5000, 0), Err(Errore::TroppoFacile));
        assert_eq!(c.verifica("iscrizione", &sol, 1, 0), Ok(()));
        assert_eq!(c.verifica("iscrizione", &sol, 1, 0), Err(Errore::GiaUsata), "una volta sola");
        assert_eq!(c.verifica("iscrizione", "", 1, 0), Err(Errore::Mancante));
        assert_eq!(c.verifica("iscrizione", "non base64!", 1, 0), Err(Errore::Malformata));
    }

    /// Fake or tampered solutions (wrong number, lowered difficulty, foreign signature,
    /// changed salt) are rejected.
    #[test]
    fn soluzioni_false_o_alterate() {
        let c = Captcha::default();
        let s = c.sfida(&opts(1000), "accesso", "1.2.3.4", 1);
        let dec = |x: &str| serde_json::from_slice::<serde_json::Value>(&base64::engine::general_purpose::STANDARD.decode(x).unwrap()).unwrap();
        let enc = |v: &serde_json::Value| base64::engine::general_purpose::STANDARD.encode(serde_json::to_vec(v).unwrap());
        let mut v = dec(&risolvi(&s));
        // Un numero sbagliato.
        let n = v["number"].as_u64().unwrap();
        v["number"] = (n + 1).into();
        assert_eq!(c.verifica("accesso", &enc(&v), 1, 0), Err(Errore::Sbagliata));
        // Una difficoltà dichiarata più bassa: la firma non torna.
        v["number"] = n.into();
        v["maxnumber"] = 10.into();
        assert_eq!(c.verifica("accesso", &enc(&v), 1, 0), Err(Errore::Firma));
        // Una sfida di un altro server (altra chiave).
        let altro = Captcha::default();
        assert_eq!(altro.verifica("accesso", &risolvi(&s), 1, 0), Err(Errore::Firma));
        // Il sale cambiato (per allungarne la scadenza): la firma è sull'impronta, che non torna.
        let mut v = dec(&risolvi(&s));
        v["salt"] = v["salt"].as_str().unwrap().replace("&e=", "&e=9").into();
        assert_eq!(c.verifica("accesso", &enc(&v), 1, 0), Err(Errore::Sbagliata));
    }

    /// The difficulty grows for addresses that ask for many challenges (×1 up to 20, ×4 up to
    /// 60, ×16 beyond), and an account under attack gets a ×16 factor; the view is off when
    /// the captcha is disabled.
    #[test]
    fn piu_fatica_per_chi_chiede_tanto() {
        let c = Captcha::default();
        let o = opts(100);
        let maxs: Vec<u64> = (0..70).map(|_| c.sfida(&o, "accesso", "9.9.9.9", 1).maxnumber).collect();
        assert_eq!((maxs[0], maxs[25], maxs[69]), (100, 400, 1600));
        assert_eq!(c.sfida(&o, "accesso", "8.8.8.8", 16).maxnumber, 1600, "account sotto attacco");
        assert!(!c.view(&CaptchaOptions::default(), "accesso", "1.1.1.1", 1).attivo);
    }

    /// SHA-256 matches the well-known browser vector for "abc".
    #[test]
    fn sha256_come_nel_browser() {
        assert_eq!(sha256_hex("abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
