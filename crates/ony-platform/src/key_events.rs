// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The Mac's own view of each key event, which GPUI's key events leave out: the virtual key
//! code (which key, by position), what the layout types with and without the modifiers, and
//! the modifier bits that tell the left and right Command keys apart. RDP sends keys by
//! position, so it needs them.
//!
//! An application-wide event monitor records each key event as AppKit hands it over, before
//! GPUI dispatches it; a GPUI key handler then reads [`last`] for the event it is handling.
//! The monitor changes nothing and passes every event on.

/// One key event as AppKit saw it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawKey {
    /// `keyCode`: the kVK_* virtual key code.
    pub code: u16,
    /// Down, or up; for a modifier key, whether the event is a flags change.
    pub down: bool,
    pub flags_changed: bool,
    /// `modifierFlags`, device bits included.
    pub flags: u64,
    /// `characters` and `charactersIgnoringModifiers` (empty for a flags change).
    pub characters: String,
    pub characters_ignoring: String,
}

/// Starts recording. Call once, on the main thread, after the application has started.
pub fn install() {
    imp::install()
}

/// The key event recorded last, if any.
pub fn last() -> Option<RawKey> {
    imp::last()
}

/// The current keyboard input source's id (`com.apple.keylayout.US` and the like).
pub fn input_source_id() -> Option<String> {
    imp::input_source_id()
}

/// Whether the keyboard last typed on has the ISO shape (the extra key left of Z).
pub fn keyboard_is_iso() -> bool {
    imp::keyboard_is_iso()
}

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::c_void;
    use std::ptr::NonNull;
    use std::sync::{Mutex, Once};

    use block2::RcBlock;
    use objc2_app_kit::{NSEvent, NSEventMask, NSEventType};

    use super::RawKey;

    static LAST: Mutex<Option<RawKey>> = Mutex::new(None);
    static INSTALL: Once = Once::new();

    pub fn install() {
        INSTALL.call_once(|| {
            let block = RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
                // SAFETY: AppKit hands over a live event for the duration of the call.
                let e = unsafe { event.as_ref() };
                record(e);
                event.as_ptr()
            });
            let mask = NSEventMask::KeyDown | NSEventMask::KeyUp | NSEventMask::FlagsChanged;
            // SAFETY: the block returns the event it was given, which is valid. The monitor
            // lives as long as the application: the returned token is kept forever.
            let token = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block) };
            std::mem::forget(token);
        });
    }

    fn record(e: &NSEvent) {
        let kind = e.r#type();
        let flags_changed = kind == NSEventType::FlagsChanged;
        let key = RawKey {
            code: e.keyCode(),
            down: kind == NSEventType::KeyDown,
            flags_changed,
            flags: e.modifierFlags().0 as u64,
            // `characters` throws for a flags change: only asked of key events.
            characters: if flags_changed {
                String::new()
            } else {
                e.characters().map(|s| s.to_string()).unwrap_or_default()
            },
            characters_ignoring: if flags_changed {
                String::new()
            } else {
                e.charactersIgnoringModifiers().map(|s| s.to_string()).unwrap_or_default()
            },
        };
        *LAST.lock().unwrap_or_else(|p| p.into_inner()) = Some(key);
    }

    pub fn last() -> Option<RawKey> {
        LAST.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    type CFTypeRef = *const c_void;
    #[link(name = "Carbon", kind = "framework")]
    extern "C" {
        fn TISCopyCurrentKeyboardLayoutInputSource() -> CFTypeRef;
        fn TISGetInputSourceProperty(source: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
        static kTISPropertyInputSourceID: CFTypeRef;
        fn LMGetKbdType() -> u8;
        fn KBGetLayoutType(kind: i16) -> u32;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(cf: CFTypeRef);
        fn CFStringGetCString(s: CFTypeRef, buffer: *mut i8, size: isize, encoding: u32) -> bool;
    }
    const UTF8: u32 = 0x0800_0100;
    const KEYBOARD_ISO: u32 = 1;

    /// Held around every Text Input Sources call. macOS aborts the process when two threads
    /// are in that API at once ("TIS/TSM API is being called in two threads concurrently").
    /// The app calls it from its main thread only, but the tests run windows side by side on
    /// threads of their own, and two RDP tabs starting together brought the run down.
    static TIS: Mutex<()> = Mutex::new(());

    pub fn input_source_id() -> Option<String> {
        let _one_at_a_time = TIS.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: the Copy call returns an owned reference, released below; the property is
        // borrowed from it (Get rule) and read before the release.
        unsafe {
            let source = TISCopyCurrentKeyboardLayoutInputSource();
            if source.is_null() {
                return None;
            }
            let id = TISGetInputSourceProperty(source, kTISPropertyInputSourceID);
            let mut buf = [0i8; 256];
            let ok = !id.is_null() && CFStringGetCString(id, buf.as_mut_ptr(), buf.len() as isize, UTF8);
            CFRelease(source);
            ok.then(|| std::ffi::CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned())
        }
    }

    pub fn keyboard_is_iso() -> bool {
        let _one_at_a_time = TIS.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: plain functions with no pointers.
        unsafe { KBGetLayoutType(LMGetKbdType() as i16) == KEYBOARD_ISO }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::RawKey;
    pub fn install() {}
    pub fn last() -> Option<RawKey> {
        None
    }
    pub fn input_source_id() -> Option<String> {
        None
    }
    pub fn keyboard_is_iso() -> bool {
        false
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    #[test]
    fn the_input_source_is_named() {
        // Every Mac has one; its id says where it comes from.
        let id = super::input_source_id().expect("no input source");
        assert!(id.contains('.'), "{id}");
    }
}
