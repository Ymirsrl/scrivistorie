//! Provider keys: they're read from wherever the configuration says ([`FonteChiave`]) and
//! never written to `config.toml` nor returned by the API.
//!
//! - **System keyring** (Keychain on macOS, Credential Manager on Windows, Secret Service
//!   on Linux, a file encrypted by a Keystore key on Android), service `scrivistorie`, under the given name;
//! - **environment variable**;
//! - **command** that prints it (`pass show openrouter`): run without a shell, split on
//!   spaces, with a time cap; the first line counts.
//!
//! The keyring operations are blocking: they're called outside the async runtime.

use std::time::Duration;

use crate::config::FonteChiave;

/// The service under which the keys live in the keyring.
pub const SERVIZIO: &str = "scrivistorie";
/// The keyring service before the name change (14 November 2026): keys stored there are
/// still read and moved to the new service.
pub const SERVIZIO_VECCHIO: &str = "contastorie";

/// Why reading a key failed: it's missing, the system keyring failed, or the command
/// failed. The message is user-facing and translated.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ErroreChiave {
    /// The key isn't anywhere: environment unset or empty, empty command output, or
    /// nothing in the keyring.
    #[error("{}", cs_i18n::tr!("ai-chiave-non-c", v0 = .0))]
    Mancante(String),
    /// The system keyring isn't available or failed.
    #[error("{}", cs_i18n::tr!("ai-portachiavi-sistema-non-disponibile", v0 = .0))]
    Portachiavi(String),
    /// The command couldn't run, timed out, or exited non-zero.
    #[error("{}", cs_i18n::tr!("ai-comando-chiave-non-riuscito", v0 = .0))]
    Comando(String),
}

/// Reads a key (blocking).
///
/// Reads from the configured source (environment, command or keyring); the keyring path is
/// blocking, so call this outside the async runtime. Returns the key (trimmed and
/// non-empty from a variable or a command, as it was saved from the keyring), or an
/// [`ErroreChiave`].
pub fn leggi(fonte: &FonteChiave) -> Result<String, ErroreChiave> {
    match fonte {
        FonteChiave::Env(nome) => std::env::var(nome)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ErroreChiave::Mancante(cs_i18n::tr!("ai-variabile-d-ambiente", nome = nome))),
        FonteChiave::Comando(cmd) => comando(cmd),
        FonteChiave::Portachiavi(nome) => portachiavi::leggi(nome),
    }
}

/// Whether the key exists (without saying which).
///
/// True when [`leggi`] succeeds; whether it comes from an env var, a command or the keyring
/// stays hidden, and so does the key itself.
pub fn presente(fonte: &FonteChiave) -> bool {
    leggi(fonte).is_ok()
}

/// Runs a command without a shell (split on spaces, ten-second cap) and takes its first
/// output line as the key.
///
/// The command is forked directly with its arguments (no shell, so no injection), with
/// stdin and stderr closed; if it doesn't finish within ten seconds it's killed and the
/// call errors. A non-zero exit, no output, or only empty lines also error.
fn comando(cmd: &str) -> Result<String, ErroreChiave> {
    let mut parti = cmd.split_whitespace();
    let prog = parti.next().ok_or_else(|| ErroreChiave::Comando(cs_i18n::tr!("ai-comando-vuoto")))?;
    let mut c = std::process::Command::new(prog);
    cs_core::ambiente::per_il_sistema(&mut c).args(parti);
    // In un flatpak il comando (un portachiavi, un gestore di password) sta sul sistema.
    let mut child = cs_core::ambiente::sul_sistema(c)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| ErroreChiave::Comando(format!("{prog}: {e}")))?;
    let fine = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if std::time::Instant::now() < fine => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                let _ = child.kill();
                return Err(ErroreChiave::Comando(cs_i18n::tr!("ai-tempo-scaduto")));
            }
            Err(e) => return Err(ErroreChiave::Comando(e.to_string())),
        }
    }
    let out = child.wait_with_output().map_err(|e| ErroreChiave::Comando(e.to_string()))?;
    if !out.status.success() {
        return Err(ErroreChiave::Comando(cs_i18n::tr!("ai-uscito", prog = prog, v1 = out.status)));
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .ok_or_else(|| ErroreChiave::Mancante(cs_i18n::tr!("ai-comando-non-ha-stampato-nulla", prog = prog)))
}

/// Saves a key in the system keyring (blocking), under the service `SERVIZIO`. A keyring
/// failure becomes [`ErroreChiave::Portachiavi`].
pub fn salva_nel_portachiavi(nome: &str, chiave: &str) -> Result<(), ErroreChiave> {
    portachiavi::salva(nome, chiave)
}

/// Removes a key from the system keyring (blocking); it's fine if it wasn't there.
pub fn togli_dal_portachiavi(nome: &str) -> Result<(), ErroreChiave> {
    portachiavi::togli(nome)
}

/// The access to the system keyring.
#[cfg(feature = "portachiavi")]
mod portachiavi {
    use std::sync::Mutex;

    use keyring_core::{Entry, Error};

    use super::{ErroreChiave, SERVIZIO, SERVIZIO_VECCHIO};

    /// Chooses the credential store of the system, once. A store already chosen (the fake one
    /// of the tests) stays.
    ///
    /// On the computers `keyring` chooses it; on Android, which `keyring` refuses, it is the
    /// app's private file encrypted by a key that never leaves the Android Keystore.
    fn archivio() -> Result<(), ErroreChiave> {
        static SCELTA: Mutex<()> = Mutex::new(());
        let _una_alla_volta = SCELTA.lock().unwrap_or_else(|e| e.into_inner());
        if keyring_core::get_default_store().is_some() {
            return Ok(());
        }
        #[cfg(target_os = "android")]
        {
            let store = android_native_keyring_store::Store::new().map_err(|e| ErroreChiave::Portachiavi(e.to_string()))?;
            keyring_core::set_default_store(store);
            Ok(())
        }
        #[cfg(not(target_os = "android"))]
        keyring::Entry::store_status().as_ref().copied().map_err(|e| ErroreChiave::Portachiavi(e.to_string()))
    }

    /// The keyring entry under the current service, for the given name.
    fn voce(nome: &str) -> Result<Entry, ErroreChiave> {
        voce_di(SERVIZIO, nome)
    }

    /// The keyring entry for a given service and name; a keyring failure becomes
    /// [`ErroreChiave::Portachiavi`].
    fn voce_di(servizio: &str, nome: &str) -> Result<Entry, ErroreChiave> {
        archivio()?;
        Entry::new(servizio, nome).map_err(|e| ErroreChiave::Portachiavi(e.to_string()))
    }

    /// Reads a key from the keyring, falling back to (and migrating from) the old service
    /// name.
    ///
    /// Looks under the current service first; a missing entry falls back to
    /// `SERVIZIO_VECCHIO`, and when found there the key is copied under the new service and
    /// the old entry deleted. No entry under either service is
    /// [`ErroreChiave::Mancante`].
    pub fn leggi(nome: &str) -> Result<String, ErroreChiave> {
        match voce(nome)?.get_password() {
            Ok(k) => Ok(k),
            Err(Error::NoEntry) => match voce_di(SERVIZIO_VECCHIO, nome).and_then(|v| v.get_password().map_err(|e| ErroreChiave::Portachiavi(e.to_string()))) {
                // Salvata con il nome vecchio: si copia sotto quello nuovo.
                Ok(k) => {
                    if voce(nome)?.set_password(&k).is_ok() {
                        let _ = voce_di(SERVIZIO_VECCHIO, nome).map(|v| v.delete_credential());
                    }
                    Ok(k)
                }
                Err(_) => Err(ErroreChiave::Mancante(cs_i18n::tr!("ai-portachiavi", SERVIZIO = SERVIZIO, nome = nome))),
            },
            Err(e) => Err(ErroreChiave::Portachiavi(e.to_string())),
        }
    }

    /// Saves a key in the keyring; a keyring failure becomes [`ErroreChiave::Portachiavi`].
    pub fn salva(nome: &str, chiave: &str) -> Result<(), ErroreChiave> {
        voce(nome)?.set_password(chiave).map_err(|e| ErroreChiave::Portachiavi(e.to_string()))
    }

    /// Removes a key from the keyring; a missing entry is fine.
    pub fn togli(nome: &str) -> Result<(), ErroreChiave> {
        match voce(nome)?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(e) => Err(ErroreChiave::Portachiavi(e.to_string())),
        }
    }
}

/// The same functions in a build without the `portachiavi` feature: they always fail.
#[cfg(not(feature = "portachiavi"))]
mod portachiavi {
    use super::ErroreChiave;

    /// The "this build has no keyring support" error, always.
    fn assente<T>() -> Result<T, ErroreChiave> {
        Err(ErroreChiave::Portachiavi(cs_i18n::tr!("ai-questa-versione-compilata-senza-portachiavi")))
    }

    /// Always errors: this build has no keyring support.
    pub fn leggi(_: &str) -> Result<String, ErroreChiave> {
        assente()
    }

    /// Always errors: this build has no keyring support.
    pub fn salva(_: &str, _: &str) -> Result<(), ErroreChiave> {
        assente()
    }

    /// Always errors: this build has no keyring support.
    pub fn togli(_: &str) -> Result<(), ErroreChiave> {
        assente()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Keys come from an environment variable and from a command (no shell involved).
    #[test]
    fn variabile_e_comando() {
        std::env::set_var("CS_CHIAVE_PROVA", " sk-123 \n");
        assert_eq!(leggi(&FonteChiave::Env("CS_CHIAVE_PROVA".into())).unwrap(), "sk-123");
        assert!(matches!(
            leggi(&FonteChiave::Env("CS_NON_ESISTE_XYZ".into())),
            Err(ErroreChiave::Mancante(_))
        ));
        #[cfg(unix)]
        {
            assert_eq!(leggi(&FonteChiave::Comando("echo sk-456 altro".into())).unwrap(), "sk-456 altro");
            assert!(leggi(&FonteChiave::Comando("false".into())).is_err());
            assert!(leggi(&FonteChiave::Comando("programma-che-non-esiste-xyz".into())).is_err());
            // Niente shell: il punto e virgola è un argomento come un altro.
            assert_eq!(leggi(&FonteChiave::Comando("echo a;rm".into())).unwrap(), "a;rm");
        }
    }
}
