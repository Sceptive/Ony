// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

#![allow(dead_code)]

use std::path::PathBuf;

use ony_core::model::NodeId;
use ony_core::ConfCons;

use base64::Engine;
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockEncryptMut, KeyIvInit};
use md5::{Digest, Md5};

pub fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures").join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

pub fn fixture_names() -> Vec<String> {
    named(".xml")
}

/// The `.ony` fixtures. Kept apart from [`fixture_names`] on purpose: the suites that walk that
/// one read the XML format and would choke on a `.ony` file.
pub fn ony_fixture_names() -> Vec<String> {
    named(".ony")
}

fn named(extension: &str) -> Vec<String> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(extension))
        .collect();
    names.sort();
    names
}

/// Whether two documents are the same tree, compared in the model rather than in either format's
/// text. Comparing the text would hide a node both writers drop the same way.
#[track_caller]
pub fn assert_same_document(a: &ConfCons, b: &ConfCons, what: &str) {
    assert_eq!(a.encryption_engine, b.encryption_engine, "{what}: encryption engine");
    assert_eq!(a.block_cipher_mode, b.block_cipher_mode, "{what}: block cipher mode");
    assert_eq!(a.kdf_iterations, b.kdf_iterations, "{what}: kdf iterations");
    assert_eq!(a.full_file_encryption, b.full_file_encryption, "{what}: whole-file encryption");
    assert_eq!(a.protected, b.protected, "{what}: protected");
    assert_eq!(a.conf_version, b.conf_version, "{what}: conf version");
    assert_eq!(a.all_nodes().len(), b.all_nodes().len(), "{what}: how many nodes");
    same_level(a, b, a.roots(), b.roots(), what, "");
}

fn same_level(a: &ConfCons, b: &ConfCons, left: &[NodeId], right: &[NodeId], what: &str, path: &str) {
    assert_eq!(left.len(), right.len(), "{what}: how many nodes under {path:?}");
    for (i, (&l, &r)) in left.iter().zip(right).enumerate() {
        let (ln, rn) = (a.get(l).unwrap(), b.get(r).unwrap());
        let here = format!("{path}/{i} {:?}", ln.name());
        assert_eq!(ln.id(), rn.id(), "{what}: Id at {here}");
        assert_eq!(ln.is_container(), rn.is_container(), "{what}: folder-ness at {here}");
        assert_eq!(ln.attributes, rn.attributes, "{what}: attributes at {here}");
        assert_eq!(ln.plugin_data, rn.plugin_data, "{what}: PluginData at {here}");
        same_level(a, b, a.children(l), b.children(r), what, &here);
    }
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
