// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! What a session says and keeps, on every system (the engine itself is built on macOS and
//! Linux; see ony-engines-sys).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// What the engine says, in the order it says it. Delivered on the engine's thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The session is up with a desktop of this size, or the server changed the size.
    Connected { width: u32, height: u32 },
    /// A new picture waits in the frame slot. Sent once until the picture is taken.
    Frame,
    /// The session ended. `error` None: closed from this side. `reason`, when known, is
    /// the key of a sentence that explains it (`RDP.Reason.*`); `error` is FreeRDP's own.
    Disconnected { error: Option<String>, reason: Option<String> },
    /// The connection dropped and is being made again: 0 when it drops, then each try.
    /// The next picture means it worked, `Disconnected` that it gave up.
    Reconnecting(u32),
    /// The server is too old for the graphics pipeline: connect again with legacy graphics.
    LegacyGraphicsSuggested,
    /// The remote pointer: B G R A with straight alpha, in remote pixels.
    Cursor(Cursor),
    /// The remote copied something: whether text or a picture is among it.
    RemoteClipboard { text: bool, image: bool },
    /// What the remote copied, fetched by the engine as soon as it is offered (text when
    /// there is text): CF_UNICODETEXT is UTF-16LE with a terminating NUL, CF_DIB a BMP
    /// without its file header ([`crate::clipboard`]).
    RemoteClipboardData { format: u32, data: Vec<u8> },
    /// The remote pastes: it wants this side's clipboard in `format`. Answer with
    /// [`Session::provide_clipboard`].
    ClipboardWanted { format: u32 },
    /// The clipboard channel went away.
    ClipboardClosed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cursor {
    Shape { bgra: Vec<u8>, width: u32, height: u32, hot_x: u32, hot_y: u32 },
    Hidden,
    Default,
}

/// Windows clipboard formats the engine deals in.
pub const CF_UNICODETEXT: u32 = 13;
pub const CF_DIB: u32 = 8;
pub const CF_DIBV5: u32 = 17;

/// A certificate to judge (see [`crate::trust`]).
#[derive(Clone, Debug)]
pub struct CertificateQuestion {
    /// The whole chain, leaf first, as PEM.
    pub pem: String,
    pub host: String,
    pub port: u16,
    /// The certificate is the RD Gateway's.
    pub gateway: bool,
}

/// Receives what a session says. Every method runs on the engine's thread; the two that
/// return block it until they do.
pub trait Handler: Send + Sync + 'static {
    fn event(&self, event: Event);
    /// true: go on. Without an answer the connection is refused.
    fn verify_certificate(&self, question: CertificateQuestion) -> bool;
    /// A notice from the RD Gateway, or terms to accept (`consent`). true: go on.
    fn gateway_message(&self, consent: bool, message: &str) -> bool {
        let _ = message;
        !consent
    }
}

/// The newest picture, B G R A rows of `stride` bytes.
#[derive(Clone, Default)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub bgra: Vec<u8>,
    /// Counts the pictures received; a view redraws when it changes.
    pub serial: u64,
}

/// Where the engine leaves each picture for the interface.
#[derive(Default)]
pub struct FrameSlot {
    frame: Mutex<Frame>,
    waiting: AtomicBool,
}

impl FrameSlot {
    /// Runs `f` on the newest picture, and lets the next one be announced.
    pub fn with<R>(&self, f: impl FnOnce(&Frame) -> R) -> R {
        self.waiting.store(false, Ordering::Release);
        let frame = self.frame.lock().unwrap_or_else(|e| e.into_inner());
        f(&frame)
    }

    /// Copies a picture in; true when nobody has been told about one yet.
    #[allow(dead_code)]
    pub(crate) fn put(&self, bgra: &[u8], width: u32, height: u32, stride: u32) -> bool {
        let mut frame = self.frame.lock().unwrap_or_else(|e| e.into_inner());
        frame.bgra.clear();
        frame.bgra.extend_from_slice(bgra);
        frame.width = width;
        frame.height = height;
        frame.stride = stride;
        frame.serial += 1;
        drop(frame);
        !self.waiting.swap(true, Ordering::AcqRel)
    }
}

/// Counters for the connection info window.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub in_bytes: u64,
    pub out_bytes: u64,
    pub average_rtt_ms: u32,
    pub base_rtt_ms: u32,
    pub bandwidth_kbps: u32,
    pub width: u32,
    pub height: u32,
    pub graphics_pipeline: bool,
    pub via_gateway: bool,
}

#[derive(Debug)]
pub enum StartError {
    /// A value with a NUL character in it, which C strings cannot carry.
    BadText(&'static str),
    /// The engine could not set the session up.
    Engine,
    /// No RDP engine on this system.
    Unsupported,
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StartError::BadText(what) => write!(f, "the {what} contains a NUL character"),
            StartError::Engine => write!(f, "the RDP engine could not set up the session"),
            StartError::Unsupported => write!(f, "RDP is not available on this system yet"),
        }
    }
}

impl std::error::Error for StartError {}
