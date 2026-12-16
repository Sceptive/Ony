// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! A server's files, over a [`Session`].

use std::collections::VecDeque;
use std::sync::Arc;

use crate::place::{Entry, Kind, Listing, Name, Place, PlacePath, ReadFile, WriteFile, WriteMode};
use crate::protocol::{self as p, Attrs, Reply};
use crate::session::{done, failure, Pending};
use crate::{Error, Result, Session};

/// What one request reads or writes: what every server must take.
const BLOCK: usize = 32 * 1024;
/// Requests under way at once for one file, which bounds what a copy holds in memory: 2 MB.
const WINDOW: usize = 64;

const POSIX_RENAME: &str = "posix-rename@openssh.com";
const FSYNC: &str = "fsync@openssh.com";

pub struct Remote(Arc<Session>);

impl Remote {
    pub fn new(session: Arc<Session>) -> Remote {
        Remote(session)
    }

    pub fn session(&self) -> &Arc<Session> {
        &self.0
    }

    fn handle(&self, reply: Reply) -> Result<Handle> {
        match reply {
            Reply::Handle(id) => Ok(Handle { session: self.0.clone(), id, open: true }),
            other => Err(failure(other)),
        }
    }

    fn attrs(&self, kind: u8, path: &PlacePath) -> Result<Attrs> {
        match self.0.ask(kind, |b| b.string(&path.0))? {
            Reply::Attrs(a) => Ok(a),
            other => Err(failure(other)),
        }
    }

    /// Version 3 has no code for "already there", only "failure": whether it was that.
    fn or_exists(&self, result: Result<()>, path: &PlacePath) -> Result<()> {
        match result {
            Err(Error::Server { code: p::FX_FAILURE, .. }) if self.attrs(p::LSTAT, path).is_ok() => Err(Error::Exists),
            r => r,
        }
    }
}

/// An open file or folder on the server, closed when it is dropped.
struct Handle {
    session: Arc<Session>,
    id: Vec<u8>,
    open: bool,
}

impl Handle {
    fn close(&mut self) -> Result<()> {
        self.open = false;
        self.session.done(p::CLOSE, |b| b.string(&self.id))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        if self.open {
            // Not waited for: there is nobody to tell.
            let _ = self.session.send(p::CLOSE, |b| b.string(&self.id));
        }
    }
}

fn entry(name: Name, a: &Attrs, long: &[u8]) -> Entry {
    // The type is in the mode's high bits; without a mode, in the first letter of the line.
    let kind = match (a.mode.map(|m| m & 0o170000), long.first()) {
        (Some(0o040000), _) => Kind::Folder,
        (Some(0o100000), _) => Kind::File,
        (Some(0o120000), _) => Kind::Link,
        (Some(1..), _) => Kind::Other,
        (_, Some(b'd')) => Kind::Folder,
        (_, Some(b'l')) => Kind::Link,
        (_, Some(b'b' | b'c' | b'p' | b's')) => Kind::Other,
        _ => Kind::File,
    };
    Entry {
        name,
        kind,
        size: a.size.unwrap_or(0),
        modified: a.times.map(|(_, m)| i64::from(m)),
        mode: a.mode.map(|m| m & 0o7777),
    }
}

impl Place for Remote {
    fn home(&self) -> Result<PlacePath> {
        match self.0.ask(p::REALPATH, |b| b.string(b"."))? {
            Reply::Names(mut n) if n.len() == 1 => Ok(PlacePath(n.remove(0).name)),
            Reply::Names(_) => Err(Error::Protocol("not one name for a path")),
            other => Err(failure(other)),
        }
    }

    fn roots(&self) -> Vec<PlacePath> {
        vec![PlacePath(b"/".to_vec())]
    }

    fn parent(&self, path: &PlacePath) -> Option<PlacePath> {
        let trimmed = path.0.trim_ascii_end_slashes();
        let cut = trimmed.iter().rposition(|b| *b == b'/')?;
        (trimmed.len() > 1).then(|| PlacePath(trimmed[..cut.max(1)].to_vec()))
    }

    fn join(&self, folder: &PlacePath, name: &Name) -> Result<PlacePath> {
        let mut path = folder.0.clone();
        if !path.ends_with(b"/") {
            path.push(b'/');
        }
        path.extend(name.bytes());
        Ok(PlacePath(path))
    }

    fn usable_name(&self, name: &Name) -> Name {
        name.clone()
    }

    fn list(&self, folder: &PlacePath, take: &mut dyn FnMut(Vec<Entry>) -> bool) -> Result<Listing> {
        let handle = self.handle(self.0.ask(p::OPENDIR, |b| b.string(&folder.0))?)?;
        let mut listing = Listing::default();
        loop {
            let names = match self.0.ask(p::READDIR, |b| b.string(&handle.id))? {
                Reply::Names(n) => n,
                Reply::Status { code: p::FX_EOF, .. } => return Ok(listing),
                other => return Err(failure(other)),
            };
            if names.is_empty() {
                // It would be asked again without end.
                return Err(Error::Protocol("a list with nothing in it"));
            }
            let mut batch = Vec::with_capacity(names.len());
            for n in names.into_iter().filter(|n| n.name != b"." && n.name != b"..") {
                match Name::new(n.name.clone()) {
                    Ok(name) => batch.push(entry(name, &n.attrs, &n.long)),
                    Err(_) => listing.refused.push(String::from_utf8_lossy(&n.name).into_owned()),
                }
            }
            if !batch.is_empty() && !take(batch) {
                listing.stopped = true;
                return Ok(listing);
            }
        }
    }

    fn stat(&self, path: &PlacePath, follow: bool) -> Result<Entry> {
        let attrs = self.attrs(if follow { p::STAT } else { p::LSTAT }, path)?;
        let last = path.0.trim_ascii_end_slashes().rsplit(|b| *b == b'/').next().unwrap_or_default();
        // The top has no name of its own.
        let name = Name::new(last).or_else(|_| Name::new("root"))?;
        Ok(entry(name, &attrs, b""))
    }

    fn read(&self, path: &PlacePath, from: u64) -> Result<Box<dyn ReadFile>> {
        let reply = self.0.ask(p::OPEN, |b| b.string(&path.0).u32(p::F_READ).attrs(&Attrs::default()))?;
        let handle = self.handle(reply)?;
        // How far to read ahead; a server that does not say is read a block at a time.
        let size = match self.0.ask(p::FSTAT, |b| b.string(&handle.id))? {
            Reply::Attrs(a) => a.size.unwrap_or(0),
            _ => 0,
        };
        Ok(Box::new(Reading { handle, size, next: from, ahead: VecDeque::new(), ended: false }))
    }

    fn write(&self, path: &PlacePath, how: WriteMode, mode: Option<u32>) -> Result<Box<dyn WriteFile>> {
        let (flags, at) = match how {
            WriteMode::New => (p::F_WRITE | p::F_CREAT | p::F_EXCL, 0),
            WriteMode::Over => (p::F_WRITE | p::F_CREAT | p::F_TRUNC, 0),
            WriteMode::From(at) => (p::F_WRITE, at),
        };
        let attrs = Attrs { mode: mode.map(|m| m & 0o777), ..Attrs::default() };
        let reply = self.0.ask(p::OPEN, |b| b.string(&path.0).u32(flags).attrs(&attrs))?;
        let handle = match self.handle(reply) {
            Err(e) if how == WriteMode::New => return Err(self.or_exists(Err(e), path).unwrap_err()),
            h => h?,
        };
        if let WriteMode::From(at) = how {
            match self.0.ask(p::FSTAT, |b| b.string(&handle.id))? {
                Reply::Attrs(Attrs { size: Some(size), .. }) if size >= at => {}
                Reply::Attrs(_) => return Err(Error::ShorterThanExpected),
                other => return Err(failure(other)),
            }
            // Anything past it is not known to be right.
            self.0.done(p::SETSTAT, |b| b.string(&path.0).attrs(&Attrs { size: Some(at), ..Attrs::default() }))?;
        }
        Ok(Box::new(Writing { handle, at, under_way: VecDeque::new() }))
    }

    fn make_folder(&self, path: &PlacePath) -> Result<()> {
        self.or_exists(self.0.done(p::MKDIR, |b| b.string(&path.0).attrs(&Attrs::default())), path)
    }

    fn rename(&self, from: &PlacePath, to: &PlacePath, replace: bool) -> Result<()> {
        let plain = || self.0.done(p::RENAME, |b| b.string(&from.0).string(&to.0));
        if !replace {
            // Version 3's rename must refuse a name that is taken, but some servers replace.
            if self.attrs(p::LSTAT, to).is_ok() {
                return Err(Error::Exists);
            }
            return self.or_exists(plain(), to);
        }
        if self.0.offers(POSIX_RENAME) {
            return self.0.done(p::EXTENDED, |b| b.string(POSIX_RENAME.as_bytes()).string(&from.0).string(&to.0));
        }
        // Without it nothing replaces in one step: the old file goes first. What is to
        // replace it is already whole, under its own name.
        match plain() {
            Err(Error::Server { .. }) if self.attrs(p::LSTAT, to).is_ok() => {
                self.remove_file(to)?;
                plain()
            }
            r => r,
        }
    }

    fn remove_file(&self, path: &PlacePath) -> Result<()> {
        self.0.done(p::REMOVE, |b| b.string(&path.0))
    }

    fn remove_folder(&self, path: &PlacePath) -> Result<()> {
        self.0.done(p::RMDIR, |b| b.string(&path.0))
    }

    fn set(&self, path: &PlacePath, mode: Option<u32>, modified: Option<i64>) -> Result<()> {
        // Seconds in 32 bits: a time outside them is left as it is.
        let times = modified.and_then(|m| u32::try_from(m).ok()).map(|m| (m, m));
        let attrs = Attrs { mode: mode.map(|m| m & 0o777), times, ..Attrs::default() };
        if attrs == Attrs::default() {
            return Ok(());
        }
        self.0.done(p::SETSTAT, |b| b.string(&path.0).attrs(&attrs))
    }
}

trait Slashes {
    fn trim_ascii_end_slashes(&self) -> &[u8];
}

impl Slashes for Vec<u8> {
    /// The path without slashes at its end, but for the one that is all of it.
    fn trim_ascii_end_slashes(&self) -> &[u8] {
        let mut s = &self[..];
        while s.len() > 1 && s.ends_with(b"/") {
            s = &s[..s.len() - 1];
        }
        s
    }
}

struct Reading {
    handle: Handle,
    size: u64,
    /// Where the next request starts.
    next: u64,
    ahead: VecDeque<(u64, Pending)>,
    ended: bool,
}

impl Reading {
    fn request(&self, at: u64, length: usize) -> Result<Pending> {
        self.handle.session.send(p::READ, |b| b.string(&self.handle.id).u64(at).u32(length as u32))
    }

    fn block(&self, pending: Pending, most: usize) -> Result<Option<Vec<u8>>> {
        match self.handle.session.wait(pending)? {
            Reply::Data(d) if d.is_empty() || d.len() > most => Err(Error::Protocol("a block of the wrong size")),
            Reply::Data(d) => Ok(Some(d)),
            Reply::Status { code: p::FX_EOF, .. } => Ok(None),
            other => Err(failure(other)),
        }
    }
}

impl ReadFile for Reading {
    fn next(&mut self) -> Result<Option<Vec<u8>>> {
        if self.ended {
            return Ok(None);
        }
        // As far ahead as the file is long, then one at a time to find its end.
        while self.ahead.is_empty() || (self.ahead.len() < WINDOW && self.next < self.size) {
            let pending = self.request(self.next, BLOCK)?;
            self.ahead.push_back((self.next, pending));
            self.next += BLOCK as u64;
        }
        let Some((at, pending)) = self.ahead.pop_front() else { return Ok(None) };
        let Some(mut block) = self.block(pending, BLOCK)? else {
            self.ended = true;
            self.ahead.clear();
            return Ok(None);
        };
        // A server may send less than was asked for; the rest of the block is asked for
        // again, or there would be a hole before the next one.
        while block.len() < BLOCK {
            let missing = BLOCK - block.len();
            let more = self.request(at + block.len() as u64, missing)?;
            match self.block(more, missing)? {
                Some(b) => block.extend(b),
                None => {
                    self.ended = true;
                    self.ahead.clear();
                    break;
                }
            }
        }
        Ok(Some(block))
    }
}

struct Writing {
    handle: Handle,
    at: u64,
    under_way: VecDeque<Pending>,
}

impl Writing {
    fn settle(&mut self, leave: usize) -> Result<()> {
        while self.under_way.len() > leave {
            if let Some(pending) = self.under_way.pop_front() {
                done(self.handle.session.wait(pending)?)?;
            }
        }
        Ok(())
    }
}

impl WriteFile for Writing {
    fn write(&mut self, block: &[u8]) -> Result<()> {
        for part in block.chunks(BLOCK) {
            self.settle(WINDOW - 1)?;
            let pending =
                self.handle.session.send(p::WRITE, |b| b.string(&self.handle.id).u64(self.at).string(part))?;
            self.under_way.push_back(pending);
            self.at += part.len() as u64;
        }
        Ok(())
    }

    fn checkpoint(&mut self) -> Result<()> {
        self.settle(0)?;
        let session = self.handle.session.clone();
        if session.offers(FSYNC) {
            match session.done(p::EXTENDED, |b| b.string(FSYNC.as_bytes()).string(&self.handle.id)) {
                // Some file systems cannot; the data is written all the same.
                Err(Error::Server { .. }) | Ok(()) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>, sync: bool) -> Result<()> {
        if sync {
            self.checkpoint()?;
        }
        self.settle(0)?;
        // A full disk or quota may only be told here.
        self.handle.close()
    }
}
