// SPDX-License-Identifier: GPL-2.0-or-later
// Ony. Ported from mRemoteNXT's Crypto.swift, Copyright (c) 2026 Razvan Cremenescu.

//! mRemoteNG's encryption (EncryptionEngine="AES", BlockCipherMode="GCM"), and reading the
//! scheme of mRemoteNG 1.75 and older.
//!
//! Blob layout after base64: `[salt 16][nonce 16][ciphertext][tag 16]`. The key is
//! PBKDF2-HMAC-SHA1 of the password's UTF-8 bytes over the salt, 32 bytes; the AAD is the salt.
//! The nonce is 16 bytes, not GCM's usual 12, because that is what mRemoteNG (BouncyCastle)
//! writes.

use std::ops::RangeInclusive;

use aes_gcm::aead::consts::U16;
use aes_gcm::aead::generic_array::GenericArray;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::aes::Aes256;
use aes_gcm::AesGcm;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use base64::engine::DecodePaddingMode;
use base64::{alphabet, Engine};
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockDecryptMut, KeyIvInit};
use md5::{Digest, Md5};
use sha1::Sha1;

type Gcm16 = AesGcm<Aes256, U16>;

/// The passphrase mRemoteNG uses when a file has no master password of its own. Ony reads
/// files sealed with it, as it has to, but never writes one: see `crate::master_password`.
pub const DEFAULT_PASSWORD: &str = "mR3m";

/// The plaintext mRemoteNG seals into the root `Protected` attribute when a custom master
/// password is set.
pub const PROTECTED_MARKER: &str = "ThisIsProtected";
/// The plaintext sealed when the file uses the default password.
pub const UNPROTECTED_MARKER: &str = "ThisIsNotProtected";

/// The iteration counts keys are derived with. mRemoteNG saves from 1,000 to 50,000; below
/// that a file is only weaker, above it every open slows down, and a count from a damaged
/// file (0, negative, two billion) used to stop or hang the app.
pub const KDF_ITERATIONS_RANGE: RangeInclusive<i64> = 1..=50_000;

const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 16;
const TAG_LEN: usize = 16;

/// Strict base64 as Foundation's `Data(base64Encoded:)` reads it: padding required, no
/// white space, but trailing bits are not checked.
const STRICT: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::RequireCanonical)
        .with_decode_allow_trailing_bits(true),
);

/// PBKDF2-HMAC-SHA1. `None` when `iterations` is outside [`KDF_ITERATIONS_RANGE`]: a count
/// read from a file can make a derivation fail, never stop the app.
pub fn pbkdf2_sha1(password: &str, salt: &[u8], iterations: i64, key_len: usize) -> Option<Vec<u8>> {
    if !KDF_ITERATIONS_RANGE.contains(&iterations) {
        return None;
    }
    let mut key = vec![0u8; key_len];
    pbkdf2::pbkdf2_hmac::<Sha1>(password.as_bytes(), salt, iterations as u32, &mut key);
    Some(key)
}

/// Decrypts one encrypted value. `None` when the password is wrong (the GCM tag does not
/// match), the blob is malformed, the plaintext is not UTF-8, or `iterations` is out of range.
pub fn decrypt(base64: &str, password: &str, iterations: i64) -> Option<String> {
    let blob = STRICT.decode(base64).ok()?;
    if blob.len() <= SALT_LEN + NONCE_LEN + TAG_LEN {
        return None;
    }
    let (salt, rest) = blob.split_at(SALT_LEN);
    let (nonce, sealed) = rest.split_at(NONCE_LEN);
    let key = pbkdf2_sha1(password, salt, iterations, 32)?;
    let cipher = Gcm16::new_from_slice(&key).ok()?;
    let plain = cipher.decrypt(GenericArray::from_slice(nonce), Payload { msg: sealed, aad: salt }).ok()?;
    String::from_utf8(plain).ok()
}

/// Encrypts a value in mRemoteNG's format, with a fresh random salt and nonce. `None` when
/// `iterations` is out of range, or the system has no randomness to give: never an empty
/// string, which a caller could store over a real password.
pub fn encrypt(plaintext: &str, password: &str, iterations: i64) -> Option<String> {
    let mut salt = [0u8; SALT_LEN];
    let mut nonce = [0u8; NONCE_LEN];
    getrandom::getrandom(&mut salt).ok()?;
    getrandom::getrandom(&mut nonce).ok()?;
    encrypt_with(plaintext, password, iterations, &salt, &nonce)
}

/// [`encrypt`] with the salt and nonce given, for tests that need the same bytes every run.
pub fn encrypt_with(
    plaintext: &str,
    password: &str,
    iterations: i64,
    salt: &[u8; SALT_LEN],
    nonce: &[u8; NONCE_LEN],
) -> Option<String> {
    let key = pbkdf2_sha1(password, salt, iterations, 32)?;
    let cipher = Gcm16::new_from_slice(&key).ok()?;
    let sealed =
        cipher.encrypt(GenericArray::from_slice(nonce), Payload { msg: plaintext.as_bytes(), aad: salt }).ok()?;
    let mut out = Vec::with_capacity(SALT_LEN + NONCE_LEN + sealed.len());
    out.extend_from_slice(salt);
    out.extend_from_slice(nonce);
    out.extend_from_slice(&sealed);
    Some(STRICT.encode(out))
}

/// The root `Protected` blob for a master password, with the marker mRemoteNG would pick.
pub fn make_protected(password: &str, iterations: i64) -> Option<String> {
    let marker = if password == DEFAULT_PASSWORD { UNPROTECTED_MARKER } else { PROTECTED_MARKER };
    encrypt(marker, password, iterations)
}

/// Whether `password` opens the root `Protected` value.
pub fn password_is_correct(protected_base64: &str, password: &str, iterations: i64) -> bool {
    decrypt(protected_base64, password, iterations).is_some()
}

/// Decrypts a value written by mRemoteNG 1.75 or older: AES-128-CBC with PKCS7 padding, the
/// key the MD5 of the password's UTF-8 bytes, the blob `[IV 16][ciphertext]` in base64, read
/// as .NET reads it (characters outside base64 are skipped). Only ever read, never written.
///
/// A wrong password nearly always fails on the padding, but now and then the padding comes
/// out valid and the result is garbage; [`legacy_password_is_correct`] is what decides.
pub fn legacy_decrypt(base64: &str, password: &str) -> Option<String> {
    let cleaned: String =
        base64.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=')).collect();
    let blob = STRICT.decode(cleaned).ok()?;
    if blob.len() < 32 || blob.len() % 16 != 0 {
        return None;
    }
    let key = Md5::digest(password.as_bytes());
    let (iv, body) = blob.split_at(16);
    let plain =
        cbc::Decryptor::<aes::Aes128>::new_from_slices(&key, iv).ok()?.decrypt_padded_vec_mut::<Pkcs7>(body).ok()?;
    let text = String::from_utf8(plain).ok()?;
    // mRemoteNG reads the plaintext through a StreamReader, which drops a byte order mark.
    Some(text.strip_prefix('\u{FEFF}').map(str::to_owned).unwrap_or(text))
}

/// Whether `password` is the master password of a file saved by mRemoteNG 1.75 or older:
/// one of the two markers has to come back whole.
pub fn legacy_password_is_correct(protected_base64: &str, password: &str) -> bool {
    matches!(legacy_decrypt(protected_base64, password).as_deref(), Some(PROTECTED_MARKER) | Some(UNPROTECTED_MARKER))
}
