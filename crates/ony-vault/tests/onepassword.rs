// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Running op: a fake op, a shell script, answers as the real one does, from what it is asked.
#![cfg(unix)]

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use ony_vault::onepassword::{self, Account, Error, ItemRef};

/// The fake is process-wide, so the tests take turns.
static ONE: Mutex<()> = Mutex::new(());

/// Writes the fake op: it records its arguments and standard input, then answers by its
/// arguments.
fn fake(dir: &std::path::Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let op = dir.join("op");
    let script = r#"#!/bin/sh
dir=$(dirname "$0")
printf '%s\n' "$@" > "$dir/args"
cat > "$dir/stdin"
case "$*" in
  *"item get"*"-- web-01") cat <<'J'
{"id":"itm","title":"web-01","fields":[{"id":"username","type":"STRING","purpose":"USERNAME","value":"ops"},{"id":"password","type":"CONCEALED","purpose":"PASSWORD","value":"from-1password"}]}
J
  ;;
  *"item get"*"-- slow") sleep 30 ;;
  *"item get"*) echo '[ERROR] 2026/11/24 19:00:00 "missing" isn'"'"'t an item in the "Private" vault.' >&2; exit 1 ;;
  *"account list"*) echo '[{"url":"my.1password.com","email":"a@example.test","account_uuid":"A1"}]' ;;
  *"item list"*) echo '[{"id":"i1","title":"web-01","vault":{"id":"v1","name":"Servers"},"additional_information":"ops"}]' ;;
esac
"#;
    std::fs::write(&op, script).unwrap();
    std::fs::set_permissions(&op, std::fs::Permissions::from_mode(0o755)).unwrap();
    op
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ony-op-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn item(item: &str) -> ItemRef {
    ItemRef { vault: "Private".into(), item: item.into(), account: String::new() }
}

#[test]
fn an_item_is_read_with_its_user_name_and_op_is_asked_safely() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let d = dir("read");
    onepassword::use_program(Some(fake(&d)));
    let (pw, user) = onepassword::login(&item("web-01"), &|| false).unwrap();
    assert_eq!((pw.as_str(), user.as_str()), ("from-1password", "ops"));
    let args = std::fs::read_to_string(d.join("args")).unwrap();
    assert_eq!(args, "item\nget\n--format=json\n--cache=false\n--no-color\n--vault=Private\n--\nweb-01\n");
    assert_eq!(std::fs::read_to_string(d.join("stdin")).unwrap(), "", "op gets nothing on its standard input");
    onepassword::use_program(None);
}

#[test]
fn what_op_says_when_it_fails_is_sorted() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let d = dir("fail");
    onepassword::use_program(Some(fake(&d)));
    assert!(
        matches!(onepassword::login(&item("missing"), &|| false), Err(Error::NotFound(m)) if m.starts_with("\"missing\""))
    );
    onepassword::use_program(Some(d.join("not-there")));
    assert_eq!(onepassword::login(&item("web-01"), &|| false).err(), Some(Error::NotInstalled));
    onepassword::use_program(None);
}

#[test]
fn stopping_stops_op() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let d = dir("stop");
    onepassword::use_program(Some(fake(&d)));
    let start = Instant::now();
    let stop = move || start.elapsed() > Duration::from_millis(300);
    assert_eq!(onepassword::login(&item("slow"), &stop).err(), Some(Error::Cancelled));
    assert!(start.elapsed() < Duration::from_secs(5), "op was stopped, not waited for");
    onepassword::use_program(None);
}

#[test]
fn accounts_and_items_are_listed() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let d = dir("list");
    onepassword::use_program(Some(fake(&d)));
    let accounts = onepassword::accounts(&|| false).unwrap();
    assert_eq!(accounts, [Account { id: "A1".into(), url: "my.1password.com".into(), email: "a@example.test".into() }]);
    let items = onepassword::items(&accounts[0], false, &|| false).unwrap();
    assert_eq!((items[0].id.as_str(), items[0].username.as_str()), ("op://v1/i1", "ops"));
    let args = std::fs::read_to_string(d.join("args")).unwrap();
    assert!(args.contains("--account=A1\n"), "{args}");
    onepassword::use_program(None);
}

/// Against real 1Password, when `ONY_OP_TOKEN_FILE` names a file with a service account's token
/// whose vaults hold Login items with a user name and password; skipped otherwise. Nothing of
/// what op reads is printed.
#[test]
fn real_1password_when_a_token_is_given() {
    let Some(file) = std::env::var_os("ONY_OP_TOKEN_FILE") else { return };
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    onepassword::use_program(None);
    let token = std::fs::read_to_string(file).unwrap();
    // SAFETY: the tests that run op take turns (ONE), and nothing else reads the environment.
    unsafe { std::env::set_var("OP_SERVICE_ACCOUNT_TOKEN", token.trim()) };
    let accounts = onepassword::accounts(&|| false).unwrap();
    assert_eq!(accounts, [Account::default()], "a service account is op's own choice");
    let items = onepassword::items(&accounts[0], false, &|| false).unwrap();
    assert!(!items.is_empty());
    for entry in &items {
        // The reference the picker writes reads back, and finds the item.
        let reference = ItemRef::parse(&entry.id).unwrap();
        let (password, user) = onepassword::login(&reference, &|| false).unwrap();
        assert!(!password.as_str().is_empty(), "{}: no password", entry.title);
        assert!(!user.is_empty(), "{}: no user name", entry.title);
        assert_eq!(user, entry.username, "{}: the list shows the user name it reads", entry.title);
    }
    let vault = ItemRef::parse(&items[0].id).unwrap().vault;
    let missing = ItemRef { vault, item: "no-such-item-ony".into(), account: String::new() };
    assert!(matches!(onepassword::login(&missing, &|| false), Err(Error::NotFound(_))));
    let no_vault = ItemRef { vault: "no-such-vault-ony".into(), item: "x".into(), account: String::new() };
    assert!(matches!(onepassword::login(&no_vault, &|| false), Err(Error::NotFound(_))));
    unsafe { std::env::remove_var("OP_SERVICE_ACCOUNT_TOKEN") };
}
