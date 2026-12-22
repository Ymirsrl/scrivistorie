//! The errors of the data model.

use uuid::Uuid;

/// Errors from reading, migrating and validating the format.
///
/// Reading a file into an [`Object`](crate::Object) gives the first three: invalid JSON, a
/// missing or invalid `format` field, a format newer than the app supports. The others
/// (duplicate block ids, invalid heading levels, empty relation ends) come from the validation
/// before a write ([`Object::prepare`](crate::Object::prepare)).
#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    /// The file is not valid JSON (or does not have the expected structure).
    #[error("{}", cs_i18n::tr!("model-json-non-valido", v0 = .0))]
    Json(#[from] serde_json::Error),

    /// The `format` field of the file is missing or is not an integer.
    #[error("{}", cs_i18n::tr!("model-campo-format-manca-non-intero"))]
    MissingFormat,

    /// The file was written with a newer format than this app supports; it
    /// cannot be opened until the app is upgraded.
    #[error("{}", cs_i18n::tr!("model-formato-piu-recente-quello-supportato", found = .found, supported = .supported))]
    FormatTooNew { found: u64, supported: u64 },

    /// The object contains the same block id twice, so its blocks cannot be
    /// addressed unambiguously.
    #[error("{}", cs_i18n::tr!("model-id-blocco-duplicato-nello-stesso", v0 = .0))]
    DuplicateBlockId(Uuid),

    /// A heading block has a level that the format does not accept (for
    /// example, 0 or greater than the supported maximum).
    #[error("{}", cs_i18n::tr!("model-livello-titolo-non-valido-blocco", level = .level, block = .block))]
    InvalidHeadingLevel { block: Uuid, level: u8 },

    /// A relation has an empty `da` or `a` end (bookmark id).
    #[error("{}", cs_i18n::tr!("model-capo-legame-vuoto", target = .target))]
    EmptyAnchor { target: Uuid },
}
