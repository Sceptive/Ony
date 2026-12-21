// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! KeePassXC, spoken to the way its browser extension does: over the local socket (a named
//! pipe on Windows) that KeePassXC opens when Browser Integration is on, in its JSON
//! protocol, every message after the key exchange sealed with NaCl's crypto_box
//! (X25519, XSalsa20-Poly1305). KeePassXC's own description of it is `keepassxc-protocol.md`
//! in the keepassxc-browser repository.
//!
//! KeePassXC stays in charge: Ony never sees the database's master key, KeePassXC asks the
//! person once to let Ony in (it is then "associated", by a name the person types and a key
//! Ony keeps), and it gives only the logins saved for the address it is asked about.
//!
//! A conversation: `change-public-keys` (each side's public key for this conversation, in
//! clear), then sealed requests. Every answer carries the request's nonce plus one, which is
//! checked, so an answer cannot be replayed into another request.

#[cfg(all(unix, feature = "test-server"))]
pub mod fake;
mod frames;
mod transport;

use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use crypto_box::aead::{Aead, AeadCore, OsRng};
use crypto_box::{PublicKey, SalsaBox, SecretKey};
use serde_json::{json, Map, Value};
use zeroize::Zeroizing;

pub use frames::Channel;
pub use transport::{connect, default_endpoint, use_endpoints, Endpoint};

use crate::Secret;

/// The prefix of a KeePassXC reference.
pub const SCHEME: &str = "keepassxc://";

/// How long an ordinary answer may take.
pub const ANSWER_WAIT: Duration = Duration::from_secs(10);
/// How long KeePassXC may wait for the person: to approve Ony, or to unlock the database.
pub const PERSON_WAIT: Duration = Duration::from_secs(300);

/// Entry uuids, as KeePassXC gives them: hex, 32 digits for a KeePass uuid.
pub(crate) fn valid_uuid(s: &str) -> bool {
    (1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The address an entry was found for: printable, one line.
pub(crate) fn valid_address(s: &str) -> bool {
    (1..=2048).contains(&s.len()) && !s.chars().any(char::is_control)
}

/// Why KeePassXC did not give what was asked.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// No socket, or nothing listening on it: KeePassXC is not running, or Browser
    /// Integration is off.
    #[error("KeePassXC is not running, or its browser integration is off")]
    NotRunning,
    /// The socket belongs to another user.
    #[error("the KeePassXC socket belongs to another user")]
    Untrusted,
    #[error("KeePassXC's database is locked")]
    Locked,
    #[error("KeePassXC declined the request")]
    Denied,
    /// KeePassXC does not know Ony's key: never associated, or the association was removed
    /// in KeePassXC, or another database is open.
    #[error("this file is not connected to the open KeePassXC database")]
    NotAssociated,
    /// The entry the reference names is not among the logins for its address.
    #[error("KeePassXC has no such entry for that address")]
    NotFound,
    #[error("KeePassXC did not answer in time")]
    TimedOut,
    #[error("stopped")]
    Cancelled,
    /// An answer that did not follow the protocol.
    #[error("KeePassXC's answer could not be understood ({0})")]
    Protocol(&'static str),
    #[error("{0}")]
    Io(String),
}

/// What KeePassXC remembers Ony by: the name the person gave it, and the public half of a
/// key that is Ony's alone (sent inside sealed messages only). Kept in the connection file's
/// sealed `passwordManagers`.
#[derive(Clone, PartialEq, Eq)]
pub struct Association {
    pub id: String,
    pub key: String,
}

impl std::fmt::Debug for Association {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Association").field("id", &self.id).finish_non_exhaustive()
    }
}

/// One login KeePassXC gave.
#[derive(Clone)]
pub struct Login {
    pub uuid: String,
    /// The entry's title.
    pub name: String,
    /// Its user name.
    pub login: String,
    pub password: Secret,
}

impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Login")
            .field("uuid", &self.uuid)
            .field("name", &self.name)
            .field("login", &self.login)
            .finish_non_exhaustive()
    }
}

/// A conversation with KeePassXC.
pub struct Session<C: Channel> {
    channel: C,
    client_id: String,
    /// This conversation's public key, which `associate` sends again.
    public: [u8; 32],
    sealer: SalsaBox,
}

/// Something to ask whether the person gave up: checked while waiting.
pub type Cancelled<'a> = &'a dyn Fn() -> bool;

impl<C: Channel> Session<C> {
    /// Exchanges this conversation's keys.
    pub fn open(mut channel: C, cancelled: Cancelled) -> Result<Session<C>, Error> {
        let secret = SecretKey::generate(&mut OsRng);
        let client_id = B64.encode(random::<24>());
        let nonce = random::<24>();
        let request = json!({
            "action": "change-public-keys",
            "publicKey": B64.encode(secret.public_key().as_bytes()),
            "nonce": B64.encode(nonce),
            "clientID": client_id,
        });
        channel.send(request.to_string().as_bytes())?;
        let answer = answer_to(&mut channel, "change-public-keys", Instant::now() + ANSWER_WAIT, cancelled)?;
        check_error(&answer)?;
        if answer.get("nonce").and_then(Value::as_str) != Some(&B64.encode(increment(nonce))) {
            return Err(Error::Protocol("nonce"));
        }
        let key: [u8; 32] = answer
            .get("publicKey")
            .and_then(Value::as_str)
            .and_then(|k| B64.decode(k).ok())
            .and_then(|k| k.try_into().ok())
            .ok_or(Error::Protocol("public key"))?;
        let sealer = SalsaBox::new(&PublicKey::from(key), &secret);
        Ok(Session { channel, client_id, public: *secret.public_key().as_bytes(), sealer })
    }

    /// Asks KeePassXC to let Ony in. KeePassXC shows the person a dialog where they name the
    /// connection, so this waits for them.
    pub fn associate(&mut self, cancelled: Cancelled) -> Result<Association, Error> {
        let id_secret = SecretKey::generate(&mut OsRng);
        let id_key = B64.encode(id_secret.public_key().as_bytes());
        // The conversation's own public key goes along, as the protocol has it.
        let conversation_key = B64.encode(self.public);
        let mut inner = Map::new();
        inner.insert("key".into(), conversation_key.into());
        inner.insert("idKey".into(), id_key.clone().into());
        let answer = self.ask("associate", inner, false, PERSON_WAIT, cancelled)?;
        let id = answer.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()).ok_or(Error::Protocol("id"))?;
        Ok(Association { id: id.to_owned(), key: id_key })
    }

    /// Whether KeePassXC still knows `association` for the open database.
    pub fn test_associate(&mut self, association: &Association, cancelled: Cancelled) -> Result<(), Error> {
        let mut inner = Map::new();
        inner.insert("id".into(), association.id.clone().into());
        inner.insert("key".into(), association.key.clone().into());
        self.ask("test-associate", inner, false, ANSWER_WAIT, cancelled).map(|_| ())
    }

    /// The logins KeePassXC has for `address`. With `unlock`, a locked database makes
    /// KeePassXC ask the person to unlock it, and this waits for them; without, it is
    /// [`Error::Locked`]. None is an empty list, not an error.
    pub fn logins(
        &mut self,
        address: &str,
        association: &Association,
        unlock: bool,
        cancelled: Cancelled,
    ) -> Result<Vec<Login>, Error> {
        let mut inner = Map::new();
        inner.insert("url".into(), address.into());
        inner.insert("keys".into(), json!([{ "id": association.id, "key": association.key }]));
        let wait = if unlock { PERSON_WAIT } else { ANSWER_WAIT };
        let answer = match self.ask("get-logins", inner, unlock, wait, cancelled) {
            Err(Error::NotFound) => return Ok(Vec::new()),
            other => other?,
        };
        let entries = answer.get("entries").and_then(Value::as_array).ok_or(Error::Protocol("entries"))?;
        let text = |e: &Value, k: &str| e.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
        Ok(entries
            .iter()
            .filter_map(|e| {
                let uuid = text(e, "uuid").to_ascii_lowercase();
                valid_uuid(&uuid).then(|| Login {
                    name: text(e, "name"),
                    login: text(e, "login"),
                    password: Zeroizing::new(text(e, "password")),
                    uuid,
                })
            })
            .collect())
    }

    /// Sends a sealed request and opens the answer.
    fn ask(
        &mut self,
        action: &'static str,
        mut inner: Map<String, Value>,
        unlock: bool,
        wait: Duration,
        cancelled: Cancelled,
    ) -> Result<Map<String, Value>, Error> {
        inner.insert("action".into(), action.into());
        let nonce = random::<24>();
        let plain = Zeroizing::new(Value::Object(inner).to_string());
        let sealed =
            self.sealer.encrypt(&nonce.into(), plain.as_bytes()).map_err(|_| Error::Protocol("could not seal"))?;
        let mut request = json!({
            "action": action,
            "message": B64.encode(sealed),
            "nonce": B64.encode(nonce),
            "clientID": self.client_id,
        });
        if unlock {
            request["triggerUnlock"] = "true".into();
        }
        self.channel.send(request.to_string().as_bytes())?;
        let answer = answer_to(&mut self.channel, action, Instant::now() + wait, cancelled)?;
        check_error(&answer)?;
        let expected = increment(nonce);
        if answer.get("nonce").and_then(Value::as_str) != Some(&B64.encode(expected)) {
            return Err(Error::Protocol("nonce"));
        }
        let sealed = answer
            .get("message")
            .and_then(Value::as_str)
            .and_then(|m| B64.decode(m).ok())
            .ok_or(Error::Protocol("message"))?;
        let plain = Zeroizing::new(
            self.sealer.decrypt(&expected.into(), sealed.as_slice()).map_err(|_| Error::Protocol("could not open"))?,
        );
        let Ok(Value::Object(inner)) = serde_json::from_slice::<Value>(&plain) else {
            return Err(Error::Protocol("message"));
        };
        check_error(&inner)?;
        // The sealed answer repeats the nonce: it was sealed for this request.
        if inner.get("nonce").and_then(Value::as_str).is_some_and(|n| n != B64.encode(expected)) {
            return Err(Error::Protocol("nonce"));
        }
        if inner.get("success").and_then(Value::as_str).is_some_and(|s| s != "true") {
            return Err(Error::Protocol("success"));
        }
        Ok(inner)
    }
}

/// Reads the login a KeePassXC reference names: connects, asks for the logins saved for its
/// address (a locked database makes KeePassXC ask the person to unlock it), and takes the
/// entry with its uuid.
pub fn login(
    endpoints: &[Endpoint],
    association: &Association,
    uuid: &str,
    address: &str,
    cancelled: Cancelled,
) -> Result<Login, Error> {
    let mut session = Session::open(connect(endpoints, cancelled)?, cancelled)?;
    session
        .logins(address, association, true, cancelled)?
        .into_iter()
        .find(|l| l.uuid.eq_ignore_ascii_case(uuid))
        .ok_or(Error::NotFound)
}

/// The next answer to `action`. KeePassXC also sends signals no one asked for (the database
/// was locked or unlocked); those are skipped, a few dozen at most.
fn answer_to(
    channel: &mut impl Channel,
    action: &str,
    until: Instant,
    cancelled: Cancelled,
) -> Result<Map<String, Value>, Error> {
    for _ in 0..32 {
        let frame = channel.receive(until, cancelled)?;
        let Ok(Value::Object(answer)) = serde_json::from_slice::<Value>(&frame) else {
            return Err(Error::Protocol("not JSON"));
        };
        if answer.get("action").and_then(Value::as_str) == Some(action) {
            return Ok(answer);
        }
    }
    Err(Error::Protocol("no answer among the signals"))
}

/// KeePassXC's error codes (`BrowserAction`'s ERROR_KEEPASS_*), as [`Error`].
fn check_error(answer: &Map<String, Value>) -> Result<(), Error> {
    let code = match answer.get("errorCode") {
        Some(Value::String(s)) => s.parse::<i64>().unwrap_or(-1),
        Some(Value::Number(n)) => n.as_i64().unwrap_or(-1),
        _ if answer.contains_key("error") => -1,
        _ => return Ok(()),
    };
    Err(match code {
        1 => Error::Locked,
        6 => Error::Denied,
        8 | 10 | 11 => Error::NotAssociated,
        15 => Error::NotFound,
        _ => Error::Protocol("an error KeePassXC reported"),
    })
}

/// Adds one to a nonce read as a little-endian number, as libsodium's `sodium_increment`.
pub(crate) fn increment(mut nonce: [u8; 24]) -> [u8; 24] {
    for b in nonce.iter_mut() {
        let (v, carry) = b.overflowing_add(1);
        *b = v;
        if !carry {
            break;
        }
    }
    nonce
}

fn random<const N: usize>() -> [u8; N] {
    // crypto_box's nonce generator is the system's random source; a nonce is 24 bytes, so
    // longer values are taken a nonce at a time.
    let mut out = [0u8; N];
    for chunk in out.chunks_mut(24) {
        let n = SalsaBox::generate_nonce(&mut OsRng);
        chunk.copy_from_slice(&n[..chunk.len()]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nonce_is_incremented_as_libsodium_does() {
        let mut n = [0u8; 24];
        assert_eq!(increment(n)[0], 1);
        n[0] = 0xff;
        n[1] = 0xff;
        let next = increment(n);
        assert_eq!((next[0], next[1], next[2]), (0, 0, 1));
        assert_eq!(increment([0xff; 24]), [0; 24]);
    }

    #[test]
    fn keepassxc_error_codes_name_what_happened() {
        let err = |code: Value| check_error(json!({"error": "x", "errorCode": code}).as_object().unwrap());
        assert_eq!(err("1".into()), Err(Error::Locked));
        assert_eq!(err(6.into()), Err(Error::Denied));
        assert_eq!(err("8".into()), Err(Error::NotAssociated));
        assert_eq!(err("15".into()), Err(Error::NotFound));
        assert_eq!(err("99".into()), Err(Error::Protocol("an error KeePassXC reported")));
        assert_eq!(check_error(json!({"action": "x"}).as_object().unwrap()), Ok(()));
    }
}
