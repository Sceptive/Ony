// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

#![allow(dead_code)]

use std::path::PathBuf;

use base64::Engine;
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockEncryptMut, KeyIvInit};
use md5::{Digest, Md5};

pub fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures").join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

pub fn fixture_names() -> Vec<String> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".xml"))
        .collect();
    names.sort();
    names
}

/// mRemoteNG 1.75's LegacyRijndaelCryptographyProvider.Encrypt, only to build fixtures; the
/// decrypting side is held to mRemoteNG's and openssl's vectors instead.
pub fn legacy_encrypt(plain: &str, password: &str) -> String {
    let key = Md5::digest(password.as_bytes());
    let mut iv = [0u8; 16];
    getrandom::getrandom(&mut iv).unwrap();
    let body = cbc::Encryptor::<aes::Aes128>::new_from_slices(&key, &iv)
        .unwrap()
        .encrypt_padded_vec_mut::<Pkcs7>(plain.as_bytes());
    base64::engine::general_purpose::STANDARD.encode([iv.as_slice(), &body].concat())
}
