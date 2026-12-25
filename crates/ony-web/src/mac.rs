// SPDX-License-Identifier: GPL-2.0-or-later
// Ony
// The certificate and logon handling follows mRemoteNXT's App/HTTPView.swift
// (`HTTPSWebView`), Copyright (c) 2026 Razvan Cremenescu; Ony's changes are marked "Ony:".

//! WKWebView for one connection. Everything here runs on the main thread, where AppKit
//! calls the delegate; [`WebView::new`] returns None anywhere else (as in tests that run on
//! other threads).

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::{null_mut, NonNull};

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, Message};
use objc2_core_foundation::CFRetained;
use objc2_foundation::{
    NSError, NSInteger, NSPoint, NSRect, NSSize, NSString, NSURLAuthenticationChallenge,
    NSURLAuthenticationMethodHTTPBasic, NSURLAuthenticationMethodHTTPDigest, NSURLAuthenticationMethodNTLM,
    NSURLAuthenticationMethodServerTrust, NSURLCredential, NSURLCredentialPersistence, NSURLRequest,
    NSURLSessionAuthChallengeDisposition, NSURL, NSUUID,
};
use objc2_security::{SecCertificate, SecTrust};
use objc2_web_kit::{
    WKNavigation, WKNavigationAction, WKNavigationDelegate, WKUIDelegate, WKWebView, WKWebViewConfiguration,
    WKWebsiteDataStore, WKWindowFeatures,
};

use crate::{fingerprint, host_of_url, same_host, Logon, Storage};

/// What the web view tells the tab, on the main thread.
pub enum Event {
    /// A page started loading: an earlier failure no longer applies.
    Started,
    /// The address, the title, loading or the history changed.
    Changed,
    /// A page did not load, with the system's reason.
    Failed(String),
    /// The connection's host presented a certificate the system rejects. The page waits for
    /// [`CertificateQuestion::answer`].
    Certificate(CertificateQuestion),
    /// A key from `WebView::reserve_keys`, by its place in that list: Windows only, where
    /// the page has the keyboard. On macOS GPUI keeps such keys from the page itself.
    Key(usize),
}

type Completion = RcBlock<dyn Fn(NSURLSessionAuthChallengeDisposition, *mut NSURLCredential)>;

/// A certificate waiting for the person's decision. Dropped unanswered, it is refused:
/// WebKit requires every challenge to be answered.
pub struct CertificateQuestion {
    /// The connection's host, lowercase.
    pub host: String,
    /// SHA-256 of the leaf certificate, "AB:CD:…".
    pub fingerprint: String,
    trust: CFRetained<SecTrust>,
    completion: Option<Completion>,
}

impl CertificateQuestion {
    /// Goes on with this certificate (`accept`), or stops the page.
    pub fn answer(mut self, accept: bool) {
        self.finish(accept);
    }

    fn finish(&mut self, accept: bool) {
        let Some(completion) = self.completion.take() else { return };
        if accept {
            // SAFETY: credentialForTrust: takes a SecTrustRef and returns a credential.
            let credential: Retained<NSURLCredential> =
                unsafe { msg_send![NSURLCredential::class(), credentialForTrust: &*self.trust] };
            completion
                .call((NSURLSessionAuthChallengeDisposition::UseCredential, Retained::as_ptr(&credential).cast_mut()));
        } else {
            completion.call((NSURLSessionAuthChallengeDisposition::CancelAuthenticationChallenge, null_mut()));
        }
    }
}

impl Drop for CertificateQuestion {
    fn drop(&mut self) {
        self.finish(false);
    }
}

struct Ivars {
    logon: RefCell<Logon>,
    events: Box<dyn Fn(Event)>,
    /// Whether the delegate still has a web view: after [`WebView`] is dropped, late calls
    /// from WebKit do nothing.
    live: Cell<bool>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and Delegate has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OnyWebViewDelegate"]
    #[ivars = Ivars]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl WKNavigationDelegate for Delegate {
        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        fn did_start(&self, _web_view: &WKWebView, _navigation: Option<&WKNavigation>) {
            self.send(Event::Started);
            self.send(Event::Changed);
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        fn did_commit(&self, _web_view: &WKWebView, _navigation: Option<&WKNavigation>) {
            self.send(Event::Changed);
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, web_view: &WKWebView, _navigation: Option<&WKNavigation>) {
            self.fill_in(web_view);
            self.send(Event::Changed);
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_provisional(&self, _web_view: &WKWebView, _navigation: Option<&WKNavigation>, error: &NSError) {
            self.failed(error);
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail(&self, _web_view: &WKWebView, _navigation: Option<&WKNavigation>, error: &NSError) {
            self.failed(error);
        }

        #[unsafe(method(webView:didReceiveAuthenticationChallenge:completionHandler:))]
        fn challenge(
            &self,
            web_view: &WKWebView,
            challenge: &NSURLAuthenticationChallenge,
            completion: &DynBlock<dyn Fn(NSURLSessionAuthChallengeDisposition, *mut NSURLCredential)>,
        ) {
            // SAFETY: as above.
            let page = unsafe { web_view.URL().and_then(|u| u.absoluteString()) }.map(|s| s.to_string());
            self.answer_challenge(challenge, page.as_deref().map(host_of_url), completion.copy());
        }
    }

    unsafe impl WKUIDelegate for Delegate {
        /// Ony: a link that opens a new window (target="_blank", window.open) opens in the
        /// tab; without this WKWebView does nothing.
        #[unsafe(method(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create_web_view(
            &self,
            web_view: &WKWebView,
            _configuration: &WKWebViewConfiguration,
            action: &WKNavigationAction,
            _features: &WKWindowFeatures,
        ) -> *mut WKWebView {
            // SAFETY: plain WebKit calls on the main thread.
            unsafe {
                if action.targetFrame().is_none() {
                    web_view.loadRequest(&action.request());
                }
            }
            null_mut()
        }
    }
);

impl Delegate {
    fn new(mtm: MainThreadMarker, logon: Logon, events: Box<dyn Fn(Event)>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars { logon: RefCell::new(logon), events, live: Cell::new(true) });
        // SAFETY: NSObject's init.
        unsafe { msg_send![super(this), init] }
    }

    fn send(&self, event: Event) {
        if self.ivars().live.get() {
            (self.ivars().events)(event);
        }
    }

    fn failed(&self, error: &NSError) {
        // A page replaced by another before it loaded is not a failure.
        const CANCELLED: NSInteger = -999;
        if error.code() != CANCELLED {
            self.send(Event::Failed(error.localizedDescription().to_string()));
        }
        self.send(Event::Changed);
    }

    /// Fills in the logon form, only on the connection's own host: without this check a
    /// redirect, or any later page, got the user name and password typed into whatever
    /// logon form it showed.
    fn fill_in(&self, web_view: &WKWebView) {
        let logon = self.ivars().logon.borrow().clone();
        // SAFETY: plain WebKit and Foundation calls on the main thread.
        let host = unsafe { web_view.URL().and_then(|u| u.host()) }.map(|h| h.to_string()).unwrap_or_default();
        if !same_host(&host, &logon.host) {
            return;
        }
        if let Some(script) = crate::autofill_script(&logon.user, &logon.password) {
            // SAFETY: as above; no completion handler.
            unsafe { web_view.evaluateJavaScript_completionHandler(&NSString::from_str(&script), None) };
        }
    }

    /// `page_host`: the host of the page the web view is on or going to, after redirects.
    fn answer_challenge(
        &self,
        challenge: &NSURLAuthenticationChallenge,
        page_host: Option<String>,
        completion: Completion,
    ) {
        let default =
            |c: Completion| reply(&c, NSURLSessionAuthChallengeDisposition::PerformDefaultHandling, null_mut());
        if !self.ivars().live.get() {
            return reply(&completion, NSURLSessionAuthChallengeDisposition::CancelAuthenticationChallenge, null_mut());
        }
        let challenge = &*real_challenge(challenge);
        let space = challenge.protectionSpace();
        let method = space.authenticationMethod();
        let host = space.host().to_string().to_ascii_lowercase();
        let logon = self.ivars().logon.borrow().clone();
        let own_host = same_host(&host, &logon.host);
        // SAFETY: Foundation's constants.
        let (server_trust, basic, digest, ntlm) = unsafe {
            (
                NSURLAuthenticationMethodServerTrust,
                NSURLAuthenticationMethodHTTPBasic,
                NSURLAuthenticationMethodHTTPDigest,
                NSURLAuthenticationMethodNTLM,
            )
        };

        if &*method == server_trust {
            // The connection's own host, or the page itself wherever it went (vCenter sends an
            // address on to its full name): the person sees that host and decides. Anything
            // else (a CDN, a sign-in provider's picture, an embedded frame) gets the system's
            // checks alone: the exception is for the box that was opened on purpose, not for
            // the internet behind it.
            let the_page = page_host.is_some_and(|p| same_host(&host, &p));
            if !own_host && !the_page {
                return default(completion);
            }
            // SAFETY: serverTrust is a SecTrustRef owned by the protection space, or NULL.
            let trust: *mut SecTrust = unsafe { msg_send![&*space, serverTrust] };
            let Some(trust) = NonNull::new(trust) else { return default(completion) };
            // SAFETY: a live SecTrust, retained for as long as the question waits.
            let trust = unsafe { CFRetained::retain(trust) };
            // SAFETY: evaluating a SecTrust; no error object wanted.
            if unsafe { trust.evaluate_with_error(null_mut()) } {
                return default(completion);
            }
            let Some(fingerprint) = leaf_fingerprint(&trust) else {
                return reply(
                    &completion,
                    NSURLSessionAuthChallengeDisposition::CancelAuthenticationChallenge,
                    null_mut(),
                );
            };
            return self.send(Event::Certificate(CertificateQuestion {
                host,
                fingerprint,
                trust,
                completion: Some(completion),
            }));
        }

        // HTTP Basic, Digest and NTLM: the connection's credentials, only to its own host,
        // and only once: a refused logon is not tried again and again.
        let http_logon = &*method == basic || &*method == digest || &*method == ntlm;
        if http_logon && own_host && challenge.previousFailureCount() == 0 && !logon.user.is_empty() {
            let credential = NSURLCredential::credentialWithUser_password_persistence(
                &NSString::from_str(&logon.user),
                &NSString::from_str(&logon.password),
                NSURLCredentialPersistence::ForSession,
            );
            return reply(
                &completion,
                NSURLSessionAuthChallengeDisposition::UseCredential,
                Retained::as_ptr(&credential).cast_mut(),
            );
        }
        default(completion)
    }
}

fn reply(completion: &Completion, disposition: NSURLSessionAuthChallengeDisposition, credential: *mut NSURLCredential) {
    completion.call((disposition, credential));
}

/// The challenge itself. WebKit passes a `WKNSURLAuthenticationChallenge`, a wrapper that
/// forwards every message to the Foundation challenge inside it; objc2's checks of a message
/// against the receiver's class do not see forwarded methods, so the messages go to the
/// challenge the wrapper names as its forwarding target.
fn real_challenge(challenge: &NSURLAuthenticationChallenge) -> Retained<NSURLAuthenticationChallenge> {
    let class = NSURLAuthenticationChallenge::class();
    // SAFETY: forwardingTargetForSelector: is NSObject's; the result is checked to be a
    // challenge before it is used as one.
    unsafe {
        let target: Option<Retained<AnyObject>> =
            msg_send![challenge, forwardingTargetForSelector: objc2::sel!(protectionSpace)];
        if let Some(target) = target {
            let is_challenge: bool = msg_send![&*target, isKindOfClass: class];
            if is_challenge {
                return Retained::cast_unchecked(target);
            }
        }
    }
    challenge.retain()
}

/// SHA-256 of the leaf certificate in DER form.
fn leaf_fingerprint(trust: &SecTrust) -> Option<String> {
    // SAFETY: the chain of an evaluated trust; its first element is a SecCertificate.
    unsafe {
        let chain = trust.certificate_chain()?;
        if chain.count() < 1 {
            return None;
        }
        let leaf = chain.value_at_index(0) as *const SecCertificate;
        let der = (*leaf).data();
        Some(fingerprint(&der.to_vec()))
    }
}

/// An NSUUID from its bytes, through its text form: objc2-foundation 0.3.2's
/// `NSUUID::from_bytes` fails its own check of the argument's type in debug builds.
fn uuid(id: [u8; 16]) -> Retained<NSUUID> {
    let hex: String = id.iter().map(|b| format!("{b:02X}")).collect();
    let text = format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]);
    NSUUID::from_string(&NSString::from_str(&text)).expect("a well-formed UUID")
}

/// The web view of one HTTP tab.
pub struct WebView {
    view: Retained<WKWebView>,
    delegate: Retained<Delegate>,
}

impl WebView {
    /// A web view loading `url`. `events` hears what happens, on the main thread. None off
    /// the main thread, or when `url` is not a URL.
    pub fn new(url: &str, logon: Logon, storage: Storage, events: impl Fn(Event) + 'static) -> Option<WebView> {
        let mtm = MainThreadMarker::new()?;
        let nsurl = NSURL::URLWithString(&NSString::from_str(url))?;
        // SAFETY: WebKit and Foundation calls on the main thread, with live objects.
        unsafe {
            let config = WKWebViewConfiguration::new(mtm);
            let store = match storage {
                Storage::Persistent(id) => WKWebsiteDataStore::dataStoreForIdentifier(&uuid(id), mtm),
                Storage::Private => WKWebsiteDataStore::nonPersistentDataStore(mtm),
            };
            config.setWebsiteDataStore(&store);
            let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(800., 600.));
            let view = WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, &config);
            let delegate = Delegate::new(mtm, logon, Box::new(events));
            view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            view.setUIDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            view.loadRequest(&NSURLRequest::requestWithURL(&nsurl));
            Some(WebView { view, delegate })
        }
    }

    /// The NSView, for GPUI's `NativeView::new`.
    pub fn ns_view(&self) -> NonNull<c_void> {
        NonNull::from(&*self.view).cast()
    }

    /// The user name and password for the page, after the connection was edited.
    pub fn set_logon(&self, logon: Logon) {
        *self.delegate.ivars().logon.borrow_mut() = logon;
    }

    pub fn load(&self, url: &str) {
        if let Some(nsurl) = NSURL::URLWithString(&NSString::from_str(url)) {
            // SAFETY: on the main thread, as `self` is.
            unsafe { self.view.loadRequest(&NSURLRequest::requestWithURL(&nsurl)) };
        }
    }

    pub fn back(&self) {
        // SAFETY: as above.
        unsafe { self.view.goBack() };
    }

    pub fn forward(&self) {
        // SAFETY: as above.
        unsafe { self.view.goForward() };
    }

    pub fn reload(&self) {
        // SAFETY: as above.
        unsafe { self.view.reload() };
    }

    pub fn stop(&self) {
        // SAFETY: as above.
        unsafe { self.view.stopLoading() };
    }

    pub fn can_go_back(&self) -> bool {
        // SAFETY: as above.
        unsafe { self.view.canGoBack() }
    }

    pub fn can_go_forward(&self) -> bool {
        // SAFETY: as above.
        unsafe { self.view.canGoForward() }
    }

    pub fn is_loading(&self) -> bool {
        // SAFETY: as above.
        unsafe { self.view.isLoading() }
    }

    /// The page's address now, which redirects and links change.
    pub fn url(&self) -> Option<String> {
        // SAFETY: as above.
        unsafe { self.view.URL().and_then(|u| u.absoluteString()) }.map(|s| s.to_string())
    }

    pub fn title(&self) -> Option<String> {
        // SAFETY: as above.
        unsafe { self.view.title() }.map(|s| s.to_string()).filter(|s| !s.is_empty())
    }

    /// Runs `script` in the page; `done` gets the result's description, or None on an error.
    pub fn evaluate(&self, script: &str, done: impl FnOnce(Option<String>) + 'static) {
        let done = RefCell::new(Some(done));
        let block = RcBlock::new(move |result: *mut AnyObject, error: *mut NSError| {
            let Some(done) = done.borrow_mut().take() else { return };
            if !error.is_null() || result.is_null() {
                return done(None);
            }
            // SAFETY: a live object from WebKit; description is NSObject's.
            let text: Retained<NSString> = unsafe { msg_send![&*result, description] };
            done(Some(text.to_string()));
        });
        // SAFETY: on the main thread; WebKit copies the block.
        unsafe { self.view.evaluateJavaScript_completionHandler(&NSString::from_str(script), Some(&block)) };
    }
}

impl Drop for WebView {
    fn drop(&mut self) {
        self.delegate.ivars().live.set(false);
        // SAFETY: on the main thread. The delegates are weak references in WebKit.
        unsafe {
            self.view.stopLoading();
            self.view.setNavigationDelegate(None);
            self.view.setUIDelegate(None);
        }
    }
}
