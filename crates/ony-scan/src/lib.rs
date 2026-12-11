// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Finding what answers on a port across a range of addresses, for Quick Connect: type a
//! network instead of a host and the connections are made from what is there.
//!
//! The scan opens a TCP connection to each address and closes it again, which is what any
//! client does and needs no privilege of any kind. Nothing is sent and nothing is read: a
//! connection that completes means something is listening, and that is all this says. The
//! work runs on [`WORKERS`] threads at a time so that a /24 takes seconds rather than
//! minutes, and [`Scan::cancel`] stops it.
//!
//! The ranges are [`Range`]; what a scan says as it goes is [`Event`].

mod name;
mod range;
pub use name::reverse;
pub use range::{split_port, Range, TooWide, MOST_ADDRESSES};

use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How many connections are tried at once. Enough to be quick on a local network, few
/// enough that no firewall or switch reads it as a flood.
pub const WORKERS: usize = 64;

/// How long one address is given to answer. A machine on the same network answers in
/// milliseconds; one that is not there never answers at all.
pub const TIMEOUT: Duration = Duration::from_millis(500);

/// What a scan has to say, in the order it says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Something is listening on this address, and what the resolver calls it: a reverse
    /// lookup made on the worker's thread, because only an address that answered is looked
    /// up. None when it has no name (see [`reverse`]).
    Found { address: Ipv4Addr, name: Option<String> },
    /// `done` of `total` addresses have been tried. The workers count and report at the
    /// same time, so two of these can arrive the other way round: show the largest `done`
    /// seen rather than the last one.
    Progress { done: u32, total: u32 },
    /// Every address has been tried, or the scan was cancelled.
    Ended { cancelled: bool },
}

/// A scan under way. Dropping it cancels it, as calling [`Scan::cancel`] does; the threads
/// then end as each connection it is waiting on times out.
pub struct Scan {
    stop: Arc<AtomicBool>,
    range: Range,
    port: u16,
}

impl Scan {
    /// Starts scanning `range` on `port`, calling `say` with every [`Event`] from the
    /// threads doing the work, so the caller must send them where they are wanted rather
    /// than touch its own state here.
    pub fn start(range: Range, port: u16, say: impl Fn(Event) + Send + Sync + 'static) -> Scan {
        let stop = Arc::new(AtomicBool::new(false));
        let total = range.count();
        let addresses = Arc::new(Mutex::new(range.addresses()));
        let done = Arc::new(AtomicU32::new(0));
        let say = Arc::new(say);
        let running = Arc::new(AtomicU32::new(0));
        for _ in 0..WORKERS.min(total as usize) {
            let (stop, addresses, done, say, running) =
                (stop.clone(), addresses.clone(), done.clone(), say.clone(), running.clone());
            running.fetch_add(1, Ordering::SeqCst);
            // A worker takes the next address, tries it, and says what it found.
            std::thread::spawn(move || {
                loop {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let Some(address) = addresses.lock().ok().and_then(|mut it| it.next()) else { break };
                    if answers(address, port) && !stop.load(Ordering::Relaxed) {
                        // The resolver is asked here, on this worker, and only for an
                        // address that answered: a scan makes a handful of lookups, not one
                        // per address, and a slow resolver holds up no other worker.
                        let name = crate::reverse(address);
                        say(Event::Found { address, name });
                    }
                    say(Event::Progress { done: done.fetch_add(1, Ordering::SeqCst) + 1, total });
                }
                // The last worker out says the scan is over, whichever way it ended.
                if running.fetch_sub(1, Ordering::SeqCst) == 1 {
                    say(Event::Ended { cancelled: stop.load(Ordering::Relaxed) });
                }
            });
        }
        Scan { stop, range, port }
    }

    /// Stops the scan. The threads end as the connections they wait on time out, and the
    /// [`Event::Ended`] that follows says it was cancelled.
    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn range(&self) -> Range {
        self.range
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Whether anything is listening: a connection that completes, or is refused by something
/// that is there. A refusal says the address is a machine, not that the port is open, so it
/// does not count; only a connection does.
fn answers(address: Ipv4Addr, port: u16) -> bool {
    match TcpStream::connect_timeout(&SocketAddr::from((address, port)), TIMEOUT) {
        Ok(stream) => {
            // Closed at once: nothing is sent and nothing is read, so no program on the
            // other side sees more than a connection that opened and went away.
            let _ = stream.shutdown(std::net::Shutdown::Both);
            true
        }
        Err(e) => {
            debug_assert!(
                matches!(
                    e.kind(),
                    ErrorKind::ConnectionRefused
                        | ErrorKind::TimedOut
                        | ErrorKind::HostUnreachable
                        | ErrorKind::NetworkUnreachable
                        | ErrorKind::PermissionDenied
                        | ErrorKind::WouldBlock
                        | ErrorKind::Other
                ),
                "unexpected error from a connect: {e:?}"
            );
            false
        }
    }
}
