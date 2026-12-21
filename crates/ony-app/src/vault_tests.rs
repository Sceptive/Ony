// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Passwords from a KeePass database in the app: choosing the file's database, tagging a
//! connection with one of its entries, and a connection reading its password from it and
//! letting it go once it has started.

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::component::WindowExt as _;
use gpui_kit::test::{TestAppContextExt, TestWindowExt};
use gpui_kit::{AppContext, TestAppContext};
use ony_vault::keepass::test_support;

use crate::ui_tests::{file_with_connection, open, profile, setup, PASSWORD};
use crate::workspace::Source;

const BOX: &str = "aaaa0000aaaa0000aaaa0000aaaa0000";

/// A database with the connection's entry, which has its host in its URL, and another.
fn database(name: &str) -> PathBuf {
    let path = profile().join(name);
    test_support::write(
        &path,
        "kdbx-pw",
        &[
            ("bbbb0000bbbb0000bbbb0000bbbb0000", "", "A mail server", "", "mail", "https://mail.example.test"),
            (BOX, "Lab", "The box", "admin", "from-keepass", "vnc://old.example.test"),
        ],
    );
    path
}

#[gpui_kit::test]
async fn a_connection_reads_its_password_from_the_database_and_lets_it_go(cx: &mut TestAppContext) {
    setup(cx);
    let kdbx = database("vault-reads.kdbx");
    let (path, _) = file_with_connection("vault-reads.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let node = cx.update(|cx| ws.read(cx).find_named("Box").expect("the connection"));

    // File › Password Managers: a wrong password is said, and nothing kept.
    let form = cx
        .update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.ask_password_managers(window, cx)))
        .unwrap()
        .expect("the form");
    cx.update_window(window, |_, window, cx| {
        let f = form.read(cx);
        let (db, pw) = (f.database.clone(), f.password.clone());
        db.update(cx, |s, cx| s.set_value(kdbx.display().to_string(), window, cx));
        pw.update(cx, |s, cx| s.set_value("wrong", window, cx));
        window.click("kp-use", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.wait_for(window, Duration::from_secs(5), |_, cx| !form.read(cx).is_opening()).await;
    assert!(form.read_with(cx, |f, _| f.problem().is_some()), "the wrong password is said");
    assert!(cx.update(|cx| crate::vault::details(ws.read(cx).doc.as_ref().unwrap()).is_none()));

    // The right one: the file keeps the database, sealed, and is saved.
    cx.update_window(window, |_, window, cx| {
        let pw = form.read(cx).password.clone();
        pw.update(cx, |s, cx| s.set_value("kdbx-pw", window, cx));
        window.click("kp-use", cx);
    })
    .unwrap();
    cx.wait_for(window, Duration::from_secs(5), |_, cx| {
        ws.read(cx).doc.as_ref().and_then(crate::vault::details).is_some()
    })
    .await;
    let saved = std::fs::read_to_string(&path).unwrap();
    // As every release reads it: revision 1, nothing new in the header, the database sealed in
    // an attribute of the (only) connection.
    assert!(saved.contains("\nony: 1\n") && !saved.contains("passwordManagers"), "{saved}");
    assert!(saved.contains("      OnyKeePass: "), "{saved}");
    assert!(!saved.contains("kdbx-pw") && !saved.contains("vault-reads.kdbx"), "sealed: {saved}");
    let ony_core::Opened::Ready(reopened) = ony_core::Document::open(saved.as_bytes(), Some(PASSWORD)).unwrap() else {
        panic!("asked for a password")
    };
    let kept = crate::vault::details(&reopened).unwrap();
    assert_eq!((ony_vault::keepass::local(&kept.database), kept.password.as_str()), (kdbx.clone(), "kdbx-pw"));
    // Close the "now reads passwords from" notice.
    cx.run_until_parked();
    cx.update_window(window, |_, w, cx| w.click(("choice", 0usize), cx)).unwrap();
    cx.run_until_parked();

    // Choosing the entry: the one with the connection's host in its URL comes first, though
    // its title is nothing like the connection's name and another sorts before it.
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.choose_keepass_entry(node, window, cx))).unwrap();
    cx.wait_for(window, Duration::from_secs(5), |w, cx| w.has_active_dialog(cx)).await;
    cx.run_until_parked();
    // ("kp-entry", i) is the i-th of the picker's list: "The box" first, "A mail server" next.
    cx.update_window(window, |_, w, cx| w.click(("kp-entry", 0usize), cx)).unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        let cons = ws.read(cx).doc.as_ref().unwrap().cons();
        let n = cons.get(node).unwrap();
        assert_eq!(n.attr("ExternalCredentialProvider"), Some("KeePassXC"));
        assert_eq!(n.attr("UserViaAPI"), Some(format!("keepassxc://{BOX}/The box").as_str()));
        assert_eq!(n.attr("Username").unwrap_or(""), "", "the user name is read when connecting, not copied");
    });

    // Connecting: the password is the entry's while the connection starts, and the file's
    // (none) again afterwards.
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
    cx.wait_for(window, Duration::from_secs(5), |_, _| seen.borrow().is_some()).await;
    assert_eq!(seen.borrow().clone(), Some(("from-keepass".into(), "admin".into())), "the entry's, both");
    let after = cx.update(|cx| {
        ws.read(cx).doc.as_ref().map(|d| (crate::vault::password(d, node), crate::vault::username(d, node)))
    });
    assert_eq!(after, Some((String::new(), String::new())), "let go once the connection started");

    // A user name of the connection's own comes before the entry's.
    cx.update(|cx| ws.update(cx, |w, cx| w.change(|c| c.get_mut(node).unwrap().set_attr("Username", "root"), cx)));
    *seen.borrow_mut() = None;
    let then: crate::vault::Then = {
        let seen = seen.clone();
        std::rc::Rc::new(move |w, _, _| {
            *seen.borrow_mut() =
                w.doc.as_ref().map(|d| (crate::vault::password(d, node), crate::vault::username(d, node)));
        })
    };
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.with_vault(Source::File(node), then, window, cx)))
        .unwrap();
    cx.wait_for(window, Duration::from_secs(5), |_, _| seen.borrow().is_some()).await;
    assert_eq!(seen.borrow().clone(), Some(("from-keepass".into(), "root".into())));

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
async fn a_connection_without_a_database_says_so_and_can_connect_without_it(cx: &mut TestAppContext) {
    setup(cx);
    let (path, _) = file_with_connection("vault-unconnected.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let node = cx.update(|cx| ws.read(cx).find_named("Box").expect("the connection"));
    cx.update(|cx| {
        ws.update(cx, |w, cx| {
            w.change(
                |cons| {
                    let n = cons.get_mut(node).unwrap();
                    n.set_attr("ExternalCredentialProvider", "KeePassXC");
                    n.set_attr("UserViaAPI", format!("keepassxc://{BOX}/The box"));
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
