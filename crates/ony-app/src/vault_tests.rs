// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Passwords from KeePassXC in the app, against the fake KeePassXC of ony-vault: connecting a
//! file to it, choosing a connection's entry, and a connection reading its password from it
//! and letting it go once it has started.
#![cfg(unix)]

use std::time::Duration;

use gpui_kit::component::WindowExt as _;
use gpui_kit::test::{TestAppContextExt, TestWindowExt};
use gpui_kit::{AppContext, TestAppContext};
use ony_vault::keepassxc::fake::{Fake, State};

use crate::ui_tests::{file_with_connection, open, setup, PASSWORD};
use crate::workspace::Source;

/// One fake for every test here: where Ony looks for KeePassXC is process-wide.
fn fake() -> &'static Fake {
    static FAKE: std::sync::OnceLock<Fake> = std::sync::OnceLock::new();
    FAKE.get_or_init(|| {
        let fake = Fake::start(State {
            approve: true,
            entries: vec![
                ("vnc://old.example.test", "aaaa0000aaaa0000aaaa0000aaaa0000", "Box", "admin", "from-keepassxc"),
                ("vnc://old.example.test", "bbbb0000bbbb0000bbbb0000bbbb0000", "Box spare", "", "spare"),
            ],
            ..State::default()
        });
        ony_vault::keepassxc::use_endpoints(Some(fake.endpoints()));
        fake
    })
}

#[gpui_kit::test]
async fn a_connection_reads_its_password_from_keepassxc_and_lets_it_go(cx: &mut TestAppContext) {
    setup(cx);
    fake();
    let (path, _) = file_with_connection("keepassxc.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let node = cx.update(|cx| ws.read(cx).find_named("Box").expect("the connection"));

    // Connecting the file: KeePassXC (the fake) lets Ony in, and the file keeps the
    // association, sealed, and is saved.
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.connect_keepassxc(window, cx))).unwrap();
    cx.wait_for(window, Duration::from_secs(5), |_, cx| {
        ws.read(cx).doc.as_ref().and_then(crate::vault::association).is_some()
    })
    .await;
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.contains("passwordManagers:\n  KeePassXC: "), "{saved}");
    let reopened = ony_core::Document::open(saved.as_bytes(), Some(PASSWORD)).unwrap();
    let ony_core::Opened::Ready(reopened) = reopened else { panic!("asked for a password") };
    assert_eq!(crate::vault::association(&reopened).map(|a| a.id), Some("ony-test".into()));
    // Close the "connected" notice.
    cx.update_window(window, |_, w, cx| w.click(("choice", 0usize), cx)).unwrap();

    // Choosing the entry: the fake's logins for the connection's address, the first picked.
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.choose_keepassxc_entry(node, window, cx)))
        .unwrap();
    cx.wait_for(window, Duration::from_secs(5), |w, cx| w.has_active_dialog(cx)).await;
    cx.run_until_parked();
    cx.update_window(window, |_, w, cx| w.click(("pick", 0usize), cx)).unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        let cons = ws.read(cx).doc.as_ref().unwrap().cons();
        let n = cons.get(node).unwrap();
        assert_eq!(n.attr("ExternalCredentialProvider"), Some("KeePassXC"));
        assert_eq!(n.attr("UserViaAPI"), Some("keepassxc://aaaa0000aaaa0000aaaa0000aaaa0000/vnc://old.example.test"));
        assert_eq!(n.attr("Username"), Some("admin"), "the entry's user name, as the connection had none");
    });

    // Connecting: the password is the entry's while the connection starts, and the file's
    // (none) again afterwards.
    let seen = std::rc::Rc::new(std::cell::RefCell::new(None));
    let then: crate::vault::Then = {
        let seen = seen.clone();
        std::rc::Rc::new(move |w, _, _| {
            *seen.borrow_mut() = w.doc.as_ref().map(|d| crate::vault::password(d, node));
        })
    };
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.with_vault(Source::File(node), then, window, cx)))
        .unwrap();
    cx.wait_for(window, Duration::from_secs(5), |_, _| seen.borrow().is_some()).await;
    assert_eq!(seen.borrow().as_deref(), Some("from-keepassxc"));
    let after = cx.update(|cx| ws.read(cx).doc.as_ref().map(|d| crate::vault::password(d, node)));
    assert_eq!(after.as_deref(), Some(""), "let go once the connection started");
    assert!(fake().state.lock().unwrap().asked.iter().any(|(a, unlock)| a == "get-logins" && *unlock));

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
async fn an_entry_without_a_connected_file_says_so_and_can_connect_without_it(cx: &mut TestAppContext) {
    setup(cx);
    fake();
    let (path, _) = file_with_connection("keepassxc-unconnected.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let node = cx.update(|cx| ws.read(cx).find_named("Box").expect("the connection"));
    cx.update(|cx| {
        ws.update(cx, |w, cx| {
            w.change(
                |cons| {
                    let n = cons.get_mut(node).unwrap();
                    n.set_attr("ExternalCredentialProvider", "KeePassXC");
                    n.set_attr("UserViaAPI", "keepassxc://aaaa0000aaaa0000aaaa0000aaaa0000/vnc://old.example.test");
                },
                cx,
            )
        })
    });
    let doc_needs = cx.update(|cx| crate::vault::needed(ws.read(cx).doc.as_ref().unwrap(), node).err());
    assert_eq!(doc_needs, Some(crate::vault::VaultError::NotConnected { provider: ony_vault::Provider::KeePassXc }));

    let ran = std::rc::Rc::new(std::cell::Cell::new(false));
    let then: crate::vault::Then = {
        let ran = ran.clone();
        std::rc::Rc::new(move |_, _, _| ran.set(true))
    };
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.with_vault(Source::File(node), then, window, cx)))
        .unwrap();
    cx.run_until_parked();
    assert!(!ran.get(), "not before the person answers");
    // Try Again, Connect Without It, Cancel.
    cx.update_window(window, |_, w, cx| w.click(("choice", 1usize), cx)).unwrap();
    cx.run_until_parked();
    assert!(ran.get(), "connected without it");

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}
