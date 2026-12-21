// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Where KeePassXC listens, and the connection to it. KeePassXC opens the socket (a named
//! pipe on Windows) when Browser Integration is on in its settings. Before anything is sent,
//! the other end has to belong to the same user: another user's process could otherwise
//! pose as KeePassXC and learn Ony's association key.

use std::path::PathBuf;

use super::frames::{Channel, Stream};
use super::{Cancelled, Error};

/// The socket's or the pipe's name.
const NAME: &str = "org.keepassxc.KeePassXC.BrowserServer";

/// Where KeePassXC may be listening.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Endpoint {
    /// A Unix socket.
    Socket(PathBuf),
    /// A named pipe, as `\\.\pipe\<name>`.
    Pipe(String),
}

/// Where tests have Ony look instead: a fake KeePassXC.
static INSTEAD: std::sync::Mutex<Option<Vec<Endpoint>>> = std::sync::Mutex::new(None);

/// For tests: look for KeePassXC at `endpoints` instead, or where it is again with `None`.
#[doc(hidden)]
pub fn use_endpoints(endpoints: Option<Vec<Endpoint>>) {
    *INSTEAD.lock().unwrap_or_else(|e| e.into_inner()) = endpoints;
}

/// Where KeePassXC listens on this system, most likely first.
pub fn default_endpoint() -> Vec<Endpoint> {
    if let Some(instead) = INSTEAD.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return instead;
    }
    let mut out = Vec::new();
    #[cfg(target_os = "macos")]
    {
        // A GUI app's TMPDIR is the user's own folder under /var/folders, the same for both.
        let tmp = std::env::var_os("TMPDIR").map(PathBuf::from).unwrap_or_else(darwin_temp_dir);
        out.push(Endpoint::Socket(tmp.join(NAME)));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        // KeePassXC 2.7 puts it under app/ in the runtime folder (for Flatpak's sake), older
        // ones in the folder itself; without XDG_RUNTIME_DIR, Qt's fallback; then the Snap's.
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute());
        let runtime = runtime.unwrap_or_else(|| {
            let user = std::env::var("USER").unwrap_or_default();
            PathBuf::from(format!("/tmp/runtime-{user}"))
        });
        out.push(Endpoint::Socket(runtime.join("app").join("org.keepassxc.KeePassXC").join(NAME)));
        out.push(Endpoint::Socket(runtime.join(NAME)));
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from).filter(|p| p.is_absolute()) {
            out.push(Endpoint::Socket(home.join("snap/keepassxc/common").join(NAME)));
        }
    }
    #[cfg(windows)]
    {
        let user = std::env::var("USERNAME").unwrap_or_default();
        out.push(Endpoint::Pipe(format!(r"\\.\pipe\{NAME}_{user}")));
    }
    out
}

#[cfg(target_os = "macos")]
fn darwin_temp_dir() -> PathBuf {
    let mut buf = vec![0u8; 1024];
    // SAFETY: confstr writes at most buf.len() bytes, NUL-terminated, and returns the length
    // it needed (0 on failure).
    let n = unsafe { libc::confstr(libc::_CS_DARWIN_USER_TEMP_DIR, buf.as_mut_ptr().cast(), buf.len()) };
    if n == 0 || n > buf.len() {
        return PathBuf::from("/tmp");
    }
    buf.truncate(n - 1);
    PathBuf::from(String::from_utf8_lossy(&buf).into_owned())
}

/// Connects to the first endpoint KeePassXC answers on.
pub fn connect(endpoints: &[Endpoint], cancelled: Cancelled) -> Result<Box<dyn Channel + Send>, Error> {
    for endpoint in endpoints {
        if cancelled() {
            return Err(Error::Cancelled);
        }
        match open(endpoint)? {
            Some(channel) => return Ok(channel),
            None => continue,
        }
    }
    Err(Error::NotRunning)
}

impl<T: Channel + ?Sized> Channel for Box<T> {
    fn send(&mut self, frame: &[u8]) -> Result<(), Error> {
        (**self).send(frame)
    }
    fn receive(&mut self, until: std::time::Instant, cancelled: Cancelled) -> Result<Vec<u8>, Error> {
        (**self).receive(until, cancelled)
    }
}

/// The connection, or `None` when nothing listens there.
#[cfg(unix)]
fn open(endpoint: &Endpoint) -> Result<Option<Box<dyn Channel + Send>>, Error> {
    use std::io::ErrorKind;
    use std::os::unix::net::UnixStream;

    let Endpoint::Socket(path) = endpoint else { return Ok(None) };
    let stream = match UnixStream::connect(path) {
        Ok(s) => s,
        // No socket, or one KeePassXC left behind when it quit.
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => return Ok(None),
        Err(e) => return Err(Error::Io(e.to_string())),
    };
    if !same_user(&stream)? {
        return Err(Error::Untrusted);
    }
    let io = |e: std::io::Error| Error::Io(e.to_string());
    let reader = stream.try_clone().map_err(io)?;
    let closer = stream.try_clone().map_err(io)?;
    // Shutting the socket down ends the reader thread's read.
    let stop = Box::new(move |_: &std::thread::JoinHandle<()>| {
        let _ = closer.shutdown(std::net::Shutdown::Both);
    });
    Ok(Some(Box::new(Stream::new(reader, stream, stop))))
}

/// Whether the process at the other end of `stream` runs as this process's user.
#[cfg(unix)]
fn same_user(stream: &std::os::unix::net::UnixStream) -> Result<bool, Error> {
    use std::os::fd::AsRawFd;
    let fd = stream.as_raw_fd();
    #[cfg(any(target_os = "linux", target_os = "android"))]
    let uid = {
        let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        // SAFETY: cred and len are valid for the size passed.
        let r = unsafe {
            libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_PEERCRED, (&mut cred as *mut libc::ucred).cast(), &mut len)
        };
        if r != 0 {
            return Err(Error::Io(std::io::Error::last_os_error().to_string()));
        }
        cred.uid
    };
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    let uid = {
        let (mut uid, mut gid) = (0, 0);
        // SAFETY: both out-parameters are valid.
        if unsafe { libc::getpeereid(fd, &mut uid, &mut gid) } != 0 {
            return Err(Error::Io(std::io::Error::last_os_error().to_string()));
        }
        uid
    };
    // SAFETY: geteuid cannot fail.
    Ok(uid == unsafe { libc::geteuid() })
}

/// The connection, or `None` when nothing listens there.
#[cfg(windows)]
fn open(endpoint: &Endpoint) -> Result<Option<Box<dyn Channel + Send>>, Error> {
    use std::os::windows::io::AsRawHandle;

    let Endpoint::Pipe(name) = endpoint else { return Ok(None) };
    let file = match std::fs::OpenOptions::new().read(true).write(true).open(name) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(Error::Io(e.to_string())),
    };
    if !windows::same_user(file.as_raw_handle())? {
        return Err(Error::Untrusted);
    }
    let reader = file.try_clone().map_err(|e| Error::Io(e.to_string()))?;
    // A read blocked on a pipe ends only when it is cancelled from outside.
    let stop = Box::new(|handle: &std::thread::JoinHandle<()>| {
        use std::os::windows::io::AsRawHandle;
        // SAFETY: the handle is the reader thread's, alive while the JoinHandle is.
        unsafe { windows_sys::Win32::System::IO::CancelSynchronousIo(handle.as_raw_handle()) };
    });
    Ok(Some(Box::new(Stream::new(reader, file, stop))))
}

#[cfg(windows)]
mod windows {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{EqualSid, GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
    use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    use super::Error;

    fn last_error() -> Error {
        Error::Io(std::io::Error::last_os_error().to_string())
    }

    /// The user (its SID) a process runs as, as the token's TOKEN_USER bytes.
    fn user_of(process: HANDLE) -> Result<Vec<u8>, Error> {
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: token is a valid out-parameter; process is a process handle.
        if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
            return Err(last_error());
        }
        let mut needed = 0u32;
        // SAFETY: asking for the size only.
        unsafe { GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut needed) };
        let mut buf = vec![0u8; needed as usize];
        // SAFETY: buf has the size asked for.
        let ok = unsafe { GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), needed, &mut needed) };
        // SAFETY: token was opened above.
        unsafe { CloseHandle(token) };
        if ok == 0 || buf.len() < std::mem::size_of::<TOKEN_USER>() {
            return Err(last_error());
        }
        Ok(buf)
    }

    /// Whether the pipe's server runs as this process's user.
    pub(super) fn same_user(pipe: HANDLE) -> Result<bool, Error> {
        let mut pid = 0u32;
        // SAFETY: pipe is an open pipe handle; pid is a valid out-parameter.
        if unsafe { GetNamedPipeServerProcessId(pipe, &mut pid) } == 0 {
            return Err(last_error());
        }
        // SAFETY: plain call; a null handle is checked.
        let server = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if server.is_null() {
            return Err(last_error());
        }
        let theirs = user_of(server);
        // SAFETY: server was opened above.
        unsafe { CloseHandle(server) };
        let theirs = theirs?;
        // SAFETY: the pseudo-handle needs no closing.
        let ours = user_of(unsafe { GetCurrentProcess() })?;
        // SAFETY: both buffers hold a TOKEN_USER whose SID pointer points into the buffer.
        let same = unsafe {
            let a = &*(theirs.as_ptr() as *const TOKEN_USER);
            let b = &*(ours.as_ptr() as *const TOKEN_USER);
            EqualSid(a.User.Sid, b.User.Sid) != 0
        };
        Ok(same)
    }
}
