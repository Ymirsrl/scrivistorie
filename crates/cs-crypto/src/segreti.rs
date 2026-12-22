//! Scrivere un file che contiene un segreto (il portachiavi, la chiave di sincronizzazione di
//! uno spazio in chiaro, la chiave del collegamento, il seme della chiave di firma).
//!
//! Revisione di sicurezza del 30 novembre 2026, B3. Prima i file si scrivevano con i permessi
//! predefiniti e poi si restringevano (per un attimo leggibili dagli altri utenti del sistema),
//! senza file temporaneo (un file a metà dopo un'interruzione), o con un temporaneo dal nome
//! fisso (che, se c'era già, teneva i suoi permessi).

use std::io::Write;
use std::path::Path;

/// Writes `bytes` to `path` without ever leaving a partial file or a moment when others can read
/// it: a temporary file with a new name, created from scratch (`create_new`: no already-existing
/// files or symlinks) with 0600 permissions, written and synced to disk, then renamed over the
/// old one; then the folder is synced to disk. On error the temporary file is removed.
///
/// The approach fixes the issues of the security review of 30 November 2026 (B3): the files
/// used to be written with the default permissions and restricted afterwards (a brief window
/// in which other users of the system could read them), without a temporary file (leaving a
/// half file after an interruption), or with a fixed-name temporary (which, when it already
/// existed, kept its permissions). Here the parent folder is created if needed, the temporary
/// name is a random suffix (`.name.xxxx.tmp`), and the directory fsync (unix only) makes the
/// rename durable. Any I/O error — including a pre-existing or symlinked temporary, which
/// `create_new` rejects — is returned after removing the partial temporary file.
///
/// # Errors
/// Returns a [`std::io::Error`] on any step of the write; on failure the temporary file is
/// best-effort removed before the error is returned.
pub fn write_secret(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("segreto");
    let suffix: String = crate::random::<8>().iter().map(|b| format!("{b:02x}")).collect();
    let tmp = dir.join(format!(".{name}.{suffix}.tmp"));
    let result = (|| {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)?;
        // La rinomina stessa sul disco (su Windows una cartella non si apre così: si salta).
        #[cfg(unix)]
        if let Ok(d) = std::fs::File::open(dir) {
            let _ = d.sync_all();
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}
