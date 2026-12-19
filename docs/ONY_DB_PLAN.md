# Database connections: the plan

Written on 2026-12-13. Decided on 2026-12-13: SQLite joins phase 1, Oracle ships while its
driver is in beta, connections can be read-only, and the SSH jump host waits for phase 2.

**Status (2026-12-14):** phase 1 is built and merged, and so is most of phase 2: the SSH jump
host (a tunnel, as RDP and VNC have it), the query tabs kept with the connection across restarts
(`OnyDbQueries`), MySQL and MariaDB, copying rows and exporting to CSV, and completion of
database, schema, table and column names. What is left:

- the UI tests with a fake `Session` (step 6); `DbView`'s UI test runs against SQLite instead;
- checking that restored database tabs reconnect, and how much each driver adds to the package (step 7);
- the rest of phase 2: the other sign-ins;
- Oracle's driver leaving beta, then dropping "(beta)" from the editor.

## What it is

A database becomes one more kind of connection in the tree, beside RDP, VNC, SSH and the
web. Opening one opens a tab with three parts, and nothing more:

```
┌──────────────────┬──────────────────────────────────────────────┐
│ ▾ sales          │  query                                       │
│   ▾ dbo          │  SELECT TOP 100 * FROM dbo.orders            │
│     ▸ Tables     │                                              │
│       orders     ├──────────────────────────────────────────────┤
│       customers  │  results                                     │
│     ▸ Views      │  id │ customer │ total  │ created            │
│ ▸ hr             │  1  │ 1042     │ 18.40  │ 2026-12-01 09:12   │
│ ▸ master         │  …                                           │
└──────────────────┴──────────────────────────────────────────────┘
```

- **The object list** (the second sidebar, inside the tab): the server's databases, their
  schemas, and each schema's tables and views, loaded as they are opened.
- **The query panel**: SQL with highlighting. Cmd-Return runs the selection, or everything
  when nothing is selected; Cmd-. cancels.
- **The result panel**: the rows in a grid, then the row count and the time taken, or the
  server's error. A batch with several result sets shows one tab per set.

The database selected in the object list is the one the query runs in. Double-clicking a
table puts `SELECT … FROM` that table (the first 100 rows) in the query panel and runs it.

A connection can be marked **read-only**: Ony then opens the session read-only where the
engine allows it, and asks before running a statement that would change anything (below).

**Phase 1** supports SQL Server, PostgreSQL, Oracle and SQLite. **Phase 2** adds the others
(below).

Out of scope for both phases: editing rows in the grid, designing tables, diagrams, import and
export wizards, query plans, and administration screens. Ony stays a connection manager that
can also query a database. It does not become a database IDE.

## Learning from dbdelve, without its code

[dbdelve](https://github.com/ShayanAbbas1/dbdelve) is a database client on the same stack as
Ony (Rust, GPUI, gpui-component). It is **GPL-3.0**, and Ony is GPL-2.0-or-later, so **no code
is copied from it**. What Ony takes from it are choices it has already proven:

- tiberius for SQL Server and tokio-postgres for PostgreSQL, both pure Rust on rustls;
- each connection owning a single-threaded tokio runtime on its own thread, so that no tokio
  future reaches GPUI's executor;
- a statement-at-a-time result stream, so the first rows show before the last arrive.

dbdelve has no Oracle support. For Oracle, Ony uses Oracle's own pure-Rust driver (below).

## The drivers

| Engine | Crate | Licence | Notes |
|---|---|---|---|
| SQL Server | `tiberius` 0.13 | MIT or Apache-2.0 | TDS 7.3+, SQL Server 2008 to 2025 and Azure SQL. TLS through rustls. Phase 1: SQL logins only. |
| PostgreSQL | `tokio-postgres` 0.7, `tokio-postgres-rustls` | MIT or Apache-2.0 | One connection per database: a PostgreSQL session cannot switch database. |
| Oracle | `oracledb` 26 (Oracle's [rust-oracledb](https://github.com/oracle/rust-oracledb)) | UPL-1.0 or Apache-2.0 | Thin mode: pure Rust, no Instant Client or OCI. Oracle 12c to 26ai. **Still beta** (26.0.0-beta.6) and shipped all the same, in releases as in dev builds: pinned exactly, moved to each new beta deliberately, and built behind a Cargo feature, `oracle`, on by default, so a beta that breaks can be turned off without holding a release. The editor marks the Oracle type "(beta)" until the driver is stable. |
| SQLite | `rusqlite` with `bundled` | MIT | A file, not a server: the SQLite library is compiled into Ony, so it does not depend on the system's. |

The three server drivers are pure Rust, and SQLite is compiled in. The packages need no
client library, and there is nothing for users to install. UPL-1.0, MIT and Apache-2.0 can all be combined with GPL; Apache-2.0 makes the
combined binary GPL-3 in practice. That is already true of Ony through gpui, and NOTICE says
so.

## The design

### A new crate: `ony-db`

It has no GPUI in it, so it is tested on its own.

```rust
pub enum Engine { SqlServer, Postgres, Oracle, Sqlite }

pub struct Target {            // from the connection's attributes
    pub engine: Engine,
    pub host: String, pub port: u16,
    pub user: String, pub password: Secret,
    pub database: Option<String>,   // SQL Server and PostgreSQL: the default database;
                                    // Oracle: the service name; SQLite: the file
    pub tls: Tls,                   // Require | Prefer | Off
    pub trust_server_certificate: bool,
    pub read_only: bool,
}

pub trait Session: Send {
    fn databases(&mut self) -> Result<Vec<String>>;   // Oracle: the schemas (users);
                                                      // SQLite: main and attached files
    fn schemas(&mut self, db: &str) -> Result<Vec<String>>;
    fn objects(&mut self, db: &str, schema: &str) -> Result<Vec<Object>>; // tables, views
    fn run(&mut self, db: &str, sql: &str, out: &mut dyn Sink) -> Result<()>;
    fn cancel_handle(&self) -> CancelHandle;
}
```

- **Threading.** A `Session` lives on its own thread with its own tokio runtime. The tab talks
  to it through a command channel and gets back events: columns, batches of rows, a message,
  done, an error. The UI never waits on the network.
- **Values.** Values become one small type: null, bool, integer, float, decimal (kept as
  text), text, bytes (shown as hex), date and time (as text in ISO form). The grid shows text
  and sorts nothing.
- **A limit.** A query keeps its first 10,000 rows and then stops reading, and the panel says
  so. The limit is a setting.
- **Engine differences**, kept inside each driver:
  - SQL Server lists `sys.databases`, then schemas and objects per database
    (`[db].sys.objects`). It runs a query in the selected database with `USE [db]`.
  - PostgreSQL lists `pg_database`, and opens and keeps one connection per database as it is
    used.
  - Oracle has no databases inside a connection. Its first level is the schemas
    (`ALL_USERS`, owners that have objects), and the selected schema is applied with
    `ALTER SESSION SET CURRENT_SCHEMA`. The object list therefore starts one level lower.
  - SQLite has no server, users or schemas. The list shows `main` (and any attached file) and
    its tables and views from `sqlite_schema`. The file is opened on the session's thread
    like the others, so a slow disk does not stop the window.

### Read-only connections

`OnyDbReadOnly` on a connection, or inherited from its folder, makes it read-only. That works
in two layers, because neither layer is enough on its own:

1. **The session itself**, where the engine can enforce it:
   - PostgreSQL: `SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY` on connecting;
   - Oracle: `SET TRANSACTION READ ONLY` before each run;
   - SQLite: the file opened with `SQLITE_OPEN_READ_ONLY`;
   - SQL Server: no session setting does this (`ApplicationIntent=ReadOnly` only routes to a
     replica), so it relies on layer 2 and on the login's own permissions.
2. **Asking first.** Before a run, Ony parses the SQL with `sqlparser` (Apache-2.0, a dialect
   per engine). Anything that is not plainly a query (`SELECT`, `WITH … SELECT`, `EXPLAIN`,
   `SHOW`, `VALUES`) asks "This connection is read-only. Run it anyway?", naming the first
   statement that would change something. SQL that does not parse counts as changing
   something. A procedure call (`EXEC`, `CALL`) counts as changing something too, since Ony
   cannot see inside it.

The tab shows a read-only badge in its bar, and the editor has the setting on the Connection
page.

### The connection file

`.ony` gains four protocols, spelled the way mRemoteNG spells its own (`RDP`, `SSH2`, `Telnet`,
`IntApp`): **`SQLServer`**, **`PostgreSQL`**, **`Oracle`** and **`SQLite`**. The `Protocol`
attribute is text, and `.ony` already keeps a value Ony does not know exactly as it was, so
the names survive every load and save, and inheritance, as the existing protocols do. An
`ony-core` test round-trips each one, and one checks that an older Ony without database support
keeps them untouched (it does, as it keeps `Rlogin`). Ony never writes `confCons.xml`, so
mRemoteNG never sees them, and a `confCons.xml` from mRemoteNG has none of them, so importing is
unaffected. ONY_FORMAT.md documents them.

| Attribute | Meaning | Default |
|---|---|---|
| `Hostname`, `Port`, `Username`, `Password` | as for every connection; the password encrypted as now | ports 1433, 5432, 1521 |
| `OnyDbName` | SQL Server and PostgreSQL: the database to start in; Oracle: the service name; SQLite: the file's path | none (the server's default; `FREEPDB1`/`ORCLPDB1` suggested for Oracle) |
| `OnyDbTls` | `require`, `prefer` or `off` (not for SQLite) | `require`; `prefer` for Oracle |
| `OnyDbTrustCert` | accept a certificate that does not verify, as SSMS's "Trust server certificate" | `false` |
| `OnyDbReadOnly` | the connection is read-only (above) | `false` |

SQL Server named instances have no attribute of their own: the instance stays in `Hostname`
after a backslash (`server\INSTANCE`, as SSMS and connection strings write it), and the
editor shows it in an *Instance* field under Host, for SQL Server only. Connecting, Ony asks
SQL Server Browser on UDP 1434 for the instance's TCP port (MS-SQLR, `CLNT_UCAST_INST`, three
tries of a second each), unless the connection gives a port other than 1433. Through a jump
host the port must be given: the tunnel carries TCP only.

A SQLite connection uses `OnyDbName` for its file and no host, port, user or password.

Each new attribute has its `Inherit…` partner, so a folder can set them for everything in it.

### In the app

- **New connection** offers SQL Server, PostgreSQL, Oracle (beta) and SQLite, each with a database picture
  (Material Design Icons, as the others are) tinted by the theme.
- **The editor.** The Connection page gains Database (Service name for Oracle, a file picker
  for SQLite), TLS, Trust server certificate and Read-only, shown only for the new protocols.
  Credentials stays as it is, and is hidden for SQLite.
- **`Body::Database(Entity<DbView>)`** in the workspace, as `Rdp` and `Web` are.
  - `DbView` is a horizontal split: the object list (a gpui-component tree, loading its
    children on expand) and a vertical split of the query panel (gpui-component's input in
    code-editor mode, with its syntect SQL highlighting) over the result panel
    (gpui-component's virtualised `DataTable`).
  - A thin bar above the query panel holds the selected database, Run, Stop, the row limit,
    and the time and row count of the last run.
- **Passwords** come from the file as RDP's do. An empty password is asked for once, with
  Remember, as SSH passphrases are.
- **The status bar** shows the engine, its version and the selected database.
- **Restored tabs** reconnect. The query text is kept per tab for the session; keeping it
  across restarts is phase 2.

### Testing

- **`ony-db` unit tests**: value conversion, catalog SQL for each engine, the row limit,
  cancel, and the read-only check on a table of statements per dialect (queries pass; inserts,
  DDL, procedure calls and unparseable SQL ask).
- **SQLite** needs no server: its tests run everywhere, on a file made in the test.
- **`ony-db` integration tests** against real servers. On a developer's Mac they are skipped
  unless `ONY_TEST_POSTGRES`, `ONY_TEST_MSSQL` or `ONY_TEST_ORACLE` names a server. Each also
  checks that a read-only session refuses a write where the engine enforces it. In CI they
  run on the Linux x86_64 job against service containers: `postgres`,
  `mcr.microsoft.com/mssql/server` (x86_64 only) and `gvenzl/oracle-free`.
- **UI tests** drive `DbView` with a fake `Session`: expand the list, run, cancel, an error, a
  long result. No server is needed.

## Phase 1, in order

1. **`ony-db` with SQLite** (done on branch `feat/db-sqlite-core`): the trait, the threading, values, the limit, cancel, and the
   read-only check, built and tested on the engine that needs no server.
2. **PostgreSQL** on the same trait (done on branch `feat/db-postgres`; its tests run against the server `scripts/pg-test-server.sh` starts).
3. **SQL Server** on the same trait (done on branch `feat/db-sqlserver`; its tests run against the container `scripts/mssql-test-server.sh` starts).
4. **Oracle** on the same trait, behind the `oracle` feature (done on branch `feat/db-oracle`; its
   tests run against the container `scripts/oracle-test-server.sh` starts). The driver cannot
   interrupt a call or skip certificate checks, so Stop takes effect between rows and
   statements, and "Trust server certificate" is not offered for Oracle. Oracle connections
   default to TLS "prefer", since most Oracle servers listen without it. It adds about 0.5 MB
   to the macOS dmg (43.6 to 44.2 MB).
5. **The file and the editor** (done on branch `feat/db-view`): the four protocols, the attributes, default ports, pictures,
   and the editor's fields; the round-trip tests; ONY_FORMAT.md.
6. **`DbView` with the fake session** (done on branch `feat/db-view`, but tried against the test
   servers rather than a fake session; the UI tests with a fake session are still to write): the
   object list, the query panel, the result panel and the read-only question.
7. **Putting it together** (done on branch `feat/db-view`, with Quick Connect for SQL Server and
   PostgreSQL and a sign-in form in the tab for a connection without a password; still to check:
   that restored tabs reconnect, and how much each driver adds to the package size): real
   sessions in the tab, passwords, the status bar, restored tabs, the English strings, NOTICE.

Each step is a pull request of its own.

## Phase 2

- **More engines**: ~~MySQL and MariaDB~~ **done** (2026-12-14, the `mysql` crate, MIT or
  Apache-2.0, tested against MySQL 8.4 and MariaDB 11.4 by `scripts/mysql-test-server.sh`);
  then whichever users ask for (ClickHouse, DuckDB, and others).
- ~~**Through an SSH jump host**~~ **done** (2026-12-13), using the jump connection a
  connection already names (`NXTJumpConnectionId`); SQLite has none.
- **Other sign-ins**: Windows authentication and Kerberos for SQL Server, Microsoft Entra ID for
  Azure SQL, Oracle wallets.
- ~~**Comfort**~~ **done** (2026-12-14): completion of names as you type, and after a dot what
  is inside the name before it (an alias's columns too), without parsing the SQL; copying a
  value, a row or every row from the grid's right-click menu; exporting a result to CSV.
  Queries kept across restarts, per connection, in the file.

## Decided

1. **The SSH jump host** waits for phase 2.
2. **Oracle** ships in phase 1, releases included, marked beta until its driver is stable.
3. **SQLite** joins phase 1, and is built first because it needs no server.
4. **Read-only connections** are in phase 1, as above.
5. **Protocol names**: `SQLServer`, `PostgreSQL`, `Oracle`, `SQLite`, in mRemoteNG's style.
