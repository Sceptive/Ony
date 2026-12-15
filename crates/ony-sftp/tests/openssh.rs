// SPDX-License-Identifier: GPL-2.0-or-later
// Ony: OpenSSH's own SFTP server, as a program of this computer (Git for Windows has one too)
// and behind a real sshd. Each is skipped, with a note, where there is none.
//
// The sshd test uses the machine in ONY_TEST_SFTP (`user@host:port`), which must accept the
// key file in ONY_TEST_SFTP_KEY; it works in a new folder under that user's home, and needs
// `cargo build -p ony-ssh` first, for the askpass program.

mod common;

use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use common::{behaves, name, Scratch};
use ony_sftp::{Place, PlacePath, Remote, Starting};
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

#[test]
fn a_server_through_ssh_is_a_place() {
    let (Ok(machine), Ok(key)) = (std::env::var("ONY_TEST_SFTP"), std::env::var("ONY_TEST_SFTP_KEY")) else {
        eprintln!("skipped: ONY_TEST_SFTP and ONY_TEST_SFTP_KEY are not set");
        return;
    };
    let (user, rest) = machine.split_once('@').unwrap();
    let (host, port) = rest.rsplit_once(':').unwrap();
    let s = Scratch::new("ssh");
    let env = Environment {
        ssh: ony_ssh::exec::find("ssh").unwrap(),
        sftp: PathBuf::new(),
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
    let place = Remote::new(Arc::new(session));
    let own = name(&format!("ony-sftp-test-{}", std::process::id()));
    let folder = place.join(&place.home().unwrap(), &own).unwrap();
    place.make_folder(&folder).unwrap();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| behaves(&place, &folder)));
    clear(&place, &folder);
    if let Err(e) = result {
        std::panic::resume_unwind(e);
    }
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
