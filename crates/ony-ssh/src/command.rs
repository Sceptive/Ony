// SPDX-License-Identifier: GPL-2.0-or-later
// Ony. The ssh and sftp commands follow mRemoteNXT's TerminalView.swift and
// SSHAgentKey.swift, Copyright (c) 2026 Razvan Cremenescu.

//! What to run for an SSH or SFTP tab. Passwords never appear here: ssh asks for
//! them, and the askpass broker answers (see `askpass`).

use std::path::{Path, PathBuf};

use crate::auth::SshAuth;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CommandError {
    #[error("{0} was not found")]
    NotFound(&'static str),
    /// A path ssh would misread: ssh's configuration syntax has no escape for a double quote
    /// or a line break.
    #[error("ssh cannot be given this path: {0}")]
    UnusablePath(String),
    #[error("a host name with characters ssh would read as configuration: {0}")]
    UnusableHost(String),
}

/// One machine: the target, or a jump host on the way to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub user: String,
    pub host: String,
    pub port: i64,
    pub auth: SshAuth,
}

impl Endpoint {
    /// `[user@]host[:port]`, as `ssh -J` reads it. The port is left off when it is 22, and a
    /// literal IPv6 address is bracketed, or its colons would be read as the port separator.
    pub fn spec(&self) -> String {
        let literal = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        let host_port = if self.port == 22 { literal } else { format!("{literal}:{}", self.port) };
        if self.user.is_empty() {
            host_port
        } else {
            format!("{}@{host_port}", self.user)
        }
    }

    /// `[user@]host` for the last argument of ssh and sftp.
    pub fn destination(&self) -> String {
        if self.user.is_empty() {
            self.host.clone()
        } else {
            format!("{}@{}", self.user, self.host)
        }
    }
}

/// What to start, and the files it needs written first (an ssh configuration for jump hosts).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Added to the terminal's usual environment.
    pub env: Vec<(String, String)>,
    /// Written, readable only by this user, before `program` starts.
    pub files: Vec<(PathBuf, String)>,
}

/// Where things are on this machine, and the app's own files.
#[derive(Clone, Debug)]
pub struct Environment {
    pub ssh: PathBuf,
    pub sftp: PathBuf,
    /// The app's known_hosts, kept apart from `~/.ssh/known_hosts` so that a key the person
    /// accepts in Ony does not touch their own list.
    pub known_hosts: PathBuf,
    /// Where generated ssh configurations go.
    pub config_dir: PathBuf,
    /// The system ssh configuration, included after Ony's own in a generated one.
    pub system_config: String,
}

impl Environment {
    /// ssh and sftp from PATH, with the usual places of this operating system tried first.
    pub fn detect(app_dir: &Path, config_dir: &Path) -> Result<Environment, CommandError> {
        Ok(Environment {
            ssh: crate::exec::find("ssh").ok_or(CommandError::NotFound("ssh"))?,
            sftp: crate::exec::find("sftp").ok_or(CommandError::NotFound("sftp"))?,
            known_hosts: app_dir.join("known_hosts"),
            config_dir: config_dir.to_path_buf(),
            system_config: default_system_config().into(),
        })
    }
}

/// Win32-OpenSSH keeps the system configuration under ProgramData; everything else in /etc.
pub fn default_system_config() -> &'static str {
    if cfg!(windows) {
        "__PROGRAMDATA__/ssh/ssh_config"
    } else {
        "/etc/ssh/ssh_config"
    }
}

/// The ssh command for `target`, through `hops` (outermost first, as ssh dials them).
pub fn ssh(env: &Environment, target: &Endpoint, hops: &[Endpoint]) -> Result<Launch, CommandError> {
    let mut args = vec!["-p".to_owned(), target.port.to_string()];
    let files = common_args(env, target, hops, &mut args)?;
    args.push(target.destination());
    Ok(Launch { program: env.ssh.clone(), args, env: Vec::new(), files })
}

/// The sftp command: the same as ssh, but the port is an uppercase `-P`.
pub fn sftp(env: &Environment, target: &Endpoint, hops: &[Endpoint]) -> Result<Launch, CommandError> {
    let mut args = vec!["-P".to_owned(), target.port.to_string()];
    let files = common_args(env, target, hops, &mut args)?;
    args.push(target.destination());
    Ok(Launch { program: env.sftp.clone(), args, env: Vec::new(), files })
}

/// ssh running the server's SFTP subsystem, to be spoken to over its standard input and output
/// (the file manager, `ony-sftp`). What a configuration may add to a session is turned off: it
/// would open ports, or put something other than SFTP on the line.
pub fn sftp_subsystem(env: &Environment, target: &Endpoint, hops: &[Endpoint]) -> Result<Launch, CommandError> {
    let mut args = vec!["-p".to_owned(), target.port.to_string()];
    for option in [
        "ForwardX11=no",
        "ForwardAgent=no",
        "PermitLocalCommand=no",
        "ClearAllForwardings=yes",
        "RemoteCommand=none",
        "RequestTTY=no",
        // A server that stops answering ends the session, so the pane says so.
        "ServerAliveInterval=15",
        "ServerAliveCountMax=3",
    ] {
        args.extend(["-o".to_owned(), option.to_owned()]);
    }
    let files = common_args(env, target, hops, &mut args)?;
    // After `--`, a host that starts with a dash is a host and not an option.
    args.extend(["-s".to_owned(), "--".to_owned(), target.destination(), "sftp".to_owned()]);
    Ok(Launch { program: env.ssh.clone(), args, env: Vec::new(), files })
}

pub(crate) fn common_args(
    env: &Environment,
    target: &Endpoint,
    hops: &[Endpoint],
    args: &mut Vec<String>,
) -> Result<Vec<(PathBuf, String)>, CommandError> {
    let mut files = Vec::new();
    if !hops.is_empty() {
        args.push("-J".into());
        args.push(hops.iter().map(Endpoint::spec).collect::<Vec<_>>().join(","));
        // `-o` options are for the target alone: ssh hands the jump hosts' ssh only `-F`.
        // So every chain gets a configuration with the app's known_hosts and each hop's
        // login, which then reads the person's usual ones. (mRemoteNXT gave only `-o`, so its
        // jump hosts checked ~/.ssh/known_hosts and asked about every new key.)
        let text = jump_configuration(hops, &env.known_hosts, &env.system_config)?;
        let file = env.config_dir.join(format!("{}.conf", short_hash(&text)));
        args.push("-F".into());
        args.push(path_arg(&file)?);
        files.push((file, text));
    }
    args.extend(auth_options(&target.auth)?);
    args.push("-o".into());
    args.push(format!("UserKnownHostsFile={}", quoted(&env.known_hosts)?));
    args.push("-o".into());
    // A machine's first key is a question (see `host_keys`), not taken on trust.
    args.push("StrictHostKeyChecking=ask".into());
    Ok(files)
}

/// The `-o` options for one way of logging on.
pub fn auth_options(auth: &SshAuth) -> Result<Vec<String>, CommandError> {
    let o = |s: String| vec!["-o".to_owned(), s];
    Ok(match auth {
        SshAuth::Auto => Vec::new(),
        SshAuth::Password => o("PubkeyAuthentication=no".into()),
        SshAuth::Key { identity_file } => {
            let mut v = o(format!("IdentityFile={}", quoted(identity_file)?));
            v.extend(o("IdentitiesOnly=yes".into()));
            v
        }
        SshAuth::Agent { socket: Some(s) } => o(format!("IdentityAgent={}", quoted(s)?)),
        // A literal SSH_AUTH_SOCK tells ssh to take the socket from that variable.
        SshAuth::Agent { socket: None } => o("IdentityAgent=SSH_AUTH_SOCK".into()),
    })
}

/// The configuration for a chain of jump hosts: a `Host` block for each hop that logs on its
/// own way, then the app's known_hosts for every machine, then the person's configuration.
/// ssh keeps the first value it finds, so these win over what is included after them.
pub fn jump_configuration(hops: &[Endpoint], known_hosts: &Path, system_config: &str) -> Result<String, CommandError> {
    let mut out = String::new();
    for hop in hops.iter().filter(|h| h.auth != SshAuth::Auto) {
        // Host names come from a file anyone may have written: a line break or a pattern
        // character would put other directives here.
        let plain = |c: char| c.is_ascii_alphanumeric() || ".-_:%".contains(c);
        if hop.host.is_empty() || !hop.host.chars().all(plain) {
            return Err(CommandError::UnusableHost(hop.host.clone()));
        }
        out.push_str(&format!("Host {}\n", hop.host));
        for line in config_lines(&hop.auth)? {
            out.push_str(&format!("  {line}\n"));
        }
        out.push('\n');
    }
    out.push_str(&format!(
        "Match all\n  UserKnownHostsFile {}\n  StrictHostKeyChecking ask\n  Include ~/.ssh/config\n  Include {system_config}\n",
        quoted(known_hosts)?
    ));
    Ok(out)
}

fn config_lines(auth: &SshAuth) -> Result<Vec<String>, CommandError> {
    Ok(match auth {
        SshAuth::Auto => Vec::new(),
        SshAuth::Password => vec!["PubkeyAuthentication no".into()],
        SshAuth::Key { identity_file } => {
            vec![format!("IdentityFile {}", quoted(identity_file)?), "IdentitiesOnly yes".into()]
        }
        SshAuth::Agent { socket: Some(s) } => vec![format!("IdentityAgent {}", quoted(s)?)],
        SshAuth::Agent { socket: None } => vec!["IdentityAgent SSH_AUTH_SOCK".into()],
    })
}

/// A path as an ssh option value, in double quotes: ssh splits option values at white space,
/// and an unquoted `~/Library/Application Support/…` is read as two files (mRemoteNXT's
/// known_hosts ended up in `~/Library/Application` that way).
pub fn quoted(path: &Path) -> Result<String, CommandError> {
    let s = path_arg(path)?;
    Ok(format!("\"{s}\""))
}

/// A path as a command-line argument of its own, checked for what ssh cannot take.
fn path_arg(path: &Path) -> Result<String, CommandError> {
    let s = path.to_str().ok_or_else(|| CommandError::UnusablePath(path.display().to_string()))?;
    if s.is_empty() || s.contains(['"', '\n', '\r', '\0']) {
        return Err(CommandError::UnusablePath(s.to_owned()));
    }
    Ok(s.to_owned())
}

/// A short, stable name for a generated file: the same text gives the same file.
fn short_hash(text: &str) -> String {
    // FNV-1a, 64 bits: enough to keep a handful of configurations apart.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// Writes the files a launch needs, readable only by this user, in a folder only this user
/// can enter.
pub fn write_files(launch: &Launch) -> std::io::Result<()> {
    for (path, text) in &launch.files {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
            restrict(dir, 0o700)?;
        }
        std::fs::write(path, text)?;
        restrict(path, 0o600)?;
    }
    Ok(())
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

/// On Windows the files are under the user's profile, which only that user can read.
#[cfg(not(unix))]
fn restrict(_path: &Path, _mode: u32) -> std::io::Result<()> {
    Ok(())
}
