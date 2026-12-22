//! Spazi copiati così come sono su disco, per l'archivio git (`docs/esportazione.md`,
//! «Archivio git»): la cartella di uno spazio si copia fuori com'è (cifrata, se lo spazio lo
//! è) e si rimette dentro, sostituendo lo spazio con lo stesso id se c'è già.

use std::fs;
use std::io;
use std::path::Path;

use cs_model::Uuid;
use cs_store::{SpaceKind, SpaceMeta};

use crate::{lock, Actor, Core, CoreError, Event, Permission, Result};

/// Files that are not copied: temporary files and locks.
///
/// A file is skipped when its name ends with `.tmp` or `.lock`, or starts with `.#` (emacs
/// lock files). Checked on every entry by [`copy_tree`].
fn skipped(name: &str) -> bool {
    name.ends_with(".tmp") || name.ends_with(".lock") || name.starts_with(".#")
}

/// Copies a folder with everything it contains (without following links). Returns the number of
/// files copied.
///
/// The destination folder is created if missing, then every entry (except the ones matched by
/// [`skipped`] and those whose name is not UTF-8) is handled recursively: directories are walked, files are copied
/// with [`fs::copy`] and counted. Symlinks are not followed, so a link is neither copied nor
/// descended into. Errors from creating, reading or copying are propagated to the caller.
pub fn copy_dir(src: &Path, dst: &Path) -> io::Result<u64> {
    copy_tree(src, dst, false)
}

/// The walk of [`copy_dir`]; with `sync` every copied file and every folder is also `fsync`ed,
/// so the copy is on the disk before it takes the place of something else.
fn copy_tree(src: &Path, dst: &Path, sync: bool) -> io::Result<u64> {
    fs::create_dir_all(dst)?;
    let mut n = 0;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(s) = name.to_str() else { continue };
        if skipped(s) {
            continue;
        }
        let ty = entry.file_type()?;
        if ty.is_dir() {
            n += copy_tree(&entry.path(), &dst.join(&name), sync)?;
        } else if ty.is_file() {
            let to = dst.join(&name);
            fs::copy(entry.path(), &to)?;
            if sync {
                fs::File::open(&to)?.sync_all()?;
            }
            n += 1;
        }
    }
    if sync {
        sync_dir(dst)?;
    }
    Ok(n)
}

/// Makes the file list of a folder persistent (on Unix a folder is `fsync`ed like a file).
#[cfg(unix)]
fn sync_dir(dir: &Path) -> io::Result<()> {
    fs::File::open(dir)?.sync_all()
}

/// On Windows a folder cannot be opened as a file; NTFS records renames in its journal anyway.
#[cfg(not(unix))]
fn sync_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

/// Puts the folder `new` (complete, already on the disk) in the place of `dst`.
///
/// If `dst` exists it is first renamed aside (`old`), then `new` takes its name and the old
/// folder is removed. If the second rename fails the old folder goes back in its place, so `dst`
/// is never left missing; if putting it back fails too, the error says where the old folder and
/// the complete copy are (both are left on the disk, and [`recover_swaps`] puts the old one back
/// at the next opening). After the swap a failed `fsync` of the parent folder or a failed removal
/// of the old folder are only logged: the space is already the new one. `new` and `old` must be
/// in the same folder as `dst` (same filesystem, so the renames are atomic).
fn swap_dir(new: &Path, dst: &Path, old: &Path) -> io::Result<()> {
    let parent = dst.parent().expect("la cartella di uno spazio ha una cartella sopra");
    if dst.exists() {
        fs::rename(dst, old)?;
        if let Err(e) = fs::rename(new, dst) {
            return Err(match fs::rename(old, dst) {
                Ok(()) => e,
                Err(e2) => io::Error::other(format!(
                    "{e}; lo spazio di prima non è tornato in {} ({e2}): è in {}, la copia completa in {}",
                    dst.display(),
                    old.display(),
                    new.display()
                )),
            });
        }
        if let Err(e) = sync_dir(parent) {
            tracing::warn!(cartella = %parent.display(), "fsync dopo la sostituzione dello spazio non riuscito: {e}");
        }
        if let Err(e) = fs::remove_dir_all(old) {
            tracing::warn!(cartella = %old.display(), "copia vecchia dello spazio non tolta: {e}");
        }
    } else {
        fs::rename(new, dst)?;
        if let Err(e) = sync_dir(parent) {
            tracing::warn!(cartella = %parent.display(), "fsync dopo la sostituzione dello spazio non riuscito: {e}");
        }
    }
    Ok(())
}

/// Repairs, at opening, a space replacement ([`swap_dir`]) interrupted by a crash, before the
/// store, the cache and the watcher look at the spaces.
///
/// In the folder of the spaces, every `.<id>.vecchio-….tmp` (a space moved aside) goes back to
/// `<id>` when that is missing (the crash came between the two renames: the space of before
/// returns), and it is removed when `<id>` is a complete space with its `space.json` (the swap
/// was done); if `<id>` exists without `space.json` nothing is removed or moved, only a warning
/// is logged. Only real folders are considered. Then every `.<id>.importa-….tmp` (a
/// copy that never took its place) is removed. Failures are only logged: opening goes on.
pub(crate) fn recover_swaps(spaces: &Path) {
    let Ok(entries) = fs::read_dir(spaces) else { return };
    let mut old = Vec::new();
    let mut copies = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(n) = name.to_str() else { continue };
        // Solo cartelle vere (non file né collegamenti): il resto non è una copia di uno spazio.
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let Some(rest) = n.strip_prefix('.').filter(|_| n.ends_with(".tmp")) else { continue };
        let Some((id, kind)) = rest.split_once('.') else { continue };
        let Ok(id) = Uuid::parse_str(id) else { continue };
        if kind.starts_with("vecchio-") {
            old.push((id, entry.path()));
        } else if kind.starts_with("importa-") {
            copies.push(entry.path());
        }
    }
    old.sort();
    for (id, path) in old {
        let dst = spaces.join(id.to_string());
        if dst.join("space.json").is_file() {
            if let Err(e) = fs::remove_dir_all(&path) {
                tracing::warn!(cartella = %path.display(), "copia vecchia dello spazio non tolta: {e}");
            }
        } else if dst.symlink_metadata().is_ok() {
            // C'è qualcosa al posto dello spazio ma non è uno spazio intero: non si sa quale
            // delle due copie sia quella buona, quindi non si toglie né si sposta niente.
            tracing::warn!(%id, cartella = %path.display(), "spazio senza space.json accanto a una copia vecchia: lascio tutto com'è");
        } else {
            match fs::rename(&path, &dst) {
                Ok(()) => tracing::warn!(%id, "sostituzione dello spazio interrotta: torna lo spazio di prima"),
                Err(e) => tracing::error!(cartella = %path.display(), "spazio di prima non rimesso al suo posto: {e}"),
            }
        }
    }
    for path in copies {
        if let Err(e) = fs::remove_dir_all(&path) {
            tracing::warn!(cartella = %path.display(), "copia interrotta dello spazio non tolta: {e}");
        }
    }
    if let Err(e) = sync_dir(spaces) {
        tracing::warn!(cartella = %spaces.display(), "fsync della cartella degli spazi non riuscito: {e}");
    }
}

/// The `space.json` of a copied folder: id, name (if plaintext), encrypted or not.
///
/// Reads and deserializes `space.json` inside `dir`. Fails with [`CoreError::Invalid`] (with
/// the path in the message) if the file cannot be read or does not parse as a [`SpaceMeta`].
pub fn read_space_file(dir: &Path) -> Result<SpaceMeta> {
    let path = dir.join("space.json");
    let bytes = fs::read(&path).map_err(|e| CoreError::Invalid(format!("{}: {e}", path.display())))?;
    serde_json::from_slice(&bytes).map_err(|e| CoreError::Invalid(format!("{}: {e}", path.display())))
}

impl Core {
    /// The on-disk folder of a space, to copy it as is.
    ///
    /// Checks that the actor may manage the space ([`Permission::SpaceManage`]) and returns the
    /// path the store uses for it. The copy is up to the caller (see [`copy_dir`]); nothing is
    /// read or modified here.
    pub fn space_dir_for_archive(&self, actor: &Actor, space: Uuid) -> Result<std::path::PathBuf> {
        self.authorize(actor, Some(space), Permission::SpaceManage)?;
        Ok(self.store.space_dir(space))
    }

    /// Restores a space from a copied folder (`space.json`, `objects/`, `media/`, `history/`…),
    /// with the same id: if the space already exists it replaces it. An encrypted space stays
    /// encrypted and locked: it opens with the keyring, like the others.
    ///
    /// Reads `space.json` to get the id and metadata; a trash space is refused. Permission is
    /// checked against the existing space ([`Permission::SpaceManage`]) or, for a new one,
    /// [`Permission::SpaceCreate`]. If the destination space exists and is currently unlocked,
    /// it is locked first so that the stored keys are not the wrong ones. Under the writer lock
    /// `src` is copied (skipping temp and lock files) into a hidden temporary folder next to
    /// the destination and `fsync`ed; on a local (role-less) installation the owner is
    /// rewritten to the actor in its `space.json`. Only then the copy takes the place of the
    /// destination ([`swap_dir`]: the old folder is renamed aside, the copy renamed in, the old
    /// one removed), so a failed copy leaves the existing space as it was (F9, 14 dicembre
    /// 2026) and the half-made copy is removed. The store then re-reads the metadata (so it knows whether the space is
    /// encrypted and the plaintext name), the index is re-synced — its read errors are only
    /// logged — and the owner and the members are remembered. An [`Event::SpaceRenamed`] or
    /// [`Event::SpaceCreated`] is emitted, and the freshly read [`SpaceMeta`] is returned.
    ///
    /// Fails with [`CoreError::Invalid`] for an unreadable or malformed `space.json`, a trash
    /// space, or any I/O trouble during the copy and the rewrite of `space.json`.
    pub fn import_space_dir(&self, actor: &Actor, src: &Path) -> Result<SpaceMeta> {
        let mut meta = read_space_file(src)?;
        if meta.kind == SpaceKind::Trash {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-cestino-non-importa")));
        }
        let id = meta.id;
        let existing = self.store.read_space_meta(id)?;
        match &existing {
            Some(_) => self.authorize(actor, Some(id), Permission::SpaceManage)?,
            None => self.authorize(actor, None, Permission::SpaceCreate)?,
        }
        // Le chiavi di uno spazio cifrato aperto qui potrebbero non essere più quelle giuste.
        if existing.is_some() && self.store.is_unlocked(id) {
            self.lock_space(id)?;
        }
        let dst = self.store.space_dir(id);
        let parent = dst.parent().expect("la cartella di uno spazio ha una cartella sopra").to_path_buf();
        {
            let _w = lock(&self.writer);
            // Il permesso si ricontrolla con il blocco preso (F10): uno tolto nel frattempo vale.
            match self.store.read_space_meta(id)? {
                Some(_) => self.authorize(actor, Some(id), Permission::SpaceManage)?,
                None => self.authorize(actor, None, Permission::SpaceCreate)?,
            }
            // F9: la copia va prima in una cartella accanto (nascosta e con `.tmp`, che il
            // deposito e l'osservatore ignorano), su disco; solo dopo prende il posto dello
            // spazio. Se la copia non riesce, lo spazio di prima resta com'era.
            let tmp = parent.join(format!(".{id}.importa-{}.tmp", cs_model::new_id()));
            let old = parent.join(format!(".{id}.vecchio-{}.tmp", cs_model::new_id()));
            let prepared = fs::create_dir_all(&parent)
                .map_err(|e| CoreError::Invalid(format!("{}: {e}", parent.display())))
                .and_then(|()| {
                    copy_tree(src, &tmp, true).map_err(|e| CoreError::Invalid(cs_i18n::tr!("core-copia-dello-spazio", e = e)))?;
                    // In locale lo spazio è dell'utente di qui.
                    if !self.auth.uses_roles() && meta.owner != actor.user {
                        let file = tmp.join("space.json");
                        let mut v: serde_json::Value = serde_json::from_slice(&fs::read(&file).map_err(|e| CoreError::Invalid(e.to_string()))?)
                            .map_err(|e| CoreError::Invalid(e.to_string()))?;
                        v["owner"] = serde_json::json!(actor.user.to_string());
                        cs_store::atomic_write(&file, &serde_json::to_vec_pretty(&v).map_err(|e| CoreError::Invalid(e.to_string()))?)?;
                        meta.owner = actor.user;
                    }
                    swap_dir(&tmp, &dst, &old).map_err(|e| CoreError::Invalid(cs_i18n::tr!("core-copia-dello-spazio", e = e)))
                });
            if let Err(e) = prepared {
                // Se lo spazio di prima non è tornato al suo posto (`old` c'è ancora), la copia
                // completa resta: l'errore dice dove sono tutte e due.
                if tmp.exists() && !old.exists() {
                    if let Err(e2) = fs::remove_dir_all(&tmp) {
                        tracing::warn!(cartella = %tmp.display(), "copia non riuscita dello spazio non tolta: {e2}");
                    }
                }
                return Err(e);
            }
            // Fa conoscere al deposito se è cifrato, e rilegge il nome (se in chiaro).
            if let Some(m) = self.store.read_space_meta(id)? {
                meta = m;
            }
            let report = lock(&self.index).sync_space(&self.store, id)?;
            for (o, e) in &report.errors {
                tracing::warn!(%o, %e, "file dello spazio importato non leggibile");
            }
            self.remember_access(&meta);
        }
        self.emit(if existing.is_some() { Event::SpaceRenamed { space: id } } else { Event::SpaceCreated { space: id } });
        Ok(meta)
    }
}
