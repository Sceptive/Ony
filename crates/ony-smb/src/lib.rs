// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! SMB for Ony's file manager (README.md, "SMB file shares"): Windows shares, Samba and NAS boxes,
//! SMB 2 and 3, through the pure-Rust `smb2` crate. Nothing is mounted.
//!
//! One connection sees every share of its server. A path is `/<share>/<folder>/…`, and `/`
//! lists the shares, so a pane browses them as the top folder.
//!
//! Every call waits for its answer, as [`Place`] asks, so callers use a thread of their own,
//! never the window's. The connection owns a small tokio runtime with one worker, which runs
//! `smb2`'s own tasks; callers wait on it from their threads.
//!
//! Security, all fixed: signing is always required (`smb2` refuses an unsigned or wrongly
//! signed answer), a guest session given in place of the account is refused, DFS referrals
//! are followed only to the same server, there is no SMB 1, and encryption is required
//! unless the connection says otherwise ([`Encrypt`]).

use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use ony_sftp::{Entry, Error, Kind, Listing, Name, Place, PlacePath, ReadFile, Result, WriteFile, WriteMode};

/// The port SMB is on, unless the connection says.
pub const PORT: u16 = 445;

/// How much a read asks for at once; `smb2` splits it into pipelined requests.
const BLOCK: u64 = 4 << 20;

/// Whether the session must be encrypted, from the connection's `OnySmbEncrypt`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Encrypt {
    /// Encrypted, or no connection: the default.
    #[default]
    Require,
    /// Encrypted where the server can; a share reached without it says so.
    Prefer,
    /// As the server decides, and nothing said.
    Off,
}

impl Encrypt {
    /// The attribute's value; anything else, empty included, is the default.
    pub fn from_attr(value: &str) -> Encrypt {
        match value.trim().to_ascii_lowercase().as_str() {
            "prefer" => Encrypt::Prefer,
            "off" => Encrypt::Off,
            _ => Encrypt::Require,
        }
    }

    pub fn attr(self) -> &'static str {
        match self {
            Encrypt::Require => "require",
            Encrypt::Prefer => "prefer",
            Encrypt::Off => "off",
        }
    }
}

/// What to connect to, and as whom.
#[derive(Clone, Default)]
pub struct Config {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
    pub domain: String,
    pub encrypt: Encrypt,
    /// Where to start: a share, and a folder in it.
    pub share: Option<String>,
    pub folder: Option<String>,
    /// How long the connect may take; zero is ten seconds.
    pub timeout: Duration,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &"<hidden>")
            .field("domain", &self.domain)
            .field("encrypt", &self.encrypt)
            .field("share", &self.share)
            .field("folder", &self.folder)
            .finish()
    }
}

/// Why a connection was not made, in words a pane can say with the fix.
#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    /// SMB here signs in as an account; an empty name would be a guest.
    #[error("a user name is needed")]
    NoUser,
    #[error("the user name or password was not accepted")]
    SignIn,
    /// The server answered as a guest, not as the account: a wrong password on some servers,
    /// or someone in between.
    #[error("the server signed in as a guest instead of the account")]
    Guest,
    /// The server cannot encrypt, and the connection requires it.
    #[error("the server cannot encrypt the connection")]
    Encryption,
    #[error("{0}")]
    Unreachable(String),
    #[error("{0}")]
    Other(String),
}

/// A connection to one server, every share of it.
pub struct Smb {
    runtime: Option<tokio::runtime::Runtime>,
    inner: tokio::sync::Mutex<Inner>,
    start: PlacePath,
    encrypt: Encrypt,
    /// Shares reached without encryption, as they are named.
    plain: Mutex<BTreeSet<String>>,
}

struct Inner {
    client: smb2::SmbClient,
    /// Each share's tree connection, opened when first used, by the share's name in
    /// lowercase: share names are not case-sensitive.
    trees: HashMap<String, smb2::Tree>,
}

impl Smb {
    /// Signs in. Waits, so not on the window's thread.
    pub fn connect(config: &Config) -> std::result::Result<Smb, ConnectError> {
        let user = config.username.trim();
        if user.is_empty() || user.eq_ignore_ascii_case("guest") {
            return Err(ConnectError::NoUser);
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("ony-smb")
            .enable_all()
            .build()
            .map_err(|e| ConnectError::Other(e.to_string()))?;
        let port = if config.port == 0 { PORT } else { config.port };
        let host = config.host.trim();
        let addr = if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]:{port}")
        } else {
            format!("{host}:{port}")
        };
        let smb_config = smb2::ClientConfig {
            addr,
            timeout: if config.timeout.is_zero() { Duration::from_secs(10) } else { config.timeout },
            username: config.username.clone(),
            password: config.password.clone(),
            domain: config.domain.clone(),
            auto_reconnect: true,
            dfs_target_policy: smb2::DfsTargetPolicy::SameServerOnly,
            require_encryption: config.encrypt == Encrypt::Require,
            ..Default::default()
        };
        let client = runtime.block_on(smb2::SmbClient::connect(smb_config)).map_err(connect_error)?;
        Ok(Smb {
            runtime: Some(runtime),
            inner: tokio::sync::Mutex::new(Inner { client, trees: HashMap::new() }),
            start: start(config),
            encrypt: config.encrypt,
            plain: Mutex::new(BTreeSet::new()),
        })
    }

    /// The shares reached without encryption so far, with [`Encrypt::Prefer`].
    pub fn unencrypted(&self) -> Vec<String> {
        self.plain.lock().map(|p| p.iter().cloned().collect()).unwrap_or_default()
    }

    /// Whether the connection is still there (it comes back by itself after a short drop).
    /// Never waits, so a window may ask: while a call is under way, it is.
    pub fn alive(&self) -> bool {
        self.inner.try_lock().map_or(true, |inner| !inner.client.is_disconnected())
    }

    /// The server's disk shares, without the hidden ones.
    pub fn shares(&self) -> Result<Vec<String>> {
        self.wait(async {
            let mut inner = self.inner.lock().await;
            let shares = inner.client.list_shares().await.map_err(error)?;
            Ok(shares.into_iter().map(|s| s.name).filter(|n| !n.ends_with('$')).collect())
        })
    }

    fn wait<T>(&self, work: impl std::future::Future<Output = T>) -> T {
        self.runtime.as_ref().expect("until dropped").block_on(work)
    }

    fn handle(&self) -> tokio::runtime::Handle {
        self.runtime.as_ref().expect("until dropped").handle().clone()
    }

    /// The share's tree, connected when first asked for. A share that turns out not to be
    /// encrypted is noted with `Prefer`, and refused with `Require`.
    async fn tree(&self, inner: &mut Inner, share: &str) -> Result<smb2::Tree> {
        let key = share.to_lowercase();
        if let Some(tree) = inner.trees.get(&key) {
            return Ok(tree.clone());
        }
        let tree = inner.client.connect_share(share).await.map_err(error)?;
        let encrypted = tree.encrypt_data || inner.client.session().should_encrypt;
        if !encrypted {
            match self.encrypt {
                Encrypt::Require => {
                    return Err(Error::Server { code: 0, message: ConnectError::Encryption.to_string() })
                }
                Encrypt::Prefer => {
                    if let Ok(mut plain) = self.plain.lock() {
                        plain.insert(share.to_owned());
                    }
                }
                Encrypt::Off => {}
            }
        }
        inner.trees.insert(key, tree.clone());
        Ok(tree)
    }
}

impl Drop for Smb {
    fn drop(&mut self) {
        // Waits for nothing: the socket closes with the client.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

/// Where a pane starts: the share and folder the connection names, or the list of shares.
fn start(config: &Config) -> PlacePath {
    let mut start = String::from("/");
    let share = config.share.as_deref().map(|s| s.trim_matches(['/', '\\', ' '])).unwrap_or("");
    if !share.is_empty() && !share.contains(['/', '\\']) && share != "." && share != ".." {
        start.push_str(share);
        let folder = config.folder.as_deref().unwrap_or("");
        for part in folder.split(['/', '\\']).filter(|p| !p.is_empty() && *p != "." && *p != "..") {
            start.push('/');
            start.push_str(part);
        }
    }
    PlacePath::new(&start)
}

/// A path's share and the path inside it, `/` between the parts; None for `/`.
fn split(path: &PlacePath) -> Result<Option<(String, String)>> {
    let text = std::str::from_utf8(path.bytes()).map_err(|_| Error::BadName(path.display()))?;
    let mut parts = text.split('/').filter(|p| !p.is_empty());
    let Some(share) = parts.next() else { return Ok(None) };
    let mut inside = Vec::new();
    for part in std::iter::once(share).chain(parts.by_ref()) {
        if part == "." || part == ".." || part.contains(['\\', '\0']) {
            return Err(Error::BadName(part.to_owned()));
        }
        inside.push(part);
    }
    let share = inside.remove(0);
    Ok(Some((share.to_owned(), inside.join("/"))))
}

/// The share and the path inside it; `/` and a share's top are Denied, as they hold only
/// shares, or are the share itself.
fn split_inside(path: &PlacePath) -> Result<(String, String)> {
    match split(path)? {
        Some((share, inside)) if !inside.is_empty() => Ok((share, inside)),
        _ => Err(Error::Denied),
    }
}

/// `name` in `folder`. `\\` is SMB's own separator, and a name must be UTF-16, so UTF-8
/// here. The rest of what Windows forbids smb2 maps, as macOS does, so such names come back
/// as they went.
fn join(folder: &PlacePath, name: &Name) -> Result<PlacePath> {
    let text = std::str::from_utf8(name.bytes()).map_err(|_| Error::BadName(name.display()))?;
    if text.contains('\\') {
        return Err(Error::BadName(text.to_owned()));
    }
    let base = folder.display();
    let base = base.trim_end_matches('/');
    Ok(PlacePath::new(&format!("{base}/{text}")))
}

fn usable_name(name: &Name) -> Name {
    let text = name.display().replace('\\', "_");
    Name::new(text.into_bytes()).unwrap_or_else(|_| Name::new("_").expect("a name"))
}

fn seconds(time: smb2::pack::FileTime) -> Option<i64> {
    let t = time.to_system_time()?;
    Some(match t.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs_f64().ceil() as i64),
    })
}

fn kind(is_link: bool, is_directory: bool) -> Kind {
    if is_link {
        Kind::Link
    } else if is_directory {
        Kind::Folder
    } else {
        Kind::File
    }
}

fn folder_entry(name: Name) -> Entry {
    Entry { name, kind: Kind::Folder, size: 0, modified: None, mode: None }
}

fn last_name(path: &PlacePath) -> Result<Name> {
    let text = path.display();
    let last = text.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    Name::new(last.as_bytes().to_vec())
}

/// `smb2`'s errors as the file manager's.
fn error(e: smb2::Error) -> Error {
    use smb2::ErrorKind as K;
    match e.kind() {
        K::NotFound => Error::NotFound,
        K::AccessDenied | K::AuthRequired => Error::Denied,
        K::AlreadyExists => Error::Exists,
        K::ConnectionLost | K::SessionExpired | K::TimedOut => Error::Ended(e.to_string()),
        _ => Error::Server { code: status(&e), message: e.to_string() },
    }
}

fn status(e: &smb2::Error) -> u32 {
    e.status().map(|s| s.0).unwrap_or(0)
}

/// NT status codes a sign-in fails with, for a wrong name or password.
const SIGN_IN_FAILED: [u32; 4] = [0xC000_006D, 0xC000_006E, 0xC000_006A, 0xC000_0064];

fn connect_error(e: smb2::Error) -> ConnectError {
    match &e {
        smb2::Error::EncryptionRequired | smb2::Error::EncryptionUnavailable { .. } => ConnectError::Encryption,
        smb2::Error::GuestSessionRefused { .. } => ConnectError::Guest,
        smb2::Error::Auth { .. } => ConnectError::SignIn,
        smb2::Error::HostLookupFailed { .. } | smb2::Error::ConnectFailed { .. } | smb2::Error::Timeout => {
            ConnectError::Unreachable(e.to_string())
        }
        _ if SIGN_IN_FAILED.contains(&status(&e)) => ConnectError::SignIn,
        _ => ConnectError::Other(e.to_string()),
    }
}

impl Place for Smb {
    fn home(&self) -> Result<PlacePath> {
        Ok(self.start.clone())
    }

    fn roots(&self) -> Vec<PlacePath> {
        vec![PlacePath::new("/")]
    }

    fn parent(&self, path: &PlacePath) -> Option<PlacePath> {
        let text = path.display();
        let trimmed = text.trim_end_matches('/');
        if trimmed.is_empty() {
            return None;
        }
        match trimmed.rfind('/') {
            Some(0) | None => Some(PlacePath::new("/")),
            Some(i) => Some(PlacePath::new(&trimmed[..i])),
        }
    }

    fn join(&self, folder: &PlacePath, name: &Name) -> Result<PlacePath> {
        join(folder, name)
    }

    fn usable_name(&self, name: &Name) -> Name {
        usable_name(name)
    }

    fn list(&self, folder: &PlacePath, take: &mut dyn FnMut(Vec<Entry>) -> bool) -> Result<Listing> {
        let mut listing = Listing::default();
        let Some((share, inside)) = split(folder)? else {
            let mut entries = Vec::new();
            for share in self.shares()? {
                match Name::new(share.as_bytes().to_vec()) {
                    Ok(name) => entries.push(folder_entry(name)),
                    Err(_) => listing.refused.push(share),
                }
            }
            listing.stopped = !take(entries);
            return Ok(listing);
        };
        self.wait(async {
            let mut inner = self.inner.lock().await;
            let mut tree = self.tree(&mut inner, &share).await?;
            let mut reader = inner.client.open_directory_reader(&mut tree, &inside).await.map_err(error)?;
            let mut outcome = Ok(());
            loop {
                match reader.next_batch().await {
                    Ok(Some(batch)) => {
                        let mut entries = Vec::with_capacity(batch.len());
                        for e in batch {
                            if e.name == "." || e.name == ".." {
                                continue;
                            }
                            match Name::new(e.name.as_bytes().to_vec()) {
                                Ok(name) => entries.push(Entry {
                                    name,
                                    kind: kind(e.is_link(), e.is_directory),
                                    size: if e.is_directory { 0 } else { e.size },
                                    modified: seconds(e.modified),
                                    mode: None,
                                }),
                                Err(_) => listing.refused.push(e.name),
                            }
                        }
                        if !take(entries) {
                            listing.stopped = true;
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(e) => {
                        outcome = Err(error(e));
                        break;
                    }
                }
            }
            let _ = reader.close().await;
            outcome
        })?;
        Ok(listing)
    }

    fn stat(&self, path: &PlacePath, follow: bool) -> Result<Entry> {
        let Some((share, inside)) = split(path)? else {
            return Ok(folder_entry(Name::new("smb").expect("a name")));
        };
        let name = last_name(path)?;
        self.wait(async {
            let mut inner = self.inner.lock().await;
            let mut tree = self.tree(&mut inner, &share).await?;
            if inside.is_empty() {
                // A share's top: there, since the share could be reached.
                return Ok(folder_entry(name));
            }
            let mut info = inner.client.stat(&mut tree, &inside).await.map_err(error)?;
            if follow && info.is_link() {
                if let Ok(resolved) = inner.client.resolve(&mut tree, &inside).await {
                    info = resolved.info;
                }
            }
            Ok(Entry {
                name,
                kind: kind(info.is_link() && !follow, info.is_directory),
                size: if info.is_directory { 0 } else { info.size },
                modified: seconds(info.modified),
                mode: None,
            })
        })
    }

    fn read(&self, path: &PlacePath, from: u64) -> Result<Box<dyn ReadFile>> {
        let (share, inside) = split_inside(path)?;
        let reader = self.wait(async {
            let mut inner = self.inner.lock().await;
            let tree = self.tree(&mut inner, &share).await?;
            inner.client.open_file_reader(&tree, &inside).await.map_err(error)
        })?;
        let mut file = Reader { handle: self.handle(), reader: Some(reader), at: from };
        if file.reader.as_ref().is_some_and(|r| r.info().is_directory) {
            file.close();
            return Err(Error::Server { code: 0, message: "this is a folder".into() });
        }
        Ok(Box::new(file))
    }

    fn write(&self, path: &PlacePath, how: WriteMode, _mode: Option<u32>) -> Result<Box<dyn WriteFile>> {
        let (share, inside) = split_inside(path)?;
        let writer = self.wait(async {
            let mut inner = self.inner.lock().await;
            let tree = self.tree(&mut inner, &share).await?;
            match how {
                WriteMode::New => inner.client.create_file_writer_exclusive(&tree, &inside).await,
                WriteMode::Over => inner.client.create_file_writer(&tree, &inside).await,
                WriteMode::From(n) => inner.client.create_file_writer_at(&tree, &inside, n).await,
            }
            .map_err(error)
        })?;
        Ok(Box::new(Writer { handle: self.handle(), writer: Some(writer) }))
    }

    fn make_folder(&self, path: &PlacePath) -> Result<()> {
        let (share, inside) = split_inside(path)?;
        self.wait(async {
            let mut inner = self.inner.lock().await;
            let tree = self.tree(&mut inner, &share).await?;
            inner.client.create_directory(&tree, &inside).await.map_err(error)
        })
    }

    fn rename(&self, from: &PlacePath, to: &PlacePath, replace: bool) -> Result<()> {
        let (share, inside) = split_inside(from)?;
        let (to_share, to_inside) = split_inside(to)?;
        if !share.eq_ignore_ascii_case(&to_share) {
            // Another share is another disk, as far as a rename goes: a move copies.
            return Err(Error::Io(std::io::Error::from(std::io::ErrorKind::CrossesDevices)));
        }
        self.wait(async {
            let mut inner = self.inner.lock().await;
            let tree = self.tree(&mut inner, &share).await?;
            let options = smb2::RenameOptions::new().replace_if_exists(replace);
            inner.client.rename_with(&tree, &inside, &to_inside, options).await.map_err(error)
        })
    }

    fn remove_file(&self, path: &PlacePath) -> Result<()> {
        let (share, inside) = split_inside(path)?;
        self.wait(async {
            let mut inner = self.inner.lock().await;
            let mut tree = self.tree(&mut inner, &share).await?;
            let link = inner.client.stat(&mut tree, &inside).await.is_ok_and(|i| i.is_link());
            if link {
                inner.client.delete_link(&tree, &inside).await.map_err(error)
            } else {
                inner.client.delete_file(&tree, &inside).await.map_err(error)
            }
        })
    }

    fn remove_folder(&self, path: &PlacePath) -> Result<()> {
        let (share, inside) = split_inside(path)?;
        self.wait(async {
            let mut inner = self.inner.lock().await;
            let tree = self.tree(&mut inner, &share).await?;
            inner.client.delete_directory(&tree, &inside).await.map_err(error)
        })
    }

    fn set(&self, path: &PlacePath, _mode: Option<u32>, modified: Option<i64>) -> Result<()> {
        // No Unix permissions on SMB; only the time.
        let Some(seconds) = modified else { return Ok(()) };
        let (share, inside) = split_inside(path)?;
        let time = if seconds >= 0 {
            SystemTime::UNIX_EPOCH + Duration::from_secs(seconds as u64)
        } else {
            SystemTime::UNIX_EPOCH - Duration::from_secs(seconds.unsigned_abs())
        };
        self.wait(async {
            let mut inner = self.inner.lock().await;
            let tree = self.tree(&mut inner, &share).await?;
            let times = smb2::FileTimes::new().set_modified(time);
            inner.client.set_times(&tree, &inside, times).await.map_err(error)
        })
    }
}

struct Reader {
    handle: tokio::runtime::Handle,
    reader: Option<smb2::FileReader>,
    at: u64,
}

impl Reader {
    fn close(&mut self) {
        if let Some(reader) = self.reader.take() {
            let _ = self.handle.block_on(reader.close());
        }
    }
}

impl ReadFile for Reader {
    fn next(&mut self) -> Result<Option<Vec<u8>>> {
        let Some(reader) = self.reader.as_ref() else { return Ok(None) };
        let block = self.handle.block_on(reader.read_at(self.at, BLOCK)).map_err(error)?;
        if block.is_empty() {
            self.close();
            return Ok(None);
        }
        self.at += block.len() as u64;
        Ok(Some(block))
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.close();
    }
}

struct Writer {
    handle: tokio::runtime::Handle,
    writer: Option<smb2::FileWriter>,
}

impl WriteFile for Writer {
    fn write(&mut self, block: &[u8]) -> Result<()> {
        let writer = self.writer.as_mut().ok_or(Error::Ended(String::new()))?;
        self.handle.block_on(writer.write_chunk(block)).map_err(error)
    }

    fn checkpoint(&mut self) -> Result<()> {
        let writer = self.writer.as_mut().ok_or(Error::Ended(String::new()))?;
        self.handle.block_on(writer.flush_checkpoint()).map(|_| ()).map_err(error)
    }

    fn finish(mut self: Box<Self>, _sync: bool) -> Result<()> {
        // Finishing always flushes on the server, the most SMB can say about its disk.
        let writer = self.writer.take().ok_or(Error::Ended(String::new()))?;
        self.handle.block_on(writer.finish()).map(|_| ()).map_err(error)
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        // Not finished: what was written stays, which is what a stopped copy leaves.
        if let Some(writer) = self.writer.take() {
            let _ = self.handle.block_on(writer.abort());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_a_share_and_a_path_inside_it() {
        assert_eq!(split(&PlacePath::new("/")).unwrap(), None);
        assert_eq!(split(&PlacePath::new("")).unwrap(), None);
        assert_eq!(split(&PlacePath::new("/Docs")).unwrap(), Some(("Docs".into(), String::new())));
        assert_eq!(split(&PlacePath::new("/Docs/a/b.txt")).unwrap(), Some(("Docs".into(), "a/b.txt".into())));
        assert_eq!(split(&PlacePath::new("/Docs//a/")).unwrap(), Some(("Docs".into(), "a".into())));
        for bad in ["/Docs/../x", "/../x", "/Docs/a\\b", "/Docs/./x", "/.."] {
            assert!(split(&PlacePath::new(bad)).is_err(), "{bad}");
        }
        assert!(matches!(split_inside(&PlacePath::new("/Docs")), Err(Error::Denied)));
        assert!(matches!(split_inside(&PlacePath::new("/")), Err(Error::Denied)));
    }

    #[test]
    fn a_pane_starts_in_the_share_and_folder_named_or_at_the_shares() {
        let at = |share: Option<&str>, folder: Option<&str>| {
            let c = Config { share: share.map(Into::into), folder: folder.map(Into::into), ..Default::default() };
            start(&c).display()
        };
        assert_eq!(at(None, None), "/");
        assert_eq!(at(Some(""), Some("x")), "/");
        assert_eq!(at(Some("Docs"), None), "/Docs");
        assert_eq!(at(Some("\\Docs\\"), Some("a\\b/../c")), "/Docs/a/b/c");
        assert_eq!(at(Some("a/b"), None), "/");
        assert_eq!(at(Some(".."), None), "/");
    }

    #[test]
    fn encryption_reads_from_the_attribute_with_require_as_the_default() {
        assert_eq!(Encrypt::from_attr(""), Encrypt::Require);
        assert_eq!(Encrypt::from_attr("yes"), Encrypt::Require);
        assert_eq!(Encrypt::from_attr(" Prefer "), Encrypt::Prefer);
        assert_eq!(Encrypt::from_attr("OFF"), Encrypt::Off);
        for e in [Encrypt::Require, Encrypt::Prefer, Encrypt::Off] {
            assert_eq!(Encrypt::from_attr(e.attr()), e);
        }
    }

    #[test]
    fn times_are_whole_seconds() {
        let at = SystemTime::UNIX_EPOCH + Duration::from_millis(1_700_000_000_900);
        assert_eq!(seconds(smb2::pack::FileTime::from_system_time(at)), Some(1_700_000_000));
    }

    #[test]
    fn sign_in_errors_say_what_to_fix() {
        assert!(matches!(connect_error(smb2::Error::EncryptionRequired), ConnectError::Encryption));
        assert!(matches!(connect_error(smb2::Error::Timeout), ConnectError::Unreachable(_)));
        assert!(matches!(connect_error(smb2::Error::Auth { message: "x".into() }), ConnectError::SignIn));
    }

    #[test]
    fn an_account_is_needed() {
        for user in ["", "  ", "Guest", "guest"] {
            let c = Config { host: "nas.example.test".into(), username: user.into(), ..Default::default() };
            assert!(matches!(Smb::connect(&c), Err(ConnectError::NoUser)), "{user:?}");
        }
    }

    #[test]
    fn names_with_the_separator_or_not_utf8_are_refused_and_offered_another() {
        let folder = PlacePath::new("/Docs/a/");
        assert_eq!(join(&folder, &Name::new("b.txt").unwrap()).unwrap().display(), "/Docs/a/b.txt");
        assert_eq!(join(&PlacePath::new("/"), &Name::new("Docs").unwrap()).unwrap().display(), "/Docs");
        assert_eq!(join(&folder, &Name::new("who?").unwrap()).unwrap().display(), "/Docs/a/who?");
        for bad in [&b"a\\b"[..], &b"caf\xe9"[..]] {
            let name = Name::new(bad).unwrap();
            assert!(matches!(join(&folder, &name), Err(Error::BadName(_))));
            assert!(join(&folder, &usable_name(&name)).is_ok());
        }
    }
}
