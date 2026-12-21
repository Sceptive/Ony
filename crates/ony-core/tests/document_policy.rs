// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The master-password rules (plan: "Master password: always random", compatibility C7).

mod common;

use common::{fixture, fixture_names, legacy_encrypt};
use ony_core::crypto::{self, DEFAULT_PASSWORD, PROTECTED_MARKER};
use ony_core::master_password::{self, PolicyError, ALPHABET, GENERATED_LENGTH};
use ony_core::model::make_connection;
use ony_core::{format, Document, Format, Opened, PasswordCheck, ReadOnlyReason, SaveError};

fn ready(opened: Opened) -> Document {
    match opened {
        Opened::Ready(d) => d,
        Opened::NeedsPassword(c) => panic!("asked for a password: {c:?}"),
    }
}

#[test]
fn a_new_file_gets_a_random_password_and_never_the_builtin_one() {
    let (doc, password) = Document::new_empty().unwrap();
    assert_eq!(password.len(), GENERATED_LENGTH);
    assert!(password.bytes().all(|b| ALPHABET.contains(&b)));
    assert_ne!(password, DEFAULT_PASSWORD);
    let saved = doc.save().unwrap();
    assert_eq!(Format::detect(saved.as_bytes()), Format::Ony, "a save is Ony's own format");
    let back = format::read(saved.as_bytes(), DEFAULT_PASSWORD).unwrap();
    assert!(!back.accepts_master_password(DEFAULT_PASSWORD));
    assert!(back.accepts_master_password(&password));
    // Argon2id and signed: see tests/integrity.rs.
    let keys = ony_core::keys::Keys::derive(&back.key_spec(), &password).unwrap();
    assert_eq!(keys.open(&back.protected).as_deref(), Some(crypto::SIGNED_MARKER));
    assert_eq!(back.kdf, ony_core::keys::Kdf::DEFAULT);
    assert_eq!(back.conf_version, "2.6");
}

#[test]
fn generated_passwords_differ_and_use_the_whole_alphabet() {
    let mut seen = std::collections::HashSet::new();
    let mut letters = std::collections::HashSet::new();
    for _ in 0..200 {
        let p = master_password::generate().unwrap();
        letters.extend(p.bytes());
        assert!(seen.insert(p), "a generated password repeated");
    }
    assert_eq!(letters.len(), ALPHABET.len());
}

#[test]
fn grouping_is_for_display_only() {
    let p = master_password::generate().unwrap();
    let shown = master_password::grouped(&p);
    assert_eq!(shown.len(), GENERATED_LENGTH + GENERATED_LENGTH / 4 - 1);
    assert_eq!(master_password::ungroup(&shown), p);
    assert_eq!(master_password::ungroup(&shown.replace('-', " ")), p);
}

#[test]
fn a_chosen_password_has_to_be_a_real_one() {
    assert_eq!(master_password::validate_chosen("mR3m"), Err(PolicyError::BuiltInPassword));
    assert_eq!(master_password::validate_chosen(" mR3m "), Err(PolicyError::BuiltInPassword));
    // Only the entropy counts: no length rule, no rule on the kinds of character.
    assert_eq!(master_password::validate_chosen("short1"), Err(PolicyError::TooWeak(31)));
    assert_eq!(master_password::validate_chosen("short-1"), Err(PolicyError::TooWeak(42)));
    assert_eq!(master_password::validate_chosen("onlyletterspassword"), Ok(()));
    assert_eq!(master_password::validate_chosen("Ab1$xY9!"), Err(PolicyError::TooWeak(52)));
    // The 64-bit line: 19 digits are 10^19, 63.1 bits; 20 are 66.4.
    assert_eq!(master_password::validate_chosen("1234567890123456789"), Err(PolicyError::TooWeak(63)));
    assert_eq!(master_password::validate_chosen("12345678901234567890"), Ok(()));
    assert_eq!(master_password::validate_chosen("correct horse 42"), Ok(()));
}

/// The values Forgiva Integrator's Entropy.java gives for the same passwords.
#[test]
fn entropy_is_computed_as_forgiva_integrator_does() {
    use master_password::entropy_bits;
    assert_eq!(entropy_bits(""), 0);
    assert_eq!(entropy_bits("aaaa"), 18); // 26^4: 18.8
    assert_eq!(entropy_bits("mR3m"), 23); // 62^4: 23.8
    assert_eq!(entropy_bits("short-1"), 42); // (10+26+32)^7: 42.6
    assert_eq!(entropy_bits("Ab1$xY9!"), 52); // 94^8: 52.4
    assert_eq!(entropy_bits("123456789012"), 39); // 10^12: 39.86
    assert_eq!(entropy_bits("a b"), 14); // (26+1)^3: 14.3
    assert_eq!(entropy_bits("\t\t"), 0); // pool 1
    assert_eq!(entropy_bits("日本"), 0); // letters with no case: "other", pool 1
    assert_eq!(entropy_bits(&"Aa1!".repeat(200)), u32::MAX); // 94^800 overflows, as in Java
    assert!(entropy_bits(&master_password::generate().unwrap()) >= master_password::MIN_ENTROPY_BITS);
}

/// Every fixture sealed with the built-in password opens read-only and refuses to save.
#[test]
fn builtin_password_files_open_read_only() {
    for name in fixture_names() {
        let data = fixture(&name);
        let mut doc = ready(Document::open(&data, None).unwrap());
        assert_eq!(doc.read_only(), Some(ReadOnlyReason::BuiltInPassword), "{name}");
        assert_eq!(doc.save(), Err(SaveError::ReadOnly(ReadOnlyReason::BuiltInPassword)), "{name}");
        assert!(doc.cons_mut().is_err(), "{name}");
        assert!(doc.encrypt_secret("x").is_err(), "{name}");
        // Connecting still works: the stored passwords open.
        let cons = doc.cons();
        for n in cons.all_nodes() {
            let sealed = cons.encrypted_password(n);
            assert!(doc.decrypt_secret(sealed).is_some(), "{name}: {}", cons.get(n).unwrap().name());
        }
    }
}

/// Protecting moves every secret to a new random password; the saved file no longer opens
/// with the built-in one and every secret reads back.
#[test]
fn protecting_a_builtin_file_reseals_everything() {
    for name in fixture_names() {
        let data = fixture(&name);
        let before = ready(Document::open(&data, None).unwrap());
        let secrets: Vec<(String, String, String)> = secrets_of(&before);
        let mut doc = before;
        let (password, unreadable) = doc.protect_with_generated().unwrap();
        assert!(unreadable.is_empty(), "{name}");
        assert_eq!(doc.read_only(), None);
        let saved = doc.save().unwrap();

        // Not with the built-in password, not even as a whole-file blob.
        assert!(matches!(Document::open(saved.as_bytes(), None).unwrap(), Opened::NeedsPassword(_)), "{name}");
        let back = ready(Document::open(saved.as_bytes(), Some(&password)).unwrap());
        assert_eq!(back.read_only(), None);
        assert!(!back.cons().uses_legacy_encryption(), "{name}");
        assert_eq!(secrets_of(&back), secrets, "{name}");
    }
}

/// (node id, attribute, plain text) for every stored secret.
fn secrets_of(doc: &Document) -> Vec<(String, String, String)> {
    let cons = doc.cons();
    let mut out = Vec::new();
    for n in cons.all_nodes() {
        let node = cons.get(n).unwrap();
        for key in ony_core::secrets::ENCRYPTED_ATTRIBUTES {
            if let Some(sealed) = node.attr(key).filter(|v| !v.is_empty()) {
                out.push((node.id().to_owned(), key.to_owned(), doc.decrypt_secret(sealed).unwrap()));
            }
        }
    }
    out
}

#[test]
fn a_custom_password_file_asks_for_it_then_opens_editable() {
    let (mut doc, password) = Document::new_empty().unwrap();
    let sealed = doc.encrypt_secret("s3cret").unwrap();
    let mut c = make_connection("box", "SSH2", "192.0.2.40");
    c.set_attr("Password", sealed);
    let cons = doc.cons_mut().unwrap();
    let id = cons.insert(c);
    cons.place(id, None, None);
    let saved = doc.save().unwrap();

    let check = match Document::open(saved.as_bytes(), None).unwrap() {
        Opened::NeedsPassword(check) => check,
        Opened::Ready(_) => panic!("opened without its password"),
    };
    assert!(matches!(check, PasswordCheck::Sealed { .. }));
    assert!(check.accepts(&password));
    assert!(!check.accepts(DEFAULT_PASSWORD));
    assert!(matches!(Document::open(saved.as_bytes(), Some("wrong password 1")).unwrap(), Opened::NeedsPassword(_)));
    let back = ready(Document::open(saved.as_bytes(), Some(&password)).unwrap());
    let cons = back.cons();
    let node = cons.roots()[0];
    assert_eq!(back.decrypt_secret(cons.encrypted_password(node)).as_deref(), Some("s3cret"));
}

#[test]
fn a_chosen_password_is_checked_before_anything_changes() {
    let mut doc = ready(Document::open(&fixture("seed-2.6.xml"), None).unwrap());
    assert!(doc.protect_with_chosen("mR3m").is_err());
    assert!(doc.protect_with_chosen("tooshort").is_err());
    assert_eq!(doc.read_only(), Some(ReadOnlyReason::BuiltInPassword));
    doc.protect_with_chosen("a much better password 7").unwrap();
    let saved = doc.save().unwrap();
    assert!(ready(Document::open(saved.as_bytes(), Some("a much better password 7")).unwrap()).read_only().is_none());
}

/// A whole-file encrypted mR3m file: read-only, and protecting it keeps it encrypted as a whole.
#[test]
fn whole_file_encryption_is_kept_when_protecting() {
    let mut doc = ready(Document::open(&fixture("seed-2.6-fullfile.xml"), None).unwrap());
    assert!(doc.cons().full_file_encryption);
    let (password, _) = doc.protect_with_generated().unwrap();
    let saved = doc.save().unwrap();
    assert!(saved.contains("fullFileEncryption: true"));
    assert!(!saved.contains("host-a"));
    assert!(matches!(
        Document::open(saved.as_bytes(), None).unwrap(),
        Opened::NeedsPassword(PasswordCheck::Sealed { .. })
    ));
    let back = ready(Document::open(saved.as_bytes(), Some(&password)).unwrap());
    assert_eq!(back.cons().all_nodes().len(), 4);
}

/// A 1.75 file with a password of its own: asked for, then moved to AES-GCM in memory.
#[test]
fn a_legacy_file_with_its_own_password_is_upgraded_on_open() {
    let pw = "legacy password 9";
    let xml = format!(
        r#"<?xml version="1.0" encoding="utf-8"?><Connections Protected="{}" ConfVersion="2.5"><Node Name="a" Type="Connection" Id="a1" Password="{}" Hostname="h" Protocol="SSH2" /></Connections>"#,
        legacy_encrypt(PROTECTED_MARKER, pw),
        legacy_encrypt("p", pw)
    );
    match Document::open(xml.as_bytes(), None).unwrap() {
        Opened::NeedsPassword(check) => {
            assert!(matches!(check, PasswordCheck::LegacySealed { .. }));
            assert!(check.accepts(pw));
        }
        Opened::Ready(_) => panic!("opened without its password"),
    }
    let doc = ready(Document::open(xml.as_bytes(), Some(pw)).unwrap());
    assert!(!doc.cons().uses_legacy_encryption());
    let saved = doc.save().unwrap();
    // The upgrade sets ConfVersion 2.6 itself; nothing in the writer fills it in.
    assert!(saved.contains("confVersion: 2.6"), "{saved}");
    let back = ready(Document::open(saved.as_bytes(), Some(pw)).unwrap());
    let n = back.cons().roots()[0];
    assert_eq!(back.decrypt_secret(back.cons().encrypted_password(n)).as_deref(), Some("p"));
}

/// A new file sealed with the password the person settled on, which has to pass the rules.
#[test]
fn a_new_file_takes_the_password_settled_on() {
    use ony_core::document::ProtectError;
    assert!(matches!(Document::new_empty_with("mR3m"), Err(ProtectError::Policy(PolicyError::BuiltInPassword))));
    assert!(matches!(Document::new_empty_with("abc123"), Err(ProtectError::Policy(PolicyError::TooWeak(31)))));
    let doc = Document::new_empty_with("my own pass 2026").unwrap();
    assert_eq!(doc.master_password(), "my own pass 2026");
    let text = doc.save().unwrap();
    assert!(matches!(Document::open(text.as_bytes(), Some("my own pass 2026")), Ok(Opened::Ready(_))));
    // Neither the built-in password nor none opens it.
    assert!(matches!(Document::open(text.as_bytes(), None), Ok(Opened::NeedsPassword(_))));
    assert!(matches!(Document::open(text.as_bytes(), Some("mR3m")), Ok(Opened::NeedsPassword(_))));
}

/// Ony writes its own format and has no way to write the other one. Not a rule a caller could
/// forget: `Document` holds no path to `serializer::serialize` at all.
#[test]
fn a_save_is_always_onys_own_format() {
    for name in fixture_names() {
        let Ok(Opened::Ready(mut doc)) = Document::open(&fixture(&name), None) else { continue };
        let (_password, _) = doc.protect_with_generated().unwrap();
        let saved = doc.save().unwrap();
        assert_eq!(Format::detect(saved.as_bytes()), Format::Ony, "{name} saved as XML");
        assert!(!saved.contains("<mrng:Connections"), "{name}");
    }
}

/// Where a document came from, which decides what the app tells the person and where a
/// converted file goes. It is provenance and never a save target.
#[test]
fn a_document_remembers_the_format_it_was_read_from() {
    let xml = ready(Document::open(&fixture("seed-2.6.xml"), None).unwrap());
    assert_eq!(xml.opened_as(), Format::Xml);

    let ony = ready(Document::open(&fixture("seed-2.6.ony"), Some("fixture password 1")).unwrap());
    assert_eq!(ony.opened_as(), Format::Ony);

    // A new file is Ony's own format from the start.
    let (fresh, _) = Document::new_empty().unwrap();
    assert_eq!(fresh.opened_as(), Format::Ony);

    // Saving an imported document and opening the save gives a document that knows it is .ony,
    // which is what stops a second conversion on the next open.
    let mut doc = ready(Document::open(&fixture("seed-2.6.xml"), None).unwrap());
    let (password, _) = doc.protect_with_generated().unwrap();
    let again = ready(Document::open(doc.save().unwrap().as_bytes(), Some(&password)).unwrap());
    assert_eq!(again.opened_as(), Format::Ony);
}

/// Both refusals come before any serialising, so a file that may not be written produces no
/// text to write by accident.
#[test]
fn the_refusals_still_come_first() {
    let built_in = ready(Document::open(&fixture("seed-2.6.xml"), None).unwrap());
    assert!(matches!(built_in.save(), Err(SaveError::ReadOnly(ReadOnlyReason::BuiltInPassword))));

    // A document with its own password that would still open with the built-in one.
    let mut doc = ready(Document::open(&fixture("seed-2.6.xml"), None).unwrap());
    doc.protect_with_generated().unwrap();
    assert!(doc.save().is_ok());
}

/// Ony opens its own format through the same door, so a .ony file gets every rule a
/// confCons.xml gets: the built-in password makes it read-only here too.
#[test]
fn a_ony_file_under_the_builtin_password_is_read_only() {
    let mut doc = Document::new_empty_with("a real master password").unwrap();
    let text = doc.save().unwrap();
    // Reseal it under the built-in password, which is what an mR3m file is.
    // An mR3m file is mRemoteNG's: PBKDF2, no file key.
    let cons = doc.cons_mut().unwrap();
    cons.kdf = ony_core::keys::Kdf::Pbkdf2Sha1;
    cons.key_salt = None;
    cons.protected = crypto::make_protected(DEFAULT_PASSWORD, cons.kdf_iterations).unwrap();
    let sealed = ony_core::ony_serializer::serialize(doc.cons(), DEFAULT_PASSWORD).unwrap();
    assert_eq!(Format::detect(text.as_bytes()), Format::Ony);
    match Document::open(sealed.as_bytes(), None).unwrap() {
        Opened::Ready(d) => assert_eq!(d.read_only(), Some(ReadOnlyReason::BuiltInPassword)),
        Opened::NeedsPassword(c) => panic!("asked for a password: {c:?}"),
    }
}

#[test]
fn a_password_managers_details_are_sealed_and_follow_the_file_through_password_changes() {
    let details = r#"{"id":"ony","key":"a key of Ony's"}"#;
    let mut doc = Document::new_empty_with("a master password long enough 1").unwrap();
    doc.set_password_manager("KeePassXC", Some(details)).unwrap();
    let saved = doc.save().unwrap();
    assert!(saved.contains("\nony: 2\n") && saved.contains("passwordManagers:"), "{saved}");
    assert!(!saved.contains("a key of Ony"), "kept in clear:\n{saved}");

    let mut back = ready(Document::open(saved.as_bytes(), Some("a master password long enough 1")).unwrap());
    assert_eq!(back.password_manager("KeePassXC").as_deref().map(String::as_str), Some(details));
    assert_eq!(back.password_manager("Bitwarden"), None);

    back.protect_with_chosen("another master password 2").unwrap();
    back.change_scheme(crypto::Scheme::ChaCha20Poly1305).unwrap();
    let saved = back.save().unwrap();
    let mut back = ready(Document::open(saved.as_bytes(), Some("another master password 2")).unwrap());
    assert_eq!(back.password_manager("KeePassXC").as_deref().map(String::as_str), Some(details));

    back.set_password_manager("KeePassXC", None).unwrap();
    let saved = back.save().unwrap();
    assert!(saved.contains("\nony: 1\n") && !saved.contains("passwordManagers"), "{saved}");
}
