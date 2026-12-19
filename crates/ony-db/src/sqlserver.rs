// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! SQL Server, through tiberius.
//!
//! As with PostgreSQL, the session owns a single-threaded tokio runtime and blocks on it for
//! each request. One connection serves every database: SQL Server moves between them with
//! `USE`, which a run naming a database is preceded by.
//!
//! What is typed is split into batches at lines that hold only `GO`, as SSMS and sqlcmd do,
//! and each batch is sent as it is, so `#temp` tables and `SET` options last from one batch
//! to the next. tiberius's query stream gives rows and columns but drops the count of rows
//! each statement changed. So a batch that is a single INSERT, UPDATE, DELETE or MERGE
//! (without OUTPUT) has `SELECT @@ROWCOUNT` added under a name of Ony's, and that result is
//! passed on as the count. A batch of several changes runs without counts. Messages from
//! PRINT are not passed on.
//!
//! A read-only connection asks for read-only application intent, which only a replica in an
//! availability group acts on; for every other server the read-only check before a run is
//! what keeps it read-only.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::TryStreamExt;
use tiberius::{AuthMethod, Client, ColumnData, ColumnType, Config, EncryptionLevel, QueryItem, ToSql};
use tokio::net::TcpStream;
use tokio::runtime::Runtime;
use tokio::sync::Notify;
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};

use crate::{CancelHandle, Column, Event, Object, ObjectKind, Run, RunError, Session, Target, Tls, Value, BATCH};

/// SQL Server's own port, for a server named without an instance.
pub const DEFAULT_PORT: u16 = 1433;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

type Tds = Client<Compat<TcpStream>>;

pub(crate) struct MssqlSession {
    rt: Runtime,
    client: Tds,
    /// How to connect again, after a cancel or a result cut at the limit.
    config: Dial,
    /// The database the connection is in, which the catalog uses when none is named.
    current: String,
    /// What the run under way waits on besides the server: a cancel.
    running: Arc<Mutex<Option<Arc<Notify>>>>,
}

/// Where a session connects: the configuration, and the tunnel's local end when there is one.
struct Dial {
    config: Config,
    local_port: Option<u16>,
    /// A named instance whose port SQL Server Browser gives: the server and the instance, and
    /// the port once it has been given, which a connection made again uses.
    browse: Option<Browse>,
    /// `server\INSTANCE`: the instance, for what the server says about it.
    instance: Option<String>,
}

struct Browse {
    server: String,
    instance: String,
    port: Option<u16>,
}

impl MssqlSession {
    pub(crate) fn open(target: &Target) -> Result<MssqlSession, String> {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
        let mut config = dial(target);
        let (client, browsed) = rt.block_on(connect(&config))?;
        // Connecting again (after a cancel) goes straight to the port the Browser gave.
        if let (Some(browse), Some(port)) = (config.browse.as_mut(), browsed) {
            browse.port = Some(port);
            config.config.port(port);
        }
        let mut session =
            MssqlSession { rt, client, config, current: String::new(), running: Arc::new(Mutex::new(None)) };
        session.current = session.current_database()?;
        Ok(session)
    }

    fn current_database(&mut self) -> Result<String, String> {
        Ok(self.strings("SELECT DB_NAME()", &[])?.pop().and_then(|mut r| r.pop()).unwrap_or_default())
    }

    /// The rows of the first result of `sql`, every cell as text.
    fn strings(&mut self, sql: &str, params: &[&dyn ToSql]) -> Result<Vec<Vec<String>>, String> {
        let client = &mut self.client;
        self.rt.block_on(async {
            let rows = client
                .query(sql, params)
                .await
                .map_err(|e| describe(&e))?
                .into_first_result()
                .await
                .map_err(|e| describe(&e))?;
            Ok(rows.iter().map(|r| (0..r.len()).map(|i| text_of(r, i)).collect()).collect())
        })
    }

    /// `database` in brackets, or the current one when it is empty.
    fn named(&self, database: &str) -> String {
        bracketed(if database.is_empty() { &self.current } else { database })
    }
}

/// How to reach `target`: a named instance without a port of its own is found through SQL
/// Server Browser when connecting, unless a tunnel carries the connection (UDP cannot go
/// through one; the tunnel already goes to the port given).
fn dial(target: &Target) -> Dial {
    let (server, instance) = crate::sql_browser::split_instance(&target.host);
    let browse = match instance {
        Some(instance) if target.local_port.is_none() && crate::sql_browser::asks_browser(target.port) => {
            Some(Browse { server: server.to_owned(), instance: instance.to_owned(), port: None })
        }
        _ => None,
    };
    Dial { config: config(target), local_port: target.local_port, browse, instance: instance.map(str::to_owned) }
}

fn config(target: &Target) -> Config {
    let mut config = Config::new();
    // `server\INSTANCE`: the instance's name also goes to the server, which checks it.
    let (server, instance) = crate::sql_browser::split_instance(&target.host);
    config.host(server);
    if let Some(instance) = instance {
        config.instance_name(instance);
    }
    config.port(if target.port == 0 { DEFAULT_PORT } else { target.port });
    if !target.database.is_empty() {
        config.database(&target.database);
    }
    config.application_name("Ony");
    config.authentication(AuthMethod::sql_server(&target.user, &target.password));
    config.encryption(match target.tls {
        Tls::Require => EncryptionLevel::Required,
        Tls::Prefer => EncryptionLevel::On,
        // SQL Server's "off" still encrypts the login, so the password never goes in the clear.
        Tls::Off => EncryptionLevel::Off,
    });
    if target.trust_server_certificate {
        config.trust_cert();
    }
    config.readonly(target.read_only);
    // A string that is not quite UTF-16 shows with replacement characters instead of failing
    // the whole result.
    config.lossy_utf16_decoding(true);
    config
}

/// Connects, and with a named instance found through SQL Server Browser, says the port it gave.
async fn connect(dial: &Dial) -> Result<(Tds, Option<u16>), String> {
    let mut config = dial.config.clone();
    let mut browsed = None;
    // Through a tunnel: its local end, while the configuration still names the server for
    // the certificate check.
    let first = match (dial.local_port, dial.browse.as_ref()) {
        (Some(port), _) => local(port).await?,
        (None, Some(browse)) if browse.port.is_none() => {
            let addr =
                tokio::time::timeout(CONNECT_TIMEOUT, crate::sql_browser::resolve(&browse.server, &browse.instance))
                    .await
                    .map_err(|_| {
                        format!(
                            "SQL Server Browser on {} did not answer within {} seconds",
                            browse.server,
                            CONNECT_TIMEOUT.as_secs()
                        )
                    })??;
            browsed = Some(addr.port());
            config.port(addr.port());
            tcp_to(addr, &config).await?
        }
        _ => tcp(&config).await?,
    };
    let addr = config.get_addr();
    let client = match Client::connect(config.clone(), first).await {
        // Azure SQL sends the client on to the server that holds the database.
        Err(tiberius::error::Error::Routing { host, port }) => {
            let mut config = config;
            config.host(&host);
            config.port(port);
            Client::connect(config.clone(), tcp(&config).await?).await
        }
        other => other,
    };
    let client = client.map_err(|e| match (&e, config_instance(dial)) {
        // The server checks the instance's name before the login: this port is another's.
        (tiberius::error::Error::Protocol(text), Some(instance)) if text.contains("rejected the requested instance") => {
            format!(
                "{addr} is not the instance {instance}: check the port, or leave it empty for SQL Server Browser to give it"
            )
        }
        _ => describe(&e),
    })?;
    Ok((client, browsed))
}

/// The instance the configuration names, if any.
fn config_instance(dial: &Dial) -> Option<&str> {
    dial.instance.as_deref()
}

async fn local(port: u16) -> Result<Compat<TcpStream>, String> {
    let tcp = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(("127.0.0.1", port)))
        .await
        .map_err(|_| format!("the SSH tunnel did not answer within {} seconds", CONNECT_TIMEOUT.as_secs()))?
        .map_err(|e| format!("the SSH tunnel refused the connection: {e}"))?;
    let _ = tcp.set_nodelay(true);
    Ok(tcp.compat_write())
}

async fn tcp(config: &Config) -> Result<Compat<TcpStream>, String> {
    let tcp = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(config.get_addr()))
        .await
        .map_err(|_| format!("{} did not answer within {} seconds", config.get_addr(), CONNECT_TIMEOUT.as_secs()))?
        .map_err(|e| format!("could not connect to {}: {e}", config.get_addr()))?;
    let _ = tcp.set_nodelay(true);
    Ok(tcp.compat_write())
}

/// The instance at the address SQL Server Browser gave.
async fn tcp_to(addr: std::net::SocketAddr, config: &Config) -> Result<Compat<TcpStream>, String> {
    let tcp = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(addr))
        .await
        .map_err(|_| format!("{} did not answer within {} seconds", config.get_addr(), CONNECT_TIMEOUT.as_secs()))?
        .map_err(|e| format!("could not connect to {}: {e}", config.get_addr()))?;
    let _ = tcp.set_nodelay(true);
    Ok(tcp.compat_write())
}

impl Session for MssqlSession {
    fn databases(&mut self) -> Result<Vec<String>, String> {
        let rows = self
            .strings("SELECT name FROM sys.databases WHERE HAS_DBACCESS(name) = 1 AND state = 0 ORDER BY name", &[])?;
        Ok(rows.into_iter().map(|mut r| r.remove(0)).collect())
    }

    fn schemas(&mut self, database: &str) -> Result<Vec<String>, String> {
        // Left out: sys, INFORMATION_SCHEMA, guest, and the schemas of the fixed database
        // roles (db_owner and the rest, 16384 to 16399), which hold nothing by default.
        let sql = format!(
            "SELECT name FROM {db}.sys.schemas \
             WHERE name NOT IN ('sys', 'INFORMATION_SCHEMA', 'guest') AND NOT (schema_id BETWEEN 16384 AND 16399) \
             ORDER BY name",
            db = self.named(database)
        );
        Ok(self.strings(&sql, &[])?.into_iter().map(|mut r| r.remove(0)).collect())
    }

    fn objects(&mut self, database: &str, schema: &str) -> Result<Vec<Object>, String> {
        let sql = format!(
            "SELECT o.name, o.type FROM {db}.sys.objects o JOIN {db}.sys.schemas s ON s.schema_id = o.schema_id \
             WHERE s.name = @P1 AND o.type IN ('U', 'V') AND o.is_ms_shipped = 0 ORDER BY o.name",
            db = self.named(database)
        );
        let rows = self.strings(&sql, &[&schema])?;
        Ok(rows
            .into_iter()
            .map(|r| Object {
                kind: if r[1] == "V" { ObjectKind::View } else { ObjectKind::Table },
                name: r[0].clone(),
            })
            .collect())
    }

    fn columns(&mut self, database: &str, schema: &str, table: &str) -> Result<Vec<String>, String> {
        let sql = format!(
            "SELECT c.name FROM {db}.sys.columns c JOIN {db}.sys.objects o ON o.object_id = c.object_id \
             JOIN {db}.sys.schemas s ON s.schema_id = o.schema_id \
             WHERE s.name = @P1 AND o.name = @P2 ORDER BY c.column_id",
            db = self.named(database)
        );
        Ok(self.strings(&sql, &[&schema, &table])?.into_iter().map(|mut r| r.remove(0)).collect())
    }

    fn run(&mut self, run: &Run, out: &mut dyn FnMut(Event)) -> Result<(), RunError> {
        let cancel = Arc::new(Notify::new());
        *self.running.lock().unwrap_or_else(|e| e.into_inner()) = Some(cancel.clone());
        let (client, config) = (&mut self.client, &self.config);
        // The database to come back to on a new connection.
        let home = if run.database.is_empty() { self.current.clone() } else { run.database.clone() };
        let result = self.rt.block_on(async {
            if !run.database.is_empty() {
                use_database(client, &run.database).await.map_err(RunError::Failed)?;
            }
            for batch in batches(&run.sql) {
                match run_batch(client, batch, run.limit, &cancel, out).await {
                    Ok(Stop::End) => {}
                    // tiberius cannot be trusted to read a connection back into step after
                    // telling the server to stop (it gives up on the acknowledgement when it
                    // comes in a message of its own, and the connection then answers each
                    // request with the one before's). So a result left unread is left with its
                    // connection: closing it stops the server, and a new one takes its place.
                    // The old one's #temp tables and SET options go with it.
                    Ok(Stop::Limit) => reconnect(client, config, &home).await.map_err(RunError::Failed)?,
                    Ok(Stop::Cancel) => {
                        let _ = reconnect(client, config, &home).await;
                        return Err(RunError::Cancelled);
                    }
                    Err(e) => return Err(e),
                }
            }
            Ok(())
        });
        *self.running.lock().unwrap_or_else(|e| e.into_inner()) = None;
        // A USE in the batch moves the connection; the catalog follows it.
        if let Ok(db) = self.current_database() {
            self.current = db;
        }
        result
    }

    fn cancel_handle(&self) -> CancelHandle {
        let running = self.running.clone();
        CancelHandle::new(move || {
            if let Some(cancel) = running.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                // Kept as a permit if the run is between two awaits, so it is never missed.
                cancel.notify_one();
            }
        })
    }

    fn browsed_port(&self) -> Option<u16> {
        self.config.browse.as_ref().and_then(|b| b.port)
    }
}

/// How reading a batch's results ended.
enum Stop {
    End,
    Limit,
    Cancel,
}

async fn run_batch(
    client: &mut Tds,
    batch: &str,
    limit: usize,
    cancel: &Notify,
    out: &mut dyn FnMut(Event),
) -> Result<Stop, RunError> {
    let counted = is_one_change(batch);
    let sql = if counted { format!("{batch}\n;SELECT @@ROWCOUNT AS {ROWCOUNT}") } else { batch.to_owned() };
    let stop = async {
        let mut stream = tokio::select! {
            biased;
            _ = cancel.notified() => return Ok(Stop::Cancel),
            s = client.simple_query(sql) => s.map_err(|e| RunError::Failed(describe(&e)))?,
        };
        let mut pending: Vec<Vec<Value>> = Vec::new();
        let mut kept = 0;
        // Whether the result being read is the count Ony asked for.
        let mut counting = false;
        loop {
            let item = tokio::select! {
                biased;
                _ = cancel.notified() => {
                    flush(&mut pending, out);
                    return Ok(Stop::Cancel);
                }
                i = stream.try_next() => i,
            };
            match item {
                Err(e) => {
                    flush(&mut pending, out);
                    return Err(RunError::Failed(describe(&e)));
                }
                Ok(None) => {
                    flush(&mut pending, out);
                    return Ok(Stop::End);
                }
                Ok(Some(QueryItem::Metadata(meta)))
                    if counted && meta.columns().len() == 1 && meta.columns()[0].name() == ROWCOUNT_NAME =>
                {
                    flush(&mut pending, out);
                    counting = true;
                }
                Ok(Some(QueryItem::Row(row))) if counting => {
                    if let Some(n) = row.get::<i32, _>(0) {
                        out(Event::Affected(n.max(0) as u64));
                    }
                }
                Ok(Some(QueryItem::Metadata(meta))) => {
                    flush(&mut pending, out);
                    kept = 0;
                    out(Event::Columns(
                        meta.columns()
                            .iter()
                            .map(|c| Column {
                                name: c.name().to_owned(),
                                type_name: type_name(c.column_type()).to_owned(),
                            })
                            .collect(),
                    ));
                }
                Ok(Some(QueryItem::Row(row))) => {
                    if kept == limit {
                        flush(&mut pending, out);
                        out(Event::Truncated { kept });
                        return Ok(Stop::Limit);
                    }
                    pending.push(row.cells().map(|(_, data)| value(data)).collect());
                    kept += 1;
                    if pending.len() == BATCH {
                        flush(&mut pending, out);
                    }
                }
            }
        }
    }
    .await;

    stop
}

async fn use_database(client: &mut Tds, database: &str) -> Result<(), String> {
    // As a batch of its own: in tiberius's `execute`, which goes through sp_executesql, a USE
    // would last only as long as that call.
    let stream = client.simple_query(format!("USE {}", bracketed(database))).await.map_err(|e| describe(&e))?;
    stream.into_results().await.map_err(|e| describe(&e))?;
    Ok(())
}

/// Replaces the connection with a new one in `database`; dropping the old one closes it.
async fn reconnect(client: &mut Tds, dial: &Dial, database: &str) -> Result<(), String> {
    *client = connect(dial).await?.0;
    if !database.is_empty() {
        use_database(client, database).await?;
    }
    Ok(())
}

/// A cell of a catalog query as text, whatever its type.
fn text_of(row: &tiberius::Row, i: usize) -> String {
    match row.get_column_data(i).map(value) {
        Ok(Value::Null) | Err(_) => String::new(),
        Ok(v) => v.display().trim_end().to_owned(),
    }
}

fn flush(pending: &mut Vec<Vec<Value>>, out: &mut dyn FnMut(Event)) {
    if !pending.is_empty() {
        out(Event::Rows(std::mem::take(pending)));
    }
}

/// The batches of a script, split at lines that hold only `GO` (with an optional count, which
/// is not honoured), without the empty ones.
pub(crate) fn batches(sql: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut at = 0;
    for line in sql.split_inclusive('\n') {
        let word = line.trim();
        let is_go = word.len() >= 2
            && word[..2].eq_ignore_ascii_case("go")
            && word[2..].trim().chars().all(|c| c.is_ascii_digit());
        if is_go {
            out.push(&sql[start..at]);
            start = at + line.len();
        }
        at += line.len();
    }
    out.push(&sql[start..]);
    out.into_iter().filter(|b| !b.trim().is_empty()).collect()
}

/// The name the added `SELECT @@ROWCOUNT` goes by, bracketed and bare.
const ROWCOUNT: &str = "[ony:rowcount]";
const ROWCOUNT_NAME: &str = "ony:rowcount";

/// Whether a batch is a single INSERT, UPDATE, DELETE or MERGE that returns no rows, so that
/// `SELECT @@ROWCOUNT` after it gives its count. Anything that does not parse is not.
fn is_one_change(batch: &str) -> bool {
    use sqlparser::dialect::MsSqlDialect;
    let Ok(statements) = sqlparser::parser::Parser::parse_sql(&MsSqlDialect {}, batch) else { return false };
    let [statement] = statements.as_slice() else { return false };
    let text = statement.to_string().to_ascii_uppercase();
    let first = text.split_whitespace().next().unwrap_or("");
    matches!(first, "INSERT" | "UPDATE" | "DELETE" | "MERGE") && !text.contains("OUTPUT")
}

/// An error as SSMS shows it: number, severity, state and line, then the server's message.
fn describe(e: &tiberius::error::Error) -> String {
    match e {
        tiberius::error::Error::Server(t) => {
            let place = if t.procedure().is_empty() { String::new() } else { format!(", Procedure {}", t.procedure()) };
            format!(
                "Msg {}, Level {}, State {}{place}, Line {}\n{}",
                t.code(),
                t.class(),
                t.state(),
                t.line(),
                t.message()
            )
        }
        other => {
            let text = other.to_string();
            crate::untrusted_certificate(&text).unwrap_or(text)
        }
    }
}

/// A name in brackets, as T-SQL quotes it, with any `]` inside doubled.
fn bracketed(name: &str) -> String {
    format!("[{}]", name.replace(']', "]]"))
}

fn type_name(t: ColumnType) -> &'static str {
    match t {
        ColumnType::Null => "",
        ColumnType::Bit | ColumnType::Bitn => "bit",
        ColumnType::Int1 => "tinyint",
        ColumnType::Int2 => "smallint",
        ColumnType::Int4 | ColumnType::Intn => "int",
        ColumnType::Int8 => "bigint",
        ColumnType::Float4 => "real",
        ColumnType::Float8 | ColumnType::Floatn => "float",
        ColumnType::Money => "money",
        ColumnType::Money4 => "smallmoney",
        ColumnType::Datetime | ColumnType::Datetimen => "datetime",
        ColumnType::Datetime4 => "smalldatetime",
        ColumnType::Daten => "date",
        ColumnType::Timen => "time",
        ColumnType::Datetime2 => "datetime2",
        ColumnType::DatetimeOffsetn => "datetimeoffset",
        ColumnType::Decimaln => "decimal",
        ColumnType::Numericn => "numeric",
        ColumnType::Guid => "uniqueidentifier",
        ColumnType::BigVarBin => "varbinary",
        ColumnType::BigBinary => "binary",
        ColumnType::BigVarChar => "varchar",
        ColumnType::BigChar => "char",
        ColumnType::NVarchar => "nvarchar",
        ColumnType::NChar => "nchar",
        ColumnType::Xml => "xml",
        ColumnType::Udt => "udt",
        ColumnType::Text => "text",
        ColumnType::NText => "ntext",
        ColumnType::Image => "image",
        ColumnType::SSVariant => "sql_variant",
    }
}

fn value(data: &ColumnData<'_>) -> Value {
    fn or_null<T>(v: &Option<T>, f: impl FnOnce(&T) -> Value) -> Value {
        v.as_ref().map_or(Value::Null, f)
    }
    match data {
        ColumnData::U8(v) => or_null(v, |n| Value::Int((*n).into())),
        ColumnData::I16(v) => or_null(v, |n| Value::Int((*n).into())),
        ColumnData::I32(v) => or_null(v, |n| Value::Int((*n).into())),
        ColumnData::I64(v) => or_null(v, |n| Value::Int(*n)),
        ColumnData::F32(v) => or_null(v, |n| Value::Float((*n).into())),
        ColumnData::F64(v) => or_null(v, |n| Value::Float(*n)),
        ColumnData::Bit(v) => or_null(v, |b| Value::Bool(*b)),
        ColumnData::String(v) => or_null(v, |s| Value::Text(s.to_string())),
        // Upper case, as SQL Server itself writes a uniqueidentifier.
        ColumnData::Guid(v) => or_null(v, |g| Value::Text(g.to_string().to_ascii_uppercase())),
        ColumnData::Binary(v) => or_null(v, |b| Value::Bytes(b.to_vec())),
        ColumnData::Numeric(v) => or_null(v, |n| Value::Decimal(n.to_string())),
        ColumnData::Xml(v) => or_null(v, |x| Value::Text(x.to_string())),
        // datetime: days since 1900-01-01, and three hundredths of a second since midnight.
        ColumnData::DateTime(v) => or_null(v, |d| {
            let millis = (i128::from(d.seconds_fragments()) * 1000 + 150) / 300;
            Value::Temporal(timestamp(i64::from(d.days()) - DAYS_1900, millis, 3))
        }),
        // smalldatetime: days since 1900-01-01, and minutes since midnight.
        ColumnData::SmallDateTime(v) => or_null(v, |d| {
            Value::Temporal(timestamp(i64::from(d.days()) - DAYS_1900, i128::from(d.seconds_fragments()) * 60, 0))
        }),
        // The rest count days from 0001-01-01, and time in units of 10^-scale seconds.
        ColumnData::Date(v) => or_null(v, |d| Value::Temporal(date(i64::from(d.days()) - DAYS_0001))),
        ColumnData::Time(v) => or_null(v, |t| Value::Temporal(time_of_day(i128::from(t.increments()), t.scale()))),
        ColumnData::DateTime2(v) => or_null(v, |d| {
            let t = d.time();
            Value::Temporal(timestamp(i64::from(d.date().days()) - DAYS_0001, i128::from(t.increments()), t.scale()))
        }),
        // Sent in UTC with the offset beside it; shown in its own time, as SQL Server does.
        ColumnData::DateTimeOffset(v) => or_null(v, |d| {
            let (dt, t) = (d.datetime2(), d.datetime2().time());
            let offset = i128::from(d.offset()) * 60 * 10i128.pow(t.scale().into());
            let local =
                timestamp(i64::from(dt.date().days()) - DAYS_0001, i128::from(t.increments()) + offset, t.scale());
            let sign = if d.offset() < 0 { '-' } else { '+' };
            let minutes = d.offset().unsigned_abs();
            Value::Temporal(format!("{local} {sign}{:02}:{:02}", minutes / 60, minutes % 60))
        }),
    }
}

/// Days from 0001-01-01 and from 1900-01-01 to 1970-01-01.
const DAYS_0001: i64 = 719_162;
const DAYS_1900: i64 = 25_567;

/// A date and time from days since 1970-01-01 and units of 10^-scale seconds since that
/// midnight, which may run past a day either way.
fn timestamp(days: i64, units: i128, scale: u8) -> String {
    let per_day = 86_400 * 10i128.pow(scale.into());
    let days = days + units.div_euclid(per_day) as i64;
    format!("{} {}", date(days), time_of_day(units.rem_euclid(per_day), scale))
}

fn time_of_day(units: i128, scale: u8) -> String {
    let per_second = 10i128.pow(scale.into());
    let (seconds, fraction) = (units / per_second, units % per_second);
    let text = format!("{:02}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60);
    if scale == 0 {
        text
    } else {
        format!("{text}.{fraction:0width$}", width = scale.into())
    }
}

/// The date `days` after 1970-01-01, in the proleptic Gregorian calendar (Howard Hinnant's
/// civil_from_days).
fn date(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn go_lines_split_batches_and_nothing_else_does() {
        let sql = "CREATE TABLE t (i int)\nGO\nINSERT t VALUES (1) -- go on\n  go  \nSELECT 'GO'\nGO 2\n\nGO\n";
        assert_eq!(batches(sql), ["CREATE TABLE t (i int)\n", "INSERT t VALUES (1) -- go on\n", "SELECT 'GO'\n"]);
        assert_eq!(batches("SELECT 1"), ["SELECT 1"]);
        assert_eq!(batches("GOTO here"), ["GOTO here"]);
    }

    #[test]
    fn only_a_batch_of_one_plain_change_is_counted() {
        assert!(is_one_change("UPDATE t SET a = 1 WHERE b = 2"));
        assert!(is_one_change("insert into t values (1), (2);"));
        assert!(!is_one_change("UPDATE t SET a = 1; DELETE FROM u WHERE b = 2"));
        assert!(!is_one_change("CREATE TABLE t (i int)"));
        assert!(!is_one_change("DELETE FROM t OUTPUT deleted.* WHERE a = 1"));
        assert!(!is_one_change("EXEC sp_who"));
        assert!(!is_one_change("this is not sql"));
    }

    #[test]
    fn dates_and_times_are_written_as_sql_server_writes_them() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(-DAYS_0001), "0001-01-01");
        assert_eq!(date(-DAYS_1900), "1900-01-01");
        assert_eq!(date(20_454), "2026-01-01");
        assert_eq!(date(2_932_896), "9999-12-31");
        assert_eq!(time_of_day(452_961_234_567, 7), "12:34:56.1234567");
        assert_eq!(time_of_day(0, 0), "00:00:00");
        assert_eq!(timestamp(0, -1, 0), "1969-12-31 23:59:59");
        assert_eq!(timestamp(0, 86_400_000 + 5, 3), "1970-01-02 00:00:00.005");
    }

    #[test]
    fn brackets_are_doubled_inside_a_bracketed_name() {
        assert_eq!(bracketed("odd]name"), "[odd]]name]");
    }
}
