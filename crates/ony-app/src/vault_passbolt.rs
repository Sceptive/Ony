// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Passbolt in the app: the account the file reads from (File › Password Managers), kept
//! sealed in `OnyPassbolt` as the KeePass database is in `OnyKeePass`, the person's private key
//! with it so that the file opens the vault on any computer; choosing a connection's resource;
//! and what its errors mean to the person. Ony signs in and decrypts the vault itself
//! (`ony_vault::passbolt`).

use ony_core::model::NodeId;
use ony_core::secrets::PASSBOLT_ATTRIBUTE;
use ony_core::Document;
use ony_vault::entries::Entry;
use ony_vault::passbolt::{self, Details, Error};
use ony_vault::{Provider, Reference, Secret};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::dialogs::{self, Choice};
use crate::strings::{t, tf};
use crate::vault::{kept, kept_of, EntryPicker};
use crate::workspace::Workspace;

/// The largest key file Ony reads: an armored key is a few kilobytes.
const KEY_MOST: u64 = 1024 * 1024;

/// What a Passbolt error means to the person.
pub(crate) fn message(error: &Error, machine: &str) -> String {
    match error {
        Error::BadServer(s) => tf("Ony.Vault.Passbolt.BadServer", &[s]),
        Error::Insecure(s) => tf("Ony.Vault.Passbolt.Insecure", &[s]),
        Error::Unreachable(why) => tf("Ony.Vault.Passbolt.Unreachable", &[why]),
        Error::BadKey(why) => tf("Ony.Vault.Passbolt.BadKey", &[why]),
        Error::WrongPassphrase => t("Ony.Vault.Passbolt.WrongPassphrase").to_owned(),
        Error::UnknownKey => t("Ony.Vault.Passbolt.UnknownKey").to_owned(),
        Error::Mfa => t("Ony.Vault.Passbolt.Mfa").to_owned(),
        Error::Server(said) => tf("Ony.Vault.Passbolt.Server.Said", &[said]),
        Error::Format(what) => tf("Ony.Vault.Passbolt.Format", &[what]),
        Error::NoEntry(_) => tf("Ony.Vault.Passbolt.NoEntry", &[machine]),
        Error::Cancelled => t("Ony.Vault.OnePassword.Stopped").to_owned(),
    }
}

/// The Passbolt account the file reads from, if it keeps one.
pub(crate) fn account(doc: &Document) -> Option<Details> {
    kept(doc, PASSBOLT_ATTRIBUTE, Details::from_text)
}

/// The text of a key file, if it is small enough to be one.
fn read_key(path: &str) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > KEY_MOST {
        return Err(format!("{} bytes", meta.len()));
    }
    std::fs::read_to_string(path).map_err(|e| e.to_string())
}

impl Workspace {
    /// The Passbolt account form.
    pub(crate) fn ask_passbolt(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<PassboltForm>> {
        let current = account(self.doc()?);
        let ws = cx.entity().downgrade();
        let form = cx.new(|cx| PassboltForm::new(ws, current, window, cx));
        let focus = form.read(cx).server.clone();
        let shown = form.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            dialog.w(px(560.)).close_button(false).overlay_closable(false).child(shown.clone())
        });
        focus.update(cx, |s, cx| s.focus(window, cx));
        Some(form)
    }

    /// Opens the file's Passbolt vault and lists its resources, those that fit `node` first;
    /// the one picked becomes the connection's resource.
    pub(crate) fn choose_passbolt_resource(&mut self, node: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.doc() else { return };
        let Some(details) = kept_of(doc, node, PASSBOLT_ATTRIBUTE, Details::from_text).or_else(|| account(doc)) else {
            self.ask_passbolt(window, cx);
            return;
        };
        let cons = doc.cons();
        let (name, host) =
            (cons.get(node).map(|n| n.name().to_owned()).unwrap_or_default(), cons.hostname(node).to_owned());
        self.wait_for(
            tf("Ony.Vault.KeePass.OpeningTitle", &[&details.server_name()]),
            t("Ony.Vault.ReadingBody").to_owned(),
            move |stop| passbolt::open(&details, stop).map(|v| v.entries()),
            move |w, result, window, cx| {
                let entries = match result {
                    None => return,
                    Some(Ok(e)) => e,
                    Some(Err(e)) => {
                        let title = tf("Ony.Vault.FailedTitle", &[Provider::Passbolt.name()]);
                        return dialogs::ask(
                            window,
                            cx,
                            title,
                            message(&e, &name),
                            vec![Choice::cancel(t("Ony.Vault.Close"))],
                        );
                    }
                };
                let ws = cx.entity().downgrade();
                let picker =
                    cx.new(|cx| EntryPicker::new(ws, Provider::Passbolt, node, (&name, &host), entries, window, cx));
                w.show_picker(picker, window, cx);
            },
            window,
            cx,
        );
    }

    /// Makes `entry` `node`'s Passbolt resource. The connection keeps the file's account too,
    /// so that it reads from it wherever it is copied or moved to.
    pub(crate) fn tag_passbolt_resource(&mut self, node: NodeId, entry: &Entry, cx: &mut Context<Self>) {
        let Some(reference) = Reference::passbolt(&entry.id, &entry.title) else { return };
        let reference = reference.to_string();
        let sealed = self
            .doc()
            .filter(|d| kept_of(d, node, PASSBOLT_ATTRIBUTE, Details::from_text).is_none())
            .and_then(|d| account(d).and_then(|x| d.encrypt_secret(&x.to_text()).ok()));
        self.change(
            |cons| {
                if let Some(n) = cons.get_mut(node) {
                    n.set_attr(ony_vault::PROVIDER_ATTRIBUTE, Provider::Passbolt.attribute_value());
                    n.set_attr("InheritExternalCredentialProvider", "false");
                    n.set_attr(ony_vault::REFERENCE_ATTRIBUTE, reference);
                    n.set_attr("InheritUserViaAPI", "false");
                    if let Some(sealed) = sealed {
                        n.set_attr(PASSBOLT_ATTRIBUTE, sealed);
                    }
                }
            },
            cx,
        );
    }
}

/// The Passbolt account form: the server, the private key's file and its passphrase.
pub struct PassboltForm {
    ws: WeakEntity<Workspace>,
    /// The key the file keeps, used when no other file is chosen.
    kept_key: Option<Secret>,
    pub(crate) server: Entity<InputState>,
    pub(crate) key_file: Entity<InputState>,
    pub(crate) passphrase: Entity<InputState>,
    problem: Option<String>,
    opening: bool,
    _subs: Vec<Subscription>,
}

impl PassboltForm {
    fn new(ws: WeakEntity<Workspace>, current: Option<Details>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let kept_key = current.as_ref().map(|d| d.private_key.clone()).filter(|k| !k.is_empty());
        let input = |hint: &'static str, masked: bool, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).masked(masked).placeholder(t(hint)))
        };
        let server = input("Ony.Vault.Passbolt.ServerHint", false, window, cx);
        let key_hint = if kept_key.is_some() { "Ony.Vault.Passbolt.KeyKept" } else { "Ony.Vault.Passbolt.KeyHint" };
        let key_file = input(key_hint, false, window, cx);
        let passphrase = input("Ony.Vault.Passbolt.Passphrase", true, window, cx);
        if let Some(d) = &current {
            server.update(cx, |s, cx| s.set_value(d.server.clone(), window, cx));
            passphrase.update(cx, |s, cx| s.set_value(d.passphrase.to_string(), window, cx));
        }
        let subs = [&server, &key_file, &passphrase]
            .into_iter()
            .map(|i| {
                cx.subscribe_in(i, window, |this, _, e: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = e {
                        this.attempt(window, cx);
                    }
                })
            })
            .collect();
        PassboltForm { ws, kept_key, server, key_file, passphrase, problem: None, opening: false, _subs: subs }
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("Ony.Vault.Passbolt.ChooseKeyPrompt").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update_in(cx, |f, window, cx| {
                f.key_file.update(cx, |s, cx| s.set_value(path.to_string_lossy().to_string(), window, cx));
            });
        })
        .detach();
    }

    /// Signs in with what is given, and keeps the account in the file once the vault opens.
    pub(crate) fn attempt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.opening {
            return;
        }
        let server = self.server.read(cx).value().trim().to_owned();
        let path = self.key_file.read(cx).value().trim().to_owned();
        let private_key = if !path.is_empty() {
            match read_key(&path) {
                Ok(text) => Secret::new(text),
                Err(why) => {
                    self.problem = Some(tf("Ony.Vault.Passbolt.KeyUnreadable", &[&path, &why]));
                    return cx.notify();
                }
            }
        } else if let Some(kept) = &self.kept_key {
            kept.clone()
        } else {
            Secret::new(String::new())
        };
        if server.is_empty() || private_key.is_empty() {
            self.problem = Some(t("Ony.Vault.Passbolt.Missing").to_owned());
            return cx.notify();
        }
        let details =
            Details { server, private_key, passphrase: Secret::new(self.passphrase.read(cx).value().to_string()) };
        self.opening = true;
        self.problem = None;
        cx.notify();
        let (tx, rx) = futures::channel::oneshot::channel();
        {
            let details = details.clone();
            std::thread::spawn(move || {
                let _ = tx.send(passbolt::open(&details, &|| false).map(|v| v.entries().len()));
            });
        }
        cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = rx.await else { return };
            let _ = this.update_in(cx, |f, window, cx| {
                f.opening = false;
                match result {
                    Ok(count) => {
                        let _ = f.ws.update(cx, |w, cx| w.keep_sealed(Provider::Passbolt, Some(details.to_text()), cx));
                        window.close_dialog(cx);
                        let body = tf("Ony.Vault.Passbolt.Connected", &[&details.server_name(), &count.to_string()]);
                        dialogs::ask(
                            window,
                            cx,
                            t("Ony.Vault.Managers.Title"),
                            body,
                            vec![Choice::cancel(t("Ony.Vault.Close"))],
                        );
                    }
                    Err(e) => {
                        f.problem = Some(message(&e, ""));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    #[cfg(test)]
    pub(crate) fn is_opening(&self) -> bool {
        self.opening
    }

    #[cfg(test)]
    pub(crate) fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    fn forget(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.ws.update(cx, |w, cx| w.keep_sealed(Provider::Passbolt, None, cx));
        window.close_dialog(cx);
    }
}

impl Render for PassboltForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let label = |text: &'static str| div().text_sm().child(t(text));
        let mono = |input: &Entity<InputState>| Input::new(input).font_family(crate::fonts::MONO);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(t("Ony.Vault.Managers.Title")))
            .child(Label::new(t("Ony.Vault.Passbolt.Intro")).text_sm())
            .child(div().flex().flex_col().gap_1().child(label("Ony.Vault.Passbolt.Server")).child(mono(&self.server)))
            .child(
                div().flex().flex_col().gap_1().child(label("Ony.Vault.Passbolt.Key")).child(
                    div().flex().gap_2().child(div().flex_1().child(mono(&self.key_file))).child(
                        Button::new("pb-browse")
                            .label(t("Ony.Vault.Passbolt.ChooseKey"))
                            .on_click(cx.listener(|f, _, window, cx| f.browse(window, cx))),
                    ),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(label("Ony.Vault.Passbolt.Passphrase"))
                    .child(mono(&self.passphrase).mask_toggle()),
            )
            .when_some(self.problem.clone(), |d, p| d.child(div().text_sm().text_color(cx.theme().danger).child(p)))
            .when(self.opening, |d| {
                d.child(div().text_sm().text_color(cx.theme().muted_foreground).child(t("Ony.Vault.Passbolt.Opening")))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .pt_2()
                    .when(self.kept_key.is_some(), |d| {
                        d.child(
                            Button::new("pb-forget")
                                .danger()
                                .label(t("Ony.Vault.Passbolt.Forget"))
                                .on_click(cx.listener(|f, _, window, cx| f.forget(window, cx))),
                        )
                    })
                    .child(
                        Button::new("pb-cancel")
                            .label(t("Ony.Vault.Cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("pb-use")
                            .primary()
                            .disabled(self.opening)
                            .label(t("Ony.Vault.Passbolt.Use"))
                            .on_click(cx.listener(|f, _, window, cx| f.attempt(window, cx))),
                    ),
            )
    }
}
