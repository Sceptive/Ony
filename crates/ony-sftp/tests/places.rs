// SPDX-License-Identifier: GPL-2.0-or-later
// Ony: this computer and the test server as places, and what a server can do wrong.

mod common;

use std::io::{Read, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{behaves, get, list, name, noise, put, Scratch};
use ony_sftp::protocol::{self as p, Body};
use ony_sftp::test_server::{connect, Faults};
use ony_sftp::{Error, Local, Place, PlacePath, Remote, Session, Starting, WriteMode};

fn remote(s: &Scratch, faults: Faults) -> Remote {
    Remote::new(Arc::new(connect(&s.0, faults).unwrap()))
}

fn top() -> PlacePath {
    PlacePath::new("/")
}

fn at(n: &str) -> PlacePath {
    PlacePath::new(&format!("/{n}"))
}

fn greeting() -> Vec<u8> {
    Body::bare(p::VERSION_REPLY).u32(p::VERSION).packet()
}

#[test]
fn this_computer_is_a_place() {
    let s = Scratch::new("local");
    behaves(&Local, &PlacePath::local(&s.0).unwrap());
    let home = Local.home().unwrap();
    assert!(Local.stat(&home, true).is_ok());
    let roots = Local.roots();
    assert!(!roots.is_empty());
    assert_eq!(Local.parent(&roots[0]), None);
}

#[test]
fn a_server_is_a_place() {
    let s = Scratch::new("server");
    behaves(&remote(&s, Faults::default()), &top());
}

#[test]
fn a_server_without_extensions_that_sends_short_blocks_is_a_place() {
    let s = Scratch::new("plain");
    behaves(&remote(&s, Faults { no_extensions: true, longest_read: Some(10_000), ..Faults::default() }), &top());
}

#[test]
fn parents_and_the_top() {
    let s = Scratch::new("parents");
    let r = remote(&s, Faults::default());
    let parent = |x: &str| r.parent(&PlacePath::new(x)).map(|x| x.display());
    assert_eq!(parent("/a/b"), Some("/a".into()));
    assert_eq!(parent("/a/b/"), Some("/a".into()));
    assert_eq!(parent("/a"), Some("/".into()));
    assert_eq!(parent("/"), None);
    assert_eq!(r.home().unwrap(), top());
}

#[test]
fn names_that_lead_out_of_the_folder_are_refused_and_told() {
    let s = Scratch::new("hostile");
    std::fs::write(s.0.join("good"), b"").unwrap();
    let extra_names =
        vec![b"../evil".to_vec(), b"/etc/passwd".to_vec(), b"a\0b".to_vec(), b"".to_vec(), b"caf\xe9".to_vec()];
    let r = remote(&s, Faults { extra_names, ..Faults::default() });
    let mut names = Vec::new();
    let end = r
        .list(&top(), &mut |b| {
            names.extend(b.into_iter().map(|e| e.name.bytes().to_vec()));
            true
        })
        .unwrap();
    names.sort();
    assert_eq!(names, [b"caf\xe9".to_vec(), b"good".to_vec()]);
    assert_eq!(end.refused.len(), 4, "{:?}", end.refused);
}

#[test]
fn windows_refuses_a_servers_name_that_would_leave_the_folder() {
    let folder = PlacePath::local(&std::env::temp_dir()).unwrap();
    for n in ["..\\evil", "C:evil", "file:stream", "CON"] {
        assert_eq!(Local.join(&folder, &name(n)).is_err(), cfg!(windows), "{n}");
        assert!(Local.join(&folder, &Local.usable_name(&name(n))).is_ok(), "{n}");
    }
}

#[test]
fn a_full_disk_is_an_error_of_the_write() {
    let s = Scratch::new("full");
    let r = remote(&s, Faults { full_after: Some(500_000), ..Faults::default() });
    assert!(matches!(put(&r, &at("f"), WriteMode::New, &noise(1_000_000)), Err(Error::Server { .. })));
    // The session goes on.
    assert_eq!(list(&r, &top()).len(), 1);
}

#[test]
fn a_refusal_is_told_as_one() {
    let s = Scratch::new("refused");
    std::fs::write(s.0.join("f"), b"x").unwrap();
    let r = remote(&s, Faults { read_only: true, ..Faults::default() });
    assert!(matches!(put(&r, &at("g"), WriteMode::New, b""), Err(Error::Denied)));
    assert!(matches!(r.remove_file(&at("f")), Err(Error::Denied)));
    assert!(matches!(r.make_folder(&at("d")), Err(Error::Denied)));
    assert!(matches!(r.rename(&at("f"), &at("g"), true), Err(Error::Denied)));
}

#[test]
fn a_lost_connection_ends_a_read_and_everything_after_it() {
    let s = Scratch::new("lost");
    std::fs::write(s.0.join("f"), noise(5_000_000)).unwrap();
    let r = remote(&s, Faults { hang_up_at: Some(50), ..Faults::default() });
    assert!(matches!(get(&r, &at("f"), 0), Err(Error::Ended(_))));
    assert!(!r.session().alive());
    assert!(matches!(r.home(), Err(Error::Ended(_))));
}

#[test]
fn closing_wakes_whoever_waits() {
    // A server that greets and then says nothing.
    let (to_client, mut server_out) = std::io::pipe().unwrap();
    let (mut server_in, from_client) = std::io::pipe().unwrap();
    server_out.write_all(&greeting()).unwrap();
    let session = Arc::new(Session::over(to_client, from_client).unwrap());
    let asking = session.clone();
    let waiter = std::thread::spawn(move || Remote::new(asking).home());
    // INIT, then the question: now it is waiting.
    let mut seen = [0u8; 9 + 14];
    server_in.read_exact(&mut seen).unwrap();
    let start = Instant::now();
    session.close();
    assert!(matches!(waiter.join().unwrap(), Err(Error::Ended(_))));
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn answers_may_come_in_another_order() {
    let (to_client, mut server_out) = std::io::pipe().unwrap();
    let (mut server_in, from_client) = std::io::pipe().unwrap();
    server_out.write_all(&greeting()).unwrap();
    let session = Session::over(to_client, from_client).unwrap();
    let first = session.send(p::STAT, |b| b.string(b"1")).unwrap();
    let second = session.send(p::STAT, |b| b.string(b"2")).unwrap();
    let mut seen = [0u8; 9 + 2 * 14];
    server_in.read_exact(&mut seen).unwrap();
    for id in [2u32, 1] {
        server_out.write_all(&Body::new(p::HANDLE, id).string(&[id as u8]).packet()).unwrap();
    }
    assert_eq!(session.wait(first).unwrap(), p::Reply::Handle(vec![1]));
    assert_eq!(session.wait(second).unwrap(), p::Reply::Handle(vec![2]));
}

#[test]
fn a_login_scripts_text_is_shown_for_what_it_is() {
    let (to_client, mut server_out) = std::io::pipe().unwrap();
    let (_server_in, from_client) = std::io::pipe().unwrap();
    server_out.write_all(b"Welcome to web-1!\r\nLast login: today\r\n").unwrap();
    match Session::over(to_client, from_client) {
        Err(Error::NotSftp(text)) => assert!(text.starts_with("Welcome to web-1!"), "{text}"),
        other => panic!("{:?}", other.err()),
    }
}

#[test]
fn a_server_that_hangs_up_or_lies_about_lengths_is_an_error() {
    let cut: [&[u8]; 4] =
        [&[], &[0, 0, 0, 5, 2, 0], &[0, 0, 0, 9, 2, 0, 0, 0, 3, 0, 0, 0, 99], &[0, 0, 0, 5, 2, 0, 0, 0, 9]];
    for sent in cut {
        let (to_client, mut server_out) = std::io::pipe().unwrap();
        let (_server_in, from_client) = std::io::pipe().unwrap();
        server_out.write_all(sent).unwrap();
        drop(server_out);
        assert!(Session::over(to_client, from_client).is_err(), "{sent:?}");
    }
    let (to_client, mut server_out) = std::io::pipe().unwrap();
    let (_server_in, from_client) = std::io::pipe().unwrap();
    server_out.write_all(&greeting()).unwrap();
    server_out.write_all(&[0xff; 8]).unwrap();
    let session = Session::over(to_client, from_client).unwrap();
    assert!(matches!(Remote::new(Arc::new(session)).home(), Err(Error::Protocol(_))));
}

#[test]
fn an_ssh_that_fails_says_why_and_one_that_waits_can_be_cancelled() {
    let ssh = ony_ssh::exec::find("ssh").expect("ssh");
    let mut bad = std::process::Command::new(&ssh);
    bad.arg("-oNoSuchOption=1").arg("localhost");
    match Starting::from_command(bad).unwrap().finish() {
        Err(Error::Ended(said)) => assert!(!said.is_empty()),
        other => panic!("{:?}", other.err()),
    }

    // A machine that accepts and never speaks.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = silent.local_addr().unwrap().port().to_string();
    let mut waits = std::process::Command::new(&ssh);
    waits.args(["-F", "none", "-p", &port, "-s", "127.0.0.1", "sftp"]);
    let mut starting = Starting::from_command(waits).unwrap();
    let canceller = starting.canceller();
    let waiter = std::thread::spawn(move || starting.finish().err());
    let _held = silent.accept().unwrap();
    canceller.cancel();
    assert!(matches!(waiter.join().unwrap(), Some(Error::Ended(_))));
}
