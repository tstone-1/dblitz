//! Browse Data paging for a Parquet file. Three paths, each measured on a
//! 50M-row, 14-column, 3 GB file (DuckDB 1.5.5, M-series Mac):
//!
//! - **Plain view**: `WHERE file_row_number BETWEEN` lets DuckDB skip row
//!   groups by their row-number statistics - 13-22 ms per 500 rows at any
//!   offset, cold or warm. `LIMIT/OFFSET` grew to 82 ms at row 50M.
//! - **Filtered, unsorted**: the matching row numbers are collected once, in
//!   file order, and each chunk is fetched with `IN (...)`. DuckDB skips row
//!   groups using the list's min and max: 17-31 ms per chunk. A view with
//!   more than [`LIST_MAX_ROWS`] matches keeps only its count, and each page
//!   asks for its row numbers with `LIMIT/OFFSET`, so memory stays flat.
//! - **Sorted** (filtered or not), a file too big for the next path: the
//!   view is materialized once, in its own column types, into a DuckDB file in
//!   the cache directory, and paged by `rowid`, rendering each page on the way
//!   out. All 14 columns took 14.7 s, 3.18 GB on disk and 2.7 GB of RAM; a page
//!   then costs ~5 ms. A cached order list was rejected at this size: each
//!   chunk touches nearly every row group, ~500 ms whatever the chunk size.
//! - **Sorted, up to [`ORDER_LIST_MAX_CELLS`]**: the row numbers are collected
//!   once in sort order and each chunk is fetched with `IN (...)`, as for a
//!   filtered view. Sorting costs 20-40 ms on a 700k-row file; copying the
//!   columns into the cache is what the path above pays for, and its cost
//!   grows with the column count: 700k rows x 100 columns took 5.4-7.3 s to
//!   materialize, 2M x 100 took 17 s, and 5M x 100 ran out of memory. The
//!   order list for the same files is built in 30-230 ms and a page costs
//!   25-350 ms (Windows, 32 threads, generated files of short text in runs).
//!
//! Only the active view is kept, as on the SQLite path. Its key is the full
//! WHERE (clause and params) plus the sort, so any change rebuilds.

use duckdb::{params_from_iter, Connection};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::filters::{build_where, Where};
use super::raw::RawDb;
use super::{check_table, quote_ident, render_expr, sql_literal, ParquetSession};
use crate::db::{ColumnFilter, QueryRequest, QueryResult};

/// Rendered cells, row by row, as the grid receives them.
type Rows = Vec<Vec<Option<String>>>;
/// One page of rows and the view's total row count.
type Page = (Rows, i64);

use crate::db::{CANCELLED_QUERY_MESSAGE as CANCELLED, MAX_QUERY_LIMIT};
/// How often a list build checks for cancellation.
const CANCEL_CHECK_EVERY: usize = 65_536;
/// A sorted view of a file with at most this many cells (rows x columns) is
/// paged from an order list instead of a materialized copy. A page of a
/// scattered sort scans the whole file, so its cost grows with the cell count:
/// 73-225 ms at 70M cells, 170 ms at 140M, 350 ms at 200M, ~500 ms at 700M.
pub(crate) const ORDER_LIST_MAX_CELLS: i64 = 200_000_000;
/// And at most this many rows: the list is 8 bytes a row in memory, and a file
/// this long with few columns is cheap to materialize.
const ORDER_LIST_MAX_ROWS: i64 = 20_000_000;
/// The most row numbers any listed view holds in memory: the same 160 MB as
/// the sorted bound above. Without it a filtered view, or a sort after
/// `sort_cache_failed`, listed 8 bytes for every matching row, 4 GB for a
/// filter matching most of 500M rows. A view with more matches keeps only its
/// count, and each page asks DuckDB for its row numbers with `LIMIT/OFFSET`.
pub(crate) const LIST_MAX_ROWS: i64 = ORDER_LIST_MAX_ROWS;

#[derive(Debug, Clone, PartialEq, Eq)]
struct ViewKey {
    filter: Where,
    /// Column name and ascending. `None` for an unsorted view.
    sort: Option<(String, bool)>,
}

enum View {
    /// The view's row numbers in view order: file order unless sorted.
    Listed { key: ViewKey, rows: Vec<i64> },
    /// A view that would be `Listed` but has more than `list_max_rows` rows:
    /// only the count is kept ([`LIST_MAX_ROWS`]).
    Counted { key: ViewKey, count: i64 },
    /// A sorted view materialized into the sort cache.
    Sorted { key: ViewKey, count: i64 },
}

pub(crate) struct Views {
    active: Option<View>,
    sort_cache: PathBuf,
    attached: bool,
}

impl Views {
    pub(crate) fn new(sort_cache: PathBuf) -> Self {
        Views {
            active: None,
            sort_cache,
            attached: false,
        }
    }
}

/// Detaches and deletes the sort cache. Called when the session drops.
pub(crate) fn drop_sort_cache(conn: &Connection, views: &mut Views) {
    views.active = None;
    if views.attached {
        let _ = conn.execute_batch("DETACH sc;");
        views.attached = false;
    }
    remove_cache_file(&views.sort_cache);
}

fn remove_cache_file(path: &Path) {
    let _ = std::fs::remove_file(path);
    let mut wal = path.as_os_str().to_owned();
    wal.push(".wal");
    let _ = std::fs::remove_file(PathBuf::from(wal));
}

pub fn query_table(
    s: &ParquetSession,
    req: &QueryRequest,
    generation: &AtomicU64,
) -> Result<QueryResult, String> {
    query_table_at(s, req, generation, generation.load(Ordering::Relaxed))
}

fn query_table_at(
    s: &ParquetSession,
    req: &QueryRequest,
    generation: &AtomicU64,
    gen: u64,
) -> Result<QueryResult, String> {
    if req.limit <= 0 {
        return Err("Query limit must be greater than zero".to_string());
    }
    if req.limit > MAX_QUERY_LIMIT {
        return Err(format!("Query limit must not exceed {MAX_QUERY_LIMIT}"));
    }
    if req.offset < 0 {
        return Err("Query offset must be zero or greater".to_string());
    }
    check_table(&req.table)?;
    let filter = build_where(&s.columns, &req.filters, &req.global_filter)?;
    // A sort column the table does not have is ignored, as on SQLite.
    let sort = req
        .sort_column
        .as_ref()
        .filter(|c| s.columns.iter().any(|col| &col.name == *c))
        .map(|c| (c.clone(), req.sort_asc));
    let columns: Vec<String> = s.columns.iter().map(|c| c.name.clone()).collect();
    let proj = s
        .columns
        .iter()
        .map(render_expr)
        .collect::<Vec<_>>()
        .join(", ");

    let browse = s.browse.lock();
    if generation.load(Ordering::Relaxed) != gen {
        return Err(CANCELLED.into());
    }
    let conn = browse.conn();
    let (rows, total) = if !s.row_numbers {
        offset_page(
            conn,
            &columns,
            &proj,
            &filter,
            sort.as_ref(),
            req,
            gen,
            generation,
        )?
    } else if sort.is_none() && filter.clause.is_empty() {
        let end = req.offset.saturating_add(req.limit);
        let sql = format!(
            "SELECT {proj} FROM data_rn WHERE file_row_number >= {} AND file_row_number < {end} ORDER BY file_row_number",
            req.offset
        );
        (fetch(conn, &sql, &[], gen, generation)?, s.total_rows)
    } else {
        let key = ViewKey { filter, sort };
        let mut views = s.views.lock();
        let listed = key.sort.is_none()
            || !s.sort_cache_usable
            || pages_from_a_list(s.total_rows, s.columns.len(), s.order_list_max_cells)
            || s.sort_cache_failed.load(Ordering::Relaxed);
        let bound = ListBound {
            file_rows: s.total_rows,
            max_rows: s.list_max_rows,
        };
        if listed {
            listed_page(conn, &mut views, key, bound, &proj, req, gen, generation)?
        } else {
            let cached = sorted_page(
                s,
                &browse,
                &mut views,
                key.clone(),
                &proj,
                req,
                gen,
                generation,
            );
            match cached {
                // A sort the cache cannot hold is paged from an order list
                // instead of failing, and so is every later sort of this
                // session: DuckDB sorts whole rows, and a wide file can run
                // out of memory doing it (10M rows x 100 columns did, after
                // 9-17 s), or the cache file can fail to be written. A build
                // the user stopped stays stopped.
                Err(e) if generation.load(Ordering::Relaxed) == gen && !e.contains("INTERRUPT") => {
                    let page =
                        listed_page(conn, &mut views, key, bound, &proj, req, gen, generation)?;
                    s.sort_cache_failed.store(true, Ordering::Relaxed);
                    page
                }
                page => page?,
            }
        }
    };
    if generation.load(Ordering::Relaxed) != gen {
        return Err(CANCELLED.to_string());
    }
    Ok(QueryResult {
        columns,
        rows,
        total_rows: Some(total),
        offset: req.offset,
    })
}

/// Whether a sorted view of a file this size is paged from an order list.
fn pages_from_a_list(rows: i64, columns: usize, max_cells: i64) -> bool {
    rows <= ORDER_LIST_MAX_ROWS && rows.saturating_mul(columns as i64) <= max_cells
}

pub(crate) fn count_rows(
    s: &ParquetSession,
    table: &str,
    filters: &[ColumnFilter],
    global_filter: &str,
    generation: &AtomicU64,
) -> Result<i64, String> {
    check_table(table)?;
    let gen = generation.load(Ordering::Relaxed);
    let filter = build_where(&s.columns, filters, global_filter)?;
    if filter.clause.is_empty() {
        return Ok(s.total_rows);
    }
    let browse = s.browse.lock();
    if generation.load(Ordering::Relaxed) != gen {
        return Err(CANCELLED.into());
    }
    let conn = browse.conn();
    if !s.row_numbers {
        return count_where(conn, &filter);
    }
    let key = ViewKey { filter, sort: None };
    let mut views = s.views.lock();
    let bound = ListBound {
        file_rows: s.total_rows,
        max_rows: s.list_max_rows,
    };
    ensure_listed(conn, &mut views, key, bound, gen, generation).map(|l| l.count())
}

fn count_where(conn: &Connection, filter: &Where) -> Result<i64, String> {
    conn.query_row(
        &format!("SELECT count(*) FROM data{}", filter.clause),
        params_from_iter(&filter.params),
        |r| r.get(0),
    )
    .map_err(|e| e.to_string())
}

/// `ORDER BY` for a sort, NULLs placed as SQLite places them (first when
/// ascending), with the file order as the tiebreak so pages are stable.
fn order_by(sort: &(String, bool), tiebreak: &str) -> String {
    let (col, asc) = sort;
    let dir = if *asc {
        "ASC NULLS FIRST"
    } else {
        "DESC NULLS LAST"
    };
    format!(" ORDER BY {} {dir}{tiebreak}", quote_ident(col))
}

/// Fallback for a file whose own column is named `file_row_number`.
#[allow(clippy::too_many_arguments)]
fn offset_page(
    conn: &Connection,
    columns: &[String],
    proj: &str,
    filter: &Where,
    sort: Option<&(String, bool)>,
    req: &QueryRequest,
    gen: u64,
    generation: &AtomicU64,
) -> Result<Page, String> {
    // A user column shadows the engine's row identity on this path. Number
    // the input in file order before filtering and sorting so equal keys
    // cannot move between independently evaluated LIMIT/OFFSET pages.
    let (source, order) = if let Some(sort) = sort {
        let mut position = "__dblitz_position".to_string();
        while columns.iter().any(|c| c.eq_ignore_ascii_case(&position)) {
            position.push('_');
        }
        let position = quote_ident(&position);
        (
            format!("(SELECT *, row_number() OVER () AS {position} FROM data) AS numbered"),
            order_by(sort, &format!(", {position}")),
        )
    } else {
        ("data".to_string(), String::new())
    };
    let sql = format!(
        "SELECT {proj} FROM {source}{}{order} LIMIT {} OFFSET {}",
        filter.clause, req.limit, req.offset
    );
    let rows = fetch(conn, &sql, &filter.params, gen, generation)?;
    Ok((rows, count_where(conn, filter)?))
}

/// What decides whether a listed view's row numbers are held in memory.
#[derive(Debug, Clone, Copy)]
struct ListBound {
    /// The file's row count, an upper bound for any view of it.
    file_rows: i64,
    /// [`LIST_MAX_ROWS`], or a test's lower value.
    max_rows: i64,
}

/// Whether a view of at most `rows` rows is held as a row-number list. Asked
/// first of the file's row count, so a file within the bound pays no count
/// query, and only then of the view's own count.
fn lists(rows: i64, max_rows: i64) -> bool {
    rows <= max_rows
}

/// A listed view, as [`ensure_listed`] holds it.
enum Listing<'v> {
    Rows(&'v [i64]),
    Counted(i64),
}

impl Listing<'_> {
    fn count(&self) -> i64 {
        match self {
            Listing::Rows(rows) => rows.len() as i64,
            Listing::Counted(count) => *count,
        }
    }
}

/// `ORDER BY` for a listed view: its sort, or file order.
fn list_order(sort: Option<&(String, bool)>) -> String {
    match sort {
        Some(sort) => order_by(sort, ", file_row_number"),
        None => " ORDER BY file_row_number".to_string(),
    }
}

/// The row numbers `sql` returns, checking for cancellation as it goes.
fn row_numbers(
    conn: &Connection,
    sql: &str,
    params: &[String],
    gen: u64,
    generation: &AtomicU64,
) -> Result<Vec<i64>, String> {
    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
    let mut it = stmt
        .query(params_from_iter(params))
        .map_err(|e| e.to_string())?;
    let mut rows = Vec::new();
    while let Some(r) = it.next().map_err(|e| e.to_string())? {
        rows.push(r.get::<_, i64>(0).map_err(|e| e.to_string())?);
        if rows.len() % CANCEL_CHECK_EVERY == 0 && generation.load(Ordering::Relaxed) != gen {
            return Err(CANCELLED.to_string());
        }
    }
    Ok(rows)
}

fn ensure_listed<'v>(
    conn: &Connection,
    views: &'v mut Views,
    key: ViewKey,
    bound: ListBound,
    gen: u64,
    generation: &AtomicU64,
) -> Result<Listing<'v>, String> {
    let fresh = matches!(
        &views.active,
        Some(View::Listed { key: k, .. } | View::Counted { key: k, .. }) if *k == key
    );
    if !fresh {
        views.active = None;
        let count = if lists(bound.file_rows, bound.max_rows) {
            None
        } else {
            // A cancel interrupts the count; report it as one.
            let count = count_where(conn, &key.filter).map_err(|e| {
                if generation.load(Ordering::Relaxed) != gen {
                    CANCELLED.to_string()
                } else {
                    e
                }
            })?;
            (!lists(count, bound.max_rows)).then_some(count)
        };
        views.active = Some(match count {
            Some(count) => View::Counted { key, count },
            None => {
                let sql = format!(
                    "SELECT file_row_number FROM data_rn{}{}",
                    key.filter.clause,
                    list_order(key.sort.as_ref())
                );
                let rows = row_numbers(conn, &sql, &key.filter.params, gen, generation)?;
                View::Listed { key, rows }
            }
        });
    }
    match &views.active {
        Some(View::Listed { rows, .. }) => Ok(Listing::Rows(rows)),
        Some(View::Counted { count, .. }) => Ok(Listing::Counted(*count)),
        _ => unreachable!("set above"),
    }
}

#[allow(clippy::too_many_arguments)]
fn listed_page(
    conn: &Connection,
    views: &mut Views,
    key: ViewKey,
    bound: ListBound,
    proj: &str,
    req: &QueryRequest,
    gen: u64,
    generation: &AtomicU64,
) -> Result<Page, String> {
    // Built before `key` moves into the view, for a view too big to list.
    let page_sql = format!(
        "SELECT file_row_number FROM data_rn{}{} LIMIT {} OFFSET {}",
        key.filter.clause,
        list_order(key.sort.as_ref()),
        req.limit,
        req.offset
    );
    let params = key.filter.params.clone();
    let (chunk, total) = match ensure_listed(conn, views, key, bound, gen, generation)? {
        Listing::Rows(all) => {
            let start = (req.offset as usize).min(all.len());
            let end = start.saturating_add(req.limit as usize).min(all.len());
            (all[start..end].to_vec(), all.len() as i64)
        }
        // Only the page's row numbers are asked for, not its cells: DuckDB's
        // top-N then holds two columns per row up to the offset, not whole
        // rows, and the cells come from the same `IN (...)` fetch as a list.
        Listing::Counted(count) => (
            row_numbers(conn, &page_sql, &params, gen, generation)?,
            count,
        ),
    };
    let chunk = &chunk[..];
    if chunk.is_empty() {
        return Ok((Vec::new(), total));
    }
    // Integer literals: the list is ours, and binding thousands of
    // parameters is slower than parsing them.
    let list = chunk
        .iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "SELECT {proj}, CAST(file_row_number AS VARCHAR) FROM data_rn WHERE file_row_number IN ({list})"
    );
    // The scan returns the rows in file order; the view's order is the list's.
    let place: HashMap<i64, usize> = chunk.iter().enumerate().map(|(i, n)| (*n, i)).collect();
    let mut placed = Vec::with_capacity(chunk.len());
    for mut row in fetch(conn, &sql, &[], gen, generation)? {
        let at = row
            .pop()
            .flatten()
            .and_then(|n| n.parse::<i64>().ok())
            .and_then(|n| place.get(&n).copied())
            .ok_or("the page query returned a row that was not asked for")?;
        placed.push((at, row));
    }
    placed.sort_unstable_by_key(|(at, _)| *at);
    Ok((placed.into_iter().map(|(_, row)| row).collect(), total))
}

#[allow(clippy::too_many_arguments)]
fn sorted_page(
    s: &ParquetSession,
    browse: &RawDb,
    views: &mut Views,
    key: ViewKey,
    proj: &str,
    req: &QueryRequest,
    gen: u64,
    generation: &AtomicU64,
) -> Result<Page, String> {
    let conn = browse.conn();
    let fresh = matches!(&views.active, Some(View::Sorted { key: k, .. }) if *k == key);
    if !fresh {
        views.active = None;
        if !views.attached {
            if let Some(dir) = views.sort_cache.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            remove_cache_file(&views.sort_cache);
            conn.execute_batch(&format!(
                "ATTACH {} AS sc;",
                sql_literal(&views.sort_cache.to_string_lossy())
            ))
            .map_err(|e| format!("could not create the sort cache: {e}"))?;
            views.attached = true;
        }
        let sort = key.sort.as_ref().expect("sorted view");
        // The cache holds the columns in their own types and each page renders
        // its 500 rows on the way out. Caching the rendered text instead took
        // 34.5 s for a 50M-row, 14-column sort against 14.7 s this way.
        let names = s
            .columns
            .iter()
            .map(|c| quote_ident(&c.name))
            .collect::<Vec<_>>()
            .join(", ");
        conn.execute_batch("DROP TABLE IF EXISTS sc.v;")
            .map_err(|e| e.to_string())?;
        let create = format!(
            "CREATE TABLE sc.v AS SELECT {names} FROM data_rn{}{}",
            key.filter.clause,
            order_by(sort, ", file_row_number")
        );
        // Built on the side connection, which is the one `view_progress` can
        // ask DuckDB about while this runs. The filter's params are values the
        // user typed, so they are bound, never spliced.
        if generation.load(Ordering::Relaxed) != gen {
            return Err(CANCELLED.into());
        }
        s.building.store(true, Ordering::Release);
        let built = browse.execute_side(&create, &key.filter.params);
        s.building.store(false, Ordering::Release);
        if let Err(e) = built {
            let _ = conn.execute_batch("DROP TABLE IF EXISTS sc.v; CHECKPOINT sc;");
            return Err(if generation.load(Ordering::Relaxed) != gen {
                CANCELLED.to_string()
            } else {
                e
            });
        }
        let count: i64 = conn
            .query_row("SELECT count(*) FROM sc.v", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        views.active = Some(View::Sorted { key, count });
    }
    let Some(View::Sorted { count, .. }) = &views.active else {
        unreachable!("set above")
    };
    let end = req.offset.saturating_add(req.limit);
    let sql = format!(
        "SELECT {proj} FROM sc.v WHERE rowid >= {} AND rowid < {end} ORDER BY rowid",
        req.offset
    );
    Ok((fetch(conn, &sql, &[], gen, generation)?, *count))
}

/// Runs a query whose every column is already rendered to VARCHAR.
fn fetch(
    conn: &Connection,
    sql: &str,
    params: &[String],
    gen: u64,
    generation: &AtomicU64,
) -> Result<Rows, String> {
    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
    let mut it = stmt
        .query(params_from_iter(params))
        .map_err(|e| e.to_string())?;
    let n = it.as_ref().map(|s| s.column_count()).unwrap_or(0);
    let mut out = Vec::new();
    while let Some(r) = it.next().map_err(|e| e.to_string())? {
        let mut row = Vec::with_capacity(n);
        for i in 0..n {
            row.push(r.get::<_, Option<String>>(i).map_err(|e| e.to_string())?);
        }
        out.push(row);
        if out.len() % 4096 == 0 && generation.load(Ordering::Relaxed) != gen {
            return Err(CANCELLED.to_string());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, scratch_dir, Fixture};
    use super::*;

    fn req(offset: i64, limit: i64) -> QueryRequest {
        QueryRequest {
            table: "data".into(),
            offset,
            limit,
            filters: vec![],
            global_filter: String::new(),
            sort_column: None,
            sort_asc: true,
        }
    }

    fn filter(column: &str, value: &str, is_regex: bool) -> ColumnFilter {
        ColumnFilter {
            column: column.into(),
            value: value.into(),
            is_regex,
        }
    }

    fn session(rows: u64) -> Fixture<ParquetSession> {
        let dir = scratch_dir("query");
        let value = ParquetSession::open(fixture(dir.path(), rows).to_str().unwrap()).unwrap();
        Fixture { value, dir }
    }

    /// A session that materializes every sorted view, as a file above
    /// `ORDER_LIST_MAX_CELLS` does.
    fn materializing(rows: u64) -> Fixture<ParquetSession> {
        let mut s = session(rows);
        s.order_list_max_cells = 0;
        s
    }

    fn sorted_into_the_cache(s: &ParquetSession) -> bool {
        matches!(s.views.lock().active, Some(View::Sorted { .. }))
    }

    fn ids(r: &QueryResult) -> Vec<i64> {
        r.rows
            .iter()
            .map(|row| row[0].as_ref().unwrap().parse().unwrap())
            .collect()
    }

    #[test]
    fn cancelled_waiter_does_not_prepare_a_sort_cache() {
        let s = materializing(100);
        let generation = AtomicU64::new(1);
        let mut request = req(0, 10);
        request.sort_column = Some("id".into());
        assert_eq!(
            query_table_at(&s, &request, &generation, 0).unwrap_err(),
            CANCELLED
        );
        assert!(!s.views.lock().attached);
        query_table(&s, &request, &generation).unwrap();
        assert!(sorted_into_the_cache(&s));
    }

    #[test]
    fn a_plain_page_at_any_offset_is_the_right_rows() {
        let s = session(2500);
        let g = AtomicU64::new(0);
        for offset in [0, 999, 1000, 2400] {
            let r = query_table(&s, &req(offset, 100), &g).unwrap();
            assert_eq!(
                ids(&r),
                (offset..(offset + 100).min(2500)).collect::<Vec<_>>()
            );
            assert_eq!(r.total_rows, Some(2500));
        }
        assert!(query_table(&s, &req(2500, 10), &g).unwrap().rows.is_empty());
    }

    #[test]
    fn cells_render_as_duckdb_casts_them() {
        let s = session(10);
        let r = query_table(&s, &req(0, 10), &AtomicU64::new(0)).unwrap();
        assert_eq!(r.columns, ["id", "name", "val", "cat", "b", "tags"]);
        // Row 0: val is NULL (0 % 7 == 0). Row 3: val 1.5, tags [0, 3].
        assert_eq!(r.rows[0][2], None);
        let row3: Vec<_> = r.rows[3]
            .iter()
            .map(|c| c.clone().unwrap_or_default())
            .collect();
        assert_eq!(row3, ["3", "n3", "1.5", "a", "[BLOB 3 bytes]", "[0, 3]"]);
    }

    #[test]
    fn a_filtered_view_pages_through_exactly_its_matches() {
        let s = session(2500);
        let g = AtomicU64::new(0);
        let mut q = req(0, 50);
        q.filters = vec![filter("cat", "=b", false)];
        let expected: Vec<i64> = (0..2500).filter(|i| i % 3 == 1).collect();
        let mut got = Vec::new();
        let mut offset = 0;
        loop {
            q.offset = offset;
            let r = query_table(&s, &q, &g).unwrap();
            assert_eq!(r.total_rows, Some(expected.len() as i64));
            if r.rows.is_empty() {
                break;
            }
            got.extend(ids(&r));
            offset += 50;
        }
        assert_eq!(got, expected);
        assert_eq!(
            count_rows(&s, "data", &q.filters, "", &g).unwrap(),
            expected.len() as i64
        );
    }

    #[test]
    fn a_regex_matches_rendered_text_with_null_as_empty() {
        let s = session(30);
        let g = AtomicU64::new(0);
        let mut q = req(0, 100);
        // `^$` matches exactly the NULL vals: rows 0, 7, 14, 21, 28.
        q.filters = vec![filter("val", "^$", true)];
        assert_eq!(ids(&query_table(&s, &q, &g).unwrap()), [0, 7, 14, 21, 28]);
        // `\.5$` matches the rendered text "0.5", "1.5", ... of odd ids.
        q.filters = vec![filter("val", r"\.5$", true)];
        let r = query_table(&s, &q, &g).unwrap();
        assert!(ids(&r).iter().all(|i| i % 2 == 1 && i % 7 != 0));
        // A BLOB never matches, whatever the pattern.
        q.filters = vec![filter("b", ".*", true)];
        assert!(query_table(&s, &q, &g).unwrap().rows.is_empty());
    }

    #[test]
    fn changing_the_filter_rebuilds_the_view() {
        let s = session(100);
        let g = AtomicU64::new(0);
        let mut q = req(0, 100);
        q.filters = vec![filter("cat", "=a", false)];
        let a = query_table(&s, &q, &g).unwrap().total_rows;
        q.filters = vec![filter("cat", "=b", false)];
        let b = query_table(&s, &q, &g).unwrap();
        assert_eq!((a, b.total_rows), (Some(34), Some(33)));
        assert!(ids(&b).iter().all(|i| i % 3 == 1));
    }

    #[test]
    fn a_sorted_view_pages_in_sort_order_with_nulls_first() {
        for s in [session(2500), materializing(2500)] {
            sorted_view_pages_in_sort_order(&s);
        }
    }

    fn sorted_view_pages_in_sort_order(s: &ParquetSession) {
        let g = AtomicU64::new(0);
        let mut q = req(0, 700);
        q.sort_column = Some("val".into());
        q.sort_asc = true;
        let mut got: Vec<Option<f64>> = Vec::new();
        for offset in (0..2500).step_by(700) {
            q.offset = offset;
            let r = query_table(s, &q, &g).unwrap();
            assert_eq!(r.total_rows, Some(2500));
            got.extend(
                r.rows
                    .iter()
                    .map(|row| row[2].as_ref().map(|v| v.parse().unwrap())),
            );
        }
        assert_eq!(got.len(), 2500);
        let nulls = got.iter().take_while(|v| v.is_none()).count();
        assert_eq!(nulls, (0..2500).filter(|i| i % 7 == 0).count());
        let vals: Vec<f64> = got[nulls..].iter().map(|v| v.unwrap()).collect();
        assert!(vals.windows(2).all(|w| w[0] <= w[1]), "not sorted");
        // Descending puts the largest first and the NULLs last. The largest
        // is row 2498 (2499 = 7 * 357 is a NULL row).
        q.sort_asc = false;
        q.offset = 0;
        let r = query_table(s, &q, &g).unwrap();
        assert_eq!(r.rows[0][2].as_deref(), Some("1249.0"));
        q.offset = 2499;
        let r = query_table(s, &q, &g).unwrap();
        assert_eq!(r.rows[0][2], None);
    }

    #[test]
    fn a_sort_is_by_value_not_by_rendered_text() {
        // As text, "10" < "9". Both paths must order by the column's type.
        for s in [session(20), materializing(20)] {
            let g = AtomicU64::new(0);
            let mut q = req(0, 20);
            q.sort_column = Some("id".into());
            assert_eq!(
                ids(&query_table(&s, &q, &g).unwrap()),
                (0..20).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn a_sorted_and_filtered_view_holds_only_the_matches() {
        for s in [session(300), materializing(300)] {
            let g = AtomicU64::new(0);
            let mut q = req(0, 300);
            q.filters = vec![filter("cat", "=c", false)];
            q.sort_column = Some("id".into());
            q.sort_asc = false;
            let r = query_table(&s, &q, &g).unwrap();
            let expected: Vec<i64> = (0..300).rev().filter(|i| i % 3 == 2).collect();
            assert_eq!(ids(&r), expected);
            assert_eq!(r.total_rows, Some(expected.len() as i64));
        }
    }

    #[test]
    fn the_cell_count_decides_how_a_sorted_view_is_paged() {
        // 100 rows x 6 columns = 600 cells.
        let mut q = req(0, 10);
        q.sort_column = Some("val".into());
        for (max_cells, cached) in [(600, false), (599, true)] {
            let mut s = session(100);
            s.order_list_max_cells = max_cells;
            query_table(&s, &q, &AtomicU64::new(0)).unwrap();
            assert_eq!(sorted_into_the_cache(&s), cached, "limit {max_cells}");
            let cache = s.views.lock().sort_cache.clone();
            assert_eq!(cache.exists(), cached, "limit {max_cells}");
        }
        // A real session uses the constant, far above this fixture.
        let s = session(100);
        assert_eq!(s.order_list_max_cells, ORDER_LIST_MAX_CELLS);
        query_table(&s, &q, &AtomicU64::new(0)).unwrap();
        assert!(!sorted_into_the_cache(&s));
    }

    #[test]
    fn a_sort_the_cache_cannot_hold_is_paged_from_a_list() {
        let s = materializing(300);
        // The cache file's directory cannot be created: its parent is a file.
        let cache_dir = scratch_dir("blocked");
        let blocker = cache_dir.path().join("a-file");
        std::fs::write(&blocker, b"").unwrap();
        s.views.lock().sort_cache = blocker.join("sub").join("cache.duckdb");
        let g = AtomicU64::new(0);
        let mut q = req(0, 300);
        q.sort_column = Some("id".into());
        q.sort_asc = false;
        let r = query_table(&s, &q, &g).unwrap();
        assert_eq!(ids(&r), (0..300).rev().collect::<Vec<_>>());
        assert!(!sorted_into_the_cache(&s));
        // Later sorts do not try the cache again.
        assert!(s.sort_cache_failed.load(Ordering::Relaxed));
        s.views.lock().sort_cache = cache_dir.path().join("cache.duckdb");
        q.sort_asc = true;
        assert_eq!(ids(&query_table(&s, &q, &g).unwrap())[0], 0);
        assert!(!sorted_into_the_cache(&s));
    }

    #[test]
    fn a_long_file_is_materialized_however_few_cells_it_has() {
        let max = ORDER_LIST_MAX_CELLS;
        assert!(pages_from_a_list(ORDER_LIST_MAX_ROWS, 1, max));
        assert!(!pages_from_a_list(ORDER_LIST_MAX_ROWS + 1, 1, max));
        // The widest file measured, 2M x 100, is on the list path.
        assert!(pages_from_a_list(2_000_000, 100, max));
        assert!(!pages_from_a_list(2_000_001, 100, max));
    }

    #[test]
    fn a_view_is_listed_only_within_the_row_bound() {
        assert!(lists(LIST_MAX_ROWS, LIST_MAX_ROWS));
        assert!(!lists(LIST_MAX_ROWS + 1, LIST_MAX_ROWS));
        assert!(lists(0, 0), "an empty view is always a list");
        // The listed bound is the sorted one, 160 MB of row numbers.
        assert_eq!(LIST_MAX_ROWS, ORDER_LIST_MAX_ROWS);
        assert_eq!(session(10).list_max_rows, LIST_MAX_ROWS);
    }

    fn listed_kind(s: &ParquetSession) -> &'static str {
        match s.views.lock().active {
            Some(View::Listed { .. }) => "listed",
            Some(View::Counted { .. }) => "counted",
            Some(View::Sorted { .. }) => "sorted",
            None => "none",
        }
    }

    /// Every page of `q`, `step` rows at a time, as ids; checks the total.
    fn all_pages(s: &ParquetSession, q: &mut QueryRequest, step: i64, total: usize) -> Vec<i64> {
        let g = AtomicU64::new(0);
        let mut got = Vec::new();
        q.limit = step;
        q.offset = 0;
        loop {
            let r = query_table(s, q, &g).unwrap();
            assert_eq!(r.total_rows, Some(total as i64), "offset {}", q.offset);
            if r.rows.is_empty() {
                break;
            }
            got.extend(ids(&r));
            q.offset += step;
        }
        got
    }

    #[test]
    fn a_view_with_more_matches_than_a_list_may_hold_pages_by_offset() {
        let mut s = session(2500);
        s.list_max_rows = 100;
        let mut q = req(0, 1);
        q.filters = vec![filter("cat", "=b", false)];
        let expected: Vec<i64> = (0..2500).filter(|i| i % 3 == 1).collect();
        assert_eq!(all_pages(&s, &mut q, 300, expected.len()), expected);
        assert_eq!(listed_kind(&s), "counted", "833 matches must not be listed");
        let g = AtomicU64::new(0);
        assert_eq!(
            count_rows(&s, "data", &q.filters, "", &g).unwrap(),
            expected.len() as i64
        );
        // A sort after a failed cache build takes the same bounded path.
        s.sort_cache_failed.store(true, Ordering::Relaxed);
        s.order_list_max_cells = 0;
        q.sort_column = Some("id".into());
        q.sort_asc = false;
        let reversed: Vec<i64> = expected.iter().rev().copied().collect();
        assert_eq!(all_pages(&s, &mut q, 300, expected.len()), reversed);
        assert_eq!(listed_kind(&s), "counted");
        // A view within the bound is still listed, even in a file above it.
        let mut q = req(0, 1);
        q.filters = vec![filter("id", "<50", false)];
        assert_eq!(all_pages(&s, &mut q, 30, 50), (0..50).collect::<Vec<_>>());
        assert_eq!(listed_kind(&s), "listed");
    }

    #[test]
    fn a_parquet_file_with_a_rowid_column_sorts_correctly_through_the_cache() {
        // In the sort cache the file's `rowid` hides the table's own, which
        // the cache's pages are cut by: positions 0 to 2 came back as every
        // row whose column value was below 3.
        let root = scratch_dir("rowid-parquet");
        let dir = root.path();
        let path = dir.join("rowid.parquet");
        Connection::open_in_memory()
            .unwrap()
            .execute_batch(&format!(
                "COPY (SELECT (i * 7) % 5 AS rowid, i AS id FROM range(300) t(i)) TO {} (FORMAT parquet)",
                sql_literal(path.to_str().unwrap())
            ))
            .unwrap();
        let mut s = ParquetSession::open(path.to_str().unwrap()).unwrap();
        s.order_list_max_cells = 0;
        assert!(s.row_numbers, "a Parquet file keeps its row numbers");
        let g = AtomicU64::new(0);
        let mut got = Vec::new();
        for offset in (0..300).step_by(40) {
            let mut q = req(offset, 40);
            q.sort_column = Some("id".into());
            q.sort_asc = false;
            let r = query_table(&s, &q, &g).unwrap();
            assert_eq!(r.total_rows, Some(300));
            got.extend(
                r.rows
                    .iter()
                    .map(|row| row[1].as_ref().unwrap().parse::<i64>().unwrap()),
            );
        }
        assert_eq!(got, (0..300).rev().collect::<Vec<_>>());
        assert!(!sorted_into_the_cache(&s));
    }

    #[test]
    fn a_page_of_an_order_list_keeps_the_sort_order_within_the_page() {
        // `cat` descending: every c row, then b, then a, each in file order.
        // The scan returns file order, so an unplaced page would start 0, 1, 2.
        let s = session(30);
        let mut q = req(5, 10);
        q.sort_column = Some("cat".into());
        q.sort_asc = false;
        let r = query_table(&s, &q, &AtomicU64::new(0)).unwrap();
        assert!(!sorted_into_the_cache(&s), "precondition: the list path");
        let expected: Vec<i64> = (0..30)
            .filter(|i| i % 3 == 2)
            .chain((0..30).filter(|i| i % 3 == 1))
            .skip(5)
            .take(10)
            .collect();
        assert_eq!(ids(&r), expected);
        assert_eq!(r.rows[0].len(), 6, "the row number is not a cell");
    }

    #[test]
    fn the_sort_cache_is_deleted_when_the_session_ends() {
        let s = materializing(100);
        let mut q = req(0, 10);
        q.sort_column = Some("val".into());
        query_table(&s, &q, &AtomicU64::new(0)).unwrap();
        let cache = s.views.lock().sort_cache.clone();
        assert!(cache.exists(), "precondition: sorting created {cache:?}");
        drop(s);
        assert!(!cache.exists(), "the sort cache outlived its session");
    }

    #[test]
    fn a_comparison_operand_that_does_not_fit_the_column_is_an_error() {
        let s = session(10);
        let mut q = req(0, 10);
        q.filters = vec![filter("id", ">abc", false)];
        assert!(query_table(&s, &q, &AtomicU64::new(0)).is_err());
    }

    #[test]
    fn an_invalid_filter_does_not_disable_later_materialized_sorts() {
        let s = materializing(100);
        let g = AtomicU64::new(0);
        let mut q = req(0, 10);
        q.sort_column = Some("id".into());
        q.filters = vec![filter("id", ">abc", false)];
        assert!(query_table(&s, &q, &g).is_err());
        q.filters = vec![filter("id", ">40", false)];
        query_table(&s, &q, &g).unwrap();
        assert!(sorted_into_the_cache(&s));
    }

    #[test]
    fn dropping_a_session_removes_its_fixture() {
        let session = session(10);
        let path = session.dir.path().join("fixture.parquet");
        assert!(path.is_file());
        drop(session);
        assert!(!path.exists());
    }

    type SortWorker = std::thread::JoinHandle<Result<QueryResult, String>>;

    /// A sort over enough rows that its build takes a visible while, run on
    /// another thread; returns the session and the join handle.
    fn start_big_sort(rows: u64) -> (std::sync::Arc<Fixture<ParquetSession>>, SortWorker) {
        let mut s = session(rows);
        // Only a materialized sort has a build long enough to report on.
        s.order_list_max_cells = 0;
        let s = std::sync::Arc::new(s);
        let worker_session = s.clone();
        let handle = std::thread::spawn(move || {
            let mut q = req(0, 100);
            q.sort_column = Some("name".into());
            query_table(&worker_session, &q, &AtomicU64::new(0))
        });
        (s, handle)
    }

    /// Polls `view_progress` until it reports, or the build ends first.
    fn first_progress(s: &ParquetSession, handle: &SortWorker) -> Option<f64> {
        while !handle.is_finished() {
            if let Some(p) = s.view_progress() {
                return Some(p);
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        None
    }

    #[test]
    fn a_sort_build_reports_progress_and_nothing_else_does() {
        let idle = session(10);
        assert_eq!(
            idle.view_progress(),
            None,
            "an idle session reports nothing"
        );
        let (s, handle) = start_big_sort(3_000_000);
        let seen = first_progress(&s, &handle);
        let r = handle.join().unwrap().unwrap();
        assert_eq!(r.total_rows, Some(3_000_000));
        let p = seen.expect("a 3M-row sort build must report progress while it runs");
        assert!((0.0..=100.0).contains(&p), "progress {p} out of range");
        assert_eq!(
            s.view_progress(),
            None,
            "no progress once the build is done"
        );
        // A page served from the finished cache reports nothing either.
        let mut q = req(1000, 100);
        q.sort_column = Some("name".into());
        query_table(&s, &q, &AtomicU64::new(0)).unwrap();
        assert_eq!(s.view_progress(), None);
    }

    #[test]
    fn interrupting_stops_a_sort_build() {
        let (s, handle) = start_big_sort(3_000_000);
        assert!(
            first_progress(&s, &handle).is_some(),
            "precondition: the build was still running"
        );
        // No generation bump: with one, `query_table` reports "cancelled"
        // after a build that ran to completion, so only a build that really
        // stopped can fail here.
        s.interrupt();
        let err = handle.join().unwrap().unwrap_err();
        assert!(
            err.contains("INTERRUPT"),
            "the build was not stopped: {err}"
        );
        assert_eq!(s.view_progress(), None);
    }

    #[test]
    fn an_unknown_table_is_refused() {
        let s = session(10);
        let mut q = req(0, 10);
        q.table = "other".into();
        assert_eq!(
            query_table(&s, &q, &AtomicU64::new(0)).unwrap_err(),
            "no such table: other"
        );
    }

    /// A CSV with `rows` lines in a deliberately non-sorted order of `price`,
    /// so a sorted view differs from file order.
    fn csv_session(rows: u64, header: &str) -> Fixture<ParquetSession> {
        let dir = scratch_dir("query_csv");
        let path = dir.path().join("rows.csv");
        let mut text = format!("{header}\n");
        for i in 0..rows {
            text.push_str(&format!("{i},item {i},{}\n", (i * 7919) % 1000));
        }
        std::fs::write(&path, text).unwrap();
        let value = ParquetSession::open(path.to_str().unwrap()).unwrap();
        Fixture { value, dir }
    }

    fn price_req(offset: i64, limit: i64) -> QueryRequest {
        QueryRequest {
            sort_column: Some("price".into()),
            sort_asc: false,
            ..req(offset, limit)
        }
    }

    #[test]
    fn a_csv_pages_in_file_order_through_the_row_number_path() {
        let s = csv_session(2500, "id,name,price");
        assert!(s.row_numbers, "a loaded CSV must page by rowid, not OFFSET");
        let g = AtomicU64::new(0);
        for offset in [0, 999, 2400] {
            let r = query_table(&s, &req(offset, 100), &g).unwrap();
            assert_eq!(
                ids(&r),
                (offset..(offset + 100).min(2500)).collect::<Vec<_>>()
            );
            assert_eq!(r.total_rows, Some(2500));
        }
    }

    #[test]
    fn a_sorted_csv_view_agrees_with_both_sort_paths() {
        // The expected order: price descending, ties in file order.
        let mut expected: Vec<(i64, i64)> = (0..2500).map(|i| (i, (i * 7919) % 1000)).collect();
        expected.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let want: Vec<i64> = expected.iter().skip(1200).take(50).map(|e| e.0).collect();
        let g = AtomicU64::new(0);

        let listed = csv_session(2500, "id,name,price");
        assert_eq!(
            ids(&query_table(&listed, &price_req(1200, 50), &g).unwrap()),
            want
        );

        let mut cached = csv_session(2500, "id,name,price");
        cached.order_list_max_cells = 0;
        assert_eq!(
            ids(&query_table(&cached, &price_req(1200, 50), &g).unwrap()),
            want
        );
        assert!(
            sorted_into_the_cache(&cached),
            "the sort cache path was not taken"
        );
    }

    /// A column named `rowid` hides the table's own `rowid`, so `data_rn`
    /// would number rows by the file's values. Such a file pages by OFFSET.
    #[test]
    fn a_csv_with_its_own_rowid_column_pages_without_row_numbers() {
        let s = csv_session(300, "rowid,name,price");
        assert!(!s.row_numbers);
        let r = query_table(&s, &req(250, 10), &AtomicU64::new(0)).unwrap();
        assert_eq!(ids(&r), (250..260).collect::<Vec<_>>());
    }

    #[test]
    fn pages_with_shadowed_rowid_keep_equal_keys_in_file_order() {
        let root = scratch_dir("offset_ties");
        let dir = root.path();
        let file = dir.join("ties.csv");
        let mut csv = String::from("rowid,k,__dblitz_position\n");
        for id in 0..2500 {
            csv.push_str(&format!("{id},{},0\n", id % 3));
        }
        std::fs::write(&file, csv).unwrap();
        let s = ParquetSession::open(file.to_str().unwrap()).unwrap();
        for asc in [true, false] {
            let mut expected: Vec<i64> = (0..2500).collect();
            expected.sort_by_key(|id| if asc { id % 3 } else { -(id % 3) });
            let mut got = Vec::new();
            for offset in (0..2500).step_by(500) {
                let mut page = req(offset, 500);
                page.sort_column = Some("k".into());
                page.sort_asc = asc;
                got.extend(ids(&query_table(&s, &page, &AtomicU64::new(0)).unwrap()));
            }
            assert_eq!(got, expected);
        }
    }

    #[test]
    fn a_json_array_and_ndjson_both_page_in_file_order() {
        let root = scratch_dir("query_json");
        let dir = root.path();
        let array = dir.join("rows.json");
        let lines = dir.join("rows.ndjson");
        let items: Vec<String> = (0..1500)
            .map(|i| format!(r#"{{"id": {i}, "tag": {{"k": "v{i}"}}}}"#))
            .collect();
        std::fs::write(&array, format!("[{}]", items.join(",\n"))).unwrap();
        std::fs::write(&lines, items.join("\n")).unwrap();
        let g = AtomicU64::new(0);
        for path in [array, lines] {
            let s = ParquetSession::open(path.to_str().unwrap()).unwrap();
            let r = query_table(&s, &req(1100, 3), &g).unwrap();
            assert_eq!(ids(&r), [1100, 1101, 1102], "{}", path.display());
            // A nested object is a STRUCT, rendered by DuckDB's own cast.
            assert_eq!(r.rows[0][1].as_deref(), Some("{'k': v1100}"));
        }
    }
}
