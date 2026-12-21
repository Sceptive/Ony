// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The KeePassXC client against the fake KeePassXC (`keepassxc::fake`), which speaks the real
//! protocol: the key exchange, sealed messages, nonces, error codes and unsolicited signals.
#![cfg(unix)]

use std::os::unix::net::UnixListener;
use std::time::{Duration, Instant};

use ony_vault::keepassxc::fake::{temp_dir, Fake, State};
use ony_vault::keepassxc::{self, Association, Endpoint, Error, Session};

const NEVER: &dyn Fn() -> bool = &|| false;

fn approved_with_entry() -> State {
    State {
        approve: true,
        entries: vec![
            ("ssh://web-01", "aaaa0000aaaa0000aaaa0000aaaa0000", "web-01", "deploy", "s3cret"),
            ("ssh://web-01", "bbbb0000bbbb0000bbbb0000bbbb0000", "web-01 root", "root", "r00t"),
        ],
        ..State::default()
    }
}

#[test]
fn ony_associates_once_and_then_reads_a_login() {
    let fake = Fake::start(approved_with_entry());
    let association = fake.session().associate(NEVER).unwrap();
    assert_eq!(association.id, "ony-test");

    // A new conversation, as each connection makes.
    fake.session().test_associate(&association, NEVER).unwrap();
    let login =
        keepassxc::login(&fake.endpoints(), &association, "BBBB0000BBBB0000BBBB0000BBBB0000", "ssh://web-01", NEVER)
            .unwrap();
    assert_eq!((login.name.as_str(), login.login.as_str(), login.password.as_str()), ("web-01 root", "root", "r00t"));
    assert_eq!(fake.state.lock().unwrap().conversations, 3);
}

#[test]
fn the_logins_for_an_address_are_listed_without_unlocking() {
    let fake = Fake::start(approved_with_entry());
    let association = fake.session().associate(NEVER).unwrap();
    let logins = fake.session().logins("ssh://web-01", &association, false, NEVER).unwrap();
    let names: Vec<&str> = logins.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["web-01", "web-01 root"]);
    assert!(fake.session().logins("ssh://elsewhere", &association, false, NEVER).unwrap().is_empty());
    assert!(fake.state.lock().unwrap().asked.iter().all(|(_, unlock)| !unlock));
}

#[test]
fn an_entry_missing_for_its_address_is_not_found() {
    let fake = Fake::start(approved_with_entry());
    let association = fake.session().associate(NEVER).unwrap();
    let missing = keepassxc::login(&fake.endpoints(), &association, "cccc", "ssh://web-01", NEVER);
    assert_eq!(missing.err(), Some(Error::NotFound));
}

#[test]
fn a_locked_database_is_unlocked_only_when_reading_a_password() {
    let fake = Fake::start(State { locked: true, unlock_on_request: true, ..approved_with_entry() });
    let association = Association { id: "ony-test".into(), key: "k".into() };
    fake.state.lock().unwrap().associations.push((association.id.clone(), association.key.clone()));

    assert_eq!(fake.session().logins("ssh://web-01", &association, false, NEVER).err(), Some(Error::Locked));
    let login =
        keepassxc::login(&fake.endpoints(), &association, "aaaa0000aaaa0000aaaa0000aaaa0000", "ssh://web-01", NEVER)
            .unwrap();
    assert_eq!(login.password.as_str(), "s3cret");
    let asked = fake.state.lock().unwrap().asked.clone();
    assert_eq!(asked, [("get-logins".into(), false), ("get-logins".into(), true)]);
}

#[test]
fn keepassxc_refusals_are_named() {
    let fake = Fake::start(State { approve: false, ..approved_with_entry() });
    assert_eq!(fake.session().associate(NEVER).err(), Some(Error::Denied));
    let stranger = Association { id: "someone".into(), key: "else".into() };
    assert_eq!(fake.session().test_associate(&stranger, NEVER).err(), Some(Error::NotAssociated));
    assert_eq!(fake.session().logins("ssh://web-01", &stranger, false, NEVER).err(), Some(Error::NotAssociated));
}

#[test]
fn signals_between_answers_are_skipped() {
    let fake = Fake::start(State { signals: true, ..approved_with_entry() });
    let association = fake.session().associate(NEVER).unwrap();
    assert_eq!(fake.session().logins("ssh://web-01", &association, false, NEVER).unwrap().len(), 2);
}

#[test]
fn an_answer_with_the_wrong_nonce_is_refused() {
    let fake = Fake::start(State { bad_nonce: true, ..approved_with_entry() });
    let never = || false;
    let channel = keepassxc::connect(&fake.endpoints(), &never).unwrap();
    assert_eq!(Session::open(channel, &never).err(), Some(Error::Protocol("nonce")));
}

#[test]
fn waiting_for_keepassxc_can_be_given_up() {
    let fake = Fake::start(State { silent: true, ..approved_with_entry() });
    let association = Association { id: "ony-test".into(), key: "k".into() };
    let started = Instant::now();
    let give_up = move || started.elapsed() > Duration::from_millis(300);
    let result = fake.session().logins("ssh://web-01", &association, true, &give_up);
    assert_eq!(result.err(), Some(Error::Cancelled));
    assert!(started.elapsed() < Duration::from_secs(3), "gave up in {:?}", started.elapsed());
}

#[test]
fn no_keepassxc_is_not_running() {
    let dir = temp_dir();
    let missing = dir.0.join("none.sock");
    // A socket KeePassXC left behind when it quit: there, but nobody listens.
    let stale = dir.0.join("stale.sock");
    drop(UnixListener::bind(&stale).unwrap());
    let endpoints = [Endpoint::Socket(missing), Endpoint::Socket(stale)];
    assert_eq!(keepassxc::connect(&endpoints, NEVER).err().map(|e| e.to_string()), Some(Error::NotRunning.to_string()));
}

#[test]
fn the_next_endpoint_is_tried_when_one_is_not_there() {
    let fake = Fake::start(approved_with_entry());
    let endpoints = [Endpoint::Socket(fake.path.with_file_name("none.sock")), Endpoint::Socket(fake.path.clone())];
    let channel = keepassxc::connect(&endpoints, NEVER).unwrap();
    Session::open(channel, NEVER).unwrap().associate(NEVER).unwrap();
}
