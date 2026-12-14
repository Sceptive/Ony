// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! OpenSSH's hosts imported as SSH connections.

use std::path::Path;

use ony_core::model::{make_connection, JUMP_CONNECTION_ATTRIBUTE};
use ony_core::{ssh_config, ConfCons, NodeId};
use ony_ssh::auth::{auth_for, SshAuth};
use ony_ssh::import::import;

fn doc() -> ConfCons {
    ConfCons::new("AES", "GCM", 1000, false, "", "2.6")
}

fn named(c: &ConfCons, name: &str) -> NodeId {
    c.all_nodes().into_iter().find(|&n| c.get(n).unwrap().name() == name).unwrap_or_else(|| panic!("no {name}"))
}

const CONFIG: &str = "Host web\n  HostName web.example\n  User deploy\n  Port 2222\n  IdentityFile ~/.ssh/web\n\
                      Host bastion\n  HostName bastion.example\n  User ops\n\
                      Host inner\n  HostName 10.1.2.3\n  ProxyJump bastion\n\
                      Host deep\n  HostName 10.9.9.9\n  ProxyJump jump1.example,admin@jump2.example:2200\n\
                      Host legacy\n  ProxyCommand nc %h %p\n";

#[test]
fn hosts_become_ssh_connections_in_a_folder() {
    let parsed = ssh_config::parse(CONFIG, Path::new("/nowhere/config"), None);
    let mut c = doc();
    let done = import(&mut c, &parsed.hosts, "SSH config", None);
    assert_eq!((done.added, done.jump_hosts), (5, 2));
    assert_eq!(done.proxy_command, ["legacy"]);
    let folder = done.folder.unwrap();
    assert_eq!(c.get(folder).unwrap().name(), "SSH config");
    assert_eq!(c.children(folder).len(), 7);

    let web = named(&c, "web");
    assert_eq!(
        (c.protocol_type(web), c.hostname(web), c.username(web), c.port(web)),
        ("SSH2", "web.example", "deploy", 2222)
    );
    assert_eq!(auth_for(&c, web, None), SshAuth::Key { identity_file: "~/.ssh/web".into() });
    assert_eq!(auth_for(&c, named(&c, "bastion"), None), SshAuth::Auto);
    assert_eq!(c.port(named(&c, "bastion")), 22);

    // One hop that is an imported host: that connection.
    let inner = named(&c, "inner");
    assert_eq!(c.jump_chain(inner), vec![named(&c, "bastion")]);
    // Two hops the file does not name: connections of their own, chained outermost first.
    let deep = named(&c, "deep");
    let (j1, j2) = (named(&c, "jump1.example"), named(&c, "admin@jump2.example:2200"));
    assert_eq!(c.jump_chain(deep), vec![j1, j2]);
    assert_eq!((c.username(j2), c.hostname(j2), c.port(j2)), ("admin", "jump2.example", 2200));
    assert!(c.get(j1).unwrap().attr(JUMP_CONNECTION_ATTRIBUTE).is_none());
}

#[test]
fn hosts_the_file_already_has_are_left_out() {
    let parsed = ssh_config::parse(CONFIG, Path::new("/nowhere/config"), None);
    let mut c = doc();
    let mine = c.insert(make_connection("my web", "SSH2", "WEB.example"));
    c.get_mut(mine).unwrap().set_attr("Username", "deploy");
    c.get_mut(mine).unwrap().set_attr("Port", "2222");
    c.place(mine, None, None);
    let done = import(&mut c, &parsed.hosts, "SSH config", None);
    assert_eq!(done.already_there, ["web"]);
    assert_eq!(done.added, 4);

    // Importing the same file again adds nothing, not even an empty folder.
    let again = import(&mut c, &parsed.hosts, "SSH config", None);
    assert_eq!(again.folder, None);
    assert_eq!(again.added, 0);
    assert_eq!(c.roots().len(), 2);
}
