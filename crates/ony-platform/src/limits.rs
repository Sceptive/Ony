// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! How many files the process may have open.
//!
//! macOS starts an app from the Finder, and a shell in Terminal, with a soft limit of 256. Ony
//! itself holds about 95 (pipes, sockets, fonts) before any tab, and an RDP session about 37
//! (its socket and WinPR's event pipes), so the fifth RDP tab could not connect
//! ("CreateEvent failed!"). The soft limit can be raised up to the hard one without asking
//! anyone, so Ony raises it as it starts; what it starts, such as the shells in its terminal
//! tabs, has the same limit.

/// The soft limit Ony asks for: macOS's `OPEN_MAX`, which is also the most macOS takes when the
/// hard limit is unlimited.
#[cfg(unix)]
pub const OPEN_FILES: u64 = 10240;

#[cfg(unix)]
mod sys {
    use std::ffi::c_int;

    /// `struct rlimit`: two `rlim_t`, 64-bit on macOS and on 64-bit Linux.
    #[repr(C)]
    pub struct Rlimit {
        pub cur: u64,
        pub max: u64,
    }

    extern "C" {
        pub fn getrlimit(resource: c_int, rlim: *mut Rlimit) -> c_int;
        pub fn setrlimit(resource: c_int, rlim: *const Rlimit) -> c_int;
    }

    #[cfg(target_os = "linux")]
    pub const RLIMIT_NOFILE: c_int = 7;
    #[cfg(not(target_os = "linux"))]
    pub const RLIMIT_NOFILE: c_int = 8;
}

/// The soft and hard limits on open files, or None when they cannot be read.
#[cfg(unix)]
pub fn open_file_limits() -> Option<(u64, u64)> {
    let mut limit = sys::Rlimit { cur: 0, max: 0 };
    // SAFETY: getrlimit writes one rlimit through the pointer.
    (unsafe { sys::getrlimit(sys::RLIMIT_NOFILE, &mut limit) } == 0).then_some((limit.cur, limit.max))
}

/// Raises the soft limit on open files to [`OPEN_FILES`], or to the hard limit when that is
/// lower; never lowers it. The soft limit after, when it could be read.
#[cfg(unix)]
pub fn raise_open_file_limit() -> Option<u64> {
    let (cur, max) = open_file_limits()?;
    if cur < OPEN_FILES {
        let limit = sys::Rlimit { cur: OPEN_FILES.min(max), max };
        // SAFETY: setrlimit reads one rlimit through the pointer.
        unsafe { sys::setrlimit(sys::RLIMIT_NOFILE, &limit) };
    }
    open_file_limits().map(|(cur, _)| cur)
}

/// Windows limits neither sockets nor pipes this way.
#[cfg(not(unix))]
pub fn raise_open_file_limit() -> Option<u64> {
    None
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// From macOS's 256 up to OPEN_FILES (or the hard limit), and a higher limit left as it is.
    #[test]
    fn the_soft_limit_is_raised_and_never_lowered() {
        let (before, max) = open_file_limits().expect("the limits");
        let low = sys::Rlimit { cur: 256.min(max), max };
        // SAFETY: as in raise_open_file_limit; lowering the soft limit needs no rights.
        assert_eq!(unsafe { sys::setrlimit(sys::RLIMIT_NOFILE, &low) }, 0, "the soft limit was not lowered");
        assert_eq!(raise_open_file_limit(), Some(OPEN_FILES.min(max)));

        let high = sys::Rlimit { cur: before.max(OPEN_FILES).min(max), max };
        // SAFETY: as above, back to where the process was, or higher.
        unsafe { sys::setrlimit(sys::RLIMIT_NOFILE, &high) };
        let set = open_file_limits().expect("the limits").0;
        assert_eq!(raise_open_file_limit(), Some(set), "a limit above OPEN_FILES was changed");
    }
}
