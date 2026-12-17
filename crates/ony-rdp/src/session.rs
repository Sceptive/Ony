// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! A running RDP session: `RDPCore` behind a safe handle.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::{Arc, Mutex, Once};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ony_engines_sys as sys;

use crate::keys::{Action, SpecialKey};
use crate::types::*;
use crate::{Config, Sound};

impl SpecialKey {
    fn code(self) -> c_int {
        match self {
            SpecialKey::Enter => sys::RDPCORE_KEY_ENTER,
            SpecialKey::Backspace => sys::RDPCORE_KEY_BACKSPACE,
            SpecialKey::Tab => sys::RDPCORE_KEY_TAB,
            SpecialKey::Escape => sys::RDPCORE_KEY_ESCAPE,
            SpecialKey::Space => sys::RDPCORE_KEY_SPACE,
            SpecialKey::Up => sys::RDPCORE_KEY_UP,
            SpecialKey::Down => sys::RDPCORE_KEY_DOWN,
            SpecialKey::Left => sys::RDPCORE_KEY_LEFT,
            SpecialKey::Right => sys::RDPCORE_KEY_RIGHT,
            SpecialKey::Delete => sys::RDPCORE_KEY_DELETE,
            SpecialKey::Shift => sys::RDPCORE_KEY_SHIFT,
            SpecialKey::Control => sys::RDPCORE_KEY_CONTROL,
            SpecialKey::Alt => sys::RDPCORE_KEY_ALT,
            SpecialKey::Command => sys::RDPCORE_KEY_COMMAND,
        }
    }
}

/// What the engine's callbacks reach through their context pointer.
struct Shared {
    handler: Arc<dyn Handler>,
    frames: Arc<FrameSlot>,
}

/// The engine's pointer, moved to the thread that frees it.
struct Core(*mut sys::RDPCore);
// SAFETY: RDPCore is made for use from any thread: the app calls in from its main thread
// while the engine runs on its own, and rdpcore_free may run anywhere once stopped.
unsafe impl Send for Core {}
unsafe impl Sync for Core {}

/// A running session. Dropping it closes the session: at once for the interface, while
/// the engine's thread ends in the background.
pub struct Session {
    core: Core,
    shared: *mut Shared,
    frames: Arc<FrameSlot>,
}

// SAFETY: see Core; `shared` is only read by the engine's thread and freed after it ends.
unsafe impl Send for Session {}
unsafe impl Sync for Session {}

fn c(text: &str, what: &'static str) -> Result<CString, StartError> {
    CString::new(text).map_err(|_| StartError::BadText(what))
}

/// Once per process, before the first session: OpenSSL's legacy provider, which NTLM needs.
pub fn init_crypto(modules_dir: Option<&std::path::Path>) {
    let dir = modules_dir.and_then(|d| CString::new(d.as_os_str().as_encoded_bytes()).ok());
    // SAFETY: a NUL-terminated path or NULL; the engine copies what it keeps.
    unsafe { sys::rdpcore_init_crypto(dir.as_ref().map_or(std::ptr::null(), |d| d.as_ptr())) }
}

/// FreeRDP's log at DEBUG into `<dir>/Ony-RDP.log` (rotated), or only errors to stderr.
/// Call once at launch, whichever it is, before any session.
pub fn set_diagnostic_logging(enabled: bool, dir: &std::path::Path) {
    let Ok(dir) = CString::new(dir.as_os_str().as_encoded_bytes()) else { return };
    // SAFETY: a NUL-terminated path; the engine copies it.
    unsafe { sys::rdpcore_set_diagnostic_logging(enabled as c_int, dir.as_ptr()) }
}

impl Session {
    /// Sets the session up and starts connecting.
    pub fn start(config: &Config, handler: Arc<dyn Handler>) -> Result<Session, StartError> {
        let session = Session::create(config, handler)?;
        // SAFETY: a fresh core, set up and not started yet.
        unsafe { sys::rdpcore_start(session.ptr()) };
        Ok(session)
    }

    /// Sets the session up without connecting (the tests drive the engine by hand).
    fn create(config: &Config, handler: Arc<dyn Handler>) -> Result<Session, StartError> {
        let host = c(&config.host, "host name")?;
        let user = c(&config.user, "user name")?;
        let domain = c(&config.domain, "domain")?;
        let password = config.password.as_deref().map(|p| c(p, "password")).transpose()?;
        let share = match &config.share {
            Some(p) => Some(CString::new(p.as_os_str().as_encoded_bytes()).map_err(|_| StartError::BadText("folder"))?),
            None => None,
        };
        let frames = Arc::new(FrameSlot::default());
        let shared = Box::into_raw(Box::new(Shared { handler, frames: frames.clone() }));
        let callbacks = sys::RDPCoreCallbacks {
            on_connected: Some(on_connected),
            on_image: Some(on_image),
            on_disconnected: Some(on_disconnected),
            on_reconnecting: Some(on_reconnecting),
            on_clipboard_remote_formats: Some(on_remote_formats),
            on_clipboard_remote_data: Some(on_remote_data),
            on_clipboard_data_requested: Some(on_data_requested),
            on_clipboard_files_requested: None,
            on_clipboard_remote_files: None,
            on_clipboard_file_contents: None,
            on_clipboard_channel_closed: Some(on_channel_closed),
            on_legacy_graphics_suggested: Some(on_legacy),
            on_cursor_shape: Some(on_cursor_shape),
            on_cursor_hidden: Some(on_cursor_hidden),
            on_cursor_default: Some(on_cursor_default),
            on_gateway_message: Some(on_gateway_message),
            on_verify_certificate: Some(on_verify_certificate),
        };
        // SAFETY: every string is NUL-terminated and outlives the call (the engine copies
        // them); `shared` stays valid until after rdpcore_free, which ends the callbacks.
        let core = unsafe {
            sys::rdpcore_create(
                host.as_ptr(),
                config.port as c_int,
                user.as_ptr(),
                domain.as_ptr(),
                password.as_ref().map_or(std::ptr::null(), |p| p.as_ptr()),
                config.width as c_int,
                config.height as c_int,
                config.scale_percent.max(100) as c_int,
                share.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                config.legacy_graphics as c_int,
                callbacks,
                shared.cast(),
            )
        };
        if core.is_null() {
            // SAFETY: never handed to a running engine.
            drop(unsafe { Box::from_raw(shared) });
            return Err(StartError::Engine);
        }
        // SAFETY: a fresh core, not started yet; the strings are copied.
        unsafe {
            if let Some(klid) = config.keyboard_layout {
                sys::rdpcore_set_keyboard_layout(core, klid);
            }
            sys::rdpcore_set_sound(
                core,
                match config.sound {
                    Sound::Local => sys::RDPCORE_SOUND_LOCAL,
                    Sound::Remote => sys::RDPCORE_SOUND_REMOTE,
                    Sound::None => sys::RDPCORE_SOUND_NONE,
                },
            );
            let d = &config.display;
            sys::rdpcore_set_display(
                core,
                d.color_depth as c_int,
                d.wallpaper,
                d.themes,
                d.font_smoothing,
                d.desktop_composition,
                d.cache_bitmaps,
                d.clipboard,
            );
            if let Some(g) = &config.gateway {
                let (gh, gu, gd, gp) = (
                    c(&g.host, "gateway host")?,
                    c(&g.user, "gateway user")?,
                    c(&g.domain, "gateway domain")?,
                    c(&g.password, "gateway password")?,
                );
                sys::rdpcore_set_gateway(
                    core,
                    gh.as_ptr(),
                    g.port as c_int,
                    if g.detect { 2 } else { 1 },
                    g.same_credentials,
                    gu.as_ptr(),
                    gd.as_ptr(),
                    gp.as_ptr(),
                );
            }
        }
        Ok(Session { core: Core(core), shared, frames })
    }

    pub fn frames(&self) -> &Arc<FrameSlot> {
        &self.frames
    }

    fn ptr(&self) -> *mut sys::RDPCore {
        self.core.0
    }

    pub fn mouse_move(&self, x: i32, y: i32) {
        // SAFETY: a live core (freed only in Drop).
        unsafe { sys::rdpcore_mouse_move(self.ptr(), x, y) }
    }

    /// `button`: 1 left, 2 right, 3 middle.
    pub fn mouse_button(&self, button: i32, down: bool, x: i32, y: i32) {
        // SAFETY: as above.
        unsafe { sys::rdpcore_mouse_button(self.ptr(), button, down, x, y) }
    }

    /// Wheel notches: positive away from the user. The engine splits them as Windows reads them.
    pub fn scroll(&self, steps: i32, x: i32, y: i32) {
        // SAFETY: as above.
        unsafe { sys::rdpcore_scroll(self.ptr(), steps, x, y) }
    }

    /// A UTF-16 unit typed as a character.
    pub fn key_unicode(&self, unit: u16, down: bool) {
        // SAFETY: as above.
        unsafe { sys::rdpcore_key_unicode(self.ptr(), unit, down) }
    }

    pub fn key_special(&self, key: SpecialKey, down: bool) {
        // SAFETY: as above.
        unsafe { sys::rdpcore_key_special(self.ptr(), key.code(), down) }
    }

    /// A set-1 scancode: a key by its position, for shortcuts and layout-aware typing.
    pub fn key_scancode(&self, code: u8, extended: bool, down: bool) {
        // SAFETY: as above.
        unsafe { sys::rdpcore_key_scancode(self.ptr(), code, extended, down) }
    }

    /// Sends what [`crate::keys::KeyState`] decided.
    pub fn send(&self, actions: &[Action]) {
        for a in actions {
            match *a {
                Action::Special(key, down) => self.key_special(key, down),
                Action::Scancode { code, extended, down } => self.key_scancode(code, extended, down),
                Action::Unicode(unit, down) => self.key_unicode(unit, down),
            }
        }
    }

    /// Ctrl+Alt+Del, which a Mac keyboard cannot send as itself.
    pub fn ctrl_alt_del(&self) {
        use SpecialKey::*;
        for (key, down) in
            [(Control, true), (Alt, true), (Delete, true), (Delete, false), (Alt, false), (Control, false)]
        {
            self.key_special(key, down);
        }
    }

    /// The desktop follows the tab: asks the server for a new size.
    pub fn resize(&self, width: u32, height: u32, scale_percent: u32) {
        // SAFETY: as above.
        unsafe { sys::rdpcore_resize(self.ptr(), width as c_int, height as c_int, scale_percent.max(100) as c_int) }
    }

    /// Tells the remote what this side's clipboard holds. false: the channel is not up yet.
    pub fn announce_clipboard(&self, text: bool, image: bool) -> bool {
        // SAFETY: as above.
        unsafe { sys::rdpcore_clipboard_announce(self.ptr(), text, image, false) }
    }

    /// Answers [`Event::ClipboardWanted`]; None declines.
    pub fn provide_clipboard(&self, data: Option<&[u8]>) {
        let (p, n) = data.map_or((std::ptr::null(), 0), |d| (d.as_ptr(), d.len() as u32));
        // SAFETY: as above; the engine copies the bytes during the call.
        unsafe { sys::rdpcore_clipboard_provide(self.ptr(), p, n) }
    }

    pub fn stats(&self) -> Option<Stats> {
        let mut s = sys::RDPCoreStats::default();
        // SAFETY: as above; `s` is written by the call.
        if !unsafe { sys::rdpcore_get_stats(self.ptr(), &mut s) } {
            return None;
        }
        Some(Stats {
            in_bytes: s.in_bytes,
            out_bytes: s.out_bytes,
            average_rtt_ms: s.average_rtt,
            base_rtt_ms: s.base_rtt,
            bandwidth_kbps: s.bandwidth_kbps,
            width: s.width.max(0) as u32,
            height: s.height.max(0) as u32,
            graphics_pipeline: s.graphics_pipeline,
            via_gateway: s.via_gateway,
        })
    }

    /// Closes the session; [`Event::Disconnected`] follows with no error.
    pub fn stop(&self) {
        // SAFETY: as above; stopping twice is harmless.
        unsafe { sys::rdpcore_stop(self.ptr()) }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
        let core = Core(self.core.0);
        let shared = Core(self.shared.cast());
        // rdpcore_free joins the engine's thread, which can take a moment with a server that
        // does not answer; the tab is gone already, so that wait happens elsewhere.
        let free = move || {
            let (core, shared) = (core, shared);
            // SAFETY: stopped above; after rdpcore_free no callback runs, so `shared` can go.
            unsafe {
                sys::rdpcore_free(core.0);
                drop(Box::from_raw(shared.0.cast::<Shared>()));
            }
        };
        match std::thread::Builder::new().name("rdp-free".into()).spawn(free) {
            Ok(thread) => {
                let mut freeing = lock_freeing();
                // Those that are done need no wait: dropping their handle lets them go.
                freeing.retain(|t| !t.is_finished());
                freeing.push(thread);
                drop(freeing);
                wait_at_exit_once();
            }
            Err(_) => {
                // No thread to be had (the closure went with the failed spawn): wait here
                // rather than leak a running engine.
                // SAFETY: as above.
                unsafe {
                    sys::rdpcore_free(self.core.0);
                    drop(Box::from_raw(self.shared));
                }
            }
        }
    }
}

// MARK: - Freeing before the process exits

/// The threads freeing closed sessions.
static FREEING: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

/// How long the process waits, as it exits, for closed sessions to be freed.
const EXIT_WAIT: Duration = Duration::from_secs(5);

fn lock_freeing() -> std::sync::MutexGuard<'static, Vec<JoinHandle<()>>> {
    FREEING.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

extern "C" {
    fn atexit(callback: extern "C" fn()) -> c_int;
}

/// A session freed on its own thread could still be in FreeRDP when the process exits, and
/// exit runs WinPR's cleanup, which frees the loggers FreeRDP writes to as it frees a session:
/// the process crashed in `WLog_Get`. Handlers registered with `atexit` run in the reverse of
/// the order they were registered in. This one is registered when the first session is
/// dropped, after what FreeRDP set up for it registered its own (WinPR's loggers, OpenSSL), so
/// it runs first, and waits for the sessions to be freed.
fn wait_at_exit_once() {
    static REGISTERED: Once = Once::new();
    REGISTERED.call_once(|| {
        // SAFETY: registers a function without arguments, which never unwinds.
        unsafe { atexit(wait_for_closed_sessions_at_exit) };
    });
}

extern "C" fn wait_for_closed_sessions_at_exit() {
    // Unwinding out of an exit handler would abort; a panic here only cuts the wait short.
    let _ = std::panic::catch_unwind(|| wait_for_closed_sessions(EXIT_WAIT));
}

/// Waits up to `limit` for the sessions closed so far to be freed: whether they all were.
fn wait_for_closed_sessions(limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    loop {
        let (done, running): (Vec<_>, Vec<_>) =
            std::mem::take(&mut *lock_freeing()).into_iter().partition(|t| t.is_finished());
        for thread in done {
            let _ = thread.join();
        }
        let all_freed = running.is_empty();
        lock_freeing().extend(running);
        if all_freed {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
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

/// A panic must not cross into C: it would abort the whole app.
fn guarded<R>(fallback: R, f: impl FnOnce() -> R) -> R {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(fallback)
}

unsafe extern "C" fn on_connected(ctx: *mut c_void, width: c_int, height: c_int) {
    let s = shared(ctx);
    guarded((), || s.handler.event(Event::Connected { width: width.max(0) as u32, height: height.max(0) as u32 }))
}

unsafe extern "C" fn on_image(ctx: *mut c_void, bgra: *const u8, width: c_int, height: c_int, stride: c_int) {
    let s = shared(ctx);
    let (w, h, st) = (width.max(0) as u32, height.max(0) as u32, stride.max(0) as u32);
    let pixels = bytes(bgra, st as usize * h as usize);
    guarded((), || {
        if s.frames.put(pixels, w, h, st) {
            s.handler.event(Event::Frame);
        }
    })
}

unsafe extern "C" fn on_disconnected(ctx: *mut c_void, error: *const c_char, reason: *const c_char) {
    let s = shared(ctx);
    let (error, reason) = (text(error), text(reason));
    guarded((), || s.handler.event(Event::Disconnected { error, reason }))
}

unsafe extern "C" fn on_reconnecting(ctx: *mut c_void, attempt: c_int) {
    let s = shared(ctx);
    guarded((), || s.handler.event(Event::Reconnecting(attempt.max(0) as u32)))
}

unsafe extern "C" fn on_remote_formats(ctx: *mut c_void, text: bool, image: bool) {
    let s = shared(ctx);
    guarded((), || s.handler.event(Event::RemoteClipboard { text, image }))
}

unsafe extern "C" fn on_remote_data(ctx: *mut c_void, format: u32, data: *const u8, size: u32) {
    let s = shared(ctx);
    let data = bytes(data, size as usize).to_vec();
    guarded((), || s.handler.event(Event::RemoteClipboardData { format, data }))
}

unsafe extern "C" fn on_data_requested(ctx: *mut c_void, format: u32) {
    let s = shared(ctx);
    guarded((), || s.handler.event(Event::ClipboardWanted { format }))
}

unsafe extern "C" fn on_channel_closed(ctx: *mut c_void) {
    let s = shared(ctx);
    guarded((), || s.handler.event(Event::ClipboardClosed))
}

unsafe extern "C" fn on_legacy(ctx: *mut c_void) {
    let s = shared(ctx);
    guarded((), || s.handler.event(Event::LegacyGraphicsSuggested))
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
    let (w, h) = (width.max(0) as u32, height.max(0) as u32);
    let bgra = bytes(bgra, w as usize * h as usize * 4).to_vec();
    let cursor = Cursor::Shape { bgra, width: w, height: h, hot_x: hot_x.max(0) as u32, hot_y: hot_y.max(0) as u32 };
    guarded((), || s.handler.event(Event::Cursor(cursor)))
}

unsafe extern "C" fn on_cursor_hidden(ctx: *mut c_void) {
    let s = shared(ctx);
    guarded((), || s.handler.event(Event::Cursor(Cursor::Hidden)))
}

unsafe extern "C" fn on_cursor_default(ctx: *mut c_void) {
    let s = shared(ctx);
    guarded((), || s.handler.event(Event::Cursor(Cursor::Default)))
}

unsafe extern "C" fn on_gateway_message(ctx: *mut c_void, consent: bool, message: *const c_char) -> bool {
    let s = shared(ctx);
    let message = text(message).unwrap_or_default();
    guarded(false, || s.handler.gateway_message(consent, &message))
}

unsafe extern "C" fn on_verify_certificate(
    ctx: *mut c_void,
    pem: *const c_char,
    host: *const c_char,
    port: u16,
    flags: u32,
) -> bool {
    let s = shared(ctx);
    let question = CertificateQuestion {
        pem: text(pem).unwrap_or_default(),
        host: text(host).unwrap_or_default(),
        port,
        gateway: flags & sys::RDPCORE_CERT_GATEWAY != 0,
    };
    guarded(false, || s.handler.verify_certificate(question))
}

/// The clipboard as the remote sees it, through RDPProbe's stand-in for the channel: the
/// session's events and answers, as the app gets and gives them.
#[cfg(test)]
mod clipboard_tests {
    use std::ffi::{c_void, CStr};
    use std::sync::Mutex;

    use ony_engines_sys::test_server as probe;

    use super::*;
    use crate::{CertificateQuestion, Event, CF_DIB, CF_UNICODETEXT};

    #[derive(Default)]
    struct Recorder(Mutex<Vec<Event>>);
    impl Handler for Recorder {
        fn event(&self, event: Event) {
            self.0.lock().unwrap().push(event);
        }
        fn verify_certificate(&self, _: CertificateQuestion) -> bool {
            false
        }
    }

    struct Channel {
        session: Session,
        clip: *mut probe::RDPProbeClipboard,
        events: Arc<Recorder>,
    }

    impl Channel {
        /// The channel closes, as when the server drops it.
        fn close(&mut self) {
            if !self.clip.is_null() {
                // SAFETY: attached in open, detached once, before the core is freed.
                unsafe { probe::rdpprobe_clipboard_detach(self.clip) };
                self.clip = std::ptr::null_mut();
            }
        }
    }

    impl Channel {
        fn open() -> Channel {
            let events = Arc::new(Recorder::default());
            let config = Config { host: "rdp.example.test".into(), ..Default::default() };
            let session = Session::create(&config, events.clone()).expect("a core");
            // SAFETY: a live core; the stand-in is detached before the session goes.
            let clip = unsafe { probe::rdpprobe_clipboard_attach(session.ptr()) };
            // SAFETY: the stand-in just attached. Long format names: what Windows offers.
            unsafe {
                probe::rdpprobe_clipboard_server_caps(clip, 0x02);
                probe::rdpprobe_clipboard_monitor_ready(clip);
            }
            let channel = Channel { session, clip, events };
            channel.sent();
            channel
        }

        fn sent(&self) -> Vec<String> {
            // SAFETY: a malloc'd string or NULL, freed here.
            unsafe {
                let p = probe::rdpprobe_clipboard_take_sent(self.clip);
                if p.is_null() {
                    return Vec::new();
                }
                let text = CStr::from_ptr(p).to_string_lossy().into_owned();
                probe::free(p.cast());
                text.lines().filter(|l| !l.is_empty()).map(str::to_owned).collect()
            }
        }

        fn events(&self) -> Vec<Event> {
            std::mem::take(&mut *self.events.0.lock().unwrap())
        }
    }

    impl Drop for Channel {
        fn drop(&mut self) {
            self.close();
        }
    }

    #[test]
    fn what_the_mac_copied_is_offered_and_given_when_the_remote_pastes() {
        let ch = Channel::open();
        assert!(ch.session.announce_clipboard(true, true));
        assert_eq!(ch.sent(), ["formats 13 8"]);
        // SAFETY: the stand-in of this channel.
        unsafe { probe::rdpprobe_clipboard_server_wants(ch.clip, CF_UNICODETEXT) };
        assert_eq!(ch.events(), [Event::ClipboardWanted { format: CF_UNICODETEXT }]);
        let text = crate::clipboard::text_to_remote("dir\nexit");
        ch.session.provide_clipboard(Some(&text));
        assert_eq!(ch.sent(), [format!("response ok {}", text.len())]);
        let mut size = 0u32;
        // SAFETY: the last response's bytes, valid until the next.
        let got = unsafe {
            let p = probe::rdpprobe_clipboard_last_response(ch.clip, &mut size);
            std::slice::from_raw_parts(p, size as usize).to_vec()
        };
        assert_eq!(crate::clipboard::text_from_remote(&got), "dir\nexit");
        // Nothing to give: the remote is told so.
        ch.session.provide_clipboard(None);
        assert_eq!(ch.sent(), ["response fail 0"]);
    }

    #[test]
    fn what_the_remote_copied_comes_over_as_text_first() {
        let ch = Channel::open();
        let ids = [CF_DIB, CF_UNICODETEXT];
        let names = [std::ptr::null(), std::ptr::null()];
        // SAFETY: two formats without names, on this channel's stand-in.
        unsafe { probe::rdpprobe_clipboard_server_formats(ch.clip, ids.as_ptr(), names.as_ptr(), 2) };
        assert_eq!(ch.sent(), ["list-response ok", "request 13"]);
        let data = crate::clipboard::text_to_remote("héllo\nthere");
        // SAFETY: the answer to the engine's request, copied by the engine.
        unsafe {
            probe::rdpprobe_clipboard_server_data(ch.clip, true, data.as_ptr().cast::<c_void>(), data.len() as u32)
        };
        let events = ch.events();
        assert_eq!(events[0], Event::RemoteClipboard { text: true, image: true });
        let Event::RemoteClipboardData { format, data } = &events[1] else { panic!("{events:?}") };
        assert_eq!(*format, CF_UNICODETEXT);
        assert_eq!(crate::clipboard::text_from_remote(data), "héllo\nthere");
    }

    #[test]
    fn the_channel_going_away_is_said() {
        let mut ch = Channel::open();
        ch.close();
        assert_eq!(ch.events(), [Event::ClipboardClosed]);
    }
}

#[cfg(test)]
mod crypto_tests {
    use std::ffi::{c_int, c_void};

    // WinPR's digest, which its NTLM computes the NT hash with (MD4: winpr/custom-crypto.h).
    unsafe extern "C" {
        fn winpr_Digest(md: c_int, input: *const c_void, ilen: usize, output: *mut c_void, olen: usize) -> c_int;
    }
    const WINPR_MD_MD4: c_int = 2;

    /// NLA against a Windows host outside a domain logs on with NTLM, and NTLM needs MD4 from
    /// OpenSSL's legacy provider: a module beside OpenSSL on macOS and Linux, inside the static
    /// libcrypto on Windows. Without it the logon fails as a transport error.
    #[test]
    fn md4_is_there_for_ntlm() {
        super::init_crypto(None);
        let mut out = [0u8; 16];
        // SAFETY: three bytes in, sixteen out, as MD4 gives.
        let ok = unsafe { winpr_Digest(WINPR_MD_MD4, b"abc".as_ptr().cast(), 3, out.as_mut_ptr().cast(), out.len()) };
        assert_ne!(ok, 0, "no MD4: OpenSSL's legacy provider did not load");
        // RFC 1320, A.5.
        let hex: String = out.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "a448017aaf21d8525fc10ae87aa6729d");
    }
}
