//! Immagini degli spazi: caricamento, lettura, copia tra spazi, pulizia dei file non usati.
//!
//! Il file sta in `spaces/<id>/media/<impronta>.<ext>` (si veda `cs-store`); i blocchi
//! immagine lo citano con `src: "media/<impronta>.<ext>"`.

use std::collections::HashSet;
use std::time::{Duration, SystemTime};

use cs_model::{Block, BlockKind, Object};
use cs_store::{media_file_of_src, MediaInfo, MediaKind, MediaRejected};
use cs_model::Uuid;

use crate::{lock, Actor, Core, CoreError, Result};

/// After how many days an image that no object uses (trash included) is deleted, see
/// `Core::purge_unused_media`.
pub const MEDIA_UNUSED_DAYS: u64 = 30;

/// The maximum size in bytes of an uploaded image: `put_media` refuses anything bigger.
pub const MEDIA_MAX_BYTES: usize = 50 * 1024 * 1024;

/// The names of the `media/` files referenced by an object: the `src` of its image blocks
/// (searching inside quotes and lists) and the string values of its fields that point into
/// `media/` (cover, portrait…).
///
/// The same reference can appear more than once (no deduplication); it is what the garbage
/// collection uses to know which files are still in use.
pub fn media_refs(o: &Object) -> Vec<String> {
    /// Collects the media names of an image block, recursing into quotes and lists.
    fn visit(b: &Block, out: &mut Vec<String>) {
        match &b.kind {
            BlockKind::Image(img) => {
                if let Some(name) = media_file_of_src(&img.src) {
                    out.push(name.to_owned());
                }
            }
            BlockKind::Quote { children } => children.iter().for_each(|c| visit(c, out)),
            BlockKind::List { items, .. } => items.iter().flat_map(|i| &i.children).for_each(|c| visit(c, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for b in o.body.iter().flatten() {
        visit(b, &mut out);
    }
    // I campi immagine (copertina, ritratto…): qualsiasi valore che è un'immagine di `media/`.
    for v in o.fields.values() {
        if let Some(name) = v.as_str().and_then(media_file_of_src) {
            out.push(name.to_owned());
        }
    }
    out
}

impl Core {
    /// Saves an image in the space: checks the size (max `MEDIA_MAX_BYTES`) and the format,
    /// then stores the bytes and returns the `MediaInfo` (name, kind, dimensions).
    ///
    /// Requires the edit permission somewhere in the space and a writable space. Anything
    /// that is not JPEG, PNG, GIF, WebP or SVG is rejected with a `CoreError::Invalid`
    /// (format not supported, or not an image at all).
    pub fn put_media(&self, actor: &Actor, space: Uuid, bytes: &[u8]) -> Result<MediaInfo> {
        self.authorize_edit_somewhere(actor, space)?;
        self.require_writable(space)?;
        if bytes.len() > MEDIA_MAX_BYTES {
            return Err(CoreError::Invalid(cs_i18n::tr!("core-immagine-troppo-grande-mb-massimo", v0 = bytes.len() / (1024 * 1024), v1 = MEDIA_MAX_BYTES / (1024 * 1024))));
        }
        match self.store.put_media(space, bytes)? {
            Ok(info) => Ok(info),
            Err(MediaRejected::Unsupported(kind)) => Err(CoreError::Invalid(cs_i18n::tr!("core-formato-non-supportato-esporta-immagine", kind = kind))),
            Err(MediaRejected::NotAnImage) => Err(CoreError::Invalid(
                cs_i18n::tr!("core-file-non-immagine-supportata-jpeg"),
            )),
        }
    }

    /// Reads an image of the space by its file name, with its kind.
    ///
    /// Requires the enter permission on the space; `CoreError::NotFound` when the image does
    /// not exist.
    pub fn read_media(&self, actor: &Actor, space: Uuid, name: &str) -> Result<(MediaKind, Vec<u8>)> {
        self.authorize_enter(actor, space)?;
        self.store.read_media(space, name)?.ok_or_else(|| CoreError::NotFound(cs_i18n::tr!("core-immagine", name = name)))
    }

    /// Returns a reduced copy of a space image, made on demand by `make` (see
    /// `Store::media_variant` for the cache): useful for thumbnails.
    ///
    /// Requires the enter permission on the space; `CoreError::NotFound` when the image does
    /// not exist.
    pub fn read_media_variant(
        &self,
        actor: &Actor,
        space: Uuid,
        name: &str,
        variant: &str,
        make: impl FnOnce(&[u8], MediaKind) -> Option<(Vec<u8>, MediaKind)>,
    ) -> Result<(MediaKind, Vec<u8>)> {
        self.authorize_enter(actor, space)?;
        self.store.media_variant(space, name, variant, make)?.ok_or_else(|| CoreError::NotFound(cs_i18n::tr!("core-immagine", name = name)))
    }

    /// Reads an image referenced by a block's `src`, resolving it through `media_file_of_src`.
    ///
    /// `None` when the `src` does not point into `media/` or the image does not exist, so the
    /// callers do not need to handle the error of a missing image.
    pub fn read_media_src(&self, actor: &Actor, space: Uuid, src: &str) -> Option<(MediaKind, Vec<u8>)> {
        let name = media_file_of_src(src)?;
        self.read_media(actor, space, name).ok()
    }

    /// Returns the full on-disk path of an image (canonicalized), for the app that needs to
    /// read it directly.
    ///
    /// Requires the enter permission on the space; `CoreError::NotFound` when the image does
    /// not exist.
    pub fn media_file(&self, actor: &Actor, space: Uuid, name: &str) -> Result<std::path::PathBuf> {
        self.authorize_enter(actor, space)?;
        self.store
            .media_path(space, name)
            .and_then(|p| p.canonicalize().ok())
            .ok_or_else(|| CoreError::NotFound(cs_i18n::tr!("core-immagine", name = name)))
    }

    /// Copies an image from one space to another, for pasting text between spaces.
    ///
    /// Requires the enter permission on `from` and the edit permission somewhere in `to`
    /// (which must be writable). `CoreError::NotFound` when the image is not in `from`.
    pub fn copy_media(&self, actor: &Actor, from: Uuid, to: Uuid, name: &str) -> Result<()> {
        self.authorize_enter(actor, from)?;
        self.authorize_edit_somewhere(actor, to)?;
        self.require_writable(to)?;
        if self.store.copy_media(from, to, name)? {
            Ok(())
        } else {
            Err(CoreError::NotFound(cs_i18n::tr!("core-immagine", name = name)))
        }
    }

    /// Copies into `to` the images used by the given objects (before moving them there).
    ///
    /// Each image is copied at most once; a file that is already missing stays missing, it is
    /// not an error. `from == to` does nothing. Used when moving objects between spaces.
    pub(crate) fn copy_media_of(&self, from: Uuid, to: Uuid, objects: &[Object]) -> Result<()> {
        if from == to {
            return Ok(());
        }
        let mut done = HashSet::new();
        for o in objects {
            for name in media_refs(o) {
                if done.insert(name.clone()) {
                    // Un'immagine già mancante resta mancante: non è un errore.
                    self.store.copy_media(from, to, &name)?;
                }
            }
        }
        Ok(())
    }

    /// Deletes the images that no object of any space has used for more than
    /// [`MEDIA_UNUSED_DAYS`] days (by mtime, i.e. the upload time), in every space.
    ///
    /// Returns the number of files deleted. See `purge_unused_media_older_than` for the
    /// details.
    pub fn purge_unused_media(&self) -> Result<usize> {
        self.purge_unused_media_older_than(SystemTime::now() - Duration::from_secs(MEDIA_UNUSED_DAYS * 86_400))
    }

    /// Like `purge_unused_media`, deleting the images modified before `limit`, in every
    /// space; it also prunes the reduced-copy cache for the media that no longer exist in
    /// any space.
    ///
    /// Takes the writer lock. A space with any unreadable object is left untouched (a
    /// corrupt file could cite images); the reduced-copy cache is pruned even when nothing
    /// was deleted, and its failures are only logged.
    pub(crate) fn purge_unused_media_older_than(&self, limit: SystemTime) -> Result<usize> {
        let _w = lock(&self.writer);
        let mut n = 0;
        for space in self.store.list_spaces()? {
            let files = self.store.list_media(space)?;
            if files.is_empty() {
                continue;
            }
            let mut used = HashSet::new();
            let mut readable = true;
            for id in self.store.list_objects(space)? {
                match self.store.read_object(space, id) {
                    Ok(stored) => used.extend(media_refs(&stored.object)),
                    Err(_) => readable = false,
                }
            }
            // Un file illeggibile potrebbe citare immagini: nel dubbio lo spazio non si tocca.
            if !readable {
                continue;
            }
            for name in files {
                let old = self.store.media_modified(space, &name).is_some_and(|t| t < limit);
                if old && !used.contains(&name) && self.store.delete_media(space, &name)? {
                    n += 1;
                }
            }
        }
        // Le copie ridotte delle immagini che non ci sono più in nessuno spazio.
        let mut remaining = HashSet::new();
        for space in self.store.list_spaces()? {
            remaining.extend(self.store.list_media(space)?);
        }
        if let Err(e) = self.store.prune_media_cache(&remaining) {
            tracing::warn!("copie ridotte delle immagini non ripulite: {e}");
        }
        Ok(n)
    }
}
