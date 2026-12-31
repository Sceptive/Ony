// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The tree and the attribute accessors (compatibility C4): inheritance, defaults, jump hosts.

mod common;

use common::fixture;
use ony_core::crypto::DEFAULT_PASSWORD;
use ony_core::model::{
    default_port, make_connection, make_container, normalize_color, ICON_COLOR_ATTRIBUTE, INHERIT_ICON_COLOR_ATTRIBUTE,
    INHERIT_KEEP_AWAKE_ATTRIBUTE, INHERIT_KEYBOARD_LAYOUT_ATTRIBUTE, INHERIT_TERM_SOUND_ATTRIBUTE,
    JUMP_CONNECTION_ATTRIBUTE, KEEP_AWAKE_ATTRIBUTE, KEYBOARD_LAYOUT_ATTRIBUTE, TERM_SOUND_ATTRIBUTE,
};
use ony_core::{parser, serializer, ConfCons, NodeId};

fn doc() -> ConfCons {
    ConfCons::new("AES", "GCM", 1000, false, "", "2.6")
}

fn add(doc: &mut ConfCons, node: ony_core::Node, parent: Option<NodeId>) -> NodeId {
    let id = doc.insert(node);
    assert!(doc.place(id, parent, None));
    id
}

#[test]
fn inheritance_follows_flags_up_the_tree() {
    let parsed = parser::parse(&fixture("seed-2.6.xml"), DEFAULT_PASSWORD).unwrap();
    let folder = parsed.roots()[0];
    let host_a = parsed.find_by_id("6f2c1c7e-0000-4000-8000-000000000002").unwrap();
    let host_b = parsed.find_by_id("6f2c1c7e-0000-4000-8000-000000000003").unwrap();
    assert_eq!(parsed.domain(host_a), "EXAMPLE", "InheritDomain=true");
    assert_eq!(parsed.username(host_a), "user.a");
    assert_eq!(parsed.username(host_b), "folder.user", "InheritUsername=true");
    assert_eq!(parsed.encrypted_password(host_b), "", "InheritPassword=false");
    assert_eq!(parsed.port(host_b), 2222);
    assert_eq!(parsed.protocol_type(host_b), "SSH2");
    assert_eq!(parsed.parent(host_b), Some(folder));
    assert!(parsed.expanded(folder));
}

#[test]
fn defaults_when_attributes_are_missing() {
    let mut d = doc();
    let mut n = ony_core::Node::new("x", "bare", false, Default::default());
    n.set_attr("Protocol", "VNC");
    n.set_attr("Hostname", "  \n192.0.2.9 \n");
    let id = add(&mut d, n, None);
    assert_eq!(d.port(id), 5900);
    assert_eq!(d.hostname(id), "192.0.2.9");
    assert_eq!(d.icon(id), "mRemoteNG");
    assert_eq!(d.resolution(id), "FitToWindow");
    assert!(d.automatic_resize(id));
    assert_eq!(d.gateway_usage_method(id), "Never");
    assert_eq!(d.gateway_use_connection_credentials(id), "Yes");
    for (p, port) in [
        ("SSH1", 22),
        ("SSH2", 22),
        ("Telnet", 23),
        ("RDP", 3389),
        ("HTTP", 80),
        ("HTTPS", 443),
        ("Rlogin", 513),
        ("RAW", 0),
        ("IntApp", 0),
    ] {
        assert_eq!(default_port(p), port, "{p}");
    }
}

#[test]
fn ports_read_like_swift_int() {
    let mut d = doc();
    for (text, port) in [("22", 22), ("+22", 22), (" 22", 3389), ("", 3389), ("x", 3389)] {
        let mut n = make_connection("c", "RDP", "h");
        n.set_attr("Port", text);
        let id = add(&mut d, n, None);
        assert_eq!(d.port(id), port, "{text:?}");
    }
}

#[test]
fn redirect_disk_drives_reads_both_schemas() {
    let mut d = doc();
    for (v, on) in [("true", true), ("false", false), ("All", true), ("Local", true), ("Custom", true), ("None", false)]
    {
        let mut n = make_connection("c", "RDP", "h");
        n.set_attr("RedirectDiskDrives", v);
        let id = add(&mut d, n, None);
        assert_eq!(d.redirect_disk_drives(id), on, "{v}");
    }
}

#[test]
fn jump_chain_is_outermost_first_and_stops_at_cycles_folders_and_missing_ids() {
    let mut d = doc();
    let outer = add(&mut d, make_connection("outer", "SSH2", "o"), None);
    let mut mid = make_connection("mid", "SSH2", "m");
    mid.set_attr(JUMP_CONNECTION_ATTRIBUTE, d.get(outer).unwrap().id().to_owned());
    let mid = add(&mut d, mid, None);
    let mut target = make_connection("target", "SSH2", "t");
    target.set_attr(JUMP_CONNECTION_ATTRIBUTE, d.get(mid).unwrap().id().to_owned());
    let target = add(&mut d, target, None);
    assert_eq!(d.jump_chain(target), vec![outer, mid]);

    // A cycle: outer jumps through target.
    let target_id = d.get(target).unwrap().id().to_owned();
    d.get_mut(outer).unwrap().set_attr(JUMP_CONNECTION_ATTRIBUTE, target_id);
    assert_eq!(d.jump_chain(target), vec![outer, mid]);

    let folder = add(&mut d, make_container("f"), None);
    let folder_id = d.get(folder).unwrap().id().to_owned();
    d.get_mut(mid).unwrap().set_attr(JUMP_CONNECTION_ATTRIBUTE, folder_id);
    assert_eq!(d.jump_chain(target), vec![mid]);
    d.get_mut(mid).unwrap().set_attr(JUMP_CONNECTION_ATTRIBUTE, "gone");
    assert_eq!(d.jump_chain(target), vec![mid]);
}

#[test]
fn moving_into_itself_is_refused_and_removal_takes_the_subtree() {
    let mut d = doc();
    let a = add(&mut d, make_container("a"), None);
    let b = add(&mut d, make_container("b"), Some(a));
    let c = add(&mut d, make_connection("c", "SSH2", "h"), Some(b));
    assert!(!d.place(a, Some(c), None));
    assert!(!d.place(a, Some(a), None));
    assert!(d.place(c, None, Some(0)));
    assert_eq!(d.roots(), &[c, a]);
    d.remove(a);
    assert!(d.get(b).is_none());
    assert_eq!(d.all_nodes(), vec![c]);
}

#[test]
fn a_deep_copy_gets_fresh_ids_everywhere() {
    let mut d = doc();
    let a = add(&mut d, make_container("a"), None);
    add(&mut d, make_connection("c", "SSH2", "h"), Some(a));
    let copy = d.deep_copy(a, Some("a copy")).unwrap();
    d.place(copy, None, None);
    let ids: std::collections::HashSet<_> = d.all_nodes().iter().map(|n| d.get(*n).unwrap().id().to_owned()).collect();
    assert_eq!(ids.len(), 4);
    assert_eq!(d.get(copy).unwrap().name(), "a copy");
    for n in d.all_nodes() {
        let node = d.get(n).unwrap();
        assert_eq!(node.attr("Id"), Some(node.id()), "the Id attribute follows the node's id");
    }
}

/// From 2.7 on, inheritance flags that are off are not written; Ony's own flags included.
#[test]
fn off_flags_are_dropped_from_27_on_and_kept_in_26() {
    for (version, kept) in [("2.6", true), ("2.7", false), ("2.8", false), ("2.9", false)] {
        let mut d = ConfCons::new("AES", "GCM", 1000, false, "", version);
        let mut n = make_connection("c", "SSH2", "h");
        n.set_attr("InheritOnySSHAuth", "false");
        n.set_attr("InheritOnySSHIdentityFile", "true");
        add(&mut d, n, None);
        let saved = serializer::serialize(&d, "unused").unwrap();
        assert_eq!(saved.contains("InheritPanel=\"false\""), kept, "{version}");
        assert_eq!(saved.contains("InheritOnySSHAuth=\"false\""), kept, "{version}");
        assert!(saved.contains("InheritOnySSHIdentityFile=\"true\""), "{version}");
    }
}

/// Ony's icon colour: inherited like mRemoteNG's own attributes, read only when it is a
/// colour, and saved and read back as it was.
/// mRemoteNG's RDP display switches and RedirectClipboard: its defaults when a connection
/// says nothing (16 bits, every extra off, the clipboard shared, as sessions always had it),
/// and the folder's values while a connection inherits them.
#[test]
fn rdp_display_settings_default_as_mremoteng_and_inherit() {
    let mut d = doc();
    let mut f = make_container("Folder");
    for (k, v) in [("Colors", "Colors32Bit"), ("DisplayWallpaper", "true"), ("RedirectClipboard", "false")] {
        f.set_attr(k, v);
    }
    let folder = add(&mut d, f, None);
    let bare = add(&mut d, ony_core::Node::new("b", "bare", false, Default::default()), Some(folder));
    assert_eq!(d.rdp_colors(bare), "Colors16Bit");
    for key in ["CacheBitmaps", "DisplayWallpaper", "DisplayThemes", "EnableFontSmoothing", "EnableDesktopComposition"]
    {
        assert!(!d.rdp_switch(bare, key), "{key}");
    }
    assert!(d.redirect_clipboard(bare), "no RedirectClipboard: shared");

    let mut n = ony_core::Node::new("i", "inheriting", false, Default::default());
    for (k, v) in [
        ("InheritColors", "true"),
        ("InheritDisplayWallpaper", "true"),
        ("InheritRedirectClipboard", "true"),
        ("EnableFontSmoothing", "True"),
    ] {
        n.set_attr(k, v);
    }
    let child = add(&mut d, n, Some(folder));
    assert_eq!(d.rdp_colors(child), "Colors32Bit");
    assert!(d.rdp_switch(child, "DisplayWallpaper"));
    assert!(d.rdp_switch(child, "EnableFontSmoothing"), "True reads as true, as .NET writes it");
    assert!(!d.redirect_clipboard(child));
}

#[test]
fn the_icon_colour_inherits_and_survives_a_save() {
    assert_eq!(normalize_color("#1a2B3c").as_deref(), Some("#1A2B3C"));
    assert_eq!(normalize_color("f80").as_deref(), Some("#FF8800"));
    for bad in ["", "#12345", "red", "#GG0000", "#1234567"] {
        assert_eq!(normalize_color(bad), None, "{bad}");
    }

    let mut d = doc();
    let mut folder = make_container("f");
    folder.set_attr(ICON_COLOR_ATTRIBUTE, "#00aa55");
    let folder = add(&mut d, folder, None);
    let mut inherits = make_connection("a", "SSH2", "h");
    inherits.set_attr(INHERIT_ICON_COLOR_ATTRIBUTE, "true");
    let inherits = add(&mut d, inherits, Some(folder));
    let mut own = make_connection("b", "SSH2", "h");
    own.set_attr(ICON_COLOR_ATTRIBUTE, "#123456");
    let own = add(&mut d, own, Some(folder));
    let mut broken = make_connection("c", "SSH2", "h");
    broken.set_attr(ICON_COLOR_ATTRIBUTE, "blue");
    let broken = add(&mut d, broken, Some(folder));
    let plain = add(&mut d, make_connection("d", "SSH2", "h"), Some(folder));

    assert_eq!(d.icon_color(folder).as_deref(), Some("#00AA55"));
    assert_eq!(d.icon_color(inherits).as_deref(), Some("#00AA55"));
    assert_eq!(d.icon_color(own).as_deref(), Some("#123456"));
    assert_eq!(d.icon_color(broken), None);
    assert_eq!(d.icon_color(plain), None, "no flag: the theme's colour");

    let saved = serializer::serialize(&d, "unused").unwrap();
    let back = parser::parse(saved.as_bytes(), "unused").unwrap();
    let id = |name: &str| back.all_nodes().into_iter().find(|&n| back.get(n).unwrap().name() == name).unwrap();
    assert_eq!(back.icon_color(id("a")).as_deref(), Some("#00AA55"));
    assert_eq!(back.icon_color(id("b")).as_deref(), Some("#123456"));
    assert_eq!(back.get(id("c")).unwrap().attr(ICON_COLOR_ATTRIBUTE), Some("blue"), "kept as it was");
}

#[test]
fn keeping_a_desktop_awake_is_the_connections_answer_or_none_at_all() {
    let mut d = doc();
    let mut folder = make_container("f");
    folder.set_attr(KEEP_AWAKE_ATTRIBUTE, "true");
    let folder = add(&mut d, folder, None);
    let mut inherits = make_connection("a", "RDP", "h");
    inherits.set_attr(INHERIT_KEEP_AWAKE_ATTRIBUTE, "true");
    let inherits = add(&mut d, inherits, Some(folder));
    let mut off = make_connection("b", "RDP", "h");
    off.set_attr(KEEP_AWAKE_ATTRIBUTE, "false");
    let off = add(&mut d, off, Some(folder));
    let mut nonsense = make_connection("c", "RDP", "h");
    nonsense.set_attr(KEEP_AWAKE_ATTRIBUTE, "perhaps");
    let nonsense = add(&mut d, nonsense, Some(folder));
    let plain = add(&mut d, make_connection("d", "RDP", "h"), Some(folder));

    assert_eq!(d.rdp_keep_awake(folder), Some(true));
    assert_eq!(d.rdp_keep_awake(inherits), Some(true), "the folder's answer, inherited");
    assert_eq!(d.rdp_keep_awake(off), Some(false), "its own no, beside a folder that says yes");
    assert_eq!(d.rdp_keep_awake(nonsense), None, "not an answer: the setting decides");
    assert_eq!(d.rdp_keep_awake(plain), None, "no attribute: the setting decides");
}

#[test]
fn a_keyboard_layout_is_the_connections_or_its_folders_or_none() {
    let mut d = doc();
    let mut folder = make_container("f");
    folder.set_attr(KEYBOARD_LAYOUT_ATTRIBUTE, "0001041F");
    let folder = add(&mut d, folder, None);
    let mut inherits = make_connection("a", "RDP", "h");
    inherits.set_attr(INHERIT_KEYBOARD_LAYOUT_ATTRIBUTE, "true");
    let inherits = add(&mut d, inherits, Some(folder));
    let mut own = make_connection("b", "RDP", "h");
    own.set_attr(KEYBOARD_LAYOUT_ATTRIBUTE, " auto ");
    own.set_attr(INHERIT_KEYBOARD_LAYOUT_ATTRIBUTE, "false");
    let own = add(&mut d, own, Some(folder));
    let mut empty = make_connection("c", "RDP", "h");
    empty.set_attr(KEYBOARD_LAYOUT_ATTRIBUTE, "");
    let empty = add(&mut d, empty, Some(folder));
    let plain = add(&mut d, make_connection("d", "RDP", "h"), None);

    assert_eq!(d.rdp_keyboard_layout(folder), Some("0001041F"));
    assert_eq!(d.rdp_keyboard_layout(inherits), Some("0001041F"), "the folder's, inherited");
    assert_eq!(d.rdp_keyboard_layout(own), Some("auto"), "its own, beside the folder's");
    assert_eq!(d.rdp_keyboard_layout(empty), None, "empty: Settings decides");
    assert_eq!(d.rdp_keyboard_layout(plain), None, "no attribute: Settings decides");
}

#[test]
fn a_folder_can_silence_its_terminals_and_a_file_cannot_turn_sound_on() {
    let mut d = doc();
    let mut folder = make_container("production");
    folder.set_attr(TERM_SOUND_ATTRIBUTE, "off");
    let folder = add(&mut d, folder, None);
    let mut inherits = make_connection("a", "SSH2", "h");
    inherits.set_attr(INHERIT_TERM_SOUND_ATTRIBUTE, "true");
    let inherits = add(&mut d, inherits, Some(folder));
    let mut own = make_connection("b", "SSH2", "h");
    own.set_attr(INHERIT_TERM_SOUND_ATTRIBUTE, "false");
    let own = add(&mut d, own, Some(folder));
    let mut on = make_connection("c", "SSH2", "h");
    on.set_attr(TERM_SOUND_ATTRIBUTE, "on");
    let on = add(&mut d, on, None);
    let plain = add(&mut d, make_connection("d", "SSH2", "h"), None);

    assert!(d.term_sound_off(folder));
    assert!(d.term_sound_off(inherits), "the folder's silence, inherited");
    assert!(!d.term_sound_off(own), "not inheriting, and nothing of its own: Settings decide");
    assert!(!d.term_sound_off(on), "anything but off leaves it to Settings");
    assert!(!d.term_sound_off(plain));
}
