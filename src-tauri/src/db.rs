mod export;
mod filters;
mod query;
mod schema;
mod sql;
mod types;
mod util;

/// The query internals the benchmark examples in `src-tauri/examples/` measure.
///
/// Not part of the app's IPC surface - no `#[tauri::command]` calls any of it -
/// and nothing outside `examples/` should. It exists so a benchmark measures the
/// code that ships instead of a copy of it: both examples used to re-implement
/// the rowid seek and the offset scan inline, which meant a change to the real
/// path silently stopped being the thing the README's numbers describe.
pub mod bench_api {
    pub use super::query::{
        build_ordered_rows, build_rowid_index, fetch_rows_by_rowids, query_with_offset,
        rowid_alias, rowid_page_sql,
    };
    pub use super::types::RowidIndex;
    pub use super::util::{collect_rows, quote_ident};
    /// The Parquet paths `examples/parquet_benchmark.rs` measures: a real
    /// session (both DuckDB instances, the app's settings) and the shipped
    /// `query_table`, so its numbers describe what the app runs.
    pub use crate::pq::{query_table as parquet_query_table, ParquetSession};
}

pub use export::{export_to_xlsx, XlsxExport};
pub(crate) use export::{export_types, temporary_export_dir};
pub(crate) use filters::{
    contains_pattern, discrete_operator, parse_criteria, push_column_criteria, scaled_parts,
    Criterion,
};

/// The error text of a query stopped by `cancel_queries` or by a newer request,
/// on both engines. The frontend recognises a cancel by this exact text
/// (`CANCELLED_QUERY_MESSAGE` in `src/lib/components/virtualRows.svelte.ts`)
/// and drops it instead of showing an error, so rewording one copy turned a
/// cancel into a red error bar while every test stayed green. One constant,
/// and `cancel_message_matches_frontend` below pins the TS copy to it.
pub(crate) const CANCELLED_QUERY_MESSAGE: &str = "Query cancelled by a newer request";

/// Defensive ceiling on one Browse Data page request, on both engines. The UI
/// only ever asks for a fixed chunk size, so this is insurance against a
/// caller passing a value that would materialize an unreasonable number of
/// rows into memory at once.
pub(crate) const MAX_QUERY_LIMIT: i64 = 100_000;

/// Row cap of one SQL-tab result, on both engines. Execute SQL materializes
/// the whole result in one IPC round trip (Rust Vec -> JSON -> JS), unlike
/// Browse Data, which pages in chunks; keeping this below [`MAX_QUERY_LIMIT`]
/// stops an ad-hoc query from becoming the heaviest allocation and
/// serialization path in the app. Beyond it, page with LIMIT/OFFSET.
pub(crate) const SQL_RESULT_LIMIT: usize = 50_000;
pub use query::{count_rows, query_table};
pub use schema::{get_columns, get_schema, open_database};
pub use sql::{execute_sql, validate_sql};
pub use types::{
    ColumnFilter, ColumnInfo, DbState, QueryRequest, QueryResult, SchemaEntry, SqlCheck, SqlResult,
    TableInfo,
};
pub(crate) use util::{ErrCtx, StrErr};
// Re-exported for tests only: `launch.rs` pins the launch-path fix against the URI
// this actually produces, rather than against a restatement of the rule.
#[cfg(test)]
pub(crate) use util::path_to_sqlite_uri;

// A file switch retires both tabs. Within one file each tab owns its
// generation (queued work) and interrupt handles (blocking engine calls).
pub fn cancel_queries(state: &DbState) {
    cancel_browse(state);
    cancel_sql(state);
}

pub(crate) fn cancel_browse(state: &DbState) {
    state
        .query_generation
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if let Some(handle) = state.interrupt_handle.lock().as_ref() {
        handle.interrupt();
    }
    if let Some(session) = state.parquet_session() {
        session.interrupt_browse();
    }
}

pub(crate) fn cancel_sql(state: &DbState) {
    state
        .sql_generation
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if let Some(handle) = state.aux_interrupt_handle.lock().as_ref() {
        handle.interrupt();
    }
    if let Some(session) = state.parquet_session() {
        session.interrupt_sql();
    }
}

/// Clears all per-table caches (rowid index, ordered row lists, row counts).
/// Must run on both open (a new file invalidates every table-keyed cache)
/// and close (release the materialized rowid vectors promptly rather than
/// leaving them resident until the next open).
///
/// Every table-keyed cache in `DbState` must be cleared here, and
/// `close_database_clears_all_caches` asserts that for each of them: a cache
/// that survives a file switch serves one file's answers about another's, and
/// `table_counts` is the one whose staleness is invisible - a wrong row count
/// renders as a scrollbar that is simply the wrong length.
pub(super) fn clear_caches(state: &DbState) {
    state.rowid_indexes.lock().clear();
    state.ordered_rows.lock().clear();
    state.table_counts.lock().clear();
}

pub fn close_database(state: &DbState) {
    tracing::info!("Closing database");
    cancel_queries(state);
    *state.conn.lock() = None;
    *state.aux_conn.lock() = None;
    *state.current_path.lock() = None;
    *state.interrupt_handle.lock() = None;
    *state.aux_interrupt_handle.lock() = None;
    // Dropping the session detaches and deletes its sort cache. A query still
    // running on it holds its own `Arc` and finishes against the old session.
    *state.parquet.lock() = None;
    clear_caches(state);
}

/// Opens a Parquet file. Mirrors `open_database`'s guarantee: the new session
/// is fully built before anything in `state` changes, so a failure leaves the
/// previously open file - SQLite or Parquet - intact.
pub fn open_parquet(state: &DbState, path: &str) -> Result<Vec<TableInfo>, String> {
    tracing::info!(path, "Opening Parquet file (read-only)");
    let session = crate::pq::ParquetSession::open(path)?;
    let tables = session.tables();
    close_database(state);
    *state.parquet.lock() = Some(std::sync::Arc::new(session));
    *state.current_path.lock() = Some(path.to_string());
    Ok(tables)
}

#[cfg(test)]
mod tests {
    use super::types::{OrderKey, OrderedRows, RowidIndex};
    use super::*;

    #[test]
    fn cancel_message_matches_frontend() {
        // Same lockstep mechanism as `operand_required_ops_match_frontend`:
        // read the TS as data, never edit it from here. A cancel the frontend
        // does not recognise is shown as an error, and nothing else fails.
        let frontend = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../src/lib/components/virtualRows.svelte.ts"),
        )
        .unwrap();
        let declarations: Vec<&str> = frontend
            .lines()
            .filter(|l| {
                l.trim_start()
                    .starts_with("const CANCELLED_QUERY_MESSAGE =")
            })
            .collect();
        assert_eq!(
            declarations.len(),
            1,
            "virtualRows.svelte.ts must declare CANCELLED_QUERY_MESSAGE exactly once"
        );
        let value = declarations[0]
            .split_once('"')
            .and_then(|(_, rest)| rest.rsplit_once('"'))
            .map(|(inner, _)| inner)
            .expect("CANCELLED_QUERY_MESSAGE must be a double-quoted string literal");
        assert_eq!(value, CANCELLED_QUERY_MESSAGE);
    }

    /// Rows a column filter matches on SQLite, through the shipped builder.
    fn sqlite_matches(
        conn: &rusqlite::Connection,
        source: &str,
        n_type: &str,
        f: &ColumnFilter,
    ) -> i64 {
        let columns: Vec<ColumnInfo> = [("n", n_type), ("s", "TEXT")]
            .iter()
            .enumerate()
            .map(|(cid, (name, col_type))| ColumnInfo {
                cid: cid as i64,
                name: name.to_string(),
                col_type: col_type.to_string(),
                notnull: false,
                default_value: None,
                pk: false,
            })
            .collect();
        let r = filters::build_where_clause(&columns, std::slice::from_ref(f), "").unwrap();
        let params: Vec<&dyn rusqlite::types::ToSql> = r
            .params
            .iter()
            .map(|p| p as &dyn rusqlite::types::ToSql)
            .collect();
        conn.query_row(
            &format!("SELECT count(*) FROM {source}{}", r.clause),
            params.as_slice(),
            |row| row.get(0),
        )
        .unwrap()
    }

    #[test]
    fn a_filter_matches_the_same_rows_on_both_engines() {
        // The filter grammar is shared (`parse_criteria`), the SQL each engine
        // gets is not: SQLite leans on column affinity, DuckDB casts the
        // operand. That gap let `<5` return every row on a SQLite column with
        // no declared type while the same filter on a CSV was right, and no
        // test compared the two. One table of filters, run through both
        // builders on real engines, over the same ten rows: n = 1..10,
        // s = "item <n>". The SQLite side has n three ways, because the
        // declared type is what the builder branches on.
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE typed (n INTEGER, s TEXT);
             WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c WHERE x < 10)
               INSERT INTO typed SELECT x, 'item ' || x FROM c;
             CREATE TABLE untyped (n, s TEXT);
             INSERT INTO untyped SELECT n, s FROM typed;
             CREATE VIEW computed AS SELECT n + 0 AS n, s FROM typed;",
        )
        .unwrap();

        let dir = tempfile::TempDir::new().unwrap();
        let csv = dir.path().join("rows.csv");
        let mut text = String::from("n,s\n");
        for i in 1..=10 {
            text.push_str(&format!("{i},item {i}\n"));
        }
        std::fs::write(&csv, text).unwrap();
        let duck = crate::pq::ParquetSession::open(csv.to_str().unwrap()).unwrap();
        let generation = std::sync::atomic::AtomicU64::new(0);

        let cases: [(&str, &str, i64); 16] = [
            ("n", "<5", 4),
            ("n", "<=5", 5),
            ("n", ">5", 5),
            ("n", ">=5", 6),
            ("n", ">=3;<=6", 4),
            ("n", "=1.4", 0),
            ("n", ">1.6", 9),
            ("n", "<=1.6", 1),
            ("n", ">16e-1", 9),
            ("n", "=5", 1),
            ("n", "=5;=7", 2),
            ("n", "1", 2),
            ("n", "<>1", 8),
            ("s", "item 1", 2),
            ("s", "=item 3", 1),
            ("s", "<>item 1", 8),
        ];
        for (column, value, expected) in cases {
            let f = ColumnFilter {
                column: column.to_string(),
                value: value.to_string(),
                is_regex: false,
            };
            for (source, n_type) in [("typed", "INTEGER"), ("untyped", ""), ("computed", "")] {
                assert_eq!(
                    sqlite_matches(&conn, source, n_type, &f),
                    expected,
                    "SQLite {source}: {column} {value}"
                );
            }
            assert_eq!(
                duck.count_rows("data", std::slice::from_ref(&f), "", &generation)
                    .unwrap(),
                expected,
                "DuckDB: {column} {value}"
            );
        }
    }

    #[test]
    fn close_database_clears_all_caches() {
        // A REAL open, not a bare `DbState::new()`. The two connection
        // assertions below are only falsifiable against a state that actually
        // has connections: on a fresh `DbState` both are already `None`, so
        // deleting either `= None` line in `close_database` left this test
        // green - measured, which is how this open got added.
        let path = crate::db::util::unique_temp_path("dblitz_close_test", ".sqlite");
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch("CREATE TABLE t (a INTEGER);").unwrap();
        }
        let state = DbState::new();
        open_database(&state, path.to_str().unwrap()).unwrap();
        assert!(
            state.conn.lock().is_some() && state.aux_conn.lock().is_some(),
            "precondition: an open database holds both connections"
        );

        state.rowid_indexes.lock().insert(
            "t".to_string(),
            RowidIndex {
                boundaries: vec![0],
                total_rows: 1,
                chunk_size: 500,
            },
        );
        state.ordered_rows.lock().insert(
            "t".to_string(),
            OrderedRows {
                key: OrderKey {
                    where_clause: String::new(),
                    params: Vec::new(),
                    order_clause: " ORDER BY id ASC".to_string(),
                    regex_signature: Vec::new(),
                },
                rowids: vec![1],
            },
        );
        state.table_counts.lock().insert("t".to_string(), 1);

        close_database(&state);

        assert!(
            state.conn.lock().is_none(),
            "the browse connection must be dropped on close"
        );
        assert!(
            state.aux_conn.lock().is_none(),
            "the secondary (SQL/Structure) connection must be dropped on close \
             too - a connection left open holds the file and, on a network or \
             cloud-synced share, keeps a handle on a file the user believes \
             dblitz has let go of"
        );
        assert!(
            state.rowid_indexes.lock().is_empty(),
            "rowid_indexes must be cleared on close"
        );
        assert!(
            state.ordered_rows.lock().is_empty(),
            "ordered_rows must be cleared on close"
        );
        assert!(
            state.table_counts.lock().is_empty(),
            "table_counts must be cleared on close - a row count kept across a \
             file switch reports the previous file's size for a table of the \
             same name"
        );

        let _ = std::fs::remove_file(&path);
    }

    fn parquet_fixture(name: &str) -> std::path::PathBuf {
        let path = crate::db::util::unique_temp_path(name, ".parquet");
        duckdb::Connection::open_in_memory()
            .unwrap()
            .execute_batch(&format!(
                "COPY (SELECT 1 AS a) TO '{}' (FORMAT parquet)",
                path.to_str().unwrap().replace('\'', "''")
            ))
            .unwrap();
        path
    }

    #[test]
    fn close_database_drops_a_parquet_session() {
        let path = parquet_fixture("dblitz_close_pq");
        let state = DbState::new();
        open_parquet(&state, path.to_str().unwrap()).unwrap();
        assert!(state.parquet_session().is_some(), "precondition");
        close_database(&state);
        assert!(state.parquet_session().is_none());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn opening_one_kind_of_file_drops_the_other() {
        let pq = parquet_fixture("dblitz_switch_pq");
        let db = crate::db::util::unique_temp_path("dblitz_switch_db", ".sqlite");
        rusqlite::Connection::open(&db)
            .unwrap()
            .execute_batch("CREATE TABLE t (a INTEGER);")
            .unwrap();
        let state = DbState::new();

        let generations = || {
            (
                state.current_query_generation(),
                state
                    .sql_generation
                    .load(std::sync::atomic::Ordering::Relaxed),
            )
        };
        open_database(&state, db.to_str().unwrap()).unwrap();
        let sqlite = generations();
        open_parquet(&state, pq.to_str().unwrap()).unwrap();
        let parquet = generations();
        assert_ne!(sqlite.0, parquet.0);
        assert_ne!(sqlite.1, parquet.1);
        assert!(
            state.conn.lock().is_none() && state.aux_conn.lock().is_none(),
            "a Parquet open must release the SQLite connections"
        );
        assert_eq!(state.current_path.lock().as_deref(), pq.to_str());

        open_database(&state, db.to_str().unwrap()).unwrap();
        assert_ne!(generations().0, parquet.0);
        assert_ne!(generations().1, parquet.1);
        assert!(
            state.parquet_session().is_none(),
            "a SQLite open must drop the Parquet session, or its commands would keep answering"
        );
        let _ = std::fs::remove_file(&pq);
        let _ = std::fs::remove_file(&db);
    }

    #[test]
    fn a_failed_parquet_open_leaves_the_open_database_intact() {
        let db = crate::db::util::unique_temp_path("dblitz_keep_db", ".sqlite");
        rusqlite::Connection::open(&db)
            .unwrap()
            .execute_batch("CREATE TABLE t (a INTEGER);")
            .unwrap();
        let state = DbState::new();
        open_database(&state, db.to_str().unwrap()).unwrap();
        assert!(open_parquet(&state, "/nonexistent/x.parquet").is_err());
        assert!(
            state.conn.lock().is_some(),
            "the SQLite file must stay open"
        );
        let _ = std::fs::remove_file(&db);
    }
}
