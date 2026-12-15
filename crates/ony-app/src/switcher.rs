// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The connection switcher, as Windows' Alt-Tab: Tab twice (or three times, as Settings
//! say) in quick succession, anywhere in the window, puts a panel over it with the open tabs, the one used last first, and after
//! them the file's connections that are not open. Typing narrows them by name, host,
//! protocol and folder; Return (or a click) shows the tab, or opens the connection and
//! shows its new tab. Arrows and Tab move between them, Esc puts the panel away.
//!
//! The Tabs before the last go where they always go -- the shell's completion, the next
//! field -- and only the last is taken. A key held down repeats too, so holding Tab opens
//! the panel as well. Settings turn it off.

use std::ops::Range;
use std::time::{Duration, Instant};

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use ony_core::NodeId;

use crate::prefs::Prefs;
use crate::sidebar::{icon_asset, icon_color, picture, protocol_picture, protocol_tint};
use crate::strings::{t, tf};
use crate::workspace::{Body, Kind, Source, Workspace};

actions!(ony_switcher, [SwitcherNext, SwitcherPrevious, SwitcherUp, SwitcherDown, SwitcherChoose, SwitcherClose]);

/// The key context around the panel.
const KEY_CONTEXT: &str = "OnySwitcher";

/// How soon after the one before each Tab of a run must come.
pub const QUICK_TAB: Duration = Duration::from_millis(400);

/// Cards in a row.
const COLUMNS: usize = 3;

/// The panel's keys, bound inside its search field: as deep as the field's own Tab, arrows,
/// Return and Esc, and bound after them, so these win there.
pub fn init(cx: &mut App) {
    let field = format!("{KEY_CONTEXT} > Input");
    let field = Some(field.as_str());
    cx.bind_keys([
        KeyBinding::new("tab", SwitcherNext, field),
        KeyBinding::new("right", SwitcherNext, field),
        KeyBinding::new("shift-tab", SwitcherPrevious, field),
        KeyBinding::new("left", SwitcherPrevious, field),
        KeyBinding::new("down", SwitcherDown, field),
        KeyBinding::new("up", SwitcherUp, field),
        KeyBinding::new("enter", SwitcherChoose, field),
        KeyBinding::new("escape", SwitcherClose, field),
    ]);
}

/// What choosing a card does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pick {
    /// Show this open tab.
    Tab(u64),
    /// Open this connection of the file.
    Connection(NodeId),
}

/// A card.
#[derive(Clone, Debug)]
pub struct Item {
    pub pick: Pick,
    pub name: String,
    /// `user@host:port · protocol · folder`, what of it there is.
    pub detail: String,
    /// What else a search looks at: the protocol and the folders, as words.
    pub keywords: String,
    pub protocol: String,
    pub icon: Option<SharedString>,
    pub color: Option<String>,
}

/// The panel while it is up.
pub(crate) struct Switcher {
    query: Entity<InputState>,
    items: Vec<Item>,
    /// The cards shown for the query: indexes into `items`, and the part of each name that
    /// matched.
    shown: Vec<(usize, Option<Range<usize>>)>,
    selected: usize,
    scroll: ScrollHandle,
    _changed: Subscription,
}

/// The cards that match `query`, best first, each with the part of its name that matched.
/// A name that starts with the text comes first, then one with a word that does, then any
/// name that has it, then the rest (host, protocol, folder); within each, the order they
/// came in. Case is ignored; several words must all match somewhere.
pub fn matching(items: &[Item], query: &str) -> Vec<(usize, Option<Range<usize>>)> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return (0..items.len()).map(|i| (i, None)).collect();
    }
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut ranked: Vec<(u8, usize, Option<Range<usize>>)> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let name = item.name.to_lowercase();
        let everything = format!("{name} {} {}", item.detail.to_lowercase(), item.keywords.to_lowercase());
        if !words.iter().all(|w| everything.contains(w)) {
            continue;
        }
        // The rank and the highlight come from the first word, the one being typed first.
        let first = words[0];
        let found = name.find(first);
        let rank = match found {
            Some(0) => 0,
            Some(at) if !name[..at].ends_with(char::is_alphanumeric) => 1,
            Some(_) => 2,
            None => 3,
        };
        // Lower-casing can change a name's length (rarely); no highlight then.
        let range = found
            .filter(|_| name.len() == item.name.len())
            .map(|at| at..at + first.len())
            .filter(|r| item.name.is_char_boundary(r.start) && item.name.is_char_boundary(r.end));
        ranked.push((rank, i, range));
    }
    ranked.sort_by_key(|(rank, i, _)| (*rank, *i));
    ranked.into_iter().map(|(_, i, r)| (i, r)).collect()
}

/// Where a selection goes with a move of `by` among `count` cards: round the ends.
fn moved(selected: usize, by: isize, count: usize) -> usize {
    if count == 0 {
        return 0;
    }
    (selected as isize + by).rem_euclid(count as isize) as usize
}

impl Workspace {
    /// A plain Tab anywhere in the window: the last of a quick run of two (or three, as
    /// Settings say) opens the panel and is taken (true); any other is left to go where it
    /// goes.
    pub(crate) fn tab_pressed(&mut self, now: Instant, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let needed = Prefs::global(cx).switcher_tabs();
        if self.switcher.is_some() || needed == 0 {
            self.tab_run = None;
            return false;
        }
        // A dialog has the window: its Tab moves between its own buttons.
        if gpui_kit::component::WindowExt::has_active_dialog(window, cx) {
            self.tab_run = None;
            return false;
        }
        let count = match self.tab_run {
            Some((last, n)) if now.duration_since(last) <= QUICK_TAB => n + 1,
            _ => 1,
        };
        if count >= needed {
            self.tab_run = None;
            self.open_switcher(window, cx);
            true
        } else {
            self.tab_run = Some((now, count));
            false
        }
    }

    /// The cards: the open tabs, the one used last first, then the file's connections that
    /// no tab has open, in the file's order.
    pub(crate) fn switcher_items(&self, cx: &App) -> Vec<Item> {
        let mut tabs: Vec<&crate::workspace::OpenTab> = Vec::new();
        for id in &self.recent {
            if let Some(t) = self.tabs.iter().find(|t| t.id == *id) {
                tabs.push(t);
            }
        }
        for t in &self.tabs {
            if !tabs.iter().any(|x| x.id == t.id) {
                tabs.push(t);
            }
        }
        let mut items: Vec<Item> = tabs
            .into_iter()
            .map(|tab| {
                let doc = match tab.source {
                    Source::File(_) => self.doc.as_ref(),
                    Source::Quick(_) => self.quick_doc.as_ref(),
                    Source::Local => None,
                };
                let node = match tab.source {
                    Source::File(n) | Source::Quick(n) => Some(n),
                    Source::Local => None,
                };
                let mut item = match (doc, node) {
                    (Some(d), Some(n)) => describe(d.cons(), n, Pick::Tab(tab.id)),
                    _ => Item {
                        pick: Pick::Tab(tab.id),
                        name: String::new(),
                        detail: match &tab.kind {
                            Kind::Shell => t("Ony.Switcher.LocalShell").to_owned(),
                            Kind::Tool { line, .. } => line.clone(),
                            Kind::Connection { .. } => String::new(),
                        },
                        keywords: String::new(),
                        protocol: String::new(),
                        icon: None,
                        color: None,
                    },
                };
                item.name = self.tab_label(tab, cx).to_string();
                if matches!(tab.body, Body::Message(_)) && item.detail.is_empty() {
                    item.detail = tab.name.to_string();
                }
                item
            })
            .collect();
        if let Some(doc) = &self.doc {
            let c = doc.cons();
            let open: Vec<NodeId> = self
                .tabs
                .iter()
                .filter_map(|t| match (t.source, &t.kind) {
                    (Source::File(n), Kind::Connection { sftp: false }) => Some(n),
                    _ => None,
                })
                .collect();
            for n in c.all_nodes() {
                if c.get(n).is_some_and(|x| !x.is_container()) && !open.contains(&n) {
                    items.push(describe(c, n, Pick::Connection(n)));
                }
            }
        }
        items
    }

    /// Puts the panel up, on the tab used before this one when nothing is typed yet, so two
    /// Tabs and Return go back to it, as Alt-Tab does.
    pub(crate) fn open_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items = self.switcher_items(cx);
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(t("Ony.Switcher.Placeholder")));
        let changed = cx.subscribe_in(&query, window, |w, state, event: &InputEvent, _, cx| {
            if let InputEvent::Change = event {
                let text = state.read(cx).value().to_string();
                if let Some(s) = &mut w.switcher {
                    s.shown = matching(&s.items, &text);
                    s.selected = 0;
                    s.scroll.scroll_to_item(0);
                }
                cx.notify();
            }
        });
        let shown = matching(&items, "");
        let back = matches!(items.first().map(|i| i.pick), Some(Pick::Tab(id)) if Some(id) == self.active);
        let selected = if back && shown.len() > 1 { 1 } else { 0 };
        let focus = query.read(cx).focus_handle(cx);
        self.switcher =
            Some(Switcher { query, items, shown, selected, scroll: ScrollHandle::new(), _changed: changed });
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Puts the panel away, back to the tab that was showing.
    pub(crate) fn close_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.switcher = None;
        if let Some(id) = self.active {
            self.activate(id, window, cx);
        }
        cx.notify();
    }

    fn switcher_move(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(s) = &mut self.switcher else { return };
        s.selected = moved(s.selected, by, s.shown.len());
        s.scroll.scroll_to_item(s.selected);
        cx.notify();
    }

    /// Return: the selected card's tab, or its connection opened in a new one.
    pub(crate) fn switcher_choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pick = self.switcher.as_ref().and_then(|s| s.shown.get(s.selected)).map(|(i, _)| i).and_then(|i| {
            let s = self.switcher.as_ref()?;
            Some(s.items[*i].pick)
        });
        let Some(pick) = pick else { return };
        self.switcher = None;
        match pick {
            Pick::Tab(id) => self.activate(id, window, cx),
            Pick::Connection(node) => {
                self.select(node, cx);
                self.open(node, false, window, cx);
            }
        }
        cx.notify();
    }

    /// For tests: what the panel shows, in order, and the selected card's place.
    #[cfg(test)]
    pub(crate) fn switcher_shown(&self) -> Option<(Vec<(String, Pick)>, usize)> {
        let s = self.switcher.as_ref()?;
        Some((s.shown.iter().map(|(i, _)| (s.items[*i].name.clone(), s.items[*i].pick)).collect(), s.selected))
    }

    /// The panel over the window, when it is up.
    pub(crate) fn render_switcher(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let s = self.switcher.as_ref()?;
        let theme = cx.theme().clone();
        let count = tf("Ony.Switcher.Count", &[&s.shown.len().to_string(), &s.items.len().to_string()]);
        let cards = s.shown.iter().enumerate().map(|(place, (i, hit))| {
            let item = &s.items[*i];
            let selected = place == s.selected;
            let open = matches!(item.pick, Pick::Tab(_));
            let tint =
                icon_color(item.color.as_deref()).unwrap_or_else(|| protocol_tint(&item.protocol, false, &theme));
            let symbol = match (&item.icon, item.protocol.is_empty()) {
                (Some(icon), _) => picture(icon.clone()),
                (None, false) => picture(protocol_picture(&item.protocol)),
                (None, true) => Icon::new(IconName::SquareTerminal),
            };
            let highlight =
                HighlightStyle { background_color: Some(theme.warning.opacity(0.35)), ..Default::default() };
            let name = StyledText::new(item.name.clone()).with_highlights(hit.clone().map(|r| (r, highlight)));
            div()
                .id(("switcher-card", place))
                .flex()
                .flex_col()
                .gap_1()
                .p_3()
                .min_w_0()
                .rounded_lg()
                .border_2()
                .cursor_pointer()
                .border_color(if selected { theme.primary } else { theme.border })
                .bg(if selected { theme.primary.opacity(0.14) } else { theme.background })
                .hover(|d| d.bg(theme.primary.opacity(0.08)))
                .on_click(cx.listener(move |w, _, window, cx| {
                    if let Some(s) = &mut w.switcher {
                        s.selected = place;
                    }
                    w.switcher_choose(window, cx);
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .child(symbol.size(px(22.)).text_color(tint).flex_none())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_base()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(name),
                        ),
                )
                .child(div().text_xs().text_color(theme.muted_foreground).truncate().child(if item.detail.is_empty() {
                    "\u{00a0}".to_owned()
                } else {
                    item.detail.clone()
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .text_color(if open { theme.green } else { theme.muted_foreground })
                        .child(div().size(px(7.)).rounded_full().bg(if open { theme.green } else { theme.border }))
                        .child(if open { t("Ony.Switcher.Open") } else { t("Ony.Switcher.NotOpen") }),
                )
        });
        let empty = s.shown.is_empty();
        let panel = div()
            .id("switcher")
            .key_context(KEY_CONTEXT)
            .on_action(cx.listener(|w, _: &SwitcherNext, _, cx| w.switcher_move(1, cx)))
            .on_action(cx.listener(|w, _: &SwitcherPrevious, _, cx| w.switcher_move(-1, cx)))
            .on_action(cx.listener(|w, _: &SwitcherDown, _, cx| w.switcher_move(COLUMNS as isize, cx)))
            .on_action(cx.listener(|w, _: &SwitcherUp, _, cx| w.switcher_move(-(COLUMNS as isize), cx)))
            .on_action(cx.listener(|w, _: &SwitcherChoose, window, cx| w.switcher_choose(window, cx)))
            .on_action(cx.listener(|w, _: &SwitcherClose, window, cx| w.close_switcher(window, cx)))
            // A click on the panel is not a click on the shade behind it.
            .on_click(|_, _, cx| cx.stop_propagation())
            .w(px(900.))
            .max_w(relative(0.92))
            .max_h(relative(0.8))
            .flex()
            .flex_col()
            .gap_3()
            .p_3()
            .rounded_xl()
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .shadow_2xl()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.background)
                    .child(Icon::new(IconName::Search).size(px(20.)).text_color(theme.muted_foreground))
                    .child(div().flex_1().child(Input::new(&s.query).appearance(false).large()))
                    .child(div().flex_none().text_sm().text_color(theme.muted_foreground).child(count)),
            )
            .child(
                div()
                    .id("switcher-cards")
                    .track_scroll(&s.scroll)
                    .overflow_y_scroll()
                    .min_h_0()
                    .when(empty, |d| {
                        d.p_4().text_sm().text_color(theme.muted_foreground).child(t("Ony.Switcher.Nothing"))
                    })
                    .when(!empty, |d| d.grid().grid_cols(COLUMNS as u16).gap_2().children(cards)),
            );
        Some(
            div()
                .id("switcher-shade")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(72.))
                .bg(gpui_kit::black().opacity(0.35))
                .on_click(cx.listener(|w, _, window, cx| w.close_switcher(window, cx)))
                .child(panel)
                .into_any_element(),
        )
    }
}

/// A connection as a card.
fn describe(c: &ony_core::ConfCons, n: NodeId, pick: Pick) -> Item {
    let name = c.get(n).map(|x| x.name().to_owned()).unwrap_or_default();
    let protocol = c.protocol_type(n).to_owned();
    let host = c.hostname(n);
    let user = c.username(n);
    let port = c.port(n);
    let mut place = String::new();
    if !host.is_empty() {
        if !user.is_empty() {
            place.push_str(user);
            place.push('@');
        }
        place.push_str(host);
        if port > 0 && port != ony_core::model::default_port(&protocol) {
            place.push_str(&format!(":{port}"));
        }
    }
    let mut folders = Vec::new();
    let mut at = c.parent(n);
    while let Some(f) = at {
        if let Some(x) = c.get(f) {
            folders.insert(0, x.name().to_owned());
        }
        at = c.parent(f);
    }
    let folder = folders.join(" / ");
    let detail = [place.as_str(), protocol.as_str(), folder.as_str()]
        .iter()
        .filter(|s| !s.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" · ");
    Item {
        pick,
        name,
        detail,
        keywords: format!("{protocol} {folder} {}", c.descr(n)),
        protocol,
        icon: icon_asset(c.icon(n)),
        color: c.icon_color(n).map(|s| s.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that brings in gpui's `test` attribute in place of the standard one.
    use super::{matching, moved, Item, Pick};

    fn item(name: &str, detail: &str) -> Item {
        Item {
            pick: Pick::Tab(0),
            name: name.into(),
            detail: detail.into(),
            keywords: String::new(),
            protocol: String::new(),
            icon: None,
            color: None,
        }
    }

    #[test]
    fn names_that_start_with_the_text_come_first() {
        let items = [
            item("staging-japan", "10.0.0.1"),
            item("Japan itinerary", ""),
            item("db", "japan.example · SSH2"),
            item("old japan-web", ""),
            item("tokyo", ""),
        ];
        let shown = matching(&items, "JAPAN");
        let order: Vec<&str> = shown.iter().map(|(i, _)| items[*i].name.as_str()).collect();
        assert_eq!(order, ["Japan itinerary", "staging-japan", "old japan-web", "db"]);
        assert_eq!(shown[0].1, Some(0..5));
        assert_eq!(shown[1].1, Some(8..13));
        assert_eq!(shown[3].1, None, "matched by its host: nothing in the name to mark");
    }

    #[test]
    fn every_word_must_match_somewhere() {
        let items = [item("web", "prod · RDP"), item("web", "test · SSH2"), item("db", "prod · SSH2")];
        let shown: Vec<usize> = matching(&items, "web prod").into_iter().map(|(i, _)| i).collect();
        assert_eq!(shown, [0]);
        assert_eq!(matching(&items, "  ").len(), 3, "nothing typed shows everything");
        assert!(matching(&items, "nowhere").is_empty());
    }

    #[test]
    fn moving_goes_round_the_ends() {
        assert_eq!(moved(0, -1, 5), 4);
        assert_eq!(moved(4, 1, 5), 0);
        assert_eq!(moved(1, 3, 5), 4);
        assert_eq!(moved(3, 3, 5), 1);
        assert_eq!(moved(0, 1, 0), 0);
    }
}
