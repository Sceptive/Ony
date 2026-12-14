// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! OpenSSH's hosts as SSH connections: what [`ony_core::ssh_config`] read, put into a folder
//! of the connection file.

use std::collections::HashMap;

use ony_core::model::{make_connection, make_container, JUMP_CONNECTION_ATTRIBUTE};
use ony_core::ssh_config::{Hop, SshHost};
use ony_core::{ConfCons, NodeId};

use crate::auth::{AUTH_ATTRIBUTE, IDENTITY_FILE_ATTRIBUTE};

/// What an import did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Imported {
    /// The folder the connections went into; None when there was nothing to add.
    pub folder: Option<NodeId>,
    /// Connections made for the configuration's hosts.
    pub added: usize,
    /// Connections made for jump hosts the configuration names only in a `ProxyJump`.
    pub jump_hosts: usize,
    /// Hosts left out because the file already has an SSH connection to the same user, host
    /// and port.
    pub already_there: Vec<String>,
    /// Hosts reached through a `ProxyCommand`: imported, but without it.
    pub proxy_command: Vec<String>,
}

/// Adds a folder named `folder_name` under `parent` (the top level for None), with an SSH
/// connection for each host not already in the file. A host's key becomes the one it signs
/// in with; its jump hosts become a chain of connections, each reaching the next.
pub fn import(cons: &mut ConfCons, hosts: &[SshHost], folder_name: &str, parent: Option<NodeId>) -> Imported {
    let mut done = Imported::default();
    let existing: Vec<(String, String, i64)> = cons
        .all_nodes()
        .into_iter()
        .filter(|&n| cons.get(n).is_some_and(|x| !x.is_container()) && cons.protocol_type(n) == "SSH2")
        .map(|n| key(cons.username(n), cons.hostname(n), cons.port(n)))
        .collect();
    let new: Vec<&SshHost> = hosts
        .iter()
        .filter(|h| {
            let there = existing.contains(&key(h.user.as_deref().unwrap_or(""), &h.hostname, port(h.port)));
            if there {
                done.already_there.push(h.alias.clone());
            }
            !there
        })
        .collect();
    if new.is_empty() {
        return done;
    }
    let folder = cons.insert(make_container(folder_name));
    cons.place(folder, parent, None);
    done.folder = Some(folder);

    // The connection each alias became, by its name without regard to case.
    let mut by_alias: HashMap<String, NodeId> = HashMap::new();
    for h in &new {
        let n = cons.insert(connection(&h.alias, h.user.as_deref(), &h.hostname, h.port));
        cons.place(n, Some(folder), None);
        if let (Some(file), Some(c)) = (&h.identity_file, cons.get_mut(n)) {
            c.set_attr(AUTH_ATTRIBUTE, "key");
            c.set_attr(IDENTITY_FILE_ATTRIBUTE, file.clone());
        }
        by_alias.insert(h.alias.to_lowercase(), n);
        done.added += 1;
        if h.proxy_command && h.jump.is_empty() {
            done.proxy_command.push(h.alias.clone());
        }
    }

    // Jump hosts: a hop that names an imported host is that connection (its own user and port
    // win over the hop's, which are only a different way to reach the same name); any other
    // becomes a connection of its own, made once however many hosts go through it.
    let mut made: HashMap<String, NodeId> = HashMap::new();
    for h in &new {
        if h.jump.is_empty() {
            continue;
        }
        let mut chain = Vec::new();
        for hop in &h.jump {
            let node = match by_alias.get(&hop.host.to_lowercase()) {
                Some(&n) => n,
                None => *made.entry(hop_name(hop)).or_insert_with(|| {
                    let n = cons.insert(connection(&hop_name(hop), hop.user.as_deref(), &hop.host, hop.port));
                    cons.place(n, Some(folder), None);
                    done.jump_hosts += 1;
                    n
                }),
            };
            chain.push(node);
        }
        let target = by_alias[&h.alias.to_lowercase()];
        // The target goes through the last hop; each hop through the one before it, unless it
        // already goes somewhere (its own ProxyJump, or another chain through it).
        link(cons, target, *chain.last().expect("not empty"));
        for pair in chain.windows(2) {
            if cons.jump_connection_id(pair[1]).is_empty() {
                link(cons, pair[1], pair[0]);
            }
        }
    }
    done
}

fn connection(name: &str, user: Option<&str>, host: &str, port: Option<u16>) -> ony_core::Node {
    let mut n = make_connection(name, "SSH2", host);
    if let Some(u) = user {
        n.set_attr("Username", u);
    }
    if let Some(p) = port {
        n.set_attr("Port", p.to_string());
    }
    n
}

fn link(cons: &mut ConfCons, from: NodeId, to: NodeId) {
    if from == to {
        return;
    }
    let Some(id) = cons.get(to).map(|n| n.id().to_owned()) else { return };
    if let Some(n) = cons.get_mut(from) {
        n.set_attr(JUMP_CONNECTION_ATTRIBUTE, id);
    }
}

/// A jump host's connection is named as the hop is written.
fn hop_name(hop: &Hop) -> String {
    let mut s = String::new();
    if let Some(u) = &hop.user {
        s.push_str(u);
        s.push('@');
    }
    s.push_str(&hop.host);
    if let Some(p) = hop.port.filter(|p| *p != 22) {
        s.push_str(&format!(":{p}"));
    }
    s
}

fn port(p: Option<u16>) -> i64 {
    p.map(i64::from).unwrap_or(22)
}

fn key(user: &str, host: &str, port: i64) -> (String, String, i64) {
    (user.to_owned(), host.to_lowercase(), port)
}
