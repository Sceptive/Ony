// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! One SFTP connection: an `ssh` process, and the requests under way on it.
//!
//! Requests carry an id and may be answered in any order, so any number of threads can ask at
//! once, and a transfer can have many blocks under way. One thread reads the answers and
//! hands each to whoever asked. When the connection ends, everyone waiting is told.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ony_ssh::command::Launch;

use crate::protocol::{self as p, Body, Fields, Reply};
use crate::{Error, Result};

/// How much of what ssh says is kept: enough for its longest warning, not for a server that
/// never stops.
const MAX_SAID: usize = 64 * 1024;

/// A lock that a panic elsewhere does not take away from everyone else.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What ssh wrote to its error output.
#[derive(Clone, Default)]
struct Said(Arc<Mutex<String>>);

impl Said {
    fn collect(&self, mut from: impl Read + Send + 'static) {
        let said = self.0.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            // Read on past the limit, so ssh is never held up by a full pipe.
            while let Ok(n @ 1..) = from.read(&mut buf) {
                let mut s = lock(&said);
                if s.len() < MAX_SAID {
                    s.push_str(&String::from_utf8_lossy(&buf[..n]));
                }
            }
        });
    }

    fn all(&self) -> String {
        lock(&self.0).clone()
    }

    fn last_words(&self) -> String {
        ony_ssh::tunnel::last_words(&self.all()).unwrap_or_default()
    }
}

type Process = Arc<Mutex<Option<Child>>>;

fn stop(process: &Process) {
    if let Some(mut child) = lock(process).take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// Stops an ssh from another thread than the one waiting for it: the tab was closed while
/// ssh was still logging on, or Cancel was pressed.
#[derive(Clone)]
pub struct Canceller(Process);

impl Canceller {
    pub fn cancel(&self) {
        stop(&self.0);
    }
}

/// An ssh that has been started and has not logged on yet. Dropping it stops ssh.
pub struct Starting {
    process: Process,
    said: Said,
    input: Option<Box<dyn Write + Send>>,
    output: Option<Box<dyn Read + Send>>,
}

impl Starting {
    /// Starts `launch` (from `ony_ssh::command::sftp_subsystem`, its files written) with `env`
    /// added: the askpass broker's, since there is no terminal for ssh to ask in.
    pub fn spawn(launch: &Launch, env: &[(String, String)]) -> Result<Starting> {
        let mut command = Command::new(&launch.program);
        command.args(&launch.args);
        command.envs(launch.env.iter().chain(env).map(|(k, v)| (k, v)));
        Starting::from_command(command)
    }

    /// Any program that speaks SFTP on its standard input and output.
    pub fn from_command(mut command: Command) -> Result<Starting> {
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = ony_ssh::exec::without_window(&mut command).spawn()?;
        let said = Said::default();
        if let Some(e) = child.stderr.take() {
            said.collect(e);
        }
        let input = child.stdin.take().map(|i| Box::new(i) as Box<dyn Write + Send>);
        let output = child.stdout.take().map(|o| Box::new(o) as Box<dyn Read + Send>);
        Ok(Starting { process: Arc::new(Mutex::new(Some(child))), said, input, output })
    }

    pub fn canceller(&self) -> Canceller {
        Canceller(self.process.clone())
    }

    /// Everything ssh has said so far, for `ony_ssh::host_keys::changed`.
    pub fn said(&self) -> String {
        self.said.all()
    }

    /// Waits for the server's greeting, for as long as the person takes to answer ssh's
    /// questions; a [`Canceller`] ends the wait.
    pub fn finish(&mut self) -> Result<Session> {
        let (Some(input), Some(output)) = (self.input.take(), self.output.take()) else {
            return Err(Error::Protocol("the session was already started"));
        };
        // The session has the process from here on, also when the greeting fails.
        let process = std::mem::take(&mut self.process);
        Session::greet(output, input, process, self.said.clone())
    }
}

impl Drop for Starting {
    fn drop(&mut self) {
        stop(&self.process);
    }
}

/// Who waits for which answer; None once the connection has ended.
type Waiting = Arc<Mutex<Option<HashMap<u32, Sender<Reply>>>>>;

pub struct Session {
    input: Mutex<Option<Box<dyn Write + Send>>>,
    waiting: Waiting,
    next: AtomicU32,
    extensions: HashSet<Vec<u8>>,
    process: Process,
    said: Said,
    /// Why the connection ended, when the server broke the protocol rather than hung up.
    broke: Arc<Mutex<Option<&'static str>>>,
}

/// An answer that has not come yet.
pub struct Pending {
    answer: Receiver<Reply>,
}

impl Session {
    /// A session over any pair of streams: tests, with a server in this process.
    pub fn over(output: impl Read + Send + 'static, input: impl Write + Send + 'static) -> Result<Session> {
        Session::greet(Box::new(output), Box::new(input), Process::default(), Said::default())
    }

    fn greet(
        mut output: Box<dyn Read + Send>,
        mut input: Box<dyn Write + Send>,
        process: Process,
        said: Said,
    ) -> Result<Session> {
        let greeting = input
            .write_all(&Body::bare(p::INIT).u32(p::VERSION).packet())
            .and_then(|()| input.flush())
            .map_err(Error::from)
            .and_then(|()| first_message(&mut output));
        let extensions = match greeting {
            Ok(e) => e,
            Err(e) => {
                let hung_up = matches!(e, Error::Ended(_) | Error::Io(_));
                if hung_up {
                    // Give the collector a moment to take ssh's last words.
                    std::thread::sleep(Duration::from_millis(100));
                }
                stop(&process);
                return Err(if hung_up { Error::Ended(said.last_words()) } else { e });
            }
        };
        let waiting: Waiting = Arc::new(Mutex::new(Some(HashMap::new())));
        let broke = Arc::new(Mutex::new(None));
        let (waiting2, broke2, process2) = (waiting.clone(), broke.clone(), process.clone());
        std::thread::spawn(move || {
            if let Err(Error::Protocol(why)) = answers(&mut output, &waiting2) {
                *lock(&broke2) = Some(why);
            }
            if lock(&process2).is_some() {
                // A moment for ssh's last words, which come by another pipe.
                std::thread::sleep(Duration::from_millis(100));
            }
            // Dropping the senders wakes everyone who waits; None refuses new requests.
            lock(&waiting2).take();
            stop(&process2);
        });
        let (input, next) = (Mutex::new(Some(input)), AtomicU32::new(1));
        Ok(Session { input, waiting, next, extensions, process, said, broke })
    }

    /// Whether the connection is still there.
    pub fn alive(&self) -> bool {
        lock(&self.waiting).is_some()
    }

    /// Ends the connection; everyone waiting on it gets [`Error::Ended`].
    pub fn close(&self) {
        lock(&self.waiting).take();
        // ssh goes first: a thread may hold the input, stuck writing to it.
        stop(&self.process);
        lock(&self.input).take();
    }

    /// Whether the server offers an extension, such as `posix-rename@openssh.com`.
    pub fn offers(&self, extension: &str) -> bool {
        self.extensions.contains(extension.as_bytes())
    }

    fn ended(&self) -> Error {
        match *lock(&self.broke) {
            Some(why) => Error::Protocol(why),
            None => Error::Ended(self.said.last_words()),
        }
    }

    /// Sends a request without waiting: `fields` adds what follows the id.
    pub fn send(&self, kind: u8, fields: impl FnOnce(Body) -> Body) -> Result<Pending> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, answer) = channel();
        match lock(&self.waiting).as_mut() {
            Some(w) => w.insert(id, tx),
            None => return Err(self.ended()),
        };
        let packet = fields(Body::new(kind, id)).packet();
        let sent = match lock(&self.input).as_mut() {
            Some(i) => i.write_all(&packet).and_then(|()| i.flush()).is_ok(),
            None => false,
        };
        if !sent {
            // Part of a message may have gone: nothing after it would be understood.
            self.close();
            return Err(self.ended());
        }
        Ok(Pending { answer })
    }

    pub fn wait(&self, pending: Pending) -> Result<Reply> {
        pending.answer.recv().map_err(|_| self.ended())
    }

    pub fn ask(&self, kind: u8, fields: impl FnOnce(Body) -> Body) -> Result<Reply> {
        let pending = self.send(kind, fields)?;
        self.wait(pending)
    }

    /// A request answered by a status alone.
    pub fn done(&self, kind: u8, fields: impl FnOnce(Body) -> Body) -> Result<()> {
        done(self.ask(kind, fields)?)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.close();
    }
}

/// A status as a result: OK, or the error it is.
pub(crate) fn done(reply: Reply) -> Result<()> {
    match reply {
        Reply::Status { code: p::FX_OK, .. } => Ok(()),
        other => Err(failure(other)),
    }
}

/// The error in an answer that is not the one hoped for.
pub(crate) fn failure(reply: Reply) -> Error {
    match reply {
        Reply::Status { code: p::FX_NO_SUCH_FILE, .. } => Error::NotFound,
        Reply::Status { code: p::FX_PERMISSION_DENIED, .. } => Error::Denied,
        Reply::Status { code: p::FX_OK, .. } => Error::Protocol("a status where an answer was due"),
        Reply::Status { code, message } => {
            let message = if message.trim().is_empty() { format!("the server refused (code {code})") } else { message };
            Error::Server { code, message }
        }
        _ => Error::Protocol("an answer of another kind than asked for"),
    }
}

/// The server's VERSION: the extensions it offers.
fn first_message(output: &mut impl Read) -> Result<HashSet<Vec<u8>>> {
    let mut head = [0u8; 5];
    output.read_exact(&mut head).map_err(|_| Error::Ended(String::new()))?;
    let length = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
    if head[4] != p::VERSION_REPLY || !(5..=p::MAX_PACKET).contains(&length) {
        // Text, from a login script most likely: show the start of it.
        let mut more = [0u8; 400];
        let n = output.read(&mut more).unwrap_or(0);
        let text = String::from_utf8_lossy(&[&head[..], &more[..n]].concat()).into_owned();
        let plain: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        return Err(Error::NotSftp(plain.trim().to_owned()));
    }
    let mut rest = vec![0u8; length - 1];
    output.read_exact(&mut rest).map_err(|_| Error::Ended(String::new()))?;
    let mut f = Fields::new(&rest);
    if f.u32()? != p::VERSION {
        return Err(Error::Protocol("a version Ony does not speak"));
    }
    let mut extensions = HashSet::new();
    while !f.is_empty() {
        let name = f.string()?.to_vec();
        f.string()?;
        extensions.insert(name);
    }
    Ok(extensions)
}

/// Hands out answers until the connection ends.
fn answers(output: &mut impl Read, waiting: &Waiting) -> Result<()> {
    loop {
        let mut head = [0u8; 4];
        output.read_exact(&mut head)?;
        let length = u32::from_be_bytes(head) as usize;
        if length > p::MAX_PACKET {
            return Err(Error::Protocol("a message longer than any should be"));
        }
        let mut message = vec![0u8; length];
        output.read_exact(&mut message)?;
        let (id, reply) = p::reply(&message)?;
        let Some(asker) = lock(waiting).as_mut().map(|w| w.remove(&id)) else { return Ok(()) };
        match asker {
            // Whoever asked may have stopped waiting.
            Some(tx) => drop(tx.send(reply)),
            None => return Err(Error::Protocol("an answer to nothing that was asked")),
        }
    }
}
