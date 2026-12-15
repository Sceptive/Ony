// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! MySQL and MariaDB through the public API, against real servers: the ones `ONY_TEST_MYSQL`
//! and `ONY_TEST_MARIADB` name as `user:password@host:port/database`, which
//! scripts/mysql-test-server.sh starts and prints. Each test runs against every server named;
//! with none it says it was skipped and passes, as on CI.
//!
//! The servers are expected to offer TLS with a certificate no one trusts (the images make
//! their own, self-signed), to accept connections without TLS, and to have a second database
//! named `second` that the user can use.

use std::time::{Duration, Instant};

use futures_executor::{block_on, block_on_stream};
use ony_db::{Connection, Engine, Event, Object, ObjectKind, Run, Target, Tls, Value, DEFAULT_LIMIT};

/// The servers' targets, after saying which are left out.
fn servers(test: &str) -> Vec<(&'static str, Target)> {
    let mut out = Vec::new();
    for (name, var) in [("MySQL", "ONY_TEST_MYSQL"), ("MariaDB", "ONY_TEST_MARIADB")] {
        let Ok(spec) = std::env::var(var) else {
            eprintln!("{test}: {name} skipped, {var} is not set (see scripts/mysql-test-server.sh)");
            continue;
        };
        let (login, place) = spec.rsplit_once('@').expect("user:password@host:port/database");
        let (user, password) = login.split_once(':').expect("user:password");
        let (address, database) = place.split_once('/').expect("host:port/database");
        let (host, port) = address.rsplit_once(':').expect("host:port");
        out.push((
            name,
            Target {
                engine: Some(Engine::MySql),
                host: host.to_owned(),
                port: port.parse().expect("a port"),
                user: user.to_owned(),
                password: password.to_owned(),
                database: database.to_owned(),
                tls: Tls::Require,
                trust_server_certificate: true,
                pinned_certificate: None,
                read_only: false,
                local_port: None,
            },
        ));
    }
    out
}

fn open(target: Target) -> Connection {
    block_on(Connection::open(target)).expect("the thread answers").expect("connects")
}

fn run_in(conn: &Connection, database: &str, sql: &str, limit: usize) -> Vec<Event> {
    block_on_stream(conn.run(Run { database: database.to_owned(), sql: sql.to_owned(), limit })).collect()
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

/// The tables the tests read, made afresh in `shop` by each test that reads them (the tests
/// run at once, so each one makes its own).
fn fixture(target: &Target, table: &str) {
    let conn = open(target.clone());
    let events = run(
        &conn,
        &format!(
            "DROP VIEW IF EXISTS {table}_big; DROP TABLE IF EXISTS {table};
             CREATE TABLE {table} (id int PRIMARY KEY, customer varchar(40), total decimal(8,2),
                 placed date, at datetime, ratio double, flags varbinary(4), note text);
             INSERT INTO {table} VALUES
                 (1, 'Ada', 18.40, '2026-01-02', '2026-01-02 09:30:00', 0.5, 0xDEAD, 'first'),
                 (2, 'Grace', NULL, NULL, NULL, NULL, NULL, NULL);
             CREATE VIEW {table}_big AS SELECT * FROM {table} WHERE total > 10;"
        ),
    );
    assert!(matches!(events.last(), Some(Event::Done { .. })), "{events:?}");
}

#[test]
fn the_object_list_shows_databases_then_tables_and_views() {
    for (name, target) in servers("the_object_list_shows_databases_then_tables_and_views") {
        fixture(&target, "list_orders");
        let conn = open(target);
        let databases = block_on(conn.databases()).unwrap().unwrap();
        assert!(databases.contains(&"shop".into()) && databases.contains(&"second".into()), "{name}: {databases:?}");
        // No schemas inside a database: the tables are straight under it.
        assert_eq!(block_on(conn.schemas("shop")).unwrap().unwrap(), Vec::<String>::new());
        let objects = block_on(conn.objects("shop", "")).unwrap().unwrap();
        assert!(
            objects.contains(&Object { name: "list_orders".into(), kind: ObjectKind::Table }),
            "{name}: {objects:?}"
        );
        assert!(
            objects.contains(&Object { name: "list_orders_big".into(), kind: ObjectKind::View }),
            "{name}: {objects:?}"
        );
        let columns = block_on(conn.columns("shop", "", "list_orders_big")).unwrap().unwrap();
        assert_eq!(columns, ["id", "customer", "total", "placed", "at", "ratio", "flags", "note"], "{name}");
        assert_eq!(block_on(conn.columns("shop", "", "nothing_here")).unwrap().unwrap(), Vec::<String>::new());
    }
}

#[test]
fn values_arrive_as_their_columns_types_say() {
    for (name, target) in servers("values_arrive_as_their_columns_types_say") {
        fixture(&target, "typed_orders");
        let conn = open(target);
        let events =
            run(&conn, "SELECT id, customer, total, placed, at, ratio, flags, note FROM typed_orders ORDER BY id");
        let Some(Event::Columns(columns)) = events.first() else { panic!("{name}: {events:?}") };
        assert_eq!(
            columns.iter().map(|c| c.type_name.as_str()).collect::<Vec<_>>(),
            ["int", "varchar", "decimal", "date", "datetime", "double", "varbinary", "text"],
            "{name}"
        );
        assert_eq!(
            rows(&events),
            vec![vec![
                vec![
                    Value::Int(1),
                    text("Ada"),
                    Value::Decimal("18.40".into()),
                    Value::Temporal("2026-01-02".into()),
                    Value::Temporal("2026-01-02 09:30:00".into()),
                    Value::Float(0.5),
                    Value::Bytes(vec![0xde, 0xad]),
                    text("first"),
                ],
                vec![
                    Value::Int(2),
                    text("Grace"),
                    Value::Null,
                    Value::Null,
                    Value::Null,
                    Value::Null,
                    Value::Null,
                    Value::Null
                ],
            ]],
            "{name}"
        );
    }
}

#[test]
fn several_statements_give_several_results_and_counts() {
    for (name, target) in servers("several_statements_give_several_results_and_counts") {
        let conn = open(target);
        let events = run(
            &conn,
            "CREATE TEMPORARY TABLE t (i int);
             INSERT INTO t VALUES (1), (2), (3), (4), (5);
             SELECT count(*) FROM t;
             UPDATE t SET i = i + 1 WHERE i > 2;
             SELECT max(i) FROM t;",
        );
        assert_eq!(rows(&events), vec![vec![vec![Value::Int(5)]], vec![vec![Value::Int(6)]]], "{name}");
        assert!(events.contains(&Event::Affected(5)) && events.contains(&Event::Affected(3)), "{name}: {events:?}");
    }
}

#[test]
fn a_result_keeps_the_limit_and_the_server_stops_sending() {
    for (name, target) in servers("a_result_keeps_the_limit_and_the_server_stops_sending") {
        let conn = open(target);
        // A table of a hundred thousand rows, read by a plain scan, which every server streams
        // (MySQL's hash joins send nothing until they are built, so a big join would not tell
        // a stopped server from a slow one).
        let made = run(
            &conn,
            "CREATE TABLE IF NOT EXISTS limit_digits (d int);
             CREATE TABLE IF NOT EXISTS limit_rows (n int);
             INSERT INTO limit_digits SELECT 0 FROM DUAL WHERE NOT EXISTS (SELECT 1 FROM limit_digits)
                 UNION ALL SELECT 1 FROM DUAL WHERE NOT EXISTS (SELECT 1 FROM limit_digits)
                 UNION ALL SELECT 2 FROM DUAL WHERE NOT EXISTS (SELECT 1 FROM limit_digits)
                 UNION ALL SELECT 3 FROM DUAL WHERE NOT EXISTS (SELECT 1 FROM limit_digits)
                 UNION ALL SELECT 4 FROM DUAL WHERE NOT EXISTS (SELECT 1 FROM limit_digits)
                 UNION ALL SELECT 5 FROM DUAL WHERE NOT EXISTS (SELECT 1 FROM limit_digits)
                 UNION ALL SELECT 6 FROM DUAL WHERE NOT EXISTS (SELECT 1 FROM limit_digits)
                 UNION ALL SELECT 7 FROM DUAL WHERE NOT EXISTS (SELECT 1 FROM limit_digits)
                 UNION ALL SELECT 8 FROM DUAL WHERE NOT EXISTS (SELECT 1 FROM limit_digits)
                 UNION ALL SELECT 9 FROM DUAL WHERE NOT EXISTS (SELECT 1 FROM limit_digits);
             INSERT INTO limit_rows
                 SELECT a.d + 10 * b.d + 100 * c.d + 1000 * d.d + 10000 * e.d
                 FROM limit_digits a, limit_digits b, limit_digits c, limit_digits d, limit_digits e
                 WHERE NOT EXISTS (SELECT 1 FROM limit_rows);",
        );
        assert!(matches!(made.last(), Some(Event::Done { .. })), "{name}: {made:?}");
        let started = Instant::now();
        let events = run_in(&conn, "", "SELECT n FROM limit_rows", 1234);
        assert_eq!(rows(&events)[0].len(), 1234, "{name}");
        assert!(events.contains(&Event::Truncated { kept: 1234 }), "{name}: {events:?}");
        assert!(matches!(events.last(), Some(Event::Done { .. })), "{name}: {:?}", events.last());
        assert!(started.elapsed() < Duration::from_secs(20), "{name}: took {:?}", started.elapsed());
        // The connection is ready for the next run.
        assert_eq!(rows(&run(&conn, "SELECT 1")), vec![vec![vec![Value::Int(1)]]], "{name}");
    }
}

#[test]
fn a_read_only_connection_is_refused_writes_by_the_server() {
    for (name, mut target) in servers("a_read_only_connection_is_refused_writes_by_the_server") {
        fixture(&target, "ro_orders");
        target.read_only = true;
        let conn = open(target);
        let events = run(&conn, "DELETE FROM ro_orders");
        // ER_CANT_EXECUTE_IN_READ_ONLY_TRANSACTION.
        assert!(error(&events).contains("1792"), "{name}: {events:?}");
        assert_eq!(rows(&run(&conn, "SELECT count(*) FROM ro_orders")), vec![vec![vec![Value::Int(2)]]], "{name}");
    }
}

#[test]
fn a_run_can_name_another_database() {
    for (name, target) in servers("a_run_can_name_another_database") {
        let conn = open(target);
        let in_second = run_in(&conn, "second", "SELECT DATABASE()", DEFAULT_LIMIT);
        assert_eq!(rows(&in_second), vec![vec![vec![text("second")]]], "{name}");
        assert_eq!(rows(&run(&conn, "SELECT DATABASE()")), vec![vec![vec![text("shop")]]], "{name}");
        // A USE in the SQL itself is followed: the next run without a database goes home.
        let moved = run(&conn, "USE second; SELECT DATABASE()");
        assert_eq!(rows(&moved), vec![vec![vec![text("second")]]], "{name}");
        assert_eq!(rows(&run(&conn, "SELECT DATABASE()")), vec![vec![vec![text("shop")]]], "{name}");
    }
}

#[test]
fn an_error_carries_the_servers_code_and_stops_the_batch() {
    for (name, target) in servers("an_error_carries_the_servers_code_and_stops_the_batch") {
        let conn = open(target);
        let e = error(&run(&conn, "SELECT * FROM no_such_table")).to_owned();
        assert!(e.contains("no_such_table") && e.contains("1146"), "{name}: {e}");
        let events = run(&conn, "SELECT 1; SELECT * FROM no_such_table; SELECT 3");
        assert_eq!(rows(&events), vec![vec![vec![Value::Int(1)]]], "{name}");
        assert!(error(&events).contains("1146"), "{name}: {events:?}");
    }
}

#[test]
fn a_long_query_is_cancelled_and_the_connection_stays() {
    for (name, target) in servers("a_long_query_is_cancelled_and_the_connection_stays") {
        let conn = open(target);
        let started = Instant::now();
        let rx = conn.run(Run { database: String::new(), sql: "SELECT SLEEP(30)".into(), limit: DEFAULT_LIMIT });
        std::thread::sleep(Duration::from_millis(500));
        conn.cancel();
        let events: Vec<Event> = block_on_stream(rx).collect();
        // KILL QUERY ends SLEEP early with a result of 1 on MySQL, and with error 1317 on
        // MariaDB; either way the run ends at once.
        assert!(matches!(events.last(), Some(Event::Cancelled) | Some(Event::Done { .. })), "{name}: {events:?}");
        assert!(started.elapsed() < Duration::from_secs(10), "{name}: took {:?}", started.elapsed());
        assert_eq!(rows(&run(&conn, "SELECT 2")), vec![vec![vec![Value::Int(2)]]], "{name}");
    }
}

#[test]
fn tls_is_checked_unless_the_certificate_is_trusted() {
    for (name, mut target) in servers("tls_is_checked_unless_the_certificate_is_trusted") {
        let cipher = "SHOW SESSION STATUS LIKE 'Ssl_cipher'";
        let conn = open(target.clone());
        let encrypted = rows(&run(&conn, cipher));
        assert!(matches!(&encrypted[0][0][1], Value::Text(c) if !c.is_empty()), "{name}: {encrypted:?}");
        // The servers' certificates are self-signed: checked, they are refused.
        target.trust_server_certificate = false;
        let refused = block_on(Connection::open(target.clone())).unwrap().err().expect("refused");
        assert!(refused.to_lowercase().contains("certificate"), "{name}: {refused}");
        // Without TLS the session is in the clear.
        target.tls = Tls::Off;
        let conn = open(target);
        let plain = rows(&run(&conn, cipher));
        assert_eq!(plain[0][0][1], text(""), "{name}");
    }
}

#[test]
fn a_wrong_password_says_so() {
    for (name, mut target) in servers("a_wrong_password_says_so") {
        target.password = "not the password".into();
        let e = block_on(Connection::open(target)).unwrap().err().expect("refused");
        // ER_ACCESS_DENIED_ERROR.
        assert!(e.contains("1045"), "{name}: {e}");
    }
}
