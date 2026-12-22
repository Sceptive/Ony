// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Running pass-cli: a fake pass-cli, a shell script, answers in the shapes pass-cli 2.8.2
//! prints (read from its source), from what it is asked.
#![cfg(unix)]

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use ony_vault::protonpass::{self, Error, ItemRef};

/// The fake is process-wide, so the tests take turns.
static ONE: Mutex<()> = Mutex::new(());

/// Writes the fake pass-cli: it records its arguments, standard input and environment, then
/// answers by its arguments. With a file `logged-out` beside it, it answers as pass-cli does
/// without a session.
fn fake(dir: &std::path::Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let program = dir.join("pass-cli");
    let script = r#"#!/bin/sh
dir=$(dirname "$0")
printf '%s\n' "$@" > "$dir/args"
cat > "$dir/stdin"
printf '%s %s\n' "$PROTON_PASS_DISABLE_TELEMETRY" "$NO_COLOR" > "$dir/env"
if [ -f "$dir/logged-out" ]; then
  printf '\033[2m2026-12-22T03:16:11.237380Z\033[0m \033[31mERROR\033[0m \033[2mpass-cli/src/main.rs\033[0m\033[2m:\033[0m\033[2m378:\033[0m Command is not logout there is no session\n' >&2
  echo 'Error: This operation requires an authenticated client' >&2
  exit 1
fi
case "$*" in
  "info --output json") echo '{"release_track":"stable","id":"U1","username":"ony","email":"ony@example.test"}' ;;
  "vault list --output json") echo '{"vaults":[{"name":"Personal","vault_id":"V1","share_id":"S1"},{"name":"Work","vault_id":"V2","share_id":"S2"}]}' ;;
  *"item list --share-id S1 "*) echo '{"items":[{"id":"I1","share_id":"S1","vault_id":"V1","state":"Active","flags":[],"create_time":"2026-12-01T10:00:00","modify_time":"2026-12-01T10:00:00","last_use_time":null,"folder_id":"F1","title":"web-01","item_type":"login"}],"folders":[{"folder_id":"F1","folder_name":"Servers","parent_id":null}]}' ;;
  *"item list --share-id S2 "*) echo '{"items":[{"id":"I2","share_id":"S2","vault_id":"V2","state":"Active","flags":[],"create_time":"2026-12-01T10:00:00","modify_time":"2026-12-01T10:00:00","last_use_time":null,"title":"The box","item_type":"login"}]}' ;;
  *"--item-id=I1 "*) echo '{"item":{"id":"I1","share_id":"S1","content":{"title":"web-01","note":"","content":{"Login":{"email":"","username":"ops","password":"from-proton","urls":["ssh://web-01"]}}}},"attachments":[]}' ;;
  *"--item-id=slow "*) sleep 30 ;;
  *"item view"*) echo 'Error: Item not found' >&2; exit 1 ;;
esac
"#;
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    program
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ony-pass-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let _ = std::fs::remove_file(d.join("logged-out"));
    d
}

fn item(id: &str) -> ItemRef {
    ItemRef { share_id: "S1".into(), item_id: id.into() }
}

#[test]
fn an_item_is_read_with_its_user_name_and_pass_cli_is_asked_safely() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let d = dir("read");
    protonpass::use_program(Some(fake(&d)));
    let (pw, user) = protonpass::login(&item("I1"), &|| false).unwrap();
    assert_eq!((pw.as_str(), user.as_str()), ("from-proton", "ops"));
    let args = std::fs::read_to_string(d.join("args")).unwrap();
    assert_eq!(args, "item\nview\n--share-id=S1\n--item-id=I1\n--output=json\n");
    assert_eq!(std::fs::read_to_string(d.join("stdin")).unwrap(), "", "nothing on its standard input");
    assert_eq!(std::fs::read_to_string(d.join("env")).unwrap(), "1 1\n", "telemetry and colors off");
    protonpass::use_program(None);
}

#[test]
fn every_vault_is_listed_without_reading_any_item() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let d = dir("list");
    protonpass::use_program(Some(fake(&d)));
    assert_eq!(protonpass::signed_in(&|| false).unwrap(), "ony@example.test");
    let items = protonpass::items(&|| false).unwrap();
    let found: Vec<(&str, &str, Vec<String>)> =
        items.iter().map(|e| (e.id.as_str(), e.title.as_str(), e.group.clone())).collect();
    let s = |x: &str| x.to_owned();
    assert_eq!(
        found,
        [("pass://S2/I2", "The box", vec![s("Work")]), ("pass://S1/I1", "web-01", vec![s("Personal"), s("Servers")])]
    );
    // The last command listed the second vault, its logins only, no secrets.
    let args = std::fs::read_to_string(d.join("args")).unwrap();
    assert_eq!(args, "item\nlist\n--share-id\nS2\n--filter-type\nlogin\n--filter-state\nactive\n--output\njson\n");
    protonpass::use_program(None);
}

#[test]
fn what_pass_cli_says_when_it_fails_is_sorted() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let d = dir("fail");
    protonpass::use_program(Some(fake(&d)));
    assert_eq!(protonpass::login(&item("missing"), &|| false).err(), Some(Error::NotFound));
    std::fs::write(d.join("logged-out"), "").unwrap();
    assert_eq!(protonpass::signed_in(&|| false).err(), Some(Error::NotLoggedIn));
    assert_eq!(protonpass::items(&|| false).err(), Some(Error::NotLoggedIn));
    protonpass::use_program(Some(d.join("not-there")));
    assert_eq!(protonpass::login(&item("I1"), &|| false).err(), Some(Error::NotInstalled));
    protonpass::use_program(None);
}

#[test]
fn stopping_stops_pass_cli() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let d = dir("stop");
    protonpass::use_program(Some(fake(&d)));
    let started = Instant::now();
    let stop = move || started.elapsed() > Duration::from_millis(300);
    assert_eq!(protonpass::login(&item("slow"), &stop).err(), Some(Error::Cancelled));
    assert!(started.elapsed() < Duration::from_secs(5));
    protonpass::use_program(None);
}
