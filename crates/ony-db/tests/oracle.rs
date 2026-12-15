// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Oracle through the public API, against a real server: the one `ONY_TEST_ORACLE` names as
//! `user:password@host:port/service`, which scripts/oracle-test-server.sh starts and prints.
//! Without it each test says it was skipped and passes, as on CI.
//!
//! The server is expected to listen without TLS only (as the test container does), and the
//! user to be able to create tables in its own schema.

#![cfg(feature = "oracle")]

use std::sync::Once;
use std::time::{Duration, Instant};

use futures_executor::{block_on, block_on_stream};
use ony_db::{Connection, Engine, Event, Object, ObjectKind, Run, Target, Tls, Value, DEFAULT_LIMIT};

/// The server's target, or `None` (after saying so) when no server is set.
fn server(test: &str) -> Option<Target> {
    let Ok(spec) = std::env::var("ONY_TEST_ORACLE") else {
        eprintln!("{test}: skipped, ONY_TEST_ORACLE is not set (see scripts/oracle-test-server.sh)");
        return None;
    };
    let (login, place) = spec.rsplit_once('@').expect("user:password@host:port/service");
    let (user, password) = login.split_once(':').expect("user:password");
    let (address, service) = place.split_once('/').expect("host:port/service");
    let (host, port) = address.rsplit_once(':').expect("host:port");
    Some(Target {
        engine: Some(Engine::Oracle),
        host: host.to_owned(),
        port: port.parse().expect("a port"),
        user: user.to_owned(),
        password: password.to_owned(),
        database: service.to_owned(),
        tls: Tls::Off,
        trust_server_certificate: false,
        pinned_certificate: None,
        read_only: false,
        local_port: None,
    })
}

fn open(target: Target) -> Connection {
    block_on(Connection::open(target)).expect("the thread answers").expect("connects")
}

fn run_in(conn: &Connection, schema: &str, sql: &str, limit: usize) -> Vec<Event> {
    block_on_stream(conn.run(Run { database: schema.to_owned(), sql: sql.to_owned(), limit })).collect()
}

fn run(conn: &Connection, sql: &str) -> Vec<Event> {
    run_in(conn, "", sql, DEFAULT_LIMIT)
}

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

fn text(s: &str) -> Value {
    Value::Text(s.to_owned())
}

fn error(events: &[Event]) -> &str {
    match events.last() {
        Some(Event::Error(e)) => e,
        other => panic!("expected an error, got {other:?} in {events:?}"),
    }
}

fn done(events: &[Event]) -> bool {
    matches!(events.last(), Some(Event::Done { .. }))
}

/// The table and view the tests read, made once per test run. The PL/SQL block drops what an
/// earlier run left, and is split from the rest at its `/` line.
fn fixture(target: &Target) {
    static MADE: Once = Once::new();
    MADE.call_once(|| {
        let conn = open(target.clone());
        let events = run(
            &conn,
            "BEGIN
               FOR o IN (SELECT object_name, object_type FROM user_objects
                         WHERE object_name IN ('ONY_ITEMS', 'ONY_ITEMS_V')) LOOP
                 EXECUTE IMMEDIATE 'DROP ' || o.object_type || ' ' || o.object_name;
               END LOOP;
             END;
             /
             CREATE TABLE ony_items (
               id NUMBER(10) PRIMARY KEY, name VARCHAR2(50), price NUMBER(10,2), ratio BINARY_DOUBLE,
               made DATE, stamp TIMESTAMP(3), raw_bytes RAW(4), notes CLOB
             );
             INSERT INTO ony_items VALUES (1, 'Kraków', 12.5, 0.25, DATE '2026-01-02',
               TIMESTAMP '2026-01-02 03:04:05.678', HEXTORAW('DEADBEEF'), 'a note; with a semicolon');
             INSERT INTO ony_items (id) VALUES (2);
             CREATE VIEW ony_items_v AS SELECT id, name FROM ony_items;",
        );
        assert!(done(&events), "{events:?}");
    });
}

#[test]
fn the_object_list_shows_schemas_and_their_tables() {
    let Some(target) = server("the_object_list_shows_schemas_and_their_tables") else { return };
    fixture(&target);
    let conn = open(target);
    let schemas = block_on(conn.databases()).unwrap().unwrap();
    assert!(schemas.contains(&"ONY_TEST".into()), "{schemas:?}");
    // Oracle's own schemas are left out.
    assert!(!schemas.iter().any(|s| s == "SYS" || s == "SYSTEM"), "{schemas:?}");
    assert_eq!(block_on(conn.schemas("ONY_TEST")).unwrap().unwrap(), Vec::<String>::new());
    let objects = block_on(conn.objects("ONY_TEST", "")).unwrap().unwrap();
    assert!(objects.contains(&Object { name: "ONY_ITEMS".into(), kind: ObjectKind::Table }), "{objects:?}");
    assert!(objects.contains(&Object { name: "ONY_ITEMS_V".into(), kind: ObjectKind::View }), "{objects:?}");
    assert_eq!(block_on(conn.columns("ONY_TEST", "", "ONY_ITEMS_V")).unwrap().unwrap(), ["ID", "NAME"]);
}

#[test]
fn a_query_gives_each_type_as_its_value() {
    let Some(target) = server("a_query_gives_each_type_as_its_value") else { return };
    fixture(&target);
    let conn = open(target);
    let events = run(&conn, "SELECT * FROM ony_items ORDER BY id");
    let Some(Event::Columns(columns)) = events.first() else { panic!("{events:?}") };
    assert_eq!(columns[0].name, "ID");
    assert_eq!(columns[2].type_name, "NUMBER(10,2)");
    assert_eq!(
        rows(&events),
        vec![vec![
            vec![
                Value::Int(1),
                text("Kraków"),
                Value::Decimal("12.5".into()),
                Value::Float(0.25),
                Value::Temporal("2026-01-02 00:00:00".into()),
                Value::Temporal("2026-01-02 03:04:05.678000000".into()),
                Value::Bytes(vec![0xde, 0xad, 0xbe, 0xef]),
                text("a note; with a semicolon"),
            ],
            vec![
                Value::Int(2),
                Value::Null,
                Value::Null,
                Value::Null,
                Value::Null,
                Value::Null,
                Value::Null,
                Value::Null
            ],
        ]]
    );
    assert!(done(&events));
}

#[test]
fn a_script_gives_results_counts_and_runs_plsql() {
    let Some(target) = server("a_script_gives_results_counts_and_runs_plsql") else { return };
    fixture(&target);
    let conn = open(target);
    let events = run(
        &conn,
        "SELECT count(*) FROM ony_items;
         UPDATE ony_items SET price = price WHERE id = 1;
         DECLARE n NUMBER; BEGIN SELECT count(*) INTO n FROM ony_items; END;
         /
         SELECT 'after' FROM dual;",
    );
    assert_eq!(rows(&events), vec![vec![vec![Value::Int(2)]], vec![vec![text("after")]]]);
    assert!(events.contains(&Event::Affected(1)), "{events:?}");
    assert!(events.iter().any(|e| matches!(e, Event::Message(m) if m.contains("PL/SQL"))), "{events:?}");
    assert!(done(&events), "{events:?}");
}

#[test]
fn a_change_is_committed() {
    let Some(target) = server("a_change_is_committed") else { return };
    let conn = open(target.clone());
    // A table of its own: the other tests read ony_items at the same time.
    let made = run(
        &conn,
        "BEGIN EXECUTE IMMEDIATE 'DROP TABLE ony_commit'; EXCEPTION WHEN OTHERS THEN NULL; END;
         /
         CREATE TABLE ony_commit (id NUMBER);
         INSERT INTO ony_commit VALUES (7);",
    );
    assert!(done(&made), "{made:?}");
    // Another session sees the row: committed, not left in this one's transaction.
    let other = open(target);
    assert_eq!(rows(&run(&other, "SELECT id FROM ony_commit")), vec![vec![vec![Value::Int(7)]]]);
}

#[test]
fn a_result_keeps_the_limit() {
    let Some(target) = server("a_result_keeps_the_limit") else { return };
    let conn = open(target);
    let started = Instant::now();
    let events = run_in(&conn, "", "SELECT level FROM dual CONNECT BY level <= 10000000", 1234);
    assert_eq!(rows(&events)[0].len(), 1234);
    assert!(events.contains(&Event::Truncated { kept: 1234 }), "{events:?}");
    assert!(done(&events), "{:?}", events.last());
    assert!(started.elapsed() < Duration::from_secs(20), "took {:?}", started.elapsed());
    assert_eq!(rows(&run(&conn, "SELECT 1 FROM dual")), vec![vec![vec![Value::Int(1)]]]);
}

#[test]
fn a_read_only_connection_is_refused_changes_by_the_server() {
    let Some(mut target) = server("a_read_only_connection_is_refused_changes_by_the_server") else { return };
    fixture(&target);
    let writer = open(target.clone());
    target.read_only = true;
    let conn = open(target);
    let events = run(&conn, "DELETE FROM ony_items");
    assert!(error(&events).contains("ORA-01456"), "{events:?}");
    // And again: each run is a read-only transaction of its own.
    let events = run(&conn, "UPDATE ony_items SET id = id");
    assert!(error(&events).contains("ORA-01456"), "{events:?}");
    // Nothing changed. (Counted by an ordinary session: a read-only transaction that reads a
    // table made seconds before, as the fixture's is, gets ORA-01466 from Oracle.)
    assert_eq!(rows(&run(&writer, "SELECT count(*) FROM ony_items")), vec![vec![vec![Value::Int(2)]]]);
    assert_eq!(rows(&run(&conn, "SELECT 1 FROM dual")), vec![vec![vec![Value::Int(1)]]]);
}

#[test]
fn a_run_goes_to_the_schema_it_names() {
    let Some(target) = server("a_run_goes_to_the_schema_it_names") else { return };
    let conn = open(target);
    let current = "SELECT sys_context('USERENV', 'CURRENT_SCHEMA') FROM dual";
    assert_eq!(rows(&run_in(&conn, "SYS", current, DEFAULT_LIMIT)), vec![vec![vec![text("SYS")]]]);
    assert_eq!(rows(&run_in(&conn, "ONY_TEST", current, DEFAULT_LIMIT)), vec![vec![vec![text("ONY_TEST")]]]);
}

#[test]
fn an_error_carries_the_ora_code_and_stops_the_script() {
    let Some(target) = server("an_error_carries_the_ora_code_and_stops_the_script") else { return };
    let conn = open(target);
    let e = run(&conn, "SELECT * FROM no_such_table");
    assert!(error(&e).contains("ORA-00942"), "{e:?}");
    let events = run(&conn, "SELECT 1 FROM dual; SELECT 1/0 FROM dual; SELECT 3 FROM dual");
    assert_eq!(rows(&events)[0], vec![vec![Value::Int(1)]]);
    assert!(error(&events).contains("ORA-01476"), "{events:?}");
}

#[test]
fn stopping_a_long_result_cancels_and_the_connection_stays() {
    let Some(target) = server("stopping_a_long_result_cancels_and_the_connection_stays") else { return };
    let conn = open(target);
    let started = Instant::now();
    let rx = conn.run(Run {
        database: String::new(),
        sql: "SELECT level, rpad('x', 2000, 'x') FROM dual CONNECT BY level <= 100000000".into(),
        limit: usize::MAX,
    });
    std::thread::sleep(Duration::from_millis(800));
    conn.cancel();
    let events: Vec<Event> = block_on_stream(rx).collect();
    assert_eq!(events.last(), Some(&Event::Cancelled), "{:?}", events.last());
    assert!(started.elapsed() < Duration::from_secs(15), "took {:?}", started.elapsed());
    assert_eq!(rows(&run(&conn, "SELECT 2 FROM dual")), vec![vec![vec![Value::Int(2)]]]);
}

#[test]
fn tls_required_fails_where_there_is_none_and_preferred_falls_back() {
    let Some(mut target) = server("tls_required_fails_where_there_is_none_and_preferred_falls_back") else { return };
    target.tls = Tls::Require;
    let refused = block_on(Connection::open(target.clone())).unwrap().err().expect("no TLS listener");
    assert!(refused.contains("TLS") && refused.contains("When the server offers it"), "{refused}");
    target.tls = Tls::Prefer;
    let conn = open(target);
    assert_eq!(rows(&run(&conn, "SELECT 1 FROM dual")), vec![vec![vec![Value::Int(1)]]]);
}

#[test]
fn a_wrong_password_says_so() {
    let Some(mut target) = server("a_wrong_password_says_so") else { return };
    target.password = "not the password".into();
    let e = block_on(Connection::open(target)).unwrap().err().expect("refused");
    assert!(e.contains("ORA-01017"), "{e}");
}
