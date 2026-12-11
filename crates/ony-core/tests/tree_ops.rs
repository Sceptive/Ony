// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

use ony_core::model::{make_connection, make_container};
use ony_core::{ConfCons, NodeId, SortBy, SortOrder};

fn names(cons: &ConfCons, list: &[NodeId]) -> Vec<String> {
    list.iter().map(|n| cons.get(*n).unwrap().name().to_owned()).collect()
}

#[test]
fn sort_mixes_folders_and_connections_and_ignores_case() {
    let mut cons = ConfCons::new("AES", "GCM", 1000, false, "", "2.6");
    let f = cons.insert(make_container("beta"));
    cons.place(f, None, None);
    for n in ["zeta", "Alpha", "mid"] {
        let c = cons.insert(make_connection(n, "SSH2", "h"));
        cons.place(c, Some(f), None);
    }
    let sub = cons.insert(make_container("Lima"));
    cons.place(sub, Some(f), None);
    for n in ["Charlie", "alpha"] {
        let c = cons.insert(make_connection(n, "RDP", "h"));
        cons.place(c, None, None);
    }
    cons.sort_alphabetical();
    assert_eq!(names(&cons, cons.roots()), ["alpha", "beta", "Charlie"]);
    assert_eq!(names(&cons, cons.children(f)), ["Alpha", "Lima", "mid", "zeta"]);
}

#[test]
fn inherit_source_walks_up_while_folders_inherit() {
    let mut cons = ConfCons::new("AES", "GCM", 1000, false, "", "2.6");
    let top = cons.insert(make_container("top"));
    cons.place(top, None, None);
    let mid = cons.insert(make_container("mid"));
    cons.place(mid, Some(top), None);
    let c = cons.insert(make_connection("c", "SSH2", "h"));
    cons.place(c, Some(mid), None);
    cons.get_mut(c).unwrap().set_attr("InheritUsername", "true");
    assert_eq!(cons.inherit_source(c, "InheritUsername"), Some(mid));
    cons.get_mut(mid).unwrap().set_attr("InheritUsername", "true");
    assert_eq!(cons.inherit_source(c, "InheritUsername"), Some(top));
    // At the top of the tree the flag means nothing.
    cons.get_mut(top).unwrap().set_attr("InheritUsername", "true");
    assert!(!cons.inherits(top, "InheritUsername"));
    cons.get_mut(c).unwrap().set_attr("InheritUsername", "false");
    assert_eq!(cons.inherit_source(c, "InheritUsername"), None);
}

/// A folder with connections at these addresses, under a folder of its own, beside a top
/// level that must keep its order.
fn network() -> (ConfCons, NodeId, NodeId) {
    let mut cons = ConfCons::new("AES", "GCM", 1000, false, "", "2.6");
    for n in ["zz-top", "aa-top"] {
        let c = cons.insert(make_connection(n, "RDP", "10.9.9.9"));
        cons.place(c, None, None);
    }
    let f = cons.insert(make_container("Office"));
    cons.place(f, None, None);
    for (name, host) in [
        ("files", "fileserver.example.test"),
        ("ten", "10.0.0.10"),
        ("sub", ""),
        ("v6", "fe80::1"),
        ("nine", "10.0.0.9"),
        ("Apps", "apps.example.test"),
        ("two-hundred", "192.168.1.200"),
        ("nowhere", ""),
        ("bracketed", "[::1]"),
        ("also-nine", "10.0.0.9"),
    ] {
        let node = if name == "sub" { make_container("Racks") } else { make_connection(name, "RDP", host) };
        let c = cons.insert(node);
        cons.place(c, Some(f), None);
    }
    let racks = cons.children(f).iter().copied().find(|n| cons.get(*n).unwrap().name() == "Racks").unwrap();
    for (name, host) in [("r2", "10.1.0.2"), ("r10", "10.1.0.10"), ("r1", "10.1.0.1")] {
        let c = cons.insert(make_connection(name, "SSH2", host));
        cons.place(c, Some(racks), None);
    }
    (cons, f, racks)
}

#[test]
fn a_folder_sorts_by_address_numerically_and_names_after_addresses() {
    let (mut cons, f, racks) = network();
    cons.sort_folder(f, SortBy::Address);
    assert_eq!(
        names(&cons, cons.children(f)),
        [
            // IPv4 by number, not as text, and the name between two at one address.
            "also-nine",
            "nine",
            "ten",
            "two-hundred",
            // IPv6, in brackets or not.
            "bracketed",
            "v6",
            // Host names A-Z, then no host at all, then the folders.
            "Apps",
            "files",
            "nowhere",
            "Racks",
        ]
    );
    assert_eq!(names(&cons, cons.children(racks)), ["r1", "r2", "r10"], "the folders below as well");
    assert_eq!(names(&cons, cons.roots()), ["zz-top", "aa-top", "Office"], "nothing outside the folder moves");
}

#[test]
fn a_folder_sorts_by_name_and_only_that_folder() {
    let (mut cons, f, racks) = network();
    cons.sort_folder(f, SortBy::Name);
    assert_eq!(
        names(&cons, cons.children(f)),
        ["also-nine", "Apps", "bracketed", "files", "nine", "nowhere", "Racks", "ten", "two-hundred", "v6"]
    );
    assert_eq!(names(&cons, cons.children(racks)), ["r1", "r10", "r2"]);
    assert_eq!(names(&cons, cons.roots()), ["zz-top", "aa-top", "Office"]);
    // A connection is not a folder: nothing to sort, nothing changes.
    let top = cons.roots()[0];
    cons.sort_folder(top, SortBy::Name);
    assert_eq!(names(&cons, cons.roots()), ["zz-top", "aa-top", "Office"]);
}

#[test]
fn a_folder_in_ascending_order_already_sorts_descending_and_back() {
    let (mut cons, f, racks) = network();
    assert_eq!(cons.sort_folder(f, SortBy::Address), Some(SortOrder::Ascending), "not in order: ascending");
    assert_eq!(cons.sort_folder(f, SortBy::Address), Some(SortOrder::Descending), "in order already: turned round");
    assert_eq!(
        names(&cons, cons.children(f)),
        ["Racks", "nowhere", "files", "Apps", "v6", "bracketed", "two-hundred", "ten", "nine", "also-nine"],
        "the highest address first, the folders on top"
    );
    assert_eq!(names(&cons, cons.children(racks)), ["r10", "r2", "r1"], "the folders below too");
    assert_eq!(cons.sort_folder(f, SortBy::Address), Some(SortOrder::Ascending), "and back again");
    assert_eq!(names(&cons, cons.children(racks)), ["r1", "r2", "r10"]);

    // In order by IP is not in order by name: the other sort starts ascending.
    assert_eq!(cons.sort_folder(f, SortBy::Name), Some(SortOrder::Ascending));
    // A folder in order but with a folder inside it that is not: ascending, so both are.
    cons.sort_folder(f, SortBy::Name);
    cons.sort_folder(f, SortBy::Name);
    let r1 = cons.children(racks)[0];
    cons.place(r1, Some(racks), None);
    assert_eq!(cons.sort_folder(f, SortBy::Name), Some(SortOrder::Ascending));
    assert_eq!(names(&cons, cons.children(racks)), ["r1", "r10", "r2"]);
    // A connection is not a folder.
    assert_eq!(cons.sort_folder(cons.roots()[0], SortBy::Name), None);
}
