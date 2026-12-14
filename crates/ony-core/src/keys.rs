// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The keys a file's secrets are sealed with, and the signature that shows the file was not
//! changed by someone without its password. `docs/ONY_FORMAT.md` and `docs/ONY_SEC_PLAN.md`
//! (S1, S2) describe the format.
//!
//! - **PBKDF2-SHA1**, mRemoteNG's: each stored value's cipher key is PBKDF2-HMAC-SHA1 of the
//!   password over that value's own salt. What every file without a `kdf` line uses.
//! - **Argon2id**, Ony's: one file key, Argon2id of the password over the file's `keySalt`,
//!   made once when the file opens; each value's cipher key is HMAC-SHA256(file key,
//!   `"ony secret v1"` ‖ the value's salt). The blob layout is the same in both.
//!
//! The **signature** is HMAC-SHA256 over every byte of the file before its `integrity` line,
//! keyed with HMAC-SHA256(file key, `"ony integrity v1"`). For a PBKDF2 file the file key is
//! PBKDF2-SHA1(password, `keySalt`, `kdfIterations`); a file without `keySalt` cannot be signed.

use std::fmt;

use argon2::{Algorithm, Argon2, Params, Version};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::crypto::{self, Scheme, SALT_LEN};

type HmacSha256 = Hmac<Sha256>;

const SECRET_LABEL: &[u8] = b"ony secret v1";
const INTEGRITY_LABEL: &[u8] = b"ony integrity v1";

/// Argon2id's costs: memory in KiB, passes, lanes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Argon2Params {
    pub m_kib: u32,
    pub t: u32,
    pub p: u32,
}

impl Argon2Params {
    /// What a new file gets: 64 MiB, three passes, one lane (OWASP's second recommendation,
    /// about a tenth of a second on an Apple silicon Mac).
    pub const DEFAULT: Argon2Params = Argon2Params { m_kib: 64 * 1024, t: 3, p: 1 };

    /// Whether a file may ask for these costs: 8 MiB to 1 GiB, 1 to 10 passes, 1 to 8 lanes.
    /// Below that a file is only weaker; above it a damaged or hostile file could make opening
    /// take minutes or exhaust memory.
    pub fn allowed(&self) -> bool {
        (8 * 1024..=1024 * 1024).contains(&self.m_kib) && (1..=10).contains(&self.t) && (1..=8).contains(&self.p)
    }

    /// Reads `m=65536,t=3,p=1`: each of the three once, in any order, and nothing else.
    pub fn parse(text: &str) -> Option<Argon2Params> {
        let (mut m, mut t, mut p) = (None, None, None);
        for part in text.split(',') {
            let (key, value) = part.trim().split_once('=')?;
            let value: u32 = value.trim().parse().ok()?;
            let slot = match key.trim() {
                "m" => &mut m,
                "t" => &mut t,
                "p" => &mut p,
                _ => return None,
            };
            if slot.replace(value).is_some() {
                return None;
            }
        }
        Some(Argon2Params { m_kib: m?, t: t?, p: p? })
    }
}

impl fmt::Display for Argon2Params {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "m={},t={},p={}", self.m_kib, self.t, self.p)
    }
}

/// How a file's keys are made from its master password.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kdf {
    /// mRemoteNG's, per stored value, with the file's `kdfIterations`.
    Pbkdf2Sha1,
    Argon2id(Argon2Params),
}

impl Kdf {
    /// What a new file gets.
    pub const DEFAULT: Kdf = Kdf::Argon2id(Argon2Params::DEFAULT);
}

/// Everything about a file that decides its keys, as its header says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeySpec {
    pub scheme: Scheme,
    pub kdf: Kdf,
    /// PBKDF2's rounds; unused by Argon2id.
    pub iterations: i64,
    /// The file key's salt; `None` in a file written before Ony signed its files, and in
    /// every `confCons.xml`.
    pub key_salt: Option<[u8; SALT_LEN]>,
}

impl KeySpec {
    /// A fresh random salt for the file key.
    pub fn new_salt() -> Option<[u8; SALT_LEN]> {
        let mut salt = [0u8; SALT_LEN];
        getrandom::getrandom(&mut salt).ok()?;
        Some(salt)
    }

    /// Reads `keySalt`: base64 of exactly 16 bytes.
    pub fn parse_salt(text: &str) -> Option<[u8; SALT_LEN]> {
        STANDARD.decode(text.trim()).ok()?.try_into().ok()
    }

    pub fn salt_text(salt: &[u8; SALT_LEN]) -> String {
        STANDARD.encode(salt)
    }
}

enum Root {
    /// PBKDF2 per value: the password itself has to be kept.
    Pbkdf2 { password: Zeroizing<String>, iterations: i64 },
    /// Argon2id: the file key; the password is not needed again.
    FileKey(Zeroizing<[u8; 32]>),
}

/// A file's keys, made from its master password and [`KeySpec`]. Everything secret in here is
/// zeroed when it is dropped.
pub struct Keys {
    scheme: Scheme,
    root: Root,
    /// `None` when the file has no `keySalt`, so it cannot be signed.
    integrity: Option<Zeroizing<[u8; 32]>>,
}

impl fmt::Debug for Keys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.root {
            Root::Pbkdf2 { .. } => "pbkdf2",
            Root::FileKey(_) => "argon2id",
        };
        write!(f, "Keys({:?}, {kind}, signs: {})", self.scheme, self.integrity.is_some())
    }
}

fn hmac(key: &[u8], parts: &[&[u8]]) -> Zeroizing<[u8; 32]> {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC takes any key length");
    for p in parts {
        mac.update(p);
    }
    Zeroizing::new(mac.finalize().into_bytes().into())
}

/// Argon2id of `password` over `salt`, 32 bytes. `None` for costs outside
/// [`Argon2Params::allowed`].
pub fn argon2id(password: &str, salt: &[u8], params: Argon2Params) -> Option<Zeroizing<[u8; 32]>> {
    if !params.allowed() {
        return None;
    }
    let p = Params::new(params.m_kib, params.t, params.p, Some(32)).ok()?;
    let mut out = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, p)
        .hash_password_into(password.as_bytes(), salt, &mut *out)
        .ok()?;
    Some(out)
}

impl Keys {
    /// The keys for `password`. `None` when the spec cannot be used: costs out of range, or an
    /// Argon2id file without a `keySalt`. This is the slow step for an Argon2id file.
    pub fn derive(spec: &KeySpec, password: &str) -> Option<Keys> {
        match spec.kdf {
            Kdf::Pbkdf2Sha1 => {
                if !crypto::KDF_ITERATIONS_RANGE.contains(&spec.iterations) {
                    return None;
                }
                let integrity = match &spec.key_salt {
                    Some(salt) => {
                        let file_key = crypto::pbkdf2_sha1(password, salt, spec.iterations, 32)?;
                        Some(hmac(&file_key, &[INTEGRITY_LABEL]))
                    }
                    None => None,
                };
                Some(Keys {
                    scheme: spec.scheme,
                    root: Root::Pbkdf2 { password: Zeroizing::new(password.to_owned()), iterations: spec.iterations },
                    integrity,
                })
            }
            Kdf::Argon2id(params) => {
                let salt = spec.key_salt.as_ref()?;
                let file_key = argon2id(password, salt, params)?;
                let integrity = Some(hmac(&*file_key, &[INTEGRITY_LABEL]));
                Some(Keys { scheme: spec.scheme, root: Root::FileKey(file_key), integrity })
            }
        }
    }

    pub fn scheme(&self) -> Scheme {
        self.scheme
    }

    /// The cipher key for a value with `salt`.
    fn value_key(&self, salt: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
        match &self.root {
            Root::Pbkdf2 { password, iterations } => crypto::pbkdf2_sha1(password, salt, *iterations, 32),
            Root::FileKey(k) => Some(Zeroizing::new(hmac(&**k, &[SECRET_LABEL, salt]).to_vec())),
        }
    }

    /// Seals a value with a fresh salt and nonce.
    pub fn seal(&self, plain: &str) -> Option<String> {
        crypto::seal_with_key(self.scheme, plain, |salt| self.value_key(salt))
    }

    /// [`seal`](Self::seal) with the salt and nonce given, for tests that need the same bytes
    /// every run. `nonce` is as long as the scheme's (16 for AES-GCM, 12 for ChaCha20).
    pub fn seal_with(&self, plain: &str, salt: &[u8; SALT_LEN], nonce: &[u8]) -> Option<String> {
        if nonce.len() != self.scheme.nonce_len() {
            return None;
        }
        let key = self.value_key(salt)?;
        crypto::seal_key(self.scheme, plain, &key, salt, nonce)
    }

    /// Opens a value. `None` for a wrong password, a damaged blob or one of the other scheme.
    pub fn open(&self, sealed: &str) -> Option<String> {
        crypto::open_with_key(self.scheme, sealed, |salt| self.value_key(salt))
    }

    /// Whether these keys can sign a file.
    pub fn can_sign(&self) -> bool {
        self.integrity.is_some()
    }

    /// The `integrity` value for `bytes`: base64 of the HMAC. `None` when they cannot sign.
    pub fn sign(&self, bytes: &[u8]) -> Option<String> {
        let key = self.integrity.as_ref()?;
        Some(STANDARD.encode(*hmac(&**key, &[bytes])))
    }

    /// Whether `signature` is the `integrity` value of `bytes`, compared in constant time.
    pub fn verify(&self, bytes: &[u8], signature: &str) -> bool {
        let (Some(key), Ok(given)) = (self.integrity.as_ref(), STANDARD.decode(signature.trim())) else {
            return false;
        };
        let mut mac = HmacSha256::new_from_slice(&**key).expect("HMAC takes any key length");
        mac.update(bytes);
        mac.verify_slice(&given).is_ok()
    }
}

/// The name of the line that ends a signed `.ony`.
pub const INTEGRITY_KEY: &str = "integrity";

/// Splits a file into what its signature covers and the signature: the last line, when it is
/// `integrity: <value>`. Everything before that line, its line break included, is covered.
pub fn split_signature(data: &[u8]) -> (&[u8], Option<&str>) {
    let trimmed_end = data.len() - data.iter().rev().take_while(|b| matches!(b, b'\n' | b'\r')).count();
    let body = &data[..trimmed_end];
    let start = body.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    let last = &body[start..];
    let prefix = b"integrity: ";
    if last.starts_with(prefix) {
        if let Ok(value) = std::str::from_utf8(&last[prefix.len()..]) {
            return (&data[..start], Some(value.trim()));
        }
    }
    (data, None)
}
