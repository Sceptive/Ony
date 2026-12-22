// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Quick Connect's questions. Return in the field asks which protocol to use (unless the
//! text names one, as `ssh://host` does), then:
//!
//! - for an address, asks for what that protocol signs in with, with the protocol's other
//!   settings folded away under Advanced, and connects with the connection kept out of the
//!   file (Connect) or put in it first (Save and Connect);
//! - for a network or a range of addresses, scans it with a progress bar and Stop, and what
//!   answers goes into a folder of the file.
//!
//! One dialog, which moves from the first question to the second. The password can come
//! from a password manager instead (Password from), as a connection's in the editor.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::*;
use gpui_kit::*;
use ony_core::model::{default_port, DB_NAME_ATTRIBUTE, DB_TLS_ATTRIBUTE, DB_TRUST_CERT_ATTRIBUTE};
use ony_core::quick_connect::{self, Address, HistoryEntry, PROTOCOLS};
use ony_scan::{Range, TooWide};

use ony_vault::entries::Entry;
use ony_vault::Provider;

use crate::strings::{t, tf};
use crate::workspace::{protocol_label, Workspace};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Step {
    Protocol,
    SignIn,
    Scan,
}

/// What was typed: an address to connect to, or a network to scan.
enum Target {
    Address(Address),
    Network(Result<Range, TooWide>),
}

pub(crate) struct QuickDialog {
    ws: WeakEntity<Workspace>,
    text: String,
    target: Target,
    pub(crate) step: Step,
    pub(crate) protocol: String,
    focus: FocusHandle,
    pub(crate) user: Entity<InputState>,
    pub(crate) password: Entity<InputState>,
    pub(crate) domain: Entity<InputState>,
    /// The database, or for SMB the share.
    pub(crate) database: Entity<InputState>,
    /// SMB: the folder in the share that the address named after it.
    smb_folder: String,
    pub(crate) port: Entity<InputState>,
    pub(crate) key_file: Entity<InputState>,
    /// SSH: how it signs in (see `editor::SSH_AUTH_MODES`).
    pub(crate) auth: String,
    /// The password manager's entry the password comes from, when one was picked.
    pub(crate) vault: Option<(Provider, Entry)>,
    advanced: bool,
    colors: String,
    clipboard: bool,
    view_only: bool,
    pub(crate) tls: String,
    trust: bool,
    /// The file can take a new connection: Save and Connect, and a scan, need that.
    pub(crate) savable: bool,
    /// Why the question cannot go on as it is.
    pub(crate) error: Option<String>,
    /// The scan's port and the folder its finds go into, once it started.
    scanning: Option<(u16, String)>,
    _subscriptions: Vec<Subscription>,
}

/// Opens the questions for `text`, typed into Quick Connect; nothing when it is neither an
/// address nor a network.
pub(crate) fn open(
    ws: WeakEntity<Workspace>,
    text: &str,
    w: &Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<WeakEntity<QuickDialog>> {
    let target = match Range::parse(text) {
        Some(range) => Target::Network(range),
        None => Target::Address(Address::parse(text)?),
    };
    let view = cx.new(|cx| QuickDialog::new(ws, text, target, w, window, cx));
    let (ok, cancel, later) = (view.downgrade(), view.downgrade(), view.downgrade());
    let shown = view.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let (ok, cancel) = (ok.clone(), cancel.clone());
        dialog
            .w(px(520.))
            .close_button(false)
            .overlay_closable(false)
            // Return, where no field takes it: the step's main button.
            .on_ok(move |_, window, cx| {
                let _ = ok.update(cx, |d, cx| d.confirm(window, cx));
                false
            })
            // Escape, or Cancel: a scan under way stops; what it found stays.
            .on_cancel(move |_, _, cx| {
                let _ = cancel.update(cx, |d, cx| d.stop(cx));
                true
            })
            .child(shown.clone())
    });
    window.defer(cx, move |window, cx| {
        let _ = later.update(cx, |d, cx| d.focus_step(window, cx));
    });
    Some(view.downgrade())
}

impl QuickDialog {
    fn new(
        ws: WeakEntity<Workspace>,
        text: &str,
        target: Target,
        w: &Workspace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> QuickDialog {
        let mut field = |cx: &mut Context<Self>, value: &str, masked: bool| {
            cx.new(|cx| InputState::new(window, cx).masked(masked).default_value(value.to_owned()))
        };
        let (mut user, mut domain) = (String::new(), String::new());
        let mut protocol = w.quick_protocol.clone();
        let mut step = Step::Protocol;
        let mut error = None;
        match &target {
            Target::Address(a) => {
                let (d, u) = a.user.split_once('\\').unwrap_or(("", &a.user));
                (user, domain) = (u.to_owned(), d.to_owned());
                // The protocol the address names, or a standard port, or the history's.
                if let Some(p) = quick_connect::protocol_to_connect(text, &w.quick_history, &w.quick_protocol) {
                    protocol = p;
                }
                if a.protocol.is_some() {
                    step = Step::SignIn;
                }
            }
            Target::Network(Err(TooWide::Addresses(count))) => {
                let most = ony_scan::MOST_ADDRESSES;
                error = Some(tf("Ony.Scan.TooWide.Body", &[&count.to_string(), &most.to_string()]));
            }
            Target::Network(Ok(_)) => {
                if !w.editable() {
                    error = Some(t("Ony.QuickAsk.ScanNeedsFile").to_owned());
                }
            }
        }
        if !PROTOCOLS.contains(&protocol.as_str()) {
            protocol = PROTOCOLS[0].to_owned();
        }
        let (smb_share, smb_folder) = quick_connect::smb_path_in(text);
        let database = quick_connect::database_in(text).unwrap_or(smb_share);
        let user = field(cx, &user, false);
        let password = field(cx, "", true);
        let domain = field(cx, &domain, false);
        let database = field(cx, &database, false);
        let port = field(cx, "", false);
        let key_file = field(cx, &w.quick_identity, false);
        // Return in a field connects, as Connect does.
        let mut subscriptions = Vec::new();
        for input in [&user, &password, &domain, &database, &port, &key_file] {
            subscriptions.push(cx.subscribe_in(input, window, |this, _, e: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = e {
                    this.confirm(window, cx);
                }
            }));
        }
        // The scan's progress is the workspace's.
        if let Some(ws) = ws.upgrade() {
            subscriptions.push(cx.observe(&ws, |_, _, cx| cx.notify()));
        }
        let auth = if crate::editor::SSH_AUTH_MODES.contains(&w.quick_auth.as_str()) {
            w.quick_auth.clone()
        } else {
            "auto".to_owned()
        };
        let mut d = QuickDialog {
            ws,
            text: text.to_owned(),
            target,
            step,
            protocol,
            focus: cx.focus_handle(),
            user,
            password,
            domain,
            database,
            smb_folder,
            port,
            key_file,
            auth,
            vault: None,
            advanced: false,
            colors: "Colors32Bit".to_owned(),
            clipboard: true,
            view_only: false,
            tls: "require".to_owned(),
            trust: false,
            savable: w.editable(),
            error,
            scanning: None,
            _subscriptions: subscriptions,
        };
        if d.step == Step::SignIn {
            d.fill_port(window, cx);
        }
        d
    }

    /// The entry picked in a password manager, for the password (and the user name when none
    /// is typed).
    pub(crate) fn use_entry(&mut self, provider: Provider, entry: Entry, cx: &mut Context<Self>) {
        self.vault = Some((provider, entry));
        cx.notify();
    }

    /// Password from › a manager: its entries, to pick one from.
    pub(crate) fn choose_entry(&mut self, provider: Provider, window: &mut Window, cx: &mut Context<Self>) {
        let host = self.address().map(|a| a.host.clone()).unwrap_or_default();
        let quick = cx.entity().downgrade();
        let _ = self.ws.update(cx, |w, cx| w.choose_for_quick(provider, (host.clone(), host), quick, window, cx));
    }

    fn address(&self) -> Option<&Address> {
        match &self.target {
            Target::Address(a) => Some(a),
            Target::Network(_) => None,
        }
    }

    /// The port shown once the protocol is known: the one typed, or the protocol's own.
    fn fill_port(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.address().and_then(|a| a.port).map(i64::from);
        let port = typed.unwrap_or_else(|| default_port(&self.protocol));
        let shown = if port > 0 { port.to_string() } else { String::new() };
        self.port.update(cx, |s, cx| s.set_value(shown, window, cx));
    }

    /// The keyboard where the step starts: the protocols, or the first field to fill.
    fn focus_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.step {
            Step::Protocol | Step::Scan => window.focus(&self.focus, cx),
            Step::SignIn => {
                let user_first = self.user.read(cx).value().is_empty();
                let field = if user_first { &self.user } else { &self.password };
                field.update(cx, |s, cx| s.focus(window, cx));
            }
        }
    }

    pub(crate) fn choose(&mut self, protocol: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.protocol = protocol.to_owned();
        self.confirm(window, cx);
    }

    /// Return, or the step's main button.
    pub(crate) fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.step {
            Step::Protocol => {
                if self.error.is_some() {
                    return;
                }
                if let Target::Network(Ok(range)) = &self.target {
                    let (range, text, protocol) = (*range, self.text.clone(), self.protocol.clone());
                    let started =
                        self.ws.update(cx, |w, cx| w.start_scan(range, &text, &protocol, window, cx)).ok().flatten();
                    match started {
                        Some(port) => {
                            self.scanning = Some((port, format!("{range} ({protocol})")));
                            self.step = Step::Scan;
                        }
                        None => self.error = Some(t("Ony.QuickAsk.NoPort").to_owned()),
                    }
                } else {
                    self.step = Step::SignIn;
                    self.fill_port(window, cx);
                    self.focus_step(window, cx);
                }
            }
            Step::SignIn => self.connect(false, window, cx),
            Step::Scan => {
                if !self.scan_running(cx) {
                    window.close_dialog(cx);
                }
            }
        }
        cx.notify();
    }

    /// Escape or Cancel: a scan under way stops.
    pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
        if self.scan_running(cx) {
            let _ = self.ws.update(cx, |w, cx| w.stop_scan(cx));
        }
    }

    fn scan_running(&self, cx: &App) -> bool {
        self.ws.upgrade().is_some_and(|w| w.read(cx).scan_progress().is_some())
    }

    fn is_database(&self) -> bool {
        ony_db::Engine::from_protocol(&self.protocol).is_some()
    }

    /// The connection as the questions were answered.
    pub(crate) fn made(&self, cx: &App) -> Option<(ony_core::model::Node, String, HistoryEntry)> {
        let address = self.address()?;
        let p = self.protocol.as_str();
        let value = |s: &Entity<InputState>| s.read(cx).value().trim().to_owned();
        let mut node = address.make_connection(p);
        let mut set = |key: &str, inherit: &str, v: &str| {
            node.set_attr(key, v);
            node.set_attr(inherit, "false");
        };
        if let Ok(port) = value(&self.port).parse::<u16>() {
            set("Port", "InheritPort", &port.to_string());
        }
        set("Username", "InheritUsername", &value(&self.user));
        set("Password", "InheritPassword", "");
        match p {
            "RDP" => {
                set("Domain", "InheritDomain", &value(&self.domain));
                set("Colors", "InheritColors", &self.colors);
                set("RedirectClipboard", "InheritRedirectClipboard", if self.clipboard { "true" } else { "false" });
            }
            "VNC" => {
                set("VNCViewOnly", "InheritVNCViewOnly", if self.view_only { "true" } else { "false" });
            }
            "SSH2" => {
                let key = if self.auth == "key" { value(&self.key_file) } else { String::new() };
                crate::workspace::quick_connect_sign_in(&mut node, &self.auth, &key);
            }
            "SMB" => {
                use ony_core::model::{INHERIT_SMB_FOLDER_ATTRIBUTE, INHERIT_SMB_SHARE_ATTRIBUTE};
                set("Domain", "InheritDomain", &value(&self.domain));
                let share = value(&self.database);
                set(ony_core::model::SMB_SHARE_ATTRIBUTE, INHERIT_SMB_SHARE_ATTRIBUTE, &share);
                let folder = if share.is_empty() { "" } else { self.smb_folder.as_str() };
                set(ony_core::model::SMB_FOLDER_ATTRIBUTE, INHERIT_SMB_FOLDER_ATTRIBUTE, folder);
            }
            _ if self.is_database() => {
                set(DB_NAME_ATTRIBUTE, ony_core::model::INHERIT_DB_NAME_ATTRIBUTE, &value(&self.database));
                set(DB_TLS_ATTRIBUTE, ony_core::model::INHERIT_DB_TLS_ATTRIBUTE, &self.tls);
                set(
                    DB_TRUST_CERT_ATTRIBUTE,
                    ony_core::model::INHERIT_DB_TRUST_CERT_ATTRIBUTE,
                    if self.trust { "true" } else { "false" },
                );
            }
            _ => {}
        }
        if let Some((provider, entry)) = &self.vault {
            if let Some((reference, title)) = crate::vault::reference_of(*provider, entry) {
                node.set_attr(ony_vault::PROVIDER_ATTRIBUTE, provider.attribute_value());
                node.set_attr("InheritExternalCredentialProvider", "false");
                node.set_attr(ony_vault::REFERENCE_ATTRIBUTE, reference);
                node.set_attr("InheritUserViaAPI", "false");
                if let Some(title) = title {
                    node.set_attr(crate::vault::ENTRY_TITLE_ATTRIBUTE, title);
                }
            }
        }
        // A manager's password is read as the connection opens; none is typed then.
        let password = if self.vault.is_some() { String::new() } else { self.password.read(cx).value().to_string() };
        let entry = HistoryEntry::new(&address.without_protocol(), p);
        Some((node, password, entry))
    }

    /// Connect, or Save and Connect.
    pub(crate) fn connect(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        if save && !self.savable {
            return;
        }
        let Some((node, password, entry)) = self.made(cx) else { return };
        if self.protocol == "SSH2" {
            let (auth, key) = (self.auth.clone(), self.key_file.read(cx).value().trim().to_owned());
            let _ = self.ws.update(cx, |w, cx| w.quick_set_auth(&auth, &key, cx));
        }
        // Closed first: the connection may ask something of its own in a dialog.
        window.close_dialog(cx);
        let result = self.ws.update(cx, |w, cx| w.quick_connect_made(node, &password, save, entry, window, cx));
        if let Ok(Err(e)) = result {
            let _ = self.ws.update(cx, |w, cx| {
                w.save_error = Some(e);
                cx.notify();
            });
        }
    }

    /// Choose… beside the key file: the system's file dialog, its answer into the field.
    fn choose_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("Ony.QuickConnect.ChooseKey").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update_in(cx, |d, window, cx| {
                d.auth = "key".to_owned();
                d.key_file.update(cx, |s, cx| s.set_value(path.display().to_string(), window, cx));
                cx.notify();
            });
        })
        .detach();
    }
}

/// A label and its control, as the editor's rows are.
fn row(label: &str, control: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(div().w(px(130.)).flex_none().text_sm().child(label.to_owned()))
        .child(div().flex_1().min_w_0().child(control))
}

impl QuickDialog {
    fn title(&self) -> String {
        let host = self.address().map(|a| a.host_and_port()).unwrap_or_else(|| self.text.clone());
        match (self.step, &self.target) {
            (Step::Protocol, Target::Network(_)) => tf("Ony.QuickAsk.ScanTitle", &[&self.text]),
            (Step::Protocol, Target::Address(_)) => tf("Ony.QuickAsk.ProtocolTitle", &[&host]),
            (Step::SignIn, _) => tf("Ony.QuickAsk.SignInTitle", &[&host, &protocol_label(&self.protocol)]),
            (Step::Scan, _) => tf("Ony.QuickAsk.ScanningTitle", &[&self.text]),
        }
    }

    fn protocol_step(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let current = self.protocol.clone();
        let buttons = PROTOCOLS.iter().enumerate().map(|(i, p)| {
            let picture = crate::sidebar::protocol_picture(p);
            let b = Button::new(("quick-protocol", i)).w_full();
            // The one Return takes stands out.
            let b = if *p == current { b.primary() } else { b.outline() };
            b.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(crate::sidebar::picture(picture).small().flex_none())
                    .child(protocol_label(p)),
            )
            .on_click(cx.listener(move |d, _, window, cx| d.choose(p, window, cx)))
        });
        let grid = div()
            .id("quick-protocols")
            .track_focus(&self.focus)
            .grid()
            .grid_cols(3)
            .gap_2()
            .children(buttons)
            // Arrows move along the protocols; Return takes the one marked.
            .on_key_down(cx.listener(|d, e: &KeyDownEvent, _, cx| {
                let at = PROTOCOLS.iter().position(|p| *p == d.protocol).unwrap_or(0) as isize;
                let by = match e.keystroke.key.as_str() {
                    "left" => -1,
                    "right" => 1,
                    "up" => -3,
                    "down" => 3,
                    _ => return,
                };
                let next = (at + by).clamp(0, PROTOCOLS.len() as isize - 1) as usize;
                d.protocol = PROTOCOLS[next].to_owned();
                cx.stop_propagation();
                cx.notify();
            }));
        vec![grid.into_any_element()]
    }

    /// Password from: typed here, or a password manager's entry, picked from its list.
    fn password_from(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let chosen = self.vault.as_ref().map(|(p, _)| *p);
        let label = chosen.map_or_else(|| t("Ony.QuickAsk.Typed").to_owned(), |p| p.name().to_owned());
        let this = cx.entity().downgrade();
        let from = Button::new("quick-vault").outline().small().label(label).icon(IconName::ChevronDown).dropdown_menu(
            move |menu, _, _| {
                let typed = this.clone();
                let mut menu = menu.item(
                    PopupMenuItem::new(t("Ony.QuickAsk.Typed")).checked(chosen.is_none()).on_click(move |_, _, cx| {
                        let _ = typed.update(cx, |d, cx| {
                            d.vault = None;
                            cx.notify();
                        });
                    }),
                );
                for provider in Provider::ALL.into_iter().filter(|p| p.supported()) {
                    let this = this.clone();
                    menu = menu.item(PopupMenuItem::new(provider.name()).checked(chosen == Some(provider)).on_click(
                        move |_, window, cx| {
                            let _ = this.update(cx, |d, cx| d.choose_entry(provider, window, cx));
                        },
                    ));
                }
                menu
            },
        );
        let mut rows = vec![row(t("Ony.Editor.PasswordFrom"), from).into_any_element()];
        if let Some((provider, entry)) = self.vault.clone() {
            let change = Button::new("quick-vault-change")
                .small()
                .label(t("Ony.QuickAsk.Choose"))
                .on_click(cx.listener(move |d, _, window, cx| d.choose_entry(provider, window, cx)));
            let shown = crate::vault::reference_of(provider, &entry)
                .and_then(|(_, title)| title)
                .unwrap_or_else(|| entry.title.clone());
            rows.push(
                row(
                    t("Ony.Editor.Entry"),
                    div().flex().gap_2().items_center().child(div().flex_1().text_sm().child(shown)).child(change),
                )
                .into_any_element(),
            );
        }
        rows
    }

    fn sign_in_step(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.protocol.clone();
        let mut rows: Vec<AnyElement> = Vec::new();
        let field = |s: &Entity<InputState>| Input::new(s).small();
        let secret = |s: &Entity<InputState>| Input::new(s).small().mask_toggle().font_family(crate::fonts::MONO);
        rows.push(row(t("Editor.Field.Username"), field(&self.user)).into_any_element());
        if p == "SSH2" {
            let current = self.auth.clone();
            let this = cx.entity().downgrade();
            let auth = Button::new("quick-auth")
                .outline()
                .small()
                .label(t(&format!("Ony.SSH.Auth.{current}")).to_owned())
                .icon(IconName::ChevronDown)
                .dropdown_menu(move |mut menu, _, _| {
                    for mode in crate::editor::SSH_AUTH_MODES {
                        let this = this.clone();
                        menu = menu.item(
                            PopupMenuItem::new(t(&format!("Ony.SSH.Auth.{mode}"))).checked(mode == current).on_click(
                                move |_, _, cx| {
                                    let _ = this.update(cx, |d, cx| {
                                        d.auth = mode.to_owned();
                                        cx.notify();
                                    });
                                },
                            ),
                        );
                    }
                    menu
                });
            rows.push(row(t("Ony.Editor.SSHAuth"), auth).into_any_element());
        }
        let password = p != "SSH2" || matches!(self.auth.as_str(), "auto" | "password");
        if password {
            rows.extend(self.password_from(cx));
            if self.vault.is_none() {
                rows.push(row(t("Editor.Field.Password"), secret(&self.password)).into_any_element());
            }
        }
        if p == "SSH2" && self.auth == "key" {
            let choose = Button::new("quick-key-choose")
                .small()
                .label(t("Ony.QuickAsk.Choose"))
                .on_click(cx.listener(|d, _, window, cx| d.choose_key(window, cx)));
            rows.push(
                row(
                    t("Ony.Editor.IdentityFile"),
                    div().flex().gap_2().child(div().flex_1().child(field(&self.key_file))).child(choose),
                )
                .into_any_element(),
            );
        }
        if p == "RDP" || p == "SMB" {
            rows.push(row(t("Editor.Field.Domain"), field(&self.domain)).into_any_element());
        }
        if p == "SMB" {
            rows.push(row(t("Ony.Editor.Smb.Share"), field(&self.database)).into_any_element());
        }
        if self.is_database() {
            rows.push(row(t("Ony.Editor.Database"), field(&self.database)).into_any_element());
        }
        if p == "VNC" {
            rows.push(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(t("Ony.QuickAsk.VncUser"))
                    .into_any_element(),
            );
        }

        // Advanced: what is rarely changed, folded away.
        let open = self.advanced;
        rows.push(
            div()
                .flex()
                .child(
                    Button::new("quick-advanced")
                        .ghost()
                        .small()
                        .icon(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                        .label(t("Ony.QuickAsk.Advanced"))
                        .on_click(cx.listener(|d, _, _, cx| {
                            d.advanced = !d.advanced;
                            cx.notify();
                        })),
                )
                .into_any_element(),
        );
        if open {
            rows.push(row(t("Editor.Field.Port"), field(&self.port)).into_any_element());
            let check =
                |id: &'static str, label: &str, on: bool, set: fn(&mut QuickDialog, bool), cx: &mut Context<Self>| {
                    Checkbox::new(id)
                        .label(label.to_owned())
                        .checked(on)
                        .on_click(cx.listener(move |d, checked: &bool, _, cx| {
                            set(d, *checked);
                            cx.notify();
                        }))
                        .into_any_element()
                };
            match p.as_str() {
                "RDP" => {
                    let current = self.colors.clone();
                    let this = cx.entity().downgrade();
                    let options = [
                        ("Colors256", "Ony.Editor.Rdp.Colors256"),
                        ("Colors15Bit", "Ony.Editor.Rdp.Colors15"),
                        ("Colors16Bit", "Ony.Editor.Rdp.Colors16"),
                        ("Colors24Bit", "Ony.Editor.Rdp.Colors24Bit"),
                        ("Colors32Bit", "Ony.Editor.Rdp.Colors32"),
                    ];
                    let shown = options.iter().find(|(v, _)| *v == current).map(|(_, l)| t(l)).unwrap_or_default();
                    let colors = Button::new("quick-colors")
                        .outline()
                        .small()
                        .label(shown.to_owned())
                        .icon(IconName::ChevronDown)
                        .dropdown_menu(move |mut menu, _, _| {
                            for (value, label) in options {
                                let this = this.clone();
                                menu = menu.item(PopupMenuItem::new(t(label)).checked(value == current).on_click(
                                    move |_, _, cx| {
                                        let _ = this.update(cx, |d, cx| {
                                            d.colors = value.to_owned();
                                            cx.notify();
                                        });
                                    },
                                ));
                            }
                            menu
                        });
                    rows.push(row(t("Ony.Editor.Rdp.Colors"), colors).into_any_element());
                    rows.push(check(
                        "quick-clipboard",
                        t("Ony.Editor.Rdp.Clipboard"),
                        self.clipboard,
                        |d, v| d.clipboard = v,
                        cx,
                    ));
                }
                "VNC" => {
                    rows.push(check(
                        "quick-view-only",
                        t("Context.VNCViewOnly"),
                        self.view_only,
                        |d, v| d.view_only = v,
                        cx,
                    ));
                }
                _ if self.is_database() => {
                    let current = self.tls.clone();
                    let this = cx.entity().downgrade();
                    let tls = Button::new("quick-tls")
                        .outline()
                        .small()
                        .label(t(&format!("Ony.Editor.Db.Tls.{current}")).to_owned())
                        .icon(IconName::ChevronDown)
                        .dropdown_menu(move |mut menu, _, _| {
                            for value in ["require", "prefer", "off"] {
                                let this = this.clone();
                                menu = menu.item(
                                    PopupMenuItem::new(t(&format!("Ony.Editor.Db.Tls.{value}")))
                                        .checked(value == current)
                                        .on_click(move |_, _, cx| {
                                            let _ = this.update(cx, |d, cx| {
                                                d.tls = value.to_owned();
                                                cx.notify();
                                            });
                                        }),
                                );
                            }
                            menu
                        });
                    rows.push(row(t("Ony.Editor.Db.Tls"), tls).into_any_element());
                    // Oracle's driver checks every certificate and cannot be told otherwise.
                    if p != "Oracle" {
                        rows.push(check(
                            "quick-trust",
                            t("Ony.Editor.Db.TrustCert"),
                            self.trust,
                            |d, v| d.trust = v,
                            cx,
                        ));
                    }
                }
                _ => {}
            }
        }
        if !self.savable {
            rows.push(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(t("Ony.QuickAsk.CannotSave"))
                    .into_any_element(),
            );
        }
        rows
    }

    fn scan_step(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(ws) = self.ws.upgrade() else { return Vec::new() };
        let w = ws.read(cx);
        let (port, folder) = self.scanning.clone().unwrap_or_default();
        let mut rows = vec![div()
            .text_sm()
            .child(tf("Ony.QuickAsk.ScanPort", &[&protocol_label(&self.protocol), &port.to_string()]))
            .into_any_element()];
        match (w.scan_progress(), w.scan_outcome) {
            (Some((done, total, found)), _) => {
                let share = if total == 0 { 0. } else { done as f32 * 100. / total as f32 };
                rows.push(Progress::new("quick-scan").value(share).into_any_element());
                rows.push(
                    div()
                        .id("quick-scan-count")
                        .track_focus(&self.focus)
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(tf(
                            "Ony.QuickAsk.ScanCount",
                            &[&done.to_string(), &total.to_string(), &found.to_string()],
                        ))
                        .into_any_element(),
                );
            }
            (None, Some((found, stopped))) => {
                rows.push(Progress::new("quick-scan").value(100.).into_any_element());
                let said = match (found, stopped) {
                    (0, false) => tf("Ony.QuickAsk.ScanNone", &[&port.to_string()]),
                    (0, true) => t("Ony.QuickAsk.ScanStoppedNone").to_owned(),
                    (n, false) => tf("Ony.QuickAsk.ScanFound", &[&n.to_string(), &folder]),
                    (n, true) => tf("Ony.QuickAsk.ScanStopped", &[&n.to_string(), &folder]),
                };
                rows.push(
                    div().id("quick-scan-count").track_focus(&self.focus).text_sm().child(said).into_any_element(),
                );
            }
            (None, None) => {}
        }
        rows
    }

    fn footer(&mut self, cx: &mut Context<Self>) -> Div {
        let buttons = div().flex().justify_end().gap_2().pt_2();
        match self.step {
            Step::Protocol => buttons
                .child(Button::new("quick-cancel").label(t("Delete.Cancel")).on_click(cx.listener(
                    |d, _, window, cx| {
                        d.stop(cx);
                        window.close_dialog(cx);
                    },
                )))
                .child(
                    Button::new("quick-next")
                        .primary()
                        .label(t(if matches!(self.target, Target::Network(_)) {
                            "Ony.QuickAsk.Scan"
                        } else {
                            "Ony.QuickAsk.Next"
                        }))
                        .disabled(self.error.is_some())
                        .on_click(cx.listener(|d, _, window, cx| d.confirm(window, cx))),
                ),
            Step::SignIn => buttons
                .child(
                    Button::new("quick-cancel")
                        .label(t("Delete.Cancel"))
                        .on_click(cx.listener(|_, _, window, cx| window.close_dialog(cx))),
                )
                .child(
                    Button::new("quick-save-connect")
                        .label(t("Ony.QuickAsk.SaveAndConnect"))
                        .disabled(!self.savable)
                        .on_click(cx.listener(|d, _, window, cx| d.connect(true, window, cx))),
                )
                .child(
                    Button::new("quick-connect")
                        .primary()
                        .label(t("Ony.QuickAsk.Connect"))
                        .on_click(cx.listener(|d, _, window, cx| d.connect(false, window, cx))),
                ),
            Step::Scan => {
                if self.scan_running(cx) {
                    buttons.child(
                        Button::new("quick-stop")
                            .danger()
                            .label(t("Ony.Scan.Stop"))
                            .on_click(cx.listener(|d, _, _, cx| d.stop(cx))),
                    )
                } else {
                    buttons.child(
                        Button::new("quick-close")
                            .primary()
                            .label(t("Ony.QuickAsk.Close"))
                            .on_click(cx.listener(|_, _, window, cx| window.close_dialog(cx))),
                    )
                }
            }
        }
    }
}

impl Render for QuickDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.step {
            Step::Protocol => self.protocol_step(cx),
            Step::SignIn => self.sign_in_step(cx),
            Step::Scan => self.scan_step(cx),
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(self.title()))
            .children(self.error.clone().map(|e| Label::new(e).text_sm().text_color(cx.theme().danger)))
            .children(body)
            .child(self.footer(cx))
    }
}
