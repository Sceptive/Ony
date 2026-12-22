// SPDX-License-Identifier: GPL-2.0-or-later
// Ony — a port of mRemoteNXT's Sources/MRNGCore/QuickConnect.swift

//! mRemoteNG's Quick Connect: a host typed into the toolbar, connected to straight away
//! without becoming part of the configuration.
//!
//! What can be typed, all parts but the host optional:
//!
//! ```text
//! [protocol://][user@]host[:port]
//! ```
//!
//! `host` is a name, an IPv4 address, or an IPv6 address — in brackets when a port follows
//! (`[fe80::1]:2222`), as in a URL. `protocol` is one of [`PROTOCOLS`], in any case, and
//! `ssh` stands for SSH2, `postgres` and `postgresql` for PostgreSQL, `mssql` for SQLServer.
//! For Oracle the path is the service name (`oracle://scott@db.example.com/FREEPDB1`).
//! A trailing path (`http://host/page`) is dropped: a connection has a host and a port,
//! nothing more. Ony: to a database, the path names the database to start in
//! (`postgres://me@db.example.com/shop`); see [`database_in`].

use crate::model::{default_port, make_connection, swift_int, Node};

/// The protocols Quick Connect offers, in the order its menu lists them. IntApp needs an
/// External Tool to name, SSH1 is gone from OpenSSH, and Telnet is not opened any more, so
/// none of the three is here. A Telnet connection already in a file keeps its attribute and
/// its icon; it just does not open. Ony: the database servers it opens, and SMB shares. SQLite
/// is a file, with no host to type.
pub const PROTOCOLS: [&str; 10] =
    ["RDP", "VNC", "SSH2", "HTTP", "HTTPS", "SQLServer", "PostgreSQL", "Oracle", "MySQL", "SMB"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Address {
    pub protocol: Option<String>,
    pub user: String,
    pub host: String,
    pub port: Option<u16>,
}

impl Address {
    pub fn host(host: &str) -> Address {
        Address { host: host.into(), ..Default::default() }
    }

    /// None when there is no host in it, or the port is not a number from 1 to 65535.
    pub fn parse(text: &str) -> Option<Address> {
        let mut rest = text.trim();
        let mut protocol = None;
        // `\\host\share\folder`, as Windows has it: SMB.
        let unc;
        if let Some(after) = rest.strip_prefix("\\\\") {
            unc = after.replace('\\', "/");
            rest = &unc;
            protocol = Some("SMB".to_owned());
        } else if let Some(i) = rest.find("://") {
            protocol = Some(protocol_for_scheme(&rest[..i])?.to_owned());
            rest = &rest[i + 3..];
        }
        // A path or a query after the host is not part of the address.
        if let Some(cut) = rest.find(['/', '?', '#']) {
            rest = &rest[..cut];
        }
        let mut user = "";
        if let Some(at) = rest.rfind('@') {
            user = &rest[..at];
            rest = &rest[at + 1..];
        }
        let mut host = rest;
        let mut port = None;
        if let Some(inner) = rest.strip_prefix('[') {
            // [IPv6] or [IPv6]:port
            let close = inner.find(']')?;
            host = &inner[..close];
            let after = &inner[close + 1..];
            if !after.is_empty() {
                port = Some(valid_port(after.strip_prefix(':')?)?);
            }
        } else if rest.matches(':').count() == 1 {
            // host:port. Two colons or more is a bare IPv6 address, which has no port.
            let colon = rest.find(':')?;
            host = &rest[..colon];
            port = Some(valid_port(&rest[colon + 1..])?);
        }
        if host.is_empty() || host.chars().any(char::is_whitespace) {
            return None;
        }
        Some(Address { protocol, user: user.into(), host: host.into(), port })
    }

    /// The protocol of the newest history entry for this address. Without a port typed, an
    /// entry for the same host with any port counts too: the port in it is usually the one
    /// choosing its protocol wrote into the field.
    pub fn last_used_protocol<'a>(&self, history: &'a [HistoryEntry]) -> Option<&'a str> {
        let typed = self.without_protocol().to_lowercase();
        if let Some(e) = history.iter().find(|e| e.address.to_lowercase() == typed) {
            return Some(&e.protocol);
        }
        if self.port.is_some() {
            return None;
        }
        history
            .iter()
            .find(|e| {
                Address::parse(&e.address).is_some_and(|o| {
                    o.host.to_lowercase() == self.host.to_lowercase()
                        && o.user.to_lowercase() == self.user.to_lowercase()
                })
            })
            .map(|e| e.protocol.as_str())
    }

    /// The host and port, as the tab's title shows them: the port only when one was typed.
    /// An IPv6 address with a port goes in brackets, so the two can be told apart.
    pub fn host_and_port(&self) -> String {
        match self.port {
            None => self.host.clone(),
            Some(p) if self.host.contains(':') => format!("[{}]:{p}", self.host),
            Some(p) => format!("{}:{p}", self.host),
        }
    }

    /// The text again, without the protocol: what goes back into the field.
    pub fn without_protocol(&self) -> String {
        if self.user.is_empty() {
            self.host_and_port()
        } else {
            format!("{}@{}", self.user, self.host_and_port())
        }
    }

    /// The connection to open: not in any file, named after what was typed.
    pub fn make_connection(&self, protocol: &str) -> Node {
        let mut node = make_connection(&self.host_and_port(), protocol, &self.host);
        let port = self.port.map(i64::from).unwrap_or_else(|| default_port(protocol));
        node.set_attr("Port", port.to_string());
        // The protocol's picture, not the mRemoteNG icon every new connection starts with.
        node.set_attr("Icon", icon_name(protocol));
        // DOMAIN\user, the way the editor splits it, or smb://DOMAIN;user@ as SMB URLs have it.
        let (domain, name) = self.user.split_once(['\\', ';']).unwrap_or(("", &self.user));
        node.set_attr("Username", name);
        node.set_attr("Domain", domain);
        node
    }
}

/// The protocol a scheme in front of the address names, if it names one Quick Connect has.
pub fn protocol_for_scheme(scheme: &str) -> Option<&'static str> {
    let s = scheme.to_lowercase();
    match s.as_str() {
        "ssh" => return Some("SSH2"),
        "postgres" | "postgresql" | "pg" => return Some("PostgreSQL"),
        "mssql" => return Some("SQLServer"),
        "mariadb" => return Some("MySQL"),
        "cifs" => return Some("SMB"),
        _ => {}
    }
    PROTOCOLS.iter().copied().find(|p| p.to_lowercase() == s)
}

/// Ony: the database a typed address names after its host, as in
/// `postgres://me@db.example.com:5432/shop`, the way the servers' own URLs give it. None
/// without one. Meant for the database protocols; to the others a path means nothing.
pub fn database_in(text: &str) -> Option<String> {
    let text = text.trim();
    let rest = text.find("://").map_or(text, |i| &text[i + 3..]);
    let path = &rest[rest.find('/')? + 1..];
    let name = path.split(['/', '?', '#']).next().unwrap_or("");
    (!name.is_empty()).then(|| name.to_owned())
}

/// Ony: the share and the folder in it that an SMB address names after its host, as in
/// `smb://nas/Media/Films` or `\\\\nas\\Media\\Films`. Empty where it names none.
pub fn smb_path_in(text: &str) -> (String, String) {
    let text = text.trim();
    let text = match text.strip_prefix("\\\\") {
        Some(unc) => format!("smb://{}", unc.replace('\\', "/")),
        None => text.to_owned(),
    };
    let rest = text.find("://").map_or(text.as_str(), |i| &text[i + 3..]);
    let Some(slash) = rest.find('/') else { return (String::new(), String::new()) };
    let path = rest[slash + 1..].split(['?', '#']).next().unwrap_or("");
    let mut parts = path.split('/').filter(|p| !p.is_empty() && *p != "." && *p != "..");
    let share = parts.next().unwrap_or("").to_owned();
    (share, parts.collect::<Vec<_>>().join("/"))
}

/// The protocol a standard port stands for: 3389 RDP, 5900 VNC, 22 SSH2, 80 HTTP,
/// 443 HTTPS, 1433 SQLServer, 5432 PostgreSQL, 1521 Oracle, 3306 MySQL, 445 SMB. None for any other port, 23
/// included.
pub fn protocol_for_port(port: u16) -> Option<&'static str> {
    PROTOCOLS.iter().copied().find(|p| default_port(p) == i64::from(port))
}

/// The protocol Return connects with, decided in this order: a scheme in front of the
/// address, then a standard port, then the protocol the address was last used with in
/// `history` (newest first), and failing that `shown`, the one beside the field. None when
/// the text is not an address.
pub fn protocol_to_connect(text: &str, history: &[HistoryEntry], shown: &str) -> Option<String> {
    let address = Address::parse(text)?;
    if let Some(p) = address.protocol.clone() {
        return Some(p);
    }
    if let Some(p) = address.port.and_then(protocol_for_port) {
        return Some(p.into());
    }
    Some(address.last_used_protocol(history).unwrap_or(shown).into())
}

/// The field's text once `protocol` is chosen beside it: without a scheme in front (the
/// button says the protocol now), and with the protocol's standard port when no port is
/// typed. A typed port stays; `filled_port`, a port written in by an earlier choice, is
/// replaced by the new protocol's. None when the text is not an address.
pub fn text_choosing(text: &str, protocol: &str, filled_port: Option<u16>) -> Option<String> {
    let mut address = Address::parse(text)?;
    if address.port.is_none() || address.port == filled_port {
        address.port = u16::try_from(default_port(protocol)).ok().filter(|p| *p != 0);
    }
    Some(address.without_protocol())
}

/// The picture from mRemoteNG's icon set that stands for a protocol. The set has none for
/// VNC, so VNC gets the workstation it usually shows.
pub fn icon_name(protocol: &str) -> &'static str {
    match protocol {
        "RDP" => "Remote Desktop",
        "SSH1" | "SSH2" => "SSH",
        // Not offered any more, but a file may well hold one.
        "Telnet" => "Telnet",
        "HTTP" | "HTTPS" => "Web Server",
        "VNC" => "Workstation",
        "SMB" => "File Server",
        _ => "mRemoteNG",
    }
}

fn valid_port(s: &str) -> Option<u16> {
    swift_int(s).filter(|p| (1..=65535).contains(p)).map(|p| p as u16)
}

/// One Quick Connect that was made, remembered so it can be picked again. mRemoteNXT also
/// keeps a 1Password item here; Ony has none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryEntry {
    /// As typed, without the protocol: `[user@]host[:port]`.
    pub address: String,
    pub protocol: String,
}

impl HistoryEntry {
    pub fn new(address: &str, protocol: &str) -> HistoryEntry {
        HistoryEntry { address: address.into(), protocol: protocol.into() }
    }

    /// How it is listed and put back into the field: `ssh2://root@host:2222`. Typing it that
    /// way gives the same connection, so the field needs no second way of reading it.
    pub fn text(&self) -> String {
        format!("{}://{}", self.protocol.to_lowercase(), self.address)
    }

    /// The newest first, each address and protocol once, at most `limit`. The same host over
    /// two protocols is two entries: it is two different connections.
    pub fn adding(entry: HistoryEntry, history: &[HistoryEntry], limit: usize) -> Vec<HistoryEntry> {
        let key = entry.text().to_lowercase();
        std::iter::once(entry)
            .chain(history.iter().filter(|e| e.text().to_lowercase() != key).cloned())
            .take(limit)
            .collect()
    }
}

/// How many Quick Connects are remembered.
pub const HISTORY_LIMIT: usize = 20;
