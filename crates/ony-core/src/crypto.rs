// SPDX-License-Identifier: GPL-2.0-or-later
// Ony. Ported from mRemoteNXT's Crypto.swift, Copyright (c) 2026 Razvan Cremenescu.

//! mRemoteNG's encryption (EncryptionEngine="AES", BlockCipherMode="GCM"), Ony's
//! ChaCha20-Poly1305 for its own files, and reading the scheme of mRemoteNG 1.75 and older.
//!
//! AES-GCM blob layout after base64: `[salt 16][nonce 16][ciphertext][tag 16]`. The key is
//! PBKDF2-HMAC-SHA1 of the password's UTF-8 bytes over the salt, 32 bytes; the AAD is the salt.
//! The nonce is 16 bytes, not GCM's usual 12, because that is what mRemoteNG (BouncyCastle)
//! writes.
//!
//! ChaCha20-Poly1305 (RFC 8439), Ony's alternative (`encryptionEngine: ChaCha20`,
//! `blockCipherMode: Poly1305` in a `.ony`): `[salt 16][nonce 12][ciphertext][tag 16]`, the
//! key derived and the salt bound in the same way. It needs no AES hardware to be fast and
//! constant-time. mRemoteNG cannot read it, which matters nowhere: Ony writes only `.ony`.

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
use chacha20poly1305::ChaCha20Poly1305;
use md5::{Digest, Md5};
use sha1::Sha1;
use zeroize::Zeroizing;

type Gcm16 = AesGcm<Aes256, U16>;

/// The cipher a file's secrets are sealed with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scheme {
    /// AES-256-GCM, mRemoteNG's: what every file has unless it says otherwise.
    AesGcm,
    /// ChaCha20-Poly1305, Ony's own.
    ChaCha20Poly1305,
}

impl Scheme {
    pub const ALL: [Scheme; 2] = [Scheme::AesGcm, Scheme::ChaCha20Poly1305];

    /// The scheme a file's `EncryptionEngine` and `BlockCipherMode` name. Anything but
    /// ChaCha20-Poly1305 reads as AES-GCM, as it always has (mRemoteNG's Serpent and Twofish
    /// included, which Ony has never read).
    pub fn of(engine: &str, mode: &str) -> Scheme {
        if engine.trim().eq_ignore_ascii_case("ChaCha20") && mode.trim().eq_ignore_ascii_case("Poly1305") {
            Scheme::ChaCha20Poly1305
        } else {
            Scheme::AesGcm
        }
    }

    /// `EncryptionEngine`, as written.
    pub fn engine(self) -> &'static str {
        match self {
            Scheme::AesGcm => "AES",
            Scheme::ChaCha20Poly1305 => "ChaCha20",
        }
    }

    /// `BlockCipherMode`, as written.
    pub fn mode(self) -> &'static str {
        match self {
            Scheme::AesGcm => "GCM",
            Scheme::ChaCha20Poly1305 => "Poly1305",
        }
    }

    pub(crate) fn nonce_len(self) -> usize {
        match self {
            Scheme::AesGcm => NONCE_LEN,
            Scheme::ChaCha20Poly1305 => CHACHA_NONCE_LEN,
        }
    }
}

/// The passphrase mRemoteNG uses when a file has no master password of its own. Ony reads
/// files sealed with it, as it has to, but never writes one: see `crate::master_password`.
pub const DEFAULT_PASSWORD: &str = "mR3m";

/// The plaintext mRemoteNG seals into the root `Protected` attribute when a custom master
/// password is set.
pub const PROTECTED_MARKER: &str = "ThisIsProtected";
/// The plaintext sealed into a `.ony` that carries an `integrity` line: a file whose marker says
/// so and whose line is missing has been tampered with, and only the password can make the
/// marker. See `crate::keys`.
pub const SIGNED_MARKER: &str = "ThisIsProtected;integrity=1";
/// The plaintext sealed when the file uses the default password.
pub const UNPROTECTED_MARKER: &str = "ThisIsNotProtected";

/// The iteration counts keys are derived with. mRemoteNG saves from 1,000 to 50,000; below
/// that a file is only weaker, above it every open slows down, and a count from a damaged
/// file (0, negative, two billion) used to stop or hang the app.
pub const KDF_ITERATIONS_RANGE: RangeInclusive<i64> = 1..=50_000;

pub(crate) const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 16;
const CHACHA_NONCE_LEN: usize = 12;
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
pub fn pbkdf2_sha1(password: &str, salt: &[u8], iterations: i64, key_len: usize) -> Option<Zeroizing<Vec<u8>>> {
    if !KDF_ITERATIONS_RANGE.contains(&iterations) {
        return None;
    }
    let mut key = Zeroizing::new(vec![0u8; key_len]);
    pbkdf2::pbkdf2_hmac::<Sha1>(password.as_bytes(), salt, iterations as u32, &mut key);
    Some(key)
}

/// Decrypts one AES-GCM value, mRemoteNG's; see [`decrypt_in`].
pub fn decrypt(base64: &str, password: &str, iterations: i64) -> Option<String> {
    decrypt_in(Scheme::AesGcm, base64, password, iterations)
}

/// Decrypts one encrypted value. `None` when the password is wrong (the tag does not
/// match), the blob is malformed or of the other scheme, the plaintext is not UTF-8, or
/// `iterations` is out of range.
pub fn decrypt_in(scheme: Scheme, base64: &str, password: &str, iterations: i64) -> Option<String> {
    let blob = STRICT.decode(base64).ok()?;
    let nonce_len = scheme.nonce_len();
    if blob.len() <= SALT_LEN + nonce_len + TAG_LEN {
        return None;
    }
    let key = pbkdf2_sha1(password, &blob[..SALT_LEN], iterations, 32)?;
    open_blob(scheme, &blob, |_| Some(key.clone()))
}

/// Opens a blob of `scheme` with the cipher key `key_for` gives for its salt. The layout and
/// the AAD are the same whatever made the key.
pub(crate) fn open_with_key(
    scheme: Scheme,
    base64: &str,
    key_for: impl Fn(&[u8]) -> Option<Zeroizing<Vec<u8>>>,
) -> Option<String> {
    let blob = STRICT.decode(base64).ok()?;
    if blob.len() <= SALT_LEN + scheme.nonce_len() + TAG_LEN {
        return None;
    }
    open_blob(scheme, &blob, key_for)
}

fn open_blob(scheme: Scheme, blob: &[u8], key_for: impl Fn(&[u8]) -> Option<Zeroizing<Vec<u8>>>) -> Option<String> {
    let nonce_len = scheme.nonce_len();
    let (salt, rest) = blob.split_at(SALT_LEN);
    let (nonce, sealed) = rest.split_at(nonce_len);
    let key = key_for(salt)?;
    let payload = Payload { msg: sealed, aad: salt };
    let plain = match scheme {
        Scheme::AesGcm => Gcm16::new_from_slice(&key).ok()?.decrypt(GenericArray::from_slice(nonce), payload).ok()?,
        Scheme::ChaCha20Poly1305 => {
            ChaCha20Poly1305::new_from_slice(&key).ok()?.decrypt(GenericArray::from_slice(nonce), payload).ok()?
        }
    };
    String::from_utf8(plain).ok()
}

/// Encrypts a value in mRemoteNG's AES-GCM; see [`encrypt_in`].
pub fn encrypt(plaintext: &str, password: &str, iterations: i64) -> Option<String> {
    encrypt_in(Scheme::AesGcm, plaintext, password, iterations)
}

/// Encrypts a value in `scheme`, with a fresh random salt and nonce. `None` when
/// `iterations` is out of range, or the system has no randomness to give: never an empty
/// string, which a caller could store over a real password.
pub fn encrypt_in(scheme: Scheme, plaintext: &str, password: &str, iterations: i64) -> Option<String> {
    seal_with_key(scheme, plaintext, |salt| pbkdf2_sha1(password, salt, iterations, 32))
}

/// Seals `plaintext` in `scheme` with a fresh random salt and nonce, the cipher key being what
/// `key_for` gives for the salt.
pub(crate) fn seal_with_key(
    scheme: Scheme,
    plaintext: &str,
    key_for: impl Fn(&[u8]) -> Option<Zeroizing<Vec<u8>>>,
) -> Option<String> {
    let mut salt = [0u8; SALT_LEN];
    let mut nonce = [0u8; NONCE_LEN];
    getrandom::getrandom(&mut salt).ok()?;
    getrandom::getrandom(&mut nonce).ok()?;
    let key = key_for(&salt)?;
    seal_key(scheme, plaintext, &key, &salt, &nonce[..scheme.nonce_len()])
}

/// [`encrypt`] with the salt and nonce given, for tests that need the same bytes every run.
pub fn encrypt_with(
    plaintext: &str,
    password: &str,
    iterations: i64,
    salt: &[u8; SALT_LEN],
    nonce: &[u8; NONCE_LEN],
) -> Option<String> {
    seal(Scheme::AesGcm, plaintext, password, iterations, salt, nonce)
}

/// [`encrypt_in`] for ChaCha20-Poly1305 with the salt and nonce given, for tests.
pub fn encrypt_chacha_with(
    plaintext: &str,
    password: &str,
    iterations: i64,
    salt: &[u8; SALT_LEN],
    nonce: &[u8; CHACHA_NONCE_LEN],
) -> Option<String> {
    seal(Scheme::ChaCha20Poly1305, plaintext, password, iterations, salt, nonce)
}

fn seal(scheme: Scheme, plaintext: &str, password: &str, iterations: i64, salt: &[u8], nonce: &[u8]) -> Option<String> {
    let key = pbkdf2_sha1(password, salt, iterations, 32)?;
    seal_key(scheme, plaintext, &key, salt, nonce)
}

/// Seals with a given cipher key, salt and nonce: the one place a blob is put together.
pub(crate) fn seal_key(scheme: Scheme, plaintext: &str, key: &[u8], salt: &[u8], nonce: &[u8]) -> Option<String> {
    let payload = Payload { msg: plaintext.as_bytes(), aad: salt };
    let sealed = match scheme {
        Scheme::AesGcm => Gcm16::new_from_slice(key).ok()?.encrypt(GenericArray::from_slice(nonce), payload).ok()?,
        Scheme::ChaCha20Poly1305 => {
            ChaCha20Poly1305::new_from_slice(key).ok()?.encrypt(GenericArray::from_slice(nonce), payload).ok()?
        }
    };
    let mut out = Vec::with_capacity(salt.len() + nonce.len() + sealed.len());
    out.extend_from_slice(salt);
    out.extend_from_slice(nonce);
    out.extend_from_slice(&sealed);
    Some(STRICT.encode(out))
}

/// The root `Protected` blob for a master password, in AES-GCM; see [`make_protected_in`].
pub fn make_protected(password: &str, iterations: i64) -> Option<String> {
    make_protected_in(Scheme::AesGcm, password, iterations)
}

/// The root `Protected` blob for a master password, with the marker mRemoteNG would pick.
pub fn make_protected_in(scheme: Scheme, password: &str, iterations: i64) -> Option<String> {
    let marker = if password == DEFAULT_PASSWORD { UNPROTECTED_MARKER } else { PROTECTED_MARKER };
    encrypt_in(scheme, marker, password, iterations)
}

/// Whether `password` opens the root `Protected` value of an AES-GCM file.
pub fn password_is_correct(protected_base64: &str, password: &str, iterations: i64) -> bool {
    decrypt(protected_base64, password, iterations).is_some()
}

/// Whether `password` opens the root `Protected` value in `scheme`.
pub fn password_is_correct_in(scheme: Scheme, protected_base64: &str, password: &str, iterations: i64) -> bool {
    decrypt_in(scheme, protected_base64, password, iterations).is_some()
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
