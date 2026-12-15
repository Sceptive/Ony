// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! PostgreSQL through the public API, against a real server: the one `ONY_TEST_POSTGRES`
//! names as `user:password@host:port/database`, which scripts/pg-test-server.sh starts and
//! prints. Without it each test says it was skipped and passes, as on CI.
//!
//! The server is expected to offer TLS with a certificate no one trusts (the script's is
//! self-signed), to accept connections without TLS, and to have a second database named
//! `second` that the user can connect to.

use std::sync::Once;
use std::time::{Duration, Instant};

use futures_executor::{block_on, block_on_stream};
use ony_db::{Connection, Engine, Event, Object, ObjectKind, Run, Target, Tls, Value, DEFAULT_LIMIT};

/// The server's target, or `None` (after saying so) when no server is set.
fn server(test: &str) -> Option<Target> {
    let Ok(spec) = std::env::var("ONY_TEST_POSTGRES") else {
        eprintln!("{test}: skipped, ONY_TEST_POSTGRES is not set (see scripts/pg-test-server.sh)");
        return None;
    };
    let (login, place) = spec.rsplit_once('@').expect("user:password@host:port/database");
    let (user, password) = login.split_once(':').expect("user:password");
    let (address, database) = place.split_once('/').expect("host:port/database");
    let (host, port) = address.rsplit_once(':').expect("host:port");
    Some(Target {
        engine: Some(Engine::Postgres),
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
    })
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

/// The tables the tests read, made once per test run in their own schema.
fn fixture(target: &Target) {
    static MADE: Once = Once::new();
    MADE.call_once(|| {
        let conn = open(target.clone());
        let events = run(
            &conn,
            "DROP SCHEMA IF EXISTS ony_fixture CASCADE;
             CREATE SCHEMA ony_fixture;
             CREATE TABLE ony_fixture.orders (id int PRIMARY KEY, customer text, total numeric(8,2), placed date);
             INSERT INTO ony_fixture.orders VALUES (1, 'Ada', 18.40, '2026-01-02'), (2, 'Grace', NULL, NULL);
             CREATE VIEW ony_fixture.big_orders AS SELECT * FROM ony_fixture.orders WHERE total > 10;
             CREATE MATERIALIZED VIEW ony_fixture.Totals AS SELECT sum(total) FROM ony_fixture.orders;
             CREATE TABLE ony_fixture.events (at date) PARTITION BY RANGE (at);
             CREATE TABLE ony_fixture.events_2026 PARTITION OF ony_fixture.events FOR VALUES FROM ('2026-01-01') TO ('2027-01-01');",
        );
        assert!(matches!(events.last(), Some(Event::Done { .. })), "{events:?}");
    });
}

#[test]
fn the_object_list_shows_databases_schemas_and_tables() {
    let Some(target) = server("the_object_list_shows_databases_schemas_and_tables") else { return };
    fixture(&target);
    let conn = open(target);
    let databases = block_on(conn.databases()).unwrap().unwrap();
    assert!(databases.contains(&"shop".into()) && databases.contains(&"second".into()), "{databases:?}");
    assert!(!databases.iter().any(|d| d.starts_with("template")), "{databases:?}");
    let schemas = block_on(conn.schemas("shop")).unwrap().unwrap();
    assert!(schemas.contains(&"public".into()) && schemas.contains(&"ony_fixture".into()), "{schemas:?}");
    assert!(!schemas.iter().any(|s| s.starts_with("pg_") || s == "information_schema"), "{schemas:?}");
    // Partitions are left out; the partitioned table stands for them.
    assert_eq!(
        block_on(conn.objects("shop", "ony_fixture")).unwrap().unwrap(),
        vec![
            Object { name: "big_orders".into(), kind: ObjectKind::View },
            Object { name: "events".into(), kind: ObjectKind::Table },
            Object { name: "orders".into(), kind: ObjectKind::Table },
            Object { name: "totals".into(), kind: ObjectKind::View },
        ]
    );
    assert_eq!(
        block_on(conn.columns("shop", "ony_fixture", "big_orders")).unwrap().unwrap(),
        ["id", "customer", "total", "placed"]
    );
}

#[test]
fn a_query_gives_its_rows_as_the_server_writes_them() {
    let Some(target) = server("a_query_gives_its_rows_as_the_server_writes_them") else { return };
    fixture(&target);
    let conn = open(target);
    let events = run(&conn, "SELECT id, customer, total, placed FROM ony_fixture.orders ORDER BY id");
    let Some(Event::Columns(columns)) = events.first() else { panic!("{events:?}") };
    assert_eq!(columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["id", "customer", "total", "placed"]);
    assert_eq!(
        rows(&events),
        vec![vec![
            vec![text("1"), text("Ada"), text("18.40"), text("2026-01-02")],
            vec![text("2"), text("Grace"), Value::Null, Value::Null],
        ]]
    );
    assert!(matches!(events.last(), Some(Event::Done { .. })));
}

#[test]
fn several_statements_give_several_results_counts_and_notices() {
    let Some(target) = server("several_statements_give_several_results_counts_and_notices") else { return };
    let conn = open(target);
    let events = run(
        &conn,
        "CREATE TEMP TABLE t AS SELECT generate_series(1, 5) AS i;
         SELECT count(*) FROM t;
         UPDATE t SET i = i + 1 WHERE i > 2;
         DO $$ BEGIN RAISE NOTICE 'hello from the server'; END $$;
         SELECT max(i) FROM t;",
    );
    assert_eq!(rows(&events), vec![vec![vec![text("5")]], vec![vec![text("6")]]]);
    assert!(events.contains(&Event::Affected(3)), "{events:?}");
    assert!(events.iter().any(|e| matches!(e, Event::Message(m) if m.contains("hello from the server"))), "{events:?}");
}

#[test]
fn a_result_keeps_the_limit_and_the_server_stops_sending() {
    let Some(target) = server("a_result_keeps_the_limit_and_the_server_stops_sending") else { return };
    let conn = open(target);
    let started = Instant::now();
    // A billion rows: only stopping the server at the limit ends this quickly.
    let events = run_in(&conn, "", "SELECT generate_series(1, 1000000000)", 1234);
    assert_eq!(rows(&events)[0].len(), 1234);
    assert!(events.contains(&Event::Truncated { kept: 1234 }), "{events:?}");
    assert!(matches!(events.last(), Some(Event::Done { .. })), "{:?}", events.last());
    assert!(started.elapsed() < Duration::from_secs(20), "took {:?}", started.elapsed());
    // The connection is ready for the next run.
    assert_eq!(rows(&run(&conn, "SELECT 1")), vec![vec![vec![text("1")]]]);
}

#[test]
fn a_read_only_connection_is_refused_writes_by_the_server() {
    let Some(mut target) = server("a_read_only_connection_is_refused_writes_by_the_server") else { return };
    fixture(&target);
    target.read_only = true;
    let conn = open(target);
    let events = run(&conn, "DELETE FROM ony_fixture.orders");
    assert!(error(&events).contains("25006"), "{events:?}");
    // In every database it opens, not only the first.
    let events = run_in(&conn, "second", "CREATE TABLE should_not_exist (i int)", DEFAULT_LIMIT);
    assert!(error(&events).contains("25006"), "{events:?}");
    assert_eq!(rows(&run(&conn, "SELECT count(*) FROM ony_fixture.orders")), vec![vec![vec![text("2")]]]);
}

#[test]
fn a_run_can_name_another_database() {
    let Some(target) = server("a_run_can_name_another_database") else { return };
    let conn = open(target);
    let in_second = run_in(&conn, "second", "SELECT current_database()", DEFAULT_LIMIT);
    assert_eq!(rows(&in_second), vec![vec![vec![text("second")]]]);
    assert_eq!(rows(&run(&conn, "SELECT current_database()")), vec![vec![vec![text("shop")]]]);
    let objects = block_on(conn.objects("second", "public")).unwrap();
    assert!(objects.is_ok(), "{objects:?}");
}

#[test]
fn an_error_carries_the_servers_message_and_sqlstate() {
    let Some(target) = server("an_error_carries_the_servers_message_and_sqlstate") else { return };
    let conn = open(target);
    let events = run(&conn, "SELECT * FROM no_such_table");
    let e = error(&events);
    assert!(e.contains("no_such_table") && e.contains("42P01"), "{e}");
    // A batch stops at its first error, as psql's does not but the protocol does.
    let events = run(&conn, "SELECT 1; SELECT 1/0; SELECT 3");
    assert_eq!(rows(&events), vec![vec![vec![text("1")]]]);
    assert!(error(&events).contains("22012"), "{events:?}");
}

#[test]
fn a_long_query_is_cancelled_and_the_connection_stays() {
    let Some(target) = server("a_long_query_is_cancelled_and_the_connection_stays") else { return };
    let conn = open(target);
    let started = Instant::now();
    let rx = conn.run(Run { database: String::new(), sql: "SELECT pg_sleep(30)".into(), limit: DEFAULT_LIMIT });
    std::thread::sleep(Duration::from_millis(300));
    conn.cancel();
    let events: Vec<Event> = block_on_stream(rx).collect();
    assert_eq!(events.last(), Some(&Event::Cancelled), "{events:?}");
    assert!(started.elapsed() < Duration::from_secs(10), "took {:?}", started.elapsed());
    assert_eq!(rows(&run(&conn, "SELECT 2")), vec![vec![vec![text("2")]]]);
}

#[test]
fn a_query_that_the_server_cancels_itself_is_an_error_not_a_cancel() {
    let Some(target) = server("a_query_that_the_server_cancels_itself_is_an_error_not_a_cancel") else { return };
    let conn = open(target);
    let events = run(&conn, "SET statement_timeout = 100; SELECT pg_sleep(5)");
    assert!(error(&events).contains("57014"), "{events:?}");
}

#[test]
fn tls_is_checked_unless_the_certificate_is_trusted() {
    let Some(mut target) = server("tls_is_checked_unless_the_certificate_is_trusted") else { return };
    let conn = open(target.clone());
    assert_eq!(
        rows(&run(&conn, "SELECT ssl FROM pg_stat_ssl WHERE pid = pg_backend_pid()")),
        vec![vec![vec![text("t")]]]
    );
    // Trusted as it is, the certificate is named, to remember; remembered, only it is accepted.
    let sha = conn.certificate().expect("the certificate is named").to_owned();
    assert_eq!(sha.len(), 64, "{sha}");
    target.pinned_certificate = Some(sha.to_uppercase());
    open(target.clone());
    target.pinned_certificate = Some("00".repeat(32));
    let refused = block_on(Connection::open(target.clone())).unwrap().err().expect("another is refused");
    assert!(refused.contains(ony_db::CHANGED_CERTIFICATE) && refused.contains(&sha), "{refused}");
    target.pinned_certificate = None;
    // The test server's certificate is self-signed: checked, it is refused.
    target.trust_server_certificate = false;
    let refused = block_on(Connection::open(target.clone())).unwrap().err().expect("refused");
    assert!(refused.to_lowercase().contains("certificate"), "{refused}");
    // Without TLS the session is in the clear.
    target.tls = Tls::Off;
    let conn = open(target);
    assert_eq!(
        rows(&run(&conn, "SELECT ssl FROM pg_stat_ssl WHERE pid = pg_backend_pid()")),
        vec![vec![vec![text("f")]]]
    );
}

#[test]
fn a_wrong_password_says_so() {
    let Some(mut target) = server("a_wrong_password_says_so") else { return };
    target.password = "not the password".into();
    let e = block_on(Connection::open(target)).unwrap().err().expect("refused");
    assert!(e.contains("password") && e.contains("28P01"), "{e}");
}
