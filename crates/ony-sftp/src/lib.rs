// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! SFTP for Ony's file manager (docs/ONY_NFM_FEATURE_PLAN.md). The connection is the system's
//! `ssh -s <host> sftp`, so keys, jump hosts, known_hosts and askpass are `ony-ssh`'s; this
//! crate speaks the protocol over its standard input and output ([`Session`]), and puts this
//! computer's files and a server's behind one interface ([`Place`]).
//!
//! Every call waits for its answer, so callers use a thread of their own, never the window's.

mod local;
mod place;
pub mod protocol;
mod remote;
mod session;
#[cfg(feature = "test-server")]
pub mod test_server;
mod transfer;

pub use local::Local;
pub use place::{Entry, Kind, Listing, Name, Place, PlacePath, ReadFile, WriteFile, WriteMode};
pub use remote::Remote;
pub use session::{Canceller, Session, Starting};
pub use transfer::{Ask, Choice, Event, Failed, Item, Job, Progress, Question, Summary, Transfers, Work};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no such file or folder")]
    NotFound,
    #[error("permission denied")]
    Denied,
    #[error("there is already something with that name")]
    Exists,
    /// The connection is gone; the text is ssh's last words, when it had any.
    #[error("the connection ended{}", if .0.is_empty() { String::new() } else { format!(": {}", .0) })]
    Ended(String),
    /// What came first was not SFTP: a login script's output, or a server without it.
    #[error("the server did not answer with SFTP: {0}")]
    NotSftp(String),
    #[error("the server broke the SFTP protocol: {0}")]
    Protocol(&'static str),
    #[error("{message}")]
    Server { code: u32, message: String },
    /// There is less of a file than there was to go on from: going on would leave a hole.
    #[error("the file is shorter than expected")]
    ShorterThanExpected,
    #[error("a folder cannot go into itself")]
    IntoItself,
    #[error("too many folders inside one another")]
    TooDeep,
    /// Copied, but the original is not what was read any more, so a move kept it.
    #[error("the original changed while it was copied, so it was kept")]
    Changed,
    /// The destination is the source, by way of another connection.
    #[error("this is the same file, reached another way")]
    Same,
    /// A name that cannot be used in this place.
    #[error("the name cannot be used here: {0}")]
    BadName(String),
    #[error("{0}")]
    Io(std::io::Error),
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        match e.kind() {
            std::io::ErrorKind::NotFound => Error::NotFound,
            std::io::ErrorKind::PermissionDenied => Error::Denied,
            std::io::ErrorKind::AlreadyExists => Error::Exists,
            _ => Error::Io(e),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;
