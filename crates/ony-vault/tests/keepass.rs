// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Reading KeePass databases: those KeePassXC wrote (tests/fixtures), and those the tests
//! write themselves.

use std::path::{Path, PathBuf};

use ony_vault::keepass::{self, Details, Error};
use ony_vault::Secret;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn details(database: &Path, password: &str, key_file: Option<&Path>) -> Details {
    Details {
        database: database.display().to_string(),
        key_file: key_file.map(|k| k.display().to_string()),
        password: Secret::new(password.into()),
    }
}

#[test]
fn a_database_keepassxc_wrote_lists_its_entries_and_gives_their_logins() {
    let db = keepass::open(&details(&fixture("servers.kdbx"), "ony-fixture", None)).unwrap();
    let entries = db.entries();
    let shown: Vec<(&str, &str, &str, String)> =
        entries.iter().map(|e| (e.title.as_str(), e.username.as_str(), e.url.as_str(), e.group.join("/"))).collect();
    assert_eq!(
        shown,
        vec![("Box", "admin", "", String::new()), ("web-01", "ops", "ssh://web-01.example.test", "Servers/Web".into()),],
        "by title, the recycle bin left out"
    );
    let web = &entries[1];
    let (password, user) = db.login(&web.uuid).unwrap();
    assert_eq!((password.as_str(), user.as_str()), ("web-01-secret", "ops"));
    // The uuid as KeePassXC shows it reads the same.
    let dashed = format!(
        "{}-{}-{}-{}-{}",
        &web.uuid[..8],
        &web.uuid[8..12],
        &web.uuid[12..16],
        &web.uuid[16..20],
        &web.uuid[20..]
    );
    assert_eq!(db.login(&dashed.to_uppercase()).unwrap().0.as_str(), "web-01-secret");
    assert_eq!(db.login(&"0".repeat(32)).err(), Some(Error::NoEntry("0".repeat(32))));
}

#[test]
fn a_key_file_opens_the_database_with_the_password() {
    let keyed = fixture("keyed.kdbx");
    let db = keepass::open(&details(&keyed, "ony-fixture", Some(&fixture("servers.keyx")))).unwrap();
    let e = &db.entries()[0];
    assert_eq!(db.login(&e.uuid).unwrap().0.as_str(), "keyed-secret");
    assert_eq!(keepass::open(&details(&keyed, "ony-fixture", None)).err(), Some(Error::WrongKey));
    let missing_key = fixture("nothing.keyx");
    assert!(matches!(
        keepass::open(&details(&keyed, "ony-fixture", Some(&missing_key))).err(),
        Some(Error::KeyFile(..))
    ));
}

#[test]
fn what_does_not_open_says_why() {
    assert_eq!(keepass::open(&details(&fixture("servers.kdbx"), "wrong", None)).err(), Some(Error::WrongKey));
    let missing = fixture("missing.kdbx");
    assert_eq!(keepass::open(&details(&missing, "x", None)).err(), Some(Error::Missing(missing.display().to_string())));
    let not_one = fixture("README.md");
    assert!(matches!(keepass::open(&details(&not_one, "x", None)).err(), Some(Error::Format(..))));
}

#[test]
fn a_database_written_here_reads_back() {
    let dir = std::env::temp_dir().join(format!("ony-vault-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("written.kdbx");
    keepass::test_support::write(
        &path,
        "pw",
        &[
            ("aaaa0000aaaa0000aaaa0000aaaa0000", "", "Box", "admin", "box", "vnc://box.test"),
            ("bbbb0000bbbb0000bbbb0000bbbb0000", "Lab", "Spare", "", "spare", ""),
        ],
    );
    let db = keepass::open(&details(&path, "pw", None)).unwrap();
    let titles: Vec<String> = db.entries().into_iter().map(|e| format!("{} {}", e.title, e.group.join("/"))).collect();
    assert_eq!(titles, ["Box ", "Spare Lab"], "the recycle bin's Deleted left out");
    assert_eq!(db.login("bbbb0000bbbb0000bbbb0000bbbb0000").unwrap().0.as_str(), "spare");
    let _ = std::fs::remove_dir_all(&dir);
}
