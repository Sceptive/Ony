// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! WebView2 for one connection, as `mac.rs` has WKWebView: the same events, the certificate
//! question for the connection's own host only, its logon for its own host only.
//!
//! WebView2 starts in the background: [`WebView::new`] asks for its environment and returns,
//! and the view is made when the thread's message loop delivers the answer (GPUI's, or the
//! test's). Until then what the tab asks of it (an address, a place, focus) is kept and done
//! when it is there. Nothing here runs a message loop of its own.
//!
//! The view is a child window. It starts in a hidden window of Ony's (one per thread), and
//! [`WebView::show`] moves it into the window it is shown in, at a place in that window's
//! client area; [`WebView::hide`] hides it. Being a window of its own, it is drawn above the
//! GPUI content beneath it: the tab hides it while something has to be drawn over it.
//!
//! Everything runs on the thread that made the view, which must be a COM single-threaded
//! apartment with a message loop: [`WebView::new`] returns None on any other.

use std::cell::{Cell, RefCell};
use std::num::NonZeroIsize;
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use ::windows::core::{w, Interface, BOOL, HSTRING, PCWSTR, PWSTR};
use ::windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, RPC_E_CHANGED_MODE, WPARAM};
use ::windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use ::windows::Win32::System::LibraryLoader::GetModuleHandleW;
use ::windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, SetFocus, VK_CONTROL, VK_MENU, VK_SHIFT};
use ::windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, RegisterClassW, WINDOW_EX_STYLE, WNDCLASSW, WS_POPUP,
};
use base64::Engine;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    take_pwstr, AcceleratorKeyPressedEventHandler, BasicAuthenticationRequestedEventHandler,
    CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, DocumentTitleChangedEventHandler, ExecuteScriptCompletedHandler,
    FocusChangedEventHandler, HistoryChangedEventHandler, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler, ServerCertificateErrorDetectedEventHandler,
    SourceChangedEventHandler,
};

use crate::{fingerprint, host_of_url, same_host, Key, Logon, Storage};

/// What the web view tells the tab, on its thread.
pub enum Event {
    /// A page started loading: an earlier failure no longer applies.
    Started,
    /// The address, the title, loading or the history changed.
    Changed,
    /// A page did not load. The reason is the key of its text in Ony's strings
    /// ("Ony.Web.Error.…"): WebView2 gives a status, not words.
    Failed(String),
    /// The connection's host presented a certificate the system rejects. The request waits
    /// for [`CertificateQuestion::answer`].
    Certificate(CertificateQuestion),
    /// A key from [`WebView::reserve_keys`] was pressed in the page, by its place in that
    /// list. The page did not get it.
    Key(usize),
}

/// A certificate waiting for the person's decision. Dropped unanswered, it is refused.
pub struct CertificateQuestion {
    /// The connection's host, lowercase.
    pub host: String,
    /// SHA-256 of the leaf certificate, "AB:CD:…".
    pub fingerprint: String,
    args: ICoreWebView2ServerCertificateErrorDetectedEventArgs,
    deferral: Option<ICoreWebView2Deferral>,
    view: Weak<Inner>,
}

impl CertificateQuestion {
    /// Goes on with this certificate (`accept`), or stops the request.
    pub fn answer(mut self, accept: bool) {
        self.finish(accept);
    }

    fn finish(&mut self, accept: bool) {
        let Some(deferral) = self.deferral.take() else { return };
        // Allowed, WebView2 takes this certificate for this host without asking again for
        // as long as the view's environment runs.
        let action = if accept {
            COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_ALWAYS_ALLOW
        } else {
            COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_CANCEL
        };
        if !accept {
            if let Some(view) = self.view.upgrade() {
                view.refused.set(true);
            }
        }
        // SAFETY: the arguments and deferral of a live event, answered once.
        unsafe {
            let _ = self.args.SetAction(action);
            let _ = deferral.Complete();
        }
    }
}

impl Drop for CertificateQuestion {
    fn drop(&mut self) {
        self.finish(false);
    }
}

/// Where the view goes in the window it is shown in: its client area, in physical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

struct Inner {
    events: Box<dyn Fn(Event)>,
    logon: RefCell<Logon>,
    /// After [`WebView`] is dropped, late calls from WebView2 do nothing.
    live: Cell<bool>,
    controller: RefCell<Option<ICoreWebView2Controller>>,
    core: RefCell<Option<ICoreWebView2>>,
    /// The address to load once the view is there.
    pending_url: RefCell<Option<String>>,
    /// Where the tab wants the view: its parent window, its frame there, whether it shows,
    /// whether it has the keyboard. Kept until the view is there, then applied on change.
    parent: Cell<isize>,
    frame: Cell<Frame>,
    visible: Cell<bool>,
    want_focus: Cell<bool>,
    applied_parent: Cell<isize>,
    focused: Cell<bool>,
    loading: Cell<bool>,
    /// The last navigation failed: what shows is WebView2's error page, not the site's.
    failed: Cell<bool>,
    /// A certificate was refused in this navigation: its failure is the refusal, which the
    /// tab already says.
    refused: Cell<bool>,
    /// The host the page itself is going to: the top-level navigation's, redirects included.
    page_host: RefCell<String>,
    /// The HTTP logon was answered in this navigation: a refused one is not tried again.
    logon_given: Cell<bool>,
    keys: RefCell<Vec<Key>>,
}

impl Inner {
    fn send(&self, event: Event) {
        if self.live.get() {
            (self.events)(event);
        }
    }

    fn core(&self) -> Option<ICoreWebView2> {
        self.core.borrow().clone()
    }

    fn controller(&self) -> Option<ICoreWebView2Controller> {
        self.controller.borrow().clone()
    }

    /// Puts the view where the tab wants it, once it is there.
    fn apply_place(&self) {
        let Some(controller) = self.controller() else { return };
        let f = self.frame.get();
        // SAFETY: a live controller on its own thread; the parent is a window of this thread.
        unsafe {
            if self.applied_parent.get() != self.parent.get()
                && controller.SetParentWindow(HWND(self.parent.get() as _)).is_ok()
            {
                self.applied_parent.set(self.parent.get());
            }
            let _ = controller.SetBounds(RECT { left: f.x, top: f.y, right: f.x + f.width, bottom: f.y + f.height });
            let _ = controller.SetIsVisible(self.visible.get());
            if self.visible.get() && self.want_focus.replace(false) {
                let _ = controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
            }
        }
    }

    /// Fills in the logon form, only on the connection's own host.
    fn fill_in(&self, core: &ICoreWebView2) {
        let logon = self.logon.borrow().clone();
        if !same_host(&host_of_url(&source(core).unwrap_or_default()), &logon.host) {
            return;
        }
        if let Some(script) = crate::autofill_script(&logon.user, &logon.password) {
            let done = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
            // SAFETY: a live view on its own thread.
            let _ = unsafe { core.ExecuteScript(&HSTRING::from(script), &done) };
        }
    }
}

/// The web view of one HTTP tab.
pub struct WebView {
    inner: Rc<Inner>,
}

impl WebView {
    /// A web view that loads `url` as soon as WebView2 is there. `events` hears what happens,
    /// on this thread. None off a COM single-threaded apartment, or without the WebView2
    /// Runtime.
    pub fn new(url: &str, logon: Logon, storage: Storage, events: impl Fn(Event) + 'static) -> Option<WebView> {
        // SAFETY: COM's own initialisation; S_FALSE when the thread already is an STA.
        if unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) } == RPC_E_CHANGED_MODE {
            return None;
        }
        let parking = parking_window()?;
        let folder = data_folder(storage)?;
        let private = storage == Storage::Private;
        let inner = Rc::new(Inner {
            events: Box::new(events),
            logon: RefCell::new(logon),
            live: Cell::new(true),
            controller: RefCell::new(None),
            core: RefCell::new(None),
            pending_url: RefCell::new(Some(url.to_owned())),
            parent: Cell::new(parking),
            frame: Cell::new(Frame { x: 0, y: 0, width: 800, height: 600 }),
            visible: Cell::new(false),
            want_focus: Cell::new(false),
            applied_parent: Cell::new(parking),
            focused: Cell::new(false),
            loading: Cell::new(true),
            failed: Cell::new(false),
            refused: Cell::new(false),
            page_host: RefCell::new(String::new()),
            logon_given: Cell::new(false),
            keys: RefCell::new(Vec::new()),
        });
        let weak = Rc::downgrade(&inner);
        let created = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |result, environment| {
            let Some(inner) = weak.upgrade() else { return Ok(()) };
            match (result, environment) {
                (Ok(()), Some(environment)) => create_controller(&inner, &environment, parking, private),
                _ => inner.send(Event::Failed("Ony.Web.Error.NoRuntime".into())),
            }
            Ok(())
        }));
        let options = ICoreWebView2EnvironmentOptions::from(CoreWebView2EnvironmentOptions::default());
        // SAFETY: WebView2's loader; the handler is called later, on this thread.
        let started = unsafe {
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                &HSTRING::from(folder.as_os_str()),
                &options,
                &created,
            )
        };
        // Without the runtime this fails at once: the tab then says it cannot show pages.
        started.ok()?;
        Some(WebView { inner })
    }

    /// Shows the view in `parent` (the window the tab is in) at `frame`, moving it there
    /// first if it is elsewhere.
    pub fn show(&self, parent: &impl HasWindowHandle, frame: Frame) {
        let Ok(handle) = parent.window_handle() else { return };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else { return };
        let inner = &self.inner;
        let (parent, was) = (handle.hwnd.get(), (inner.parent.get(), inner.frame.get(), inner.visible.get()));
        if was == (parent, frame, true) {
            return;
        }
        inner.parent.set(parent);
        inner.frame.set(frame);
        inner.visible.set(true);
        inner.apply_place();
    }

    /// Hides the view; the keyboard goes back to the window it is in when the page had it.
    pub fn hide(&self) {
        let inner = &self.inner;
        if !inner.visible.replace(false) {
            return;
        }
        if inner.focused.get() && inner.applied_parent.get() != 0 {
            // SAFETY: a window of this thread.
            let _ = unsafe { SetFocus(Some(HWND(inner.applied_parent.get() as _))) };
        }
        inner.apply_place();
    }

    /// Gives the page the keyboard (now, or when it is there and shown).
    pub fn focus(&self) {
        self.inner.want_focus.set(true);
        if self.inner.visible.get() {
            self.inner.apply_place();
        }
    }

    /// The keys Ony keeps while the page has the keyboard: they are reported as
    /// [`Event::Key`] instead of reaching the page.
    pub fn reserve_keys(&self, keys: Vec<Key>) {
        *self.inner.keys.borrow_mut() = keys;
    }

    /// The user name and password for the page, after the connection was edited.
    pub fn set_logon(&self, logon: Logon) {
        *self.inner.logon.borrow_mut() = logon;
    }

    pub fn load(&self, url: &str) {
        match self.inner.core() {
            // SAFETY: a live view on its own thread.
            Some(core) => drop(unsafe { core.Navigate(&HSTRING::from(url)) }),
            None => *self.inner.pending_url.borrow_mut() = Some(url.to_owned()),
        }
    }

    pub fn back(&self) {
        if let Some(core) = self.inner.core() {
            // SAFETY: as above.
            let _ = unsafe { core.GoBack() };
        }
    }

    pub fn forward(&self) {
        if let Some(core) = self.inner.core() {
            // SAFETY: as above.
            let _ = unsafe { core.GoForward() };
        }
    }

    pub fn reload(&self) {
        if let Some(core) = self.inner.core() {
            // SAFETY: as above.
            let _ = unsafe { core.Reload() };
        }
    }

    pub fn stop(&self) {
        if let Some(core) = self.inner.core() {
            // SAFETY: as above.
            let _ = unsafe { core.Stop() };
        }
    }

    pub fn can_go_back(&self) -> bool {
        let Some(core) = self.inner.core() else { return false };
        let mut can = BOOL::default();
        // SAFETY: as above.
        unsafe { core.CanGoBack(&mut can) }.is_ok() && can.as_bool()
    }

    pub fn can_go_forward(&self) -> bool {
        let Some(core) = self.inner.core() else { return false };
        let mut can = BOOL::default();
        // SAFETY: as above.
        unsafe { core.CanGoForward(&mut can) }.is_ok() && can.as_bool()
    }

    pub fn is_loading(&self) -> bool {
        self.inner.loading.get()
    }

    /// The page's address now, which redirects and links change.
    pub fn url(&self) -> Option<String> {
        self.inner.core().and_then(|core| source(&core)).filter(|u| !u.is_empty() && u != "about:blank")
    }

    /// The page's title; None while WebView2's own error page shows.
    pub fn title(&self) -> Option<String> {
        if self.inner.failed.get() {
            return None;
        }
        let core = self.inner.core()?;
        let mut title = PWSTR::null();
        // SAFETY: as above; WebView2 allocates the text, take_pwstr frees it.
        unsafe { core.DocumentTitle(&mut title) }.ok()?;
        Some(take_pwstr(title)).filter(|t| !t.is_empty())
    }

    /// Runs `script` in the page; `done` gets the result as text, or None on an error.
    pub fn evaluate(&self, script: &str, done: impl FnOnce(Option<String>) + 'static) {
        let Some(core) = self.inner.core() else { return done(None) };
        type Done = Box<dyn FnOnce(Option<String>)>;
        let done: Rc<RefCell<Option<Done>>> = Rc::new(RefCell::new(Some(Box::new(done))));
        let later = done.clone();
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |result, json| {
            let finish = later.borrow_mut().take();
            if let Some(finish) = finish {
                finish(result.ok().and_then(|()| script_result(&json)));
            }
            Ok(())
        }));
        // SAFETY: as above; the handler is called later, on this thread.
        if unsafe { core.ExecuteScript(&HSTRING::from(script), &handler) }.is_err() {
            let finish = done.borrow_mut().take();
            if let Some(finish) = finish {
                finish(None);
            }
        }
    }
}

impl Drop for WebView {
    fn drop(&mut self) {
        self.inner.live.set(false);
        let controller = self.inner.controller.borrow_mut().take();
        self.inner.core.borrow_mut().take();
        if let Some(controller) = controller {
            // SAFETY: on its own thread; closing ends the page and its handlers.
            let _ = unsafe { controller.Close() };
        }
    }
}

/// The environment is there: the view itself, in the parking window, in private mode for
/// Quick Connect.
fn create_controller(inner: &Rc<Inner>, environment: &ICoreWebView2Environment, parking: isize, private: bool) {
    let weak = Rc::downgrade(inner);
    let created = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |result, controller| {
        let Some(inner) = weak.upgrade() else {
            if let Some(controller) = controller {
                // SAFETY: a controller nobody will use: the view was dropped meanwhile.
                let _ = unsafe { controller.Close() };
            }
            return Ok(());
        };
        match (result, controller) {
            (Ok(()), Some(controller)) => {
                if ready(&inner, controller).is_err() {
                    inner.send(Event::Failed("Ony.Web.Error.Other".into()));
                }
            }
            _ => inner.send(Event::Failed("Ony.Web.Error.NoRuntime".into())),
        }
        Ok(())
    }));
    let parking = HWND(parking as _);
    // SAFETY: WebView2 calls on this thread; the handler is called later, on it too.
    let asked = unsafe {
        match environment.cast::<ICoreWebView2Environment10>() {
            Ok(environment) => environment.CreateCoreWebView2ControllerOptions().and_then(|options| {
                options.SetIsInPrivateModeEnabled(private)?;
                environment.CreateCoreWebView2ControllerWithOptions(parking, &options, &created)
            }),
            // A runtime too old for options has no private mode either: Quick Connect's
            // page then keeps its data in the folder of its own, which nothing else uses.
            Err(_) => environment.CreateCoreWebView2Controller(parking, &created),
        }
    };
    if asked.is_err() {
        inner.send(Event::Failed("Ony.Web.Error.NoRuntime".into()));
    }
}

/// The view is there: its handlers, then what the tab asked for meanwhile.
fn ready(inner: &Rc<Inner>, controller: ICoreWebView2Controller) -> ::windows::core::Result<()> {
    // SAFETY: WebView2 calls on this thread, with live objects; every handler holds the view
    // weakly and does nothing once it is gone.
    unsafe {
        let core = controller.CoreWebView2()?;
        let mut token = 0i64;
        let weak = Rc::downgrade(inner);

        let w = weak.clone();
        core.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(inner) = w.upgrade() {
                    // The page's own navigations only (a frame's are FrameNavigationStarting),
                    // and again for each redirect.
                    if let Some(args) = args {
                        let mut uri = PWSTR::null();
                        args.Uri(&mut uri)?;
                        *inner.page_host.borrow_mut() = host_of_url(&take_pwstr(uri));
                    }
                    inner.loading.set(true);
                    inner.failed.set(false);
                    inner.refused.set(false);
                    inner.logon_given.set(false);
                    inner.send(Event::Started);
                    inner.send(Event::Changed);
                }
                Ok(())
            })),
            &mut token,
        )?;

        let w = weak.clone();
        core.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |sender, args| {
                let (Some(inner), Some(args)) = (w.upgrade(), args) else { return Ok(()) };
                inner.loading.set(false);
                let mut success = BOOL::default();
                args.IsSuccess(&mut success)?;
                let mut status = COREWEBVIEW2_WEB_ERROR_STATUS::default();
                args.WebErrorStatus(&mut status)?;
                // A server's own error (a 401, a 404) is its page, not a failure to load.
                let mut http = 0;
                if let Ok(args) = args.cast::<ICoreWebView2NavigationCompletedEventArgs2>() {
                    let _ = args.HttpStatusCode(&mut http);
                }
                let replaced = status == COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED;
                if success.as_bool() || http > 0 {
                    inner.failed.set(false);
                    if let Some(core) = sender {
                        inner.fill_in(&core);
                    }
                } else if !replaced {
                    inner.failed.set(true);
                    let certificate = error_key(status) == "Ony.Web.Error.Certificate";
                    if !(certificate && inner.refused.get()) {
                        inner.send(Event::Failed(error_key(status).into()));
                    }
                }
                inner.send(Event::Changed);
                Ok(())
            })),
            &mut token,
        )?;

        let w = weak.clone();
        core.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |_, _| {
                if let Some(inner) = w.upgrade() {
                    inner.send(Event::Changed);
                }
                Ok(())
            })),
            &mut token,
        )?;

        let w = weak.clone();
        core.add_HistoryChanged(
            &HistoryChangedEventHandler::create(Box::new(move |_, _| {
                if let Some(inner) = w.upgrade() {
                    inner.send(Event::Changed);
                }
                Ok(())
            })),
            &mut token,
        )?;

        let w = weak.clone();
        core.add_DocumentTitleChanged(
            &DocumentTitleChangedEventHandler::create(Box::new(move |_, _| {
                if let Some(inner) = w.upgrade() {
                    inner.send(Event::Changed);
                }
                Ok(())
            })),
            &mut token,
        )?;

        // A link that opens a new window (target="_blank", window.open) opens in the tab, as
        // on macOS.
        core.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |sender, args| {
                let Some(args) = args else { return Ok(()) };
                let mut uri = PWSTR::null();
                args.Uri(&mut uri)?;
                let uri = take_pwstr(uri);
                args.SetHandled(true)?;
                if let Some(core) = sender {
                    core.Navigate(&HSTRING::from(uri))?;
                }
                Ok(())
            })),
            &mut token,
        )?;

        // The certificate exception is for the box that was opened on purpose: any other
        // host (a CDN, a sign-in provider, an embedded frame) gets the system's checks alone.
        if let Ok(core14) = core.cast::<ICoreWebView2_14>() {
            let w = weak.clone();
            core14.add_ServerCertificateErrorDetected(
                &ServerCertificateErrorDetectedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let inner = w.upgrade().filter(|i| i.live.get());
                    let mut uri = PWSTR::null();
                    args.RequestUri(&mut uri)?;
                    let host = host_of_url(&take_pwstr(uri));
                    // The connection's own host, or the page itself wherever it went, as on
                    // macOS; anything else the system's checks alone.
                    let Some(inner) = inner.filter(|i| {
                        same_host(&host, &i.logon.borrow().host) || same_host(&host, &i.page_host.borrow())
                    }) else {
                        return args.SetAction(COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_DEFAULT);
                    };
                    let mut pem = PWSTR::null();
                    args.ServerCertificate()?.ToPemEncoding(&mut pem)?;
                    let Some(der) = pem_to_der(&take_pwstr(pem)) else {
                        return args.SetAction(COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_CANCEL);
                    };
                    let deferral = args.GetDeferral()?;
                    inner.send(Event::Certificate(CertificateQuestion {
                        host,
                        fingerprint: fingerprint(&der),
                        args,
                        deferral: Some(deferral),
                        view: Rc::downgrade(&inner),
                    }));
                    Ok(())
                })),
                &mut token,
            )?;
        }

        // HTTP Basic and Digest: the connection's credentials, only to its own host, and only
        // once in a navigation: a refused logon is not tried again and again. Otherwise the
        // server's own page for the refusal shows, as on macOS, and no password prompt.
        // (NTLM and Negotiate are the system's, with the Windows account.)
        if let Ok(core10) = core.cast::<ICoreWebView2_10>() {
            let w = weak.clone();
            core10.add_BasicAuthenticationRequested(
                &BasicAuthenticationRequestedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let mut uri = PWSTR::null();
                    args.Uri(&mut uri)?;
                    let host = host_of_url(&take_pwstr(uri));
                    let logon = w.upgrade().filter(|i| i.live.get()).and_then(|inner| {
                        let logon = inner.logon.borrow().clone();
                        let give = same_host(&host, &logon.host) && !logon.user.is_empty();
                        (give && !inner.logon_given.replace(true)).then_some(logon)
                    });
                    match logon {
                        Some(logon) => {
                            let response = args.Response()?;
                            response.SetUserName(&HSTRING::from(logon.user))?;
                            response.SetPassword(&HSTRING::from(logon.password))?;
                        }
                        None => args.SetCancel(true)?,
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }

        let w = weak.clone();
        controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                let (Some(inner), Some(args)) = (w.upgrade(), args) else { return Ok(()) };
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                args.KeyEventKind(&mut kind)?;
                if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN {
                    return Ok(());
                }
                let mut vk = 0u32;
                args.VirtualKey(&mut vk)?;
                let Some(key) = key_name(vk) else { return Ok(()) };
                let down = |k: ::windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| GetKeyState(k.0 as i32) < 0;
                let pressed = Key { key, control: down(VK_CONTROL), alt: down(VK_MENU), shift: down(VK_SHIFT) };
                let found = inner.keys.borrow().iter().position(|k| *k == pressed);
                if let Some(index) = found {
                    args.SetHandled(true)?;
                    inner.send(Event::Key(index));
                }
                Ok(())
            })),
            &mut token,
        )?;

        let w = weak.clone();
        controller.add_GotFocus(
            &FocusChangedEventHandler::create(Box::new(move |_, _| {
                if let Some(inner) = w.upgrade() {
                    inner.focused.set(true);
                }
                Ok(())
            })),
            &mut token,
        )?;
        let w = weak.clone();
        controller.add_LostFocus(
            &FocusChangedEventHandler::create(Box::new(move |_, _| {
                if let Some(inner) = w.upgrade() {
                    inner.focused.set(false);
                }
                Ok(())
            })),
            &mut token,
        )?;

        *inner.controller.borrow_mut() = Some(controller);
        *inner.core.borrow_mut() = Some(core.clone());
        inner.apply_place();
        let url = inner.pending_url.borrow_mut().take();
        if let Some(url) = url {
            if core.Navigate(&HSTRING::from(url)).is_err() {
                inner.loading.set(false);
                inner.failed.set(true);
                inner.send(Event::Failed("Ony.Web.Error.Other".into()));
            }
        }
    }
    Ok(())
}

/// The page's address.
fn source(core: &ICoreWebView2) -> Option<String> {
    let mut uri = PWSTR::null();
    // SAFETY: a live view; WebView2 allocates the text, take_pwstr frees it.
    unsafe { core.Source(&mut uri) }.ok()?;
    Some(take_pwstr(uri))
}

/// A script's result, which WebView2 gives as JSON, as text: a string as itself, anything
/// else as its JSON, and nothing for null (undefined comes back as null).
fn script_result(json: &str) -> Option<String> {
    match serde_json::from_str::<serde_json::Value>(json).ok()? {
        serde_json::Value::Null => None,
        serde_json::Value::String(s) => Some(s),
        other => Some(other.to_string()),
    }
}

/// The DER form of the first certificate in `pem`.
fn pem_to_der(pem: &str) -> Option<Vec<u8>> {
    let body: String = pem
        .lines()
        .map(str::trim)
        .skip_while(|l| !l.starts_with("-----BEGIN"))
        .skip(1)
        .take_while(|l| !l.starts_with("-----END"))
        .collect();
    base64::engine::general_purpose::STANDARD.decode(body).ok().filter(|d| !d.is_empty())
}

/// The key of the text that says why a page did not load.
fn error_key(status: COREWEBVIEW2_WEB_ERROR_STATUS) -> &'static str {
    match status {
        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CLIENT_CERTIFICATE_CONTAINS_ERRORS
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_REVOKED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID => "Ony.Web.Error.Certificate",
        COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED => "Ony.Web.Error.HostNotFound",
        COREWEBVIEW2_WEB_ERROR_STATUS_SERVER_UNREACHABLE | COREWEBVIEW2_WEB_ERROR_STATUS_CANNOT_CONNECT => {
            "Ony.Web.Error.Unreachable"
        }
        COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT => "Ony.Web.Error.Timeout",
        COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_ABORTED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_RESET
        | COREWEBVIEW2_WEB_ERROR_STATUS_DISCONNECTED => "Ony.Web.Error.ConnectionLost",
        COREWEBVIEW2_WEB_ERROR_STATUS_REDIRECT_FAILED => "Ony.Web.Error.Redirect",
        COREWEBVIEW2_WEB_ERROR_STATUS_VALID_AUTHENTICATION_CREDENTIALS_REQUIRED
        | COREWEBVIEW2_WEB_ERROR_STATUS_VALID_PROXY_AUTHENTICATION_REQUIRED => "Ony.Web.Error.LogonRequired",
        _ => "Ony.Web.Error.Other",
    }
}

/// A virtual key as GPUI's bindings name it, for the keys a binding of Ony's can use.
fn key_name(vk: u32) -> Option<String> {
    Some(match vk {
        0x41..=0x5A => char::from(vk as u8).to_ascii_lowercase().to_string(),
        0x30..=0x39 => char::from(vk as u8).to_string(),
        0x70..=0x87 => format!("f{}", vk - 0x6F),
        0x09 => "tab".into(),
        0x1B => "escape".into(),
        0x0D => "enter".into(),
        0x21 => "pageup".into(),
        0x22 => "pagedown".into(),
        0xBC => ",".into(),
        0xBE => ".".into(),
        0xDB => "[".into(),
        0xDD => "]".into(),
        _ => return None,
    })
}

/// Where a view keeps cookies and storage: a folder per connection file (by its store
/// identifier), and one for Quick Connect, whose pages are private and keep nothing in it.
/// Under the local application data, not the roaming one Ony's settings are in: these are
/// browser caches, large and of this machine.
fn data_folder(storage: Storage) -> Option<PathBuf> {
    let base = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Ony").join("WebView2");
    Some(match storage {
        Storage::Persistent(id) => base.join(id.iter().map(|b| format!("{b:02x}")).collect::<String>()),
        Storage::Private => base.join("private"),
    })
}

thread_local! {
    /// The hidden window views start in, one per thread, kept for the thread's life.
    static PARKING: Cell<isize> = const { Cell::new(0) };
}

fn parking_window() -> Option<isize> {
    PARKING.with(|parking| {
        if parking.get() == 0 {
            unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
                // SAFETY: the system's default handling, with what the system passed.
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            // SAFETY: registering a class and making a hidden window of it on this thread; a
            // class already registered (by another thread) is used as it is.
            unsafe {
                let instance = GetModuleHandleW(None).ok()?;
                let class = w!("OnyWebViewParking");
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(proc),
                    hInstance: instance.into(),
                    lpszClassName: class,
                    ..Default::default()
                };
                RegisterClassW(&wc);
                let hwnd = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    class,
                    w!(""),
                    WS_POPUP,
                    0,
                    0,
                    800,
                    600,
                    None,
                    None,
                    Some(instance.into()),
                    None,
                )
                .ok()?;
                parking.set(hwnd.0 as isize);
            }
        }
        NonZeroIsize::new(parking.get()).map(NonZeroIsize::get)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_results_are_text() {
        assert_eq!(script_result("\"a|b\\\"c\""), Some("a|b\"c".into()));
        assert_eq!(script_result("null"), None);
        assert_eq!(script_result("42"), Some("42".into()));
        assert_eq!(script_result("true"), Some("true".into()));
    }

    #[test]
    fn a_pem_certificate_is_its_der() {
        let pem = "-----BEGIN CERTIFICATE-----\r\nAAEC\r\nAwQ=\r\n-----END CERTIFICATE-----\r\n";
        assert_eq!(pem_to_der(pem), Some(vec![0, 1, 2, 3, 4]));
        assert_eq!(pem_to_der("no certificate"), None);
    }

    #[test]
    fn keys_are_named_as_gpui_names_them() {
        assert_eq!(key_name(0x57).as_deref(), Some("w"));
        assert_eq!(key_name(0x09).as_deref(), Some("tab"));
        assert_eq!(key_name(0x73).as_deref(), Some("f4"));
        assert_eq!(key_name(0xDD).as_deref(), Some("]"));
        assert_eq!(key_name(0x10), None);
    }

    #[test]
    fn each_file_has_a_folder_of_its_own() {
        let a = data_folder(Storage::Persistent(crate::data_store_id("a"))).unwrap();
        let b = data_folder(Storage::Persistent(crate::data_store_id("b"))).unwrap();
        assert_ne!(a, b);
        assert_eq!(a, data_folder(Storage::Persistent(crate::data_store_id("a"))).unwrap());
        assert_eq!(a.file_name().unwrap().len(), 32, "the store id in hex: {}", a.display());
        assert!(a.parent().unwrap().ends_with("Ony\\WebView2"));
        assert!(data_folder(Storage::Private).unwrap().ends_with("Ony\\WebView2\\private"));
    }
}
