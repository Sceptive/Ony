// SPDX-License-Identifier: GPL-2.0-or-later
// Ony — after mRemoteNXT's Sources/MRNGCore/VNC.swift
// mRemoteNXT — Copyright (c) 2026 Razvan Cremenescu

//! A VNC connection's settings: mRemoteNG's own attributes (ProtocolVNC.cs), each with its
//! Inherit flag, read the way Ony uses them. VNCCompression and the proxy's address, port
//! and credentials are not used; like every attribute, they are written back untouched.
//!
//! mRemoteNG reads its enums ignoring case, and a value it does not know falls back to the
//! default, as it does here.

use crate::model::{ConfCons, NodeId};

/// mRemoteNG's VNCAuthMode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Logon {
    /// The VNC password, or none. Toward a Mac, given a user name: Apple's own logon.
    #[default]
    Vnc,
    /// A Windows account (UltraVNC's MS-Logon II).
    Windows,
}

/// mRemoteNG's VNCSmartSizeMode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Scaling {
    /// One remote pixel per point, scrolled when the desktop does not fit.
    None,
    /// mRemoteNG stretches the desktop over the whole window. Shown like `Aspect`, as a
    /// stretched desktop distorts the text.
    Free,
    /// Fitted into the tab, keeping its proportions. mRemoteNG's default.
    #[default]
    Aspect,
}

impl Scaling {
    /// Fitted into the tab (`Free` included), rather than one remote pixel per point.
    pub fn fits(self) -> bool {
        self != Scaling::None
    }
}

/// mRemoteNG's VNCEncoding: the encoding the server is asked for first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Encoding {
    Raw,
    Rre,
    Corre,
    #[default]
    Hextile,
    Zlib,
    Tight,
    ZlibHex,
    Zrle,
}

impl Encoding {
    pub const ALL: [Encoding; 8] = [
        Encoding::Raw,
        Encoding::Rre,
        Encoding::Corre,
        Encoding::Hextile,
        Encoding::Zlib,
        Encoding::Tight,
        Encoding::ZlibHex,
        Encoding::Zrle,
    ];

    /// What a server that lacks the chosen encoding gets to pick from: the other encodings
    /// LibVNCClient decodes, the most compact first.
    const FALLBACK_ORDER: [&'static str; 7] = ["tight", "zrle", "hextile", "zlib", "corre", "rre", "raw"];

    /// The value in the file.
    pub fn attribute(self) -> &'static str {
        match self {
            Encoding::Raw => "EncRaw",
            Encoding::Rre => "EncRRE",
            Encoding::Corre => "EncCorre",
            Encoding::Hextile => "EncHextile",
            Encoding::Zlib => "EncZlib",
            Encoding::Tight => "EncTight",
            Encoding::ZlibHex => "EncZLibHex",
            Encoding::Zrle => "EncZRLE",
        }
    }

    /// LibVNCClient's name for it. LibVNCClient has no ZlibHex decoder, so ZlibHex asks for
    /// the encoding after it in mRemoteNG's list, ZRLE.
    pub fn libvnc_name(self) -> &'static str {
        match self {
            Encoding::Raw => "raw",
            Encoding::Rre => "rre",
            Encoding::Corre => "corre",
            Encoding::Hextile => "hextile",
            Encoding::Zlib => "zlib",
            Encoding::Tight => "tight",
            Encoding::ZlibHex | Encoding::Zrle => "zrle",
        }
    }

    /// LibVNCClient's encodings string: this encoding first, CopyRect next (for windows
    /// moved on the remote screen, whatever the main encoding), then the rest.
    pub fn libvnc_list(self) -> String {
        let first = self.libvnc_name();
        let mut names = vec![first, "copyrect"];
        names.extend(Self::FALLBACK_ORDER.iter().copied().filter(|n| *n != first));
        names.join(" ")
    }
}

/// Everything a VNC session takes from its connection, resolved through the folders.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Settings {
    pub logon: Logon,
    pub encoding: Encoding,
    pub scaling: Scaling,
    /// VNCColors "Col8Bit": 8 bits per pixel, rather than true colour.
    pub eight_bit_color: bool,
    /// The mouse and the keyboard stay here: the remote screen is only watched.
    pub view_only: bool,
    /// The connection is set to go through a proxy (VNCProxyType HTTP, SOCKS5 or UltraVNC
    /// repeater). Ony has none, and such a connection is not opened at all: going around the
    /// proxy would reach the server by a way other than the one the file names.
    pub uses_proxy: bool,
}

/// The value of `key`, through its Inherit flag, trimmed; empty when there is none.
fn value<'a>(cons: &'a ConfCons, node: NodeId, key: &str) -> &'a str {
    cons.resolved(node, key, &format!("Inherit{key}")).unwrap_or("").trim()
}

/// The first of `choices` whose name is `key`'s value, ignoring case; else `fallback`.
fn choose<T: Copy>(cons: &ConfCons, node: NodeId, key: &str, choices: &[(&str, T)], fallback: T) -> T {
    let v = value(cons, node, key);
    choices.iter().find(|(name, _)| name.eq_ignore_ascii_case(v)).map(|(_, t)| *t).unwrap_or(fallback)
}

pub fn settings(cons: &ConfCons, node: NodeId) -> Settings {
    let logon = choose(cons, node, "VNCAuthMode", &[("AuthVNC", Logon::Vnc), ("AuthWin", Logon::Windows)], Logon::Vnc);
    let encodings: Vec<(&str, Encoding)> = Encoding::ALL.iter().map(|e| (e.attribute(), *e)).collect();
    let encoding = choose(cons, node, "VNCEncoding", &encodings, Encoding::Hextile);
    let scaling = choose(
        cons,
        node,
        "VNCSmartSizeMode",
        &[("SmartSNo", Scaling::None), ("SmartSFree", Scaling::Free), ("SmartSAspect", Scaling::Aspect)],
        Scaling::Aspect,
    );
    let proxy = value(cons, node, "VNCProxyType");
    Settings {
        logon,
        encoding,
        scaling,
        eight_bit_color: value(cons, node, "VNCColors").eq_ignore_ascii_case("Col8Bit"),
        view_only: value(cons, node, "VNCViewOnly").eq_ignore_ascii_case("true"),
        uses_proxy: ["ProxyHTTP", "ProxySocks5", "ProxyUltra"].iter().any(|p| p.eq_ignore_ascii_case(proxy)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{make_connection, make_container};

    fn cons() -> ConfCons {
        ConfCons::new("AES", "GCM", 1000, false, "", "2.6")
    }

    /// A VNC connection with these attributes, at the top level.
    fn connection(cons: &mut ConfCons, attributes: &[(&str, &str)]) -> NodeId {
        let mut node = make_connection("vnc", "VNC", "h");
        for (k, v) in attributes {
            node.set_attr(*k, *v);
        }
        let id = cons.insert(node);
        cons.place(id, None, None);
        id
    }

    #[test]
    fn a_new_connection_has_mremotengs_defaults() {
        let mut c = cons();
        let n = connection(&mut c, &[]);
        assert_eq!(c.get(n).unwrap().attr("Port"), Some("5900"));
        assert_eq!(settings(&c, n), Settings::default());
        assert_eq!(
            Settings::default(),
            Settings {
                logon: Logon::Vnc,
                encoding: Encoding::Hextile,
                scaling: Scaling::Aspect,
                eight_bit_color: false,
                view_only: false,
                uses_proxy: false,
            }
        );
    }

    #[test]
    fn values_from_the_file() {
        let mut c = cons();
        let n = connection(
            &mut c,
            &[
                ("VNCAuthMode", "AuthWin"),
                ("VNCEncoding", "EncTight"),
                ("VNCSmartSizeMode", "SmartSNo"),
                ("VNCColors", "Col8Bit"),
                ("VNCViewOnly", "true"),
                ("VNCProxyType", "ProxySocks5"),
            ],
        );
        let s = settings(&c, n);
        assert_eq!(s.logon, Logon::Windows);
        assert_eq!(s.encoding, Encoding::Tight);
        assert_eq!(s.scaling, Scaling::None);
        assert!(s.eight_bit_color && s.view_only && s.uses_proxy);
    }

    #[test]
    fn case_is_ignored_and_unknown_values_fall_back() {
        let mut c = cons();
        let n = connection(
            &mut c,
            &[
                ("VNCAuthMode", "authwin"),
                ("VNCEncoding", " enczrle "),
                ("VNCSmartSizeMode", "Bogus"),
                ("VNCColors", "COL8BIT"),
                ("VNCViewOnly", "True"),
                ("VNCProxyType", "ProxyCarrierPigeon"),
            ],
        );
        let s = settings(&c, n);
        assert_eq!(s.logon, Logon::Windows);
        assert_eq!(s.encoding, Encoding::Zrle);
        assert_eq!(s.scaling, Scaling::Aspect);
        assert!(s.eight_bit_color && s.view_only);
        assert!(!s.uses_proxy);
    }

    #[test]
    fn every_proxy_type_but_none_is_a_proxy() {
        for (kind, proxy) in [
            ("ProxyNone", false),
            ("", false),
            ("ProxyHTTP", true),
            ("ProxySocks5", true),
            ("ProxyUltra", true),
            ("proxyhttp", true),
        ] {
            let mut c = cons();
            let n = connection(&mut c, &[("VNCProxyType", kind)]);
            assert_eq!(settings(&c, n).uses_proxy, proxy, "{kind:?}");
        }
    }

    #[test]
    fn inherits_from_the_folder() {
        let mut c = cons();
        let mut folder = make_container("f");
        for (k, v) in [
            ("VNCAuthMode", "AuthWin"),
            ("VNCEncoding", "EncZlib"),
            ("VNCSmartSizeMode", "SmartSFree"),
            ("VNCColors", "Col8Bit"),
            ("VNCViewOnly", "true"),
            ("VNCProxyType", "ProxyHTTP"),
        ] {
            folder.set_attr(k, v);
        }
        let folder = c.insert(folder);
        c.place(folder, None, None);
        let n = c.insert(make_connection("vnc", "VNC", "h"));
        c.place(n, Some(folder), None);
        // Its own values while the Inherit flags are off.
        assert_eq!(settings(&c, n).encoding, Encoding::Hextile);
        assert!(!settings(&c, n).uses_proxy);
        for key in ["VNCAuthMode", "VNCEncoding", "VNCSmartSizeMode", "VNCColors", "VNCViewOnly", "VNCProxyType"] {
            c.get_mut(n).unwrap().set_attr(format!("Inherit{key}"), "true");
        }
        let s = settings(&c, n);
        assert_eq!(s.logon, Logon::Windows);
        assert_eq!(s.encoding, Encoding::Zlib);
        assert_eq!(s.scaling, Scaling::Free);
        assert!(s.scaling.fits());
        assert!(s.eight_bit_color && s.view_only && s.uses_proxy);
    }

    #[test]
    fn the_encoding_list_puts_the_chosen_one_first() {
        assert_eq!(Encoding::Hextile.libvnc_list(), "hextile copyrect tight zrle zlib corre rre raw");
        assert_eq!(Encoding::Tight.libvnc_list(), "tight copyrect zrle hextile zlib corre rre raw");
        assert_eq!(Encoding::Raw.libvnc_list(), "raw copyrect tight zrle hextile zlib corre rre");
        assert_eq!(Encoding::Zrle.libvnc_list(), "zrle copyrect tight hextile zlib corre rre raw");
    }

    #[test]
    fn zlibhex_falls_to_zrle() {
        assert_eq!(Encoding::ZlibHex.libvnc_name(), "zrle");
        assert_eq!(Encoding::ZlibHex.libvnc_list(), Encoding::Zrle.libvnc_list());
    }

    #[test]
    fn every_list_names_each_encoding_once() {
        for e in Encoding::ALL {
            let list = e.libvnc_list();
            let names: Vec<&str> = list.split(' ').collect();
            let unique: std::collections::BTreeSet<&str> = names.iter().copied().collect();
            assert_eq!(names.len(), unique.len(), "{e:?}");
            assert_eq!(names.len(), 8, "{e:?}");
            assert!(!names.contains(&"zlibhex"), "{e:?}");
        }
    }

    #[test]
    fn only_no_scaling_shows_one_pixel_per_point() {
        assert!(!Scaling::None.fits());
        assert!(Scaling::Free.fits());
        assert!(Scaling::Aspect.fits());
    }
}
