// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Bitwarden vaults as its own client encrypts them: tests/fixtures/bitwarden holds what a
//! Vaultwarden server sent at sign-in and in the sync, for accounts whose items Bitwarden's
//! command line client (bw 2026.11.2) created. See the README there.

use ony_vault::bitwarden::{Error, Opened};
use serde_json::Value;

fn fixture(name: &str) -> (String, Value, Value) {
    let path = format!("{}/tests/fixtures/bitwarden/{name}.json", env!("CARGO_MANIFEST_DIR"));
    let v: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    (v["email"].as_str().unwrap().to_owned(), v["token"].clone(), v["sync"].clone())
}

const PASSWORD: &str = "ony-fixture";

#[test]
fn a_vault_bitwarden_encrypted_opens_with_its_folders_and_organizations() {
    let (email, token, sync) = fixture("pbkdf2");
    let vault = Opened::decrypt(&email, PASSWORD, &token, &sync).unwrap();
    let entries = vault.entries();
    // The note and the item in the trash are left out.
    let seen: Vec<(&str, &str, &str, Vec<String>)> =
        entries.iter().map(|e| (e.title.as_str(), e.username.as_str(), e.url.as_str(), e.group.clone())).collect();
    assert_eq!(
        seen,
        [
            ("db-01", "dba", "https://db-01.example.test", vec!["Ony Team".to_owned()]),
            ("The box", "admin", "", vec![]),
            ("web-01", "ops", "ssh://web-01.example.test", vec!["Servers".to_owned()]),
        ]
    );
    for (entry, password) in entries.iter().zip(["db-01-secret", "box-secret", "web-01-secret"]) {
        let (pw, user) = vault.login(&entry.id).unwrap();
        assert_eq!((pw.as_str(), user.as_str()), (password, entry.username.as_str()));
    }
    assert!(matches!(vault.login("00000000-0000-0000-0000-000000000000"), Err(Error::NoEntry(_))));
}

#[test]
fn an_argon2id_account_opens() {
    let (email, token, sync) = fixture("argon2");
    let vault = Opened::decrypt(&email, PASSWORD, &token, &sync).unwrap();
    let entry = &vault.entries()[0];
    assert_eq!(entry.title, "argon-box");
    assert_eq!(vault.login(&entry.id).unwrap().0.as_str(), "argon-secret");
}

#[test]
fn a_wrong_master_password_says_so() {
    for name in ["pbkdf2", "argon2"] {
        let (email, token, sync) = fixture(name);
        assert_eq!(Opened::decrypt(&email, "not-it", &token, &sync).err(), Some(Error::WrongPassword), "{name}");
    }
}

#[test]
fn the_key_derivation_is_read_from_older_servers_too() {
    // Without UserDecryptionOptions, as servers before 2025 sent it.
    let (email, mut token, sync) = fixture("pbkdf2");
    token.as_object_mut().unwrap().remove("UserDecryptionOptions");
    assert_eq!(Opened::decrypt(&email, PASSWORD, &token, &sync).unwrap().entries().len(), 3);
}

/// Against a Bitwarden server, when `ONY_TEST_BITWARDEN` is "<server> <email> <folder>" as
/// scripts/bitwarden-test-server.sh prints it; skipped otherwise.
#[test]
fn a_server_is_signed_in_to_with_the_api_key() {
    use ony_vault::bitwarden::{self, Details};
    use ony_vault::Secret;
    let Ok(setting) = std::env::var("ONY_TEST_BITWARDEN") else { return };
    let mut parts = setting.split_whitespace();
    let (server, email, dir) =
        (parts.next().unwrap(), parts.next().unwrap(), std::path::PathBuf::from(parts.next().unwrap()));
    bitwarden::trust_only(Some(std::fs::read(dir.join("certs/server.crt")).unwrap()));
    let key: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("apikey")).unwrap()).unwrap();
    let details = Details {
        server: server.to_owned(),
        email: email.to_owned(),
        client_id: key["clientId"].as_str().unwrap().to_owned(),
        client_secret: Secret::new(key["clientSecret"].as_str().unwrap().to_owned()),
        password: Secret::new(std::fs::read_to_string(dir.join("pw")).unwrap().trim().to_owned()),
    };
    let device = "6f1b1c3e-0000-4000-8000-000000000001";
    let vault = bitwarden::open(&details, device, &|| false).unwrap();
    let titles: Vec<String> = vault.entries().iter().map(|e| e.title.clone()).collect();
    assert_eq!(titles, ["db-01", "The box", "web-01"]);
    let web = vault.entries().into_iter().find(|e| e.title == "web-01").unwrap();
    assert_eq!(vault.login(&web.id).unwrap().0.as_str(), "web-01-secret");

    let wrong = Details { password: Secret::new("not-it".into()), ..details.clone() };
    assert_eq!(bitwarden::open(&wrong, device, &|| false).err(), Some(Error::WrongPassword));
    let bad_key = Details { client_secret: Secret::new("not-it".into()), ..details.clone() };
    assert_eq!(bitwarden::open(&bad_key, device, &|| false).err(), Some(Error::ApiKey));
    // The server's certificate is checked: with the system's roots it is refused.
    bitwarden::trust_only(None);
    assert!(matches!(bitwarden::open(&details, device, &|| false), Err(Error::Unreachable(_))));
}
