// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! A running VNC session: `VNCCore` behind a safe handle.
//!
//! VNCCore may be freed only once its connection thread has said `onDisconnected`, and
//! that comes on the thread itself, maybe long after the tab let go of the session. So the
//! engine is freed by whichever of the two comes second: the session dropped, or the
//! connection ended.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::{Arc, Mutex};

use ony_engines_sys::vnc as sys;

use crate::{Auth, Config, Event, FrameSlot, Handler, StartError};

/// What the engine's callbacks reach through their context pointer.
struct Shared {
    handler: Arc<dyn Handler>,
    frames: Arc<FrameSlot>,
    life: Mutex<Life>,
}

/// Which of the two ends has come; the second frees the engine and this.
struct Life {
    core: *mut sys::VNCCore,
    ended: bool,
    released: bool,
}

// SAFETY: `core` is only freed under the lock, by the second of the two ends.
unsafe impl Send for Life {}

/// A running session. Dropping it closes the connection: at once for the interface, while
/// the engine's thread ends in the background.
pub struct Session {
    core: *mut sys::VNCCore,
    shared: *const Shared,
    frames: Arc<FrameSlot>,
}

// SAFETY: VNCCore is made for use from any thread: the app calls in from its main thread
// (input goes into a queue under a lock) while the engine runs on its own.
unsafe impl Send for Session {}
unsafe impl Sync for Session {}

/// LibVNCClient's messages go to `<dir>/Ony-VNC.log` as well while enabled.
pub fn set_diagnostic_logging(enabled: bool, dir: &std::path::Path) {
    let dir = CString::new(dir.to_string_lossy().into_owned()).unwrap_or_default();
    // SAFETY: a valid C string for the call's length; the engine copies what it needs.
    unsafe { sys::vnccore_set_diagnostic_logging(enabled, dir.as_ptr()) }
}

fn c_string(value: &str, what: &'static str) -> Result<CString, StartError> {
    CString::new(value).map_err(|_| StartError::BadText(what))
}

impl Session {
    /// Connects. Every event, the end included, comes through `handler`.
    pub fn start(config: &Config, handler: Arc<dyn Handler>) -> Result<Session, StartError> {
        let host = c_string(&config.host, "host name")?;
        let username = c_string(&config.username, "user name")?;
        let password = c_string(&config.password, "password")?;
        let encodings = c_string(&config.encodings, "encodings")?;
        let verify_host = c_string(config.verify_host.as_deref().unwrap_or(""), "host name")?;
        let anchors = match &config.trust_anchors {
            Some(path) => Some(c_string(&path.to_string_lossy(), "certificate file")?),
            None => None,
        };
        let cfg = sys::VNCCoreConfig {
            host: host.as_ptr(),
            port: c_int::from(config.port),
            username: username.as_ptr(),
            password: password.as_ptr(),
            encodings: encodings.as_ptr(),
            eight_bit_color: config.eight_bit_color,
            auth: match config.auth {
                Auth::Vnc => sys::VNCCORE_AUTH_VNC,
                Auth::Windows => sys::VNCCORE_AUTH_WINDOWS,
            },
            trust_anchors_file: anchors.as_ref().map_or(std::ptr::null(), |a| a.as_ptr()),
            verify_host: verify_host.as_ptr(),
            tunnelled: config.tunnelled,
        };
        let callbacks = sys::VNCCoreCallbacks {
            on_connected: Some(on_connected),
            on_image: Some(on_image),
            on_cursor_shape: Some(on_cursor_shape),
            on_clipboard_text: Some(on_clipboard_text),
            on_disconnected: Some(on_disconnected),
        };
        let frames = Arc::new(FrameSlot::default());
        let shared = Box::into_raw(Box::new(Shared {
            handler,
            frames: frames.clone(),
            life: Mutex::new(Life { core: std::ptr::null_mut(), ended: false, released: false }),
        }));
        // SAFETY: the config's strings live until the call returns, and the engine copies
        // them; `shared` lives until the second end frees it (see `end`).
        let core = unsafe { sys::vnccore_create(&cfg, callbacks, shared.cast()) };
        if core.is_null() {
            // SAFETY: never handed to a running engine.
            drop(unsafe { Box::from_raw(shared) });
            return Err(StartError::Engine);
        }
        // SAFETY: as above; no callback can come before vnccore_start.
        unsafe {
            lock(&(*shared).life).core = core;
            sys::vnccore_start(core);
        }
        Ok(Session { core, shared, frames })
    }

    /// Where the newest picture waits.
    pub fn frames(&self) -> &std::sync::Arc<FrameSlot> {
        &self.frames
    }

    /// The pointer at `x`, `y` in desktop pixels, with the buttons of `mask` held (see
    /// [`crate::buttons`]). A move not sent yet is replaced by a newer one with the same
    /// buttons.
    pub fn pointer(&self, x: i32, y: i32, mask: i32) {
        // SAFETY: the core lives as long as this session (it is freed after the drop).
        unsafe { sys::vnccore_pointer(self.core, x.max(0), y.max(0), mask) }
    }

    /// An X11 keysym pressed or released.
    pub fn key(&self, keysym: u32, down: bool) {
        // SAFETY: as above.
        unsafe { sys::vnccore_key(self.core, keysym, down) }
    }

    /// Puts text on the server's clipboard; only the latest text waiting is sent.
    pub fn clipboard(&self, text: &str) {
        let Ok(text) = CString::new(text.replace('\0', "")) else { return };
        // SAFETY: as above; the engine copies the text.
        unsafe { sys::vnccore_clipboard(self.core, text.as_ptr()) }
    }

    /// Asks the connection to end; [`Event::Disconnected`] follows, with neither error nor
    /// reason.
    pub fn stop(&self) {
        // SAFETY: as above; stopping twice is harmless.
        unsafe { sys::vnccore_stop(self.core) }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
        // SAFETY: `shared` lives until the second end, and this is one of the two.
        unsafe { end(self.shared, |life| life.released = true) }
    }
}

fn lock(life: &Mutex<Life>) -> std::sync::MutexGuard<'_, Life> {
    life.lock().unwrap_or_else(|e| e.into_inner())
}

/// Marks one end; at the second, frees the engine and `shared`.
///
/// # Safety
/// `shared` is the session's, not freed yet, and each end is marked once.
unsafe fn end(shared: *const Shared, mark: impl FnOnce(&mut Life)) {
    let free = {
        let mut life = lock(&(*shared).life);
        mark(&mut life);
        (life.ended && life.released).then_some(life.core)
    };
    if let Some(core) = free {
        // After onDisconnected nothing of the core is touched, and the session is gone.
        if !core.is_null() {
            sys::vnccore_free(core);
        }
        drop(Box::from_raw(shared.cast_mut()));
    }
}

// MARK: - Callbacks, on the engine's thread

/// # Safety
/// `ctx` is the `Shared` the session handed to the engine.
unsafe fn shared<'a>(ctx: *mut c_void) -> &'a Shared {
    &*(ctx as *const Shared)
}

unsafe fn text(p: *const c_char) -> Option<String> {
    (!p.is_null()).then(|| CStr::from_ptr(p).to_string_lossy().into_owned())
}

unsafe fn bytes<'a>(p: *const u8, n: usize) -> &'a [u8] {
    if p.is_null() || n == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(p, n)
    }
}

/// A panic must not unwind into C.
fn guarded(f: impl FnOnce()) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
}

fn size(v: c_int) -> u32 {
    v.max(0) as u32
}

unsafe extern "C" fn on_connected(ctx: *mut c_void, width: c_int, height: c_int, name: *const c_char, mac: bool) {
    let s = shared(ctx);
    let desktop_name = text(name).unwrap_or_default();
    guarded(|| {
        s.handler.event(Event::Connected { width: size(width), height: size(height), desktop_name, server_is_mac: mac })
    })
}

unsafe extern "C" fn on_image(ctx: *mut c_void, bgrx: *const u8, width: c_int, height: c_int, stride: c_int) {
    let s = shared(ctx);
    let (w, h, st) = (size(width), size(height), size(stride));
    let pixels = bytes(bgrx, st as usize * h as usize);
    guarded(|| {
        if s.frames.put(pixels, w, h, st) {
            s.handler.event(Event::Frame);
        }
    })
}

unsafe extern "C" fn on_cursor_shape(
    ctx: *mut c_void,
    bgra: *const u8,
    width: c_int,
    height: c_int,
    hot_x: c_int,
    hot_y: c_int,
) {
    let s = shared(ctx);
    let (w, h) = (size(width), size(height));
    let bgra = bytes(bgra, w as usize * h as usize * 4).to_vec();
    guarded(|| s.handler.event(Event::Cursor { bgra, width: w, height: h, hot_x: size(hot_x), hot_y: size(hot_y) }))
}

unsafe extern "C" fn on_clipboard_text(ctx: *mut c_void, utf8: *const c_char) {
    let s = shared(ctx);
    if let Some(t) = text(utf8) {
        guarded(|| s.handler.event(Event::Clipboard(t)))
    }
}

unsafe extern "C" fn on_disconnected(ctx: *mut c_void, error: *const c_char, reason: *const c_char) {
    let s = shared(ctx);
    let (error, reason) = (text(error), text(reason));
    guarded(|| s.handler.event(Event::Disconnected { error, reason }));
    // The last callback: the engine is done with `ctx`.
    end(ctx as *const Shared, |life| life.ended = true);
}
