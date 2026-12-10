// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

use ony_core::model::{make_connection, make_container};
use ony_core::{ConfCons, NodeId};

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
