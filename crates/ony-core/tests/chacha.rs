// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! ChaCha20-Poly1305, Ony's alternative to AES-GCM: the blob, a file sealed with it, and
//! moving a file between the two.

use ony_core::crypto::{self, Scheme, PROTECTED_MARKER, SIGNED_MARKER};
use ony_core::keys::{KeySpec, Keys};
use ony_core::model::make_connection;
use ony_core::{Document, Opened, PasswordCheck};

/// From Python's `cryptography` (PBKDF2-HMAC-SHA1 1,000 rounds, ChaCha20Poly1305, the salt as
/// AAD), so the layout is checked against a second implementation, not only against itself.
const VECTOR: &str = "AAECAwQFBgcICQoLDA0OD2RlZmdoaWprbG1ubwrT9bDtw+Axv04xK6zNtklm2LvqLUpW1nJwjdUIhbY=";
const VECTOR_PASSWORD: &str = "correct horse 42";

fn ready(opened: Opened) -> Document {
    match opened {
        Opened::Ready(d) => d,
        Opened::NeedsPassword(c) => panic!("asked for a password: {c:?}"),
    }
}

#[test]
fn the_blob_matches_an_independent_implementation() {
    let salt: [u8; 16] = std::array::from_fn(|i| i as u8);
    let nonce: [u8; 12] = std::array::from_fn(|i| 100 + i as u8);
    let sealed = crypto::encrypt_chacha_with(PROTECTED_MARKER, VECTOR_PASSWORD, 1000, &salt, &nonce).unwrap();
    assert_eq!(sealed, VECTOR);
    assert_eq!(
        crypto::decrypt_in(Scheme::ChaCha20Poly1305, VECTOR, VECTOR_PASSWORD, 1000).as_deref(),
        Some(PROTECTED_MARKER)
    );
    assert!(crypto::decrypt_in(Scheme::ChaCha20Poly1305, VECTOR, "correct horse 43", 1000).is_none());
    assert!(crypto::decrypt_in(Scheme::ChaCha20Poly1305, VECTOR, VECTOR_PASSWORD, 1001).is_none());
}

#[test]
fn one_scheme_does_not_open_the_other() {
    for (scheme, other) in [(Scheme::AesGcm, Scheme::ChaCha20Poly1305), (Scheme::ChaCha20Poly1305, Scheme::AesGcm)] {
        // Not "": a blob with no ciphertext is refused in both, as mRemoteNXT did; an empty
        // password is stored as an empty attribute, never sealed.
        for text in ["x", "a longer secret, with ünïcode 🔑"] {
            let sealed = crypto::encrypt_in(scheme, text, "pw one 1", 1000).unwrap();
            assert_eq!(crypto::decrypt_in(scheme, &sealed, "pw one 1", 1000).as_deref(), Some(text));
            assert!(crypto::decrypt_in(other, &sealed, "pw one 1", 1000).is_none(), "{scheme:?} opened as {other:?}");
        }
    }
    // Two seals of one value differ: fresh salt and nonce.
    let a = crypto::encrypt_in(Scheme::ChaCha20Poly1305, "same", "pw", 1000).unwrap();
    let b = crypto::encrypt_in(Scheme::ChaCha20Poly1305, "same", "pw", 1000).unwrap();
    assert_ne!(a, b);
}

#[test]
fn a_file_names_its_scheme_and_anything_else_is_aes() {
    assert_eq!(Scheme::of("ChaCha20", "Poly1305"), Scheme::ChaCha20Poly1305);
    assert_eq!(Scheme::of(" chacha20 ", "POLY1305"), Scheme::ChaCha20Poly1305);
    assert_eq!(Scheme::of("AES", "GCM"), Scheme::AesGcm);
    assert_eq!(Scheme::of("", ""), Scheme::AesGcm);
    assert_eq!(Scheme::of("Serpent", "GCM"), Scheme::AesGcm);
    assert_eq!(Scheme::of("ChaCha20", "GCM"), Scheme::AesGcm);
    for s in Scheme::ALL {
        assert_eq!(Scheme::of(s.engine(), s.mode()), s);
    }
}

/// A new file with one stored password, saved.
fn file_with_secret() -> (Document, String) {
    let (mut doc, password) = Document::new_empty().unwrap();
    let sealed = doc.encrypt_secret("s3cret").unwrap();
    let mut c = make_connection("box", "SSH2", "192.0.2.40");
    c.set_attr("Password", sealed);
    let cons = doc.cons_mut().unwrap();
    let id = cons.insert(c);
    cons.place(id, None, None);
    (doc, password)
}

fn secret(doc: &Document) -> Option<String> {
    let cons = doc.cons();
    doc.decrypt_secret(cons.encrypted_password(cons.roots()[0]))
}

#[test]
fn changing_the_scheme_reseals_everything_and_back() {
    let (mut doc, password) = file_with_secret();
    assert_eq!(doc.scheme(), Scheme::AesGcm);
    let before = doc.cons().encrypted_password(doc.cons().roots()[0]).to_owned();

    assert!(doc.change_scheme(Scheme::ChaCha20Poly1305).unwrap().is_empty());
    assert_eq!(doc.scheme(), Scheme::ChaCha20Poly1305);
    assert_eq!(doc.master_password(), password, "the master password stays");
    let sealed = doc.cons().encrypted_password(doc.cons().roots()[0]).to_owned();
    assert_ne!(sealed, before);
    let aes = Keys::derive(&KeySpec { scheme: Scheme::AesGcm, ..doc.cons().key_spec() }, &password).unwrap();
    assert!(aes.open(&sealed).is_none(), "no AES-GCM blob is left");
    assert_eq!(secret(&doc).as_deref(), Some("s3cret"));

    let saved = doc.save().unwrap();
    assert!(saved.contains("encryptionEngine: ChaCha20\n"), "{saved}");
    assert!(saved.contains("blockCipherMode: Poly1305\n"));
    let check = match Document::open(saved.as_bytes(), None).unwrap() {
        Opened::NeedsPassword(check) => check,
        Opened::Ready(_) => panic!("opened without its password"),
    };
    assert!(matches!(
        check,
        PasswordCheck::Sealed { spec: ony_core::keys::KeySpec { scheme: Scheme::ChaCha20Poly1305, .. }, .. }
    ));
    assert!(check.accepts(&password));
    assert!(!check.accepts("wrong password 1"));
    let mut back = ready(Document::open(saved.as_bytes(), Some(&password)).unwrap());
    assert_eq!(back.scheme(), Scheme::ChaCha20Poly1305);
    assert_eq!(secret(&back).as_deref(), Some("s3cret"));
    // A secret set afterwards is sealed in the file's scheme.
    let fresh = back.encrypt_secret("new one").unwrap();
    let keys = Keys::derive(&back.cons().key_spec(), &password).unwrap();
    assert_eq!(keys.scheme(), Scheme::ChaCha20Poly1305);
    assert_eq!(keys.open(&fresh).as_deref(), Some("new one"));

    // And back to AES-GCM, as mRemoteNG writes it.
    back.change_scheme(Scheme::AesGcm).unwrap();
    let saved = back.save().unwrap();
    assert!(saved.contains("encryptionEngine: AES\n") && saved.contains("blockCipherMode: GCM\n"));
    let again = ready(Document::open(saved.as_bytes(), Some(&password)).unwrap());
    let keys = Keys::derive(&again.cons().key_spec(), &password).unwrap();
    assert_eq!(keys.open(&again.cons().protected).as_deref(), Some(SIGNED_MARKER));
    assert_eq!(secret(&again).as_deref(), Some("s3cret"));
}

#[test]
fn a_new_master_password_keeps_the_scheme() {
    let (mut doc, _) = file_with_secret();
    doc.change_scheme(Scheme::ChaCha20Poly1305).unwrap();
    doc.protect_with_chosen("a much better password 7").unwrap();
    assert_eq!(doc.scheme(), Scheme::ChaCha20Poly1305);
    let saved = doc.save().unwrap();
    let back = ready(Document::open(saved.as_bytes(), Some("a much better password 7")).unwrap());
    assert_eq!(back.scheme(), Scheme::ChaCha20Poly1305);
    assert_eq!(secret(&back).as_deref(), Some("s3cret"));
}

#[test]
fn a_whole_file_sealed_with_chacha_opens_with_its_password_only() {
    let (mut doc, password) = file_with_secret();
    doc.cons_mut().unwrap().full_file_encryption = true;
    doc.change_scheme(Scheme::ChaCha20Poly1305).unwrap();
    let saved = doc.save().unwrap();
    assert!(saved.contains("fullFileEncryption: true"));
    assert!(!saved.contains("192.0.2.40"), "the nodes are sealed");
    assert!(matches!(
        Document::open(saved.as_bytes(), Some("wrong password 1")).unwrap(),
        Opened::NeedsPassword(PasswordCheck::Sealed {
            spec: ony_core::keys::KeySpec { scheme: Scheme::ChaCha20Poly1305, .. },
            ..
        })
    ));
    let back = ready(Document::open(saved.as_bytes(), Some(&password)).unwrap());
    assert_eq!(back.cons().all_nodes().len(), 1);
    assert_eq!(secret(&back).as_deref(), Some("s3cret"));
}
