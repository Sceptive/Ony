// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The name a Windows computer puts on its own certificate, asked for without logging on.
//!
//! An RDP server that speaks TLS offers a certificate before anything is authenticated, and
//! a Windows machine that was never given one of its own makes a self-signed certificate
//! whose subject is its computer name. That is often the only name a machine has: plenty of
//! networks have no reverse DNS at all.
//!
//! So this starts a session, waits for the certificate the engine is about to judge, and
//! **refuses** it, which ends the connection there. No account is sent, nothing is logged
//! on, and the server records no failed sign-in: CredSSP comes after TLS, and this never
//! gets that far.

use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::trust;
use crate::types::{CertificateQuestion, Event, Handler};
use crate::{Config, Session};

/// The subject name on the certificate at `host`, or None: nothing there, no TLS, no name
/// in it, or `wait` went by. Blocking, and on a network timeout slow, so not for the
/// interface's own thread.
///
/// Where the engine is not built (Windows for now) the session cannot start, so this is
/// None and the caller carries on with no name.
pub fn certificate_name(host: &str, port: u16, wait: Duration) -> Option<String> {
    let (tx, rx) = channel();
    let config = Config {
        host: host.to_owned(),
        port,
        // No account: the certificate comes first, and the connection ends before anything
        // would be sent.
        user: String::new(),
        domain: String::new(),
        password: None,
        // A size is asked for by the protocol; no desktop will ever be drawn.
        width: 1024,
        height: 768,
        scale_percent: 100,
        ..Default::default()
    };
    let handler = Arc::new(Probe { said: Mutex::new(Some(tx)) });
    let session = Session::start(&config, handler).ok()?;
    let answer = rx.recv_timeout(wait).ok();
    // Refused above, but say so from this side as well, so the engine's thread is not left
    // waiting on a network that has gone quiet.
    session.stop();
    let pem = answer?;
    let leaf = trust::der_certificates(&pem).into_iter().next()?;
    let subject = trust::info(&leaf).subject;
    // "?" is what the parser gives when it cannot read the subject at all.
    (!subject.is_empty() && subject != "?" && subject != host).then_some(subject)
}

/// Hears the one thing this cares about and refuses everything.
struct Probe {
    said: Mutex<Option<Sender<String>>>,
}

impl Handler for Probe {
    fn event(&self, _event: Event) {}

    /// The certificate, and the end of the connection: false refuses it.
    fn verify_certificate(&self, question: CertificateQuestion) -> bool {
        if let Ok(mut said) = self.said.lock() {
            // The gateway's certificate is not the computer's; only the server's own.
            if !question.gateway {
                if let Some(tx) = said.take() {
                    let _ = tx.send(question.pem);
                }
            }
        }
        false
    }
}
