// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Bitwarden, read by Ony itself: it signs in to the Bitwarden server (bitwarden.com,
//! bitwarden.eu, or a self-hosted one such as Vaultwarden) with the person's personal API key,
//! downloads the vault, and decrypts it here with the master password, as Bitwarden's own apps
//! do. Nothing has to be installed or running. A connection names its item in `UserViaAPI` as
//! `bitwarden://<item id>[/<name>]`; the id finds it, the name is for people reading the file.
//!
//! The API key (the account's Settings › Security › Keys) is what lets Ony sign in without the
//! two-step login and new-device emails a password login would ask for; the master password
//! is still what decrypts the vault, and it never leaves this machine.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use zeroize::Zeroizing;

use crate::entries::Entry;
use crate::Secret;

/// The scheme of a Bitwarden reference.
pub const SCHEME: &str = "bitwarden://";
/// Bitwarden's own servers, in the United States and the European Union.
pub const CLOUD_US: &str = "https://vault.bitwarden.com";
pub const CLOUD_EU: &str = "https://vault.bitwarden.eu";

/// What Bitwarden's servers want to know of a client: the crypto it supports depends on it.
const CLIENT_NAME: &str = "cli";
const CLIENT_VERSION: &str = "2026.11.2";
/// How long one request may take.
const TIMEOUT: Duration = Duration::from_secs(60);
/// The largest vault Ony downloads.
const MOST: u64 = 200 * 1024 * 1024;

/// Where the vault is and how to open it, as the file keeps it (sealed).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Details {
    /// The server's address, as the person knows it: empty for bitwarden.com.
    pub server: String,
    pub email: String,
    /// The personal API key: `user.<id>` and its secret.
    pub client_id: String,
    pub client_secret: Secret,
    pub password: Secret,
}

impl Details {
    /// As the sealed attribute holds it.
    pub fn to_text(&self) -> Zeroizing<String> {
        Zeroizing::new(
            serde_json::json!({
                "server": self.server,
                "email": self.email,
                "clientId": self.client_id,
                "clientSecret": self.client_secret.as_str(),
                "password": self.password.as_str(),
            })
            .to_string(),
        )
    }

    pub fn from_text(text: &str) -> Option<Details> {
        let v: Value = serde_json::from_str(text).ok()?;
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_owned();
        let details = Details {
            server: s("server"),
            email: s("email"),
            client_id: s("clientId"),
            client_secret: Secret::new(s("clientSecret")),
            password: Secret::new(s("password")),
        };
        (!details.email.is_empty()).then_some(details)
    }

    /// The server's name, for messages: "bitwarden.com", or the host of a self-hosted one.
    pub fn server_name(&self) -> String {
        let base = self.server.trim().trim_end_matches('/');
        if base.is_empty() {
            return "bitwarden.com".to_owned();
        }
        let rest = base.split_once("://").map_or(base, |(_, r)| r);
        let host = rest.split('/').next().unwrap_or(rest);
        host.strip_prefix("vault.").filter(|h| h.starts_with("bitwarden.")).unwrap_or(host).to_owned()
    }
}

/// The addresses of the identity and API services of a server, or why it cannot be used.
/// Bitwarden's own servers have them on hosts of their own; a self-hosted one under its
/// address. Plain http is refused, except on this machine, where nothing goes over a network.
pub fn endpoints(server: &str) -> Result<(String, String), Error> {
    let base = server.trim().trim_end_matches('/');
    let base = if base.is_empty() { CLOUD_US } else { base };
    let lower = base.to_ascii_lowercase();
    for (vault, region) in [(CLOUD_US, "com"), (CLOUD_EU, "eu")] {
        if lower == vault || lower == format!("https://bitwarden.{region}") {
            return Ok((format!("https://identity.bitwarden.{region}"), format!("https://api.bitwarden.{region}")));
        }
    }
    let local = |rest: &str| {
        let host = rest.split('/').next().unwrap_or("");
        let host =
            host.rsplit_once(':').filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit())).map_or(host, |(h, _)| h);
        matches!(host, "127.0.0.1" | "localhost" | "[::1]")
    };
    match lower.split_once("://") {
        Some(("https", rest)) if !rest.is_empty() => {}
        Some(("http", rest)) if local(rest) => {}
        Some(("http", _)) => return Err(Error::Insecure(base.to_owned())),
        _ => return Err(Error::BadServer(base.to_owned())),
    }
    Ok((format!("{base}/identity"), format!("{base}/api")))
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
    #[error("the server refused the API key")]
    ApiKey,
    #[error("the master password is wrong")]
    WrongPassword,
    #[error("this account cannot be opened with a master password: {0}")]
    Unsupported(String),
    #[error("the server said: {0}")]
    Server(String),
    #[error("the server answered something else: {0}")]
    Format(String),
    #[error("the vault has no item {0}")]
    NoEntry(String),
    #[error("stopped")]
    Cancelled,
}

// --- Bitwarden's encryption --------------------------------------------------------------------

mod crypto {
    use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, KeyIvInit};
    use base64::Engine;
    use hmac::{Hmac, Mac};
    use rsa::pkcs8::DecodePrivateKey;
    use sha2::Sha256;
    use zeroize::Zeroizing;

    type HmacSha256 = Hmac<Sha256>;
    type Aes256CbcDec = cbc::Decryptor<aes::Aes256>;

    /// A symmetric key: 32 bytes to encrypt with, and 32 to authenticate with (missing only
    /// from the oldest accounts' keys).
    pub struct Key {
        pub enc: Zeroizing<[u8; 32]>,
        pub mac: Option<Zeroizing<[u8; 32]>>,
    }

    impl Key {
        pub fn from_bytes(bytes: &[u8]) -> Option<Key> {
            let part = |b: &[u8]| {
                let mut k = Zeroizing::new([0u8; 32]);
                k.copy_from_slice(b);
                k
            };
            match bytes.len() {
                64 => Some(Key { enc: part(&bytes[..32]), mac: Some(part(&bytes[32..])) }),
                32 => Some(Key { enc: part(bytes), mac: None }),
                _ => None,
            }
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    pub enum Failure {
        /// Not an encrypted value Ony knows.
        Format,
        /// The authentication code does not match: the wrong key, or a damaged value.
        Mac,
    }

    fn b64(text: &str) -> Result<Vec<u8>, Failure> {
        base64::engine::general_purpose::STANDARD.decode(text.trim()).map_err(|_| Failure::Format)
    }

    /// Decrypts an "EncString": `2.<iv>|<data>|<mac>` (AES-256-CBC, HMAC-SHA256 over iv and
    /// data), or the oldest `0.<iv>|<data>` without one.
    pub fn decrypt(text: &str, key: &Key) -> Result<Zeroizing<Vec<u8>>, Failure> {
        let (kind, rest) = text.split_once('.').ok_or(Failure::Format)?;
        let parts: Vec<&str> = rest.split('|').collect();
        let (iv, data) = match (kind, parts.as_slice(), &key.mac) {
            ("2", [iv, data, mac], Some(mac_key)) => {
                let (iv, data, mac) = (b64(iv)?, b64(data)?, b64(mac)?);
                let mut m = <HmacSha256 as Mac>::new_from_slice(mac_key.as_slice()).map_err(|_| Failure::Format)?;
                m.update(&iv);
                m.update(&data);
                m.verify_slice(&mac).map_err(|_| Failure::Mac)?;
                (iv, data)
            }
            ("0", [iv, data], _) => (b64(iv)?, b64(data)?),
            _ => return Err(Failure::Format),
        };
        let iv: [u8; 16] = iv.try_into().map_err(|_| Failure::Format)?;
        let dec = Aes256CbcDec::new(key.enc.as_slice().into(), &iv.into());
        // A wrong key without a MAC shows as bad padding.
        dec.decrypt_padded_vec_mut::<Pkcs7>(&data).map(Zeroizing::new).map_err(|_| Failure::Mac)
    }

    /// Decrypts a key shared through the account's RSA key: `4.<data>` (RSA-OAEP with SHA-1),
    /// `3.` with SHA-256, or the same with an unused MAC (`6.`, `5.`).
    pub fn decrypt_rsa(text: &str, key: &rsa::RsaPrivateKey) -> Result<Zeroizing<Vec<u8>>, Failure> {
        let (kind, rest) = text.split_once('.').ok_or(Failure::Format)?;
        let data = b64(rest.split('|').next().unwrap_or(""))?;
        let padding = match kind {
            "4" | "6" => rsa::Oaep::new::<sha1::Sha1>(),
            "3" | "5" => rsa::Oaep::new::<sha2::Sha256>(),
            _ => return Err(Failure::Format),
        };
        key.decrypt(padding, &data).map(Zeroizing::new).map_err(|_| Failure::Mac)
    }

    pub fn private_key(der: &[u8]) -> Result<rsa::RsaPrivateKey, Failure> {
        rsa::RsaPrivateKey::from_pkcs8_der(der).map_err(|_| Failure::Format)
    }

    /// How a master key is derived from the master password.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Kdf {
        Pbkdf2 {
            iterations: u32,
        },
        /// Memory in MiB.
        Argon2id {
            iterations: u32,
            memory: u32,
            parallelism: u32,
        },
    }

    /// The master key: PBKDF2-SHA256 with the email as salt, or Argon2id with its SHA-256.
    pub fn master_key(password: &str, salt: &str, kdf: Kdf) -> Option<Zeroizing<[u8; 32]>> {
        let mut out = Zeroizing::new([0u8; 32]);
        match kdf {
            Kdf::Pbkdf2 { iterations } if iterations > 0 => {
                pbkdf2::pbkdf2_hmac::<Sha256>(password.as_bytes(), salt.as_bytes(), iterations, out.as_mut_slice())
            }
            Kdf::Argon2id { iterations, memory, parallelism } => {
                use sha2::Digest;
                let salt = Sha256::digest(salt.as_bytes());
                let params = argon2::Params::new(memory.checked_mul(1024)?, iterations, parallelism, Some(32)).ok()?;
                argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params)
                    .hash_password_into(password.as_bytes(), &salt, out.as_mut_slice())
                    .ok()?
            }
            _ => return None,
        }
        Some(out)
    }

    /// The master key stretched into an encryption and a MAC key (HKDF-Expand with SHA-256).
    pub fn stretch(master: &[u8; 32]) -> Key {
        let hk = hkdf::Hkdf::<Sha256>::from_prk(master).expect("32 bytes is a valid PRK");
        let (mut enc, mut mac) = (Zeroizing::new([0u8; 32]), Zeroizing::new([0u8; 32]));
        hk.expand(b"enc", enc.as_mut_slice()).expect("32 bytes");
        hk.expand(b"mac", mac.as_mut_slice()).expect("32 bytes");
        Key { enc, mac: Some(mac) }
    }
}

use crypto::{Failure, Kdf, Key};

/// A field of a JSON object by its name in any case: the servers answer some in PascalCase,
/// others in camelCase, and that has changed between versions.
fn field<'a>(v: &'a Value, name: &str) -> Option<&'a Value> {
    let o = v.as_object()?;
    o.get(name)
        .or_else(|| o.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v))
        .filter(|v| !v.is_null())
}

fn text<'a>(v: &'a Value, name: &str) -> Option<&'a str> {
    field(v, name).and_then(|x| x.as_str())
}

fn number(v: &Value, name: &str) -> Option<u32> {
    field(v, name).and_then(|x| x.as_u64()).and_then(|n| u32::try_from(n).ok())
}

/// The key derivation and the vault key the server sent at sign-in.
fn unlock_of(token: &Value) -> Result<(Kdf, Option<String>, String), Error> {
    let options = field(token, "UserDecryptionOptions");
    let unlock = options.and_then(|o| field(o, "MasterPasswordUnlock"));
    if options.and_then(|o| field(o, "HasMasterPassword")).and_then(|x| x.as_bool()) == Some(false) {
        return Err(Error::Unsupported(
            "the account has no master password (it signs in through single sign-on)".into(),
        ));
    }
    let kdf_of = |v: &Value, kind: &str, it: &str, mem: &str, par: &str| match number(v, kind) {
        Some(0) => Some(Kdf::Pbkdf2 { iterations: number(v, it)? }),
        Some(1) => {
            Some(Kdf::Argon2id { iterations: number(v, it)?, memory: number(v, mem)?, parallelism: number(v, par)? })
        }
        _ => None,
    };
    let kdf = unlock
        .and_then(|u| field(u, "Kdf"))
        .and_then(|k| kdf_of(k, "KdfType", "Iterations", "Memory", "Parallelism"))
        .or_else(|| kdf_of(token, "Kdf", "KdfIterations", "KdfMemory", "KdfParallelism"))
        .ok_or_else(|| Error::Format("no key derivation".into()))?;
    let salt = unlock.and_then(|u| text(u, "Salt")).map(str::to_owned);
    let key = unlock
        .and_then(|u| text(u, "MasterKeyEncryptedUserKey"))
        .or_else(|| text(token, "Key"))
        .ok_or_else(|| Error::Unsupported("the server sent no vault key".into()))?
        .to_owned();
    Ok((kdf, salt, key))
}

/// An open vault: its login items, decrypted. Their secrets are wiped when it is dropped.
pub struct Opened {
    entries: Vec<Entry>,
    logins: HashMap<String, (Secret, String)>,
}

impl std::fmt::Debug for Opened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Opened({} entries)", self.entries.len())
    }
}

impl Opened {
    /// The login items, without their passwords, by name.
    pub fn entries(&self) -> Vec<Entry> {
        self.entries.clone()
    }

    /// An item's password and user name.
    pub fn login(&self, id: &str) -> Result<(Secret, String), Error> {
        self.logins.get(&id.to_ascii_lowercase()).cloned().ok_or_else(|| Error::NoEntry(id.to_owned()))
    }

    /// Decrypts what the server sent at sign-in (`token`) and in the sync (`sync`) with the
    /// master password. Items that do not decrypt are left out; the vault key not decrypting
    /// means the password is wrong.
    pub fn decrypt(email: &str, password: &str, token: &Value, sync: &Value) -> Result<Opened, Error> {
        let (kdf, salt, sealed) = unlock_of(token)?;
        let salt = salt.unwrap_or_else(|| email.trim().to_lowercase());
        let master = crypto::master_key(password, &salt, kdf).ok_or_else(|| Error::Format("key derivation".into()))?;
        let user_key = match sealed.split_once('.').map(|(k, _)| k) {
            Some("0") => crypto::decrypt(&sealed, &Key { enc: master.clone(), mac: None }),
            _ => crypto::decrypt(&sealed, &crypto::stretch(&master)),
        }
        .map_err(|e| {
            if e == Failure::Mac {
                Error::WrongPassword
            } else {
                Error::Format("the vault key".into())
            }
        })?;
        let user_key = Key::from_bytes(&user_key).ok_or_else(|| Error::Format("the vault key".into()))?;

        let profile = field(sync, "profile").ok_or_else(|| Error::Format("no profile".into()))?;
        // The account's RSA key opens the keys of its organizations.
        let private = text(profile, "privateKey")
            .and_then(|p| crypto::decrypt(p, &user_key).ok())
            .and_then(|der| crypto::private_key(&der).ok());
        let mut orgs: HashMap<String, (Key, String)> = HashMap::new();
        for org in field(profile, "organizations").and_then(|o| o.as_array()).into_iter().flatten() {
            let (Some(id), Some(sealed), Some(private)) = (text(org, "id"), text(org, "key"), private.as_ref()) else {
                continue;
            };
            if let Some(key) = crypto::decrypt_rsa(sealed, private).ok().and_then(|k| Key::from_bytes(&k)) {
                orgs.insert(id.to_ascii_lowercase(), (key, text(org, "name").unwrap_or_default().to_owned()));
            }
        }
        let string = |sealed: Option<&str>, key: &Key| -> Option<Zeroizing<String>> {
            let bytes = crypto::decrypt(sealed?, key).ok()?;
            String::from_utf8(bytes.to_vec()).ok().map(Zeroizing::new)
        };
        let folders: HashMap<String, String> = field(sync, "folders")
            .and_then(|f| f.as_array())
            .into_iter()
            .flatten()
            .filter_map(|f| {
                Some((text(f, "id")?.to_ascii_lowercase(), string(text(f, "name"), &user_key)?.to_string()))
            })
            .collect();

        let mut entries = Vec::new();
        let mut logins = HashMap::new();
        for c in field(sync, "ciphers").and_then(|c| c.as_array()).into_iter().flatten() {
            // Logins only, and not those in the trash.
            if number(c, "type") != Some(1) || field(c, "deletedDate").is_some() {
                continue;
            }
            let Some(id) = text(c, "id").map(str::to_ascii_lowercase) else { continue };
            let org = text(c, "organizationId").map(str::to_ascii_lowercase);
            let owner = match &org {
                Some(o) => match orgs.get(o) {
                    Some((key, _)) => key,
                    None => continue,
                },
                None => &user_key,
            };
            // An item may have a key of its own, sealed with its owner's.
            let own = text(c, "key").map(|k| crypto::decrypt(k, owner).ok().and_then(|b| Key::from_bytes(&b)));
            let key = match &own {
                Some(Some(k)) => k,
                Some(None) => continue,
                None => owner,
            };
            let Some(name) = string(text(c, "name"), key) else { continue };
            let login = field(c, "login");
            let get = |n: &str| login.and_then(|l| string(text(l, n), key));
            let url = login
                .and_then(|l| field(l, "uris"))
                .and_then(|u| u.as_array())
                .and_then(|u| u.iter().find_map(|x| string(text(x, "uri"), key)))
                .or_else(|| get("uri"))
                .map(|u| u.to_string())
                .unwrap_or_default();
            let username = get("username").map(|u| u.to_string()).unwrap_or_default();
            let mut group = Vec::new();
            if let Some((_, org_name)) = org.as_ref().and_then(|o| orgs.get(o)) {
                group.push(org_name.clone());
            }
            if let Some(f) = text(c, "folderId").and_then(|f| folders.get(&f.to_ascii_lowercase())) {
                group.push(f.clone());
            }
            let password = get("password").map(|p| Secret::new(p.to_string())).unwrap_or_default();
            logins.insert(id.clone(), (password, username.clone()));
            entries.push(Entry { id, title: name.to_string(), username, url, group, tags: Vec::new() });
        }
        entries.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()).then(a.id.cmp(&b.id)));
        Ok(Opened { entries, logins })
    }
}

// --- The server ------------------------------------------------------------------------------

static EXTRA_ROOT: std::sync::Mutex<Option<Vec<u8>>> = std::sync::Mutex::new(None);

/// For tests: trust this certificate (PEM) instead of the system's, for a test server's own.
#[doc(hidden)]
pub fn trust_only(pem: Option<Vec<u8>>) {
    *EXTRA_ROOT.lock().unwrap_or_else(|e| e.into_inner()) = pem;
}

fn agent() -> Result<ureq::Agent, Error> {
    use ureq::tls::{Certificate, RootCerts, TlsConfig};
    let roots = match EXTRA_ROOT.lock().unwrap_or_else(|e| e.into_inner()).as_deref() {
        Some(pem) => RootCerts::Specific(Arc::new(vec![
            Certificate::from_pem(pem).map_err(|e| Error::Unreachable(e.to_string()))?
        ])),
        None => RootCerts::PlatformVerifier,
    };
    Ok(ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(TIMEOUT))
        .max_redirects(0)
        .user_agent(format!("Ony/{}", env!("CARGO_PKG_VERSION")))
        .tls_config(TlsConfig::builder().root_certs(roots).build())
        .build()
        .into())
}

/// The status and the JSON of an answer.
fn answer(result: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<(u16, Value), Error> {
    let mut response = result.map_err(|e| Error::Unreachable(e.to_string()))?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .with_config()
        .limit(MOST)
        .read_to_string()
        .map_err(|e| Error::Unreachable(e.to_string()))?;
    let json = serde_json::from_str(&body).unwrap_or(Value::Null);
    if !(200..300).contains(&status) && json.is_null() {
        let start: String = body.chars().take(200).collect();
        return Err(Error::Server(format!("HTTP {status} {start}")));
    }
    Ok((status, json))
}

/// What the server said went wrong.
fn complaint(json: &Value) -> String {
    fn said(t: Option<&str>) -> Option<&str> {
        t.map(str::trim).filter(|t| !t.is_empty())
    }
    said(field(json, "ErrorModel").and_then(|m| text(m, "Message")))
        .or_else(|| said(text(json, "error_description")))
        .or_else(|| said(text(json, "message")))
        .or_else(|| said(text(json, "error")))
        .unwrap_or("no reason given")
        .to_owned()
}

/// The device type Bitwarden's server records: its command line client on this system.
fn device_type() -> &'static str {
    if cfg!(windows) {
        "23"
    } else if cfg!(target_os = "macos") {
        "24"
    } else {
        "25"
    }
}

/// A new id for this installation, as Bitwarden's apps make theirs.
pub fn new_device_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Signs in, downloads the vault and decrypts it. `device` is this installation's id, the
/// same each time, so the account lists one device for Ony rather than one per connection.
/// Blocking; `cancelled` is looked at between the requests and before decrypting.
pub fn open(details: &Details, device: &str, cancelled: &dyn Fn() -> bool) -> Result<Opened, Error> {
    let (identity, api) = endpoints(&details.server)?;
    let agent = agent()?;
    fn headers<B>(r: ureq::RequestBuilder<B>) -> ureq::RequestBuilder<B> {
        r.header("Bitwarden-Client-Name", CLIENT_NAME).header("Bitwarden-Client-Version", CLIENT_VERSION)
    }
    let device_name = format!("Ony on {}", if cfg!(target_os = "macos") { "macOS" } else { std::env::consts::OS });
    let form = [
        ("grant_type", "client_credentials"),
        ("scope", "api"),
        ("client_id", details.client_id.trim()),
        ("client_secret", details.client_secret.trim()),
        ("deviceType", device_type()),
        ("deviceIdentifier", device),
        ("deviceName", &device_name),
    ];
    let (status, token) = answer(headers(agent.post(format!("{identity}/connect/token"))).send_form(form))?;
    match status {
        200..=299 => {}
        // Bitwarden's servers say invalid_client; Vaultwarden says which half is wrong.
        400 | 401
            if matches!(text(&token, "error"), Some("invalid_client" | "invalid_grant"))
                || ["client_id", "client_secret"].iter().any(|k| complaint(&token).contains(k)) =>
        {
            return Err(Error::ApiKey)
        }
        _ => return Err(Error::Server(complaint(&token))),
    }
    let access = text(&token, "access_token").ok_or_else(|| Error::Format("no access token".into()))?;
    if cancelled() {
        return Err(Error::Cancelled);
    }
    let (status, sync) = answer(
        headers(agent.get(format!("{api}/sync?excludeDomains=true")))
            .header("Authorization", format!("Bearer {access}"))
            .call(),
    )?;
    if !(200..300).contains(&status) {
        return Err(Error::Server(complaint(&sync)));
    }
    if cancelled() {
        return Err(Error::Cancelled);
    }
    Opened::decrypt(&details.email, &details.password, &token, &sync)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_have_their_services_where_bitwarden_puts_them() {
        let e = |s: &str| endpoints(s).map(|(i, a)| format!("{i} {a}"));
        assert_eq!(e("").unwrap(), "https://identity.bitwarden.com https://api.bitwarden.com");
        assert_eq!(e("https://vault.bitwarden.eu/").unwrap(), "https://identity.bitwarden.eu https://api.bitwarden.eu");
        assert_eq!(
            e("https://bw.example.test/").unwrap(),
            "https://bw.example.test/identity https://bw.example.test/api"
        );
        assert_eq!(e("http://127.0.0.1:8080").unwrap(), "http://127.0.0.1:8080/identity http://127.0.0.1:8080/api");
        assert_eq!(e("http://bw.example.test"), Err(Error::Insecure("http://bw.example.test".into())));
        assert!(matches!(e("bw.example.test"), Err(Error::BadServer(_))));
        assert!(matches!(e("http://localhost.example.test"), Err(Error::Insecure(_))));
    }

    #[test]
    fn details_read_back_and_name_their_server() {
        let d = Details {
            server: "https://vault.bitwarden.eu".into(),
            email: "a@example.test".into(),
            client_id: "user.1".into(),
            client_secret: Secret::new("s".into()),
            password: Secret::new("p".into()),
        };
        assert_eq!(Details::from_text(&d.to_text()), Some(d.clone()));
        assert_eq!(d.server_name(), "bitwarden.eu");
        assert_eq!(Details { server: String::new(), ..d.clone() }.server_name(), "bitwarden.com");
        assert_eq!(
            Details { server: "https://bw.example.test:8443/x".into(), ..d }.server_name(),
            "bw.example.test:8443"
        );
        assert_eq!(Details::from_text("{}"), None);
    }

    #[test]
    fn fields_are_found_in_either_case() {
        let v = serde_json::json!({"Key": "a", "kdfIterations": 5, "Nothing": null});
        assert_eq!(text(&v, "key"), Some("a"));
        assert_eq!(number(&v, "KdfIterations"), Some(5));
        assert_eq!(field(&v, "nothing"), None);
    }

    #[test]
    fn a_wrong_key_is_told_from_a_damaged_value() {
        let key = Key::from_bytes(&[7u8; 64]).unwrap();
        assert_eq!(crypto::decrypt("2.!!|AAAA|AAAA", &key).err(), Some(Failure::Format), "not base64");
        assert_eq!(crypto::decrypt("2.AAAA|AAAA", &key).err(), Some(Failure::Format), "no MAC");
        let iv = "AAAAAAAAAAAAAAAAAAAAAA==";
        assert_eq!(crypto::decrypt(&format!("2.{iv}|AAAAAAAAAAAAAAAAAAAAAA==|AAAA"), &key).err(), Some(Failure::Mac));
        assert_eq!(crypto::decrypt("9.x", &key).err(), Some(Failure::Format));
    }
}
