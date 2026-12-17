// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! A process that exits right after it closed a session, as the app does when it quits with
//! an RDP tab open. The session is freed on a thread of its own, and exit ran WinPR's cleanup
//! while that thread was still in FreeRDP: the process crashed in `WLog_Get`, in about two
//! runs out of three. The test runs itself as a child process several times, each child
//! closing a session as its test returns, and every child has to exit cleanly.

#![cfg(any(target_os = "macos", target_os = "linux", windows))]

use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ony_rdp::{CertificateQuestion, Config, Event, Handler, Session};

const CHILD: &str = "ONY_RDP_EXIT_AFTER_CLOSE_CHILD";
const RUNS: usize = 10;

#[derive(Default)]
struct Ended(Mutex<bool>);

impl Handler for Ended {
    fn event(&self, event: Event) {
        if let Event::Disconnected { .. } = event {
            *self.0.lock().unwrap() = true;
        }
    }
    fn verify_certificate(&self, _: CertificateQuestion) -> bool {
        false
    }
}

/// In the child: a session that ends, and is closed as the test returns; the test harness then
/// ends the process, as the app's main thread does when it quits.
fn close() {
    let ended = Arc::new(Ended::default());
    // Port 1: nothing listens there, so the connection is refused at once.
    let config = Config { host: "127.0.0.1".into(), port: 1, user: "tester".into(), ..Default::default() };
    let session = Session::start(&config, ended.clone()).expect("the session did not start");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !*ended.0.lock().unwrap() {
        assert!(Instant::now() < deadline, "the session did not end");
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(session);
}

#[test]
fn exiting_right_after_closing_a_session_does_not_crash() {
    if std::env::var_os(CHILD).is_some() {
        close();
        return;
    }
    let me = std::env::current_exe().unwrap();
    for run in 1..=RUNS {
        let out = Command::new(&me)
            .args(["--exact", "exiting_right_after_closing_a_session_does_not_crash", "--nocapture"])
            .env(CHILD, "1")
            .output()
            .expect("the child did not start");
        assert!(out.status.success(), "run {run} of {RUNS} ended with {}", out.status);
    }
}
