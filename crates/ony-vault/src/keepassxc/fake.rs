// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! A fake KeePassXC on a Unix socket, for tests here and in ony-app: it speaks the real
//! protocol (the key exchange, sealed messages, nonces, error codes and unsolicited signals),
//! and does what its [`State`] says.

use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use crypto_box::aead::{Aead, OsRng};
use crypto_box::{PublicKey, SalsaBox, SecretKey};
use serde_json::{json, Value};

use crate::keepassxc::{self, Endpoint, Session};

/// What the fake KeePassXC holds and how it behaves.
#[derive(Default)]
pub struct State {
    pub locked: bool,
    /// A locked database is unlocked when a request asks for it (the person unlocked it).
    pub unlock_on_request: bool,
    /// The person approves an association.
    pub approve: bool,
    pub associations: Vec<(String, String)>,
    /// (url, uuid, name, login, password)
    pub entries: Vec<(&'static str, &'static str, &'static str, &'static str, &'static str)>,
    /// Answers with the request's nonce instead of the next one.
    pub bad_nonce: bool,
    /// Sends a "database-locked" signal before each answer.
    pub signals: bool,
    /// Never answers sealed requests.
    pub silent: bool,
    /// What was asked, in order, and whether triggerUnlock came along.
    pub asked: Vec<(String, bool)>,
    pub conversations: usize,
}

pub struct Fake {
    pub path: PathBuf,
    pub state: Arc<Mutex<State>>,
    _dir: TempDir,
}

pub struct TempDir(pub PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A folder of its own, removed when dropped; short, as a socket path has to be.
pub fn temp_dir() -> TempDir {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // Short: a socket path has to fit in about 100 bytes.
    let dir = std::env::temp_dir().join(format!("onykx{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    TempDir(dir)
}

fn increment(mut n: Vec<u8>) -> Vec<u8> {
    for b in n.iter_mut() {
        let (v, c) = b.overflowing_add(1);
        *b = v;
        if !c {
            break;
        }
    }
    n
}

impl Fake {
    /// Listens on a socket of its own, answering as `state` says.
    pub fn start(state: State) -> Fake {
        let dir = temp_dir();
        let path = dir.0.join("kx.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let state = Arc::new(Mutex::new(state));
        let shared = state.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let state = shared.clone();
                std::thread::spawn(move || serve(stream, state));
            }
        });
        Fake { path, state, _dir: dir }
    }

    pub fn endpoints(&self) -> Vec<Endpoint> {
        vec![Endpoint::Socket(self.path.clone())]
    }

    /// A conversation with it.
    pub fn session(&self) -> Session<Box<dyn keepassxc::Channel + Send>> {
        let never = || false;
        Session::open(keepassxc::connect(&self.endpoints(), &never).unwrap(), &never).unwrap()
    }
}

fn serve(stream: UnixStream, state: Arc<Mutex<State>>) {
    state.lock().unwrap().conversations += 1;
    let mut writer = stream.try_clone().unwrap();
    let ours = SecretKey::generate(&mut OsRng);
    let mut sealer: Option<SalsaBox> = None;
    let send = |w: &mut UnixStream, v: Value| {
        use std::io::Write;
        w.write_all(v.to_string().as_bytes()).unwrap();
    };
    for request in serde_json::Deserializer::from_reader(stream).into_iter::<Value>() {
        let Ok(request) = request else { return };
        let action = request["action"].as_str().unwrap_or_default().to_owned();
        let nonce = B64.decode(request["nonce"].as_str().unwrap_or_default()).unwrap();
        let mut st = state.lock().unwrap();
        let answer_nonce = if st.bad_nonce { nonce.clone() } else { increment(nonce.clone()) };
        if action == "change-public-keys" {
            let theirs: [u8; 32] = B64.decode(request["publicKey"].as_str().unwrap()).unwrap().try_into().unwrap();
            sealer = Some(SalsaBox::new(&PublicKey::from(theirs), &ours));
            send(
                &mut writer,
                json!({"action": action, "version": "2.7.9", "success": "true",
                       "publicKey": B64.encode(ours.public_key().as_bytes()), "nonce": B64.encode(&answer_nonce)}),
            );
            continue;
        }
        let Some(sealer) = &sealer else { return };
        let sealed = B64.decode(request["message"].as_str().unwrap()).unwrap();
        let inner: Value =
            serde_json::from_slice(&sealer.decrypt(nonce.as_slice().into(), sealed.as_slice()).unwrap()).unwrap();
        assert_eq!(inner["action"], action.as_str(), "the sealed action is the outer one");
        let unlock = request["triggerUnlock"] == "true";
        st.asked.push((action.clone(), unlock));
        if st.silent {
            continue;
        }
        if st.signals {
            send(&mut writer, json!({"action": "database-locked"}));
        }
        let error = |code: u32| json!({"action": action, "error": "fake", "errorCode": code.to_string()});
        if st.locked && unlock && st.unlock_on_request {
            st.locked = false;
        }
        let known = |st: &State, id: &Value, key: &Value| {
            st.associations.iter().any(|(i, k)| id == i.as_str() && key == k.as_str())
        };
        let reply = if st.locked {
            Err(1)
        } else {
            match action.as_str() {
                "associate" if st.approve => {
                    st.associations.push(("ony-test".into(), inner["idKey"].as_str().unwrap().to_owned()));
                    Ok(json!({"id": "ony-test", "hash": "h"}))
                }
                "associate" => Err(6),
                "test-associate" if known(&st, &inner["id"], &inner["key"]) => Ok(json!({"id": inner["id"]})),
                "test-associate" => Err(8),
                "get-logins" => {
                    let keys = inner["keys"].as_array().cloned().unwrap_or_default();
                    if !keys.iter().any(|k| known(&st, &k["id"], &k["key"])) {
                        Err(8)
                    } else {
                        let found: Vec<Value> = st
                            .entries
                            .iter()
                            .filter(|e| inner["url"] == e.0)
                            .map(|e| json!({"uuid": e.1, "name": e.2, "login": e.3, "password": e.4}))
                            .collect();
                        if found.is_empty() {
                            Err(15)
                        } else {
                            Ok(json!({"count": found.len(), "entries": found}))
                        }
                    }
                }
                _ => Err(12),
            }
        };
        match reply {
            Err(code) => send(&mut writer, error(code)),
            Ok(mut body) => {
                body["success"] = "true".into();
                body["version"] = "2.7.9".into();
                body["nonce"] = B64.encode(&answer_nonce).into();
                let sealed = sealer.encrypt(answer_nonce.as_slice().into(), body.to_string().as_bytes()).unwrap();
                send(
                    &mut writer,
                    json!({"action": action, "message": B64.encode(sealed), "nonce": B64.encode(&answer_nonce)}),
                );
            }
        }
    }
}
