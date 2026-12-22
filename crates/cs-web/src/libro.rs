//! The books of remembered keys (`persone.json`, `firme.json`): reading and writing them with a
//! backup copy next to each (20 dicembre 2026).
//!
//! These files hold the keys trusted on first use. A book that cannot be read used to count as
//! empty: every key would then be accepted again as if seen for the first time, without the
//! warning a changed key deserves. Now the last good copy is used instead.

use std::path::{Path, PathBuf};

use serde::{de::DeserializeOwned, Serialize};

/// Where the backup copy of `path` is (`persone.json` → `persone.json.copia`).
fn copia(path: &Path) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(".copia");
    p.into()
}

/// Reads one file: `Ok(None)` when it is not there, `Err` when it cannot be read or parsed.
fn uno<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    match std::fs::read(path) {
        Ok(b) => serde_json::from_slice(&b).map(Some).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Reads a book. A missing file is an empty book (nothing remembered yet, or deleted on
/// purpose); an unreadable one is replaced by its backup copy. Only when that is unusable too
/// the book is empty, with an error in the log: the keys will be remembered anew.
pub(crate) fn leggi<T: DeserializeOwned + Default>(path: &Path) -> T {
    match uno(path) {
        Ok(v) => v.unwrap_or_default(),
        Err(e) => match uno(&copia(path)) {
            Ok(Some(v)) => {
                tracing::warn!("{}: non si legge ({e}), si usa la copia", path.display());
                v
            }
            _ => {
                tracing::error!("{}: non si legge ({e}) e non c'è una copia: le chiavi ricordate si perdono", path.display());
                T::default()
            }
        },
    }
}

/// Writes a book and its backup copy, each atomically and readable only by its owner.
pub(crate) fn scrivi<T: Serialize>(path: &Path, book: &T) -> std::io::Result<()> {
    let b = serde_json::to_vec_pretty(book)?;
    cs_crypto::write_secret(path, &b)?;
    cs_crypto::write_secret(&copia(path), &b)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A damaged book is read from its copy; a deleted one is empty.
    #[test]
    fn un_libro_rovinato_si_legge_dalla_copia() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("persone.json");
        assert!(leggi::<Vec<String>>(&p).is_empty());
        scrivi(&p, &vec!["anna"]).unwrap();
        std::fs::write(&p, "{").unwrap();
        assert_eq!(leggi::<Vec<String>>(&p), ["anna"]);
        std::fs::write(copia(&p), "{").unwrap();
        assert!(leggi::<Vec<String>>(&p).is_empty());
        scrivi(&p, &vec!["anna"]).unwrap();
        std::fs::remove_file(&p).unwrap();
        assert!(leggi::<Vec<String>>(&p).is_empty(), "tolto apposta");
    }
}
