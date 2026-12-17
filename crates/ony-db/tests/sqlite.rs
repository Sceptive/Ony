// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! SQLite through the public API, as the window will use it: a [`Connection`] on its own
//! thread, awaited. Each test makes its own file.

use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use futures_executor::block_on;
use ony_db::{Column, Connection, Engine, Event, Object, ObjectKind, Run, Target, Value, DEFAULT_LIMIT};

/// A file in the temporary folder, removed when dropped.
struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        // A dropped connection closes the file on its own thread, a moment later, and Windows
        // does not remove a file that is open.
        let end = Instant::now() + Duration::from_secs(10);
        for path in [self.0.clone(), self.0.with_extension("db-journal")] {
            while let Err(e) = std::fs::remove_file(&path) {
                if e.kind() == ErrorKind::NotFound {
                    break;
                }
                if Instant::now() > end {
                    // Not a second panic while a failed test unwinds: that would abort the rest.
                    assert!(thread::panicking(), "{} was left behind: {e}", path.display());
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

/// A database with a table, a view and a few rows, made with rusqlite directly.
fn database(setup: &str) -> TempFile {
    static N: AtomicU32 = AtomicU32::new(0);
    let path = std::env::temp_dir().join(format!(
        "ony-db-test-{}-{}.db",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    // Left by a run that was killed, when this process has the number that one had.
    let _ = std::fs::remove_file(&path);
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(setup).unwrap();
    TempFile(path)
}

const SHOP: &str = "
    CREATE TABLE orders (id INTEGER PRIMARY KEY, customer TEXT, total REAL, note BLOB);
    INSERT INTO orders VALUES (1, 'Ada', 18.4, x'DEAD'), (2, 'Grace', NULL, NULL);
    CREATE TABLE Customers (id INTEGER);
    CREATE VIEW big_orders AS SELECT * FROM orders WHERE total > 10;
";

fn target(file: &TempFile, read_only: bool) -> Target {
    Target {
        engine: Some(Engine::Sqlite),
        database: file.0.to_string_lossy().into_owned(),
        read_only,
        ..Target::default()
    }
}

fn open(file: &TempFile, read_only: bool) -> Connection {
    block_on(Connection::open(target(file, read_only))).expect("the thread answers").expect("opens")
}

/// Every event of a run, in order.
fn run(conn: &Connection, sql: &str, limit: usize) -> Vec<Event> {
    let rx = conn.run(Run { database: String::new(), sql: sql.to_owned(), limit });
    futures_executor::block_on_stream(rx).collect()
}

/// The rows of every result, one list per result.
fn rows(events: &[Event]) -> Vec<Vec<Vec<Value>>> {
    let mut out = Vec::new();
    for e in events {
        match e {
            Event::Columns(_) => out.push(Vec::new()),
            Event::Rows(r) => out.last_mut().expect("rows after columns").extend(r.iter().cloned()),
            _ => {}
        }
    }
    out
}

#[test]
fn the_object_list_shows_main_and_its_tables_and_views_by_name() {
    let file = database(SHOP);
    let conn = open(&file, false);
    assert_eq!(block_on(conn.databases()).unwrap(), Ok(vec!["main".to_owned()]));
    assert_eq!(block_on(conn.schemas("main")).unwrap(), Ok(vec![]));
    let objects = block_on(conn.objects("main", "")).unwrap().unwrap();
    assert_eq!(
        objects,
        vec![
            Object { name: "big_orders".into(), kind: ObjectKind::View },
            Object { name: "Customers".into(), kind: ObjectKind::Table },
            Object { name: "orders".into(), kind: ObjectKind::Table },
        ]
    );
    let columns = |table| block_on(conn.columns("main", "", table)).unwrap().unwrap();
    assert_eq!(columns("orders"), ["id", "customer", "total", "note"]);
    assert_eq!(columns("big_orders"), ["id", "customer", "total", "note"]);
    assert_eq!(columns("nothing_here"), Vec::<String>::new());
}

#[test]
fn a_query_gives_its_columns_then_its_rows_then_done() {
    let file = database(SHOP);
    let conn = open(&file, false);
    let events = run(&conn, "SELECT id, customer, total, note FROM orders ORDER BY id", DEFAULT_LIMIT);
    assert_eq!(
        events[0],
        Event::Columns(vec![
            Column { name: "id".into(), type_name: "INTEGER".into() },
            Column { name: "customer".into(), type_name: "TEXT".into() },
            Column { name: "total".into(), type_name: "REAL".into() },
            Column { name: "note".into(), type_name: "BLOB".into() },
        ])
    );
    assert_eq!(
        rows(&events),
        vec![vec![
            vec![Value::Int(1), Value::Text("Ada".into()), Value::Float(18.4), Value::Bytes(vec![0xde, 0xad])],
            vec![Value::Int(2), Value::Text("Grace".into()), Value::Null, Value::Null],
        ]]
    );
    assert!(matches!(events.last(), Some(Event::Done { .. })), "{events:?}");
}

#[test]
fn several_statements_are_several_results_and_changes_are_counted() {
    let file = database(SHOP);
    let conn = open(&file, false);
    let events = run(
        &conn,
        "SELECT count(*) FROM orders; UPDATE orders SET total = 1; SELECT name FROM sqlite_schema WHERE name = 'orders';",
        DEFAULT_LIMIT,
    );
    assert_eq!(rows(&events), vec![vec![vec![Value::Int(2)]], vec![vec![Value::Text("orders".into())]]]);
    assert!(events.contains(&Event::Affected(2)), "{events:?}");
}

#[test]
fn a_result_keeps_the_limit_and_says_so() {
    let file = database("CREATE TABLE n (i INTEGER);");
    let conn = open(&file, false);
    let sql = "WITH RECURSIVE c(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM c WHERE i < 2000) SELECT i FROM c";
    let events = run(&conn, sql, 1234);
    assert_eq!(rows(&events)[0].len(), 1234);
    assert!(events.contains(&Event::Truncated { kept: 1234 }), "{events:?}");
    // Rows arrive in batches, not one event per row.
    let batches = events.iter().filter(|e| matches!(e, Event::Rows(_))).count();
    assert!(batches > 1 && batches < 10, "{batches} batches");
    assert!(matches!(events.last(), Some(Event::Done { .. })));
}

#[test]
fn a_read_only_connection_cannot_write_even_without_asking() {
    let file = database(SHOP);
    let conn = open(&file, true);
    let events = run(&conn, "DELETE FROM orders", DEFAULT_LIMIT);
    match events.last() {
        Some(Event::Error(e)) => assert!(e.contains("readonly") || e.contains("read-only"), "{e}"),
        other => panic!("expected an error, got {other:?}"),
    }
    // It can still read.
    assert_eq!(rows(&run(&conn, "SELECT count(*) FROM orders", DEFAULT_LIMIT)), vec![vec![vec![Value::Int(2)]]]);
}

#[test]
fn an_error_ends_the_run_with_the_engines_message() {
    let file = database(SHOP);
    let conn = open(&file, false);
    let events = run(&conn, "SELECT * FROM no_such_table", DEFAULT_LIMIT);
    match events.as_slice() {
        [Event::Error(e)] => assert!(e.contains("no_such_table"), "{e}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_missing_file_is_an_error_and_is_not_made() {
    let path = std::env::temp_dir().join(format!("ony-db-test-missing-{}.db", std::process::id()));
    let target =
        Target { engine: Some(Engine::Sqlite), database: path.to_string_lossy().into_owned(), ..Target::default() };
    let opened = block_on(Connection::open(target)).unwrap();
    assert!(opened.is_err());
    assert!(!path.exists(), "a mistyped path must not leave a file behind");
}

#[test]
fn a_file_that_is_not_a_database_fails_to_open() {
    let file = database("");
    std::fs::write(&file.0, b"this is not a database, just some text in a file").unwrap();
    assert!(block_on(Connection::open(target(&file, false))).unwrap().is_err());
}

#[test]
fn a_long_query_is_cancelled_from_another_thread() {
    let file = database("");
    let conn = open(&file, false);
    // Counts for ever: only a cancel ends it.
    let rx = conn.run(Run {
        database: String::new(),
        sql: "WITH RECURSIVE c(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM c) SELECT count(*) FROM c".into(),
        limit: DEFAULT_LIMIT,
    });
    thread::sleep(Duration::from_millis(200));
    conn.cancel();
    let events: Vec<Event> = futures_executor::block_on_stream(rx).collect();
    assert_eq!(events.last(), Some(&Event::Cancelled), "{events:?}");
    // The session is still usable afterwards.
    assert_eq!(rows(&run(&conn, "SELECT 1", DEFAULT_LIMIT)), vec![vec![vec![Value::Int(1)]]]);
}

#[test]
fn a_target_that_is_no_database_says_so() {
    let target = Target { engine: None, host: "localhost".into(), ..Target::default() };
    let err = block_on(Connection::open(target)).unwrap().err().unwrap();
    assert!(err.contains("not a database"), "{err}");
}
