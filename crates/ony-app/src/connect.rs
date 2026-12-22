// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! From a connection in the file to the program a terminal tab runs: ssh through its jump
//! hosts with an askpass broker for the passwords, and from one to an SFTP session for the
//! file manager.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use ony_core::{Document, NodeId};
use ony_ssh::askpass::{classify, Broker, Handler};
use ony_ssh::command::{self, Environment, Launch};
use ony_ssh::session::{kind, plan, Kind, Plan};
use ony_ssh::tunnel::{self, Tunnel};
use ony_ssh::{auth::home_dir, Prompt};

use crate::files_view::{How, Opened};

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
    /// The SSH tunnel a connection that is not SSH goes through; dropping it stops ssh.
    pub tunnel: Option<Tunnel>,
}

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error("{0}")]
    Command(#[from] ony_ssh::CommandError),
    #[error("{0}")]
    Askpass(#[from] ony_ssh::askpass::AskpassError),
    #[error("{0}")]
    Sftp(#[from] ony_sftp::Error),
    #[error("could not write the ssh configuration: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0} connections are not available in this version")]
    NotYet(&'static str),
    #[error("this connection's protocol is not supported")]
    Unsupported,
    /// A SQL Server named instance through a jump host, with no port of its own: SQL Server
    /// Browser answers on UDP, which an SSH tunnel cannot carry.
    #[error(
        "the instance {0} needs its port to be reached through a jump host: SQL Server Browser answers on UDP, \
         which an SSH tunnel cannot carry. Give the instance's port in the connection"
    )]
    InstanceNeedsPort(String),
}

/// A prompt the stored passwords cannot answer, for the interface to ask about. The answer
/// goes back through `reply`; dropping it refuses the prompt.
pub struct Ask {
    pub prompt: String,
    pub reply: std::sync::mpsc::Sender<Option<String>>,
    /// The answer is shown as it is typed (a user name); otherwise the prompt decides, and
    /// anything but a yes/no question is hidden.
    pub visible: bool,
    /// In a file manager's tab, the pane whose ssh asks: its id and its connection's name.
    pub pane: Option<(u64, String)>,
}

pub fn start(
    doc: &Document,
    node: NodeId,
    paths: &Paths,
    ask: impl Fn(Ask) + Send + Sync + 'static,
) -> Result<Started, ConnectError> {
    let cons = doc.cons();
    match kind(cons, node) {
        Kind::Ssh => {}
        Kind::Rdp => return Err(ConnectError::NotYet("RDP")),
        Kind::Vnc => return Err(ConnectError::NotYet("VNC")),
        Kind::Http => return Err(ConnectError::NotYet("HTTP")),
        Kind::ExternalApp => return Err(ConnectError::NotYet("External tool")),
        Kind::Unsupported => return Err(ConnectError::Unsupported),
    }

    let home = home_dir();
    let p = plan_of(doc, node, home.as_deref());
    let env = Environment::detect(&paths.data, &paths.runtime.join("ssh"))?;
    std::fs::create_dir_all(&paths.data)?;
    let launch = command::ssh(&env, &p.target, &p.hops)?;
    command::write_files(&launch)?;
    let (broker, extra) = askpass(doc, &p, &env, paths, ask)?;
    Ok(Started { command: to_command(launch, extra), broker: Some(broker), tunnel: None })
}

/// The ssh plan to `node`, each machine's user name as [`crate::vault::username`] gives it:
/// a connection's own, or its KeePass entry's.
fn plan_of(doc: &Document, node: NodeId, home: Option<&std::path::Path>) -> Plan {
    let mut p = plan(doc.cons(), node, home);
    p.target.user = crate::vault::username(doc, p.target_node);
    for (hop, n) in p.hops.iter_mut().zip(&p.hop_nodes) {
        hop.user = crate::vault::username(doc, *n);
    }
    p
}

/// An SFTP session to `node` for the file manager, with the broker that answers its questions.
/// ssh runs when this returns; logging on is [`ony_sftp::Starting::finish`]'s.
pub fn sftp(
    doc: &Document,
    node: NodeId,
    paths: &Paths,
    ask: impl Fn(Ask) + Send + Sync + 'static,
) -> Result<Opened, ConnectError> {
    let cons = doc.cons();
    if kind(cons, node) != Kind::Ssh {
        return Err(ConnectError::Unsupported);
    }
    let home = home_dir();
    let p = plan_of(doc, node, home.as_deref());
    let env = Environment::detect(&paths.data, &paths.runtime.join("ssh"))?;
    std::fs::create_dir_all(&paths.data)?;
    let launch = command::sftp_subsystem(&env, &p.target, &p.hops)?;
    command::write_files(&launch)?;
    let (broker, extra) = askpass(doc, &p, &env, paths, ask)?;
    // Two machines behind different jump hosts may have the same address.
    let way: Vec<String> =
        p.hops.iter().chain([&p.target]).map(|e| format!("{}:{}", e.destination(), e.port)).collect();
    let starting = ony_sftp::Starting::spawn(&launch, &extra)?;
    Ok(Opened { how: How::Ssh { starting, broker }, address: way.join(" "), folder: None })
}

/// What a file manager's pane opens for `node`: SFTP over ssh, or an SMB connection.
pub fn files(
    doc: &Document,
    node: NodeId,
    paths: &Paths,
    ask: impl Fn(Ask) + Send + Sync + 'static,
) -> Result<Opened, ConnectError> {
    if is_smb(doc.cons(), node) {
        return Ok(smb(doc, node, ask));
    }
    sftp(doc, node, paths, ask)
}

/// Whether `node` is an SMB connection, which the file manager opens.
pub fn is_smb(cons: &ony_core::ConfCons, node: NodeId) -> bool {
    cons.get(node).is_some_and(|n| !n.is_container()) && cons.protocol_type(node) == "SMB"
}

/// An SMB connection to `node`, with the password the file or its password manager has; signing
/// in is the pane's, off the window's thread.
pub fn smb(doc: &Document, node: NodeId, ask: impl Fn(Ask) + Send + Sync + 'static) -> Opened {
    let config = smb_config(doc, node);
    let address = format!("smb://{}@{}:{}", config.username, config.host, config.port);
    Opened { how: How::Smb { config, ask: Box::new(ask) }, address, folder: None }
}

/// What an SMB connection signs in with, its password included when the file or a password
/// manager has it.
pub fn smb_config(doc: &Document, node: NodeId) -> ony_smb::Config {
    let cons = doc.cons();
    let port = u16::try_from(cons.port(node)).ok().filter(|p| *p > 0).unwrap_or(ony_smb::PORT);
    ony_smb::Config {
        host: cons.hostname(node).trim().to_owned(),
        port,
        username: crate::vault::username(doc, node),
        password: crate::vault::password(doc, node),
        domain: cons.domain(node).trim().to_owned(),
        encrypt: ony_smb::Encrypt::from_attr(cons.smb_encrypt(node)),
        share: Some(cons.smb_share(node).to_owned()).filter(|s| !s.is_empty()),
        folder: Some(cons.smb_folder(node).to_owned()).filter(|s| !s.is_empty()),
        timeout: std::time::Duration::ZERO,
    }
}

/// Whether a connection opens through an SSH tunnel: one that is not SSH, that Ony can tunnel
/// (RDP, and the database servers), with a jump host.
pub fn tunnelled(cons: &ony_core::ConfCons, node: NodeId) -> bool {
    tunnellable(cons.protocol_type(node)) && !cons.jump_chain(node).is_empty()
}

/// The protocols that take a jump host through a tunnel.
pub fn tunnellable(protocol: &str) -> bool {
    protocol == "RDP"
        || protocol == "VNC"
        || (ony_db::Engine::from_protocol(protocol).is_some() && protocol != "SQLite")
}

/// Where a tunnel to `node` goes: its host and port. `server\INSTANCE` goes to the server, on
/// the port the connection gives, which a named instance must have: its default one would
/// reach another instance, and SQL Server Browser's UDP cannot go through the tunnel.
fn tunnel_end(cons: &ony_core::ConfCons, node: NodeId) -> Result<(String, u16), ConnectError> {
    let (host, instance) = ony_db::sql_browser::split_instance(cons.hostname(node));
    let port = u16::try_from(cons.port(node)).map_err(|_| ConnectError::Unsupported)?;
    if let Some(instance) = instance {
        if cons.protocol_type(node) == "SQLServer" && ony_db::sql_browser::asks_browser(port) {
            return Err(ConnectError::InstanceNeedsPort(instance.to_owned()));
        }
    }
    Ok((host.to_owned(), port))
}

/// A tunnel to `node` through its jump hosts: ssh to the last one, through those before it,
/// forwarding a free local port to the connection's host and port. Returns it with the broker
/// answering its questions and the last jump host's name, for the tab to say.
pub fn tunnel(
    doc: &Document,
    node: NodeId,
    paths: &Paths,
    ask: impl Fn(Ask) + Send + Sync + 'static,
) -> Result<(Tunnel, Broker, String), ConnectError> {
    let cons = doc.cons();
    let chain = cons.jump_chain(node);
    let via = *chain.last().ok_or(ConnectError::Unsupported)?;
    let home = home_dir();
    // The last jump host as the machine ssh logs on to, the ones before it as its hops: its
    // own chain is the rest of this one.
    let p = plan_of(doc, via, home.as_deref());
    let env = Environment::detect(&paths.data, &paths.runtime.join("ssh"))?;
    std::fs::create_dir_all(&paths.data)?;
    let (host, port) = tunnel_end(cons, node)?;
    let host = host.as_str();
    let local = tunnel::free_port()?;
    let launch = tunnel::forward(&env, &p.target, &p.hops, host, port, local)?;
    command::write_files(&launch)?;
    let (broker, mut extra) = askpass(doc, &p, &env, paths, ask)?;
    extra.extend(launch.env.clone());
    let t = Tunnel::start(&launch, &extra, local)?;
    let name = cons.get(via).map(|n| n.name().to_owned()).unwrap_or_default();
    Ok((t, broker, name))
}

/// The askpass broker for ssh to `p`'s machines, and the environment that points ssh at it.
fn askpass(
    doc: &Document,
    p: &Plan,
    env: &Environment,
    paths: &Paths,
    ask: impl Fn(Ask) + Send + Sync + 'static,
) -> Result<(Broker, Vec<(String, String)>), ConnectError> {
    // The file's passwords (or a password manager's), matched to the machine each prompt
    // names; everything else goes to the person.
    let queue = Mutex::new(p.password_queue(|n| crate::vault::password(doc, n)));
    // A remembered key passphrase is offered once per key and tab: asked again, it was
    // wrong, and the person answers.
    let offered = Mutex::new(std::collections::HashSet::<String>::new());
    let trust = Trust { labelled: ony_ssh::askpass::ssh_labels_server_prompts(&env.ssh), direct: p.hops.is_empty() };
    let handler: Handler = Arc::new(move |prompt: &str| {
        let stored = stored_answer(prompt, trust, &mut *queue.lock().ok()?, &mut *offered.lock().ok()?, |key| {
            ony_platform::secrets::key_passphrase(key).ok().flatten()
        });
        if stored.is_some() {
            return stored;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        ask(Ask { prompt: prompt.to_owned(), reply: tx, visible: false, pane: None });
        rx.recv().ok().flatten()
    });
    let broker = Broker::start(&paths.runtime.join("askpass"), handler)?;
    let exe = std::env::current_exe()?;
    let mut extra = broker.env(&exe);
    // How the executable knows ssh started it as askpass: ssh passes only the prompt.
    extra.push((ASKPASS_MODE.into(), "1".into()));
    Ok((broker, extra))
}

/// How far a prompt's wording can be trusted.
#[derive(Clone, Copy, Debug)]
struct Trust {
    /// ssh labels the questions a server writes (OpenSSH 8.4 and later), so an unlabelled
    /// prompt is ssh's own.
    labelled: bool,
    /// No jump hosts: every prompt is ssh's or the target's.
    direct: bool,
}

/// What is answered without asking anyone: a password from the file, for the machine that
/// asks, or a key passphrase from the secret store (`remembered`), only when ssh itself asks
/// for it. A remembered passphrase is offered once per key: asked again, it was wrong, and the
/// person answers. `None` means the person is asked.
///
/// A server writes its own keyboard-interactive questions, so their wording proves nothing: a
/// server could ask for "Enter passphrase for key '~/.ssh/id_ed25519'" or "me@jump's
/// password" to be given another machine's secret. ssh labels them with the machine that
/// asks, and a server's question gets that machine's password and nothing else. An ssh too old
/// to label them gets a passphrase from nobody, and a password only when there is one machine
/// to give it to.
fn stored_answer(
    prompt: &str,
    trust: Trust,
    queue: &mut ony_ssh::PasswordQueue,
    offered: &mut std::collections::HashSet<String>,
    remembered: impl Fn(&std::path::Path) -> Option<String>,
) -> Option<String> {
    match classify(prompt) {
        Prompt::Server { host, text, .. } => {
            let lower = text.to_lowercase();
            (lower.contains("password") && lower.ends_with(':')).then(|| queue.answer_server(&host)).flatten()
        }
        Prompt::Password { .. } if trust.labelled => queue.answer_named(prompt),
        Prompt::Password { .. } if trust.direct => queue.answer(prompt),
        Prompt::Passphrase { key } if trust.labelled && !key.is_empty() && offered.insert(key.clone()) => {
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
    ony_term::Command { program: l.program, args: l.args, env, ..Default::default() }
}

#[cfg(test)]
mod stored_answer_tests {
    use super::{stored_answer, Trust};
    use ony_ssh::PasswordQueue;
    use std::collections::HashSet;

    const KEY_PROMPT: &str = "Enter passphrase for key '/home/me/.ssh/id_ed25519': ";
    /// An ssh that labels the server's questions (8.4 and later), through jump hosts.
    const NEW: Trust = Trust { labelled: true, direct: false };

    fn remembered(key: &std::path::Path) -> Option<String> {
        (key == std::path::Path::new("/home/me/.ssh/id_ed25519")).then(|| "remembered".to_owned())
    }

    fn answer(prompt: &str, trust: Trust, queue: &mut PasswordQueue, offered: &mut HashSet<String>) -> Option<String> {
        stored_answer(prompt, trust, queue, offered, remembered)
    }

    #[test]
    fn a_remembered_passphrase_is_offered_once_then_the_person_is_asked() {
        let mut queue = PasswordQueue::new(Vec::new());
        let mut offered = HashSet::new();
        assert_eq!(answer(KEY_PROMPT, NEW, &mut queue, &mut offered).as_deref(), Some("remembered"));
        // ssh asks again: the remembered one was wrong.
        assert_eq!(answer(KEY_PROMPT, NEW, &mut queue, &mut offered), None);
    }

    #[test]
    fn a_key_with_nothing_remembered_goes_to_the_person() {
        let (mut queue, mut offered) = (PasswordQueue::new(Vec::new()), HashSet::new());
        let other = "Enter passphrase for key '/home/me/.ssh/other': ";
        assert_eq!(answer(other, NEW, &mut queue, &mut offered), None);
    }

    #[test]
    fn a_password_comes_from_the_file_for_the_machine_named() {
        let mut queue = PasswordQueue::new(vec![("db".into(), "db-secret".into())]);
        let mut offered = HashSet::new();
        let prompt = "me@db's password: ";
        assert_eq!(answer(prompt, NEW, &mut queue, &mut offered).as_deref(), Some("db-secret"));
        // Asked again: the file's password was wrong; the person answers.
        assert_eq!(answer(prompt, NEW, &mut queue, &mut offered), None);
        // A question that is neither goes to the person.
        let confirm = "Are you sure you want to continue connecting (yes/no/[fingerprint])? ";
        assert_eq!(answer(confirm, NEW, &mut queue, &mut offered), None);
    }

    /// A server's keyboard-interactive question, labelled by ssh as OpenSSH 10.3 does it
    /// (captured from a test sshd): worded as ssh's passphrase prompt, it still gets nothing.
    #[test]
    fn a_server_never_gets_a_key_passphrase() {
        let (mut queue, mut offered) = (PasswordQueue::new(Vec::new()), HashSet::new());
        let forged = "(me@evil) Enter passphrase for key '/home/me/.ssh/id_ed25519': ";
        assert_eq!(answer(forged, NEW, &mut queue, &mut offered), None);
        // And it did not use up the one offer ssh's own prompt gets.
        assert_eq!(answer(KEY_PROMPT, NEW, &mut queue, &mut offered).as_deref(), Some("remembered"));
    }

    /// The target asking for the jump host's password, in ssh's wording: the label says who
    /// really asks.
    #[test]
    fn a_server_gets_only_its_own_password() {
        let owed =
            || PasswordQueue::new(vec![("jump".into(), "jump-secret".into()), ("db".into(), "db-secret".into())]);
        let mut offered = HashSet::new();
        // The target, asking in the jump host's words, gets its own password and not the
        // jump host's.
        let mut queue = owed();
        assert_eq!(answer("(me@db) me@jump's password:", NEW, &mut queue, &mut offered).as_deref(), Some("db-secret"));
        // A jump host asking for the target's gets its own.
        let mut queue = owed();
        assert_eq!(
            answer("(me@jump) me@db's password: ", NEW, &mut queue, &mut offered).as_deref(),
            Some("jump-secret")
        );
        // A machine that is not in the chain gets nothing.
        let mut queue = owed();
        assert_eq!(answer("(me@elsewhere) Password: ", NEW, &mut queue, &mut offered), None);
        // Each machine's own, through PAM: given.
        let mut queue = owed();
        assert_eq!(answer("(me@jump) Password: ", NEW, &mut queue, &mut offered).as_deref(), Some("jump-secret"));
        assert_eq!(answer("(me@db) Password: ", NEW, &mut queue, &mut offered).as_deref(), Some("db-secret"));
        // A one-time code is not a password.
        let mut queue = owed();
        assert_eq!(answer("(me@db) Verification code: ", NEW, &mut queue, &mut offered), None);
    }

    /// With labels, ssh's own password prompt always names the machine, so a bare one is a
    /// server's and is not answered.
    #[test]
    fn a_bare_password_prompt_is_answered_only_without_labels_and_hops() {
        let mut offered = HashSet::new();
        let one = || PasswordQueue::new(vec![("db".into(), "db-secret".into())]);
        assert_eq!(answer("Password:", NEW, &mut one(), &mut offered), None);
        let old_direct = Trust { labelled: false, direct: true };
        assert_eq!(answer("Password:", old_direct, &mut one(), &mut offered).as_deref(), Some("db-secret"));
        // An old ssh through a jump host: no wording can be trusted, and nothing is given.
        let old_hops = Trust { labelled: false, direct: false };
        assert_eq!(answer("me@db's password: ", old_hops, &mut one(), &mut offered), None);
        assert_eq!(answer(KEY_PROMPT, old_hops, &mut one(), &mut offered), None);
    }
}

#[cfg(test)]
mod tunnel_end_tests {
    use super::*;

    fn cons(host: &str, port: &str, protocol: &str) -> (ony_core::ConfCons, NodeId) {
        let mut cons = ony_core::ConfCons::new("AES", "GCM", 1000, false, "", "2.6");
        let mut a = std::collections::BTreeMap::new();
        for (k, v) in [("Protocol", protocol), ("Hostname", host), ("Port", port)] {
            a.insert(k.to_owned(), v.to_owned());
        }
        let n = cons.insert(ony_core::Node::new("1", "db", false, a));
        assert!(cons.place(n, None, None));
        (cons, n)
    }

    /// A named instance goes through a tunnel only with a port of its own; the tunnel goes to
    /// the server, never to `server\INSTANCE`.
    #[test]
    fn a_named_instance_through_a_jump_host_needs_its_port() {
        let (c, n) = cons("sql01\\SQLEXPRESS", "1433", "SQLServer");
        let e = tunnel_end(&c, n).unwrap_err();
        assert!(matches!(e, ConnectError::InstanceNeedsPort(ref i) if i == "SQLEXPRESS"), "{e}");
        assert!(e.to_string().contains("UDP"), "{e}");
        let (c, n) = cons("sql01\\SQLEXPRESS", "1450", "SQLServer");
        assert_eq!(tunnel_end(&c, n).unwrap(), ("sql01".to_owned(), 1450));
        let (c, n) = cons("sql01", "1433", "SQLServer");
        assert_eq!(tunnel_end(&c, n).unwrap(), ("sql01".to_owned(), 1433), "the default instance");
        let (c, n) = cons("10.0.0.5", "5432", "PostgreSQL");
        assert_eq!(tunnel_end(&c, n).unwrap(), ("10.0.0.5".to_owned(), 5432));
    }
}
