// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The window's shortcuts a person can set in Settings: close the tab (Ctrl-W unless
//! changed) and reconnect a tab whose session has ended (Ctrl-R unless changed).
//!
//! They are seen before anything in the window sees the key, as the switcher's Tab is, so
//! they work with a terminal or a remote desktop in front: Ctrl-W then closes the tab rather
//! than deleting a word in the shell. Reconnect is taken only when the tab's session has
//! ended; while it runs, Ctrl-R is the shell's history search as ever.
//!
//! A shortcut is kept as text, `ctrl-alt-shift-cmd-fn-<key>` with the modifiers it has in
//! that order (`ctrl-w`, `ctrl-shift-f5`); "" is none.

use std::time::{Duration, Instant};

use gpui_kit::component::WindowExt as _;
use gpui_kit::*;

use crate::dialogs::{self, Choice, Style};
use crate::prefs::Prefs;
use crate::strings::{t, tf};
use crate::workspace::{Body, Workspace};

/// A shortcut Settings can change.
pub struct Shortcut {
    /// Its preference.
    pub pref: &'static str,
    pub default: &'static str,
}

pub const CLOSE_TAB: Shortcut = Shortcut { pref: "closeTabShortcut", default: "ctrl-w" };
/// How long typed input has to go unanswered before Ctrl-R offers to reconnect a running
/// terminal: longer than a slow link takes to echo a key.
pub const UNANSWERED: Duration = Duration::from_secs(3);

pub const RECONNECT: Shortcut = Shortcut { pref: "reconnectShortcut", default: "ctrl-r" };

/// A keystroke as a shortcut is kept.
pub fn text(k: &Keystroke) -> String {
    let m = &k.modifiers;
    let mut s = String::new();
    for (on, name) in
        [(m.control, "ctrl-"), (m.alt, "alt-"), (m.shift, "shift-"), (m.platform, "cmd-"), (m.function, "fn-")]
    {
        if on {
            s.push_str(name);
        }
    }
    s.push_str(&k.key.to_lowercase());
    s
}

/// What `shortcut` is set to now; "" for none.
pub fn current(shortcut: &Shortcut, cx: &App) -> String {
    Prefs::global(cx).string(shortcut.pref, shortcut.default)
}

pub fn matches(shortcut: &Shortcut, k: &Keystroke, cx: &App) -> bool {
    let now = current(shortcut, cx);
    !now.is_empty() && now == text(k)
}

/// Whether a keystroke can be a shortcut: with Control, Option, Command or Fn, or a
/// function key. A letter alone would take that letter from every terminal.
pub fn usable(k: &Keystroke) -> bool {
    let m = &k.modifiers;
    let function_key = k.key.len() > 1 && k.key.starts_with('f') && k.key[1..].chars().all(|c| c.is_ascii_digit());
    !k.is_modifier_key() && (m.control || m.alt || m.platform || m.function || function_key)
}

/// A kept shortcut as people read it: `⌃W`, `⌃⇧F5` on a Mac, `Ctrl+W` elsewhere.
pub fn display(text: &str) -> String {
    if text.is_empty() {
        return t("Ony.Shortcut.None").to_owned();
    }
    let mac = cfg!(target_os = "macos");
    let mut parts: Vec<String> = Vec::new();
    let mut rest = text;
    loop {
        let found = [
            ("ctrl-", "⌃", "Ctrl"),
            ("alt-", "⌥", "Alt"),
            ("shift-", "⇧", "Shift"),
            ("cmd-", "⌘", "Super"),
            ("fn-", "fn", "Fn"),
        ]
        .into_iter()
        .find(|(p, _, _)| rest.starts_with(p) && rest.len() > p.len());
        let Some((prefix, on_mac, elsewhere)) = found else { break };
        parts.push(if mac { on_mac } else { elsewhere }.to_owned());
        rest = &rest[prefix.len()..];
    }
    let key = match rest {
        "enter" => "↩".to_owned(),
        "escape" => "Esc".to_owned(),
        "space" => "Space".to_owned(),
        "backspace" => "⌫".to_owned(),
        "tab" => "⇥".to_owned(),
        "left" => "←".to_owned(),
        "right" => "→".to_owned(),
        "up" => "↑".to_owned(),
        "down" => "↓".to_owned(),
        k => k.to_uppercase(),
    };
    parts.push(key);
    if mac {
        parts.concat()
    } else {
        parts.join("+")
    }
}

impl Workspace {
    /// Every keystroke in the window, before anything else sees it: the switcher's Tabs and
    /// the shortcuts. True when it was Ony's and goes no further.
    pub(crate) fn key_intercepted(&mut self, k: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if k.is_modifier_key() {
            return false;
        }
        self.last_input = Instant::now();
        // Locked: the tabs and the connections are not this keyboard's until it unlocks.
        if self.locked.is_some() {
            self.tab_run = None;
            return false;
        }
        if k.key == "tab" && !k.modifiers.modified() {
            return self.tab_pressed(Instant::now(), window, cx);
        }
        // Anything else between Tabs makes them not a run.
        self.tab_run = None;
        if self.switcher.is_some() || window.has_active_dialog(cx) {
            return false;
        }
        if matches(&CLOSE_TAB, k, cx) {
            let Some(id) = self.active else { return false };
            self.close_id(id, cx);
            if let Some(next) = self.active {
                self.activate(next, window, cx);
            }
            cx.notify();
            return true;
        }
        if matches(&RECONNECT, k, cx) {
            let Some(id) = self.active else { return false };
            if self.tab_ended(id, cx) {
                self.reconnect(id, window, cx);
                cx.notify();
                return true;
            }
            // Still running but not answering (a dropped network, a hung server): asked
            // first, as reconnecting ends the session. Otherwise the key is the session's.
            if let Some(silent) = self.tab_unanswered(id, cx) {
                self.ask_reconnect_unanswered(id, silent, window, cx);
                return true;
            }
            return false;
        }
        false
    }

    /// How long a terminal tab's session has not answered what was typed into it, when that
    /// is at least [`UNANSWERED`].
    pub(crate) fn tab_unanswered(&self, id: u64, cx: &App) -> Option<Duration> {
        match self.tabs.iter().find(|t| t.id == id).map(|t| &t.body) {
            Some(Body::Terminal(v)) => v.read(cx).unanswered_for().filter(|d| *d >= UNANSWERED),
            _ => None,
        }
    }

    /// Asks whether to end a session that does not answer and connect again.
    fn ask_reconnect_unanswered(&mut self, id: u64, silent: Duration, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.tabs.iter().find(|t| t.id == id).map(|t| self.tab_label(t, cx)).unwrap_or_default();
        let ws = cx.entity().downgrade();
        dialogs::ask(
            window,
            cx,
            t("Ony.Tab.Unanswered.Title"),
            tf("Ony.Tab.Unanswered.Body", &[&name, &silent.as_secs().to_string()]),
            vec![
                Choice::cancel(t("Ony.Tab.Unanswered.Wait")),
                Choice::new(t("Ony.Tab.Reconnect"), Style::Primary, move |window, cx| {
                    let _ = ws.update(cx, |w, cx| w.reconnect(id, window, cx));
                }),
            ],
        );
    }

    /// Whether a tab's session has ended: its program exited, the remote desktop
    /// disconnected, the database could not connect, or it never started.
    pub(crate) fn tab_ended(&self, id: u64, cx: &App) -> bool {
        match self.tabs.iter().find(|t| t.id == id).map(|t| &t.body) {
            Some(Body::Terminal(v)) => v.read(cx).exited(),
            Some(Body::Rdp(v)) => v.read(cx).ended(),
            Some(Body::Vnc(v)) => v.read(cx).ended(),
            Some(Body::Database(v)) => v.read(cx).failed(),
            Some(Body::Message(_)) => true,
            Some(Body::Web(_)) | None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::display;

    #[test]
    fn shortcuts_read_as_people_write_them() {
        if cfg!(target_os = "macos") {
            assert_eq!(display("ctrl-w"), "⌃W");
            assert_eq!(display("ctrl-shift-f5"), "⌃⇧F5");
            assert_eq!(display("cmd-alt-enter"), "⌘⌥↩");
        } else {
            assert_eq!(display("ctrl-w"), "Ctrl+W");
            assert_eq!(display("ctrl-shift-f5"), "Ctrl+Shift+F5");
        }
        // A key named like a modifier is still the key.
        assert!(display("ctrl--").ends_with('-'));
    }
}
