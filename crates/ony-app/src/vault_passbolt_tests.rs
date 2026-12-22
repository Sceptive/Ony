// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Passbolt in the app, against a server inside the test that answers with what a Passbolt CE
//! server sent (ony-vault's fixture): signing in from File › Password Managers with a key file,
//! choosing a connection's resource, and connecting with its login.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::time::Duration;

use gpui_kit::component::WindowExt as _;
use gpui_kit::test::{TestAppContextExt, TestWindowExt};
use gpui_kit::{AppContext, TestAppContext};
use serde_json::Value;

use crate::ui_tests::{file_with_connection, open, setup, PASSWORD};
use crate::workspace::Source;

fn fixture_dir() -> String {
    format!("{}/../ony-vault/tests/fixtures/passbolt", env!("CARGO_MANIFEST_DIR"))
}

/// What the token in the fixture decrypts to.
const TOKEN: &str = "gpgauthv1.3.0|36|0d6a2c1e-2a3b-4c5d-8e9f-001122334455|gpgauthv1.3.0";

/// The header text as Passbolt writes it: URL-encoded, a space as `\+`.
fn header(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b' ' => "\\+".to_owned(),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// A server on 127.0.0.1 that signs in the fixture's key by GPGAuth and sends the fixture's
/// vault. Returns its address.
fn server() -> String {
    let dir = fixture_dir();
    let vault: Value = serde_json::from_str(&std::fs::read_to_string(format!("{dir}/vault.json")).unwrap()).unwrap();
    let token = std::fs::read_to_string(format!("{dir}/gpgauth-token.asc")).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            let _ = reader.read_line(&mut line);
            let (mut length, mut cookie) = (0usize, String::new());
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                    break;
                }
                let lower = h.to_ascii_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap_or(0);
                }
                if let Some(v) = lower.strip_prefix("cookie:") {
                    cookie = v.trim().to_owned();
                }
            }
            let mut body = vec![0; length];
            let _ = reader.read_exact(&mut body);
            let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let mut headers = String::new();
            let signed_in = cookie.contains("passbolt_session=the-session");
            let (status, answer) = if line.starts_with("POST /auth/login.json") {
                match body["data"]["gpg_auth"]["user_token_result"].as_str() {
                    None => {
                        headers = format!("X-GPGAuth-User-Auth-Token: {}\r\n", header(&token));
                        (403, serde_json::json!({"header": {"message": "The authentication failed."}}))
                    }
                    Some(t) if t == TOKEN => {
                        headers = "Set-Cookie: passbolt_session=the-session; path=/; secure; HttpOnly\r\n".into();
                        (200, serde_json::json!({"header": {"message": "You are successfully logged in."}}))
                    }
                    Some(_) => (403, serde_json::json!({"header": {"message": "The user token result is wrong."}})),
                }
            } else if !signed_in {
                (401, serde_json::json!({"header": {"message": "Authentication is required."}}))
            } else if line.starts_with("GET /resources.json") {
                (200, serde_json::json!({"body": vault["resources"]}))
            } else if line.starts_with("GET /folders.json") {
                (200, serde_json::json!({"body": vault["folders"]}))
            } else if line.starts_with("GET /metadata/keys.json") {
                (200, serde_json::json!({"body": vault["metadata_keys"]}))
            } else {
                (404, serde_json::json!({"header": {"message": "not found"}}))
            };
            let text = answer.to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{text}",
                text.len()
            );
        }
    });
    address
}

#[gpui_kit::test]
async fn a_connection_reads_its_login_from_passbolt(cx: &mut TestAppContext) {
    setup(cx);
    let address = server();
    let key_path = format!("{}/private.asc", fixture_dir());
    let (path, _) = file_with_connection("vault-passbolt.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let node = cx.update(|cx| ws.read(cx).find_named("Box").expect("the connection"));

    // File › Password Managers › Passbolt: a missing key file and a wrong passphrase are said,
    // and nothing kept.
    let form = cx
        .update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.ask_passbolt(window, cx)))
        .unwrap()
        .expect("the form");
    let fill = |key: String, passphrase: &'static str| {
        let address = address.clone();
        let form = form.clone();
        move |_: gpui_kit::AnyView, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
            let f = form.read(cx);
            let fields = [
                (f.server.clone(), address.clone()),
                (f.key_file.clone(), key),
                (f.passphrase.clone(), passphrase.into()),
            ];
            for (input, value) in fields {
                input.update(cx, |s, cx| s.set_value(value, window, cx));
            }
            window.click("pb-use", cx);
        }
    };
    cx.update_window(window, fill(format!("{key_path}.missing"), "ony-fixture")).unwrap();
    cx.run_until_parked();
    let problem = form.read_with(cx, |f, _| f.problem().map(str::to_owned));
    assert!(problem.as_deref().is_some_and(|p| p.contains("could not read")), "{problem:?}");
    cx.update_window(window, fill(key_path.clone(), "not-it")).unwrap();
    cx.run_until_parked();
    cx.wait_for(window, Duration::from_secs(10), |_, cx| !form.read(cx).is_opening()).await;
    let problem = form.read_with(cx, |f, _| f.problem().map(str::to_owned));
    assert!(problem.as_deref().is_some_and(|p| p.contains("passphrase is wrong")), "{problem:?}");
    assert!(cx.update(|cx| crate::vault_passbolt::account(ws.read(cx).doc.as_ref().unwrap()).is_none()));

    // The right one: the file keeps the account with the key itself, sealed, and is saved.
    cx.update_window(window, fill(key_path.clone(), "ony-fixture")).unwrap();
    cx.wait_for(window, Duration::from_secs(20), |_, cx| {
        ws.read(cx).doc.as_ref().and_then(crate::vault_passbolt::account).is_some()
    })
    .await;
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.contains("\nony: 1\n") && saved.contains("      OnyPassbolt: "), "{saved}");
    assert!(!saved.contains("ony-fixture") && !saved.contains("PGP PRIVATE KEY"), "sealed: {saved}");
    let ony_core::Opened::Ready(reopened) = ony_core::Document::open(saved.as_bytes(), Some(PASSWORD)).unwrap() else {
        panic!("asked for a password")
    };
    let kept = crate::vault_passbolt::account(&reopened).unwrap();
    assert_eq!(kept.server, address);
    assert_eq!(kept.private_key.as_str(), std::fs::read_to_string(&key_path).unwrap());
    cx.update_window(window, |_, window, cx| window.close_dialog(cx)).unwrap();
    cx.run_until_parked();

    // The connection's resource: Password from Passbolt, then Choose, which lists the vault's
    // resources, the one that fits the connection ("The box" for "Box") first.
    cx.update(|cx| {
        ws.update(cx, |w, cx| {
            w.change(|c| c.get_mut(node).unwrap().set_attr("ExternalCredentialProvider", "Passbolt"), cx)
        })
    });
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.choose_entry(node, window, cx))).unwrap();
    cx.wait_for(window, Duration::from_secs(20), |w, cx| {
        w.render_frame(cx);
        w.try_find(("kp-entry", 0usize)).is_some()
    })
    .await;
    cx.update_window(window, |_, w, cx| w.click(("kp-entry", 0usize), cx)).unwrap();
    cx.run_until_parked();
    let reference = cx.update(|cx| {
        let cons = ws.read(cx).doc.as_ref().unwrap().cons();
        cons.get(node).unwrap().attr("UserViaAPI").unwrap_or("").to_owned()
    });
    assert!(reference.starts_with("passbolt://") && reference.ends_with("/The box"), "{reference}");

    // Connecting: the resource's password and user name while it starts, nothing afterwards.
    let seen = std::rc::Rc::new(std::cell::RefCell::new(None));
    let then: crate::vault::Then = {
        let seen = seen.clone();
        std::rc::Rc::new(move |w, _, _| {
            *seen.borrow_mut() =
                w.doc.as_ref().map(|d| (crate::vault::password(d, node), crate::vault::username(d, node)));
        })
    };
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.with_vault(Source::File(node), then, window, cx)))
        .unwrap();
    cx.wait_for(window, Duration::from_secs(20), |_, _| seen.borrow().is_some()).await;
    assert_eq!(seen.borrow().clone(), Some(("box-secret".into(), "admin".into())));
    let after = cx.update(|cx| {
        ws.read(cx).doc.as_ref().map(|d| (crate::vault::password(d, node), crate::vault::username(d, node)))
    });
    assert_eq!(after, Some((String::new(), String::new())));

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}
