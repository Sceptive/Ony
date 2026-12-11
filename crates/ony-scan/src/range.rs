// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The address ranges Quick Connect takes instead of one host, and the addresses in them.
//!
//! ```text
//! 10.0.0.0/24            every address of the network, without its first and last
//! 10.0.0.5-20            the last part counted up: 10.0.0.5 to 10.0.0.20
//! 10.0.0.5-10.0.1.9      from one address to another
//! ```
//!
//! IPv4 only: an IPv6 network is far too large to walk, and nobody scans one. A port may
//! follow, as it may follow a host (`10.0.0.0/24:8443`), and is the caller's to read.
//!
//! Anything else — a name, one address, an empty string — is not a range, so Quick Connect
//! goes on connecting to it as before.

use std::net::Ipv4Addr;

/// How many addresses a scan will walk at most. A /20 and anything smaller fits; wider than
/// that is a mistake far more often than an intention, and saying so beats scanning for an
/// hour.
pub const MOST_ADDRESSES: u32 = 4096;

/// A range of addresses, in the order they are scanned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    first: u32,
    last: u32,
    /// What was typed, for the folder's name and the messages.
    text: TextForm,
}

/// Kept so the range can name itself the way it was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TextForm {
    Cidr { network: u32, prefix: u8 },
    Between,
}

/// Why a range cannot be scanned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TooWide {
    /// It holds this many addresses, past [`MOST_ADDRESSES`].
    Addresses(u32),
}

impl Range {
    /// The range `text` is, or None when it is not one. `Err` when it is a range but too
    /// wide to scan, so the caller can say which it was.
    pub fn parse(text: &str) -> Option<Result<Range, TooWide>> {
        let (body, _port) = split_port(text);
        let range = if let Some((network, prefix)) = body.split_once('/') {
            Range::cidr(network.parse().ok()?, prefix.parse().ok()?)?
        } else if let Some((from, to)) = body.split_once('-') {
            Range::between(from.trim(), to.trim())?
        } else {
            return None;
        };
        Some(if range.count() > MOST_ADDRESSES { Err(TooWide::Addresses(range.count())) } else { Ok(range) })
    }

    /// A network and its prefix. The first and last address of a network wider than a /31
    /// are the network and the broadcast, which answer to nobody, so they are left out.
    fn cidr(address: Ipv4Addr, prefix: u8) -> Option<Range> {
        if prefix > 32 {
            return None;
        }
        let bits = u32::from(address);
        let mask = if prefix == 0 { 0 } else { u32::MAX << (32 - prefix) };
        let network = bits & mask;
        let broadcast = network | !mask;
        let (first, last) = if prefix >= 31 { (network, broadcast) } else { (network + 1, broadcast - 1) };
        Some(Range { first, last, text: TextForm::Cidr { network, prefix } })
    }

    /// `from` to `to`, where `to` is either a whole address or just the last part of one.
    fn between(from: &str, to: &str) -> Option<Range> {
        let first: Ipv4Addr = from.parse().ok()?;
        let last: Ipv4Addr = match to.parse() {
            Ok(address) => address,
            // "10.0.0.5-20": the last part, counted up from the first address.
            Err(_) => {
                let tail: u8 = to.parse().ok()?;
                let [a, b, c, _] = first.octets();
                Ipv4Addr::new(a, b, c, tail)
            }
        };
        let (first, last) = (u32::from(first), u32::from(last));
        (first <= last).then_some(Range { first, last, text: TextForm::Between })
    }

    /// How many addresses the scan will try.
    pub fn count(&self) -> u32 {
        self.last - self.first + 1
    }

    /// The addresses, in order.
    pub fn addresses(&self) -> impl Iterator<Item = Ipv4Addr> + use<> {
        (self.first..=self.last).map(Ipv4Addr::from)
    }
}

/// A range and the port typed after it: `10.0.0.0/24:8443` is the network and 8443. The
/// port is the caller's business -- which protocol it belongs to is not known here -- and
/// [`Range::parse`] reads the range through this, so both agree on where one ends and the
/// other begins.
pub fn split_port(text: &str) -> (&str, Option<u16>) {
    let text = text.trim();
    match text.rsplit_once(':') {
        // A range of IPv4 addresses holds no colon, so a body that still has one is an
        // IPv6 address whose last group this would otherwise take for a port.
        Some((body, port)) if !body.contains(':') && !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => {
            // Only a port that is one: 0 is not, and neither is anything past 65535.
            match port.parse::<u16>() {
                Ok(port) if port > 0 => (body, Some(port)),
                _ => (body, None),
            }
        }
        _ => (text, None),
    }
}

impl std::fmt::Display for Range {
    /// As it was typed: the network and prefix of a CIDR, the two ends of anything else.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.text {
            TextForm::Cidr { network, prefix } => write!(f, "{}/{prefix}", Ipv4Addr::from(network)),
            TextForm::Between => write!(f, "{}-{}", Ipv4Addr::from(self.first), Ipv4Addr::from(self.last)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(text: &str) -> Range {
        Range::parse(text).expect("a range").expect("not too wide")
    }

    #[test]
    fn a_network_leaves_out_its_first_and_last_address() {
        let r = range("10.0.0.0/24");
        assert_eq!(r.count(), 254);
        assert_eq!(r.addresses().next(), Some(Ipv4Addr::new(10, 0, 0, 1)));
        assert_eq!(r.addresses().last(), Some(Ipv4Addr::new(10, 0, 0, 254)));
        assert_eq!(r.to_string(), "10.0.0.0/24");
        // An address inside the network names the network it is in.
        assert_eq!(range("192.168.1.57/24").to_string(), "192.168.1.0/24");
        // A /32 is the one address, and a /31 both of its two: neither has a broadcast.
        assert_eq!(range("10.1.2.3/32").count(), 1);
        assert_eq!(range("10.1.2.2/31").count(), 2);
    }

    #[test]
    fn a_dash_counts_up_the_last_part_or_goes_to_another_address() {
        let r = range("10.0.0.5-20");
        assert_eq!(r.count(), 16);
        assert_eq!(r.addresses().next(), Some(Ipv4Addr::new(10, 0, 0, 5)));
        assert_eq!(r.addresses().last(), Some(Ipv4Addr::new(10, 0, 0, 20)));
        assert_eq!(r.to_string(), "10.0.0.5-10.0.0.20");
        let across = range("10.0.0.254-10.0.1.2");
        assert_eq!(across.count(), 5, "a range may cross a network");
        assert_eq!(range("10.0.0.7-7").count(), 1, "one address is a range of one");
    }

    #[test]
    fn a_port_after_the_range_is_not_part_of_it() {
        assert_eq!(range("10.0.0.0/24:8443").to_string(), "10.0.0.0/24");
        assert_eq!(range("10.0.0.5-20:22").count(), 16);
        // And the caller can read that port, however the range was written.
        assert_eq!(split_port("10.0.0.0/24:8443"), ("10.0.0.0/24", Some(8443)));
        assert_eq!(split_port("10.0.0.5-20:22"), ("10.0.0.5-20", Some(22)));
        assert_eq!(split_port("  10.0.0.0/24  "), ("10.0.0.0/24", None));
        assert_eq!(split_port("10.0.0.0/24:0"), ("10.0.0.0/24", None), "0 is not a port");
        assert_eq!(split_port("10.0.0.0/24:99999"), ("10.0.0.0/24", None), "past 65535 is not a port");
        assert_eq!(split_port("fe80::1"), ("fe80::1", None), "not a port, and not a range either");
    }

    #[test]
    fn what_is_not_a_range_is_left_alone() {
        for text in [
            "",
            "box",
            "box.example.test",
            "10.0.0.5",
            "10.0.0.5:22",
            "fe80::1",
            "[fe80::1]:2222",
            "user@10.0.0.5",
            "10.0.0.0/33", // no such prefix
            "10.0.0.0/nonsense",
            "10.0.0.300/24", // not an address
            "10.0.0.20-5",   // backwards
            "10.0.0.5-300",  // not a last part
            "-10.0.0.5",
        ] {
            assert!(Range::parse(text).is_none(), "{text} is not a range");
        }
    }

    #[test]
    fn a_range_too_wide_to_scan_says_so_rather_than_being_walked() {
        assert_eq!(Range::parse("10.0.0.0/16"), Some(Err(TooWide::Addresses(65534))));
        assert_eq!(Range::parse("10.0.0.0/8"), Some(Err(TooWide::Addresses(16777214))));
        // The largest that is allowed, and the first that is not.
        assert!(Range::parse("10.0.0.0/20").expect("a range").is_ok(), "a /20 is 4094 addresses");
        assert!(Range::parse("10.0.0.0/19").expect("a range").is_err());
        assert_eq!(Range::parse("10.0.0.1-10.0.255.255"), Some(Err(TooWide::Addresses(65535))));
    }
}
