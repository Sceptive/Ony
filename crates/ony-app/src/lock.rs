// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Locking an open file (README, Security): after a while without input, when the
//! screen locks or the Mac sleeps, or from File › Lock. A locked window keeps only the file's
//! bytes; the document, its master password and its keys are dropped (and zeroed). Its open
//! sessions keep running behind a lock pane, and unlocking shows them again without reopening
//! last session's tabs a second time.

use std::time::{Duration, Instant, SystemTime};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::*;
use gpui_kit::*;
use ony_core::ReadOnlyReason;

use crate::prefs::Prefs;
use crate::security;
use crate::strings::t;
use crate::workspace::Workspace;

/// How often the watch looks.
const EVERY: Duration = Duration::from_secs(5);

impl Workspace {
    /// Starts watching for idle time, a locked screen and a sleep. Not in tests, whose clock is
    /// not the session's.
    pub(crate) fn start_lock_watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cfg!(test) {
            return;
        }
        self.lock_watch = Some(cx.spawn_in(window, async move |this, cx| {
            let mut mark = (Instant::now(), SystemTime::now());
            loop {
                cx.background_executor().timer(EVERY).await;
                let now = (Instant::now(), SystemTime::now());
                let wall = now.1.duration_since(mark.1).unwrap_or_default();
                let slept = security::slept(wall, now.0 - mark.0);
                mark = now;
                let alive = this.update_in(cx, |w, window, cx| {
                    let idle = ony_platform::session::idle_seconds()
                        .map(Duration::from_secs_f64)
                        .unwrap_or_else(|| w.last_input.elapsed());
                    let seen = security::Watch { idle, screen_locked: ony_platform::session::screen_locked(), slept };
                    w.check_lock(&seen, window, cx);
                });
                if alive.is_err() {
                    break;
                }
            }
        }));
    }

    /// Locks the file if what the watch saw calls for it.
    pub(crate) fn check_lock(&mut self, seen: &security::Watch, window: &mut Window, cx: &mut Context<Self>) {
        let prefs = Prefs::global(cx);
        if self.doc.is_some() && security::lock_due(seen, prefs.lock_after_minutes(), prefs.lock_on_screen_lock()) {
            self.lock_now(window, cx);
        }
    }

    /// Locks the file now. Unsaved changes are saved first; when that fails nothing is locked,
    /// and the save's error says why. Returns whether the window is locked.
    pub(crate) fn lock_now(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.locked.is_some() {
            return true;
        }
        let Some(doc) = &self.doc else { return false };
        // The built-in password opens it for anyone: there is nothing to lock.
        if doc.read_only() == Some(ReadOnlyReason::BuiltInPassword) {
            return false;
        }
        let Some(path) = self.path.clone() else { return false };
        // The editor and the password dialogs hold what the lock is about. (Bounded: a dialog
        // that will not close does not hang the window.)
        for _ in 0..8 {
            if !window.has_active_dialog(cx) {
                break;
            }
            window.close_dialog(cx);
        }
        self.editor_open = false;
        self.editor = None;
        self.switcher = None;
        if self.dirty && !self.save_now(cx) {
            return false;
        }
        let data = match std::fs::read(&path) {
            Ok(d) => d,
            Err(e) => {
                self.save_error = Some(e.to_string());
                return false;
            }
        };
        if let Some(c) = self.doc.take().as_ref().map(|d| d.cons()) {
            self.before_lock = c.all_nodes().into_iter().filter_map(|n| Some((n, c.get(n)?.id().to_owned()))).collect();
        }
        self.locked = Some(data);
        self.relocked = true;
        self.pause_remote_clipboards(true, cx);
        self.shown_password = None;
        // The keyboard leaves the sessions, which the lock pane covers.
        window.focus(&self.sidebar_focus, cx);
        self.refresh_tree(cx);
        cx.notify();
        true
    }

    /// Stops offering this computer's clipboard to the window's RDP sessions while it is locked
    /// (VNC sends only to the tab with the keyboard, which the lock takes), or starts again.
    pub(crate) fn pause_remote_clipboards(&mut self, paused: bool, cx: &mut Context<Self>) {
        for tab in &self.tabs {
            if let crate::workspace::Body::Rdp(view) = &tab.body {
                view.update(cx, |v, _| v.pause_clipboard(paused));
            }
        }
    }

    /// Whether the window is locked over sessions that are still open.
    pub(crate) fn locked_over_sessions(&self) -> bool {
        self.relocked && self.locked.is_some()
    }

    /// What covers the sessions while the window is locked.
    pub(crate) fn render_lock_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .bg(cx.theme().background)
            .child(Icon::new(IconName::Eye).size_8().text_color(cx.theme().muted_foreground))
            .child(div().text_lg().child(t("Ony.Lock.Title")))
            .child(div().text_sm().text_color(cx.theme().muted_foreground).child(t("Ony.Lock.Body")))
            .child(
                Button::new("unlock-pane")
                    .primary()
                    .label(t("Unlock.Action"))
                    .on_click(cx.listener(|w, _, window, cx| w.ask_unlock(window, cx))),
            )
            .into_any_element()
    }
}
