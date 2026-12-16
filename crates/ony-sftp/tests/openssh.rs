// SPDX-License-Identifier: GPL-2.0-or-later
// Ony: OpenSSH's own SFTP server, as a program of this computer (Git for Windows has one too)
// and behind a real sshd. Each is skipped, with a note, where there is none.
//
// The sshd tests use the machine in ONY_TEST_SFTP (`user@host:port`), which
// scripts/ssh-test-server.sh starts and prints, with the key file it accepts in
// ONY_TEST_SFTP_KEY. They work in new folders under that user's home, and need
// `cargo build -p ony-ssh` first, for the askpass program.

mod common;

use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use common::{behaves, name, Scratch};
use ony_sftp::{Event, Item, Job, Local, Place, PlacePath, Remote, Starting, Transfers, Work};
use ony_ssh::command::{sftp_subsystem, write_files};
use ony_ssh::{Broker, Endpoint, Environment, SshAuth};

fn sftp_server() -> Option<PathBuf> {
    [
        "/usr/lib/openssh/sftp-server",
        "/usr/libexec/openssh/sftp-server",
        "/usr/libexec/sftp-server",
        "/usr/lib/ssh/sftp-server",
        "C:/Program Files/Git/usr/lib/ssh/sftp-server.exe",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|p| p.is_file())
}

#[test]
fn openssh_sftp_server_is_a_place() {
    let Some(program) = sftp_server() else {
        eprintln!("skipped: no sftp-server on this computer");
        return;
    };
    let s = Scratch::new("openssh");
    let mut command = Command::new(program);
    // Started by itself it begins in its current folder.
    command.current_dir(&s.0);
    let session = Starting::from_command(command).unwrap().finish().unwrap();
    let place = Remote::new(Arc::new(session));
    let home = place.home().unwrap();
    behaves(&place, &home);
}

/// A session through ssh, to the machine the environment names, and what has to live with it.
struct Login {
    place: Arc<Remote>,
    _broker: Broker,
    _files: Scratch,
}

fn login(name: &str) -> Option<Login> {
    let (Ok(machine), Ok(key)) = (std::env::var("ONY_TEST_SFTP"), std::env::var("ONY_TEST_SFTP_KEY")) else {
        eprintln!("skipped: ONY_TEST_SFTP and ONY_TEST_SFTP_KEY are not set (see scripts/ssh-test-server.sh)");
        return None;
    };
    let (user, rest) = machine.split_once('@').unwrap();
    let (host, port) = rest.rsplit_once(':').unwrap();
    let s = Scratch::new(name);
    let env = Environment {
        ssh: ony_ssh::exec::find("ssh").unwrap(),
        known_hosts: s.0.join("known hosts"),
        config_dir: s.0.join("cfg"),
        system_config: ony_ssh::command::default_system_config().into(),
    };
    let auth = SshAuth::Key { identity_file: PathBuf::from(key) };
    let target = Endpoint { user: user.into(), host: host.into(), port: port.parse().unwrap(), auth };
    let launch = sftp_subsystem(&env, &target, &[]).unwrap();
    write_files(&launch).unwrap();
    // The new host key is a question, answered as the person would.
    let handler: ony_ssh::askpass::Handler =
        Arc::new(|prompt| ony_ssh::host_keys::question(prompt).map(|_| "yes".to_owned()));
    let broker = Broker::start(&s.0.join("ask"), handler).unwrap();
    let session = Starting::spawn(&launch, &broker.env(&askpass_client())).unwrap().finish().unwrap();
    Some(Login { place: Arc::new(Remote::new(Arc::new(session))), _broker: broker, _files: s })
}

/// Runs `f` in a new folder on the server, removed whatever comes of it.
fn in_folder(place: &Remote, label: &str, f: impl FnOnce(&PlacePath)) {
    let own = name(&format!("ony-sftp-test-{label}-{}", std::process::id()));
    let folder = place.join(&place.home().unwrap(), &own).unwrap();
    place.make_folder(&folder).unwrap();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&folder)));
    clear(place, &folder);
    if let Err(e) = result {
        std::panic::resume_unwind(e);
    }
}

#[test]
fn a_server_through_ssh_is_a_place() {
    let Some(l) = login("ssh") else { return };
    in_folder(&l.place, "place", |folder| behaves(&*l.place, folder));
}

/// Up, from one login to another, and down again. With `--nocapture`, how fast.
#[test]
fn files_go_up_across_and_down_through_ssh() {
    let (Some(one), Some(two)) = (login("one"), login("two")) else { return };
    let s = Scratch::new("down");
    let here = PlacePath::local(&s.0).unwrap();
    let data = common::noise(64 * 1024 * 1024);
    std::fs::write(s.0.join("f"), &data).unwrap();
    let local: Arc<dyn Place> = Arc::new(Local);
    in_folder(&one.place, "one", |a| {
        in_folder(&two.place, "two", |b| {
            carry("up", &local, &here, &(one.place.clone() as _), a);
            carry("across", &(one.place.clone() as _), a, &(two.place.clone() as _), b);
            std::fs::remove_file(s.0.join("f")).unwrap();
            carry("down", &(two.place.clone() as _), b, &local, &here);
        });
    });
    assert!(std::fs::read(s.0.join("f")).unwrap() == data);
}

fn carry(way: &str, from: &Arc<dyn Place>, at: &PlacePath, to: &Arc<dyn Place>, into: &PlacePath) {
    let items = vec![Item { path: from.join(at, &name("f")).unwrap(), into: into.clone() }];
    let (tx, events) = std::sync::mpsc::channel();
    let transfers = Transfers::new(move |_, e| drop(tx.send(e)));
    let start = std::time::Instant::now();
    transfers.add(Job { work: Work::Copy, from: from.clone(), to: to.clone(), same: false, source: way.into(), items });
    let summary = events.iter().find_map(|e| if let Event::Done(s) = e { Some(s) } else { None }).unwrap();
    assert_eq!((summary.files, summary.failed.len()), (1, 0), "{way}: {summary:?}");
    println!("{way}: {:.0} MB/s", 64.0 / start.elapsed().as_secs_f64());
}

fn clear(place: &Remote, folder: &PlacePath) {
    for e in common::list(place, folder) {
        let _ = place.remove_file(&place.join(folder, &e.name).unwrap());
    }
    let _ = place.remove_folder(folder);
}

/// `ony-askpass` is another crate's program: in one of the folders above this test's, once built.
fn askpass_client() -> PathBuf {
    let test = std::env::current_exe().unwrap();
    let file = format!("ony-askpass{}", std::env::consts::EXE_SUFFIX);
    let found = test.ancestors().map(|d| d.join(&file)).find(|p| p.is_file());
    found.expect("build it first: cargo build -p ony-ssh")
}
