// SPDX-License-Identifier: GPL-2.0-or-later
// Ony — after mRemoteNXT's App/EditorSheet.swift

//! The connection editor: a dialog with the pages of mRemoteNXT's editor sheet on the left
//! and the rows of the chosen page on the right. Edits go into the node as they are typed,
//! as in mRemoteNXT; Discard puts the attributes back as they were when the editor opened
//! (and takes a connection made by New connection away again), Apply and close keeps them.
//!
//! Phase 1 has the General, Connection, Credentials and Advanced pages. Display, Local
//! resources, Gateway and the VNC page come with RDP and VNC.

use std::collections::BTreeMap;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState, ColorSelect};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ony_core::model::{
    default_port, DATABASE_PROTOCOLS, DB_CERTIFICATE_ATTRIBUTE, DB_NAME_ATTRIBUTE, DB_READ_ONLY_ATTRIBUTE,
    DB_TLS_ATTRIBUTE, DB_TRUST_CERT_ATTRIBUTE, ICON_COLOR_ATTRIBUTE, INHERIT_DB_NAME_ATTRIBUTE,
    INHERIT_DB_READ_ONLY_ATTRIBUTE, INHERIT_DB_TLS_ATTRIBUTE, INHERIT_DB_TRUST_CERT_ATTRIBUTE,
    INHERIT_ICON_COLOR_ATTRIBUTE, INHERIT_KEEP_AWAKE_ATTRIBUTE, INHERIT_KEYBOARD_LAYOUT_ATTRIBUTE,
    INHERIT_SMB_ENCRYPT_ATTRIBUTE, INHERIT_SMB_FOLDER_ATTRIBUTE, INHERIT_SMB_SHARE_ATTRIBUTE,
    INHERIT_TERM_SOUND_ATTRIBUTE, JUMP_CONNECTION_ATTRIBUTE, KEEP_AWAKE_ATTRIBUTE, KEYBOARD_LAYOUT_ATTRIBUTE,
    SMB_ENCRYPT_ATTRIBUTE, SMB_FOLDER_ATTRIBUTE, SMB_SHARE_ATTRIBUTE, TERM_SOUND_ATTRIBUTE,
};
use ony_core::{ConfCons, Document, NodeId};
use ony_ssh::auth::{AUTH_ATTRIBUTE, IDENTITY_FILE_ATTRIBUTE, INHERIT_AUTH_ATTRIBUTE, INHERIT_IDENTITY_FILE_ATTRIBUTE};

use crate::assets::Lucide;
use crate::strings::{t, tf};
use crate::workspace::Workspace;

/// The protocols the editor offers: mRemoteNXT's list. A value from a newer mRemoteNG is
/// listed as it is.
/// Telnet is not here: Ony does not open it. A connection that has it keeps it, and the
/// picker shows it as the protocol this connection uses, as it does any other value.
/// Then Ony's database protocols.
const PROTOCOLS: [&str; 13] = [
    "RDP",
    "SSH2",
    "SSH1",
    "VNC",
    "HTTP",
    "HTTPS",
    "SMB",
    "IntApp",
    "SQLServer",
    "PostgreSQL",
    "Oracle",
    "MySQL",
    "SQLite",
];
pub(crate) const SSH_AUTH_MODES: [&str; 4] = ["auto", "password", "key", "agent"];
const LABEL_WIDTH: f32 = 130.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    General,
    Connection,
    Credentials,
    Advanced,
    /// RDP connections and folders only.
    RdpDisplay,
    RdpResources,
}

impl Page {
    /// By index, as `set_page` takes them; the RDP pages last so the others keep theirs.
    const ALL: [Page; 6] =
        [Page::General, Page::Connection, Page::Credentials, Page::Advanced, Page::RdpDisplay, Page::RdpResources];
    /// In the order the list shows them.
    const SHOWN: [Page; 6] =
        [Page::General, Page::Connection, Page::RdpDisplay, Page::RdpResources, Page::Credentials, Page::Advanced];

    fn title(self) -> &'static str {
        match self {
            Page::General => t("Editor.Category.General"),
            Page::Connection => t("Editor.Category.Connection"),
            Page::Credentials => t("Editor.Category.Credentials"),
            Page::Advanced => t("Editor.Category.Advanced"),
            Page::RdpDisplay => t("Editor.Page.RDPDisplay"),
            Page::RdpResources => t("Editor.Page.RDPLocalResources"),
        }
    }

    /// Whether a node has this page: the RDP pages are for RDP connections and folders.
    fn applies(self, s: &Snap) -> bool {
        !matches!(self, Page::RdpDisplay | Page::RdpResources) || s.protocol == "RDP" || s.container
    }
}

/// A text field over an attribute, with the flag that hands it to the folder above.
#[derive(Clone, Copy)]
struct Field {
    key: &'static str,
    inherit: Option<&'static str>,
}

const FIELDS: [Field; 12] = [
    Field { key: "Name", inherit: None },
    Field { key: "Descr", inherit: Some("InheritDescription") },
    Field { key: "Panel", inherit: Some("InheritPanel") },
    // mRemoteNG has no InheritHostname: every connection has its own address.
    Field { key: "Hostname", inherit: None },
    Field { key: "Port", inherit: Some("InheritPort") },
    Field { key: "Username", inherit: Some("InheritUsername") },
    Field { key: "Domain", inherit: Some("InheritDomain") },
    Field { key: IDENTITY_FILE_ATTRIBUTE, inherit: Some(INHERIT_IDENTITY_FILE_ATTRIBUTE) },
    Field { key: DB_NAME_ATTRIBUTE, inherit: Some(INHERIT_DB_NAME_ATTRIBUTE) },
    Field { key: DB_CERTIFICATE_ATTRIBUTE, inherit: None },
    Field { key: SMB_SHARE_ATTRIBUTE, inherit: Some(INHERIT_SMB_SHARE_ATTRIBUTE) },
    Field { key: SMB_FOLDER_ATTRIBUTE, inherit: Some(INHERIT_SMB_FOLDER_ATTRIBUTE) },
];

/// mRemoteNG's default `Icon` value: its own app icon. Ony shows the protocol's icon.
const DEFAULT_ICON: &str = "mRemoteNG";

/// `mRemoteNG`, `mRemote` (older files) and no value all mean the default icon.
fn is_default_icon(value: &str) -> bool {
    matches!(value.trim(), "" | "mRemoteNG" | "mRemote")
}

/// `#RRGGBB`, as `OnyIconColor` stores it; the picker's transparency is not kept.
pub(crate) fn hex(color: Hsla) -> String {
    let c = Rgba::from(color);
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    format!("#{:02X}{:02X}{:02X}", byte(c.r), byte(c.g), byte(c.b))
}

pub struct Editor {
    ws: WeakEntity<Workspace>,
    node: NodeId,
    page: Page,
    /// The attributes when the editor opened, for Discard.
    snapshot: BTreeMap<String, String>,
    /// Made by New connection: Discard takes it away again.
    is_new: bool,
    dirty_at_open: bool,
    saves_at_open: u64,
    inputs: Vec<(Field, Entity<InputState>)>,
    /// SQL Server's named instance, kept in `Hostname` after a `\` (`server\INSTANCE`, as SSMS
    /// writes it): the Host field shows the server, this one the instance.
    instance: Entity<InputState>,
    password: Entity<InputState>,
    filter: Entity<InputState>,
    /// The icon's colour: palettes, a hex field and sliders.
    icon_color: Entity<ColorPickerState>,
    /// What the last protocol choice did to the port, said under the rows.
    port_note: Option<String>,
    /// What Generate key or Copy public key last did.
    key_note: Option<String>,
    /// What List shares found, or why it could not; `None` before it is pressed.
    shares: Option<Result<Vec<String>, String>>,
    /// List shares is waiting for the server.
    listing: bool,
}

impl Editor {
    /// Opened from inside the workspace, which passes what the editor would otherwise read
    /// from it: the workspace is being updated, and cannot be read until that is over.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        ws: WeakEntity<Workspace>,
        doc: &Document,
        node: NodeId,
        is_new: bool,
        dirty_at_open: bool,
        saves_at_open: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Editor {
        let snapshot = doc.cons().get(node).map(|n| n.attributes.clone()).unwrap_or_default();

        let mut inputs = Vec::new();
        for field in FIELDS {
            let input = cx.new(|cx| InputState::new(window, cx));
            cx.subscribe_in(&input, window, move |this, input, event: &InputEvent, _, cx| {
                if let InputEvent::Change = event {
                    let typed = input.read(cx).value().to_string();
                    this.typed(field, typed, cx);
                }
            })
            .detach();
            inputs.push((field, input));
        }
        for (field, input) in &inputs {
            if field.key == "Hostname" {
                cx.subscribe_in(input, window, |this, _, event: &InputEvent, window, cx| {
                    if let InputEvent::Change = event {
                        this.show_instance(window, cx);
                    }
                })
                .detach();
            }
        }
        let instance = cx.new(|cx| InputState::new(window, cx).placeholder(t("Editor.InstancePlaceholder")));
        cx.subscribe_in(&instance, window, |this, input, event: &InputEvent, window, cx| {
            if let InputEvent::Change = event {
                let typed = input.read(cx).value().to_string();
                this.typed_instance(typed, window, cx);
            }
        })
        .detach();
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        cx.subscribe_in(&password, window, |this, input, event: &InputEvent, _, cx| {
            if let InputEvent::Change = event {
                let typed = input.read(cx).value().to_string();
                this.typed_password(typed, cx);
            }
        })
        .detach();
        let shown_color = crate::sidebar::icon_color(doc.cons().icon_color(node).as_deref());
        let icon_color = cx.new(|cx| {
            let state = ColorPickerState::new(window, cx);
            match shown_color {
                Some(c) => state.default_value(c),
                None => state,
            }
        });
        cx.subscribe(&icon_color, |this, _, event: &ColorPickerEvent, cx| {
            let ColorPickerEvent::Change(picked) = event;
            this.pick_color(*picked, cx);
        })
        .detach();
        let search = tf("Editor.AdvancedSearch", &[&snapshot.len().to_string()]);
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder(search));
        cx.subscribe(&filter, |_, _, _: &InputEvent, cx| cx.notify()).detach();

        let editor = Editor {
            ws,
            node,
            page: Page::General,
            snapshot,
            is_new,
            dirty_at_open,
            saves_at_open,
            inputs,
            instance,
            password,
            filter,
            icon_color,
            port_note: None,
            key_note: None,
            shares: None,
            listing: false,
        };
        let values: Vec<String> = editor.inputs.iter().map(|(f, _)| Self::shown(doc.cons(), node, *f)).collect();
        for ((_, input), value) in editor.inputs.iter().zip(values) {
            input.update(cx, |s, cx| s.set_value(value, window, cx));
        }
        let pw = Self::shown_password(doc, node);
        editor.password.update(cx, |s, cx| s.set_value(pw, window, cx));
        let instance = Self::stored_instance(doc.cons(), node);
        editor.instance.update(cx, |s, cx| s.set_value(instance, window, cx));
        editor
    }

    /// The instance a SQL Server connection's host names after its `\`; empty for another
    /// protocol, or without one.
    fn stored_instance(cons: &ConfCons, node: NodeId) -> String {
        if cons.protocol_type(node) != "SQLServer" {
            return String::new();
        }
        let host = cons.get(node).and_then(|n| n.attr("Hostname")).unwrap_or("");
        ony_db::sql_browser::split_instance(host).1.unwrap_or("").to_owned()
    }

    /// The Instance field after the host changed: what the host names now. A `\` typed in
    /// the Host field moves there, so the two never disagree.
    fn show_instance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let node = self.node;
        let Some(stored) = self.with_doc(cx, |d| Self::stored_instance(d.cons(), node)) else { return };
        if self.instance.read(cx).value().trim() != stored {
            self.instance.update(cx, |s, cx| s.set_value(stored, window, cx));
        }
    }

    /// Typing an instance writes `server\INSTANCE`, or the server alone when it is emptied.
    fn typed_instance(&mut self, typed: String, window: &mut Window, cx: &mut Context<Self>) {
        let node = self.node;
        let Some((sql, host)) = self.with_doc(cx, |d| {
            let c = d.cons();
            (
                c.protocol_type(node) == "SQLServer",
                c.get(node).and_then(|n| n.attr("Hostname")).unwrap_or("").to_owned(),
            )
        }) else {
            return;
        };
        let (server, instance) = ony_db::sql_browser::split_instance(&host);
        let typed: String = typed.lines().collect();
        if !sql || instance.unwrap_or("") == typed.trim() {
            return;
        }
        let joined = ony_db::sql_browser::join_instance(server, &typed);
        self.change(cx, |cons, n| {
            if let Some(node) = cons.get_mut(n) {
                node.set_attr("Hostname", joined);
            }
        });
        // A Host field still showing `server\OLD` shows the server alone again.
        self.reload("Hostname", window, cx);
    }

    /// The icon colour's picker, for tests.
    #[cfg(test)]
    pub(crate) fn icon_color_picker(&self) -> Entity<ColorPickerState> {
        self.icon_color.clone()
    }

    /// The Host and Instance fields, for tests.
    #[cfg(test)]
    pub(crate) fn host_and_instance_inputs(&self) -> (Entity<InputState>, Entity<InputState>) {
        (self.input("Hostname"), self.instance.clone())
    }

    /// Whether the Connection page shows the Instance row now, for tests.
    #[cfg(test)]
    pub(crate) fn shows_instance_row(&self, cx: &App) -> bool {
        let node = self.node;
        self.with_doc(cx, |d| snap(d, node).is_some_and(|s| shows_instance(&s))).unwrap_or(false)
    }

    /// Picking a protocol, as its menu does, for tests.
    #[cfg(test)]
    pub(crate) fn choose_protocol(&mut self, protocol: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_protocol(protocol.to_owned(), window, cx);
    }

    /// Picking in the "Terminal sound" menu, for tests.
    #[cfg(test)]
    pub(crate) fn choose_term_sound(&mut self, value: &str, cx: &mut Context<Self>) {
        self.pick_term_sound(value.to_owned(), cx);
    }

    /// Picking in the "Keep the desktop awake" menu, for tests.
    #[cfg(test)]
    pub(crate) fn choose_keep_awake(&mut self, value: &str, cx: &mut Context<Self>) {
        self.pick_keep_awake(value.to_owned(), cx);
    }

    /// Picking in the "Keyboard layout" menu, for tests.
    #[cfg(test)]
    pub(crate) fn choose_keyboard_layout(&mut self, value: &str, cx: &mut Context<Self>) {
        self.pick_keyboard_layout(value.to_owned(), cx);
    }

    /// Picking `value` in one of the RDP rows' menus, for tests.
    #[cfg(test)]
    pub(crate) fn choose_rdp(&mut self, key: &'static str, value: &str, cx: &mut Context<Self>) {
        let flag: &'static str = String::leak(format!("Inherit{key}"));
        self.pick_value(key, flag, value.to_owned(), cx);
    }

    /// Shows page `index` (0 General, 1 Connection, 2 Credentials, 3 Advanced, 4 RDP display,
    /// 5 RDP local resources). For the
    /// screenshot tool and tests.
    #[allow(dead_code)]
    pub fn set_page(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(p) = Page::ALL.get(index) {
            self.page = *p;
            cx.notify();
        }
    }

    fn with_doc<R>(&self, cx: &App, f: impl FnOnce(&Document) -> R) -> Option<R> {
        let ws = self.ws.upgrade()?;
        let ws = ws.read(cx);
        ws.doc().map(f)
    }

    /// Changes the node through the workspace, which marks the file changed.
    fn change(&self, cx: &mut Context<Self>, f: impl FnOnce(&mut ConfCons, NodeId)) {
        let node = self.node;
        if let Some(ws) = self.ws.upgrade() {
            ws.update(cx, |w, cx| w.change(|cons| f(cons, node), cx));
        }
        cx.notify();
    }

    /// What a field shows: the folder's value while the node inherits it, its own otherwise.
    fn shown(cons: &ConfCons, node: NodeId, field: Field) -> String {
        if field.key == "Hostname" && cons.protocol_type(node) == "SQLServer" {
            let host = cons.get(node).and_then(|n| n.attr("Hostname")).unwrap_or("");
            return ony_db::sql_browser::split_instance(host).0.to_owned();
        }
        match field.inherit {
            Some(flag) if cons.inherits(node, flag) => cons.resolved(node, field.key, flag).unwrap_or("").to_owned(),
            _ => cons.get(node).and_then(|n| n.attr(field.key)).unwrap_or("").to_owned(),
        }
    }

    /// The password as the node resolves it now: through the folders while it inherits it.
    fn shown_password(doc: &Document, node: NodeId) -> String {
        doc.decrypt_secret(doc.cons().encrypted_password(node)).unwrap_or_default()
    }

    fn reload(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let node = self.node;
        if key == "Password" {
            let pw = self.with_doc(cx, |d| Self::shown_password(d, node)).unwrap_or_default();
            self.password.update(cx, |s, cx| s.set_value(pw, window, cx));
            return;
        }
        if key == ICON_COLOR_ATTRIBUTE {
            let shown = self.with_doc(cx, |d| d.cons().icon_color(node)).flatten();
            let shown = crate::sidebar::icon_color(shown.as_deref());
            self.icon_color.update(cx, |s, cx| match shown {
                Some(c) => s.set_value(c, window, cx),
                None => s.clear_value(window, cx),
            });
            return;
        }
        if let Some((field, input)) = self.inputs.iter().find(|(f, _)| f.key == key) {
            let value = self.with_doc(cx, |d| Self::shown(d.cons(), node, *field)).unwrap_or_default();
            input.update(cx, |s, cx| s.set_value(value, window, cx));
        }
    }

    /// Typing writes the node's own value and stops the inheritance. Filling the field from
    /// the node changes nothing, and neither does a value the field already showed.
    fn typed(&mut self, field: Field, typed: String, cx: &mut Context<Self>) {
        let node = self.node;
        if self.with_doc(cx, |d| Self::shown(d.cons(), node, field)).is_none_or(|shown| shown == typed) {
            return;
        }
        // A single-line field: a pasted line break has no meaning here, and for the host it
        // made a connection that silently went nowhere.
        let mut value: String = typed.lines().collect();
        // SQL Server: the Host field holds the server, and the instance stays after it, unless
        // a `\` typed here names one (which the Instance field then shows).
        if field.key == "Hostname" && !value.contains('\\') {
            if let Some(instance) = self.with_doc(cx, |d| Self::stored_instance(d.cons(), node)) {
                value = ony_db::sql_browser::join_instance(&value, &instance);
            }
        }
        self.change(cx, |cons, n| {
            if let Some(node) = cons.get_mut(n) {
                node.set_attr(field.key, value);
                if let Some(flag) = field.inherit {
                    node.set_attr(flag, "false");
                }
            }
        });
    }

    /// Only what was typed or pasted: filling the field, and a password that comes from a
    /// folder, leave the node's own as it is — including one that does not decrypt, which
    /// would be written back empty.
    fn typed_password(&mut self, typed: String, cx: &mut Context<Self>) {
        let node = self.node;
        let Some((inherits, shown, sealed)) = self.with_doc(cx, |d| {
            let sealed = if typed.is_empty() { Ok(String::new()) } else { d.encrypt_secret(&typed) };
            (d.cons().inherits(node, "InheritPassword"), Self::shown_password(d, node), sealed)
        }) else {
            return;
        };
        if inherits || shown == typed {
            return;
        }
        // Encryption failing keeps whatever is stored rather than an empty attribute.
        let Ok(sealed) = sealed else { return };
        self.change(cx, |cons, n| {
            if let Some(node) = cons.get_mut(n) {
                node.set_attr("Password", sealed);
                node.set_attr("InheritPassword", "false");
            }
        });
    }

    /// The chain of a row: it only flips the flag. The node's own value stays as it was, so
    /// handing a row back to the folder and taking it again brings the same value back.
    fn toggle_inherit(&mut self, key: &'static str, flag: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let node = self.node;
        let inheriting = self.with_doc(cx, |d| d.cons().inherits(node, flag)).unwrap_or(false);
        self.change(cx, |cons, n| {
            if let Some(node) = cons.get_mut(n) {
                node.set_attr(flag, if inheriting { "false" } else { "true" });
            }
        });
        let _ = node;
        self.reload(key, window, cx);
    }

    /// A protocol picked here. The port goes with it when it was the old protocol's
    /// default — a port someone chose stays — and the page says so under the rows.
    fn pick_protocol(&mut self, picked: String, window: &mut Window, cx: &mut Context<Self>) {
        let node = self.node;
        let Some((old, port)) = self.with_doc(cx, |d| {
            let c = d.cons();
            (c.protocol_type(node).to_owned(), c.resolved(node, "Port", "InheritPort").unwrap_or("").to_owned())
        }) else {
            return;
        };
        let old_default = default_port(&old).to_string();
        let new_default = default_port(&picked).to_string();
        self.port_note = None;
        let follows = picked != old && port == old_default && new_default != old_default;
        if follows {
            self.port_note = Some(tf("Editor.PortFollows", &[&port, &new_default, &old]));
        }
        // Only SQL Server has instances: another protocol keeps the server alone; coming back,
        // the instance still in its field is added again.
        let instance = self.instance.read(cx).value().trim().to_owned();
        let host = self
            .with_doc(cx, |d| d.cons().get(node).and_then(|n| n.attr("Hostname")).unwrap_or("").to_owned())
            .unwrap_or_default();
        let (server, own) = ony_db::sql_browser::split_instance(&host);
        let host = match (old == "SQLServer", picked == "SQLServer") {
            (true, false) => Some(server.to_owned()),
            (false, true) if own.is_none() && !instance.is_empty() => {
                Some(ony_db::sql_browser::join_instance(server, &instance))
            }
            _ => None,
        };
        self.change(cx, |cons, n| {
            if let Some(node) = cons.get_mut(n) {
                if follows {
                    node.set_attr("Port", new_default);
                    node.set_attr("InheritPort", "false");
                }
                if let Some(host) = host {
                    node.set_attr("Hostname", host);
                }
                node.set_attr("Protocol", picked);
                node.set_attr("InheritProtocol", "false");
            }
        });
        self.reload("Port", window, cx);
        self.reload("Hostname", window, cx);
    }

    /// An attribute with a fixed set of values (the SSH sign-in), stored as the picker says.
    fn pick_value(&mut self, key: &'static str, flag: &'static str, value: String, cx: &mut Context<Self>) {
        self.change(cx, |cons, n| {
            if let Some(node) = cons.get_mut(n) {
                node.set_attr(key, value);
                node.set_attr(flag, "false");
            }
        });
    }

    /// A colour picked or typed: the node's own, `#RRGGBB`. Cleared, the attribute goes
    /// away and the icon takes the theme's text colour again.
    fn pick_color(&mut self, picked: Option<Hsla>, cx: &mut Context<Self>) {
        let value = picked.map(hex);
        let node = self.node;
        let own =
            self.with_doc(cx, |d| d.cons().get(node).and_then(|n| n.attr(ICON_COLOR_ATTRIBUTE)).map(str::to_owned));
        let inherits = self.with_doc(cx, |d| d.cons().inherits(node, INHERIT_ICON_COLOR_ATTRIBUTE)).unwrap_or(false);
        if !inherits && own.flatten().and_then(|o| ony_core::model::normalize_color(&o)) == value {
            return;
        }
        self.change(cx, |cons, n| {
            if let Some(node) = cons.get_mut(n) {
                match value {
                    Some(v) => {
                        node.set_attr(ICON_COLOR_ATTRIBUTE, v);
                        node.set_attr(INHERIT_ICON_COLOR_ATTRIBUTE, "false");
                    }
                    None => {
                        node.attributes.remove(ICON_COLOR_ATTRIBUTE);
                    }
                }
            }
        });
    }

    /// "Keep the desktop awake" for this connection: yes, no, or nothing at all, which
    /// leaves it to Settings. Nothing means the attribute goes away rather than being
    /// written empty, so a file that never used it saves exactly as it loaded.
    fn pick_keep_awake(&mut self, picked: String, cx: &mut Context<Self>) {
        self.change(cx, |cons, n| {
            if let Some(node) = cons.get_mut(n) {
                if picked.is_empty() {
                    node.attributes.remove(KEEP_AWAKE_ATTRIBUTE);
                } else {
                    node.set_attr(KEEP_AWAKE_ATTRIBUTE, picked.clone());
                    node.set_attr(INHERIT_KEEP_AWAKE_ATTRIBUTE, "false");
                }
            }
        });
    }

    /// The keyboard layout for this connection: Automatic, a Windows layout, or nothing at
    /// all, which leaves it to Settings. Nothing takes the attribute away rather than writing
    /// it empty, so a file that never used it saves exactly as it loaded.
    fn pick_keyboard_layout(&mut self, picked: String, cx: &mut Context<Self>) {
        self.change(cx, |cons, n| {
            if let Some(node) = cons.get_mut(n) {
                if picked.is_empty() {
                    node.attributes.remove(KEYBOARD_LAYOUT_ATTRIBUTE);
                } else {
                    node.set_attr(KEYBOARD_LAYOUT_ATTRIBUTE, picked.clone());
                    node.set_attr(INHERIT_KEYBOARD_LAYOUT_ATTRIBUTE, "false");
                }
            }
        });
    }

    /// Terminal sound for this connection: "off", or from Settings. From Settings takes its own
    /// attribute away, and stops inheriting a folder's silence, so a file that never used it
    /// saves exactly as it loaded.
    fn pick_term_sound(&mut self, picked: String, cx: &mut Context<Self>) {
        self.change(cx, |cons, n| {
            if let Some(node) = cons.get_mut(n) {
                if picked.is_empty() {
                    node.attributes.remove(TERM_SOUND_ATTRIBUTE);
                    if node.attr(INHERIT_TERM_SOUND_ATTRIBUTE) == Some("true") {
                        node.set_attr(INHERIT_TERM_SOUND_ATTRIBUTE, "false");
                    }
                } else {
                    node.set_attr(TERM_SOUND_ATTRIBUTE, picked.clone());
                    node.set_attr(INHERIT_TERM_SOUND_ATTRIBUTE, "false");
                }
            }
        });
    }

    /// Cleared means the attribute goes away rather than being written empty, so a file that
    /// never used a jump host still saves exactly as it loaded.
    fn pick_jump(&mut self, id: String, cx: &mut Context<Self>) {
        self.change(cx, |cons, n| {
            if let Some(node) = cons.get_mut(n) {
                if id.is_empty() {
                    node.attributes.remove(JUMP_CONNECTION_ATTRIBUTE);
                } else {
                    node.set_attr(JUMP_CONNECTION_ATTRIBUTE, id);
                }
            }
        });
    }

    pub(crate) fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (node, snapshot, is_new) = (self.node, self.snapshot.clone(), self.is_new);
        let (dirty_at_open, saves_at_open) = (self.dirty_at_open, self.saves_at_open);
        if let Some(ws) = self.ws.upgrade() {
            ws.update(cx, |w, cx| {
                if is_new {
                    w.remove_node(node, cx);
                } else {
                    w.change(
                        |cons| {
                            if let Some(n) = cons.get_mut(node) {
                                n.attributes = snapshot;
                            }
                        },
                        cx,
                    );
                }
                // Clean again only if it was clean at opening and nothing was written since:
                // a save in between put the edits being discarded into the file.
                w.dirty = dirty_at_open || w.save_count != saves_at_open;
                w.editor_closed(cx);
            });
        }
        window.close_dialog(cx);
    }

    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Changes are already in the node; this only closes.
        if let Some(ws) = self.ws.upgrade() {
            ws.update(cx, |w, cx| w.editor_closed(cx));
        }
        window.close_dialog(cx);
    }
}

/// What the pages show, read from the document once per frame.
struct Snap {
    container: bool,
    has_parent: bool,
    protocol: String,
    ssh: bool,
    /// RDP or a database server: a jump host is reached through an SSH tunnel.
    tunnel: bool,
    has_domain: bool,
    inherits: BTreeMap<&'static str, (bool, String)>,
    auth: String,
    jump_id: String,
    jump_candidates: Vec<(String, String)>,
    jump_hint: String,
    attributes: Vec<(String, String)>,
    breadcrumb: (String, String),
    icon: String,
    /// The colour the icon is painted in, through the folders while it inherits it.
    icon_color: Option<String>,
    /// The node has a colour of its own, which "Theme colour" takes away.
    own_icon_color: bool,
    ext_app: String,
    identity: String,
    /// `OnyRdpKeepAwake` as the file has it: "true", "false", or empty for "from Settings".
    keep_awake: String,
    /// `OnyRdpKeyboardLayout` as `LayoutChoice` writes it, through the folders; empty for
    /// "from Settings", and for a value Ony does not know, which reads as none.
    keyboard_layout: String,
    /// "off" when its terminals are silent, through the folders; empty for "from Settings".
    term_sound: String,
    /// A database connection, which has the Database rows.
    db: bool,
    db_tls: String,
    db_trust_cert: bool,
    db_read_only: bool,
    /// An SMB connection, which has the Share rows.
    smb: bool,
    smb_encrypt: String,
    /// The VNC settings, as the file has them through the folders.
    vnc: ony_core::vnc::Settings,
    /// The RDP display and local resources, through the folders.
    rdp: RdpSnap,
    /// The file's schema version, which says how drive sharing is written.
    conf_version: String,
    /// `ExternalCredentialProvider` and `UserViaAPI`, through the folders.
    vault_provider: String,
    vault_reference: String,
    /// What the 1Password item was called when it was chosen (`OnyEntryTitle`).
    vault_title: String,
}

/// An RDP connection's display and what it shares, as the file has them.
struct RdpSnap {
    resolution: String,
    automatic_resize: bool,
    colors: String,
    /// The visual switches, in [`RDP_SWITCHES`]' order.
    switches: Vec<bool>,
    clipboard: bool,
    /// mRemoteNG's RedirectSound: BringToThisComputer, LeaveAtRemoteComputer or DoNotPlay.
    sound: String,
    drives: bool,
    /// The connection's own folder, through the folders; empty for Settings' one.
    folder: String,
}

/// mRemoteNG's visual switches: the attribute, its label and the note under it.
const RDP_SWITCHES: [(&str, &str, &str, &str); 5] = [
    ("CacheBitmaps", "InheritCacheBitmaps", "Ony.Editor.Rdp.CacheBitmaps", "Ony.Editor.Rdp.CacheBitmapsNote"),
    (
        "EnableFontSmoothing",
        "InheritEnableFontSmoothing",
        "Ony.Editor.Rdp.FontSmoothing",
        "Ony.Editor.Rdp.FontSmoothingNote",
    ),
    ("DisplayWallpaper", "InheritDisplayWallpaper", "Ony.Editor.Rdp.Wallpaper", "Ony.Editor.Rdp.ExtrasNote"),
    ("DisplayThemes", "InheritDisplayThemes", "Ony.Editor.Rdp.Themes", "Ony.Editor.Rdp.ExtrasNote"),
    (
        "EnableDesktopComposition",
        "InheritEnableDesktopComposition",
        "Ony.Editor.Rdp.Composition",
        "Ony.Editor.Rdp.ExtrasNote",
    ),
];

/// The menu ids of the visual switches' rows.
const SWITCH_IDS: [&str; 5] = ["rdp-cache", "rdp-smoothing", "rdp-wallpaper", "rdp-themes", "rdp-composition"];

/// The fixed sizes mRemoteNG offers (its RDPResolutions enum, without the "Res").
const FIXED_RESOLUTIONS: [&str; 17] = [
    "800x600",
    "1024x768",
    "1152x864",
    "1280x800",
    "1280x1024",
    "1366x768",
    "1440x900",
    "1600x900",
    "1600x1200",
    "1680x1050",
    "1920x1080",
    "1920x1200",
    "2048x1536",
    "2560x1440",
    "2560x1600",
    "2560x2048",
    "3840x2160",
];

/// Whether the Connection page has the Instance row: for a SQL Server connection only.
fn shows_instance(s: &Snap) -> bool {
    s.protocol == "SQLServer" && !s.container
}

fn snap(doc: &Document, n: NodeId) -> Option<Snap> {
    let cons = doc.cons();
    let node = cons.get(n)?;
    let protocol = cons.protocol_type(n).to_owned();
    let ssh = |c: NodeId| matches!(cons.protocol_type(c), "SSH1" | "SSH2");
    let flags = [
        "InheritDescription",
        "InheritPanel",
        "InheritProtocol",
        "InheritPort",
        "InheritUsername",
        "InheritDomain",
        "InheritPassword",
        "InheritExternalCredentialProvider",
        "InheritUserViaAPI",
        INHERIT_AUTH_ATTRIBUTE,
        INHERIT_IDENTITY_FILE_ATTRIBUTE,
        "InheritIcon",
        INHERIT_ICON_COLOR_ATTRIBUTE,
        INHERIT_KEEP_AWAKE_ATTRIBUTE,
        INHERIT_KEYBOARD_LAYOUT_ATTRIBUTE,
        "InheritExtApp",
        INHERIT_DB_NAME_ATTRIBUTE,
        INHERIT_DB_TLS_ATTRIBUTE,
        INHERIT_DB_TRUST_CERT_ATTRIBUTE,
        INHERIT_DB_READ_ONLY_ATTRIBUTE,
        INHERIT_SMB_SHARE_ATTRIBUTE,
        INHERIT_SMB_FOLDER_ATTRIBUTE,
        INHERIT_SMB_ENCRYPT_ATTRIBUTE,
        "InheritVNCAuthMode",
        "InheritVNCSmartSizeMode",
        "InheritVNCColors",
        "InheritVNCEncoding",
        "InheritVNCViewOnly",
        "InheritResolution",
        "InheritAutomaticResize",
        "InheritColors",
        "InheritCacheBitmaps",
        "InheritEnableFontSmoothing",
        "InheritDisplayWallpaper",
        "InheritDisplayThemes",
        "InheritEnableDesktopComposition",
        "InheritRedirectClipboard",
        "InheritRedirectSound",
        "InheritRedirectDiskDrives",
        "InheritRedirectDiskDrivesCustom",
    ];
    let inherits = flags
        .into_iter()
        .map(|f| {
            // The folder the value comes from while inheriting; otherwise the parent, which it
            // would come from.
            let source = cons.inherit_source(n, f).or_else(|| cons.parent(n));
            let name = source.and_then(|s| cons.get(s)).map(|s| s.name().to_owned()).unwrap_or_default();
            (f, (cons.inherits(n, f), name))
        })
        .collect();

    // Every ssh connection in the file except itself, and except any that would already
    // have to be reached through it: choosing one of those closes a loop.
    let mut jump_candidates: Vec<(String, String)> = cons
        .all_nodes()
        .into_iter()
        .filter(|&c| c != n && cons.get(c).is_some_and(|x| !x.is_container()) && ssh(c))
        .filter(|&c| !cons.jump_chain(c).contains(&n))
        .filter_map(|c| {
            let x = cons.get(c)?;
            let host = cons.hostname(c);
            // Name plus host: two bastions are often named alike.
            let label = if host.is_empty() { x.name().to_owned() } else { format!("{} — {host}", x.name()) };
            Some((x.id().to_owned(), label))
        })
        .collect();
    jump_candidates.sort_by_key(|(_, l)| l.to_lowercase());
    let jump_id = cons.jump_connection_id(n).to_owned();
    let chain = cons.jump_chain(n);
    let jump_hint = if chain.is_empty() {
        t(if jump_id.is_empty() { "Editor.JumpHostNone" } else { "Editor.JumpHostMissing" }).to_owned()
    } else {
        let route: Vec<String> =
            chain.iter().chain([&n]).filter_map(|c| cons.get(*c)).map(|c| c.name().to_owned()).collect();
        let route = tf("Editor.JumpHostChain", &[&route.join(" → ")]);
        if ssh(n) {
            route
        } else {
            format!("{route}. {}", t("Ony.Editor.JumpHostTunnel"))
        }
    };

    let mut folders = Vec::new();
    let mut up = cons.parent(n);
    while let Some(f) = up {
        folders.insert(0, cons.get(f).map(|x| x.name().to_owned()).unwrap_or_default());
        up = cons.parent(f);
    }
    Some(Snap {
        container: node.is_container(),
        has_parent: cons.parent(n).is_some(),
        ssh: !node.is_container() && ssh(n),
        tunnel: !node.is_container() && crate::connect::tunnellable(cons.protocol_type(n)),
        // Domain is for Windows sign-ins: RDP, VNC with Windows logon, SMB and the external
        // tools. A folder can hold any of them.
        has_domain: node.is_container() || ["RDP", "VNC", "SMB", "IntApp"].contains(&protocol.as_str()),
        protocol,
        inherits,
        auth: cons.resolved(n, AUTH_ATTRIBUTE, INHERIT_AUTH_ATTRIBUTE).unwrap_or("auto").to_owned(),
        jump_id,
        vault_provider: cons
            .resolved(n, ony_vault::PROVIDER_ATTRIBUTE, "InheritExternalCredentialProvider")
            .unwrap_or("")
            .to_owned(),
        vault_reference: cons.resolved(n, ony_vault::REFERENCE_ATTRIBUTE, "InheritUserViaAPI").unwrap_or("").to_owned(),
        vault_title: node.attr(crate::vault::ENTRY_TITLE_ATTRIBUTE).unwrap_or("").to_owned(),
        jump_candidates,
        jump_hint,
        attributes: node.attributes.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        breadcrumb: (folders.iter().map(|f| format!("{f} › ")).collect(), node.name().to_owned()),
        icon: cons.icon(n).to_owned(),
        icon_color: cons.icon_color(n),
        own_icon_color: node.attr(ICON_COLOR_ATTRIBUTE).is_some_and(|v| !v.is_empty()),
        ext_app: cons.external_app(n).to_owned(),
        identity: cons.resolved(n, IDENTITY_FILE_ATTRIBUTE, INHERIT_IDENTITY_FILE_ATTRIBUTE).unwrap_or("").to_owned(),
        keep_awake: match cons.resolved(n, KEEP_AWAKE_ATTRIBUTE, INHERIT_KEEP_AWAKE_ATTRIBUTE) {
            // Anything but an answer reads as none, as `rdp_keep_awake` takes it.
            Some(value @ ("true" | "false")) => value.to_owned(),
            _ => String::new(),
        },
        keyboard_layout: cons
            .rdp_keyboard_layout(n)
            .and_then(ony_rdp::keys::LayoutChoice::parse)
            .map(ony_rdp::keys::LayoutChoice::value)
            .unwrap_or_default(),
        term_sound: if cons.term_sound_off(n) { "off".to_owned() } else { String::new() },
        db: !node.is_container() && DATABASE_PROTOCOLS.contains(&cons.protocol_type(n)),
        db_tls: cons.db_tls(n).to_owned(),
        db_trust_cert: cons.db_trust_cert(n),
        db_read_only: cons.db_read_only(n),
        smb: !node.is_container() && cons.protocol_type(n) == "SMB",
        smb_encrypt: cons.smb_encrypt(n).to_owned(),
        vnc: ony_core::vnc::settings(cons, n),
        rdp: RdpSnap {
            resolution: cons.resolution(n).to_owned(),
            automatic_resize: cons.automatic_resize(n),
            colors: cons.rdp_colors(n).to_owned(),
            switches: RDP_SWITCHES.iter().map(|(key, ..)| cons.rdp_switch(n, key)).collect(),
            clipboard: cons.redirect_clipboard(n),
            sound: cons.redirect_sound(n).to_owned(),
            drives: cons.redirect_disk_drives(n),
            folder: cons.redirect_disk_drives_custom(n).trim().to_owned(),
        },
        conf_version: cons.conf_version.clone(),
    })
}

impl Editor {
    fn input(&self, key: &str) -> Entity<InputState> {
        self.inputs.iter().find(|(f, _)| f.key == key).map(|(_, i)| i.clone()).expect("editor field")
    }

    /// One row: the label, the control, then the chain or room for one, so that the
    /// controls of a page line up. Under it, the folder an inherited value comes from, then
    /// the row's small print.
    fn row(
        &self,
        s: &Snap,
        label: &str,
        flag: Option<(&'static str, &'static str)>,
        control: AnyElement,
        notes: Vec<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let inherit = flag.and_then(|(key, f)| s.inherits.get(f).map(|(on, from)| (key, f, *on, from.clone())));
        let mut notes = notes;
        if let Some((_, _, true, from)) = &inherit {
            notes.insert(0, tf("Editor.InheritedFrom", &[from]));
        }
        let chain = match inherit.filter(|_| s.has_parent) {
            Some((key, f, on, from)) => {
                let help = tf(if on { "Editor.Chain.Inherited" } else { "Editor.Chain.Own" }, &[&from]);
                Button::new(SharedString::from(format!("chain-{f}")))
                    .xsmall()
                    .ghost()
                    .selected(on)
                    .icon(Lucide::Link)
                    .tooltip(help)
                    .on_click(cx.listener(move |this, _, window, cx| this.toggle_inherit(key, f, window, cx)))
                    .into_any_element()
            }
            None => div().into_any_element(),
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(LABEL_WIDTH)).flex_shrink_0().text_sm().child(label.to_owned()))
                    .child(div().flex_1().min_w_0().child(control))
                    .child(div().w(px(28.)).flex_shrink_0().child(chain)),
            )
            .children(notes.into_iter().filter(|n| !n.is_empty()).map(|n| {
                div()
                    .pl(px(LABEL_WIDTH + 8.))
                    .pr(px(36.))
                    .whitespace_normal()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(n)
            }))
            .into_any_element()
    }

    fn text_row(&self, s: &Snap, label: &str, key: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let field = FIELDS.iter().find(|f| f.key == key).copied().expect("editor field");
        let inheriting = field.inherit.is_some_and(|f| s.inherits.get(f).is_some_and(|(on, _)| *on));
        let input = Input::new(&self.input(key)).disabled(inheriting).into_any_element();
        self.row(s, label, field.inherit.map(|f| (key, f)), input, Vec::new(), cx)
    }

    fn menu_button(
        &self,
        id: &'static str,
        shown: String,
        options: Vec<(String, String)>,
        current: String,
        on_pick: impl Fn(&mut Editor, String, &mut Window, &mut Context<Editor>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.menu_button_with(id, shown, options, current, false, on_pick, cx)
    }

    /// A menu button; with `pictures`, each entry shows its connection icon before its name.
    #[allow(clippy::too_many_arguments)]
    fn menu_button_with(
        &self,
        id: &'static str,
        shown: String,
        options: Vec<(String, String)>,
        current: String,
        pictures: bool,
        on_pick: impl Fn(&mut Editor, String, &mut Window, &mut Context<Editor>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let this = cx.entity().downgrade();
        let on_pick = std::rc::Rc::new(on_pick);
        Button::new(id)
            .outline()
            .small()
            .label(shown)
            .icon(IconName::ChevronDown)
            .dropdown_menu(move |mut menu, _, _| {
                if pictures || options.len() > 12 {
                    // 70-odd icons, or as many keyboard layouts: the menu scrolls rather than
                    // running off the window.
                    menu = menu.max_h(px(420.)).scrollable(true);
                }
                for (value, label) in &options {
                    let (this, value, on_pick) = (this.clone(), value.clone(), on_pick.clone());
                    let item = if pictures {
                        let (label, picture) = (label.clone(), crate::sidebar::icon_asset(&value));
                        PopupMenuItem::element(move |_, _| {
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(match &picture {
                                    Some(p) => {
                                        crate::sidebar::picture(p.clone()).small().flex_none().into_any_element()
                                    }
                                    None => div().size_4().flex_none().into_any_element(),
                                })
                                .child(label.clone())
                        })
                    } else {
                        PopupMenuItem::new(label.clone())
                    };
                    menu = menu.item(item.checked(value == current).on_click(move |_, window, cx| {
                        let _ = this.update(cx, |e, cx| on_pick(e, value.clone(), window, cx));
                    }));
                }
                menu
            })
            .into_any_element()
    }

    fn general_page(&self, s: &Snap, cx: &mut Context<Self>) -> Vec<AnyElement> {
        vec![
            self.row(
                s,
                t("Editor.Field.Name"),
                None,
                Input::new(&self.input("Name")).into_any_element(),
                Vec::new(),
                cx,
            ),
            self.text_row(s, t("Editor.Field.Description"), "Descr", cx),
            self.text_row(s, t("Editor.Field.Panel"), "Panel", cx),
            self.icon_row(s, cx),
            self.icon_color_row(s, cx),
        ]
    }

    /// The `Icon` attribute, by name: mRemoteNG's names and Ony's device types
    /// (resources/icons). mRemote and mRemoteNG name the app's own icon, mRemoteNG's
    /// default: they are not offered, and show as the protocol's icon. Choosing that writes
    /// mRemoteNG's default value, so the file reads in mRemoteNG as it always did. A name
    /// Ony has no picture for is kept and listed as it is.
    fn icon_row(&self, s: &Snap, cx: &mut Context<Self>) -> AnyElement {
        let is_default = is_default_icon(&s.icon);
        let mut options: Vec<(String, String)> =
            vec![(DEFAULT_ICON.to_owned(), t("Ony.Editor.IconDefault").to_owned())];
        options.extend(crate::assets::connection_icons().into_iter().map(|n| (n.to_owned(), n.to_owned())));
        if !is_default && !options.iter().any(|(v, _)| *v == s.icon) {
            options.push((s.icon.clone(), s.icon.clone()));
        }
        let picker = self.menu_button_with(
            "icon",
            if is_default { t("Ony.Editor.IconDefault").to_owned() } else { s.icon.clone() },
            options,
            if is_default { DEFAULT_ICON.to_owned() } else { s.icon.clone() },
            true,
            |e, v, _, cx| e.pick_value("Icon", "InheritIcon", v, cx),
            cx,
        );
        // What the tree shows, in its colour.
        let path = crate::sidebar::icon_asset(&s.icon).unwrap_or_else(|| {
            if s.container {
                crate::sidebar::folder_picture(false)
            } else {
                crate::sidebar::protocol_picture(&s.protocol)
            }
        });
        let color = crate::sidebar::icon_color(s.icon_color.as_deref());
        let picture = crate::sidebar::picture(path).size_6().when_some(color, |i, c| i.text_color(c));
        let control = div().flex().items_center().gap_2().child(picture).child(picker).into_any_element();
        self.row(s, t("Editor.Field.Icon"), Some(("Icon", "InheritIcon")), control, Vec::new(), cx)
    }

    /// `OnyIconColor`: a swatch from the palettes, a `#RRGGBB` typed in, or the sliders.
    /// Without one the icon follows the theme.
    fn icon_color_row(&self, s: &Snap, cx: &mut Context<Self>) -> AnyElement {
        let field = ColorSelect::new(&self.icon_color).small().placeholder(t("Ony.Editor.IconColorTheme"));
        let reset = s.own_icon_color.then(|| {
            Button::new("icon-color-theme").small().ghost().label(t("Ony.Editor.IconColorReset")).on_click(cx.listener(
                |this, _, window, cx| {
                    this.pick_color(None, cx);
                    this.reload(ICON_COLOR_ATTRIBUTE, window, cx);
                },
            ))
        });
        let control = div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().w(px(200.)).child(field))
            .children(reset)
            .into_any_element();
        self.row(
            s,
            t("Ony.Editor.IconColor"),
            Some((ICON_COLOR_ATTRIBUTE, INHERIT_ICON_COLOR_ATTRIBUTE)),
            control,
            vec![t("Ony.Editor.IconColorHint").to_owned()],
            cx,
        )
    }

    fn connection_page(&self, s: &Snap, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut options: Vec<(String, String)> =
            PROTOCOLS.iter().map(|p| (p.to_string(), crate::workspace::protocol_label(p))).collect();
        if !PROTOCOLS.contains(&s.protocol.as_str()) {
            options.push((s.protocol.clone(), s.protocol.clone()));
        }
        let picker = self.menu_button(
            "protocol",
            crate::workspace::protocol_label(&s.protocol),
            options,
            s.protocol.clone(),
            |e, p, window, cx| e.pick_protocol(p, window, cx),
            cx,
        );
        let mut rows = vec![self.row(
            s,
            t("Editor.Field.Protocol"),
            Some(("Protocol", "InheritProtocol")),
            picker,
            Vec::new(),
            cx,
        )];
        let sqlite = s.protocol == "SQLite" && !s.container;
        if !s.container && !sqlite {
            rows.push(self.row(
                s,
                t("Editor.Field.Host"),
                None,
                Input::new(&self.input("Hostname")).into_any_element(),
                Vec::new(),
                cx,
            ));
        }
        let sql_server = shows_instance(s);
        if sql_server {
            rows.push(self.row(
                s,
                t("Editor.Field.Instance"),
                None,
                Input::new(&self.instance).into_any_element(),
                vec![t("Editor.InstanceHint").to_owned()],
                cx,
            ));
        }
        let mut port = vec![self.port_note.clone().unwrap_or_default()];
        if sql_server && !self.instance.read(cx).value().trim().is_empty() {
            port.push(t("Editor.InstancePortNote").to_owned());
        }
        if s.container {
            port.push(t("Editor.FolderConnectionNote").to_owned());
        }
        let inheriting = s.inherits.get("InheritPort").is_some_and(|(on, _)| *on);
        let port_input = Input::new(&self.input("Port")).disabled(inheriting).into_any_element();
        if !sqlite {
            rows.push(self.row(s, t("Editor.Field.Port"), Some(("Port", "InheritPort")), port_input, port, cx));
        }
        if s.protocol == "IntApp" || s.container {
            let mut options = vec![(String::new(), t("Editor.ExternalAppNone").to_owned())];
            options
                .extend(crate::prefs::Prefs::global(cx).external_tools().into_iter().map(|t| (t.name.clone(), t.name)));
            if !s.ext_app.is_empty() && !options.iter().any(|(v, _)| v.eq_ignore_ascii_case(&s.ext_app)) {
                options.push((s.ext_app.clone(), s.ext_app.clone()));
            }
            let shown = options
                .iter()
                .find(|(v, _)| v.eq_ignore_ascii_case(&s.ext_app))
                .map(|(_, l)| l.clone())
                .unwrap_or_else(|| s.ext_app.clone());
            let picker = self.menu_button(
                "ext-app",
                shown,
                options,
                s.ext_app.clone(),
                |e, v, _, cx| e.pick_value("ExtApp", "InheritExtApp", v, cx),
                cx,
            );
            rows.push(self.row(
                s,
                t("Editor.Field.ExternalApp"),
                Some(("ExtApp", "InheritExtApp")),
                picker,
                vec![t("Editor.ExternalAppHint").to_owned()],
                cx,
            ));
        }
        // Only an RDP session can be kept awake; a folder carries the answer for the
        // connections under it, as it does every other inherited value.
        if s.protocol == "RDP" || s.container {
            let options = vec![
                (String::new(), t("Ony.Editor.KeepAwake.FromSettings").to_owned()),
                ("true".to_owned(), t("Ony.Editor.KeepAwake.Yes").to_owned()),
                ("false".to_owned(), t("Ony.Editor.KeepAwake.No").to_owned()),
            ];
            let shown = options.iter().find(|(v, _)| *v == s.keep_awake).map(|(_, l)| l.clone()).unwrap_or_default();
            let picker = self.menu_button(
                "keep-awake",
                shown,
                options,
                s.keep_awake.clone(),
                |e, v, _, cx| e.pick_keep_awake(v, cx),
                cx,
            );
            rows.push(self.row(
                s,
                t("Ony.Editor.Field.KeepAwake"),
                Some((KEEP_AWAKE_ATTRIBUTE, INHERIT_KEEP_AWAKE_ATTRIBUTE)),
                picker,
                vec![t("Ony.Editor.KeepAwakeNote").to_owned()],
                cx,
            ));
        }
        // The Windows keyboard layout an RDP session is given at logon; a folder carries it for
        // the connections under it.
        if s.protocol == "RDP" || s.container {
            let mut layouts: Vec<(String, String)> = ony_rdp::keys::WINDOWS_LAYOUTS
                .iter()
                .map(|(klid, name)| (ony_rdp::keys::LayoutChoice::Layout(*klid).value(), (*name).to_owned()))
                .collect();
            layouts.sort_by(|a, b| a.1.cmp(&b.1));
            let mut options = vec![
                (String::new(), t("Ony.Editor.KeyboardLayout.FromSettings").to_owned()),
                ("auto".to_owned(), t("Ony.Keyboard.Automatic").to_owned()),
            ];
            options.extend(layouts);
            let shown =
                options.iter().find(|(v, _)| *v == s.keyboard_layout).map(|(_, l)| l.clone()).unwrap_or_default();
            let picker = self.menu_button(
                "keyboard-layout",
                shown,
                options,
                s.keyboard_layout.clone(),
                |e, v, _, cx| e.pick_keyboard_layout(v, cx),
                cx,
            );
            rows.push(self.row(
                s,
                t("Ony.Editor.Field.KeyboardLayout"),
                Some((KEYBOARD_LAYOUT_ATTRIBUTE, INHERIT_KEYBOARD_LAYOUT_ATTRIBUTE)),
                picker,
                vec![t("Ony.Editor.KeyboardLayoutNote").to_owned()],
                cx,
            ));
        }
        // What opens in a terminal tab; a folder carries the silence for those under it.
        if matches!(s.protocol.as_str(), "SSH1" | "SSH2" | "IntApp") || s.container {
            let options = vec![
                (String::new(), t("Ony.Editor.TermSound.FromSettings").to_owned()),
                ("off".to_owned(), t("Ony.Editor.TermSound.Off").to_owned()),
            ];
            let shown = options.iter().find(|(v, _)| *v == s.term_sound).map(|(_, l)| l.clone()).unwrap_or_default();
            let picker = self.menu_button(
                "term-sound",
                shown,
                options,
                s.term_sound.clone(),
                |e, v, _, cx| e.pick_term_sound(v, cx),
                cx,
            );
            rows.push(self.row(
                s,
                t("Ony.Editor.Field.TermSound"),
                Some((TERM_SOUND_ATTRIBUTE, INHERIT_TERM_SOUND_ATTRIBUTE)),
                picker,
                vec![t("Ony.Editor.TermSoundNote").to_owned()],
                cx,
            ));
        }
        if s.protocol == "VNC" || s.container {
            rows.extend(self.vnc_rows(s, cx));
        }
        if s.db || s.container {
            rows.extend(self.database_rows(s, cx));
        }
        if s.smb || s.container {
            rows.extend(self.smb_rows(s, cx));
        }
        if s.ssh || s.tunnel {
            rows.push(section(t("Editor.Route"), cx));
            let mut options = vec![(String::new(), t("Editor.JumpHost.Direct").to_owned())];
            options.extend(s.jump_candidates.iter().cloned());
            let shown = options
                .iter()
                .find(|(id, _)| *id == s.jump_id)
                .map(|(_, l)| l.clone())
                .unwrap_or_else(|| t("Editor.JumpHost.Direct").to_owned());
            let picker =
                self.menu_button("jump", shown, options, s.jump_id.clone(), |e, id, _, cx| e.pick_jump(id, cx), cx);
            rows.push(self.row(s, t("Editor.Field.JumpHost"), None, picker, vec![s.jump_hint.clone()], cx));
        }
        rows
    }

    /// The Share section of an SMB connection: where a pane starts, and whether the
    /// connection must be encrypted.
    fn smb_rows(&self, s: &Snap, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = vec![section(t("Ony.Editor.Smb"), cx)];
        rows.push(self.share_row(s, cx));
        let inheriting = s.inherits.get(INHERIT_SMB_FOLDER_ATTRIBUTE).is_some_and(|(on, _)| *on);
        let input = Input::new(&self.input(SMB_FOLDER_ATTRIBUTE)).disabled(inheriting).into_any_element();
        rows.push(self.row(
            s,
            t("Ony.Editor.Smb.Folder"),
            Some((SMB_FOLDER_ATTRIBUTE, INHERIT_SMB_FOLDER_ATTRIBUTE)),
            input,
            vec![t("Ony.Editor.Smb.FolderHint").to_owned()],
            cx,
        ));
        let options: Vec<(String, String)> = ["require", "prefer", "off"]
            .iter()
            .map(|v| (v.to_string(), t(&format!("Ony.Editor.Smb.Encrypt.{v}")).to_owned()))
            .collect();
        let shown = options.iter().find(|(v, _)| *v == s.smb_encrypt).map(|(_, l)| l.clone()).unwrap_or_default();
        let picker = self.menu_button(
            "smb-encrypt",
            shown,
            options,
            s.smb_encrypt.clone(),
            |e, v, _, cx| e.pick_value(SMB_ENCRYPT_ATTRIBUTE, INHERIT_SMB_ENCRYPT_ATTRIBUTE, v, cx),
            cx,
        );
        rows.push(self.row(
            s,
            t("Ony.Editor.Smb.Encrypt"),
            Some((SMB_ENCRYPT_ATTRIBUTE, INHERIT_SMB_ENCRYPT_ATTRIBUTE)),
            picker,
            vec![t("Ony.Editor.Smb.EncryptHint").to_owned(), t("Ony.Editor.Smb.NtlmNote").to_owned()],
            cx,
        ));
        rows
    }

    /// The Share row: the field, List shares, and what that found, each a button that fills
    /// the field.
    fn share_row(&self, s: &Snap, cx: &mut Context<Self>) -> AnyElement {
        let inheriting = s.inherits.get(INHERIT_SMB_SHARE_ATTRIBUTE).is_some_and(|(on, _)| *on);
        let input = Input::new(&self.input(SMB_SHARE_ATTRIBUTE)).disabled(inheriting);
        let list = Button::new("smb-list-shares")
            .small()
            .label(t("Ony.Editor.Smb.ListShares"))
            .loading(self.listing)
            .disabled(self.listing || inheriting)
            .on_click(cx.listener(|this, _, window, cx| this.list_shares(window, cx)));
        let found = match &self.shares {
            Some(Ok(names)) if names.is_empty() => {
                Some(div().text_sm().text_color(cx.theme().muted_foreground).child(t("Ony.Editor.Smb.NoShares")))
            }
            Some(Ok(names)) => {
                Some(div().flex().flex_wrap().gap_1().children(names.iter().enumerate().map(|(i, name)| {
                    let picked = name.clone();
                    Button::new(("smb-share", i))
                        .small()
                        .ghost()
                        .label(name.clone())
                        .on_click(cx.listener(move |this, _, window, cx| this.pick_share(&picked, window, cx)))
                })))
            }
            Some(Err(why)) => {
                Some(div().text_sm().text_color(cx.theme().danger).whitespace_normal().child(why.clone()))
            }
            None => None,
        };
        let control = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().flex().items_center().gap_2().child(div().flex_1().child(input)).child(list))
            .children(found)
            .into_any_element();
        self.row(
            s,
            t("Ony.Editor.Smb.Share"),
            Some((SMB_SHARE_ATTRIBUTE, INHERIT_SMB_SHARE_ATTRIBUTE)),
            control,
            vec![t("Ony.Editor.Smb.ShareHint").to_owned()],
            cx,
        )
    }

    /// A share List shares found, put in the Share field.
    pub(crate) fn pick_share(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_value(SMB_SHARE_ATTRIBUTE, INHERIT_SMB_SHARE_ATTRIBUTE, name.to_owned(), cx);
        self.reload(SMB_SHARE_ATTRIBUTE, window, cx);
    }

    /// What List shares found, for the tests: `None` while it waits or before it is pressed.
    #[cfg(test)]
    pub(crate) fn shares_found(&self) -> Option<Result<Vec<String>, String>> {
        if self.listing {
            None
        } else {
            self.shares.clone()
        }
    }

    /// Signs in to the server as the connection says, as it stands in the editor, and lists
    /// its shares. Nothing is kept: the connection goes when the list is read.
    pub(crate) fn list_shares(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut config) = self.with_doc(cx, |doc| crate::connect::smb_config(doc, self.node)) else { return };
        let missing = if config.host.is_empty() {
            Some("Ony.Editor.Smb.NeedsHost")
        } else if config.password.is_empty() && !config.username.is_empty() {
            Some("Ony.Editor.Smb.NeedsPassword")
        } else {
            None
        };
        if let Some(key) = missing {
            self.shares = Some(Err(t(key).to_owned()));
            cx.notify();
            return;
        }
        config.timeout = std::time::Duration::from_secs(10);
        self.listing = true;
        self.shares = None;
        cx.notify();
        let task = cx.background_spawn(async move {
            let smb = ony_smb::Smb::connect(&config).map_err(|e| crate::files_view::smb_why(&e))?;
            smb.shares().map_err(|e| e.to_string())
        });
        cx.spawn_in(window, async move |this, cx| {
            let found = task.await;
            let _ = this.update(cx, |editor, cx| {
                editor.listing = false;
                editor.shares = Some(found);
                cx.notify();
            });
        })
        .detach();
    }

    /// The Database section: what to open, how to encrypt, and whether it only reads.
    fn database_rows(&self, s: &Snap, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = vec![section(t("Ony.Editor.Database"), cx)];
        let (label, hint) = match s.protocol.as_str() {
            "Oracle" if !s.container => ("Ony.Editor.Db.ServiceName", "Ony.Editor.Db.ServiceNameHint"),
            "SQLite" if !s.container => ("Ony.Editor.Db.File", "Ony.Editor.Db.FileHint"),
            _ => ("Ony.Editor.Db.Name", "Ony.Editor.Db.NameHint"),
        };
        let inheriting = s.inherits.get(INHERIT_DB_NAME_ATTRIBUTE).is_some_and(|(on, _)| *on);
        let input = Input::new(&self.input(DB_NAME_ATTRIBUTE)).disabled(inheriting).into_any_element();
        rows.push(self.row(
            s,
            t(label),
            Some((DB_NAME_ATTRIBUTE, INHERIT_DB_NAME_ATTRIBUTE)),
            input,
            vec![t(hint).to_owned()],
            cx,
        ));
        let yes_no = |on: bool| {
            let options = vec![
                ("false".to_owned(), t("Ony.Editor.Db.No").to_owned()),
                ("true".to_owned(), t("Ony.Editor.Db.Yes").to_owned()),
            ];
            let shown = t(if on { "Ony.Editor.Db.Yes" } else { "Ony.Editor.Db.No" }).to_owned();
            (options, shown, on.to_string())
        };
        // A SQLite file has nothing to encrypt the way to.
        if s.protocol != "SQLite" || s.container {
            let options: Vec<(String, String)> = ["require", "prefer", "off"]
                .iter()
                .map(|v| (v.to_string(), t(&format!("Ony.Editor.Db.Tls.{v}")).to_owned()))
                .collect();
            let shown = options.iter().find(|(v, _)| *v == s.db_tls).map(|(_, l)| l.clone()).unwrap_or_default();
            let picker = self.menu_button(
                "db-tls",
                shown,
                options,
                s.db_tls.clone(),
                |e, v, _, cx| e.pick_value(DB_TLS_ATTRIBUTE, INHERIT_DB_TLS_ATTRIBUTE, v, cx),
                cx,
            );
            rows.push(self.row(
                s,
                t("Ony.Editor.Db.Tls"),
                Some((DB_TLS_ATTRIBUTE, INHERIT_DB_TLS_ATTRIBUTE)),
                picker,
                Vec::new(),
                cx,
            ));
        }
        // Oracle's driver checks every certificate and cannot be told otherwise.
        if (s.protocol != "SQLite" && s.protocol != "Oracle") || s.container {
            let (options, shown, current) = yes_no(s.db_trust_cert);
            let picker = self.menu_button(
                "db-trust",
                shown,
                options,
                current,
                |e, v, _, cx| e.pick_value(DB_TRUST_CERT_ATTRIBUTE, INHERIT_DB_TRUST_CERT_ATTRIBUTE, v, cx),
                cx,
            );
            rows.push(self.row(
                s,
                t("Ony.Editor.Db.TrustCert"),
                Some((DB_TRUST_CERT_ATTRIBUTE, INHERIT_DB_TRUST_CERT_ATTRIBUTE)),
                picker,
                vec![t("Ony.Editor.Db.TrustCertHint").to_owned()],
                cx,
            ));
        }
        // The certificate a trusted PostgreSQL server is held to; emptied, the next is kept.
        if s.protocol == "PostgreSQL" && !s.container && s.db_trust_cert {
            let input =
                Input::new(&self.input(DB_CERTIFICATE_ATTRIBUTE)).font_family(crate::fonts::MONO).into_any_element();
            rows.push(self.row(
                s,
                t("Ony.Editor.Db.Certificate"),
                None,
                input,
                vec![t("Ony.Editor.Db.CertificateHint").to_owned()],
                cx,
            ));
        }
        let (options, shown, current) = yes_no(s.db_read_only);
        let picker = self.menu_button(
            "db-read-only",
            shown,
            options,
            current,
            |e, v, _, cx| e.pick_value(DB_READ_ONLY_ATTRIBUTE, INHERIT_DB_READ_ONLY_ATTRIBUTE, v, cx),
            cx,
        );
        rows.push(self.row(
            s,
            t("Ony.Editor.Db.ReadOnly"),
            Some((DB_READ_ONLY_ATTRIBUTE, INHERIT_DB_READ_ONLY_ATTRIBUTE)),
            picker,
            vec![t("Ony.Editor.Db.ReadOnlyHint").to_owned()],
            cx,
        ));
        rows
    }

    fn credentials_page(&self, s: &Snap, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = vec![self.text_row(s, t("Editor.Field.Username"), "Username", cx)];
        // Where the user name comes from when the connection gives none.
        if matches!(
            ony_vault::Provider::from_attribute(&s.vault_provider),
            Some(
                ony_vault::Provider::KeePassXc
                    | ony_vault::Provider::OnePassword
                    | ony_vault::Provider::Bitwarden
                    | ony_vault::Provider::Passbolt
                    | ony_vault::Provider::ProtonPass
            )
        ) {
            let field = FIELDS.iter().find(|f| f.key == "Username").copied().expect("editor field");
            let inheriting = field.inherit.is_some_and(|f| s.inherits.get(f).is_some_and(|(on, _)| *on));
            let input = Input::new(&self.input("Username")).disabled(inheriting).into_any_element();
            rows[0] = self.row(
                s,
                t("Editor.Field.Username"),
                field.inherit.map(|f| ("Username", f)),
                input,
                vec![t("Ony.Editor.UsernameFromManager").to_owned()],
                cx,
            );
        }
        if s.has_domain {
            rows.push(self.text_row(s, t("Editor.Field.Domain"), "Domain", cx));
        }
        // Not greyed as a whole: an inherited password can still be shown and copied.
        let inheriting = s.inherits.get("InheritPassword").is_some_and(|(on, _)| *on);
        let password = self.password.clone();
        let copy_from = self.password.clone();
        let control = div()
            .flex()
            .gap_1()
            .child(
                div().flex_1().child(
                    Input::new(&self.password).mask_toggle().font_family(crate::fonts::MONO).disabled(inheriting),
                ),
            )
            .child(
                Button::new("pw-copy").ghost().small().icon(IconName::Copy).tooltip(t("Editor.CopyPassword")).on_click(
                    move |_, _, cx| {
                        let text = copy_from.read(cx).value().to_string();
                        if !text.is_empty() {
                            crate::security::copy_secret(text, cx);
                        }
                    },
                ),
            )
            .child(
                Button::new("pw-paste")
                    .ghost()
                    .small()
                    .icon(Lucide::ClipboardPaste)
                    .tooltip(t("Editor.PastePassword"))
                    .disabled(inheriting)
                    .on_click(move |_, window, cx| {
                        // Strip leading and trailing line breaks: password managers often copy
                        // one along, which silently makes the password wrong.
                        if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                            let text = text.trim_matches(['\r', '\n']).to_owned();
                            password.update(cx, |s, cx| s.set_value(text, window, cx));
                        }
                    }),
            )
            .into_any_element();
        rows.push(self.row(
            s,
            t("Editor.Field.Password"),
            Some(("Password", "InheritPassword")),
            control,
            Vec::new(),
            cx,
        ));
        rows.extend(self.password_manager_rows(s, cx));

        if s.ssh || s.container {
            rows.push(section("SSH", cx));
            let options: Vec<(String, String)> =
                SSH_AUTH_MODES.iter().map(|m| (m.to_string(), t(&format!("Ony.SSH.Auth.{m}")).to_owned())).collect();
            let shown = options.iter().find(|(v, _)| *v == s.auth).map(|(_, l)| l.clone()).unwrap_or(s.auth.clone());
            let picker = self.menu_button(
                "ssh-auth",
                shown,
                options,
                s.auth.clone(),
                |e, v, _, cx| e.pick_value(AUTH_ATTRIBUTE, INHERIT_AUTH_ATTRIBUTE, v, cx),
                cx,
            );
            rows.push(self.row(
                s,
                t("Ony.Editor.SSHAuth"),
                Some((AUTH_ATTRIBUTE, INHERIT_AUTH_ATTRIBUTE)),
                picker,
                vec![t("Ony.Editor.SSHAuthHint").to_owned()],
                cx,
            ));
            if s.auth == "key" || s.container {
                rows.push(self.text_row(s, t("Ony.Editor.IdentityFile"), IDENTITY_FILE_ATTRIBUTE, cx));
                let identity = s.identity.clone();
                let buttons = div()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("keygen")
                            .small()
                            .outline()
                            .icon(Lucide::KeyRound)
                            .label(t("Ony.Editor.GenerateKey"))
                            .on_click(cx.listener(|e, _, window, cx| e.ask_keygen(window, cx))),
                    )
                    .child(
                        Button::new("copy-public")
                            .small()
                            .outline()
                            .icon(Lucide::Copy)
                            .label(t("Ony.Editor.CopyPublicKey"))
                            .disabled(identity.is_empty())
                            .on_click(cx.listener(move |e, _, _, cx| {
                                let path = crate::keygen::expand(&identity);
                                match crate::keygen::public_key(&path) {
                                    Ok(k) => {
                                        cx.write_to_clipboard(ClipboardItem::new_string(k));
                                        e.key_note = Some(t("Ony.Editor.PublicKeyCopied").to_owned());
                                    }
                                    Err(err) => e.key_note = Some(err),
                                }
                                cx.notify();
                            })),
                    )
                    .into_any_element();
                let note = self.key_note.clone().map(|n| vec![n]).unwrap_or_default();
                rows.push(self.row(s, "", None, buttons, note, cx));
            }
        }
        rows
    }

    /// Where the password comes from: the file, or a password manager and its entry.
    fn password_manager_rows(&self, s: &Snap, cx: &mut Context<Self>) -> Vec<AnyElement> {
        use ony_vault::{Provider, Reference};
        let raw = s.vault_provider.trim();
        let current = Provider::from_attribute(raw);
        let mut options = vec![
            ("None".to_owned(), t("Ony.Editor.PasswordFromFile").to_owned()),
            (Provider::KeePassXc.attribute_value().to_owned(), Provider::KeePassXc.name().to_owned()),
            (Provider::OnePassword.attribute_value().to_owned(), Provider::OnePassword.name().to_owned()),
            (Provider::Bitwarden.attribute_value().to_owned(), Provider::Bitwarden.name().to_owned()),
            (Provider::Passbolt.attribute_value().to_owned(), Provider::Passbolt.name().to_owned()),
            (Provider::ProtonPass.attribute_value().to_owned(), Provider::ProtonPass.name().to_owned()),
        ];
        // What the file names but Ony cannot read from (yet), shown as it is.
        match current {
            Some(p) if !p.supported() => {
                options.push((p.attribute_value().to_owned(), tf("Ony.Editor.NotReadYet", &[p.name()])))
            }
            None if !raw.is_empty() && raw != "None" => options.push((raw.to_owned(), raw.to_owned())),
            _ => {}
        }
        let value = match current {
            Some(p) => p.attribute_value().to_owned(),
            None if raw.is_empty() => "None".to_owned(),
            None => raw.to_owned(),
        };
        let shown = options.iter().find(|(v, _)| *v == value).map(|(_, l)| l.clone()).unwrap_or_default();
        let picker = self.menu_button("pw-from", shown, options, value, |e, v, _, cx| e.pick_password_from(v, cx), cx);
        let mut rows = vec![self.row(
            s,
            t("Ony.Editor.PasswordFrom"),
            Some((ony_vault::PROVIDER_ATTRIBUTE, "InheritExternalCredentialProvider")),
            picker,
            vec![t("Ony.Editor.PasswordFromHint").to_owned()],
            cx,
        )];
        if let Some(
            provider @ (Provider::KeePassXc
            | Provider::OnePassword
            | Provider::Bitwarden
            | Provider::Passbolt
            | Provider::ProtonPass),
        ) = current.filter(|_| !s.container)
        {
            // The entry's title: as a KeePass reference keeps it, as Ony noted a 1Password
            // item's when it was chosen; otherwise the reference itself.
            let entry = match Reference::parse(provider, &s.vault_reference) {
                _ if s.vault_reference.trim().is_empty() => t("Ony.Editor.NoEntry").to_owned(),
                Ok(Reference::OnePassword(_) | Reference::ProtonPass(_)) if !s.vault_title.is_empty() => {
                    s.vault_title.clone()
                }
                Ok(r @ (Reference::KeePass { .. } | Reference::Bitwarden { .. } | Reference::Passbolt { .. })) => {
                    r.label()
                }
                _ => s.vault_reference.clone(),
            };
            let hint = match provider {
                Provider::OnePassword => t("Ony.Editor.OnePasswordHint"),
                Provider::Bitwarden => t("Ony.Editor.BitwardenHint"),
                Provider::Passbolt => t("Ony.Editor.PassboltHint"),
                Provider::ProtonPass => t("Ony.Editor.ProtonPassHint"),
                _ => t("Ony.Editor.KeePassHint"),
            };
            let control = div()
                .flex()
                .gap_2()
                .items_center()
                .child(div().flex_1().min_w_0().truncate().text_sm().child(entry))
                .child(Button::new("kx-choose").small().outline().label(t("Ony.Editor.ChooseEntry")).on_click(
                    cx.listener(|e, _, window, cx| {
                        let node = e.node;
                        if let Some(ws) = e.ws.upgrade() {
                            ws.update(cx, |w, cx| w.choose_entry(node, window, cx));
                        }
                    }),
                ))
                .into_any_element();
            rows.push(self.row(
                s,
                t("Ony.Editor.Entry"),
                Some((ony_vault::REFERENCE_ATTRIBUTE, "InheritUserViaAPI")),
                control,
                vec![hint.to_owned()],
                cx,
            ));
        }
        rows
    }

    /// Another source picked for the password: an entry of the one before does not carry over.
    fn pick_password_from(&mut self, value: String, cx: &mut Context<Self>) {
        self.change(cx, |cons, n| {
            let before = cons.resolved(n, ony_vault::PROVIDER_ATTRIBUTE, "InheritExternalCredentialProvider");
            let changed = before.unwrap_or("None") != value;
            if let Some(node) = cons.get_mut(n) {
                if changed {
                    node.set_attr(ony_vault::REFERENCE_ATTRIBUTE, "");
                    node.attributes.remove(crate::vault::ENTRY_TITLE_ATTRIBUTE);
                    node.set_attr("InheritUserViaAPI", "false");
                }
                node.set_attr(ony_vault::PROVIDER_ATTRIBUTE, value);
                node.set_attr("InheritExternalCredentialProvider", "false");
            }
        });
    }

    /// The attributes as the file has them, for what the pages do not show. Read-only.
    fn advanced_page(&self, s: &Snap, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let filter = self.filter.read(cx).value().to_lowercase();
        let shown: Vec<&(String, String)> = s
            .attributes
            .iter()
            .filter(|(k, v)| {
                filter.is_empty() || k.to_lowercase().contains(&filter) || v.to_lowercase().contains(&filter)
            })
            .collect();
        let mut rows = vec![
            div().text_xs().text_color(cx.theme().muted_foreground).child(t("Editor.AdvancedNote")).into_any_element(),
            div().child(Input::new(&self.filter)).into_any_element(),
        ];
        rows.extend(shown.into_iter().map(|(k, v)| {
            div()
                .flex()
                .gap_2()
                .text_xs()
                .child(div().w(px(220.)).flex_shrink_0().text_color(cx.theme().muted_foreground).child(k.clone()))
                .child(div().flex_1().overflow_hidden().child(v.clone()))
                .into_any_element()
        }));
        rows
    }
}

impl Editor {
    /// The VNC display section: mRemoteNG's own attributes, each with its Inherit flag.
    /// The RDP display page, then the RDP local resources page (`resources`): mRemoteNG's own
    /// attributes, each inheritable.
    fn rdp_rows(&self, s: &Snap, resources: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let r = &s.rdp;
        let mut rows = Vec::new();
        let option = |value: &str, label: &str| (value.to_owned(), label.to_owned());
        let yes_no = || vec![option("true", t("Ony.Editor.Db.Yes")), option("false", t("Ony.Editor.Db.No"))];
        let pick = |id: &'static str,
                    label: &str,
                    key: &'static str,
                    flag: &'static str,
                    options: Vec<(String, String)>,
                    current: String,
                    notes: Vec<String>,
                    rows: &mut Vec<AnyElement>,
                    cx: &mut Context<Self>| {
            let shown = options.iter().find(|(o, _)| *o == current).map(|(_, l)| l.clone()).unwrap_or(current.clone());
            let picker =
                self.menu_button(id, shown, options, current, move |e, v, _, cx| e.pick_value(key, flag, v, cx), cx);
            rows.push(self.row(s, label, Some((key, flag)), picker, notes, cx));
        };

        if !resources {
            let mut sizes = vec![
                option("FitToWindow", t("Ony.Editor.Rdp.FitToPanel")),
                option("SmartSize", t("Editor.Resolution.SmartSize")),
                option("Fullscreen", t("Editor.Resolution.Fullscreen")),
            ];
            sizes.extend(FIXED_RESOLUTIONS.iter().map(|r| option(&format!("Res{r}"), &r.replace('x', " × "))));
            // mRemoteNG 1.78, which writes 2.8 and 2.9, reads a fixed size as Smart size.
            let mut notes = vec![t("Ony.Editor.Rdp.ResolutionHint").to_owned()];
            if r.resolution.starts_with("Res") && ["2.8", "2.9"].contains(&s.conf_version.as_str()) {
                notes.push(t("Editor.ResolutionFixedNote").to_owned());
            }
            pick(
                "rdp-resolution",
                t("Editor.Field.Resolution"),
                "Resolution",
                "InheritResolution",
                sizes,
                r.resolution.clone(),
                notes,
                &mut rows,
                cx,
            );
            if r.resolution == "FitToWindow" {
                pick(
                    "rdp-resize",
                    t("Ony.Editor.Rdp.Resize"),
                    "AutomaticResize",
                    "InheritAutomaticResize",
                    yes_no(),
                    r.automatic_resize.to_string(),
                    vec![t("Ony.Editor.Rdp.ResizeNote").to_owned()],
                    &mut rows,
                    cx,
                );
            }

            let depth = ony_rdp::color_depth(&r.colors).unwrap_or(32);
            let use_depth = crate::prefs::Prefs::global(cx).rdp_use_connection_color_depth();
            let mut notes = vec![t("Ony.Editor.Rdp.ColorsNote").to_owned()];
            if depth == 24 || (matches!(depth, 15 | 16) && !use_depth) {
                notes.push(
                    t(if depth == 24 { "Ony.Editor.Rdp.Colors24" } else { "Ony.Editor.Rdp.ColorsAt32" }).to_owned(),
                );
            }
            pick(
                "rdp-colors",
                t("Ony.Editor.Rdp.Colors"),
                "Colors",
                "InheritColors",
                vec![
                    option("Colors256", t("Ony.Editor.Rdp.Colors256")),
                    option("Colors15Bit", t("Ony.Editor.Rdp.Colors15")),
                    option("Colors16Bit", t("Ony.Editor.Rdp.Colors16")),
                    option("Colors24Bit", t("Ony.Editor.Rdp.Colors24Bit")),
                    option("Colors32Bit", t("Ony.Editor.Rdp.Colors32")),
                ],
                r.colors.clone(),
                notes,
                &mut rows,
                cx,
            );
            for (i, (key, flag, label, note)) in RDP_SWITCHES.into_iter().enumerate() {
                pick(
                    SWITCH_IDS[i],
                    t(label),
                    key,
                    flag,
                    yes_no(),
                    r.switches[i].to_string(),
                    vec![t(note).to_owned()],
                    &mut rows,
                    cx,
                );
            }
            return rows;
        }

        pick(
            "rdp-clipboard",
            t("Ony.Editor.Rdp.Clipboard"),
            "RedirectClipboard",
            "InheritRedirectClipboard",
            yes_no(),
            r.clipboard.to_string(),
            vec![t("Ony.Editor.Rdp.ClipboardNote").to_owned()],
            &mut rows,
            cx,
        );
        // Do not play leaves the sound channel out: the server sends no sound at all.
        pick(
            "rdp-sound",
            t("Ony.Editor.Rdp.Sound"),
            "RedirectSound",
            "InheritRedirectSound",
            ["BringToThisComputer", "LeaveAtRemoteComputer", "DoNotPlay"]
                .iter()
                .map(|v| (v.to_string(), t(&format!("Ony.Editor.Rdp.Sound.{v}")).to_owned()))
                .collect(),
            r.sound.clone(),
            vec![t("Ony.Editor.Rdp.SoundNote").to_owned()],
            &mut rows,
            cx,
        );
        // mRemoteNG's RedirectDiskDrives: on Windows every local drive; here the one folder
        // below, or Settings' one. 2.6 and 2.7 write it as a boolean, 2.8 and later as the
        // RDPDiskDrives enum.
        let enum_form = !matches!(s.conf_version.as_str(), "2.6" | "2.7");
        let (on, off) =
            if enum_form { (if r.folder.is_empty() { "Local" } else { "Custom" }, "None") } else { ("true", "false") };
        let shared = crate::prefs::Prefs::global(cx).shared_folder_path();
        let folder_note = if !r.folder.is_empty() {
            tf("Editor.RedirectDiskDrivesFolder", &[&r.folder])
        } else if !shared.is_empty() {
            tf("Editor.RedirectDiskDrivesFallback", &[&shared])
        } else if r.drives {
            t("Ony.Editor.Rdp.ChooseFolder").to_owned()
        } else {
            t("Ony.Editor.Rdp.NoFolder").to_owned()
        };
        pick(
            "rdp-drives",
            t("Ony.Editor.Rdp.Drives"),
            "RedirectDiskDrives",
            "InheritRedirectDiskDrives",
            vec![option(on, t("Ony.Editor.Db.Yes")), option(off, t("Ony.Editor.Db.No"))],
            if r.drives { on } else { off }.to_owned(),
            if r.drives { Vec::new() } else { vec![folder_note.clone()] },
            &mut rows,
            cx,
        );
        if r.drives {
            let inheriting = s.inherits.get("InheritRedirectDiskDrivesCustom").is_some_and(|(on, _)| *on);
            let shown = match (r.folder.is_empty(), shared.is_empty()) {
                (false, _) => r.folder.clone(),
                (true, false) => shared.clone(),
                (true, true) => t("Ony.Editor.Rdp.NoFolderChosen").to_owned(),
            };
            let control = div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w_0().truncate().text_sm().child(shown))
                .child(
                    Button::new("rdp-folder-choose")
                        .small()
                        .label(t("Settings.SharedFolderChoose"))
                        .disabled(inheriting)
                        .on_click(cx.listener(|e, _, _, cx| e.choose_shared_folder(cx))),
                )
                .when(!r.folder.is_empty() && !inheriting, |d| {
                    d.child(
                        Button::new("rdp-folder-clear")
                            .small()
                            .ghost()
                            .label(t("Settings.SharedFolderClear"))
                            .on_click(cx.listener(|e, _, _, cx| e.set_shared_folder(String::new(), cx))),
                    )
                })
                .into_any_element();
            rows.push(self.row(
                s,
                t("Editor.Field.SharedFolder"),
                Some(("RedirectDiskDrivesCustom", "InheritRedirectDiskDrivesCustom")),
                control,
                vec![folder_note],
                cx,
            ));
        }
        rows
    }

    /// The folder this connection shares, from the file dialog.
    fn choose_shared_folder(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("Settings.SharedFolderChoose").into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update(cx, |e, cx| e.set_shared_folder(path.display().to_string(), cx));
                }
            }
        })
        .detach();
    }

    /// This connection's own folder; empty shares Settings' one. In a 2.8 or later file,
    /// RedirectDiskDrives says Custom while there is one, as mRemoteNG writes it.
    pub(crate) fn set_shared_folder(&mut self, folder: String, cx: &mut Context<Self>) {
        self.change(cx, |cons, n| {
            let enum_form = !matches!(cons.conf_version.as_str(), "2.6" | "2.7");
            let drives_on = cons.redirect_disk_drives(n);
            if let Some(node) = cons.get_mut(n) {
                if enum_form && drives_on {
                    node.set_attr("RedirectDiskDrives", if folder.is_empty() { "Local" } else { "Custom" });
                    node.set_attr("InheritRedirectDiskDrives", "false");
                }
                node.set_attr("RedirectDiskDrivesCustom", folder);
                node.set_attr("InheritRedirectDiskDrivesCustom", "false");
            }
        });
    }

    fn vnc_rows(&self, s: &Snap, cx: &mut Context<Self>) -> Vec<AnyElement> {
        use ony_core::vnc::{Encoding, Logon, Scaling};
        let v = &s.vnc;
        let mut rows = vec![section(t("Editor.Page.VNCDisplay"), cx)];
        let mut pick = |id: &'static str,
                        label: &str,
                        key: &'static str,
                        flag: &'static str,
                        options: Vec<(String, String)>,
                        current: String,
                        hint: Option<&str>,
                        cx: &mut Context<Self>| {
            let shown = options.iter().find(|(o, _)| *o == current).map(|(_, l)| l.clone()).unwrap_or_default();
            let picker =
                self.menu_button(id, shown, options, current, move |e, v, _, cx| e.pick_value(key, flag, v, cx), cx);
            let notes = hint.map(|h| vec![h.to_owned()]).unwrap_or_default();
            rows.push(self.row(s, label, Some((key, flag)), picker, notes, cx));
        };
        let option = |value: &str, label: &str| (value.to_owned(), label.to_owned());
        pick(
            "vnc-auth",
            t("Editor.Field.VNCAuthMode"),
            "VNCAuthMode",
            "InheritVNCAuthMode",
            vec![option("AuthVNC", t("Editor.VNC.AuthVNC")), option("AuthWin", t("Editor.VNC.AuthWin"))],
            if v.logon == Logon::Windows { "AuthWin" } else { "AuthVNC" }.to_owned(),
            Some(t("Editor.VNC.AuthHint")),
            cx,
        );
        pick(
            "vnc-scaling",
            t("Editor.Field.VNCSmartSizeMode"),
            "VNCSmartSizeMode",
            "InheritVNCSmartSizeMode",
            vec![
                option("SmartSAspect", t("Editor.VNC.SmartSAspect")),
                option("SmartSFree", t("Editor.VNC.SmartSFree")),
                option("SmartSNo", t("Editor.VNC.SmartSNo")),
            ],
            match v.scaling {
                Scaling::Aspect => "SmartSAspect",
                Scaling::Free => "SmartSFree",
                Scaling::None => "SmartSNo",
            }
            .to_owned(),
            Some(t("Editor.VNC.ScalingHint")),
            cx,
        );
        pick(
            "vnc-colors",
            t("Editor.Field.VNCColors"),
            "VNCColors",
            "InheritVNCColors",
            vec![option("ColNormal", t("Editor.VNC.ColNormal")), option("Col8Bit", t("Editor.VNC.Col8Bit"))],
            if v.eight_bit_color { "Col8Bit" } else { "ColNormal" }.to_owned(),
            None,
            cx,
        );
        pick(
            "vnc-encoding",
            t("Editor.Field.VNCEncoding"),
            "VNCEncoding",
            "InheritVNCEncoding",
            Encoding::ALL.iter().map(|e| option(e.attribute(), e.attribute().trim_start_matches("Enc"))).collect(),
            v.encoding.attribute().to_owned(),
            Some(t("Editor.VNC.EncodingHint")),
            cx,
        );
        pick(
            "vnc-view-only",
            t("Context.VNCViewOnly"),
            "VNCViewOnly",
            "InheritVNCViewOnly",
            vec![option("false", t("Ony.Editor.Db.No")), option("true", t("Ony.Editor.Db.Yes"))],
            v.view_only.to_string(),
            None,
            cx,
        );
        rows
    }
}

fn section(title: &str, cx: &App) -> AnyElement {
    div()
        .pt_3()
        .pb_1()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().muted_foreground)
        .child(title.to_owned())
        .into_any_element()
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let node = self.node;
        let Some(s) = self.with_doc(cx, |d| snap(d, node)).flatten() else {
            return div().p_4().child(t("Placeholder.SelectToEdit")).into_any_element();
        };
        // A page this node has not (the protocol changed from RDP): Connection instead.
        if !self.page.applies(&s) {
            self.page = Page::Connection;
        }
        let rows = match self.page {
            Page::General => self.general_page(&s, cx),
            Page::Connection => self.connection_page(&s, cx),
            Page::Credentials => self.credentials_page(&s, cx),
            Page::Advanced => self.advanced_page(&s, cx),
            Page::RdpDisplay => self.rdp_rows(&s, false, cx),
            Page::RdpResources => self.rdp_rows(&s, true, cx),
        };
        let current = self.page;
        let shown: Vec<Page> = Page::SHOWN.into_iter().filter(|p| p.applies(&s)).collect();
        let pages = div().w(px(160.)).flex_shrink_0().flex().flex_col().gap_1().children(shown.into_iter().map(|p| {
            Button::new(SharedString::from(format!("page-{}", p.title())))
                .ghost()
                .small()
                .w_full()
                .justify_start()
                .selected(p == current)
                .label(p.title())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.page = p;
                    cx.notify();
                }))
        }));
        let footer = div()
            .flex()
            .items_center()
            .gap_2()
            .pt_3()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                div().flex_1().overflow_hidden().text_xs().child(
                    div()
                        .flex()
                        .child(div().text_color(cx.theme().muted_foreground).child(s.breadcrumb.0.clone()))
                        .child(div().font_weight(FontWeight::MEDIUM).child(s.breadcrumb.1.clone())),
                ),
            )
            .child(
                Button::new("discard")
                    .label(t("Editor.Discard"))
                    .on_click(cx.listener(|this, _, window, cx| this.discard(window, cx))),
            )
            .child(
                Button::new("apply")
                    .primary()
                    .label(t("Editor.ApplyClose"))
                    .on_click(cx.listener(|this, _, window, cx| this.apply(window, cx))),
            );
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().flex().gap_4().h(px(420.)).child(pages).child(
                div().id("editor-page").flex_1().min_w_0().flex().flex_col().gap_2().overflow_y_scroll().children(rows),
            ))
            .child(footer)
            .into_any_element()
    }
}

impl Editor {
    /// Generate key…: a second dialog with where the key goes and its passphrase.
    pub(crate) fn ask_keygen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name =
            self.with_doc(cx, |d| d.cons().get(self.node).map(|n| n.name().to_owned())).flatten().unwrap_or_default();
        let editor = cx.entity().downgrade();
        open_keygen(
            &name,
            move |path, window, cx| {
                let _ = editor.update(cx, |e, cx| e.use_key(path, window, cx));
            },
            window,
            cx,
        );
    }

    /// A key was made: the connection signs in with it.
    fn use_key(&mut self, path: &std::path::Path, window: &mut Window, cx: &mut Context<Self>) {
        let value = path.display().to_string();
        self.change(cx, |cons, n| {
            if let Some(node) = cons.get_mut(n) {
                node.set_attr(IDENTITY_FILE_ATTRIBUTE, value);
                node.set_attr(INHERIT_IDENTITY_FILE_ATTRIBUTE, "false");
                node.set_attr(AUTH_ATTRIBUTE, "key");
                node.set_attr(INHERIT_AUTH_ATTRIBUTE, "false");
            }
        });
        self.reload(IDENTITY_FILE_ATTRIBUTE, window, cx);
        self.key_note = Some(tf("Ony.Editor.KeyGenerated", &[&path.display().to_string()]));
        cx.notify();
    }
}

/// What to do with a key once it is made: the editor and Quick Connect each sign in with it.
type OnMade = std::rc::Rc<dyn Fn(&std::path::Path, &mut Window, &mut App)>;

/// Opens the Generate key dialog for a connection called `connection` (the key's comment).
pub(crate) fn open_keygen(
    connection: &str,
    on_made: impl Fn(&std::path::Path, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let on_made: OnMade = std::rc::Rc::new(on_made);
    let form = cx.new(|cx| KeygenForm::new(on_made, connection, window, cx));
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.w(px(480.)).close_button(false).overlay_closable(false).child(form.clone())
    });
}

/// The Generate key dialog.
pub struct KeygenForm {
    on_made: OnMade,
    path: Entity<InputState>,
    passphrase: Entity<InputState>,
    confirm: Entity<InputState>,
    error: Option<String>,
    busy: bool,
    comment: String,
}

impl KeygenForm {
    fn new(on_made: OnMade, connection: &str, window: &mut Window, cx: &mut Context<Self>) -> KeygenForm {
        let path = cx.new(|cx| InputState::new(window, cx));
        if let Some(p) = crate::keygen::default_path(connection) {
            path.update(cx, |s, cx| s.set_value(p.display().to_string(), window, cx));
        }
        let passphrase = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(t("Ony.Keygen.Passphrase")));
        let confirm = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(t("Master.Confirm")));
        for i in [&passphrase, &confirm] {
            cx.observe(i, |_, _, cx| cx.notify()).detach();
        }
        let user = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default();
        let comment =
            if connection.is_empty() { format!("{user} (Ony)") } else { format!("{user} (Ony: {connection})") };
        KeygenForm { on_made, path, passphrase, confirm, error: None, busy: false, comment }
    }

    fn generate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = crate::keygen::expand(self.path.read(cx).value().trim());
        let passphrase = self.passphrase.read(cx).value().to_string();
        let comment = self.comment.clone();
        self.busy = true;
        self.error = None;
        cx.notify();
        let task = cx.background_spawn({
            let path = path.clone();
            async move { crate::keygen::generate(&path, &passphrase, &comment) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |form, window, cx| {
                form.busy = false;
                match result {
                    Ok(()) => {
                        window.close_dialog(cx);
                        (form.on_made.clone())(&path, window, cx);
                    }
                    Err(e) => {
                        form.error = Some(e);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

impl Render for KeygenForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let passphrase = self.passphrase.read(cx).value().to_string();
        let confirm = self.confirm.read(cx).value().to_string();
        let mismatch = passphrase != confirm;
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(t("Ony.Keygen.Title")))
            .child(div().text_sm().whitespace_normal().child(t("Ony.Keygen.Body")))
            .child(Input::new(&self.path))
            .child(Input::new(&self.passphrase).mask_toggle().font_family(crate::fonts::MONO))
            .child(Input::new(&self.confirm).mask_toggle().font_family(crate::fonts::MONO))
            .children(mismatch.then(|| div().text_sm().text_color(cx.theme().danger).child(t("Master.Mismatch"))))
            .children(
                self.error.clone().map(|e| div().text_sm().text_color(cx.theme().danger).whitespace_normal().child(e)),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("keygen-cancel")
                            .label(t("Delete.Cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("keygen-go")
                            .primary()
                            .label(t("Ony.Keygen.Action"))
                            .disabled(mismatch || self.busy)
                            .on_click(cx.listener(|f, _, window, cx| f.generate(window, cx))),
                    ),
            )
    }
}
