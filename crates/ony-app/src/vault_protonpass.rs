// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Proton Pass in the app, through pass-cli (`ony_vault::protonpass`): whether it is installed
//! and signed in (File › Password Managers), choosing a connection's item, and what its errors
//! mean to the person. Like 1Password, nothing of Proton's is kept in the file: pass-cli keeps
//! its own session, signed in once by the person in a browser.

use ony_core::model::NodeId;
use ony_vault::entries::Entry;
use ony_vault::protonpass::{self, Error};
use ony_vault::Provider;

use gpui_kit::*;

use crate::dialogs::{self, Choice};
use crate::strings::{t, tf};
use crate::vault::EntryPicker;
use crate::workspace::Workspace;

/// What a Proton Pass error means to the person.
pub(crate) fn message(error: &Error, machine: &str) -> String {
    match error {
        Error::NotInstalled => t("Ony.Vault.ProtonPass.NotInstalled").to_owned(),
        Error::NotLoggedIn => t("Ony.Vault.ProtonPass.NotLoggedIn").to_owned(),
        Error::Locked => t("Ony.Vault.ProtonPass.Locked").to_owned(),
        Error::TimedOut => t("Ony.Vault.ProtonPass.TimedOut").to_owned(),
        Error::NotFound => tf("Ony.Vault.ProtonPass.NotFound", &[machine]),
        Error::NoPassword => tf("Ony.Vault.ProtonPass.NoPassword", &[machine]),
        Error::Format(what) => tf("Ony.Vault.ProtonPass.Format", &[what]),
        Error::Cancelled => t("Ony.Vault.OnePassword.Stopped").to_owned(),
        Error::Failed(said) => tf("Ony.Vault.ProtonPass.Failed", &[said]),
    }
}

impl Workspace {
    /// File › Password Managers › Proton Pass: says whether pass-cli is installed and signed in,
    /// and how to get there when it is not.
    pub(crate) fn ask_protonpass(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.wait_for(
            t("Ony.Vault.ProtonPass.Checking").to_owned(),
            t("Ony.Vault.ProtonPass.CheckingBody").to_owned(),
            protonpass::signed_in,
            move |_, result, window, cx| {
                let body = match result {
                    None => return,
                    Some(Ok(account)) if account.is_empty() => t("Ony.Vault.ProtonPass.Ready").to_owned(),
                    Some(Ok(account)) => tf("Ony.Vault.ProtonPass.ReadyAs", &[&account]),
                    Some(Err(e)) => message(&e, ""),
                };
                dialogs::ask(
                    window,
                    cx,
                    t("Ony.Vault.Managers.Title"),
                    body,
                    vec![Choice::cancel(t("Ony.Vault.Close"))],
                );
            },
            window,
            cx,
        );
    }

    /// Lists the login items of every vault pass-cli can read, those that fit `node` first; the
    /// one picked becomes the connection's item.
    pub(crate) fn choose_protonpass_item(&mut self, node: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.doc() else { return };
        let cons = doc.cons();
        let (name, host) =
            (cons.get(node).map(|n| n.name().to_owned()).unwrap_or_default(), cons.hostname(node).to_owned());
        self.wait_for(
            t("Ony.Vault.ProtonPass.Listing").to_owned(),
            t("Ony.Vault.ProtonPass.CheckingBody").to_owned(),
            protonpass::items,
            move |w, result, window, cx| {
                let close = || vec![Choice::cancel(t("Ony.Vault.Close"))];
                let title = tf("Ony.Vault.FailedTitle", &[Provider::ProtonPass.name()]);
                let items: Vec<Entry> = match result {
                    None => return,
                    Some(Ok(i)) if i.is_empty() => {
                        return dialogs::ask(window, cx, title, t("Ony.Vault.ProtonPass.NoItems"), close());
                    }
                    Some(Ok(i)) => i,
                    Some(Err(e)) => return dialogs::ask(window, cx, title, message(&e, &name), close()),
                };
                let ws = cx.entity().downgrade();
                let picker =
                    cx.new(|cx| EntryPicker::new(ws, Provider::ProtonPass, node, (&name, &host), items, window, cx));
                w.show_picker(picker, window, cx);
            },
            window,
            cx,
        );
    }
}
