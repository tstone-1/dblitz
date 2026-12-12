use regex::Regex;
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;

use super::filters::{build_where_clause, WhereResult};
use super::schema::{table_columns, TableColumns};
use super::types::{
    ColumnFilter, DbState, OrderKey, OrderedRows, QueryRequest, QueryResult, RowidIndex,
};
use super::util::{collect_rows, quote_ident, read_row, read_row_from, render_real, StrErr};
use super::{CANCELLED_QUERY_MESSAGE, MAX_QUERY_LIMIT};

/// STRICT ANY has no affinity. Ordinary ANY uses numeric affinity. Only query
/// table_list when an active filter needs this distinction.
fn table_where(
    conn: &Connection,
    quoted_table: &str,
    columns: &mut TableColumns,
    filters: &[ColumnFilter],
    global: &str,
) -> Result<WhereResult, String> {
    if columns.info.iter().any(|col| {
        col.col_type.eq_ignore_ascii_case("ANY")
            && filters.iter().any(|f| f.column == col.name && !f.is_regex)
    }) {
        let strict = conn
            .query_row(
                &format!("PRAGMA main.table_list({quoted_table})"),
                [],
                |row| row.get::<_, bool>(5),
            )
            .str_err()?;
        if strict {
            for col in &mut columns.info {
                if col.col_type.eq_ignore_ascii_case("ANY") {
                    col.col_type.clear();
                }
            }
        }
    }
    build_where_clause(&columns.info, filters, global)
}

/// Upper bound on how many chunk boundaries or rowids a single `Vec` is
/// pre-sized for.
///
/// The count that drives the pre-size comes from `COUNT(*)` on a file dblitz
/// did not write, so it is attacker-controllable in the only sense that
/// matters here: a crafted header can make it enormous, and
/// `Vec::with_capacity` would try to reserve that much before reading a single
/// row. Capping it costs nothing real - 1M boundaries is 8 MB, and a table
/// needing more than that reallocates a few times, which is the behaviour
/// every un-hinted `Vec` already has.
const MAX_PREALLOC: usize = 1 << 20;

/// `Vec::with_capacity` from an untrusted row count, bounded.
fn preallocated<T>(estimated_len: i64) -> Vec<T> {
    Vec::with_capacity(estimated_len.clamp(0, MAX_PREALLOC as i64) as usize)
}

/// The table's unfiltered `COUNT(*)`, from cache when it has been taken before.
///
/// The connection is `?immutable=1`, so a count cannot go stale for as long as
/// it is cached - the whole file is a frozen snapshot. That is what makes this
/// safe, and it is the only reason a viewer may cache a row count at all.
/// Seeded at open by `open_database` from the counts it already took, so the
/// first browse of a table normally finds it here.
pub(super) fn cached_total_rows(
    conn: &Connection,
    state: &DbState,
    table: &str,
    quoted_table: &str,
) -> Result<i64, String> {
    if let Some(count) = state.table_counts.lock().get(table) {
        return Ok(*count);
    }
    let total: i64 = conn
        .query_row(
            &format!("SELECT COUNT(*) FROM {}", quoted_table),
            [],
            |row| row.get(0),
        )
        .str_err()?;
    state.table_counts.lock().insert(table.to_string(), total);
    Ok(total)
}

/// Determine which SQLite rowid alias (`rowid`, `_rowid_`, `oid`) safely
/// addresses the real rowid of `quoted_table`. SQLite exposes the true rowid
/// under all three names, but a user-declared column sharing one of those
/// names shadows it there - referencing that alias in generated SQL would
/// then silently read the user's (possibly duplicate-valued) column instead
/// of the rowid, corrupting every cache keyed off it.
///
/// Tries each alias in turn: skips any shadowed by a user column, and
/// confirms an unshadowed one actually resolves (ruling out `WITHOUT ROWID`,
/// where none of the aliases exist regardless of shadowing). Returns `None` -
/// meaning "fall back to the OFFSET-based path" - when the table is
/// genuinely rowid-less, or when a user has shadowed all three aliases
/// (legal, if pathological).
///
/// Shadow detection reads `TableColumns::declared`, which is every name the
/// table declares - **generated columns included**. A generated column can
/// shadow an alias exactly like an ordinary one: `rowid AS (a % 2)` makes
/// `SELECT rowid` return a duplicate-valued, non-monotonic expression while
/// `_rowid_` still addresses the real key. `PRAGMA table_info` does not report
/// generated columns at all, so building this set from it left that column
/// invisible here and every rowid-keyed cache below keyed off `a % 2`.
///
/// Deliberately left *unquoted* everywhere it's interpolated (here and in
/// every function below that takes an `alias` parameter): all three
/// candidates are fixed constants, not user input, so quoting isn't needed
/// for safety - and quoting actually breaks the WITHOUT ROWID probe, because
/// SQLite falls back to treating an unresolvable *quoted* identifier as a
/// string literal (a legacy compatibility quirk), which would make
/// `SELECT "rowid" FROM t` "succeed" on a WITHOUT ROWID table by silently
/// returning the literal string `rowid` instead of erroring.
pub fn rowid_alias(conn: &Connection, quoted_table: &str) -> Option<&'static str> {
    rowid_alias_for(
        conn,
        quoted_table,
        &table_columns(conn, quoted_table).ok()?.declared,
    )
}

/// [`rowid_alias`] for a caller that has already read the table's declared
/// column names. `query_table` has: it reads `table_columns` once per request
/// for the column list the grid needs, and re-reading the PRAGMA here made that
/// twice per scroll chunk for an answer that cannot have changed in between.
pub(super) fn rowid_alias_for(
    conn: &Connection,
    quoted_table: &str,
    declared: &[String],
) -> Option<&'static str> {
    const ALIASES: [&str; 3] = ["rowid", "_rowid_", "oid"];

    let user_columns: HashSet<String> = declared.iter().map(|c| c.to_ascii_lowercase()).collect();

    ALIASES.into_iter().find(|alias| {
        !user_columns.contains(*alias)
            && conn
                .prepare(&format!("SELECT {} FROM {} LIMIT 0", alias, quoted_table))
                .is_ok()
    })
}

/// SQL for one rowid-index chunk. Two forms: a bounded `>= start AND < end`
/// range when a following boundary exists, or an open `>= start ... LIMIT n`
/// tail for the final chunk. `has_next_boundary` selects the form; the two
/// placeholders bind (start_rid, end_rid) or (start_rid, limit) accordingly.
/// Shared by the live query path and the debug benchmark so the generated SQL
/// can't drift between the thing measured and the thing shipped.
pub fn rowid_page_sql(quoted_table: &str, alias: &str, has_next_boundary: bool) -> String {
    if has_next_boundary {
        format!(
            "SELECT * FROM {table} WHERE {alias} >= ? AND {alias} < ? ORDER BY {alias} ASC",
            table = quoted_table,
            alias = alias
        )
    } else {
        format!(
            "SELECT * FROM {table} WHERE {alias} >= ? ORDER BY {alias} ASC LIMIT ?",
            table = quoted_table,
            alias = alias
        )
    }
}

/// Build a sparse rowid index for a table: sample the rowid at every chunk_size boundary.
/// This turns OFFSET-based queries into O(log n) rowid seeks.
pub fn build_rowid_index(
    conn: &Connection,
    state: &DbState,
    generation: u64,
    table: &str,
    quoted_table: &str,
    alias: &str,
    chunk_size: i64,
) -> Option<RowidIndex> {
    let total_rows = cached_total_rows(conn, state, table, quoted_table).ok()?;

    let mut stmt = conn
        .prepare(&format!(
            "SELECT {alias} FROM {table} ORDER BY {alias} ASC",
            alias = alias,
            table = quoted_table
        ))
        .ok()?;
    let mut rows_iter = stmt.query([]).ok()?;

    let mut boundaries: Vec<i64> = preallocated(total_rows / chunk_size + 1);
    let mut idx = 0i64;
    // Match `next()` explicitly rather than `while let Ok(Some(..))`: the latter
    // treats an `Err` (SQLITE_INTERRUPT from a cancel, SQLITE_CORRUPT mid-scan)
    // identically to end-of-rows, so it would fall out of the loop and cache a
    // *truncated* boundary list. That poisons the per-table cache - every later
    // deep page then seeks against a short index and silently mis-pages until
    // reopen - while the underlying error vanishes. Returning `None` on `Err`
    // caches nothing, so the caller retries and rebuilds a full index next time.
    // Keeping the arm explicit also keeps the generation check below reachable,
    // which the `while let` swallowed alongside errors.
    loop {
        match rows_iter.next() {
            Ok(Some(row)) => {
                if state.query_generation.load(Ordering::Relaxed) != generation {
                    return None;
                }
                if idx % chunk_size == 0 {
                    // A boundary that fails to read must abandon the build, not
                    // be skipped: `boundaries[k]` IS chunk k's starting rowid,
                    // so dropping one shifts every chunk after it by a page.
                    // The user would scroll to row 500,000 and be shown row
                    // 500,500's data, with nothing anywhere reporting an error.
                    // Same reasoning as the `Err` arm below - cache nothing,
                    // let the caller rebuild.
                    match row.get::<_, i64>(0) {
                        Ok(rid) => boundaries.push(rid),
                        Err(e) => {
                            tracing::warn!(
                                table = %quoted_table,
                                error = %e,
                                "rowid index build read a non-integer boundary; not caching a shifted index"
                            );
                            return None;
                        }
                    }
                }
                idx += 1;
            }
            Ok(None) => break,
            Err(e) => {
                tracing::warn!(
                    table = %quoted_table,
                    error = %e,
                    "rowid index build failed mid-scan; not caching a truncated index"
                );
                return None;
            }
        }
    }

    Some(RowidIndex {
        boundaries,
        total_rows,
        chunk_size,
    })
}

/// Test one compiled regex against one cell, without materializing the cell.
///
/// Reads through `get_ref`, so a TEXT cell is matched over the bytes SQLite
/// already holds - no `String` per cell, per column, per row. On a 5M-row scan
/// that allocation was most of the cost.
///
/// Three semantics, each chosen against a defect in what came before:
///   - **NULL matches the empty string.** The grid renders NULL as a blank
///     cell, so `^$` finding nothing was indistinguishable from a bug; it now
///     finds exactly the blanks.
///   - **A BLOB never matches.** Cells used to be tested against the grid's
///     `[BLOB 1234 bytes]` placeholder, so the pattern `bytes` matched every
///     BLOB row in the table, and `\d+` matched by their sizes. Neither is data
///     the user can see or search for.
///   - **Numbers match their rendered text**, the same text the grid shows
///     (see `render_real`), so a regex on a numeric column tests what the user
///     is looking at.
fn cell_matches_regex(row: &rusqlite::Row, index: usize, regex: &Regex) -> bool {
    use rusqlite::types::ValueRef;
    match row.get_ref(index) {
        Ok(ValueRef::Null) => regex.is_match(""),
        Ok(ValueRef::Text(bytes)) => match std::str::from_utf8(bytes) {
            Ok(text) => regex.is_match(text),
            // Invalid UTF-8 in a TEXT cell: match what the grid would display.
            Err(_) => regex.is_match(&String::from_utf8_lossy(bytes)),
        },
        Ok(ValueRef::Integer(n)) => regex.is_match(&n.to_string()),
        Ok(ValueRef::Real(f)) => regex.is_match(&render_real(f)),
        Ok(ValueRef::Blob(_)) => false,
        Err(_) => false,
    }
}

/// Every regex matches its cell. `filters` indexes THIS statement's columns,
/// which is not always the table's column order - see
/// [`project_regex_columns`].
fn row_matches_regexes(row: &rusqlite::Row, filters: &[(usize, Regex)]) -> bool {
    filters
        .iter()
        .all(|(index, regex)| cell_matches_regex(row, *index, regex))
}

/// The SQL projection a regex scan needs, and the filter list rewritten against
/// it.
///
/// A regex is evaluated in Rust, so the scan has to carry the values - but only
/// the values some pattern is actually tested against. It used to select
/// `{alias}, *` and convert every column of every row to a `String` to test one
/// of them: 12 allocations per row on the benchmark table, 11 of them thrown
/// away, and one of those a full copy of a BLOB. Projecting `{alias}` plus the
/// filtered columns, and matching through `get_ref` (see
/// [`cell_matches_regex`]), makes the scan read what it needs and nothing else:
/// measured on a 5M-row table, one pattern on one TEXT column, 3.25 s -> 0.32 s.
///
/// Returns the column list to interpolate after the alias, and the filters
/// re-indexed to their position in that list (offset by 1 for the alias).
/// Duplicate columns - two patterns on one column - are projected once.
fn project_regex_columns(
    columns: &[String],
    regex_filters: &[(usize, Regex)],
) -> Result<(String, Vec<(usize, Regex)>), String> {
    let mut projected: Vec<&String> = Vec::new();
    let mut rewritten: Vec<(usize, Regex)> = Vec::with_capacity(regex_filters.len());
    for (column_index, regex) in regex_filters {
        // An index `build_where_clause` produced against this same column list
        // cannot be out of range, and the error is unreachable today. It is an
        // error rather than a skip because skipping one column would leave the
        // projection and the rewritten indices disagreeing about which column
        // is which - the exact silent mis-match this function exists to
        // prevent, arriving through the back door.
        let name = columns.get(*column_index).ok_or_else(|| {
            format!("Regex filter names column {column_index}, which this table does not have")
        })?;
        let position = match projected.iter().position(|c| *c == name) {
            Some(position) => position,
            None => {
                projected.push(name);
                projected.len() - 1
            }
        };
        // +1: the scan selects the rowid alias first.
        rewritten.push((position + 1, regex.clone()));
    }
    let list = projected
        .iter()
        .map(|name| quote_ident(name))
        .collect::<Vec<_>>()
        .join(", ");
    Ok((list, rewritten))
}

/// Full-scan fallback for regex-filtered views on tables the ordered-rowid
/// cache can't address (WITHOUT ROWID, or every rowid alias shadowed by a user
/// column). Walks the WHERE-narrowed set and re-matches every row on every
/// page, so its cost grows with the offset - which is exactly why rowid-backed
/// tables go through `query_with_ordered_rows` instead. Kept because a table
/// with no addressable rowid has nothing to key a cache on.
#[allow(clippy::too_many_arguments)]
fn query_with_regex_filter(
    conn: &Connection,
    state: &DbState,
    generation: u64,
    quoted_table: &str,
    where_clause: &str,
    order_clause: &str,
    params: &[String],
    regex_filters: &[(usize, Regex)],
    offset: i64,
    limit: i64,
    columns: Vec<String>,
) -> Result<QueryResult, String> {
    let sql = format!(
        "SELECT * FROM {}{}{}",
        quoted_table, where_clause, order_clause
    );
    let mut stmt = conn.prepare(&sql).str_err()?;
    let col_count = stmt.column_count();
    let param_refs: Vec<&dyn rusqlite::types::ToSql> = params
        .iter()
        .map(|p| p as &dyn rusqlite::types::ToSql)
        .collect();

    let mut rows: Vec<Vec<Option<String>>> = Vec::new();
    let mut matched = 0i64;
    let mut rows_iter = stmt.query(param_refs.as_slice()).str_err()?;

    while let Some(row) = rows_iter.next().str_err()? {
        if state.query_generation.load(Ordering::Relaxed) != generation {
            return Err(CANCELLED_QUERY_MESSAGE.to_string());
        }
        // This scan is a bare `SELECT *`, so a filter's column index addresses
        // the statement's columns directly - no projection to remap.
        if row_matches_regexes(row, regex_filters) {
            if matched >= offset && rows.len() < limit as usize {
                rows.push(read_row(row, col_count));
            }
            matched += 1;
        }
    }

    Ok(QueryResult {
        columns,
        rows,
        total_rows: Some(matched),
        offset,
    })
}

#[allow(clippy::too_many_arguments)]
fn query_with_rowid_index(
    conn: &Connection,
    state: &DbState,
    generation: u64,
    table: &str,
    quoted_table: &str,
    alias: &str,
    offset: i64,
    limit: i64,
    columns: Vec<String>,
) -> Option<Result<QueryResult, String>> {
    let chunk_idx = offset / limit;

    let mut indexes = state.rowid_indexes.lock();
    if indexes
        .get(table)
        .is_some_and(|idx| idx.chunk_size != limit)
    {
        indexes.remove(table);
    }
    if !indexes.contains_key(table) {
        // The first chunk does not need the index and must not wait for it.
        // `boundaries[0]` is the table's lowest rowid, which is exactly where an
        // ordered scan starts anyway, so chunk 0 is a plain `LIMIT` - while
        // building the index means reading every rowid in the table first,
        // before the user sees a single row of a table they just clicked.
        // Measured warm on a 5M-row table: 109 ms to count plus 193 ms to scan
        // the rowids, against 0.22 ms for the page below, with the count coming
        // from the cache the open already filled. Build the index lazily on the
        // first request that actually seeks (`offset > 0`), i.e. the first
        // scroll.
        //
        // `ORDER BY {alias} ASC` rather than a bare `LIMIT`: it is free on a
        // rowid table (that IS the b-tree order, no sorter is used) and it makes
        // the rows provably the same ones the indexed path serves for chunk 0,
        // rather than the same ones by convention.
        if chunk_idx == 0 {
            drop(indexes);
            let total_rows = match cached_total_rows(conn, state, table, quoted_table) {
                Ok(total) => total,
                Err(e) => return Some(Err(e)),
            };
            let sql = format!(
                "SELECT * FROM {table} ORDER BY {alias} ASC LIMIT ?",
                table = quoted_table,
                alias = alias
            );
            let result = conn.prepare(&sql).str_err().and_then(|mut stmt| {
                let rows = collect_rows(&mut stmt, &[&limit])?;
                Ok(QueryResult {
                    columns,
                    rows,
                    total_rows: Some(total_rows),
                    offset,
                })
            });
            return Some(result);
        }
        if let Some(idx) =
            build_rowid_index(conn, state, generation, table, quoted_table, alias, limit)
        {
            indexes.insert(table.to_string(), idx);
        } else if state.query_generation.load(Ordering::Relaxed) != generation {
            return Some(Err(CANCELLED_QUERY_MESSAGE.to_string()));
        }
    }

    let idx = indexes.get(table)?;
    let total_rows = idx.total_rows;
    let chunk = chunk_idx as usize;

    if chunk >= idx.boundaries.len() {
        return None;
    }

    let start_rid = idx.boundaries[chunk];
    let has_next_boundary = chunk + 1 < idx.boundaries.len();
    let (sql, query_params): (String, Vec<Box<dyn rusqlite::types::ToSql>>) = if has_next_boundary {
        let end_rid = idx.boundaries[chunk + 1];
        (
            rowid_page_sql(quoted_table, alias, true),
            vec![Box::new(start_rid), Box::new(end_rid)],
        )
    } else {
        (
            rowid_page_sql(quoted_table, alias, false),
            vec![Box::new(start_rid), Box::new(limit)],
        )
    };

    drop(indexes);

    let param_refs: Vec<&dyn rusqlite::types::ToSql> =
        query_params.iter().map(|p| p.as_ref()).collect();
    let result = conn.prepare(&sql).str_err().and_then(|mut stmt| {
        let rows = collect_rows(&mut stmt, &param_refs)?;
        Ok(QueryResult {
            columns,
            rows,
            total_rows: Some(total_rows),
            offset,
        })
    });
    Some(result)
}

/// Materialize a complete rowid order with one query. Returns `Ok(None)` if a
/// newer request bumps the generation mid-build. SQLite materializes a
/// non-indexed sort on the first `next()`, so cancellation only takes effect
/// during row collection, not during that initial sort step.
pub fn build_ordered_rows(
    conn: &Connection,
    state: &DbState,
    generation: u64,
    sql: &str,
    params: &[String],
    expected_rows: i64,
) -> Result<Option<Vec<i64>>, String> {
    let mut stmt = conn.prepare(sql).str_err()?;
    let param_refs: Vec<&dyn rusqlite::types::ToSql> = params
        .iter()
        .map(|param| param as &dyn rusqlite::types::ToSql)
        .collect();
    let mut rows_iter = stmt.query(param_refs.as_slice()).str_err()?;
    // Pre-sized from the table's own row count where the caller knows it holds
    // (an unfiltered sort selects every row). Growing a `Vec` by doubling to
    // 5M i64 ends up holding 67 MB for 40 MB of rowids, and that peak is live
    // at the same moment SQLite's sorter is at ITS peak.
    let mut rowids: Vec<i64> = preallocated(expected_rows);
    while let Some(row) = rows_iter.next().str_err()? {
        if state.query_generation.load(Ordering::Relaxed) != generation {
            return Ok(None);
        }
        rowids.push(row.get(0).str_err()?);
    }
    Ok(Some(rowids))
}

/// Materialize the rowids of the rows matching every compiled regex, with one
/// scan. The regex engine is Rust's, not SQLite's, so the predicate can't be
/// pushed into the WHERE clause and the scan has to carry values alongside each
/// rowid - but only the columns a pattern is tested against, which
/// [`project_regex_columns`] selects and which `projected_filters` is indexed
/// against. Returns `Ok(None)` if a newer request bumps the generation
/// mid-scan, matching `build_ordered_rows` so the caller reports cancellation
/// the same way.
fn build_regex_matched_rows(
    conn: &Connection,
    state: &DbState,
    generation: u64,
    sql: &str,
    params: &[String],
    projected_filters: &[(usize, Regex)],
) -> Result<Option<Vec<i64>>, String> {
    let mut stmt = conn.prepare(sql).str_err()?;
    let param_refs: Vec<&dyn rusqlite::types::ToSql> = params
        .iter()
        .map(|param| param as &dyn rusqlite::types::ToSql)
        .collect();
    let mut rows_iter = stmt.query(param_refs.as_slice()).str_err()?;
    let mut rowids: Vec<i64> = Vec::new();
    while let Some(row) = rows_iter.next().str_err()? {
        if state.query_generation.load(Ordering::Relaxed) != generation {
            return Ok(None);
        }
        if row_matches_regexes(row, projected_filters) {
            rowids.push(row.get(0).str_err()?);
        }
    }
    Ok(Some(rowids))
}

/// Fetch the given rowids and return their rows in the requested order.
/// `WHERE rowid IN (...)` doesn't preserve order, so we index by rowid and
/// re-emit by the caller's sequence.
pub fn fetch_rows_by_rowids(
    conn: &Connection,
    quoted_table: &str,
    alias: &str,
    rowids: &[i64],
) -> Result<Vec<Vec<Option<String>>>, String> {
    if rowids.is_empty() {
        return Ok(Vec::new());
    }
    // Stay under the oldest `SQLITE_MAX_VARIABLE_NUMBER` (999) so an arbitrarily
    // large page (callers may request up to MAX_QUERY_LIMIT) can't blow the
    // bound-parameter limit. Order is reconstructed from `rowids` afterwards,
    // so batch boundaries don't matter.
    const BATCH: usize = 900;
    let mut by_rowid: HashMap<i64, Vec<Option<String>>> = HashMap::with_capacity(rowids.len());

    for batch in rowids.chunks(BATCH) {
        let mut placeholders = String::with_capacity(batch.len() * 2);
        for i in 0..batch.len() {
            if i > 0 {
                placeholders.push(',');
            }
            placeholders.push('?');
        }
        let sql = format!(
            "SELECT {alias}, * FROM {table} WHERE {alias} IN ({ph})",
            alias = alias,
            table = quoted_table,
            ph = placeholders
        );
        let mut stmt = conn.prepare(&sql).str_err()?;
        let col_count = stmt.column_count();
        let params: Vec<&dyn rusqlite::types::ToSql> = batch
            .iter()
            .map(|r| r as &dyn rusqlite::types::ToSql)
            .collect();

        let mut rows_iter = stmt.query(params.as_slice()).str_err()?;
        while let Some(row) = rows_iter.next().str_err()? {
            let rid: i64 = row.get(0).str_err()?;
            // Read from index 1: the leading rowid is not one of the table's
            // columns. Reading the whole row and slicing `[1..].to_vec()`
            // afterwards cloned every cell of every row on every page - the
            // slice borrows, so the copy was of the Strings themselves.
            by_rowid.insert(rid, read_row_from(row, 1, col_count));
        }
    }

    let mut out = Vec::with_capacity(rowids.len());
    for rid in rowids {
        if let Some(r) = by_rowid.remove(rid) {
            out.push(r);
        }
    }
    Ok(out)
}

struct OrderedQueryContext<'a> {
    conn: &'a Connection,
    state: &'a DbState,
    generation: u64,
    table: &'a str,
    quoted_table: &'a str,
    alias: &'a str,
    offset: i64,
    limit: i64,
    columns: Vec<String>,
}

/// Serve any filtered (including regex-filtered) and/or sorted rowid-backed
/// view through one cache path. The caller must already have confirmed that
/// `alias` addresses the table's real, unshadowed rowid. Rowid-less tables use
/// the OFFSET fallback (or, for regex, `query_with_regex_filter`) instead.
fn query_with_ordered_rows(
    context: OrderedQueryContext<'_>,
    where_clause: &str,
    order_clause: &str,
    params: &[String],
    regex_filters: &[(usize, Regex)],
) -> Result<QueryResult, String> {
    // A filtered view without an explicit sort still needs deterministic rowid
    // order. Sorted-only views already provide their ORDER BY clause.
    let effective_order = if order_clause.is_empty() {
        format!(" ORDER BY {} ASC", context.alias)
    } else {
        order_clause.to_string()
    };
    let key = OrderKey {
        where_clause: where_clause.to_string(),
        params: params.to_vec(),
        order_clause: effective_order,
        regex_signature: regex_filters
            .iter()
            .map(|(idx, re)| (*idx, re.as_str().to_string()))
            .collect(),
    };
    // A regex view has to carry the columns its patterns test, because the
    // matching happens in Rust; a plain one only ever needs the rowid, so it
    // stays on the narrower scan. The projection is the filtered columns only -
    // `SELECT {alias}, *` read (and converted to `String`) every column of every
    // row to test one of them.
    let (projection, projected_filters) = project_regex_columns(&context.columns, regex_filters)?;
    let sql = if regex_filters.is_empty() {
        format!(
            "SELECT {alias} FROM {table}{where}{order}",
            alias = context.alias,
            table = context.quoted_table,
            where = key.where_clause,
            order = key.order_clause,
        )
    } else {
        format!(
            "SELECT {alias}, {projection} FROM {table}{where}{order}",
            alias = context.alias,
            projection = projection,
            table = context.quoted_table,
            where = key.where_clause,
            order = key.order_clause,
        )
    };

    let mut orders = context.state.ordered_rows.lock();
    let fresh = orders
        .get(context.table)
        .is_some_and(|order| order.key == key);
    if !fresh {
        let built = if regex_filters.is_empty() {
            // Only an unfiltered sort is guaranteed to return every row, so
            // that is the only case the vector is pre-sized for; a selective
            // filter would otherwise reserve the whole table for a handful of
            // matches.
            let expected_rows = if where_clause.is_empty() {
                cached_total_rows(
                    context.conn,
                    context.state,
                    context.table,
                    context.quoted_table,
                )
                .unwrap_or(0)
            } else {
                0
            };
            build_ordered_rows(
                context.conn,
                context.state,
                context.generation,
                &sql,
                params,
                expected_rows,
            )?
        } else {
            build_regex_matched_rows(
                context.conn,
                context.state,
                context.generation,
                &sql,
                params,
                &projected_filters,
            )?
        };
        let rowids = built.ok_or_else(|| CANCELLED_QUERY_MESSAGE.to_string())?;
        tracing::debug!(
            table = context.table,
            rows = rowids.len(),
            filtered = !where_clause.is_empty(),
            regex = !regex_filters.is_empty(),
            "built ordered rowid cache"
        );
        // The UI browses one table at a time, so retaining only the active
        // table bounds the full rowid vectors' memory use.
        orders.retain(|cached_table, _| cached_table == context.table);
        orders.insert(context.table.to_string(), OrderedRows { key, rowids });
    }

    let order = orders
        .get(context.table)
        .ok_or_else(|| "Ordered rows missing after build".to_string())?;
    let total_rows = order.rowids.len() as i64;
    let start = context.offset.min(total_rows) as usize;
    let end = context.offset.saturating_add(context.limit).min(total_rows) as usize;
    let page: Vec<i64> = order.rowids[start..end].to_vec();
    drop(orders);

    fetch_rows_by_rowids(context.conn, context.quoted_table, context.alias, &page).map(|rows| {
        QueryResult {
            columns: context.columns,
            rows,
            total_rows: Some(total_rows),
            offset: context.offset,
        }
    })
}

#[allow(clippy::too_many_arguments)]
pub fn query_with_offset(
    conn: &Connection,
    quoted_table: &str,
    where_clause: &str,
    order_clause: &str,
    params: &[String],
    offset: i64,
    limit: i64,
    total_rows: Option<i64>,
    columns: Vec<String>,
) -> Result<QueryResult, String> {
    let sql = format!(
        "SELECT * FROM {}{}{} LIMIT ? OFFSET ?",
        quoted_table, where_clause, order_clause
    );

    let mut all_params: Vec<Box<dyn rusqlite::types::ToSql>> = params
        .iter()
        .map(|p| Box::new(p.clone()) as Box<dyn rusqlite::types::ToSql>)
        .collect();
    all_params.push(Box::new(limit));
    all_params.push(Box::new(offset));

    let param_refs: Vec<&dyn rusqlite::types::ToSql> =
        all_params.iter().map(|p| p.as_ref()).collect();

    let mut stmt = conn.prepare(&sql).str_err()?;
    let rows = collect_rows(&mut stmt, &param_refs)?;

    Ok(QueryResult {
        columns,
        rows,
        total_rows,
        offset,
    })
}

pub fn query_table(state: &DbState, req: &QueryRequest) -> Result<QueryResult, String> {
    if req.limit <= 0 {
        return Err("Query limit must be greater than zero".to_string());
    }
    if req.limit > MAX_QUERY_LIMIT {
        return Err(format!("Query limit must not exceed {MAX_QUERY_LIMIT}"));
    }
    if req.offset < 0 {
        return Err("Query offset must be zero or greater".to_string());
    }

    let generation = state.current_query_generation();
    let guard = state.conn.lock();
    if generation != state.current_query_generation() {
        return Err(CANCELLED_QUERY_MESSAGE.into());
    }
    let conn = guard.as_ref().ok_or("No database open")?;

    let table = &req.table;
    let offset = req.offset;
    let limit = req.limit;
    let quoted_table = quote_ident(table);
    // One `PRAGMA table_xinfo` per request, not two: the column list the grid
    // gets, the declared types the filter builder needs, and the shadow check
    // `rowid_alias` does all come out of this single read. It used to be read
    // again inside `rowid_alias`, on every scroll chunk, for an answer that
    // cannot change while the file is open.
    let mut table_columns = table_columns(conn, &quoted_table)?;
    let columns = table_columns.visible.clone();

    let WhereResult {
        clause: where_clause,
        params,
        regex_filters,
    } = table_where(
        conn,
        &quoted_table,
        &mut table_columns,
        &req.filters,
        &req.global_filter,
    )?;

    let valid_sort_column = req
        .sort_column
        .as_ref()
        .filter(|col| columns.iter().any(|c| c == *col));

    let order_clause = match valid_sort_column {
        Some(col) => format!(
            " ORDER BY {} {}",
            quote_ident(col),
            if req.sort_asc { "ASC" } else { "DESC" }
        ),
        None => String::new(),
    };

    // Resolve once, up front, which rowid alias (if any) safely addresses
    // this table's real rowid - every fast path below needs it, and a table
    // with no usable alias (WITHOUT ROWID, or every alias shadowed by a user
    // column) must fall through to a scan-based path either way.
    let alias = rowid_alias_for(conn, &quoted_table, &table_columns.declared);
    // Cached fetches prepend rowid to SELECT *. Leave room for it within
    // bundled SQLite's 2,000-column result limit. Plain seek uses * alone.
    let ordered_alias = alias.filter(|_| columns.len() < 2000);
    // The three ordered-rows paths below differ only in which alias they found
    // and the columns they hand over; everything else about the request is the
    // same, so it is written once.
    let ordered_context = |alias: &'static str, columns: Vec<String>| OrderedQueryContext {
        conn,
        state,
        generation,
        table,
        quoted_table: &quoted_table,
        alias,
        offset,
        limit,
        columns,
    };

    if !regex_filters.is_empty() {
        // Regex is evaluated in Rust and can't be pushed into SQL, but the
        // *result* of that evaluation - the matched rowids - caches like any
        // other view. Without this, serving one 500-row chunk re-scanned and
        // re-matched the entire table, and every further scroll chunk did it
        // again, so browsing a regex-filtered view got slower the further down
        // it went. A table with no addressable rowid has nothing to key the
        // cache on and keeps the full-scan fallback.
        if let Some(a) = ordered_alias {
            return query_with_ordered_rows(
                ordered_context(a, columns),
                &where_clause,
                &order_clause,
                &params,
                &regex_filters,
            );
        }

        return query_with_regex_filter(
            conn,
            state,
            generation,
            &quoted_table,
            &where_clause,
            &order_clause,
            &params,
            &regex_filters,
            offset,
            limit,
            columns,
        );
    }

    if where_clause.is_empty() {
        // Sorted, unfiltered: serve pages from a cached rowid order so each
        // chunk is a rowid lookup, not a fresh full-table ORDER BY. A stale
        // sort column (valid_sort_column == None) falls through to the
        // unsorted fast paths below. A table with no usable rowid alias falls
        // through to the ORDER BY + OFFSET path (order_clause is set).
        if valid_sort_column.is_some() {
            if let Some(a) = ordered_alias {
                return query_with_ordered_rows(
                    ordered_context(a, columns),
                    &where_clause,
                    &order_clause,
                    &params,
                    &[],
                );
            }
        } else if offset % limit == 0 {
            if let Some(a) = alias {
                if let Some(result) = query_with_rowid_index(
                    conn,
                    state,
                    generation,
                    table,
                    &quoted_table,
                    a,
                    offset,
                    limit,
                    columns.clone(),
                ) {
                    return result;
                }
            }
        }

        // Unfiltered, and no usable rowid alias (WITHOUT ROWID, or a view): the
        // page comes from LIMIT/OFFSET and the total from the per-session count
        // cache. It used to re-run `COUNT(*)` on every single scroll chunk -
        // 109 ms per page on a warm 5M-row table, for a number that cannot
        // change while the file is open.
        let total_rows = cached_total_rows(conn, state, table, &quoted_table)?;

        return query_with_offset(
            conn,
            &quoted_table,
            &where_clause,
            &order_clause,
            &params,
            offset,
            limit,
            Some(total_rows),
            columns,
        );
    }

    // Filtered (non-regex), sorted or not: serve pages from a cached ordered-
    // rowid list so each scroll chunk is a rowid lookup, not a fresh
    // WHERE + ORDER BY + OFFSET scan whose cost grows with the offset. The total
    // count comes from the materialized list, so this path also reports
    // `total_rows`, sparing the frontend a separate count_rows scan. A table
    // with no usable rowid alias falls through to the OFFSET path.
    if let Some(a) = ordered_alias {
        return query_with_ordered_rows(
            ordered_context(a, columns),
            &where_clause,
            &order_clause,
            &params,
            &[],
        );
    }

    query_with_offset(
        conn,
        &quoted_table,
        &where_clause,
        &order_clause,
        &params,
        offset,
        limit,
        None,
        columns,
    )
}

pub fn count_rows(
    state: &DbState,
    table: &str,
    filters: &[ColumnFilter],
    global_filter: &str,
) -> Result<i64, String> {
    let generation = state.current_query_generation();
    let guard = state.conn.lock();
    if generation != state.current_query_generation() {
        return Err(CANCELLED_QUERY_MESSAGE.into());
    }
    let conn = guard.as_ref().ok_or("No database open")?;
    let quoted_table = quote_ident(table);
    let mut columns = table_columns(conn, &quoted_table)?;

    let WhereResult {
        clause: where_clause,
        params,
        regex_filters,
    } = table_where(conn, &quoted_table, &mut columns, filters, global_filter)?;
    if !regex_filters.is_empty() {
        return Err("count_rows does not support regex filters".to_string());
    }

    // An unfiltered count is the same number `query_table` and the open-time
    // sweep already took, and the file cannot change under this connection.
    if where_clause.is_empty() {
        return cached_total_rows(conn, state, table, &quoted_table);
    }

    let sql = format!("SELECT COUNT(*) FROM {}{}", quoted_table, where_clause);
    let param_refs: Vec<&dyn rusqlite::types::ToSql> = params
        .iter()
        .map(|p| p as &dyn rusqlite::types::ToSql)
        .collect();
    conn.query_row(&sql, param_refs.as_slice(), |row| row.get(0))
        .str_err()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::schema::open_database;
    use rusqlite::params;
    use tempfile::TempDir;

    fn regex_filter(column: &str, value: &str) -> ColumnFilter {
        ColumnFilter {
            column: column.to_string(),
            value: value.to_string(),
            is_regex: true,
        }
    }

    fn text_filter(column: &str, value: &str) -> ColumnFilter {
        ColumnFilter {
            column: column.to_string(),
            value: value.to_string(),
            is_regex: false,
        }
    }

    fn state_with_memory_db(sql: &str) -> DbState {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(sql).unwrap();
        let state = DbState::new();
        *state.conn.lock() = Some(conn);
        state
    }

    #[test]
    fn full_width_table_sorts_and_filters() {
        let cols = (0..2000)
            .map(|i| format!("c{i} TEXT"))
            .collect::<Vec<_>>()
            .join(",");
        let state = state_with_memory_db(&format!(
            "CREATE TABLE t({cols}); INSERT INTO t(c1999) VALUES('b'),('a')"
        ));
        for filters in [
            vec![],
            vec![text_filter("c1999", "=a")],
            vec![regex_filter("c1999", "^a$")],
        ] {
            let request = QueryRequest {
                sort_column: Some("c1999".into()),
                filters,
                ..page("t", 0, 10)
            };
            let result = query_table(&state, &request).unwrap();
            assert_eq!(
                result.rows.len(),
                if request.filters.is_empty() { 2 } else { 1 }
            );
            assert_eq!(result.rows[0][1999].as_deref(), Some("a"));
        }
    }

    #[test]
    fn displayed_infinities_filter_numeric_and_mixed_storage() {
        for declaration in ["REAL", "BLOB"] {
            let state = state_with_memory_db(&format!("CREATE TABLE items(id, v {declaration}); INSERT INTO items VALUES(1,1e999),(2,-1e999),(3,1),(4,'Inf');"));
            for (filter, ids) in [
                ("=Inf", vec!["1", "4"]),
                ("=-Inf", vec!["2"]),
                ("<Inf", vec!["2", "3"]),
            ] {
                let request = QueryRequest {
                    filters: vec![text_filter("v", filter)],
                    ..page("items", 0, 10)
                };
                let result = query_table(&state, &request).unwrap();
                let mut actual: Vec<_> = result
                    .rows
                    .iter()
                    .map(|row| row[0].as_deref().unwrap())
                    .collect();
                actual.sort();
                assert_eq!(actual, ids, "{declaration}: {filter}");
            }
        }
    }

    #[test]
    fn interrupted_browse_sort_recovers_on_retry() {
        use crate::db::util::cancel_while_stepping;
        use std::sync::Arc;
        let state = Arc::new(state_with_memory_db("CREATE TABLE items(v); WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<4096) INSERT INTO items SELECT x FROM n;"));
        let mut guard = state.conn.lock();
        let conn = guard.as_mut().unwrap();
        *state.interrupt_handle.lock() = Some(conn.get_interrupt_handle());
        cancel_while_stepping(&state, conn);
        drop(guard);
        let req = QueryRequest {
            sort_column: Some("v".into()),
            sort_asc: false,
            ..page("items", 0, 3)
        };
        let read = || state.browse_request(|| query_table(&state, &req));
        assert_eq!(read().unwrap_err(), CANCELLED_QUERY_MESSAGE);
        assert_eq!(read().unwrap().rows[0][0].as_deref(), Some("4096"));
        assert!(state
            .browse_request(|| query_table(&state, &page("missing", 0, 3)))
            .is_err_and(|e| e != CANCELLED_QUERY_MESSAGE));
    }

    #[test]
    fn strict_any_compares_stored_integers_numerically() {
        for mode in ["STRICT", ""] {
            let state = state_with_memory_db(&format!(
                "CREATE TABLE items(id ANY) {mode}; INSERT INTO items VALUES(2),(9),('000123');"
            ));
            let req = QueryRequest {
                filters: vec![text_filter("id", "=9")],
                ..page("items", 0, 10)
            };
            let result = query_table(&state, &req).unwrap();
            assert_eq!(result.rows, vec![vec![Some("9".to_owned())]]);
            let count = count_rows(&state, "items", &[text_filter("id", "<5")], "").unwrap();
            // Strict mode retains 000123 as text, which also precedes "5".
            assert_eq!(count, if mode == "STRICT" { 2 } else { 1 });
        }
    }

    fn temp_db_with_items(dir: &TempDir, name: &str, count: usize) -> std::path::PathBuf {
        let path = dir.path().join(name);
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT);")
            .unwrap();
        for idx in 0..count {
            conn.execute(
                "INSERT INTO items (name) VALUES (?)",
                params![format!("{name}-{idx}")],
            )
            .unwrap();
        }
        path
    }

    #[test]
    fn query_table_ignores_stale_sort_column() {
        let state = state_with_memory_db(
            "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT);
             INSERT INTO users (name) VALUES ('alice'), ('bravo');",
        );
        let req = QueryRequest {
            table: "users".to_string(),
            offset: 0,
            limit: 10,
            filters: vec![],
            global_filter: String::new(),
            sort_column: Some("missing_column".to_string()),
            sort_asc: true,
        };

        let result = query_table(&state, &req).unwrap();

        assert_eq!(result.columns, vec!["id", "name"]);
        assert_eq!(result.rows.len(), 2);
    }

    #[test]
    fn regex_query_returns_only_requested_page_with_total_match_count() {
        let state = state_with_memory_db("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT);");
        {
            let mut guard = state.conn.lock();
            let conn = guard.as_mut().unwrap();
            let tx = conn.transaction().unwrap();
            for idx in 0..1_200 {
                tx.execute(
                    "INSERT INTO users (name) VALUES (?)",
                    [format!("match-{idx}")],
                )
                .unwrap();
            }
            tx.commit().unwrap();
        }
        let req = QueryRequest {
            table: "users".to_string(),
            offset: 5,
            limit: 7,
            filters: vec![regex_filter("name", "^match-")],
            global_filter: String::new(),
            sort_column: None,
            sort_asc: true,
        };

        let result = query_table(&state, &req).unwrap();

        assert_eq!(result.total_rows, Some(1_200));
        assert_eq!(result.rows.len(), 7);
        assert_eq!(result.rows[0][1].as_deref(), Some("match-5"));
        assert_eq!(result.rows[6][1].as_deref(), Some("match-11"));
    }

    #[test]
    fn regex_query_pages_deep_from_cached_match_set() {
        // The regression this guards: serving one chunk of a regex-filtered
        // view used to re-scan the whole table and re-run the regex over every
        // row, and every further scroll chunk did it again. Both pages must
        // now come out of one materialized match set and agree with each other
        // - same exact total, contiguous non-overlapping slices of the same
        // ordered match list.
        let state = state_with_memory_db("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT);");
        {
            let mut guard = state.conn.lock();
            let conn = guard.as_mut().unwrap();
            let tx = conn.transaction().unwrap();
            // Even i -> "keep", odd -> "drop": 750 of 1500 rows match.
            for i in 0..1_500 {
                let name = format!("{}-{}", if i % 2 == 0 { "keep" } else { "drop" }, i);
                tx.execute("INSERT INTO items (name) VALUES (?)", params![name])
                    .unwrap();
            }
            tx.commit().unwrap();
        }

        let page = |offset: i64| QueryRequest {
            table: "items".to_string(),
            offset,
            limit: 500,
            filters: vec![regex_filter("name", "^keep-")],
            global_filter: String::new(),
            sort_column: None,
            sort_asc: true,
        };

        let first = query_table(&state, &page(0)).unwrap();
        assert_eq!(first.total_rows, Some(750));
        assert_eq!(first.rows.len(), 500);
        assert_eq!(first.rows[0][1].as_deref(), Some("keep-0"));
        assert_eq!(first.rows[499][1].as_deref(), Some("keep-998"));

        // Deep page: matches 500..750, served from the same cached match set.
        let deep = query_table(&state, &page(500)).unwrap();
        assert_eq!(deep.total_rows, Some(750));
        assert_eq!(deep.rows.len(), 250);
        assert_eq!(deep.rows[0][1].as_deref(), Some("keep-1000"));
        assert_eq!(deep.rows[249][1].as_deref(), Some("keep-1498"));
    }

    #[test]
    fn regex_order_rebuilds_when_pattern_changes() {
        // Two regex views of the same table produce an identical WHERE clause
        // (empty - the pattern never reaches SQL), identical params, and an
        // identical ORDER BY. Only OrderKey's regex signature separates them,
        // so without it the second pattern would be served the first one's
        // cached match set.
        let state = state_with_memory_db(
            "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT);
             INSERT INTO items (name) VALUES ('apple'), ('apricot'), ('banana'), ('cherry');",
        );
        let req = |pattern: &str| QueryRequest {
            table: "items".to_string(),
            offset: 0,
            limit: 10,
            filters: vec![regex_filter("name", pattern)],
            global_filter: String::new(),
            sort_column: None,
            sort_asc: true,
        };

        let ap = query_table(&state, &req("^ap")).unwrap();
        assert_eq!(ap.total_rows, Some(2));
        let names: Vec<_> = ap.rows.iter().map(|r| r[1].as_deref()).collect();
        assert_eq!(names, vec![Some("apple"), Some("apricot")]);

        let b = query_table(&state, &req("^b")).unwrap();
        assert_eq!(b.total_rows, Some(1));
        assert_eq!(b.rows[0][1].as_deref(), Some("banana"));
    }

    #[test]
    fn regex_query_with_sort_pages_in_sort_order() {
        // A regex filter combined with a sort on a different column: the
        // cached match set must be materialized in *sort* order, not rowid
        // order, and both pages must slice that same order.
        let state = state_with_memory_db(
            "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT, n INTEGER);",
        );
        {
            let mut guard = state.conn.lock();
            let conn = guard.as_mut().unwrap();
            let tx = conn.transaction().unwrap();
            // Insert in reverse so rowid order differs from sort order.
            for n in (0..1_500).rev() {
                let name = format!("{}-{}", if n % 2 == 0 { "keep" } else { "drop" }, n);
                tx.execute(
                    "INSERT INTO items (name, n) VALUES (?, ?)",
                    params![name, n],
                )
                .unwrap();
            }
            tx.commit().unwrap();
        }

        // Column index: 0=id, 1=name, 2=n.
        let page = |offset: i64| QueryRequest {
            table: "items".to_string(),
            offset,
            limit: 500,
            filters: vec![regex_filter("name", "^keep-")],
            global_filter: String::new(),
            sort_column: Some("n".to_string()),
            sort_asc: true,
        };

        let first = query_table(&state, &page(0)).unwrap();
        assert_eq!(first.total_rows, Some(750));
        assert_eq!(first.rows.len(), 500);
        assert_eq!(first.rows[0][2].as_deref(), Some("0"));
        assert_eq!(first.rows[499][2].as_deref(), Some("998"));

        let deep = query_table(&state, &page(500)).unwrap();
        assert_eq!(deep.total_rows, Some(750));
        assert_eq!(deep.rows.len(), 250);
        assert_eq!(deep.rows[0][2].as_deref(), Some("1000"));
        assert_eq!(deep.rows[249][2].as_deref(), Some("1498"));
    }

    #[test]
    fn regex_query_falls_back_on_without_rowid_table() {
        // A WITHOUT ROWID table has no rowid to key the match-set cache on, so
        // a regex view there must stay on the full-scan path and still return
        // correctly filtered, correctly sorted rows with an exact total.
        let state = state_with_memory_db(
            "CREATE TABLE t (k TEXT PRIMARY KEY, v INTEGER) WITHOUT ROWID;
             INSERT INTO t (k, v) VALUES ('keep-c', 3), ('keep-a', 1), ('drop-b', 2);",
        );
        let req = QueryRequest {
            table: "t".to_string(),
            offset: 0,
            limit: 10,
            filters: vec![regex_filter("k", "^keep-")],
            global_filter: String::new(),
            sort_column: Some("v".to_string()),
            sort_asc: true,
        };

        let result = query_table(&state, &req).unwrap();

        assert_eq!(result.total_rows, Some(2));
        let ks: Vec<_> = result.rows.iter().map(|r| r[0].as_deref()).collect();
        assert_eq!(ks, vec![Some("keep-a"), Some("keep-c")]);
        // Nothing may be cached for a table the cache cannot address.
        assert!(!state.ordered_rows.lock().contains_key("t"));
    }

    #[test]
    fn regex_query_with_shadowed_rowid_column_returns_distinct_rows() {
        // A user column literally named "rowid" shadows the built-in alias, so
        // the match set must be keyed off "_rowid_" instead. Keying it off the
        // shadowed (constant-valued) column would collapse all four rows into
        // one. The scan also selects the rowid ahead of "*", so this pins the
        // +1 column shift too: testing the wrong column would match "7" rather
        // than the data values and return the wrong set, not an error.
        let state = state_with_memory_db(
            "CREATE TABLE t (rowid INTEGER, data TEXT);
             INSERT INTO t (rowid, data) VALUES (7, 'a'), (7, 'b'), (7, 'c'), (7, 'd');",
        );
        let req = QueryRequest {
            table: "t".to_string(),
            offset: 0,
            limit: 10,
            filters: vec![regex_filter("data", "^[abc]$")],
            global_filter: String::new(),
            sort_column: Some("data".to_string()),
            sort_asc: true,
        };

        let result = query_table(&state, &req).unwrap();

        assert_eq!(result.total_rows, Some(3));
        let data: Vec<_> = result.rows.iter().map(|r| r[1].as_deref()).collect();
        assert_eq!(data, vec![Some("a"), Some("b"), Some("c")]);
    }

    #[test]
    fn ordered_rows_cache_rebuilds_between_regex_and_plain_views() {
        // The two views here are deliberately indistinguishable in every
        // OrderKey field except the regex signature: same empty WHERE clause,
        // same empty params, same ORDER BY. Toggling the regex off must
        // therefore rebuild rather than keep serving the narrowed match set,
        // and toggling it back on must re-narrow.
        let state = state_with_memory_db(
            "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT);
             INSERT INTO items (name) VALUES ('alpha'), ('beta'), ('gamma');",
        );
        let sorted = QueryRequest {
            table: "items".to_string(),
            offset: 0,
            limit: 10,
            filters: vec![],
            global_filter: String::new(),
            sort_column: Some("name".to_string()),
            sort_asc: true,
        };
        let with_regex = QueryRequest {
            filters: vec![regex_filter("name", "^a")],
            ..sorted.clone()
        };

        let plain = query_table(&state, &sorted).unwrap();
        assert_eq!(plain.total_rows, Some(3));

        let narrowed = query_table(&state, &with_regex).unwrap();
        assert_eq!(narrowed.total_rows, Some(1));
        assert_eq!(narrowed.rows[0][1].as_deref(), Some("alpha"));

        let restored = query_table(&state, &sorted).unwrap();
        assert_eq!(restored.total_rows, Some(3));
        let names: Vec<_> = restored.rows.iter().map(|r| r[1].as_deref()).collect();
        assert_eq!(names, vec![Some("alpha"), Some("beta"), Some("gamma")]);
    }

    #[test]
    fn rowid_index_rebuilds_when_chunk_size_changes() {
        let state = state_with_memory_db("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT);");
        {
            let mut guard = state.conn.lock();
            let conn = guard.as_mut().unwrap();
            let tx = conn.transaction().unwrap();
            for idx in 0..1_500 {
                tx.execute(
                    "INSERT INTO items (name) VALUES (?)",
                    [format!("item-{idx}")],
                )
                .unwrap();
            }
            tx.commit().unwrap();
        }

        let first = QueryRequest {
            table: "items".to_string(),
            offset: 500,
            limit: 500,
            filters: vec![],
            global_filter: String::new(),
            sort_column: None,
            sort_asc: true,
        };
        let second = QueryRequest {
            table: "items".to_string(),
            offset: 1_000,
            limit: 1_000,
            filters: vec![],
            global_filter: String::new(),
            sort_column: None,
            sort_asc: true,
        };

        assert_eq!(
            query_table(&state, &first).unwrap().rows[0][1].as_deref(),
            Some("item-500")
        );
        assert_eq!(
            query_table(&state, &second).unwrap().rows[0][1].as_deref(),
            Some("item-1000")
        );
    }

    #[test]
    fn open_database_clears_rowid_indexes() {
        let dir = TempDir::new().unwrap();
        let first_path = temp_db_with_items(&dir, "first.sqlite", 1_500);
        let second_path = temp_db_with_items(&dir, "second.sqlite", 700);
        let state = DbState::new();

        open_database(&state, first_path.to_str().unwrap()).unwrap();
        let first = QueryRequest {
            table: "items".to_string(),
            offset: 1_000,
            limit: 500,
            filters: vec![],
            global_filter: String::new(),
            sort_column: None,
            sort_asc: true,
        };
        assert_eq!(query_table(&state, &first).unwrap().total_rows, Some(1_500));

        open_database(&state, second_path.to_str().unwrap()).unwrap();
        let second = QueryRequest {
            table: "items".to_string(),
            offset: 0,
            limit: 500,
            filters: vec![],
            global_filter: String::new(),
            sort_column: None,
            sort_asc: true,
        };
        let result = query_table(&state, &second).unwrap();

        assert_eq!(result.total_rows, Some(700));
        assert_eq!(result.rows[0][1].as_deref(), Some("second.sqlite-0"));
    }

    #[test]
    fn sorted_query_pages_in_sort_order_via_cache() {
        let state = state_with_memory_db("CREATE TABLE items (id INTEGER PRIMARY KEY, n INTEGER);");
        {
            let mut guard = state.conn.lock();
            let conn = guard.as_mut().unwrap();
            let tx = conn.transaction().unwrap();
            // Insert in reverse so insertion (rowid) order differs from sort order.
            for n in (0..1_500).rev() {
                tx.execute("INSERT INTO items (n) VALUES (?)", [n]).unwrap();
            }
            tx.commit().unwrap();
        }

        let page = |offset: i64, asc: bool| QueryRequest {
            table: "items".to_string(),
            offset,
            limit: 500,
            filters: vec![],
            global_filter: String::new(),
            sort_column: Some("n".to_string()),
            sort_asc: asc,
        };

        // Ascending: first page starts at 0, second page at 500.
        let first = query_table(&state, &page(0, true)).unwrap();
        assert_eq!(first.total_rows, Some(1_500));
        assert_eq!(first.rows.len(), 500);
        assert_eq!(first.rows[0][1].as_deref(), Some("0"));
        assert_eq!(first.rows[499][1].as_deref(), Some("499"));

        // Scroll to the bottom: last page is served from the same cached order.
        let last = query_table(&state, &page(1_000, true)).unwrap();
        assert_eq!(last.rows.len(), 500);
        assert_eq!(last.rows[0][1].as_deref(), Some("1000"));
        assert_eq!(last.rows[499][1].as_deref(), Some("1499"));

        // Flipping the direction rebuilds the cache and reverses the order.
        let desc = query_table(&state, &page(0, false)).unwrap();
        assert_eq!(desc.rows[0][1].as_deref(), Some("1499"));
        assert_eq!(desc.rows[499][1].as_deref(), Some("1000"));
    }

    #[test]
    fn sorted_query_clamps_offset_past_end() {
        let state = state_with_memory_db(
            "CREATE TABLE items (id INTEGER PRIMARY KEY, n INTEGER);
             INSERT INTO items (n) VALUES (3), (1), (2);",
        );
        let req = QueryRequest {
            table: "items".to_string(),
            offset: 500,
            limit: 500,
            filters: vec![],
            global_filter: String::new(),
            sort_column: Some("n".to_string()),
            sort_asc: true,
        };

        let result = query_table(&state, &req).unwrap();

        assert_eq!(result.total_rows, Some(3));
        assert!(result.rows.is_empty());
    }

    #[test]
    fn sorted_query_falls_back_on_without_rowid_table() {
        // WITHOUT ROWID tables have no rowid, so the sorted-order cache can't
        // address them. The query must fall back to ORDER BY + OFFSET and still
        // return correctly ordered rows (regression: this used to error out).
        let state = state_with_memory_db(
            "CREATE TABLE t (k TEXT PRIMARY KEY, v INTEGER) WITHOUT ROWID;
             INSERT INTO t (k, v) VALUES ('c', 3), ('a', 1), ('b', 2);",
        );
        let req = QueryRequest {
            table: "t".to_string(),
            offset: 0,
            limit: 10,
            filters: vec![],
            global_filter: String::new(),
            sort_column: Some("v".to_string()),
            sort_asc: true,
        };

        let result = query_table(&state, &req).unwrap();

        assert_eq!(result.total_rows, Some(3));
        let ks: Vec<_> = result.rows.iter().map(|r| r[0].as_deref()).collect();
        assert_eq!(ks, vec![Some("a"), Some("b"), Some("c")]);
    }

    #[test]
    fn shadowed_rowid_column_falls_back_to_unshadowed_alias() {
        // A user column literally named "rowid" shadows SQLite's built-in
        // rowid alias - referencing "rowid" in generated SQL would then read
        // this column's (duplicate-valued) data instead of the real rowid.
        // The fix must fall back to "_rowid_" (or "oid") instead, so a
        // filtered + sorted page still returns every distinct row.
        let state = state_with_memory_db(
            "CREATE TABLE t (rowid INTEGER, data TEXT);
             INSERT INTO t (rowid, data) VALUES (7, 'a'), (7, 'b'), (7, 'c'), (7, 'd');",
        );
        let req = QueryRequest {
            table: "t".to_string(),
            offset: 0,
            limit: 10,
            filters: vec![text_filter("data", "a;b;c;d")],
            global_filter: String::new(),
            sort_column: Some("data".to_string()),
            sort_asc: true,
        };

        let result = query_table(&state, &req).unwrap();

        // All four rows must come back distinctly despite identical "rowid"
        // column values - proof the cache keyed off the real (unshadowed)
        // rowid, not the shadowed user column.
        assert_eq!(result.total_rows, Some(4));
        let data: Vec<_> = result.rows.iter().map(|r| r[1].as_deref()).collect();
        assert_eq!(data, vec![Some("a"), Some("b"), Some("c"), Some("d")]);
    }

    #[test]
    fn shadowed_rowid_column_sorted_paging_stays_correct() {
        // Same shadowing scenario as above, but exercising the pure sorted
        // (no filter) fast path through query_with_ordered_rows /
        // fetch_rows_by_rowids.
        let state = state_with_memory_db("CREATE TABLE t (rowid INTEGER, n INTEGER);");
        {
            let mut guard = state.conn.lock();
            let conn = guard.as_mut().unwrap();
            let tx = conn.transaction().unwrap();
            // Every row's user-declared "rowid" column is the same constant,
            // so a rowid-index or dedup keyed off that column would collapse
            // every row down to one.
            for n in 0..50 {
                tx.execute("INSERT INTO t (rowid, n) VALUES (7, ?)", [n])
                    .unwrap();
            }
            tx.commit().unwrap();
        }
        let req = QueryRequest {
            table: "t".to_string(),
            offset: 0,
            limit: 50,
            filters: vec![],
            global_filter: String::new(),
            sort_column: Some("n".to_string()),
            sort_asc: true,
        };

        let result = query_table(&state, &req).unwrap();

        assert_eq!(result.total_rows, Some(50));
        assert_eq!(result.rows.len(), 50);
        let ns: Vec<i64> = result
            .rows
            .iter()
            .map(|r| r[1].as_deref().unwrap().parse::<i64>().unwrap())
            .collect();
        assert_eq!(ns, (0..50).collect::<Vec<i64>>());
    }

    #[test]
    fn query_falls_back_to_offset_when_all_rowid_aliases_are_shadowed() {
        // Pathological but legal: a table can declare columns literally named
        // "rowid", "_rowid_", and "oid" (none of them INTEGER PRIMARY KEY),
        // which shadows every built-in rowid alias while the table still has
        // a real (now unaddressable-by-name) rowid. dblitz must treat this
        // exactly like WITHOUT ROWID: fall back to the OFFSET-based path
        // rather than risk keying a cache off one of the shadowed columns.
        let state = state_with_memory_db(
            "CREATE TABLE t (rowid INTEGER, \"_rowid_\" INTEGER, oid INTEGER, data TEXT);
             INSERT INTO t (rowid, \"_rowid_\", oid, data) VALUES
               (1, 1, 1, 'a'), (1, 1, 1, 'b'), (1, 1, 1, 'c');",
        );
        let req = QueryRequest {
            table: "t".to_string(),
            offset: 0,
            limit: 10,
            filters: vec![],
            global_filter: String::new(),
            sort_column: Some("data".to_string()),
            sort_asc: true,
        };

        let result = query_table(&state, &req).unwrap();

        // Rows must still come back correctly and distinctly, not collapsed
        // by a cache keyed off a shadowed (constant-valued) column.
        assert_eq!(result.rows.len(), 3);
        let data: Vec<_> = result.rows.iter().map(|r| r[3].as_deref()).collect();
        assert_eq!(data, vec![Some("a"), Some("b"), Some("c")]);
    }

    #[test]
    fn ordered_rows_cache_evicts_other_tables_for_sorted_view() {
        // The cache is per-table but the UI only ever browses one table
        // at a time - building a sorted order for table B must evict table
        // A's cached order, not just add to it, or the map grows unbounded
        // over a long session of switching tables.
        let state = state_with_memory_db(
            "CREATE TABLE a (id INTEGER PRIMARY KEY, n INTEGER);
             CREATE TABLE b (id INTEGER PRIMARY KEY, n INTEGER);
             INSERT INTO a (n) VALUES (1), (2);
             INSERT INTO b (n) VALUES (3), (4);",
        );
        let page = |table: &str| QueryRequest {
            table: table.to_string(),
            offset: 0,
            limit: 10,
            filters: vec![],
            global_filter: String::new(),
            sort_column: Some("n".to_string()),
            sort_asc: true,
        };

        query_table(&state, &page("a")).unwrap();
        assert!(state.ordered_rows.lock().contains_key("a"));

        query_table(&state, &page("b")).unwrap();
        let orders = state.ordered_rows.lock();
        assert_eq!(
            orders.len(),
            1,
            "switching tables must evict the old table's order"
        );
        assert!(orders.contains_key("b"));
        assert!(!orders.contains_key("a"));
    }

    #[test]
    fn ordered_rows_cache_evicts_other_tables_for_filtered_view() {
        let state = state_with_memory_db(
            "CREATE TABLE a (id INTEGER PRIMARY KEY, name TEXT);
             CREATE TABLE b (id INTEGER PRIMARY KEY, name TEXT);
             INSERT INTO a (name) VALUES ('keep-a'), ('drop-a');
             INSERT INTO b (name) VALUES ('keep-b'), ('drop-b');",
        );
        let page = |table: &str| QueryRequest {
            table: table.to_string(),
            offset: 0,
            limit: 10,
            filters: vec![text_filter("name", "keep")],
            global_filter: String::new(),
            sort_column: None,
            sort_asc: true,
        };

        query_table(&state, &page("a")).unwrap();
        assert!(state.ordered_rows.lock().contains_key("a"));

        query_table(&state, &page("b")).unwrap();
        let orders = state.ordered_rows.lock();
        assert_eq!(
            orders.len(),
            1,
            "switching tables must evict the old table's order"
        );
        assert!(orders.contains_key("b"));
        assert!(!orders.contains_key("a"));
    }

    #[test]
    fn ordered_rows_cache_rebuilds_across_view_kinds() {
        let state = state_with_memory_db(
            "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT, n INTEGER);
             INSERT INTO items (name, n) VALUES
               ('keep-a', 3), ('drop-b', 1), ('keep-c', 2);",
        );
        let sorted = QueryRequest {
            table: "items".to_string(),
            offset: 0,
            limit: 10,
            filters: vec![],
            global_filter: String::new(),
            sort_column: Some("n".to_string()),
            sort_asc: true,
        };
        let filtered = QueryRequest {
            filters: vec![text_filter("name", "keep")],
            sort_column: None,
            ..sorted.clone()
        };

        let first = query_table(&state, &sorted).unwrap();
        assert_eq!(first.total_rows, Some(3));
        assert!(state
            .ordered_rows
            .lock()
            .get("items")
            .unwrap()
            .key
            .where_clause
            .is_empty());

        let narrowed = query_table(&state, &filtered).unwrap();
        assert_eq!(narrowed.total_rows, Some(2));
        assert!(!state
            .ordered_rows
            .lock()
            .get("items")
            .unwrap()
            .key
            .where_clause
            .is_empty());

        let restored = query_table(&state, &sorted).unwrap();
        assert_eq!(restored.total_rows, Some(3));
        assert_eq!(restored.rows[0][2].as_deref(), Some("1"));
    }

    #[test]
    fn filtered_sorted_query_pages_via_cache() {
        // Mirrors the reported slow scenario: a global filter AND a column
        // filter AND a sort on another column, then scrolling deep. Every chunk
        // must come from one materialized ordered-rowid list, not a re-run
        // WHERE + ORDER BY + OFFSET scan, and the total count must be exact so
        // the frontend skips its separate count_rows scan.
        let state = state_with_memory_db(
            "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT, tag TEXT, n INTEGER);",
        );
        {
            let mut guard = state.conn.lock();
            let conn = guard.as_mut().unwrap();
            let tx = conn.transaction().unwrap();
            // Insert in reverse so rowid order differs from sort order. Even n ->
            // "keep", odd -> "drop"; every row is tagged "SOT" so the global
            // filter matches all rows and only the column filter narrows the set.
            for n in (0..1_500).rev() {
                let name = format!("{}-{}", if n % 2 == 0 { "keep" } else { "drop" }, n);
                tx.execute(
                    "INSERT INTO items (name, tag, n) VALUES (?, 'SOT', ?)",
                    params![name, n],
                )
                .unwrap();
            }
            tx.commit().unwrap();
        }

        // Column index: 0=id, 1=name, 2=tag, 3=n.
        let page = |offset: i64| QueryRequest {
            table: "items".to_string(),
            offset,
            limit: 500,
            filters: vec![text_filter("name", "keep")],
            global_filter: "SOT".to_string(),
            sort_column: Some("n".to_string()),
            sort_asc: true,
        };

        // 750 even values match, sorted ascending. Count is exact and present.
        let first = query_table(&state, &page(0)).unwrap();
        assert_eq!(first.total_rows, Some(750));
        assert_eq!(first.rows.len(), 500);
        assert_eq!(first.rows[0][3].as_deref(), Some("0"));
        assert_eq!(first.rows[499][3].as_deref(), Some("998"));

        // Deep page served from the same cached order — the part that used to lag.
        let deep = query_table(&state, &page(500)).unwrap();
        assert_eq!(deep.total_rows, Some(750));
        assert_eq!(deep.rows.len(), 250);
        assert_eq!(deep.rows[0][3].as_deref(), Some("1000"));
        assert_eq!(deep.rows[249][3].as_deref(), Some("1498"));
    }

    #[test]
    fn filtered_order_rebuilds_when_filter_changes() {
        // Changing the filter signature must rebuild the cache, not serve stale
        // rows from the previous filter's order.
        let state = state_with_memory_db(
            "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT);
             INSERT INTO items (name) VALUES ('apple'), ('apricot'), ('banana'), ('cherry');",
        );
        let req = |needle: &str| QueryRequest {
            table: "items".to_string(),
            offset: 0,
            limit: 10,
            filters: vec![text_filter("name", needle)],
            global_filter: String::new(),
            sort_column: Some("name".to_string()),
            sort_asc: true,
        };

        let ap = query_table(&state, &req("ap")).unwrap();
        assert_eq!(ap.total_rows, Some(2));
        let names: Vec<_> = ap.rows.iter().map(|r| r[1].as_deref()).collect();
        assert_eq!(names, vec![Some("apple"), Some("apricot")]);

        let an = query_table(&state, &req("an")).unwrap();
        assert_eq!(an.total_rows, Some(1));
        assert_eq!(an.rows[0][1].as_deref(), Some("banana"));
    }

    #[test]
    fn filtered_unsorted_query_pages_in_rowid_order() {
        // A filter with no sort still goes through the cached path, paging in
        // stable rowid (insertion) order. Exercises query_with_ordered_rows'
        // `ORDER BY rowid ASC` branch and confirms the exact total is reported
        // (so the frontend skips its separate count_rows scan).
        let state = state_with_memory_db("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT);");
        {
            let mut guard = state.conn.lock();
            let conn = guard.as_mut().unwrap();
            let tx = conn.transaction().unwrap();
            // Even ids "keep", odd "drop". Insertion order == rowid order.
            for i in 0..1_500 {
                let name = format!("{}-{}", if i % 2 == 0 { "keep" } else { "drop" }, i);
                tx.execute("INSERT INTO items (name) VALUES (?)", params![name])
                    .unwrap();
            }
            tx.commit().unwrap();
        }

        let page = |offset: i64| QueryRequest {
            table: "items".to_string(),
            offset,
            limit: 500,
            filters: vec![text_filter("name", "keep")],
            global_filter: String::new(),
            sort_column: None,
            sort_asc: true,
        };

        // 750 even ids match; first page is ids 0,2,..,998 in rowid order.
        let first = query_table(&state, &page(0)).unwrap();
        assert_eq!(first.total_rows, Some(750));
        assert_eq!(first.rows.len(), 500);
        assert_eq!(first.rows[0][0].as_deref(), Some("1"));
        assert_eq!(first.rows[499][0].as_deref(), Some("999"));

        // Deep page from the same cached order: ids 1000,1002,..,1498.
        let deep = query_table(&state, &page(500)).unwrap();
        assert_eq!(deep.rows.len(), 250);
        assert_eq!(deep.rows[0][0].as_deref(), Some("1001"));
        assert_eq!(deep.rows[249][0].as_deref(), Some("1499"));
    }

    #[test]
    fn filtered_query_clamps_offset_past_end() {
        // Offset past the matched-row count returns an empty page, not an error
        // or panic, while still reporting the true total. Mirrors
        // sorted_query_clamps_offset_past_end for the filtered path's own clamp.
        let state = state_with_memory_db(
            "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT);
             INSERT INTO items (name) VALUES ('keep-a'), ('drop-b'), ('keep-c');",
        );
        let req = QueryRequest {
            table: "items".to_string(),
            offset: 500,
            limit: 500,
            filters: vec![text_filter("name", "keep")],
            global_filter: String::new(),
            sort_column: Some("name".to_string()),
            sort_asc: true,
        };

        let result = query_table(&state, &req).unwrap();

        assert_eq!(result.total_rows, Some(2));
        assert!(result.rows.is_empty());
    }

    #[test]
    fn filtered_query_falls_back_on_without_rowid_table() {
        // WITHOUT ROWID tables can't be addressed by the filtered-order cache,
        // so a filtered query must fall back to WHERE + OFFSET and still return
        // correctly filtered, sorted rows.
        let state = state_with_memory_db(
            "CREATE TABLE t (k TEXT PRIMARY KEY, v INTEGER) WITHOUT ROWID;
             INSERT INTO t (k, v) VALUES ('keep-c', 3), ('keep-a', 1), ('drop-b', 2);",
        );
        let req = QueryRequest {
            table: "t".to_string(),
            offset: 0,
            limit: 10,
            filters: vec![text_filter("k", "keep")],
            global_filter: String::new(),
            sort_column: Some("v".to_string()),
            sort_asc: true,
        };

        let result = query_table(&state, &req).unwrap();

        let ks: Vec<_> = result.rows.iter().map(|r| r[0].as_deref()).collect();
        assert_eq!(ks, vec![Some("keep-a"), Some("keep-c")]);
    }

    #[test]
    fn sorted_query_handles_page_larger_than_variable_cap() {
        // A page bigger than SQLITE_MAX_VARIABLE_NUMBER (oldest cap 999) must be
        // batched, not blow up the IN(...) bound-parameter limit.
        let state = state_with_memory_db("CREATE TABLE items (id INTEGER PRIMARY KEY, n INTEGER);");
        {
            let mut guard = state.conn.lock();
            let conn = guard.as_mut().unwrap();
            let tx = conn.transaction().unwrap();
            for n in (0..2_000).rev() {
                tx.execute("INSERT INTO items (n) VALUES (?)", [n]).unwrap();
            }
            tx.commit().unwrap();
        }
        let req = QueryRequest {
            table: "items".to_string(),
            offset: 0,
            limit: 1_500,
            filters: vec![],
            global_filter: String::new(),
            sort_column: Some("n".to_string()),
            sort_asc: true,
        };

        let result = query_table(&state, &req).unwrap();

        assert_eq!(result.rows.len(), 1_500);
        assert_eq!(result.rows[0][1].as_deref(), Some("0"));
        // Crossing the 900-row batch boundary preserves order.
        assert_eq!(result.rows[899][1].as_deref(), Some("899"));
        assert_eq!(result.rows[900][1].as_deref(), Some("900"));
        assert_eq!(result.rows[1_499][1].as_deref(), Some("1499"));
    }

    #[test]
    fn sorted_query_handles_extreme_offset_without_panic() {
        let state = state_with_memory_db(
            "CREATE TABLE items (id INTEGER PRIMARY KEY, n INTEGER);
             INSERT INTO items (n) VALUES (3), (1), (2);",
        );
        let req = QueryRequest {
            table: "items".to_string(),
            offset: i64::MAX,
            limit: 500,
            filters: vec![],
            global_filter: String::new(),
            sort_column: Some("n".to_string()),
            sort_asc: true,
        };

        let result = query_table(&state, &req).unwrap();

        assert_eq!(result.total_rows, Some(3));
        assert!(result.rows.is_empty());
    }

    #[test]
    fn query_table_rejects_zero_limit() {
        let state = state_with_memory_db("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT);");
        let req = QueryRequest {
            table: "items".to_string(),
            offset: 0,
            limit: 0,
            filters: vec![],
            global_filter: String::new(),
            sort_column: None,
            sort_asc: true,
        };

        let err = query_table(&state, &req).unwrap_err();

        assert!(err.contains("limit"));
    }

    #[test]
    fn query_table_rejects_limit_above_ceiling() {
        let state = state_with_memory_db("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT);");
        let req = QueryRequest {
            table: "items".to_string(),
            offset: 0,
            limit: MAX_QUERY_LIMIT + 1,
            filters: vec![],
            global_filter: String::new(),
            sort_column: None,
            sort_asc: true,
        };

        let err = query_table(&state, &req).unwrap_err();

        assert!(err.contains("exceed"), "got: {err}");
    }

    #[test]
    fn query_table_non_boundary_offset_uses_requested_page() {
        let state = state_with_memory_db("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT);");
        {
            let mut guard = state.conn.lock();
            let conn = guard.as_mut().unwrap();
            let tx = conn.transaction().unwrap();
            for idx in 0..1_000 {
                tx.execute(
                    "INSERT INTO items (name) VALUES (?)",
                    [format!("item-{idx}")],
                )
                .unwrap();
            }
            tx.commit().unwrap();
        }
        let req = QueryRequest {
            table: "items".to_string(),
            offset: 250,
            limit: 500,
            filters: vec![],
            global_filter: String::new(),
            sort_column: None,
            sort_asc: true,
        };

        let result = query_table(&state, &req).unwrap();

        assert_eq!(result.rows[0][1].as_deref(), Some("item-250"));
    }

    #[test]
    fn count_rows_rejects_regex_filters() {
        let state = state_with_memory_db(
            "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT);
             INSERT INTO users (name) VALUES ('alice'), ('bravo');",
        );

        let err = count_rows(&state, "users", &[regex_filter("name", "^a")], "").unwrap_err();

        assert!(err.contains("regex"), "got: {err}");
    }

    fn page(table: &str, offset: i64, limit: i64) -> QueryRequest {
        QueryRequest {
            table: table.to_string(),
            offset,
            limit,
            filters: vec![],
            global_filter: String::new(),
            sort_column: None,
            sort_asc: true,
        }
    }

    #[test]
    fn first_chunk_is_served_without_building_the_rowid_index() {
        // Opening a table used to read every rowid in it before showing the
        // first row - 107 ms on 5M rows, 3.6 s at 30M - to compute an index
        // whose only relevant entry, `boundaries[0]`, is the lowest rowid: where
        // an ordered scan starts anyway. Chunk 0 must therefore serve from a
        // plain LIMIT and leave the index unbuilt, and the first chunk that
        // actually seeks must build it.
        let dir = TempDir::new().unwrap();
        let path = temp_db_with_items(&dir, "lazy.sqlite", 1_500);
        let state = DbState::new();
        open_database(&state, path.to_str().unwrap()).unwrap();

        let first = query_table(&state, &page("items", 0, 500)).unwrap();

        assert!(
            state.rowid_indexes.lock().is_empty(),
            "the rowid index must not be built to serve the first chunk"
        );
        assert_eq!(
            first.total_rows,
            Some(1_500),
            "the total must still be right"
        );
        assert_eq!(first.rows.len(), 500);
        assert_eq!(first.rows[0][1].as_deref(), Some("lazy.sqlite-0"));
        assert_eq!(first.rows[499][1].as_deref(), Some("lazy.sqlite-499"));

        // A deep chunk builds the index...
        let deep = query_table(&state, &page("items", 1_000, 500)).unwrap();
        assert!(
            state.rowid_indexes.lock().contains_key("items"),
            "a seeking chunk must build the index it needs"
        );
        assert_eq!(deep.rows[0][1].as_deref(), Some("lazy.sqlite-1000"));

        // ...and chunk 0 served from the index afterwards must be byte-for-byte
        // what the LIMIT path served. This is the equivalence the fast path
        // rests on, so it is asserted rather than assumed.
        let indexed_first = query_table(&state, &page("items", 0, 500)).unwrap();
        assert_eq!(indexed_first.rows, first.rows);
        assert_eq!(indexed_first.total_rows, first.total_rows);
        assert_eq!(indexed_first.columns, first.columns);

        crate::db::close_database(&state);
    }

    #[test]
    fn open_seeds_the_row_count_cache_and_pages_read_it() {
        // The count cache is only correct because the connection is
        // `?immutable=1`. Two halves: `open_database` seeds it from the counts
        // its own table sweep took, and the paging path READS it instead of
        // counting again - which is asserted by poisoning the cache and
        // watching the poisoned value come back, since a page that recounted
        // would report the true 1,500.
        let dir = TempDir::new().unwrap();
        let path = temp_db_with_items(&dir, "counted.sqlite", 1_500);
        let state = DbState::new();
        open_database(&state, path.to_str().unwrap()).unwrap();

        assert_eq!(
            state.table_counts.lock().get("items").copied(),
            Some(1_500),
            "the open-time sweep already counted this table; the count must be kept"
        );

        state.table_counts.lock().insert("items".to_string(), 4_242);
        assert_eq!(
            query_table(&state, &page("items", 0, 10))
                .unwrap()
                .total_rows,
            Some(4_242),
            "chunk 0 must take its total from the cache, not re-count"
        );
        assert_eq!(
            count_rows(&state, "items", &[], "").unwrap(),
            4_242,
            "an unfiltered count_rows must take the cached number too"
        );

        crate::db::close_database(&state);
    }

    #[test]
    fn a_view_pages_without_recounting_every_chunk() {
        // A view has no rowid alias, so every page goes through the OFFSET
        // fallback - which re-ran `COUNT(*)` for each one: 109 ms per scroll
        // chunk on a warm 5M-row table, for a number that cannot change while
        // the file is open. The count is taken once and cached; poisoning it
        // proves the second page did not take it again.
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("view.sqlite");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT);
                 CREATE VIEW v AS SELECT * FROM items;",
            )
            .unwrap();
            let tx = conn.unchecked_transaction().unwrap();
            for idx in 0..600 {
                tx.execute(
                    "INSERT INTO items (name) VALUES (?)",
                    params![format!("v-{idx}")],
                )
                .unwrap();
            }
            tx.commit().unwrap();
        }
        let state = DbState::new();
        open_database(&state, path.to_str().unwrap()).unwrap();

        let first = query_table(&state, &page("v", 0, 500)).unwrap();
        assert_eq!(first.total_rows, Some(600));
        assert_eq!(first.rows.len(), 500);

        state.table_counts.lock().insert("v".to_string(), 4_242);
        let second = query_table(&state, &page("v", 500, 500)).unwrap();
        assert_eq!(
            second.total_rows,
            Some(4_242),
            "the second page must reuse the cached count rather than counting again"
        );
        assert_eq!(second.rows.len(), 100);

        crate::db::close_database(&state);
    }

    #[test]
    fn one_column_pragma_per_query() {
        // `table_columns` used to run twice per scroll chunk: once for the grid's
        // column list and once inside `rowid_alias`. Counted through an
        // authorizer, which is where a PRAGMA becomes observable. (Installing one
        // here replaces the read-only authorizer for this connection only, in
        // this test only.)
        use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};
        use std::sync::Arc;

        let dir = TempDir::new().unwrap();
        let path = temp_db_with_items(&dir, "pragma.sqlite", 20);
        let state = DbState::new();
        open_database(&state, path.to_str().unwrap()).unwrap();

        let pragmas = Arc::new(AtomicUsize::new(0));
        {
            let mut guard = state.conn.lock();
            let conn = guard.as_mut().unwrap();
            let counter = Arc::clone(&pragmas);
            conn.authorizer(Some(
                move |ctx: rusqlite::hooks::AuthContext<'_>| -> rusqlite::hooks::Authorization {
                    if let rusqlite::hooks::AuthAction::Pragma { pragma_name, .. } = ctx.action {
                        if pragma_name.eq_ignore_ascii_case("table_xinfo") {
                            counter.fetch_add(1, AtomicOrdering::Relaxed);
                        }
                    }
                    rusqlite::hooks::Authorization::Allow
                },
            ))
            .unwrap();
        }

        query_table(&state, &page("items", 0, 10)).unwrap();

        assert_eq!(
            pragmas.load(AtomicOrdering::Relaxed),
            1,
            "one query_table must read the column PRAGMA exactly once"
        );

        crate::db::close_database(&state);
    }

    #[test]
    fn regex_filter_matches_the_named_column_when_it_is_not_the_first() {
        // The scan projects only the filtered columns now, so every filter's
        // index has to be rewritten against that projection. Get it wrong and
        // the pattern tests a neighbouring column, which returns a
        // plausible-looking wrong match set rather than an error. The values are
        // chosen so a shift in either direction changes the answer.
        let state = state_with_memory_db(
            "CREATE TABLE t (a TEXT, b TEXT, c TEXT);
             INSERT INTO t VALUES ('target', 'x', 'y'), ('x', 'target', 'y'), ('x', 'y', 'target');",
        );

        for (column, expected_row) in [("a", 0usize), ("b", 1), ("c", 2)] {
            let mut request = page("t", 0, 10);
            request.filters = vec![regex_filter(column, "^target$")];
            let result = query_table(&state, &request).unwrap();
            assert_eq!(
                result.rows.len(),
                1,
                "regex on column {column} must match exactly one row"
            );
            assert_eq!(
                result.rows[0][expected_row].as_deref(),
                Some("target"),
                "regex on column {column} matched the wrong row"
            );
        }
    }

    #[test]
    fn two_regex_filters_apply_to_their_own_columns() {
        // Two filters, and a row that satisfies each one separately but not
        // both, so a projection that collapsed or mis-ordered the columns shows
        // up as a wrong row count.
        let state = state_with_memory_db(
            "CREATE TABLE t (a TEXT, b TEXT);
             INSERT INTO t VALUES ('yes', 'yes'), ('yes', 'no'), ('no', 'yes');",
        );
        let mut request = page("t", 0, 10);
        request.filters = vec![regex_filter("a", "^yes$"), regex_filter("b", "^yes$")];

        let result = query_table(&state, &request).unwrap();

        assert_eq!(result.rows.len(), 1);
        assert_eq!(result.total_rows, Some(1));

        // Two patterns on ONE column: the column is projected once and both
        // patterns must still be tested against it.
        let mut both_on_a = page("t", 0, 10);
        both_on_a.filters = vec![regex_filter("a", "^y"), regex_filter("a", "s$")];
        assert_eq!(query_table(&state, &both_on_a).unwrap().rows.len(), 2);
    }

    #[test]
    fn regex_treats_null_as_the_empty_string() {
        // The grid renders NULL as a blank cell, so `^$` finding nothing was
        // indistinguishable from a broken filter. A NULL now matches the empty
        // string - and, the other half of the same rule, does NOT match a
        // pattern that requires a character.
        let state = state_with_memory_db(
            "CREATE TABLE t (a TEXT, b TEXT);
             INSERT INTO t VALUES (NULL, 'x'), ('', 'y'), ('here', 'z');",
        );

        let mut empties = page("t", 0, 10);
        empties.filters = vec![regex_filter("a", "^$")];
        let result = query_table(&state, &empties).unwrap();
        assert_eq!(
            result.rows.len(),
            2,
            "^$ must find both the NULL cell and the empty string"
        );

        let mut any = page("t", 0, 10);
        any.filters = vec![regex_filter("a", ".")];
        assert_eq!(
            query_table(&state, &any).unwrap().rows.len(),
            1,
            "a NULL must not match a pattern requiring a character"
        );
    }

    #[test]
    fn regex_never_matches_a_blob() {
        // BLOB cells used to be tested against the grid's `[BLOB n bytes]`
        // placeholder, so the pattern `bytes` matched every BLOB row in the
        // table and `\d+` matched by their sizes. Neither is data the user can
        // see, let alone search for.
        let state = state_with_memory_db(
            "CREATE TABLE t (a);
             INSERT INTO t VALUES (x'0102030405'), ('bytes'), (42);",
        );

        for pattern in ["bytes", r"\d+", "BLOB", "."] {
            let mut request = page("t", 0, 10);
            request.filters = vec![regex_filter("a", pattern)];
            let rows = query_table(&state, &request).unwrap().rows;
            assert!(
                rows.iter()
                    .all(|row| row[0].as_deref() != Some("[BLOB 5 bytes]")),
                "pattern {pattern:?} matched a BLOB through its placeholder text"
            );
        }

        // The control: those patterns are not inert - they match the text and
        // numeric rows, so the assertion above is about BLOBs and not about a
        // filter that stopped working.
        let mut text = page("t", 0, 10);
        text.filters = vec![regex_filter("a", "bytes")];
        assert_eq!(query_table(&state, &text).unwrap().rows.len(), 1);
        let mut number = page("t", 0, 10);
        number.filters = vec![regex_filter("a", r"^\d+$")];
        assert_eq!(query_table(&state, &number).unwrap().rows.len(), 1);
    }

    #[test]
    fn regex_on_a_numeric_column_matches_the_text_the_grid_shows() {
        // A REAL is rendered `3.0`, not `3` (see `render_real`), and the regex
        // has to test the same string the user is reading.
        let state = state_with_memory_db(
            "CREATE TABLE t (r REAL, i INTEGER);
             INSERT INTO t VALUES (3.0, 17), (0.5, 18);",
        );

        let mut real = page("t", 0, 10);
        real.filters = vec![regex_filter("r", r"^3\.0$")];
        assert_eq!(query_table(&state, &real).unwrap().rows.len(), 1);

        let mut integer = page("t", 0, 10);
        integer.filters = vec![regex_filter("i", "^17$")];
        assert_eq!(query_table(&state, &integer).unwrap().rows.len(), 1);
    }

    #[test]
    fn regex_on_an_unknown_column_errors_instead_of_showing_every_row() {
        // Reaches the same rule as the filters.rs unit test, but through
        // `query_table`, because the failure it prevents is a UI state: an
        // unfiltered grid under a filter chip that claims a filter.
        let state = state_with_memory_db(
            "CREATE TABLE t (a TEXT);
             INSERT INTO t VALUES ('x'), ('y');",
        );
        let mut request = page("t", 0, 10);
        request.filters = vec![regex_filter("ghost", "^x$")];

        let err = query_table(&state, &request).unwrap_err();

        assert!(err.contains("no such column: ghost"), "got: {err}");
    }

    #[test]
    fn preallocated_bounds_a_crafted_row_count() {
        // The row count driving the pre-size comes from `COUNT(*)` on a file
        // dblitz did not write. Reserving what a crafted header claims would
        // abort the process before a single row is read.
        assert_eq!(preallocated::<i64>(10).capacity(), 10);
        assert_eq!(preallocated::<i64>(0).capacity(), 0);
        assert_eq!(preallocated::<i64>(-5).capacity(), 0);
        assert_eq!(preallocated::<i64>(i64::MAX).capacity(), MAX_PREALLOC);
    }

    #[test]
    fn rowid_index_build_cancels_when_generation_changes() {
        let state = state_with_memory_db("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT);");
        {
            let mut guard = state.conn.lock();
            let conn = guard.as_mut().unwrap();
            let tx = conn.transaction().unwrap();
            for idx in 0..100 {
                tx.execute(
                    "INSERT INTO items (name) VALUES (?)",
                    [format!("item-{idx}")],
                )
                .unwrap();
            }
            tx.commit().unwrap();
        }
        state.query_generation.fetch_add(1, Ordering::Relaxed);
        let guard = state.conn.lock();
        let conn = guard.as_ref().unwrap();

        let result = build_rowid_index(conn, &state, 0, "items", "\"items\"", "rowid", 10);

        assert!(result.is_none());
    }

    #[test]
    fn count_rows_applies_filters() {
        let state = state_with_memory_db(
            "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT, city TEXT);
             INSERT INTO users (name, city) VALUES
               ('alice', 'Berlin'),
               ('bravo', 'Boston'),
               ('carol', 'Berlin');",
        );
        let filters = vec![ColumnFilter {
            column: "city".to_string(),
            value: "Berlin".to_string(),
            is_regex: false,
        }];

        let count = count_rows(&state, "users", &filters, "a").unwrap();

        assert_eq!(count, 2);
    }

    // ---- Generated columns -------------------------------------------------
    //
    // `PRAGMA table_info` omits generated columns; `SELECT *` returns them.
    // Every column list in dblitz therefore comes from `PRAGMA table_xinfo`
    // (`schema::table_columns`). These four tests pin the three distinct ways
    // the `table_info` version was wrong.

    #[test]
    fn generated_columns_are_reported_and_returned() {
        // `table_info` reported only `a` here, so the grid rendered one column
        // for rows that carry four values.
        let state = state_with_memory_db(
            "CREATE TABLE t (a INTEGER, v AS (a * 2), s AS (a * 3) STORED, z TEXT);
             INSERT INTO t (a, z) VALUES (1, 'x'), (2, 'y');",
        );
        let req = QueryRequest {
            table: "t".to_string(),
            offset: 0,
            limit: 10,
            filters: vec![],
            global_filter: String::new(),
            sort_column: None,
            sort_asc: true,
        };

        let result = query_table(&state, &req).unwrap();

        assert_eq!(result.columns, vec!["a", "v", "s", "z"]);
        // One value per reported column, and the generated ones carry their
        // computed values rather than a placeholder.
        assert!(result.rows.iter().all(|row| row.len() == 4));
        assert_eq!(result.rows[0][1].as_deref(), Some("2"));
        assert_eq!(result.rows[0][2].as_deref(), Some("3"));
        assert_eq!(result.rows[1][1].as_deref(), Some("4"));
    }

    #[test]
    fn regex_filter_index_survives_a_preceding_generated_column() {
        // The positional bug: `table_info` yields [a, c] for this table while
        // `SELECT *` yields [a, b, c]. A regex filter on `c` then resolved to
        // index 1 and matched `b`'s values, so this query returned the rows
        // whose *doubled* value matched - here, all of them.
        let state = state_with_memory_db(
            "CREATE TABLE t (a INTEGER, b AS (a * 2), c TEXT);
             INSERT INTO t (a, c) VALUES (1, 'keep'), (2, 'drop'), (3, 'keep');",
        );
        let req = QueryRequest {
            table: "t".to_string(),
            offset: 0,
            limit: 10,
            filters: vec![regex_filter("c", "^keep$")],
            global_filter: String::new(),
            sort_column: None,
            sort_asc: true,
        };

        let result = query_table(&state, &req).unwrap();

        assert_eq!(result.columns, vec!["a", "b", "c"]);
        assert_eq!(result.rows.len(), 2);
        let a: Vec<_> = result.rows.iter().map(|r| r[0].as_deref()).collect();
        assert_eq!(a, vec![Some("1"), Some("3")]);
    }

    #[test]
    fn generated_rowid_column_shadows_the_alias() {
        // The dangerous case, and the one `table_info` could not see at all:
        // `rowid` is a legal generated-column name. `SELECT rowid` then returns
        // `a % 2` - duplicated and non-monotonic - while `_rowid_` still
        // addresses the real key. Picking `rowid` here poisons every cache
        // keyed off it.
        let state = state_with_memory_db(
            "CREATE TABLE t (a INTEGER, rowid AS (a % 2), data TEXT);
             INSERT INTO t (a, data) VALUES (1, 'x'), (2, 'y'), (3, 'z');",
        );
        let guard = state.conn.lock();
        let conn = guard.as_ref().unwrap();

        assert_eq!(rowid_alias(conn, "\"t\""), Some("_rowid_"));
    }

    #[test]
    fn generated_rowid_column_does_not_corrupt_paging() {
        // End to end, file-backed and over more than two chunks, because the
        // sparse rowid index only exists past the first page: page through the
        // whole table and require every row exactly once, in order. Keyed off
        // the duplicate-valued `rowid` generated column instead, the boundary
        // seeks overlap and rows repeat or vanish.
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("generated.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch("CREATE TABLE t (n INTEGER, rowid AS (n % 2), label TEXT);")
                .unwrap();
            let tx = conn.unchecked_transaction().unwrap();
            for n in 0..250i64 {
                tx.execute(
                    "INSERT INTO t (n, label) VALUES (?, ?)",
                    params![n, format!("row-{n}")],
                )
                .unwrap();
            }
            tx.commit().unwrap();
        }
        let state = DbState::new();
        open_database(&state, path.to_str().unwrap()).unwrap();

        let mut seen: Vec<i64> = Vec::new();
        for page in 0..3 {
            let req = QueryRequest {
                table: "t".to_string(),
                offset: page * 100,
                limit: 100,
                filters: vec![],
                global_filter: String::new(),
                sort_column: None,
                sort_asc: true,
            };
            let result = query_table(&state, &req).unwrap();
            assert_eq!(result.columns, vec!["n", "rowid", "label"]);
            for row in result.rows {
                seen.push(row[0].as_deref().unwrap().parse::<i64>().unwrap());
            }
        }

        assert_eq!(seen, (0..250).collect::<Vec<i64>>());
    }
}
