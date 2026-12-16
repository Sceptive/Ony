// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Real RDP sessions through `ony_rdp::Session`, against RDPTestServer: an RDP server in
//! this process, on FreeRDP's server library, speaking TLS on 127.0.0.1. Ported from
//! mRemoteNXT's `Tests/EngineTests/RDPSessionTests.m`.

#![cfg(any(target_os = "macos", target_os = "linux", windows))]

use std::net::{Ipv4Addr, TcpListener};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ony_engines_sys::test_server as ts;
use ony_rdp::{CertificateQuestion, Config, Cursor, Event, Handler, Session};

// MS-RDPBCGR values.
const ERRINFO_BY_ADMIN: u32 = 0x01;
const ERRINFO_IDLE_TIMEOUT: u32 = 0x03;
const ERRINFO_TAKEN_OVER: u32 = 0x05;
const ERRINFO_LOGOFF: u32 = 0x0C;
const ERRINFO_SERVER_SHUTDOWN: u32 = 0x19;
const ERRINFO_SERVER_REBOOT: u32 = 0x1A;
const KEY_EXTENDED: u16 = 0x0100;
const KEY_RELEASE: u16 = 0x8000;
const SUPPORTS_ERROR_INFO: u32 = 0x0001;

/// The engine and the test server are process-wide in places (reconnect timing, OpenSSL):
/// one session test at a time.
static SERIAL: Mutex<()> = Mutex::new(());

#[derive(Default)]
struct Seen {
    connected: u32,
    width: u32,
    height: u32,
    ended: u32,
    error: Option<String>,
    reason: Option<String>,
    reconnecting: Vec<u32>,
    legacy: u32,
    pointer: Vec<String>,
    pointer_pixels: Vec<u8>,
    certificates_asked: u32,
    refuse_certificate: bool,
}

#[derive(Default)]
struct Recorder(Mutex<Seen>);

impl Handler for Recorder {
    fn event(&self, event: Event) {
        let mut s = self.0.lock().unwrap();
        match event {
            Event::Connected { width, height } => {
                s.connected += 1;
                s.width = width;
                s.height = height;
            }
            Event::Disconnected { error, reason } => {
                s.ended += 1;
                s.error = error;
                s.reason = reason;
            }
            Event::Reconnecting(n) => s.reconnecting.push(n),
            Event::LegacyGraphicsSuggested => s.legacy += 1,
            Event::Cursor(Cursor::Shape { bgra, width, height, hot_x, hot_y }) => {
                s.pointer.push(format!("shape {width}x{height} at {hot_x},{hot_y}"));
                s.pointer_pixels = bgra;
            }
            Event::Cursor(Cursor::Hidden) => s.pointer.push("hidden".into()),
            Event::Cursor(Cursor::Default) => s.pointer.push("default".into()),
            _ => {}
        }
    }

    // The test server's certificate is self-signed: the app would ask, the tests answer.
    fn verify_certificate(&self, q: CertificateQuestion) -> bool {
        let mut s = self.0.lock().unwrap();
        s.certificates_asked += 1;
        q.pem.contains("BEGIN CERTIFICATE") && !s.refuse_certificate
    }
}

struct Server(*mut ts::RDPTestServer);

impl Server {
    fn start(options: ts::RDPTestServerOptions) -> Server {
        // SAFETY: the test server's own constructor.
        let p = unsafe { ts::rdptest_start(options) };
        assert!(!p.is_null(), "the test server did not start");
        Server(p)
    }
    fn modern() -> Server {
        Server::start(ts::RDPTestServerOptions { modern: true, ..Default::default() })
    }
    fn port(&self) -> u16 {
        // SAFETY: a live server (freed in Drop).
        unsafe { ts::rdptest_port(self.0) as u16 }
    }
    fn connections(&self) -> i32 {
        unsafe { ts::rdptest_connections(self.0) }
    }
    fn activations(&self) -> i32 {
        unsafe { ts::rdptest_activations(self.0) }
    }
    fn wait_for_desktop(&self, seconds: f64) -> bool {
        unsafe { ts::rdptest_wait_for_desktop(self.0, seconds) }
    }
    fn logon(&self) -> Option<Logon> {
        let mut l: ts::RDPTestLogon = unsafe { std::mem::zeroed() };
        if !unsafe { ts::rdptest_logon(self.0, &mut l) } {
            return None;
        }
        let s = |a: &[std::ffi::c_char; 128]| {
            // SAFETY: NUL-terminated within the array, as the server writes it.
            unsafe { std::ffi::CStr::from_ptr(a.as_ptr()) }.to_string_lossy().into_owned()
        };
        Some(Logon {
            user: s(&l.user),
            domain: s(&l.domain),
            password: s(&l.password),
            automatic: l.automatic,
            width: l.width,
            height: l.height,
            capabilities: l.client_capabilities,
            color_depth: l.color_depth,
            performance_flags: l.performance_flags,
            clipboard: l.clipboard_channel,
        })
    }
    fn paint(&self, x: i32, y: i32, w: i32, h: i32, bgra: &[u8]) -> bool {
        unsafe { ts::rdptest_paint(self.0, x, y, w, h, bgra.as_ptr()) }
    }
    fn end(&self, info: u32) -> bool {
        unsafe { ts::rdptest_end(self.0, info) }
    }
    fn resize(&self, w: i32, h: i32) -> bool {
        unsafe { ts::rdptest_resize(self.0, w, h) }
    }
    fn take_input(&self) -> Vec<String> {
        let mut buf = [ts::RDPTestInput::default(); 256];
        let n = unsafe { ts::rdptest_take_input(self.0, buf.as_mut_ptr(), buf.len() as i32) };
        buf[..n.max(0) as usize].iter().map(render_input).collect()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // SAFETY: the server's own destructor, once.
        unsafe { ts::rdptest_free(self.0) }
    }
}

struct Logon {
    user: String,
    domain: String,
    password: String,
    automatic: bool,
    width: i32,
    height: i32,
    capabilities: u32,
    color_depth: u32,
    performance_flags: u32,
    clipboard: bool,
}

/// "mouse 0x0800 100,200", "key 0x1C down ext", "unicode 0x0103 up".
fn render_input(e: &ts::RDPTestInput) -> String {
    let dir = if e.flags & KEY_RELEASE != 0 { "up" } else { "down" };
    match e.kind {
        ts::RDPTEST_MOUSE => format!("mouse 0x{:04X} {},{}", e.flags, e.x, e.y),
        ts::RDPTEST_KEY => {
            format!("key 0x{:02X} {dir}{}", e.code, if e.flags & KEY_EXTENDED != 0 { " ext" } else { "" })
        }
        _ => format!("unicode 0x{:04X} {dir}", e.code),
    }
}

/// w x h pixels, every one different.
fn pattern(w: usize, h: usize, seed: u8) -> Vec<u8> {
    let mut d = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let p = &mut d[(y * w + x) * 4..][..4];
            p[0] = seed.wrapping_add((x * 7) as u8);
            p[1] = seed.wrapping_add((y * 11) as u8);
            p[2] = seed ^ ((x * 3 + y * 5) as u8);
            p[3] = (0x20 + ((x + y) * 9) % 0xE0) as u8;
        }
    }
    d
}

struct Test {
    seen: Arc<Recorder>,
    session: Option<Session>,
}

fn config(port: u16) -> Config {
    Config {
        host: "127.0.0.1".into(),
        port,
        user: "tester".into(),
        domain: "LAB".into(),
        password: Some("s3cret".into()),
        width: 800,
        height: 600,
        scale_percent: 100,
        ..Default::default()
    }
}

impl Test {
    fn new() -> Test {
        Test { seen: Arc::new(Recorder::default()), session: None }
    }

    fn connect(&mut self, config: &Config) {
        self.session = Some(Session::start(config, self.seen.clone()).expect("the session did not start"));
    }

    fn session(&self) -> &Session {
        self.session.as_ref().unwrap()
    }

    fn wait(&self, seconds: f64, f: impl Fn(&Seen) -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs_f64(seconds);
        loop {
            if f(&self.seen.0.lock().unwrap()) {
                return true;
            }
            if Instant::now() > deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn wait_for_end(&self, seconds: f64) -> bool {
        self.wait(seconds, |s| s.ended > 0)
    }

    fn wait_for_session(&self, server: &Server) -> bool {
        self.wait(20., |s| s.connected > 0) && server.wait_for_desktop(20.)
    }

    /// Whether the newest picture shows `bgra` (w x h) at x, y. Alpha is not compared.
    fn picture(&self, bgra: &[u8], x: u32, y: u32, w: u32, h: u32) -> bool {
        self.session().frames().with(|f| {
            if f.bgra.is_empty() || x + w > f.width || y + h > f.height {
                return false;
            }
            (0..h).all(|row| {
                (0..w).all(|col| {
                    let a = &f.bgra[((y + row) * f.stride + (x + col) * 4) as usize..][..3];
                    let b = &bgra[((row * w + col) * 4) as usize..][..3];
                    a == b
                })
            })
        })
    }

    fn expect_end(&self, reason: &str) {
        assert!(self.wait_for_end(20.), "the session did not end");
        let s = self.seen.0.lock().unwrap();
        assert_eq!(s.reason.as_deref(), Some(reason), "error: {:?}", s.error);
        assert_eq!(s.reconnecting, Vec::<u32>::new());
    }

    /// Stops as closing the tab does and waits for the end.
    fn close(&mut self) {
        if let Some(s) = self.session.take() {
            s.stop();
            self.wait_for_end(10.);
        }
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        self.close();
    }
}

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

#[test]
fn the_session_comes_up_at_the_size_asked_for() {
    let _g = serial();
    let server = Server::modern();
    let mut t = Test::new();
    t.connect(&Config { width: 1024, height: 640, ..config(server.port()) });
    assert!(t.wait_for_session(&server));
    {
        let s = t.seen.0.lock().unwrap();
        assert_eq!((s.width, s.height), (1024, 640));
    }
    let logon = server.logon().unwrap();
    assert_eq!((logon.width, logon.height), (1024, 640));
    t.session().stop();
    assert!(t.wait_for_end(10.));
    let s = t.seen.0.lock().unwrap();
    assert_eq!(s.error, None, "closed by the user: nothing to report");
    assert_eq!(s.reason, None);
    assert!(s.reconnecting.is_empty());
}

/// mRemoteNG's display settings and RedirectClipboard reach the server: by default what a
/// session always asked for, and a lean connection's 16 bits, no extras and no clipboard,
/// which still comes up (on the classic bitmap path).
#[test]
fn the_display_settings_and_the_clipboard_reach_the_server() {
    const WALLPAPER_OFF: u32 = 0x01; // PERF_DISABLE_WALLPAPER
    const THEMES_OFF: u32 = 0x08; // PERF_DISABLE_THEMING
    const FONT_SMOOTHING: u32 = 0x80; // PERF_ENABLE_FONT_SMOOTHING
    const COMPOSITION: u32 = 0x100; // PERF_ENABLE_DESKTOP_COMPOSITION
    let _g = serial();
    let server = Server::modern();
    let mut t = Test::new();
    t.connect(&config(server.port()));
    assert!(t.wait_for_session(&server));
    let logon = server.logon().unwrap();
    assert_eq!(logon.color_depth, 32);
    assert_eq!(
        logon.performance_flags & (WALLPAPER_OFF | THEMES_OFF | COMPOSITION),
        0,
        "{:#x}",
        logon.performance_flags
    );
    assert_ne!(logon.performance_flags & FONT_SMOOTHING, 0, "{:#x}", logon.performance_flags);
    assert!(logon.clipboard, "the clipboard is shared unless the connection says not");
    t.session().stop();
    assert!(t.wait_for_end(10.));
    drop(t);
    drop(server);

    let server = Server::modern();
    let mut t = Test::new();
    let lean = ony_rdp::Display {
        color_depth: 16,
        wallpaper: false,
        themes: false,
        font_smoothing: false,
        desktop_composition: false,
        cache_bitmaps: true,
        clipboard: false,
    };
    t.connect(&Config { display: lean, ..config(server.port()) });
    assert!(t.wait_for_session(&server), "a 16-bit session comes up on the classic path");
    let logon = server.logon().unwrap();
    assert_eq!(logon.color_depth, 16);
    let flags = logon.performance_flags;
    assert_eq!(flags & (WALLPAPER_OFF | THEMES_OFF), WALLPAPER_OFF | THEMES_OFF, "{flags:#x}");
    assert_eq!(flags & (FONT_SMOOTHING | COMPOSITION), 0, "{flags:#x}");
    assert!(!logon.clipboard, "no clipboard channel was asked for");
    t.session().stop();
    assert!(t.wait_for_end(10.));
    drop(t);
    drop(server);

    // 256 colours: a palette session, which comes up as well.
    let server = Server::modern();
    let mut t = Test::new();
    t.connect(&Config { display: ony_rdp::Display { color_depth: 8, ..lean }, ..config(server.port()) });
    assert!(t.wait_for_session(&server), "a 256-colour session comes up");
    assert_eq!(server.logon().unwrap().color_depth, 8);
    t.session().stop();
    assert!(t.wait_for_end(10.));
}

#[test]
fn the_account_reaches_the_server() {
    let _g = serial();
    let server = Server::modern();
    let mut t = Test::new();
    t.connect(&Config {
        user: "Ana.Pop".into(),
        domain: "CORP".into(),
        password: Some("s3cret pașă".into()),
        ..config(server.port())
    });
    assert!(t.wait_for_session(&server));
    let logon = server.logon().unwrap();
    assert_eq!(logon.user, "Ana.Pop");
    assert_eq!(logon.domain, "CORP");
    assert_eq!(logon.password, "s3cret pașă");
    assert!(logon.automatic, "the server would ask for the password again");
    assert_ne!(logon.capabilities & SUPPORTS_ERROR_INFO, 0, "the server would not say why it ends a session");
}

#[test]
fn without_a_password_windows_own_sign_in_comes_up() {
    let _g = serial();
    let server = Server::modern();
    let mut t = Test::new();
    t.connect(&Config { password: None, ..config(server.port()) });
    assert!(t.wait_for_session(&server));
    let logon = server.logon().unwrap();
    assert_eq!(logon.user, "tester");
    assert!(!logon.automatic);
}

#[test]
fn a_picture_from_the_server_reaches_the_frame_slot() {
    let _g = serial();
    let server = Server::modern();
    let mut t = Test::new();
    t.connect(&config(server.port()));
    assert!(t.wait_for_session(&server));
    let tile = pattern(24, 16, 0x31);
    assert!(server.paint(40, 30, 24, 16, &tile));
    assert!(t.wait(10., |_| t.picture(&tile, 40, 30, 24, 16)), "the picture never showed the tile");
    let other = pattern(8, 8, 0xA0);
    assert!(server.paint(792, 592, 8, 8, &other));
    assert!(t.wait(10., |_| t.picture(&other, 792, 592, 8, 8) && t.picture(&tile, 40, 30, 24, 16)));
    t.session().frames().with(|f| assert_eq!((f.width, f.height), (800, 600)));
}

#[test]
fn mouse_and_keyboard_reach_the_server_as_windows_reads_them() {
    use ony_rdp::keys::SpecialKey::*;
    let _g = serial();
    let server = Server::modern();
    let mut t = Test::new();
    t.connect(&config(server.port()));
    assert!(t.wait_for_session(&server));
    // Until input gets through at all.
    let s = t.session();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        s.mouse_move(1, 1);
        std::thread::sleep(Duration::from_millis(20));
        if !server.take_input().is_empty() || Instant::now() > deadline {
            break;
        }
    }
    std::thread::sleep(Duration::from_millis(100));
    server.take_input();

    s.mouse_move(100, 200);
    for button in 1..=3 {
        s.mouse_button(button, true, 100, 200);
        s.mouse_button(button, false, 101, 201);
    }
    s.scroll(-3, 50, 60);
    s.scroll(1, 50, 60);
    s.key_special(Enter, true);
    s.key_special(Enter, false);
    s.key_special(Left, true);
    s.key_special(Left, false);
    s.key_scancode(0x1D, false, true);
    s.key_scancode(0x2E, false, true);
    s.key_scancode(0x2E, false, false);
    s.key_scancode(0x1D, false, false);
    s.key_unicode(0x0103, true);
    s.key_unicode(0x0103, false);

    let expected = [
        "mouse 0x0800 100,200",
        "mouse 0x9000 100,200",
        "mouse 0x1000 101,201",
        "mouse 0xA000 100,200",
        "mouse 0x2000 101,201",
        "mouse 0xC000 100,200",
        "mouse 0x4000 101,201",
        "mouse 0x0310 50,60",
        "mouse 0x0388 50,60",
        "mouse 0x0278 50,60",
        "key 0x1C down",
        "key 0x1C up",
        "key 0x4B down ext",
        "key 0x4B up ext",
        "key 0x1D down",
        "key 0x2E down",
        "key 0x2E up",
        "key 0x1D up",
        "unicode 0x0103 down",
        "unicode 0x0103 up",
    ];
    let mut lines = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while lines.len() < expected.len() && Instant::now() < deadline {
        let more = server.take_input();
        if more.is_empty() {
            std::thread::sleep(Duration::from_millis(5));
        }
        lines.extend(more);
    }
    std::thread::sleep(Duration::from_millis(100));
    lines.extend(server.take_input());
    lines.retain(|l| l != "mouse 0x0800 1,1");
    assert_eq!(lines, expected);
}

#[test]
fn the_pointer_shapes_the_server_sends() {
    let _g = serial();
    let server = Server::modern();
    let mut t = Test::new();
    t.connect(&config(server.port()));
    assert!(t.wait_for_session(&server));
    let arrow = pattern(32, 32, 0x10);
    let beam = pattern(16, 16, 0x80);
    // SAFETY: a live server; the pixels outlive each call.
    unsafe {
        assert!(ts::rdptest_pointer(server.0, 0, 32, 32, 3, 5, arrow.as_ptr()));
        assert!(ts::rdptest_cached_pointer(server.0, 0));
        assert!(ts::rdptest_system_pointer(server.0, true));
        assert!(ts::rdptest_cached_pointer(server.0, 0));
        assert!(ts::rdptest_system_pointer(server.0, false));
        assert!(ts::rdptest_pointer(server.0, 1, 16, 16, 0, 0, beam.as_ptr()));
        assert!(ts::rdptest_cached_pointer(server.0, 1));
        assert!(ts::rdptest_cached_pointer(server.0, 0));
        assert!(ts::rdptest_system_pointer(server.0, true));
    }
    let expected = [
        "shape 32x32 at 3,5",
        "hidden",
        "shape 32x32 at 3,5",
        "default",
        "shape 16x16 at 0,0",
        "shape 32x32 at 3,5",
        "hidden",
    ];
    t.wait(10., |s| s.pointer.len() >= expected.len());
    std::thread::sleep(Duration::from_millis(100));
    let s = t.seen.0.lock().unwrap();
    assert_eq!(s.pointer, expected);
    assert_eq!(s.pointer_pixels, arrow);
}

#[test]
fn an_older_server_is_told_to_go_without_the_graphics_pipeline() {
    let _g = serial();
    let server = Server::start(ts::RDPTestServerOptions { modern: false, ..Default::default() });
    let mut t = Test::new();
    t.connect(&config(server.port()));
    assert!(t.wait_for_session(&server));
    assert!(t.wait(5., |s| s.legacy > 0));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(t.seen.0.lock().unwrap().legacy, 1);
}

#[test]
fn a_session_without_the_pipeline_is_not_told_again() {
    let _g = serial();
    let server = Server::start(ts::RDPTestServerOptions { modern: false, ..Default::default() });
    let mut t = Test::new();
    t.connect(&Config { legacy_graphics: true, ..config(server.port()) });
    assert!(t.wait_for_session(&server));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(t.seen.0.lock().unwrap().legacy, 0);
}

#[test]
fn the_server_changing_the_desktop_size() {
    let _g = serial();
    let server = Server::modern();
    let mut t = Test::new();
    t.connect(&config(server.port()));
    assert!(t.wait_for_session(&server));
    assert!(server.resize(1280, 720));
    assert!(t.wait(10., |s| s.connected >= 2));
    let size = {
        let s = t.seen.0.lock().unwrap();
        (s.width, s.height)
    };
    assert_eq!(size, (1280, 720));
    assert!(server.wait_for_desktop(10.));
    let tile = pattern(16, 16, 0x55);
    assert!(server.paint(1264, 704, 16, 16, &tile));
    assert!(t.wait(10., |_| t.picture(&tile, 1264, 704, 16, 16)));
}

#[test]
fn signing_out_ends_the_session_for_good() {
    let _g = serial();
    let server = Server::modern();
    let mut t = Test::new();
    t.connect(&config(server.port()));
    assert!(t.wait_for_session(&server));
    assert!(server.end(ERRINFO_LOGOFF));
    t.expect_end("RDP.Reason.SignedOut");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(server.connections(), 1, "a sign-out must not be reconnected");
}

#[test]
fn what_the_server_says_is_passed_on() {
    let _g = serial();
    let server = Server::modern();
    let cases = [
        (ERRINFO_IDLE_TIMEOUT, "RDP.Reason.IdleTimeout"),
        (ERRINFO_TAKEN_OVER, "RDP.Reason.TakenOver"),
        (ERRINFO_BY_ADMIN, "RDP.Reason.ByAdmin"),
        (ERRINFO_SERVER_SHUTDOWN, "RDP.Reason.ServerShutdown"),
        (ERRINFO_SERVER_REBOOT, "RDP.Reason.ServerReboot"),
    ];
    for (info, key) in cases {
        let mut t = Test::new();
        t.connect(&config(server.port()));
        assert!(t.wait_for_session(&server));
        assert!(server.end(info));
        t.expect_end(key);
        t.close();
    }
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(server.connections(), cases.len() as i32, "none of them is reconnected");
}

#[test]
fn a_refused_certificate_is_the_reason() {
    let _g = serial();
    let server = Server::modern();
    let mut t = Test::new();
    t.seen.0.lock().unwrap().refuse_certificate = true;
    t.connect(&config(server.port()));
    assert!(t.wait_for_end(20.), "the session did not end");
    let s = t.seen.0.lock().unwrap();
    assert_eq!(s.reason.as_deref(), Some("RDP.Reason.CertificateRejected"), "error: {:?}", s.error);
    assert_eq!(s.certificates_asked, 1, "asked once, not again for the same refusal");
    assert_eq!(s.connected, 0);
}

#[test]
fn a_dropped_connection_comes_back_by_itself() {
    let _g = serial();
    let server =
        Server::start(ts::RDPTestServerOptions { modern: true, hang_up_first_session: true, ..Default::default() });
    let mut t = Test::new();
    t.connect(&config(server.port()));
    assert!(t.wait_for_session(&server));
    let deadline = Instant::now() + Duration::from_secs(20);
    while server.activations() < 2 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(server.activations(), 2, "the session did not come back");
    assert!(server.wait_for_desktop(10.));
    {
        let s = t.seen.0.lock().unwrap();
        assert_eq!(s.reconnecting, [0, 1]);
        assert_eq!(s.ended, 0, "error: {:?}", s.error);
    }
    let tile = pattern(16, 16, 0x66);
    assert!(server.paint(0, 0, 16, 16, &tile));
    assert!(t.wait(10., |_| t.picture(&tile, 0, 0, 16, 16)), "no picture after the reconnect");
}

#[test]
fn a_computer_that_is_gone_is_given_up_on() {
    let _g = serial();
    // SAFETY: process-wide timing, restored below; the tests run one at a time.
    unsafe { ts::rdpprobe_shorten_reconnect_timing(20, 30000) };
    let server = Server::modern();
    let mut t = Test::new();
    t.connect(&config(server.port()));
    assert!(t.wait_for_session(&server));
    drop(server); // stops listening, then drops the session without a word
    assert!(t.wait_for_end(30.), "still reconnecting");
    let s = t.seen.0.lock().unwrap();
    assert_eq!(s.reconnecting, (0..=10).collect::<Vec<_>>());
    assert_eq!(s.reason.as_deref(), Some("RDP.Reason.Unreachable"), "{:?}", s.error);
    drop(s);
    unsafe { ts::rdpprobe_restore_reconnect_timing() };
}

#[test]
fn a_port_nothing_listens_on_is_unreachable() {
    let _g = serial();
    let port = {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        l.local_addr().unwrap().port()
    };
    let mut t = Test::new();
    t.connect(&config(port));
    t.expect_end("RDP.Reason.Unreachable");
}

#[test]
fn a_host_that_does_not_exist_is_not_found() {
    let _g = serial();
    let mut t = Test::new();
    t.connect(&Config { host: "no-such-host.invalid".into(), ..config(3389) });
    t.expect_end("RDP.Reason.HostNotFound");
}

/// The connection is taken, then nothing is ever said: closing the tab must not wait.
#[test]
fn a_server_that_never_answers_can_still_be_closed() {
    let _g = serial();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let mut t = Test::new();
    t.connect(&config(listener.local_addr().unwrap().port()));
    std::thread::sleep(Duration::from_millis(500));
    let asked = Instant::now();
    t.session().stop();
    assert!(t.wait_for_end(10.));
    assert!(asked.elapsed() < Duration::from_secs(2), "closing a tab must not wait for the server");
    assert_eq!(t.seen.0.lock().unwrap().reason, None);
    // Dropping the session must not block either: the engine is freed elsewhere.
    let s = t.session.take().unwrap();
    let dropped = Instant::now();
    drop(s);
    assert!(dropped.elapsed() < Duration::from_millis(500));
}

/// The certificate probe: the name a server puts on its certificate, read without logging
/// on. The test server makes itself a self-signed certificate for "localhost" when the test
/// run starts, so that name comes off the live handshake, not out of a fixture.
#[test]
fn the_certificate_says_what_the_computer_is_called() {
    let _g = serial();
    let server = Server::modern();
    let name = ony_rdp::probe::certificate_name("127.0.0.1", server.port(), Duration::from_secs(20));
    assert_eq!(name.as_deref(), Some("localhost"));
    // Refused as soon as it was read, so the session never reached an account: the server
    // was asked for no logon at all.
    let mut logon: ts::RDPTestLogon = unsafe { std::mem::zeroed() };
    assert!(!unsafe { ts::rdptest_logon(server.0, &mut logon) }, "a logon was sent to get a certificate");
}

/// Nothing listening, or something that is not an RDP server: no name, and no waiting
/// around for one.
#[test]
fn a_port_with_no_rdp_server_on_it_has_no_certificate() {
    let _g = serial();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    let port = listener.local_addr().unwrap().port();
    // A listener that answers the connection and then says nothing at all.
    let name = ony_rdp::probe::certificate_name("127.0.0.1", port, Duration::from_secs(3));
    assert_eq!(name, None);
    drop(listener);
    assert_eq!(ony_rdp::probe::certificate_name("127.0.0.1", port, Duration::from_secs(3)), None);
}
