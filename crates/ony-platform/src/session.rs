// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! What the login session is doing, for locking open files (docs/ONY_SEC_PLAN.md, S3): how
//! long since the person last touched the keyboard or pointer, and whether the screen is
//! locked. macOS answers both; elsewhere there is no answer, and the app falls back on its
//! own last key press and on noticing a sleep.

/// Seconds since the last keyboard, pointer or trackpad input anywhere in the session.
pub fn idle_seconds() -> Option<f64> {
    imp::idle_seconds()
}

/// Whether the screen is locked (the login window is over the session).
pub fn screen_locked() -> bool {
    imp::screen_locked()
}

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::c_void;

    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_foundation::{NSDictionary, NSString};

    /// kCGEventSourceStateCombinedSessionState.
    const COMBINED_SESSION_STATE: i32 = 0;
    /// kCGAnyInputEventType.
    const ANY_INPUT_EVENT: u32 = !0;

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(state: i32, event_type: u32) -> f64;
        fn CGSessionCopyCurrentDictionary() -> *mut c_void;
    }

    pub fn idle_seconds() -> Option<f64> {
        // SAFETY: a plain query with documented constants.
        let s = unsafe { CGEventSourceSecondsSinceLastEventType(COMBINED_SESSION_STATE, ANY_INPUT_EVENT) };
        s.is_finite().then_some(s.max(0.0))
    }

    pub fn screen_locked() -> bool {
        // SAFETY: the function returns a CFDictionary the caller owns (the Copy rule), or null
        // outside a login session; CFDictionary is toll-free bridged to NSDictionary, and
        // Retained takes over the reference, releasing it on drop.
        let Some(dict) =
            (unsafe { Retained::from_raw(CGSessionCopyCurrentDictionary() as *mut NSDictionary<NSString, AnyObject>) })
        else {
            return false;
        };
        let Some(value) = dict.objectForKey(&NSString::from_str("CGSSessionScreenIsLocked")) else {
            return false;
        };
        // SAFETY: the value is a CFBoolean, an NSNumber, which answers boolValue.
        unsafe { msg_send![&*value, boolValue] }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    pub fn idle_seconds() -> Option<f64> {
        None
    }
    pub fn screen_locked() -> bool {
        false
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    #[test]
    fn the_session_answers() {
        let idle = super::idle_seconds().expect("macOS knows how long the session has been idle");
        assert!(idle >= 0.0);
        // Whatever it says, asking does not crash or leak; tests run unlocked or not.
        let _ = super::screen_locked();
    }
}
