// SPDX-License-Identifier: GPL-2.0-or-later
// Ony — mRemoteNXT's Tests/MRNGCoreTests/QuickConnectTests.swift, ported

use ony_core::quick_connect::*;
use ony_core::ConfCons;

fn parse(s: &str) -> Option<Address> {
    Address::parse(s)
}

fn addr(protocol: Option<&str>, user: &str, host: &str, port: Option<u16>) -> Address {
    Address { protocol: protocol.map(Into::into), user: user.into(), host: host.into(), port }
}

#[test]
fn host_alone() {
    assert_eq!(parse("server01"), Some(Address::host("server01")));
    assert_eq!(parse("  srv.example.com \n"), Some(Address::host("srv.example.com")));
    assert_eq!(parse("10.0.0.5"), Some(Address::host("10.0.0.5")));
}

#[test]
fn port() {
    assert_eq!(parse("10.0.0.5:21231"), Some(addr(None, "", "10.0.0.5", Some(21231))));
    for bad in ["host:", "host:abc", "host:0", "host:70000"] {
        assert_eq!(parse(bad), None, "{bad}");
    }
}

#[test]
fn user_and_protocol() {
    assert_eq!(parse("ssh://root@host:2222"), Some(addr(Some("SSH2"), "root", "host", Some(2222))));
    assert_eq!(parse("RDP://CORP\\admin@dc1"), Some(addr(Some("RDP"), "CORP\\admin", "dc1", None)));
    assert_eq!(parse("https://web.local:8443/admin?x=1"), Some(addr(Some("HTTPS"), "", "web.local", Some(8443))));
    assert_eq!(parse("ftp://host"), None);
}

#[test]
fn ipv6() {
    assert_eq!(parse("fe80::1"), Some(Address::host("fe80::1")));
    assert_eq!(parse("[fe80::1]:2222"), Some(addr(None, "", "fe80::1", Some(2222))));
    assert_eq!(parse("[fe80::1]"), Some(Address::host("fe80::1")));
    assert_eq!(parse("[fe80::1"), None);
    assert_eq!(addr(None, "", "fe80::1", Some(22)).host_and_port(), "[fe80::1]:22");
}

#[test]
fn nothing_to_connect_to() {
    for s in ["", "   ", "user@", "two words"] {
        assert_eq!(parse(s), None, "{s:?}");
    }
}

#[test]
fn connection() {
    let mut cons = ConfCons::new("AES", "GCM", 1000, false, "", "2.6");
    let n = cons.insert(parse("CORP\\admin@dc1:3390").unwrap().make_connection("RDP"));
    cons.place(n, None, None);
    assert_eq!(cons.get(n).unwrap().name(), "dc1:3390");
    assert_eq!(cons.hostname(n), "dc1");
    assert_eq!(cons.port(n), 3390);
    assert_eq!(cons.protocol_type(n), "RDP");
    assert_eq!(cons.username(n), "admin");
    assert_eq!(cons.domain(n), "CORP");

    let s = cons.insert(parse("box").unwrap().make_connection("SSH2"));
    cons.place(s, None, None);
    assert_eq!(cons.get(s).unwrap().name(), "box");
    assert_eq!(cons.port(s), 22);
    assert_eq!(cons.icon(s), "SSH");
}

#[test]
fn history() {
    let a = HistoryEntry::new("host", "RDP");
    let b = HistoryEntry::new("host", "SSH2");
    assert_eq!(a.text(), "rdp://host");
    // The text of an entry reads back as the same connection.
    assert_eq!(parse(&b.text()).unwrap().protocol.as_deref(), Some("SSH2"));

    let mut h = HistoryEntry::adding(a.clone(), &[], HISTORY_LIMIT);
    h = HistoryEntry::adding(b.clone(), &h, HISTORY_LIMIT);
    assert_eq!(h, vec![b, a]);
    h = HistoryEntry::adding(HistoryEntry::new("HOST", "RDP"), &h, HISTORY_LIMIT);
    assert_eq!(h.iter().map(|e| e.protocol.as_str()).collect::<Vec<_>>(), ["RDP", "SSH2"]);

    let many = (0..30)
        .fold(Vec::new(), |h, i| HistoryEntry::adding(HistoryEntry::new(&format!("h{i}"), "VNC"), &h, HISTORY_LIMIT));
    assert_eq!(many.len(), 20);
    assert_eq!(many[0].address, "h29");
}

#[test]
fn standard_ports() {
    for (proto, port) in [
        ("RDP", 3389),
        ("VNC", 5900),
        ("SSH2", 22),
        ("HTTP", 80),
        ("HTTPS", 443),
        ("SQLServer", 1433),
        ("PostgreSQL", 5432),
        ("Oracle", 1521),
        ("SMB", 445),
    ] {
        assert_eq!(protocol_for_port(port), Some(proto));
    }
    assert_eq!(protocol_for_port(2222), None);
    assert_eq!(protocol_for_port(23), None, "Telnet is not offered any more");
}

#[test]
fn protocol_to_connect_order() {
    let history = [
        HistoryEntry::new("box:2222", "SSH2"),
        HistoryEntry::new("root@web:22", "SSH2"),
        HistoryEntry::new("web:5900", "VNC"),
    ];
    let pick = |s: &str| protocol_to_connect(s, &history, "RDP");
    // 1. A scheme wins, even over a standard port of another protocol.
    assert_eq!(pick("vnc://box:22").as_deref(), Some("VNC"));
    // A scheme Ony does not open is not an address it can connect.
    assert_eq!(pick("telnet://box:23"), None);
    // 2. A standard port, even over the history.
    assert_eq!(pick("web:3389").as_deref(), Some("RDP"));
    assert_eq!(pick("10.0.0.5:5900").as_deref(), Some("VNC"));
    assert_eq!(pick("10.0.0.5:443").as_deref(), Some("HTTPS"));
    // 3. The history: the same address, or the same host when no port is typed.
    assert_eq!(pick("BOX:2222").as_deref(), Some("SSH2"));
    assert_eq!(pick("web").as_deref(), Some("VNC"));
    assert_eq!(pick("box").as_deref(), Some("SSH2"));
    assert_eq!(pick("root@web").as_deref(), Some("SSH2"));
    // ...and failing that, the protocol shown beside the field.
    assert_eq!(pick("box:2223").as_deref(), Some("RDP"));
    assert_eq!(pick("other").as_deref(), Some("RDP"));
    assert_eq!(pick(""), None);
}

#[test]
fn choosing_a_protocol_fills_the_port() {
    let choose = |s: &str, p: &str, filled: Option<u16>| text_choosing(s, p, filled);
    assert_eq!(choose("10.0.0.5", "RDP", None).as_deref(), Some("10.0.0.5:3389"));
    assert_eq!(choose("root@box", "SSH2", None).as_deref(), Some("root@box:22"));
    assert_eq!(choose("fe80::1", "VNC", None).as_deref(), Some("[fe80::1]:5900"));
    // A port written in by an earlier choice is replaced...
    assert_eq!(choose("10.0.0.5:3389", "VNC", Some(3389)).as_deref(), Some("10.0.0.5:5900"));
    // ...one typed is left alone.
    assert_eq!(choose("10.0.0.5:3390", "VNC", None).as_deref(), Some("10.0.0.5:3390"));
    assert_eq!(choose("10.0.0.5:3389", "VNC", None).as_deref(), Some("10.0.0.5:3389"));
    // The scheme goes: the button says the protocol now.
    assert_eq!(choose("ssh2://root@box:2222", "SSH2", None).as_deref(), Some("root@box:2222"));
    assert_eq!(choose("", "RDP", None), None);
}

#[test]
fn databases_by_scheme_port_and_path() {
    for (text, proto) in [
        ("postgres://db.example.com", "PostgreSQL"),
        ("postgresql://me@db.example.com/shop", "PostgreSQL"),
        ("PG://db", "PostgreSQL"),
        ("mssql://sa@sql01", "SQLServer"),
        ("sqlserver://sql01:14330", "SQLServer"),
        ("oracle://scott@db/FREEPDB1", "Oracle"),
    ] {
        assert_eq!(parse(text).and_then(|a| a.protocol), Some(proto.to_owned()), "{text}");
    }
    assert_eq!(protocol_to_connect("db.example.com:5432", &[], "RDP").as_deref(), Some("PostgreSQL"));
    assert_eq!(
        parse("postgres://me@db.example.com:6543/shop"),
        Some(addr(Some("PostgreSQL"), "me", "db.example.com", Some(6543)))
    );

    assert_eq!(database_in("postgres://me@db.example.com:6543/shop").as_deref(), Some("shop"));
    assert_eq!(database_in("sql01/Sales?x=1").as_deref(), Some("Sales"));
    assert_eq!(database_in("postgres://db.example.com/"), None);
    assert_eq!(database_in("postgres://db.example.com"), None);
    assert_eq!(database_in("db.example.com"), None);
}

#[test]
fn smb_by_scheme_port_and_windows_path_with_its_share_and_folder() {
    for (text, user, host, port) in [
        ("smb://nas.example.test", "", "nas.example.test", None),
        ("SMB://me@nas:4450/Media", "me", "nas", Some(4450)),
        ("cifs://nas/Media", "", "nas", None),
        ("smb://CORP;me@files01/Projects/2026", "CORP;me", "files01", None),
        ("\\\\files01\\Projects\\2026", "", "files01", None),
        ("\\\\me@files01", "me", "files01", None),
    ] {
        assert_eq!(parse(text), Some(addr(Some("SMB"), user, host, port)), "{text}");
    }
    assert_eq!(protocol_to_connect("nas.example.test:445", &[], "RDP").as_deref(), Some("SMB"));

    let at = |t: &str| smb_path_in(t);
    assert_eq!(at("smb://nas/Media/Films/2026"), ("Media".into(), "Films/2026".into()));
    assert_eq!(at("\\\\nas\\Media\\Films"), ("Media".into(), "Films".into()));
    assert_eq!(at("smb://nas/Media/"), ("Media".into(), String::new()));
    assert_eq!(at("smb://nas/../x/./y"), ("x".into(), "y".into()));
    assert_eq!(at("smb://nas"), (String::new(), String::new()));
    assert_eq!(at("nas.example.test"), (String::new(), String::new()));

    // DOMAIN;user, as SMB URLs write it, becomes the domain and the user.
    let node = parse("smb://CORP;me@files01").unwrap().make_connection("SMB");
    assert_eq!((node.attr("Domain"), node.attr("Username")), (Some("CORP"), Some("me")));
    assert_eq!((node.attr("Port"), node.attr("Icon")), (Some("445"), Some("File Server")));
}
