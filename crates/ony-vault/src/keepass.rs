// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! KeePass databases (`.kdbx`), opened by Ony itself: the file keeps where the database is and
//! its master password ([`Details`], sealed in the connection file), each connection the uuid
//! of its entry ([`crate::Reference::KeePass`]). Nothing needs to run: KeePassXC, KeePass or
//! Strongbox may be closed, and the entries need no URL that matches the connection.
//!
//! Ony only reads the database, never writes it.

use std::path::{Path, PathBuf};

use keepass::{Database, DatabaseKey};

use crate::Secret;

/// The scheme of a KeePass reference in `UserViaAPI`. KeePassXC's name, as Shellglow writes it.
pub const SCHEME: &str = "keepassxc://";

/// An entry's uuid as Ony writes it, 32 lowercase hex digits; KeePassXC shows it the same way,
/// with or without dashes. `None` when it is not one.
pub fn normal_uuid(text: &str) -> Option<String> {
    let hex: String = text.chars().filter(|c| *c != '-').collect();
    (hex.len() == 32 && hex.chars().all(|c| c.is_ascii_hexdigit())).then(|| hex.to_ascii_lowercase())
}

/// Why the database could not be read.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("there is no database at {0}")]
    Missing(String),
    #[error("{0} could not be read: {1}")]
    Unreadable(String, String),
    #[error("the master password or key file does not open the database")]
    WrongKey,
    #[error("the key file {0} could not be read: {1}")]
    KeyFile(String, String),
    #[error("{0} is not a KeePass database Ony can read: {1}")]
    Format(String, String),
    #[error("the database has no entry {0}")]
    NoEntry(String),
}

/// What the connection file keeps to open its database, sealed under its master password.
#[derive(Clone, PartialEq, Eq)]
pub struct Details {
    /// The database, `~/…` when it is in the home folder, so that the file opens it on another
    /// Mac that keeps it in the same place (in Dropbox, say).
    pub database: String,
    /// The key file, when the database takes one besides the password.
    pub key_file: Option<String>,
    pub password: Secret,
}

impl std::fmt::Debug for Details {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Details").field("database", &self.database).field("key_file", &self.key_file).finish()
    }
}

impl Details {
    /// As the file keeps them: `{"database": …, "keyFile": …, "password": …}`.
    pub fn to_text(&self) -> Secret {
        let mut v = serde_json::json!({ "database": self.database, "password": self.password.as_str() });
        if let Some(k) = &self.key_file {
            v["keyFile"] = k.as_str().into();
        }
        Secret::new(v.to_string())
    }

    /// Reads [`Details::to_text`]; `None` for anything else.
    pub fn from_text(text: &str) -> Option<Details> {
        let v: serde_json::Value = serde_json::from_str(text).ok()?;
        let database = v.get("database")?.as_str().filter(|d| !d.trim().is_empty())?.to_owned();
        let password = Secret::new(v.get("password")?.as_str()?.to_owned());
        let key_file = v.get("keyFile").and_then(|k| k.as_str()).filter(|k| !k.trim().is_empty()).map(str::to_owned);
        Some(Details { database, key_file, password })
    }

    /// The database's file name, for showing.
    pub fn database_name(&self) -> String {
        Path::new(&self.database).file_name().map_or(self.database.clone(), |n| n.to_string_lossy().into_owned())
    }
}

/// `path` as the file keeps it: `~/…` under the home folder.
pub fn portable(path: &Path) -> String {
    if let Some(home) = home() {
        if let Ok(rest) = path.strip_prefix(&home) {
            return format!("~/{}", rest.display());
        }
    }
    path.display().to_string()
}

/// A path the file keeps, `~/` read as the home folder.
pub fn local(path: &str) -> PathBuf {
    let path = path.trim();
    match (path.strip_prefix("~/"), home()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(path),
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from)
}

/// An entry, without its password: what a list of entries shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub uuid: String,
    pub title: String,
    pub username: String,
    pub url: String,
    /// The groups it is in, outermost first, the database's own top group left out.
    pub group: Vec<String>,
    pub tags: Vec<String>,
}

/// An open database. The key derivation (Argon2, often a second or more) is over once it is
/// open; reading entries is then quick.
pub struct Opened {
    db: Database,
}

/// Opens the database `details` names. Blocking, and slow by design: KeePass makes guessing
/// its master password expensive.
pub fn open(details: &Details) -> Result<Opened, Error> {
    let path = local(&details.database);
    let shown = path.display().to_string();
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Error::Missing(shown)),
        Err(e) => return Err(Error::Unreadable(shown, e.to_string())),
    };
    let mut key = DatabaseKey::new();
    if !details.password.is_empty() {
        key = key.with_password(&details.password);
    }
    if let Some(k) = &details.key_file {
        let k = local(k);
        let shown_key = k.display().to_string();
        let mut file = std::fs::File::open(&k).map_err(|e| Error::KeyFile(shown_key.clone(), e.to_string()))?;
        key = key.with_keyfile(&mut file).map_err(|e| Error::KeyFile(shown_key, e.to_string()))?;
    }
    use keepass::error::{DatabaseKeyError as K, DatabaseOpenError as O};
    match Database::parse(&bytes, key) {
        Ok(db) => Ok(Opened { db }),
        // A wrong key shows as one, or, when the first block is decrypted before the key is
        // checked, as a decryption that does not come out (bad padding).
        Err(O::Key(K::IncorrectKey | K::EmptyKey) | O::Cryptography(_)) => Err(Error::WrongKey),
        Err(O::Io(e)) => Err(Error::Unreadable(shown, e.to_string())),
        Err(e) => Err(Error::Format(shown, e.to_string())),
    }
}

impl Opened {
    /// Every entry outside the recycle bin, by title.
    pub fn entries(&self) -> Vec<Entry> {
        let bin = self.db.meta.recyclebin_uuid.filter(|_| self.db.meta.recyclebin_enabled != Some(false));
        let root = self.db.root().id();
        let mut out: Vec<Entry> = self
            .db
            .iter_all_entries()
            .filter_map(|e| {
                let mut group = Vec::new();
                let mut g = Some(e.parent().id());
                while let Some(id) = g {
                    if Some(id.uuid()) == bin {
                        return None;
                    }
                    let x = self.db.group(id)?;
                    if id != root {
                        group.push(x.name.clone());
                    }
                    g = x.parent().map(|p| p.id());
                }
                group.reverse();
                Some(Entry {
                    uuid: e.id().uuid().simple().to_string(),
                    title: e.get_title().unwrap_or_default().to_owned(),
                    username: e.get_username().unwrap_or_default().to_owned(),
                    url: e.get_url().unwrap_or_default().to_owned(),
                    group,
                    tags: e.tags.clone(),
                })
            })
            .collect();
        out.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()).then(a.uuid.cmp(&b.uuid)));
        out
    }

    /// The password and the user name of the entry with `uuid`.
    pub fn login(&self, uuid: &str) -> Result<(Secret, String), Error> {
        let wanted = normal_uuid(uuid).ok_or_else(|| Error::NoEntry(uuid.to_owned()))?;
        let id = uuid::Uuid::parse_str(&wanted).map_err(|_| Error::NoEntry(uuid.to_owned()))?;
        let e = self.db.entry(keepass::db::EntryId::from_uuid(id)).ok_or(Error::NoEntry(wanted))?;
        Ok((
            Secret::new(e.get_password().unwrap_or_default().to_owned()),
            e.get_username().unwrap_or_default().to_owned(),
        ))
    }
}

/// The host in a URL or address as people type them: `ssh://user@web-01:22/x` → `web-01`.
fn host_of(text: &str) -> String {
    let text = text.trim();
    let rest = text.split_once("://").map_or(text, |(_, r)| r);
    let rest = rest.split(['/', '?', '#']).next().unwrap_or("");
    let rest = rest.rsplit_once('@').map_or(rest, |(_, h)| h);
    let host = if let Some(v6) = rest.strip_prefix('[') {
        v6.split(']').next().unwrap_or("")
    } else if rest.matches(':').count() == 1 {
        rest.split(':').next().unwrap_or("")
    } else {
        rest
    };
    host.to_lowercase()
}

/// How well `entry` fits a connection called `name` to `host`: 0 for not at all. The entries a
/// list offers first, best first; it never decides for the person.
pub fn fit(entry: &Entry, name: &str, host: &str) -> u32 {
    let host = host_of(host);
    let name = name.trim().to_lowercase();
    let title = entry.title.trim().to_lowercase();
    let url_host = host_of(&entry.url);
    let short = |h: &str| h.split('.').next().unwrap_or("").to_owned();
    let mut score = 0;
    if !host.is_empty() {
        if url_host == host {
            score = score.max(100);
        } else if !url_host.is_empty() && short(&url_host) == short(&host) && host.parse::<std::net::IpAddr>().is_err()
        {
            score = score.max(80);
        }
        if title == host || (!title.is_empty() && title == short(&host)) {
            score = score.max(90);
        } else if host.len() >= 3 && title.contains(&host) {
            score = score.max(60);
        }
    }
    if !name.is_empty() {
        if title == name {
            score = score.max(95);
        } else if name.len() >= 3 && (title.contains(&name) || (title.len() >= 3 && name.contains(&title))) {
            score = score.max(50);
        }
    }
    score
}

/// Whether `entry` has every word of `query` in its title, user name, URL, groups or tags.
pub fn matches(entry: &Entry, query: &str) -> bool {
    let haystack = format!(
        "{}\n{}\n{}\n{}\n{}",
        entry.title,
        entry.username,
        entry.url,
        entry.group.join("\n"),
        entry.tags.join("\n")
    )
    .to_lowercase();
    query.to_lowercase().split_whitespace().all(|w| haystack.contains(w))
}

/// Small databases for tests: entries as (uuid, group, title, user name, password, URL).
#[cfg(feature = "test-support")]
pub mod test_support {
    use super::*;

    pub type TestEntry = (&'static str, &'static str, &'static str, &'static str, &'static str, &'static str);

    /// Writes a KDBX 4 database at `path` under `password`, with a cheap key derivation so
    /// tests stay quick, and a recycle bin holding one entry titled "Deleted".
    pub fn write(path: &Path, password: &str, entries: &[TestEntry]) {
        use keepass::config::KdfConfig;
        let mut db = Database::new();
        db.config.kdf_config = KdfConfig::Aes { rounds: 10 };
        db.meta.recyclebin_enabled = Some(true);
        let mut root = db.root_mut();
        for (uuid, group, title, user, pw, url) in entries {
            let id = keepass::db::EntryId::from_uuid(uuid::Uuid::parse_str(uuid).unwrap());
            let fill = |mut e: keepass::db::EntryMut<'_>| {
                e.set_unprotected("Title", *title);
                e.set_unprotected("UserName", *user);
                e.set_protected("Password", *pw);
                e.set_unprotected("URL", *url);
            };
            if group.is_empty() {
                fill(root.add_entry_with_id(id).unwrap());
                continue;
            }
            let gid = match root.as_ref().group_by_name(group) {
                Some(g) => g.id(),
                None => {
                    let mut g = root.add_group();
                    g.name = (*group).into();
                    g.as_ref().id()
                }
            };
            fill(root.group_mut(gid).unwrap().add_entry_with_id(id).unwrap());
        }
        let mut bin = root.add_group();
        bin.name = "Recycle Bin".into();
        let bin_id = bin.as_ref().id();
        let mut gone = bin.add_entry();
        gone.set_unprotected("Title", "Deleted");
        gone.set_protected("Password", "gone");
        db.meta.recyclebin_uuid = Some(bin_id.uuid());
        let mut out = std::fs::File::create(path).unwrap();
        db.save(&mut out, DatabaseKey::new().with_password(password)).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(title: &str, url: &str) -> Entry {
        Entry {
            uuid: "0".repeat(32),
            title: title.into(),
            username: "ops".into(),
            url: url.into(),
            group: vec!["Servers".into()],
            tags: vec!["prod".into()],
        }
    }

    #[test]
    fn hosts_are_read_from_what_people_type() {
        for (text, host) in [
            ("ssh://root@Web-01.example.com:2222/x", "web-01.example.com"),
            ("https://grafana.example.com/login?x", "grafana.example.com"),
            ("web-01", "web-01"),
            ("10.0.0.5:3389", "10.0.0.5"),
            ("rdp://[fe80::1]:3389", "fe80::1"),
            ("fe80::1", "fe80::1"),
            ("", ""),
        ] {
            assert_eq!(host_of(text), host, "{text}");
        }
    }

    #[test]
    fn the_entries_that_fit_a_connection_come_first() {
        let host = "web-01.example.com";
        let by_url = fit(&entry("Whatever", "ssh://web-01.example.com"), "web", host);
        let by_name = fit(&entry("Web 01", ""), "Web 01", host);
        let by_short_host = fit(&entry("web-01", ""), "front", host);
        let by_short_url = fit(&entry("x", "https://web-01.other.lan"), "front", host);
        let partly = fit(&entry("Production web-01.example.com root", ""), "front", host);
        let none = fit(&entry("Mail", "https://mail.example.com"), "front", host);
        assert!(
            by_url > by_name && by_name > by_short_host && by_short_host > by_short_url,
            "{by_url} {by_name} {by_short_host} {by_short_url}"
        );
        assert!(by_short_url > partly && partly > 0);
        assert_eq!(none, 0);
        // Addresses are not shortened: 10.0.0.5 is not 10.1.1.1.
        assert_eq!(fit(&entry("x", "rdp://10.1.1.1"), "", "10.0.0.5"), 0);
    }

    #[test]
    fn a_search_finds_every_word_anywhere() {
        let e = entry("Web 01", "ssh://web-01");
        assert!(matches(&e, ""));
        assert!(matches(&e, "servers WEB"));
        assert!(matches(&e, "prod ops"));
        assert!(!matches(&e, "web mail"));
    }

    #[test]
    fn details_read_back_as_kept() {
        let d = Details {
            database: "~/a b.kdbx".into(),
            key_file: Some("/k".into()),
            password: Secret::new("p\"w".into()),
        };
        let back = Details::from_text(&d.to_text()).unwrap();
        assert_eq!(back, d);
        assert_eq!(back.database_name(), "a b.kdbx");
        assert!(!format!("{d:?}").contains("p\\\"w"));
        let without = Details { key_file: None, ..d };
        assert_eq!(Details::from_text(&without.to_text()).unwrap().key_file, None);
        for bad in ["", "{}", r#"{"database":"","password":"x"}"#, r#"{"database":"x"}"#, "[1]"] {
            assert_eq!(Details::from_text(bad), None, "{bad}");
        }
    }

    #[test]
    fn paths_in_the_home_folder_travel_as_tilde() {
        let Some(home) = home() else { return };
        let p = home.join("Dropbox/x.kdbx");
        assert_eq!(portable(&p), "~/Dropbox/x.kdbx");
        assert_eq!(local("~/Dropbox/x.kdbx"), p);
        assert_eq!(portable(Path::new("/Volumes/x.kdbx")), "/Volumes/x.kdbx");
        assert_eq!(local("/Volumes/x.kdbx"), PathBuf::from("/Volumes/x.kdbx"));
    }
}
