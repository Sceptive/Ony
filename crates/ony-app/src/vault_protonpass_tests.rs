// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Proton Pass in the app, against a fake pass-cli (a shell script answering in pass-cli
//! 2.8.2's shapes): choosing a connection's item from every vault's logins, and connecting with
//! its login.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::test::{TestAppContextExt, TestWindowExt};
use gpui_kit::{AppContext, TestAppContext};

use crate::ui_tests::{file_with_connection, open, setup};
use crate::workspace::Source;

fn fake(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let program = dir.join("pass-cli");
    let script = r#"#!/bin/sh
case "$*" in
  "vault list --output json") echo '{"vaults":[{"name":"Personal","vault_id":"V1","share_id":"S1"},{"name":"Work","vault_id":"V2","share_id":"S2"}]}' ;;
  *"item list --share-id S1 "*) echo '{"items":[{"id":"I1","share_id":"S1","title":"web-01","item_type":"login","state":"Active"}]}' ;;
  *"item list --share-id S2 "*) echo '{"items":[{"id":"I2","share_id":"S2","title":"The box","item_type":"login","state":"Active"}]}' ;;
  "item view --share-id=S2 --item-id=I2 --output=json") echo '{"item":{"id":"I2","share_id":"S2","content":{"title":"The box","note":"","content":{"Login":{"email":"","username":"admin","password":"box-secret","urls":[]}}}},"attachments":[]}' ;;
  *) echo 'Error: Item not found' >&2; exit 1 ;;
esac
"#;
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    program
}

#[gpui_kit::test]
async fn a_connection_reads_its_login_from_proton_pass(cx: &mut TestAppContext) {
    setup(cx);
    let dir = std::env::temp_dir().join(format!("ony-app-pass-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    ony_vault::protonpass::use_program(Some(fake(&dir)));
    let (path, _) = file_with_connection("vault-protonpass.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let node = cx.update(|cx| ws.read(cx).find_named("Box").expect("the connection"));

    // Password from Proton Pass, then Choose, which lists every vault's logins, the one that
    // fits the connection ("The box" for "Box") first.
    cx.update(|cx| {
        ws.update(cx, |w, cx| {
            w.change(|c| c.get_mut(node).unwrap().set_attr("ExternalCredentialProvider", "ProtonPass"), cx)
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
    let (reference, title) = cx.update(|cx| {
        let cons = ws.read(cx).doc.as_ref().unwrap().cons();
        let n = cons.get(node).unwrap();
        (n.attr("UserViaAPI").unwrap_or("").to_owned(), n.attr("OnyEntryTitle").unwrap_or("").to_owned())
    });
    assert_eq!((reference.as_str(), title.as_str()), ("pass://S2/I2", "The box — Work"));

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
    cx.wait_for(window, Duration::from_secs(20), |_, _| seen.borrow().is_some()).await;
    assert_eq!(seen.borrow().clone(), Some(("box-secret".into(), "admin".into())));
    let after = cx.update(|cx| {
        ws.read(cx).doc.as_ref().map(|d| (crate::vault::password(d, node), crate::vault::username(d, node)))
    });
    assert_eq!(after, Some((String::new(), String::new())));

    ony_vault::protonpass::use_program(None);
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}
