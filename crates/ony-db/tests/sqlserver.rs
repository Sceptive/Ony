// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! SQL Server through the public API, against a real server: the one `ONY_TEST_SQLSERVER`
//! names as `user:password@host:port/database`, which scripts/mssql-test-server.sh starts and
//! prints. Without it each test says it was skipped and passes. The user needs to be
//! able to create a database (the tests make `ony_fixture` and a second, `ony_fixture2`), and
//! the server's certificate is expected to be one no one trusts, as a fresh SQL Server's
//! self-signed one is.

use std::sync::Once;
use std::time::{Duration, Instant};

use futures_executor::{block_on, block_on_stream};
use ony_db::{Connection, Engine, Event, Object, ObjectKind, Run, Target, Tls, Value, DEFAULT_LIMIT};

fn server(test: &str) -> Option<Target> {
    let Ok(spec) = std::env::var("ONY_TEST_SQLSERVER") else {
        eprintln!("{test}: skipped, ONY_TEST_SQLSERVER is not set (see scripts/mssql-test-server.sh)");
        return None;
    };
    let (login, place) = spec.rsplit_once('@').expect("user:password@host:port/database");
    let (user, password) = login.split_once(':').expect("user:password");
    let (address, database) = place.split_once('/').expect("host:port/database");
    let (host, port) = address.rsplit_once(':').expect("host:port");
    Some(Target {
        engine: Some(Engine::SqlServer),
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
    run_in(conn, "ony_fixture", sql, DEFAULT_LIMIT)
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

fn temporal(s: &str) -> Value {
    Value::Temporal(s.to_owned())
}

fn error(events: &[Event]) -> &str {
    match events.last() {
        Some(Event::Error(e)) => e,
        other => panic!("expected an error, got {other:?} in {events:?}"),
    }
}

fn done(events: &[Event]) {
    assert!(matches!(events.last(), Some(Event::Done { .. })), "ended with {:?}", events.last());
}

/// Two databases with the tables the tests read, made once per test run.
fn fixture(target: &Target) {
    static MADE: Once = Once::new();
    MADE.call_once(|| {
        let conn = open(target.clone());
        let events = run_in(
            &conn,
            "",
            "IF DB_ID('ony_fixture') IS NOT NULL BEGIN ALTER DATABASE ony_fixture SET SINGLE_USER WITH ROLLBACK IMMEDIATE; DROP DATABASE ony_fixture; END
             IF DB_ID('ony_fixture2') IS NOT NULL BEGIN ALTER DATABASE ony_fixture2 SET SINGLE_USER WITH ROLLBACK IMMEDIATE; DROP DATABASE ony_fixture2; END
             GO
             CREATE DATABASE ony_fixture
             GO
             CREATE DATABASE ony_fixture2
             GO
             USE ony_fixture
             GO
             CREATE SCHEMA sales
             GO
             CREATE TABLE sales.orders (id int PRIMARY KEY, customer nvarchar(50), total decimal(8,2), placed date,
                 at datetime2(3), seen datetimeoffset(0), old datetime, flag bit, note varbinary(10), ref uniqueidentifier);
             INSERT sales.orders VALUES
                 (1, N'Ada Łukasz 🚀', 18.40, '2026-01-02', '2026-01-02 03:04:05.678', '2026-01-02 03:04:05 +03:00',
                  '2026-01-02 03:04:05.677', 1, 0xDEAD, '6F9619FF-8B86-D011-B42D-00C04FC964FF'),
                 (2, N'Grace', NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL);
             GO
             CREATE VIEW sales.big_orders AS SELECT * FROM sales.orders WHERE total > 10",
            DEFAULT_LIMIT,
        );
        done(&events);
    });
}

#[test]
fn the_object_list_shows_databases_schemas_and_tables() {
    let Some(target) = server("the_object_list_shows_databases_schemas_and_tables") else { return };
    fixture(&target);
    let conn = open(target);
    let databases = block_on(conn.databases()).unwrap().unwrap();
    assert!(databases.contains(&"ony_fixture".into()) && databases.contains(&"master".into()), "{databases:?}");
    let schemas = block_on(conn.schemas("ony_fixture")).unwrap().unwrap();
    assert_eq!(schemas, ["dbo", "sales"]);
    assert_eq!(
        block_on(conn.objects("ony_fixture", "sales")).unwrap().unwrap(),
        vec![
            Object { name: "big_orders".into(), kind: ObjectKind::View },
            Object { name: "orders".into(), kind: ObjectKind::Table },
        ]
    );
    let columns = block_on(conn.columns("ony_fixture", "sales", "orders")).unwrap().unwrap();
    assert_eq!(&columns[..4], ["id", "customer", "total", "placed"]);
}

#[test]
fn values_come_typed_and_dates_as_sql_server_writes_them() {
    let Some(target) = server("values_come_typed_and_dates_as_sql_server_writes_them") else { return };
    fixture(&target);
    let conn = open(target);
    let events = run(&conn, "SELECT * FROM sales.orders ORDER BY id");
    let Some(Event::Columns(columns)) = events.first() else { panic!("{events:?}") };
    let types: Vec<&str> = columns.iter().map(|c| c.type_name.as_str()).collect();
    assert_eq!(
        types,
        [
            "int",
            "nvarchar",
            "decimal",
            "date",
            "datetime2",
            "datetimeoffset",
            "datetime",
            "bit",
            "varbinary",
            "uniqueidentifier"
        ]
    );
    assert_eq!(
        rows(&events),
        vec![vec![
            vec![
                Value::Int(1),
                text("Ada Łukasz 🚀"),
                Value::Decimal("18.40".into()),
                temporal("2026-01-02"),
                temporal("2026-01-02 03:04:05.678"),
                temporal("2026-01-02 03:04:05 +03:00"),
                temporal("2026-01-02 03:04:05.677"),
                Value::Bool(true),
                Value::Bytes(vec![0xde, 0xad]),
                text("6F9619FF-8B86-D011-B42D-00C04FC964FF"),
            ],
            vec![
                Value::Int(2),
                text("Grace"),
                Value::Null,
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
    done(&events);
}

#[test]
fn a_single_change_gives_its_count_and_temp_tables_last_between_runs() {
    let Some(target) = server("a_single_change_gives_its_count_and_temp_tables_last_between_runs") else { return };
    fixture(&target);
    let conn = open(target);
    let counts = |events: &[Event]| -> Vec<u64> {
        events.iter().filter_map(|e| if let Event::Affected(n) = e { Some(*n) } else { None }).collect()
    };
    done(&run(&conn, "CREATE TABLE #t (i int)"));
    let events = run(&conn, "INSERT #t VALUES (1), (2), (3), (4)");
    assert_eq!(counts(&events), [4], "{events:?}");
    assert!(!events.iter().any(|e| matches!(e, Event::Columns(_))), "the count is not shown as a result: {events:?}");
    let events = run(&conn, "UPDATE #t SET i = i + 1 WHERE i > 1");
    assert_eq!(counts(&events), [3], "{events:?}");
    // Several changes in one batch run, without counts.
    let events = run(&conn, "DELETE FROM #t WHERE i = 1; DELETE FROM #t WHERE i = 5");
    done(&events);
    assert_eq!(rows(&run(&conn, "SELECT COUNT(*) FROM #t")), vec![vec![vec![Value::Int(2)]]]);
}

#[test]
fn go_runs_the_batches_in_order_and_queries_give_results() {
    let Some(target) = server("go_runs_the_batches_in_order_and_queries_give_results") else { return };
    fixture(&target);
    let conn = open(target);
    let events = run(
        &conn,
        "CREATE TABLE #g (i int)\nGO\nINSERT #g VALUES (7)\ngo\nSELECT i FROM #g; SELECT COUNT(*) AS n FROM sales.orders\nGO\n",
    );
    assert_eq!(rows(&events), vec![vec![vec![Value::Int(7)]], vec![vec![Value::Int(2)]]]);
    done(&events);
}

#[test]
fn a_result_keeps_the_limit_and_the_connection_goes_on() {
    let Some(target) = server("a_result_keeps_the_limit_and_the_connection_goes_on") else { return };
    fixture(&target);
    let conn = open(target);
    let started = Instant::now();
    let events = run_in(
        &conn,
        "",
        "SELECT a.object_id FROM sys.all_objects a CROSS JOIN sys.all_objects b CROSS JOIN sys.all_objects c",
        1234,
    );
    assert_eq!(rows(&events)[0].len(), 1234);
    assert!(events.contains(&Event::Truncated { kept: 1234 }), "{:?}", events.last());
    done(&events);
    assert!(started.elapsed() < Duration::from_secs(20), "took {:?}", started.elapsed());
    assert_eq!(rows(&run(&conn, "SELECT 1")), vec![vec![vec![Value::Int(1)]]]);
}

#[test]
fn a_run_names_its_database_and_a_use_moves_the_catalog() {
    let Some(target) = server("a_run_names_its_database_and_a_use_moves_the_catalog") else { return };
    fixture(&target);
    let conn = open(target);
    assert_eq!(
        rows(&run_in(&conn, "ony_fixture2", "SELECT DB_NAME()", DEFAULT_LIMIT)),
        vec![vec![vec![text("ony_fixture2")]]]
    );
    assert_eq!(rows(&run(&conn, "SELECT DB_NAME()")), vec![vec![vec![text("ony_fixture")]]]);
    // The catalog with no database named lists the one the connection is in.
    assert_eq!(block_on(conn.schemas("")).unwrap().unwrap(), ["dbo", "sales"]);
}

#[test]
fn an_error_reads_as_in_ssms_and_the_connection_goes_on() {
    let Some(target) = server("an_error_reads_as_in_ssms_and_the_connection_goes_on") else { return };
    fixture(&target);
    let conn = open(target);
    let e = error(&run(&conn, "SELECT * FROM no_such_table")).to_owned();
    assert!(e.starts_with("Msg 208, Level 16") && e.contains("no_such_table"), "{e}");
    let events = run(&conn, "SELECT 1/0");
    assert!(error(&events).contains("Msg 8134"), "{events:?}");
    assert_eq!(rows(&run(&conn, "SELECT 2")), vec![vec![vec![Value::Int(2)]]]);
}

#[test]
fn a_long_query_is_cancelled_and_the_connection_goes_on() {
    let Some(target) = server("a_long_query_is_cancelled_and_the_connection_goes_on") else { return };
    fixture(&target);
    let conn = open(target);
    let started = Instant::now();
    let rx = conn.run(Run {
        database: String::new(),
        sql: "WAITFOR DELAY '00:00:30'; SELECT 1".into(),
        limit: DEFAULT_LIMIT,
    });
    std::thread::sleep(Duration::from_millis(500));
    conn.cancel();
    let events: Vec<Event> = block_on_stream(rx).collect();
    assert_eq!(events.last(), Some(&Event::Cancelled), "{events:?}");
    assert!(started.elapsed() < Duration::from_secs(10), "took {:?}", started.elapsed());
    assert_eq!(rows(&run(&conn, "SELECT 3")), vec![vec![vec![Value::Int(3)]]]);
}

#[test]
fn an_untrusted_certificate_is_refused_unless_trusted() {
    let Some(mut target) = server("an_untrusted_certificate_is_refused_unless_trusted") else { return };
    let conn = open(target.clone());
    let encrypted = run_in(
        &conn,
        "",
        "SELECT encrypt_option FROM sys.dm_exec_connections WHERE session_id = @@SPID",
        DEFAULT_LIMIT,
    );
    assert_eq!(rows(&encrypted), vec![vec![vec![text("TRUE")]]]);
    target.trust_server_certificate = false;
    let refused = block_on(Connection::open(target)).unwrap().err().expect("refused");
    assert!(refused.to_lowercase().contains("certificate"), "{refused}");
}

#[test]
fn a_wrong_password_says_so() {
    let Some(mut target) = server("a_wrong_password_says_so") else { return };
    target.password = "not the password".into();
    let e = block_on(Connection::open(target)).unwrap().err().expect("refused");
    assert!(e.contains("Msg 18456"), "{e}");
}

/// A SQL Server Browser on a UDP port of its own, answering for `instance` with `port`: SQL
/// Server on Linux has no Browser of its own. The questions it got are kept.
fn fake_browser(instance: &'static str, port: u16) -> (u16, std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>) {
    let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let browser = socket.local_addr().unwrap().port();
    let questions = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = questions.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 1024];
        while let Ok((len, from)) = socket.recv_from(&mut buf) {
            seen.lock().unwrap().push(buf[..len].to_vec());
            let text = format!("ServerName;TEST;InstanceName;{instance};IsClustered;No;Version;16.0;tcp;{port};;");
            let mut answer = vec![0x05];
            answer.extend_from_slice(&(text.len() as u16).to_le_bytes());
            answer.extend_from_slice(text.as_bytes());
            let _ = socket.send_to(&answer, from);
        }
    });
    (browser, questions)
}

/// `server\INSTANCE`: with the port left empty, or the default the editor fills in, SQL
/// Server Browser gives the instance's port; with a port of its own, the Browser is not asked.
#[test]
fn a_named_instance_is_found_through_sql_server_browser() {
    let Some(target) = server("a_named_instance_is_found_through_sql_server_browser") else { return };
    let (browser, questions) = fake_browser("MSSQLSERVER", target.port);
    ony_db::sql_browser::use_browser_port(browser);
    for port in [0, 1433] {
        let named = Target { host: format!("{}\\MSSQLSERVER", target.host), port, ..target.clone() };
        let conn = open(named);
        assert_eq!(conn.browsed_port(), Some(target.port), "the port the Browser gave, asked with port {port}");
        done(&run_in(&conn, "master", "SELECT 1", DEFAULT_LIMIT));
    }
    assert_eq!(questions.lock().unwrap().len(), 2, "asked once for each");
    let own = Target { host: format!("{}\\MSSQLSERVER", target.host), ..target.clone() };
    let conn = open(own);
    assert_eq!(conn.browsed_port(), None, "a port of its own");
    assert_eq!(questions.lock().unwrap().len(), 2, "the Browser was not asked");
    ony_db::sql_browser::use_browser_port(ony_db::sql_browser::BROWSER_PORT);
}

/// A port of its own that belongs to another instance: the server says so before the login,
/// and Ony says which.
#[test]
fn a_port_of_another_instance_is_refused_by_name() {
    let Some(target) = server("a_port_of_another_instance_is_refused_by_name") else { return };
    let wrong = Target { host: format!("{}\\ONYTEST", target.host), ..target.clone() };
    let e = block_on(Connection::open(wrong)).unwrap().err().expect("refused");
    assert!(e.contains("is not the instance ONYTEST"), "{e}");
}
