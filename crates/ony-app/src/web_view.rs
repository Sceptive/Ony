// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The HTTP/HTTPS tab: the connection's page in the system's web view (ony-web), under a
//! bar with back, forward, reload or stop, the page's address and "open in the browser".
//!
//! On macOS GPUI composites the web view beneath its own content, so dialogs and menus cover
//! it as they cover anything else, and it hides with the tab. Keys go to the page while it
//! has focus; the tab and window shortcuts are reserved, so a page cannot keep them.
//!
//! On Windows the web view is a child window of Ony's, drawn above GPUI's content: the tab
//! places it where its page element was painted, and hides it while a dialog or a sheet is
//! open, or the tab switcher covers it (the workspace says so, and hides the pages of the
//! tabs not shown). GPUI's popovers and menus cannot be told apart from the rest, so one that
//! reaches over the page is drawn behind it. The page has the keyboard once clicked or once
//! the tab is focused; the tab and window shortcuts are taken from it before it sees them.
//!
//! A certificate the system rejects is asked about once per host, as mRemoteNXT does: the
//! answer is kept by fingerprint in the settings' `trustedCertificates` (mRemoteNXT's key,
//! so an imported list applies), and a certificate that changes is asked about again.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use futures::channel::mpsc::unbounded;
use futures::StreamExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use ony_core::NodeId;
use ony_web::{Address, CertificateQuestion, Event, Logon, Storage};

use crate::app::{CloseTab, CloseWindow, NewWindow, NextTab, PreviousTab, Quit};
use crate::dialogs::{self, Choice, Style};
use crate::prefs::Prefs;
use crate::strings::{t, tf};

/// What a tab opens: the page, and the logon it gets.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub address: Option<Address>,
    pub logon: Logon,
    pub storage: Storage,
}

/// The connection's page. `file` is the connection file, whose website data (cookies,
/// storage) the page shares with the file's other pages; Quick Connect keeps none.
pub fn target(doc: &ony_core::Document, node: NodeId, file: Option<&Path>) -> Target {
    let c = doc.cons();
    let address = ony_web::address(c.protocol_type(node), c.hostname(node), c.port(node));
    let password = doc.decrypt_secret(c.encrypted_password(node)).unwrap_or_default();
    let logon = Logon {
        host: address.as_ref().map(|a| a.host.clone()).unwrap_or_default(),
        user: c.username(node).to_owned(),
        password,
    };
    let storage = match file {
        Some(path) => Storage::Persistent(ony_web::data_store_id(&path.to_string_lossy())),
        None => Storage::Private,
    };
    Target { address, logon, storage }
}

pub struct WebTab {
    target: Target,
    web: Option<Rc<ony_web::WebView>>,
    /// macOS: the web view as GPUI composites it.
    #[cfg(not(windows))]
    native: Option<NativeView>,
    /// Windows: whether the page may show, and whether the tab had focus at the last paint.
    #[cfg(windows)]
    page: Rc<PageState>,
    /// Windows: what each key `reserve_keys` was given does, by its place in that list.
    #[cfg(windows)]
    reserved: Vec<Box<dyn Action>>,
    /// Why there is no page: a failed load, a refused certificate, no address.
    problem: Option<String>,
    /// Certificates waiting for the one dialog about them: WebKit asks once per connection
    /// it opens, and they all get the person's one answer.
    waiting: Rc<RefCell<Vec<CertificateQuestion>>>,
    focus: FocusHandle,
    _events: Task<()>,
}

impl WebTab {
    pub fn new(target: Target, window: &mut Window, cx: &mut Context<Self>) -> WebTab {
        let (tx, mut rx) = unbounded::<Event>();
        // Windows: the page is a child window of this one, so only a real window can have
        // one (GPUI's test windows have no handle).
        #[cfg(windows)]
        let can_show = raw_window_handle::HasWindowHandle::window_handle(&*window).is_ok();
        #[cfg(not(windows))]
        let can_show = true;
        let web = target.address.as_ref().filter(|_| can_show).and_then(|a| {
            ony_web::WebView::new(&a.url, target.logon.clone(), target.storage, move |event| {
                let _ = tx.unbounded_send(event);
            })
        });

        #[cfg(not(windows))]
        let (web, native) = {
            // SAFETY: the web view's NSView is live, in no other view hierarchy, and kept
            // with the handle in this tab; GPUI decides its frame and order from here on.
            let native = web.as_ref().and_then(|w| unsafe { NativeView::new(w.ns_view(), window, cx) }.ok());
            if let Some(native) = &native {
                native.reserve_action::<CloseTab>();
                native.reserve_action::<NextTab>();
                native.reserve_action::<PreviousTab>();
                native.reserve_action::<CloseWindow>();
                native.reserve_action::<NewWindow>();
                native.reserve_action::<Quit>();
                native.set_background(cx.theme().background, cx);
            }
            // A web view GPUI cannot show is of no use.
            (web.filter(|_| native.is_some()), native)
        };

        // Windows: the same shortcuts, as this window binds them, taken from the page.
        #[cfg(windows)]
        let reserved = {
            let actions: [Box<dyn Action>; 6] = [
                Box::new(CloseTab),
                Box::new(NextTab),
                Box::new(PreviousTab),
                Box::new(CloseWindow),
                Box::new(NewWindow),
                Box::new(Quit),
            ];
            let context = KeyContext::parse("Workspace").expect("a key context");
            let mut keys = Vec::new();
            let mut reserved = Vec::new();
            for action in actions {
                for binding in window.bindings_for_action_in_context(action.as_ref(), context.clone()) {
                    if let [keystroke] = binding.keystrokes() {
                        let m = keystroke.modifiers();
                        keys.push(ony_web::Key {
                            key: keystroke.key().to_lowercase(),
                            control: m.control,
                            alt: m.alt,
                            shift: m.shift,
                        });
                        reserved.push(action.boxed_clone());
                    }
                }
            }
            if let Some(web) = &web {
                web.reserve_keys(keys);
            }
            reserved
        };

        let problem = match (&target.address, &web) {
            (None, _) => Some(t("Ony.Web.NoAddress").to_owned()),
            // Windows, in a real window: WebView2 itself is missing.
            (Some(_), None) if can_show && cfg!(windows) => Some(t("Ony.Web.NoRuntime").to_owned()),
            (Some(_), None) => Some(t("Ony.Web.Unavailable").to_owned()),
            _ => None,
        };
        let events = cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = rx.next().await {
                if this.update_in(cx, |tab, window, cx| tab.handle(event, window, cx)).is_err() {
                    break;
                }
            }
        });
        WebTab {
            target,
            web: web.map(Rc::new),
            #[cfg(not(windows))]
            native,
            #[cfg(windows)]
            page: Rc::default(),
            #[cfg(windows)]
            reserved,
            problem,
            waiting: Rc::default(),
            focus: cx.focus_handle(),
            _events: events,
        }
    }

    /// Where keys go when the tab is shown: the page.
    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        #[cfg(not(windows))]
        if let Some(native) = &self.native {
            return native.focus_handle(cx);
        }
        let _ = cx;
        self.focus.clone()
    }

    /// Windows: the page shows only while nothing is drawn over it (`covered`: the tab
    /// switcher, as the workspace says).
    #[cfg(windows)]
    pub fn set_covered(&self, covered: bool) {
        self.page.covered.set(covered);
    }

    /// Windows: the tab is not shown (another is, or the window is locked); its page, a
    /// window of its own, would stay where it was.
    #[cfg(windows)]
    pub fn hide_page(&self) {
        if let Some(web) = &self.web {
            web.hide();
        }
        self.page.had_focus.set(false);
    }

    /// The connection was edited: its user name and password for the page from now on. The
    /// address stays until the tab reconnects.
    pub fn set_target(&mut self, target: Target) {
        if let Some(web) = &self.web {
            web.set_logon(target.logon.clone());
        }
        self.target.logon = target.logon;
    }

    /// The page's address now, or the connection's.
    pub fn url(&self) -> Option<String> {
        self.web.as_ref().and_then(|w| w.url()).or_else(|| self.target.address.as_ref().map(|a| a.url.clone()))
    }

    #[cfg(test)]
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    #[cfg(test)]
    pub fn logon(&self) -> &Logon {
        &self.target.logon
    }

    fn handle(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Started => self.problem = None,
            Event::Changed => {}
            // Windows names the reason by the key of its text; macOS says it in words.
            Event::Failed(why) if why.starts_with("Ony.Web.") => self.problem = Some(t(&why).to_owned()),
            Event::Failed(why) => self.problem = Some(why),
            Event::Certificate(q) => self.ask(q, window, cx),
            Event::Key(index) => self.reserved_key(index, window, cx),
        }
        cx.notify();
    }

    /// A shortcut of Ony's pressed in the page (Windows): done as if pressed in the tab.
    #[cfg(windows)]
    fn reserved_key(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(action) = self.reserved.get(index) else { return };
        // From the tab, so that the workspace's own handlers hear it.
        window.focus(&self.focus, cx);
        window.dispatch_action(action.boxed_clone(), cx);
    }

    #[cfg(not(windows))]
    fn reserved_key(&mut self, _: usize, _: &mut Window, _: &mut Context<Self>) {}

    fn ask(&mut self, q: CertificateQuestion, window: &mut Window, cx: &mut Context<Self>) {
        let known = Prefs::global(cx).trusted_certificate(&q.host);
        if known.as_deref() == Some(q.fingerprint.as_str()) {
            return q.answer(true);
        }
        let asking = {
            let mut waiting = self.waiting.borrow_mut();
            let asking = !waiting.is_empty();
            if asking && waiting.iter().any(|w| w.host != q.host || w.fingerprint != q.fingerprint) {
                // Another certificate while one is being asked about: the page has moved on.
                drop(waiting);
                return q.answer(false);
            }
            waiting.push(q);
            asking
        };
        if asking {
            return;
        }
        let (host, fingerprint) = {
            let waiting = self.waiting.borrow();
            (waiting[0].host.clone(), waiting[0].fingerprint.clone())
        };
        let mut body = tf("Cert.Body", &[&fingerprint]);
        if let Some(previous) = &known {
            body = format!("{}\n\n{body}", tf("Ony.Web.CertChanged", &[previous]));
        }
        let answer = {
            let (waiting, this) = (self.waiting.clone(), cx.entity().downgrade());
            move |trust: bool| {
                let (waiting, this) = (waiting.clone(), this.clone());
                move |_: &mut Window, cx: &mut App| {
                    let questions: Vec<CertificateQuestion> = waiting.borrow_mut().drain(..).collect();
                    if trust {
                        if let Some(q) = questions.first() {
                            let (host, fingerprint) = (q.host.clone(), q.fingerprint.clone());
                            Prefs::update(cx, |p| p.trust_certificate(&host, &fingerprint));
                        }
                    }
                    for q in questions {
                        q.answer(trust);
                    }
                    if !trust {
                        let _ = this.update(cx, |tab, cx| {
                            tab.problem = Some(t("Ony.Web.CertRefused").to_owned());
                            cx.notify();
                        });
                    }
                }
            }
        };
        dialogs::ask(
            window,
            cx,
            tf("Cert.Title", &[&host]),
            body,
            vec![
                // Refusing comes first, as mRemoteNXT has it: the safe answer.
                Choice::new(t("Delete.Cancel"), Style::Plain, answer(false)).on_escape(),
                Choice::new(
                    t("Cert.Trust"),
                    if known.is_some() { Style::Danger } else { Style::Primary },
                    answer(true),
                ),
            ],
        );
    }

    fn bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (back, forward, loading) =
            self.web.as_ref().map(|w| (w.can_go_back(), w.can_go_forward(), w.is_loading())).unwrap_or_default();
        let url = self.url().unwrap_or_default();
        let has_page = self.web.is_some();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().tab_bar)
            .child(
                Button::new("web-back")
                    .ghost()
                    .small()
                    .icon(IconName::ArrowLeft)
                    .tooltip(t("Ony.Web.Back"))
                    .disabled(!back)
                    .on_click(cx.listener(|tab, _, _, cx| {
                        if let Some(w) = &tab.web {
                            w.back();
                        }
                        cx.notify();
                    })),
            )
            .child(
                Button::new("web-forward")
                    .ghost()
                    .small()
                    .icon(IconName::ArrowRight)
                    .tooltip(t("Ony.Web.Forward"))
                    .disabled(!forward)
                    .on_click(cx.listener(|tab, _, _, cx| {
                        if let Some(w) = &tab.web {
                            w.forward();
                        }
                        cx.notify();
                    })),
            )
            .child(
                Button::new("web-reload")
                    .ghost()
                    .small()
                    .icon(if loading { IconName::Close } else { IconName::RotateCw })
                    .tooltip(if loading { t("Ony.Web.Stop") } else { t("Ony.Web.Reload") })
                    .disabled(!has_page)
                    .on_click(cx.listener(|tab, _, _, cx| {
                        if let Some(w) = &tab.web {
                            if w.is_loading() {
                                w.stop();
                            } else if w.url().is_some() {
                                w.reload();
                            } else if let Some(a) = &tab.target.address {
                                // Nothing loaded yet (a refused certificate): start again.
                                w.load(&a.url);
                            }
                        }
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("web-address")
                    .flex_1()
                    .min_w_0()
                    .px_2()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .truncate()
                    .child(url.clone()),
            )
            .child(
                Button::new("web-open")
                    .ghost()
                    .small()
                    .icon(IconName::ExternalLink)
                    .tooltip(t("Ony.Web.OpenInBrowser"))
                    .disabled(url.is_empty())
                    .on_click(move |_, _, cx| cx.open_url(&url)),
            )
    }
}

/// Windows: what the page element knows when it paints.
#[cfg(windows)]
#[derive(Default)]
struct PageState {
    /// Something of Ony's is drawn over the page (the tab switcher).
    covered: std::cell::Cell<bool>,
    /// The tab had focus at the last paint: the page gets the keyboard when it gains it.
    had_focus: std::cell::Cell<bool>,
}

impl WebTab {
    #[cfg(not(windows))]
    fn page(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(native) = &self.native {
            native.set_background(cx.theme().background, cx);
        }
        match &self.native {
            Some(native) => div().flex_1().min_h_0().min_w_0().child(native.clone()).into_any_element(),
            None => div().flex_1().min_h_0().min_w_0().track_focus(&self.focus).into_any_element(),
        }
    }

    /// The page's place in the tab: the web view, a window of its own, goes where this is
    /// painted, and is hidden while a dialog or a sheet would be drawn beneath it.
    #[cfg(windows)]
    fn page(&self, _: &mut Context<Self>) -> AnyElement {
        let (web, page, focus) = (self.web.clone(), self.page.clone(), self.focus.clone());
        let place = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, cx: &mut App| {
            use gpui_kit::component::WindowExt;
            let Some(web) = &web else { return };
            if page.covered.get() || window.has_active_dialog(cx) || window.has_active_sheet(cx) {
                web.hide();
                return;
            }
            let scale = window.scale_factor();
            let px = |v: Pixels| (f32::from(v) * scale).round() as i32;
            let frame = ony_web::Frame {
                x: px(bounds.origin.x),
                y: px(bounds.origin.y),
                width: px(bounds.size.width).max(1),
                height: px(bounds.size.height).max(1),
            };
            web.show(&*window, frame);
            let focused = focus.is_focused(window);
            if focused && !page.had_focus.replace(true) {
                web.focus();
            } else if !focused {
                page.had_focus.set(false);
            }
        };
        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .track_focus(&self.focus)
            .child(canvas(|_, _, _| (), place).size_full())
            .into_any_element()
    }
}

impl Render for WebTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = self.page(cx);
        div()
            .id("web-tab")
            .test_support()
            .size_full()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(self.bar(cx))
            .when_some(self.problem.clone(), |d, problem| {
                d.child(
                    div()
                        .id("web-problem")
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .bg(cx.theme().danger.opacity(0.12))
                        .border_b_1()
                        .border_color(cx.theme().danger)
                        .text_sm()
                        .child(Icon::new(IconName::TriangleAlert).small().text_color(cx.theme().danger))
                        .child(div().flex_1().whitespace_normal().child(problem)),
                )
            })
            .child(page)
    }
}
