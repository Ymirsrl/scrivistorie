//! Watching files changed outside the app.

use std::path::{Component, Path};

use notify::{RecommendedWatcher, RecursiveMode, Watcher as _};
use uuid::Uuid;

use crate::{Result, Store, StoreError};

/// An object file created, modified or deleted.
///
/// It does not say what happened: whoever receives it rereads the file (or notices it is
/// gone) and compares the hash. The app's own writes also generate these events; the hash
/// comparison makes them harmless.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileChange {
    /// The space of the changed object.
    pub space: Uuid,
    /// The changed object.
    pub id: Uuid,
}

/// Keeps the watching active: it stops when this is dropped.
pub struct Watcher {
    /// The underlying `notify` watcher; dropped with this struct.
    _inner: RecommendedWatcher,
}

impl Store {
    /// Recognizes the path of an object file: `<root>/spaces/<space>/objects/<id>.json`.
    /// Temporary files and any other path return `None`.
    ///
    /// Returns a change only for paths whose components are exactly that layout and whose
    /// space and object segments parse as UUIDs.
    pub fn classify(&self, path: &Path) -> Option<FileChange> {
        let rel = path.strip_prefix(&self.root).ok()?;
        let parts: Vec<&str> = rel
            .components()
            .map(|c| match c {
                Component::Normal(s) => s.to_str(),
                _ => None,
            })
            .collect::<Option<_>>()?;
        let [spaces, space, objects, file] = parts.as_slice() else { return None };
        if *spaces != "spaces" || *objects != "objects" {
            return None;
        }
        let id = file.strip_suffix(".json")?;
        Some(FileChange { space: Uuid::parse_str(space).ok()?, id: Uuid::parse_str(id).ok()? })
    }

    /// Starts recursive watching of the `spaces/` folder. `on_change` is called from a
    /// `notify` thread, once per touched object file.
    ///
    /// Only content events (creations, data modifications, close-after-write, renames and
    /// removals) reach the callback; the callback must not be slow, as it runs on the
    /// watcher thread. Returns `StoreError::Watch` when the watcher or the watch cannot be
    /// created.
    pub fn watch(&self, on_change: impl Fn(FileChange) + Send + 'static) -> Result<Watcher> {
        let store = self.clone();
        let mut inner = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(event) = res {
                if !is_content_change(&event.kind) {
                    return;
                }
                for path in &event.paths {
                    if let Some(change) = store.classify(path) {
                        on_change(change);
                    }
                }
            }
        })
        .map_err(|e| StoreError::Watch(e.to_string()))?;
        inner
            .watch(&self.root.join("spaces"), RecursiveMode::Recursive)
            .map_err(|e| StoreError::Watch(e.to_string()))?;
        Ok(Watcher { _inner: inner })
    }
}

/// Watches any folder with its subfolders (creating it if needed): `on_change` is called
/// on every `.json` file change (except temporary and hidden files) and on every new folder.
/// Used for the schema, which is reread entirely on each change.
pub fn watch_dir(dir: &Path, on_change: impl Fn() + Send + 'static) -> Result<Watcher> {
    std::fs::create_dir_all(dir).map_err(|e| StoreError::Watch(e.to_string()))?;
    let mut inner = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        let Ok(event) = res else { return };
        if !is_content_change(&event.kind) {
            return;
        }
        // Una cartella nuova conta anche lei: i file scritti subito dentro possono arrivare prima
        // che l'osservazione la raggiunga.
        let folder = matches!(event.kind, notify::EventKind::Create(notify::event::CreateKind::Folder));
        let relevant = folder || event.paths.iter().any(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            name.ends_with(".json") && !name.starts_with('.')
        });
        if relevant {
            on_change();
        }
    })
    .map_err(|e| StoreError::Watch(e.to_string()))?;
    inner.watch(dir, RecursiveMode::Recursive).map_err(|e| StoreError::Watch(e.to_string()))?;
    Ok(Watcher { _inner: inner })
}

/// Only creations, data modifications, renames and deletions count.
///
/// Access events (open and close for reading) must be discarded: whoever receives the
/// event rereads the file, and that read would generate another access event, in an
/// infinite loop eating an entire core.
fn is_content_change(kind: &notify::EventKind) -> bool {
    use notify::event::{AccessKind, AccessMode, ModifyKind};
    use notify::EventKind;
    match kind {
        EventKind::Create(_) | EventKind::Remove(_) => true,
        EventKind::Modify(ModifyKind::Metadata(_)) => false,
        EventKind::Modify(_) => true,
        // Chiusura dopo una scrittura: il contenuto è definitivo.
        EventKind::Access(AccessKind::Close(AccessMode::Write)) => true,
        EventKind::Access(_) | EventKind::Any | EventKind::Other => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    /// Only real object-file paths classify; temporary files and anything else do not.
    #[test]
    fn classifica_solo_i_file_oggetto() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let (space, id) = (Uuid::now_v7(), Uuid::now_v7());
        let ok = store.object_path(space, id);
        assert_eq!(store.classify(&ok), Some(FileChange { space, id }));
        let objects = store.objects_dir(space);
        assert_eq!(store.classify(&objects.join(format!(".{id}.json.abc.tmp"))), None);
        assert_eq!(store.classify(&objects.join("note.txt")), None);
        assert_eq!(store.classify(&store.space_dir(space).join("assets").join(format!("{id}.json"))), None);
        assert_eq!(store.classify(Path::new("/altrove/x.json")), None);
    }

    /// An object file written from outside produces a change event with space and id.
    #[test]
    fn segnala_un_file_scritto_dall_esterno() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let space = Uuid::now_v7();
        store.create_space(space).unwrap();
        let (tx, rx) = mpsc::channel();
        let _w = store.watch(move |c| tx.send(c).unwrap()).unwrap();
        let mut o = cs_model::Object::new("appunto");
        store.write_object(space, &mut o).unwrap();
        let change = rx.recv_timeout(Duration::from_secs(5)).expect("nessun evento dal watcher");
        assert_eq!(change, FileChange { space, id: o.id });
    }

    /// Reading a file (as the receiver of an event does) generates no further events.
    #[test]
    fn leggere_un_file_non_genera_eventi() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let space = Uuid::now_v7();
        store.create_space(space).unwrap();
        let mut o = cs_model::Object::new("appunto");
        store.write_object(space, &mut o).unwrap();
        let (tx, rx) = mpsc::channel();
        let _w = store.watch(move |c| tx.send(c).unwrap()).unwrap();
        // Come fa chi riceve un evento: rilegge il file. Non deve produrre altri eventi.
        for _ in 0..5 {
            store.read_object(space, o.id).unwrap();
        }
        assert!(rx.recv_timeout(Duration::from_millis(500)).is_err(), "una lettura ha generato un evento");
    }
}
