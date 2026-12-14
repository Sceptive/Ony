// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Keeping a window out of screenshots and screen sharing while it shows a password
//! (docs/ONY_SEC_PLAN.md, S7). macOS: `NSWindow.sharingType = .none`; Windows:
//! `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)`. Elsewhere nothing can ask for it, and
//! the window stays as it is.
//!
//! On macOS 15 and later ScreenCaptureKit, which most screen-sharing tools use, can still
//! capture such a window; screenshots and the older capture paths cannot.

use raw_window_handle::RawWindowHandle;

/// Hides the window from capture, or shows it to capture again. Returns whether the system
/// took the setting.
pub fn set_hidden(handle: RawWindowHandle, hidden: bool) -> bool {
    imp::set_hidden(handle, hidden)
}

#[cfg(target_os = "macos")]
mod imp {
    use objc2_app_kit::{NSView, NSWindowSharingType};
    use raw_window_handle::RawWindowHandle;

    pub fn set_hidden(handle: RawWindowHandle, hidden: bool) -> bool {
        let RawWindowHandle::AppKit(h) = handle else { return false };
        // SAFETY: an AppKit handle's view is a live NSView for as long as its window is open,
        // and this runs on the main thread, where the window is drawn.
        let view: &NSView = unsafe { h.ns_view.cast::<NSView>().as_ref() };
        let Some(window) = view.window() else { return false };
        window.setSharingType(if hidden { NSWindowSharingType::None } else { NSWindowSharingType::ReadOnly });
        true
    }
}

#[cfg(windows)]
mod imp {
    use raw_window_handle::RawWindowHandle;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE};

    pub fn set_hidden(handle: RawWindowHandle, hidden: bool) -> bool {
        let RawWindowHandle::Win32(h) = handle else { return false };
        let affinity = if hidden { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
        // SAFETY: the handle is the live window's.
        unsafe { SetWindowDisplayAffinity(h.hwnd.get() as _, affinity) != 0 }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod imp {
    pub fn set_hidden(_: raw_window_handle::RawWindowHandle, _: bool) -> bool {
        false
    }
}
