// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Database connections: SQL Server, PostgreSQL, Oracle, SQLite, and MySQL and MariaDB
//! (README.md, "SQL databases").
//!
//! An engine's driver is a [`Session`]: the databases it can see, their schemas and objects,
//! and running SQL. A [`Connection`] owns a session on a thread of its own and answers on
//! channels, so a window that awaits it never waits on the network or the disk itself. What
//! a run says as it goes is [`Event`]; its values are [`Value`].
//!
//! [`readonly::verdict`] reads SQL before it is run, for a connection marked read-only.
//!
//! There is no GPUI here: the crate is tested on its own, SQLite on files made by the tests,
//! the servers only when a test names one.

mod connection;
pub mod export;
mod mysql;
#[cfg(feature = "oracle")]
mod oracle;
mod postgres;
pub use postgres::CHANGED_CERTIFICATE;
pub mod readonly;
pub mod sql_browser;
mod sqlite;
mod sqlserver;
mod value;

pub use connection::{Connection, Lookup};
pub use value::Value;

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

/// The engines Ony connects to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    SqlServer,
    Postgres,
    Oracle,
    Sqlite,
    /// MySQL and MariaDB, which speak the same protocol.
    MySql,
}

impl Engine {
    /// The engine of a connection's `Protocol` attribute, spelled as mRemoteNG spells its own
    /// protocols; `None` for one that is not a database.
    pub fn from_protocol(protocol: &str) -> Option<Engine> {
        match protocol {
            "SQLServer" => Some(Engine::SqlServer),
            "PostgreSQL" => Some(Engine::Postgres),
            "Oracle" => Some(Engine::Oracle),
            "SQLite" => Some(Engine::Sqlite),
            "MySQL" => Some(Engine::MySql),
            _ => None,
        }
    }

    /// The `Protocol` attribute's value for this engine.
    pub fn protocol(self) -> &'static str {
        match self {
            Engine::SqlServer => "SQLServer",
            Engine::Postgres => "PostgreSQL",
            Engine::Oracle => "Oracle",
            Engine::Sqlite => "SQLite",
            Engine::MySql => "MySQL",
        }
    }

    /// Whether the databases the engine lists hold schemas, which hold the objects. Oracle's
    /// first level is already its schemas, and SQLite has none, so for both the objects are
    /// listed straight under the first level.
    pub fn has_schemas(self) -> bool {
        matches!(self, Engine::SqlServer | Engine::Postgres)
    }
}

/// How a connection to a server is encrypted. Not used by SQLite.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tls {
    /// Encrypted, or no connection at all.
    #[default]
    Require,
    /// Encrypted when the server offers it.
    Prefer,
    Off,
}

/// What a session connects to, from the connection's attributes.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Target {
    pub engine: Option<Engine>,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    /// SQL Server and PostgreSQL: the database to start in; Oracle: the service name;
    /// SQLite: the file.
    pub database: String,
    pub tls: Tls,
    /// Accept a server certificate that does not verify.
    pub trust_server_certificate: bool,
    /// PostgreSQL, with the certificate trusted: the SHA-256 of the one to accept, in lower-case
    /// hex; another is refused. None: whatever the server shows, which
    /// [`Connection::certificate`](crate::Connection::certificate) then names, to remember.
    pub pinned_certificate: Option<String>,
    /// The session is opened read-only where the engine can enforce that.
    pub read_only: bool,
    /// Reach the server at 127.0.0.1 on this port, an SSH tunnel's local end, while `host`
    /// and `port` still name it: for the certificate check (SQL Server, PostgreSQL) and in
    /// what the tab shows. None: connect to `host` itself.
    pub local_port: Option<u16>,
}

impl fmt::Debug for Target {
    /// Everything but the password.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Target")
            .field("engine", &self.engine)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("local_port", &self.local_port)
            .field("user", &self.user)
            .field("password", &if self.password.is_empty() { "" } else { "…" })
            .field("database", &self.database)
            .field("tls", &self.tls)
            .field("trust_server_certificate", &self.trust_server_certificate)
            .field("pinned_certificate", &self.pinned_certificate)
            .field("read_only", &self.read_only)
            .finish()
    }
}

/// A table or a view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    pub name: String,
    pub kind: ObjectKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectKind {
    Table,
    View,
}

/// A column of a result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    /// The type the engine names, as it names it ("INTEGER", "varchar"), or empty.
    pub type_name: String,
}

/// What a run says, in order. A batch of several statements is several results, each
/// starting with [`Event::Columns`] or reported by [`Event::Affected`]; [`Event::Done`],
/// [`Event::Cancelled`] or [`Event::Error`] ends the run.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A result begins.
    Columns(Vec<Column>),
    /// Rows of the current result.
    Rows(Vec<Vec<Value>>),
    /// The current result had more rows than the limit; these many were kept.
    Truncated {
        kept: usize,
    },
    /// A statement that returns no rows changed these many.
    Affected(u64),
    /// Something the server said that is neither a row nor an error (a PRINT, a notice).
    Message(String),
    Done {
        elapsed: Duration,
    },
    Cancelled,
    Error(String),
}

/// What a run is given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// The database (Oracle: the schema) the SQL runs in; empty for the session's own.
    pub database: String,
    pub sql: String,
    /// The most rows kept of each result.
    pub limit: usize,
}

/// The rows a result keeps when nothing else is said.
pub const DEFAULT_LIMIT: usize = 10_000;

/// How many rows go in one [`Event::Rows`], so the window draws the first ones early without
/// being sent one event per row.
pub(crate) const BATCH: usize = 500;

/// Stops a run that is under way, from any thread.
#[derive(Clone)]
pub struct CancelHandle(Arc<dyn Fn() + Send + Sync>);

impl CancelHandle {
    pub fn new(f: impl Fn() + Send + Sync + 'static) -> CancelHandle {
        CancelHandle(Arc::new(f))
    }

    pub fn cancel(&self) {
        (self.0)()
    }
}

impl fmt::Debug for CancelHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CancelHandle")
    }
}

/// An engine's driver, connected. It lives on its [`Connection`]'s thread and is only ever
/// called from there, so it may block.
pub trait Session: Send {
    /// The databases the session can see; Oracle: the schemas; SQLite: `main` and the files
    /// attached to it.
    fn databases(&mut self) -> Result<Vec<String>, String>;
    /// The schemas of a database; empty for an engine without them ([`Engine::has_schemas`]).
    fn schemas(&mut self, database: &str) -> Result<Vec<String>, String>;
    /// The tables and views of a schema, by name; `schema` is empty for an engine without
    /// schemas.
    fn objects(&mut self, database: &str, schema: &str) -> Result<Vec<Object>, String>;
    /// The column names of a table or view, in their order; `schema` as for
    /// [`objects`](Session::objects). Empty when there is no such table.
    fn columns(&mut self, database: &str, schema: &str, table: &str) -> Result<Vec<String>, String>;
    /// Runs SQL, saying what happens through `out`, and returns when it has finished, failed
    /// or been cancelled. The [`Event::Done`], [`Event::Cancelled`] or [`Event::Error`] that
    /// ends it is the caller's to send.
    fn run(&mut self, run: &Run, out: &mut dyn FnMut(Event)) -> Result<(), RunError>;
    /// What stops a run of this session from another thread.
    fn cancel_handle(&self) -> CancelHandle;
    /// The SHA-256, in lower-case hex, of the certificate the server showed, when the engine
    /// lets Ony see it.
    fn certificate(&self) -> Option<String> {
        None
    }
    /// SQL Server, a named instance: the port SQL Server Browser gave for it.
    fn browsed_port(&self) -> Option<u16> {
        None
    }
}

/// How a run ends early.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunError {
    Cancelled,
    Failed(String),
}

/// Opens a session for `target` on the calling thread.
pub(crate) fn open_session(target: &Target) -> Result<Box<dyn Session>, String> {
    match target.engine {
        Some(Engine::Sqlite) => Ok(Box::new(sqlite::SqliteSession::open(target)?)),
        Some(Engine::Postgres) => Ok(Box::new(postgres::PgSession::open(target)?)),
        Some(Engine::SqlServer) => Ok(Box::new(sqlserver::MssqlSession::open(target)?)),
        Some(Engine::MySql) => Ok(Box::new(mysql::MysqlSession::open(target)?)),
        #[cfg(feature = "oracle")]
        Some(Engine::Oracle) => Ok(Box::new(oracle::OracleSession::open(target)?)),
        #[cfg(not(feature = "oracle"))]
        Some(Engine::Oracle) => Err("this build of Ony leaves Oracle out".to_owned()),
        None => Err("not a database connection".to_owned()),
    }
}

/// A refused server certificate, said so that whoever reads it knows what to do, instead of
/// the TLS library's words (tiberius's even give advice on its own API). None when `text` is
/// some other failure.
pub(crate) fn untrusted_certificate(text: &str) -> Option<String> {
    let refused =
        text.contains("invalid peer certificate") || (text.contains("certificate") && text.contains("rejected"));
    if !refused {
        return None;
    }
    let why = if text.contains("UnsupportedCertVersion") {
        "it is an old version 1 certificate, as SQL Server makes for itself"
    } else if text.contains("UnknownIssuer") {
        "whoever signed it is not one this computer trusts, as with a self-signed certificate"
    } else if text.contains("NotValidForName") {
        "it is made out to another name than the one connected to"
    } else if text.contains("Expired") {
        "it has expired"
    } else if text.contains("NotValidYet") {
        "it is not valid yet"
    } else {
        "this computer does not trust it"
    };
    Some(format!(
        "The server's certificate was refused: {why}. If you know this server, \
         \"Trust the server's certificate\" connects anyway, still encrypted."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refused_certificates_say_what_to_do() {
        let tiberius = "Error forming TLS connection: the server's certificate was rejected during the TLS \
                        handshake: Other(OtherError(UnsupportedCertVersion)). The SQL Server presented ...";
        assert!(untrusted_certificate(tiberius).unwrap().contains("version 1"));
        let postgres = "error performing TLS handshake: invalid peer certificate: UnknownIssuer";
        assert!(untrusted_certificate(postgres).unwrap().contains("self-signed"));
        assert_eq!(untrusted_certificate("password authentication failed for user \"x\""), None);
    }

    #[test]
    fn protocol_names_go_both_ways() {
        for e in [Engine::SqlServer, Engine::Postgres, Engine::Oracle, Engine::Sqlite, Engine::MySql] {
            assert_eq!(Engine::from_protocol(e.protocol()), Some(e));
        }
        assert_eq!(Engine::from_protocol("RDP"), None);
        // The names are case-sensitive, as every Protocol value is.
        assert_eq!(Engine::from_protocol("sqlite"), None);
    }

    #[test]
    fn a_target_never_prints_its_password() {
        let t = Target { password: "hunter2".into(), ..Target::default() };
        assert!(!format!("{t:?}").contains("hunter2"));
    }
}
