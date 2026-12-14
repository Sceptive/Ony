// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Reading OpenSSH's client configuration for its hosts.

use std::path::{Path, PathBuf};

use ony_core::ssh_config::{self, Hop, SshHost};

/// A fresh folder standing for a home folder, with `files` written under it.
fn home(test: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ssh-config").join(test);
    let _ = std::fs::remove_dir_all(&dir);
    for (name, text) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

fn host<'a>(c: &'a ssh_config::SshConfig, alias: &str) -> &'a SshHost {
    c.hosts.iter().find(|h| h.alias == alias).unwrap_or_else(|| panic!("no {alias} in {:?}", c.hosts))
}

#[test]
fn every_named_host_comes_with_what_ssh_would_use() {
    let h = home(
        "named",
        &[(
            ".ssh/config",
            "# defaults first\n\
             User everyone\n\
             \n\
             Host web-01 web-02\n\
             \x20   HostName %h.example.com\n\
             \x20   Port 2222\n\
             \n\
             Host db\n\
             \x20   HostName=10.0.0.5\n\
             \x20   User postgres\n\
             \x20   IdentityFile \"~/.ssh/db key\"\n\
             \x20   IdentityFile ~/.ssh/second\n\
             \n\
             Host *.internal !secret.internal\n\
             \x20   User internal\n\
             Host *\n\
             \x20   IdentityFile ~/.ssh/id_ed25519\n\
             \x20   Port 22\n",
        )],
    );
    let c = ssh_config::read(&h.join(".ssh/config"), Some(&h)).unwrap();
    let aliases: Vec<&str> = c.hosts.iter().map(|h| h.alias.as_str()).collect();
    assert_eq!(aliases, ["web-01", "web-02", "db"], "wildcards and negations name no host");

    let web = host(&c, "web-02");
    assert_eq!(web.hostname, "web-02.example.com");
    assert_eq!(web.port, Some(2222), "the first value wins over Host *");
    assert_eq!(web.user.as_deref(), Some("everyone"), "lines before any Host apply to all");
    assert_eq!(web.identity_file, None, "a key for every host is not this host's key");

    let db = host(&c, "db");
    assert_eq!(db.hostname, "10.0.0.5");
    assert_eq!(db.user.as_deref(), Some("everyone"), "the earlier line still wins");
    assert_eq!(db.identity_file.as_deref(), Some("~/.ssh/db key"), "the first key, quotes removed");
    assert_eq!(db.port, Some(22));
}

#[test]
fn includes_are_read_in_place_with_wildcards() {
    let h = home(
        "include",
        &[
            (".ssh/config", "Include config.d/*\nInclude ~/.ssh/extra missing-file\nHost late\n  User late\n"),
            (".ssh/config.d/10-work", "Host work\n  HostName work.example\nHost late\n  User from-include\n"),
            (".ssh/config.d/20-home", "Host nas\n  HostName 192.168.1.2\n  Port 2200\n"),
            (".ssh/config.d/.hidden", "Host hidden\n"),
            (".ssh/extra", "Host extra\n  HostName extra.example\n"),
        ],
    );
    let c = ssh_config::read(&h.join(".ssh/config"), Some(&h)).unwrap();
    let aliases: Vec<&str> = c.hosts.iter().map(|h| h.alias.as_str()).collect();
    assert_eq!(aliases, ["work", "late", "nas", "extra"]);
    assert_eq!(host(&c, "late").user.as_deref(), Some("from-include"), "included first, so it wins");
    assert_eq!(host(&c, "nas").port, Some(2200));
    assert_eq!(host(&c, "nas").file, h.join(".ssh/config.d/20-home"));
    assert_eq!(c.files.len(), 4);
    assert_eq!(c.unreadable, Vec::<PathBuf>::new(), "a missing plain file is skipped as ssh skips it");
}

#[test]
fn an_include_inside_a_host_block_applies_to_that_host() {
    let h = home(
        "scoped",
        &[
            ("cfg/ssh_config", "Host app\n  Include ssh_config.d/*.conf\nHost other\n  HostName other.example\n"),
            ("cfg/ssh_config.d/a.conf", "HostName app.example\nUser deploy\n"),
            ("cfg/ssh_config.d/b.txt", "Host ignored\n"),
        ],
    );
    // A file outside ~/.ssh: relative includes are found next to it.
    let c = ssh_config::read(&h.join("cfg/ssh_config"), Some(&h)).unwrap();
    assert_eq!(c.hosts.iter().map(|h| h.alias.as_str()).collect::<Vec<_>>(), ["app", "other"]);
    assert_eq!(host(&c, "app").hostname, "app.example");
    assert_eq!(host(&c, "app").user.as_deref(), Some("deploy"));
    assert_eq!(host(&c, "other").user, None, "the include's lines stayed inside Host app");
}

#[test]
fn match_blocks_are_left_out_and_counted() {
    let text = "Match host db exec \"true\"\n  User matched\nHost db\n  HostName db.example\nMatch all\n  Port 2022\n";
    let c = ssh_config::parse(text, Path::new("/nowhere/config"), None);
    assert_eq!(c.match_blocks, 1);
    let db = host(&c, "db");
    assert_eq!(db.user, None);
    assert_eq!(db.port, Some(2022), "Match all applies to every host");
}

#[test]
fn proxy_jump_and_proxy_command_take_whichever_comes_first() {
    let text =
        "Host inner\n  ProxyJump ops@bastion:2222,gate\nHost cmd\n  ProxyCommand nc %h %p\n  ProxyJump bastion\n\
                Host none\n  ProxyJump none\nHost *\n  ProxyJump fallback\n";
    let c = ssh_config::parse(text, Path::new("/nowhere/config"), None);
    let hop = |u: Option<&str>, host: &str, p: Option<u16>| Hop { user: u.map(Into::into), host: host.into(), port: p };
    assert_eq!(host(&c, "inner").jump, vec![hop(Some("ops"), "bastion", Some(2222)), hop(None, "gate", None)]);
    assert!(!host(&c, "inner").proxy_command);
    assert!(host(&c, "cmd").proxy_command);
    assert!(host(&c, "cmd").jump.is_empty(), "ssh ignores ProxyJump after ProxyCommand");
    assert!(host(&c, "none").jump.is_empty(), "`none` is no jump, and it still comes first");
}

#[test]
fn the_systems_file_includes_from_etc_ssh() {
    // macOS's /etc/ssh/ssh_config starts with `Include /etc/ssh/ssh_config.d/*`; whatever is
    // there, reading it must not fail, and every file read must exist.
    let path = Path::new("/etc/ssh/ssh_config");
    if path.exists() {
        let c = ssh_config::read(path, None).unwrap();
        assert!(c.files.iter().all(|f| f.exists()));
    }
}
