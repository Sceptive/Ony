// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Bitwarden in the app: the account the file reads from (File › Password Managers), kept
//! sealed in `OnyBitwarden` as the KeePass database is in `OnyKeePass`; choosing a
//! connection's item; and what its errors mean to the person. Ony signs in and decrypts the
//! vault itself (`ony_vault::bitwarden`).

use ony_core::model::NodeId;
use ony_core::secrets::BITWARDEN_ATTRIBUTE;
use ony_core::Document;
use ony_vault::bitwarden::{self, Details, Error};
use ony_vault::entries::Entry;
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

/// What a Bitwarden error means to the person.
pub(crate) fn message(error: &Error, machine: &str) -> String {
    match error {
        Error::BadServer(s) => tf("Ony.Vault.Bitwarden.BadServer", &[s]),
        Error::Insecure(s) => tf("Ony.Vault.Bitwarden.Insecure", &[s]),
        Error::Unreachable(why) => tf("Ony.Vault.Bitwarden.Unreachable", &[why]),
        Error::ApiKey => t("Ony.Vault.Bitwarden.ApiKey").to_owned(),
        Error::WrongPassword => t("Ony.Vault.Bitwarden.WrongPassword").to_owned(),
        Error::Unsupported(why) => tf("Ony.Vault.Bitwarden.Unsupported", &[why]),
        Error::Server(said) => tf("Ony.Vault.Bitwarden.Server.Said", &[said]),
        Error::Format(what) => tf("Ony.Vault.Bitwarden.Format", &[what]),
        Error::NoEntry(_) => tf("Ony.Vault.Bitwarden.NoEntry", &[machine]),
        Error::Cancelled => t("Ony.Vault.OnePassword.Stopped").to_owned(),
    }
}

/// This installation's id for Bitwarden's servers, made once and kept in Ony's data folder:
/// the account then lists Ony as one device, and does not mail a "new device" notice each time.
pub(crate) fn device() -> String {
    let Some(places) = ony_platform::paths::Places::detect() else { return bitwarden::new_device_id() };
    let path = places.data.join("bitwarden-device");
    if let Ok(id) = std::fs::read_to_string(&path) {
        let id = id.trim();
        if uuid_like(id) {
            return id.to_owned();
        }
    }
    let id = bitwarden::new_device_id();
    let _ = ony_platform::paths::create_private_dir(&places.data);
    let _ = std::fs::write(&path, &id);
    id
}

fn uuid_like(id: &str) -> bool {
    id.len() == 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

/// The Bitwarden account the file reads from, if it keeps one.
pub(crate) fn account(doc: &Document) -> Option<Details> {
    kept(doc, BITWARDEN_ATTRIBUTE, Details::from_text)
}

impl Workspace {
    /// The Bitwarden account form.
    pub(crate) fn ask_bitwarden(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<BitwardenForm>> {
        let current = account(self.doc()?);
        let ws = cx.entity().downgrade();
        let form = cx.new(|cx| BitwardenForm::new(ws, current, window, cx));
        let focus = form.read(cx).email.clone();
        let shown = form.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            dialog.w(px(560.)).close_button(false).overlay_closable(false).child(shown.clone())
        });
        focus.update(cx, |s, cx| s.focus(window, cx));
        Some(form)
    }

    /// Opens the file's Bitwarden vault and lists its logins, those that fit `node` first; the
    /// one picked becomes the connection's item.
    pub(crate) fn choose_bitwarden_item(&mut self, node: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.doc() else { return };
        let Some(details) = kept_of(doc, node, BITWARDEN_ATTRIBUTE, Details::from_text).or_else(|| account(doc)) else {
            self.ask_bitwarden(window, cx);
            return;
        };
        let cons = doc.cons();
        let (name, host) =
            (cons.get(node).map(|n| n.name().to_owned()).unwrap_or_default(), cons.hostname(node).to_owned());
        self.wait_for(
            tf("Ony.Vault.KeePass.OpeningTitle", &[&details.server_name()]),
            t("Ony.Vault.ReadingBody").to_owned(),
            move |stop| bitwarden::open(&details, &device(), stop).map(|v| v.entries()),
            move |w, result, window, cx| {
                let entries = match result {
                    None => return,
                    Some(Ok(e)) => e,
                    Some(Err(e)) => {
                        let title = tf("Ony.Vault.FailedTitle", &[Provider::Bitwarden.name()]);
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
                    cx.new(|cx| EntryPicker::new(ws, Provider::Bitwarden, node, (&name, &host), entries, window, cx));
                w.show_picker(picker, window, cx);
            },
            window,
            cx,
        );
    }

    /// Makes `entry` `node`'s Bitwarden item. The connection keeps the file's account too, so
    /// that it reads from it wherever it is copied or moved to.
    pub(crate) fn tag_bitwarden_item(&mut self, node: NodeId, entry: &Entry, cx: &mut Context<Self>) {
        let Some(reference) = Reference::bitwarden(&entry.id, &entry.title) else { return };
        let reference = reference.to_string();
        let sealed = self
            .doc()
            .filter(|d| kept_of(d, node, BITWARDEN_ATTRIBUTE, Details::from_text).is_none())
            .and_then(|d| account(d).and_then(|x| d.encrypt_secret(&x.to_text()).ok()));
        self.change(
            |cons| {
                if let Some(n) = cons.get_mut(node) {
                    n.set_attr(ony_vault::PROVIDER_ATTRIBUTE, Provider::Bitwarden.attribute_value());
                    n.set_attr("InheritExternalCredentialProvider", "false");
                    n.set_attr(ony_vault::REFERENCE_ATTRIBUTE, reference);
                    n.set_attr("InheritUserViaAPI", "false");
                    if let Some(sealed) = sealed {
                        n.set_attr(BITWARDEN_ATTRIBUTE, sealed);
                    }
                }
            },
            cx,
        );
    }
}

/// The Bitwarden account form: the server, the email, the personal API key and the master
/// password.
pub struct BitwardenForm {
    ws: WeakEntity<Workspace>,
    connected: bool,
    pub(crate) server: Entity<InputState>,
    pub(crate) email: Entity<InputState>,
    pub(crate) client_id: Entity<InputState>,
    pub(crate) client_secret: Entity<InputState>,
    pub(crate) password: Entity<InputState>,
    problem: Option<String>,
    opening: bool,
    _subs: Vec<Subscription>,
}

impl BitwardenForm {
    fn new(ws: WeakEntity<Workspace>, current: Option<Details>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = |hint: &'static str, masked: bool, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).masked(masked).placeholder(t(hint)))
        };
        let server = input("Ony.Vault.Bitwarden.ServerHint", false, window, cx);
        let email = input("Ony.Vault.Bitwarden.Email", false, window, cx);
        let client_id = input("Ony.Vault.Bitwarden.ClientIdHint", false, window, cx);
        let client_secret = input("Ony.Vault.Bitwarden.ClientSecret", true, window, cx);
        let password = input("Ony.Vault.KeePass.MasterPassword", true, window, cx);
        if let Some(d) = &current {
            for (i, v) in [
                (&server, d.server.clone()),
                (&email, d.email.clone()),
                (&client_id, d.client_id.clone()),
                (&client_secret, d.client_secret.to_string()),
                (&password, d.password.to_string()),
            ] {
                i.update(cx, |s, cx| s.set_value(v, window, cx));
            }
        }
        let subs = [&server, &email, &client_id, &client_secret, &password]
            .into_iter()
            .map(|i| {
                cx.subscribe_in(i, window, |this, _, e: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = e {
                        this.attempt(window, cx);
                    }
                })
            })
            .collect();
        BitwardenForm {
            ws,
            connected: current.is_some(),
            server,
            email,
            client_id,
            client_secret,
            password,
            problem: None,
            opening: false,
            _subs: subs,
        }
    }

    /// Signs in with what is typed, and keeps the account in the file once the vault opens.
    pub(crate) fn attempt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.opening {
            return;
        }
        let value = |i: &Entity<InputState>, cx: &Context<Self>| i.read(cx).value().trim().to_owned();
        let details = Details {
            server: value(&self.server, cx),
            email: value(&self.email, cx),
            client_id: value(&self.client_id, cx),
            client_secret: Secret::new(value(&self.client_secret, cx)),
            password: Secret::new(self.password.read(cx).value().to_string()),
        };
        if details.email.is_empty() || details.client_id.is_empty() || details.client_secret.is_empty() {
            self.problem = Some(t("Ony.Vault.Bitwarden.Missing").to_owned());
            return cx.notify();
        }
        if let Err(e) = bitwarden::endpoints(&details.server) {
            self.problem = Some(message(&e, ""));
            return cx.notify();
        }
        self.opening = true;
        self.problem = None;
        cx.notify();
        let (tx, rx) = futures::channel::oneshot::channel();
        {
            let details = details.clone();
            std::thread::spawn(move || {
                let _ = tx.send(bitwarden::open(&details, &device(), &|| false).map(|v| v.entries().len()));
            });
        }
        cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = rx.await else { return };
            let _ = this.update_in(cx, |f, window, cx| {
                f.opening = false;
                match result {
                    Ok(count) => {
                        let _ =
                            f.ws.update(cx, |w, cx| w.keep_sealed(Provider::Bitwarden, Some(details.to_text()), cx));
                        window.close_dialog(cx);
                        let body = tf("Ony.Vault.Bitwarden.Connected", &[&details.server_name(), &count.to_string()]);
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
        let _ = self.ws.update(cx, |w, cx| w.keep_sealed(Provider::Bitwarden, None, cx));
        window.close_dialog(cx);
    }
}

impl Render for BitwardenForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let field = |label: &'static str, input: &Entity<InputState>, masked: bool| {
            let input = Input::new(input).font_family(crate::fonts::MONO);
            div().flex().flex_col().gap_1().child(div().text_sm().child(t(label))).child(if masked {
                input.mask_toggle()
            } else {
                input
            })
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(t("Ony.Vault.Managers.Title")))
            .child(Label::new(t("Ony.Vault.Bitwarden.Intro")).text_sm())
            .child(field("Ony.Vault.Bitwarden.Server", &self.server, false))
            .child(field("Ony.Vault.Bitwarden.Email", &self.email, false))
            .child(field("Ony.Vault.Bitwarden.ClientId", &self.client_id, false))
            .child(field("Ony.Vault.Bitwarden.ClientSecret", &self.client_secret, true))
            .child(field("Ony.Vault.KeePass.MasterPassword", &self.password, true))
            .when_some(self.problem.clone(), |d, p| d.child(div().text_sm().text_color(cx.theme().danger).child(p)))
            .when(self.opening, |d| {
                d.child(div().text_sm().text_color(cx.theme().muted_foreground).child(t("Ony.Vault.Bitwarden.Opening")))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .pt_2()
                    .when(self.connected, |d| {
                        d.child(
                            Button::new("bw-forget")
                                .danger()
                                .label(t("Ony.Vault.Bitwarden.Forget"))
                                .on_click(cx.listener(|f, _, window, cx| f.forget(window, cx))),
                        )
                    })
                    .child(
                        Button::new("bw-cancel")
                            .label(t("Ony.Vault.Cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("bw-use")
                            .primary()
                            .disabled(self.opening)
                            .label(t("Ony.Vault.Bitwarden.Use"))
                            .on_click(cx.listener(|f, _, window, cx| f.attempt(window, cx))),
                    ),
            )
    }
}
