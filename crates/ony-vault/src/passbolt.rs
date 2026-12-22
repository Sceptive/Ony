// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Passbolt, read by Ony itself: it signs in to the Passbolt server with the person's own
//! OpenPGP key (GPGAuth, as Passbolt's command line client does), downloads the resources and
//! decrypts them here with the key's passphrase, as Passbolt's browser extension does. A
//! connection names its resource in `UserViaAPI` as `passbolt://<resource id>[/<name>]`.
//!
//! Both of Passbolt's formats are read: v4, whose name, user name and address are in clear and
//! whose secret is the password, alone or in JSON; and v5, whose metadata is encrypted too,
//! for the person (`user_key`) or with the organization's shared metadata key (`shared_key`),
//! itself encrypted for each person.

use std::collections::HashMap;

use pgp::composed::{Deserializable, Message, SignedSecretKey};
use pgp::types::{KeyDetails, Password};
use serde_json::Value;
use zeroize::Zeroizing;

use crate::entries::Entry;
use crate::Secret;

/// The scheme of a Passbolt reference.
pub const SCHEME: &str = "passbolt://";
/// The largest answer Ony reads.
const MOST: u64 = 200 * 1024 * 1024;

/// Where the vault is and how to open it, as the file keeps it (sealed).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Details {
    /// The server's address, such as https://passbolt.example.com.
    pub server: String,
    /// The person's private key, armored, as Passbolt gives it (Profile › Keys inspector).
    pub private_key: Secret,
    pub passphrase: Secret,
}

impl Details {
    pub fn to_text(&self) -> Zeroizing<String> {
        Zeroizing::new(
            serde_json::json!({
                "server": self.server,
                "privateKey": self.private_key.as_str(),
                "passphrase": self.passphrase.as_str(),
            })
            .to_string(),
        )
    }

    pub fn from_text(text: &str) -> Option<Details> {
        let v: Value = serde_json::from_str(text).ok()?;
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_owned();
        let details = Details {
            server: s("server"),
            private_key: Secret::new(s("privateKey")),
            passphrase: Secret::new(s("passphrase")),
        };
        (!details.server.is_empty()).then_some(details)
    }

    /// The server's name, for messages.
    pub fn server_name(&self) -> String {
        crate::http::host(&self.server)
    }
}

/// Why the vault did not open.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("\"{0}\" is not a server address")]
    BadServer(String),
    #[error("{0} is not https")]
    Insecure(String),
    #[error("the server cannot be reached: {0}")]
    Unreachable(String),
    #[error("not a private OpenPGP key: {0}")]
    BadKey(String),
    #[error("the passphrase is wrong")]
    WrongPassphrase,
    #[error("the server does not know this key")]
    UnknownKey,
    #[error("the account asks for a second step (multi-factor authentication)")]
    Mfa,
    #[error("the server said: {0}")]
    Server(String),
    #[error("the server answered something else: {0}")]
    Format(String),
    #[error("the vault has no resource {0}")]
    NoEntry(String),
    #[error("stopped")]
    Cancelled,
}

/// The person's key, its passphrase taken off once: unlocking is slow by design, and every
/// secret and v5 resource is a message to decrypt.
fn unlocked(details: &Details) -> Result<SignedSecretKey, Error> {
    let (mut key, _) =
        SignedSecretKey::from_string(details.private_key.trim()).map_err(|e| Error::BadKey(e.to_string()))?;
    let pw = Password::from(details.passphrase.as_str());
    key.primary_key.remove_password(&pw).map_err(|_| Error::WrongPassphrase)?;
    for sub in &mut key.secret_subkeys {
        sub.key.remove_password(&pw).map_err(|_| Error::WrongPassphrase)?;
    }
    Ok(key)
}

/// The text of an armored message for `key` (unlocked).
fn decrypt(armored: &str, key: &SignedSecretKey) -> Option<Zeroizing<String>> {
    let (message, _) = Message::from_string(armored.trim()).ok()?;
    let mut message = message.decrypt(&Password::empty(), key).ok()?;
    if message.is_compressed() {
        message = message.decompress().ok()?;
    }
    message.as_data_string().ok().map(Zeroizing::new)
}

/// The key's fingerprint as GPGAuth names it: 40 hex digits, upper case.
fn fingerprint(key: &SignedSecretKey) -> String {
    key.fingerprint().as_bytes().iter().map(|b| format!("{b:02X}")).collect()
}

/// What GPGAuth puts in its token header: URL-encoded, with `\+` for a space.
fn header_text(value: &str) -> Option<String> {
    let value = value.replace("\\+", " ");
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                out.push(u8::from_str_radix(value.get(i + 1..i + 3)?, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// An open vault: its resources that have a password, decrypted when asked for.
pub struct Opened {
    entries: Vec<Entry>,
    secrets: HashMap<String, String>,
    key: SignedSecretKey,
}

impl std::fmt::Debug for Opened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Opened({} entries)", self.entries.len())
    }
}

impl Opened {
    pub fn entries(&self) -> Vec<Entry> {
        self.entries.clone()
    }

    /// A resource's password and user name.
    pub fn login(&self, id: &str) -> Result<(Secret, String), Error> {
        let id = id.to_ascii_lowercase();
        let entry = self.entries.iter().find(|e| e.id == id).ok_or_else(|| Error::NoEntry(id.clone()))?;
        let sealed = self.secrets.get(&id).ok_or_else(|| Error::NoEntry(id.clone()))?;
        let plain = decrypt(sealed, &self.key).ok_or_else(|| Error::Format("a secret".into()))?;
        Ok((Secret::new(password_of(&plain)), entry.username.clone()))
    }

    /// Reads what the server sent: the resources with their secrets, the folders, and the
    /// metadata keys with the person's copy of their private part.
    pub fn read(details: &Details, resources: &Value, folders: &Value, metadata_keys: &Value) -> Result<Opened, Error> {
        Opened::read_with(unlocked(details)?, resources, folders, metadata_keys)
    }

    fn read_with(
        key: SignedSecretKey,
        resources: &Value,
        folders: &Value,
        metadata_keys: &Value,
    ) -> Result<Opened, Error> {
        // The organization's metadata keys, by id: each an OpenPGP key without a passphrase,
        // in JSON encrypted for the person.
        let mut shared: HashMap<String, SignedSecretKey> = HashMap::new();
        for k in metadata_keys.as_array().into_iter().flatten() {
            let Some(id) = k.get("id").and_then(|x| x.as_str()) else { continue };
            for p in k.get("metadata_private_keys").and_then(|x| x.as_array()).into_iter().flatten() {
                let Some(data) = p.get("data").and_then(|x| x.as_str()) else { continue };
                let Some(inner) = decrypt(data, &key) else { continue };
                let Ok(inner) = serde_json::from_str::<Value>(&inner) else { continue };
                let Some(armored) = inner.get("armored_key").and_then(|x| x.as_str()) else { continue };
                let Ok((mut metadata_key, _)) = SignedSecretKey::from_string(armored) else { continue };
                let pw = Password::from(inner.get("passphrase").and_then(|x| x.as_str()).unwrap_or(""));
                let _ = metadata_key.primary_key.remove_password(&pw);
                for sub in &mut metadata_key.secret_subkeys {
                    let _ = sub.key.remove_password(&pw);
                }
                shared.insert(id.to_ascii_lowercase(), metadata_key);
            }
        }
        let folder_names: HashMap<String, String> = folders
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|f| {
                let id = f.get("id")?.as_str()?.to_ascii_lowercase();
                let name = f.get("name").and_then(|x| x.as_str()).map(str::to_owned).or_else(|| {
                    // A v5 folder's name is in its metadata, as a resource's is.
                    metadata_of(f, &key, &shared).and_then(|m| m.get("name")?.as_str().map(str::to_owned))
                })?;
                Some((id, name))
            })
            .collect();

        let text = |v: &Value, k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_owned();
        let mut entries = Vec::new();
        let mut secrets = HashMap::new();
        for r in resources.as_array().into_iter().flatten() {
            if r.get("deleted").and_then(|x| x.as_bool()) == Some(true) {
                continue;
            }
            let Some(id) = r.get("id").and_then(|x| x.as_str()).map(str::to_ascii_lowercase) else { continue };
            let Some(secret) = r
                .get("secrets")
                .and_then(|s| s.as_array())
                .and_then(|s| s.first())
                .and_then(|s| s.get("data"))
                .and_then(|d| d.as_str())
            else {
                continue;
            };
            // Only the kinds that have a password (not notes, one-time codes alone or
            // passkeys), by the type's slug when the server says it.
            let slug = r.get("resource_type").and_then(|t| t.get("slug")).and_then(|s| s.as_str()).unwrap_or("");
            if matches!(slug, "totp" | "v5-totp-standalone" | "v5-note" | "v5-passkey" | "v5-custom-fields") {
                continue;
            }
            let (name, username, uri) = match r.get("metadata").and_then(|m| m.as_str()) {
                Some(_) => {
                    let Some(m) = metadata_of(r, &key, &shared) else { continue };
                    let uri = m
                        .get("uris")
                        .and_then(|u| u.as_array())
                        .and_then(|u| u.first())
                        .and_then(|u| u.as_str())
                        .unwrap_or_default()
                        .to_owned();
                    (text(&m, "name"), text(&m, "username"), uri)
                }
                None => (text(r, "name"), text(r, "username"), text(r, "uri")),
            };
            let group: Vec<String> = r
                .get("folder_parent_id")
                .and_then(|f| f.as_str())
                .and_then(|f| folder_names.get(&f.to_ascii_lowercase()))
                .cloned()
                .into_iter()
                .collect();
            secrets.insert(id.clone(), secret.to_owned());
            entries.push(Entry { id, title: name, username, url: uri, group, tags: Vec::new() });
        }
        entries.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()).then(a.id.cmp(&b.id)));
        Ok(Opened { entries, secrets, key })
    }
}

/// A v5 resource's or folder's metadata, decrypted with the person's key or the shared one.
fn metadata_of(item: &Value, key: &SignedSecretKey, shared: &HashMap<String, SignedSecretKey>) -> Option<Value> {
    let sealed = item.get("metadata")?.as_str()?;
    let plain = match item.get("metadata_key_type").and_then(|t| t.as_str()) {
        Some("shared_key") => {
            let id = item.get("metadata_key_id")?.as_str()?.to_ascii_lowercase();
            decrypt(sealed, shared.get(&id)?)?
        }
        _ => decrypt(sealed, key)?,
    };
    serde_json::from_str(&plain).ok()
}

/// The password in a decrypted secret: a JSON object's `password` (v4's "password and
/// description", and every v5 kind but one), or the text itself (v4's "password string" and
/// v5's).
fn password_of(plain: &str) -> String {
    match serde_json::from_str::<Value>(plain) {
        Ok(Value::Object(o)) => o.get("password").and_then(|p| p.as_str()).unwrap_or_default().to_owned(),
        _ => plain.to_owned(),
    }
}

// --- The server ------------------------------------------------------------------------------

pub use crate::http::trust_only;

/// The body of a Passbolt answer and its status: `{"header": …, "body": …}`.
fn answer(result: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<(u16, Value, Vec<String>), Error> {
    let mut response = result.map_err(|e| Error::Unreachable(e.to_string()))?;
    let status = response.status().as_u16();
    let cookies = response
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|c| c.split(';').next())
        .map(str::to_owned)
        .collect();
    let text = response
        .body_mut()
        .with_config()
        .limit(MOST)
        .read_to_string()
        .map_err(|e| Error::Unreachable(e.to_string()))?;
    let json = serde_json::from_str(&text).unwrap_or(Value::Null);
    Ok((status, json, cookies))
}

fn said(json: &Value) -> String {
    json.get("header").and_then(|h| h.get("message")).and_then(|m| m.as_str()).unwrap_or("no reason given").to_owned()
}

/// Signs in, downloads the resources and reads them. Blocking; `cancelled` is looked at
/// between the requests.
pub fn open(details: &Details, cancelled: &dyn Fn() -> bool) -> Result<Opened, Error> {
    let base = crate::http::base(&details.server).map_err(|r| match r {
        crate::http::Refused::Insecure => Error::Insecure(details.server.trim().to_owned()),
        crate::http::Refused::Bad => Error::BadServer(details.server.trim().to_owned()),
    })?;
    let key = unlocked(details)?;
    let agent = crate::http::agent().map_err(Error::Unreachable)?;
    let fp = fingerprint(&key);

    // GPGAuth: the server sends a token encrypted for the key; sending it back decrypted
    // proves the key is the person's, and the answer's cookie is the session.
    let login = format!("{base}/auth/login.json");
    let stage1 = serde_json::json!({"data": {"gpg_auth": {"keyid": fp}}});
    let response = agent.post(&login).header("Content-Type", "application/json").send(stage1.to_string());
    let mut response = response.map_err(|e| Error::Unreachable(e.to_string()))?;
    let token = response.headers().get("x-gpgauth-user-auth-token").and_then(|v| v.to_str().ok()).map(str::to_owned);
    let _ = response.body_mut().read_to_string();
    let Some(token) = token.and_then(|t| header_text(&t)) else {
        return Err(Error::UnknownKey);
    };
    let token = decrypt(&token, &key).ok_or_else(|| Error::Format("the sign-in token".into()))?;
    let parts: Vec<&str> = token.split('|').collect();
    if parts.len() != 4 || !parts[0].starts_with("gpgauthv") || parts[0] != parts[3] {
        return Err(Error::Format("the sign-in token".into()));
    }
    if cancelled() {
        return Err(Error::Cancelled);
    }
    let stage2 = serde_json::json!({"data": {"gpg_auth": {"keyid": fp, "user_token_result": token.as_str()}}});
    let (status, json, cookies) =
        answer(agent.post(&login).header("Content-Type", "application/json").send(stage2.to_string()))?;
    let session: Vec<String> = cookies.into_iter().filter(|c| c.starts_with("passbolt_session=")).collect();
    if !(200..300).contains(&status) || session.is_empty() {
        return Err(Error::Server(said(&json)));
    }
    let cookie = session.join("; ");

    let get = |path: &str| -> Result<Value, Error> {
        if cancelled() {
            return Err(Error::Cancelled);
        }
        let (status, json, _) = answer(agent.get(format!("{base}{path}")).header("Cookie", &cookie).call())?;
        match status {
            200..=299 => Ok(json.get("body").cloned().unwrap_or(Value::Null)),
            403 if json.to_string().contains("mfa") => Err(Error::Mfa),
            _ => Err(Error::Server(said(&json))),
        }
    };
    let resources = get("/resources.json?contain[secret]=1&contain[resource-type]=1")?;
    let folders = get("/folders.json").unwrap_or(Value::Null);
    // A server before Passbolt 5 has no metadata keys.
    let metadata_keys = get("/metadata/keys.json?contain[metadata_private_keys]=1").unwrap_or(Value::Null);
    Opened::read_with(key, &resources, &folders, &metadata_keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_token_header_is_decoded_as_passbolt_writes_it() {
        assert_eq!(
            header_text("-----BEGIN\\+PGP\\+MESSAGE-----%0A%0AhQGMA%2Bab").as_deref(),
            Some("-----BEGIN PGP MESSAGE-----\n\nhQGMA+ab")
        );
        assert_eq!(header_text("%zz"), None);
    }

    #[test]
    fn a_secret_is_the_password_or_holds_it() {
        assert_eq!(password_of("plain one"), "plain one");
        assert_eq!(password_of(r#"{"password":"p","description":"d"}"#), "p");
        assert_eq!(password_of(r#"{"object_type":"PASSBOLT_SECRET_DATA","password":"v5"}"#), "v5");
        assert_eq!(password_of("\"quoted\""), "\"quoted\"");
    }

    #[test]
    fn details_read_back() {
        let d = Details {
            server: "https://pb.example.test".into(),
            private_key: Secret::new("-----BEGIN PGP PRIVATE KEY BLOCK-----".into()),
            passphrase: Secret::new("p".into()),
        };
        assert_eq!(Details::from_text(&d.to_text()), Some(d.clone()));
        assert_eq!(d.server_name(), "pb.example.test");
        assert_eq!(Details::from_text("{}"), None);
    }

    #[test]
    fn what_is_not_a_key_says_so() {
        let d = Details { server: "https://x".into(), private_key: Secret::new("nope".into()), ..Default::default() };
        assert!(matches!(unlocked(&d), Err(Error::BadKey(_))));
    }
}
