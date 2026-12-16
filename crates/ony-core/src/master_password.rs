// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Ony's master-password rules. mRemoteNG falls back to the built-in password "mR3m" when a
//! file has none of its own, which leaves every stored password readable by anyone with the
//! file. Ony reads such files but never writes one: a new file gets a random password, and a
//! password a person types has to be a real one.

use crate::crypto::DEFAULT_PASSWORD;

/// Letters and digits without the ones that are easy to misread or mistype: 0/O/o, 1/l/I.
pub const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789";

/// Length of a generated password: 24 characters of a 56-letter alphabet, about 139 bits.
pub const GENERATED_LENGTH: usize = 24;

/// The least entropy, in bits, a password a person chooses must have, by [`entropy_bits`].
pub const MIN_ENTROPY_BITS: u32 = 64;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PolicyError {
    #[error("this is mRemoteNG's built-in password, which protects nothing")]
    BuiltInPassword,
    #[error("a master password needs at least {MIN_ENTROPY_BITS} bits of entropy; this one has {0}")]
    TooWeak(u32),
    #[error("the system gave no randomness to make a password from")]
    NoRandomness,
}

/// A new random master password from the operating system's generator.
pub fn generate() -> Result<String, PolicyError> {
    // Rejection sampling, so every letter of the alphabet is equally likely.
    let limit = 256 - (256 % ALPHABET.len());
    let mut out = String::with_capacity(GENERATED_LENGTH);
    let mut buf = [0u8; 64];
    while out.len() < GENERATED_LENGTH {
        getrandom::getrandom(&mut buf).map_err(|_| PolicyError::NoRandomness)?;
        for b in buf {
            if (b as usize) < limit && out.len() < GENERATED_LENGTH {
                out.push(ALPHABET[b as usize % ALPHABET.len()] as char);
            }
        }
    }
    Ok(out)
}

/// A password shown in groups of four, easier to read out and type: "abcd-efgh-…". The
/// dashes are for display only; [`ungroup`] takes them out again.
pub fn grouped(password: &str) -> String {
    password.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join("-")
}

/// A password typed back in groups, with the dashes and spaces taken out. Only for passwords
/// Ony generated, whose alphabet has neither.
pub fn ungroup(typed: &str) -> String {
    typed.chars().filter(|c| *c != '-' && !c.is_whitespace()).collect()
}

/// Checks a password a person chose for a file: its entropy only, with no rule on length or
/// on the kinds of character. Generated passwords pass by construction (about 139 bits).
/// mRemoteNG's built-in password is named as such; it would fail on entropy anyway (23 bits).
pub fn validate_chosen(password: &str) -> Result<(), PolicyError> {
    if password == DEFAULT_PASSWORD || password.trim() == DEFAULT_PASSWORD {
        return Err(PolicyError::BuiltInPassword);
    }
    let bits = entropy_bits(password);
    if bits < MIN_ENTROPY_BITS {
        return Err(PolicyError::TooWeak(bits));
    }
    Ok(())
}

/// A password's entropy in bits, as Forgiva Integrator computes it (`Entropy.java` in
/// Sceptive/forgiva-integrator): `floor(log2(pool ^ length))`, where the pool adds the size of
/// each kind of character the password uses: digits 10, lowercase 26, uppercase 26, symbols
/// 32, space 1, tab 1, anything else 1. The length counts characters, as Java counts `char`s
/// for text in the Basic Multilingual Plane.
pub fn entropy_bits(password: &str) -> u32 {
    const NUMBERS: u32 = 10;
    const LOWERCASE: u32 = 26;
    const UPPERCASE: u32 = 26;
    const SYMBOLS: u32 = 32;
    const SPACE: u32 = 1;
    const TAB: u32 = 1;
    const OTHER: u32 = 1;
    // Java's isSpaceChar: the Unicode space separators, not tab or line breaks.
    let space_char = |c: char| c.is_whitespace() && !c.is_control();
    let mut kinds = [false; 7];
    let mut length = 0u32;
    for c in password.chars() {
        length += 1;
        let kind = if c.is_numeric() {
            0
        } else if c.is_lowercase() {
            1
        } else if c.is_uppercase() {
            2
        } else if !c.is_alphanumeric() && !space_char(c) && c != '\t' {
            3
        } else if space_char(c) {
            4
        } else if c == '\t' {
            5
        } else {
            6
        };
        kinds[kind] = true;
    }
    let sizes = [NUMBERS, LOWERCASE, UPPERCASE, SYMBOLS, SPACE, TAB, OTHER];
    let pool: u32 = kinds.iter().zip(sizes).filter(|(used, _)| **used).map(|(_, n)| n).sum();
    // As Entropy.java: pow, then log2, then floor. A pool of 1 gives 0 bits at any length;
    // an empty password gives pow(0, 0) = 1, so 0 bits.
    let combinations = (pool as f64).powf(length as f64);
    let bits = combinations.log2().floor();
    if bits.is_finite() {
        bits.max(0.0) as u32
    } else if bits > 0.0 {
        // pow overflowed to infinity (Java gives Infinity too): far beyond any minimum.
        u32::MAX
    } else {
        0
    }
}
