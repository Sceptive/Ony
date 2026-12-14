// SPDX-License-Identifier: GPL-2.0-or-later
// Ony. Ported from mRemoteNXT's LegacyEncryptionTests.swift, Copyright (c) 2026 Razvan Cremenescu.

mod common;

use common::legacy_encrypt;
use ony_core::crypto::{self, DEFAULT_PASSWORD, PROTECTED_MARKER, UNPROTECTED_MARKER};
use ony_core::parser::{self, legacy_file_blob};
use ony_core::{serializer, ConfCons, ConfConsError};

const PASSWORD: &str = "Parol\u{0103}-\u{0162}!";
const UNICODE_SECRET: &str = "\u{0218}oseaua 42 \u{2013} \u{00FC}";

/// The vector in mRemoteNG's LegacyRijndaelCryptographyProviderTests.
#[test]
fn decrypts_mremotengs_own_vector() {
    let vector = "RmV7zw/a7ZRRzZdcTkrLDgBfyEmeh8OFMgg2OKFJnwg=";
    assert_eq!(crypto::legacy_decrypt(vector, "mR3m").as_deref(), Some("MySecret!"));
    assert_eq!(crypto::legacy_decrypt(vector, "wrongKey"), None);
}

/// Made with openssl enc -aes-128-cbc, the key the MD5 of the password's UTF-8 bytes.
#[test]
fn decrypts_openssl_vectors() {
    assert_eq!(
        crypto::legacy_decrypt("zcsxfKQzfCJud+vvXNo7vzM+JFu2VFyq82EufMJv9WU=", PASSWORD).as_deref(),
        Some("ThisIsProtected")
    );
    assert_eq!(
        crypto::legacy_decrypt("fjI6+C7sZkWffeYcX3zLHwN/J1GBFoShlQoqyXY9Z5PNRMbHU5OxkxuSOKsKQYiq", PASSWORD).as_deref(),
        Some(UNICODE_SECRET)
    );
    assert_eq!(
        crypto::legacy_decrypt(
            "/jyFhzeCH2+/Sggce29s+wIcvxJxD6wrzCAhl4K3LJA5ChB+DAdYfzGLPscSadJMFfN1wRF7K8lL1VuN7BnKAg==",
            "mR3m"
        )
        .as_deref(),
        Some("a password that spans three AES blocks!!")
    );
}

#[test]
fn malformed_blobs() {
    assert_eq!(crypto::legacy_decrypt("", "mR3m"), None);
    assert_eq!(crypto::legacy_decrypt("not base64 at all", "mR3m"), None);
    assert_eq!(crypto::legacy_decrypt("AAAAAAAAAAAAAAAAAAAAAA==", "mR3m"), None);
    assert_eq!(crypto::legacy_decrypt(&"A".repeat(56), "mR3m"), None);
}

#[test]
fn password_check_needs_the_whole_marker() {
    let protected = "zcsxfKQzfCJud+vvXNo7vzM+JFu2VFyq82EufMJv9WU=";
    assert!(crypto::legacy_password_is_correct(protected, PASSWORD));
    assert!(!crypto::legacy_password_is_correct(protected, "mR3m"));
    // A value that decrypts but is not a marker proves nothing about the password.
    assert!(!crypto::legacy_password_is_correct("RmV7zw/a7ZRRzZdcTkrLDgBfyEmeh8OFMgg2OKFJnwg=", "mR3m"));
}

#[test]
fn which_files_are_legacy() {
    let doc = |v: &str| ConfCons::new("AES", "GCM", 1000, false, "", v);
    for v in ["2.5", "2,5", "1.3", "0.2", "", " "] {
        assert!(doc(v).uses_legacy_encryption(), "{v:?}");
    }
    for v in ["2.6", "2,6", "2.7", "2.8", "2.9", "x"] {
        assert!(!doc(v).uses_legacy_encryption(), "{v:?}");
    }
}

#[test]
fn xml_is_not_taken_for_a_legacy_blob() {
    assert_eq!(legacy_file_blob(b"<?xml version=\"1.0\"?><Connections/>"), None);
    assert_eq!(legacy_file_blob("\u{FEFF}\n  <Connections/>".as_bytes()), None);
    let utf16: Vec<u8> = "<Connections/>".encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert_eq!(legacy_file_blob(&utf16), None);
    assert_eq!(legacy_file_blob(b"garbage, not base64"), None);
    assert_eq!(legacy_file_blob(b"QUJD\r\n").as_deref(), Some("QUJD"));
}

/// A file as mRemoteNG 1.75 writes it, moved to the current scheme, saved and read back.
#[test]
fn upgrades_a_file_from_175() {
    let gateway = legacy_encrypt("gw-secret", PASSWORD);
    let xml = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<Connections Name="Connections" Export="False" Protected="zcsxfKQzfCJud+vvXNo7vzM+JFu2VFyq82EufMJv9WU=" ConfVersion="2.5">
    <Node Name="dc-01" Type="Connection" Descr="" Icon="mRemoteNG" Panel="General" Username="admin" Domain="" Password="fjI6+C7sZkWffeYcX3zLHwN/J1GBFoShlQoqyXY9Z5PNRMbHU5OxkxuSOKsKQYiq" Hostname="10.0.0.1" Protocol="RDP" RDGatewayPassword="{gateway}" VNCProxyPassword=" " RDGatewayAccessToken="not-a-legacy-blob" InheritPassword="False" />
</Connections>"#
    );
    let mut doc = parser::parse(xml.as_bytes(), DEFAULT_PASSWORD).unwrap();
    assert!(doc.uses_legacy_encryption());
    assert!(doc.accepts_master_password(PASSWORD));
    assert!(!doc.accepts_master_password(DEFAULT_PASSWORD));

    let unreadable = doc.upgrade_legacy_encryption(PASSWORD).unwrap();
    assert_eq!(unreadable.iter().map(|u| u.1).collect::<Vec<_>>(), ["RDGatewayAccessToken"]);
    assert!(!doc.uses_legacy_encryption());
    assert_eq!(doc.conf_version, "2.6");
    assert_eq!(doc.kdf_iterations, 1000);
    assert!(doc.accepts_master_password(PASSWORD));
    // Signed from here on: the marker says so, and the file key's salt is new.
    assert_eq!(crypto::decrypt(&doc.protected, PASSWORD, 1000).as_deref(), Some(crypto::SIGNED_MARKER));
    assert!(doc.key_salt.is_some());

    let saved = serializer::serialize(&doc, PASSWORD).unwrap();
    assert!(saved.contains("ConfVersion=\"2.6\""));
    let back = parser::parse(saved.as_bytes(), PASSWORD).unwrap();
    let node = back.get(back.roots()[0]).unwrap();
    let open = |k: &str| crypto::decrypt(node.attr(k).unwrap_or(""), PASSWORD, 1000);
    assert_eq!(open("Password").as_deref(), Some(UNICODE_SECRET));
    assert_eq!(open("RDGatewayPassword").as_deref(), Some("gw-secret"));
    assert_eq!(open("VNCProxyPassword").as_deref(), Some(" "));
    assert_eq!(node.attr("RDGatewayAccessToken"), Some(""));
    assert_eq!(node.attr("Username"), Some("admin"));
}

/// The built-in passphrase: the file opens without asking and says it is not protected.
#[test]
fn upgrade_with_the_default_passphrase() {
    let xml = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<Connections Name="Connections" Export="False" Protected="{}" ConfVersion="2.5"><Node Name="a" Type="Connection" Password="{}" Hostname="h" Protocol="SSH2" /></Connections>"#,
        legacy_encrypt(UNPROTECTED_MARKER, "mR3m"),
        legacy_encrypt("p", "mR3m")
    );
    let mut doc = parser::parse(xml.as_bytes(), DEFAULT_PASSWORD).unwrap();
    assert!(doc.accepts_master_password(DEFAULT_PASSWORD));
    assert_eq!(doc.upgrade_legacy_encryption(DEFAULT_PASSWORD).unwrap().len(), 0);
    assert_eq!(crypto::decrypt(&doc.protected, DEFAULT_PASSWORD, 1000).as_deref(), Some(UNPROTECTED_MARKER));
    let node = doc.get(doc.roots()[0]).unwrap();
    assert_eq!(crypto::decrypt(node.attr("Password").unwrap(), DEFAULT_PASSWORD, 1000).as_deref(), Some("p"));
}

/// mRemoteNG 1.75 told to encrypt the complete file: no XML on disk, one blob.
#[test]
fn opens_a_whole_file_encrypted_by_175() {
    let xml = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<Connections Name="Connections" Export="False" Protected="{}" ConfVersion="2.5"><Node Name="web" Type="Connection" Password="{}" Hostname="h" Protocol="SSH2" /></Connections>"#,
        legacy_encrypt(PROTECTED_MARKER, PASSWORD),
        legacy_encrypt("p1", PASSWORD)
    );
    let data = format!("{}\r\n", legacy_encrypt(&xml, PASSWORD));

    match parser::parse(data.as_bytes(), DEFAULT_PASSWORD) {
        Err(ConfConsError::PasswordRequired(check)) => {
            assert!(check.accepts(PASSWORD));
            assert!(!check.accepts(DEFAULT_PASSWORD));
        }
        other => panic!("{other:?}"),
    }
    let mut doc = parser::parse(data.as_bytes(), PASSWORD).unwrap();
    assert!(doc.full_file_encryption);
    assert!(doc.accepts_master_password(PASSWORD));
    assert!(doc.upgrade_legacy_encryption(PASSWORD).is_some());

    let saved = serializer::serialize(&doc, PASSWORD).unwrap();
    assert!(saved.contains("FullFileEncryption=\"true\""));
    assert!(!saved.contains("Name=\"web\""), "the nodes belong inside the encrypted blob");
    let back = parser::parse(saved.as_bytes(), PASSWORD).unwrap();
    let node = back.get(back.roots()[0]).unwrap();
    assert_eq!(node.name(), "web");
    assert_eq!(crypto::decrypt(node.attr("Password").unwrap(), PASSWORD, 1000).as_deref(), Some("p1"));
}

mod reseal {
    use super::*;
    use ony_core::model::make_connection;

    const SECRETS: [(&str, &str); 4] =
        [("Password", "p"), ("RDGatewayPassword", "g"), ("VNCProxyPassword", "v"), ("RDGatewayAccessToken", "t")];

    fn seal(v: &str, pw: &str) -> String {
        crypto::encrypt(v, pw, 1000).unwrap()
    }

    #[test]
    fn every_secret_moves_to_the_new_password() {
        let mut doc = ConfCons::new("AES", "GCM", 1000, false, "", "2.6");
        let mut node = make_connection("rdp", "RDP", "");
        for (k, v) in SECRETS {
            node.set_attr(k, seal(v, "old"));
        }
        let id = doc.insert(node);
        doc.place(id, None, None);
        let plan = doc
            .reseal_secrets(
                |e| crypto::decrypt(e, "old", 1000),
                &ony_core::keys::Keys::derive(
                    &ony_core::keys::KeySpec {
                        scheme: crypto::Scheme::AesGcm,
                        kdf: ony_core::keys::Kdf::Pbkdf2Sha1,
                        iterations: 1000,
                        key_salt: None,
                    },
                    "new",
                )
                .unwrap(),
            )
            .unwrap();
        assert!(plan.unreadable.is_empty());
        plan.apply(&mut doc);
        for (k, v) in SECRETS {
            let sealed = doc.get(id).unwrap().attr(k).unwrap();
            assert_eq!(crypto::decrypt(sealed, "new", 1000).as_deref(), Some(v), "{k}");
        }
    }

    #[test]
    fn what_does_not_open_is_reported_and_nothing_is_applied() {
        let mut doc = ConfCons::new("AES", "GCM", 1000, false, "", "2.6");
        let mut node = make_connection("rdp", "RDP", "");
        node.set_attr("Password", seal("p", "old"));
        node.set_attr("RDGatewayPassword", seal("g", "older"));
        let before = node.attr("Password").unwrap().to_owned();
        let id = doc.insert(node);
        doc.place(id, None, None);
        let plan = doc
            .reseal_secrets(
                |e| crypto::decrypt(e, "old", 1000),
                &ony_core::keys::Keys::derive(
                    &ony_core::keys::KeySpec {
                        scheme: crypto::Scheme::AesGcm,
                        kdf: ony_core::keys::Kdf::Pbkdf2Sha1,
                        iterations: 1000,
                        key_salt: None,
                    },
                    "new",
                )
                .unwrap(),
            )
            .unwrap();
        assert_eq!(plan.unreadable.iter().map(|u| u.1).collect::<Vec<_>>(), ["RDGatewayPassword"]);
        assert_eq!(doc.get(id).unwrap().attr("Password"), Some(before.as_str()));
    }
}
