// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Keeping passwords from going further than they have to (docs/ONY_SEC_PLAN.md): copies
//! that expire (S5), and the choices the Security page of Settings holds.

use std::time::Duration;

use gpui_kit::{App, ClipboardItem};

use crate::prefs::Prefs;

/// After how many minutes without input a file locks; 0 never.
pub const LOCK_CHOICES: [u64; 6] = [1, 5, 15, 30, 60, 0];

/// What the lock watch saw at one look.
#[derive(Clone, Copy, Debug, Default)]
pub struct Watch {
    /// Since the last input in the session (or, where the system does not say, in Ony).
    pub idle: Duration,
    pub screen_locked: bool,
    /// The machine slept since the last look.
    pub slept: bool,
}

/// Whether a file should lock now: idle for `after_minutes` (0: never), or the screen locked
/// or the machine slept, when that is asked for.
pub fn lock_due(seen: &Watch, after_minutes: u64, on_screen_lock: bool) -> bool {
    let idle = after_minutes > 0 && seen.idle >= Duration::from_secs(after_minutes * 60);
    idle || (on_screen_lock && (seen.screen_locked || seen.slept))
}

/// A sleep shows as the wall clock moving on further than the monotonic one, which stops
/// while the machine sleeps, between two looks.
pub fn slept(wall: Duration, monotonic: Duration) -> bool {
    wall > monotonic + Duration::from_secs(30)
}

/// How long a copied password stays on the clipboard, in seconds; 0 keeps it.
pub const CLEAR_CHOICES: [u64; 5] = [10, 30, 60, 120, 0];

/// Copies a password: concealed from clipboard managers and kept to this Mac where the system
/// allows it, and cleared after the time Settings gives, unless something else has been
/// copied since.
pub fn copy_secret(text: String, cx: &mut App) {
    // Tests use GPUI's own clipboard, never the real one.
    let count = if cfg!(test) { None } else { ony_platform::clipboard::write_secret(&text) };
    if count.is_none() {
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
    }
    let seconds = Prefs::global(cx).clipboard_clear_seconds();
    if seconds == 0 {
        return;
    }
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_secs(seconds)).await;
        cx.update(|cx| match count {
            Some(c) => {
                ony_platform::clipboard::clear_if_unchanged(c);
            }
            None => {
                if cx.read_from_clipboard().and_then(|i| i.text()).as_deref() == Some(text.as_str()) {
                    cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
                }
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    #[test]
    fn when_a_file_locks() {
        let idle = |m: u64| Watch { idle: Duration::from_secs(m * 60), ..Watch::default() };
        assert!(!lock_due(&idle(14), 15, true));
        assert!(lock_due(&idle(15), 15, true));
        assert!(!lock_due(&idle(600), 0, true), "never");
        let locked = Watch { screen_locked: true, ..Watch::default() };
        assert!(lock_due(&locked, 0, true));
        assert!(!lock_due(&locked, 15, false));
        let slept = Watch { slept: true, ..Watch::default() };
        assert!(lock_due(&slept, 0, true));
        assert!(!lock_due(&slept, 0, false));
        assert!(!super::slept(Duration::from_secs(5), Duration::from_secs(5)));
        assert!(!super::slept(Duration::from_secs(34), Duration::from_secs(5)), "a late timer is not a sleep");
        assert!(super::slept(Duration::from_secs(3600), Duration::from_secs(5)));
    }

    use gpui_kit::{ClipboardItem, TestAppContext};

    use super::*;

    fn clipboard(cx: &mut TestAppContext) -> Option<String> {
        cx.update(|cx| cx.read_from_clipboard().and_then(|i| i.text()))
    }

    #[gpui_kit::test]
    fn a_copied_password_is_cleared_unless_something_else_was_copied(cx: &mut TestAppContext) {
        crate::ui_tests::setup(cx);
        cx.update(|cx| copy_secret("hunter2-but-longer".into(), cx));
        assert_eq!(clipboard(cx).as_deref(), Some("hunter2-but-longer"));
        cx.executor().advance_clock(Duration::from_secs(29));
        cx.run_until_parked();
        assert_eq!(clipboard(cx).as_deref(), Some("hunter2-but-longer"), "not before its time");
        cx.executor().advance_clock(Duration::from_secs(2));
        cx.run_until_parked();
        assert!(clipboard(cx).unwrap_or_default().is_empty(), "cleared after 30 seconds");

        // Something copied since is the person's, and stays.
        cx.update(|cx| copy_secret("another-secret".into(), cx));
        cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("a note".into())));
        cx.executor().advance_clock(Duration::from_secs(31));
        cx.run_until_parked();
        assert_eq!(clipboard(cx).as_deref(), Some("a note"));

        // Set to keep it: kept.
        cx.update(|cx| Prefs::update(cx, |p| p.set("clipboardClearSeconds", 0u64)));
        cx.update(|cx| copy_secret("kept-secret".into(), cx));
        cx.executor().advance_clock(Duration::from_secs(600));
        cx.run_until_parked();
        assert_eq!(clipboard(cx).as_deref(), Some("kept-secret"));
        cx.update(|cx| Prefs::update(cx, |p| p.remove("clipboardClearSeconds")));
    }
}
