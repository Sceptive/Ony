// SPDX-License-Identifier: GPL-2.0-or-later
// Ony. Ported from mRemoteNXT's MalformedFileTests.swift, Copyright (c) 2026 Razvan Cremenescu.

//! Files that stopped mRemoteNXT, held it for minutes, or came out of a save unreadable.

use ony_core::crypto::{self, DEFAULT_PASSWORD};
use ony_core::model::{make_connection, make_container};
use ony_core::parser::{self, PasswordCheck};
use ony_core::serializer::{self, SerializeError};
use ony_core::{ConfCons, ConfConsError};

/// The whole-file tests need a password Ony will encrypt with.
const MASTER: &str = "Test-Master-Pass-42";

/// A one-connection file sealed with `count` iterations, KdfIterations then written as `text`.
fn file(count: i64, text: Option<&str>, whole_file: bool) -> Vec<u8> {
    let mut connection = make_connection("host", "RDP", "192.0.2.30");
    connection.set_attr("Password", crypto::encrypt("Test-Pass", MASTER, count).unwrap());
    let mut doc = ConfCons::new("AES", "GCM", count, whole_file, crypto::make_protected(MASTER, count).unwrap(), "2.6");
    let id = doc.insert(connection);
    doc.place(id, None, None);
    let xml = serializer::serialize(&doc, MASTER).unwrap();
    let Some(text) = text else { return xml.into_bytes() };
    let attribute = format!("KdfIterations=\"{count}\"");
    assert_eq!(xml.matches(&attribute).count(), 1);
    xml.replace(&attribute, &format!("KdfIterations=\"{text}\"")).into_bytes()
}

fn assert_refused(data: &[u8], shown: &str) {
    match parser::parse(data, MASTER) {
        Err(ConfConsError::KdfIterationsOutOfRange(v)) => assert_eq!(v, shown),
        other => panic!("{shown}: refused for another reason or not at all: {other:?}"),
    }
}

#[test]
fn iteration_counts_outside_the_range_are_refused() {
    for v in [
        "0",
        "-1",
        "-0",
        "50001",
        "2000000000",
        "2147483648",
        "4294967295",
        "4294967296",
        "99999999999999999999",
        "-99999999999999999999",
    ] {
        assert_refused(&file(1000, Some(v), false), v);
    }
    assert_refused(&file(1000, Some(" 0 "), false), "0");
    for v in ["0", "-1", "4294967296"] {
        assert_refused(&file(1000, Some(v), true), v);
    }
}

/// Read as .NET's int.Parse reads it: white space around it and a sign are allowed.
#[test]
fn iteration_counts_in_the_range_open() {
    for (text, count) in [
        ("1", 1),
        ("1000", 1000),
        ("+2500", 2500),
        ("007", 7),
        ("50000", 50000),
        (" 4000 ", 4000),
        ("&#9;3000&#10;", 3000),
    ] {
        for whole_file in [false, true] {
            let doc = parser::parse(&file(count, Some(text), whole_file), MASTER).unwrap();
            assert_eq!(doc.kdf_iterations, count, "{text}");
            assert!(doc.accepts_master_password(MASTER), "{text}");
            let sealed = doc.get(doc.roots()[0]).unwrap().attr("Password").unwrap();
            assert_eq!(crypto::decrypt(sealed, MASTER, doc.kdf_iterations).as_deref(), Some("Test-Pass"));
        }
    }
}

#[test]
fn iteration_text_that_is_not_a_number_keeps_the_default() {
    for text in ["", "abc", "1e3", "0x10", "1.0", "1 000", "+", "-", "\u{FF11}\u{FF10}\u{FF10}\u{FF10}"] {
        let doc = parser::parse(&file(1000, Some(text), false), MASTER).unwrap();
        assert_eq!(doc.kdf_iterations, 1000, "{text}");
        assert!(doc.accepts_master_password(MASTER), "{text}");
    }
}

#[test]
fn crypto_refuses_iteration_counts_outside_the_range() {
    let protected = crypto::make_protected(MASTER, 1000).unwrap();
    for count in [0, -1, 50_001, u32::MAX as i64, u32::MAX as i64 + 1, i64::MAX, i64::MIN] {
        assert_eq!(crypto::pbkdf2_sha1(MASTER, &[0; 16], count, 32), None, "{count}");
        assert_eq!(crypto::encrypt("x", MASTER, count), None, "{count}");
        assert_eq!(crypto::make_protected(MASTER, count), None, "{count}");
        assert_eq!(crypto::decrypt(&protected, MASTER, count), None, "{count}");
        assert!(!crypto::password_is_correct(&protected, MASTER, count));
        assert!(!PasswordCheck::Sealed {
            protected: protected.clone(),
            spec: ony_core::keys::KeySpec {
                scheme: ony_core::crypto::Scheme::AesGcm,
                kdf: ony_core::keys::Kdf::Pbkdf2Sha1,
                iterations: count,
                key_salt: None,
            },
        }
        .accepts(MASTER));
        let mut doc = ConfCons::new("AES", "GCM", count, true, protected.clone(), "2.6");
        let id = doc.insert(make_container("folder"));
        doc.place(id, None, None);
        assert_eq!(serializer::serialize(&doc, MASTER), Err(SerializeError::EncryptionFailed), "{count}");
    }
    assert!(crypto::pbkdf2_sha1(MASTER, &[0; 16], 1, 32).is_some());
}

/// Root values go through the same escaping as node values.
#[test]
fn root_attributes_survive_a_save() {
    for (engine, mode, version) in [
        ("AES & Co", "GCM", "2.6"),
        ("AES", "<GCM>", "2.6"),
        ("AES", "GCM", "2.6\" Injected=\"1"),
        ("A\tE\nS", "GC'M", "2.8 "),
        ("AES", "GCM", ""),
    ] {
        let mut doc = ConfCons::new(engine, mode, 1000, false, crypto::make_protected(MASTER, 1000).unwrap(), version);
        let id = doc.insert(make_connection("host", "RDP", ""));
        doc.place(id, None, None);
        let saved = serializer::serialize(&doc, MASTER).unwrap();
        let back = parser::parse(saved.as_bytes(), MASTER).unwrap();
        assert_eq!(back.encryption_engine, engine);
        assert_eq!(back.block_cipher_mode, mode);
        assert_eq!(back.conf_version, if version.is_empty() { "2.6" } else { version });
        assert_eq!(serializer::serialize(&back, MASTER).unwrap(), saved, "{engine} {mode} {version}");
    }
}

/// Control characters XML 1.0 cannot hold, and U+FEFF, are left out of a save; the rest of
/// the value stays.
#[test]
fn control_characters_do_not_break_a_save() {
    let mut connection = make_connection("host\u{1}", "RDP", "192.0.2.31\u{0}");
    connection.set_attr("Username", "\u{FEFF}user\u{5}a\u{FEFF}");
    connection.set_attr("Descr", "line\u{B}one\u{C}\u{1F} \u{FFFE}\u{FFFF}two\tthree\r\nfour \u{1F600}");
    connection.plugin_data = Some("<x>\u{8}</x>".into());
    let mut doc = ConfCons::new("AES", "GCM", 1000, false, "", "2.6");
    let id = doc.insert(connection);
    doc.place(id, None, None);
    let back = parser::parse(serializer::serialize(&doc, MASTER).unwrap().as_bytes(), DEFAULT_PASSWORD).unwrap();
    let node = back.get(back.roots()[0]).unwrap();
    assert_eq!(node.name(), "host");
    assert_eq!(node.attr("Hostname"), Some("192.0.2.31"));
    assert_eq!(node.attr("Username"), Some("usera"));
    assert_eq!(node.attr("Descr"), Some("lineone two\tthree\r\nfour \u{1F600}"));
    assert_eq!(node.plugin_data.as_deref(), Some("<x></x>"));
}

/// Not XML, or not a connection file: an error, never a panic.
#[test]
fn files_that_are_not_connection_files_are_refused() {
    for bad in [
        &b""[..],
        b"<x/>",
        b"<Connections>",
        b"<Connections></x>",
        b"<Connections/><Connections/>",
        b"text<Connections/>",
        b"<Connections a=\"1\" a=\"2\"/>",
        b"<Connections a=\"<\"/>",
        b"\xff\xfe\x00",
        b"<Connections>&nope;</Connections>",
        // Found by the fuzz test: XMLParser refuses characters XML does not allow, raw or
        // as references, and accepting them would make a save change the value.
        b"<Connections><Node Name=\"a\" InheritUsername=\"Tru\x00e\" /></Connections>",
        b"<Connections><Node Name=\"a\x01\" /></Connections>",
        b"<Connections><Node Name=\"&#x1;\" /></Connections>",
        b"<Connections><Node Name=\"&#xFFFF;\" /></Connections>",
    ] {
        assert!(parser::parse(bad, DEFAULT_PASSWORD).is_err(), "{}", String::from_utf8_lossy(bad));
    }
}

/// UTF-16 with a byte order mark reads as XMLParser read it.
#[test]
fn utf16_files_open() {
    let xml = r#"<?xml version="1.0" encoding="utf-16"?><Connections ConfVersion="2.6"><Node Name="ä" Type="Connection" Id="1" /></Connections>"#;
    let mut le = vec![0xFF, 0xFE];
    le.extend(xml.encode_utf16().flat_map(u16::to_le_bytes));
    let mut be = vec![0xFE, 0xFF];
    be.extend(xml.encode_utf16().flat_map(u16::to_be_bytes));
    for data in [le, be] {
        let doc = parser::parse(&data, DEFAULT_PASSWORD).unwrap();
        assert_eq!(doc.get(doc.roots()[0]).unwrap().name(), "ä");
    }
}

/// Found by the fuzz test: a U+FEFF inside a value is dropped on reading, as a save drops it,
/// so the repairs made while reading hold after a save.
#[test]
fn byte_order_marks_inside_values_do_not_undo_the_repairs() {
    let xml = "<Connections ConfVersion=\"2.6\">\
        <Node Name=\"a\" Type=\"Connection\" Id=\"x1\" InheritPassword=\"Fa\u{FEFF}lse\" />\
        <Node Name=\"b\" Type=\"Connection\" Id=\"x\u{FEFF}1\" /></Connections>";
    let doc = parser::parse(xml.as_bytes(), DEFAULT_PASSWORD).unwrap();
    assert_eq!(doc.repaired_duplicate_ids, 1);
    assert_eq!(doc.get(doc.roots()[0]).unwrap().attr("InheritPassword"), Some("false"));
    let saved = serializer::serialize(&doc, MASTER).unwrap();
    let again = parser::parse(saved.as_bytes(), DEFAULT_PASSWORD).unwrap();
    assert_eq!(again.repaired_duplicate_ids, 0);
    assert_eq!(serializer::serialize(&again, MASTER).unwrap(), saved);
}
