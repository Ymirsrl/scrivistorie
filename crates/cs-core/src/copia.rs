//! Duplicare e copiare elementi: un elemento (da solo o con tutto ciò che contiene) rifatto
//! con id nuovi in un altro punto dell'albero, dello stesso spazio o di un altro.
//!
//! La copia passa per un [pacchetto](crate::Package) in memoria: ogni oggetto e ogni blocco
//! riceve un id nuovo, riscritto nelle relazioni e nei riferimenti interni alla copia; i
//! riferimenti verso elementi fuori dalla copia restano come sono (verso gli originali). Le
//! immagini usate vanno nello spazio di arrivo. Non si copiano cronologia, commenti e
//! suggerimenti: la copia comincia la sua storia.
//!
//! Una copia che finisce sotto lo stesso genitore dell'originale (duplicare) prende il titolo
//! «`titolo` (copia)», per distinguerla.

use cs_model::{Uuid, REL_CHILDREN, TITLE_FIELDS};
use serde::Serialize;

use crate::{lock, order_roots, Actor, Core, CoreError, Result};

/// Where the copy goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyPlace {
    /// At the end of the children of an element, or at the first level of the space (`None`).
    Inside(Option<Uuid>),
    /// Right after an element, under its own parent.
    After(Uuid),
}

/// The copy that was made.
#[derive(Debug, Clone, Serialize)]
pub struct Copied {
    /// The new element (the copy of the chosen one).
    pub id: Uuid,
    /// The space the copy ended up in.
    pub space: Uuid,
    /// The parent of the copy (`None`: first level).
    pub parent: Option<Uuid>,
    /// The objects created (the element and, if copied, its descendants).
    pub count: usize,
}

impl Core {
    /// Copies the element `id` from space `from` to space `to`, at `place`; with `descendants`
    /// also everything it contains. Requires read on the original and create where the copy
    /// arrives; an encrypted space must be open.
    ///
    /// The copy is an export/import through an in-memory [`Package`](crate::Package): the whole
    /// subtree is serialized, every object and block gets a fresh id (references toward objects
    /// outside the copy stay on the originals), the images used are copied into the
    /// destination space, and history, comments and suggestions are not copied. If the copy
    /// ends up under the same parent as the original (a duplicate) the title gains «(copia)».
    /// Returns a [`Copied`] with the coordinates of the copy and its size (in objects).
    ///
    /// Fails with [`CoreError::Locked`] for an encrypted but locked space, with the
    /// [`crate::CoreError`]s of the export/import steps (permissions, not-found elements,
    /// package problems) and with [`CoreError::Invalid`] when the package results empty.
    pub fn copy_object(
        &self,
        actor: &Actor,
        from: Uuid,
        id: Uuid,
        to: Uuid,
        place: CopyPlace,
        descendants: bool,
    ) -> Result<Copied> {
        for s in [from, to] {
            if self.store.is_encrypted(s) && !self.store.is_unlocked(s) {
                return Err(CoreError::Locked(s));
            }
        }
        self.require_writable(to)?;
        let (parent, position) = self.copy_target(to, place)?;
        let original_parent = lock(&self.index).parent_of(id)?;
        let mut package = self.export_package(actor, from, Some(id), descendants)?;
        // Accanto all'originale: «(copia)» nel titolo.
        if from == to && parent == original_parent {
            if let Some(first) = package.oggetti.first_mut() {
                mark_as_copy(first);
            }
        }
        let (top, count) = self.import_package_at(actor, to, parent, position, package)?;
        let id = top.first().copied().ok_or_else(|| CoreError::Invalid(cs_i18n::tr!("core-pacchetto-vuoto")))?;
        tracing::info!(%from, %to, %id, oggetti = count, "copiato");
        Ok(Copied { id, space: to, parent, count })
    }

    /// The parent and position for the copy.
    ///
    /// Resolves a [`CopyPlace`] into the `(parent, position)` pair understood by the import:
    /// `Inside(None)` gives `(None, None)` (first level), `Inside(Some(p))` gives `(Some(p),
    /// None)` (end of the children) after checking that `p` is in the destination space,
    /// `After(sibling)` gives the sibling's parent and the position right after it (computed
    /// among the written children of the parent, or among the ordered roots). Fails with
    /// [`CoreError::NotFound`] when the target element is not in the destination space.
    fn copy_target(&self, to: Uuid, place: CopyPlace) -> Result<(Option<Uuid>, Option<usize>)> {
        let index = lock(&self.index);
        let check = |id: Uuid| -> Result<()> {
            if index.space_of(id)? != Some(to) {
                return Err(CoreError::NotFound(cs_i18n::tr!("core-oggetto-nello-spazio-arrivo", np = id)));
            }
            Ok(())
        };
        match place {
            CopyPlace::Inside(None) => Ok((None, None)),
            CopyPlace::Inside(Some(p)) => {
                check(p)?;
                Ok((Some(p), None))
            }
            CopyPlace::After(sibling) => {
                check(sibling)?;
                let parent = index.parent_of(sibling)?;
                // La posizione si conta come la conta l'inserimento: tra i figli scritti nel
                // genitore, o tra le radici nel loro ordine.
                let at = match parent {
                    Some(p) => {
                        drop(index);
                        let p = self.load(to, p)?;
                        p.rel.get(REL_CHILDREN).and_then(|c| c.iter().position(|t| t.id() == sibling))
                    }
                    None => {
                        let mut roots = index.children(to, None)?;
                        order_roots(&mut roots, &self.require_space(to)?.root_order);
                        roots.iter().position(|n| n.info.id == sibling)
                    }
                };
                Ok((parent, at.map(|i| i + 1)))
            }
        }
    }
}

/// Appends «(copy)» to the object title (in JSON, as it is in the package).
///
/// Looks for the first non-empty of the [`TITLE_FIELDS`] in the `fields` object and replaces
/// it with `«<title> (copia)»` (the localized label); if there is no such field, nothing
/// changes. Used only when the copy sits next to its original.
fn mark_as_copy(object: &mut serde_json::Value) {
    let Some(fields) = object.get_mut("fields").and_then(|f| f.as_object_mut()) else {
        return;
    };
    for key in TITLE_FIELDS {
        if let Some(serde_json::Value::String(title)) = fields.get_mut(*key) {
            if !title.trim().is_empty() {
                *title = cs_i18n::tr!("core-copy-title", title = title.trim());
                return;
            }
        }
    }
}
