// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! A session on a thread of its own.
//!
//! The thread opens the session, then takes requests one at a time from a channel and
//! answers each on a channel of its own: a single answer for the catalog, a stream of
//! [`Event`]s for a run. Dropping the [`Connection`] closes the request channel, the thread
//! finishes what it is doing, and the session is closed on it.

use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use futures_channel::{mpsc as stream, oneshot};

use crate::{open_session, CancelHandle, Event, Object, Run, RunError, Session, Target};

enum Request {
    Databases(oneshot::Sender<Result<Vec<String>, String>>),
    Schemas(String, oneshot::Sender<Result<Vec<String>, String>>),
    Objects(String, String, oneshot::Sender<Result<Vec<Object>, String>>),
    Run(Run, stream::UnboundedSender<Event>),
}

/// A connected session, owned by its thread.
pub struct Connection {
    requests: mpsc::Sender<Request>,
    cancel: CancelHandle,
    certificate: Option<String>,
}

impl Connection {
    /// Opens a session for `target` on a new thread. The answer comes when the session has
    /// connected (or failed to), without the caller's thread waiting for it.
    pub fn open(target: Target) -> oneshot::Receiver<Result<Connection, String>> {
        let (answer, opened) = oneshot::channel();
        let name = format!("ony-db {}", target.engine.map(|e| e.protocol()).unwrap_or("?"));
        let spawned = thread::Builder::new().name(name).spawn(move || {
            let mut session = match open_session(&target) {
                Ok(s) => s,
                Err(e) => {
                    let _ = answer.send(Err(e));
                    return;
                }
            };
            let (requests, incoming) = mpsc::channel();
            let connection =
                Connection { requests, cancel: session.cancel_handle(), certificate: session.certificate() };
            if answer.send(Ok(connection)).is_err() {
                return;
            }
            serve(session.as_mut(), incoming);
        });
        // A thread that could not be started drops the closure, and with it `answer`: the
        // caller sees the channel close, and reports that as the failure.
        drop(spawned);
        opened
    }

    /// The SHA-256 of the server's certificate, in lower-case hex (see [`Session::certificate`]).
    pub fn certificate(&self) -> Option<&str> {
        self.certificate.as_deref()
    }

    /// The databases the session can see (see [`Session::databases`]).
    pub fn databases(&self) -> oneshot::Receiver<Result<Vec<String>, String>> {
        let (tx, rx) = oneshot::channel();
        let _ = self.requests.send(Request::Databases(tx));
        rx
    }

    pub fn schemas(&self, database: &str) -> oneshot::Receiver<Result<Vec<String>, String>> {
        let (tx, rx) = oneshot::channel();
        let _ = self.requests.send(Request::Schemas(database.to_owned(), tx));
        rx
    }

    pub fn objects(&self, database: &str, schema: &str) -> oneshot::Receiver<Result<Vec<Object>, String>> {
        let (tx, rx) = oneshot::channel();
        let _ = self.requests.send(Request::Objects(database.to_owned(), schema.to_owned(), tx));
        rx
    }

    /// Runs SQL. The stream ends after [`Event::Done`], [`Event::Cancelled`] or
    /// [`Event::Error`]; a run asked for while another is under way starts when it ends.
    pub fn run(&self, run: Run) -> stream::UnboundedReceiver<Event> {
        let (tx, rx) = stream::unbounded();
        let _ = self.requests.send(Request::Run(run, tx));
        rx
    }

    /// Stops the run under way, if there is one.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }
}

fn serve(session: &mut dyn Session, incoming: mpsc::Receiver<Request>) {
    for request in incoming {
        match request {
            Request::Databases(tx) => {
                let _ = tx.send(session.databases());
            }
            Request::Schemas(db, tx) => {
                let _ = tx.send(session.schemas(&db));
            }
            Request::Objects(db, schema, tx) => {
                let _ = tx.send(session.objects(&db, &schema));
            }
            Request::Run(run, tx) => {
                let started = Instant::now();
                let end = match session.run(&run, &mut |e| {
                    let _ = tx.unbounded_send(e);
                }) {
                    Ok(()) => Event::Done { elapsed: started.elapsed() },
                    Err(RunError::Cancelled) => Event::Cancelled,
                    Err(RunError::Failed(e)) => Event::Error(e),
                };
                let _ = tx.unbounded_send(end);
            }
        }
    }
}
