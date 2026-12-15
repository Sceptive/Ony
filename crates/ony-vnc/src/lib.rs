// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! VNC sessions for Ony: the engine mRemoteNXT runs (`VNCCore.c` over LibVNCClient, in
//! `ony-engines-sys`) behind a safe interface.
//!
//! A [`Session`] runs on the engine's own thread, which owns the socket: everything sent to
//! the server, input included, goes out from there. What the session has to say arrives
//! through a [`Handler`], on that thread too: the interface copies what it needs and wakes
//! itself. Pictures are not sent as events; the newest one waits in the session's
//! [`FrameSlot`], and [`Event::Frame`] says only that there is one, once until it is taken.

pub mod anchors;
pub mod keys;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
mod session;
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
#[path = "session_stub.rs"]
mod session;
pub use session::*;

/// Which logons the session offers; the server picks among those both sides have.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Auth {
    /// None, the VNC password, TLS and VeNCrypt; with a user name, Apple's logon too.
    #[default]
    Vnc,
    /// UltraVNC's MS-Logon II: a Windows account.
    Windows,
}

/// What a session connects to and how.
#[derive(Clone, Debug, Default)]
pub struct Config {
    pub host: String,
    /// 5900 when 0.
    pub port: u16,
    pub username: String,
    pub password: String,
    /// LibVNCClient's encodings string, preferred first (`ony_core::vnc::Encoding::libvnc_list`).
    pub encodings: String,
    /// 8 bits per pixel (BGR233) instead of true colour.
    pub eight_bit_color: bool,
    pub auth: Auth,
    /// A PEM file of the certificates a VeNCrypt X509 server is checked against. None: such
    /// servers cannot be verified, and are refused.
    pub trust_anchors: Option<std::path::PathBuf>,
    /// The name a VeNCrypt X509 certificate has to carry, when it is not `host`: through an
    /// SSH tunnel `host` is the tunnel's local end.
    pub verify_host: Option<String>,
    /// Reached through an SSH tunnel. VeNCrypt's TLSPlain, which sends the account inside TLS
    /// that proves nothing about the server, is refused otherwise.
    pub tunnelled: bool,
}

/// What a session says, on the engine's thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The handshake is done and the first full picture asked for. `server_is_mac`: the
    /// server is Apple's (Screen Sharing or Remote Management), told by the protocol version
    /// it announces or by the Apple logon it took.
    Connected { width: u32, height: u32, desktop_name: String, server_is_mac: bool },
    /// A new picture is in the [`FrameSlot`].
    Frame,
    /// The remote pointer's shape: premultiplied B G R A, `width` x `height`, with the click
    /// point at `hot_x`, `hot_y`.
    Cursor { bgra: Vec<u8>, width: u32, height: u32, hot_x: u32, hot_y: u32 },
    /// The server's clipboard, as text.
    Clipboard(String),
    /// The last event. Both None: closed by the person. Otherwise `reason` names a localized
    /// explanation (`VNC.Reason.*`) and `error` is LibVNCClient's own wording.
    Disconnected { error: Option<String>, reason: Option<String> },
}

/// Receives what a session says. Runs on the engine's thread.
pub trait Handler: Send + Sync + 'static {
    fn event(&self, event: Event);
}

/// The newest picture: B G R and a byte to ignore, rows of `stride` bytes, top row first.
#[derive(Clone, Default)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub bgrx: Vec<u8>,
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
    pub(crate) fn put(&self, bgrx: &[u8], width: u32, height: u32, stride: u32) -> bool {
        let mut frame = self.frame.lock().unwrap_or_else(|e| e.into_inner());
        frame.bgrx.clear();
        frame.bgrx.extend_from_slice(bgrx);
        frame.width = width;
        frame.height = height;
        frame.stride = stride;
        frame.serial += 1;
        drop(frame);
        !self.waiting.swap(true, Ordering::AcqRel)
    }
}

/// The pointer's buttons in a [`Session::pointer`] mask, as RFB numbers them.
pub mod buttons {
    pub const LEFT: i32 = 1;
    pub const MIDDLE: i32 = 2;
    pub const RIGHT: i32 = 4;
    pub const WHEEL_UP: i32 = 8;
    pub const WHEEL_DOWN: i32 = 16;
    pub const WHEEL_LEFT: i32 = 32;
    pub const WHEEL_RIGHT: i32 = 64;
}

#[derive(Debug, PartialEq, Eq)]
pub enum StartError {
    /// A value with a NUL character in it, which C strings cannot carry.
    BadText(&'static str),
    /// The engine could not set the session up.
    Engine,
    /// No VNC engine on this system.
    Unsupported,
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StartError::BadText(what) => write!(f, "the {what} contains a NUL character"),
            StartError::Engine => write!(f, "the VNC engine could not set up the session"),
            StartError::Unsupported => write!(f, "VNC is not available on this system"),
        }
    }
}

impl std::error::Error for StartError {}
