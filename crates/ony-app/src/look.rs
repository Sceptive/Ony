// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Icon and colour for several rows at once: the dialog the row menu opens when more than
//! one row is selected. A colour, typed or picked, and an icon from the grid go to every
//! row as they are chosen, the way the editor writes one connection's: each row gets its
//! own value and stops inheriting that one from its folder. Done closes the dialog; the
//! file is changed, to save or discard like any edit.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState, ColorSelect};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ony_core::model::{ICON_COLOR_ATTRIBUTE, INHERIT_ICON_COLOR_ATTRIBUTE};
use ony_core::{ConfCons, NodeId};

use crate::strings::{t, tf};
use crate::workspace::Workspace;

/// mRemoteNG's default `Icon` value, which Ony shows as the protocol's own picture.
pub(crate) const PROTOCOL_ICON: &str = "mRemoteNG";

/// Gives every node in `nodes` the icon `icon` ([`PROTOCOL_ICON`] for the protocol's own).
pub(crate) fn set_icon(cons: &mut ConfCons, nodes: &[NodeId], icon: &str) {
    for n in nodes {
        if let Some(node) = cons.get_mut(*n) {
            node.set_attr("Icon", icon);
            node.set_attr("InheritIcon", "false");
        }
    }
}

/// Gives every node in `nodes` the icon colour `color` (`#RRGGBB`), or with None takes
/// their own colour away so the icons follow the theme -- the editor's "Use theme colour".
pub(crate) fn set_icon_color(cons: &mut ConfCons, nodes: &[NodeId], color: Option<&str>) {
    for n in nodes {
        if let Some(node) = cons.get_mut(*n) {
            match color {
                Some(c) => {
                    node.set_attr(ICON_COLOR_ATTRIBUTE, c);
                    node.set_attr(INHERIT_ICON_COLOR_ATTRIBUTE, "false");
                }
                None => {
                    node.attributes.remove(ICON_COLOR_ATTRIBUTE);
                    node.set_attr(INHERIT_ICON_COLOR_ATTRIBUTE, "false");
                }
            }
        }
    }
}

/// Opens the dialog for `nodes`, in the window of `ws`.
pub(crate) fn open(
    ws: WeakEntity<Workspace>,
    nodes: Vec<NodeId>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<LookForm> {
    let form = cx.new(|cx| LookForm::new(ws, nodes, window, cx));
    let shown = form.clone();
    window.open_dialog(cx, move |dialog, _, _| dialog.w(px(560.)).child(shown.clone()));
    form
}

pub struct LookForm {
    ws: WeakEntity<Workspace>,
    nodes: Vec<NodeId>,
    color: Entity<ColorPickerState>,
    /// The colour the rows have now, if they share one, to tint the grid with.
    shown: Option<Hsla>,
}

impl LookForm {
    fn new(ws: WeakEntity<Workspace>, nodes: Vec<NodeId>, window: &mut Window, cx: &mut Context<Self>) -> LookForm {
        // The colour the rows share, if they do; otherwise the field starts empty.
        let shared = ws
            .upgrade()
            .and_then(|w| {
                let w = w.read(cx);
                let c = w.doc.as_ref()?.cons();
                let colors: Vec<Option<String>> = nodes.iter().map(|n| c.icon_color(*n)).collect();
                colors.windows(2).all(|p| p[0] == p[1]).then(|| colors.first().cloned().flatten()).flatten()
            })
            .and_then(|c| crate::sidebar::icon_color(Some(&c)));
        let color = cx.new(|cx| {
            let state = ColorPickerState::new(window, cx);
            match shared {
                Some(c) => state.default_value(c),
                None => state,
            }
        });
        cx.subscribe(&color, |this, _, event: &ColorPickerEvent, cx| {
            let ColorPickerEvent::Change(picked) = event;
            this.pick_color(*picked, cx);
        })
        .detach();
        LookForm { ws, nodes, color, shown: shared }
    }

    pub(crate) fn pick_color(&mut self, picked: Option<Hsla>, cx: &mut Context<Self>) {
        self.shown = picked;
        let hex = picked.map(crate::editor::hex);
        let nodes = self.nodes.clone();
        let _ = self.ws.update(cx, |w, cx| w.change(|cons| set_icon_color(cons, &nodes, hex.as_deref()), cx));
        cx.notify();
    }

    pub(crate) fn pick_icon(&mut self, icon: &str, cx: &mut Context<Self>) {
        let nodes = self.nodes.clone();
        let icon = icon.to_owned();
        let _ = self.ws.update(cx, |w, cx| w.change(|cons| set_icon(cons, &nodes, &icon), cx));
        cx.notify();
    }

    /// The icon the rows share, if they do.
    fn shared_icon(&self, cx: &App) -> Option<String> {
        let w = self.ws.upgrade()?;
        let w = w.read(cx);
        let c = w.doc.as_ref()?.cons();
        let icons: Vec<String> = self
            .nodes
            .iter()
            .map(|n| {
                let i = c.icon(*n);
                if matches!(i.trim(), "" | "mRemote" | "mRemoteNG") {
                    PROTOCOL_ICON.to_owned()
                } else {
                    i.to_owned()
                }
            })
            .collect();
        icons.windows(2).all(|p| p[0] == p[1]).then(|| icons.first().cloned()).flatten()
    }

    #[cfg(test)]
    pub(crate) fn color_picker(&self) -> Entity<ColorPickerState> {
        self.color.clone()
    }
}

impl Render for LookForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.shared_icon(cx);
        let tint = self.shown;
        let mut names = vec![PROTOCOL_ICON.to_owned()];
        names.extend(crate::assets::connection_icons().into_iter().map(str::to_owned));
        let tiles = names.into_iter().enumerate().map(|(i, name)| {
            let (path, label) = if name == PROTOCOL_ICON {
                (crate::sidebar::protocol_picture("RDP"), t("Ony.Editor.IconDefault").to_owned())
            } else {
                (
                    crate::sidebar::icon_asset(&name).unwrap_or_else(|| crate::sidebar::protocol_picture("")),
                    name.clone(),
                )
            };
            let chosen = current.as_deref() == Some(name.as_str());
            div()
                .id(("look-icon", i))
                .w(px(96.))
                .h(px(64.))
                .p_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_1()
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(if chosen { cx.theme().ring } else { cx.theme().transparent })
                .when(chosen, |d| d.bg(cx.theme().list_active))
                .hover(|d| d.bg(cx.theme().list_hover))
                .child(crate::sidebar::picture(path).size_6().when_some(tint, |p, c| p.text_color(c)))
                .child(
                    div()
                        .w_full()
                        .text_xs()
                        .text_center()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(label),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.pick_icon(&name, cx)))
                // Found by the UI tests; nothing outside them.
                .test_support()
        });
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_lg().child(tf("Ony.Look.Title", &[&self.nodes.len().to_string()])))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(110.)).text_sm().child(t("Ony.Editor.IconColor")))
                    .child(
                        div()
                            .w(px(200.))
                            .child(ColorSelect::new(&self.color).small().placeholder(t("Ony.Editor.IconColorTheme"))),
                    )
                    .child(Button::new("look-theme").small().ghost().label(t("Ony.Editor.IconColorReset")).on_click(
                        cx.listener(|this, _, window, cx| {
                            this.color.update(cx, |s, cx| s.clear_value(window, cx));
                            this.pick_color(None, cx);
                        }),
                    )),
            )
            .child(div().text_sm().child(t("Editor.Field.Icon")))
            .child(
                div().id("look-icons").max_h(px(340.)).overflow_y_scroll().flex().flex_wrap().gap_1().children(tiles),
            )
            .child(
                div().flex().justify_end().child(
                    Button::new("look-done")
                        .primary()
                        .label(t("Ony.Look.Done"))
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            )
    }
}
