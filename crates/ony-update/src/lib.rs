// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Update checks. On macOS, Sparkle 2 (`Contents/Frameworks/Sparkle.framework`), reading
//! `SUFeedURL` and `SUPublicEDKey` from the app's Info.plist. On Windows, WinSparkle
//! (`WinSparkle.dll` beside `ony.exe`), with the feed URL, the EdDSA public key, the version and
//! the build number that scripts/package-windows.ps1 writes into `update.ini` beside it. Linux
//! packages are updated by Flatpak, the package manager or AppImageUpdate, so there is nothing
//! to do there.
//!
//! Both libraries are loaded at runtime, so a build without them, such as a development
//! build, has no update check and nothing fails: [`start`] returns false and
//! [`available`] stays false.

use std::sync::atomic::{AtomicBool, Ordering};

static STARTED: AtomicBool = AtomicBool::new(false);

/// What WinSparkle asks of the app to install an update: it only starts the installer, and an
/// app that stayed open would keep its own files from being replaced. Both are called from
/// WinSparkle's thread, never the main one. Sparkle on macOS quits the app by itself.
pub struct Host {
    /// Whether the app can quit now. When not, the installer is not started and WinSparkle
    /// tells the user so.
    pub can_quit: Box<dyn Fn() -> bool + Send + Sync>,
    /// Quit: the installer has been started. Must not wait for the app to have quit.
    pub quit: Box<dyn Fn() + Send + Sync>,
}

/// Starts the updater: it checks on its own schedule, as the user set it. Call once, from
/// the main thread, after the app has finished launching. True when an updater runs.
pub fn start(host: Host) -> bool {
    if STARTED.load(Ordering::SeqCst) {
        return true;
    }
    let ok = platform::start(host);
    STARTED.store(ok, Ordering::SeqCst);
    ok
}

/// Whether Check for Updates… can be offered.
pub fn available() -> bool {
    STARTED.load(Ordering::SeqCst)
}

/// Check for Updates…: checks now, with the updater's own window. Main thread only.
pub fn check_now() {
    if available() {
        platform::check_now();
    }
}

/// Stops the updater as the app quits.
pub fn stop() {
    if STARTED.swap(false, Ordering::SeqCst) {
        platform::stop();
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::cell::RefCell;

    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    use objc2_foundation::{NSBundle, NSString};

    thread_local! {
        static CONTROLLER: RefCell<Option<(Retained<AnyObject>, libloading::Library)>> = const { RefCell::new(None) };
    }

    pub fn start(_: crate::Host) -> bool {
        let bundle = NSBundle::mainBundle();
        // No feed in Info.plist (a development build or a package made without one): no check.
        let key = NSString::from_str("SUFeedURL");
        let feed = bundle.objectForInfoDictionaryKey(&key);
        if feed.is_none() {
            return false;
        }
        let Some(frameworks) = bundle.privateFrameworksPath() else { return false };
        let path = std::path::Path::new(&frameworks.to_string()).join("Sparkle.framework/Sparkle");
        let Ok(library) = (unsafe { libloading::Library::new(&path) }) else { return false };
        let Some(class) = AnyClass::get(c"SPUStandardUpdaterController") else { return false };
        let nil: *mut AnyObject = std::ptr::null_mut();
        // [[SPUStandardUpdaterController alloc] initWithStartingUpdater:YES updaterDelegate:nil
        //   userDriverDelegate:nil]
        let controller: Option<Retained<AnyObject>> = unsafe {
            let allocated: *mut AnyObject = msg_send![class, alloc];
            let made: *mut AnyObject = msg_send![
                allocated,
                initWithStartingUpdater: Bool::YES,
                updaterDelegate: nil,
                userDriverDelegate: nil
            ];
            Retained::from_raw(made)
        };
        let Some(controller) = controller else { return false };
        CONTROLLER.with(|c| *c.borrow_mut() = Some((controller, library)));
        true
    }

    pub fn check_now() {
        CONTROLLER.with(|c| {
            if let Some((controller, _)) = c.borrow().as_ref() {
                let nil: *mut AnyObject = std::ptr::null_mut();
                let _: () = unsafe { msg_send![&**controller, checkForUpdates: nil] };
            }
        });
    }

    pub fn stop() {
        // The controller lives as long as the app; dropping it at quit would only race
        // Sparkle's own shutdown. The library is never unloaded while Objective-C classes
        // from it exist.
        CONTROLLER.with(|c| std::mem::forget(c.borrow_mut().take()));
    }
}

#[cfg(windows)]
mod platform {
    use std::ffi::{c_char, c_int, CString};
    use std::sync::OnceLock;

    struct WinSparkle {
        _library: libloading::Library,
        check: unsafe extern "C" fn(),
        cleanup: unsafe extern "C" fn(),
    }

    // The functions are plain C entry points of a library that is never unloaded.
    unsafe impl Send for WinSparkle {}
    unsafe impl Sync for WinSparkle {}

    static LOADED: OnceLock<WinSparkle> = OnceLock::new();
    static HOST: OnceLock<crate::Host> = OnceLock::new();

    extern "C" fn can_shut_down() -> c_int {
        HOST.get().is_some_and(|h| (h.can_quit)()).into()
    }

    extern "C" fn shut_down() {
        if let Some(h) = HOST.get() {
            (h.quit)()
        }
    }

    #[derive(Debug, PartialEq)]
    pub(super) struct Settings {
        feed: String,
        key: String,
        version: String,
        build: String,
    }

    /// `update.ini` beside the executable.
    fn settings() -> Option<Settings> {
        let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
        parse(&std::fs::read_to_string(dir.join("update.ini")).ok()?)
    }

    /// `feed=<appcast URL>`, `key=<EdDSA public key>`, `version=<shown>` and `build=<number>`.
    pub(super) fn parse(text: &str) -> Option<Settings> {
        let value = |name: &str| {
            text.lines()
                .find_map(|l| l.trim().strip_prefix(name)?.trim_start().strip_prefix('=').map(|v| v.trim().to_owned()))
        };
        Some(Settings { feed: value("feed")?, key: value("key")?, version: value("version")?, build: value("build")? })
    }

    /// UTF-16 with the zero at the end, as WinSparkle takes a `wchar_t` string.
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    pub fn start(host: crate::Host) -> bool {
        let Some(Settings { feed, key, version, build }) = settings() else { return false };
        let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) else {
            return false;
        };
        unsafe {
            let Ok(library) = libloading::Library::new(dir.join("WinSparkle.dll")) else { return false };
            type SetStr = unsafe extern "C" fn(*const c_char);
            type SetKey = unsafe extern "C" fn(*const c_char) -> c_int;
            type SetDetails = unsafe extern "C" fn(*const u16, *const u16, *const u16);
            type SetBuild = unsafe extern "C" fn(*const u16);
            let (Ok(set_details), Ok(set_build)) = (
                library.get::<SetDetails>(b"win_sparkle_set_app_details\0"),
                library.get::<SetBuild>(b"win_sparkle_set_app_build_version\0"),
            ) else {
                return false;
            };
            let (Ok(set_url), Ok(set_key), Ok(init), Ok(check), Ok(cleanup)) = (
                library.get::<SetStr>(b"win_sparkle_set_appcast_url\0"),
                library.get::<SetKey>(b"win_sparkle_set_eddsa_public_key\0"),
                library.get::<unsafe extern "C" fn()>(b"win_sparkle_init\0"),
                library.get::<unsafe extern "C" fn()>(b"win_sparkle_check_update_with_ui\0"),
                library.get::<unsafe extern "C" fn()>(b"win_sparkle_cleanup\0"),
            ) else {
                return false;
            };
            type SetCanShutDown = unsafe extern "C" fn(extern "C" fn() -> c_int);
            type SetShutDown = unsafe extern "C" fn(extern "C" fn());
            let (Ok(set_can_shut_down), Ok(set_shut_down)) = (
                library.get::<SetCanShutDown>(b"win_sparkle_set_can_shutdown_callback\0"),
                library.get::<SetShutDown>(b"win_sparkle_set_shutdown_request_callback\0"),
            ) else {
                return false;
            };
            let (Ok(feed), Ok(key)) = (CString::new(feed), CString::new(key)) else { return false };
            set_url(feed.as_ptr());
            // ony.exe has no version resource, which WinSparkle reads otherwise and fails without.
            // The build number is what it compares with the feed's `sparkle:version`.
            set_details(wide("Sceptive").as_ptr(), wide("Ony").as_ptr(), wide(&version).as_ptr());
            set_build(wide(&build).as_ptr());
            // A key WinSparkle does not accept means no update would ever verify: no updater.
            if set_key(key.as_ptr()) == 0 {
                return false;
            }
            // `start` runs once, so nothing is there yet.
            let _ = HOST.set(host);
            set_can_shut_down(can_shut_down);
            set_shut_down(shut_down);
            init();
            let loaded = WinSparkle { check: *check, cleanup: *cleanup, _library: library };
            LOADED.set(loaded).is_ok()
        }
    }

    pub fn check_now() {
        if let Some(w) = LOADED.get() {
            unsafe { (w.check)() }
        }
    }

    pub fn stop() {
        if let Some(w) = LOADED.get() {
            unsafe { (w.cleanup)() }
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod platform {
    pub fn start(_: crate::Host) -> bool {
        false
    }
    pub fn check_now() {}
    pub fn stop() {}
}

#[cfg(test)]
mod tests {
    #[test]
    fn without_a_packaged_updater_nothing_runs() {
        // The test binary is not an app bundle with SUFeedURL, nor has update.ini beside it.
        assert!(!super::start(super::Host { can_quit: Box::new(|| true), quit: Box::new(|| {}) }));
        assert!(!super::available());
        super::check_now();
        super::stop();
    }

    #[cfg(windows)]
    #[test]
    fn update_ini_needs_every_setting() {
        // As scripts/package-windows.ps1 writes it; a base64 key ends in an equals sign.
        let whole = "feed=https://example.com/a.xml\r\nkey=abc+/=\r\nversion=0.2.0-dev\r\nbuild=181\r\n";
        let settings = format!("{:?}", super::platform::parse(whole).unwrap());
        for value in ["\"https://example.com/a.xml\"", "\"abc+/=\"", "\"0.2.0-dev\"", "\"181\""] {
            assert!(settings.contains(value), "{value} in {settings}");
        }
        // Without the build number every version in the feed would look like an update.
        assert_eq!(super::platform::parse("feed=f\nkey=k\nversion=1\n"), None);
    }
}
