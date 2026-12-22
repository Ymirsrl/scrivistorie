//! The hash of a block, used as its version.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Version of a block: the first 16 bytes of the BLAKE3 hash of its canonical JSON.
///
/// Thanks to the canonical normalization a counter is not needed: the same block (id included,
/// since it is part of the JSON) with the same content always has the same hash. It serializes as a 32-character
/// hexadecimal string.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockHash(pub [u8; 16]);

impl BlockHash {
    /// The BLAKE3 hash of `bytes`, truncated to the first 16 bytes.
    ///
    /// The full 32-byte BLAKE3 digest is computed and its first half kept.
    pub(crate) fn of(bytes: &[u8]) -> Self {
        let full = blake3::hash(bytes);
        let mut out = [0u8; 16];
        out.copy_from_slice(&full.as_bytes()[..16]);
        BlockHash(out)
    }

    /// The lowercase hexadecimal representation.
    ///
    /// Always exactly 32 characters (two per byte).
    pub fn to_hex(&self) -> String {
        let mut s = String::with_capacity(32);
        for b in self.0 {
            s.push_str(&format!("{b:02x}"));
        }
        s
    }

    /// Parses a 32-character hexadecimal string; `None` if it is not valid.
    ///
    /// Requires exactly 32 ASCII hex digits; anything else (wrong length, bad characters)
    /// yields `None`.
    pub fn from_hex(s: &str) -> Option<Self> {
        // Solo cifre: `from_str_radix` accetterebbe anche un segno (`+f`).
        if s.len() != 32 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let mut out = [0u8; 16];
        for (i, chunk) in s.as_bytes().chunks(2).enumerate() {
            let pair = std::str::from_utf8(chunk).ok()?;
            out[i] = u8::from_str_radix(pair, 16).ok()?;
        }
        Some(BlockHash(out))
    }
}

impl fmt::Display for BlockHash {
    /// Formats the value as lowercase hexadecimal.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl fmt::Debug for BlockHash {
    /// Formats the value for debugging as `BlockHash(<hex>)`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BlockHash({})", self.to_hex())
    }
}

impl Serialize for BlockHash {
    /// Serializes the hash as a hexadecimal string.
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for BlockHash {
    /// Deserializes the hash from a hexadecimal string.
    ///
    /// Fails with `model-block-hash-invalid` when the string is not a valid 32-character
    /// hexadecimal hash.
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        BlockHash::from_hex(&s).ok_or_else(|| serde::de::Error::custom(cs_i18n::tr!("model-block-hash-invalid")))
    }
}

#[cfg(test)]
mod tests {
    use super::BlockHash;

    /// Only hexadecimal digits: a sign in a pair is not a digit.
    #[test]
    fn solo_cifre_esadecimali() {
        assert!(BlockHash::from_hex(&"0f".repeat(16)).is_some());
        assert!(BlockHash::from_hex(&"+f".repeat(16)).is_none());
        assert!(BlockHash::from_hex("0f").is_none());
    }
}
