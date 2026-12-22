//! The recovery key: 256 random bits, written as 13 groups of 4 characters in Crockford
//! base32 (no I, L, O, U: they do not get confused with 1 and 0). The 52 characters carry
//! 260 bits: the last 4 are a checksum (BLAKE3), so a typo is found at once and does not
//! become a "wrong password".
//!
//! ```text
//! 7K3M-Q9TD-…-R2XW
//! ```

use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::{random, CryptoError, Key, Result};

/// The Crockford base32 characters.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// How many groups a key is written in.
const GROUPS: usize = 13;
/// How many characters a key has, hyphens excluded.
const CHARS: usize = GROUPS * 4;

/// A recovery key: 256 bits, zeroized on drop.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct RecoveryKey([u8; 32]);

/// Constant-time equality (B2).
impl PartialEq for RecoveryKey {
    /// Constant-time byte comparison.
    ///
    /// Compares the 32 key bytes with [`subtle::ConstantTimeEq`] so timing does not leak
    /// information about the key.
    fn eq(&self, other: &RecoveryKey) -> bool {
        use subtle::ConstantTimeEq;
        self.0.ct_eq(&other.0).into()
    }
}

/// Marker: `Eq` on top of the constant-time `PartialEq`.
///
/// `Eq` is sound here because the underlying comparison is an equivalence relation.
impl Eq for RecoveryKey {}

/// Formats the key without revealing its bytes.
impl std::fmt::Debug for RecoveryKey {
    /// Writes the masked placeholder `RecoveryKey(***)`.
    ///
    /// Never prints the key material: only a fixed placeholder is emitted.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RecoveryKey(***)")
    }
}

/// The first `chars` Crockford base32 characters of `bytes`, in groups of 4 separated by `-`.
pub(crate) fn crockford_groups(bytes: &[u8], chars: usize) -> String {
    let mut s = String::with_capacity(chars + chars / 4);
    let mut acc: u32 = 0;
    let mut nbits = 0;
    let mut n = 0;
    for b in bytes {
        acc = (acc << 8) | u32::from(*b);
        nbits += 8;
        while nbits >= 5 && n < chars {
            nbits -= 5;
            if n > 0 && n % 4 == 0 {
                s.push('-');
            }
            s.push(ALPHABET[((acc >> nbits) & 31) as usize] as char);
            n += 1;
        }
    }
    s
}

/// The 4-bit checksum of the 256-bit key: the top nibble of a BLAKE3 hash.
fn checksum(bytes: &[u8; 32]) -> u8 {
    blake3::hash(bytes).as_bytes()[0] >> 4
}

impl RecoveryKey {
    /// A new random recovery key.
    ///
    /// Draws 32 fresh random bytes through [`crate::random`].
    pub fn random() -> RecoveryKey {
        RecoveryKey(random())
    }

    /// The derived key RK, which opens the keyring.
    ///
    /// Derives the key with the `scrivistorie/recupero/1` context, so recovery keys cannot
    /// be used as keys elsewhere.
    pub(crate) fn key(&self) -> Key {
        Key::from_bytes(self.0).derive(b"scrivistorie/recupero/1", "scrivistorie 1 recupero")
    }

    /// How it is shown and printed: `XXXX-XXXX-…` (13 groups).
    ///
    /// The checksum is appended to the payload bits; the result is zeroized when dropped.
    pub fn display(&self) -> Zeroizing<String> {
        // 256 bit di dati + 4 di controllo = 260 = 52 × 5.
        let mut bits = Zeroizing::new(Vec::with_capacity(264));
        for b in self.0.iter().chain(std::iter::once(&(checksum(&self.0) << 4))) {
            for i in (0..8).rev() {
                bits.push((b >> i) & 1);
            }
        }
        let mut s = Zeroizing::new(String::with_capacity(CHARS + GROUPS));
        for (i, chunk) in bits.chunks(5).take(CHARS).enumerate() {
            if i > 0 && i % 4 == 0 {
                s.push('-');
            }
            let v = chunk.iter().fold(0usize, |a, b| (a << 1) | *b as usize);
            s.push(ALPHABET[v] as char);
        }
        s
    }

    /// Reads a hand-written key: uppercase or lowercase, with hyphens or spaces or none;
    /// I and L count as 1, O as 0. Verifies the checksum.
    ///
    /// Returns `CryptoError::Recovery` when the text is too long (over 1024 bytes), contains
    /// a character outside the alphabet, does not have exactly [`CHARS`] characters, or has a
    /// checksum mismatch. The parsed key and intermediate buffers are zeroized.
    pub fn parse(text: &str) -> Result<RecoveryKey> {
        // Un testo enorme (incollato per sbaglio) non si legge nemmeno: la chiave, con spazi e
        // trattini, sta in meno di 200 caratteri.
        if text.len() > 1024 {
            return Err(CryptoError::Recovery(cs_i18n::tr!("crypto-servono-caratteri-ce-ne-sono", CHARS = CHARS, v1 = text.len())));
        }
        let mut values = Zeroizing::new(Vec::with_capacity(CHARS));
        for c in text.chars() {
            if c == '-' || c.is_whitespace() {
                continue;
            }
            let c = match c.to_ascii_uppercase() {
                'I' | 'L' => '1',
                'O' => '0',
                c => c,
            };
            let v = ALPHABET
                .iter()
                .position(|a| *a as char == c)
                .ok_or_else(|| CryptoError::Recovery(cs_i18n::tr!("crypto-carattere-non-c-nelle-chiavi", c = c)))?;
            values.push(v as u8);
        }
        if values.len() != CHARS {
            return Err(CryptoError::Recovery(cs_i18n::tr!("crypto-servono-caratteri-ce-ne-sono", CHARS = CHARS, v1 = values.len())));
        }
        let mut bits = Zeroizing::new(Vec::with_capacity(260));
        for v in values.iter() {
            for i in (0..5).rev() {
                bits.push((v >> i) & 1);
            }
        }
        let mut bytes = [0u8; 32];
        for (i, byte) in bytes.iter_mut().enumerate() {
            *byte = bits[i * 8..i * 8 + 8].iter().fold(0u8, |a, b| (a << 1) | b);
        }
        let check = bits[256..260].iter().fold(0u8, |a, b| (a << 1) | b);
        let key = RecoveryKey(bytes);
        bytes.zeroize();
        if check != checksum(&key.0) {
            return Err(CryptoError::Recovery(cs_i18n::tr!("crypto-c-errore-battitura-controllo-non")));
        }
        Ok(key)
    }
}
