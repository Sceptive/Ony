// SPDX-License-Identifier: GPL-2.0-or-later
// Ony — after mRemoteNXT's App/VNCView.swift
// mRemoteNXT — Copyright (c) 2026 Razvan Cremenescu

//! A VNC tab: shows an `ony_vnc::Session`'s pictures and sends it the mouse, the keys and
//! the clipboard's text.
//!
//! The desktop is fitted into the tab keeping its proportions, or shown at one remote pixel
//! per point and moved with scroll bars; the wheel belongs to the remote desktop. The
//! connection's `VNCSmartSizeMode` decides which; the View menu (or the toolbar's menu)
//! changes it for the open tab, as it does View only. Keys go out as X11 keysyms
//! (`ony_vnc::keys`): Command stands in for Ctrl as in RDP, except toward a Mac, where it
//! stays Command.
//!
//! With "Share the clipboard with VNC sessions" on, text copied here goes to the server of
//! the tab on screen, and text copied there comes back. The remote pointer is drawn by the
//! system where Ony can make a pointer of its own (`ony_platform::cursor`: macOS).
//!
//! A connection set in mRemoteNG to go through a proxy is not opened: the tab says why.

use std::sync::Arc;
use std::time::Duration;

use futures::channel::mpsc::{unbounded, UnboundedSender};
#[cfg(not(test))]
use futures::StreamExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use ony_rdp::keys::CommandAsCtrl;
use ony_vnc::keys::{KeyState, Keys, Modifiers};
use ony_vnc::{buttons, Config, Event, Handler, Session};

use crate::prefs::Prefs;
use crate::strings::{t, tf};

/// The VNC port when the connection names none.
const DEFAULT_PORT: u16 = 5900;

/// A scroll bar: its track and its thumb.
type Bar = (Bounds<Pixels>, Bounds<Pixels>);

/// How thick the scroll bars are, at one remote pixel per point.
const BAR: f32 = 10.;

/// Once at launch: the engine's diagnostic log (with RDP's, see `rdp_view::init`), and the
/// system's trusted certificates written out for VeNCrypt servers, off the main thread.
pub fn init(data: &std::path::Path, cx: &mut App) {
    let on = Prefs::global(cx).diagnostic_logging();
    let logs = crate::rdp_view::log_folder();
    if on {
        let _ = std::fs::create_dir_all(&logs);
    }
    ony_vnc::set_diagnostic_logging(on, &logs);
    let anchors = anchors_path(data);
    std::thread::spawn(move || {
        let _ = ony_vnc::anchors::write_system_anchors(&anchors);
    });
}

/// The PEM file of the system's trusted certificates, rewritten at each launch.
fn anchors_path(data: &std::path::Path) -> std::path::PathBuf {
    data.join("vnc-trust-anchors.pem")
}

/// What a connection of the file asks for.
pub fn target(doc: &ony_core::Document, node: ony_core::NodeId, data: &std::path::Path) -> Target {
    let c = doc.cons();
    let settings = ony_core::vnc::settings(c, node);
    let mut username = c.username(node).trim().to_owned();
    // UltraVNC's MS-Logon takes the Windows account as DOMAIN\user.
    let domain = c.domain(node).trim();
    if settings.logon == ony_core::vnc::Logon::Windows
        && !domain.is_empty()
        && !username.is_empty()
        && !username.contains('\\')
        && !username.contains('@')
    {
        username = format!("{domain}\\{username}");
    }
    let anchors = anchors_path(data);
    Target {
        config: Config {
            host: c.hostname(node).trim().to_owned(),
            port: u16::try_from(c.port(node)).ok().filter(|p| *p > 0).unwrap_or(DEFAULT_PORT),
            username,
            password: doc.decrypt_secret(c.encrypted_password(node)).unwrap_or_default(),
            encodings: settings.encoding.libvnc_list(),
            eight_bit_color: settings.eight_bit_color,
            auth: match settings.logon {
                ony_core::vnc::Logon::Vnc => ony_vnc::Auth::Vnc,
                ony_core::vnc::Logon::Windows => ony_vnc::Auth::Windows,
            },
            trust_anchors: Some(anchors),
            // Set when the tab starts through a tunnel.
            verify_host: None,
            tunnelled: false,
        },
        settings,
        local_port: None,
    }
}

/// What a connection asks for, settled when the tab opens.
#[derive(Clone)]
pub struct Target {
    pub config: Config,
    pub settings: ony_core::vnc::Settings,
    /// Connect to 127.0.0.1 on this port, an SSH tunnel's local end. None: the server itself.
    pub local_port: Option<u16>,
}

/// What a VNC tab tells its window.
pub enum VncEvent {
    /// The session ended, failed connections included.
    Ended,
    /// It ended for want of a password, or of a user name too (`user`): the window asks,
    /// as it does for ssh, and answers with [`VncView::sign_in`].
    AccountWanted { user: bool },
}

impl EventEmitter<VncEvent> for VncView {}

#[derive(Clone, PartialEq, Debug)]
enum State {
    Connecting,
    Up,
    /// Ended, with what to say.
    Ended(String),
}

/// The session's [`Handler`]: everything goes to the tab.
struct Bridge(UnboundedSender<Event>);

impl Handler for Bridge {
    fn event(&self, event: Event) {
        let _ = self.0.unbounded_send(event);
    }
}

/// A scroll bar being dragged: which one, where the drag started and the offset then.
#[derive(Clone, Copy)]
struct Drag {
    vertical: bool,
    from: f32,
    offset: f32,
}

pub struct VncView {
    target: Target,
    session: Option<Session>,
    state: State,
    focus: FocusHandle,
    image: Option<Arc<RenderImage>>,
    /// The desktop size in remote pixels, once known.
    desktop: (u32, u32),
    server_is_mac: bool,
    /// Fitted into the tab; off, one remote pixel per point with scroll bars.
    fits: bool,
    /// Only watched: no mouse, keyboard or clipboard goes to the server.
    view_only: bool,
    /// The tab's area, and where the picture is in it (beyond it when scrolled).
    area: Bounds<Pixels>,
    picture: Bounds<Pixels>,
    /// At one pixel per point: how far the desktop is scrolled.
    offset: Point<f32>,
    drag: Option<Drag>,
    keys: KeyState,
    buttons: i32,
    last_point: (i32, i32),
    wheel: (f32, f32),
    /// What the clipboard held when last sent or written; None: send what it holds now.
    clipboard_seen: Option<u64>,
    remote_pointer: Option<(Vec<u8>, u32, u32, u32, u32)>,
    pointer: Option<ony_platform::cursor::Shape>,
    pointer_scale: f32,
    pointer_shown: bool,
    connected_once: bool,
    /// The last sign-in asked for asked for a user name too.
    asked_user: bool,
    tx: UnboundedSender<Event>,
    _pump: Task<()>,
    _clipboard_poll: Task<()>,
}

impl VncView {
    pub fn new(target: Target, window: &mut Window, cx: &mut Context<Self>) -> VncView {
        let (tx, mut rx) = unbounded::<Event>();
        let pump = cx.spawn_in(window, async move |this, cx| {
            loop {
                // As in the RDP tab: in the UI tests GPUI refuses wakeups from other threads,
                // so there the channel is polled on its clock.
                #[cfg(not(test))]
                let event = rx.next().await;
                #[cfg(test)]
                let event = loop {
                    match rx.try_recv() {
                        Ok(e) => break Some(e),
                        Err(futures::channel::mpsc::TryRecvError::Closed) => break None,
                        Err(_) => cx.background_executor().timer(Duration::from_millis(10)).await,
                    }
                };
                let Some(event) = event else { break };
                if this.update_in(cx, |view, window, cx| view.event(event, window, cx)).is_err() {
                    break;
                }
            }
        });
        let clipboard_poll = cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(400)).await;
            if this.update_in(cx, |v, window, cx| v.send_clipboard(window, cx)).is_err() {
                break;
            }
        });
        let mut view = VncView {
            fits: target.settings.scaling.fits(),
            view_only: target.settings.view_only,
            target,
            session: None,
            state: State::Connecting,
            focus: cx.focus_handle(),
            image: None,
            desktop: (0, 0),
            server_is_mac: false,
            area: Bounds::default(),
            picture: Bounds::default(),
            offset: point(0., 0.),
            drag: None,
            keys: KeyState::default(),
            buttons: 0,
            last_point: (0, 0),
            wheel: (0., 0.),
            clipboard_seen: None,
            remote_pointer: None,
            pointer: None,
            pointer_scale: 0.,
            pointer_shown: false,
            connected_once: false,
            asked_user: false,
            tx,
            _pump: pump,
            _clipboard_poll: clipboard_poll,
        };
        view.start(cx);
        view
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    /// The host the connection goes to, as the questions name it.
    pub fn host(&self) -> String {
        self.target.config.host.clone()
    }

    /// Whether the session was up at least once (a failed connection was not).
    pub fn connected_once(&self) -> bool {
        self.connected_once
    }

    /// Whether the session has ended.
    pub fn ended(&self) -> bool {
        matches!(self.state, State::Ended(_))
    }

    pub fn fits(&self) -> bool {
        self.fits
    }

    pub fn view_only(&self) -> bool {
        self.view_only
    }

    /// For the tests: whether a picture is shown, the desktop size, and where the picture is.
    #[cfg(all(test, any(target_os = "macos", target_os = "linux", windows)))]
    pub(crate) fn shown(&self) -> (bool, (u32, u32), Bounds<Pixels>) {
        (self.image.is_some() && self.state == State::Up, self.desktop, self.picture)
    }

    /// For the tests: the tab's area, which clicks are placed in.
    #[cfg(test)]
    pub(crate) fn area(&self) -> Bounds<Pixels> {
        self.area
    }

    /// For the tests: what the tab says, when it says something.
    #[cfg(test)]
    pub(crate) fn status(&self) -> Option<String> {
        match &self.state {
            State::Ended(text) => Some(text.clone()),
            _ => None,
        }
    }

    /// The connection's settings changed in the file: the next connection uses them.
    pub fn set_target(&mut self, target: Target) {
        let local_port = self.target.local_port;
        self.target = Target { local_port, ..target };
    }

    /// Fitted into the tab, or one remote pixel per point, for this tab.
    pub fn set_fits(&mut self, fits: bool, cx: &mut Context<Self>) {
        self.fits = fits;
        self.offset = point(0., 0.);
        // The pointer is made again at the new scale.
        self.pointer = None;
        cx.notify();
    }

    /// View only, for this tab: what is held is let go first.
    pub fn set_view_only(&mut self, on: bool, cx: &mut Context<Self>) {
        if on && !self.view_only {
            self.release_input();
        }
        self.view_only = on;
        cx.notify();
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        self.keys = KeyState::default();
        self.buttons = 0;
        self.clipboard_seen = None;
        self.set_remote_pointer(None);
        if self.target.settings.uses_proxy {
            self.state = State::Ended(t("Ony.VNC.Reason.ProxyUnsupported").to_owned());
            return;
        }
        let mut config = self.target.config.clone();
        if let Some(local) = self.target.local_port {
            // The certificate is the server's, so it is checked against the server's name.
            config.verify_host = Some(std::mem::replace(&mut config.host, "127.0.0.1".into()));
            config.port = local;
            config.tunnelled = true;
        }
        config.trust_anchors = config.trust_anchors.filter(|p| p.exists());
        match Session::start(&config, Arc::new(Bridge(self.tx.clone()))) {
            Ok(s) => {
                self.session = Some(s);
                self.state = State::Connecting;
            }
            Err(e) => self.state = State::Ended(e.to_string()),
        }
        cx.notify();
    }

    /// Connects again in this tab.
    pub fn reconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.session = None;
        self.image = None;
        self.start(cx);
        window.focus(&self.focus, cx);
    }

    fn can_send_input(&self) -> bool {
        self.state == State::Up && !self.view_only && self.session.is_some()
    }

    fn send(&self, keys: &Keys) {
        if let Some(s) = &self.session {
            for (keysym, down) in keys {
                s.key(*keysym, *down);
            }
        }
    }

    /// Sends Ctrl+Alt+Del.
    pub fn send_ctrl_alt_del(&mut self) {
        if self.can_send_input() {
            self.send(&KeyState::ctrl_alt_del());
        }
    }

    fn event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Connected { width, height, server_is_mac, .. } => {
                self.desktop = (width, height);
                self.server_is_mac = server_is_mac;
                self.connected_once = true;
                self.state = State::Up;
                self.clipboard_seen = None;
            }
            Event::Frame => self.take_frame(window),
            Event::Cursor { bgra, width, height, hot_x, hot_y } => {
                self.set_remote_pointer(Some((bgra, width, height, hot_x, hot_y)));
                return;
            }
            Event::Clipboard(text) => {
                self.take_clipboard(&text, cx);
                return;
            }
            Event::Disconnected { error, reason } => {
                let wanted = self.account_wanted(reason.as_deref());
                // The explanation first; LibVNCClient's own wording under it.
                let text = match (reason, error) {
                    (Some(r), Some(e)) => format!("{}\n{e}", t(&r)),
                    (Some(r), None) => t(&r).to_owned(),
                    (None, Some(e)) => e,
                    (None, None) => t("RDP.Disconnected").to_owned(),
                };
                self.state = State::Ended(text);
                self.keys = KeyState::default();
                self.buttons = 0;
                self.set_remote_pointer(None);
                cx.emit(VncEvent::Ended);
                if let Some(user) = wanted {
                    self.asked_user = user;
                    cx.emit(VncEvent::AccountWanted { user });
                }
            }
        }
        cx.notify();
    }

    /// Whether a connection that ended for `reason` is to be given an account typed in, and
    /// whether with a user name: none was set, or the one set was refused.
    fn account_wanted(&self, reason: Option<&str>) -> Option<bool> {
        let windows = self.target.config.auth == ony_vnc::Auth::Windows;
        let no_user = self.target.config.username.is_empty();
        match reason? {
            "VNC.Reason.NoPassword" => Some(windows && no_user),
            "VNC.Reason.MacNeedsUser" => Some(true),
            "VNC.Reason.LogonFailed" => Some(self.asked_user || (windows && no_user)),
            _ => None,
        }
    }

    /// Connects again with the account typed in: the user name when it was asked for. Kept
    /// for this tab only, never written to the file.
    pub fn sign_in(&mut self, user: Option<String>, password: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(user) = user {
            self.target.config.username = user;
        }
        self.target.config.password = password;
        self.reconnect(window, cx);
    }

    /// What the clipboard holds, as text, and a mark that tells whether it changed: the
    /// system's change count where Ony reads it, else the text's hash.
    fn clipboard_now(cx: &App) -> (Option<u64>, Option<String>) {
        // The tests use GPUI's own clipboard, never the system's.
        if let Some(count) = ony_platform::clipboard::change_count().filter(|_| !cfg!(test)) {
            return (Some(count as u64), None);
        }
        let text = cx.read_from_clipboard().and_then(|c| c.text());
        let mark = text.as_ref().map(|t| {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            t.hash(&mut h);
            h.finish()
        });
        (mark, text)
    }

    /// Sends what was copied here to the server of the tab on screen: what was copied
    /// before the tab was opened or picked goes when it is, then every change while it
    /// stays. A server in a tab out of sight is not sent what is copied for another one.
    fn send_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_send_input() || !Prefs::global(cx).vnc_clipboard() {
            return;
        }
        if !window.is_window_active() || !self.focus.is_focused(window) {
            // Picked again later: what is on the clipboard then goes.
            self.clipboard_seen = None;
            return;
        }
        let (mark, text) = Self::clipboard_now(cx);
        if mark.is_none() || mark == self.clipboard_seen {
            return;
        }
        self.clipboard_seen = mark;
        // A password stays here (see `ony_platform::clipboard::Kinds::concealed`), and is not
        // sent later either: this copy is marked as seen.
        if !cfg!(test) && ony_platform::clipboard::concealed() {
            return;
        }
        let text = text.or_else(|| cx.read_from_clipboard().and_then(|c| c.text()));
        // A clipboard of several megabytes is skipped rather than cut: half a text pasted
        // would look like the whole of it.
        if let (Some(text), Some(s)) = (text.filter(|t| !t.is_empty() && t.len() <= 1 << 20), &self.session) {
            s.clipboard(&text);
        }
    }

    /// What the server copied, onto this computer's clipboard; not sent back.
    fn take_clipboard(&mut self, text: &str, cx: &mut Context<Self>) {
        if !Prefs::global(cx).vnc_clipboard() {
            return;
        }
        if cfg!(test) || !ony_platform::clipboard::write_text(text) {
            cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
        }
        self.clipboard_seen = Self::clipboard_now(cx).0;
    }

    /// The remote's pointer changed: None is the system's arrow.
    fn set_remote_pointer(&mut self, pointer: Option<(Vec<u8>, u32, u32, u32, u32)>) {
        self.remote_pointer = pointer;
        self.pointer = None;
        self.pointer_scale = 0.;
        if self.pointer_shown {
            self.show_pointer();
        }
    }

    /// Points per remote pixel, for the pointer: the desktop's own scale on screen, kept
    /// between half and double so it stays usable on a far larger or smaller one.
    fn pointer_scale_now(&self) -> f32 {
        if !self.fits || self.desktop.0 == 0 {
            return 1.;
        }
        (f32::from(self.picture.size.width) / self.desktop.0 as f32).clamp(0.5, 2.)
    }

    fn show_pointer(&mut self) {
        let scale = self.pointer_scale_now();
        if self.pointer.is_none() || (scale - self.pointer_scale).abs() > 0.001 {
            self.pointer = self.remote_pointer.as_ref().and_then(|(bgra, w, h, hx, hy)| {
                let png = pointer_png(bgra, *w, *h)?;
                let s = f64::from(scale);
                let (pw, ph) = ((f64::from(*w) * s).max(1.), (f64::from(*h) * s).max(1.));
                let hot = ((f64::from(*hx) * s).min(pw - 1.), (f64::from(*hy) * s).min(ph - 1.));
                ony_platform::cursor::Shape::from_png(&png, pw, ph, hot)
            });
            self.pointer_scale = scale;
        }
        match &self.pointer {
            Some(p) => p.set(),
            None => ony_platform::cursor::set_arrow(),
        }
        self.pointer_shown = true;
    }

    fn hide_pointer(&mut self) {
        if self.pointer_shown {
            ony_platform::cursor::set_arrow();
            self.pointer_shown = false;
        }
    }

    /// The newest picture, as an image GPUI can draw (B G R A, opaque).
    fn take_frame(&mut self, window: &mut Window) {
        let Some(session) = &self.session else { return };
        let image = session.frames().with(|f| {
            if f.width == 0 || f.height == 0 || f.bgrx.len() < (f.stride * (f.height - 1) + f.width * 4) as usize {
                return None;
            }
            let row = f.width as usize * 4;
            let mut pixels = Vec::with_capacity(row * f.height as usize);
            for y in 0..f.height as usize {
                pixels.extend_from_slice(&f.bgrx[y * f.stride as usize..][..row]);
            }
            for px in pixels.as_chunks_mut::<4>().0 {
                px[3] = 0xFF;
            }
            let buffer = image::RgbaImage::from_raw(f.width, f.height, pixels)?;
            Some((Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])), (f.width, f.height)))
        });
        if let Some((image, size)) = image {
            // The server may change the desktop's size (ExtendedDesktopSize, NewFBSize).
            self.desktop = size;
            if let Some(old) = self.image.replace(image) {
                let _ = window.drop_image(old);
            }
        }
    }

    /// Where the picture goes in `area`, and how far the desktop can be scrolled each way.
    fn layout(&mut self, area: Bounds<Pixels>) {
        self.area = area;
        let (dw, dh) = (self.desktop.0.max(1) as f32, self.desktop.1.max(1) as f32);
        let (aw, ah) = (f32::from(area.size.width), f32::from(area.size.height));
        if self.fits {
            self.picture = letterbox(area, (self.desktop.0.max(1), self.desktop.1.max(1)));
            return;
        }
        let (max_x, max_y) = ((dw - aw).max(0.), (dh - ah).max(0.));
        self.offset = point(self.offset.x.clamp(0., max_x), self.offset.y.clamp(0., max_y));
        // Centred where the tab is larger, scrolled where it is smaller.
        let x = if dw <= aw { (aw - dw) / 2. } else { -self.offset.x };
        let y = if dh <= ah { (ah - dh) / 2. } else { -self.offset.y };
        self.picture = Bounds::new(
            point(area.origin.x + px(x.round()), area.origin.y + px(y.round())),
            gpui_kit::size(px(dw), px(dh)),
        );
    }

    /// The scroll bars at one pixel per point: (track, thumb) for each that is needed.
    fn bars(&self) -> (Option<Bar>, Option<Bar>) {
        if self.fits || self.desktop.0 == 0 {
            return (None, None);
        }
        let a = self.area;
        let (aw, ah) = (f32::from(a.size.width), f32::from(a.size.height));
        let (dw, dh) = (self.desktop.0 as f32, self.desktop.1 as f32);
        let horizontal = (dw > aw).then(|| {
            let track = Bounds::new(point(a.origin.x, a.origin.y + px(ah - BAR)), gpui_kit::size(px(aw), px(BAR)));
            let len = (aw * aw / dw).max(24.);
            let at = (aw - len) * self.offset.x / (dw - aw);
            (track, Bounds::new(point(a.origin.x + px(at), track.origin.y), gpui_kit::size(px(len), px(BAR))))
        });
        let vertical = (dh > ah).then(|| {
            let track = Bounds::new(point(a.origin.x + px(aw - BAR), a.origin.y), gpui_kit::size(px(BAR), px(ah)));
            let len = (ah * ah / dh).max(24.);
            let at = (ah - len) * self.offset.y / (dh - ah);
            (track, Bounds::new(point(track.origin.x, a.origin.y + px(at)), gpui_kit::size(px(BAR), px(len))))
        });
        (horizontal, vertical)
    }

    /// A point in the window to the desktop's pixels.
    fn remote_point(&self, p: Point<Pixels>) -> Option<(i32, i32)> {
        let b = self.picture;
        let (dw, dh) = self.desktop;
        if b.size.width <= px(0.) || b.size.height <= px(0.) || dw == 0 || dh == 0 {
            return None;
        }
        let x = (f32::from(p.x - b.origin.x) / f32::from(b.size.width) * dw as f32).floor();
        let y = (f32::from(p.y - b.origin.y) / f32::from(b.size.height) * dh as f32).floor();
        Some((x.clamp(0., dw as f32 - 1.) as i32, y.clamp(0., dh as f32 - 1.) as i32))
    }

    /// Whether `p` is on the desktop as it shows in the tab (not on a scroll bar).
    fn over_desktop(&self, p: Point<Pixels>) -> bool {
        let (h, v) = self.bars();
        self.picture.contains(&p)
            && self.area.contains(&p)
            && !h.is_some_and(|(t, _)| t.contains(&p))
            && !v.is_some_and(|(t, _)| t.contains(&p))
    }

    fn button(b: MouseButton) -> Option<i32> {
        match b {
            MouseButton::Left => Some(buttons::LEFT),
            MouseButton::Middle => Some(buttons::MIDDLE),
            MouseButton::Right => Some(buttons::RIGHT),
            _ => None,
        }
    }

    /// The buttons going down (`press`) or up (`release`) with this event, at `p`.
    fn pointer(&mut self, p: Point<Pixels>, press: i32, release: i32) {
        if !self.can_send_input() {
            self.buttons = 0;
            return;
        }
        let Some((x, y)) = self.remote_point(p) else { return };
        self.buttons = (self.buttons | press) & !release;
        self.last_point = (x, y);
        if let Some(s) = &self.session {
            s.pointer(x, y, self.buttons);
        }
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        cx.stop_propagation();
        // A scroll bar: dragged, or a page moved towards the click.
        let (h, v) = self.bars();
        for (bar, vertical) in [(v, true), (h, false)] {
            let Some((track, thumb)) = bar else { continue };
            if !track.contains(&e.position) {
                continue;
            }
            let along = |p: Point<Pixels>| f32::from(if vertical { p.y } else { p.x });
            let offset = if vertical { self.offset.y } else { self.offset.x };
            if thumb.contains(&e.position) {
                self.drag = Some(Drag { vertical, from: along(e.position), offset });
            } else {
                let page = f32::from(if vertical { self.area.size.height } else { self.area.size.width }) * 0.9;
                let to = if along(e.position) < along(thumb.origin) { offset - page } else { offset + page };
                if vertical {
                    self.offset.y = to;
                } else {
                    self.offset.x = to;
                }
                cx.notify();
            }
            return;
        }
        if let Some(b) = Self::button(e.button) {
            self.pointer(e.position, b, 0);
        }
    }

    fn mouse_up(&mut self, e: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            return;
        }
        if let Some(b) = Self::button(e.button) {
            self.pointer(e.position, 0, b);
            cx.stop_propagation();
        }
    }

    fn mouse_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(d) = self.drag {
            let (track, desktop) = if d.vertical {
                (f32::from(self.area.size.height), self.desktop.1 as f32)
            } else {
                (f32::from(self.area.size.width), self.desktop.0 as f32)
            };
            let len = (track * track / desktop).max(24.);
            let moved = f32::from(if d.vertical { e.position.y } else { e.position.x }) - d.from;
            let to = d.offset + moved * (desktop - track) / (track - len).max(1.);
            if d.vertical {
                self.offset.y = to;
            } else {
                self.offset.x = to;
            }
            cx.notify();
            return;
        }
        let over = self.over_desktop(e.position) && self.state == State::Up;
        if over {
            self.show_pointer();
        } else {
            self.hide_pointer();
        }
        if over || self.buttons != 0 {
            self.pointer(e.position, 0, 0);
        }
    }

    /// The wheel goes to the remote desktop as wheel clicks: a line of a mouse wheel each,
    /// or ten points of a trackpad's scroll.
    fn scroll(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if !self.can_send_input() {
            return;
        }
        let Some((x, y)) = self.remote_point(e.position) else { return };
        if e.touch_phase == TouchPhase::Started {
            self.wheel = (0., 0.);
        }
        let (dx, dy) = match e.delta {
            ScrollDelta::Lines(d) => (d.x, d.y),
            ScrollDelta::Pixels(d) => (f32::from(d.x) / 10., f32::from(d.y) / 10.),
        };
        self.wheel.0 += dx;
        self.wheel.1 += dy;
        self.last_point = (x, y);
        let clicks = wheel_clicks(&mut self.wheel);
        if let Some(s) = &self.session {
            for bit in clicks {
                s.pointer(x, y, self.buttons | bit);
                s.pointer(x, y, self.buttons);
            }
        }
    }

    /// The modifiers held, as the key layer reads them.
    #[cfg(target_os = "macos")]
    fn modifiers(&self, flags: u64, cx: &App) -> Modifiers {
        let m = ony_rdp::keys::Modifiers::from_ns_flags(flags);
        let redirected = m.command
            && match CommandAsCtrl::from_pref(&Prefs::global(cx).rdp_command_as_ctrl()) {
                CommandAsCtrl::Both => true,
                CommandAsCtrl::Left => m.left_command,
                CommandAsCtrl::Right => m.right_command,
            };
        Modifiers {
            control: m.control,
            shift: m.shift,
            option: m.option,
            command: m.command,
            redirected_command: redirected,
        }
    }

    /// Off macOS there is no Command: the system's own key (Windows, Super) is never sent.
    #[cfg(not(target_os = "macos"))]
    fn modifiers(m: &gpui_kit::Modifiers) -> Modifiers {
        let _ = CommandAsCtrl::Both;
        Modifiers { control: m.control, shift: m.shift, option: m.alt, ..Default::default() }
    }

    /// Sends one key press or release. False: nothing was sent, so the key is still the
    /// window's.
    #[cfg(target_os = "macos")]
    fn send_key(&mut self, _keystroke: &Keystroke, down: bool, cx: &App) -> bool {
        if !self.can_send_input() {
            return false;
        }
        let Some(raw) = ony_platform::key_events::last().filter(|r| !r.flags_changed) else { return false };
        let m = self.modifiers(raw.flags, cx);
        // A Command key that stays with the Mac: the window's (its menus).
        if m.command && !(self.server_is_mac || m.redirected_command) {
            return false;
        }
        let keys = self.keys.mac_key(raw.code, down, m, &raw.characters, &raw.characters_ignoring, self.server_is_mac);
        self.send(&keys);
        true
    }

    #[cfg(not(target_os = "macos"))]
    fn send_key(&mut self, keystroke: &Keystroke, down: bool, _: &App) -> bool {
        // A key held with the system's key is the window manager's or the app's.
        if !self.can_send_input() || keystroke.modifiers.platform {
            return false;
        }
        let m = Self::modifiers(&keystroke.modifiers);
        let text = keystroke.key_char.clone().unwrap_or_default();
        let keys = self.keys.named_key(&keystroke.key, down, m, &text, self.server_is_mac);
        self.send(&keys);
        true
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // A paste: what was copied here goes now, before the key, rather than at the next
        // look at the clipboard, which could come after the server has pasted what it had.
        if is_paste(&event.keystroke) {
            self.send_clipboard(window, cx);
        }
        if self.send_key(&event.keystroke, true, cx) {
            cx.stop_propagation();
        }
    }

    fn key_up(&mut self, event: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.send_key(&event.keystroke, false, cx) {
            cx.stop_propagation();
        }
    }

    fn modifiers_changed(&mut self, event: &ModifiersChangedEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.can_send_input() {
            return;
        }
        #[cfg(target_os = "macos")]
        let m = {
            let _ = event;
            let Some(raw) = ony_platform::key_events::last() else { return };
            self.modifiers(raw.flags, cx)
        };
        #[cfg(not(target_os = "macos"))]
        let m = {
            let _ = cx;
            Self::modifiers(&event.modifiers)
        };
        let keys = self.keys.modifiers_changed(m, self.server_is_mac);
        self.send(&keys);
    }

    /// Lets go of every key, modifier and button the server still holds down: the tab lost
    /// the keyboard, and their releases would go elsewhere.
    fn release_input(&mut self) {
        let keys = self.keys.release_all();
        self.send(&keys);
        if self.buttons != 0 {
            self.buttons = 0;
            if let Some(s) = &self.session {
                s.pointer(self.last_point.0, self.last_point.1, 0);
            }
        }
    }
}

/// Ctrl+V or Shift+Insert, or Command+V on a Mac, where Command stands in for Ctrl.
fn is_paste(k: &Keystroke) -> bool {
    let m = &k.modifiers;
    match k.key.as_str() {
        "v" => (m.control || m.platform) && !m.alt,
        "insert" => m.shift && !m.control && !m.alt && !m.platform,
        _ => false,
    }
}

impl Drop for VncView {
    fn drop(&mut self) {
        // The session stops as it drops; the engine's thread ends in the background.
        self.session.take();
    }
}

/// The wheel clicks the scrolling gathered in `wheel` (x, y) amounts to, taken out of it.
/// At most a screenful per event; a fling past that is dropped, not queued.
fn wheel_clicks(wheel: &mut (f32, f32)) -> Vec<i32> {
    let mut out = Vec::new();
    for (amount, plus, minus) in [
        (&mut wheel.1, buttons::WHEEL_UP, buttons::WHEEL_DOWN),
        (&mut wheel.0, buttons::WHEEL_LEFT, buttons::WHEEL_RIGHT),
    ] {
        while *amount >= 1. && out.len() < 10 {
            out.push(plus);
            *amount -= 1.;
        }
        while *amount <= -1. && out.len() < 10 {
            out.push(minus);
            *amount += 1.;
        }
    }
    if out.len() >= 10 {
        *wheel = (0., 0.);
    }
    out
}

/// Premultiplied B G R A, the engine's pointer, as a PNG with straight alpha.
fn pointer_png(bgra: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    if width == 0 || height == 0 || bgra.len() < (width * height * 4) as usize {
        return None;
    }
    let mut rgba = bgra[..(width * height * 4) as usize].to_vec();
    for px in rgba.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
        let a = u32::from(px[3]);
        if a > 0 && a < 255 {
            for c in &mut px[..3] {
                *c = (u32::from(*c) * 255 / a).min(255) as u8;
            }
        }
    }
    let image = image::RgbaImage::from_raw(width, height, rgba)?;
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

/// Where a picture of `size` goes in `area`: as large as fits, centred.
fn letterbox(area: Bounds<Pixels>, size: (u32, u32)) -> Bounds<Pixels> {
    let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
    let (aw, ah) = (f32::from(area.size.width), f32::from(area.size.height));
    let s = (aw / w).min(ah / h);
    let (dw, dh) = (w * s, h * s);
    Bounds::new(
        point(area.origin.x + px(((aw - dw) / 2.).round()), area.origin.y + px(((ah - dh) / 2.).round())),
        gpui_kit::size(px(dw.round()), px(dh.round())),
    )
}

impl Render for VncView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        // Lost the keyboard: nothing may stay held on the server.
        if !self.focus.is_focused(window) && self.session.is_some() {
            self.release_input();
        }
        let image = self.image.clone();
        let picture = canvas(
            {
                let entity = entity.clone();
                move |bounds: Bounds<Pixels>, _: &mut Window, cx: &mut App| {
                    entity.update(cx, |v, _| v.layout(bounds));
                }
            },
            {
                let entity = entity.clone();
                move |bounds, (), window, cx| {
                    let (picture, bars) = {
                        let v = entity.read(cx);
                        (v.picture, v.bars())
                    };
                    if let Some(image) = image {
                        let _ = window.paint_image(bounds, picture, Corners::default(), image, 0, false);
                    }
                    for (track, thumb) in [bars.0, bars.1].into_iter().flatten() {
                        window.paint_quad(fill(track, rgba(0x00000099)));
                        window.paint_quad(fill(thumb, rgba(0xffffff88)).corner_radii(px(BAR / 2.)));
                    }
                }
            },
        )
        .size_full();

        let host = self.target.config.host.clone();
        let status: Option<(String, bool)> = match &self.state {
            State::Connecting => Some((tf("VNC.Connecting", &[&host]), false)),
            State::Up if self.image.is_none() => Some((tf("VNC.Connecting", &[&host]), false)),
            State::Ended(text) => Some((text.clone(), true)),
            State::Up => None,
        };

        div()
            .id("vnc")
            .track_focus(&self.focus)
            .key_context("Vnc")
            .on_key_down(cx.listener(Self::key_down))
            .on_key_up(cx.listener(Self::key_up))
            .on_modifiers_changed(cx.listener(Self::modifiers_changed))
            .on_action(cx.listener(|v, _: &crate::app::SendCtrlAltDel, _, _| v.send_ctrl_alt_del()))
            .on_action(cx.listener(|v, _: &crate::app::ToggleVncScale, _, cx| v.set_fits(!v.fits, cx)))
            .on_action(cx.listener(|v, _: &crate::app::ToggleVncViewOnly, _, cx| v.set_view_only(!v.view_only, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::mouse_up))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_hover(cx.listener(|v, hovered: &bool, _, _| {
                if !hovered {
                    v.hide_pointer();
                }
            }))
            .on_scroll(cx.listener(Self::scroll))
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(rgb(0x000000))
            .child(picture)
            .when_some(status, |d, (text, ended)| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_3()
                        .child(
                            div()
                                .max_w(px(560.))
                                .px_4()
                                .py_2()
                                .rounded_md()
                                .bg(rgba(0x000000a6))
                                .text_color(rgb(0xffffff))
                                .text_center()
                                .whitespace_normal()
                                .children(text.lines().map(|l| div().child(l.to_owned())).collect::<Vec<_>>()),
                        )
                        .when(ended, |d| {
                            d.child(
                                Button::new("vnc-reconnect")
                                    .primary()
                                    .label(t("RDP.ReconnectNow"))
                                    .on_click(cx.listener(|v, _, window, cx| v.reconnect(window, cx))),
                            )
                        }),
                )
            })
            // Found by the UI tests; nothing outside them.
            .test_support()
    }
}

#[cfg(test)]
mod tests {

    #[::core::prelude::v1::test]
    fn the_paste_keys_are_known() {
        let k = |s: &'static str| gpui_kit::Keystroke::parse(s).unwrap();
        for paste in ["ctrl-v", "cmd-v", "shift-ctrl-v", "shift-insert"] {
            assert!(super::is_paste(&k(paste)), "{paste}");
        }
        for other in ["v", "alt-v", "ctrl-alt-v", "insert", "ctrl-insert", "ctrl-c"] {
            assert!(!super::is_paste(&k(other)), "{other}");
        }
    }

    use super::*;

    #[::core::prelude::v1::test]
    fn the_remote_pointer_loses_its_premultiplication() {
        // Half-transparent white, premultiplied: 128 128 128 128.
        let png = pointer_png(&[128, 128, 128, 128, 0, 0, 255, 255], 2, 1).expect("a png");
        let back = image::load_from_memory_with_format(&png, image::ImageFormat::Png).unwrap().to_rgba8();
        assert_eq!(back.get_pixel(0, 0).0, [255, 255, 255, 128]);
        assert_eq!(back.get_pixel(1, 0).0, [255, 0, 0, 255]);
    }

    #[::core::prelude::v1::test]
    fn pictures_are_letterboxed() {
        let area = Bounds::new(point(px(0.), px(0.)), gpui_kit::size(px(200.), px(100.)));
        let b = letterbox(area, (100, 100));
        assert_eq!((b.origin.x, b.size.width, b.size.height), (px(50.), px(100.), px(100.)));
    }
}
