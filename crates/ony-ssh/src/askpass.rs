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
    /// Keyboard-interactive questions: one-time codes and other server prompts.
    Other { text: String },
}

pub fn classify(prompt: &str) -> Prompt {
    let text = prompt.trim().to_owned();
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

    /// The stored password for this prompt, or `None` when the person should be asked.
    pub fn answer(&mut self, prompt: &str) -> Option<String> {
        // OpenSSH writes "user@host's password:", so the prompt names the machine. It is
        // compared whole: mRemoteNXT looked for the host anywhere in the prompt, so `db` also
        // matched a prompt for `db2`, and a one-letter host matched almost anything.
        let named = prompt_host(prompt);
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
            None if named.is_none() && self.answered.is_empty() && self.pending.len() == 1 => 0,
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
    #[cfg(unix)]
    stop: Arc<std::sync::atomic::AtomicBool>,
    #[cfg(unix)]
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

    /// Windows needs a named pipe with an ACL; until then the app falls back to answering
    /// on the terminal.
    #[cfg(not(unix))]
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
        #[cfg(unix)]
        {
            self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            drop(self.thread.take());
        }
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
#[cfg(unix)]
pub fn ask(prompt: &str) -> Result<String, AskpassError> {
    use std::os::unix::net::UnixStream;
    let socket = std::env::var_os(ENV_SOCKET).ok_or(AskpassError::NotConfigured)?;
    let token = std::env::var(ENV_TOKEN).map_err(|_| AskpassError::NotConfigured)?;
    let mut stream = UnixStream::connect(socket)?;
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

#[cfg(not(unix))]
pub fn ask(_prompt: &str) -> Result<String, AskpassError> {
    Err(AskpassError::Unsupported)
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;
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
        let mut client = UnixStream::connect(&env[ENV_SOCKET]).unwrap();
        write!(client, "{MAGIC}\n{}\n{}\n", env[ENV_TOKEN], B64.encode("Password:")).unwrap();
        asked_rx.recv_timeout(Duration::from_secs(5)).expect("the handler was asked");

        let started = Instant::now();
        drop(broker);
        assert!(started.elapsed() < Duration::from_secs(1), "dropping waited for the prompt");
        drop(answer_tx); // the window's reply channel goes: the prompt is refused
        let _ = std::fs::remove_dir_all(&dir);
    }
}
