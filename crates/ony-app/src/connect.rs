// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! From a connection in the file to the program a terminal tab runs: ssh through its jump
//! hosts with an askpass broker for the passwords, sftp, or telnet.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use ony_core::{Document, NodeId};
use ony_ssh::askpass::{classify, Broker, Handler};
use ony_ssh::command::{self, Environment, Launch};
use ony_ssh::session::{kind, plan, Kind};
use ony_ssh::{auth::home_dir, Prompt};

/// Where the app keeps its own files.
pub struct Paths {
    /// known_hosts and other data.
    pub data: PathBuf,
    /// Generated ssh configurations and askpass sockets: short, private, per user.
    pub runtime: PathBuf,
}

impl Paths {
    pub fn detect() -> Paths {
        let data = ony_platform::paths::Places::detect()
            .map(|p| p.data)
            .unwrap_or_else(|| std::env::temp_dir().join("ony-data"));
        // Socket paths are limited to about 100 bytes, so not under Application Support.
        let user = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default();
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")
            .map(|d| PathBuf::from(d).join("ony"))
            .unwrap_or_else(|| std::env::temp_dir().join(format!("ony-{user}")));
        Paths { data, runtime }
    }
}

/// What a tab runs, and what has to live as long as it does.
pub struct Started {
    pub command: ony_term::Command,
    /// Held, not read: dropping it stops answering ssh.
    #[allow(dead_code)]
    pub broker: Option<Broker>,
}

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error("{0}")]
    Command(#[from] ony_ssh::CommandError),
    #[error("{0}")]
    Askpass(#[from] ony_ssh::askpass::AskpassError),
    #[error("could not write the ssh configuration: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0} connections are not available in this version")]
    NotYet(&'static str),
    #[error("this connection's protocol is not supported")]
    Unsupported,
}

/// A prompt the stored passwords cannot answer, for the interface to ask about. The answer
/// goes back through `reply`; dropping it refuses the prompt.
pub struct Ask {
    pub prompt: String,
    pub reply: std::sync::mpsc::Sender<Option<String>>,
}

pub fn start(
    doc: &Document,
    node: NodeId,
    sftp: bool,
    paths: &Paths,
    ask: impl Fn(Ask) + Send + Sync + 'static,
) -> Result<Started, ConnectError> {
    let cons = doc.cons();
    match kind(cons, node) {
        Kind::Ssh => {}
        Kind::Telnet => {
            let l = command::telnet(cons.hostname(node), cons.port(node))?;
            return Ok(Started { command: to_command(l, Vec::new()), broker: None });
        }
        Kind::Rdp => return Err(ConnectError::NotYet("RDP")),
        Kind::Vnc => return Err(ConnectError::NotYet("VNC")),
        Kind::Http => return Err(ConnectError::NotYet("HTTP")),
        Kind::ExternalApp => return Err(ConnectError::NotYet("External tool")),
        Kind::Unsupported => return Err(ConnectError::Unsupported),
    }

    let home = home_dir();
    let p = plan(cons, node, home.as_deref());
    let env = Environment::detect(&paths.data, &paths.runtime.join("ssh"))?;
    std::fs::create_dir_all(&paths.data)?;
    let launch = if sftp { command::sftp(&env, &p.target, &p.hops)? } else { command::ssh(&env, &p.target, &p.hops)? };
    command::write_files(&launch)?;

    // The file's passwords, matched to the machine each prompt names; everything else goes
    // to the person.
    let queue = Mutex::new(p.password_queue(|n| doc.decrypt_secret(cons.encrypted_password(n)).unwrap_or_default()));
    // A remembered key passphrase is offered once per key and tab: asked again, it was
    // wrong, and the person answers.
    let offered = Mutex::new(std::collections::HashSet::<String>::new());
    let handler: Handler = Arc::new(move |prompt: &str| {
        let stored = stored_answer(prompt, &mut *queue.lock().ok()?, &mut *offered.lock().ok()?, |key| {
            ony_platform::secrets::key_passphrase(key).ok().flatten()
        });
        if stored.is_some() {
            return stored;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        ask(Ask { prompt: prompt.to_owned(), reply: tx });
        rx.recv().ok().flatten()
    });
    let broker = Broker::start(&paths.runtime.join("askpass"), handler)?;
    let exe = std::env::current_exe()?;
    let mut extra = broker.env(&exe);
    // How the executable knows ssh started it as askpass: ssh passes only the prompt.
    extra.push((ASKPASS_MODE.into(), "1".into()));
    Ok(Started { command: to_command(launch, extra), broker: Some(broker) })
}

/// What is answered without asking anyone: a password from the file, matched to the
/// machine the prompt names, or a key passphrase from the secret store (`remembered`). A
/// remembered passphrase is offered once per key: asked again, it was wrong, and the person
/// answers. `None` means the person is asked.
fn stored_answer(
    prompt: &str,
    queue: &mut ony_ssh::PasswordQueue,
    offered: &mut std::collections::HashSet<String>,
    remembered: impl Fn(&std::path::Path) -> Option<String>,
) -> Option<String> {
    match classify(prompt) {
        Prompt::Password { .. } => queue.answer(prompt),
        Prompt::Passphrase { key } if !key.is_empty() && offered.insert(key.clone()) => {
            remembered(std::path::Path::new(&key))
        }
        _ => None,
    }
}

/// Set in ssh's environment, so `ony` started by ssh answers as askpass.
pub const ASKPASS_MODE: &str = "ONY_ASKPASS_MODE";

fn to_command(l: Launch, extra: Vec<(String, String)>) -> ony_term::Command {
    let mut env = l.env;
    env.extend(extra);
    ony_term::Command { program: l.program, args: l.args, env, working_directory: None }
}

#[cfg(test)]
mod stored_answer_tests {
    use super::stored_answer;
    use ony_ssh::PasswordQueue;
    use std::collections::HashSet;

    const KEY_PROMPT: &str = "Enter passphrase for key '/home/me/.ssh/id_ed25519': ";

    fn remembered(key: &std::path::Path) -> Option<String> {
        (key == std::path::Path::new("/home/me/.ssh/id_ed25519")).then(|| "remembered".to_owned())
    }

    #[test]
    fn a_remembered_passphrase_is_offered_once_then_the_person_is_asked() {
        let mut queue = PasswordQueue::new(Vec::new());
        let mut offered = HashSet::new();
        assert_eq!(stored_answer(KEY_PROMPT, &mut queue, &mut offered, remembered).as_deref(), Some("remembered"));
        // ssh asks again: the remembered one was wrong.
        assert_eq!(stored_answer(KEY_PROMPT, &mut queue, &mut offered, remembered), None);
    }

    #[test]
    fn a_key_with_nothing_remembered_goes_to_the_person() {
        let (mut queue, mut offered) = (PasswordQueue::new(Vec::new()), HashSet::new());
        let other = "Enter passphrase for key '/home/me/.ssh/other': ";
        assert_eq!(stored_answer(other, &mut queue, &mut offered, remembered), None);
    }

    #[test]
    fn a_password_comes_from_the_file_for_the_machine_named() {
        let mut queue = PasswordQueue::new(vec![("db".into(), "db-secret".into())]);
        let mut offered = HashSet::new();
        let prompt = "me@db's password: ";
        assert_eq!(stored_answer(prompt, &mut queue, &mut offered, remembered).as_deref(), Some("db-secret"));
        // Asked again: the file's password was wrong; the person answers.
        assert_eq!(stored_answer(prompt, &mut queue, &mut offered, remembered), None);
        // A question that is neither goes to the person.
        let confirm = "Are you sure you want to continue connecting (yes/no/[fingerprint])? ";
        assert_eq!(stored_answer(confirm, &mut queue, &mut offered, remembered), None);
    }
}
