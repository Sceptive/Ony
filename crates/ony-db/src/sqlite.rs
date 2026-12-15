// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! SQLite, through rusqlite with the library compiled in.
//!
//! A SQLite "connection" is a file. Its databases are `main` and whatever is attached to it
//! (`PRAGMA database_list`); it has no schemas, so the objects come straight from each
//! database's `sqlite_schema`. A read-only connection opens the file read-only, which SQLite
//! enforces itself. A file that does not exist is an error, never a new empty database: a
//! mistyped path must not leave a file behind.

use std::path::Path;

use rusqlite::fallible_iterator::FallibleIterator;
use rusqlite::types::ValueRef;
use rusqlite::{Batch, Connection, OpenFlags};

use crate::{CancelHandle, Column, Event, Object, ObjectKind, Run, RunError, Session, Target, Value, BATCH};

pub(crate) struct SqliteSession {
    conn: Connection,
}

impl SqliteSession {
    pub(crate) fn open(target: &Target) -> Result<SqliteSession, String> {
        let path = Path::new(&target.database);
        if target.database.is_empty() {
            return Err("no SQLite file is set".to_owned());
        }
        if !path.is_file() {
            return Err(format!("{} is not a file", path.display()));
        }
        let access =
            if target.read_only { OpenFlags::SQLITE_OPEN_READ_ONLY } else { OpenFlags::SQLITE_OPEN_READ_WRITE };
        let flags = access | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_URI;
        let conn = Connection::open_with_flags(path, flags).map_err(|e| e.to_string())?;
        // Reading the schema makes SQLite look at the file, so one that is not a database
        // fails here rather than at the first query.
        conn.query_row("SELECT count(*) FROM sqlite_schema", [], |_| Ok(())).map_err(|e| e.to_string())?;
        Ok(SqliteSession { conn })
    }
}

/// `name` as an SQLite identifier: in double quotes, with any inside doubled.
fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn value(v: ValueRef<'_>) -> Value {
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => Value::Int(i),
        ValueRef::Real(f) => Value::Float(f),
        ValueRef::Text(t) => Value::Text(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => Value::Bytes(b.to_vec()),
    }
}

fn failed(e: rusqlite::Error) -> RunError {
    match e.sqlite_error_code() {
        Some(rusqlite::ErrorCode::OperationInterrupted) => RunError::Cancelled,
        _ => RunError::Failed(e.to_string()),
    }
}

impl Session for SqliteSession {
    fn databases(&mut self) -> Result<Vec<String>, String> {
        let mut stmt = self.conn.prepare("PRAGMA database_list").map_err(|e| e.to_string())?;
        let names = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        // `temp` is the session's own scratch space, not a file anyone opened.
        Ok(names.into_iter().filter(|n| n != "temp").collect())
    }

    fn schemas(&mut self, _database: &str) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }

    fn objects(&mut self, database: &str, _schema: &str) -> Result<Vec<Object>, String> {
        let sql = format!(
            "SELECT name, type FROM {}.sqlite_schema \
             WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' \
             ORDER BY name COLLATE NOCASE",
            quoted(database)
        );
        let mut stmt = self.conn.prepare(&sql).map_err(|e| e.to_string())?;
        let objects = stmt
            .query_map([], |row| {
                let kind = if row.get::<_, String>(1)? == "view" { ObjectKind::View } else { ObjectKind::Table };
                Ok(Object { name: row.get(0)?, kind })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(objects)
    }

    fn columns(&mut self, database: &str, _schema: &str, table: &str) -> Result<Vec<String>, String> {
        let mut stmt = self.conn.prepare("SELECT name FROM pragma_table_info(?1, ?2)").map_err(|e| e.to_string())?;
        let names = stmt
            .query_map([table, database], |row| row.get::<_, String>(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(names)
    }

    // SQLite cannot move to another database the way `USE` does: a name without a database
    // in front is looked for in `main`, then in each attached one. So `run.database` changes
    // nothing here; the object list puts the database in front of the names it writes.
    fn run(&mut self, run: &Run, out: &mut dyn FnMut(Event)) -> Result<(), RunError> {
        let mut batch = Batch::new(&self.conn, &run.sql);
        while let Some(mut stmt) = batch.next().map_err(failed)? {
            let width = stmt.column_count();
            if width == 0 {
                // Nothing comes back: it changed something, or set something.
                let before = self.conn.total_changes();
                stmt.raw_execute().map_err(failed)?;
                let changed = self.conn.total_changes().saturating_sub(before);
                out(Event::Affected(changed));
                continue;
            }
            let columns: Vec<Column> = stmt
                .columns()
                .map(|c| Column { name: c.name().to_owned(), type_name: c.decl_type().unwrap_or("").to_owned() })
                .collect();
            out(Event::Columns(columns));
            let mut rows = stmt.raw_query();
            let mut pending = Vec::with_capacity(BATCH.min(run.limit));
            let mut kept = 0;
            while let Some(row) = rows.next().map_err(failed)? {
                if kept == run.limit {
                    if !pending.is_empty() {
                        out(Event::Rows(std::mem::take(&mut pending)));
                    }
                    out(Event::Truncated { kept });
                    break;
                }
                let cells = (0..width).map(|i| row.get_ref(i).map(value)).collect::<Result<Vec<_>, _>>();
                pending.push(cells.map_err(failed)?);
                kept += 1;
                if pending.len() == BATCH {
                    out(Event::Rows(std::mem::take(&mut pending)));
                }
            }
            if !pending.is_empty() {
                out(Event::Rows(pending));
            }
        }
        Ok(())
    }

    fn cancel_handle(&self) -> CancelHandle {
        let interrupt = self.conn.get_interrupt_handle();
        CancelHandle::new(move || interrupt.interrupt())
    }
}
