// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! MySQL and MariaDB, through the `mysql` crate, which speaks to both.
//!
//! The crate is synchronous, which suits a session that owns its thread: nothing here waits on
//! anything but the server. A MySQL connection can move between databases, so the session keeps
//! one connection and sends `USE` when a run names another database; there are no schemas
//! inside a database (MySQL calls its databases schemas), so the list goes from the databases
//! straight to their tables and views.
//!
//! SQL runs through the text protocol, which takes a batch of statements as it is typed, so
//! every value arrives as text; the column's type says what it is.
//!
//! Stopping a run, and the row limit, ask the server to stop with `KILL QUERY` on a second
//! connection, as `mysql`'s own client does on Ctrl-C.
//!
//! TLS: the crate trusts only the certificates it carries (Mozilla's) and one file, so the
//! system's trusted certificates are written to a file of Ony's own for it. "Trust the server's
//! certificate" accepts any certificate: the driver offers no hook to remember one, so it is not
//! pinned (docs/ONY_SEC_PLAN.md, S6). Through a jump host's tunnel the connection is made to
//! 127.0.0.1, and the driver cannot be told the server's real name, so there the certificate's
//! chain is checked but not the name on it.

use std::borrow::Cow;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use mysql::consts::ColumnType;
use mysql::prelude::Queryable;
use mysql::{Conn, Opts, OptsBuilder, SslOpts};

use crate::{CancelHandle, Column, Event, Object, ObjectKind, Run, RunError, Session, Target, Tls, Value, BATCH};

/// MySQL's own port.
pub const DEFAULT_PORT: u16 = 3306;
/// How long connecting is given before it fails.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// The character set number MySQL gives binary data (`binary`), as against text.
const BINARY_CHARSET: u16 = 63;
/// ER_QUERY_INTERRUPTED: what a statement ends with after `KILL QUERY`.
const INTERRUPTED: u16 = 1317;

pub(crate) struct MysqlSession {
    conn: Conn,
    /// What a second connection uses, for `KILL QUERY`.
    opts: Opts,
    /// The database a run without one uses: the one the session started in.
    home: String,
    /// The database the connection is in now.
    current: String,
    running: Arc<Mutex<Option<u32>>>,
    cancelled: Arc<AtomicBool>,
}

impl MysqlSession {
    pub(crate) fn open(target: &Target) -> Result<MysqlSession, String> {
        // The mysql crate's TLS takes rustls's process-wide provider, which rustls picks by
        // itself only when one provider is built in; a build with `ring` as well (ony-web's
        // tests bring it) has none, and the first TLS connection panicked. aws-lc-rs is the
        // one the other engines use; one already installed is left as it is.
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let (conn, opts) = match connect(target, target.tls != Tls::Off) {
            // Prefer: encrypted when the server can, plain when it says it cannot.
            Err(mysql::Error::DriverError(mysql::DriverError::TlsNotSupported)) if target.tls == Tls::Prefer => {
                connect(target, false)
            }
            other => other,
        }
        .map_err(|e| describe(&e))?;
        let mut session = MysqlSession {
            conn,
            opts,
            home: String::new(),
            current: String::new(),
            running: Arc::new(Mutex::new(None)),
            cancelled: Arc::new(AtomicBool::new(false)),
        };
        if target.read_only {
            session.conn.query_drop("SET SESSION TRANSACTION READ ONLY").map_err(|e| describe(&e))?;
        }
        let home: Option<String> = session.conn.query_first("SELECT DATABASE()").map_err(|e| describe(&e))?.flatten();
        session.home = home.unwrap_or_default();
        session.current = session.home.clone();
        Ok(session)
    }

    /// Moves the connection to `database` (the session's own when empty), if it is elsewhere.
    fn enter(&mut self, database: &str) -> Result<(), String> {
        let name = if database.is_empty() { self.home.clone() } else { database.to_owned() };
        if name.is_empty() || name == self.current {
            return Ok(());
        }
        self.conn.query_drop(format!("USE {}", quote(&name))).map_err(|e| describe(&e))?;
        self.current = name;
        Ok(())
    }
}

/// A connection for `target`, encrypted or not, and the options it was made with.
fn connect(target: &Target, tls: bool) -> Result<(Conn, Opts), mysql::Error> {
    let tunnelled = target.local_port.is_some();
    let mut builder = OptsBuilder::new()
        .ip_or_hostname(Some(if tunnelled { "127.0.0.1" } else { target.host.as_str() }))
        .tcp_port(target.local_port.unwrap_or(if target.port == 0 { DEFAULT_PORT } else { target.port }))
        .user(Some(&target.user))
        .pass((!target.password.is_empty()).then_some(&target.password))
        .db_name((!target.database.is_empty()).then_some(&target.database))
        .prefer_socket(false)
        .tcp_connect_timeout(Some(CONNECT_TIMEOUT));
    if tls {
        let mut ssl = SslOpts::default()
            .with_danger_accept_invalid_certs(target.trust_server_certificate)
            .with_danger_skip_domain_validation(tunnelled);
        if let Some(roots) = system_roots() {
            ssl = ssl.with_root_cert_path(Some(roots.clone()));
        }
        builder = builder.ssl_opts(Some(ssl));
    }
    let opts = Opts::from(builder);
    Ok((Conn::new(opts.clone())?, opts))
}

/// A file with the system's trusted certificates, as PEM, made once: the driver reads its
/// trusted certificates from a file. A new file each time Ony starts, which only this user can
/// read or replace, so nobody else can slip a certificate into it.
fn system_roots() -> Option<&'static PathBuf> {
    static ROOTS: OnceLock<Option<PathBuf>> = OnceLock::new();
    ROOTS
        .get_or_init(|| {
            let certs = rustls_native_certs::load_native_certs().certs;
            if certs.is_empty() {
                return None;
            }
            let mut pem = String::new();
            for cert in &certs {
                pem.push_str("-----BEGIN CERTIFICATE-----\n");
                let encoded = base64(cert.as_ref());
                for line in encoded.as_bytes().chunks(64) {
                    pem.push_str(std::str::from_utf8(line).unwrap_or_default());
                    pem.push('\n');
                }
                pem.push_str("-----END CERTIFICATE-----\n");
            }
            for attempt in 0..8u32 {
                let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.subsec_nanos();
                let path =
                    std::env::temp_dir().join(format!("ony-db-roots-{}-{nanos}-{attempt}.pem", std::process::id()));
                let mut options = std::fs::OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
                if let Ok(mut file) = options.open(&path) {
                    return file.write_all(pem.as_bytes()).ok().map(|_| path);
                }
            }
            None
        })
        .as_ref()
}

/// Standard base64, with padding.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A name in backquotes, as MySQL quotes them.
pub(crate) fn quote(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
}

impl Session for MysqlSession {
    fn databases(&mut self) -> Result<Vec<String>, String> {
        self.conn.query("SHOW DATABASES").map_err(|e| describe(&e))
    }

    fn schemas(&mut self, _: &str) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }

    fn objects(&mut self, database: &str, _: &str) -> Result<Vec<Object>, String> {
        let rows: Vec<(String, String)> = self
            .conn
            .exec(
                "SELECT TABLE_NAME, TABLE_TYPE FROM information_schema.TABLES WHERE TABLE_SCHEMA = ? \
                 ORDER BY LOWER(TABLE_NAME), TABLE_NAME",
                (database,),
            )
            .map_err(|e| describe(&e))?;
        Ok(rows
            .into_iter()
            .map(|(name, kind)| Object {
                name,
                kind: if kind.contains("VIEW") { ObjectKind::View } else { ObjectKind::Table },
            })
            .collect())
    }

    fn columns(&mut self, database: &str, _: &str, table: &str) -> Result<Vec<String>, String> {
        self.conn
            .exec(
                "SELECT COLUMN_NAME FROM information_schema.COLUMNS \
                 WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? ORDER BY ORDINAL_POSITION",
                (database, table),
            )
            .map_err(|e| describe(&e))
    }

    fn run(&mut self, run: &Run, out: &mut dyn FnMut(Event)) -> Result<(), RunError> {
        self.enter(&run.database).map_err(RunError::Failed)?;
        self.cancelled.store(false, Ordering::SeqCst);
        let id = self.conn.connection_id();
        *self.running.lock().unwrap_or_else(|e| e.into_inner()) = Some(id);
        let (opts, cancelled) = (self.opts.clone(), self.cancelled.clone());
        let result = (|| {
            let mut result = self.conn.query_iter(&run.sql).map_err(|e| failure(&e, &cancelled))?;
            let mut truncated = false;
            while let Some(mut set) = result.iter() {
                let columns: Vec<mysql::Column> = set.columns().as_ref().to_vec();
                if columns.is_empty() {
                    // A statement that failed comes as a set without columns whose first
                    // item is the error.
                    let affected = set.affected_rows();
                    if let Some(Err(e)) = set.next() {
                        return Err(failure(&e, &cancelled));
                    }
                    out(Event::Affected(affected));
                    continue;
                }
                out(Event::Columns(columns.iter().map(column).collect()));
                let mut kept = 0;
                let mut pending: Vec<Vec<Value>> = Vec::new();
                for row in set {
                    let row = match row {
                        Ok(row) => row,
                        // The KILL QUERY Ony sent itself at the limit ends the batch there.
                        Err(e) if truncated && interrupted(&e) => return Ok(()),
                        Err(e) => {
                            if !pending.is_empty() {
                                out(Event::Rows(std::mem::take(&mut pending)));
                            }
                            return Err(failure(&e, &cancelled));
                        }
                    };
                    if truncated {
                        continue;
                    }
                    if kept == run.limit {
                        if !pending.is_empty() {
                            out(Event::Rows(std::mem::take(&mut pending)));
                        }
                        out(Event::Truncated { kept });
                        truncated = true;
                        // Reading on would bring the whole result over only to drop it.
                        kill(&opts, id);
                        continue;
                    }
                    pending.push(row.unwrap().into_iter().zip(&columns).map(|(v, c)| value(v, c)).collect());
                    kept += 1;
                    if pending.len() == BATCH {
                        out(Event::Rows(std::mem::take(&mut pending)));
                    }
                }
                if !pending.is_empty() {
                    out(Event::Rows(pending));
                }
                if truncated {
                    break;
                }
            }
            Ok(())
        })();
        *self.running.lock().unwrap_or_else(|e| e.into_inner()) = None;
        // The SQL may have had a `USE` of its own: ask where the connection is now.
        if let Ok(Some(Some(now))) = self.conn.query_first::<Option<String>, _>("SELECT DATABASE()") {
            self.current = now;
        }
        result
    }

    fn cancel_handle(&self) -> CancelHandle {
        let (running, cancelled, opts) = (self.running.clone(), self.cancelled.clone(), self.opts.clone());
        CancelHandle::new(move || {
            let Some(id) = *running.lock().unwrap_or_else(|e| e.into_inner()) else { return };
            cancelled.store(true, Ordering::SeqCst);
            let opts = opts.clone();
            // A second connection to the server; made off the caller's thread, which may be
            // the window's.
            std::thread::spawn(move || kill(&opts, id));
        })
    }
}

/// Stops what connection `id` is running, from a second connection.
fn kill(opts: &Opts, id: u32) {
    if let Ok(mut conn) = Conn::new(opts.clone()) {
        let _ = conn.query_drop(format!("KILL QUERY {id}"));
    }
}

fn interrupted(e: &mysql::Error) -> bool {
    matches!(e, mysql::Error::MySqlError(m) if m.code == INTERRUPTED)
}

fn failure(e: &mysql::Error, cancelled: &AtomicBool) -> RunError {
    if interrupted(e) && cancelled.load(Ordering::SeqCst) {
        RunError::Cancelled
    } else {
        RunError::Failed(describe(e))
    }
}

/// An error as the result panel shows it: the server's message with its code and SQLSTATE,
/// or the client's.
fn describe(e: &mysql::Error) -> String {
    let text = match e {
        mysql::Error::MySqlError(m) => format!("ERROR {} ({}): {}", m.code, m.state, m.message),
        mysql::Error::DriverError(mysql::DriverError::TlsNotSupported) => {
            "The server does not offer TLS. Set TLS to \"prefer\" or \"off\" in the connection to connect without it."
                .to_owned()
        }
        other => other.to_string(),
    };
    crate::untrusted_certificate(&text).unwrap_or(text)
}

fn column(c: &mysql::Column) -> Column {
    Column { name: c.name_str().into_owned(), type_name: type_name(c.column_type(), c.character_set()).to_owned() }
}

/// The type a column was declared with, as MySQL names it.
fn type_name(t: ColumnType, charset: u16) -> &'static str {
    use ColumnType::*;
    let binary = charset == BINARY_CHARSET;
    match t {
        MYSQL_TYPE_TINY => "tinyint",
        MYSQL_TYPE_SHORT => "smallint",
        MYSQL_TYPE_INT24 => "mediumint",
        MYSQL_TYPE_LONG => "int",
        MYSQL_TYPE_LONGLONG => "bigint",
        MYSQL_TYPE_FLOAT => "float",
        MYSQL_TYPE_DOUBLE => "double",
        MYSQL_TYPE_DECIMAL | MYSQL_TYPE_NEWDECIMAL => "decimal",
        MYSQL_TYPE_YEAR => "year",
        MYSQL_TYPE_DATE | MYSQL_TYPE_NEWDATE => "date",
        MYSQL_TYPE_TIME | MYSQL_TYPE_TIME2 => "time",
        MYSQL_TYPE_DATETIME | MYSQL_TYPE_DATETIME2 => "datetime",
        MYSQL_TYPE_TIMESTAMP | MYSQL_TYPE_TIMESTAMP2 => "timestamp",
        MYSQL_TYPE_BIT => "bit",
        MYSQL_TYPE_JSON => "json",
        MYSQL_TYPE_ENUM => "enum",
        MYSQL_TYPE_SET => "set",
        MYSQL_TYPE_GEOMETRY => "geometry",
        MYSQL_TYPE_TINY_BLOB | MYSQL_TYPE_MEDIUM_BLOB | MYSQL_TYPE_LONG_BLOB | MYSQL_TYPE_BLOB => {
            if binary {
                "blob"
            } else {
                "text"
            }
        }
        MYSQL_TYPE_VARCHAR | MYSQL_TYPE_VAR_STRING => {
            if binary {
                "varbinary"
            } else {
                "varchar"
            }
        }
        MYSQL_TYPE_STRING => {
            if binary {
                "binary"
            } else {
                "char"
            }
        }
        _ => "",
    }
}

/// A value from the text protocol, made what its column's type says it is.
fn value(v: mysql::Value, c: &mysql::Column) -> Value {
    use ColumnType::*;
    let bytes = match v {
        mysql::Value::NULL => return Value::Null,
        mysql::Value::Bytes(b) => b,
        mysql::Value::Int(i) => return Value::Int(i),
        mysql::Value::UInt(u) => return i64::try_from(u).map_or_else(|_| Value::Decimal(u.to_string()), Value::Int),
        mysql::Value::Float(f) => return Value::Float(f64::from(f)),
        mysql::Value::Double(d) => return Value::Float(d),
        // The binary protocol's; the text protocol sends dates and times as text.
        other => return Value::Temporal(other.as_sql(true).trim_matches('\'').to_owned()),
    };
    let text = || match String::from_utf8_lossy(&bytes) {
        Cow::Borrowed(s) => s.to_owned(),
        Cow::Owned(s) => s,
    };
    match c.column_type() {
        MYSQL_TYPE_TINY | MYSQL_TYPE_SHORT | MYSQL_TYPE_INT24 | MYSQL_TYPE_LONG | MYSQL_TYPE_LONGLONG
        | MYSQL_TYPE_YEAR => text().parse().map_or_else(|_| Value::Decimal(text()), Value::Int),
        MYSQL_TYPE_FLOAT | MYSQL_TYPE_DOUBLE => text().parse().map_or_else(|_| Value::Text(text()), Value::Float),
        MYSQL_TYPE_DECIMAL | MYSQL_TYPE_NEWDECIMAL => Value::Decimal(text()),
        MYSQL_TYPE_DATE
        | MYSQL_TYPE_NEWDATE
        | MYSQL_TYPE_TIME
        | MYSQL_TYPE_TIME2
        | MYSQL_TYPE_DATETIME
        | MYSQL_TYPE_DATETIME2
        | MYSQL_TYPE_TIMESTAMP
        | MYSQL_TYPE_TIMESTAMP2 => Value::Temporal(text()),
        MYSQL_TYPE_BIT | MYSQL_TYPE_GEOMETRY => Value::Bytes(bytes),
        _ if c.character_set() == BINARY_CHARSET => Value::Bytes(bytes),
        _ => Value::Text(text()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0xff, 0xfe, 0xfd, 0x00]), "//79AA==");
    }

    #[test]
    fn names_are_quoted_with_backquotes() {
        assert_eq!(quote("shop"), "`shop`");
        assert_eq!(quote("we`ird"), "`we``ird`");
    }
}
