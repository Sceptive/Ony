// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! An SSH tunnel, for connections that are not SSH (RDP, databases) but are reached through a
//! jump host: `ssh -N -L 127.0.0.1:<port>:<host>:<port>` to the last jump host, through the
//! ones before it, and the connection made to the local end.
//!
//! The local port is one the system hands out free. The tunnel is up when that port accepts a
//! connection: ssh opens its listener only once it has logged on to every hop, so a probe
//! before then is refused. (The probe's connection is forwarded and closed at once; the
//! server sees a connection that sends nothing.)

use std::io::Read;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::command::{common_args, CommandError, Endpoint, Environment, Launch};

/// The command for a tunnel from `local_port` on this machine to `host:port`, as `via` (the
/// last jump host) reaches it, through `hops` (outermost first).
pub fn forward(
    env: &Environment,
    via: &Endpoint,
    hops: &[Endpoint],
    host: &str,
    port: u16,
    local_port: u16,
) -> Result<Launch, CommandError> {
    // ssh reads `-L` at its colons; anything else in a host name is not one.
    let plain = |c: char| c.is_ascii_alphanumeric() || ".-_:%".contains(c);
    if host.is_empty() || !host.chars().all(plain) {
        return Err(CommandError::UnusableHost(host.to_owned()));
    }
    let to = if host.contains(':') { format!("[{host}]") } else { host.to_owned() };
    let mut args = vec![
        "-N".to_owned(),
        // A port ssh cannot listen on is a failed tunnel, not a session without one.
        "-o".into(),
        "ExitOnForwardFailure=yes".into(),
        // A jump host that stops answering ends the tunnel, so the tab says so.
        "-o".into(),
        "ServerAliveInterval=15".into(),
        "-o".into(),
        "ServerAliveCountMax=3".into(),
        "-L".into(),
        format!("127.0.0.1:{local_port}:{to}:{port}"),
        "-p".into(),
        via.port.to_string(),
    ];
    let files = common_args(env, via, hops, &mut args)?;
    args.push(via.destination());
    Ok(Launch { program: env.ssh.clone(), args, env: Vec::new(), files })
}

/// A port on 127.0.0.1 nothing listens on now.
pub fn free_port() -> std::io::Result<u16> {
    Ok(TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port())
}

/// A running tunnel. Dropping it stops ssh.
pub struct Tunnel {
    child: Arc<Mutex<Child>>,
    port: u16,
    stderr: Arc<Mutex<String>>,
}

/// Waits for a tunnel from another thread than the one that keeps it.
#[derive(Clone)]
pub struct Waiter {
    child: Arc<Mutex<Child>>,
    port: u16,
    stderr: Arc<Mutex<String>>,
}

impl Tunnel {
    /// Starts `launch` (from [`forward`], its files written) with `env` added: the askpass
    /// broker's, which answers ssh's questions, since there is no terminal to ask in.
    pub fn start(launch: &Launch, env: &[(String, String)], port: u16) -> std::io::Result<Tunnel> {
        let mut command = Command::new(&launch.program);
        command.args(&launch.args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        for (k, v) in launch.env.iter().chain(env) {
            command.env(k, v);
        }
        let mut child = command.spawn()?;
        let stderr = Arc::new(Mutex::new(String::new()));
        if let Some(mut pipe) = child.stderr.take() {
            let out = stderr.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                while let Ok(n) = pipe.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    if let Ok(mut s) = out.lock() {
                        s.push_str(&String::from_utf8_lossy(&buf[..n]));
                    }
                }
            });
        }
        Ok(Tunnel { child: Arc::new(Mutex::new(child)), port, stderr })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn waiter(&self) -> Waiter {
        Waiter { child: self.child.clone(), port: self.port, stderr: self.stderr.clone() }
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        if let Ok(mut c) = self.child.lock() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Waiter {
    /// Blocks until the tunnel is up (Ok), ssh has ended (what it said, as the error), or
    /// `timeout` has passed. The wait includes the time the person takes to answer ssh's
    /// questions, so `timeout` should be generous.
    pub fn wait(&self, timeout: Duration) -> Result<(), String> {
        let start = Instant::now();
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        loop {
            if let Some(status) = self.child.lock().ok().and_then(|mut c| c.try_wait().ok().flatten()) {
                // Give the reader a moment to take ssh's last words.
                std::thread::sleep(Duration::from_millis(100));
                return Err(self.said().unwrap_or_else(|| format!("ssh ended ({status})")));
            }
            if TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok() {
                return Ok(());
            }
            if start.elapsed() > timeout {
                return Err(self.said().unwrap_or_else(|| "the tunnel did not open in time".to_owned()));
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }

    /// Whether ssh is still running.
    pub fn running(&self) -> bool {
        self.child.lock().ok().is_some_and(|mut c| matches!(c.try_wait(), Ok(None)))
    }

    /// The last thing ssh wrote that is worth showing.
    fn said(&self) -> Option<String> {
        let text = self.stderr.lock().ok()?.clone();
        last_words(&text)
    }
}

/// ssh's last meaningful line: its own warnings about adding a host key are left out.
pub fn last_words(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty() && !l.starts_with("Warning: Permanently added"))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SshAuth;

    fn env() -> Environment {
        Environment {
            ssh: "/usr/bin/ssh".into(),
            sftp: "/usr/bin/sftp".into(),
            known_hosts: "/data/known_hosts".into(),
            config_dir: "/run/ssh".into(),
            system_config: "/etc/ssh/ssh_config".into(),
        }
    }

    fn end(user: &str, host: &str, port: i64) -> Endpoint {
        Endpoint { user: user.into(), host: host.into(), port, auth: SshAuth::Auto }
    }

    #[test]
    fn a_tunnel_forwards_a_local_port_through_the_last_jump_host() {
        let l = forward(&env(), &end("ops", "bastion", 2222), &[], "10.0.0.5", 3389, 50000).unwrap();
        let args = l.args.join(" ");
        assert!(args.starts_with("-N -o ExitOnForwardFailure=yes"), "{args}");
        assert!(args.contains("-L 127.0.0.1:50000:10.0.0.5:3389 -p 2222"), "{args}");
        assert!(args.ends_with("ops@bastion"), "{args}");
        assert!(l.files.is_empty());
    }

    #[test]
    fn earlier_jump_hosts_go_in_j_and_v6_targets_in_brackets() {
        let l = forward(&env(), &end("", "inner", 22), &[end("me", "outer", 22)], "fd00::5", 5432, 50001).unwrap();
        let args = l.args.join(" ");
        assert!(args.contains("-L 127.0.0.1:50001:[fd00::5]:5432"), "{args}");
        assert!(args.contains("-J me@outer"), "{args}");
        assert_eq!(l.files.len(), 1, "the jump hosts' configuration");
    }

    #[test]
    fn a_host_ssh_would_misread_is_refused() {
        for bad in ["", "db host", "db\nProxyCommand x", "a/b"] {
            assert!(forward(&env(), &end("", "bastion", 22), &[], bad, 22, 50002).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_last_line_ssh_wrote_explains_a_failure() {
        let text = "Warning: Permanently added 'bastion' (ED25519) to the list of known hosts.\r\n\
                    channel_setup_fwd_listener_tcpip: cannot listen to port: 50000\r\n\
                    Could not request local forwarding.\r\n";
        assert_eq!(last_words(text).as_deref(), Some("Could not request local forwarding."));
        assert_eq!(last_words("Warning: Permanently added 'x' to the list of known hosts.\n"), None);
    }

    #[test]
    fn a_free_port_is_free() {
        let port = free_port().unwrap();
        assert!(TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok());
    }
}
