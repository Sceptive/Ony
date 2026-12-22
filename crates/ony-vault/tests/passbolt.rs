// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Passbolt vaults as Passbolt encrypts them: tests/fixtures/passbolt holds what a Passbolt CE
//! server sent for an account with a resource of each kind Ony reads. See the README there.

use ony_vault::passbolt::{self, Details, Error, Opened};
use ony_vault::Secret;
use serde_json::Value;

fn fixture(passphrase: &str) -> Result<Opened, Error> {
    let dir = format!("{}/tests/fixtures/passbolt", env!("CARGO_MANIFEST_DIR"));
    let vault: Value = serde_json::from_str(&std::fs::read_to_string(format!("{dir}/vault.json")).unwrap()).unwrap();
    let details = Details {
        server: "https://127.0.0.1:55444".into(),
        private_key: Secret::new(std::fs::read_to_string(format!("{dir}/private.asc")).unwrap()),
        passphrase: Secret::new(passphrase.into()),
    };
    Opened::read(&details, &vault["resources"], &vault["folders"], &vault["metadata_keys"])
}

/// Each resource's password is its name followed by "-secret", except The box's.
fn check_logins(vault: &Opened) {
    for e in vault.entries() {
        let (password, user) = vault.login(&e.id).unwrap();
        let expected = if e.title == "The box" { "box-secret".to_owned() } else { format!("{}-secret", e.title) };
        assert_eq!((password.as_str(), user.as_str()), (expected.as_str(), e.username.as_str()));
    }
}

fn found(vault: &Opened) -> Vec<(String, String, String, Vec<String>)> {
    vault.entries().into_iter().map(|e| (e.title, e.username, e.url, e.group)).collect()
}

fn s(x: &str) -> String {
    x.to_owned()
}

#[test]
fn a_vault_opens_with_both_formats_and_both_kinds_of_metadata_key() {
    let vault = fixture("ony-fixture").unwrap();
    assert_eq!(
        found(&vault),
        [
            // v5, its metadata for the person's key, made by Passbolt's command line client.
            (s("cli-01"), s("root"), s("https://cli-01.example.test"), vec![]),
            // v5, for the person's key.
            (s("db-01"), s("dba"), s("https://db-01.example.test"), vec![]),
            // v5, for the organization's shared metadata key.
            (s("mail-01"), s("postmaster"), s("https://mail.example.test"), vec![]),
            // v4, the password alone.
            (s("The box"), s("admin"), s(""), vec![]),
            // v4, the password with a description, in a folder.
            (s("web-01"), s("ops"), s("ssh://web-01.example.test"), vec![s("Servers")]),
        ]
    );
    check_logins(&vault);
    assert!(matches!(vault.login("00000000-0000-4000-8000-000000000000"), Err(Error::NoEntry(_))));
}

#[test]
fn a_wrong_passphrase_says_so() {
    assert_eq!(fixture("not-it").err(), Some(Error::WrongPassphrase));
}

/// Against a Passbolt server, when `ONY_TEST_PASSBOLT` is "<server> <folder>" as
/// scripts/passbolt-test-server.sh prints it; skipped otherwise.
#[test]
fn a_server_is_signed_in_to_with_the_key() {
    let Ok(setting) = std::env::var("ONY_TEST_PASSBOLT") else { return };
    let mut parts = setting.split_whitespace();
    let (server, dir) = (parts.next().unwrap(), std::path::PathBuf::from(parts.next().unwrap()));
    passbolt::trust_only(Some(std::fs::read(dir.join("certs/certificate.crt")).unwrap()));
    let details = Details {
        server: server.to_owned(),
        private_key: Secret::new(std::fs::read_to_string(dir.join("private.asc")).unwrap()),
        passphrase: Secret::new(std::fs::read_to_string(dir.join("pw")).unwrap().trim().to_owned()),
    };
    let vault = passbolt::open(&details, &|| false).unwrap();
    // What scripts/passbolt-test-account.py made, and what else was added since.
    let titles: Vec<String> = vault.entries().into_iter().map(|e| e.title).collect();
    for t in ["db-01", "mail-01", "The box", "web-01"] {
        assert!(titles.iter().any(|x| x == t), "{t} in {titles:?}");
    }
    let web = vault.entries().into_iter().find(|e| e.title == "web-01").unwrap();
    assert_eq!(web.group, [s("Servers")]);
    check_logins(&vault);

    let wrong = Details { passphrase: Secret::new("not-it".into()), ..details.clone() };
    assert_eq!(passbolt::open(&wrong, &|| false).err(), Some(Error::WrongPassphrase));
    // The server's certificate is checked: with the system's roots it is refused.
    passbolt::trust_only(None);
    assert!(matches!(passbolt::open(&details, &|| false), Err(Error::Unreachable(_))));
}
