// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The master password: unlocking a protected file (mRemoteNXT's `UnlockSheet`), the
//! question for a file under mRemoteNG's built-in password, changing the password
//! (`ChangeMasterPasswordSheet`, without "Remove protection": Ony never writes a file the
//! built-in password opens), changing the cipher the passwords are sealed with, and the
//! notice that shows a new password once.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use ony_core::crypto::Scheme;
use ony_core::document::ProtectError;
use ony_core::master_password::{self, PolicyError};
use ony_platform::secrets;

use crate::dialogs::{self, Choice, Style};
use crate::startup::Created;
use crate::strings::{t, tf};
use crate::workspace::Workspace;

/// The text for a rule a chosen password breaks.
pub(crate) fn policy_text(e: &PolicyError) -> String {
    match e {
        PolicyError::BuiltInPassword => t("Ony.Master.BuiltIn").to_owned(),
        PolicyError::TooWeak(bits) => {
            tf("Ony.Master.TooWeak", &[&bits.to_string(), &master_password::MIN_ENTROPY_BITS.to_string()])
        }
        PolicyError::NoRandomness => e.to_string(),
    }
}

impl Workspace {
    /// Asks for the master password of a locked file.
    pub(crate) fn ask_unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked.is_none() || window.has_active_dialog(cx) {
            return;
        }
        let ws = cx.entity().downgrade();
        let name = self
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let form = cx.new(|cx| UnlockForm::new(ws, name, window, cx));
        #[cfg(feature = "screenshot")]
        LAST_UNLOCK.with(|l| *l.borrow_mut() = Some(form.downgrade()));
        let focus = form.read(cx).password.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            // Return where the password field does not take it (after a click on Remember,
            // which takes the focus) tries the password too. The dialog's own default closed
            // it, unlocking nothing and leaving the window empty.
            let on_ok = form.clone();
            dialog.w(px(440.)).close_button(false).overlay_closable(false).child(form.clone()).on_ok(
                move |_, window, cx| {
                    on_ok.update(cx, |f, cx| f.attempt(window, cx));
                    // `attempt` closes the dialog itself once the file is open.
                    false
                },
            )
        });
        focus.update(cx, |s, cx| s.focus(window, cx));
    }

    /// Tries a password on the locked file. Returns whether it opened.
    fn try_unlock(&mut self, password: &str, remember: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(data) = &self.locked else { return true };
        let Some(doc) = crate::startup::unlock(data, password) else { return false };
        if remember {
            if let Some(path) = &self.path {
                if let Err(e) = secrets::set_master_password(path, doc.master_password()) {
                    self.save_error = Some(e.to_string());
                }
            }
        }
        self.expanded = doc
            .cons()
            .all_nodes()
            .into_iter()
            .filter(|&n| doc.cons().expanded(n))
            .filter_map(|n| Some(doc.cons().get(n)?.id().to_owned()))
            .collect();
        let unreadable = doc.unreadable_secrets().len();
        self.doc = Some(doc);
        self.locked = None;
        self.refresh_tree(cx);
        // A file in mRemoteNG 1.75's encryption was moved to the current one in memory: it
        // is written that way on the next save.
        if unreadable > 0 {
            self.dirty = true;
            self.report_unreadable(window, cx);
        }
        cx.defer_in(window, |w, window, cx| w.after_unlock(window, cx));
        cx.notify();
        true
    }

    fn after_unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A locked confCons.xml is converted here instead of in after_open, which could not
        // see its format before the password opened it.
        if self.convert_if_imported(window, cx) {
            return;
        }
        // The tabs of last time, as for a file that opened without asking.
        self.restore_sessions(window, cx);
    }

    /// The question for a file under mRemoteNG's built-in password, which protects nothing:
    /// protect it now with a new random password, or keep it read-only.
    pub(crate) fn ask_protect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.doc.as_ref().is_some_and(|d| d.read_only().is_some()) {
            return;
        }
        let this = cx.entity().downgrade();
        let name = self
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        dialogs::ask(
            window,
            cx,
            t("Ony.Protect.Title"),
            tf(if secrets::enabled() { "Ony.Protect.Body" } else { "Ony.Protect.BodyNotKept" }, &[&name]),
            vec![
                Choice::cancel(t("Ony.Protect.KeepReadOnly")),
                Choice::new(t("Ony.Protect.Action"), Style::Primary, move |window, cx| {
                    let _ = this.update(cx, |w, cx| w.protect_now(window, cx));
                }),
            ],
        );
    }

    /// Protects the file with a new random password, keeps it, saves the file (after a
    /// backup) and shows the password once.
    pub(crate) fn protect_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.doc.as_mut() else { return };
        match doc.protect_with_generated() {
            Ok((password, unreadable)) => self.after_rekey(password, true, !unreadable.is_empty(), window, cx),
            Err(e) => self.save_error = Some(e.to_string()),
        }
        cx.notify();
    }

    /// Opens the dialog to change the master password.
    pub(crate) fn ask_change_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editable() || window.has_active_dialog(cx) {
            return;
        }
        let ws = cx.entity().downgrade();
        let form = cx.new(|cx| ChangeForm::new(ws, window, cx));
        window.open_dialog(cx, move |dialog, _, _| {
            dialog.w(px(480.)).close_button(false).overlay_closable(false).child(form.clone())
        });
    }

    /// Re-encrypts every stored password under a new master password. Returns the rule a
    /// chosen password breaks.
    fn change_password(
        &mut self,
        chosen: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(doc) = self.doc.as_mut() else { return Ok(()) };
        let result = match chosen {
            None => doc.protect_with_generated().map(|(p, u)| (p, u, true)),
            Some(p) => doc.protect_with_chosen(p).map(|u| (p.to_owned(), u, false)),
        };
        match result {
            Ok((password, unreadable, generated)) => {
                self.after_rekey(password, generated, !unreadable.is_empty(), window, cx);
                Ok(())
            }
            Err(ProtectError::Policy(e)) => Err(policy_text(&e)),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Opens the dialog to change the cipher the stored passwords are sealed with.
    pub(crate) fn ask_change_encryption(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editable() || window.has_active_dialog(cx) {
            return;
        }
        let Some(current) = self.doc.as_ref().map(|d| d.scheme()) else { return };
        let ws = cx.entity().downgrade();
        let form = cx.new(|_| EncryptionForm { ws, current, chosen: current, error: None });
        window.open_dialog(cx, move |dialog, _, _| {
            dialog.w(px(480.)).close_button(false).overlay_closable(false).child(form.clone())
        });
    }

    /// Seals every stored password again in `scheme`, under the same master password, and
    /// saves the file.
    pub(crate) fn change_encryption(
        &mut self,
        scheme: Scheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(doc) = self.doc.as_mut() else { return Ok(()) };
        let unreadable = doc.change_scheme(scheme).map_err(|e| e.to_string())?;
        self.dirty = true;
        self.save_now(cx);
        if !unreadable.is_empty() {
            self.report_unreadable(window, cx);
        }
        self.refresh_tree(cx);
        cx.notify();
        Ok(())
    }

    /// After the passwords moved to a new master password: keep it, save, and show it.
    fn after_rekey(
        &mut self,
        password: String,
        show: bool,
        unreadable: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kept = match &self.path {
            Some(p) => secrets::set_master_password(p, &password).map_err(|e| e.to_string()),
            None => Ok(()),
        };
        self.dirty = true;
        self.save_now(cx);
        if show {
            if let Some(path) = self.path.clone() {
                self.shown_password = Some((path, Created { password, kept }));
            }
        } else if let (Err(e), true) = (kept, secrets::enabled()) {
            self.save_error = Some(e);
        }
        if unreadable {
            self.report_unreadable(window, cx);
        }
        self.refresh_tree(cx);
        cx.notify();
    }

    /// Names the connections whose stored passwords did not open with the old password and
    /// were emptied.
    fn report_unreadable(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = &self.doc else { return };
        let list = doc.unreadable_secrets();
        let mut names: Vec<String> =
            list.iter().filter_map(|(n, _)| doc.cons().get(*n).map(|x| x.name().to_owned())).collect();
        names.dedup();
        let body = format!("{}\n\n{}", tf("Legacy.Unreadable", &[&list.len().to_string()]), names.join("\n"));
        dialogs::ask(window, cx, t("Legacy.UnreadableTitle"), body, vec![Choice::new("OK", Style::Primary, |_, _| {})]);
    }

    /// The notice for a master password shown once: where the file is, the password, and
    /// whether the secret store kept it.
    pub(crate) fn render_shown_password(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let (path, created) = self.shown_password.as_ref()?;
        let password = created.password.clone();
        let kept = match &created.kept {
            Ok(()) => t("Ony.Password.Kept").to_owned(),
            Err(_) if !secrets::enabled() => t("Ony.Password.NotKeptOff").to_owned(),
            Err(e) => tf("Ony.Password.NotKept", &[e]),
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .border_b_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().secondary)
                .child(Label::new(tf("Ony.Password.For", &[&path.display().to_string()])))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(Label::new(t("Ony.Password.Label")))
                        .child(
                            div().font_family(crate::fonts::MONO).text_lg().child(master_password::grouped(&password)),
                        )
                        .child(Button::new("shown-copy").small().label(t("Ony.Password.Copy")).on_click({
                            let password = password.clone();
                            move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(password.clone()))
                        }))
                        .child(Button::new("shown-save").small().label(t("Ony.Password.SaveToFile")).on_click({
                            let (password, path) = (password.clone(), path.clone());
                            move |_, _, cx| save_password_file(&path, &password, cx)
                        }))
                        .child(Button::new("shown-done").small().primary().label(t("Ony.Password.Done")).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.shown_password = None;
                                cx.notify()
                            }),
                        )),
                )
                .child(Label::new(kept).text_xs()),
        )
    }
}

/// "Save to file…": the password in a text file the person chooses, written 0600.
fn save_password_file(file: &std::path::Path, password: &str, cx: &mut App) {
    let dir = dirs_home().unwrap_or_else(std::env::temp_dir);
    let name = format!(
        "{} master password.txt",
        file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Ony".into())
    );
    let chosen = cx.prompt_for_new_path(&dir, Some(&name));
    let text = format!("{}\n{}\n{}\n", file.display(), password, master_password::grouped(password));
    cx.spawn(async move |_| {
        if let Ok(Ok(Some(path))) = chosen.await {
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            if let Ok(mut f) = options.open(&path) {
                let _ = std::io::Write::write_all(&mut f, text.as_bytes());
            }
        }
    })
    .detach();
}

fn dirs_home() -> Option<std::path::PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(Into::into)
}

#[cfg(feature = "screenshot")]
thread_local! {
    static LAST_UNLOCK: std::cell::RefCell<Option<WeakEntity<UnlockForm>>> = const { std::cell::RefCell::new(None) };
}

/// For the screenshot tool: types `password` into the open unlock dialog, sets Remember,
/// and presses Unlock, as a person would.
#[cfg(feature = "screenshot")]
pub(crate) fn unlock_for_test(password: &str, remember: bool, window: &mut Window, cx: &mut App) -> bool {
    let Some(form) = LAST_UNLOCK.with(|l| l.borrow().as_ref().and_then(|f| f.upgrade())) else { return false };
    let input = form.update(cx, |f, cx| {
        f.password.update(cx, |s, cx| s.set_value(password.to_owned(), window, cx));
        f.remember = remember;
        f.password.clone()
    });
    if remember {
        form.update(cx, |f, cx| f.attempt(window, cx));
    } else {
        // As after a click on Remember: the focus is elsewhere in the dialog, and Return is
        // pressed there.
        for _ in 0..4 {
            if !input.read(cx).focus_handle(cx).is_focused(window) {
                break;
            }
            window.focus_next(cx);
        }
        eprintln!("screenshot: focus left the password field: {}", !input.read(cx).focus_handle(cx).is_focused(window));
        window.dispatch_keystroke(gpui_kit::Keystroke::parse("enter").expect("a key"), cx);
    }
    true
}

/// The unlock dialog's content.
pub struct UnlockForm {
    ws: WeakEntity<Workspace>,
    name: String,
    password: Entity<InputState>,
    remember: bool,
    wrong: bool,
    _sub: Subscription,
}

impl UnlockForm {
    fn new(ws: WeakEntity<Workspace>, name: String, window: &mut Window, cx: &mut Context<Self>) -> UnlockForm {
        let password = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(t("Editor.Field.Password")));
        let sub = cx.subscribe_in(&password, window, |this, _, e: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = e {
                this.attempt(window, cx);
            }
        });
        let remember = ony_platform::secrets::enabled();
        UnlockForm { ws, name, password, remember, wrong: false, _sub: sub }
    }

    fn attempt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.password.read(cx).value().to_string();
        if typed.is_empty() {
            return;
        }
        let remember = self.remember;
        // The dialog closes first: unlocking may open another (the tabs of last time).
        let ok = self.ws.update(cx, |w, cx| w.try_unlock(&typed, remember, window, cx)).unwrap_or(true);
        if ok {
            window.close_dialog(cx);
        } else {
            self.wrong = true;
            self.password.update(cx, |s, cx| s.set_value("", window, cx));
            cx.notify();
        }
    }
}

impl Render for UnlockForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(t("Unlock.Title")))
            .child(Label::new(tf("Unlock.Body", &[&self.name])).text_sm())
            .child(Input::new(&self.password).mask_toggle().font_family(crate::fonts::MONO))
            .when(self.wrong, |d| d.child(div().text_sm().text_color(cx.theme().danger).child(t("Unlock.Wrong"))))
            // Only when Ony may keep passwords at all (Settings ▸ Saving).
            .when(ony_platform::secrets::enabled(), |d| {
                d.child(Checkbox::new("remember").label(t("Ony.Unlock.Remember")).checked(self.remember).on_click(
                    cx.listener(|this, checked: &bool, window, cx| {
                        this.remember = *checked;
                        // Back to the password, so Return still unlocks.
                        this.password.update(cx, |s, cx| s.focus(window, cx));
                        cx.notify();
                    }),
                ))
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("unlock-cancel")
                            .label(t("Delete.Cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("unlock")
                            .primary()
                            .label(t("Unlock.Action"))
                            .on_click(cx.listener(|this, _, window, cx| this.attempt(window, cx))),
                    ),
            )
    }
}

/// The change-password dialog's content: a new random password first, or one typed twice.
pub struct ChangeForm {
    ws: WeakEntity<Workspace>,
    new: Entity<InputState>,
    confirm: Entity<InputState>,
    error: Option<String>,
}

impl ChangeForm {
    fn new(ws: WeakEntity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> ChangeForm {
        let new = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(t("Master.New")));
        let confirm = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(t("Master.Confirm")));
        cx.observe(&new, |_, _, cx| cx.notify()).detach();
        cx.observe(&confirm, |_, _, cx| cx.notify()).detach();
        ChangeForm { ws, new, confirm, error: None }
    }

    fn apply(&mut self, chosen: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.ws.update(cx, |w, cx| w.change_password(chosen.as_deref(), window, cx)).unwrap_or(Ok(()));
        match result {
            Ok(()) => window.close_dialog(cx),
            Err(e) => {
                self.error = Some(e);
                cx.notify();
            }
        }
    }
}

impl Render for ChangeForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let new = self.new.read(cx).value().to_string();
        let confirm = self.confirm.read(cx).value().to_string();
        let mismatch = !confirm.is_empty() && new != confirm;
        let bits = master_password::entropy_bits(&new);
        let strong = bits >= master_password::MIN_ENTROPY_BITS;
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(t("Master.ChangeTitle")))
            .child(Label::new(t("Master.ChangeBody")).text_sm())
            .child(
                Button::new("generate")
                    .primary()
                    .label(t("Ony.Master.Generate"))
                    .on_click(cx.listener(|this, _, window, cx| this.apply(None, window, cx))),
            )
            .child(Label::new(t("Ony.Master.OrChoose")).text_xs())
            .child(Input::new(&self.new).mask_toggle().font_family(crate::fonts::MONO))
            .child(Input::new(&self.confirm).mask_toggle().font_family(crate::fonts::MONO))
            .when(!new.is_empty(), |d| {
                let text =
                    tf("Ony.Master.Entropy", &[&bits.to_string(), &master_password::MIN_ENTROPY_BITS.to_string()]);
                let color = if strong { cx.theme().success } else { cx.theme().danger };
                d.child(div().text_sm().text_color(color).child(text))
            })
            .when(mismatch, |d| d.child(div().text_sm().text_color(cx.theme().danger).child(t("Master.Mismatch"))))
            .when_some(self.error.clone(), |d, e| d.child(div().text_sm().text_color(cx.theme().danger).child(e)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("change-cancel")
                            .label(t("Delete.Cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("change-apply")
                            .label(t("Master.Apply"))
                            .disabled(!strong || new != confirm)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let chosen = this.new.read(cx).value().to_string();
                                this.apply(Some(chosen), window, cx)
                            })),
                    ),
            )
    }
}

/// The name a scheme goes by in the dialog.
pub(crate) fn scheme_name(s: Scheme) -> &'static str {
    match s {
        Scheme::AesGcm => "AES-256-GCM",
        Scheme::ChaCha20Poly1305 => "ChaCha20-Poly1305",
    }
}

/// The dialog to change the cipher: the two schemes, the one in use marked.
pub struct EncryptionForm {
    ws: WeakEntity<Workspace>,
    current: Scheme,
    chosen: Scheme,
    error: Option<String>,
}

impl EncryptionForm {
    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let scheme = self.chosen;
        let result = self.ws.update(cx, |w, cx| w.change_encryption(scheme, window, cx)).unwrap_or(Ok(()));
        match result {
            Ok(()) => window.close_dialog(cx),
            Err(e) => {
                self.error = Some(e);
                cx.notify();
            }
        }
    }
}

impl Render for EncryptionForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let options = Scheme::ALL.into_iter().map(|s| {
            let (key, note) = match s {
                Scheme::AesGcm => ("aes", t("Ony.Encryption.AesNote")),
                Scheme::ChaCha20Poly1305 => ("chacha", t("Ony.Encryption.ChaChaNote")),
            };
            let label = if s == self.current {
                tf("Ony.Encryption.InUse", &[scheme_name(s)])
            } else {
                scheme_name(s).to_owned()
            };
            let button = Button::new(key).label(label).w_full().on_click(cx.listener(move |this, _, _, cx| {
                this.chosen = s;
                cx.notify();
            }));
            let button = if s == self.chosen { button.primary() } else { button.outline() };
            div().flex().flex_col().gap_1().child(button).child(Label::new(note).text_xs())
        });
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(t("Ony.Encryption.Title")))
            .child(Label::new(t("Ony.Encryption.Body")).text_sm())
            .children(options)
            .when_some(self.error.clone(), |d, e| d.child(div().text_sm().text_color(cx.theme().danger).child(e)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("encryption-cancel")
                            .label(t("Delete.Cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("encryption-apply")
                            .label(t("Master.Apply"))
                            .disabled(self.chosen == self.current)
                            .on_click(cx.listener(|this, _, window, cx| this.apply(window, cx))),
                    ),
            )
    }
}

impl Workspace {
    /// A new file: asks for its master password, with a random one filled in, then makes it.
    pub(crate) fn ask_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.to_create || window.has_active_dialog(cx) {
            return;
        }
        let Some(path) = self.path.clone() else { return };
        let ws = cx.entity().downgrade();
        let form = cx.new(|cx| CreateForm::new(ws, path, window, cx));
        let focus = form.read(cx).password.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .w(px(520.))
                .close_button(false)
                .overlay_closable(false)
                // Escape is Cancel: nothing was written, and the new file's window goes away.
                .on_cancel(|_, window, _| {
                    window.remove_window();
                    false
                })
                .child(form.clone())
        });
        focus.update(cx, |s, cx| s.focus(window, cx));
    }

    /// For the screenshot tool: Create in the new-file dialog, with a new random password.
    #[allow(dead_code)]
    pub(crate) fn accept_create_for_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Ok(p) = master_password::generate() {
            if self.create_now(&p, window, cx).is_ok() {
                window.close_dialog(cx);
            }
        }
    }

    /// Makes the file with the password settled on. The error, for the dialog, otherwise.
    fn create_now(&mut self, password: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let Some(path) = self.path.clone() else { return Ok(()) };
        let (doc, created) = crate::startup::create_with(&path, password)?;
        self.doc = Some(doc);
        self.to_create = false;
        // The person saw the password as they chose it; the notice stays for when the secret
        // store could not keep it, as then Ony asks for it next time.
        if created.kept.is_err() {
            self.shown_password = Some((path, created));
        }
        self.refresh_tree(cx);
        // After this update: it reads every window's workspace, this one included.
        cx.defer(crate::app::remember_open_documents);
        let _ = window;
        cx.notify();
        Ok(())
    }
}

/// The new-file dialog: the master password, a random one filled in and shown, which can be
/// replaced by another random one or by one's own.
pub struct CreateForm {
    ws: WeakEntity<Workspace>,
    path: std::path::PathBuf,
    password: Entity<InputState>,
    error: Option<String>,
    copied: bool,
    _sub: Subscription,
}

impl CreateForm {
    fn new(
        ws: WeakEntity<Workspace>,
        path: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CreateForm {
        // Shown, not masked: it is to be read and written down, and a typo in one's own is
        // seen before the file is sealed with it.
        let password = cx.new(|cx| InputState::new(window, cx).placeholder(t("Master.New")));
        let sub = cx.subscribe_in(&password, window, |this, _, e: &InputEvent, window, cx| match e {
            InputEvent::PressEnter { .. } => this.create(window, cx),
            InputEvent::Change => {
                this.error = None;
                this.copied = false;
                cx.notify();
            }
            _ => {}
        });
        let mut form = CreateForm { ws, path, password, error: None, copied: false, _sub: sub };
        form.regenerate(window, cx);
        form
    }

    fn regenerate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match master_password::generate() {
            Ok(p) => self.password.update(cx, |s, cx| s.set_value(p, window, cx)),
            Err(e) => self.error = Some(e.to_string()),
        }
        self.copied = false;
        cx.notify();
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let password = self.password.read(cx).value().to_string();
        let result = self.ws.update(cx, |w, cx| w.create_now(&password, window, cx)).unwrap_or(Ok(()));
        match result {
            Ok(()) => window.close_dialog(cx),
            Err(e) => {
                self.error = Some(e);
                cx.notify();
            }
        }
    }
}

impl Render for CreateForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let password = self.password.read(cx).value().to_string();
        let bits = master_password::entropy_bits(&password);
        let strong = bits >= master_password::MIN_ENTROPY_BITS;
        let entropy = tf("Ony.Master.Entropy", &[&bits.to_string(), &master_password::MIN_ENTROPY_BITS.to_string()]);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(t("Ony.Create.Title")))
            .child(Label::new(tf("Ony.Create.Body", &[&self.path.display().to_string()])).text_sm())
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(
                        div().flex_1().child(Input::new(&self.password).mask_toggle().font_family(crate::fonts::MONO)),
                    )
                    .child(
                        Button::new("create-regenerate")
                            .ghost()
                            .icon(IconName::Redo)
                            .tooltip(t("Ony.Create.Regenerate"))
                            .on_click(cx.listener(|this, _, window, cx| this.regenerate(window, cx))),
                    )
                    .child(
                        Button::new("create-copy")
                            .ghost()
                            .icon(if self.copied { IconName::Check } else { IconName::Copy })
                            .tooltip(t("Ony.Password.Copy"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let text = this.password.read(cx).value().to_string();
                                cx.write_to_clipboard(ClipboardItem::new_string(text));
                                this.copied = true;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div().text_sm().text_color(if strong { cx.theme().success } else { cx.theme().danger }).child(entropy),
            )
            .child(
                Label::new(t(if secrets::enabled() { "Ony.Create.Note" } else { "Ony.Create.NoteNotKept" })).text_xs(),
            )
            .when_some(self.error.clone(), |d, e| {
                d.child(div().text_sm().text_color(cx.theme().danger).whitespace_normal().child(e))
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(Button::new("create-cancel").label(t("Delete.Cancel")).on_click(|_, window, _| {
                        // Nothing was written: the window for the file goes away.
                        window.remove_window();
                    }))
                    .child(
                        Button::new("create-go")
                            .primary()
                            .label(t("Ony.Create.Action"))
                            .disabled(!strong)
                            .on_click(cx.listener(|this, _, window, cx| this.create(window, cx))),
                    ),
            )
    }
}
