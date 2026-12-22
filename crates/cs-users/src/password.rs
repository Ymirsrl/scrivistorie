//! Le regole per le password nuove (decisione A7 di `docs/fase10-piano.md`): almeno
//! [`MIN_PASSWORD`] caratteri, nessuna regola di composizione (niente obbligo di maiuscole o
//! simboli), ma niente password comuni, ripetitive o che contengono il nome o la mail.
//! Le password già salvate restano valide: le regole valgono quando se ne sceglie una.

use std::collections::HashSet;
use std::sync::OnceLock;

use crate::{invalid, Result};

/// Minimum length of a new password.
pub const MIN_PASSWORD: usize = 12;

/// The set of common passwords, loaded once from the bundled list.
///
/// Lazily loads and stores (in a `OnceLock`) the non-empty, non-comment lines of the bundled
/// `data/password-comuni.txt` file. Compare passwords in lowercase, as the check does.
fn common() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| {
        include_str!("../data/password-comuni.txt")
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect()
    })
}

/// Checks a new password. `personal`: username, email, display name.
///
/// Returns `Ok(())` when the rule of module docs (decision A7) is satisfied: at least
/// [`MIN_PASSWORD`] characters, not a common password (case-insensitive), at least 5 distinct
/// characters, and not containing any personal word of 4+ characters (for emails only the
/// part before the `@` matters). Otherwise returns the localized error of the first rule
/// violated. Already-saved passwords are not rechecked: the rules apply when choosing one.
///
/// # Errors
/// Returns the `invalid` [`crate::Result`] error with a localized message for each rejected
/// password; `Ok(())` for an accepted one.
pub fn check(password: &str, personal: &[&str]) -> Result<()> {
    let n = password.chars().count();
    if n < MIN_PASSWORD {
        return Err(invalid(cs_i18n::tr!("users-password-deve-avere-almeno-caratteri", MIN_PASSWORD = MIN_PASSWORD)));
    }
    let lower = password.to_lowercase();
    if common().contains(lower.as_str()) {
        return Err(invalid(cs_i18n::tr!("users-questa-password-tra-piu-usate")));
    }
    let distinct: HashSet<char> = lower.chars().collect();
    if distinct.len() < 5 {
        return Err(invalid(cs_i18n::tr!("users-password-ha-troppi-caratteri-ripetuti")));
    }
    for p in personal {
        // Della mail conta la parte prima della @.
        let p = p.split('@').next().unwrap_or_default().trim().to_lowercase();
        if p.chars().count() >= 4 && lower.contains(&p) {
            return Err(invalid(cs_i18n::tr!("users-password-non-deve-contenere-nome")));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::check;

    /// The rules accept long phrases and reject short, common, repetitive and personal passwords.
    #[test]
    fn regole() {
        assert!(check("corta", &[]).is_err());
        assert!(check("password1234", &[]).is_err(), "comune");
        assert!(check("PASSWORD1234", &[]).is_err(), "comune anche in maiuscolo");
        assert!(check("aaaaaaaaaaaaaaaa", &[]).is_err(), "ripetuta");
        assert!(check("ababababcdcdcd", &[]).is_err(), "quattro caratteri soli");
        assert!(check("anna.rossi.1987", &["anna.rossi@esempio.it"]).is_err(), "contiene la mail");
        assert!(check("il rifugio di neve", &["anna"]).is_ok(), "frase lunga, senza simboli: va bene");
        assert!(check("ilrifugiodianna", &["anna"]).is_err(), "contiene il nome utente");
        assert!(check("cavallo batteria graffetta", &["bo"]).is_ok(), "nomi brevi non contano");
    }
}
