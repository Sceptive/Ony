// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Reading and writing `.ony` (`docs/ONY_FORMAT.md`): that a file brought in from
//! `confCons.xml` carries over with nothing lost, that a save reads back as the same document,
//! and that what the reader refuses, it refuses rather than quietly losing.

mod common;

use std::collections::BTreeMap;

use common::{assert_same_document, fixture, fixture_names, ony_fixture_names};
use ony_core::crypto::DEFAULT_PASSWORD;
use ony_core::model::Node;
use ony_core::parser::{ConfConsError, PasswordCheck};
use ony_core::{format, ony_parser, ony_serializer, parser, ConfCons, Format};

const PASSWORD: &str = "a master password long enough";

fn node(name: &str, container: bool, pairs: &[(&str, &str)]) -> Node {
    let mut attributes = BTreeMap::new();
    for (k, v) in pairs {
        attributes.insert((*k).to_owned(), (*v).to_owned());
    }
    Node::new(format!("id-{name}"), name, container, attributes)
}

fn empty() -> ConfCons {
    ConfCons::new("AES".to_owned(), "GCM".to_owned(), 1000, false, "sealed-marker".to_owned(), "2.6".to_owned())
}

/// A document with one attribute carrying `value`, saved and read back.
fn round_trip_value(key: &str, value: &str) -> ConfCons {
    let mut doc = empty();
    let n = doc.insert(node("one", false, &[(key, value)]));
    doc.place(n, None, None);
    let text = ony_serializer::serialize(&doc, PASSWORD).unwrap();
    ony_parser::parse(text.as_bytes(), PASSWORD).unwrap_or_else(|e| panic!("{key}={value:?}: {e}\n{text}"))
}

// --- Bringing a confCons.xml in -------------------------------------------------------------

#[test]
fn every_xml_fixture_carries_over_with_nothing_lost() {
    for name in fixture_names() {
        let Ok(from_xml) = parser::parse(&fixture(&name), DEFAULT_PASSWORD) else {
            continue; // the legacy fixture has a password of its own; covered elsewhere
        };
        let text = ony_serializer::serialize(&from_xml, PASSWORD).unwrap();
        let back = ony_parser::parse(text.as_bytes(), PASSWORD).unwrap_or_else(|e| panic!("{name}: {e}\n{text}"));
        assert_same_document(&from_xml, &back, &name);
    }
}

#[test]
fn a_save_is_the_same_bytes_every_time_and_reads_back_the_same() {
    for name in fixture_names() {
        let Ok(mut doc) = parser::parse(&fixture(&name), DEFAULT_PASSWORD) else { continue };
        // A sealed save differs every time by its random salt and nonce, so compare the plain
        // form, as the fuzzer does. That it seals and opens again is tested on its own below.
        doc.full_file_encryption = false;
        let once = ony_serializer::serialize(&doc, PASSWORD).unwrap();
        assert_eq!(once, ony_serializer::serialize(&doc, PASSWORD).unwrap(), "{name}: two saves differ");
        let back = ony_parser::parse(once.as_bytes(), PASSWORD).unwrap();
        // .ony to .ony is identity: the text of a save of what was read is the same text.
        assert_eq!(once, ony_serializer::serialize(&back, PASSWORD).unwrap(), "{name}: not idempotent");
    }
}

#[test]
fn the_inheritance_flags_that_are_off_are_kept() {
    let mut doc = empty();
    doc.conf_version = "2.8".into();
    let n = doc.insert(node("one", false, &[("InheritUsername", "false"), ("InheritOnySSHAuth", "false")]));
    doc.place(n, None, None);
    let text = ony_serializer::serialize(&doc, PASSWORD).unwrap();
    // confCons 2.7 and later drop these; .ony keeps them, so a save reads back the same.
    assert!(text.contains("InheritUsername: false"), "{text}");
    assert!(text.contains("InheritOnySSHAuth: false"), "{text}");
    let back = ony_parser::parse(text.as_bytes(), PASSWORD).unwrap();
    assert_same_document(&doc, &back, "off flags");
    // The XML writer still drops them, which is what it is for.
    let xml = ony_core::serializer::serialize(&doc, PASSWORD).unwrap();
    assert!(!xml.contains("InheritUsername"), "{xml}");
}

/// The XML writer gives a non-container `<Node ... />` and so loses its children. `.ony` does
/// not: it writes `children` whenever there are any, whatever `Type` says.
#[test]
fn a_connection_that_has_children_keeps_them() {
    let mut doc = empty();
    let parent = doc.insert(node("parent", false, &[("Type", "Connection")]));
    doc.place(parent, None, None);
    let child = doc.insert(node("child", false, &[("Type", "Connection")]));
    doc.place(child, Some(parent), None);

    let text = ony_serializer::serialize(&doc, PASSWORD).unwrap();
    let back = ony_parser::parse(text.as_bytes(), PASSWORD).unwrap();
    assert_same_document(&doc, &back, "a connection with children");
    assert_eq!(back.children(back.roots()[0]).len(), 1);

    let xml = ony_core::serializer::serialize(&doc, PASSWORD).unwrap();
    let from_xml = parser::parse(xml.as_bytes(), PASSWORD).unwrap();
    assert_eq!(from_xml.all_nodes().len(), 1, "confCons.xml drops it, which is why this is tested here");
}

// --- Values ---------------------------------------------------------------------------------

/// Strings that a plain YAML scalar would change, or that another YAML reader would read as
/// something other than text. Each has to come back exactly, as a value and as a key.
const HOSTILE: &[&str] = &[
    "",
    " ",
    "  ",
    "\t",
    "a ",
    " a",
    "a:",
    "a: b",
    "a #b",
    "- a",
    "-a",
    "#c",
    "*r",
    "&a",
    "!t",
    "%y",
    "@x",
    "`x`",
    "...",
    "---",
    "~",
    "null",
    "Null",
    "NULL",
    "true",
    "True",
    "false",
    "yes",
    "no",
    "on",
    "off",
    "0x10",
    "1e9",
    "0755",
    "+1",
    ".inf",
    ".nan",
    "22",
    "2.8",
    "\u{FEFF}",
    "a\u{FEFF}b",
    "\r\n",
    "a\nb",
    "a\rb",
    "\u{1}",
    "\u{7f}",
    "héllo",
    "😀",
    "{a: b}",
    "[1, 2]",
    "'quoted'",
    "\"quoted\"",
    "a\\b",
    "C:\\Users\\x",
    "\u{85}",
    "\u{2028}",
    "\u{a0}",
    "  leading and trailing  ",
];

#[test]
fn a_very_long_value_comes_back_exactly() {
    for value in ["x".repeat(100_000), "a b ".repeat(20_000), format!("{}\n{}", "x".repeat(500), "y".repeat(500))] {
        let back = round_trip_value("UserField", &value);
        let n = back.get(back.roots()[0]).unwrap();
        assert_eq!(n.attr("UserField"), Some(value.as_str()), "a {} character value changed", value.len());
    }
}

#[test]
fn every_hostile_value_comes_back_exactly() {
    for value in HOSTILE {
        let back = round_trip_value("UserField", value);
        let n = back.get(back.roots()[0]).unwrap();
        assert_eq!(n.attr("UserField"), Some(*value), "value {value:?} changed");
    }
}

#[test]
fn every_hostile_key_comes_back_exactly() {
    for key in HOSTILE {
        if key.is_empty() {
            continue; // an attribute with no name is not a thing a file can hold
        }
        let back = round_trip_value(key, "v");
        let n = back.get(back.roots()[0]).unwrap();
        assert_eq!(n.attr(key), Some("v"), "key {key:?} changed");
    }
}

#[test]
fn a_generated_corpus_of_values_comes_back_exactly() {
    // SplitMix64, as the other fuzzer uses, so a failure is reproducible.
    let mut state: u64 = 0x0126_2026_1211;
    let mut next = move || {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    // The characters most likely to mean something to YAML, plus ordinary text.
    let alphabet: Vec<char> = " \t\r\n#&*!|>'\"%@`=-?:,[]{}\\~.0aZ\u{FEFF}\u{a0}é😀".chars().chain('b'..='e').collect();
    for round in 0..3000 {
        let len = (next() % 12) as usize;
        let value: String = (0..len).map(|_| alphabet[(next() % alphabet.len() as u64) as usize]).collect();
        let back = round_trip_value("UserField", &value);
        let n = back.get(back.roots()[0]).unwrap();
        assert_eq!(n.attr("UserField"), Some(value.as_str()), "round {round}: {value:?} changed");
    }
}

#[test]
fn numbers_and_booleans_are_written_plainly_and_read_as_text() {
    let mut doc = empty();
    let n = doc.insert(node("one", false, &[("Port", "22"), ("Expanded", "true")]));
    doc.place(n, None, None);
    let text = ony_serializer::serialize(&doc, PASSWORD).unwrap();
    assert!(text.contains("Port: 22"), "{text}");
    assert!(text.contains("Expanded: true"), "{text}");
    let back = ony_parser::parse(text.as_bytes(), PASSWORD).unwrap();
    let n = back.get(back.roots()[0]).unwrap();
    assert_eq!(n.attr("Port"), Some("22"));
    assert_eq!(n.attr("Expanded"), Some("true"));
}

#[test]
fn nothing_written_plainly_reads_as_nothing_to_another_yaml_tool() {
    for value in ["~", "null", "Null", "NULL"] {
        let mut doc = empty();
        let n = doc.insert(node("one", false, &[("UserField", value)]));
        doc.place(n, None, None);
        let text = ony_serializer::serialize(&doc, PASSWORD).unwrap();
        assert!(text.contains(&format!("UserField: \"{value}\"")), "{value:?} was not quoted:\n{text}");
    }
}

// --- What the reader refuses -----------------------------------------------------------------

fn refused(yaml: &str) -> String {
    match ony_parser::parse(yaml.as_bytes(), PASSWORD) {
        Err(ConfConsError::Malformed(why)) => why,
        other => panic!("expected a refusal, got {other:?}\n{yaml}"),
    }
}

const HEAD: &str = "ony: 1\nconfVersion: 2.6\nencryptionEngine: AES\nblockCipherMode: GCM\nkdfIterations: 1000\nfullFileEncryption: false\nprotected: p\n";

#[test]
fn a_newer_revision_opens_and_is_read_as_this_one() {
    let doc = ony_parser::parse(format!("{}nodes: []\n", HEAD.replace("ony: 1", "ony: 2")).as_bytes(), PASSWORD)
        .expect("a file a newer Ony wrote opens");
    assert_eq!(doc.protected, "p");
    // Not a number: not a revision at all.
    assert!(refused(&HEAD.replace("ony: 1", "ony: two")).contains("revision two"));
}

#[test]
fn a_file_that_does_not_say_it_is_ony_is_refused() {
    let why = refused("confVersion: 2.6\nnodes: []\n");
    assert!(why.contains("ony:"), "{why}");
}

#[test]
fn settings_a_newer_ony_writes_open_here_and_are_saved_back_as_they_were() {
    // A scalar, and a mapping with a blank line in it, as a newer Ony might write them.
    let newer = "futureFlag: on\nfutureManagers:\n  KeePassXC: c2VhbGVk\n\n  Other: \"x: y\"\n";
    let yaml = format!("{HEAD}{newer}nodes:\n  - attributes:\n      Name: a\n");
    let doc = ony_parser::parse(yaml.as_bytes(), PASSWORD).expect("unknown settings do not stop the file opening");
    assert_eq!(
        doc.unknown_settings,
        ["futureFlag: on\n", "futureManagers:\n  KeePassXC: c2VhbGVk\n\n  Other: \"x: y\"\n"]
    );
    assert_eq!(doc.get(doc.roots()[0]).unwrap().name(), "a");
    let saved = ony_serializer::serialize(&doc, PASSWORD).unwrap();
    assert!(saved.contains(&format!("protected: p\n{newer}nodes:\n")), "{saved}");
    let again = ony_parser::parse(saved.as_bytes(), PASSWORD).unwrap();
    assert_eq!(again.unknown_settings, doc.unknown_settings, "and again, unchanged");
    assert_eq!(ony_serializer::serialize(&again, PASSWORD).unwrap(), saved);
}

#[test]
fn a_mistyped_node_key_is_refused_rather_than_dropping_the_subtree() {
    let yaml = format!(
        "{HEAD}nodes:\n  - attributes:\n      Name: a\n    childern:\n      - attributes:\n          Name: b\n"
    );
    let why = refused(&yaml);
    assert!(why.contains("childern"), "{why}");
}

#[test]
fn a_key_given_twice_is_refused_rather_than_the_later_one_winning() {
    let yaml = format!("{HEAD}nodes:\n  - attributes:\n      Name: a\n      Name: b\n");
    let why = refused(&yaml);
    assert!(why.contains("twice"), "{why}");
}

#[test]
fn anchors_aliases_and_tags_are_refused() {
    let anchored = format!("{HEAD}nodes:\n  - &n\n    attributes:\n      Name: a\n  - *n\n");
    assert!(refused(&anchored).contains("anchors"), "{}", refused(&anchored));
    let tagged = format!("{HEAD}nodes:\n  - attributes:\n      Name: !!str a\n");
    assert!(refused(&tagged).contains("tags"), "{}", refused(&tagged));
}

#[test]
fn an_attribute_whose_value_is_not_one_value_is_refused() {
    let yaml = format!("{HEAD}nodes:\n  - attributes:\n      Name: [a, b]\n");
    assert!(!refused(&yaml).is_empty());
}

#[test]
fn a_kdf_count_out_of_range_is_refused_as_it_is_in_xml() {
    let yaml = format!("{}nodes: []\n", HEAD.replace("kdfIterations: 1000", "kdfIterations: 50001"));
    assert!(matches!(ony_parser::parse(yaml.as_bytes(), PASSWORD), Err(ConfConsError::KdfIterationsOutOfRange(_))));
}

#[test]
fn nodes_and_sealed_together_are_refused() {
    let yaml = format!("{HEAD}nodes: []\nsealed: abc\n");
    assert!(refused(&yaml).contains("both"), "{}", refused(&yaml));
}

#[test]
fn nesting_too_deep_is_refused_rather_than_overflowing_the_stack() {
    let mut yaml = String::from(HEAD);
    yaml.push_str("nodes:\n");
    for depth in 0..4000 {
        let item = " ".repeat(2 + 4 * depth);
        let key = " ".repeat(4 + 4 * depth);
        yaml.push_str(&format!("{item}- attributes:\n{key}  Name: n\n{key}children:\n"));
    }
    // Whether granit-parser's own nesting limit or Ony's cap stops it, it must be an error and
    // not a crash.
    assert!(ony_parser::parse(yaml.as_bytes(), PASSWORD).is_err());
}

#[test]
fn an_empty_file_is_refused() {
    assert!(ony_parser::parse(b"", PASSWORD).is_err());
    assert!(ony_parser::parse(b"# only a comment\n", PASSWORD).is_err());
}

// --- What the reader repairs -----------------------------------------------------------------

#[test]
fn a_duplicate_id_is_repaired_and_counted() {
    let yaml = format!(
        "{HEAD}nodes:\n  - attributes:\n      Id: same\n      Name: a\n  - attributes:\n      Id: same\n      Name: b\n"
    );
    let doc = ony_parser::parse(yaml.as_bytes(), PASSWORD).unwrap();
    assert_eq!(doc.repaired_duplicate_ids, 1);
    let ids: Vec<&str> = doc.roots().iter().map(|&r| doc.get(r).unwrap().id()).collect();
    assert_ne!(ids[0], ids[1]);
    // Reading the save of the repaired document repairs nothing more.
    let text = ony_serializer::serialize(&doc, PASSWORD).unwrap();
    assert_eq!(ony_parser::parse(text.as_bytes(), PASSWORD).unwrap().repaired_duplicate_ids, 0);
}

#[test]
fn a_node_with_no_id_or_name_still_opens() {
    let yaml = format!("{HEAD}nodes:\n  - attributes:\n      Hostname: h\n");
    let doc = ony_parser::parse(yaml.as_bytes(), PASSWORD).unwrap();
    let n = doc.get(doc.roots()[0]).unwrap();
    assert!(!n.id().is_empty());
    assert_eq!(n.name(), "(no name)");
}

#[test]
fn only_the_inheritance_flags_are_lowercased() {
    let yaml =
        format!("{HEAD}nodes:\n  - attributes:\n      InheritUsername: True\n      Descr: True\n      Name: a\n");
    let doc = ony_parser::parse(yaml.as_bytes(), PASSWORD).unwrap();
    let n = doc.get(doc.roots()[0]).unwrap();
    // Read as `true` or not-`true`, so this one has to be normalised.
    assert_eq!(n.attr("InheritUsername"), Some("true"));
    // This is text the person wrote, and rewriting it would mean a save no longer matches.
    assert_eq!(n.attr("Descr"), Some("True"));
}

#[test]
fn a_byte_order_mark_at_the_start_is_skipped_and_never_written() {
    let yaml = format!("\u{FEFF}{HEAD}nodes: []\n");
    assert!(ony_parser::parse(yaml.as_bytes(), PASSWORD).is_ok());
    let text = ony_serializer::serialize(&empty(), PASSWORD).unwrap();
    assert!(!text.contains('\u{FEFF}'));
}

#[test]
fn a_folder_is_decided_by_its_type_and_not_by_having_children() {
    let yaml = format!("{HEAD}nodes:\n  - attributes:\n      Name: a\n      Type: container\n");
    let doc = ony_parser::parse(yaml.as_bytes(), PASSWORD).unwrap();
    // Case-sensitively, exactly as confCons.xml decides it.
    assert!(!doc.get(doc.roots()[0]).unwrap().is_container());
}

// --- Whole-file encryption -------------------------------------------------------------------

#[test]
fn a_whole_file_is_sealed_and_opens_again() {
    let mut doc = empty();
    doc.full_file_encryption = true;
    let n = doc.insert(node("secret-host", false, &[("Hostname", "10.0.0.9")]));
    doc.place(n, None, None);

    let text = ony_serializer::serialize(&doc, PASSWORD).unwrap();
    assert!(text.contains("sealed:"), "{text}");
    assert!(!text.contains("nodes:"), "{text}");
    assert!(!text.contains("10.0.0.9"), "the host name is in the clear:\n{text}");
    // The header stays readable, which is how the format is told apart and the password checked.
    assert!(text.contains("fullFileEncryption: true"), "{text}");

    assert!(matches!(
        ony_parser::parse(text.as_bytes(), "the wrong password"),
        Err(ConfConsError::PasswordRequired(PasswordCheck::Sealed { .. }))
    ));
    let back = ony_parser::parse(text.as_bytes(), PASSWORD).unwrap();
    assert_same_document(&doc, &back, "sealed");
}

#[test]
fn a_sealed_file_is_refused_under_the_builtin_password() {
    let mut doc = empty();
    doc.full_file_encryption = true;
    assert!(ony_serializer::serialize(&doc, DEFAULT_PASSWORD).is_err());
}

// --- Telling the formats apart ---------------------------------------------------------------

#[test]
fn the_format_is_read_from_the_bytes() {
    for name in fixture_names() {
        assert_eq!(Format::detect(&fixture(&name)), Format::Xml, "{name}");
    }
    let ony = ony_serializer::serialize(&empty(), PASSWORD).unwrap();
    assert_eq!(Format::detect(ony.as_bytes()), Format::Ony);
    assert_eq!(Format::detect(b"\xEF\xBB\xBF<mrng:Connections />"), Format::Xml);
    assert_eq!(Format::detect(b"   \n  <mrng:Connections />"), Format::Xml);
    // A legacy whole-file confCons is base64 and nothing else.
    assert_eq!(Format::detect(b"YWJjZGVmZ2g="), Format::Xml);
}

#[test]
fn a_renamed_file_is_still_read_by_what_is_in_it() {
    // The name says .ony, the bytes say confCons. The bytes win.
    let xml = fixture("seed-2.6.xml");
    assert_eq!(Format::of_extension("ony"), Format::Ony);
    assert_eq!(Format::detect(&xml), Format::Xml);
    assert!(format::read(&xml, DEFAULT_PASSWORD).is_ok());
}

#[test]
fn read_takes_either_format() {
    let xml = fixture("seed-2.6.xml");
    let from_xml = format::read(&xml, DEFAULT_PASSWORD).unwrap();
    let ony = format::write(&from_xml, PASSWORD).unwrap();
    let from_ony = format::read(ony.as_bytes(), PASSWORD).unwrap();
    assert_same_document(&from_xml, &from_ony, "format::read");
}

#[test]
fn a_file_never_changes_format_under_onys_hand() {
    let xml = fixture("seed-2.6.xml");
    let xml_text = String::from_utf8(xml.clone()).unwrap();
    let ony = ony_serializer::serialize(&empty(), PASSWORD).unwrap();

    // The requirement: an imported confCons.xml is never written over.
    let refusal = format::writable_destination(Some(&xml), &ony).unwrap_err();
    assert_eq!(refusal.existing, Format::Xml);
    assert_eq!(refusal.writing, Format::Ony);
    // And a native file is never turned back into XML.
    assert!(format::writable_destination(Some(ony.as_bytes()), &xml_text).is_err());
    // Same format either way is allowed, which is what makes adding this guard a no-op.
    assert!(format::writable_destination(Some(&xml), &xml_text).is_ok());
    assert!(format::writable_destination(Some(ony.as_bytes()), &ony).is_ok());
    // Nothing there yet, or an empty file, is allowed.
    assert!(format::writable_destination(None, &ony).is_ok());
    assert!(format::writable_destination(Some(b""), &ony).is_ok());
    // A legacy whole-file confCons counts as XML, so it is protected too.
    assert!(format::writable_destination(Some(b"YWJjZGVmZ2g="), &ony).is_err());
}

// --- The .ony fixtures ------------------------------------------------------------------------

#[test]
fn every_ony_fixture_opens_and_reads_back_the_same() {
    let names = ony_fixture_names();
    assert!(!names.is_empty(), "there are no .ony fixtures");
    for name in names {
        let data = fixture(&name);
        assert_eq!(Format::detect(&data), Format::Ony, "{name}");
        if name.starts_with("broken-") {
            assert!(ony_parser::parse(&data, PASSWORD).is_err(), "{name} should not open");
            continue;
        }
        let doc = ony_parser::parse(&data, "fixture password 1").unwrap_or_else(|e| panic!("{name}: {e}"));
        let text = ony_serializer::serialize(&doc, "fixture password 1").unwrap();
        let back = ony_parser::parse(text.as_bytes(), "fixture password 1").unwrap();
        assert_same_document(&doc, &back, &name);
    }
}

/// A `confCons.xml` with no `ConfVersion` reads as an empty one, and a save has to give it
/// back empty. The XML writer puts 2.6 in its place, which would make the trip lossy.
#[test]
fn an_empty_conf_version_is_not_filled_in() {
    let xml = "<?xml version=\"1.0\"?>\n<mrng:Connections xmlns:mrng=\"http://mremoteng.org\" Name=\"Connections\" \
               EncryptionEngine=\"AES\" BlockCipherMode=\"GCM\" KdfIterations=\"1000\" \
               FullFileEncryption=\"false\" Protected=\"x\" />";
    let doc = parser::parse(xml.as_bytes(), PASSWORD).unwrap();
    assert_eq!(doc.conf_version, "");
    let text = ony_serializer::serialize(&doc, PASSWORD).unwrap();
    assert!(text.contains("confVersion: \"\""), "{text}");
    let back = ony_parser::parse(text.as_bytes(), PASSWORD).unwrap();
    assert_eq!(back.conf_version, "");
    assert_same_document(&doc, &back, "no ConfVersion");
    // The XML writer still fills it in, which is its own tested behaviour.
    assert!(ony_core::serializer::serialize(&doc, PASSWORD).unwrap().contains("ConfVersion=\"2.6\""));
}

/// A header key missing altogether is read as empty and written back as empty, so a hand-written
/// file that leaves one out does not gain a value on its first save.
#[test]
fn a_missing_header_key_stays_missing_in_value() {
    let doc = ony_parser::parse(b"ony: 1\nnodes: []\n", PASSWORD).unwrap();
    assert_eq!((doc.conf_version.as_str(), doc.encryption_engine.as_str(), doc.protected.as_str()), ("", "", ""));
    let text = ony_serializer::serialize(&doc, PASSWORD).unwrap();
    let back = ony_parser::parse(text.as_bytes(), PASSWORD).unwrap();
    assert_same_document(&doc, &back, "a bare header");
}

#[test]
fn database_connections_and_their_settings_come_back_exactly() {
    use ony_core::model::{default_port, DATABASE_PROTOCOLS};
    for protocol in DATABASE_PROTOCOLS {
        let mut doc = empty();
        let folder = doc.insert(node(
            "dbs",
            true,
            &[("Type", "Container"), ("OnyDbTls", "prefer"), ("OnyDbTrustCert", "true"), ("OnyDbReadOnly", "true")],
        ));
        doc.place(folder, None, None);
        let n = doc.insert(node(
            "one",
            false,
            &[
                ("Protocol", protocol),
                ("Hostname", "db.example"),
                ("OnyDbName", "orders"),
                ("InheritOnyDbTls", "true"),
                ("InheritOnyDbTrustCert", "true"),
                ("InheritOnyDbReadOnly", "true"),
                ("InheritOnyDbName", "false"),
            ],
        ));
        doc.place(n, Some(folder), None);
        let text = ony_serializer::serialize(&doc, PASSWORD).unwrap();
        let back = ony_parser::parse(text.as_bytes(), PASSWORD).unwrap();
        assert_same_document(&doc, &back, protocol);
        let n = back.all_nodes().into_iter().find(|&c| back.get(c).unwrap().name() == "one").unwrap();
        assert_eq!(back.protocol_type(n), protocol);
        assert_eq!(back.db_name(n), "orders");
        assert_eq!(back.db_tls(n), "prefer", "inherited from the folder");
        assert!(back.db_trust_cert(n) && back.db_read_only(n));
        assert_eq!(default_port(protocol) == 0, protocol == "SQLite");

        // Without the attribute: required, but preferred for Oracle.
        let mut doc = empty();
        let bare = doc.insert(node("bare", false, &[("Protocol", protocol), ("InheritOnyDbTls", "false")]));
        doc.place(bare, None, None);
        assert_eq!(doc.db_tls(bare), if protocol == "Oracle" { "prefer" } else { "require" }, "{protocol}");
    }
}

/// An SMB connection and its settings come back exactly, through a folder that sets them;
/// encryption is required where nothing says otherwise.
#[test]
fn smb_connections_and_their_settings_come_back_exactly() {
    let mut doc = empty();
    let folder =
        doc.insert(node("nas", true, &[("Type", "Container"), ("OnySmbEncrypt", "prefer"), ("OnySmbShare", "Media")]));
    doc.place(folder, None, None);
    let n = doc.insert(node(
        "films",
        false,
        &[
            ("Protocol", "SMB"),
            ("Hostname", "nas.example.test"),
            ("Domain", "CORP"),
            ("OnySmbFolder", "Films/2026"),
            ("InheritOnySmbShare", "true"),
            ("InheritOnySmbEncrypt", "true"),
            ("InheritOnySmbFolder", "false"),
        ],
    ));
    doc.place(n, Some(folder), None);
    for (what, back) in [
        ("ony", ony_parser::parse(ony_serializer::serialize(&doc, PASSWORD).unwrap().as_bytes(), PASSWORD).unwrap()),
        (
            "confCons",
            parser::parse(ony_core::serializer::serialize(&doc, PASSWORD).unwrap().as_bytes(), PASSWORD).unwrap(),
        ),
    ] {
        let n = back.all_nodes().into_iter().find(|&c| back.get(c).unwrap().name() == "films").unwrap();
        assert_eq!(back.protocol_type(n), "SMB", "{what}");
        assert_eq!(
            (back.smb_share(n), back.smb_folder(n), back.smb_encrypt(n)),
            ("Media", "Films/2026", "prefer"),
            "{what}"
        );
        assert_eq!(back.port(n), 445, "{what}");
    }
    let mut doc = empty();
    let bare = doc.insert(node("bare", false, &[("Protocol", "SMB"), ("OnySmbEncrypt", "maybe")]));
    doc.place(bare, None, None);
    assert_eq!((doc.smb_encrypt(bare), doc.smb_share(bare)), ("require", ""));
}

/// A database tab's queries are JSON with newlines, quotes, `<`, `&` and any script: they
/// come back as they were from Ony's format and from confCons.xml.
#[test]
fn saved_queries_come_back_as_they_were() {
    let value = r#"{"active":1,"tabs":[{"name":"Query 1","sql":"SELECT '<a & b>'\n  FROM \"t\"\r\n\tWHERE x = 'ş'"},{"name":"q.sql","sql":"","file":"/tmp/q.sql"}]}"#;
    let back = round_trip_value(ony_core::model::DB_QUERIES_ATTRIBUTE, value);
    assert_eq!(back.db_queries(back.roots()[0]), value);

    let mut doc = empty();
    let n = doc.insert(node("one", false, &[(ony_core::model::DB_QUERIES_ATTRIBUTE, value)]));
    doc.place(n, None, None);
    // A real line break, as well as the escaped ones JSON writes.
    let raw = "line one\nline \"two\" <&>\r\n\tthree";
    doc.get_mut(n).unwrap().set_attr("OnyDbQueries", raw);
    let xml = ony_core::serializer::serialize(&doc, PASSWORD).unwrap();
    let back = parser::parse(xml.as_bytes(), PASSWORD).unwrap();
    assert_eq!(back.db_queries(back.roots()[0]), raw);
    let text = ony_serializer::serialize(&doc, PASSWORD).unwrap();
    let back = ony_parser::parse(text.as_bytes(), PASSWORD).unwrap();
    assert_eq!(back.db_queries(back.roots()[0]), raw);
}

#[test]
fn a_revision_2_file_from_the_keepass_test_build_opens_and_is_written_as_revision_1() {
    // What a test build wrote: the database in the header, which releases before 0.1.1-beta
    // refuse. It moves onto the connection that reads from KeePass, and the header loses it.
    let yaml = format!(
        "{}passwordManagers:\n  KeePassXC: c2VhbGVk\nnodes:\n  - attributes:\n      Name: a\n  - attributes:\n      Name: b\n      ExternalCredentialProvider: KeePassXC\n",
        HEAD.replace("ony: 1", "ony: 2")
    );
    let doc = ony_parser::parse(yaml.as_bytes(), PASSWORD).expect("it opens");
    let attr = |i: usize| doc.get(doc.roots()[i]).unwrap().attr("OnyKeePass").map(str::to_owned);
    assert_eq!((attr(0), attr(1)), (None, Some("c2VhbGVk".to_owned())));
    let saved = ony_serializer::serialize(&doc, PASSWORD).unwrap();
    assert!(saved.contains("\nony: 1\n") && !saved.contains("passwordManagers"), "{saved}");
    // With no connection reading from KeePass yet, the first top-level node keeps it.
    let none = yaml.replace("      ExternalCredentialProvider: KeePassXC\n", "");
    let doc = ony_parser::parse(none.as_bytes(), PASSWORD).unwrap();
    assert_eq!(doc.get(doc.roots()[0]).unwrap().attr("OnyKeePass"), Some("c2VhbGVk"));
}

#[test]
fn terminal_sound_is_kept_through_a_save() {
    let back = round_trip_value("OnyTermSound", "off");
    let n = back.find_by_id("id-one").expect("the node");
    assert_eq!(back.get(n).unwrap().attr("OnyTermSound"), Some("off"));
    assert!(back.term_sound_off(n));
}
