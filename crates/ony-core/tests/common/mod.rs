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

/// Whether two documents are the same tree, compared in the model rather than in either
/// format's text. Comparing the text would hide a node both writers drop the same way.
#[track_caller]
pub fn assert_same_document(a: &ConfCons, b: &ConfCons, what: &str) {
    if let Err(why) = same_document(a, b) {
        panic!("{what}: {why}");
    }
}

/// The same comparison, for a fuzzer, which reports rather than panics.
pub fn same_document(a: &ConfCons, b: &ConfCons) -> Result<(), String> {
    let same = |name: &str, l: String, r: String| if l == r { Ok(()) } else { Err(format!("{name}: {l} / {r}")) };
    same("encryption engine", a.encryption_engine.clone(), b.encryption_engine.clone())?;
    same("block cipher mode", a.block_cipher_mode.clone(), b.block_cipher_mode.clone())?;
    same("kdf iterations", a.kdf_iterations.to_string(), b.kdf_iterations.to_string())?;
    same("whole-file encryption", a.full_file_encryption.to_string(), b.full_file_encryption.to_string())?;
    same("protected", a.protected.clone(), b.protected.clone())?;
    same("conf version", a.conf_version.clone(), b.conf_version.clone())?;
    same("password managers", format!("{:?}", a.password_managers), format!("{:?}", b.password_managers))?;
    same("how many nodes", a.all_nodes().len().to_string(), b.all_nodes().len().to_string())?;
    same_level(a, b, a.roots(), b.roots(), "")
}

fn same_level(a: &ConfCons, b: &ConfCons, left: &[NodeId], right: &[NodeId], path: &str) -> Result<(), String> {
    if left.len() != right.len() {
        return Err(format!("how many nodes under {path:?}: {} / {}", left.len(), right.len()));
    }
    for (i, (&l, &r)) in left.iter().zip(right).enumerate() {
        let (ln, rn) = (a.get(l).ok_or("a stale handle")?, b.get(r).ok_or("a stale handle")?);
        let here = format!("{path}/{i} {:?}", ln.name());
        if ln.id() != rn.id() {
            return Err(format!("Id at {here}: {} / {}", ln.id(), rn.id()));
        }
        if ln.is_container() != rn.is_container() {
            return Err(format!("folder-ness at {here}"));
        }
        if ln.attributes != rn.attributes {
            return Err(format!("attributes at {here}: {:?} / {:?}", ln.attributes, rn.attributes));
        }
        if ln.plugin_data != rn.plugin_data {
            return Err(format!("PluginData at {here}"));
        }
        same_level(a, b, a.children(l), b.children(r), &here)?;
    }
    Ok(())
}

/// The seed for a fuzzer run: the same every time so a failure repeats, unless ONY_FUZZ_SEED
/// says otherwise (`random`, or a number).
pub fn fuzz_seed(suite: &str, default: u64) -> u64 {
    let asked = std::env::var("ONY_FUZZ_SEED").unwrap_or_default();
    let seed = if asked == "random" {
        let mut b = [0u8; 8];
        getrandom::getrandom(&mut b).unwrap();
        u64::from_le_bytes(b) | 1
    } else {
        asked.parse().unwrap_or(default)
    };
    eprintln!("{suite}: seed {seed}. ONY_FUZZ_SEED={seed} cargo test --test {suite} repeats it.");
    seed
}

/// SplitMix64: a small generator whose sequence depends only on its seed.
pub struct SplitMix64(pub u64);

impl SplitMix64 {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `0..n`, n > 0.
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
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
