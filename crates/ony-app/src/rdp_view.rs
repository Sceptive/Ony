// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! An RDP tab: shows an `ony_rdp::Session`'s pictures and sends it the mouse and keys.
//! Ported from mRemoteNXT's `RDPView.swift`.
//!
//! The desktop is asked for at the tab's size in Retina pixels, and follows the tab as the
//! window changes unless the connection fixes the size (`Res1280x720`, `SmartSize`); a
//! picture of another size is scaled into the tab, letterboxed. Keys go through
//! `ony_rdp::keys` with the Mac's own key codes (`ony_platform::key_events`), so shortcuts
//! and console programs see real keys. Certificates are judged by `ony_rdp::trust`; the
//! person is asked only when neither the system nor a remembered fingerprint vouches.
//!
//! The remote's pointer is shown as a Mac pointer made from its picture while the mouse is
//! over the desktop (`ony_platform::cursor`; GPUI has only the system's shapes). Text and
//! pictures go both ways on the clipboard (`ony_platform::clipboard`, `ony_rdp::clipboard`).
//!
//! Not yet: files on the clipboard, the wait-for-the-server panel and the statistics window.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::channel::mpsc::{unbounded, UnboundedSender};
#[cfg(not(test))]
use futures::StreamExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use ony_rdp::idle::KeepAwake;
#[cfg(not(target_os = "macos"))]
use ony_rdp::keys::NamedKey;
use ony_rdp::keys::{CommandAsCtrl, KeySettings, KeyState, LayoutChoice, Modifiers};
#[cfg(target_os = "macos")]
use ony_rdp::keys::{MacKey, Match};
use ony_rdp::trust::{self, Policy, Store, Verdict};
use ony_rdp::{CertificateQuestion, Config, Event, Handler, Session};

use crate::dialogs::{self, Choice, Style};
use crate::prefs::Prefs;
use crate::strings::{t, tf};

/// The reconnect tries the engine makes before it gives up (RDPCore.c's count).
const RECONNECT_TRIES: u32 = 10;

/// "Keep remote desktops awake": how long the person's own input has to have stopped before
/// Ony moves the pointer in the session, and how often it moves it then (give or take, see
/// `ony_rdp::idle`). A minute of quiet is longer than a pause for thought and shorter than
/// any lock worth defeating; the moves are then well inside Windows' usual five.
#[cfg(not(test))]
const KEEP_AWAKE: (Duration, Duration) = (Duration::from_secs(60), Duration::from_secs(45));
/// In the tests, short enough that the suite is not held up by it.
#[cfg(test)]
const KEEP_AWAKE: (Duration, Duration) = (Duration::from_millis(80), Duration::from_millis(60));

/// How often the view looks at whether a nudge is due.
#[cfg(not(test))]
const KEEP_AWAKE_POLL: Duration = Duration::from_secs(5);
#[cfg(test)]
const KEEP_AWAKE_POLL: Duration = Duration::from_millis(20);

/// Once at launch: the key monitor RDP tabs read, OpenSSL's legacy provider (NTLM needs
/// MD4) and FreeRDP's log, verbose into the system's log folder when diagnostic logging is
/// on (~/Library/Logs/Ony on a Mac, the data folder's `logs` elsewhere).
pub fn init(cx: &mut App) {
    ony_platform::key_events::install();
    // In the app bundle the legacy provider sits in Contents/Frameworks; a build run from
    // target/ finds Homebrew's through OpenSSL's own path. The Linux packages carry their
    // OpenSSL too, with its modules in lib/ossl-modules (scripts/package-linux.sh); a build
    // run from target/, and the Flatpak, use the system's, which knows where its own are. On
    // Windows the provider is inside the static libcrypto (vcpkg.json), so there is nothing to
    // point it at.
    let bundled = if cfg!(target_os = "macos") {
        Some(("Frameworks", "legacy.dylib"))
    } else if cfg!(target_os = "linux") {
        Some(("lib/ossl-modules", "legacy.so"))
    } else {
        None
    }
    .and_then(|(folder, module)| {
        let dir = std::env::current_exe().ok()?.parent()?.parent()?.join(folder);
        dir.join(module).exists().then_some(dir)
    });
    ony_rdp::init_crypto(bundled.as_deref());
    let logs = log_folder();
    let on = Prefs::global(cx).diagnostic_logging();
    if on {
        let _ = std::fs::create_dir_all(&logs);
    }
    ony_rdp::set_diagnostic_logging(on, &logs);
}

/// Where the engine's diagnostic log goes: the folder each system keeps logs in.
pub(crate) fn log_folder() -> std::path::PathBuf {
    if cfg!(target_os = "macos") {
        if let Some(home) = std::env::var_os("HOME") {
            return std::path::PathBuf::from(home).join("Library/Logs/Ony");
        }
    } else if let Some(places) = ony_platform::paths::Places::detect() {
        // XDG keeps no folder for logs; they belong with the data, as the backups do.
        return places.data.join("logs");
    }
    std::env::temp_dir().join("ony-logs")
}

/// The certificates trusted with "Trust and Connect", one store for every window.
pub fn trust_store(data: &std::path::Path) -> Arc<Store> {
    static STORE: std::sync::OnceLock<Arc<Store>> = std::sync::OnceLock::new();
    STORE.get_or_init(|| Arc::new(Store::open(&data.join("rdp-certificates.json")))).clone()
}

/// The settings a connection's target depends on beyond the file: Settings' shared folder,
/// shared when the connection asks for drives and names none of its own, and whether a
/// connection's low colour depth is used as it says.
#[derive(Default)]
pub struct Local {
    pub shared_folder: String,
    pub use_color_depth: bool,
}

impl Local {
    pub fn of(prefs: &Prefs) -> Local {
        Local { shared_folder: prefs.shared_folder_path(), use_color_depth: prefs.rdp_use_connection_color_depth() }
    }
}

/// How the connection says the desktop should look and what it shares. 256 colours are used
/// as chosen; 15 and 16 bits only when Settings says to, since 16 is mRemoteNG's default and
/// most connections carry it unchosen; otherwise, and for 24 bits, the session is 32 bits,
/// which keeps the graphics pipeline.
pub fn display(c: &ony_core::ConfCons, node: ony_core::NodeId, use_color_depth: bool) -> ony_rdp::Display {
    let depth = ony_rdp::color_depth(c.rdp_colors(node)).unwrap_or(32);
    ony_rdp::Display {
        color_depth: match depth {
            8 => 8,
            15 | 16 if use_color_depth => depth,
            _ => 32,
        },
        wallpaper: c.rdp_switch(node, "DisplayWallpaper"),
        themes: c.rdp_switch(node, "DisplayThemes"),
        font_smoothing: c.rdp_switch(node, "EnableFontSmoothing"),
        desktop_composition: c.rdp_switch(node, "EnableDesktopComposition"),
        cache_bitmaps: c.rdp_switch(node, "CacheBitmaps"),
        clipboard: c.redirect_clipboard(node),
    }
}

/// What a connection of the file asks for.
pub fn target(doc: &ony_core::Document, node: ony_core::NodeId, local: &Local) -> Target {
    let shared_folder = local.shared_folder.as_str();
    let c = doc.cons();
    let user = crate::vault::username(doc, node);
    let (user, domain) = ony_rdp::split_account(&user, c.domain(node));
    let password = Some(crate::vault::password(doc, node)).filter(|p| !p.is_empty());
    let share = c.redirect_disk_drives(node).then(|| {
        let own = c.redirect_disk_drives_custom(node);
        if own.is_empty() {
            shared_folder.to_owned()
        } else {
            own.to_owned()
        }
    });
    let share = share.filter(|p| !p.is_empty()).map(std::path::PathBuf::from);
    let gateway = (c.gateway_usage_method(node) == "Always" || c.gateway_usage_method(node) == "Detect")
        .then(|| {
            let (host, port) = ony_rdp::split_host_port(c.gateway_hostname(node), 443);
            let same = c.gateway_use_connection_credentials(node) == "Yes";
            let (gu, gd, gp) = if same {
                (user.clone(), domain.clone(), password.clone().unwrap_or_default())
            } else {
                let (u, d) = ony_rdp::split_account(c.gateway_username(node), c.gateway_domain(node));
                (u, d, doc.decrypt_secret(c.gateway_encrypted_password(node)).unwrap_or_default())
            };
            ony_rdp::Gateway {
                host,
                port,
                detect: c.gateway_usage_method(node) == "Detect",
                same_credentials: same,
                user: gu,
                domain: gd,
                password: gp,
            }
        })
        .filter(|g| !g.host.is_empty());
    Target {
        name: c.get(node).map(|n| n.name().to_owned()).unwrap_or_default(),
        config: Config {
            host: c.hostname(node).trim().to_owned(),
            port: u16::try_from(c.port(node)).ok().filter(|p| *p > 0).unwrap_or(3389),
            user,
            domain,
            password,
            share,
            sound: ony_rdp::Sound::from_attribute(c.redirect_sound(node)),
            gateway,
            display: display(c, node, local.use_color_depth),
            ..Default::default()
        },
        resolution: c.resolution(node).to_owned(),
        automatic_resize: c.automatic_resize(node),
        authentication_level: c.rdp_authentication_level(node).to_owned(),
        keep_awake: c.rdp_keep_awake(node),
        keyboard_layout: c.rdp_keyboard_layout(node).and_then(LayoutChoice::parse),
        local_port: None,
    }
}

/// What an RDP tab tells its window.
pub enum RdpEvent {
    /// The session ended, failed connections included.
    Ended,
    /// It ended for want of a password, or of a user name too (`user`): the window asks,
    /// as it does for ssh, and answers with [`RdpView::sign_in`].
    AccountWanted { user: bool },
}

impl EventEmitter<RdpEvent> for RdpView {}

/// What a connection asks for, settled when the tab opens.
#[derive(Clone)]
pub struct Target {
    /// The connection's name, for the questions.
    pub name: String,
    pub config: Config,
    /// `Resolution`: FitToWindow, SmartSize, Fullscreen or Res<w>x<h>.
    pub resolution: String,
    pub automatic_resize: bool,
    /// `RDPAuthenticationLevel`.
    pub authentication_level: String,
    /// `OnyRdpKeepAwake`: this connection's answer about moving the pointer while nobody is
    /// using the tab. None: it does not say, so the preference decides.
    pub keep_awake: Option<bool>,
    /// `OnyRdpKeyboardLayout`: the layout this connection asks for. None: it does not say (or
    /// says something Ony does not know), so the preference decides.
    pub keyboard_layout: Option<LayoutChoice>,
    /// Connect to 127.0.0.1 on this port, an SSH tunnel's local end, while `config` keeps the
    /// server's own name and port: the certificate is checked, and remembered, as the
    /// server's. None: connect to the server itself.
    pub local_port: Option<u16>,
}

/// How the desktop is sized.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sizing {
    /// The tab's size, followed as it changes when `follows`.
    Fit { follows: bool },
    /// A size from the connection, scaled into the tab.
    Fixed(u32, u32),
    /// The tab's size when connecting, kept and scaled afterwards (mRemoteNG's SmartSize).
    Smart,
}

fn sizing(resolution: &str, automatic_resize: bool) -> Sizing {
    match resolution {
        "SmartSize" => Sizing::Smart,
        // The whole screen: the tab's size here, which full screen makes the screen's.
        "Fullscreen" => Sizing::Smart,
        r => match ony_rdp::fixed_size(r) {
            Some((w, h)) => Sizing::Fixed(w, h),
            None => Sizing::Fit { follows: automatic_resize },
        },
    }
}

#[derive(Clone, PartialEq, Debug)]
enum State {
    /// Waiting for the tab to have a size.
    Waiting,
    Connecting,
    Up,
    Reconnecting(u32),
    /// Ended, with what to say.
    Ended(String),
}

/// From the engine's thread to the tab.
enum Msg {
    Event(Event),
    Certificate { question: CertificateQuestion, verdict: Verdict, reply: SyncSender<bool> },
    Gateway { consent: bool, message: String, reply: SyncSender<bool> },
}

/// The session's [`Handler`]: certificates are judged here, on the engine's thread (the
/// system check can go to the network), and only a question reaches the tab.
struct Bridge {
    tx: UnboundedSender<Msg>,
    policy: Policy,
    store: Arc<Store>,
    /// Through a tunnel: the server's own name and port, which the engine knows only as
    /// 127.0.0.1 and the tunnel's port.
    server: Option<(String, u16)>,
}

impl Handler for Bridge {
    fn event(&self, event: Event) {
        let _ = self.tx.unbounded_send(Msg::Event(event));
    }

    fn verify_certificate(&self, mut question: CertificateQuestion) -> bool {
        if let (Some((host, port)), false) = (&self.server, question.gateway) {
            question.host = host.clone();
            question.port = *port;
        }
        let verdict = trust::evaluate(
            &question.pem,
            &question.host,
            question.port,
            self.policy,
            &self.store,
            trust::system_trusts,
        );
        match verdict {
            Verdict::Accept => true,
            Verdict::Reject => false,
            verdict => {
                let (reply, answer) = sync_channel(1);
                if self.tx.unbounded_send(Msg::Certificate { question, verdict, reply }).is_err() {
                    return false;
                }
                // The tab gone, or the question dropped unanswered: refused.
                answer.recv().unwrap_or(false)
            }
        }
    }

    fn gateway_message(&self, consent: bool, message: &str) -> bool {
        let (reply, answer) = sync_channel(1);
        if self.tx.unbounded_send(Msg::Gateway { consent, message: message.to_owned(), reply }).is_err() {
            return false;
        }
        answer.recv().unwrap_or(false)
    }
}

pub struct RdpView {
    target: Target,
    sizing: Sizing,
    session: Option<Session>,
    state: State,
    focus: FocusHandle,
    image: Option<Arc<RenderImage>>,
    /// The desktop size in remote pixels, once known.
    desktop: (u32, u32),
    /// Where the tab's area and the picture were last laid out.
    area: Bounds<Pixels>,
    picture: Bounds<Pixels>,
    /// The scale the session was asked at (100 = points, 200 = Retina pixels).
    scale_percent: u32,
    keys: KeyState,
    key_settings: KeySettings,
    /// What to say about the keyboard layout, shown with the first picture.
    keyboard_notice: Option<String>,
    notice: Option<String>,
    wheel: f32,
    resize: Option<Task<()>>,
    connected_once: bool,
    /// The last sign-in asked for asked for a user name too.
    asked_user: bool,
    store: Arc<Store>,
    tx: UnboundedSender<Msg>,
    /// The Mac clipboard's change count last announced to the remote; None: announce now.
    clipboard_seen: Option<i64>,
    /// The window is locked: the remote is offered nothing from this Mac's clipboard.
    clipboard_paused: bool,
    /// The remote's pointer as it sent it, and the shape made from it at `pointer_scale`
    /// points per remote pixel. None: the system's arrow.
    remote_pointer: Option<ony_rdp::Cursor>,
    pointer: Option<ony_platform::cursor::Shape>,
    pointer_scale: f32,
    /// Whether the remote's pointer is the one showing.
    pointer_shown: bool,
    _pump: Task<()>,
    _clipboard_poll: Task<()>,
    /// "Keep remote desktops awake": when to move the pointer, and the last time anything
    /// was moved — by the person (`last_input`) or by Ony (`last_nudge`).
    keep_awake: KeepAwake,
    last_input: Instant,
    last_nudge: Instant,
    /// Where the pointer was last sent, which a nudge moves on from.
    last_point: (i32, i32),
    _keep_awake_poll: Task<()>,
}

impl RdpView {
    pub fn new(target: Target, store: Arc<Store>, window: &mut Window, cx: &mut Context<Self>) -> RdpView {
        let (tx, mut rx) = unbounded::<Msg>();
        let pump = cx.spawn_in(window, async move |this, cx| {
            loop {
                // The engine's thread sends; in the UI tests GPUI's scheduler refuses wakeups
                // from other threads, so there the channel is polled on its clock instead.
                #[cfg(not(test))]
                let msg = rx.next().await;
                #[cfg(test)]
                let msg = loop {
                    match rx.try_recv() {
                        Ok(m) => break Some(m),
                        Err(futures::channel::mpsc::TryRecvError::Closed) => break None,
                        Err(_) => cx.background_executor().timer(Duration::from_millis(10)).await,
                    }
                };
                let Some(msg) = msg else { break };
                if this.update_in(cx, |view, window, cx| view.handle(msg, window, cx)).is_err() {
                    break;
                }
            }
        });
        let sizing = sizing(&target.resolution, target.automatic_resize);
        // What the Mac copies is offered to the remote, as mRemoteNXT does: the clipboard
        // has no change notice, so its change count is looked at a few times a second.
        let clipboard_poll = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(400)).await;
            if this.update(cx, |v, _| v.offer_clipboard()).is_err() {
                break;
            }
        });
        // The pointer moved for the person while they are away, if they asked for that.
        let keep_awake_poll = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(KEEP_AWAKE_POLL).await;
            if this.update(cx, |v, cx| v.keep_awake(cx)).is_err() {
                break;
            }
        });
        RdpView {
            target,
            sizing,
            session: None,
            state: State::Waiting,
            focus: cx.focus_handle(),
            image: None,
            desktop: (0, 0),
            area: Bounds::default(),
            picture: Bounds::default(),
            scale_percent: 100,
            keys: KeyState::default(),
            key_settings: KeySettings::default(),
            keyboard_notice: None,
            notice: None,
            wheel: 0.,
            resize: None,
            connected_once: false,
            asked_user: false,
            store,
            tx,
            clipboard_seen: None,
            clipboard_paused: false,
            remote_pointer: None,
            pointer: None,
            pointer_scale: 0.,
            pointer_shown: false,
            _pump: pump,
            _clipboard_poll: clipboard_poll,
            keep_awake: KeepAwake::new(KEEP_AWAKE.0, KEEP_AWAKE.1),
            last_input: Instant::now(),
            last_nudge: Instant::now(),
            last_point: (0, 0),
            _keep_awake_poll: keep_awake_poll,
        }
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    /// For the tests: whether a picture is shown, the desktop size, and where the picture is.
    /// Only the RDP suite reads it, and that runs where the engine is built.
    #[cfg(all(test, any(target_os = "macos", target_os = "linux", windows)))]
    pub(crate) fn shown(&self) -> (bool, (u32, u32), Bounds<Pixels>) {
        (self.image.is_some() && self.state == State::Up, self.desktop, self.picture)
    }

    /// The host the connection goes to, as the questions name it.
    pub fn host(&self) -> String {
        self.target.config.host.clone()
    }

    /// Whether the session was up at least once (a failed connection was not).
    pub fn connected_once(&self) -> bool {
        self.connected_once
    }

    /// Sends Ctrl+Alt+Del.
    pub fn send_ctrl_alt_del(&mut self) {
        self.person_acted();
        if let Some(s) = &self.session {
            s.ctrl_alt_del();
        }
    }

    /// Whether this session is to be kept awake: what the connection says, and failing that
    /// what Settings says.
    fn keep_awake_wanted(&self, cx: &App) -> bool {
        self.target.keep_awake.unwrap_or_else(|| Prefs::global(cx).rdp_keep_awake())
    }

    /// The person did something in the tab, so the session needs no help staying awake.
    fn person_acted(&mut self) {
        self.last_input = Instant::now();
    }

    /// Moves the pointer a few pixels when the person has been idle long enough and the
    /// setting asks for it, so the remote desktop does not lock itself while they are away.
    /// Only the pointer moves: see `ony_rdp::idle`.
    fn keep_awake(&mut self, cx: &mut Context<Self>) {
        if self.state != State::Up || !self.keep_awake_wanted(cx) {
            return;
        }
        let Some(session) = &self.session else { return };
        let now = Instant::now();
        if !self.keep_awake.due(now - self.last_input, now - self.last_nudge) {
            return;
        }
        let to = self.keep_awake.nudge(self.last_point, self.desktop);
        session.mouse_move(to.0, to.1);
        // Not last_input: the person is still away, however often Ony moves the pointer.
        self.last_point = to;
        self.last_nudge = now;
    }

    /// The desktop size to ask for in a tab of `area`, and the scale.
    fn wanted_size(&self, area: Bounds<Pixels>, scale_factor: f32, retina: bool) -> (u32, u32, u32) {
        if let Sizing::Fixed(w, h) = self.sizing {
            return (w, h, 100);
        }
        let scale = if retina { scale_factor } else { 1. };
        let (w, h) = ony_rdp::fit_size(f32::from(area.size.width) * scale, f32::from(area.size.height) * scale);
        (w, h, (scale * 100.).round() as u32)
    }

    /// Starts (or starts again) the session at the tab's size.
    fn start(&mut self, scale_factor: f32, cx: &mut Context<Self>) {
        let prefs = Prefs::global(cx);
        let (w, h, scale) = self.wanted_size(self.area, scale_factor, prefs.rdp_optimize_for_retina());
        let mut config = self.target.config.clone();
        config.width = w;
        config.height = h;
        config.scale_percent = scale;
        config.legacy_graphics =
            config.legacy_graphics || prefs.legacy_graphics_hosts().contains(&config.host.to_lowercase());
        // Through a tunnel: its local end. A gateway is not tunnelled, so none is used then.
        let server = self.target.local_port.map(|local| {
            let server = (config.host.clone(), config.port);
            config.host = "127.0.0.1".into();
            config.port = local;
            config.gateway = None;
            server
        });
        self.key_settings = KeySettings {
            // Only a Mac has an Option key that types characters of its own; elsewhere Alt
            // is Alt and the server hears it as one.
            option_sends_alt: cfg!(not(target_os = "macos")) || prefs.rdp_option_sends_alt(),
            command_as_ctrl: CommandAsCtrl::from_pref(&prefs.rdp_command_as_ctrl()),
            layout_exact: false,
            iso: ony_platform::key_events::keyboard_is_iso(),
        };
        // The layout goes out with the logon: without it the server reads key positions
        // through whatever layout the session happens to have. The connection's choice, else
        // Settings'.
        let layout = self
            .target
            .keyboard_layout
            .or_else(|| LayoutChoice::parse(&prefs.rdp_keyboard_layout()))
            .unwrap_or(LayoutChoice::Automatic);
        self.keyboard_notice = None;
        // A layout chosen is announced as it is, on every system. Typing goes by position only
        // where it is the Mac's own layout exactly; otherwise it goes out as characters, which
        // any layout types correctly.
        if let LayoutChoice::Layout(klid) = layout {
            config.keyboard_layout = Some(klid);
            #[cfg(target_os = "macos")]
            if prefs.rdp_scancode_typing() {
                let id = ony_platform::key_events::input_source_id().unwrap_or_default();
                if ony_rdp::keys::klid_for_input_source(&id) == Some((klid, Match::Exact)) {
                    self.key_settings.layout_exact = true;
                } else {
                    let name = ony_rdp::keys::layout_name(klid).unwrap_or_default();
                    self.keyboard_notice = Some(tf("Ony.Keyboard.Chosen", &[name]));
                }
            }
        }
        // Automatic, off macOS, is left alone: GPUI reports a key by name and not by position
        // (gpui-pre 0.3.16), so Ony cannot say which key was pressed, only what it types.
        // Typing goes out as characters, which every layout types correctly; announcing a
        // layout would only make the server read those characters as other keys. The
        // development plan's risk 2 is the GPUI patch that would settle it.
        #[cfg(target_os = "macos")]
        if layout == LayoutChoice::Automatic && prefs.rdp_scancode_typing() {
            let id = ony_platform::key_events::input_source_id().unwrap_or_default();
            let name = id.rsplit('.').next().unwrap_or("?").to_owned();
            match ony_rdp::keys::klid_for_input_source(&id) {
                Some((klid, m)) => {
                    config.keyboard_layout = Some(klid);
                    self.key_settings.layout_exact = m == Match::Exact;
                    if m == Match::Closest {
                        self.keyboard_notice = Some(tf("Keyboard.Closest", &[&name]));
                    }
                }
                None => self.keyboard_notice = Some(tf("Keyboard.Unknown", &[&name])),
            }
        }
        let policy = Policy::from_pref(&prefs.rdp_server_verification()).effective(&self.target.authentication_level);
        let bridge = Arc::new(Bridge { tx: self.tx.clone(), policy, store: self.store.clone(), server });
        self.desktop = (w, h);
        self.scale_percent = scale;
        self.keys = KeyState::default();
        self.clipboard_seen = None;
        self.set_remote_pointer(None);
        match Session::start(&config, bridge) {
            Ok(s) => {
                self.session = Some(s);
                self.state = State::Connecting;
            }
            Err(e) => self.state = State::Ended(e.to_string()),
        }
        cx.notify();
    }

    /// The connection's settings changed in the file: the next connection (this tab's own
    /// Reconnect, or the engine's after a legacy-graphics hint) uses them.
    pub fn set_target(&mut self, target: Target) {
        self.sizing = sizing(&target.resolution, target.automatic_resize);
        self.target = target;
    }

    /// Whether the session has ended (and not to be tried again by the engine).
    pub fn ended(&self) -> bool {
        matches!(self.state, State::Ended(_))
    }

    /// Connects again in this tab.
    pub fn reconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.session = None;
        self.state = State::Waiting;
        self.start(window.scale_factor(), cx);
        window.focus(&self.focus, cx);
    }

    fn handle(&mut self, msg: Msg, window: &mut Window, cx: &mut Context<Self>) {
        match msg {
            Msg::Event(e) => self.event(e, window, cx),
            Msg::Certificate { question, verdict, reply } => self.ask_certificate(question, verdict, reply, window, cx),
            Msg::Gateway { consent, message, reply } => {
                let reply = Rc::new(RefCell::new(Some(reply)));
                let answer = move |yes: bool| {
                    let reply = reply.clone();
                    move |_: &mut Window, _: &mut App| {
                        if let Some(r) = reply.borrow_mut().take() {
                            let _ = r.send(yes);
                        }
                    }
                };
                let choices = if consent {
                    vec![
                        Choice::new(t("Gateway.Accept"), Style::Primary, answer(true)),
                        Choice::cancel(t("Gateway.Decline")),
                    ]
                } else {
                    vec![Choice::new(t("Gateway.OK"), Style::Primary, answer(true))]
                };
                dialogs::ask(window, cx, tf("Gateway.MessageTitle", &[&self.target.name]), message, choices);
            }
        }
    }

    fn event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Connected { width, height } => {
                self.desktop = (width, height);
                self.connected_once = true;
                self.state = State::Up;
            }
            Event::Frame => {
                self.take_frame(window);
                if matches!(self.state, State::Connecting | State::Reconnecting(_)) {
                    self.state = State::Up;
                }
                if let Some(n) = self.keyboard_notice.take() {
                    self.show_notice(n, cx);
                }
            }
            Event::Reconnecting(n) => self.state = State::Reconnecting(n),
            Event::Disconnected { error, reason } => {
                let wanted = self.account_wanted(reason.as_deref());
                let text = match (reason, error) {
                    (Some(r), Some(e)) => format!("{}\n{e}", t(&r)),
                    (Some(r), None) => t(&r).to_owned(),
                    (None, Some(e)) => e,
                    (None, None) => t("RDP.Disconnected").to_owned(),
                };
                self.state = State::Ended(text);
                self.release_keys();
                self.set_remote_pointer(None);
                cx.emit(RdpEvent::Ended);
                if let Some(user) = wanted {
                    self.asked_user = user;
                    cx.emit(RdpEvent::AccountWanted { user });
                }
            }
            Event::LegacyGraphicsSuggested => {
                // The pipeline went out before the server said what it is, so this
                // connection cannot be saved: connect again on the classic path.
                let host = self.target.config.host.clone();
                Prefs::update(cx, |p| p.add_legacy_graphics_host(&host));
                self.show_notice(t("Status.ReconnectingLegacyGraphics").to_owned(), cx);
                self.reconnect(window, cx);
            }
            Event::Cursor(c) => {
                self.set_remote_pointer(match c {
                    ony_rdp::Cursor::Default => None,
                    c => Some(c),
                });
                return;
            }
            // The engine fetches what the remote copied itself (text first), and it comes
            // as RemoteClipboardData.
            Event::RemoteClipboard { .. } => return,
            Event::RemoteClipboardData { format, data } => {
                self.take_remote_clipboard(format, &data);
                return;
            }
            Event::ClipboardWanted { format } => {
                self.give_clipboard(format);
                return;
            }
            // Offered again when the channel is back.
            Event::ClipboardClosed => {
                self.clipboard_seen = None;
                return;
            }
        }
        cx.notify();
    }

    /// Whether a connection that ended for `reason` is to be given an account typed in, and
    /// whether with a user name: none was set, or the one set was refused.
    fn account_wanted(&self, reason: Option<&str>) -> Option<bool> {
        let no_user = self.target.config.user.is_empty();
        match reason? {
            "RDP.Reason.NoPassword" => Some(no_user),
            "RDP.Reason.NoUser" => Some(true),
            "RDP.Reason.BadCredentials" => Some(self.asked_user || no_user),
            _ => None,
        }
    }

    /// Connects again with the account typed in: the user name (DOMAIN\user or
    /// user@domain) when it was asked for. Kept for this tab only, never written to the file.
    pub fn sign_in(&mut self, user: Option<String>, password: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(user) = user {
            let (user, domain) = ony_rdp::split_account(&user, &self.target.config.domain);
            self.target.config.user = user;
            self.target.config.domain = domain;
        }
        self.target.config.password = Some(password);
        self.reconnect(window, cx);
    }

    /// Stops offering the Mac's clipboard to the remote while the window is locked, or starts
    /// again. What the remote copies still arrives.
    pub fn pause_clipboard(&mut self, paused: bool) {
        if self.clipboard_paused == paused {
            return;
        }
        self.clipboard_paused = paused;
        if let (Some(s), State::Up, true) = (&self.session, &self.state, paused) {
            // What was offered before the lock is taken back.
            s.announce_clipboard(false, false);
        }
        self.clipboard_seen = None;
    }

    #[cfg(test)]
    pub(crate) fn clipboard_paused(&self) -> bool {
        self.clipboard_paused
    }

    /// Tells the remote what the Mac's clipboard holds, when it changed since it was last
    /// told. Kept for later while the channel is not up. A password (see
    /// `ony_platform::clipboard::Kinds::concealed`) is not offered: the remote is told the
    /// clipboard is empty, so a paste there cannot fetch it.
    fn offer_clipboard(&mut self) {
        let (Some(s), State::Up) = (&self.session, &self.state) else { return };
        // Paused while locked; with the connection's clipboard off there is no channel.
        if self.clipboard_paused || !self.target.config.display.clipboard {
            return;
        }
        let Some(count) = ony_platform::clipboard::change_count() else { return };
        if self.clipboard_seen == Some(count) {
            return;
        }
        let kinds = ony_platform::clipboard::kinds();
        let shared = kinds.shareable();
        if s.announce_clipboard(shared && kinds.text, shared && kinds.image) {
            self.clipboard_seen = Some(count);
        }
    }

    /// The remote pastes: the Mac's clipboard in the format it asked for, or nothing. Nothing
    /// while the window is locked or when the clipboard holds a password: what was offered
    /// before may since have been replaced by one.
    fn give_clipboard(&self, format: u32) {
        let Some(s) = &self.session else { return };
        if self.clipboard_paused || ony_platform::clipboard::concealed() {
            s.provide_clipboard(None);
            return;
        }
        let data = match format {
            ony_rdp::CF_UNICODETEXT => {
                ony_platform::clipboard::read_text().map(|t| ony_rdp::clipboard::text_to_remote(&t))
            }
            ony_rdp::CF_DIB | ony_rdp::CF_DIBV5 => {
                ony_platform::clipboard::read_bmp().and_then(|b| ony_rdp::clipboard::bmp_to_dib(&b))
            }
            _ => None,
        };
        s.provide_clipboard(data.as_deref());
    }

    /// What the remote copied, onto the Mac's clipboard. Not offered back to the remote.
    fn take_remote_clipboard(&mut self, format: u32, data: &[u8]) {
        let written = match format {
            ony_rdp::CF_UNICODETEXT => ony_platform::clipboard::write_text(&ony_rdp::clipboard::text_from_remote(data)),
            ony_rdp::CF_DIB | ony_rdp::CF_DIBV5 => {
                ony_rdp::clipboard::dib_to_bmp(data).is_some_and(|b| ony_platform::clipboard::write_bmp(&b))
            }
            _ => false,
        };
        if written {
            self.clipboard_seen = ony_platform::clipboard::change_count();
        }
    }

    /// The remote's pointer changed: None is the system's arrow.
    fn set_remote_pointer(&mut self, pointer: Option<ony_rdp::Cursor>) {
        self.remote_pointer = pointer;
        self.pointer = None;
        self.pointer_scale = 0.;
        if self.pointer_shown {
            self.show_pointer();
        }
    }

    /// Shows the remote's pointer (over the picture), made at the picture's scale.
    fn show_pointer(&mut self) {
        let scale = if self.desktop.0 > 0 { f32::from(self.picture.size.width) / self.desktop.0 as f32 } else { 1. };
        if self.pointer.is_none() || (scale - self.pointer_scale).abs() > 0.001 {
            self.pointer = self.remote_pointer.as_ref().and_then(|c| pointer_shape(c, scale));
            self.pointer_scale = scale;
        }
        match &self.pointer {
            Some(p) => p.set(),
            None => ony_platform::cursor::set_arrow(),
        }
        self.pointer_shown = true;
    }

    /// The system's arrow again, when the mouse leaves the picture.
    fn hide_pointer(&mut self) {
        if self.pointer_shown {
            ony_platform::cursor::set_arrow();
            self.pointer_shown = false;
        }
    }

    /// The newest picture, as an image GPUI can draw. The engine's alpha is not the
    /// desktop's (it is 0 in places), so it is made opaque.
    fn take_frame(&mut self, window: &mut Window) {
        let Some(session) = &self.session else { return };
        let image = session.frames().with(|f| {
            if f.width == 0 || f.height == 0 || f.bgra.len() < (f.stride * (f.height - 1) + f.width * 4) as usize {
                return None;
            }
            let row = f.width as usize * 4;
            let mut pixels = Vec::with_capacity(row * f.height as usize);
            if f.stride as usize == row {
                pixels.extend_from_slice(&f.bgra[..row * f.height as usize]);
            } else {
                for y in 0..f.height as usize {
                    pixels.extend_from_slice(&f.bgra[y * f.stride as usize..][..row]);
                }
            }
            opaque(&mut pixels);
            // GPUI keeps images as B G R A in an RgbaImage's buffer.
            let buffer = image::RgbaImage::from_raw(f.width, f.height, pixels)?;
            Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
        });
        if let Some(image) = image {
            if let Some(old) = self.image.replace(image) {
                let _ = window.drop_image(old);
            }
        }
    }

    fn show_notice(&mut self, text: String, cx: &mut Context<Self>) {
        self.notice = Some(text.clone());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(7)).await;
            let _ = this.update(cx, |v, cx| {
                if v.notice.as_deref() == Some(text.as_str()) {
                    v.notice = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn ask_certificate(
        &mut self,
        q: CertificateQuestion,
        verdict: Verdict,
        reply: SyncSender<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (info, previous) = match verdict {
            Verdict::AskNew(info) => (info, None),
            Verdict::AskChanged { info, previous } => (info, Some(previous)),
            Verdict::Accept => {
                let _ = reply.send(true);
                return;
            }
            Verdict::Reject => {
                let _ = reply.send(false);
                return;
            }
        };
        let target = if q.gateway { tf("Cert.GatewayTarget", &[&q.host]) } else { q.host.clone() };
        let date = |s: Option<i64>| s.map(format_date).unwrap_or_else(|| "?".into());
        let mut details = tf(
            "Cert.Details",
            &[&info.subject, &info.issuer, &date(info.not_before), &date(info.not_after), &info.fingerprint],
        );
        if info.self_signed {
            details += &format!("\n\n{}", t("Cert.SelfSigned"));
        }
        let reply = Rc::new(RefCell::new(Some(reply)));
        let store = self.store.clone();
        let key = trust::store_key(&q.host, q.port);
        let answer = move |yes: bool, remember: bool| {
            let (reply, store, key, info) = (reply.clone(), store.clone(), key.clone(), info.clone());
            move |_: &mut Window, _: &mut App| {
                if remember {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0);
                    let _ = store.remember(&key, &info, now);
                }
                if let Some(r) = reply.borrow_mut().take() {
                    let _ = r.send(yes);
                }
            }
        };
        let name = self.target.name.clone();
        match previous {
            Some(previous) => {
                let body = format!(
                    "{}\n\n{details}\n\n{}",
                    t("Cert.ChangedBody"),
                    tf("Cert.PreviousFingerprint", &[&previous])
                );
                // Changed: the dangerous case; refusing comes first.
                dialogs::ask(
                    window,
                    cx,
                    tf("Cert.ChangedTitle", &[&target, &name]),
                    body,
                    vec![
                        Choice::cancel(t("Cert.Cancel")),
                        Choice::new(t("Cert.TrustNew"), Style::Danger, answer(true, true)),
                    ],
                );
            }
            None => {
                let body = format!("{}\n\n{details}", t("Cert.NewBody"));
                dialogs::ask(
                    window,
                    cx,
                    tf("Cert.NewTitle", &[&target, &name]),
                    body,
                    vec![
                        Choice::cancel(t("Cert.Cancel")),
                        Choice::new(t("Cert.ConnectOnce"), Style::Plain, answer(true, false)),
                        Choice::new(t("Cert.TrustAndRemember"), Style::Primary, answer(true, true)),
                    ],
                );
            }
        }
    }

    /// The tab's area changed: start, or follow it with the desktop (debounced).
    fn laid_out(&mut self, area: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let changed = area.size != self.area.size;
        self.area = area;
        if area.size.width < px(100.) || area.size.height < px(100.) {
            return;
        }
        if self.state == State::Waiting && self.session.is_none() {
            self.start(window.scale_factor(), cx);
            return;
        }
        if !changed || self.sizing != (Sizing::Fit { follows: true }) || self.state != State::Up {
            return;
        }
        let (w, h, scale) = self.wanted_size(area, window.scale_factor(), Prefs::global(cx).rdp_optimize_for_retina());
        if (w, h) == self.desktop {
            return;
        }
        self.resize = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(300)).await;
            let _ = this.update(cx, |v, _| {
                if let Some(s) = &v.session {
                    v.desktop = (w, h);
                    s.resize(w, h, scale);
                }
            });
        }));
    }

    /// A point in the window to the desktop's pixels.
    fn remote_point(&self, p: Point<Pixels>) -> (i32, i32) {
        let b = self.picture;
        let (dw, dh) = self.desktop;
        if b.size.width <= px(0.) || b.size.height <= px(0.) || dw == 0 || dh == 0 {
            return (0, 0);
        }
        let nx = f32::from(p.x - b.origin.x) / f32::from(b.size.width);
        let ny = f32::from(p.y - b.origin.y) / f32::from(b.size.height);
        let x = (nx * dw as f32).round().clamp(0., dw as f32 - 1.) as i32;
        let y = (ny * dh as f32).round().clamp(0., dh as f32 - 1.) as i32;
        (x, y)
    }

    fn button(b: MouseButton) -> Option<i32> {
        match b {
            MouseButton::Left => Some(1),
            MouseButton::Right => Some(2),
            MouseButton::Middle => Some(3),
            _ => None,
        }
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.person_acted();
        let (Some(s), Some(b)) = (&self.session, Self::button(e.button)) else { return };
        let (x, y) = self.remote_point(e.position);
        self.last_point = (x, y);
        s.mouse_button(b, true, x, y);
        cx.stop_propagation();
    }

    fn mouse_up(&mut self, e: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.person_acted();
        let (Some(s), Some(b)) = (&self.session, Self::button(e.button)) else { return };
        let (x, y) = self.remote_point(e.position);
        self.last_point = (x, y);
        s.mouse_button(b, false, x, y);
        cx.stop_propagation();
    }

    fn mouse_move(&mut self, e: &MouseMoveEvent, _: &mut Window, _: &mut Context<Self>) {
        let over = self.picture.contains(&e.position) && self.state == State::Up;
        if over {
            // Every move: AppKit puts GPUI's arrow back whenever the window's cursor
            // rectangles are redone.
            self.show_pointer();
        } else {
            self.hide_pointer();
        }
        if !self.picture.contains(&e.position) && e.pressed_button.is_none() {
            return;
        }
        self.person_acted();
        if let Some(s) = &self.session {
            let (x, y) = self.remote_point(e.position);
            self.last_point = (x, y);
            s.mouse_move(x, y);
        }
    }

    fn scroll(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.person_acted();
        let Some(s) = &self.session else { return };
        // Lines as they are; a trackpad's pixels in notches of about a line.
        self.wheel += match e.delta {
            ScrollDelta::Lines(d) => d.y,
            ScrollDelta::Pixels(d) => f32::from(d.y) / 20.,
        };
        let steps = self.wheel.trunc();
        if steps != 0. {
            self.wheel -= steps;
            let (x, y) = self.remote_point(e.position);
            s.scroll(steps as i32, x, y);
        }
        cx.stop_propagation();
    }

    /// The key event AppKit recorded for the one GPUI is handling.
    #[cfg(target_os = "macos")]
    fn mac_key(down: bool) -> Option<MacKey> {
        let raw = ony_platform::key_events::last()?;
        (!raw.flags_changed).then(|| MacKey {
            code: raw.code,
            down,
            modifiers: Modifiers::from_ns_flags(raw.flags),
            characters: raw.characters,
            characters_ignoring: raw.characters_ignoring,
        })
    }

    /// The key as GPUI gives it, where no key monitor of the system's own stands behind it.
    /// A key held with Super is the window manager's or the app's, never the session's.
    #[cfg(not(target_os = "macos"))]
    fn named_key(keystroke: &Keystroke, down: bool) -> Option<NamedKey> {
        (!keystroke.modifiers.platform).then(|| NamedKey {
            name: keystroke.key.clone(),
            down,
            modifiers: engine_modifiers(&keystroke.modifiers),
            text: keystroke.key_char.clone().unwrap_or_default(),
        })
    }

    /// Sends one key press or release to the server. False: nothing was sent, so the key is
    /// still the window's.
    #[cfg(target_os = "macos")]
    fn send_key(&mut self, _keystroke: &Keystroke, down: bool) -> bool {
        self.person_acted();
        let (Some(s), Some(k)) = (&self.session, Self::mac_key(down)) else { return false };
        s.send(&self.keys.key(&k, &self.key_settings));
        true
    }

    #[cfg(not(target_os = "macos"))]
    fn send_key(&mut self, keystroke: &Keystroke, down: bool) -> bool {
        self.person_acted();
        let (Some(s), Some(k)) = (&self.session, Self::named_key(keystroke, down)) else { return false };
        s.send(&self.keys.named_key(&k, &self.key_settings));
        true
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.send_key(&event.keystroke, true) {
            cx.stop_propagation();
        }
    }

    fn key_up(&mut self, event: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.send_key(&event.keystroke, false) {
            cx.stop_propagation();
        }
    }

    fn modifiers_changed(&mut self, event: &ModifiersChangedEvent, _: &mut Window, _: &mut Context<Self>) {
        let Some(s) = &self.session else { return };
        #[cfg(target_os = "macos")]
        let modifiers = {
            let _ = event;
            let Some(raw) = ony_platform::key_events::last() else { return };
            Modifiers::from_ns_flags(raw.flags)
        };
        #[cfg(not(target_os = "macos"))]
        let modifiers = engine_modifiers(&event.modifiers);
        s.send(&self.keys.modifiers_changed(modifiers, &self.key_settings));
    }

    /// Lets go of every modifier the server holds, so none sticks when the tab loses the keyboard.
    fn release_keys(&mut self) {
        let actions = self.keys.release_all();
        if let Some(s) = &self.session {
            s.send(&actions);
        }
    }
}

impl Drop for RdpView {
    fn drop(&mut self) {
        // The session closes as it drops; the engine's thread ends in the background.
        self.session.take();
    }
}

/// GPUI's modifiers as the engine reads them. Alt stands for the Mac's Option, and Super is
/// the system's: the engine never hears it.
#[cfg(not(target_os = "macos"))]
fn engine_modifiers(m: &gpui_kit::Modifiers) -> Modifiers {
    Modifiers { control: m.control, shift: m.shift, option: m.alt, ..Default::default() }
}

/// The remote's pointer as a Mac pointer, `scale` points per remote pixel.
fn pointer_shape(c: &ony_rdp::Cursor, scale: f32) -> Option<ony_platform::cursor::Shape> {
    let ony_rdp::Cursor::Shape { bgra, width, height, hot_x, hot_y } = c else {
        return ony_platform::cursor::Shape::hidden();
    };
    let png = pointer_png(bgra, *width, *height)?;
    let s = f64::from(scale.max(0.01));
    ony_platform::cursor::Shape::from_png(
        &png,
        f64::from(*width) * s,
        f64::from(*height) * s,
        (f64::from(*hot_x) * s, f64::from(*hot_y) * s),
    )
}

/// B G R A with straight alpha as a PNG.
fn pointer_png(bgra: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    if width == 0 || height == 0 || bgra.len() < (width * height * 4) as usize {
        return None;
    }
    let mut rgba = bgra[..(width * height * 4) as usize].to_vec();
    for px in rgba.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    let image = image::RgbaImage::from_raw(width, height, rgba)?;
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

/// Every pixel's alpha to 255.
fn opaque(pixels: &mut [u8]) {
    for px in pixels.as_chunks_mut::<4>().0 {
        px[3] = 0xFF;
    }
}

/// Seconds since 1970 as a date, YYYY-MM-DD (UTC).
fn format_date(seconds: i64) -> String {
    // Howard Hinnant's civil_from_days.
    let z = seconds.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Where a picture of `size` goes in `area`: as large as fits, centred.
fn letterbox(area: Bounds<Pixels>, size: (u32, u32)) -> Bounds<Pixels> {
    let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
    let (aw, ah) = (f32::from(area.size.width), f32::from(area.size.height));
    let s = (aw / w).min(ah / h);
    let (dw, dh) = (w * s, h * s);
    Bounds::new(
        point(area.origin.x + px((aw - dw) / 2.), area.origin.y + px((ah - dh) / 2.)),
        gpui_kit::size(px(dw), px(dh)),
    )
}

impl Render for RdpView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let image = self.image.clone();
        let desktop = self.desktop;
        // Lost focus: no modifier may stay down on the server.
        if !self.focus.is_focused(window) && self.session.is_some() {
            let actions = self.keys.release_all();
            if let (Some(s), false) = (&self.session, actions.is_empty()) {
                s.send(&actions);
            }
        }
        let picture = canvas(
            {
                let entity = entity.clone();
                move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
                    entity.update(cx, |v, cx| {
                        v.picture = letterbox(bounds, if v.desktop.0 > 0 { v.desktop } else { (1, 1) });
                        v.laid_out(bounds, window, cx);
                    });
                }
            },
            move |bounds, (), window, _| {
                if let Some(image) = image {
                    let size = image.size(0);
                    let at = letterbox(bounds, (size.width.0 as u32, size.height.0 as u32));
                    let _ = window.paint_image(at, at, Corners::default(), image, 0, false);
                }
                let _ = desktop;
            },
        )
        .size_full();

        let host = self.target.config.host.clone();
        let status: Option<(String, bool)> = match &self.state {
            State::Waiting | State::Connecting if self.image.is_none() => Some((tf("VNC.Connecting", &[&host]), false)),
            State::Reconnecting(0) => Some((tf("RDP.Reconnecting", &[&host]), false)),
            State::Reconnecting(n) => {
                Some((tf("RDP.ReconnectingAttempt", &[&host, &n.to_string(), &RECONNECT_TRIES.to_string()]), false))
            }
            State::Ended(text) => Some((text.clone(), true)),
            _ => None,
        };
        let notice = self.notice.clone();

        div()
            .id("rdp")
            .track_focus(&self.focus)
            .key_context("Rdp")
            .on_key_down(cx.listener(Self::key_down))
            .on_key_up(cx.listener(Self::key_up))
            .on_modifiers_changed(cx.listener(Self::modifiers_changed))
            .on_action(cx.listener(|v, _: &crate::app::SendCtrlAltDel, _, _| v.send_ctrl_alt_del()))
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
            .bg(rgb(0x000000))
            .child(picture)
            .when_some(notice, |d, n| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .px_4()
                        .py_2()
                        .bg(rgba(0x000000c0))
                        .text_color(rgb(0xffffff))
                        .text_sm()
                        .text_center()
                        .child(n),
                )
            })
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
                                Button::new("rdp-reconnect")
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
    use super::*;

    /// Through a tunnel the engine sees 127.0.0.1 and the tunnel's port; the certificate is
    /// judged, and remembered, as the server's own name and port.
    #[::core::prelude::v1::test]
    fn through_a_tunnel_a_certificate_is_judged_as_the_servers() {
        let pem = include_str!("../../ony-rdp/tests/rdp-test-cert.pem");
        let store = Arc::new(Store::in_memory());
        let never = |_: &[Vec<u8>], _: &str| false;
        let Verdict::AskNew(info) = trust::evaluate(pem, "db.example", 3389, Policy::Ask, &store, never) else {
            panic!("a self-signed certificate is asked about")
        };
        store.remember(&trust::store_key("db.example", 3389), &info, 0).unwrap();
        let question =
            || CertificateQuestion { pem: pem.into(), host: "127.0.0.1".into(), port: 50000, gateway: false };

        // A tab that would ask has no one to ask here, so asking reads as refusing.
        let (tx, rx) = unbounded();
        drop(rx);
        let tunnelled = Bridge {
            tx: tx.clone(),
            policy: Policy::Ask,
            store: store.clone(),
            server: Some(("db.example".into(), 3389)),
        };
        assert!(tunnelled.verify_certificate(question()), "remembered for db.example:3389");
        let direct = Bridge { tx, policy: Policy::Ask, store, server: None };
        assert!(!direct.verify_certificate(question()), "nothing is remembered for 127.0.0.1:50000");
    }

    /// Colour depth: 256 colours as chosen, 15 and 16 bits only when Settings asks for them,
    /// otherwise 32, and 24 bits as 32; the switches and the clipboard as the connection says.
    #[::core::prelude::v1::test]
    fn the_connection_decides_the_display_and_settings_the_low_colour() {
        let mut c = ony_core::ConfCons::new("AES", "GCM", 1000, false, "", "2.6");
        let mut node = ony_core::Node::new("r", "rdp", false, Default::default());
        node.set_attr("Protocol", "RDP");
        let n = c.insert(node);
        assert!(c.place(n, None, None));
        let set = |c: &mut ony_core::ConfCons, k: &str, v: &str| c.get_mut(n).unwrap().set_attr(k, v);
        // mRemoteNG's defaults: 16 bits, no extras, a shared clipboard.
        let d = display(&c, n, false);
        assert_eq!(d.color_depth, 32, "16 bits read as 32 unless Settings says otherwise");
        assert!(!d.wallpaper && !d.themes && !d.font_smoothing && !d.desktop_composition && !d.cache_bitmaps);
        assert!(d.clipboard);
        assert_eq!(display(&c, n, true).color_depth, 16);
        for (colors, off, on) in
            [("Colors256", 8, 8), ("Colors15Bit", 32, 15), ("Colors24Bit", 32, 32), ("Colors32Bit", 32, 32)]
        {
            set(&mut c, "Colors", colors);
            assert_eq!((display(&c, n, false).color_depth, display(&c, n, true).color_depth), (off, on), "{colors}");
        }
        for k in
            ["DisplayWallpaper", "DisplayThemes", "EnableFontSmoothing", "EnableDesktopComposition", "CacheBitmaps"]
        {
            set(&mut c, k, "true");
        }
        set(&mut c, "RedirectClipboard", "false");
        let d = display(&c, n, false);
        assert!(d.wallpaper && d.themes && d.font_smoothing && d.desktop_composition && d.cache_bitmaps);
        assert!(!d.clipboard);
    }

    #[::core::prelude::v1::test]
    fn the_remote_pointer_becomes_a_png_with_its_colours_and_alpha() {
        // One blue pixel, half transparent; one red, opaque. B G R A.
        let png = pointer_png(&[255, 0, 0, 128, 0, 0, 255, 255], 2, 1).expect("a png");
        let back = image::load_from_memory_with_format(&png, image::ImageFormat::Png).unwrap().to_rgba8();
        assert_eq!(back.get_pixel(0, 0).0, [0, 0, 255, 128]);
        assert_eq!(back.get_pixel(1, 0).0, [255, 0, 0, 255]);
        assert_eq!(pointer_png(&[0; 4], 2, 1), None);
    }

    #[::core::prelude::v1::test]
    fn dates() {
        assert_eq!(format_date(0), "1970-01-01");
        assert_eq!(format_date(1_798_761_600), "2027-01-01");
        assert_eq!(format_date(951_782_400), "2000-02-29");
    }

    #[::core::prelude::v1::test]
    fn the_resolution_decides_the_sizing() {
        assert_eq!(sizing("FitToWindow", true), Sizing::Fit { follows: true });
        assert_eq!(sizing("FitToWindow", false), Sizing::Fit { follows: false });
        assert_eq!(sizing("", true), Sizing::Fit { follows: true });
        assert_eq!(sizing("SmartSize", true), Sizing::Smart);
        assert_eq!(sizing("Res1280x720", true), Sizing::Fixed(1280, 720));
    }

    #[::core::prelude::v1::test]
    fn pictures_are_letterboxed() {
        let area = Bounds::new(point(px(0.), px(0.)), gpui_kit::size(px(200.), px(100.)));
        let b = letterbox(area, (100, 100));
        assert_eq!((b.origin.x, b.size.width, b.size.height), (px(50.), px(100.), px(100.)));
    }
}
