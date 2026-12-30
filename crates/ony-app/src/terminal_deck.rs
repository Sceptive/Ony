// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! A terminal tab's terminals (README.md, "Terminal tabs and splits"): nested tabs, each splitting
//! its space between panes, each pane a session of its own with what belongs to it: its ssh's
//! askpass broker, the host key ssh refused, and its end.
//!
//! The deck is data the workspace keeps in `Body::Terminal`, not a view of its own: the
//! questions from ssh, the host-key notice and the shortcuts are the workspace's, and they
//! work on a pane through it.

use gpui_kit::*;
use ony_term::layout::{Layout, PaneId, Side};

use crate::connect::Started;
use crate::terminal_view::TerminalView;

/// The most panes one tab holds, so that a held-down shortcut cannot start a hundred logins.
pub(crate) const MAX_PANES: usize = 16;

pub(crate) struct Pane {
    pub id: PaneId,
    pub view: Entity<TerminalView>,
    /// The askpass broker of this pane's ssh: kept as long as the pane is.
    pub _started: Option<Started>,
    /// ssh refused the machine because its key is not the one known for it.
    pub host_key_changed: Option<ony_ssh::host_keys::Changed>,
}

/// A nested tab: how its panes share its space, and which has the keyboard.
pub(crate) struct Nested {
    pub layout: Layout,
    pub focused: PaneId,
}

pub(crate) struct Deck {
    pub panes: Vec<Pane>,
    pub nested: Vec<Nested>,
    /// The nested tab shown.
    pub shown: usize,
}

/// What closing a pane closed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Closed {
    Pane,
    /// The last pane of a nested tab, and so the nested tab.
    Nested,
    /// The last pane there was: the window's tab goes too.
    Last,
    NotHere,
}

impl Deck {
    pub fn new(pane: Pane) -> Deck {
        let id = pane.id;
        Deck { panes: vec![pane], nested: vec![Nested { layout: Layout::Pane(id), focused: id }], shown: 0 }
    }

    pub fn shown(&self) -> &Nested {
        &self.nested[self.shown]
    }

    /// The pane with the keyboard, in the nested tab shown.
    pub fn focused(&self) -> &Pane {
        let id = self.shown().focused;
        self.pane(id).unwrap_or(&self.panes[0])
    }

    pub fn pane(&self, id: PaneId) -> Option<&Pane> {
        self.panes.iter().find(|p| p.id == id)
    }

    pub fn pane_mut(&mut self, id: PaneId) -> Option<&mut Pane> {
        self.panes.iter_mut().find(|p| p.id == id)
    }

    /// The nested tab `pane` is in.
    pub fn nested_of(&self, pane: PaneId) -> Option<usize> {
        self.nested.iter().position(|n| n.layout.contains(pane))
    }

    pub fn full(&self) -> bool {
        self.panes.len() >= MAX_PANES
    }

    /// Gives `pane` the keyboard, showing its nested tab. False when it is not here.
    pub fn focus(&mut self, pane: PaneId) -> bool {
        let Some(at) = self.nested_of(pane) else { return false };
        self.shown = at;
        self.nested[at].focused = pane;
        true
    }

    /// Puts `new` on `side` of the focused pane, and gives it the keyboard.
    pub fn split(&mut self, side: Side, new: Pane) {
        let id = new.id;
        let at = self.shown;
        let from = self.nested[at].focused;
        if self.nested[at].layout.split(from, side, id) {
            self.panes.push(new);
            self.nested[at].focused = id;
        }
    }

    /// A new nested tab with `new`, after the one shown, and shown.
    pub fn add_nested(&mut self, new: Pane) {
        let id = new.id;
        self.panes.push(new);
        let at = (self.shown + 1).min(self.nested.len());
        self.nested.insert(at, Nested { layout: Layout::Pane(id), focused: id });
        self.shown = at;
    }

    /// Takes `pane` away. Its nested tab goes with its last pane; with the last pane of all,
    /// nothing changes and [`Closed::Last`] says the window's tab is to go.
    pub fn close(&mut self, pane: PaneId) -> Closed {
        let Some(at) = self.nested_of(pane) else { return Closed::NotHere };
        if self.panes.len() == 1 {
            return Closed::Last;
        }
        self.panes.retain(|p| p.id != pane);
        let nested = &mut self.nested[at];
        if nested.layout.close(pane) {
            if nested.focused == pane {
                nested.focused = nested.layout.panes()[0];
            }
            return Closed::Pane;
        }
        self.nested.remove(at);
        if self.shown >= at && self.shown > 0 {
            self.shown -= 1;
        }
        Closed::Nested
    }

    /// The nested tabs' layouts as text, for the preferences, when there is more than one
    /// pane; with the nested tab shown.
    pub fn saved(&self) -> Option<crate::prefs::SavedLayout> {
        (self.panes.len() > 1).then(|| crate::prefs::SavedLayout {
            tabs: self.nested.iter().map(|n| n.layout.to_text()).collect(),
            shown: self.shown,
        })
    }
}

// MARK: in the workspace

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use ony_term::layout::{Axis, Least, Rect, SplitPath};

use crate::strings::t;
use crate::terminal_view::TerminalEvent;
use crate::workspace::{Body, Kind, Source, Workspace};

/// The smallest a pane is split or dragged to, in pixels: some 20 columns and 5 rows.
const LEAST: Least = Least { w: 160., h: 90. };

/// A divider being dragged: the tab and which of its splits.
#[derive(Clone)]
pub(crate) struct DividerDrag {
    tab: u64,
    path: SplitPath,
    axis: Axis,
}

impl Workspace {
    /// A new pane id.
    pub(crate) fn new_pane_id(&self) -> PaneId {
        let id = self.next_pane.get();
        self.next_pane.set(id + 1);
        id
    }

    /// A terminal running what tab `tab` runs, as pane `id`. For a connection, its ssh asks
    /// through the question bar, naming the pane, and gives up only that pane on Cancel.
    pub(crate) fn start_terminal(
        &self,
        tab: u64,
        source: Source,
        kind: &Kind,
        cx: &mut Context<Self>,
    ) -> Result<Pane, String> {
        let id = self.new_pane_id();
        self.start_terminal_as(id, tab, source, kind, cx)
    }

    fn start_terminal_as(
        &self,
        id: PaneId,
        tab: u64,
        source: Source,
        kind: &Kind,
        cx: &mut Context<Self>,
    ) -> Result<Pane, String> {
        let (command, started) = match kind {
            Kind::Connection { .. } => {
                let (doc, node) = self.document_of(source).ok_or_else(|| t("Ony.Terminal.Gone").to_owned())?;
                let name = doc.cons().get(node).map(|n| n.name().to_owned()).unwrap_or_default();
                let asks = self.asks.clone();
                let mut started = crate::connect::start(doc, node, &self.paths, move |mut ask| {
                    ask.pane = Some((id, name.clone()));
                    let _ = asks.unbounded_send((ask, tab));
                })
                .map_err(|e| e.to_string())?;
                (std::mem::take(&mut started.command), Some(started))
            }
            Kind::Tool { line, values } => (crate::tools::command(line, values, &self.password_of(source)), None),
            Kind::Shell => (crate::workspace::shell_command(), None),
        };
        // A connection or a folder above it may silence its terminals: an external tool run
        // for a connection follows the connection.
        let silent = self.document_of(source).is_some_and(|(doc, node)| doc.cons().term_sound_off(node));
        let view = cx.new(|cx| {
            let mut view = TerminalView::new(command, cx);
            view.set_silent(silent, cx);
            view
        });
        Ok(Pane { id, view, _started: started, host_key_changed: None })
    }

    /// Follows a pane's title and end. A refused host key is said in the tab, which stays to
    /// say it. Otherwise an ended pane closes when Settings says tabs close on disconnect, and
    /// a pane beside others closes when its program ended cleanly (an `exit`), so that only
    /// one that failed stays to offer Reconnect.
    pub(crate) fn watch_pane(
        &mut self,
        tab: u64,
        pane: PaneId,
        view: &Entity<TerminalView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self._subscriptions.push(cx.subscribe_in(view, window, move |w, view, event: &TerminalEvent, window, cx| {
            match event {
                TerminalEvent::Exited => {
                    let changed = view.read(cx).screen().and_then(|s| ony_ssh::host_keys::changed(&s.text()));
                    let Some(Body::Terminal(deck)) = w.tabs.iter_mut().find(|t| t.id == tab).map(|t| &mut t.body)
                    else {
                        return;
                    };
                    let several = deck.panes.len() > 1;
                    // A pane started again has a view of its own: this one is gone.
                    let Some(p) = deck.pane_mut(pane).filter(|p| p.view == *view) else { return };
                    p.host_key_changed = changed.clone();
                    let finished = several && view.read(cx).exited_cleanly();
                    if changed.is_none() && (finished || crate::prefs::Prefs::global(cx).close_tab_on_disconnect()) {
                        w.close_pane(tab, pane, window, cx);
                    }
                    cx.notify();
                }
                TerminalEvent::Title => cx.notify(),
            }
        }));
    }

    fn deck(&self, tab: u64) -> Option<&Deck> {
        match self.tabs.iter().find(|t| t.id == tab).map(|t| &t.body) {
            Some(Body::Terminal(deck)) => Some(deck),
            _ => None,
        }
    }

    fn deck_mut(&mut self, tab: u64) -> Option<&mut Deck> {
        match self.tabs.iter_mut().find(|t| t.id == tab).map(|t| &mut t.body) {
            Some(Body::Terminal(deck)) => Some(deck),
            _ => None,
        }
    }

    /// The active tab, when it is terminals.
    pub(crate) fn active_deck(&self) -> Option<(u64, &Deck)> {
        let id = self.active?;
        Some((id, self.deck(id)?))
    }

    /// Closes pane `pane` of tab `tab`; the tab goes with its last pane. Its questions go
    /// with it, refused.
    pub(crate) fn close_pane(&mut self, tab: u64, pane: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(deck) = self.deck_mut(tab) else { return };
        match deck.close(pane) {
            Closed::NotHere => return,
            Closed::Last => {
                self.close_id(tab, cx);
                if let Some(next) = self.active {
                    self.activate(next, window, cx);
                }
            }
            Closed::Pane | Closed::Nested => {
                self.pending.retain(|p| p.tab != tab || p.ask.pane.as_ref().map(|(id, _)| *id) != Some(pane));
                if self.active == Some(tab) {
                    self.activate(tab, window, cx);
                }
                self.persist_sessions(cx);
            }
        }
        cx.notify();
    }

    /// The Close Tab shortcut: the pane with the keyboard when the tab has several.
    pub(crate) fn close_focused(&mut self, tab: u64, window: &mut Window, cx: &mut Context<Self>) {
        match self.deck(tab) {
            Some(deck) if deck.panes.len() > 1 => {
                let pane = deck.focused().id;
                self.close_pane(tab, pane, window, cx);
            }
            _ => self.close_asking(tab, window, cx),
        }
    }

    /// Starts `panes` of tab `tab` again, in their places, once the passwords from managers
    /// are read.
    pub(crate) fn restart_panes_gated(
        &mut self,
        tab: u64,
        panes: Vec<PaneId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = self.tabs.iter().find(|t| t.id == tab).map(|t| t.source) else { return };
        let then: crate::vault::Then = std::rc::Rc::new(move |w, window, cx| w.restart_panes(tab, &panes, window, cx));
        self.with_vault(source, then, window, cx);
    }

    pub(crate) fn restart_panes(&mut self, tab: u64, panes: &[PaneId], window: &mut Window, cx: &mut Context<Self>) {
        let Some((source, kind)) = self.tabs.iter().find(|t| t.id == tab).map(|t| (t.source, t.kind.clone())) else {
            return;
        };
        let mut fresh = Vec::new();
        for &pane in panes {
            match self.start_terminal_as(pane, tab, source, &kind, cx) {
                Ok(p) => fresh.push(p),
                Err(e) => self.save_error = Some(e),
            }
        }
        let mut watch = Vec::new();
        if let Some(deck) = self.deck_mut(tab) {
            for p in fresh {
                if let Some(old) = deck.pane_mut(p.id) {
                    watch.push((p.id, p.view.clone()));
                    *old = p;
                }
            }
        }
        self.pending.retain(|p| p.tab != tab || !p.ask.pane.as_ref().is_some_and(|(id, _)| panes.contains(id)));
        for (pane, view) in watch {
            self.watch_pane(tab, pane, &view, window, cx);
        }
        self.activate(tab, window, cx);
        cx.notify();
    }

    /// Split Left, Right, Up or Down: a new terminal beside the one with the keyboard, running
    /// what the tab runs.
    pub(crate) fn split_active(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        let Some((tab, deck)) = self.active_deck() else { return };
        if deck.full() {
            return;
        }
        let area = self.deck_area(cx);
        let shown = deck.shown();
        if !shown.layout.can_split(shown.focused, side, area, LEAST) {
            return;
        }
        self.add_pane_gated(tab, Some(side), window, cx);
    }

    /// New Tab: a nested tab with a new terminal, running what the tab runs.
    pub(crate) fn new_nested_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((tab, deck)) = self.active_deck() else { return };
        if deck.full() {
            return;
        }
        self.add_pane_gated(tab, None, window, cx);
    }

    fn add_pane_gated(&mut self, tab: u64, side: Option<Side>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.tabs.iter().find(|t| t.id == tab).map(|t| t.source) else { return };
        let then: crate::vault::Then = std::rc::Rc::new(move |w, window, cx| w.add_pane(tab, side, window, cx));
        if source == Source::Local {
            return then(self, window, cx);
        }
        self.with_vault(source, then, window, cx);
    }

    fn add_pane(&mut self, tab: u64, side: Option<Side>, window: &mut Window, cx: &mut Context<Self>) {
        let Some((source, kind)) = self.tabs.iter().find(|t| t.id == tab).map(|t| (t.source, t.kind.clone())) else {
            return;
        };
        if self.deck(tab).is_none_or(|d| d.full()) {
            return;
        }
        let pane = match self.start_terminal(tab, source, &kind, cx) {
            Ok(p) => p,
            Err(e) => {
                self.save_error = Some(e);
                cx.notify();
                return;
            }
        };
        let (id, view) = (pane.id, pane.view.clone());
        let Some(deck) = self.deck_mut(tab) else { return };
        match side {
            Some(side) => deck.split(side, pane),
            None => deck.add_nested(pane),
        }
        self.watch_pane(tab, id, &view, window, cx);
        self.activate(tab, window, cx);
        self.persist_sessions(cx);
        cx.notify();
    }

    /// A tab reopened with the splits it had: the other panes are started into them. When
    /// the layout cannot be read, or would be too many, the tab stays one terminal.
    pub(crate) fn apply_layout(
        &mut self,
        tab: u64,
        saved: &crate::prefs::SavedLayout,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(first) = self.deck(tab).filter(|d| d.panes.len() == 1).map(|d| d.panes[0].id) else { return };
        let mut layouts = Vec::new();
        for text in &saved.tabs {
            // Numbered 1, 2, ... in each; real panes take those places below.
            let mut n = 0;
            let Some(l) = Layout::from_text(text, &mut || {
                n += 1;
                n
            }) else {
                return;
            };
            layouts.push(l);
        }
        let count: usize = layouts.iter().map(|l| l.panes().len()).sum();
        if layouts.is_empty() || !(2..=MAX_PANES).contains(&count) {
            return;
        }
        let Some((source, kind)) = self.tabs.iter().find(|t| t.id == tab).map(|t| (t.source, t.kind.clone())) else {
            return;
        };
        // Each layout numbered its panes 1, 2, ...: those become real panes, the first of the
        // first layout the one already running.
        let mut panes = Vec::new();
        let mut nested = Vec::new();
        for (i, l) in layouts.into_iter().enumerate() {
            let mut map = std::collections::HashMap::new();
            for (j, slot) in l.panes().into_iter().enumerate() {
                let id = if i == 0 && j == 0 {
                    first
                } else {
                    match self.start_terminal(tab, source, &kind, cx) {
                        Ok(p) => {
                            let id = p.id;
                            panes.push(p);
                            id
                        }
                        Err(e) => {
                            self.save_error = Some(e);
                            return;
                        }
                    }
                };
                map.insert(slot, id);
            }
            let layout = renumber(&l, &map);
            let focused = layout.panes()[0];
            nested.push(Nested { layout, focused });
        }
        let Some(deck) = self.deck_mut(tab) else { return };
        deck.panes.extend(panes);
        deck.shown = saved.shown.min(nested.len() - 1);
        deck.nested = nested;
    }

    /// Moves the keyboard to the pane next to the focused one, toward `side`.
    pub(crate) fn focus_toward(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let area = self.deck_area(cx);
        let Some((tab, deck)) = self.active_deck() else { return false };
        let shown = deck.shown();
        let Some(next) = shown.layout.neighbour(shown.focused, side, area) else { return false };
        self.focus_pane(tab, next, window, cx);
        true
    }

    /// The next or the previous nested tab.
    pub(crate) fn cycle_nested(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((tab, deck)) = self.active_deck() else { return false };
        let n = deck.nested.len();
        if n < 2 {
            return false;
        }
        let at = if back { (deck.shown + n - 1) % n } else { (deck.shown + 1) % n };
        self.select_nested(tab, at, window, cx);
        true
    }

    pub(crate) fn select_nested(&mut self, tab: u64, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(deck) = self.deck_mut(tab) else { return };
        if at >= deck.nested.len() {
            return;
        }
        deck.shown = at;
        self.activate(tab, window, cx);
        self.persist_sessions(cx);
        cx.notify();
    }

    pub(crate) fn focus_pane(&mut self, tab: u64, pane: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(deck) = self.deck_mut(tab) else { return };
        if deck.focus(pane) {
            self.activate(tab, window, cx);
            cx.notify();
        }
    }

    /// Closes nested tab `at`, and its terminals.
    pub(crate) fn close_nested(&mut self, tab: u64, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(deck) = self.deck(tab) else { return };
        let Some(nested) = deck.nested.get(at) else { return };
        for pane in nested.layout.panes() {
            self.close_pane(tab, pane, window, cx);
        }
    }

    /// The space the active tab's terminals had when last drawn.
    fn deck_area(&self, _cx: &App) -> Rect {
        let b = self.deck_bounds.get();
        if b.size.width <= px(0.) {
            return Rect::new(0., 0., 1000., 700.);
        }
        Rect::new(f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height))
    }

    // MARK: drawing

    pub(crate) fn render_deck(&self, tab: u64, deck: &Deck, cx: &mut Context<Self>) -> AnyElement {
        let bounds = self.deck_bounds.clone();
        let shown = deck.shown();
        let several = deck.panes.len() > 1;
        let layout = self.render_layout(tab, deck, &shown.layout, shown.focused, several, &mut Vec::new(), cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .when(deck.nested.len() > 1, |d| d.child(self.render_nested_bar(tab, deck, cx)))
            .child(
                div()
                    .id(("deck", tab as usize))
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().size_full())
                    .child(layout),
            )
            .into_any_element()
    }

    fn render_nested_bar(&self, tab: u64, deck: &Deck, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self.tabs.iter().find(|t| t.id == tab).map(|t| t.name.to_string()).unwrap_or_default();
        TabBar::new(("nested-tabs", tab as usize))
            .xsmall()
            .selected_index(deck.shown)
            .on_click(cx.listener(move |w, ix: &usize, window, cx| w.select_nested(tab, *ix, window, cx)))
            .children(deck.nested.iter().enumerate().map(|(i, n)| {
                let title = deck
                    .pane(n.focused)
                    .and_then(|p| p.view.read(cx).title().filter(|t| !t.trim().is_empty()).map(str::to_owned))
                    .unwrap_or_else(|| format!("{name} {}", i + 1));
                Tab::new().aria_label(title.clone()).child(div().max_w(px(180.)).truncate().child(title)).suffix(
                    Button::new(("nested-close", i)).ghost().xsmall().icon(IconName::Close).on_click(cx.listener(
                        move |w, _, window, cx| {
                            cx.stop_propagation();
                            w.close_nested(tab, i, window, cx);
                        },
                    )),
                )
            }))
            .suffix(
                Button::new(("nested-add", tab as usize))
                    .ghost()
                    .xsmall()
                    .icon(IconName::Plus)
                    .on_click(cx.listener(|w, _, window, cx| w.new_nested_tab(window, cx))),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_layout(
        &self,
        tab: u64,
        deck: &Deck,
        layout: &Layout,
        focused: PaneId,
        several: bool,
        path: &mut SplitPath,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match layout {
            Layout::Pane(id) => self.render_pane(tab, deck, *id, several && *id == focused, cx),
            Layout::Split { axis, ratio, first, second } => {
                let (axis, ratio) = (*axis, *ratio);
                path.push(false);
                let a = self.render_layout(tab, deck, first, focused, several, path, cx);
                path.pop();
                path.push(true);
                let b = self.render_layout(tab, deck, second, focused, several, path, cx);
                path.pop();
                let drag = DividerDrag { tab, path: path.clone(), axis };
                let here = path.clone();
                let even = path.clone();
                let key = path.iter().fold(1usize, |k, b| k * 2 + usize::from(*b));
                let row = axis == Axis::Row;
                let divider = div()
                    .id(("divider", tab as usize * 4096 + key))
                    .flex_none()
                    .bg(cx.theme().border)
                    .hover(|d| d.bg(cx.theme().drag_border))
                    .when(row, |d| d.w(px(4.)).h_full().cursor(CursorStyle::ResizeLeftRight))
                    .when(!row, |d| d.h(px(4.)).w_full().cursor(CursorStyle::ResizeUpDown))
                    .on_drag(drag, |_, _, _, cx| cx.new(|_| EmptyView))
                    .on_click(cx.listener(move |w, e: &ClickEvent, _, cx| {
                        if e.click_count() == 2 {
                            if let Some(d) = w.deck_mut(tab) {
                                let shown = d.shown;
                                d.nested[shown].layout.even(&even);
                                w.persist_sessions(cx);
                                cx.notify();
                            }
                        }
                    }));
                let part = |d: Div| d.min_w_0().min_h_0().overflow_hidden();
                div()
                    .size_full()
                    .flex()
                    .when(row, |d| d.flex_row())
                    .when(!row, |d| d.flex_col())
                    .on_drag_move(cx.listener(move |w, e: &DragMoveEvent<DividerDrag>, _, cx| {
                        let drag = e.drag(cx);
                        if drag.tab != tab || drag.path != here {
                            return;
                        }
                        let b = e.bounds;
                        let area = Rect::new(
                            f32::from(b.origin.x),
                            f32::from(b.origin.y),
                            f32::from(b.size.width),
                            f32::from(b.size.height),
                        );
                        let ratio = match drag.axis {
                            Axis::Row => (f32::from(e.event.position.x) - area.x) / area.w,
                            Axis::Column => (f32::from(e.event.position.y) - area.y) / area.h,
                        };
                        let path = drag.path.clone();
                        if let Some(d) = w.deck_mut(tab) {
                            let shown = d.shown;
                            d.nested[shown].layout.resize(&path, ratio, area, LEAST);
                            cx.notify();
                        }
                    }))
                    .child(
                        part(div())
                            .when(row, |d| d.h_full().w(relative(ratio)))
                            .when(!row, |d| d.w_full().h(relative(ratio)))
                            .child(a),
                    )
                    .child(divider)
                    .child(part(div()).flex_1().when(row, |d| d.h_full()).when(!row, |d| d.w_full()).child(b))
                    .into_any_element()
            }
        }
    }

    fn render_pane(&self, tab: u64, deck: &Deck, id: PaneId, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let Some(pane) = deck.pane(id) else { return div().into_any_element() };
        let ended = pane.view.read(cx).exited();
        let several = deck.panes.len() > 1;
        div()
            .id(("pane", id as usize))
            .size_full()
            .flex()
            .flex_col()
            .when(several, |d| d.border_1().border_color(if focused { cx.theme().ring } else { cx.theme().background }))
            // A click anywhere in a pane gives it the keyboard; the terminal gets the click too.
            .on_any_mouse_down(cx.listener(move |w, _, window, cx| w.focus_pane(tab, id, window, cx)))
            .child(div().flex_1().min_h_0().overflow_hidden().child(pane.view.clone()))
            .when(ended, |d| {
                d.child(div().flex().justify_end().px_2().py_1().child(
                    Button::new(("reconnect", id as usize)).small().label(t("Ony.Tab.Reconnect")).on_click(
                        cx.listener(move |w, _, window, cx| {
                            if w.deck(tab).is_some_and(|d| d.panes.len() > 1) {
                                w.restart_panes_gated(tab, vec![id], window, cx);
                            } else {
                                w.reconnect(tab, window, cx);
                            }
                        }),
                    ),
                ))
            })
            .into_any_element()
    }
}

/// `layout` with each pane `slot` given the id `map` has for it.
fn renumber(layout: &Layout, map: &std::collections::HashMap<PaneId, PaneId>) -> Layout {
    match layout {
        Layout::Pane(slot) => Layout::Pane(map.get(slot).copied().unwrap_or(*slot)),
        Layout::Split { axis, ratio, first, second } => Layout::Split {
            axis: *axis,
            ratio: *ratio,
            first: Box::new(renumber(first, map)),
            second: Box::new(renumber(second, map)),
        },
    }
}
