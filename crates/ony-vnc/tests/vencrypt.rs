// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! VeNCrypt's TLS logons against a real server: TigerVNC, which scripts/vnc-test-server.sh
//! starts and points these tests at with `ONY_TEST_VNC_TLSPLAIN` and `ONY_TEST_VNC_X509`
//! (`user:password@host:port` each) and `ONY_TEST_VNC_CA` (the certificate authority of the
//! X509 server, whose certificate names `vnc.ony.test`). Without them each test says it was
//! skipped and passes, as on CI.

#![cfg(any(target_os = "macos", target_os = "linux", windows))]

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ony_vnc::{Config, Event, Handler, Session};

#[derive(Default)]
struct Recorder {
    events: Mutex<Vec<Event>>,
}

impl Handler for Recorder {
    fn event(&self, event: Event) {
        self.events.lock().unwrap().push(event);
    }
}

/// The server `var` names, as a configuration, or None after saying the test is skipped.
fn server(test: &str, var: &str) -> Option<Config> {
    let Ok(spec) = std::env::var(var) else {
        eprintln!("{test}: skipped, {var} is not set (see scripts/vnc-test-server.sh)");
        return None;
    };
    let (login, address) = spec.rsplit_once('@').expect("user:password@host:port");
    let (user, password) = login.split_once(':').expect("user:password");
    let (host, port) = address.rsplit_once(':').expect("host:port");
    Some(Config {
        host: host.to_owned(),
        port: port.parse().expect("a port"),
        username: user.to_owned(),
        password: password.to_owned(),
        encodings: "tight zrle raw".into(),
        ..Default::default()
    })
}

/// Connects and waits for the first of: connected, or ended. Returns the ending's reason and
/// LibVNCClient's error, or None when it connected.
fn outcome(config: &Config) -> Option<(Option<String>, Option<String>)> {
    let recorder = Arc::new(Recorder::default());
    let session = Session::start(config, recorder.clone()).expect("starts");
    let start = Instant::now();
    loop {
        {
            let events = recorder.events.lock().unwrap();
            for e in events.iter() {
                match e {
                    Event::Connected { .. } => {
                        drop(events);
                        session.stop();
                        return None;
                    }
                    Event::Disconnected { error, reason } => return Some((reason.clone(), error.clone())),
                    _ => {}
                }
            }
        }
        assert!(start.elapsed() < Duration::from_secs(20), "neither connected nor ended");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The account would go inside TLS that proves nothing about who answers: not sent.
#[test]
fn tls_plain_is_refused_without_a_tunnel() {
    let Some(config) = server("tls_plain_is_refused_without_a_tunnel", "ONY_TEST_VNC_TLSPLAIN") else { return };
    let ended = outcome(&config).expect("refused");
    assert_eq!(ended.0.as_deref(), Some("Ony.VNC.Reason.AnonymousPlainRefused"), "{ended:?}");
}

/// Through an SSH tunnel (here only said so: the server is the same), the same logon goes.
#[test]
fn tls_plain_logs_on_through_a_tunnel() {
    let Some(mut config) = server("tls_plain_logs_on_through_a_tunnel", "ONY_TEST_VNC_TLSPLAIN") else { return };
    config.tunnelled = true;
    assert_eq!(outcome(&config), None, "connected");
}

/// X509 reached by another name (as through a tunnel, at 127.0.0.1): checked against the
/// server's own name, which its certificate carries, and refused without it.
#[test]
fn x509_is_checked_against_the_servers_own_name() {
    let Some(mut config) = server("x509_is_checked_against_the_servers_own_name", "ONY_TEST_VNC_X509") else { return };
    let ca = std::env::var("ONY_TEST_VNC_CA").expect("ONY_TEST_VNC_CA with ONY_TEST_VNC_X509");
    config.trust_anchors = Some(ca.into());
    // 127.0.0.1 is not the name in the certificate.
    let ended = outcome(&config).expect("refused for the wrong name");
    assert!(ended.0.is_some(), "a reason: {ended:?}");
    config.verify_host = Some("vnc.ony.test".into());
    assert_eq!(outcome(&config), None, "connected");
}
