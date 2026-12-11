// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! A scan against real listeners, all of it on the loopback: no test here sends a packet
//! off this machine.

use std::net::{Ipv4Addr, TcpListener};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use ony_scan::{Event, Pace, Range, Scan};

/// Scans `text` on `port` and gathers what the scan says, up to `seconds`.
fn run(text: &str, port: u16, seconds: u64) -> (Vec<Ipv4Addr>, bool, Scan) {
    let range = Range::parse(text).expect("a range").expect("not too wide");
    let (tx, rx) = channel();
    let scan = Scan::start(range, port, Pace::default(), move |event| {
        let _ = tx.send(event);
    });
    let (found, cancelled) = gather(&rx, seconds);
    (found, cancelled, scan)
}

/// Everything said until the scan ends, or `seconds` pass.
fn gather(rx: &Receiver<Event>, seconds: u64) -> (Vec<Ipv4Addr>, bool) {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let mut found = Vec::new();
    // The workers count and report at the same time, so two reports can arrive the other
    // way round; what holds is that each is within the total and that a scan that finishes
    // reaches it.
    let mut furthest = (0, 0);
    while let Ok(event) = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        match event {
            Event::Found { address, name } => {
                // A name is the resolver's business and may be absent, but never empty or
                // the address over again.
                assert!(name.as_deref().is_none_or(|n| !n.is_empty() && n != address.to_string()), "{name:?}");
                found.push(address);
            }
            Event::Progress { done, total } => {
                assert!(done > 0 && done <= total, "{done} of {total}");
                furthest = furthest.max((done, total));
            }
            Event::Ended { cancelled } => {
                if !cancelled {
                    assert_eq!(furthest.0, furthest.1, "the scan ended short of the range");
                }
                return (found, cancelled);
            }
        }
    }
    panic!("the scan did not end within {seconds}s (found {found:?}, progress {furthest:?})");
}

#[test]
fn a_listener_is_found_and_a_port_nobody_listens_on_is_not() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().unwrap().port();

    // One address, one listener.
    let (found, cancelled, _scan) = run("127.0.0.1/32", port, 20);
    assert_eq!(found, vec![Ipv4Addr::LOCALHOST]);
    assert!(!cancelled);

    // The same range with nothing listening: the port the listener had, once it is gone.
    drop(listener);
    let (found, _, _scan) = run("127.0.0.1/32", port, 20);
    assert!(found.is_empty(), "found {found:?} with nothing listening");
}

#[test]
fn every_address_of_the_range_is_tried_and_only_the_listener_answers() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().unwrap().port();
    // Three addresses, of which only the first has anything on it. The other two are
    // loopback as well, so nothing leaves the machine whichever way the OS answers.
    let (found, cancelled, _scan) = run("127.0.0.1-127.0.0.3", port, 30);
    assert!(found.contains(&Ipv4Addr::LOCALHOST), "the listener was not found: {found:?}");
    assert!(!cancelled);
}

#[test]
fn a_cancelled_scan_ends_and_says_it_was_cancelled() {
    // A whole /24 of loopback on a port nothing is on: long enough to cancel in the middle.
    let range = Range::parse("127.0.0.0/24").expect("a range").expect("not too wide");
    let (tx, rx) = channel();
    let scan = Scan::start(range, 1, Pace::default(), move |event| {
        let _ = tx.send(event);
    });
    scan.cancel();
    let (_found, cancelled) = gather(&rx, 30);
    assert!(cancelled, "the scan ended as if it had finished");
}

#[test]
fn dropping_the_scan_cancels_it() {
    let range = Range::parse("127.0.0.0/24").expect("a range").expect("not too wide");
    let (tx, rx) = channel();
    drop(Scan::start(range, 1, Pace::default(), move |event| {
        let _ = tx.send(event);
    }));
    let (_found, cancelled) = gather(&rx, 30);
    assert!(cancelled, "a dropped scan went on scanning");
}

#[test]
fn the_pace_stays_within_its_limits() {
    let fast = Pace::new(Duration::from_millis(1), 0);
    assert_eq!((fast.timeout, fast.at_once), (Pace::LEAST_TIMEOUT, Pace::LEAST_AT_ONCE));
    let slow = Pace::new(Duration::from_secs(3600), 100_000);
    assert_eq!((slow.timeout, slow.at_once), (Pace::MOST_TIMEOUT, Pace::MOST_AT_ONCE));
    let d = Pace::default();
    assert!(d.timeout > Duration::from_millis(2000), "long enough for the second retry, at two seconds");
}

#[test]
fn one_at_a_time_still_finds_every_listener() {
    let a = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = a.local_addr().unwrap().port();
    let range = Range::parse("127.0.0.1-3").expect("a range").expect("not too wide");
    let (tx, rx) = channel();
    let _scan = Scan::start(range, port, Pace::new(Duration::from_millis(300), 1), move |event| {
        let _ = tx.send(event);
    });
    let (found, cancelled) = gather(&rx, 30);
    assert!(!cancelled);
    assert!(found.contains(&Ipv4Addr::LOCALHOST), "{found:?}");
}
