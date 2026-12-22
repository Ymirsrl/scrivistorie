//! People's names in the app, to show who wrote or changed something.
//!
//! «Tu» for the implicit user and for the link account (the edits made here are signed by
//! that account: `Actor::author`). The other people are those of the shared spaces: at every
//! sync round the server sends, with the state, the usernames and the names of the people of
//! the account's spaces, and the app keeps them in `nomi.json` in the configuration folder
//! (next to `persone.json`, the keys seen while sharing). Those who are not there (for
//! example a person removed from a space before the app saw them) are «un'altra persona».

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::AppState;

/// The file in the configuration folder.
pub const FILE: &str = "nomi.json";

/// A person as the server sends them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Persona {
    /// The account username.
    pub username: String,
    /// The display name, if set.
    #[serde(default)]
    pub nome: String,
}

impl Persona {
    /// The name to show: the display name, or the username when it is empty.
    fn mostra(&self) -> String {
        if self.nome.trim().is_empty() { self.username.clone() } else { self.nome.clone() }
    }
}

/// The people file in the configuration folder.
fn path(st: &AppState) -> PathBuf {
    st.link.dir().join(FILE)
}

/// The remembered people read from disk (empty map if unreadable).
fn leggi(st: &AppState) -> BTreeMap<Uuid, Persona> {
    std::fs::read_to_string(path(st)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Remembers the people that arrived with the server state (`{"<id>": {username, nome}}`). People
/// are added and updated, never removed: the old history still shows their names.
///
/// Writes `nomi.json` atomically (tmp + rename) only when something changed; failures are
/// logged, not fatal.
pub(crate) fn ricorda(st: &AppState, persone: &Value) {
    let Some(map) = persone.as_object() else { return };
    let mut tutte = leggi(st);
    let mut cambiate = false;
    for (id, p) in map {
        let (Ok(id), Ok(p)) = (id.parse::<Uuid>(), serde_json::from_value::<Persona>(p.clone())) else { continue };
        if tutte.get(&id) != Some(&p) {
            tutte.insert(id, p);
            cambiate = true;
        }
    }
    if cambiate {
        let file = path(st);
        let tmp = file.with_extension("json.tmp");
        let ok = std::fs::create_dir_all(st.link.dir()).is_ok()
            && serde_json::to_vec_pretty(&tutte).is_ok_and(|b| std::fs::write(&tmp, b).is_ok())
            && std::fs::rename(&tmp, &file).is_ok();
        if !ok {
            tracing::warn!("{FILE}: nomi delle persone non salvati");
        }
    }
}

/// Is it the app user (or the account that signs for it)?
pub(crate) fn sono_io(st: &AppState, id: Uuid) -> bool {
    id.is_nil() || st.link.person().is_some_and(|p| p.id == id)
}

/// The name of another person; `None` if it is the app user.
///
/// Returns the remembered display name (username when no display name), falling back to the
/// translated "un'altra persona" for unknown people.
pub(crate) fn nome(st: &AppState, id: Uuid) -> Option<String> {
    if sono_io(st, id) {
        return None;
    }
    Some(leggi(st).get(&id).map(Persona::mostra).unwrap_or_else(|| cs_i18n::tr!("web-altra-persona")))
}
