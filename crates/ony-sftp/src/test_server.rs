// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! A small SFTP server over a folder, in this process, for tests on systems without an
//! OpenSSH server, and for what a real one will not do when asked: lose the connection, fill
//! its disk, send names that are not names. Not for anything else: it has no logon, and
//! keeps a client inside its folder only against mistakes.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use crate::protocol::{self as p, Attrs, Body, Fields};
use crate::{Error, Session};

/// What goes wrong, and when.
#[derive(Clone, Default)]
pub struct Faults {
    /// Names added to every listing, as they are.
    pub extra_names: Vec<Vec<u8>>,
    /// The connection is dropped at this request, counted from 1.
    pub hang_up_at: Option<u32>,
    /// Writing past this many bytes of a file fails, as on a full disk.
    pub full_after: Option<u64>,
    /// At most this much is sent for one READ, whatever was asked.
    pub longest_read: Option<usize>,
    /// posix-rename and fsync are not offered.
    pub no_extensions: bool,
    /// A file that is not there cannot be made; those that are can be written.
    pub no_new_files: bool,
    /// A file of this name cannot be read.
    pub unreadable: Option<Vec<u8>>,
    /// Changes to files and folders are refused.
    pub read_only: bool,
    /// Each WRITE is answered this much later, as over a network: on a fast machine a
    /// pipe to this server takes a large file in less time than a progress report.
    pub write_delay: Option<Duration>,
    /// Each READDIR is answered this much later: a folder that takes a while to list.
    pub list_delay: Option<Duration>,
}

/// A session with a server of its own over `root`, which it shows as `/`.
pub fn connect(root: &Path, faults: Faults) -> Result<Session, Error> {
    let (to_server, from_client) = io::pipe()?;
    let (to_client, from_server) = io::pipe()?;
    let root = root.to_path_buf();
    std::thread::spawn(move || serve(to_server, from_server, root, faults));
    Session::over(to_client, from_client)
}

enum Open {
    File(File),
    Folder(Option<Vec<(Vec<u8>, Attrs)>>),
}

struct Server {
    root: PathBuf,
    faults: Faults,
    open: HashMap<Vec<u8>, Open>,
    opened: u32,
}

fn message(input: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut head = [0; 4];
    input.read_exact(&mut head)?;
    let mut m = vec![0; u32::from_be_bytes(head) as usize];
    input.read_exact(&mut m)?;
    Ok(m)
}

fn serve(mut input: impl Read, mut output: impl Write, root: PathBuf, faults: Faults) -> io::Result<()> {
    message(&mut input)?;
    let mut version = Body::bare(p::VERSION_REPLY).u32(p::VERSION);
    if !faults.no_extensions {
        for e in ["posix-rename@openssh.com", "fsync@openssh.com"] {
            version = version.string(e.as_bytes()).string(b"1");
        }
    }
    output.write_all(&version.packet())?;
    let mut server = Server { root, faults, open: HashMap::new(), opened: 0 };
    for count in 1.. {
        let m = message(&mut input)?;
        if server.faults.hang_up_at.is_some_and(|at| count >= at) {
            break;
        }
        output.write_all(&server.answer(&m).packet())?;
    }
    Ok(())
}

fn attrs(m: &fs::Metadata) -> Attrs {
    let t = m.file_type();
    let kind = if t.is_symlink() {
        0o120000
    } else if t.is_dir() {
        0o040000
    } else {
        0o100000
    };
    #[cfg(unix)]
    let bits = std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o7777;
    #[cfg(not(unix))]
    let bits = if t.is_dir() { 0o755 } else { 0o644 };
    let secs = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as u32);
    Attrs { size: Some(m.len()), owner: Some((0, 0)), mode: Some(kind | bits), times: Some((secs, secs)) }
}

/// A status in OpenSSH's codes, which has only "failure" for a name that is taken.
fn status(id: u32, r: io::Result<()>) -> Body {
    let (code, text) = match r.map_err(|e| e.kind()) {
        Ok(()) => (p::FX_OK, "Success"),
        Err(io::ErrorKind::NotFound) => (p::FX_NO_SUCH_FILE, "No such file"),
        Err(io::ErrorKind::PermissionDenied) => (p::FX_PERMISSION_DENIED, "Permission denied"),
        Err(io::ErrorKind::UnexpectedEof) => (p::FX_EOF, "End of file"),
        Err(_) => (p::FX_FAILURE, "Failure"),
    };
    Body::new(p::STATUS, id).u32(code).string(text.as_bytes()).string(b"")
}

fn fail<T>(kind: io::ErrorKind) -> io::Result<T> {
    Err(kind.into())
}

fn bad(_: Error) -> io::Error {
    io::ErrorKind::InvalidData.into()
}

impl Server {
    fn path(&self, sent: &[u8]) -> io::Result<PathBuf> {
        let text = std::str::from_utf8(sent).map_err(|_| io::ErrorKind::NotFound)?;
        let mut path = self.root.clone();
        for part in text.split('/').filter(|s| !s.is_empty() && *s != ".") {
            if part == ".." {
                return fail(io::ErrorKind::PermissionDenied);
            }
            path.push(part);
        }
        Ok(path)
    }

    fn file(&mut self, handle: &[u8]) -> io::Result<&mut File> {
        match self.open.get_mut(handle) {
            Some(Open::File(f)) => Ok(f),
            _ => fail(io::ErrorKind::InvalidInput),
        }
    }

    fn answer(&mut self, message: &[u8]) -> Body {
        let mut f = Fields::new(message);
        let (kind, id) = (f.u8().unwrap_or(0), f.u32().unwrap_or(0));
        self.reply(kind, id, &mut f).unwrap_or_else(|e| status(id, Err(e)))
    }

    fn reply(&mut self, kind: u8, id: u32, f: &mut Fields) -> io::Result<Body> {
        let first = f.string().map_err(bad)?.to_vec();
        let changes = [p::WRITE, p::SETSTAT, p::REMOVE, p::MKDIR, p::RMDIR, p::RENAME, p::EXTENDED];
        if self.faults.read_only && changes.contains(&kind) {
            return fail(io::ErrorKind::PermissionDenied);
        }
        let extensions = !self.faults.no_extensions;
        match kind {
            p::OPEN => {
                let flags = f.u32().map_err(bad)?;
                if self.faults.read_only && flags & p::F_WRITE != 0 {
                    return fail(io::ErrorKind::PermissionDenied);
                }
                let name = first.rsplit(|b| *b == b'/').next();
                if flags & p::F_READ != 0 && self.faults.unreadable.as_deref() == name {
                    return fail(io::ErrorKind::PermissionDenied);
                }
                if self.faults.no_new_files && flags & p::F_CREAT != 0 && !self.path(&first)?.exists() {
                    return fail(io::ErrorKind::PermissionDenied);
                }
                let file = OpenOptions::new()
                    .read(flags & p::F_READ != 0)
                    .write(flags & p::F_WRITE != 0)
                    .create(flags & p::F_CREAT != 0)
                    .truncate(flags & p::F_TRUNC != 0)
                    .create_new(flags & p::F_EXCL != 0)
                    .open(self.path(&first)?)?;
                return Ok(self.opened(id, Open::File(file)));
            }
            p::CLOSE => {
                self.open.remove(&first).ok_or(io::ErrorKind::InvalidInput)?;
            }
            p::READ => {
                let (at, want) = (f.u64().map_err(bad)?, f.u32().map_err(bad)? as usize);
                let want = self.faults.longest_read.map_or(want, |l| want.min(l));
                let file = self.file(&first)?;
                file.seek(SeekFrom::Start(at))?;
                let mut data = Vec::new();
                file.take(want as u64).read_to_end(&mut data)?;
                if data.is_empty() {
                    return fail(io::ErrorKind::UnexpectedEof);
                }
                return Ok(Body::new(p::DATA, id).string(&data));
            }
            p::WRITE => {
                if let Some(delay) = self.faults.write_delay {
                    std::thread::sleep(delay);
                }
                let (at, data) = (f.u64().map_err(bad)?, f.string().map_err(bad)?);
                if self.faults.full_after.is_some_and(|most| at + data.len() as u64 > most) {
                    return fail(io::ErrorKind::StorageFull);
                }
                let file = self.file(&first)?;
                file.seek(SeekFrom::Start(at))?;
                file.write_all(data)?;
            }
            p::LSTAT => return Ok(Body::new(p::ATTRS, id).attrs(&attrs(&fs::symlink_metadata(self.path(&first)?)?))),
            p::STAT => return Ok(Body::new(p::ATTRS, id).attrs(&attrs(&fs::metadata(self.path(&first)?)?))),
            p::FSTAT => return Ok(Body::new(p::ATTRS, id).attrs(&attrs(&self.file(&first)?.metadata()?))),
            p::SETSTAT => {
                let (path, a) = (self.path(&first)?, f.attrs().map_err(bad)?);
                if a.size.is_some() || a.times.is_some() {
                    let file = OpenOptions::new().write(true).open(&path)?;
                    if let Some(size) = a.size {
                        file.set_len(size)?;
                    }
                    if let Some((_, modified)) = a.times {
                        file.set_modified(UNIX_EPOCH + Duration::from_secs(modified.into()))?;
                    }
                }
                #[cfg(unix)]
                if let Some(mode) = a.mode {
                    fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(mode & 0o777))?;
                }
            }
            p::OPENDIR => {
                let mut names = Vec::new();
                for e in fs::read_dir(self.path(&first)?)? {
                    let e = e?;
                    names.push((e.file_name().to_string_lossy().into_owned().into_bytes(), attrs(&e.metadata()?)));
                }
                let like = attrs(&fs::metadata(&self.root)?);
                for extra in [b".".to_vec(), b"..".to_vec()].iter().chain(&self.faults.extra_names) {
                    names.push((extra.clone(), like.clone()));
                }
                return Ok(self.opened(id, Open::Folder(Some(names))));
            }
            p::READDIR => {
                if let Some(delay) = self.faults.list_delay {
                    std::thread::sleep(delay);
                }
                let Some(Open::Folder(names)) = self.open.get_mut(&first) else {
                    return fail(io::ErrorKind::InvalidInput);
                };
                let mut now = names.take().ok_or(io::ErrorKind::UnexpectedEof)?;
                // A hundred at a time, as OpenSSH does.
                let rest = now.split_off(now.len().min(100));
                *names = Some(rest).filter(|r| !r.is_empty());
                let body = Body::new(p::NAME, id).u32(now.len() as u32);
                return Ok(now.iter().fold(body, |b, (n, a)| b.string(n).string(b"").attrs(a)));
            }
            p::REALPATH => {
                let path = if first == b"." { b"/".to_vec() } else { first };
                return Ok(Body::new(p::NAME, id).u32(1).string(&path).string(b"").attrs(&Attrs::default()));
            }
            p::REMOVE => fs::remove_file(self.path(&first)?)?,
            p::MKDIR => fs::create_dir(self.path(&first)?)?,
            p::RMDIR => fs::remove_dir(self.path(&first)?)?,
            p::RENAME => {
                let (from, to) = (self.path(&first)?, self.path(f.string().map_err(bad)?)?);
                if fs::symlink_metadata(&to).is_ok() {
                    return fail(io::ErrorKind::AlreadyExists);
                }
                fs::rename(from, to)?;
            }
            p::EXTENDED if extensions && first == b"posix-rename@openssh.com" => {
                let (from, to) = (f.string().map_err(bad)?, f.string().map_err(bad)?);
                fs::rename(self.path(from)?, self.path(to)?)?;
            }
            p::EXTENDED if extensions && first == b"fsync@openssh.com" => {}
            _ => return Ok(Body::new(p::STATUS, id).u32(p::FX_OP_UNSUPPORTED).string(b"Unsupported").string(b"")),
        }
        Ok(status(id, Ok(())))
    }

    fn opened(&mut self, id: u32, what: Open) -> Body {
        self.opened += 1;
        let handle = self.opened.to_be_bytes().to_vec();
        self.open.insert(handle.clone(), what);
        Body::new(p::HANDLE, id).string(&handle)
    }
}
