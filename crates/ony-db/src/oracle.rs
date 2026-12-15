// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Oracle, through Oracle's own pure-Rust driver, `oracledb`, in thin mode: no Instant Client.
//!
//! The driver is still a beta (pinned exactly in Cargo.toml), so this module is built only with
//! the `oracle` feature, on by default, which a release can turn off if a beta breaks.
//!
//! - A connection is to one service (`Target::database`, such as `FREEPDB1`). Inside it there
//!   are no databases to switch between, so the first level of the list is the schemas, and a
//!   run's database is the schema it runs in (`ALTER SESSION SET CURRENT_SCHEMA`).
//! - TLS is the `tcps` protocol of Easy Connect. The driver checks the server's certificate
//!   against the public root certificates and cannot be told to accept any, so "Trust server
//!   certificate" means nothing here. Prefer tries `tcps`, then plain TCP if the TLS
//!   connection cannot be made; Oracle's sign-in never sends the password in the clear.
//! - SQL is split as SQL*Plus splits it: at `;`, except in a PL/SQL block (`BEGIN`, `DECLARE`,
//!   `CREATE PROCEDURE` and the like), which ends at a line holding only `/`.
//! - A change is committed when its statement succeeds, as the other engines do. A read-only
//!   connection runs each batch in `SET TRANSACTION READ ONLY` and rolls it back after. DDL
//!   commits by itself in Oracle and so is not stopped by that; the read-only question before
//!   the run is what guards against it.
//! - The driver cannot interrupt a call under way. Stop takes effect between statements and
//!   between rows, so a statement that runs long before its first row finishes first.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use oracledb::{Config, Connection, Metadata, OracleIntervalDS, OracleIntervalYM, OracleNumber, OracleTimestamp, Row};

use crate::{CancelHandle, Column, Event, Object, ObjectKind, Run, RunError, Session, Target, Tls, Value, BATCH};

/// How long a server that does not answer is waited for.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

pub(crate) struct OracleSession {
    conn: Connection,
    read_only: bool,
    /// The schema the session is in, as last set; empty for the user's own.
    schema: String,
    stop: Arc<AtomicBool>,
}

impl OracleSession {
    pub(crate) fn open(target: &Target) -> Result<OracleSession, String> {
        let conn = match target.tls {
            // The driver's own words for a server without a TLS listener are "stream
            // operation failed"; say what that likely means.
            Tls::Require => connect(target, true).map_err(|e| {
                if e.server_said {
                    return e;
                }
                ConnectError {
                    text: format!(
                        "No TLS connection could be made ({}). Most Oracle servers listen without TLS; \
                         for one of those, set Encryption to \"When the server offers it\" or \"Off\".",
                        e.text
                    ),
                    server_said: false,
                }
            }),
            Tls::Off => connect(target, false),
            // Plain TCP only when TLS could not be had: a server that answered and said no
            // would say the same again.
            Tls::Prefer => match connect(target, true) {
                Err(e) if !e.server_said => connect(target, false),
                other => other,
            },
        }
        .map_err(|e| e.text)?;
        Ok(OracleSession { conn, read_only: target.read_only, schema: String::new(), stop: Arc::default() })
    }
}

/// A failed connect: the text to show, and whether the server itself refused (a wrong
/// password, an unknown service), as against no connection at all.
struct ConnectError {
    text: String,
    server_said: bool,
}

fn connect(target: &Target, tls: bool) -> Result<Connection, ConnectError> {
    // A setting the driver refuses is not something plain TCP would get past either.
    let refused = |e: oracledb::Error| ConnectError { text: describe(&e), server_said: true };
    let config = Config::default()
        .set_credentials(&target.user, &target.password)
        .set_connect_string(&connect_string(target, tls))
        .map_err(refused)?
        .set_transport_connect_timeout(Some(CONNECT_TIMEOUT));
    oracledb::connect(config).map_err(|e| ConnectError { text: describe(&e), server_said: e.db_error_code().is_some() })
}

/// Easy Connect: `[tcps://]host[:port][/service]`.
fn connect_string(target: &Target, tls: bool) -> String {
    let scheme = if tls { "tcps://" } else { "" };
    // Through a tunnel, its local end. (The driver dials the name it is given and checks a
    // certificate against it, so TLS through a tunnel finds 127.0.0.1 in no certificate.)
    let (host, port) = match target.local_port {
        Some(local) => ("127.0.0.1".to_owned(), format!(":{local}")),
        None => (
            if target.host.contains(':') { format!("[{}]", target.host) } else { target.host.clone() },
            if target.port == 0 { String::new() } else { format!(":{}", target.port) },
        ),
    };
    let service = if target.database.is_empty() { String::new() } else { format!("/{}", target.database) };
    format!("{scheme}{host}{port}{service}")
}

/// The driver's message, which for the server's errors already starts with `ORA-nnnnn:`.
fn describe(e: &oracledb::Error) -> String {
    let text = e.to_string();
    crate::untrusted_certificate(&text).unwrap_or(text)
}

/// `name` as an Oracle identifier: in double quotes, which an Oracle name cannot contain.
fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', ""))
}

/// One cell, read as its column's type says.
fn value(row: &Row, i: usize, column: &Metadata) -> Value {
    let text = |r: Result<Option<String>, oracledb::Error>| r.map(|v| v.map_or(Value::Null, Value::Text));
    let read = match column.db_type().name() {
        "DB_TYPE_NUMBER" | "DB_TYPE_BINARY_INTEGER" => row.get::<Option<OracleNumber>>(i).map(|v| match v {
            None => Value::Null,
            Some(n) => {
                let s = n.to_string();
                match s.parse::<i64>() {
                    Ok(i) if !s.contains('.') => Value::Int(i),
                    _ => Value::Decimal(s),
                }
            }
        }),
        "DB_TYPE_BINARY_DOUBLE" => row.get::<Option<f64>>(i).map(|v| v.map_or(Value::Null, Value::Float)),
        "DB_TYPE_BINARY_FLOAT" => {
            row.get::<Option<f32>>(i).map(|v| v.map_or(Value::Null, |f| Value::Float(f64::from(f))))
        }
        "DB_TYPE_BOOLEAN" => row.get::<Option<bool>>(i).map(|v| v.map_or(Value::Null, Value::Bool)),
        "DB_TYPE_DATE" | "DB_TYPE_TIMESTAMP" | "DB_TYPE_TIMESTAMP_TZ" | "DB_TYPE_TIMESTAMP_LTZ" => row
            .get::<Option<OracleTimestamp>>(i)
            .map(|v| v.map_or(Value::Null, |t| Value::Temporal(t.to_string().replacen('T', " ", 1)))),
        "DB_TYPE_INTERVAL_DS" => {
            row.get::<Option<OracleIntervalDS>>(i).map(|v| v.map_or(Value::Null, |t| Value::Temporal(t.to_string())))
        }
        "DB_TYPE_INTERVAL_YM" => {
            row.get::<Option<OracleIntervalYM>>(i).map(|v| v.map_or(Value::Null, |t| Value::Temporal(t.to_string())))
        }
        "DB_TYPE_RAW" | "DB_TYPE_LONG_RAW" | "DB_TYPE_BLOB" => {
            row.get::<Option<Vec<u8>>>(i).map(|v| v.map_or(Value::Null, Value::Bytes))
        }
        _ => text(row.get::<Option<String>>(i)),
    };
    // A type the grid cannot show (an object, a vector, JSON): its name in its place.
    read.unwrap_or_else(|_| Value::Text(format!("({})", column.data_type())))
}

/// What a statement that returns no rows is reported as.
fn finished(sql: &str, ddl: bool) -> String {
    let words: Vec<String> = sql.split_whitespace().take(2).map(str::to_uppercase).collect();
    if ddl {
        format!("{} done.", words.join(" "))
    } else {
        "PL/SQL block done.".to_owned()
    }
}

impl OracleSession {
    fn statement(&mut self, sql: &str, limit: usize, out: &mut dyn FnMut(Event)) -> Result<(), RunError> {
        let failed = |e: oracledb::Error| RunError::Failed(describe(&e));
        let mut stmt =
            self.conn.statement(sql).map_err(failed)?.fetch_array_size(BATCH as u32).build().map_err(failed)?;
        if !stmt.is_query() {
            let (ddl, dml) = (stmt.is_ddl(), stmt.is_dml());
            let result = stmt.execute(&[]).map_err(failed)?;
            if !self.read_only {
                self.conn.commit().map_err(failed)?;
            }
            out(if dml { Event::Affected(result.rows_affected()) } else { Event::Message(finished(sql, ddl)) });
            return Ok(());
        }
        let cursor = stmt.query(&[]).map_err(failed)?;
        let columns: Vec<Metadata> = cursor.columns().to_vec();
        out(Event::Columns(
            columns.iter().map(|c| Column { name: c.name().to_owned(), type_name: c.data_type() }).collect(),
        ));
        let mut pending = Vec::with_capacity(BATCH.min(limit));
        for (kept, row) in cursor.enumerate() {
            if self.stop.load(Ordering::Relaxed) {
                return Err(RunError::Cancelled);
            }
            if kept == limit {
                if !pending.is_empty() {
                    out(Event::Rows(std::mem::take(&mut pending)));
                }
                // Dropping the cursor closes it; the rows past the limit are never fetched.
                out(Event::Truncated { kept });
                break;
            }
            let row = row.map_err(failed)?;
            pending.push(columns.iter().enumerate().map(|(i, c)| value(&row, i, c)).collect());
            if pending.len() == BATCH {
                out(Event::Rows(std::mem::take(&mut pending)));
            }
        }
        if !pending.is_empty() {
            out(Event::Rows(pending));
        }
        Ok(())
    }

    fn strings(&mut self, sql: &str, params: &[&dyn oracledb::ToDbValue]) -> Result<Vec<Vec<String>>, String> {
        let cursor = self.conn.query(sql, params).map_err(|e| describe(&e))?;
        let width = cursor.columns().len();
        cursor
            .map(|row| {
                let row = row.map_err(|e| describe(&e))?;
                (0..width)
                    .map(|i| row.get::<Option<String>>(i).map(Option::unwrap_or_default).map_err(|e| describe(&e)))
                    .collect()
            })
            .collect()
    }
}

impl Session for OracleSession {
    fn databases(&mut self) -> Result<Vec<String>, String> {
        // The schemas of people and applications, not those Oracle installs for itself.
        let rows =
            self.strings("SELECT username FROM all_users WHERE oracle_maintained = 'N' ORDER BY username", &[])?;
        Ok(rows.into_iter().filter_map(|r| r.into_iter().next()).collect())
    }

    fn schemas(&mut self, _database: &str) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }

    fn objects(&mut self, database: &str, _schema: &str) -> Result<Vec<Object>, String> {
        let owner = database.to_owned();
        let rows = self.strings(
            "SELECT table_name, 'T' FROM all_tables \
             WHERE owner = :1 AND nested = 'NO' AND secondary = 'N' AND dropped = 'NO' \
             UNION ALL SELECT view_name, 'V' FROM all_views WHERE owner = :2 \
             ORDER BY 1",
            &[&owner, &owner],
        )?;
        Ok(rows
            .into_iter()
            .map(|r| Object {
                kind: if r.get(1).is_some_and(|k| k == "V") { ObjectKind::View } else { ObjectKind::Table },
                name: r.into_iter().next().unwrap_or_default(),
            })
            .collect())
    }

    fn columns(&mut self, database: &str, _schema: &str, table: &str) -> Result<Vec<String>, String> {
        let (owner, table) = (database.to_owned(), table.to_owned());
        let rows = self.strings(
            "SELECT column_name FROM all_tab_columns WHERE owner = :1 AND table_name = :2 ORDER BY column_id",
            &[&owner, &table],
        )?;
        Ok(rows.into_iter().filter_map(|r| r.into_iter().next()).collect())
    }

    fn run(&mut self, run: &Run, out: &mut dyn FnMut(Event)) -> Result<(), RunError> {
        self.stop.store(false, Ordering::Relaxed);
        let failed = |e: oracledb::Error| RunError::Failed(describe(&e));
        if run.database != self.schema {
            if !run.database.is_empty() {
                self.conn
                    .execute(&format!("ALTER SESSION SET CURRENT_SCHEMA = {}", quoted(&run.database)), &[])
                    .map_err(failed)?;
            }
            self.schema = run.database.clone();
        }
        if self.read_only {
            self.conn.execute("SET TRANSACTION READ ONLY", &[]).map_err(failed)?;
        }
        let mut result = Ok(());
        for sql in statements(&run.sql) {
            if self.stop.load(Ordering::Relaxed) {
                result = Err(RunError::Cancelled);
                break;
            }
            if let Err(e) = self.statement(&sql, run.limit, out) {
                result = Err(e);
                break;
            }
        }
        if self.read_only {
            // Ends the read-only transaction, so the next run can start another.
            let _ = self.conn.rollback();
        }
        result
    }

    fn cancel_handle(&self) -> CancelHandle {
        let stop = self.stop.clone();
        CancelHandle::new(move || stop.store(true, Ordering::Relaxed))
    }
}

/// Whether a statement is PL/SQL, which holds `;` of its own and ends at a `/` line.
fn is_plsql(start: &str) -> bool {
    let words: Vec<String> = start.split_whitespace().take(6).map(str::to_uppercase).collect();
    let w = |i: usize| words.get(i).map(String::as_str).unwrap_or("");
    if matches!(w(0), "BEGIN" | "DECLARE") {
        return true;
    }
    if w(0) != "CREATE" {
        return false;
    }
    let mut i = 1;
    if w(i) == "OR" && w(i + 1) == "REPLACE" {
        i += 2;
    }
    if matches!(w(i), "EDITIONABLE" | "NONEDITIONABLE" | "EDITIONING") {
        i += 1;
    }
    matches!(w(i), "PROCEDURE" | "FUNCTION" | "PACKAGE" | "TRIGGER" | "TYPE" | "LIBRARY" | "JAVA")
}

/// The statements of a script, as SQL*Plus splits them: at `;` outside quotes and comments, or
/// at a line holding only `/`; a PL/SQL block only at the `/` line, keeping its own `;`. Empty
/// statements are left out, and a statement's ending `;` is dropped, which Oracle refuses.
pub(crate) fn statements(sql: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let push = |current: &mut String, out: &mut Vec<String>| {
        let s = current.trim();
        if !s.is_empty() && s != "/" {
            out.push(s.to_owned());
        }
        current.clear();
    };
    for line in sql.split_inclusive('\n') {
        if line.trim() == "/" {
            push(&mut current, &mut out);
            continue;
        }
        if is_plsql(&current) || (current.trim().is_empty() && is_plsql(line)) {
            current.push_str(line);
            continue;
        }
        // Not PL/SQL: split at each `;` outside quotes and comments.
        let mut chars = line.char_indices().peekable();
        let mut start = 0;
        let mut quote: Option<char> = None;
        let mut block_comment = current_has_open_comment(&current);
        while let Some((i, c)) = chars.next() {
            if block_comment {
                if c == '*' && chars.peek().is_some_and(|(_, n)| *n == '/') {
                    chars.next();
                    block_comment = false;
                }
                continue;
            }
            match quote {
                Some(q) if c == q => quote = None,
                Some(_) => {}
                None => match c {
                    '\'' | '"' => quote = Some(c),
                    '-' if chars.peek().is_some_and(|(_, n)| *n == '-') => break,
                    '/' if chars.peek().is_some_and(|(_, n)| *n == '*') => {
                        chars.next();
                        block_comment = true;
                    }
                    ';' => {
                        current.push_str(&line[start..i]);
                        push(&mut current, &mut out);
                        start = i + 1;
                        // A PL/SQL block can start after the `;` on the same line; rare, and
                        // then it is taken up from the next line on.
                    }
                    _ => {}
                },
            }
        }
        current.push_str(&line[start..]);
    }
    push(&mut current, &mut out);
    out
}

/// Whether text ends inside a `/* … */` comment, so the next line starts in it.
fn current_has_open_comment(text: &str) -> bool {
    match (text.rfind("/*"), text.rfind("*/")) {
        (Some(open), Some(close)) => open > close,
        (Some(_), None) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_split_as_sqlplus_splits_them() {
        assert_eq!(
            statements("SELECT 1 FROM dual;\nSELECT 2 FROM dual;"),
            ["SELECT 1 FROM dual", "SELECT 2 FROM dual"]
        );
        assert_eq!(
            statements("SELECT ';' FROM dual; SELECT 2 FROM dual"),
            ["SELECT ';' FROM dual", "SELECT 2 FROM dual"]
        );
        assert_eq!(statements("SELECT 1 -- a; comment\nFROM dual;"), ["SELECT 1 -- a; comment\nFROM dual"]);
        assert_eq!(statements("SELECT /* ; */ 1 FROM dual;"), ["SELECT /* ; */ 1 FROM dual"]);
        assert_eq!(statements("SELECT 1 FROM dual\n/\n"), ["SELECT 1 FROM dual"]);
        assert_eq!(statements(" ;\n;\n"), Vec::<String>::new());
    }

    #[test]
    fn a_plsql_block_keeps_its_semicolons_until_the_slash() {
        let script = "BEGIN\n  NULL;\n  NULL;\nEND;\n/\nSELECT 1 FROM dual;";
        assert_eq!(statements(script), ["BEGIN\n  NULL;\n  NULL;\nEND;", "SELECT 1 FROM dual"]);
        let create = "create or replace procedure p as\nbegin\n  null;\nend;\n/";
        assert_eq!(statements(create), ["create or replace procedure p as\nbegin\n  null;\nend;"]);
        // Without the slash, the block runs to the end of the text.
        assert_eq!(statements("DECLARE x NUMBER; BEGIN x := 1; END;"), ["DECLARE x NUMBER; BEGIN x := 1; END;"]);
        assert!(!is_plsql("CREATE TABLE t (x NUMBER)"));
        assert!(is_plsql("CREATE OR REPLACE EDITIONABLE TRIGGER t"));
    }

    #[test]
    fn easy_connect_strings() {
        let t = Target { host: "db.example.com".into(), port: 1521, database: "FREEPDB1".into(), ..Default::default() };
        assert_eq!(connect_string(&t, false), "db.example.com:1521/FREEPDB1");
        assert_eq!(connect_string(&t, true), "tcps://db.example.com:1521/FREEPDB1");
        let v6 = Target { host: "::1".into(), port: 0, ..Default::default() };
        assert_eq!(connect_string(&v6, false), "[::1]");
    }
}
