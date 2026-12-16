// SPDX-License-Identifier: GPL-2.0-or-later
// Ony: ssh against real sshd processes started by the test, as the current user, on
// 127.0.0.1. Skipped (with a note) where sshd or ssh-keygen is missing.

use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ony_ssh::askpass::{classify, Broker, Handler};
use ony_ssh::command::{self, write_files};
use ony_ssh::{Endpoint, Environment, Prompt, SshAuth};

const PASSPHRASE: &str = "correct horse battery";

fn tool(name: &str) -> Option<PathBuf> {
    let found = ony_ssh::exec::find_in(
        name,
        ["/usr/sbin", "/usr/bin", "/usr/local/sbin", "/opt/homebrew/sbin"].map(PathBuf::from),
    );
    found.or_else(|| ony_ssh::exec::find(name))
}

/// A folder of its own per test, short enough for a socket path.
fn scratch(name: &str) -> PathBuf {
    let base = if cfg!(target_os = "macos") { PathBuf::from("/private/tmp") } else { std::env::temp_dir() };
    let dir = base.join(format!("ony-it-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn keygen(path: &Path, passphrase: &str) -> String {
    let ok = Command::new(tool("ssh-keygen").unwrap())
        .args(["-q", "-t", "ed25519", "-N", passphrase, "-C", "ony-test", "-f"])
        .arg(path)
        .status()
        .unwrap()
        .success();
    assert!(ok, "ssh-keygen");
    std::fs::read_to_string(path.with_extension("pub")).unwrap()
}

struct Sshd {
    child: Child,
    port: u16,
}

impl Sshd {
    /// An sshd that accepts only `authorized` keys, as the current user. It listens on ::1 as
    /// well: a jump host asked for "localhost" tries that first, and Windows' sshd does not go
    /// on to 127.0.0.1 when it is refused. Where there is no IPv6, sshd goes on without it.
    fn start(dir: &Path, name: &str, authorized: &[&str]) -> Sshd {
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let host_key = dir.join(format!("{name}-hostkey"));
        keygen(&host_key, "");
        let keys = dir.join(format!("{name}-authorized_keys"));
        std::fs::write(&keys, authorized.concat()).unwrap();
        let cfg = dir.join(format!("{name}-sshd_config"));
        std::fs::write(
            &cfg,
            format!(
                "Port {port}\nListenAddress 127.0.0.1\nListenAddress ::1\nHostKey {}\nPidFile {}\nUsePAM no\nStrictModes no\n\
                 AuthorizedKeysFile {}\nPasswordAuthentication no\nKbdInteractiveAuthentication no\n\
                 AllowTcpForwarding yes\n",
                host_key.display(),
                dir.join(format!("{name}.pid")).display(),
                keys.display()
            ),
        )
        .unwrap();
        let child = Command::new(tool("sshd").unwrap())
            .arg("-D")
            .arg("-f")
            .arg(&cfg)
            .arg("-E")
            .arg(dir.join(format!("{name}.log")))
            .spawn()
            .unwrap();
        let start = Instant::now();
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(start.elapsed() < Duration::from_secs(5), "sshd {name} did not start");
            std::thread::sleep(Duration::from_millis(50));
        }
        Sshd { child, port }
    }
}

impl Drop for Sshd {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn available() -> bool {
    let ok = tool("sshd").is_some() && tool("ssh-keygen").is_some() && tool("ssh").is_some();
    if !ok {
        eprintln!("skipped: sshd, ssh-keygen or ssh not found");
    }
    ok
}

fn user() -> String {
    std::env::var("USER").or_else(|_| std::env::var("LOGNAME")).or_else(|_| std::env::var("USERNAME")).unwrap()
}

fn environment(dir: &Path) -> Environment {
    Environment {
        ssh: tool("ssh").unwrap(),
        // A space in it, as in "Application Support".
        known_hosts: dir.join("App Support").join("known_hosts"),
        config_dir: dir.join("cfg"),
        system_config: command::default_system_config().into(),
    }
}

/// The prompts ssh asked, and what the handler said.
type Log = Arc<Mutex<Vec<String>>>;

fn handler(log: Log, passphrase: &'static str) -> Handler {
    Arc::new(move |prompt: &str| {
        log.lock().unwrap().push(prompt.to_owned());
        match classify(prompt) {
            Prompt::Passphrase { .. } => Some(passphrase.to_owned()),
            // A new machine's key, which Ony asks the person about: trusted here.
            Prompt::Confirm { text } if ony_ssh::host_keys::question(&text).is_some() => Some("yes".to_owned()),
            _ => None,
        }
    })
}

/// How many of the prompts logged were questions about a new host key, and how many were not.
fn split_host_keys(log: &Log) -> (usize, usize) {
    let all = log.lock().unwrap().clone();
    let keys = all.iter().filter(|p| ony_ssh::host_keys::question(p).is_some()).count();
    (keys, all.len() - keys)
}

/// Runs `ssh … echo ok` and returns whether it printed ok, and its stderr.
fn run(dir: &Path, target: &Endpoint, hops: &[Endpoint], handler: Handler) -> (bool, String) {
    let env = environment(dir);
    std::fs::create_dir_all(env.known_hosts.parent().unwrap()).unwrap();
    let broker = Broker::start(&dir.join("ask"), handler).unwrap();
    let launch = command::ssh(&env, target, hops).unwrap();
    write_files(&launch).unwrap();
    let out = Command::new(&launch.program)
        .args(["-o", "ConnectTimeout=5"])
        .args(&launch.args)
        .args(["echo", "ok"])
        .envs(broker.env(Path::new(env!("CARGO_BIN_EXE_ony-askpass"))))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    (out.status.success() && stdout.trim() == "ok", String::from_utf8_lossy(&out.stderr).into_owned())
}

/// Whether `file` holds a key for `host`, asked of ssh-keygen because the entry may be
/// hashed: Debian and Ubuntu set `HashKnownHosts yes` in /etc/ssh/ssh_config, so the host
/// name is not in the file to read.
fn known_host(file: &Path, host: &str) -> bool {
    Command::new(tool("ssh-keygen").unwrap())
        .arg("-F")
        .arg(host)
        .arg("-f")
        .arg(file)
        .stdout(Stdio::null())
        .status()
        .unwrap()
        .success()
}

fn ep(port: u16, auth: SshAuth) -> Endpoint {
    Endpoint { user: user(), host: "127.0.0.1".into(), port: port as i64, auth }
}

#[test]
fn key_with_passphrase_is_answered_through_askpass() {
    if !available() {
        return;
    }
    let dir = scratch("pass");
    let key = dir.join("id_target");
    let public = keygen(&key, PASSPHRASE);
    let sshd = Sshd::start(&dir, "target", &[&public]);

    let log = Log::default();
    let (ok, err) =
        run(&dir, &ep(sshd.port, SshAuth::Key { identity_file: key.clone() }), &[], handler(log.clone(), PASSPHRASE));
    assert!(ok, "ssh failed: {err}");
    let prompts = log.lock().unwrap().clone();
    // First the new key, as a question (StrictHostKeyChecking=ask), then the passphrase.
    assert_eq!(prompts.len(), 2, "{prompts:?}");
    let asked = ony_ssh::host_keys::question(&prompts[0]).expect("the new key is asked about");
    assert_eq!(asked.host, format!("[127.0.0.1]:{}", sshd.port));
    assert!(asked.fingerprint.starts_with("SHA256:"), "{asked:?}");
    assert_eq!(classify(&prompts[1]), Prompt::Passphrase { key: key.display().to_string() });

    // The new host key went into the app's known_hosts, at the path with the space.
    let known = dir.join("App Support/known_hosts");
    let host = format!("[127.0.0.1]:{}", sshd.port);
    assert!(known_host(&known, &host), "{host} not in {}", std::fs::read_to_string(&known).unwrap());
    assert!(!dir.join("App").exists(), "the path was split at the space");
}

#[test]
fn wrong_passphrase_fails_and_refusing_stops_at_once() {
    if !available() {
        return;
    }
    let dir = scratch("wrong");
    let key = dir.join("id_target");
    let public = keygen(&key, PASSPHRASE);
    let sshd = Sshd::start(&dir, "target", &[&public]);
    let target = ep(sshd.port, SshAuth::Key { identity_file: key });

    let log = Log::default();
    let (ok, _) = run(&dir, &target, &[], handler(log.clone(), "not it"));
    assert!(!ok);
    // ssh asks again after a wrong passphrase: each is a separate prompt the app sees.
    assert!(log.lock().unwrap().len() >= 2, "{:?}", log.lock().unwrap());

    let count = Arc::new(Mutex::new(0));
    let c2 = count.clone();
    let refuse: Handler = Arc::new(move |_| {
        *c2.lock().unwrap() += 1;
        None
    });
    let (ok, _) = run(&dir, &target, &[], refuse);
    assert!(!ok);
    assert_eq!(*count.lock().unwrap(), 1, "a refusal is not asked again");
}

#[test]
fn two_jump_hosts_each_with_its_own_key() {
    if !available() {
        return;
    }
    let dir = scratch("jump");
    let (k_outer, k_inner, k_target) = (dir.join("id_outer"), dir.join("id_inner"), dir.join("id_target"));
    let (p_outer, p_inner, p_target) = (keygen(&k_outer, ""), keygen(&k_inner, ""), keygen(&k_target, PASSPHRASE));
    // Each server accepts only its own key, so a hop logging on with the wrong one fails.
    let outer = Sshd::start(&dir, "outer", &[&p_outer]);
    let inner = Sshd::start(&dir, "inner", &[&p_inner]);
    let target = Sshd::start(&dir, "target", &[&p_target]);

    // The hops are told apart by host name in the configuration, so each gets a name of its
    // own that resolves to 127.0.0.1: "localhost" and the IPv4 literal.
    let hops = [
        Endpoint { host: "127.0.0.1".into(), ..ep(outer.port, SshAuth::Key { identity_file: k_outer.clone() }) },
        Endpoint { host: "localhost".into(), ..ep(inner.port, SshAuth::Key { identity_file: k_inner.clone() }) },
    ];
    let log = Log::default();
    let (ok, err) =
        run(&dir, &ep(target.port, SshAuth::Key { identity_file: k_target }), &hops, handler(log.clone(), PASSPHRASE));
    assert!(ok, "ssh through two hops failed: {err}");
    let (keys, others) = split_host_keys(&log);
    assert_eq!(keys, 3, "each machine's first key is asked about: both hops and the target");
    assert_eq!(others, 1, "only the target's key has a passphrase");
}

/// Not on Windows: its ssh-agent is a service behind a named pipe, and cannot be started by
/// the test on a socket of its own.
#[cfg(not(windows))]
#[test]
fn agent_login() {
    if !available() || tool("ssh-agent").is_none() || tool("ssh-add").is_none() {
        return;
    }
    let dir = scratch("agent");
    let key = dir.join("id_agent");
    let public = keygen(&key, "");
    let sshd = Sshd::start(&dir, "target", &[&public]);
    let sock = dir.join("agent.sock");
    let mut agent =
        Command::new(tool("ssh-agent").unwrap()).arg("-D").arg("-a").arg(&sock).stdout(Stdio::null()).spawn().unwrap();
    let start = Instant::now();
    while !sock.exists() {
        assert!(start.elapsed() < Duration::from_secs(5), "ssh-agent did not start");
        std::thread::sleep(Duration::from_millis(50));
    }
    let added =
        Command::new(tool("ssh-add").unwrap()).arg("-q").arg(&key).env("SSH_AUTH_SOCK", &sock).status().unwrap();
    assert!(added.success());

    let (ok, err) = run(&dir, &ep(sshd.port, SshAuth::Agent { socket: Some(sock) }), &[], handler(Log::default(), ""));
    let _ = agent.kill();
    let _ = agent.wait();
    assert!(ok, "agent login failed: {err}");
}

#[test]
fn a_changed_host_key_is_refused() {
    if !available() {
        return;
    }
    let dir = scratch("hostkey");
    let key = dir.join("id_target");
    let public = keygen(&key, "");
    let sshd = Sshd::start(&dir, "target", &[&public]);
    let target = ep(sshd.port, SshAuth::Key { identity_file: key });

    let other = keygen(&dir.join("other-hostkey"), "");
    let known = dir.join("App Support");
    std::fs::create_dir_all(&known).unwrap();
    let ty_key: Vec<&str> = other.split_whitespace().take(2).collect();
    std::fs::write(known.join("known_hosts"), format!("[127.0.0.1]:{} {}\n", sshd.port, ty_key.join(" "))).unwrap();

    let (ok, err) = run(&dir, &target, &[], handler(Log::default(), ""));
    assert!(!ok);
    assert!(err.contains("REMOTE HOST IDENTIFICATION HAS CHANGED"), "{err}");

    // Ony reads the warning, forgets the old key, and the next connection asks again.
    let changed = ony_ssh::host_keys::changed(&err).expect("the warning is read");
    assert_eq!(changed.host, format!("[127.0.0.1]:{}", sshd.port));
    ony_ssh::host_keys::forget(&known.join("known_hosts"), &changed.host).unwrap();
    assert!(!known.join("known_hosts.old").exists(), "the old key is not kept aside");
    let log = Log::default();
    let (ok, err) = run(&dir, &target, &[], handler(log.clone(), ""));
    assert!(ok, "{err}");
    let asked = log.lock().unwrap().iter().find_map(|p| ony_ssh::host_keys::question(p)).expect("asked again");
    assert_eq!(asked.fingerprint, changed.fingerprint, "the key asked about is the one that was offered");
}

#[test]
fn broker_refuses_a_wrong_token() {
    let dir = scratch("token");
    let broker = Broker::start(&dir.join("ask"), Arc::new(|_| Some("secret".into()))).unwrap();
    let client = env!("CARGO_BIN_EXE_ony-askpass");
    let mut env = broker.env(Path::new(client));
    let ask = |env: &[(String, String)]| {
        Command::new(client).arg("Password:").env_clear().envs(env.iter().cloned()).output().unwrap()
    };

    let good = ask(&env);
    assert!(good.status.success());
    assert_eq!(String::from_utf8_lossy(&good.stdout), "secret\n");

    for (k, v) in env.iter_mut() {
        if k == ony_ssh::askpass::ENV_TOKEN {
            v.replace_range(..1, if v.starts_with('0') { "1" } else { "0" });
        }
    }
    let bad = ask(&env);
    assert!(!bad.status.success());
    assert!(bad.stdout.is_empty());

    // The socket only this user can open, in a folder only this user can enter.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(dir.join("ask")).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(std::fs::metadata(broker.socket()).unwrap().permissions().mode() & 0o777, 0o600);
        let socket = broker.socket().to_path_buf();
        drop(broker);
        assert!(!socket.exists(), "dropping the broker removes its socket");
    }
    // A named pipe, which goes when the broker's thread has closed it.
    #[cfg(windows)]
    {
        let pipe = broker.socket().to_path_buf();
        assert!(pipe.to_string_lossy().starts_with(r"\\.\pipe\ony-askpass-"), "{}", pipe.display());
        drop(broker);
        let start = Instant::now();
        while std::fs::OpenOptions::new().read(true).write(true).open(&pipe).is_ok() {
            assert!(start.elapsed() < Duration::from_secs(5), "dropping the broker closes its pipe");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// A server on 127.0.0.1 that sends back what it reads, for something to tunnel to.
fn echo_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut s = stream;
                let mut r = s.try_clone().unwrap();
                let _ = std::io::copy(&mut r, &mut s);
            });
        }
    });
    port
}

#[test]
fn a_tunnel_through_two_jump_hosts_carries_bytes() {
    use ony_ssh::tunnel::{forward, free_port, Tunnel};
    use std::io::{Read, Write};
    if !available() {
        return;
    }
    let dir = scratch("tunnel");
    let (k_outer, k_inner) = (dir.join("id_outer"), dir.join("id_inner"));
    let (p_outer, p_inner) = (keygen(&k_outer, ""), keygen(&k_inner, PASSPHRASE));
    let outer = Sshd::start(&dir, "outer", &[&p_outer]);
    let inner = Sshd::start(&dir, "inner", &[&p_inner]);
    let echo = echo_server();

    let env = environment(&dir);
    std::fs::create_dir_all(env.known_hosts.parent().unwrap()).unwrap();
    let log = Log::default();
    let broker = Broker::start(&dir.join("ask"), handler(log.clone(), PASSPHRASE)).unwrap();
    let hops = [Endpoint { host: "127.0.0.1".into(), ..ep(outer.port, SshAuth::Key { identity_file: k_outer }) }];
    let via = Endpoint { host: "localhost".into(), ..ep(inner.port, SshAuth::Key { identity_file: k_inner }) };
    let local = free_port().unwrap();
    let launch = forward(&env, &via, &hops, "127.0.0.1", echo, local).unwrap();
    write_files(&launch).unwrap();
    let tunnel = Tunnel::start(&launch, &broker.env(Path::new(env!("CARGO_BIN_EXE_ony-askpass"))), local).unwrap();
    tunnel.waiter().wait(Duration::from_secs(20)).expect("the tunnel opens");
    let (keys, others) = split_host_keys(&log);
    assert_eq!(keys, 2, "both hops' first keys are asked about");
    assert_eq!(others, 1, "the inner hop's passphrase, asked once");

    let mut s = TcpStream::connect(("127.0.0.1", tunnel.port())).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(b"through the tunnel").unwrap();
    let mut back = [0u8; 18];
    s.read_exact(&mut back).unwrap();
    assert_eq!(&back, b"through the tunnel");

    let waiter = tunnel.waiter();
    drop(tunnel);
    assert!(!waiter.running(), "dropping the tunnel stops ssh");
    assert!(TcpStream::connect(("127.0.0.1", local)).is_err(), "and nothing listens any more");
}

#[test]
fn a_tunnel_that_cannot_log_on_says_why() {
    use ony_ssh::tunnel::{forward, free_port, Tunnel};
    if !available() {
        return;
    }
    let dir = scratch("tunnel-refused");
    let (k_server, k_other) = (dir.join("id_server"), dir.join("id_other"));
    let p_server = keygen(&k_server, "");
    keygen(&k_other, "");
    let server = Sshd::start(&dir, "only", &[&p_server]);
    let env = environment(&dir);
    std::fs::create_dir_all(env.known_hosts.parent().unwrap()).unwrap();
    let broker = Broker::start(&dir.join("ask"), handler(Log::default(), PASSPHRASE)).unwrap();
    let local = free_port().unwrap();
    let via = ep(server.port, SshAuth::Key { identity_file: k_other });
    let launch = forward(&env, &via, &[], "127.0.0.1", 9, local).unwrap();
    let tunnel = Tunnel::start(&launch, &broker.env(Path::new(env!("CARGO_BIN_EXE_ony-askpass"))), local).unwrap();
    let err = tunnel.waiter().wait(Duration::from_secs(20)).expect_err("the key is not accepted");
    assert!(err.contains("Permission denied"), "{err}");
}
