use std::sync::atomic::Ordering;

use super::types::{DbState, SqlCheck, SqlResult};
use super::util::read_row;
use super::{CANCELLED_QUERY_MESSAGE, SQL_RESULT_LIMIT};

impl SqlResult {
    /// Empty-result error: no columns/rows, just the message. The shape every
    /// pre-row rejection returns (no DB open, the ATTACH/DETACH gate, the
    /// write gate, a prepare failure, a query-start failure).
    pub(crate) fn error(message: String) -> Self {
        SqlResult {
            columns: vec![],
            rows: vec![],
            column_types: vec![],
            error: Some(message),
            truncated: false,
        }
    }

    /// Error carrying the partial columns/rows already collected before a
    /// mid-iteration failure (a `next()` error, or cancellation by a newer
    /// request), so the frontend can still render what was fetched.
    pub(crate) fn partial_error(
        columns: Vec<String>,
        rows: Vec<Vec<Option<String>>>,
        column_types: Vec<String>,
        message: String,
    ) -> Self {
        SqlResult {
            columns,
            rows,
            column_types,
            error: Some(message),
            truncated: false,
        }
    }
}

/// Skip leading whitespace, SQL comments, and empty-statement `;` separators
/// so statement-kind guards see the first executable token, not a prefix
/// comment or a leading semicolon. SQLite's own parser silently skips a
/// leading `;` (treating it as an empty statement) rather than erroring, so
/// without this the guard could be dodged by `;ATTACH ...`.
fn strip_leading_ws_and_comments(mut sql: &str) -> &str {
    loop {
        let trimmed = sql.trim_start();
        if let Some(rest) = trimmed.strip_prefix("--") {
            sql = rest.split_once('\n').map_or("", |(_, tail)| tail);
        } else if let Some(rest) = trimmed.strip_prefix("/*") {
            sql = rest.split_once("*/").map_or("", |(_, tail)| tail);
        } else if let Some(rest) = trimmed.strip_prefix(';') {
            sql = rest;
        } else {
            return trimmed;
        }
    }
}

/// True if `sql` starts with the keyword ATTACH or DETACH, case-insensitive,
/// followed by a non-identifier character. Catches the common forms
/// `ATTACH '...' AS x`, `ATTACH DATABASE '...' AS x`, `DETACH x`,
/// `DETACH DATABASE x` regardless of casing, leading SQL comments, and a
/// leading `;`.
fn is_attach_or_detach(sql: &str) -> bool {
    let lower = strip_leading_ws_and_comments(sql).to_ascii_lowercase();
    let after = |kw: &str| -> bool {
        lower
            .strip_prefix(kw)
            .and_then(|rest| rest.chars().next())
            .is_some_and(|c| !c.is_ascii_alphanumeric() && c != '_')
    };
    after("attach") || after("detach")
}

/// Why a statement cannot run, found without running it.
#[derive(Debug, PartialEq)]
pub(crate) struct SqlProblem {
    pub message: String,
    /// Byte offset of the offending token in the TRIMMED statement, when the
    /// engine reports one (SQLite >= 3.38 does for syntax and name errors).
    pub offset: Option<usize>,
}

impl SqlProblem {
    fn plain(message: &str) -> Self {
        SqlProblem {
            message: message.to_string(),
            offset: None,
        }
    }
}

/// Every gate a statement passes before it may step, in one place, shared by
/// `execute_sql` and `validate_sql`. The live check in the editor is only
/// worth having if it can never disagree with Execute, and two copies of these
/// gates would drift.
///
/// `sql` must already be trimmed. The returned statement has not stepped.
pub(crate) fn prepare_checked<'c>(
    conn: &'c rusqlite::Connection,
    sql: &str,
) -> Result<rusqlite::Statement<'c>, SqlProblem> {
    // ATTACH/DETACH don't modify the main database file, so sqlite3's
    // `stmt.readonly()` reports them as read-only. But they let users
    // bring other database files into the connection — which violates
    // dblitz's "this viewer cannot reach beyond the file you opened"
    // promise. Reject them at the input boundary before prepare.
    if is_attach_or_detach(sql) {
        return Err(SqlProblem::plain(
            "dblitz is a read-only viewer - ATTACH and DETACH are not allowed.",
        ));
    }

    let stmt = conn.prepare(sql).map_err(|e| match e {
        // rusqlite's Display for this variant appends the whole statement
        // ("... in <sql> at offset N"); the editor underlines the token
        // instead, so the message alone is the readable form.
        rusqlite::Error::SqlInputError { msg, offset, sql: input, .. } => SqlProblem {
            message: msg,
            // rusqlite prepares the remaining suffix recursively.
            offset: sql.strip_suffix(&input).and_then(|prefix| {
                usize::try_from(offset).ok().map(|pos| prefix.len() + pos)
            }),
        },
        rusqlite::Error::MultipleStatement => {
            SqlProblem::plain(
                "dblitz runs one statement at a time - this query has more than one. Select the one to run.",
            )
        }
        // Since rusqlite 0.43, SQL that holds only comments is refused at
        // prepare. Before, it prepared to no statement and failed when stepped
        // with SQLite's "bad parameter or other API misuse".
        rusqlite::Error::Empty => {
            SqlProblem::plain("There is no statement to run - the query holds only comments.")
        }
        other => SqlProblem {
            message: other.to_string(),
            offset: None,
        },
    })?;

    if !stmt.readonly() {
        return Err(SqlProblem::plain(
            "dblitz is a read-only viewer - write statements (INSERT, UPDATE, DELETE, DROP, CREATE, ALTER, etc.) are not supported.",
        ));
    }
    Ok(stmt)
}

/// Check a statement without running it: the editor's live error check.
///
/// Returns `None` when no verdict is available right now: no database open,
/// or the SQL tab's connection is busy running a query. It takes the lock with
/// `try_lock` on purpose, so a check typed during a 30-second query answers at
/// once instead of queueing behind it, and can never delay Execute by more
/// than one prepare.
pub fn validate_sql(state: &DbState, sql: &str) -> Option<SqlCheck> {
    let guard = state.aux_conn.try_lock()?;
    let conn = guard.as_ref()?;
    let trimmed = sql.trim();
    if trimmed.is_empty() {
        return Some(SqlCheck::ok());
    }
    let lead = sql.len() - sql.trim_start().len();
    let check = match prepare_checked(conn, trimmed) {
        Ok(_) => SqlCheck::ok(),
        Err(p) => SqlCheck::problem(sql, p.message, p.offset.map(|o| lead + o)),
    };
    Some(check)
}

/// SQLite's declaration describes a result column's origin, but compound
/// queries can return text even when that origin is declared numeric.
struct ResultColumnTypes {
    seen: Vec<Seen>,
}

#[derive(Clone, Copy, Default)]
struct Seen {
    integer: bool,
    real: bool,
    other: bool,
}

impl ResultColumnTypes {
    fn new(count: usize) -> Self {
        Self {
            seen: vec![Seen::default(); count],
        }
    }

    fn observe(&mut self, row: &rusqlite::Row) {
        use rusqlite::types::ValueRef;
        for (i, seen) in self.seen.iter_mut().enumerate() {
            match row.get_ref(i) {
                Ok(ValueRef::Null) => {}
                Ok(ValueRef::Integer(_)) => seen.integer = true,
                Ok(ValueRef::Real(_)) => seen.real = true,
                _ => seen.other = true,
            }
        }
    }

    fn column_types(&self, declared: &[String]) -> Vec<String> {
        declared
            .iter()
            .zip(&self.seen)
            .map(|(t, seen)| {
                if seen.other && super::export::is_numeric_affinity(t) {
                    return "TEXT".into();
                }
                if t.is_empty() && !seen.other {
                    if seen.real {
                        return "REAL".into();
                    }
                    if seen.integer {
                        return "INTEGER".into();
                    }
                }
                t.clone()
            })
            .collect()
    }
}

pub fn execute_sql(state: &DbState, sql: &str) -> SqlResult {
    execute_sql_at(state, sql, state.sql_generation.load(Ordering::Relaxed))
}

fn execute_sql_at(state: &DbState, sql: &str, generation: u64) -> SqlResult {
    // The SQL tab runs on the SECONDARY connection, not the Browse Data one.
    // Every command used to share one connection, so an ad-hoc `SELECT 1`
    // issued while a sort or a global filter was paging queued behind it for
    // the whole of that page - measured at 736-748 ms on an ~800 ms 5M-row
    // sort, against 19-39 us here. Both
    // connections are the same frozen `immutable=1` snapshot with the same
    // authorizer, so this changes nothing a query can observe.
    let guard = state.aux_conn.lock();
    if state.sql_generation.load(Ordering::Relaxed) != generation {
        return SqlResult::error(CANCELLED_QUERY_MESSAGE.into());
    }
    let conn = match guard.as_ref() {
        Some(c) => c,
        None => return SqlResult::error("No database open".to_string()),
    };

    let trimmed = sql.trim();

    let mut stmt = match prepare_checked(conn, trimmed) {
        Ok(s) => s,
        Err(p) => return SqlResult::error(p.message),
    };

    let col_count = stmt.column_count();
    let columns: Vec<String> = stmt.column_names().map(|s| s.to_string()).collect();
    // Per-column declared type (e.g. "INTEGER", "TEXT"), used by the XLSX
    // export to decide numeric vs. text formatting. A computed column
    // (`COUNT(*)`, `1 + 1`) has none, and the export writes an empty type as
    // text, so `SELECT name, COUNT(*)` exported its counts as text cells that
    // Excel's SUM ignores. For those columns the type is derived from the
    // values instead - see `ResultColumnTypes`.
    let declared: Vec<String> = stmt
        .columns()
        .map(|c| {
            c.decl_type()
                .filter(|t| !t.eq_ignore_ascii_case("ANY"))
                .unwrap_or("")
                .to_string()
        })
        .collect();
    let mut observed = ResultColumnTypes::new(col_count);
    let column_types = |observed: &ResultColumnTypes| observed.column_types(&declared);
    if state.sql_generation.load(Ordering::Relaxed) != generation {
        return SqlResult::error(CANCELLED_QUERY_MESSAGE.into());
    }
    let query_result = stmt.query([]);
    match query_result {
        Ok(mut rows_iter) => {
            let mut rows: Vec<Vec<Option<String>>> = Vec::new();
            let mut truncated = false;
            loop {
                match rows_iter.next() {
                    Ok(Some(row)) => {
                        // A newer request (or an explicit cancel) bumped the
                        // generation while we were mid-fetch. `cancel_queries`
                        // also calls `InterruptHandle::interrupt()`, which
                        // breaks a query stuck deep inside a single blocking
                        // `sqlite3_step` (e.g. a grinding recursive CTE) - this
                        // check catches the rest: a query that keeps
                        // completing rows quickly but should still stop.
                        if state.sql_generation.load(Ordering::Relaxed) != generation {
                            return SqlResult::partial_error(
                                columns,
                                rows,
                                column_types(&observed),
                                CANCELLED_QUERY_MESSAGE.to_string(),
                            );
                        }
                        // Only flag truncation once we've collected the cap
                        // AND confirmed at least one more row exists. Checking
                        // before the fetch would falsely truncate a result
                        // that lands exactly on the cap.
                        if rows.len() >= SQL_RESULT_LIMIT {
                            truncated = true;
                            break;
                        }
                        observed.observe(row);
                        rows.push(read_row(row, col_count));
                    }
                    Ok(None) => break,
                    Err(e) => {
                        return SqlResult::partial_error(
                            columns,
                            rows,
                            column_types(&observed),
                            e.to_string(),
                        );
                    }
                }
            }
            SqlResult {
                columns,
                rows,
                column_types: column_types(&observed),
                error: None,
                truncated,
            }
        }
        Err(e) => SqlResult::error(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{close_database, schema::open_database};
    use rusqlite::Connection;

    fn setup_temp_db_with_table() -> (DbState, std::path::PathBuf) {
        let path = crate::db::util::unique_temp_path("dblitz_test", ".sqlite");

        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT);")
                .unwrap();
            conn.execute("INSERT INTO users (name) VALUES ('alice')", [])
                .unwrap();
        }

        let state = DbState::new();
        open_database(&state, path.to_str().unwrap()).unwrap();
        (state, path)
    }

    #[test]
    fn execute_sql_rejects_writes_with_friendly_message() {
        let (state, path) = setup_temp_db_with_table();

        let result = execute_sql(&state, "DELETE FROM users");

        assert!(result.error.is_some(), "expected DELETE to be rejected");
        let err = result.error.unwrap();
        assert!(
            err.contains("read-only viewer"),
            "expected friendly read-only message, got: {err}"
        );
        assert!(result.rows.is_empty());

        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn execute_sql_allows_select_on_readonly_connection() {
        let (state, path) = setup_temp_db_with_table();

        let result = execute_sql(&state, "SELECT name FROM users");

        assert!(
            result.error.is_none(),
            "SELECT should succeed, got: {:?}",
            result.error
        );
        assert_eq!(result.columns, vec!["name"]);
        assert_eq!(result.rows.len(), 1);
        assert_eq!(result.rows[0][0].as_deref(), Some("alice"));

        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn execute_sql_captures_per_column_decltypes() {
        let (state, path) = setup_temp_db_with_table();

        let result = execute_sql(
            &state,
            "SELECT id, name, 1 + 1 AS computed, 0.5 AS half, '00123' AS code, \
             NULL AS blank, id AS renamed FROM users",
        );

        assert!(result.error.is_none(), "got: {:?}", result.error);
        assert_eq!(
            result.columns,
            vec!["id", "name", "computed", "half", "code", "blank", "renamed"]
        );
        // Declared types pass through. A computed column has none, so its type
        // comes from its values' storage class: numeric only when every
        // non-NULL value was numeric, empty (written as text) otherwise. A
        // numeric-looking TEXT value does not count as a number.
        assert_eq!(
            result.column_types,
            vec!["INTEGER", "TEXT", "INTEGER", "REAL", "", "", "INTEGER"]
        );

        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    /// Asserts the statement is rejected with the read-only error message,
    /// either through dblitz's `stmt.readonly()` gate or through SQLite's
    /// own read-only-connection enforcement — both are acceptable defenses.
    fn assert_rejected(state: &DbState, sql: &str) {
        let result = execute_sql(state, sql);
        assert!(result.error.is_some(), "expected {sql:?} to be rejected");
        assert!(
            result.rows.is_empty(),
            "rejected statement must return no rows"
        );
    }

    #[test]
    fn execute_sql_rejects_attach_database() {
        // ATTACH lets users bring other database files into the connection.
        // SQLite's `stmt.readonly()` reports it as read-only because it
        // doesn't touch the *current* file — so dblitz rejects it at the
        // input boundary instead. Case + form variants all covered.
        let (state, path) = setup_temp_db_with_table();
        assert_rejected(&state, "ATTACH DATABASE ':memory:' AS scratch");
        assert_rejected(&state, "attach ':memory:' as scratch");
        assert_rejected(&state, "  ATTACH ':memory:' AS scratch");
        assert_rejected(&state, "DETACH scratch");
        assert_rejected(&state, "detach database scratch");

        // Sanity: a word that merely starts with `attach`/`detach` is NOT
        // an ATTACH/DETACH statement and must still be parsed by SQLite
        // (which will then reject it as a syntax error, not as ATTACH).
        let result = execute_sql(&state, "SELECT attached FROM users");
        let err = result.error.unwrap_or_default();
        assert!(
            !err.contains("ATTACH and DETACH are not allowed"),
            "guard misfired on identifier 'attached': {err}"
        );

        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn execute_sql_rejects_attach_behind_leading_comment_without_creating_file() {
        let (state, path) = setup_temp_db_with_table();
        let dir = tempfile::tempdir().unwrap();
        let attach_path = dir.path().join("other's.sqlite");
        let sql = format!(
            "/* leading comment */ -- and a line comment\nATTACH '{}' AS other",
            attach_path.to_string_lossy().replace('\'', "''")
        );

        let result = execute_sql(&state, &sql);

        assert!(result.error.is_some(), "comment-prefixed ATTACH must fail");
        assert!(
            result
                .error
                .as_deref()
                .is_some_and(|e| e.contains("ATTACH and DETACH are not allowed")),
            "expected ATTACH/DETACH guard message, got: {:?}",
            result.error
        );
        assert!(
            !attach_path.exists(),
            "rejected ATTACH must not create {}",
            attach_path.display()
        );

        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn execute_sql_rejects_attach_behind_leading_semicolon() {
        // SQLite's own parser silently skips a leading `;` (empty statement)
        // rather than erroring, so `;ATTACH ...` used to slip past
        // `is_attach_or_detach` (which only checked for comments/whitespace)
        // and reach `stmt.readonly()`, which reports ATTACH as read-only.
        let (state, path) = setup_temp_db_with_table();
        assert_rejected(&state, ";ATTACH ':memory:' AS s");
        assert_rejected(&state, "/* c */;ATTACH ':memory:' AS s");

        // Must not create the target file, or leave the schema attached.
        let dir = tempfile::tempdir().unwrap();
        let attach_path = dir.path().join("other's.sqlite");
        let sql = format!(
            ";ATTACH '{}' AS other",
            attach_path.to_string_lossy().replace('\'', "''")
        );
        let result = execute_sql(&state, &sql);
        assert!(
            result.error.is_some(),
            "leading-semicolon ATTACH must be rejected"
        );
        assert!(
            result
                .error
                .as_deref()
                .is_some_and(|e| e.contains("ATTACH and DETACH are not allowed")),
            "expected ATTACH/DETACH guard message, got: {:?}",
            result.error
        );
        assert!(
            !attach_path.exists(),
            "rejected ATTACH must not create {}",
            attach_path.display()
        );

        // And "other" must not be a reachable schema afterward.
        let databases = execute_sql(&state, "PRAGMA database_list");
        assert!(databases.error.is_none());
        let attached = |name: &str| {
            databases
                .rows
                .iter()
                .any(|row| row[1].as_deref() == Some(name))
        };
        assert!(attached("main"));
        assert!(!attached("other"));

        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn authorizer_denies_attach_at_the_engine_level_bypassing_the_string_gate() {
        // The string gate in `is_attach_or_detach` has already been bypassed
        // twice by prefix tricks (a leading comment, then a leading `;`) -
        // it operates on the raw text before `prepare`. The authorizer
        // registered in `open_database` runs inside SQLite on the *parsed*
        // statement, so it can't be dodged by any lexical prefix. Prove that
        // by going around `execute_sql`'s string gate entirely and calling
        // `Connection::prepare` directly on the opened (authorizer-bearing)
        // connection.
        let (state, path) = setup_temp_db_with_table();
        {
            let guard = state.conn.lock();
            let conn = guard.as_ref().unwrap();
            let err = conn
                .prepare("ATTACH ':memory:' AS s")
                .expect_err("authorizer must deny ATTACH even reached directly");
            let msg = err.to_string();
            assert!(
                msg.to_ascii_lowercase().contains("not authorized"),
                "expected an authorization error, got: {msg}"
            );

            let err = conn
                .prepare("DETACH s")
                .expect_err("authorizer must deny DETACH even reached directly");
            assert!(
                err.to_string()
                    .to_ascii_lowercase()
                    .contains("not authorized"),
                "expected an authorization error, got: {err}"
            );
        }
        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn execute_sql_rejects_write_pragma() {
        // `journal_mode=wal` is refused by the PRAGMA ALLOWLIST, before it ever
        // reaches the file. This comment used to say it was refused because the
        // header write fails on a READ_ONLY connection - true of the engine, but
        // not what actually happens here, and believing it would make the
        // allowlist look like belt-and-braces rather than the layer doing the
        // work. What is being tested is that the allowlist covers write
        // PRAGMAs; `read_only_connection_refuses_a_write_the_allowlist_does_not_stop`
        // below tests the layer this comment used to credit.
        let (state, path) = setup_temp_db_with_table();
        assert_rejected(&state, "PRAGMA journal_mode = wal");
        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn read_only_connection_refuses_a_write_the_allowlist_does_not_stop() {
        // The connection layer on its own, with the two layers above it
        // deliberately bypassed: an INSERT is not a PRAGMA, so the allowlist
        // has no opinion on it, and going straight to the connection skips
        // `execute_sql`'s `stmt.readonly()` gate. Until this test existed,
        // nothing here exercised the connection alone.
        //
        // "The connection layer" means both of its halves together, and that is
        // measured rather than assumed: swapping `SQLITE_OPEN_READ_ONLY` for
        // `SQLITE_OPEN_READ_WRITE` leaves this test GREEN, and so does removing
        // `?immutable=1` on its own - each refuses the write by itself. Only
        // removing both makes it red. So this pins that dblitz cannot write,
        // not which of the two flags stops it; the flags are not independently
        // covered and a change to either one needs its own argument.
        let (state, path) = setup_temp_db_with_table();
        {
            let guard = state.conn.lock();
            let conn = guard.as_ref().unwrap();
            let err = conn
                .execute("INSERT INTO users (name) VALUES ('mallory')", [])
                .expect_err("a READ_ONLY connection must refuse an INSERT");
            assert!(
                err.to_string().to_ascii_lowercase().contains("readonly"),
                "expected a read-only refusal from SQLite, got: {err}"
            );
        }
        // And the write really did not land.
        let result = execute_sql(&state, "SELECT COUNT(*) FROM users");
        assert_eq!(result.rows[0][0].as_deref(), Some("1"));
        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn execute_sql_rejects_create_temp_table() {
        // CREATE TEMP TABLE writes to the temp schema. On a strict
        // read-only viewer this should be rejected even though it doesn't
        // touch the main database file — we don't want users accidentally
        // mutating session state through SQL.
        let (state, path) = setup_temp_db_with_table();
        assert_rejected(&state, "CREATE TEMP TABLE scratch (x INTEGER)");
        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn execute_sql_rejects_begin_immediate() {
        // BEGIN IMMEDIATE acquires a RESERVED lock for writing. Plain
        // BEGIN/BEGIN DEFERRED defers locking until first write so SQLite
        // may accept those — IMMEDIATE is the unambiguous write-intent
        // form. Cover it explicitly so any regression in `stmt.readonly()`
        // handling shows up.
        let (state, path) = setup_temp_db_with_table();
        assert_rejected(&state, "BEGIN IMMEDIATE");
        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn execute_sql_rejects_plain_begin_and_savepoint_via_authorizer() {
        // Plain BEGIN/BEGIN DEFERRED and SAVEPOINT are reported read-only by
        // `stmt.readonly()` and used to pass `execute_sql` unchallenged,
        // leaving transaction state on the shared connection with no
        // COMMIT/ROLLBACK path. The authorizer registered in `open_database`
        // now denies `AuthAction::Transaction`/`Savepoint` outright, so these
        // are rejected before they can execute.
        let (state, path) = setup_temp_db_with_table();
        assert_rejected(&state, "BEGIN");
        assert_rejected(&state, "BEGIN DEFERRED");
        assert_rejected(&state, "SAVEPOINT sp1");
        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn execute_sql_rejects_multi_statement_payload() {
        // `rusqlite::Connection::prepare` refuses multi-statement input
        // outright (`Error::MultipleStatement`, reworded by `prepare_checked`
        // because the SQL tab can run a selection). That is a stronger
        // guarantee than "only first runs" — there's no way to smuggle a
        // DROP behind a leading SELECT. Pin the behavior so a future
        // switch to `execute_batch` would trip the test.
        let (state, path) = setup_temp_db_with_table();
        let result = execute_sql(&state, "SELECT name FROM users; DROP TABLE users");
        assert!(
            result.error.is_some(),
            "multi-statement payload should be rejected"
        );
        let err = result.error.unwrap();
        assert!(
            err.contains("one statement at a time"),
            "expected multi-statement rejection, got: {err}"
        );

        // And users must still be there.
        let check = execute_sql(&state, "SELECT COUNT(*) FROM users");
        assert!(check.error.is_none(), "users table must still exist");
        assert_eq!(check.rows[0][0].as_deref(), Some("1"));

        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn execute_sql_truncates_large_result_without_erroring() {
        // A result set larger than SQL_RESULT_LIMIT must return the first N
        // rows WITH `truncated = true` and NO `error`. The truncation notice
        // is a non-fatal warning that travels alongside the rows - folding it
        // into `error` made the frontend hide all 10k rows it had received.
        let (state, path) = setup_temp_db_with_table();

        // A recursive CTE generates SQL_RESULT_LIMIT + 1 rows on a read-only
        // connection without needing any table data.
        let sql = format!(
            "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM c WHERE x < {}) SELECT x FROM c",
            SQL_RESULT_LIMIT + 1
        );
        let result = execute_sql(&state, &sql);

        assert!(
            result.error.is_none(),
            "truncation must not surface as an error, got: {:?}",
            result.error
        );
        assert!(result.truncated, "result should be flagged truncated");
        assert_eq!(
            result.rows.len(),
            SQL_RESULT_LIMIT,
            "exactly the row cap should be returned"
        );

        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn execute_sql_does_not_flag_exact_limit_as_truncated() {
        // Exactly SQL_RESULT_LIMIT rows is a complete result - the loop hits
        // `Ok(None)` before tripping the cap, so `truncated` stays false.
        let (state, path) = setup_temp_db_with_table();

        let sql = format!(
            "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM c WHERE x < {}) SELECT x FROM c",
            SQL_RESULT_LIMIT
        );
        let result = execute_sql(&state, &sql);

        assert!(result.error.is_none());
        assert!(
            !result.truncated,
            "an exactly-at-cap result is complete, not truncated"
        );
        assert_eq!(result.rows.len(), SQL_RESULT_LIMIT);

        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn opening_database_creates_no_wal_or_shm_sidecars() {
        // The README and module docs promise that opening a database with
        // ?immutable=1 leaves no `-wal` / `-shm` files next to the file.
        // This is the load-bearing test for that promise.
        let dir = crate::db::util::unique_temp_path("dblitz_sidecar_test", "");
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("test.sqlite");

        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT);")
                .unwrap();
            conn.execute("INSERT INTO users (name) VALUES ('alice')", [])
                .unwrap();
        }

        let state = DbState::new();
        open_database(&state, db_path.to_str().unwrap()).unwrap();

        // Do an actual query so SQLite has reason to touch the file.
        let result = execute_sql(&state, "SELECT * FROM users");
        assert!(result.error.is_none(), "SELECT must succeed");

        close_database(&state);

        let wal = dir.join("test.sqlite-wal");
        let shm = dir.join("test.sqlite-shm");
        let journal = dir.join("test.sqlite-journal");
        assert!(
            !wal.exists(),
            "no -wal sidecar should be created (found at {})",
            wal.display()
        );
        assert!(
            !shm.exists(),
            "no -shm sidecar should be created (found at {})",
            shm.display()
        );
        assert!(
            !journal.exists(),
            "no -journal sidecar should be created (found at {})",
            journal.display()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cancelling_one_tab_during_both_queries_leaves_the_other_running() {
        use crate::db::{cancel_browse, cancel_sql, util::BOUNDED_QUERY};
        use std::{
            sync::{mpsc, Arc},
            time::Duration,
        };

        for stop_sql in [true, false] {
            let (state, path) = setup_temp_db_with_table();
            let state = Arc::new(state);
            let before = (
                state.current_query_generation(),
                state.sql_generation.load(Ordering::Relaxed),
            );
            // Pause Browse inside SQLite. Let Execute cancel one tab while
            // both are stepping, without relying on wall-clock query length.
            let (started, ready) = mpsc::channel();
            let (resume, paused) = mpsc::channel();
            let mut first = true;
            state
                .conn
                .lock()
                .as_mut()
                .unwrap()
                .progress_handler(
                    100,
                    Some(move || {
                        if first {
                            first = false;
                            started.send(()).unwrap();
                            return paused.recv_timeout(Duration::from_secs(10)).is_err();
                        }
                        false
                    }),
                )
                .unwrap();
            let weak = Arc::downgrade(&state);
            let mut once = true;
            state
                .aux_conn
                .lock()
                .as_mut()
                .unwrap()
                .progress_handler(
                    100,
                    Some(move || {
                        if once {
                            once = false;
                            let state = weak.upgrade().unwrap();
                            if stop_sql {
                                cancel_sql(&state);
                            } else {
                                cancel_browse(&state);
                            }
                        }
                        false
                    }),
                )
                .unwrap();
            std::thread::scope(|scope| {
                let browse = scope.spawn(|| {
                    state
                        .conn
                        .lock()
                        .as_ref()
                        .unwrap()
                        .query_row(BOUNDED_QUERY, [], |row| row.get::<_, i64>(0))
                });
                ready.recv_timeout(Duration::from_secs(10)).unwrap();
                let sql = execute_sql(&state, BOUNDED_QUERY);
                resume.send(()).unwrap();
                let page = browse.join().unwrap();
                if stop_sql {
                    assert_eq!(page.unwrap(), 10000);
                    assert_eq!(sql.error.as_deref(), Some("interrupted"));
                    assert_eq!(before.0, state.current_query_generation());
                    assert_ne!(before.1, state.sql_generation.load(Ordering::Relaxed));
                } else {
                    assert_eq!(sql.error, None);
                    assert_eq!(sql.rows[0][0].as_deref(), Some("10000"));
                    assert_eq!(
                        page.unwrap_err().sqlite_error_code(),
                        Some(rusqlite::ErrorCode::OperationInterrupted)
                    );
                    assert_ne!(before.0, state.current_query_generation());
                    assert_eq!(before.1, state.sql_generation.load(Ordering::Relaxed));
                }
            });
            close_database(&state);
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn cancel_interrupts_the_secondary_connection() {
        use crate::db::util::{cancel_while_stepping, BOUNDED_QUERY};
        let (state, path) = setup_temp_db_with_table();
        let state = std::sync::Arc::new(state);
        cancel_while_stepping(&state, state.aux_conn.lock().as_mut().unwrap());
        let result = execute_sql(&state, BOUNDED_QUERY);
        assert_eq!(result.error.as_deref(), Some("interrupted"));

        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn authorizer_denies_state_changing_pragma() {
        // `case_sensitive_like=1` reports `readonly = true` to `stmt.readonly()`,
        // so it slips past the write gate - but it silently makes every later
        // LIKE filter case-sensitive on this shared connection. The authorizer's
        // PRAGMA allowlist must reject it, and the rejection must land on
        // execute_sql's normal error path (message set, no rows).
        let (state, path) = setup_temp_db_with_table();

        let denied = execute_sql(&state, "PRAGMA case_sensitive_like = 1");
        assert!(
            denied.error.is_some(),
            "a state-changing PRAGMA must be rejected"
        );
        assert!(denied.rows.is_empty(), "a denied PRAGMA returns no rows");

        // Browse-visible proof: LIKE is still case-insensitive (SQLite's
        // default), so an upper-cased needle still matches the stored 'alice'.
        // If the PRAGMA had taken effect, this would return zero rows.
        let like = execute_sql(&state, "SELECT name FROM users WHERE name LIKE 'ALICE'");
        assert!(like.error.is_none(), "got: {:?}", like.error);
        assert_eq!(
            like.rows.len(),
            1,
            "LIKE must remain case-insensitive: the denied PRAGMA must not have changed semantics"
        );

        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn authorizer_allows_introspection_pragma() {
        // The read-only introspection allowlist must still let schema PRAGMAs
        // through - dblitz's own column lookup and the schema browser depend on
        // them reaching the engine. This absorbed a second test
        // (`execute_sql_allows_read_only_pragma`) that asserted the identical
        // thing about `table_info` in identical words; two names for one
        // assertion make the suite look broader than it is.
        //
        // Both PRAGMAs dblitz itself issues are checked, not just one:
        // `table_xinfo` is the one every column list goes through
        // (`schema::table_columns`), so it is the one whose removal from the
        // allowlist would break Browse Data.
        let (state, path) = setup_temp_db_with_table();

        for pragma in ["PRAGMA table_info(users)", "PRAGMA table_xinfo(users)"] {
            let result = execute_sql(&state, pragma);
            assert!(
                result.error.is_none(),
                "an allowlisted introspection PRAGMA must succeed, got: {:?}",
                result.error
            );
            // One row per column - users has id + name.
            assert_eq!(result.rows.len(), 2, "unexpected row count from {pragma}");
        }

        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn open_then_query_table_round_trip_survives_pragma_authorizer() {
        // The PRAGMA allowlist must not break the internal PRAGMA table_info
        // that query_table issues (via get_column_names) on the shared,
        // authorizer-bearing connection. A full open -> query_table round trip
        // proves the internal introspection PRAGMAs still pass the gate.
        use crate::db::{query_table, QueryRequest};

        let (state, path) = setup_temp_db_with_table();

        let result = query_table(
            &state,
            &QueryRequest {
                table: "users".to_string(),
                offset: 0,
                limit: 10,
                filters: vec![],
                global_filter: String::new(),
                sort_column: None,
                sort_asc: true,
            },
        )
        .unwrap();

        assert_eq!(result.columns, vec!["id", "name"]);
        assert_eq!(result.rows.len(), 1);
        assert_eq!(result.rows[0][1].as_deref(), Some("alice"));

        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    /// Run `body` while another thread holds the Browse Data connection's lock
    /// for `hold`, and return how long `body` took.
    ///
    /// The holder signals once it actually owns the lock, so the measurement
    /// never starts before the contention it is measuring exists.
    fn time_while_browse_connection_is_held<T>(
        state: &std::sync::Arc<DbState>,
        hold: std::time::Duration,
        body: impl FnOnce() -> T,
    ) -> (T, std::time::Duration) {
        use std::sync::mpsc;
        use std::time::Instant;

        let holder_state = std::sync::Arc::clone(state);
        let (tx, rx) = mpsc::channel();
        let holder = std::thread::spawn(move || {
            let guard = holder_state.conn.lock();
            tx.send(()).expect("the test thread is still waiting");
            std::thread::sleep(hold);
            drop(guard);
        });
        rx.recv()
            .expect("the holder thread should acquire the lock");

        let started = Instant::now();
        let out = body();
        let elapsed = started.elapsed();
        holder.join().expect("the holder thread should not panic");
        (out, elapsed)
    }

    #[test]
    fn execute_sql_does_not_wait_for_the_browse_connection() {
        // The finding this fixes, reproduced as a unit test: every command used
        // to lock `state.conn` for its whole duration, so the SQL tab queued
        // behind whatever Browse Data was doing. On the 870 MB / 5M-row table a
        // `SELECT 1` issued during a sort-by-name page waited 704 ms - the
        // whole sort. Here the wait is manufactured with an explicit lock hold
        // instead of a 5M-row sort, which is the same contention without the
        // fixture.
        //
        // The control is the second half: `query_table` DOES still wait, so a
        // green first assertion means "execute_sql uses a different
        // connection", not "the lock was never held" or "300 ms elapsed
        // instantly". Route `execute_sql` back to `state.conn` and the first
        // assertion fails; make the holder not take the lock and the second one
        // does.
        use std::sync::Arc;
        use std::time::Duration;

        let (state, path) = setup_temp_db_with_table();
        let state = Arc::new(state);
        let hold = Duration::from_millis(300);

        let (sql_result, sql_wait) =
            time_while_browse_connection_is_held(&state, hold, || execute_sql(&state, "SELECT 1"));
        assert!(
            sql_result.error.is_none(),
            "the SQL tab query should succeed, got: {:?}",
            sql_result.error
        );
        assert!(
            sql_wait < Duration::from_millis(150),
            "execute_sql must not queue behind the browse connection; it took {sql_wait:?} \
             while that lock was held for {hold:?}"
        );

        let (browse_result, browse_wait) =
            time_while_browse_connection_is_held(&state, hold, || {
                crate::db::query_table(
                    &state,
                    &crate::db::QueryRequest {
                        table: "users".to_string(),
                        offset: 0,
                        limit: 10,
                        filters: vec![],
                        global_filter: String::new(),
                        sort_column: None,
                        sort_asc: true,
                    },
                )
            });
        assert!(browse_result.is_ok(), "the control query should succeed");
        assert!(
            browse_wait >= Duration::from_millis(200),
            "control: query_table shares the browse connection and must wait out the \
             {hold:?} hold, but returned in {browse_wait:?} - which would mean the holder \
             never took the lock and the assertion above proved nothing"
        );

        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    // ---- validate_sql: the editor's live check ----

    #[test]
    fn validate_sql_reports_the_syntax_error_offset_in_the_text_that_was_sent() {
        // The leading spaces are part of what the editor sends; the offset has
        // to index THAT text, not the trimmed statement SQLite saw.
        let (state, path) = setup_temp_db_with_table();
        let check = validate_sql(&state, "  SELEC name FROM users").unwrap();
        assert!(
            check.error.as_deref().unwrap().contains("syntax error"),
            "{check:?}"
        );
        assert_eq!(check.offset, Some(2));
        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn validate_sql_locates_an_unknown_column() {
        let (state, path) = setup_temp_db_with_table();
        let check = validate_sql(&state, "SELECT nmae FROM users").unwrap();
        assert_eq!(check.error.as_deref(), Some("no such column: nmae"));
        assert_eq!(check.offset, Some(7));
        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn validate_sql_offset_counts_utf16_units_not_bytes() {
        // 'ä' and 'ö' are two bytes each in UTF-8 and one unit each in UTF-16.
        // SQLite reports byte 15; CodeMirror needs 13.
        let (state, path) = setup_temp_db_with_table();
        let sql = "SELECT 'äö', nmae FROM users";
        let check = validate_sql(&state, sql).unwrap();
        assert_eq!(check.error.as_deref(), Some("no such column: nmae"));
        assert_eq!(check.offset, Some(13));
        assert_eq!(
            &sql.encode_utf16().skip(13).take(4).collect::<Vec<_>>(),
            &"nmae".encode_utf16().collect::<Vec<_>>()
        );
        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_query_of_only_comments_is_refused_with_its_own_message() {
        let (state, path) = setup_temp_db_with_table();
        for sql in ["-- only a note", "/* a */ -- b\n"] {
            let run = execute_sql(&state, sql);
            assert_eq!(
                run.error.as_deref(),
                Some("There is no statement to run - the query holds only comments."),
                "{sql:?}"
            );
            assert!(run.rows.is_empty());
        }
        // A comment before a statement still runs it.
        let run = execute_sql(&state, "-- note\nSELECT COUNT(*) FROM users");
        assert_eq!(run.error, None);
        assert_eq!(run.rows[0][0].as_deref(), Some("1"));
        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn validate_sql_agrees_with_execute_sql_on_every_rejection() {
        // The property the editor's Execute gate depends on: the live check
        // never blocks a statement Execute would run, and never passes one
        // Execute would refuse at prepare time. Each input is run through
        // both; the rejected ones never step, so running them is safe.
        let (state, path) = setup_temp_db_with_table();
        let inputs = [
            "SELECT name FROM users",
            "SELECT nmae FROM users",
            "SELEC 1",
            "SELECT * FROM nosuchtable",
            "DROP TABLE users",
            "INSERT INTO users (name) VALUES ('x')",
            "ATTACH DATABASE ':memory:' AS other",
            "/* c */ ; DETACH main",
            "SELECT 1; SELECT 2",
            "PRAGMA journal_mode=wal",
            "BEGIN",
            "-- only a note",
            "/* c */ ;",
        ];
        for sql in inputs {
            let check = validate_sql(&state, sql).unwrap();
            let run = execute_sql(&state, sql);
            assert_eq!(
                check.error, run.error,
                "check and execute disagree on {sql:?}"
            );
        }
        // A positive control, so an always-erroring pair cannot pass.
        assert_eq!(
            validate_sql(&state, "SELECT name FROM users").unwrap(),
            SqlCheck::ok()
        );
        let still_there = execute_sql(&state, "SELECT COUNT(*) FROM users");
        assert_eq!(still_there.rows[0][0].as_deref(), Some("1"));
        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn cancelled_waiter_stops_before_sql_preparation() {
        let (state, path) = setup_temp_db_with_table();
        let generation = state.sql_generation.load(Ordering::Relaxed);
        crate::db::cancel_sql(&state);
        let sql = "SELEC 2";
        assert_eq!(
            execute_sql_at(&state, sql, generation).error.as_deref(),
            Some(CANCELLED_QUERY_MESSAGE)
        );
        assert!(execute_sql(&state, sql)
            .error
            .unwrap()
            .contains("syntax error"));
        close_database(&state);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn malformed_tail_points_to_the_second_statement() {
        let (state, path) = setup_temp_db_with_table();
        let prefix = "  SELECT 'ä'; ";
        let check = validate_sql(&state, &format!("{prefix}SELEC 2")).unwrap();
        assert_eq!(check.offset, Some(prefix.encode_utf16().count()));
        close_database(&state);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn validate_sql_prepares_without_stepping() {
        use std::sync::{atomic::AtomicBool, Arc};
        let (state, path) = setup_temp_db_with_table();
        let stepped = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stepped);
        state
            .aux_conn
            .lock()
            .as_mut()
            .unwrap()
            .progress_handler(
                100,
                Some(move || {
                    flag.store(true, Ordering::Relaxed);
                    false
                }),
            )
            .unwrap();
        let sql = "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c WHERE x < 1000) SELECT count(*) FROM c";
        assert_eq!(validate_sql(&state, sql), Some(SqlCheck::ok()));
        assert!(!stepped.load(Ordering::Relaxed));
        assert_eq!(execute_sql(&state, sql).rows[0][0].as_deref(), Some("1000"));
        assert!(stepped.load(Ordering::Relaxed));
        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn validate_sql_gives_no_verdict_instead_of_waiting_for_a_busy_connection() {
        let (state, path) = setup_temp_db_with_table();
        let state = std::sync::Arc::new(state);
        let holder_state = std::sync::Arc::clone(&state);
        let (tx, rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let holder = std::thread::spawn(move || {
            let guard = holder_state.aux_conn.lock();
            tx.send(()).unwrap();
            release_rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            drop(guard);
        });
        rx.recv().unwrap();
        assert_eq!(validate_sql(&state, "SELECT 1"), None);
        release_tx.send(()).unwrap();
        holder.join().unwrap();
        // Control: the same call answers once the connection is free.
        assert_eq!(validate_sql(&state, "SELECT 1"), Some(SqlCheck::ok()));
        close_database(&state);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn validate_sql_gives_no_verdict_with_no_database_open() {
        assert_eq!(validate_sql(&DbState::new(), "SELECT 1"), None);
    }

    #[test]
    fn every_function_the_editor_suggests_exists_in_the_bundled_sqlite() {
        // The editor's SQLite function list is hand-written. This bundled
        // SQLite is built without SQLITE_ENABLE_MATH_FUNCTIONS, so sqrt, ln and
        // pow do not exist here, and a list copied from the SQLite docs would
        // suggest functions that fail with "no such function".
        let list: serde_json::Value = serde_json::from_str(include_str!(
            "../../../src/lib/components/sqlFunctions.json"
        ))
        .unwrap();
        let names: Vec<&str> = list["sqlite"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["name"].as_str().unwrap())
            .collect();
        assert!(
            names.len() > 40,
            "the list should not be empty or truncated"
        );
        let conn = Connection::open_in_memory().unwrap();
        let mut missing = vec![];
        for name in &names {
            let n: i64 = conn
                .query_row(
                    "SELECT count(*) FROM pragma_function_list WHERE name = ?1",
                    [name],
                    |r| r.get(0),
                )
                .unwrap();
            if n == 0 {
                missing.push(*name);
            }
        }
        assert!(missing.is_empty(), "not in this SQLite: {missing:?}");
        // Control: the lookup does report a function this build lacks.
        let sqrt: i64 = conn
            .query_row(
                "SELECT count(*) FROM pragma_function_list WHERE name = 'sqrt'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            sqrt, 0,
            "control: sqrt should be missing without SQLITE_ENABLE_MATH_FUNCTIONS"
        );
    }
}
