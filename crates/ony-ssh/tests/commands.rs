// SPDX-License-Identifier: GPL-2.0-or-later
// Ony: the ssh command lines, key login, jump hosts and the password queue.

use std::path::{Path, PathBuf};

use ony_core::model::{make_connection, make_container};
use ony_core::{ConfCons, NodeId};
use ony_ssh::auth::{auth_for, expand_home, set_auth};
use ony_ssh::command::{self, jump_configuration, quoted, CommandError};
use ony_ssh::session::{kind, plan, Kind};
use ony_ssh::{Endpoint, Environment, SshAuth};

fn env() -> Environment {
    Environment {
        ssh: "/usr/bin/ssh".into(),
        known_hosts: "/Users/u/Library/Application Support/Ony/known_hosts".into(),
        config_dir: "/tmp/ony-ssh".into(),
        system_config: "/etc/ssh/ssh_config".into(),
    }
}

fn ep(user: &str, host: &str, port: i64, auth: SshAuth) -> Endpoint {
    Endpoint { user: user.into(), host: host.into(), port, auth }
}

fn cons() -> ConfCons {
    ConfCons::new("AES", "GCM", 1000, false, "", "2.6")
}

fn add(c: &mut ConfCons, parent: Option<NodeId>, node: ony_core::Node) -> NodeId {
    let id = c.insert(node);
    assert!(c.place(id, parent, None));
    id
}

#[test]
fn plain_ssh_matches_mremotenxt_but_quotes_the_known_hosts_path() {
    let l = command::ssh(&env(), &ep("root", "db1", 2222, SshAuth::Auto), &[]).unwrap();
    assert_eq!(l.program, PathBuf::from("/usr/bin/ssh"));
    assert_eq!(
        l.args,
        [
            "-p",
            "2222",
            "-o",
            "UserKnownHostsFile=\"/Users/u/Library/Application Support/Ony/known_hosts\"",
            "-o",
            "StrictHostKeyChecking=ask",
            "root@db1",
        ]
    );
    assert!(l.files.is_empty());
}

#[test]
fn no_user_leaves_the_host_alone() {
    let l = command::ssh(&env(), &ep("", "files", 22, SshAuth::Auto), &[]).unwrap();
    assert_eq!(l.program, PathBuf::from("/usr/bin/ssh"));
    assert_eq!(&l.args[..2], ["-p", "22"]);
    assert_eq!(l.args.last().unwrap(), "files");
}

#[test]
fn the_sftp_subsystem_has_a_plain_line_and_takes_no_host_for_an_option() {
    let l = command::sftp_subsystem(&env(), &ep("", "-oProxyCommand=x", 2222, SshAuth::Auto), &[]).unwrap();
    assert_eq!(l.program, PathBuf::from("/usr/bin/ssh"));
    assert_eq!(&l.args[..2], ["-p", "2222"]);
    assert_eq!(&l.args[l.args.len() - 4..], ["-s", "--", "-oProxyCommand=x", "sftp"]);
    let joined = l.args.join(" ");
    for option in ["RemoteCommand=none", "RequestTTY=no", "ClearAllForwardings=yes", "ForwardAgent=no"] {
        assert!(joined.contains(option), "{option} in {joined}");
    }
}

#[test]
fn key_login_offers_that_key_only() {
    let auth = SshAuth::Key { identity_file: "/home/u/.ssh/id work".into() };
    let l = command::ssh(&env(), &ep("u", "h", 22, auth), &[]).unwrap();
    let joined = l.args.join(" ");
    assert!(joined.contains("-o IdentityFile=\"/home/u/.ssh/id work\" -o IdentitiesOnly=yes"), "{joined}");
}

#[test]
fn password_and_agent_modes() {
    assert_eq!(command::auth_options(&SshAuth::Password).unwrap(), ["-o", "PubkeyAuthentication=no"]);
    assert_eq!(command::auth_options(&SshAuth::Agent { socket: None }).unwrap(), ["-o", "IdentityAgent=SSH_AUTH_SOCK"]);
    assert_eq!(
        command::auth_options(&SshAuth::Agent { socket: Some("/run/agent.sock".into()) }).unwrap(),
        ["-o", "IdentityAgent=\"/run/agent.sock\""]
    );
    assert!(command::auth_options(&SshAuth::Auto).unwrap().is_empty());
}

#[test]
fn hop_specs_bracket_ipv6_and_drop_port_22() {
    assert_eq!(ep("a", "bastion", 22, SshAuth::Auto).spec(), "a@bastion");
    assert_eq!(ep("", "bastion", 2200, SshAuth::Auto).spec(), "bastion:2200");
    assert_eq!(ep("a", "fe80::1", 22, SshAuth::Auto).spec(), "a@[fe80::1]");
    assert_eq!(ep("a", "fe80::1", 2200, SshAuth::Auto).spec(), "a@[fe80::1]:2200");
}

#[test]
fn jump_hosts_get_the_apps_known_hosts_through_the_configuration() {
    let hops = [ep("a", "outer", 22, SshAuth::Auto), ep("", "inner", 2200, SshAuth::Auto)];
    let l = command::ssh(&env(), &ep("u", "t", 22, SshAuth::Auto), &hops).unwrap();
    assert_eq!(&l.args[2..4], ["-J", "a@outer,inner:2200"]);
    assert_eq!(l.args[4], "-F");
    assert_eq!(
        l.files[0].1,
        "Match all\n  UserKnownHostsFile \"/Users/u/Library/Application Support/Ony/known_hosts\"\n  \
         StrictHostKeyChecking ask\n  Include ~/.ssh/config\n  Include /etc/ssh/ssh_config\n"
    );
}

#[test]
fn jump_hosts_with_their_own_key_get_a_configuration() {
    let hops = [
        ep("a", "outer", 22, SshAuth::Key { identity_file: "/k/outer".into() }),
        ep("", "middle", 22, SshAuth::Auto),
        ep("", "inner", 22, SshAuth::Password),
    ];
    let l = command::ssh(&env(), &ep("u", "t", 22, SshAuth::Auto), &hops).unwrap();
    let f = l.args.iter().position(|a| a == "-F").expect("-F");
    let (path, text) = &l.files[0];
    assert_eq!(&l.args[f + 1], path.to_str().unwrap());
    assert!(path.starts_with("/tmp/ony-ssh"));
    assert_eq!(
        text,
        "Host outer\n  IdentityFile \"/k/outer\"\n  IdentitiesOnly yes\n\n\
         Host inner\n  PubkeyAuthentication no\n\n\
         Match all\n  UserKnownHostsFile \"/Users/u/Library/Application Support/Ony/known_hosts\"\n  \
         StrictHostKeyChecking ask\n  Include ~/.ssh/config\n  Include /etc/ssh/ssh_config\n"
    );
    // The same chain gives the same file name.
    let again = command::ssh(&env(), &ep("u", "t", 22, SshAuth::Auto), &hops).unwrap();
    assert_eq!(again.files[0].0, *path);
}

#[test]
fn hosts_that_would_inject_configuration_are_refused() {
    for host in ["evil\nProxyCommand x", "a b", "*", "a,b", ""] {
        let hops = [ep("", host, 22, SshAuth::Password)];
        assert!(
            matches!(
                jump_configuration(&hops, Path::new("/k"), "/etc/ssh/ssh_config"),
                Err(CommandError::UnusableHost(_))
            ),
            "{host:?}"
        );
    }
}

#[test]
fn paths_ssh_cannot_take_are_refused() {
    for bad in ["/a\"b", "/a\nb", ""] {
        assert!(quoted(Path::new(bad)).is_err(), "{bad:?}");
    }
}

#[test]
fn home_is_expanded_only_at_the_start() {
    let home = Path::new("/home/u");
    assert_eq!(expand_home("~/.ssh/id_ed25519", Some(home)), PathBuf::from("/home/u/.ssh/id_ed25519"));
    assert_eq!(expand_home("~", Some(home)), PathBuf::from("/home/u"));
    assert_eq!(expand_home("/k/~x", Some(home)), PathBuf::from("/k/~x"));
    assert_eq!(expand_home("~other/x", Some(home)), PathBuf::from("~other/x"));
    assert_eq!(expand_home("~/x", None), PathBuf::from("~/x"));
}

#[test]
fn auth_is_read_from_the_file_and_inherited() {
    let mut c = cons();
    let folder = add(&mut c, None, make_container("Prod"));
    let host = add(&mut c, Some(folder), make_connection("web", "SSH2", "web1"));
    set_auth(&mut c, folder, "key", Some("~/.ssh/prod"));
    let home = Path::new("/home/u");

    // Not inherited: the connection says nothing, so auto.
    assert_eq!(auth_for(&c, host, Some(home)), SshAuth::Auto);

    let n = c.get_mut(host).unwrap();
    n.set_attr("InheritOnySSHAuth", "true");
    n.set_attr("InheritOnySSHIdentityFile", "true");
    assert_eq!(auth_for(&c, host, Some(home)), SshAuth::Key { identity_file: "/home/u/.ssh/prod".into() });

    // A key mode without a key falls back to auto.
    c.get_mut(host).unwrap().set_attr("InheritOnySSHIdentityFile", "false");
    assert_eq!(auth_for(&c, host, Some(home)), SshAuth::Auto);

    for (v, want) in
        [("PASSWORD", SshAuth::Password), ("agent", SshAuth::Agent { socket: None }), ("bogus", SshAuth::Auto)]
    {
        c.get_mut(host).unwrap().set_attr("InheritOnySSHAuth", "false");
        c.get_mut(host).unwrap().set_attr("OnySSHAuth", v);
        assert_eq!(auth_for(&c, host, Some(home)), want, "{v}");
    }
}

#[test]
fn protocols_map_as_in_mremotenxt() {
    let mut c = cons();
    for (p, k) in [
        ("SSH1", Kind::Ssh),
        ("SSH2", Kind::Ssh),
        // Ony does not open Telnet; the attribute stays and the connection does not.
        ("Telnet", Kind::Unsupported),
        ("HTTPS", Kind::Http),
        ("RDP", Kind::Rdp),
        ("VNC", Kind::Vnc),
        ("IntApp", Kind::ExternalApp),
        ("Rlogin", Kind::Unsupported),
        ("RAW", Kind::Unsupported),
    ] {
        let n = add(&mut c, None, make_connection(p, p, "h"));
        assert_eq!(kind(&c, n), k, "{p}");
    }
}

#[test]
fn plan_follows_the_jump_chain_with_each_hops_own_login() {
    let mut c = cons();
    let outer = add(&mut c, None, make_connection("outer", "SSH2", "outer.example"));
    let inner = add(&mut c, None, make_connection("inner", "SSH2", "inner.example"));
    let target = add(&mut c, None, make_connection("db", "SSH2", "db.example"));
    let (outer_id, inner_id) = (c.get(outer).unwrap().id().to_owned(), c.get(inner).unwrap().id().to_owned());
    c.get_mut(target).unwrap().set_attr("NXTJumpConnectionId", inner_id);
    c.get_mut(inner).unwrap().set_attr("NXTJumpConnectionId", outer_id);
    set_auth(&mut c, outer, "key", Some("/k/outer"));
    for (n, u) in [(outer, "o"), (inner, "i"), (target, "t")] {
        c.get_mut(n).unwrap().set_attr("Username", u);
    }

    let p = plan(&c, target, None);
    assert_eq!(p.hops.iter().map(Endpoint::spec).collect::<Vec<_>>(), ["o@outer.example", "i@inner.example"]);
    assert_eq!(p.hops[0].auth, SshAuth::Key { identity_file: "/k/outer".into() });

    // The key-login hop is not owed a password; the others are matched by host.
    let mut q =
        p.password_queue(|n| if n == outer { "never".into() } else { format!("pw-{}", c.get(n).unwrap().name()) });
    assert_eq!(q.answer("i@inner.example's password:").as_deref(), Some("pw-inner"));
    assert_eq!(q.answer("t@db.example's password:").as_deref(), Some("pw-db"));
}

#[test]
fn password_queue_rules() {
    // A bare prompt is answered only on a direct connection.
    let mut q = ony_ssh::PasswordQueue::new(vec![("h".into(), "pw".into())]);
    assert_eq!(q.answer("Password:").as_deref(), Some("pw"));

    let mut q = ony_ssh::PasswordQueue::new(vec![("a".into(), "pa".into()), ("b".into(), "pb".into())]);
    assert_eq!(q.answer("Password:"), None);
    assert_eq!(q.answer("u@b's password:"), None, "the queue is cleared once in doubt");

    // A hop that logged on by key is skipped; a re-prompt for an answered host goes to the person.
    let mut q = ony_ssh::PasswordQueue::new(vec![("a".into(), "pa".into()), ("b".into(), "pb".into())]);
    assert_eq!(q.answer("u@b's password:").as_deref(), Some("pb"));
    assert_eq!(q.answer("u@b's password:"), None);

    // The host is compared whole: `db` is not `db2`, and a prompt for another machine is
    // not answered even on a direct connection.
    let mut q = ony_ssh::PasswordQueue::new(vec![("db".into(), "pw".into())]);
    assert_eq!(q.answer("u@db2's password:"), None);
    let mut q = ony_ssh::PasswordQueue::new(vec![("DB.example".into(), "pw".into())]);
    assert_eq!(q.answer("u@db.example's password: ").as_deref(), Some("pw"));
    assert_eq!(ony_ssh::askpass::prompt_host("fe80::1's password:"), Some("fe80::1"));
    assert_eq!(ony_ssh::askpass::prompt_host("Password:"), None);

    // Empty passwords are not queued.
    let mut q = ony_ssh::PasswordQueue::new(vec![("a".into(), "".into()), ("b".into(), "pb".into())]);
    assert_eq!(q.answer("Password:").as_deref(), Some("pb"));
}

#[test]
fn prompts_are_classified() {
    use ony_ssh::askpass::classify;
    use ony_ssh::Prompt;
    assert!(matches!(classify("u@h's password: "), Prompt::Password { .. }));
    assert!(matches!(classify("Password:"), Prompt::Password { .. }));
    assert_eq!(
        classify("Enter passphrase for key '/home/u/.ssh/id_ed25519': "),
        Prompt::Passphrase { key: "/home/u/.ssh/id_ed25519".into() }
    );
    assert!(matches!(
        classify("The authenticity of host 'x' can't be established.\nAre you sure you want to continue connecting (yes/no/[fingerprint])? "),
        Prompt::Confirm { .. }
    ));
    assert!(matches!(classify("Verification code: "), Prompt::Other { .. }));
    // A server's question, as ssh labels it: never one of ssh's own, whatever it says.
    assert_eq!(
        classify("(me@db.example) Enter passphrase for key '/home/u/.ssh/id_ed25519': "),
        Prompt::Server {
            user: "me".into(),
            host: "db.example".into(),
            text: "Enter passphrase for key '/home/u/.ssh/id_ed25519':".into()
        }
    );
    assert!(matches!(classify("(me@[::1]) Password: "), Prompt::Server { host, .. } if host == "[::1]"));
    assert!(ony_ssh::host_keys::question(
        "(me@evil) The authenticity of host 'x' can't be established.\nED25519 key fingerprint is SHA256:abc.\nAre you sure (yes/no)? "
    )
    .is_none());
    use ony_ssh::askpass::labels_server_prompts;
    assert!(labels_server_prompts("OpenSSH_10.3p1, LibreSSL 3.3.6"));
    assert!(labels_server_prompts("OpenSSH_8.4p1 Debian-5, OpenSSL 1.1.1"));
    assert!(labels_server_prompts("OpenSSH_for_Windows_9.5p1, LibreSSL 3.8.2"));
    assert!(!labels_server_prompts("OpenSSH_for_Windows_8.1p1, LibreSSL 3.0.2"));
    assert!(!labels_server_prompts("OpenSSH_7.9p1"));
    assert!(!labels_server_prompts("Dropbear v2022.83"));
    // A sentence mentioning a password is not a password prompt.
    assert!(matches!(classify("Your password expires soon"), Prompt::Other { .. }));
}
