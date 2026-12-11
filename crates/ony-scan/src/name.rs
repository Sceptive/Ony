// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The name an address has, asked of the system the way every other program asks: the
//! resolver's reverse lookup (`getnameinfo`), which answers from DNS, from the hosts file,
//! and from whatever else the machine is set up to use — mDNS and NetBIOS among them, on a
//! system whose resolver knows about them.
//!
//! Only an address that answered is looked up, so a scan makes a handful of these and not
//! one per address. There is no timeout to give: `getnameinfo` takes as long as the
//! resolver does, which is why it is called on the scan's own threads and not the
//! interface's.

use std::net::Ipv4Addr;

/// The name of `address`, or None when it has none, the resolver cannot say, or the answer
/// is only the address written out again.
pub fn reverse(address: Ipv4Addr) -> Option<String> {
    let name = imp::reverse(address)?;
    let name = name.trim().trim_end_matches('.').to_owned();
    // A resolver that cannot say may hand back the address itself; that is not a name.
    (!name.is_empty() && name != address.to_string()).then_some(name)
}

#[cfg(unix)]
mod imp {
    use std::net::Ipv4Addr;

    pub fn reverse(address: Ipv4Addr) -> Option<String> {
        // SAFETY: a zeroed sockaddr_in filled in as the call takes it, and a buffer of its
        // own length. NI_NAMEREQD asks for an error rather than the address as a string.
        unsafe {
            let mut sa: libc::sockaddr_in = std::mem::zeroed();
            sa.sin_family = libc::AF_INET as libc::sa_family_t;
            sa.sin_addr.s_addr = u32::from_ne_bytes(address.octets());
            let mut host = [0 as libc::c_char; libc::NI_MAXHOST as usize];
            let ok = libc::getnameinfo(
                std::ptr::from_ref(&sa).cast(),
                std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
                host.as_mut_ptr(),
                host.len() as libc::socklen_t,
                std::ptr::null_mut(),
                0,
                libc::NI_NAMEREQD,
            );
            (ok == 0).then(|| std::ffi::CStr::from_ptr(host.as_ptr()).to_string_lossy().into_owned())
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::net::Ipv4Addr;

    use windows_sys::Win32::Networking::WinSock::{getnameinfo, AF_INET, NI_MAXHOST, NI_NAMEREQD, SOCKADDR_IN};

    pub fn reverse(address: Ipv4Addr) -> Option<String> {
        // SAFETY: as the Unix call above, with Winsock's own names for the same things.
        unsafe {
            let mut sa: SOCKADDR_IN = std::mem::zeroed();
            sa.sin_family = AF_INET;
            sa.sin_addr.S_un.S_addr = u32::from_ne_bytes(address.octets());
            let mut host = [0u8; NI_MAXHOST as usize];
            let ok = getnameinfo(
                std::ptr::from_ref(&sa).cast(),
                std::mem::size_of::<SOCKADDR_IN>() as i32,
                host.as_mut_ptr(),
                NI_MAXHOST,
                std::ptr::null_mut(),
                0,
                NI_NAMEREQD as i32,
            );
            if ok != 0 {
                return None;
            }
            let end = host.iter().position(|b| *b == 0).unwrap_or(host.len());
            Some(String::from_utf8_lossy(&host[..end]).into_owned())
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod imp {
    use std::net::Ipv4Addr;

    pub fn reverse(_address: Ipv4Addr) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loopback_is_named_or_not_but_never_its_own_address() {
        // Nearly every machine calls 127.0.0.1 localhost in its hosts file, but a test may
        // well run somewhere that does not, so what is checked is the shape of the answer.
        let name = reverse(Ipv4Addr::LOCALHOST);
        assert!(
            name.as_deref().is_none_or(|n| !n.is_empty() && n != "127.0.0.1" && !n.ends_with('.')),
            "{name:?} is not a name"
        );
    }

    #[test]
    fn an_address_of_the_documentation_range_has_no_name_here() {
        // 192.0.2.0/24 is TEST-NET-1: reserved for documentation, so no resolver has a
        // name for it. The lookup stays local or fails; either way it is not a name.
        assert_eq!(reverse(Ipv4Addr::new(192, 0, 2, 123)), None);
    }
}
