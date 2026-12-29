// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The check a read-only connection runs before it runs SQL (README.md, "SQL databases",
//! "Read-only connections"): does this only read?
//!
//! It is the second of two layers. The first is the session itself, opened read-only where the
//! engine enforces that (PostgreSQL, Oracle, SQLite, MySQL and MariaDB); SQL Server has no such setting, and
//! there this check and the login's own permissions are all there is. So the check leans one
//! way: whatever it cannot show to be a query counts as a change, and the person is asked.
//!
//! What it cannot see: a function called from a query that changes data (PostgreSQL's
//! `nextval`, a function with side effects). The first layer stops those where the engine
//! enforces read-only; SQL Server's functions cannot change data at all.

use sqlparser::ast::{Query, SetExpr, Statement};
use sqlparser::dialect::{Dialect, MsSqlDialect, MySqlDialect, OracleDialect, PostgreSqlDialect, SQLiteDialect};
use sqlparser::parser::Parser;

use crate::Engine;

/// What the check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Every statement only reads.
    Reads,
    /// This statement (the first such, as the parser prints it back) would change something.
    Changes(String),
    /// The SQL could not be read, so it counts as a change. The parser's message.
    Unreadable(String),
}

impl Verdict {
    pub fn only_reads(&self) -> bool {
        matches!(self, Verdict::Reads)
    }
}

fn dialect(engine: Engine) -> Box<dyn Dialect> {
    match engine {
        Engine::SqlServer => Box::new(MsSqlDialect {}),
        Engine::Postgres => Box::new(PostgreSqlDialect {}),
        Engine::Oracle => Box::new(OracleDialect),
        Engine::Sqlite => Box::new(SQLiteDialect {}),
        Engine::MySql => Box::new(MySqlDialect {}),
    }
}

/// Reads `sql` in `engine`'s dialect.
pub fn verdict(engine: Engine, sql: &str) -> Verdict {
    // SQL Server's scripts are batches split at `GO` lines, which are not SQL themselves.
    let batches = if engine == Engine::SqlServer { crate::sqlserver::batches(sql) } else { vec![sql] };
    for batch in batches {
        let statements = match Parser::parse_sql(dialect(engine).as_ref(), batch) {
            Ok(s) => s,
            Err(e) => return Verdict::Unreadable(e.to_string()),
        };
        if let Some(s) = statements.iter().find(|s| !reads(s)) {
            return Verdict::Changes(s.to_string());
        }
    }
    Verdict::Reads
}

/// Whether a statement only reads.
fn reads(statement: &Statement) -> bool {
    match statement {
        Statement::Query(q) => query_reads(q),
        // EXPLAIN only plans, but EXPLAIN ANALYZE runs what it explains.
        Statement::Explain { analyze, options, statement, .. } => {
            let runs = *analyze
                || options.as_ref().is_some_and(|o| o.iter().any(|o| o.name.value.eq_ignore_ascii_case("analyze")));
            !runs || reads(statement)
        }
        // Moving to another database changes nothing in it; the runner does it itself.
        Statement::Use(_) => true,
        // SQLite's PRAGMA reads a setting without a value and writes one with a value. (A
        // pragma that takes a name in parentheses, `PRAGMA table_info(t)`, does not parse, so
        // it is asked about like anything else that does not.)
        Statement::Pragma { value, .. } => value.is_none(),
        // SHOW in its many forms (one variant each in the parser) only reads. SET does not
        // count: `SET TRANSACTION READ WRITE` would undo the session's own read-only.
        other => other.to_string().trim_start().get(..5).is_some_and(|w| w.eq_ignore_ascii_case("show ")),
    }
}

/// Whether a query only reads: a plain SELECT, VALUES or TABLE, with no `SELECT … INTO` (which
/// makes a table in SQL Server and PostgreSQL) and no CTE that changes data (PostgreSQL's
/// `WITH d AS (DELETE … RETURNING *) SELECT …`).
fn query_reads(query: &Query) -> bool {
    query.with.as_ref().is_none_or(|w| w.cte_tables.iter().all(|cte| query_reads(&cte.query))) && set_reads(&query.body)
}

fn set_reads(body: &SetExpr) -> bool {
    match body {
        SetExpr::Select(select) => select.into.is_none(),
        SetExpr::Query(q) => query_reads(q),
        SetExpr::SetOperation { left, right, .. } => set_reads(left) && set_reads(right),
        SetExpr::Values(_) | SetExpr::Table(_) => true,
        SetExpr::Insert(_) | SetExpr::Update(_) | SetExpr::Delete(_) | SetExpr::Merge(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Engine; 5] = [Engine::SqlServer, Engine::Postgres, Engine::Oracle, Engine::Sqlite, Engine::MySql];

    #[test]
    fn queries_read_in_every_dialect() {
        for engine in ALL {
            for sql in [
                "SELECT 1",
                "select a, b from t where a > 1 order by b",
                "SELECT * FROM a UNION SELECT * FROM b",
                "WITH x AS (SELECT 1 AS n) SELECT n FROM x",
                "SELECT 1; SELECT 2;",
            ] {
                assert_eq!(verdict(engine, sql), Verdict::Reads, "{engine:?}: {sql}");
            }
        }
    }

    #[test]
    fn changes_are_named_in_every_dialect() {
        for engine in ALL {
            for sql in [
                "INSERT INTO t (a) VALUES (1)",
                "UPDATE t SET a = 2",
                "DELETE FROM t",
                "CREATE TABLE t (a INT)",
                "DROP TABLE t",
                "ALTER TABLE t ADD b INT",
            ] {
                assert!(matches!(verdict(engine, sql), Verdict::Changes(_)), "{engine:?}: {sql}");
            }
        }
    }

    #[test]
    fn the_first_change_after_queries_is_the_one_named() {
        let v = verdict(Engine::Postgres, "SELECT 1; DELETE FROM orders; DROP TABLE t");
        assert_eq!(v, Verdict::Changes("DELETE FROM orders".into()));
    }

    #[test]
    fn select_into_makes_a_table_so_it_changes_something() {
        assert!(!verdict(Engine::SqlServer, "SELECT * INTO backup_t FROM t").only_reads());
        assert!(!verdict(Engine::Postgres, "SELECT * INTO backup_t FROM t").only_reads());
    }

    #[test]
    fn a_cte_that_deletes_changes_something() {
        let sql = "WITH gone AS (DELETE FROM t RETURNING *) SELECT count(*) FROM gone";
        assert!(!verdict(Engine::Postgres, sql).only_reads());
    }

    #[test]
    fn explain_reads_but_explain_analyze_runs_what_it_explains() {
        assert!(verdict(Engine::Postgres, "EXPLAIN DELETE FROM t").only_reads());
        assert!(!verdict(Engine::Postgres, "EXPLAIN ANALYZE DELETE FROM t").only_reads());
        assert!(verdict(Engine::Postgres, "EXPLAIN ANALYZE SELECT * FROM t").only_reads());
    }

    #[test]
    fn procedures_and_session_settings_count_as_changes() {
        assert!(!verdict(Engine::SqlServer, "EXEC dbo.cleanup").only_reads());
        assert!(!verdict(Engine::Postgres, "CALL cleanup()").only_reads());
        // It would undo the session's own read-only.
        assert!(!verdict(Engine::Postgres, "SET TRANSACTION READ WRITE").only_reads());
    }

    #[test]
    fn show_use_and_reading_a_pragma_read() {
        assert!(verdict(Engine::Postgres, "SHOW search_path").only_reads());
        assert!(verdict(Engine::SqlServer, "USE sales").only_reads());
        // The parser does not read a name in a pragma's parentheses, so this is asked about.
        assert!(matches!(verdict(Engine::Sqlite, "PRAGMA table_info(t)"), Verdict::Unreadable(_)));
        assert!(verdict(Engine::Sqlite, "PRAGMA journal_mode").only_reads());
        assert!(!verdict(Engine::Sqlite, "PRAGMA journal_mode = DELETE").only_reads());
        assert!(!verdict(Engine::Sqlite, "PRAGMA journal_mode(DELETE)").only_reads());
    }

    #[test]
    fn sql_server_scripts_are_read_batch_by_batch() {
        assert!(verdict(Engine::SqlServer, "SELECT 1\nGO\nSELECT 2\nGO\n").only_reads());
        assert_eq!(
            verdict(Engine::SqlServer, "SELECT 1\nGO\nDROP TABLE t\nGO"),
            Verdict::Changes("DROP TABLE t".into())
        );
    }

    #[test]
    fn sql_that_does_not_parse_counts_as_a_change() {
        let v = verdict(Engine::Oracle, "SELEKT * FROM dual");
        assert!(matches!(v, Verdict::Unreadable(_)), "{v:?}");
        assert!(!v.only_reads());
        // A PL/SQL block is not something the parser reads, so it is asked about.
        assert!(!verdict(Engine::Oracle, "BEGIN DELETE FROM t; END;").only_reads());
    }
}
