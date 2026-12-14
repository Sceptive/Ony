// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Asking the person at the computer to prove they are its owner, before Ony reads a master
//! password from the secret store (docs/ONY_SEC_PLAN.md, S4). On macOS this is
//! LocalAuthentication's device-owner policy: Touch ID, an Apple Watch, or the Mac's own
//! password. Elsewhere there is nothing to ask with, and [`available`] says so.
//!
//! This is a gate in Ony, not an access rule on the Keychain item: another program running as
//! the person can still ask the Keychain for it, and the Keychain asks the person then.

use std::sync::Mutex;

/// What tests answer instead of the system, when set.
static TEST_ANSWER: Mutex<Option<bool>> = Mutex::new(None);

/// For tests: answers every question with `answer` without asking, or asks again with `None`.
pub fn set_test_answer(answer: Option<bool>) {
    *TEST_ANSWER.lock().unwrap_or_else(|e| e.into_inner()) = answer;
}

fn test_answer() -> Option<bool> {
    *TEST_ANSWER.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether this computer can ask (Touch ID, a watch, or the login password).
pub fn available() -> bool {
    test_answer().is_some() || imp::available()
}

/// Asks, showing `reason`, and calls `done` with whether the person proved it. `done` may run
/// on another thread.
pub fn authenticate(reason: &str, done: impl FnOnce(bool) + Send + 'static) {
    match test_answer() {
        Some(answer) => done(answer),
        None => imp::authenticate(reason, Box::new(done)),
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::sync::Mutex;

    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSError, NSString};
    use objc2_local_authentication::{LAContext, LAPolicy};

    pub fn available() -> bool {
        let context = unsafe { LAContext::new() };
        // SAFETY: a preflight check with a documented policy.
        unsafe { context.canEvaluatePolicy_error(LAPolicy::DeviceOwnerAuthentication) }.is_ok()
    }

    pub fn authenticate(reason: &str, done: Box<dyn FnOnce(bool) + Send>) {
        let context = unsafe { LAContext::new() };
        let done = Mutex::new(Some(done));
        // The block keeps the context alive until the system answers.
        let keep = context.clone();
        let reply = RcBlock::new(move |ok: Bool, _error: *mut NSError| {
            let _ = &keep;
            if let Some(done) = done.lock().unwrap_or_else(|e| e.into_inner()).take() {
                done(ok.as_bool());
            }
        });
        // SAFETY: the block only moves values that are Send, and is called once by the system.
        unsafe {
            context.evaluatePolicy_localizedReason_reply(
                LAPolicy::DeviceOwnerAuthentication,
                &NSString::from_str(reason),
                &reply,
            )
        };
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    pub fn available() -> bool {
        false
    }
    pub fn authenticate(_: &str, done: Box<dyn FnOnce(bool) + Send>) {
        done(false)
    }
}
