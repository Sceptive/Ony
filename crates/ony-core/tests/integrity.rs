// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Argon2id file keys and the signature that catches a file changed without its password
//! (docs/ONY_SEC_PLAN.md, S1 and S2).

use ony_core::crypto::{Scheme, PROTECTED_MARKER, SIGNED_MARKER};
use ony_core::document::Integrity;
use ony_core::keys::{self, Argon2Params, Kdf, KeySpec, Keys};
use ony_core::model::make_connection;
use ony_core::{Document, Opened, ReadOnlyReason};

const PASSWORD: &str = "correct horse 42";
const KEY_SALT: [u8; 16] = [200, 201, 202, 203, 204, 205, 206, 207, 208, 209, 210, 211, 212, 213, 214, 215];

fn ready(opened: Opened) -> Document {
    match opened {
        Opened::Ready(d) => d,
        Opened::NeedsPassword(c) => panic!("asked for a password: {c:?}"),
    }
}

fn argon_spec() -> KeySpec {
    KeySpec { scheme: Scheme::AesGcm, kdf: Kdf::DEFAULT, iterations: 1000, key_salt: Some(KEY_SALT) }
}

/// The vectors come from Python's `cryptography` (Argon2id, HMAC-SHA256, AESGCM with a 16-byte
/// nonce), so the derivation is checked against a second implementation.
#[test]
fn keys_match_an_independent_implementation() {
    let fk = keys::argon2id(PASSWORD, &KEY_SALT, Argon2Params::DEFAULT).unwrap();
    let hex: String = fk.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, "ec3894cc8259337f43256015a11b0334a19892d505e93a4e8bba09dfa9233edc");

    let keys = Keys::derive(&argon_spec(), PASSWORD).unwrap();
    let salt: [u8; 16] = std::array::from_fn(|i| i as u8);
    let nonce: Vec<u8> = (50..66).collect();
    let blob = "AAECAwQFBgcICQoLDA0ODzIzNDU2Nzg5Ojs8PT4/QEFvvZ3L1UCD4E77wkc0KPkyZeOuRqHk";
    assert_eq!(keys.seal_with("s3cret", &salt, &nonce).as_deref(), Some(blob));
    assert_eq!(keys.open(blob).as_deref(), Some("s3cret"));
    assert_eq!(keys.sign(b"ony: 1\nhello\n").as_deref(), Some("pr2xUCrNz2NoMDuKRV8G+hIKDmpKIPqwBYJfiAYHIY0="));

    let pbkdf2 = Keys::derive(&KeySpec { kdf: Kdf::Pbkdf2Sha1, ..argon_spec() }, PASSWORD).unwrap();
    assert_eq!(pbkdf2.sign(b"ony: 1\nhello\n").as_deref(), Some("Ti9393hKalGNlo6bNaRqPqxSz2ME5WjwmJ6F8ZQ9D5Q="));
    assert!(pbkdf2.open(blob).is_none(), "a value sealed with one derivation does not open with the other");
}

#[test]
fn argon2_costs_are_held_to_a_range() {
    assert_eq!(Argon2Params::parse("m=65536,t=3,p=1"), Some(Argon2Params::DEFAULT));
    assert_eq!(Argon2Params::parse(" p=1, t=3 ,m=65536 "), Some(Argon2Params::DEFAULT));
    assert_eq!(Argon2Params::DEFAULT.to_string(), "m=65536,t=3,p=1");
    for bad in ["", "m=65536,t=3", "m=65536,t=3,p=1,x=2", "m=1,m=2,t=3,p=1", "m=-1,t=3,p=1", "m=a,t=3,p=1"] {
        assert_eq!(Argon2Params::parse(bad), None, "{bad}");
    }
    for params in [
        Argon2Params { m_kib: 1024, t: 3, p: 1 },
        Argon2Params { m_kib: 4 * 1024 * 1024, t: 3, p: 1 },
        Argon2Params { m_kib: 65536, t: 0, p: 1 },
        Argon2Params { m_kib: 65536, t: 11, p: 1 },
        Argon2Params { m_kib: 65536, t: 3, p: 9 },
    ] {
        assert!(!params.allowed(), "{params}");
        assert!(keys::argon2id(PASSWORD, &KEY_SALT, params).is_none());
        let spec = KeySpec { kdf: Kdf::Argon2id(params), ..argon_spec() };
        assert!(Keys::derive(&spec, PASSWORD).is_none());
    }
    // An Argon2id file without its salt has no key.
    assert!(Keys::derive(&KeySpec { key_salt: None, ..argon_spec() }, PASSWORD).is_none());
}

/// A new file with one stored password, and its saved text.
fn signed_file() -> (Document, String, String) {
    let mut doc = Document::new_empty_with(PASSWORD).unwrap();
    let sealed = doc.encrypt_secret("s3cret").unwrap();
    let mut c = make_connection("box", "SSH2", "192.0.2.40");
    c.set_attr("Password", sealed);
    let cons = doc.cons_mut().unwrap();
    let id = cons.insert(c);
    cons.place(id, None, None);
    let text = doc.save().unwrap();
    (doc, PASSWORD.to_owned(), text)
}

fn secret(doc: &Document) -> Option<String> {
    let cons = doc.cons();
    doc.decrypt_secret(cons.encrypted_password(cons.roots()[0]))
}

#[test]
fn a_new_file_is_argon2id_and_signed() {
    let (_, password, text) = signed_file();
    assert!(text.contains("\nkdf: argon2id\nkdfParameters: m=65536,t=3,p=1\nkeySalt: "), "{text}");
    let last = text.lines().last().unwrap();
    assert!(last.starts_with("integrity: "), "the signature is the last line: {last}");
    let back = ready(Document::open(text.as_bytes(), Some(&password)).unwrap());
    assert_eq!(back.integrity(), Integrity::Verified);
    assert_eq!(back.read_only(), None);
    assert_eq!(back.kdf(), Kdf::DEFAULT);
    assert_eq!(secret(&back).as_deref(), Some("s3cret"));
    // Saving again: signed again, and opens the same.
    let again = back.save().unwrap();
    assert_eq!(ready(Document::open(again.as_bytes(), Some(&password)).unwrap()).integrity(), Integrity::Verified);
}

#[test]
fn any_change_without_the_password_is_caught() {
    let (_, password, text) = signed_file();
    let tampered = |t: String| {
        let doc = ready(Document::open(t.as_bytes(), Some(&password)).unwrap());
        assert_eq!(doc.integrity(), Integrity::Tampered, "{t}");
        assert_eq!(doc.read_only(), Some(ReadOnlyReason::Tampered));
        assert!(doc.save().is_err(), "a tampered file is not saved over");
        doc
    };
    // The host a stored password would be sent to.
    let doc = tampered(text.replace("192.0.2.40", "198.51.100.7"));
    assert_eq!(secret(&doc).as_deref(), Some("s3cret"), "it still opens, read-only, to be looked at");
    // A header value.
    tampered(text.replace("confVersion: ", "confVersion:  "));
    // The signature itself.
    let sig = text.lines().last().unwrap().to_owned();
    let mut flipped = sig.clone().into_bytes();
    let i = flipped.len() - 3;
    flipped[i] = if flipped[i] == b'A' { b'B' } else { b'A' };
    tampered(text.replace(&sig, std::str::from_utf8(&flipped).unwrap()));
    // The line removed: the marker, which only the password makes, says it was there.
    tampered(text.replace(&format!("{sig}\n"), ""));
    // A line added after it.
    tampered(format!("{text}# hello\n"));
}

#[test]
fn a_tampered_file_can_be_accepted_as_it_is() {
    let (_, password, text) = signed_file();
    let changed = text.replace("192.0.2.40", "198.51.100.7");
    let mut doc = ready(Document::open(changed.as_bytes(), Some(&password)).unwrap());
    assert!(doc.change_scheme(Scheme::ChaCha20Poly1305).is_err(), "nothing is re-sealed before it is accepted");
    doc.accept_as_is().unwrap();
    assert_eq!(doc.read_only(), None);
    let saved = doc.save().unwrap();
    let back = ready(Document::open(saved.as_bytes(), Some(&password)).unwrap());
    assert_eq!(back.integrity(), Integrity::Verified);
    assert!(saved.contains("198.51.100.7"));
}

#[test]
fn an_unsigned_file_opens_and_is_signed_from_its_next_save() {
    // A .ony as Ony wrote it before signing: PBKDF2, no keySalt, no integrity line, the old marker.
    let mut cons = ony_core::ConfCons::new(
        "AES",
        "GCM",
        1000,
        false,
        ony_core::crypto::make_protected(PASSWORD, 1000).unwrap(),
        "2.6",
    );
    let mut c = make_connection("box", "SSH2", "192.0.2.40");
    c.set_attr("Password", ony_core::crypto::encrypt("s3cret", PASSWORD, 1000).unwrap());
    let id = cons.insert(c);
    cons.place(id, None, None);
    let old = ony_core::ony_serializer::serialize(&cons, PASSWORD).unwrap();
    assert!(!old.contains("integrity") && !old.contains("keySalt"));

    let doc = ready(Document::open(old.as_bytes(), Some(PASSWORD)).unwrap());
    assert_eq!(doc.integrity(), Integrity::Unsigned);
    assert_eq!(doc.read_only(), None);
    assert_eq!(doc.kdf(), Kdf::Pbkdf2Sha1, "how its keys are made does not change by itself");
    assert_eq!(secret(&doc).as_deref(), Some("s3cret"));
    let saved = doc.save().unwrap();
    assert!(saved.contains("keySalt: ") && saved.lines().last().unwrap().starts_with("integrity: "));
    let back = ready(Document::open(saved.as_bytes(), Some(PASSWORD)).unwrap());
    assert_eq!(back.integrity(), Integrity::Verified);
    assert_eq!(secret(&back).as_deref(), Some("s3cret"));
    let keys = Keys::derive(&back.cons().key_spec(), PASSWORD).unwrap();
    assert_eq!(keys.open(&back.cons().protected).as_deref(), Some(SIGNED_MARKER));
    // Stripping the new line now is caught, which it was not before.
    let stripped: String = saved.lines().filter(|l| !l.starts_with("integrity: ")).map(|l| format!("{l}\n")).collect();
    assert_eq!(ready(Document::open(stripped.as_bytes(), Some(PASSWORD)).unwrap()).integrity(), Integrity::Tampered);
    // And the old marker is what the unsigned file had.
    assert_eq!(ony_core::crypto::decrypt(&cons.protected, PASSWORD, 1000).as_deref(), Some(PROTECTED_MARKER));
}

#[test]
fn moving_between_pbkdf2_and_argon2id_keeps_every_secret() {
    let (mut doc, password, _) = signed_file();
    for (scheme, kdf) in [
        (Scheme::AesGcm, Kdf::Pbkdf2Sha1),
        (Scheme::ChaCha20Poly1305, Kdf::Pbkdf2Sha1),
        (Scheme::ChaCha20Poly1305, Kdf::DEFAULT),
        (Scheme::AesGcm, Kdf::DEFAULT),
    ] {
        assert!(doc.change_encryption(scheme, kdf).unwrap().is_empty(), "{scheme:?} {kdf:?}");
        assert_eq!((doc.scheme(), doc.kdf()), (scheme, kdf));
        let saved = doc.save().unwrap();
        assert_eq!(saved.contains("kdf: argon2id"), kdf != Kdf::Pbkdf2Sha1);
        let back = ready(Document::open(saved.as_bytes(), Some(&password)).unwrap());
        assert_eq!(back.integrity(), Integrity::Verified, "{scheme:?} {kdf:?}");
        assert_eq!((back.scheme(), back.kdf()), (scheme, kdf));
        assert_eq!(secret(&back).as_deref(), Some("s3cret"));
        assert!(matches!(
            Document::open(saved.as_bytes(), Some("wrong password 1")).unwrap(),
            Opened::NeedsPassword(_)
        ));
    }
    // A new master password keeps the derivation and stays signed.
    doc.protect_with_chosen("a much better password 7").unwrap();
    assert_eq!(doc.kdf(), Kdf::DEFAULT);
    let saved = doc.save().unwrap();
    let back = ready(Document::open(saved.as_bytes(), Some("a much better password 7")).unwrap());
    assert_eq!(back.integrity(), Integrity::Verified);
    assert_eq!(secret(&back).as_deref(), Some("s3cret"));
}

#[test]
fn whole_file_encryption_with_argon2id() {
    let (mut doc, password, _) = signed_file();
    doc.cons_mut().unwrap().full_file_encryption = true;
    let saved = doc.save().unwrap();
    assert!(!saved.contains("192.0.2.40"));
    match Document::open(saved.as_bytes(), None).unwrap() {
        Opened::NeedsPassword(check) => {
            assert!(check.accepts(&password));
            assert!(!check.accepts("wrong password 1"));
        }
        Opened::Ready(_) => panic!("opened without its password"),
    }
    let back = ready(Document::open(saved.as_bytes(), Some(&password)).unwrap());
    assert_eq!(back.integrity(), Integrity::Verified);
    assert_eq!(secret(&back).as_deref(), Some("s3cret"));
}

#[test]
fn a_header_with_unusable_key_settings_is_refused_by_name() {
    let (_, password, text) = signed_file();
    let cases = [
        (text.replace("kdfParameters: m=65536,t=3,p=1", "kdfParameters: m=4194304,t=3,p=1"), "costs"),
        (text.replace("kdfParameters: m=65536,t=3,p=1\n", ""), "kdfParameters"),
        (text.replace("kdf: argon2id", "kdf: scrypt"), "scrypt"),
        (text.lines().filter(|l| !l.starts_with("keySalt: ")).map(|l| format!("{l}\n")).collect(), "keySalt"),
    ];
    for (bad, word) in cases {
        let e = Document::open(bad.as_bytes(), Some(&password)).unwrap_err().to_string();
        assert!(e.contains(word), "{word}: {e}");
    }
}

#[test]
fn the_signature_is_the_last_line_only() {
    assert_eq!(keys::split_signature(b"a: 1\nintegrity: abc\n"), (&b"a: 1\n"[..], Some("abc")));
    assert_eq!(keys::split_signature(b"a: 1\nintegrity: abc"), (&b"a: 1\n"[..], Some("abc")));
    assert_eq!(keys::split_signature(b"a: 1\nintegrity: abc\n\n"), (&b"a: 1\n"[..], Some("abc")));
    assert_eq!(keys::split_signature(b"integrity: abc\na: 1\n").1, None);
    assert_eq!(keys::split_signature(b"a: 1\n").1, None);
    assert_eq!(keys::split_signature(b"").1, None);
}
