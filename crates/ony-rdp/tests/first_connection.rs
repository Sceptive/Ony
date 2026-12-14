// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The first connection of a process that has used no socket before, as the app's is: in a
//! file of its own, so that nothing else in the test binary (the test server, a listener)
//! has started anything first. On Windows every socket call fails until Winsock is started,
//! and FreeRDP leaves that to the program: without it the address 127.0.0.1 came back as a
//! host name that could not be found.

#![cfg(any(target_os = "macos", target_os = "linux", windows))]

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ony_rdp::{CertificateQuestion, Config, Event, Handler, Session};

#[derive(Default)]
struct Ended(Mutex<Option<Option<String>>>);

impl Handler for Ended {
    fn event(&self, event: Event) {
        if let Event::Disconnected { reason, .. } = event {
            *self.0.lock().unwrap() = Some(reason);
        }
    }
    fn verify_certificate(&self, _: CertificateQuestion) -> bool {
        false
    }
}

#[test]
fn an_address_is_reached_without_anything_started_first() {
    let ended = Arc::new(Ended::default());
    // Port 1: nothing listens there, so the connection is refused at once.
    let config = Config { host: "127.0.0.1".into(), port: 1, user: "tester".into(), ..Default::default() };
    let session = Session::start(&config, ended.clone()).expect("the session did not start");
    let deadline = Instant::now() + Duration::from_secs(30);
    let reason = loop {
        if let Some(reason) = ended.0.lock().unwrap().clone() {
            break reason;
        }
        assert!(Instant::now() < deadline, "the session did not end");
        std::thread::sleep(Duration::from_millis(20));
    };
    drop(session);
    assert_eq!(reason.as_deref(), Some("RDP.Reason.Unreachable"));
}
