// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Bitwarden in the app, against a server inside the test that answers with what a Vaultwarden
//! server sent for a vault Bitwarden's own client filled (ony-vault's fixture): signing in from
//! File › Password Managers, choosing a connection's item, and connecting with its login.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::time::Duration;

use gpui_kit::component::WindowExt as _;
use gpui_kit::test::{TestAppContextExt, TestWindowExt};
use gpui_kit::{AppContext, TestAppContext};
use serde_json::Value;

use crate::ui_tests::{file_with_connection, open, setup, PASSWORD};
use crate::workspace::Source;

const SECRET: &str = "good-secret";

/// A server on 127.0.0.1 that signs in the API key `SECRET` and sends the fixture's vault.
/// Returns its address.
fn server() -> String {
    let path = format!("{}/../ony-vault/tests/fixtures/bitwarden/pbkdf2.json", env!("CARGO_MANIFEST_DIR"));
    let fixture: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            let _ = reader.read_line(&mut line);
            let (mut length, mut bearer) = (0usize, String::new());
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                    break;
                }
                let lower = h.to_ascii_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap_or(0);
                }
                if let Some(v) =
                    h.trim().strip_prefix("Authorization: Bearer ").or(h.trim().strip_prefix("authorization: Bearer "))
                {
                    bearer = v.to_owned();
                }
            }
            let mut body = vec![0; length];
            let _ = reader.read_exact(&mut body);
            let body = String::from_utf8_lossy(&body).to_string();
            let (status, answer) = if line.starts_with("POST /identity/connect/token") {
                if body.contains(&format!("client_secret={SECRET}")) {
                    let mut token = fixture["token"].clone();
                    token["access_token"] = "the-token".into();
                    (200, token)
                } else {
                    (400, serde_json::json!({"error": "", "message": "Incorrect client_secret"}))
                }
            } else if line.starts_with("GET /api/sync") && bearer == "the-token" {
                (200, fixture["sync"].clone())
            } else {
                (404, serde_json::json!({"message": "not found"}))
            };
            let text = answer.to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                text.len()
            );
        }
    });
    address
}

#[gpui_kit::test]
async fn a_connection_reads_its_login_from_bitwarden(cx: &mut TestAppContext) {
    setup(cx);
    let address = server();
    let (path, _) = file_with_connection("vault-bitwarden.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let node = cx.update(|cx| ws.read(cx).find_named("Box").expect("the connection"));

    // File › Password Managers › Bitwarden: a wrong API key is said, and nothing kept.
    let form = cx
        .update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.ask_bitwarden(window, cx)))
        .unwrap()
        .expect("the form");
    let fill = |secret: &'static str, password: &'static str| {
        let address = address.clone();
        let form = form.clone();
        move |_: gpui_kit::AnyView, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
            let f = form.read(cx);
            let fields = [
                (f.server.clone(), address.clone()),
                (f.email.clone(), "fixture-pbkdf2@example.test".to_owned()),
                (f.client_id.clone(), "user.fixture".to_owned()),
                (f.client_secret.clone(), secret.to_owned()),
                (f.password.clone(), password.to_owned()),
            ];
            for (input, value) in fields {
                input.update(cx, |s, cx| s.set_value(value, window, cx));
            }
            window.click("bw-use", cx);
        }
    };
    cx.update_window(window, fill("bad-secret", "ony-fixture")).unwrap();
    cx.run_until_parked();
    cx.wait_for(window, Duration::from_secs(10), |_, cx| !form.read(cx).is_opening()).await;
    let problem = form.read_with(cx, |f, _| f.problem().map(str::to_owned));
    assert!(problem.as_deref().is_some_and(|p| p.contains("API key")), "{problem:?}");
    // The wrong master password.
    cx.update_window(window, fill(SECRET, "not-it")).unwrap();
    cx.run_until_parked();
    cx.wait_for(window, Duration::from_secs(10), |_, cx| !form.read(cx).is_opening()).await;
    let problem = form.read_with(cx, |f, _| f.problem().map(str::to_owned));
    assert!(problem.as_deref().is_some_and(|p| p.contains("master password")), "{problem:?}");
    assert!(cx.update(|cx| crate::vault_bitwarden::account(ws.read(cx).doc.as_ref().unwrap()).is_none()));

    // The right ones: the file keeps the account, sealed, and is saved.
    cx.update_window(window, fill(SECRET, "ony-fixture")).unwrap();
    cx.wait_for(window, Duration::from_secs(10), |_, cx| {
        ws.read(cx).doc.as_ref().and_then(crate::vault_bitwarden::account).is_some()
    })
    .await;
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.contains("\nony: 1\n") && saved.contains("      OnyBitwarden: "), "{saved}");
    assert!(!saved.contains("ony-fixture") && !saved.contains(SECRET), "sealed: {saved}");
    let ony_core::Opened::Ready(reopened) = ony_core::Document::open(saved.as_bytes(), Some(PASSWORD)).unwrap() else {
        panic!("asked for a password")
    };
    assert_eq!(crate::vault_bitwarden::account(&reopened).map(|d| d.email), Some("fixture-pbkdf2@example.test".into()));
    cx.update_window(window, |_, window, cx| window.close_dialog(cx)).unwrap();
    cx.run_until_parked();

    // The connection's item: Password from Bitwarden, then Choose, which lists the vault's
    // logins, the one that fits the connection ("The box" for "Box") first.
    cx.update(|cx| {
        ws.update(cx, |w, cx| {
            w.change(|c| c.get_mut(node).unwrap().set_attr("ExternalCredentialProvider", "Bitwarden"), cx)
        })
    });
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.choose_entry(node, window, cx))).unwrap();
    // Once the vault is decrypted, which takes a moment (600,000 rounds of PBKDF2).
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
    assert!(reference.starts_with("bitwarden://") && reference.ends_with("/The box"), "{reference}");

    // Connecting: the item's password and user name while it starts, nothing afterwards.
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
    cx.wait_for(window, Duration::from_secs(10), |_, _| seen.borrow().is_some()).await;
    assert_eq!(seen.borrow().clone(), Some(("box-secret".into(), "admin".into())));
    let after = cx.update(|cx| {
        ws.read(cx).doc.as_ref().map(|d| (crate::vault::password(d, node), crate::vault::username(d, node)))
    });
    assert_eq!(after, Some((String::new(), String::new())));

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}
