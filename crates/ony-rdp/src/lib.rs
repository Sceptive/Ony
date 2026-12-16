// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! RDP sessions for Ony: the engine mRemoteNXT runs (`RDPCore.c` over FreeRDP 3, in
//! `ony-engines-sys`) behind a safe interface, the key tables that turn this machine's keys
//! into what Windows reads, and the certificate trust that decides which servers are
//! believed.
//!
//! A [`Session`] runs on the engine's own thread. What it has to say arrives through a
//! [`Handler`], also on that thread: the interface copies what it needs and wakes itself.
//! Pictures are not sent as events; the newest one waits in the session's [`FrameSlot`],
//! and [`Event::Frame`] says only that there is one, once until it is taken.

pub mod clipboard;
pub mod idle;
pub mod keys;
pub mod probe;
pub mod trust;

mod types;
pub use types::*;

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
mod session;
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
#[path = "session_stub.rs"]
mod session;
pub use session::*;

/// Where the session's sound plays: mRemoteNG's `RedirectSound`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Sound {
    /// BringToThisComputer.
    #[default]
    Local,
    /// LeaveAtRemoteComputer.
    Remote,
    /// DoNotPlay.
    None,
}

impl Sound {
    /// From the attribute's value; anything else plays here, as mRemoteNG's default does.
    pub fn from_attribute(value: &str) -> Sound {
        match value {
            "LeaveAtRemoteComputer" => Sound::Remote,
            "DoNotPlay" => Sound::None,
            _ => Sound::Local,
        }
    }
}

/// An RD Gateway between this computer and the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gateway {
    pub host: String,
    pub port: u16,
    /// Through the gateway always, or only when the host cannot be reached directly.
    pub detect: bool,
    /// The gateway takes the session's own logon (the credentials below are then those).
    pub same_credentials: bool,
    pub user: String,
    pub domain: String,
    pub password: String,
}

/// How the desktop looks and what it shares: mRemoteNG's `Colors`, its visual switches and
/// `RedirectClipboard`. The default is what a session had before Ony read them: 32-bit
/// colour, FreeRDP's visual defaults and a shared clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Display {
    /// 8, 15, 16, 24 or 32; below 32 the classic bitmap path draws the session.
    pub color_depth: u32,
    pub wallpaper: bool,
    pub themes: bool,
    pub font_smoothing: bool,
    pub desktop_composition: bool,
    pub cache_bitmaps: bool,
    pub clipboard: bool,
}

impl Default for Display {
    fn default() -> Display {
        Display {
            color_depth: 32,
            wallpaper: true,
            themes: true,
            font_smoothing: true,
            desktop_composition: false,
            cache_bitmaps: false,
            clipboard: true,
        }
    }
}

/// The colour depth an mRemoteNG `Colors` value names, in bits; None for anything else.
pub fn color_depth(colors: &str) -> Option<u32> {
    match colors {
        "Colors256" => Some(8),
        "Colors15Bit" => Some(15),
        "Colors16Bit" => Some(16),
        "Colors24Bit" => Some(24),
        "Colors32Bit" => Some(32),
        _ => None,
    }
}

/// What a session connects to and how.
#[derive(Clone, Debug, Default)]
pub struct Config {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub domain: String,
    /// None: no password; Windows shows its own sign-in when the server allows it.
    pub password: Option<String>,
    /// The desktop asked for, in remote pixels.
    pub width: u32,
    pub height: u32,
    /// 100, 140 or 180 on the server's side; the engine rounds to those.
    pub scale_percent: u32,
    /// A folder of this Mac shown in the session as a drive; None shares nothing.
    pub share: Option<std::path::PathBuf>,
    /// The classic bitmap path instead of the graphics pipeline, for servers too old for it.
    pub legacy_graphics: bool,
    /// The Windows keyboard layout announced for the session (a KLID), if any.
    pub keyboard_layout: Option<u32>,
    pub sound: Sound,
    pub gateway: Option<Gateway>,
    pub display: Display,
}

/// Splits "DOMAIN\user" the way mRemoteNXT does when the domain field is empty.
pub fn split_account(user: &str, domain: &str) -> (String, String) {
    if domain.is_empty() {
        if let Some((d, u)) = user.split_once('\\') {
            return (u.to_owned(), d.to_owned());
        }
    }
    (user.to_owned(), domain.to_owned())
}

/// "host:port" or "host", with the default port when none is given or it does not parse.
pub fn split_host_port(text: &str, default_port: u16) -> (String, u16) {
    let text = text.trim();
    // [v6]:port, or a bare IPv6 address (more than one colon) left whole.
    if let Some(rest) = text.strip_prefix('[') {
        if let Some((host, after)) = rest.split_once(']') {
            let port = after.strip_prefix(':').and_then(|p| p.parse().ok()).unwrap_or(default_port);
            return (host.to_owned(), port);
        }
    }
    match text.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') => {
            (host.to_owned(), port.parse().ok().filter(|p| *p > 0).unwrap_or(default_port))
        }
        _ => (text.to_owned(), default_port),
    }
}

/// The desktop size a tab of `width` x `height` pixels asks for: even, and within what RDP
/// servers take (mRemoteNXT's limits for a desktop that follows the tab).
pub fn fit_size(width: f32, height: f32) -> (u32, u32) {
    let even = |v: f32, lo: u32, hi: u32| {
        let v = v.round().max(0.0) as u32;
        (v - v % 2).clamp(lo, hi)
    };
    (even(width, 640, 3840), even(height, 480, 2160))
}

/// A fixed size from the connection (`Res1280x720`), kept within what servers take.
pub fn fixed_size(resolution: &str) -> Option<(u32, u32)> {
    let (w, h) = resolution.strip_prefix("Res")?.split_once('x')?;
    let (w, h): (u32, u32) = (w.parse().ok()?, h.parse().ok()?);
    Some(((w - w % 2).clamp(640, 8192), (h - h % 2).clamp(480, 8192)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_name_their_depth() {
        assert_eq!(color_depth("Colors256"), Some(8));
        assert_eq!(color_depth("Colors15Bit"), Some(15));
        assert_eq!(color_depth("Colors16Bit"), Some(16));
        assert_eq!(color_depth("Colors24Bit"), Some(24));
        assert_eq!(color_depth("Colors32Bit"), Some(32));
        assert_eq!(color_depth("Colors64Bit"), None);
        assert_eq!(Display::default().color_depth, 32);
        assert!(Display::default().clipboard);
    }

    #[test]
    fn accounts_split_at_the_backslash_only_without_a_domain() {
        assert_eq!(split_account("CORP\\ana", ""), ("ana".into(), "CORP".into()));
        assert_eq!(split_account("CORP\\ana", "LAB"), ("CORP\\ana".into(), "LAB".into()));
        assert_eq!(split_account("ana", ""), ("ana".into(), "".into()));
    }

    #[test]
    fn host_and_port() {
        assert_eq!(split_host_port("gw.example.com", 443), ("gw.example.com".into(), 443));
        assert_eq!(split_host_port("gw.example.com:8443", 443), ("gw.example.com".into(), 8443));
        assert_eq!(split_host_port("gw:x", 443), ("gw".into(), 443));
        assert_eq!(split_host_port("[::1]:444", 443), ("::1".into(), 444));
        assert_eq!(split_host_port("fe80::1", 443), ("fe80::1".into(), 443));
    }

    #[test]
    fn sizes() {
        assert_eq!(fit_size(1001.4, 701.0), (1000, 700));
        assert_eq!(fit_size(100.0, 100.0), (640, 480));
        assert_eq!(fit_size(9000.0, 9000.0), (3840, 2160));
        assert_eq!(fixed_size("Res1280x720"), Some((1280, 720)));
        assert_eq!(fixed_size("Res1281x721"), Some((1280, 720)));
        assert_eq!(fixed_size("FitToWindow"), None);
        assert_eq!(fixed_size("SmartSize"), None);
    }

    #[test]
    fn sound_attribute() {
        assert_eq!(Sound::from_attribute("BringToThisComputer"), Sound::Local);
        assert_eq!(Sound::from_attribute("LeaveAtRemoteComputer"), Sound::Remote);
        assert_eq!(Sound::from_attribute("DoNotPlay"), Sound::None);
        assert_eq!(Sound::from_attribute(""), Sound::Local);
    }
}
