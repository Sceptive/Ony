// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! What a pane shows and a copy goes between: this computer ([`crate::Local`]) or a server
//! ([`crate::Remote`]), behind one interface, so that a copy is written once and server to
//! server is not a case of its own.

use crate::{Error, Result};

/// A file's name, without any folder. Bytes, because a server's names need not be UTF-8: what
/// is sent back to it is what it sent.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Name(Vec<u8>);

impl Name {
    /// A name from anywhere, a server above all. Refused when it is not a name at all but a
    /// way out of the folder it is said to be in. What else a name may not be depends on the
    /// place it is used in, which checks it in [`Place::join`].
    pub fn new(bytes: impl Into<Vec<u8>>) -> Result<Name> {
        let bytes = bytes.into();
        if matches!(&bytes[..], b"" | b"." | b"..") || bytes.iter().any(|b| matches!(b, b'/' | 0)) {
            return Err(Error::BadName(String::from_utf8_lossy(&bytes).into_owned()));
        }
        Ok(Name(bytes))
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    /// For reading, not for use as a name: bytes that are not UTF-8 are replaced.
    pub fn display(&self) -> String {
        String::from_utf8_lossy(&self.0).into_owned()
    }
}

/// A full path in one place. It means nothing in another.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PlacePath(pub(crate) Vec<u8>);

impl PlacePath {
    /// A path a person typed, or one kept from last time.
    pub fn new(text: &str) -> PlacePath {
        PlacePath(text.as_bytes().to_vec())
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn display(&self) -> String {
        String::from_utf8_lossy(&self.0).into_owned()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    /// A symbolic link, whatever it points to.
    Link,
    /// A device, a pipe, a socket: shown, never copied.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: Name,
    pub kind: Kind,
    pub size: u64,
    /// Seconds since 1970.
    pub modified: Option<i64>,
    /// The Unix permission bits, without the type; None where there are none (Windows).
    pub mode: Option<u32>,
}

/// What a listing ended with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    /// Names that were refused, as they read: the pane says they are there.
    pub refused: Vec<String>,
    /// The caller stopped it before the end.
    pub stopped: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteMode {
    /// The file must not be there yet.
    New,
    /// Over what is there, from the start.
    Over,
    /// On with a file that has this many bytes already.
    From(u64),
}

/// A file being read, from its start or where it was opened, a block at a time.
pub trait ReadFile: Send {
    /// The next block, never empty; None at the end.
    fn next(&mut self) -> Result<Option<Vec<u8>>>;
}

/// A file being written. Dropped without [`WriteFile::finish`], what was written may be
/// incomplete.
pub trait WriteFile: Send {
    /// Adds a block. An error may be an earlier block's: blocks are under way while this
    /// returns.
    fn write(&mut self, block: &[u8]) -> Result<()>;
    /// Waits until everything so far is written, and on the disk where the place can say so.
    fn checkpoint(&mut self) -> Result<()>;
    /// Waits until everything is written; with `sync`, as [`WriteFile::checkpoint`] does.
    fn finish(self: Box<Self>, sync: bool) -> Result<()>;
}

pub trait Place: Send + Sync {
    /// Where a pane starts.
    fn home(&self) -> Result<PlacePath>;
    /// The tops of the place: `/`, or the drives.
    fn roots(&self) -> Vec<PlacePath>;
    /// The folder `path` is in; None at a top.
    fn parent(&self, path: &PlacePath) -> Option<PlacePath>;
    /// `name` in `folder`. Refused when the place cannot hold such a name, or would take it
    /// for something else.
    fn join(&self, folder: &PlacePath, name: &Name) -> Result<PlacePath>;
    /// A name this place can hold, close to one it cannot.
    fn usable_name(&self, name: &Name) -> Name;

    /// Gives a folder's entries to `take` as they are read; `take` returns false to stop.
    fn list(&self, folder: &PlacePath, take: &mut dyn FnMut(Vec<Entry>) -> bool) -> Result<Listing>;
    /// What is at `path`, the name being the last part of it. With `follow`, a link is what
    /// it points to.
    fn stat(&self, path: &PlacePath, follow: bool) -> Result<Entry>;

    fn read(&self, path: &PlacePath, from: u64) -> Result<Box<dyn ReadFile>>;
    /// `mode` is for a new file, where the place has permissions.
    fn write(&self, path: &PlacePath, how: WriteMode, mode: Option<u32>) -> Result<Box<dyn WriteFile>>;

    fn make_folder(&self, path: &PlacePath) -> Result<()>;
    /// Renames within the place. Without `replace`, something already at `to` is
    /// [`Error::Exists`] and stays.
    fn rename(&self, from: &PlacePath, to: &PlacePath, replace: bool) -> Result<()>;
    /// Removes a file, or a link and not what it points to.
    fn remove_file(&self, path: &PlacePath) -> Result<()>;
    /// Removes an empty folder.
    fn remove_folder(&self, path: &PlacePath) -> Result<()>;
    /// Sets the permissions and the modification time, those given and that the place has.
    fn set(&self, path: &PlacePath, mode: Option<u32>, modified: Option<i64>) -> Result<()>;
}

#[cfg(test)]
mod tests {
    use super::Name;

    #[test]
    fn a_name_that_leads_elsewhere_is_not_a_name() {
        for bad in ["", ".", "..", "../x", "/etc/passwd", "a/b", "a\0b"] {
            assert!(Name::new(bad).is_err(), "{bad:?}");
        }
        for good in ["...", ".profile", "a b", "a\\b", "-rf"] {
            assert!(Name::new(good).is_ok(), "{good:?}");
        }
        assert_eq!(Name::new(&b"caf\xe9"[..]).unwrap().bytes(), b"caf\xe9");
    }
}
