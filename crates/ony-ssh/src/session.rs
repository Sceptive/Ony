// SPDX-License-Identifier: GPL-2.0-or-later
// Ony. Follows mRemoteNXT's AppModel.swift (kind(for:)) and SessionLogons.swift (the hops),
// Copyright (c) 2026 Razvan Cremenescu.

//! From a connection in the file to what ssh needs: the target, the jump hosts in the order
//! ssh dials them, how each logs on, and the passwords to answer with.

use std::path::Path;

use ony_core::{ConfCons, NodeId};

use crate::askpass::PasswordQueue;
use crate::auth::auth_for;
use crate::command::Endpoint;

/// What a connection opens as. A protocol Ony does not open — Telnet among them, which it
/// no longer does — keeps its attribute and opens as `Unsupported`, as in mRemoteNXT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ssh,
    Http,
    Rdp,
    Vnc,
    ExternalApp,
    Unsupported,
}

pub fn kind(cons: &ConfCons, node: NodeId) -> Kind {
    match cons.protocol_type(node) {
        "SSH1" | "SSH2" => Kind::Ssh,
        "HTTP" | "HTTPS" => Kind::Http,
        "RDP" => Kind::Rdp,
        "VNC" => Kind::Vnc,
        "IntApp" => Kind::ExternalApp,
        _ => Kind::Unsupported,
    }
}

/// One machine of the file as an ssh endpoint, with its own way of logging on.
pub fn endpoint(cons: &ConfCons, node: NodeId, home: Option<&Path>) -> Endpoint {
    Endpoint {
        user: cons.username(node).to_owned(),
        host: cons.hostname(node).to_owned(),
        port: cons.port(node),
        auth: auth_for(cons, node, home),
    }
}

/// The target and its jump hosts.
#[derive(Clone, Debug)]
pub struct Plan {
    pub target: Endpoint,
    pub target_node: NodeId,
    pub hops: Vec<Endpoint>,
    pub hop_nodes: Vec<NodeId>,
}

pub fn plan(cons: &ConfCons, node: NodeId, home: Option<&Path>) -> Plan {
    let hop_nodes = cons.jump_chain(node);
    Plan {
        target: endpoint(cons, node, home),
        target_node: node,
        hops: hop_nodes.iter().map(|&h| endpoint(cons, h, home)).collect(),
        hop_nodes,
    }
}

impl Plan {
    /// The passwords to answer with, hops first, then the target. `password` gives a
    /// machine's decrypted password, "" for none; machines that log on with a key or an agent
    /// are left out, so their password is never offered to a prompt.
    pub fn password_queue(&self, password: impl Fn(NodeId) -> String) -> PasswordQueue {
        let machines = self.hops.iter().zip(&self.hop_nodes).chain(std::iter::once((&self.target, &self.target_node)));
        PasswordQueue::new(
            machines
                .filter(|(e, _)| matches!(e.auth, crate::SshAuth::Auto | crate::SshAuth::Password))
                .map(|(e, &n)| (e.host.clone(), password(n)))
                .collect(),
        )
    }
}
