// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The HTTP/HTTPS tab's engine: the system's web view for one connection, as mRemoteNXT's
//! `HTTPView.swift` has it.
//!
//! - The page is the connection's address (`http://host[:port]`), the port left out when it
//!   is the protocol's own.
//! - A certificate the system rejects is the person's decision once per host, by its SHA-256
//!   fingerprint, and checked against that afterwards (the web view asks with a
//!   certificate event; the store is the app's). Only for the connection's own host and the
//!   page itself wherever it goes (a redirect to the device's full name, a link): a picture,
//!   script or frame from elsewhere gets the system's checks alone.
//! - The connection's user name and password answer HTTP Basic, Digest and NTLM logons, and
//!   fill in the first logon form, both only on the connection's own host, never after a
//!   redirect elsewhere.
//!
//! Ony: the web view is AppKit's WKWebView on macOS and WebView2 on Windows, each driven here
//! directly. On macOS GPUI composites it in the tab as a native view; on Windows it is a child
//! window of Ony's, which the tab places and hides (see `win.rs`). wry's delegate has no
//! authentication challenge on macOS, which both the certificate prompt and the HTTP logon
//! need, and its Windows build waits for WebView2 in a message loop of its own, inside
//! whatever called it: inside a GPUI update, that loop would hand GPUI's window its messages
//! while GPUI is still handling one. Each connection file has its own website data (cookies,
//! storage), Quick Connect none that outlasts the tab.

mod autofill;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(not(any(target_os = "macos", windows)))]
mod other;
#[cfg(windows)]
mod win;

#[cfg(target_os = "macos")]
pub use mac::{CertificateQuestion, Event, WebView};
#[cfg(not(any(target_os = "macos", windows)))]
pub use other::{CertificateQuestion, Event, WebView};
#[cfg(windows)]
pub use win::{CertificateQuestion, Event, Frame, WebView};

pub use autofill::script as autofill_script;

use sha2::{Digest, Sha256};

/// Where a connection's page is, and the host that its certificate exception and its
/// credentials are for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub url: String,
    /// Lowercase, without brackets or port.
    pub host: String,
}

/// The connection's page. `hostname` as mRemoteNG keeps it: a host name or address, which
/// Ony also takes with a path after it (`box/admin`) or as a whole URL (`https://box/x`).
pub fn address(protocol: &str, hostname: &str, port: i64) -> Option<Address> {
    let hostname = hostname.trim();
    if hostname.is_empty() {
        return None;
    }
    if let Some((_, rest)) = hostname.split_once("://") {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let host = host_of_authority(authority);
        return (!host.is_empty()).then(|| Address { url: hostname.to_owned(), host });
    }
    let scheme = if protocol.eq_ignore_ascii_case("https") { "https" } else { "http" };
    let default_port = if scheme == "https" { 443 } else { 80 };
    let split = hostname.find(['/', '?', '#']).unwrap_or(hostname.len());
    let (authority, path) = hostname.split_at(split);
    // A bare IPv6 address takes brackets; one colon is a port the person typed.
    let authority = if authority.matches(':').count() > 1 && !authority.starts_with('[') {
        format!("[{authority}]")
    } else {
        authority.to_owned()
    };
    let has_port = if authority.starts_with('[') { authority.contains("]:") } else { authority.contains(':') };
    let mut url = format!("{scheme}://{authority}");
    if !has_port && port > 0 && port != default_port {
        url += &format!(":{port}");
    }
    url += path;
    Some(Address { url, host: host_of_authority(&authority) })
}

/// "user@[::1]:8443" as "::1", "Box:80" as "box".
fn host_of_authority(authority: &str) -> String {
    let after_user = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if let Some(rest) = after_user.strip_prefix('[') {
        rest.split(']').next().unwrap_or_default()
    } else if after_user.matches(':').count() == 1 {
        after_user.split(':').next().unwrap_or_default()
    } else {
        after_user
    };
    host.to_ascii_lowercase()
}

/// The host of a whole URL, lowercase, as [`Address::host`] has it; empty without one.
pub fn host_of_url(url: &str) -> String {
    let Some((_, rest)) = url.split_once("://") else { return String::new() };
    host_of_authority(rest.split(['/', '?', '#']).next().unwrap_or_default())
}

/// A key Ony keeps for itself (closing the tab, the next tab, quitting), as its binding names
/// it: `key` lowercase ("w", "tab", "f4"). On Windows the page has the keyboard while it has
/// focus, so these are taken from it before it sees them (`WebView::reserve_keys`); on
/// macOS GPUI does that.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    pub key: String,
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
}

/// Whether `host` (from a page, a challenge) is the connection's own host.
pub fn same_host(host: &str, expected: &str) -> bool {
    let strip = |h: &str| h.trim().trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    !expected.trim().is_empty() && strip(host) == strip(expected)
}

/// The SHA-256 of a certificate in DER form, as "AB:CD:…": what browsers and openssl show,
/// and the form mRemoteNXT's `trustedCertificates` keeps.
pub fn fingerprint(der: &[u8]) -> String {
    Sha256::digest(der).iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

/// The identifier of a connection file's website data store: a UUID made from `key` (the
/// file's path), the same for the same file at every start.
pub fn data_store_id(key: &str) -> [u8; 16] {
    let hash = Sha256::digest(format!("Ony web data: {key}").as_bytes());
    let mut id = [0u8; 16];
    id.copy_from_slice(&hash[..16]);
    // Version 4 and the RFC 4122 variant: a well-formed UUID, and never all zero.
    id[6] = (id[6] & 0x0f) | 0x40;
    id[8] = (id[8] & 0x3f) | 0x80;
    id
}

/// The user name and password the page gets, and for which host.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Logon {
    pub host: String,
    pub user: String,
    pub password: String,
}

/// Where a web view keeps cookies and storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Storage {
    /// Kept between starts, under this identifier (see [`data_store_id`]).
    Persistent([u8; 16]),
    /// Gone with the tab.
    Private,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(protocol: &str, host: &str, port: i64) -> String {
        address(protocol, host, port).unwrap().url
    }

    #[test]
    fn the_address_leaves_out_the_protocols_own_port() {
        assert_eq!(url("HTTPS", "router.lan", 443), "https://router.lan");
        assert_eq!(url("HTTP", "router.lan", 80), "http://router.lan");
        assert_eq!(url("HTTPS", "router.lan", 8443), "https://router.lan:8443");
        assert_eq!(url("HTTP", "10.0.0.1", 0), "http://10.0.0.1");
        assert_eq!(address("HTTP", "  ", 80), None);
        assert_eq!(address("HTTPS", "Router.LAN", 443).unwrap().host, "router.lan");
    }

    #[test]
    fn paths_ports_ipv6_and_whole_urls_are_taken_as_typed() {
        assert_eq!(url("HTTPS", "box/admin?x=1", 8443), "https://box:8443/admin?x=1");
        assert_eq!(url("HTTP", "box:8080", 80), "http://box:8080");
        let v6 = address("HTTPS", "fe80::1", 8443).unwrap();
        assert_eq!((v6.url.as_str(), v6.host.as_str()), ("https://[fe80::1]:8443", "fe80::1"));
        let v6 = address("HTTPS", "[::1]:9443", 443).unwrap();
        assert_eq!((v6.url.as_str(), v6.host.as_str()), ("https://[::1]:9443", "::1"));
        let whole = address("HTTP", "https://User@Box.example:4443/x", 80).unwrap();
        assert_eq!((whole.url.as_str(), whole.host.as_str()), ("https://User@Box.example:4443/x", "box.example"));
    }

    #[test]
    fn the_host_of_a_whole_url() {
        assert_eq!(host_of_url("https://User@Box.Example:4443/x?y#z"), "box.example");
        assert_eq!(host_of_url("http://[::1]:8080/"), "::1");
        assert_eq!(host_of_url("https://127.0.0.1"), "127.0.0.1");
        assert_eq!(host_of_url("about:blank"), "");
    }

    #[test]
    fn only_the_connections_own_host_is_the_same_host() {
        assert!(same_host("Router.lan", "router.LAN"));
        assert!(same_host("[::1]", "::1"));
        assert!(!same_host("cdn.example", "router.lan"));
        assert!(!same_host("", ""));
    }

    #[test]
    fn fingerprints_and_store_ids_have_their_usual_forms() {
        let f = fingerprint(b"abc");
        assert!(f.starts_with("BA:78:16:BF:8F:01:CF:EA"), "{f}");
        assert_eq!(f.len(), 32 * 3 - 1);
        let a = data_store_id("/a/confCons.xml");
        assert_eq!(a, data_store_id("/a/confCons.xml"));
        assert_ne!(a, data_store_id("/b/confCons.xml"));
        assert_eq!(a[6] >> 4, 4);
        assert_eq!(a[8] >> 6, 0b10);
    }
}
