// SPDX-License-Identifier: GPL-2.0-or-later
// Ony — after mRemoteNXT's Tests/EngineTests/VNCEngineTests.m
// mRemoteNXT — Copyright (c) 2026 Razvan Cremenescu

//! The VNC engine (`VNCCore.c` over LibVNCClient, behind `ony_vnc::Session`) against
//! `FakeVNCServer.c`. Each test plays one server step by step and checks both ends: what the
//! server received, and what the session said through its handler.

#![cfg(any(target_os = "macos", target_os = "linux", windows))]

use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ony_engines_sys::vnc::fake::*;
use ony_vnc::{Auth, Config, Event, Handler, Session};

/// What a connection sends when Hextile is chosen (`ony_core::vnc::Encoding::libvnc_list`).
const ENCODINGS: &str = "hextile copyrect tight zrle zlib corre rre raw";

// MARK: - What the session says

#[derive(Default, Clone)]
struct Seen {
    connected: u32,
    width: u32,
    height: u32,
    desktop_name: String,
    server_is_mac: bool,
    frames: u32,
    cursor: Option<(Vec<u8>, u32, u32, u32, u32)>,
    clipboard: Vec<String>,
    ended: u32,
    error: Option<String>,
    reason: Option<String>,
}

#[derive(Default)]
struct Recorder {
    seen: Mutex<Seen>,
}

impl Handler for Recorder {
    fn event(&self, event: Event) {
        let mut s = self.seen.lock().unwrap();
        match event {
            Event::Connected { width, height, desktop_name, server_is_mac } => {
                s.connected += 1;
                s.width = width;
                s.height = height;
                s.desktop_name = desktop_name;
                s.server_is_mac = server_is_mac;
            }
            Event::Frame => s.frames += 1,
            Event::Cursor { bgra, width, height, hot_x, hot_y } => s.cursor = Some((bgra, width, height, hot_x, hot_y)),
            Event::Clipboard(text) => s.clipboard.push(text),
            Event::Disconnected { error, reason } => {
                s.ended += 1;
                s.error = error;
                s.reason = reason;
            }
        }
    }
}

// MARK: - The server's side

/// The server inside a scenario.
struct Server(*mut FakeVNC);

impl Server {
    fn send(&self, bytes: &[u8]) -> bool {
        // SAFETY: the scenario runs while the server lives; the bytes are read during the call.
        unsafe { fakevnc_send(self.0, bytes.as_ptr().cast(), bytes.len()) }
    }
    fn recv(&self, n: usize) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; n];
        // SAFETY: as above; `buf` holds `n` bytes.
        unsafe { fakevnc_recv(self.0, buf.as_mut_ptr().cast(), n) }.then_some(buf)
    }
    fn wait_for_close(&self, seconds: f64) -> i64 {
        // SAFETY: as above.
        unsafe { fakevnc_wait_for_close(self.0, seconds) as i64 }
    }
    fn close_client(&self) {
        // SAFETY: as above.
        unsafe { fakevnc_close_client(self.0) }
    }
    /// Sends the server's version and returns the client's.
    fn version(&self, server: &str) -> Option<String> {
        let server = CString::new(server).unwrap();
        let mut client = [0 as c_char; 13];
        // SAFETY: as above; `client` holds the 12 bytes and the NUL the call writes.
        let ok = unsafe { fakevnc_version(self.0, server.as_ptr(), client.as_mut_ptr()) };
        // SAFETY: NUL-terminated by the call.
        ok.then(|| unsafe { CStr::from_ptr(client.as_ptr()) }.to_string_lossy().into_owned())
    }
    /// Offers the security types; the one the client picked.
    fn offer(&self, types: &[u8]) -> Option<u8> {
        let mut chosen = 0u8;
        // SAFETY: as above.
        unsafe { fakevnc_offer(self.0, types.as_ptr(), types.len() as i32, &mut chosen) }.then_some(chosen)
    }
    fn refuse(&self, reason: &str) -> bool {
        let reason = CString::new(reason).unwrap();
        // SAFETY: as above.
        unsafe { fakevnc_refuse(self.0, reason.as_ptr()) }
    }
    fn security_result(&self, ok: bool, reason: Option<&str>) -> bool {
        let reason = reason.map(|r| CString::new(r).unwrap());
        // SAFETY: as above.
        unsafe { fakevnc_security_result(self.0, ok, reason.as_ref().map_or(std::ptr::null(), |r| r.as_ptr())) }
    }
    /// Reads ClientInit and sends ServerInit; the client's shared flag.
    fn init(&self, width: i32, height: i32, name: &str) -> Option<u8> {
        let name = CString::new(name).unwrap();
        let mut shared = 0u8;
        // SAFETY: as above.
        unsafe { fakevnc_init(self.0, width, height, name.as_ptr(), &mut shared) }.then_some(shared)
    }
    fn next(&self) -> Option<FakeVNCMessage> {
        let mut m = FakeVNCMessage::default();
        // SAFETY: as above.
        unsafe { fakevnc_next(self.0, &mut m) }.then_some(m)
    }
    fn next_of_type(&self, kind: i32) -> Option<FakeVNCMessage> {
        let mut m = FakeVNCMessage::default();
        // SAFETY: as above.
        unsafe { fakevnc_next_of_type(self.0, kind, &mut m) }.then_some(m)
    }
    fn send_raw(&self, x: i32, y: i32, w: i32, h: i32, rgb: &[u32]) -> bool {
        assert_eq!(rgb.len(), (w * h) as usize);
        // SAFETY: as above; `rgb` holds w*h pixels.
        unsafe { fakevnc_send_raw(self.0, x, y, w, h, rgb.as_ptr()) }
    }
    fn send_cursor(&self, hot_x: i32, hot_y: i32, w: i32, h: i32, rgb: &[u32], mask: &[u8]) -> bool {
        // SAFETY: as above; the pixels and the mask are the sizes the call reads.
        unsafe { fakevnc_send_cursor(self.0, hot_x, hot_y, w, h, rgb.as_ptr(), mask.as_ptr()) }
    }
    fn send_cut_text(&self, bytes: &[u8]) -> bool {
        // SAFETY: as above.
        unsafe { fakevnc_send_cut_text(self.0, bytes.as_ptr().cast(), bytes.len()) }
    }

    /// The opening most tests share: the given version, no logon, a desktop of w x h, then
    /// the three messages a client sends before anything else, which must come in this order:
    /// SetPixelFormat, SetEncodings, FramebufferUpdateRequest.
    fn open_session(&self, version: &str, w: i32, h: i32, name: &str) -> Option<[FakeVNCMessage; 3]> {
        self.version(version)?;
        (self.offer(&[1])? == 1).then_some(())?;
        self.security_result(true, None).then_some(())?;
        self.init(w, h, name)?;
        let messages = [self.next()?, self.next()?, self.next()?];
        let kinds = messages.map(|m| m.kind);
        (kinds == [FAKEVNC_SET_PIXEL_FORMAT, FAKEVNC_SET_ENCODINGS, FAKEVNC_UPDATE_REQUEST]).then_some(messages)
    }
}

type Scenario = Box<dyn FnOnce(&Server) + Send>;

unsafe extern "C" fn run_scenario(server: *mut FakeVNC, ctx: *mut c_void) {
    let slot = &*(ctx as *const Mutex<Option<Scenario>>);
    let scenario = slot.lock().unwrap().take();
    if let Some(scenario) = scenario {
        let server = Server(server);
        // A failed assertion in a scenario must not unwind into C; the test sees what it left.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| scenario(&server)));
    }
}

// MARK: - A test: a server, a session and what it said

struct Test {
    seen: Arc<Recorder>,
    server: *mut FakeVNC,
    scenario: Option<Box<Mutex<Option<Scenario>>>>,
    session: Option<Session>,
}

impl Test {
    fn new() -> Test {
        Test { seen: Arc::new(Recorder::default()), server: std::ptr::null_mut(), scenario: None, session: None }
    }

    /// Starts the server, which plays `scenario` once the client is in.
    fn serve(&mut self, scenario: impl FnOnce(&Server) + Send + 'static) {
        let slot: Box<Mutex<Option<Scenario>>> = Box::new(Mutex::new(Some(Box::new(scenario))));
        let ctx = &*slot as *const Mutex<Option<Scenario>> as *mut c_void;
        self.scenario = Some(slot);
        // SAFETY: the slot lives in `self` until the server is freed.
        self.server = unsafe { fakevnc_start(run_scenario, ctx) };
        assert!(!self.server.is_null(), "the test server did not start");
    }

    fn port(&self) -> u16 {
        // SAFETY: a live server.
        if self.server.is_null() {
            5900
        } else {
            unsafe { fakevnc_port(self.server) as u16 }
        }
    }

    fn connect(&mut self, adjust: impl FnOnce(&mut Config)) {
        let mut config =
            Config { host: "127.0.0.1".into(), port: self.port(), encodings: ENCODINGS.into(), ..Config::default() };
        adjust(&mut config);
        self.session = Some(Session::start(&config, self.seen.clone()).expect("the session did not start"));
    }

    fn session(&self) -> &Session {
        self.session.as_ref().unwrap()
    }

    fn seen(&self) -> Seen {
        self.seen.seen.lock().unwrap().clone()
    }

    fn wait_until(&self, seconds: f64, mut condition: impl FnMut(&Seen) -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs_f64(seconds);
        loop {
            if condition(&self.seen.seen.lock().unwrap()) {
                return true;
            }
            if Instant::now() > deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Until the session is up or has ended; true = up.
    fn wait_for_connected(&self) -> bool {
        self.wait_until(20.0, |s| s.connected > 0 || s.ended > 0);
        let s = self.seen();
        if s.connected == 0 {
            eprintln!("not connected: {:?} ({:?})", s.reason, s.error);
        }
        s.connected > 0
    }

    fn wait_for_end(&self, seconds: f64) -> bool {
        self.wait_until(seconds, |s| s.ended > 0)
    }

    /// The connection ends without being asked to, for `reason`.
    fn expect_end(&self, reason: &str, error_containing: Option<&str>) {
        assert!(self.wait_for_end(20.0), "the connection did not end");
        let s = self.seen();
        assert_eq!(s.reason.as_deref(), Some(reason), "error: {:?}", s.error);
        if let Some(text) = error_containing {
            assert!(s.error.as_deref().unwrap_or("").contains(text), "error: {:?}", s.error);
        }
    }

    /// Closes the session as a tab's close does, and checks it ended as one.
    fn close_cleanly(&self) {
        self.session().stop();
        assert!(self.wait_for_end(10.0));
        let s = self.seen();
        assert_eq!(s.error, None);
        assert_eq!(s.reason, None);
    }

    /// Waits for the scenario to return.
    fn server_done(&self, seconds: f64) -> bool {
        // SAFETY: a live server.
        unsafe { fakevnc_wait(self.server, seconds) }
    }

    /// Whether the newest picture shows `rgb` (0xRRGGBB, w*h of them, top row first).
    fn picture_is(&self, w: u32, h: u32, rgb: &[u32]) -> bool {
        self.session().frames().with(|f| {
            if f.width != w || f.height != h || f.bgrx.len() < (f.stride * h) as usize {
                return false;
            }
            (0..h).all(|y| {
                (0..w).all(|x| {
                    let p = &f.bgrx[(y * f.stride + x * 4) as usize..];
                    let c = rgb[(y * w + x) as usize];
                    p[0] == (c & 0xFF) as u8 && p[1] == (c >> 8 & 0xFF) as u8 && p[2] == (c >> 16 & 0xFF) as u8
                })
            })
        })
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        if let Some(session) = self.session.take() {
            session.stop();
            let ended = self.wait_for_end(10.0);
            drop(session);
            if !std::thread::panicking() {
                assert!(ended, "the connection never ended");
                std::thread::sleep(Duration::from_millis(50));
                assert_eq!(self.seen().ended, 1, "Disconnected must come exactly once");
            }
        }
        if !self.server.is_null() {
            // SAFETY: started by `serve`, freed once; the scenario's slot outlives it.
            unsafe { fakevnc_free(self.server) };
        }
    }
}

/// What a scenario found out, for the test to check afterwards.
fn shared<T: Default + Send + 'static>() -> Arc<Mutex<T>> {
    Arc::new(Mutex::new(T::default()))
}

fn has_encoding(m: &FakeVNCMessage, encoding: i32) -> bool {
    m.encodings[..m.encoding_count as usize].contains(&encoding)
}

/// A port on 127.0.0.1 that nothing listens on: the system hands one out, and it is let go.
fn closed_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

/// A C string field of a fixed size, up to its NUL.
fn c_field(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

// MARK: - Logon arithmetic, the servers' halves

mod logon {
    use aes::cipher::{BlockDecrypt, BlockDecryptMut, BlockEncrypt, KeyInit, KeyIvInit};
    use md5::{Digest, Md5};
    use num_bigint::BigUint;

    /// VNC's DES key: each byte's bits in reverse order.
    pub fn reverse_bits(key: [u8; 8]) -> [u8; 8] {
        key.map(u8::reverse_bits)
    }

    /// The answer a server expects to its challenge (RFC 6143, 7.2.2): the challenge
    /// encrypted with DES, keyed by the password cut or padded to eight bytes.
    pub fn vnc_response(password: &str, challenge: &[u8; 16]) -> Vec<u8> {
        let mut padded = [0u8; 8];
        let p = password.as_bytes();
        padded[..p.len().min(8)].copy_from_slice(&p[..p.len().min(8)]);
        let des = des::Des::new(&reverse_bits(padded).into());
        let mut out = challenge.to_vec();
        for block in out.chunks_mut(8) {
            des.encrypt_block(block.into());
        }
        out
    }

    pub fn powmod64(base: u64, mut e: u64, m: u64) -> u64 {
        let m = m as u128;
        let mut r = 1 % m;
        let mut b = base as u128 % m;
        while e > 0 {
            if e & 1 == 1 {
                r = r * b % m;
            }
            b = b * b % m;
            e >>= 1;
        }
        r as u64
    }

    /// UltraVNC MS-Logon II's encryption undone: DES in CBC mode, with the shared key as the
    /// IV and the same key, bits reversed, as the DES key.
    pub fn mslogon_decrypt(key: [u8; 8], data: &[u8]) -> Vec<u8> {
        let mut out = data.to_vec();
        let mut cbc = cbc::Decryptor::<des::Des>::new(&reverse_bits(key).into(), &key.into());
        for block in out.chunks_mut(8) {
            cbc.decrypt_block_mut(block.into());
        }
        out
    }

    /// RFC 2409's 1024-bit prime (Oakley group 2), which Apple's logon uses.
    const RFC2409_PRIME_1024: &str = concat!(
        "FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74",
        "020BBEA63B139B22514A08798E3404DDEF9519B3CD3A431B302B0A6DF25F1437",
        "4FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED",
        "EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE65381FFFFFFFFFFFFFFFF",
    );

    /// Apple Remote Desktop's logon (security type 30), the server's half: Diffie-Hellman on
    /// RFC 2409's group, the shared secret's MD5 as an AES-128 key, the account sent as 128
    /// bytes encrypted with it in ECB mode.
    pub struct Ard {
        prime: BigUint,
        secret: BigUint,
    }

    fn padded(n: &BigUint, size: usize) -> Vec<u8> {
        let bytes = n.to_bytes_be();
        let mut out = vec![0u8; size - bytes.len()];
        out.extend(bytes);
        out
    }

    impl Ard {
        pub fn new() -> Ard {
            // A fixed 512-bit exponent with its top bit set, as BN_rand(512, TOP_ONE) makes.
            let mut secret = [0x5Au8; 64];
            secret[0] |= 0x80;
            Ard {
                prime: BigUint::parse_bytes(RFC2409_PRIME_1024.as_bytes(), 16).unwrap(),
                secret: BigUint::from_bytes_be(&secret),
            }
        }

        /// The message the server opens with: generator 2, key length 128, prime, its key.
        pub fn keys_message(&self) -> Vec<u8> {
            let public = BigUint::from(2u32).modpow(&self.secret, &self.prime);
            let mut msg = vec![0, 2, 0, 128];
            msg.extend(padded(&self.prime, 128));
            msg.extend(padded(&public, 128));
            msg
        }

        /// The account from the client's 128 encrypted bytes and its public key.
        pub fn account(&self, cipher: &[u8], theirs: &[u8]) -> (String, String) {
            let shared = BigUint::from_bytes_be(theirs).modpow(&self.secret, &self.prime);
            let key = Md5::digest(padded(&shared, 128));
            let aes = aes::Aes128::new(&key);
            let mut plain = cipher.to_vec();
            for block in plain.chunks_mut(16) {
                aes.decrypt_block(block.into());
            }
            (super::c_field(&plain[..64]), super::c_field(&plain[64..]))
        }
    }
}

/// A colour as an 8-bit desktop shows it: the server cuts it to BGR233 (3 bits of red and
/// green, 2 of blue, rounded), and the engine widens each back to 0-255.
fn bgr233_round_trip(rgb: u32) -> u32 {
    let r = ((rgb >> 16 & 0xFF) * 7 + 127) / 255;
    let g = ((rgb >> 8 & 0xFF) * 7 + 127) / 255;
    let b = ((rgb & 0xFF) * 3 + 127) / 255;
    (r * 255 / 7) << 16 | (g * 255 / 7) << 8 | (b * 255 / 3)
}

fn put_be64(v: u64) -> [u8; 8] {
    v.to_be_bytes()
}

fn get_be64(b: &[u8]) -> u64 {
    u64::from_be_bytes(b[..8].try_into().unwrap())
}

// MARK: - Logons

#[test]
fn no_logon_shows_the_desktop() {
    const W: i32 = 64;
    const H: i32 = 48;
    let pattern: Vec<u32> =
        (0..H).flat_map(|y| (0..W).map(move |x| (x as u32 * 4) << 16 | (y as u32 * 5) << 8 | 0x80)).collect();
    let found = shared::<Option<(String, u8, [FakeVNCMessage; 3])>>();
    let mut t = Test::new();
    let (p, f) = (pattern.clone(), found.clone());
    t.serve(move |s| {
        let Some(version) = s.version("RFB 003.008\n") else { return };
        if s.offer(&[1]) != Some(1) || !s.security_result(true, None) {
            return;
        }
        let Some(shared) = s.init(W, H, "Test desktop") else { return };
        let (Some(a), Some(b), Some(c)) = (s.next(), s.next(), s.next()) else { return };
        *f.lock().unwrap() = Some((version, shared, [a, b, c]));
        if s.send_raw(0, 0, W, H, &p) {
            s.wait_for_close(30.0);
        }
    });
    t.connect(|_| {});
    assert!(t.wait_for_connected());
    assert!(
        t.wait_until(10.0, |s| s.frames > 0) && {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !t.picture_is(W as u32, H as u32, &pattern) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            t.picture_is(W as u32, H as u32, &pattern)
        },
        "the desktop never showed what the server sent"
    );
    let s = t.seen();
    assert_eq!((s.width, s.height), (W as u32, H as u32));
    assert_eq!(s.desktop_name, "Test desktop");
    assert!(!s.server_is_mac);
    t.close_cleanly();
    assert!(t.server_done(10.0));

    let (version, shared, [format, encodings, request]) = found.lock().unwrap().take().expect("the scenario ran");
    assert_eq!(version, "RFB 003.008\n");
    assert_eq!(shared, 1);
    let f = format.format;
    assert_eq!((f.bits_per_pixel, f.depth, f.big_endian, f.true_colour), (32, 24, 0, 1));
    assert_eq!((f.red_max, f.green_max, f.blue_max), (255, 255, 255));
    // B G R X in memory: what the display takes without converting.
    assert_eq!((f.red_shift, f.green_shift, f.blue_shift), (16, 8, 0));
    assert!(encodings.encoding_count > 2);
    assert_eq!(encodings.encodings[0], 5, "the chosen encoding first (Hextile)");
    assert_eq!(encodings.encodings[1], 1, "CopyRect next");
    assert!(has_encoding(&encodings, -239), "the pointer's shape is asked for (RichCursor)");
    assert!(!request.incremental, "the first picture is asked for whole");
    assert_eq!((request.x, request.y, request.w, request.h), (0, 0, W as u16, H as u16));
}

#[test]
fn the_password_answers_the_challenge_with_des() {
    const CHALLENGE: [u8; 16] =
        [0x6b, 0x0e, 0x91, 0x2a, 0xc4, 0x57, 0x13, 0xfe, 0x80, 0x3d, 0x22, 0x9c, 0x41, 0xa7, 0x05, 0xd8];
    let found = shared::<Option<(u8, Vec<u8>)>>();
    let mut t = Test::new();
    let f = found.clone();
    t.serve(move |s| {
        if s.version("RFB 003.008\n").is_none() {
            return;
        }
        let Some(chosen) = s.offer(&[2]) else { return };
        if !s.send(&CHALLENGE) {
            return;
        }
        let Some(response) = s.recv(16) else { return };
        *f.lock().unwrap() = Some((chosen, response));
        if s.security_result(true, None) && s.init(32, 32, "Password").is_some() {
            s.wait_for_close(30.0);
        }
    });
    t.connect(|c| c.password = "secret12345".into());
    assert!(t.wait_for_connected());
    t.close_cleanly();
    assert!(t.server_done(10.0));
    let (chosen, response) = found.lock().unwrap().take().expect("the scenario ran");
    assert_eq!(chosen, 2);
    // Only the first eight characters count, as with every VNC server.
    assert_eq!(response, logon::vnc_response("secret12", &CHALLENGE));
}

#[test]
fn an_old_server_with_a_password() {
    const CHALLENGE: [u8; 16] =
        [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0xfe, 0xdc, 0xba, 0x98, 0x76, 0x54, 0x32, 0x10];
    let found = shared::<Option<(String, Vec<u8>)>>();
    let mut t = Test::new();
    let f = found.clone();
    t.serve(move |s| {
        let Some(version) = s.version("RFB 003.003\n") else { return };
        // RFB 3.3: the server names the logon itself.
        if !s.send(&2u32.to_be_bytes()) || !s.send(&CHALLENGE) {
            return;
        }
        let Some(response) = s.recv(16) else { return };
        *f.lock().unwrap() = Some((version, response));
        if s.security_result(true, None) && s.init(32, 32, "Old").is_some() {
            s.wait_for_close(30.0);
        }
    });
    t.connect(|c| c.password = "oldpass".into());
    assert!(t.wait_for_connected());
    t.close_cleanly();
    assert!(t.server_done(10.0));
    let (version, response) = found.lock().unwrap().take().expect("the scenario ran");
    assert_eq!(version, "RFB 003.003\n");
    assert_eq!(response, logon::vnc_response("oldpass", &CHALLENGE));
}

#[test]
fn a_wrong_password_shows_the_servers_reason() {
    let mut t = Test::new();
    t.serve(|s| {
        if s.version("RFB 003.008\n").is_none() || s.offer(&[2]).is_none() || !s.send(&[0; 16]) {
            return;
        }
        if s.recv(16).is_some() {
            s.security_result(false, Some("Authentication failed for this desktop"));
            s.wait_for_close(10.0);
        }
    });
    t.connect(|c| c.password = "wrong".into());
    t.expect_end("VNC.Reason.LogonFailed", Some("Authentication failed for this desktop"));
    assert_eq!(t.seen().connected, 0);
}

#[test]
fn a_missing_password_answers_nothing() {
    let sent = Arc::new(Mutex::new(-2i64));
    let mut t = Test::new();
    let n = sent.clone();
    t.serve(move |s| {
        if s.version("RFB 003.008\n").is_none() || s.offer(&[2]).is_none() || !s.send(&[0; 16]) {
            return;
        }
        *n.lock().unwrap() = s.wait_for_close(10.0);
    });
    t.connect(|_| {});
    t.expect_end("VNC.Reason.NoPassword", None);
    assert!(t.server_done(10.0));
    assert_eq!(*sent.lock().unwrap(), 0);
}

#[test]
fn a_refusal_shows_the_servers_reason() {
    let mut t = Test::new();
    t.serve(|s| {
        if s.version("RFB 003.008\n").is_some() && s.refuse("Too many security failures") {
            s.wait_for_close(10.0);
        }
    });
    t.connect(|_| {});
    t.expect_end("VNC.Reason.ServerRefused", Some("Too many security failures"));
}

fn windows_account(c: &mut Config) {
    c.auth = Auth::Windows;
    c.username = "tester".into();
    c.password = "pa55word".into();
}

#[test]
fn a_windows_logon_needs_ms_logon_on_the_server() {
    let chose = Arc::new(Mutex::new(true));
    let mut t = Test::new();
    let c = chose.clone();
    t.serve(move |s| {
        if s.version("RFB 003.008\n").is_some() {
            *c.lock().unwrap() = s.offer(&[2]).is_some();
        }
    });
    t.connect(windows_account);
    t.expect_end("VNC.Reason.NoCommonLogon", None);
    assert!(t.server_done(10.0));
    assert!(!*chose.lock().unwrap(), "a Windows logon must not fall back to the VNC password");
}

#[test]
fn a_windows_logon_picks_ms_logon_ii() {
    let chosen = Arc::new(Mutex::new(0u8));
    let mut t = Test::new();
    let c = chosen.clone();
    t.serve(move |s| {
        if s.version("RFB 003.008\n").is_some() {
            *c.lock().unwrap() = s.offer(&[2, 113]).unwrap_or(0);
        }
    });
    t.connect(windows_account);
    assert!(t.server_done(10.0));
    assert_eq!(*chosen.lock().unwrap(), 113);
}

/// The whole UltraVNC MS-Logon II exchange, the server's arithmetic done with 64-bit
/// integers. The modulus is the largest 64-bit prime, so sums inside the client's arithmetic
/// go past 64 bits. (LibVNCClient used OpenSSL's Diffie-Hellman here, which OpenSSL 3
/// refuses for a modulus under 512 bits: the logon failed before the account was sent.)
#[test]
fn ms_logon_ii_sends_the_account_encrypted() {
    const GEN: u64 = 5;
    const MOD: u64 = 0xFFFF_FFFF_FFFF_FFC5;
    const SECRET: u64 = 0x2F6A_93C1_5D7E_0B48;
    let found = shared::<Option<(String, String, u64)>>();
    let mut t = Test::new();
    let f = found.clone();
    t.serve(move |s| {
        if s.version("RFB 003.008\n").is_none() || s.offer(&[113]).is_none() {
            return;
        }
        let mut numbers = Vec::new();
        numbers.extend(put_be64(GEN));
        numbers.extend(put_be64(MOD));
        numbers.extend(put_be64(logon::powmod64(GEN, SECRET, MOD)));
        if !s.send(&numbers) {
            return;
        }
        let (Some(public), Some(name), Some(pass)) = (s.recv(8), s.recv(256), s.recv(64)) else { return };
        let key = put_be64(logon::powmod64(get_be64(&public), SECRET, MOD));
        let user = c_field(&logon::mslogon_decrypt(key, &name));
        let password = c_field(&logon::mslogon_decrypt(key, &pass));
        *f.lock().unwrap() = Some((user, password, get_be64(&public)));
        if s.security_result(true, None) && s.init(32, 32, "UltraVNC").is_some() {
            s.wait_for_close(30.0);
        }
    });
    t.connect(windows_account);
    let up = t.wait_for_connected();
    if up {
        t.close_cleanly();
    }
    assert!(t.server_done(10.0));
    let s = t.seen();
    assert!(up, "MS-Logon II did not log on: {:?} ({:?})", s.reason, s.error);
    let (user, password, client_half) = found.lock().unwrap().take().expect("the scenario ran");
    assert_eq!(user, "tester");
    assert_eq!(password, "pa55word");
    assert!(client_half > 1, "the client's secret exponent came out as 0");
    assert!(client_half < MOD);
}

/// A modulus of 0 or 1 makes the exchange meaningless (0 would divide by zero): the client
/// stops there, before the account goes out.
#[test]
fn ms_logon_ii_refuses_a_modulus_below_two() {
    let sent_account = Arc::new(Mutex::new(false));
    let mut t = Test::new();
    let a = sent_account.clone();
    t.serve(move |s| {
        if s.version("RFB 003.008\n").is_none() || s.offer(&[113]).is_none() {
            return;
        }
        let mut numbers = Vec::new();
        numbers.extend(put_be64(5));
        numbers.extend(put_be64(0)); // the modulus
        numbers.extend(put_be64(3));
        if s.send(&numbers) {
            *a.lock().unwrap() = s.recv(8).is_some();
        }
    });
    t.connect(windows_account);
    assert!(t.wait_for_end(10.0));
    assert!(t.server_done(10.0));
    assert!(!*sent_account.lock().unwrap());
    assert_eq!(t.seen().connected, 0);
}

#[test]
fn a_mac_without_an_account_name_needs_one() {
    let found = shared::<Option<(String, bool)>>();
    let mut t = Test::new();
    let f = found.clone();
    t.serve(move |s| {
        let Some(version) = s.version("RFB 003.889\n") else { return };
        let chose = s.offer(&[30]).is_some();
        *f.lock().unwrap() = Some((version, chose));
    });
    t.connect(|c| c.password = "s3cret".into());
    t.expect_end("VNC.Reason.MacNeedsUser", None);
    assert!(t.server_done(10.0));
    let (version, chose) = found.lock().unwrap().take().expect("the scenario ran");
    // Apple's 3.889 is answered with the newest version LibVNCClient speaks.
    assert_eq!(version, "RFB 003.008\n");
    assert!(!chose);
}

#[test]
fn the_apple_logon_sends_the_account_encrypted() {
    let found = shared::<Option<(String, String)>>();
    let mut t = Test::new();
    let f = found.clone();
    t.serve(move |s| {
        // Version 3.8, so that only the logon can tell the engine the server is a Mac.
        if s.version("RFB 003.008\n").is_none() || s.offer(&[30]) != Some(30) {
            return;
        }
        let ard = logon::Ard::new();
        if !s.send(&ard.keys_message()) {
            return;
        }
        let (Some(cipher), Some(theirs)) = (s.recv(128), s.recv(128)) else { return };
        *f.lock().unwrap() = Some(ard.account(&cipher, &theirs));
        if s.security_result(true, None) && s.init(32, 32, "Mac").is_some() {
            s.wait_for_close(30.0);
        }
    });
    t.connect(|c| {
        c.username = "admin".into();
        c.password = "s3cret".into();
    });
    assert!(t.wait_for_connected());
    assert!(t.seen().server_is_mac);
    t.close_cleanly();
    assert!(t.server_done(10.0));
    assert_eq!(found.lock().unwrap().take(), Some(("admin".into(), "s3cret".into())));
}

#[test]
fn the_apple_logon_without_a_password_answers_nothing() {
    let sent = Arc::new(Mutex::new(-2i64));
    let mut t = Test::new();
    let n = sent.clone();
    t.serve(move |s| {
        if s.version("RFB 003.008\n").is_none() || s.offer(&[30]).is_none() {
            return;
        }
        if s.send(&logon::Ard::new().keys_message()) {
            *n.lock().unwrap() = s.wait_for_close(10.0);
        }
    });
    t.connect(|c| c.username = "admin".into());
    t.expect_end("VNC.Reason.NoPassword", None);
    assert!(t.server_done(10.0));
    assert_eq!(*sent.lock().unwrap(), 0);
}

#[test]
fn a_mac_is_told_from_its_protocol_version() {
    let mut t = Test::new();
    t.serve(|s| {
        if s.open_session("RFB 003.889\n", 32, 32, "Mac").is_some() {
            s.wait_for_close(30.0);
        }
    });
    t.connect(|_| {});
    assert!(t.wait_for_connected());
    assert!(t.seen().server_is_mac);
    t.close_cleanly();
}

#[test]
fn vencrypt_without_tls_keeps_the_account() {
    let found = shared::<Option<(u8, u32, i64)>>();
    let mut t = Test::new();
    let f = found.clone();
    t.serve(move |s| {
        if s.version("RFB 003.008\n").is_none() {
            return;
        }
        let Some(chosen) = s.offer(&[19]) else { return };
        // VeNCrypt 0.2, accepted; one subtype offered: Plain (256), the account in clear.
        if !s.send(&[0, 2]) || s.recv(2).is_none() || !s.send(&[0]) {
            return;
        }
        if !s.send(&[1]) || !s.send(&256u32.to_be_bytes()) {
            return;
        }
        let Some(picked) = s.recv(4) else { return };
        let subtype = u32::from_be_bytes(picked[..4].try_into().unwrap());
        let after = s.wait_for_close(10.0);
        *f.lock().unwrap() = Some((chosen, subtype, after));
    });
    t.connect(|c| {
        c.username = "user".into();
        c.password = "pa55word".into();
    });
    t.expect_end("VNC.Reason.PlainRefused", None);
    assert!(t.server_done(10.0));
    let (chosen, subtype, after) = found.lock().unwrap().take().expect("the scenario ran");
    assert_eq!(chosen, 19);
    assert_eq!(subtype, 256, "VeNCrypt Plain, the account in clear text");
    assert_eq!(after, 0, "the account must not go out unencrypted");
}

// MARK: - Ways a connection fails or ends

#[test]
fn a_web_server_is_not_a_vnc_server() {
    let mut t = Test::new();
    t.serve(|s| {
        if s.send(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n") {
            s.wait_for_close(10.0);
        }
    });
    t.connect(|_| {});
    t.expect_end("VNC.Reason.NotVNC", None);
}

#[test]
fn a_closed_port_is_unreachable() {
    let port = closed_port();
    let mut t = Test::new();
    t.connect(|c| c.port = port);
    t.expect_end("VNC.Reason.Unreachable", None);
    assert!(!t.seen().error.unwrap_or_default().is_empty());
}

#[test]
fn an_unknown_host_is_not_found() {
    let mut t = Test::new();
    // .invalid never resolves (RFC 6761).
    t.connect(|c| c.host = "no-such-host.invalid".into());
    t.expect_end("VNC.Reason.HostNotFound", Some("getaddrinfo"));
}

#[test]
fn a_desktop_too_large_is_refused() {
    let mut t = Test::new();
    t.serve(|s| {
        if s.version("RFB 003.008\n").is_some()
            && s.offer(&[1]).is_some()
            && s.security_result(true, None)
            && s.init(20000, 100, "Huge").is_some()
        {
            s.wait_for_close(10.0);
        }
    });
    t.connect(|_| {});
    t.expect_end("VNC.Reason.HandshakeFailed", Some("20000x100"));
    assert_eq!(t.seen().connected, 0);
}

#[test]
fn stopping_while_the_server_says_nothing() {
    let (accepted, wait) = mpsc::channel::<()>();
    let accepted = Mutex::new(accepted);
    let mut t = Test::new();
    t.serve(move |s| {
        let _ = accepted.lock().unwrap().send(());
        s.wait_for_close(30.0);
    });
    t.connect(|_| {});
    assert!(wait.recv_timeout(Duration::from_secs(10)).is_ok());
    std::thread::sleep(Duration::from_millis(300)); // the client now waits for the version
    let asked = Instant::now();
    t.session().stop();
    assert!(t.wait_for_end(5.0));
    assert!(asked.elapsed() < Duration::from_secs(2), "closing a tab must not wait for the server");
    let s = t.seen();
    assert_eq!((s.error, s.reason), (None, None));
}

#[test]
fn the_server_hanging_up_is_connection_lost() {
    let mut t = Test::new();
    t.serve(|s| {
        if s.open_session("RFB 003.008\n", 32, 32, "Short").is_some() {
            s.close_client();
        }
    });
    t.connect(|_| {});
    assert!(t.wait_for_connected());
    t.expect_end("VNC.Reason.ConnectionLost", None);
}

// MARK: - Input, clipboard, pictures

#[test]
fn keys_and_clicks_reach_the_server_in_order() {
    let seen = shared::<Vec<String>>();
    let (collected, wait) = mpsc::channel::<()>();
    let collected = Mutex::new(collected);
    let mut t = Test::new();
    let seen_by_server = seen.clone();
    t.serve(move |s| {
        if s.open_session("RFB 003.008\n", 32, 32, "Input").is_none() {
            return;
        }
        while seen_by_server.lock().unwrap().len() < 8 {
            let Some(m) = s.next() else { break };
            let line = match m.kind {
                FAKEVNC_KEY => format!("key {:x} {}", m.key, if m.down { "down" } else { "up" }),
                FAKEVNC_POINTER => format!("pointer {},{} {}", m.px, m.py, m.mask),
                _ => continue,
            };
            seen_by_server.lock().unwrap().push(line);
        }
        let _ = collected.lock().unwrap().send(());
        s.wait_for_close(30.0);
    });
    t.connect(|_| {});
    assert!(t.wait_for_connected());
    let session = t.session();
    session.key(0x61, true); // a
    session.key(0x61, false);
    session.pointer(10, 20, ony_vnc::buttons::LEFT);
    session.pointer(10, 20, 0);
    session.pointer(10, 20, ony_vnc::buttons::WHEEL_UP);
    session.pointer(10, 20, 0);
    session.key(0xFF0D, true); // Return
    session.key(0xFF0D, false);
    assert!(wait.recv_timeout(Duration::from_secs(10)).is_ok());
    t.close_cleanly();
    assert!(t.server_done(10.0));
    assert_eq!(
        *seen.lock().unwrap(),
        [
            "key 61 down",
            "key 61 up",
            "pointer 10,20 1",
            "pointer 10,20 0",
            "pointer 10,20 8",
            "pointer 10,20 0",
            "key ff0d down",
            "key ff0d up"
        ]
    );
}

#[test]
fn moves_waiting_to_go_out_are_merged() {
    const W: u8 = 16;
    const H: u8 = 16;
    let seen = shared::<Vec<String>>();
    let (held, held_wait) = mpsc::channel::<()>();
    let (go, go_wait) = mpsc::channel::<()>();
    let (collected, collected_wait) = mpsc::channel::<()>();
    let (held, go_wait, collected) = (Mutex::new(held), Mutex::new(go_wait), Mutex::new(collected));
    let mut t = Test::new();
    let seen_by_server = seen.clone();
    t.serve(move |s| {
        if s.open_session("RFB 003.008\n", W.into(), H.into(), "Busy").is_none() {
            return;
        }
        // A picture whose last bytes are held back: the client's thread waits for them inside
        // the update and sends nothing meanwhile.
        let head = [0, 0, 0, 1, 0, 0, 0, 0, 0, W, 0, H, 0, 0, 0, 0];
        let pixels = vec![0u8; W as usize * H as usize * 4];
        if !s.send(&head) || !s.send(&pixels[..pixels.len() - 4]) {
            return;
        }
        let _ = held.lock().unwrap().send(());
        if go_wait.lock().unwrap().recv_timeout(Duration::from_secs(10)).is_err() || !s.send(&pixels[..4]) {
            return;
        }
        while let Some(m) = s.next() {
            if m.kind != FAKEVNC_POINTER {
                continue;
            }
            seen_by_server.lock().unwrap().push(format!("{},{} {}", m.px, m.py, m.mask));
            if m.px == 5 {
                break;
            }
        }
        let _ = collected.lock().unwrap().send(());
        s.wait_for_close(30.0);
    });
    t.connect(|_| {});
    assert!(t.wait_for_connected());
    assert!(held_wait.recv_timeout(Duration::from_secs(10)).is_ok());
    std::thread::sleep(Duration::from_millis(300)); // the client's thread is inside the update
    let session = t.session();
    session.pointer(1, 1, 0);
    session.pointer(2, 2, 0);
    session.pointer(3, 3, 1);
    session.pointer(4, 4, 1);
    session.pointer(5, 5, 0);
    go.send(()).unwrap();
    assert!(collected_wait.recv_timeout(Duration::from_secs(10)).is_ok());
    t.close_cleanly();
    assert!(t.server_done(10.0));
    // A move still waiting gives way to the next one with the same buttons; a press and a
    // release are never merged away.
    assert_eq!(*seen.lock().unwrap(), ["2,2 0", "4,4 1", "5,5 0"]);
}

#[test]
fn the_clipboard_travels_as_latin1() {
    let received = shared::<Option<Vec<u8>>>();
    let mut t = Test::new();
    let r = received.clone();
    t.serve(move |s| {
        if s.open_session("RFB 003.008\n", 32, 32, "Clipboard").is_none() {
            return;
        }
        let Some(m) = s.next_of_type(FAKEVNC_CUT_TEXT) else { return };
        let text: Vec<u8> = m.text[..m.text_length as usize].iter().map(|c| *c as u8).collect();
        *r.lock().unwrap() = Some(text);
        if s.send_cut_text(b"caf\xE9 \xB0C") {
            s.wait_for_close(30.0);
        }
    });
    t.connect(|_| {});
    assert!(t.wait_for_connected());
    // Latin-1 holds the ï, not the dash or the emoji.
    t.session().clipboard("naïve – 😀");
    assert!(t.wait_until(10.0, |s| !s.clipboard.is_empty()));
    assert_eq!(t.seen().clipboard[0], "café °C");
    t.close_cleanly();
    assert!(t.server_done(10.0));
    assert_eq!(received.lock().unwrap().take(), Some(b"na\xEFve ? ?".to_vec()));
}

#[test]
fn eight_bit_colour_is_shown_through_the_bgr233_table() {
    const W: i32 = 4;
    const H: i32 = 2;
    const COLOURS: [u32; 8] = [0xFF0000, 0x00FF00, 0x0000FF, 0xFFFFFF, 0x000000, 0x808080, 0x123456, 0xFFFF00];
    let shown: Vec<u32> = COLOURS.iter().map(|c| bgr233_round_trip(*c)).collect();
    let format = shared::<Option<FakeVNCPixelFormat>>();
    let mut t = Test::new();
    let f = format.clone();
    t.serve(move |s| {
        let Some([pixel_format, _, _]) = s.open_session("RFB 003.008\n", W, H, "Eight") else { return };
        *f.lock().unwrap() = Some(pixel_format.format);
        if s.send_raw(0, 0, W, H, &COLOURS) {
            s.wait_for_close(30.0);
        }
    });
    t.connect(|c| c.eight_bit_color = true);
    assert!(t.wait_for_connected());
    let deadline = Instant::now() + Duration::from_secs(10);
    while !t.picture_is(W as u32, H as u32, &shown) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(t.picture_is(W as u32, H as u32, &shown), "8-bit pixels were not widened back as BGR233");
    t.close_cleanly();
    assert!(t.server_done(10.0));
    let f = format.lock().unwrap().take().expect("the scenario ran");
    assert_eq!((f.bits_per_pixel, f.true_colour), (8, 1));
    assert_eq!((f.red_max, f.green_max, f.blue_max), (7, 7, 3));
    assert_eq!((f.red_shift, f.green_shift, f.blue_shift), (0, 3, 6));
}

#[test]
fn the_pointer_shape_arrives_premultiplied_with_its_hot_spot() {
    const SHAPE: [u32; 6] = [0xFF0000, 0x00FF00, 0x0000FF, 0xFFFFFF, 0x000000, 0x808080];
    const MASK: [u8; 2] = [0xA0, 0x40]; // row 0: pixels 0 and 2; row 1: pixel 1
    let mut t = Test::new();
    t.serve(|s| {
        if s.open_session("RFB 003.008\n", 32, 32, "Cursor").is_some() && s.send_cursor(1, 1, 3, 2, &SHAPE, &MASK) {
            s.wait_for_close(30.0);
        }
    });
    t.connect(|_| {});
    assert!(t.wait_for_connected());
    assert!(t.wait_until(10.0, |s| s.cursor.is_some()));
    #[rustfmt::skip]
    let expected = vec![
        0x00, 0x00, 0xFF, 0xFF,  0, 0, 0, 0,  0xFF, 0x00, 0x00, 0xFF,
        0, 0, 0, 0,  0x00, 0x00, 0x00, 0xFF,  0, 0, 0, 0,
    ];
    assert_eq!(t.seen().cursor, Some((expected, 3, 2, 1, 1)));
    t.close_cleanly();
}

// MARK: - The session itself

/// A session dropped while the connection still runs frees the engine only after it has
/// said Disconnected, which comes once and last.
#[test]
fn a_session_dropped_mid_connection_ends_once() {
    let mut t = Test::new();
    t.serve(|s| {
        if s.open_session("RFB 003.008\n", 32, 32, "Dropped").is_some() {
            s.wait_for_close(30.0);
        }
    });
    t.connect(|_| {});
    assert!(t.wait_for_connected());
    drop(t.session.take());
    assert!(t.wait_for_end(10.0));
    std::thread::sleep(Duration::from_millis(100));
    let s = t.seen();
    assert_eq!(s.ended, 1);
    assert_eq!((s.error, s.reason), (None, None));
}

#[test]
fn text_with_a_nul_is_refused_before_connecting() {
    let config = Config { host: "a\0b".into(), ..Config::default() };
    let started = Session::start(&config, Arc::new(Recorder::default()));
    assert!(matches!(started, Err(ony_vnc::StartError::BadText("host name"))));
}

/// After a VNC password (DES, which needs OpenSSL's legacy provider), random numbers and
/// Diffie-Hellman still work: LibVNCClient used to unload OpenSSL's default provider after
/// each DES call, and every logon that needs a secret failed from then on.
#[test]
fn a_vnc_password_leaves_the_apple_logon_working() {
    {
        let mut t = Test::new();
        t.serve(|s| {
            if s.version("RFB 003.008\n").is_none() || s.offer(&[2]).is_none() || !s.send(&[7; 16]) {
                return;
            }
            if s.recv(16).is_some() && s.security_result(true, None) && s.init(32, 32, "First").is_some() {
                s.wait_for_close(30.0);
            }
        });
        t.connect(|c| c.password = "first".into());
        assert!(t.wait_for_connected());
        t.close_cleanly();
    }
    let found = shared::<Option<(String, String)>>();
    let mut t = Test::new();
    let f = found.clone();
    t.serve(move |s| {
        if s.version("RFB 003.008\n").is_none() || s.offer(&[30]) != Some(30) {
            return;
        }
        let ard = logon::Ard::new();
        if !s.send(&ard.keys_message()) {
            return;
        }
        let (Some(cipher), Some(theirs)) = (s.recv(128), s.recv(128)) else { return };
        *f.lock().unwrap() = Some(ard.account(&cipher, &theirs));
        if s.security_result(true, None) && s.init(32, 32, "Mac").is_some() {
            s.wait_for_close(30.0);
        }
    });
    t.connect(|c| {
        c.username = "admin".into();
        c.password = "s3cret".into();
    });
    assert!(t.wait_for_connected(), "{:?}", t.seen().error);
    t.close_cleanly();
    assert_eq!(found.lock().unwrap().take(), Some(("admin".into(), "s3cret".into())));
}

/// Text copied here and the paste key right after it: the server has the text before the
/// key, or the paste gives what the server held. Both are queued before the engine's thread
/// sends, so they go in one batch, which used to send the keys first.
#[test]
fn the_clipboard_goes_before_the_keys_queued_with_it() {
    let seen = shared::<Vec<String>>();
    let (collected, wait) = mpsc::channel::<()>();
    let collected = Mutex::new(collected);
    let mut t = Test::new();
    let seen_by_server = seen.clone();
    t.serve(move |s| {
        if s.open_session("RFB 003.008\n", 32, 32, "Paste").is_none() {
            return;
        }
        while seen_by_server.lock().unwrap().len() < 3 {
            let Some(m) = s.next() else { break };
            let line = match m.kind {
                FAKEVNC_KEY => format!("key {:x} {}", m.key, if m.down { "down" } else { "up" }),
                FAKEVNC_CUT_TEXT => {
                    let text: Vec<u8> = m.text[..m.text_length as usize].iter().map(|c| *c as u8).collect();
                    format!("clipboard {}", String::from_utf8_lossy(&text))
                }
                _ => continue,
            };
            seen_by_server.lock().unwrap().push(line);
        }
        let _ = collected.lock().unwrap().send(());
        s.wait_for_close(30.0);
    });
    t.connect(|_| {});
    assert!(t.wait_for_connected());
    let session = t.session();
    session.clipboard("copied here");
    session.key(0x76, true); // v
    session.key(0x76, false);
    assert!(wait.recv_timeout(Duration::from_secs(10)).is_ok());
    t.close_cleanly();
    assert!(t.server_done(10.0));
    assert_eq!(*seen.lock().unwrap(), ["clipboard copied here", "key 76 down", "key 76 up"]);
}
