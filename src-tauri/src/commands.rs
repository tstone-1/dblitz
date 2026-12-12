//! The `#[tauri::command]` functions the webview invokes. Adapters dispatch to
//! the active backend, translate export types and update native window and recent-file state.

use crate::config::{self, FileConfig};
use crate::db::{
    self, ColumnFilter, ColumnInfo, DbState, ErrCtx, QueryRequest, QueryResult, SchemaEntry,
    SqlResult, StrErr, TableInfo,
};
use crate::launch::{launch_argument, PendingOpen};
#[cfg(target_os = "macos")]
use crate::platform::macos::add_to_recent_docs;
#[cfg(windows)]
use crate::platform::windows::{add_to_recent_docs, set_window_db_marker};
use crate::pq;
use crate::updates::UpdateStatus;
use std::sync::Arc;
use tauri::{AppHandle, Manager, State};

/// Set the main window title to `"<filename> - dblitz v<version>"` when a file
/// is open, or just `"dblitz v<version>"` when none is. Appends `" DEV"` in
/// debug builds. Uses the filename (not the full path) for a cleaner title bar
/// — the full path is shown in the toolbar instead.
///
/// Cosmetic only - split out from [`set_window_db_marker`] (the Win32 property
/// [`try_activate_existing`](crate::platform::windows::try_activate_existing) depends on for duplicate detection) so a
/// title-only refresh can never accidentally drop that marker. Callers that
/// change which file is open must call both.
pub(crate) fn update_window_title(app: &AppHandle, path: Option<&str>) {
    let version = app.package_info().version.to_string();
    let suffix = if cfg!(debug_assertions) { " DEV" } else { "" };
    let title = match path {
        Some(p) => {
            let name = std::path::Path::new(p)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(p);
            format!("{name} - dblitz v{version}{suffix}")
        }
        None => format!("dblitz v{version}{suffix}"),
    };
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_title(&title);
    }
}

#[tauri::command(async)]
pub(crate) fn view_config_identity(path: String) -> String {
    config::normalize_for_dedup(&path)
}

#[tauri::command(async)]
pub(crate) fn close_database(app: AppHandle, state: State<'_, Arc<DbState>>) {
    db::close_database(&state);
    update_window_title(&app, None);
    #[cfg(windows)]
    set_window_db_marker(&app, None);
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum QueryTab {
    Browse,
    Sql,
}

#[tauri::command]
pub(crate) fn cancel_queries(state: State<'_, Arc<DbState>>, tab: QueryTab) {
    match tab {
        QueryTab::Browse => db::cancel_browse(&state),
        QueryTab::Sql => db::cancel_sql(&state),
    }
}

/// Percent done of a view still being prepared, polled by Browse Data while a
/// page request is pending. Only a Parquet sort reports one; everything else
/// is `None`. Sync on purpose, like `cancel_queries`: it takes no connection
/// lock, so it answers while the query it describes holds one.
#[tauri::command]
pub(crate) fn view_progress(state: State<'_, Arc<DbState>>) -> Option<f64> {
    state.parquet_session().and_then(|pq| pq.view_progress())
}

#[tauri::command(async)]
pub(crate) fn open_database(
    app: AppHandle,
    state: State<'_, Arc<DbState>>,
    path: String,
) -> Result<Vec<TableInfo>, String> {
    // Parquet by content (`PAR1`), CSV and JSON by extension; see
    // `pq::FileFormat::of`. Everything else goes to SQLite, which reports a
    // non-database itself.
    let result = if pq::FileFormat::of(&path).is_some() {
        db::open_parquet(&state, &path)
    } else {
        db::open_database(&state, &path)
    }
    .err_ctx(&format!("opening {path}"));
    if result.is_ok() {
        if !cfg!(debug_assertions) || std::env::var_os("DBLITZ_SMOKE_DIR").is_none() {
            #[cfg(windows)]
            add_to_recent_docs(&path);
            #[cfg(target_os = "macos")]
            add_to_recent_docs(&app, &path);
            config::push_recent_file(&path);
        }
        update_window_title(&app, Some(&path));
        #[cfg(windows)]
        set_window_db_marker(&app, Some(&path));
    }
    result
}

/// Returns the recent-files list with each entry enriched by its per-DB
/// window marker (tint + label). Return shape changed in 26.4.6+ from
/// `Vec<String>` to `Vec<RecentFile>`; callers must deserialize as objects.
#[tauri::command(async)]
pub(crate) fn get_recent_files() -> Vec<config::RecentFile> {
    config::get_recent_files_enriched()
}

#[tauri::command(async)]
pub(crate) fn clear_recent_files() -> Result<(), String> {
    config::clear_recent_files()
}

/// Returns the configured Excel-export folder, or `None` when exports go to the
/// application's temporary export directory.
#[tauri::command(async)]
pub(crate) fn get_export_dir() -> Option<String> {
    config::get_export_dir()
}

/// Sets the Excel-export folder. Pass `null`/empty to reset to the temp-dir default.
#[tauri::command(async)]
pub(crate) fn set_export_dir(dir: Option<String>) -> Result<(), String> {
    config::set_export_dir(dir)
}

/// The database to open at startup: an OS document-open request that arrived
/// before the webview subscribed (see [`PendingOpen`]), else the launch
/// argument. The page calls this once on mount, *after* registering its
/// `open-file` listener — which is what makes the ready flag mean what it says.
#[tauri::command]
pub(crate) fn get_initial_file(pending: State<'_, PendingOpen>) -> Result<Option<String>, String> {
    pending.take_initial(launch_argument())
}

/// This launch's version transition plus whether this install can replace
/// itself. Resolved once during `setup` and handed out unchanged — see
/// [`crate::updates::UpdateStatus`] and the `setup` hook in `lib.rs` for why it cannot be
/// recomputed on demand.
#[tauri::command]
pub(crate) fn update_status(status: State<'_, UpdateStatus>) -> UpdateStatus {
    status.inner().clone()
}

/// Whether the automatic post-launch update check is enabled.
#[tauri::command(async)]
pub(crate) fn get_check_for_updates_on_startup() -> bool {
    config::get_check_for_updates_on_startup()
}

/// Persist the automatic-update-check opt-out.
#[tauri::command(async)]
pub(crate) fn set_check_for_updates_on_startup(enabled: bool) -> Result<(), String> {
    config::set_check_for_updates_on_startup(enabled)
}

/// Whether dblitz is in Explorer's "Open with" list for CSV and JSON files;
/// `None` where the setting does not exist (everywhere but Windows).
#[tauri::command(async)]
pub(crate) fn get_open_with_registration() -> Option<bool> {
    #[cfg(windows)]
    return Some(crate::platform::open_with::is_registered());
    #[cfg(not(windows))]
    None
}

/// Add dblitz to, or remove it from, "Open with" for CSV and JSON files.
#[tauri::command(async)]
pub(crate) fn set_open_with_registration(enabled: bool) -> Result<(), String> {
    #[cfg(windows)]
    return crate::platform::open_with::set_registered(enabled);
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Err("\"Open with\" registration exists only on Windows".into())
    }
}

#[tauri::command(async)]
pub(crate) fn get_columns(
    state: State<'_, Arc<DbState>>,
    table: String,
) -> Result<Vec<ColumnInfo>, String> {
    match state.parquet_session() {
        Some(pq) => pq.get_columns(&table),
        None => db::get_columns(&state, &table),
    }
    .err_ctx(&format!("loading columns for table \"{table}\""))
}

#[tauri::command(async)]
pub(crate) fn get_schema(state: State<'_, Arc<DbState>>) -> Result<Vec<SchemaEntry>, String> {
    match state.parquet_session() {
        Some(pq) => Ok(pq.get_schema()),
        None => db::get_schema(&state),
    }
    .err_ctx("loading the database schema")
}

#[allow(clippy::too_many_arguments)]
#[tauri::command(async)]
pub(crate) fn query_table(
    state: State<'_, Arc<DbState>>,
    table: String,
    offset: i64,
    limit: i64,
    filters: Vec<ColumnFilter>,
    global_filter: String,
    sort_column: Option<String>,
    sort_asc: bool,
) -> Result<QueryResult, String> {
    let req = QueryRequest {
        table,
        offset,
        limit,
        filters,
        global_filter,
        sort_column,
        sort_asc,
    };
    state
        .browse_request(|| match state.parquet_session() {
            Some(session) => pq::query_table(&session, &req, state.generation()),
            None => db::query_table(&state, &req),
        })
        .err_ctx(&format!("querying table \"{}\"", req.table))
}

#[tauri::command(async)]
pub(crate) fn count_rows(
    state: State<'_, Arc<DbState>>,
    table: String,
    filters: Vec<ColumnFilter>,
    global_filter: String,
) -> Result<i64, String> {
    state
        .browse_request(|| match state.parquet_session() {
            Some(pq) => pq.count_rows(&table, &filters, &global_filter, state.generation()),
            None => db::count_rows(&state, &table, &filters, &global_filter),
        })
        .err_ctx(&format!("counting rows in table \"{table}\""))
}

#[tauri::command(async)]
pub(crate) fn execute_sql(state: State<'_, Arc<DbState>>, sql: String) -> SqlResult {
    match state.parquet_session() {
        Some(pq) => pq.execute_sql(&sql, &state.sql_generation),
        None => db::execute_sql(&state, &sql),
    }
}

/// The SQL editor's live check: every gate `execute_sql` applies, without
/// running the statement. `None` means "no verdict right now" (nothing open, or
/// the SQL tab is busy) and the editor shows nothing rather than guessing.
#[tauri::command(async)]
pub(crate) fn validate_sql(state: State<'_, Arc<DbState>>, sql: String) -> Option<db::SqlCheck> {
    match state.parquet_session() {
        Some(pq) => pq.validate_sql(&sql),
        None => db::validate_sql(&state, &sql),
    }
}

/// Which SQL engine answers the SQL tab: `"duckdb"` for a Parquet file,
/// `"sqlite"` otherwise. The editor picks its function list and dialect by it.
#[tauri::command]
pub(crate) fn sql_engine(state: State<'_, Arc<DbState>>) -> &'static str {
    if state.parquet_session().is_some() {
        "duckdb"
    } else {
        "sqlite"
    }
}

#[tauri::command(async)]
pub(crate) fn export_to_xlsx(
    state: State<'_, Arc<DbState>>,
    app: tauri::AppHandle,
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
    column_types: Option<Vec<String>>,
    engine: Option<String>,
) -> Result<db::XlsxExport, String> {
    let duckdb = engine
        .as_deref()
        .map_or_else(|| state.parquet_session().is_some(), |e| e == "duckdb");
    let types = db::export_types(column_types.unwrap_or_default(), duckdb);
    let dest_dir = config::resolve_export_dir().err_ctx("opening the Excel export folder")?;
    let export =
        db::export_to_xlsx(&headers, &rows, &types, &dest_dir).err_ctx("exporting to Excel")?;
    // Open with default application via opener plugin (safe, cross-platform)
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_path(&export.path, None::<&str>)
        .str_err()
        .err_ctx(&format!("opening the exported file {}", export.path))?;
    // The path and the number of cells cut to Excel's limit: the frontend
    // puts both in its notice (`exportNotice.ts`), so a cut cell is not silent.
    Ok(export)
}

#[cfg(debug_assertions)]
#[tauri::command]
pub(crate) fn toggle_devtools(app: tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        if window.is_devtools_open() {
            window.close_devtools();
        } else {
            window.open_devtools();
        }
    }
}

#[tauri::command(async)]
pub(crate) fn load_view_config(
    state: State<'_, Arc<DbState>>,
    identity: String,
) -> Result<FileConfig, String> {
    let path = state.current_path.lock().clone();
    match path {
        Some(path) => config::load_config(&path, &identity),
        None => Ok(FileConfig::default()),
    }
}

/// Hash the identity captured when the file opened. Its spelling may now
/// resolve to a different junction target. The path also names legacy keys.
#[tauri::command(async)]
pub(crate) fn save_view_config(
    config: FileConfig,
    path: String,
    identity: String,
) -> Result<(), String> {
    if path.is_empty() || identity.is_empty() {
        return Err("Cannot save view config without a database path".to_string());
    }
    config::save_config(&path, &identity, &config)
        .err_ctx(&format!("saving view config for {path}"))
}
