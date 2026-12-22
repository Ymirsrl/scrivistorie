//! Chiavi leggibili dello schema utente: ricavate dal nome alla creazione, poi fisse.

use unicode_normalization::UnicodeNormalization;

/// Maximum length of a key.
pub const MAX_KEY_LEN: usize = 40;

/// `true` if `key` is a valid user-schema key: lowercase letters, digits and `_`, starting with a
/// letter, at most 40 characters.
pub fn is_valid_user_key(key: &str) -> bool {
    let mut chars = key.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase())
        && key.len() <= MAX_KEY_LEN
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// The key for a new label: lowercase, accents removed, spaces and punctuation as `_`; if it is
/// already taken (`taken`) or empty, with a number (`motto_2`, `campo`).
///
/// E.g. `Data di nascita` → `data_di_nascita`; `Città` → `citta`; `L'arma` → `l_arma`.
///
/// Normalizes the label with NFD (so diacritics fall apart and are dropped), keeps ASCII
/// letters and digits, folds the other ASCII characters and whitespace into a single `_`,
/// trims the underscores, caps the length at [`MAX_KEY_LEN`] and ensures it starts with a
/// lowercase letter (`campo` when empty, `c_` prefixed otherwise). If the resulting key is
/// `taken`, a `_2`, `_3`, … suffix is appended (the base truncated to fit); by the pigeonhole
/// of natural numbers a free suffix always exists, so the `expect` never fires.
pub fn key_from_label(label: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut base = String::new();
    for c in label.nfd() {
        if c.is_ascii_alphanumeric() {
            base.push(c.to_ascii_lowercase());
        } else if (c.is_ascii() || c.is_whitespace()) && !base.is_empty() && !base.ends_with('_') {
            base.push('_');
        }
        // I segni diacritici (e gli altri caratteri non ASCII) si tolgono.
    }
    let mut base: String = base.trim_matches('_').chars().take(MAX_KEY_LEN).collect();
    base = base.trim_end_matches('_').to_owned();
    if !base.chars().next().is_some_and(|c| c.is_ascii_lowercase()) {
        base = if base.is_empty() { "campo".to_owned() } else { format!("c_{base}") };
        base.truncate(MAX_KEY_LEN);
    }
    if !taken(&base) {
        return base;
    }
    (2..)
        .map(|n| {
            let suffix = format!("_{n}");
            let mut b = base.clone();
            b.truncate(MAX_KEY_LEN - suffix.len());
            format!("{}{suffix}", b.trim_end_matches('_'))
        })
        .find(|k| !taken(k))
        .expect("un numero libero c'è sempre")
}
