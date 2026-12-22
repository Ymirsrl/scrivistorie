//! Il pacchetto standard (fase 6.5): com'è quello in uso e come lo si sostituisce.
//!
//! Il pacchetto vale per tutti gli utenti, quindi lo sostituisce solo chi ha il permesso
//! `SchemaAdmin` (in locale, l'utente). Un pacchetto nuovo si accetta solo se:
//! 1. rispetta il contratto con il nucleo (`cs_schema::check_standard`);
//! 2. rispetto a quello in uso aggiunge soltanto, con una versione più alta
//!    (`cs_schema::check_upgrade`);
//! 3. non fa saltare nessun file dello schema dell'utente che oggi si carica (per esempio
//!    una chiave che il pacchetto nuovo si prende).
//!
//! Se va tutto bene il file si scrive in modo atomico e lo schema si ricarica; il pacchetto
//! accettato diventa anche il "precedente", il ripiego se un giorno il file venisse rovinato.

use std::fs;

use cs_schema::{check_standard, check_upgrade, read_user_files, Level, Package, Schema, STANDARD_FILE, STANDARD_PREVIOUS_FILE};
use serde::Serialize;

use cs_model::Uuid;
use cs_store::SpaceKind;

use crate::{lock, Actor, Core, CoreError, Event, Permission, Result};

/// The state of the standard package.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StandardInfo {
    /// The version in use; `None` if there is no package at all.
    pub version: Option<u64>,
    /// The version of the `pacchetto.json` file, even if it was rejected.
    pub file_version: Option<u64>,
    /// Why the file was rejected (in that case the previous package is in use).
    pub rejected: Vec<String>,
    /// New types added by the package.
    pub types: usize,
    /// New fields added by the package, on new or core types.
    pub fields: usize,
    /// New relations added by the package.
    pub relations: usize,
}

impl Core {
    /// The standard package in use and the state of its file.
    ///
    /// Reads the schema of the local user (the package is the same for everyone), the version
    /// stored in `STANDARD_FILE` if it parses, and the warnings that concern that file; counts
    /// the schema items with [`Level::Standard`]. Never fails: missing files and unreadable
    /// schemas just yield `None` or empty values.
    pub fn standard_info(&self) -> StandardInfo {
        // Il pacchetto è lo stesso per tutti: basta lo schema di un utente qualsiasi.
        let schema = self.schema_of(Uuid::nil());
        let file_version = fs::read_to_string(self.store.root().join(STANDARD_FILE))
            .ok()
            .and_then(|t| serde_json::from_str::<Package>(&t).ok())
            .map(|p| p.version);
        let rejected = schema.warnings().iter().filter(|w| w.source == STANDARD_FILE).map(|w| w.message.clone()).collect();
        let types = schema.types().iter().filter(|t| t.level == Level::Standard).count();
        let fields = schema.types().iter().flat_map(|t| &t.fields).filter(|f| f.level == Level::Standard).count();
        let relations = schema.relations().iter().filter(|r| r.level == Level::Standard).count();
        StandardInfo { version: schema.standard_version(), file_version, rejected, types, fields, relations }
    }

    /// How much the types, fields and relations are used in the user's spaces that use their
    /// schema (the trash excluded).
    ///
    /// Returns a [`cs_index::Usage`] with the counters for every space of `actor` whose owner
    /// is the actor itself and whose kind is [`SpaceKind::Normal`]. Can fail with a store or
    /// index error (see [`crate::Result`]).
    pub fn schema_usage(&self, actor: &Actor) -> Result<cs_index::Usage> {
        let mut spaces = Vec::new();
        for id in self.store.list_spaces()? {
            if let Some(meta) = self.store.read_space_meta(id)? {
                if meta.owner == actor.user && meta.kind == SpaceKind::Normal {
                    spaces.push(id);
                }
            }
        }
        Ok(lock(&self.index).usage(&spaces)?)
    }

    /// The users that have their own schema files (the local user always included).
    ///
    /// Scans the `users/` subfolder of the schema directory, which has one folder per user, and
    /// returns their ids after the local user (the nil uuid). Unreadable entries and names that
    /// are not uuids are silently skipped.
    fn schema_users(&self) -> Vec<Uuid> {
        let mut out = vec![Uuid::nil()];
        if let Ok(entries) = fs::read_dir(self.schema_dir().join("users")) {
            out.extend(
                entries
                    .filter_map(|e| e.ok()?.file_name().to_str()?.parse::<Uuid>().ok())
                    .filter(|u| !u.is_nil()),
            );
        }
        out
    }

    /// The text of the package in use (the current one if accepted, otherwise the previous one).
    ///
    /// If the current file was rejected, the previous package is returned; otherwise the
    /// current file is preferred and the previous one is a fallback. Returns `None` when no
    /// readable package exists.
    pub fn standard_text(&self) -> Option<String> {
        let read = |rel: &str| fs::read_to_string(self.store.root().join(rel)).ok();
        let rejected = self.schema_of(Uuid::nil()).warnings().iter().any(|w| w.source == STANDARD_FILE);
        if rejected {
            read(STANDARD_PREVIOUS_FILE)
        } else {
            read(STANDARD_FILE).or_else(|| read(STANDARD_PREVIOUS_FILE))
        }
    }

    /// Replaces the standard package, after the checks described at the top of the module. If
    /// something goes wrong nothing changes and the [`CoreError::Contract`] error lists the reasons.
    ///
    /// The `actor` must have [`Permission::SchemaAdmin`]. The new text is validated against the
    /// schema contract and as an upgrade of the current package (`check_upgrade`), then its
    /// loading is dry-run against every user's own files: any file that loads today must still
    /// load. If all the checks pass the file is written atomically (a `.tmp` then a rename) and
    /// the schema is reloaded, emitting an [`Event::SchemaChanged`]. On any failure — invalid
    /// text, rejected upgrade, dry-run warnings — nothing is written and the reasons are
    /// returned as [`CoreError::Contract`]; I/O errors surface as [`CoreError::Store`].
    ///
    /// Returns the new [`StandardInfo`] on success.
    pub fn replace_standard(&self, actor: &Actor, text: &str) -> Result<StandardInfo> {
        self.authorize(actor, None, Permission::SchemaAdmin)?;
        let _w = lock(&self.writer);
        let pkg = check_standard(text).map_err(CoreError::Contract)?;
        let mut errors = Vec::new();
        if let Some(old) = self.standard_text().and_then(|t| serde_json::from_str::<Package>(&t).ok()) {
            errors.extend(check_upgrade(&old, &pkg));
        }
        // Prova a secco con i file di ogni utente: quelli che oggi si caricano devono caricarsi ancora.
        for user in self.schema_users() {
            let user_files = read_user_files(self.store.root(), user);
            let files: Vec<(&str, &str)> = user_files.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
            let before = self.schema_of(user);
            let after = Schema::load(&[(STANDARD_FILE, text)], &files);
            let whose = if user == actor.user { cs_i18n::tr!("core-tuo-file") } else { cs_i18n::tr!("core-file", user = user) };
            for w in after.warnings() {
                let was_skipped = before.warnings().iter().any(|b| b.source == w.source);
                if w.source != STANDARD_FILE && !was_skipped {
                    errors.push(cs_i18n::tr!("core-non-caricherebbe-piu", whose = whose, v1 = if user == actor.user { format!(" {}", w.source) } else { w.source.clone() }, v2 = w.message));
                }
            }
        }
        if !errors.is_empty() {
            return Err(CoreError::Contract(errors));
        }
        let dest = self.store.root().join(STANDARD_FILE);
        let io = |e: std::io::Error| CoreError::Store(cs_store::StoreError::Io { path: dest.clone(), source: e });
        fs::create_dir_all(dest.parent().expect("il file ha una cartella")).map_err(io)?;
        let tmp = dest.with_extension("json.tmp");
        fs::write(&tmp, text).and_then(|()| fs::rename(&tmp, &dest)).map_err(io)?;
        self.reload_schema();
        self.emit(Event::SchemaChanged);
        tracing::info!(version = pkg.version, "pacchetto standard sostituito");
        Ok(self.standard_info())
    }
}
