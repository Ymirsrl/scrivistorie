//! The schema of Scrivistorie: which types exist, which fields each type has
//! (and of what kind), and which relations connect them. The schema drives the
//! editor (menus, panels), the search, and the validation of what is written.
//! Three levels share the same file format:
//!
//! - **core**: compiled into the program (`nucleo.json`); the code builds its
//!   helpers on top of it;
//! - **standard**: a package of the admins (`<data>/schema/standard/pacchetto.json`),
//!   which may only add and must respect the core (the *contract*);
//! - **user**: one file per type or relation (`<data>/schema/users/<user>/…`).
//!
//! The effective schema is built in memory merging the three levels
//! ([`Schema::load`]). Wrong files of the user schema are skipped one at a time,
//! with a warning; a standard package that breaks the contract is rejected as a
//! whole. Details in `docs/schema.md`.
//!
//! In the workspace this crate is the single home of the schema vocabulary:
//! `cs-core` consumes it to validate and to offer type-dependent behavior, and
//! the schema files of every level are loaded and merged here ([`load`]). Its
//! main public items are [`Schema`] (the merged, usable schema), [`TypeDef`],
//! [`FieldDef`] and [`RelationDef`] (the definitions), [`Cardinality`] and
//! [`FieldKind`] (the kinds), and the value helpers [`parse_input`],
//! [`normalize_value`], [`display_value`] and friends.

mod def;
mod keys;
mod load;
mod upgrade;
mod value;

pub use def::{
    Cardinality, FieldDef, FieldKind, Level, OptionDef, Package, RelationDef, TypeDef, TypeFile, SCHEMA_FORMAT,
};
pub use keys::{is_valid_user_key, key_from_label};
pub use upgrade::check_upgrade;
pub use value::{date_italian, display_value, normalize_value, parse_date, parse_input, show_value, Shown};
pub use load::{check_standard, load_dir, read_user_files, Schema, Warning, STANDARD_FILE, STANDARD_PREVIOUS_FILE};

/// The core schema, compiled into the program.
///
/// This JSON text is embedded at build time (`include_str!`) and defines the
/// types, fields and relations that every level must respect; the standard and
/// user packages are only ever layered on top of it.
pub const CORE_JSON: &str = include_str!("../nucleo.json");

/// La chiave della relazione «collegamento» del nucleo: simmetrica, fra elementi di qualsiasi
/// tipo. È quella che si usa quando chi collega non sceglie un nome di relazione.
pub const REL_COLLEGAMENTO: &str = "collegamento";

#[cfg(test)]
mod tests;
