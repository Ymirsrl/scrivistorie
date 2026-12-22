//! Migrazioni del formato su disco.
//!
//! Ogni file porta il campo `format`. In lettura il JSON grezzo passa per una
//! catena di funzioni `vN → vN+1` finché arriva a [`CURRENT_FORMAT`]. Un file
//! con un formato più recente viene rifiutato: aprirlo significherebbe perdere
//! dati alla prima scrittura.

use serde_json::Value;

use crate::error::ModelError;

/// Version of the format written by this version of the code.
pub const CURRENT_FORMAT: u64 = 2;

/// Formato 3: come il 2, ma con legami che possono avere i capi `da`/`a` (segnalibri). Lo
/// scrive solo un file che ha almeno un legame con capi; il resto resta al formato 2.
pub const FORMAT_ANCORE: u64 = 3;

/// The newest format this code can read. Formats above [`CURRENT_FORMAT`] need no migration.
pub const MAX_FORMAT: u64 = 3;

/// `MIGRATIONS[i]` brings an object from format `i + 1` to format `i + 2`.
///
/// Index `0` migrates format 1 → 2, index `1` format 2 → 3, and so on. To introduce a new
/// format that needs a migration: add the function here and advance `CURRENT_FORMAT` by one
/// (and `MAX_FORMAT` with it, unless it is already higher: formats that only add optional fields,
/// like [`FORMAT_ANCORE`], raise only `MAX_FORMAT`); the compile-time assert
/// below enforces that exactly one migration exists for every older format.
const MIGRATIONS: &[fn(Value) -> Value] = &[v1_to_v2];

/// Format 2: there is the `stats` field (body characters and words). Nothing to change: it is
/// recomputed at the next write, and readers recompute it from the body.
///
/// The function is the identity on purpose: format 1 files are valid format 2 files, because
/// the missing `stats` is filled in by `Object::normalize` on write and by the readers from
/// the body. It stays a real migration step so that the pipeline has a uniform shape.
fn v1_to_v2(value: Value) -> Value {
    value
}

const _: () =
    assert!(MIGRATIONS.len() as u64 == CURRENT_FORMAT - 1, "una migrazione per ogni formato precedente");
// Il 3 è il 2 più i capi dei legami: non ha migrazioni e il ciclo non lo tocca.
const _: () = assert!(MAX_FORMAT >= CURRENT_FORMAT && FORMAT_ANCORE == MAX_FORMAT);

/// Migrates a raw JSON object to the current format.
///
/// Returns the migrated JSON and the format it started from.
///
/// The `format` field must be present and at least 1, otherwise [`ModelError::MissingFormat`]
/// is returned; a format newer than [`MAX_FORMAT`] yields [`ModelError::FormatTooNew`]
/// with the found and supported versions. Otherwise each migration from `found` up to the
/// current format is applied in order, the `format` field is bumped after every step, and the
/// pair `(value, found)` is returned. The migration functions are total, so this never panics
/// on well-formed input and cannot fail beyond the two errors above.
pub fn migrate(mut value: Value) -> Result<(Value, u64), ModelError> {
    let found =
        value.get("format").and_then(Value::as_u64).filter(|&f| f >= 1).ok_or(ModelError::MissingFormat)?;
    if found > MAX_FORMAT {
        return Err(ModelError::FormatTooNew { found, supported: MAX_FORMAT });
    }
    for version in found..CURRENT_FORMAT {
        value = MIGRATIONS[(version - 1) as usize](value);
        value["format"] = Value::from(version + 1);
    }
    Ok((value, found))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The current format passes through unchanged, and format 1 migrates to it.
    #[test]
    fn formato_corrente_passa_invariato() {
        let v = json!({"format": 2, "id": "x"});
        let (out, from) = migrate(v.clone()).unwrap();
        assert_eq!(out, v);
        assert_eq!(from, 2);
        // Dal formato 1 si arriva al 2 senza altre modifiche.
        let (out, from) = migrate(json!({"format": 1, "id": "x"})).unwrap();
        assert_eq!((out, from), (v, 1));
    }

    /// Il formato 3 (legami con capi) si legge senza cambiarlo.
    #[test]
    fn formato_tre_si_legge_invariato() {
        let v = json!({"format": 3, "id": "x"});
        let (out, from) = migrate(v.clone()).unwrap();
        assert_eq!(out, v);
        assert_eq!(from, 3);
        assert!(matches!(
            migrate(json!({"format": 4})).unwrap_err(),
            ModelError::FormatTooNew { found: 4, supported: 3 }
        ));
    }

    /// A newer format is rejected.
    #[test]
    fn formato_piu_recente_rifiutato() {
        let err = migrate(json!({"format": 99})).unwrap_err();
        assert!(matches!(err, ModelError::FormatTooNew { found: 99, .. }));
    }

    /// A missing or zero format is rejected.
    #[test]
    fn formato_mancante_o_zero_rifiutato() {
        assert!(matches!(migrate(json!({"id": "x"})).unwrap_err(), ModelError::MissingFormat));
        assert!(matches!(migrate(json!({"format": 0})).unwrap_err(), ModelError::MissingFormat));
    }
}
