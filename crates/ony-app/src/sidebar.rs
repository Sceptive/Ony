// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The connection tree, as mRemoteNXT's sidebar: a search field that filters by name, host,
//! protocol or description; Cmd- (Ctrl-) and Shift-clicks to select several rows; dragging
//! rows onto a folder to move them in, or onto a connection to move them before it; Move to
//! and Copy to; Return to edit and Delete to delete.

use std::collections::{HashMap, HashSet};

use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::Input;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::tree::{tree, TreeItem};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use ony_core::{ConfCons, NodeId, SortBy};

use crate::app::{DeleteSelected, EditSelected};
use crate::prefs::Prefs;
use crate::strings::{t, tf};
use crate::workspace::{Workspace, NEW_CONNECTION_TYPES};

/// What a row's menu item does to the workspace.
type MenuAction = Box<dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

/// Rows being dragged.
#[derive(Clone)]
pub struct DraggedNodes {
    nodes: Vec<NodeId>,
    label: SharedString,
}

/// What follows the pointer while rows are dragged.
struct DragPreview(SharedString);

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(cx.theme().secondary)
            .border_1()
            .border_color(cx.theme().border)
            .text_sm()
            .child(self.0.clone())
    }
}

/// How a row looks: its folder state, picture and protocol.
#[derive(Clone)]
struct RowInfo {
    folder: bool,
    ssh: bool,
    icon: Option<SharedString>,
    /// `OnyIconColor`; None paints the icon in the row's text colour.
    color: Option<Hsla>,
    protocol: SharedString,
}

/// A stored `#RRGGBB` as a colour to paint with.
pub fn icon_color(hex: Option<&str>) -> Option<Hsla> {
    let hex = ony_core::model::normalize_color(hex?)?;
    u32::from_str_radix(&hex[1..], 16).ok().map(|v| gpui_kit::rgb(v).into())
}

/// The picture of an `Icon` value, when Ony has one: mRemoteNG's names, and Ony's own
/// device types (resources/icons).
pub fn icon_asset(value: &str) -> Option<SharedString> {
    let v = value.trim();
    if v.is_empty() || !crate::assets::connection_icon_exists(v) {
        return None;
    }
    Some(format!("connection-icons/{v}.svg").into())
}

/// The colour a row's icon takes when the connection has none of its own, as OpenMango
/// tints its icons by kind: the protocol's colour, folders in the accent.
pub fn protocol_tint(protocol: &str, folder: bool, theme: &ThemeColor) -> Hsla {
    if folder {
        return theme.primary;
    }
    match protocol {
        "SSH1" | "SSH2" => theme.green,
        "RDP" => theme.blue,
        "VNC" => theme.cyan,
        "HTTP" | "HTTPS" => theme.magenta,
        "Telnet" | "Rlogin" | "RAW" => theme.yellow,
        "SQLServer" | "PostgreSQL" | "Oracle" | "SQLite" => theme.red,
        _ => theme.muted_foreground,
    }
}

/// The protocol's own symbol, for a connection without a picture.
pub fn protocol_picture(protocol: &str) -> SharedString {
    let name = match protocol {
        "SSH1" | "SSH2" => "protocol-ssh",
        "Telnet" => "protocol-telnet",
        "RDP" => "protocol-rdp",
        "VNC" => "protocol-vnc",
        "HTTP" => "protocol-http",
        "HTTPS" => "protocol-https",
        "IntApp" => "protocol-app",
        "SQLServer" | "PostgreSQL" | "Oracle" | "SQLite" => "protocol-db",
        _ => "protocol-other",
    };
    format!("ui-icons/{name}.svg").into()
}

/// A folder, open or closed.
pub fn folder_picture(open: bool) -> SharedString {
    if open { "ui-icons/folder-open.svg" } else { "ui-icons/folder.svg" }.into()
}

/// A built-in picture, in the text colour around it.
pub fn picture(path: impl Into<SharedString>) -> Icon {
    Icon::empty().path(path)
}

impl Workspace {
    /// Rebuilds the tree from the file, keeping the folders open and the selection. While
    /// searching, the rows that match show with the folders above them, open.
    pub(crate) fn refresh_tree(&mut self, cx: &mut Context<Self>) {
        let selected = self.tree.read(cx).selected_item().map(|i| i.id.clone());
        self.nodes.clear();
        self.order.clear();
        let items = match &self.doc {
            Some(d) => {
                let c = d.cons();
                let shown = (!self.query.is_empty()).then(|| matching(c, &self.query));
                tree_items(c, &self.expanded, shown.as_ref(), &mut self.nodes, &mut self.order)
            }
            None => Vec::new(),
        };
        if let Some(d) = &self.doc {
            self.marked.retain(|n| d.cons().get(*n).is_some());
        }
        self.tree.update(cx, |s, cx| {
            s.set_items(items, cx);
            let ix = selected.and_then(|id| s.index_of(&id));
            s.set_selected_index(ix, cx);
        });
    }

    pub(crate) fn select(&mut self, node: NodeId, cx: &mut Context<Self>) {
        let Some(id) =
            self.doc.as_ref().and_then(|d| d.cons().get(node)).map(|n| SharedString::from(n.id().to_owned()))
        else {
            return;
        };
        self.marked = vec![node];
        self.anchor = Some(node);
        self.tree.update(cx, |s, cx| {
            let ix = s.index_of(&id);
            s.set_selected_index(ix, cx);
        });
    }

    pub(crate) fn selected(&self, cx: &App) -> Option<NodeId> {
        let id = self.tree.read(cx).selected_item()?.id.clone();
        self.nodes.get(&id).copied()
    }

    /// The rows the commands act on: those selected together, or the one clicked.
    pub(crate) fn acting_on(&self, node: NodeId) -> Vec<NodeId> {
        if self.marked.contains(&node) && self.marked.len() > 1 {
            // A row inside another selected folder goes with that folder.
            let Some(d) = &self.doc else { return vec![node] };
            let c = d.cons();
            self.marked
                .iter()
                .copied()
                .filter(|n| !self.marked.iter().any(|o| o != n && c.is_descendant(*n, *o)))
                .collect()
        } else {
            vec![node]
        }
    }

    /// A click: alone, with Cmd (Ctrl) to add or take away a row, with Shift to take the
    /// rows from the last one clicked.
    fn click_row(&mut self, node: NodeId, modifiers: Modifiers, cx: &mut Context<Self>) {
        let toggle = if cfg!(target_os = "macos") { modifiers.platform } else { modifiers.control };
        if modifiers.shift {
            if let Some(anchor) = self.anchor {
                let (a, b) = (self.order.iter().position(|n| *n == anchor), self.order.iter().position(|n| *n == node));
                if let (Some(a), Some(b)) = (a, b) {
                    let (lo, hi) = (a.min(b), a.max(b));
                    self.marked = self.order[lo..=hi].to_vec();
                    cx.notify();
                    return;
                }
            }
        }
        if toggle {
            if let Some(i) = self.marked.iter().position(|n| *n == node) {
                self.marked.remove(i);
            } else {
                self.marked.push(node);
            }
        } else {
            self.marked = vec![node];
        }
        self.anchor = Some(node);
        cx.notify();
    }

    /// The folder new items go into: the selected folder, or the selected connection's.
    pub(crate) fn target_container(&self, cx: &App) -> Option<NodeId> {
        let doc = self.doc.as_ref()?;
        let sel = self.selected(cx)?;
        if doc.cons().get(sel)?.is_container() {
            Some(sel)
        } else {
            doc.cons().parent(sel)
        }
    }

    pub(crate) fn insert_new(&mut self, node: ony_core::Node, cx: &mut Context<Self>) -> Option<NodeId> {
        let parent = self.target_container(cx);
        let mut added = None;
        if let Some(p) = parent.and_then(|p| self.doc.as_ref()?.cons().get(p)) {
            self.expanded.insert(p.id().to_owned());
        }
        self.change(
            |cons| {
                let n = cons.insert(node);
                cons.place(n, parent, None);
                added = Some(n);
            },
            cx,
        );
        if let Some(n) = added {
            self.select(n, cx);
        }
        added
    }

    /// A copy next to the original, named "<name> copy", or "<name> copy 2" and on when
    /// that is taken among its siblings.
    pub(crate) fn duplicate(&mut self, node: NodeId, cx: &mut Context<Self>) {
        let Some(doc) = &self.doc else { return };
        let cons = doc.cons();
        let Some(name) = cons.get(node).map(|n| n.name().to_owned()) else { return };
        let parent = cons.parent(node);
        let siblings = parent.map(|p| cons.children(p)).unwrap_or(cons.roots());
        let names: HashSet<&str> = siblings.iter().filter_map(|s| cons.get(*s)).map(|s| s.name()).collect();
        let base = tf("Connection.CopyNameFormat", &[&name]);
        let copy_name = if !names.contains(base.as_str()) {
            base
        } else {
            (2..)
                .map(|i| tf("Connection.CopyNameNumberedFormat", &[&name, &i.to_string()]))
                .find(|c| !names.contains(c.as_str()))
                .unwrap_or_default()
        };
        let at = siblings.iter().position(|s| *s == node).map(|i| i + 1);
        self.change(
            |cons| {
                if let Some(c) = cons.deep_copy(node, Some(&copy_name)) {
                    cons.place(c, parent, at);
                }
            },
            cx,
        );
        self.select(node, cx);
    }

    /// Asks first, with mRemoteNXT's question, then deletes.
    pub(crate) fn confirm_delete(&mut self, node: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let targets = self.acting_on(node);
        let Some(c) = self.doc.as_ref().map(|d| d.cons()) else { return };
        let Some(first) = c.get(targets[0]) else { return };
        let title = if targets.len() > 1 {
            tf("Ony.Delete.TitleMany", &[&targets.len().to_string()])
        } else {
            tf("Delete.Title", &[first.name()])
        };
        let folder = targets.iter().any(|n| c.get(*n).is_some_and(|x| x.is_container()));
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            let targets = targets.clone();
            alert
                .title(title.clone())
                .description(t(if folder { "Delete.Folder" } else { "Delete.Connection" }))
                .ok_text(t("Delete.Confirm"))
                .ok_variant(gpui_kit::component::button::ButtonVariant::Danger)
                .cancel_text(t("Delete.Cancel"))
                .show_cancel(true)
                .on_ok(move |_, _, cx| {
                    let _ = this.update(cx, |w, cx| {
                        for n in &targets {
                            w.remove_node(*n, cx);
                        }
                    });
                    true
                })
        });
    }

    /// Takes a node and everything under it out, closing their tabs.
    pub(crate) fn remove_node(&mut self, node: NodeId, cx: &mut Context<Self>) {
        let Some(doc) = &self.doc else { return };
        let cons = doc.cons();
        if cons.get(node).is_none() {
            return;
        }
        let mut gone = vec![node];
        let mut i = 0;
        while i < gone.len() {
            gone.extend(cons.children(gone[i]).iter().copied());
            i += 1;
        }
        let ids: Vec<u64> = self
            .tabs
            .iter()
            .filter(|t| matches!(t.source, crate::workspace::Source::File(n) if gone.contains(&n)))
            .map(|t| t.id)
            .collect();
        for id in ids {
            self.close_id(id, cx);
        }
        self.marked.retain(|n| !gone.contains(n));
        self.change(|cons| cons.remove(node), cx);
    }

    pub(crate) fn sort(&mut self, cx: &mut Context<Self>) {
        self.change(ConfCons::sort_alphabetical, cx);
    }

    /// Sorts one folder, and the folders inside it, from its menu: Sort › By name or By IP.
    /// Ascending, or descending when it is in ascending order already, so choosing it again
    /// turns the order round.
    pub(crate) fn sort_folder(&mut self, folder: NodeId, by: SortBy, cx: &mut Context<Self>) {
        if !self.editable() {
            return;
        }
        self.change(
            |cons| {
                cons.sort_folder(folder, by);
            },
            cx,
        );
    }

    pub(crate) fn set_all_expanded(&mut self, open: bool, cx: &mut Context<Self>) {
        self.expanded = match (&self.doc, open) {
            (Some(d), true) => {
                let c = d.cons();
                c.all_nodes()
                    .into_iter()
                    .filter_map(|n| c.get(n))
                    .filter(|n| n.is_container())
                    .map(|n| n.id().to_owned())
                    .collect()
            }
            _ => HashSet::new(),
        };
        self.refresh_tree(cx);
        cx.notify();
    }

    /// Moves rows into a folder (at its end), or to the top level for `None`. A folder is
    /// never moved into itself or below itself.
    pub(crate) fn move_into(&mut self, nodes: &[NodeId], folder: Option<NodeId>, cx: &mut Context<Self>) {
        let Some(d) = &self.doc else { return };
        let c = d.cons();
        let movable: Vec<NodeId> =
            nodes.iter().copied().filter(|n| folder.is_none_or(|f| *n != f && !c.is_descendant(f, *n))).collect();
        if movable.is_empty() {
            return;
        }
        if let Some(f) = folder.and_then(|f| c.get(f)) {
            self.expanded.insert(f.id().to_owned());
        }
        self.change(
            |cons| {
                for n in movable {
                    cons.place(n, folder, None);
                }
            },
            cx,
        );
    }

    /// Moves rows to just before `target`, in its folder.
    pub(crate) fn move_before(&mut self, nodes: &[NodeId], target: NodeId, cx: &mut Context<Self>) {
        let Some(d) = &self.doc else { return };
        let c = d.cons();
        let parent = c.parent(target);
        let movable: Vec<NodeId> = nodes
            .iter()
            .copied()
            .filter(|n| *n != target && parent.is_none_or(|p| *n != p && !c.is_descendant(p, *n)))
            .collect();
        if movable.is_empty() {
            return;
        }
        self.change(
            |cons| {
                for n in movable {
                    let siblings = parent.map(|p| cons.children(p)).unwrap_or(cons.roots());
                    let at = siblings.iter().position(|s| *s == target);
                    cons.place(n, parent, at);
                }
            },
            cx,
        );
    }

    /// Copies rows into a folder, or to the top level.
    pub(crate) fn copy_into(&mut self, nodes: &[NodeId], folder: Option<NodeId>, cx: &mut Context<Self>) {
        let nodes = nodes.to_vec();
        self.change(
            |cons| {
                for n in nodes {
                    if let Some(copy) = cons.deep_copy(n, None) {
                        cons.place(copy, folder, None);
                    }
                }
            },
            cx,
        );
    }

    /// A drop on a row: into a folder, before a connection.
    fn drop_on(&mut self, dragged: &DraggedNodes, target: NodeId, cx: &mut Context<Self>) {
        if !self.editable() || dragged.nodes.contains(&target) {
            return;
        }
        let folder = self.doc.as_ref().and_then(|d| d.cons().get(target)).is_some_and(|n| n.is_container());
        if folder {
            self.move_into(&dragged.nodes, Some(target), cx);
        } else {
            self.move_before(&dragged.nodes, target, cx);
        }
    }

    /// The folders, by path, for Move to and Copy to.
    fn folder_choices(&self) -> Vec<(NodeId, String)> {
        let Some(d) = &self.doc else { return Vec::new() };
        let c = d.cons();
        let mut out = Vec::new();
        fn walk(c: &ConfCons, n: NodeId, prefix: &str, out: &mut Vec<(NodeId, String)>) {
            let Some(node) = c.get(n) else { return };
            if !node.is_container() {
                return;
            }
            let path = if prefix.is_empty() { node.name().to_owned() } else { format!("{prefix} › {}", node.name()) };
            out.push((n, path.clone()));
            for &ch in c.children(n) {
                walk(c, ch, &path, out);
            }
        }
        for &r in c.roots() {
            walk(c, r, "", &mut out);
        }
        out
    }

    pub(crate) fn render_sidebar(&self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let nodes = self.nodes.clone();
        let menu_nodes = self.nodes.clone();
        let this = cx.entity().downgrade();
        let menu_this = this.clone();
        let editable = self.editable();
        let show_protocol = Prefs::global(cx).show_protocol();
        let marked: HashSet<NodeId> = self.marked.iter().copied().collect();
        let marked_list = self.marked.clone();
        let menu_marked = self.marked.clone();
        let info: HashMap<NodeId, RowInfo> = self
            .doc
            .as_ref()
            .map(|d| {
                let c = d.cons();
                c.all_nodes()
                    .into_iter()
                    .map(|n| {
                        let protocol = c.protocol_type(n).to_owned();
                        (
                            n,
                            RowInfo {
                                folder: c.get(n).is_some_and(|x| x.is_container()),
                                ssh: protocol.starts_with("SSH"),
                                icon: icon_asset(c.icon(n)),
                                color: icon_color(c.icon_color(n).as_deref()),
                                protocol: protocol.into(),
                            },
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let menu_info = info.clone();
        let folders = self.folder_choices();
        let tools = Prefs::global(cx).external_tools();
        let names: HashMap<NodeId, SharedString> = self
            .doc
            .as_ref()
            .map(|d| {
                d.cons()
                    .all_nodes()
                    .into_iter()
                    .filter_map(|n| Some((n, d.cons().get(n)?.name().to_owned().into())))
                    .collect()
            })
            .unwrap_or_default();

        div()
            .key_context("Sidebar")
            .track_focus(&self.sidebar_focus)
            .on_action(cx.listener(|w, _: &EditSelected, window, cx| {
                if let Some(n) = w.selected(cx) {
                    w.open_editor(n, false, window, cx);
                }
            }))
            .on_action(cx.listener(|w, _: &DeleteSelected, window, cx| {
                if w.editable() {
                    if let Some(n) = w.selected(cx) {
                        w.confirm_delete(n, window, cx);
                    }
                }
            }))
            .w(self.sidebar_width)
            .h_full()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().sidebar)
            .when(self.doc.as_ref().and_then(|d| d.read_only()).is_some(), |d| {
                d.child(
                    // A muted strip, as OpenMango's notices: the warning colour faint behind
                    // the text, with its icon and a line under it.
                    div()
                        .flex()
                        .flex_col()
                        .gap(crate::theme::ui::XS)
                        .px(crate::theme::ui::SM)
                        .py(crate::theme::ui::SM)
                        .text_xs()
                        .bg(cx.theme().warning.opacity(0.10))
                        .border_b_1()
                        .border_color(cx.theme().warning.opacity(0.4))
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap(crate::theme::ui::XS)
                                .child(
                                    Icon::new(IconName::TriangleAlert)
                                        .size(crate::theme::ui::ICON)
                                        .flex_none()
                                        .text_color(cx.theme().warning),
                                )
                                .child(div().flex_1().min_w_0().child(t("Ony.ReadOnly"))),
                        )
                        .child(
                            gpui_kit::component::button::Button::new("protect-later")
                                .xsmall()
                                .outline()
                                .label(t("Ony.Protect.Action"))
                                .on_click(cx.listener(|w, _, window, cx| w.ask_protect(window, cx))),
                        ),
                )
            })
            .when(self.locked.is_some(), |d| {
                d.child(
                    div().p_2().flex().flex_col().gap_2().text_sm().child(t("Error.FileLocked")).child(
                        gpui_kit::component::button::Button::new("unlock-again")
                            .small()
                            .primary()
                            .label(t("Unlock.Action"))
                            .on_click(cx.listener(|w, _, window, cx| w.ask_unlock(window, cx))),
                    ),
                )
            })
            .when_some(self.problem.clone(), |d, p| {
                d.child(div().p_2().text_sm().text_color(cx.theme().danger).child(p))
            })
            .when(self.doc.is_some(), |d| {
                d.child(
                    div()
                        .px(crate::theme::ui::SM)
                        .py(crate::theme::ui::SM)
                        .child(Input::new(&self.search).small().cleanable(true)),
                )
            })
            .child(
                div().flex_1().child(
                    tree(&self.tree, move |ix, entry, selected, _, cx| {
                        let item = entry.item();
                        let id = item.id.clone();
                        let node = nodes.get(&id).copied();
                        let row = node.and_then(|n| info.get(&n)).cloned();
                        let this = this.clone();
                        let is_marked = node.is_some_and(|n| marked.contains(&n));
                        // A folder's own picture, the connection's, or its protocol's.
                        let path = match row.as_ref().and_then(|r| r.icon.clone()) {
                            Some(path) => path,
                            // An empty folder is a leaf to the tree, but still a folder.
                            None if entry.is_folder() || row.as_ref().is_some_and(|r| r.folder) => {
                                folder_picture(entry.is_expanded())
                            }
                            None => protocol_picture(row.as_ref().map(|r| r.protocol.as_ref()).unwrap_or("")),
                        };
                        let folder = entry.is_folder() || row.as_ref().is_some_and(|r| r.folder);
                        let color = row.as_ref().and_then(|r| r.color).unwrap_or_else(|| {
                            protocol_tint(row.as_ref().map(|r| r.protocol.as_ref()).unwrap_or(""), folder, cx.theme())
                        });
                        let picture: AnyElement =
                            picture(path).size(crate::theme::ui::ICON).text_color(color).into_any_element();
                        let dragging = node.map(|n| {
                            let group = if marked_list.contains(&n) && marked_list.len() > 1 {
                                marked_list.clone()
                            } else {
                                vec![n]
                            };
                            let label: SharedString = if group.len() > 1 {
                                format!("{} {}", item.label, tf("Drag.MoreItems", &[&(group.len() - 1).to_string()]))
                                    .into()
                            } else {
                                item.label.clone()
                            };
                            DraggedNodes { nodes: group, label }
                        });
                        let drop_this = this.clone();
                        let content = div()
                            .id(("row", ix))
                            .flex()
                            .flex_1()
                            .min_w(px(0.))
                            .items_center()
                            .gap(crate::theme::ui::SM)
                            .child(div().flex_none().flex().items_center().child(picture))
                            // A name too long for the list ends in "…", so the protocol
                            // beside it stays whole.
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(item.label.clone()),
                            )
                            .when(show_protocol && row.as_ref().is_some_and(|r| !r.folder), |d| {
                                d.child(
                                    div()
                                        .flex_none()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(row.as_ref().map(|r| r.protocol.clone()).unwrap_or_default()),
                                )
                            })
                            .when_some(dragging.filter(|_| editable), |d, dragged| {
                                d.on_drag(dragged, |d: &DraggedNodes, _, _, cx| {
                                    cx.new(|_| DragPreview(d.label.clone()))
                                })
                                .drag_over::<DraggedNodes>(|s, _, _, cx| s.bg(cx.theme().drop_target))
                                .on_drop(move |d: &DraggedNodes, _, cx| {
                                    if let Some(target) = node {
                                        let _ = drop_this.update(cx, |w, cx| w.drop_on(d, target, cx));
                                    }
                                })
                            });
                        // Compact rows, as OpenMango's: 24 pixels, 13-pixel text.
                        ListItem::new(ix)
                            .h(crate::theme::ui::ROW)
                            .py_0()
                            .text_size(px(13.))
                            .selected(selected)
                            // The tree sets `selected` itself after this, from its one
                            // selected row, so the other rows picked with Cmd or Shift get the
                            // look of a selected row here, as their own style.
                            .when(is_marked && !selected, |item| {
                                if cx.theme().list.active_highlight {
                                    item.bg(cx.theme().list_active)
                                } else {
                                    item.bg(cx.theme().accent).text_color(cx.theme().accent_foreground)
                                }
                            })
                            .pl(px(8.) + px(14.) * entry.depth() as f32)
                            .child(content)
                            .on_click(move |event: &ClickEvent, window, cx| {
                                let Some(node) = node else { return };
                                let modifiers = event.modifiers();
                                let _ = this.update(cx, |w, cx| {
                                    w.click_row(node, modifiers, cx);
                                    window.focus(&w.sidebar_focus.clone(), cx);
                                });
                                if event.click_count() == 2 && !modifiers.shift {
                                    let _ = this.update(cx, |w, cx| w.open(node, false, window, cx));
                                }
                            })
                    })
                    // The menu of a row, as mRemoteNXT's: Edit, Connect (and SFTP), External
                    // tools, New connection here, New folder here, Duplicate, Move to, Copy
                    // to, Delete.
                    .context_menu(move |_, entry, mut menu, window, cx| {
                        let Some(&node) = menu_nodes.get(&entry.item().id) else { return menu };
                        let row = menu_info.get(&node).cloned();
                        let (folder, ssh) = row.map(|r| (r.folder, r.ssh)).unwrap_or_default();
                        let w = menu_this.clone();
                        // Several rows selected, and this one among them: the menu is what
                        // can be done to all of them at once -- Move to, Copy to, Delete.
                        let many = menu_marked.contains(&node) && menu_marked.len() > 1;
                        let moving: Vec<NodeId> = if many { menu_marked.clone() } else { vec![node] };
                        let item = |label: &str, f: MenuAction| {
                            let w = w.clone();
                            PopupMenuItem::new(label.to_owned()).on_click(move |_, window, cx| {
                                let _ = w.update(cx, |ws, cx| {
                                    if !ws.marked.contains(&node) {
                                        ws.select(node, cx);
                                    }
                                    f(ws, window, cx)
                                });
                            })
                        };
                        if !many {
                            menu = menu.item(
                                item(
                                    t("Context.Edit"),
                                    Box::new(move |ws, window, cx| ws.open_editor(node, false, window, cx)),
                                )
                                .disabled(!editable),
                            );
                            if !folder {
                                menu = menu.separator().item(item(
                                    t("Context.Connect"),
                                    Box::new(move |ws, window, cx| ws.open(node, false, window, cx)),
                                ));
                                if ssh {
                                    menu = menu.item(item(
                                        t("Context.SFTP"),
                                        Box::new(move |ws, window, cx| ws.open(node, true, window, cx)),
                                    ));
                                }
                                if !tools.is_empty() {
                                    let tools = tools.clone();
                                    let w = w.clone();
                                    menu = menu.submenu(t("Menu.ExternalTools"), window, cx, move |mut m, _, _| {
                                        for tool in &tools {
                                            let (w, tool) = (w.clone(), tool.clone());
                                            m = m.item(PopupMenuItem::new(tool.name.clone()).on_click(
                                                move |_, window, cx| {
                                                    let _ = w.update(cx, |ws, cx| {
                                                        ws.run_tool(&tool, node, None, window, cx)
                                                    });
                                                },
                                            ));
                                        }
                                        m
                                    });
                                }
                            }
                            menu = menu.separator();
                            {
                                let w = w.clone();
                                menu = menu.submenu(t("Context.NewConnectionHere"), window, cx, move |mut m, _, _| {
                                    for ty in NEW_CONNECTION_TYPES {
                                        let w = w.clone();
                                        m = m.item(
                                            PopupMenuItem::new(crate::workspace::protocol_label(ty))
                                                .disabled(!editable)
                                                .on_click(move |_, window, cx| {
                                                    let _ = w.update(cx, |ws, cx| {
                                                        ws.select(node, cx);
                                                        ws.add_connection(ty, window, cx)
                                                    });
                                                }),
                                        );
                                    }
                                    m
                                });
                            }
                            menu = menu
                                .item(
                                    item(t("Context.NewFolderHere"), Box::new(|ws, _, cx| ws.add_folder(cx)))
                                        .disabled(!editable),
                                )
                                .item(
                                    item(t("Context.Duplicate"), Box::new(move |ws, _, cx| ws.duplicate(node, cx)))
                                        .disabled(!editable),
                                );
                            if folder {
                                let w = w.clone();
                                menu = menu.submenu(t("Ony.Context.Sort"), window, cx, move |mut m, _, _| {
                                    for (by, label) in [
                                        (SortBy::Name, t("Ony.Context.SortByName")),
                                        (SortBy::Address, t("Ony.Context.SortByAddress")),
                                    ] {
                                        let w = w.clone();
                                        m = m.item(PopupMenuItem::new(label).disabled(!editable).on_click(
                                            move |_, _, cx| {
                                                let _ = w.update(cx, |ws, cx| ws.sort_folder(node, by, cx));
                                            },
                                        ));
                                    }
                                    m
                                });
                            }
                        }
                        if many {
                            menu = menu.label(tf("Ony.Sidebar.Selected", &[&moving.len().to_string()]));
                            // Every row picked, folders and what is in them alike: an icon is
                            // each row's own, unlike a move, where a row goes with its folder.
                            let picked = moving.clone();
                            let w = w.clone();
                            menu = menu
                                .item(PopupMenuItem::new(t("Ony.Context.SetLook")).disabled(!editable).on_click(
                                    move |_, window, cx| {
                                        crate::look::open(w.clone(), picked.clone(), window, cx);
                                    },
                                ))
                                .separator();
                        }
                        for (copy, label) in [(false, t("Ony.Context.MoveTo")), (true, t("Ony.Context.CopyTo"))] {
                            let folders = folders.clone();
                            let moving = moving.clone();
                            let w = w.clone();
                            menu = menu.submenu(label, window, cx, move |m, _, _| {
                                let act = |target: Option<NodeId>| {
                                    let w = w.clone();
                                    move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                                        let _ = w.update(cx, |ws, cx| {
                                            let nodes = ws.acting_on(node);
                                            if copy {
                                                ws.copy_into(&nodes, target, cx)
                                            } else {
                                                ws.move_into(&nodes, target, cx)
                                            }
                                        });
                                    }
                                };
                                let mut m = m.item(
                                    PopupMenuItem::new(t("Ony.Context.TopLevel"))
                                        .disabled(!editable)
                                        .on_click(act(None)),
                                );
                                for (f, path) in &folders {
                                    m = m.item(
                                        PopupMenuItem::new(path.clone())
                                            .disabled(!editable || (!copy && moving.contains(f)))
                                            .on_click(act(Some(*f))),
                                    );
                                }
                                m
                            });
                        }
                        menu.separator().item(
                            item(
                                &if many {
                                    tf("Ony.Context.DeleteMany", &[&moving.len().to_string()])
                                } else {
                                    t("Context.Delete").to_owned()
                                },
                                Box::new(move |ws, window, cx| ws.confirm_delete(node, window, cx)),
                            )
                            .danger()
                            .disabled(!editable),
                        )
                    }),
                ),
            )
            .when(self.marked.len() > 1, |d| {
                d.child(
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(tf("Ony.Sidebar.Selected", &[&self.marked.len().to_string()])),
                )
            })
            .when(names.is_empty() && self.doc.is_some() && self.query.is_empty(), |d| {
                d.child(div().p_2().text_xs().text_color(cx.theme().muted_foreground).child(t("Ony.Sidebar.Empty")))
            })
    }
}

/// The rows a search shows: those whose name, host, protocol or description contains the
/// text (ignoring case), and the folders above them.
pub(crate) fn matching(c: &ConfCons, query: &str) -> HashSet<NodeId> {
    let q = query.to_lowercase();
    let mut shown = HashSet::new();
    for n in c.all_nodes() {
        let Some(node) = c.get(n) else { continue };
        let hit =
            [node.name(), c.hostname(n), c.protocol_type(n), c.descr(n)].iter().any(|v| v.to_lowercase().contains(&q));
        if hit {
            let mut cur = Some(n);
            while let Some(x) = cur {
                if !shown.insert(x) {
                    break;
                }
                cur = c.parent(x);
            }
        }
    }
    shown
}

/// The file's tree as tree items, keyed by node Id, and the order the rows show in.
fn tree_items(
    cons: &ConfCons,
    expanded: &HashSet<String>,
    shown: Option<&HashSet<NodeId>>,
    nodes: &mut HashMap<SharedString, NodeId>,
    order: &mut Vec<NodeId>,
) -> Vec<TreeItem> {
    fn item(
        cons: &ConfCons,
        n: NodeId,
        expanded: &HashSet<String>,
        shown: Option<&HashSet<NodeId>>,
        nodes: &mut HashMap<SharedString, NodeId>,
        order: &mut Vec<NodeId>,
    ) -> TreeItem {
        let node = cons.get(n).expect("live node");
        let id: SharedString = node.id().to_owned().into();
        nodes.insert(id.clone(), n);
        order.push(n);
        let mut t = TreeItem::new(id, node.name().to_owned());
        if node.is_container() {
            let open = shown.is_some() || expanded.contains(node.id());
            let children: Vec<NodeId> =
                cons.children(n).iter().copied().filter(|c| shown.is_none_or(|s| s.contains(c))).collect();
            let kids: Vec<TreeItem> = if open {
                children.iter().map(|&c| item(cons, c, expanded, shown, nodes, order)).collect()
            } else {
                // Closed folders still know their rows, for Shift-click ranges they do not
                // show; those are not in `order`.
                let mut hidden = Vec::new();
                children.iter().map(|&c| item(cons, c, expanded, shown, nodes, &mut hidden)).collect()
            };
            t = t.children(kids).expanded(open);
        }
        t
    }
    cons.roots()
        .iter()
        .filter(|r| shown.is_none_or(|s| s.contains(r)))
        .map(|&r| item(cons, r, expanded, shown, nodes, order))
        .collect()
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that brings GPUI's `test` attribute in over the standard one.
    use super::matching;
    use ony_core::model::{make_connection, make_container};
    use std::collections::HashSet;

    #[test]
    fn search_shows_matches_with_their_folders() {
        let (mut doc, _) = ony_core::Document::new_empty().unwrap();
        let c = doc.cons_mut().unwrap();
        let lab = c.insert(make_container("Lab"));
        c.place(lab, None, None);
        let db = c.insert(make_connection("db", "SSH2", "db.internal"));
        c.place(db, Some(lab), None);
        let web = c.insert(make_connection("web", "HTTPS", "www.example"));
        c.place(web, None, None);
        let s = matching(doc.cons(), "INTERNAL");
        assert!(s.contains(&db) && s.contains(&lab) && !s.contains(&web));
        assert_eq!(matching(doc.cons(), "https"), HashSet::from([web]));
    }
}
