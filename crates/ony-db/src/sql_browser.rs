// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! SQL Server named instances: `server\INSTANCE` in a connection's host, and the port of the
//! instance, which the server's SQL Server Browser service gives on UDP 1434 (MS-SQLR).
//!
//! The file keeps one host, `server\INSTANCE`, as SSMS and connection strings write it; the
//! editor shows the two parts in fields of their own ([`split_instance`], [`join_instance`]).

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::Duration;

use tokio::net::UdpSocket;

/// Where SQL Server Browser listens.
pub const BROWSER_PORT: u16 = 1434;

/// The port a connection without an instance uses, and which, with one, the editor fills in:
/// with an instance it means "ask the Browser".
const DEFAULT_PORT: u16 = 1433;

/// How often the question is asked, and how long each answer is waited for: UDP may lose
/// either.
const TRIES: u32 = 3;
const WAIT: Duration = Duration::from_secs(1);

/// MS-SQLR's CLNT_UCAST_INST, the question for one instance, and SVR_RESP, its answer.
const CLNT_UCAST_INST: u8 = 0x04;
const SVR_RESP: u8 = 0x05;

/// An instance name is at most 32 bytes (MS-SQLR 2.2.4).
const MAX_INSTANCE: usize = 32;

/// The Browser's port, changed only by tests, which answer as the Browser on a port of their own.
static BROWSER: AtomicU16 = AtomicU16::new(BROWSER_PORT);

/// For tests: where the Browser is asked, instead of [`BROWSER_PORT`].
#[doc(hidden)]
pub fn use_browser_port(port: u16) {
    BROWSER.store(port, Ordering::Relaxed);
}

pub(crate) fn browser_port() -> u16 {
    BROWSER.load(Ordering::Relaxed)
}

/// The server and, after the first `\`, the instance: `sql01\SQLEXPRESS` is `sql01` and
/// `SQLEXPRESS`. No instance when there is no `\`, or nothing after it.
pub fn split_instance(host: &str) -> (&str, Option<&str>) {
    match host.split_once('\\') {
        Some((server, instance)) if !instance.trim().is_empty() => (server, Some(instance)),
        Some((server, _)) => (server, None),
        None => (host, None),
    }
}

/// The host the file keeps: `server\INSTANCE`, or the server alone without an instance.
pub fn join_instance(server: &str, instance: &str) -> String {
    let instance = instance.trim();
    if instance.is_empty() {
        server.to_owned()
    } else {
        format!("{server}\\{instance}")
    }
}

/// With an instance, whether its port comes from the Browser: when no port is given, or the
/// default one the editor fills in. Any other port is the instance's own and is used as it is.
pub fn asks_browser(port: u16) -> bool {
    port == 0 || port == DEFAULT_PORT
}

/// The address of `instance` on `server`: each address the name resolves to is asked in turn,
/// [`TRIES`] times, and the first answer that names the instance gives its TCP port.
pub(crate) async fn resolve(server: &str, instance: &str) -> Result<SocketAddr, String> {
    if instance.len() > MAX_INSTANCE {
        return Err(format!("\"{instance}\" is longer than the 32 characters an instance name can have"));
    }
    let port = browser_port();
    let addrs: Vec<SocketAddr> = tokio::net::lookup_host((server, port))
        .await
        .map_err(|e| format!("could not find the address of {server}: {e}"))?
        .collect();
    if addrs.is_empty() {
        return Err(format!("could not find the address of {server}"));
    }
    let mut question = vec![CLNT_UCAST_INST];
    question.extend_from_slice(instance.as_bytes());
    question.push(0);
    let mut last = None;
    for addr in addrs {
        match ask(addr, &question).await {
            Ok(None) => {}
            Ok(Some(reply)) => match port_in(&reply, instance) {
                Answer::Port(p) => return Ok(SocketAddr::new(addr.ip(), p)),
                Answer::NoTcp => {
                    return Err(format!(
                        "the instance {instance} on {server} does not accept TCP connections: turn on TCP/IP \
                         for it in SQL Server Configuration Manager"
                    ))
                }
                Answer::NotThere => {
                    last = Some(format!("{server} has no SQL Server instance named {instance}"));
                }
                Answer::Unreadable => {
                    last = Some(format!("the answer of SQL Server Browser on {server} could not be read"));
                }
            },
            Err(e) => {
                last.get_or_insert(e);
            }
        }
    }
    Err(last.unwrap_or_else(|| {
        format!(
            "SQL Server Browser on {server} did not answer on UDP port {port}: the instance {instance} may not \
             exist, the SQL Server Browser service may be stopped, or a firewall may block the port"
        )
    }))
}

/// Asks the Browser at `addr`, up to [`TRIES`] times: its answer, or None when none came.
async fn ask(addr: SocketAddr, question: &[u8]) -> Result<Option<Vec<u8>>, String> {
    let local: SocketAddr = if addr.is_ipv4() { ([0, 0, 0, 0], 0).into() } else { ([0u16; 8], 0).into() };
    let socket = UdpSocket::bind(local).await.map_err(|e| format!("could not ask SQL Server Browser: {e}"))?;
    // Connected, so only the Browser's own answer is read.
    socket.connect(addr).await.map_err(|e| format!("could not ask SQL Server Browser at {addr}: {e}"))?;
    let mut buf = vec![0u8; 65535];
    for _ in 0..TRIES {
        socket.send(question).await.map_err(|e| format!("could not ask SQL Server Browser at {addr}: {e}"))?;
        // A refused receive (ICMP port unreachable: nothing listens there) or no answer in time
        // asks again: the packet may have been lost either way.
        if let Ok(Ok(len)) = tokio::time::timeout(WAIT, socket.recv(&mut buf)).await {
            return Ok(Some(buf[..len].to_vec()));
        }
    }
    Ok(None)
}

/// What an answer says about the instance.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    Port(u16),
    /// The instance is there, but does not listen on TCP.
    NoTcp,
    /// The answer is about other instances.
    NotThere,
    Unreadable,
}

/// Reads an SVR_RESP: 0x05, its length (two bytes, little-endian), then
/// `ServerName;S;InstanceName;I;IsClustered;No;Version;V;tcp;1433;;` for each instance, the
/// records ending in `;;`.
pub(crate) fn port_in(reply: &[u8], instance: &str) -> Answer {
    if reply.len() < 3 || reply[0] != SVR_RESP {
        return Answer::Unreadable;
    }
    let size = u16::from_le_bytes([reply[1], reply[2]]) as usize;
    let data = &reply[3..];
    let data = &data[..size.min(data.len())];
    let Ok(text) = std::str::from_utf8(data) else { return Answer::Unreadable };
    let mut seen_any = false;
    for record in text.split(";;").filter(|r| !r.trim().is_empty()) {
        let parts: Vec<&str> = record.split(';').collect();
        let value = |key: &str| {
            parts.chunks(2).find(|kv| kv.len() == 2 && kv[0].eq_ignore_ascii_case(key)).map(|kv| kv[1].trim())
        };
        let Some(name) = value("InstanceName") else { continue };
        seen_any = true;
        if !name.eq_ignore_ascii_case(instance.trim()) {
            continue;
        }
        return match value("tcp") {
            Some(p) => match p.parse::<u16>() {
                Ok(p) if p != 0 => Answer::Port(p),
                _ => Answer::Unreadable,
            },
            None => Answer::NoTcp,
        };
    }
    if seen_any {
        Answer::NotThere
    } else {
        Answer::Unreadable
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(text: &str) -> Vec<u8> {
        let mut r = vec![SVR_RESP];
        r.extend_from_slice(&(text.len() as u16).to_le_bytes());
        r.extend_from_slice(text.as_bytes());
        r
    }

    #[test]
    fn the_host_splits_at_the_first_backslash_and_joins_again() {
        assert_eq!(split_instance("sql01\\SQLEXPRESS"), ("sql01", Some("SQLEXPRESS")));
        assert_eq!(split_instance("sql01"), ("sql01", None));
        assert_eq!(split_instance("sql01\\"), ("sql01", None));
        assert_eq!(split_instance("10.0.0.5\\A\\B"), ("10.0.0.5", Some("A\\B")));
        assert_eq!(join_instance("sql01", "SQLEXPRESS"), "sql01\\SQLEXPRESS");
        assert_eq!(join_instance("sql01", "  "), "sql01");
        assert_eq!(join_instance("", "SQLEXPRESS"), "\\SQLEXPRESS");
    }

    #[test]
    fn only_no_port_or_the_default_one_asks_the_browser() {
        assert!(asks_browser(0));
        assert!(asks_browser(1433));
        assert!(!asks_browser(1450));
    }

    #[test]
    fn the_answer_gives_the_port_of_the_instance_asked_for() {
        let one = reply("ServerName;SQL01;InstanceName;SQLEXPRESS;IsClustered;No;Version;16.0.1000.6;tcp;49733;;");
        assert_eq!(port_in(&one, "sqlexpress"), Answer::Port(49733));
        // A Browser answering about several instances: the one asked for, not the last "tcp;".
        let many = reply(
            "ServerName;SQL01;InstanceName;FIRST;IsClustered;No;Version;16.0;tcp;50001;;\
             ServerName;SQL01;InstanceName;SECOND;IsClustered;No;Version;16.0;tcp;50002;np;\\\\SQL01\\pipe\\x;;",
        );
        assert_eq!(port_in(&many, "FIRST"), Answer::Port(50001));
        assert_eq!(port_in(&many, "SECOND"), Answer::Port(50002));
        assert_eq!(port_in(&many, "THIRD"), Answer::NotThere);
    }

    #[test]
    fn an_instance_without_tcp_or_a_broken_answer_says_so() {
        let pipes = reply("ServerName;SQL01;InstanceName;PIPES;IsClustered;No;Version;16.0;np;\\\\SQL01\\pipe\\sql;;");
        assert_eq!(port_in(&pipes, "PIPES"), Answer::NoTcp);
        assert_eq!(port_in(&[], "X"), Answer::Unreadable);
        assert_eq!(port_in(&[SVR_RESP, 9], "X"), Answer::Unreadable);
        assert_eq!(port_in(&[0x07, 0, 0], "X"), Answer::Unreadable);
        assert_eq!(port_in(&reply("garbage"), "X"), Answer::Unreadable);
        assert_eq!(port_in(&reply("ServerName;S;InstanceName;X;tcp;notaport;;"), "X"), Answer::Unreadable);
        assert_eq!(port_in(&reply("ServerName;S;InstanceName;X;tcp;0;;"), "X"), Answer::Unreadable);
        // A length longer than what came: only what came is read.
        let mut cut = reply("ServerName;S;InstanceName;X;tcp;1500;;");
        cut[1] = 0xFF;
        assert_eq!(port_in(&cut, "X"), Answer::Port(1500));
    }

    /// A Browser on a UDP port of its own: it drops the first question of each asker and
    /// answers the next one with `answer(question)`, None for silence. The questions it got
    /// come back when it is dropped.
    struct FakeBrowser {
        port: u16,
        questions: std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>,
    }

    impl FakeBrowser {
        fn start(answer: fn(&[u8]) -> Option<Vec<u8>>) -> FakeBrowser {
            let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
            let port = socket.local_addr().unwrap().port();
            let questions = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let seen = questions.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 1024];
                let mut dropped = std::collections::HashSet::new();
                while let Ok((len, from)) = socket.recv_from(&mut buf) {
                    seen.lock().unwrap().push(buf[..len].to_vec());
                    if dropped.insert(from) {
                        continue;
                    }
                    if let Some(a) = answer(&buf[..len]) {
                        let _ = socket.send_to(&a, from);
                    }
                }
            });
            FakeBrowser { port, questions }
        }
    }

    fn resolve_with(browser: &FakeBrowser, instance: &str) -> Result<SocketAddr, String> {
        use_browser_port(browser.port);
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(resolve("127.0.0.1", instance))
    }

    /// One test, so the Browser's port is not changed under another.
    #[test]
    fn the_browser_is_asked_again_and_its_answer_or_silence_is_said() {
        let browser = FakeBrowser::start(|q| {
            let name = std::str::from_utf8(&q[1..q.len() - 1]).unwrap().to_owned();
            match name.as_str() {
                "SQLEXPRESS" => {
                    Some(reply("ServerName;TEST;InstanceName;SQLEXPRESS;IsClustered;No;Version;16.0;tcp;49733;;"))
                }
                "PIPES" => Some(reply(
                    "ServerName;TEST;InstanceName;PIPES;IsClustered;No;Version;16.0;np;\\\\TEST\\pipe\\sql;;",
                )),
                "OTHER" => {
                    Some(reply("ServerName;TEST;InstanceName;SOMETHING;IsClustered;No;Version;16.0;tcp;50000;;"))
                }
                _ => None,
            }
        });
        // The first question is lost; the second is answered.
        let addr = resolve_with(&browser, "SQLEXPRESS").expect("the port");
        assert_eq!(addr, "127.0.0.1:49733".parse().unwrap());
        let asked = browser.questions.lock().unwrap().clone();
        assert_eq!(asked.len(), 2, "asked once more after the lost question");
        assert_eq!(asked[0], b"\x04SQLEXPRESS\x00", "CLNT_UCAST_INST, the name, and its end");

        let e = resolve_with(&browser, "PIPES").unwrap_err();
        assert!(e.contains("does not accept TCP connections"), "{e}");
        let e = resolve_with(&browser, "OTHER").unwrap_err();
        assert!(e.contains("has no SQL Server instance named OTHER"), "{e}");
        // Nothing answers: all three tries, then why.
        let started = std::time::Instant::now();
        let e = resolve_with(&browser, "SILENT").unwrap_err();
        assert!(e.contains("did not answer on UDP port") && e.contains("SILENT"), "{e}");
        assert!(started.elapsed() >= WAIT * TRIES, "waited for every try");
        let e = resolve_with(&browser, &"X".repeat(33)).unwrap_err();
        assert!(e.contains("32 characters"), "{e}");
        use_browser_port(BROWSER_PORT);
    }
}
