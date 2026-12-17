// SPDX-License-Identifier: GPL-2.0-or-later
// Ony. The password matching follows mRemoteNXT's TerminalView.swift (answerPromptIfPresent),
// Copyright (c) 2026 Razvan Cremenescu.

//! Answering ssh's prompts without reading the terminal.
//!
//! ssh is started with `SSH_ASKPASS=<askpass client>` and `SSH_ASKPASS_REQUIRE=force`, so
//! every question it has (a password, a key's passphrase, a host key to confirm, a one-time
//! code) runs the client with the prompt as its argument. The client passes the prompt to the
//! app over a socket only this user can open, with a token from its environment, and prints
//! the answer. mRemoteNXT watched the terminal for "assword:" instead; this sees each prompt
//! whole, and cannot be fooled by text a server prints.
//!
//! The wire format, one exchange per connection, every field a line:
//! request  `ONY-ASKPASS 1`, the token, the prompt in base64;
//! response `OK <answer in base64>` or `NO`.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;

pub const ENV_SOCKET: &str = "ONY_ASKPASS_SOCKET";
pub const ENV_TOKEN: &str = "ONY_ASKPASS_TOKEN";
const MAGIC: &str = "ONY-ASKPASS 1";
const MAX_LINE: u64 = 64 * 1024;

/// What ssh is asking for, from the prompt's wording (OpenSSH's, which has been stable for
/// many years; anything else is [`Prompt::Other`] and goes to the person).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Prompt {
    /// `user@host's password:` or a bare `Password:`.
    Password { text: String },
    /// `Enter passphrase for key '/path':` (or `for /path:`).
    Passphrase { key: String },
    /// `Are you sure you want to continue connecting (yes/no/[fingerprint])?` and the like.
    Confirm { text: String },
    /// A question the server wrote (keyboard-interactive: a password through PAM, a one-time
    /// code), which ssh labels `(user@host) ` with the machine that asked. Its wording is the
    /// server's, so it is never read as ssh's own: a server could write "Enter passphrase for
    /// key '~/.ssh/id_ed25519':" or "me@jump's password:" to be handed a secret meant for
    /// something else. Only `host` says who asks.
    Server { user: String, host: String, text: String },
    /// Anything else: questions ssh itself asks that Ony does not answer (a security key's
    /// PIN), and, from an ssh older than 8.4, keyboard-interactive questions without a label.
    Other { text: String },
}

pub fn classify(prompt: &str) -> Prompt {
    let text = prompt.trim().to_owned();
    if let Some((user, host, rest)) = server_label(&text) {
        return Prompt::Server { user, host, text: rest };
    }
    let lower = text.to_lowercase();
    if lower.contains("passphrase") {
        let key = between(&text, "'", "'")
            .or_else(|| text.split_once(" for ").map(|(_, r)| r.trim_end_matches(':').trim().to_owned()))
            .unwrap_or_default();
        return Prompt::Passphrase { key };
    }
    if lower.contains("(yes/no") || lower.ends_with('?') {
        return Prompt::Confirm { text };
    }
    // Both "Password:" and "password:" end in the colon, which is what makes it a prompt
    // rather than a sentence mentioning one.
    if lower.contains("password") && lower.ends_with(':') {
        return Prompt::Password { text };
    }
    Prompt::Other { text }
}

/// The `(user@host) ` OpenSSH 8.4 and later put before every keyboard-interactive prompt
/// (sshconnect2.c, `input_userauth_info_req`), and the prompt after it. ssh's own prompts
/// never start with a parenthesis.
fn server_label(text: &str) -> Option<(String, String, String)> {
    let inner = text.strip_prefix('(')?;
    let (label, rest) = inner.split_once(") ")?;
    let (user, host) = label.rsplit_once('@')?;
    if host.is_empty() || label.contains(char::is_whitespace) {
        return None;
    }
    Some((user.to_owned(), host.to_owned(), rest.trim().to_owned()))
}

/// Whether the ssh that `ssh -V` describes labels the server's prompts (OpenSSH 8.4 and
/// later, Windows' port included): `OpenSSH_10.3p1, LibreSSL 3.3.6`,
/// `OpenSSH_for_Windows_9.5p1, LibreSSL 3.8.2`. Unknown wording counts as no.
pub fn labels_server_prompts(version: &str) -> bool {
    let Some(at) = version.find("OpenSSH_") else { return false };
    let rest = &version[at + "OpenSSH_".len()..];
    let rest = rest.strip_prefix("for_Windows_").unwrap_or(rest);
    let number: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let mut parts = number.split('.').map(|n| n.parse::<u32>().ok());
    match (parts.next().flatten(), parts.next().flatten()) {
        (Some(major), Some(minor)) => (major, minor) >= (8, 4),
        _ => false,
    }
}

/// [`labels_server_prompts`] for the ssh at `ssh`, from what `ssh -V` prints (on stderr).
pub fn ssh_labels_server_prompts(ssh: &Path) -> bool {
    let mut command = std::process::Command::new(ssh);
    command.arg("-V").stdin(std::process::Stdio::null());
    crate::exec::without_window(&mut command).output().is_ok_and(|o| {
        labels_server_prompts(&format!("{}{}", String::from_utf8_lossy(&o.stderr), String::from_utf8_lossy(&o.stdout)))
    })
}

fn between(s: &str, open: &str, close: &str) -> Option<String> {
    let start = s.find(open)? + open.len();
    let end = s[start..].find(close)? + start;
    Some(s[start..end].to_owned())
}

/// The passwords one connection attempt still owes, in the order ssh will ask for them: the
/// jump hosts as it dials them, then the target.
#[derive(Debug, Default)]
pub struct PasswordQueue {
    pending: Vec<(String, String)>,
    answered: Vec<String>,
}

impl PasswordQueue {
    /// Entries without a password are dropped: a machine that logs on with a key never asks,
    /// and an empty slot would answer the next machine's prompt with nothing.
    pub fn new(answers: Vec<(String, String)>) -> PasswordQueue {
        PasswordQueue { pending: answers.into_iter().filter(|(_, p)| !p.is_empty()).collect(), answered: Vec::new() }
    }

    /// The stored password for this prompt of ssh's own (`user@host's password:`), or `None`
    /// when the person should be asked.
    pub fn answer(&mut self, prompt: &str) -> Option<String> {
        // OpenSSH writes "user@host's password:", so the prompt names the machine. It is
        // compared whole: mRemoteNXT looked for the host anywhere in the prompt, so `db` also
        // matched a prompt for `db2`, and a one-letter host matched almost anything.
        self.take(prompt_host(prompt), true)
    }

    /// As [`answer`](Self::answer), but a prompt that names no machine is not answered. With
    /// an ssh that labels the server's questions, ssh's own password prompt always names one,
    /// so a bare `Password:` can only be a server's.
    pub fn answer_named(&mut self, prompt: &str) -> Option<String> {
        match prompt_host(prompt) {
            Some(host) => self.take(Some(host), false),
            None => {
                self.pending.clear();
                None
            }
        }
    }

    /// The stored password for a password question from the server `host` (its label, see
    /// [`Prompt::Server`]): only that machine's, never the only one owed.
    pub fn answer_server(&mut self, host: &str) -> Option<String> {
        self.take(Some(host), false)
    }

    fn take(&mut self, named: Option<&str>, bare_allowed: bool) -> Option<String> {
        let same = |h: &str| named.is_some_and(|n| n.eq_ignore_ascii_case(h));
        // A wrong password makes ssh ask the same machine again. Answering from the queue
        // would give one server's password to another, so the person answers instead.
        if self.answered.iter().any(|h| same(h)) {
            self.pending.clear();
            return None;
        }
        // A bare "Password:" is answered only when exactly one password is owed and none was
        // given yet: a direct connection, where it cannot be for another machine.
        let index = match self.pending.iter().position(|(h, _)| !h.is_empty() && same(h)) {
            Some(i) => i,
            None if bare_allowed && named.is_none() && self.answered.is_empty() && self.pending.len() == 1 => 0,
            None => {
                self.pending.clear();
                return None;
            }
        };
        let (host, password) = self.pending[index].clone();
        // Everything before the match is a hop ssh got past without asking.
        self.pending.drain(..=index);
        if !host.is_empty() {
            self.answered.push(host);
        }
        Some(password)
    }
}

/// The host in OpenSSH's `user@host's password:`, or `None` for a prompt that names none.
pub fn prompt_host(prompt: &str) -> Option<&str> {
    let before = &prompt[..prompt.rfind("'s password")?];
    let host = before.rsplit_once('@').map_or(before, |(_, h)| h).trim();
    (!host.is_empty()).then_some(host)
}

/// Decides the answer to one prompt; `None` refuses it, which makes ssh give up on that way
/// of logging on. Called on the broker's thread: an app asks its interface and waits.
pub type Handler = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

#[derive(Debug, thiserror::Error)]
pub enum AskpassError {
    #[error("askpass: {0}")]
    Io(#[from] std::io::Error),
    #[error("askpass: the socket path is too long for this system: {0}")]
    PathTooLong(PathBuf),
    #[error("askpass: not available on this system yet")]
    Unsupported,
    #[error("askpass: {ENV_SOCKET} or {ENV_TOKEN} is not set")]
    NotConfigured,
    #[error("askpass: the app refused the prompt")]
    Refused,
    #[error("askpass: the app sent something that is not an answer")]
    Protocol,
}

/// One session's listener. Dropping it stops listening and removes the socket.
pub struct Broker {
    socket: PathBuf,
    token: String,
    #[cfg(any(unix, windows))]
    stop: Arc<std::sync::atomic::AtomicBool>,
    #[cfg(any(unix, windows))]
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Broker {
    /// Listens in `dir`, which is created readable only by this user.
    #[cfg(unix)]
    pub fn start(dir: &Path, handler: Handler) -> Result<Broker, AskpassError> {
        use std::os::unix::fs::PermissionsExt;
        use std::os::unix::net::UnixListener;
        use std::sync::atomic::{AtomicBool, Ordering};

        std::fs::create_dir_all(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        let token = random_hex(32)?;
        let socket = dir.join(format!("ask-{}.sock", random_hex(6)?));
        // sun_path is 104 bytes on macOS and the BSDs, 108 on Linux.
        if socket.as_os_str().len() >= 104 {
            return Err(AskpassError::PathTooLong(socket));
        }
        let listener = UnixListener::bind(&socket)?;
        std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;

        let stop = Arc::new(AtomicBool::new(false));
        let (stop2, token2) = (stop.clone(), token.clone());
        let thread = std::thread::spawn(move || {
            while !stop2.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                        let _ = serve(stream, &token2, &handler);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Broker { socket, token, stop, thread: Some(thread) })
    }

    /// Listens on a named pipe with a random name that only this user can open: its DACL
    /// holds the user's SID alone, and clients on other machines are refused. `dir` is not
    /// used, because pipes have a namespace of their own; the pipe's name is what ssh is given
    /// in place of a socket path.
    #[cfg(windows)]
    pub fn start(_dir: &Path, handler: Handler) -> Result<Broker, AskpassError> {
        use std::sync::atomic::{AtomicBool, Ordering};

        let token = random_hex(32)?;
        let socket = PathBuf::from(format!(r"\\.\pipe\ony-askpass-{}", random_hex(16)?));
        let mut listening = pipe::create(&socket, true)?;

        let stop = Arc::new(AtomicBool::new(false));
        let (stop2, token2, name) = (stop.clone(), token.clone(), socket.clone());
        let thread = std::thread::spawn(move || loop {
            if pipe::accept(&listening).is_err() {
                break;
            }
            // The next instance exists before this one is served, so the name is never free
            // for another process to take, and Drop always has an instance to wake.
            let Ok(next) = pipe::create(&name, false) else { break };
            let client = std::mem::replace(&mut listening, next);
            if stop2.load(Ordering::SeqCst) {
                break;
            }
            let _ = serve(std::fs::File::from(client), &token2, &handler);
        });
        Ok(Broker { socket, token, stop, thread: Some(thread) })
    }

    #[cfg(not(any(unix, windows)))]
    pub fn start(_dir: &Path, _handler: Handler) -> Result<Broker, AskpassError> {
        Err(AskpassError::Unsupported)
    }

    /// The environment ssh is started with. `client` is the askpass program: Ony's own
    /// executable run in askpass mode.
    pub fn env(&self, client: &Path) -> Vec<(String, String)> {
        vec![
            ("SSH_ASKPASS".into(), client.display().to_string()),
            ("SSH_ASKPASS_REQUIRE".into(), "force".into()),
            (ENV_SOCKET.into(), self.socket.display().to_string()),
            (ENV_TOKEN.into(), self.token.clone()),
        ]
    }

    pub fn socket(&self) -> &Path {
        &self.socket
    }
}

impl Drop for Broker {
    /// Stops listening without waiting for the thread. It may be inside the handler, waiting
    /// for the person to answer a prompt in the window that is closing now: waiting for it
    /// here hung the application. It ends by itself once that prompt is answered or refused
    /// (its reply channel is dropped with the window), and takes no new prompt after this.
    fn drop(&mut self) {
        #[cfg(any(unix, windows))]
        {
            self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
            // A thread waiting for a client is woken by one, sees `stop` and ends.
            #[cfg(windows)]
            let _ = connect(self.socket.as_os_str());
            drop(self.thread.take());
        }
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.socket);
    }
}

/// One exchange. A wrong token gets `NO` and nothing else.
fn serve<S: Read + Write>(stream: S, token: &str, handler: &Handler) -> Result<(), AskpassError> {
    let mut reader = BufReader::new(stream);
    let magic = read_line(&mut reader)?;
    let given = read_line(&mut reader)?;
    let prompt = read_line(&mut reader)?;
    let answer = if magic == MAGIC && constant_time_eq(given.as_bytes(), token.as_bytes()) {
        B64.decode(prompt).ok().and_then(|p| String::from_utf8(p).ok()).and_then(|p| handler(&p))
    } else {
        None
    };
    let reply = match answer {
        Some(a) => format!("OK {}\n", B64.encode(a)),
        None => "NO\n".to_owned(),
    };
    let mut stream = reader.into_inner();
    stream.write_all(reply.as_bytes())?;
    stream.flush()?;
    Ok(())
}

fn read_line<R: BufRead>(r: &mut R) -> Result<String, AskpassError> {
    let mut line = String::new();
    r.take(MAX_LINE).read_line(&mut line)?;
    if !line.ends_with('\n') {
        return Err(AskpassError::Protocol);
    }
    Ok(line.trim_end_matches(['\n', '\r']).to_owned())
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn random_hex(bytes: usize) -> Result<String, AskpassError> {
    let mut buf = vec![0u8; bytes];
    getrandom::getrandom(&mut buf).map_err(|e| AskpassError::Io(std::io::Error::other(e.to_string())))?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

/// The askpass client: what Ony's executable does when ssh runs it. Asks the app named in the
/// environment and returns the answer, which the caller prints on stdout.
pub fn ask(prompt: &str) -> Result<String, AskpassError> {
    let socket = std::env::var_os(ENV_SOCKET).ok_or(AskpassError::NotConfigured)?;
    let token = std::env::var(ENV_TOKEN).map_err(|_| AskpassError::NotConfigured)?;
    let mut stream = connect(&socket)?;
    stream.write_all(format!("{MAGIC}\n{token}\n{}\n", B64.encode(prompt)).as_bytes())?;
    stream.flush()?;
    let mut reader = BufReader::new(stream);
    let reply = read_line(&mut reader)?;
    match reply.strip_prefix("OK ") {
        Some(b) => {
            let bytes = B64.decode(b).map_err(|_| AskpassError::Protocol)?;
            String::from_utf8(bytes).map_err(|_| AskpassError::Protocol)
        }
        None if reply == "NO" => Err(AskpassError::Refused),
        None => Err(AskpassError::Protocol),
    }
}

#[cfg(unix)]
fn connect(socket: &std::ffi::OsStr) -> std::io::Result<std::os::unix::net::UnixStream> {
    std::os::unix::net::UnixStream::connect(socket)
}

/// Opens the broker's pipe. Every instance is busy for the moment between one client being
/// taken and the next instance being made, so a busy pipe is tried again for a while. The
/// broker may learn who the client is but cannot act as it (SECURITY_IDENTIFICATION).
#[cfg(windows)]
fn connect(socket: &std::ffi::OsStr) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::ERROR_PIPE_BUSY;
    use windows_sys::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION;
    let start = Instant::now();
    loop {
        let opened =
            std::fs::OpenOptions::new().read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION).open(socket);
        match opened {
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) && start.elapsed() < Duration::from_secs(5) => {
                std::thread::sleep(Duration::from_millis(10));
            }
            r => return r,
        }
    }
}

#[cfg(not(any(unix, windows)))]
fn connect(_socket: &std::ffi::OsStr) -> std::io::Result<std::fs::File> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// The named pipe the broker listens on, on Windows.
#[cfg(windows)]
mod pipe {
    use std::ffi::OsStr;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::path::Path;
    use std::ptr::null_mut;

    use windows_sys::Win32::Foundation::{
        GetLastError, LocalFree, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
        PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    fn wide(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(Some(0)).collect()
    }

    /// The security descriptor, in SDDL, that lets in this process's user alone: full
    /// access for the user's SID, and nothing inherited.
    fn this_user_only() -> io::Result<String> {
        // SAFETY: each call gets a buffer of the size it asked for; the token handle is owned
        // and closed, and the string ConvertSidToStringSidW allocates is freed.
        unsafe {
            let mut token: HANDLE = null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return Err(io::Error::last_os_error());
            }
            let token = OwnedHandle::from_raw_handle(token);
            let mut len = 0u32;
            GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut len);
            // u64s, so that the TOKEN_USER at the start is aligned.
            let mut buf = vec![0u64; (len as usize).div_ceil(8)];
            if GetTokenInformation(token.as_raw_handle(), TokenUser, buf.as_mut_ptr().cast(), len, &mut len) == 0 {
                return Err(io::Error::last_os_error());
            }
            let user = &*(buf.as_ptr() as *const TOKEN_USER);
            let mut sid = null_mut();
            if ConvertSidToStringSidW(user.User.Sid, &mut sid) == 0 {
                return Err(io::Error::last_os_error());
            }
            let n = (0..).take_while(|&i| *sid.add(i) != 0).count();
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(sid, n));
            LocalFree(sid.cast());
            Ok(format!("D:P(A;;GA;;;{text})"))
        }
    }

    /// One instance of the pipe `name`. `first` fails if the name is taken already, so the
    /// broker never listens on a pipe somebody else made.
    pub fn create(name: &Path, first: bool) -> io::Result<OwnedHandle> {
        let sddl = wide(OsStr::new(&this_user_only()?));
        let name = wide(name.as_os_str());
        // SAFETY: the strings are NUL-terminated and outlive the calls; the security
        // descriptor is freed once the pipe has been made with it.
        unsafe {
            let mut sd: PSECURITY_DESCRIPTOR = null_mut();
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut sd, null_mut())
                == 0
            {
                return Err(io::Error::last_os_error());
            }
            let attributes = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd,
                bInheritHandle: 0,
            };
            let open = PIPE_ACCESS_DUPLEX | if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 };
            let mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
            let handle =
                CreateNamedPipeW(name.as_ptr(), open, mode, PIPE_UNLIMITED_INSTANCES, 4096, 4096, 0, &attributes);
            let error = io::Error::last_os_error();
            LocalFree(sd);
            if handle == INVALID_HANDLE_VALUE {
                return Err(error);
            }
            Ok(OwnedHandle::from_raw_handle(handle))
        }
    }

    /// Waits for a client. One that came, or came and went, before the wait counts as come.
    pub fn accept(pipe: &OwnedHandle) -> io::Result<()> {
        // SAFETY: a pipe handle made by `create`, and no OVERLAPPED, so the call blocks.
        if unsafe { ConnectNamedPipe(pipe.as_raw_handle(), null_mut()) } != 0 {
            return Ok(());
        }
        match unsafe { GetLastError() } {
            ERROR_PIPE_CONNECTED | ERROR_NO_DATA => Ok(()),
            e => Err(io::Error::from_raw_os_error(e as i32)),
        }
    }
}

/// The `main` of askpass mode: exit status 0 with the answer on stdout, or 1, which ssh takes
/// as cancelled.
pub fn client_main(args: &[String]) -> i32 {
    let prompt = args.get(1).map(String::as_str).unwrap_or("");
    match ask(prompt) {
        Ok(answer) => {
            println!("{answer}");
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

#[cfg(all(test, any(unix, windows)))]
mod tests {
    use super::*;
    use std::sync::{mpsc, Mutex};
    use std::time::{Duration, Instant};

    /// A prompt still waiting for its answer when the session goes (a window closed with the
    /// password box open) must not hold up dropping the broker.
    #[test]
    fn dropping_the_broker_does_not_wait_for_an_unanswered_prompt() {
        let dir = std::env::temp_dir().join(format!("ony-ask-{}", std::process::id()));
        let (asked_tx, asked_rx) = mpsc::channel::<()>();
        let (answer_tx, answer_rx) = mpsc::channel::<Option<String>>();
        let answer_rx = Mutex::new(answer_rx);
        let asked_tx = Mutex::new(asked_tx);
        let handler: Handler = Arc::new(move |_| {
            let _ = asked_tx.lock().unwrap().send(());
            answer_rx.lock().unwrap().recv().ok().flatten()
        });
        let broker = Broker::start(&dir, handler).unwrap();
        let env: std::collections::HashMap<_, _> = broker.env(Path::new("ony")).into_iter().collect();
        let mut client = connect(std::ffi::OsStr::new(&env[ENV_SOCKET])).unwrap();
        write!(client, "{MAGIC}\n{}\n{}\n", env[ENV_TOKEN], B64.encode("Password:")).unwrap();
        asked_rx.recv_timeout(Duration::from_secs(5)).expect("the handler was asked");

        let started = Instant::now();
        drop(broker);
        assert!(started.elapsed() < Duration::from_secs(1), "dropping waited for the prompt");
        drop(answer_tx); // the window's reply channel goes: the prompt is refused
        let _ = std::fs::remove_dir_all(&dir);
    }
}
