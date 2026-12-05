// The Rust-mirroring DTO interfaces and the typed `invoke` wrappers live in
// ipc.ts (the single IPC boundary). Import the wrappers this module needs plus
// the config types it operates on. The public openDatabase/closeDatabase/
// saveViewConfig functions below add sequencing + error handling on top of the
// raw command wrappers, hence the aliased imports.
import {
  openDatabase as openDatabaseCmd,
  closeDatabase as closeDatabaseCmd,
  loadViewConfig,
  saveViewConfig as saveViewConfigCmd,
  getColumns,
  sqlEngine as sqlEngineCmd,
  viewConfigIdentity,
} from "#lib/ipc.ts";
import type { TableInfo, FileConfig, ViewConfig, SqlEngine } from "#lib/ipc.ts";

export interface SqlHistoryEntry {
  sql: string;
  timestamp: number;
  error: boolean;
}

export type Theme = "light" | "dark";

function browserStorage(): Storage | null {
  return typeof window === "undefined" ? null : window.localStorage;
}

const HISTORY_PREFIX = "dblitz-sql-history:";

function historyKeys(storage: Storage): string[] {
  const keys = new Set<string>();
  for (let i = 0; i < storage.length; i++) {
    const key = storage.key(i);
    if (key?.startsWith(HISTORY_PREFIX)) keys.add(key);
  }
  return [...keys].sort().reverse();
}

function isHistoryEntry(entry: unknown): entry is SqlHistoryEntry {
  return (
    typeof entry === "object" &&
    entry !== null &&
    "sql" in entry &&
    typeof entry.sql === "string" &&
    "timestamp" in entry &&
    typeof entry.timestamp === "number" &&
    "error" in entry &&
    typeof entry.error === "boolean"
  );
}

function legacyHistory(storage: Storage): SqlHistoryEntry[] {
  const raw = storage.getItem("dblitz-sql-history");
  if (!raw) return [];
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) throw new Error("SQL history is not an array");
    return parsed.filter(isHistoryEntry).slice(0, 100);
  } catch {
    storage.removeItem("dblitz-sql-history");
    return [];
  }
}

function readHistory(storage: Storage, keys: string[]): SqlHistoryEntry[] {
  const entries: SqlHistoryEntry[] = [];
  for (const key of keys.slice(0, 100)) {
    const raw = storage.getItem(key);
    if (!raw) continue;
    try {
      const entry: unknown = JSON.parse(raw);
      if (isHistoryEntry(entry)) entries.push(entry);
    } catch {
      /* Skip a damaged entry without discarding the remaining history. */
    }
  }
  return entries.concat(legacyHistory(storage)).slice(0, 100);
}

export function loadSqlHistory(): SqlHistoryEntry[] {
  const storage = browserStorage();
  return storage ? readHistory(storage, historyKeys(storage)) : [];
}

export function refreshSharedHistory(event: StorageEvent) {
  if (
    event.storageArea === browserStorage() &&
    (event.key === null ||
      event.key === "dblitz-sql-history" ||
      event.key.startsWith(HISTORY_PREFIX))
  ) {
    appState.sqlHistory = loadSqlHistory();
  }
}

export function loadTheme(): Theme {
  const storage = browserStorage();
  if (!storage) return "light";
  const raw = storage.getItem("dblitz-theme");
  return raw === "dark" || raw === "light" ? raw : "light";
}

// Global reactive state. Typed through the $state type argument rather than
// `as` casts on each field: typescript-eslint reads those casts as unnecessary
// (it does not see the generic inference), and dropping them narrows the fields.
interface AppState {
  dbPath: string | null;
  dbOpenGeneration: number;
  tables: TableInfo[];
  activeTab: "structure" | "browse" | "sql";
  loading: boolean;
  error: string | null;
  notice: string | null;
  tableColumns: Record<string, string[]>;
  tableColumnTypes: Record<string, Record<string, string>>;
  sqlEngine: SqlEngine | null;
  fileConfig: FileConfig;
  sqlHistory: SqlHistoryEntry[];
  theme: Theme;
}

export const appState = $state<AppState>({
  dbPath: null,
  // Every successful native swap or close immediately invalidates panel work.
  // A same-path reopen also gets a fresh generation.
  dbOpenGeneration: 0,
  tables: [],
  activeTab: "structure",
  loading: false,
  error: null,
  notice: null,
  tableColumns: {}, // table name -> column names for autocomplete
  tableColumnTypes: {}, // table -> col -> declared type (for xlsx export)
  // Which engine answers the SQL tab; picks the editor's function list.
  sqlEngine: null,
  fileConfig: { tables: {}, tint: null, label: null },
  sqlHistory: loadSqlHistory(),
  theme: loadTheme(),
});

export function setTheme(theme: Theme) {
  appState.theme = theme;
  document.documentElement.setAttribute("data-theme", theme);
  browserStorage()?.setItem("dblitz-theme", theme);
}

export function initTheme() {
  document.documentElement.setAttribute("data-theme", appState.theme);
}

// Database opening spans several IPC calls (open, config load, then column
// introspection). Serialize those transactions so two user actions cannot race
// the singleton backend connection. Skip obsolete opens before they start,
// but publish every successful native swap: the next queued open can fail.
let databaseRequestGeneration = 0;
let databaseRequestQueue: Promise<void> = Promise.resolve();

async function runOpenDatabase(path: string, request: number) {
  if (request !== databaseRequestGeneration) return;
  try {
    const tables = await openDatabaseCmd(path);
    // Native queries now use the new connection. Retire the old path and its
    // pending work before fetching any metadata for the replacement session.
    retireDatabaseSession();
    let config: FileConfig;
    let configKey: string;
    try {
      configKey = await viewConfigIdentity(path);
      await pendingConfigSaves.get(configKey);
      config = await loadViewConfig(configKey);
    } catch (e) {
      // The backend has already switched. Drop the session rather than show
      // the old file or overwrite the new file's settings with defaults.
      try {
        await closeDatabaseCmd();
      } catch (closeError) {
        throw new Error(
          `Could not load view settings: ${String(e)}. Closing the database also failed: ${String(closeError)}`,
          { cause: closeError },
        );
      }
      throw e;
    }
    // Fetch column names for all tables (for SQL autocomplete + as a
    // schema source for filter validation before the first query result).
    const colMap = Object.create(null) as Record<string, string[]>;
    const typeMap = Object.create(null) as Record<string, Record<string, string>>;
    await Promise.all(
      tables.map(async (t) => {
        try {
          const cols = await getColumns(t.name);
          colMap[t.name] = cols.map((c) => c.name);
          const tmap = Object.create(null) as Record<string, string>;
          for (const c of cols) tmap[c.name] = c.col_type;
          typeMap[t.name] = tmap;
        } catch {
          /* best-effort: autocomplete works without columns */
        }
      }),
    );
    const engine = await sqlEngineCmd().catch(() => null);
    // Single synchronous publish - auto-select effect sees consistent state.
    // Order matters: `appState.tables = tables` MUST be last because it's
    // the trigger for the auto-select effect in BrowseData. By the time the
    // effect fires, dbPath/fileConfig/tableColumns must already be in place.
    activeConfigKey = configKey;
    appState.dbPath = path;
    appState.fileConfig = config;
    appState.tableColumns = colMap;
    appState.tableColumnTypes = typeMap;
    appState.sqlEngine = engine;

    appState.tables = tables;
    if (tables.length === 1) appState.activeTab = "browse";
  } catch (e) {
    if (request === databaseRequestGeneration) appState.error = String(e);
  } finally {
    if (request === databaseRequestGeneration) appState.loading = false;
  }
}

export function openDatabase(path: string): Promise<void> {
  const request = ++databaseRequestGeneration;
  appState.loading = true;
  appState.error = null;
  appState.notice = null;
  const task = databaseRequestQueue.then(() => runOpenDatabase(path, request));
  databaseRequestQueue = task.catch(() => {});
  return task;
}

function retireDatabaseSession() {
  activeConfigKey = null;
  appState.dbPath = null;
  appState.tables = [];
  appState.tableColumns = {};
  appState.tableColumnTypes = {};
  appState.fileConfig = { tables: {}, tint: null, label: null };
  appState.dbOpenGeneration++;
}

export async function closeDatabase() {
  const request = ++databaseRequestGeneration;
  appState.loading = true;
  const task = databaseRequestQueue.then(async () => {
    try {
      await closeDatabaseCmd();
      retireDatabaseSession();
    } catch (e) {
      if (request === databaseRequestGeneration) appState.error = String(e);
    }
    if (request === databaseRequestGeneration) appState.loading = false;
  });
  databaseRequestQueue = task.catch(() => {});
  await task;
}

export function appendSqlHistory(entry: SqlHistoryEntry) {
  appState.sqlHistory = [entry, ...appState.sqlHistory.slice(0, 99)];
  try {
    const storage = browserStorage();
    if (!storage) return;
    // Independent keys keep simultaneous writers from replacing one another.
    // The counter orders sequential appends even if the clock moves backwards.
    const latest = historyKeys(storage)[0];
    const previous = latest ? Number(latest.slice(HISTORY_PREFIX.length).split("-")[0]) : 0;
    const order = String(Math.max(entry.timestamp, (previous || 0) + 1)).padStart(16, "0");
    const id = crypto.getRandomValues(new Uint32Array(4)).join("-");
    storage.setItem(HISTORY_PREFIX + order + "-" + id, JSON.stringify(entry));
    const keys = historyKeys(storage);
    for (const key of keys.slice(100)) storage.removeItem(key);
    const legacy = legacyHistory(storage);
    const room = Math.max(0, 100 - keys.length);
    if (room === 0) storage.removeItem("dblitz-sql-history");
    else if (legacy.length > room)
      storage.setItem("dblitz-sql-history", JSON.stringify(legacy.slice(0, room)));
    appState.sqlHistory = readHistory(storage, keys);
  } catch {
    appState.notice = "SQL history could not be saved on this device.";
  }
}

// View-config saves happen silently in the background (every filter
// pin, column resize, sort change, ... calls saveViewConfig() as a fire-and-
// forget `void` from updateTableConfig). A failure there used to only hit
// the console, so a broken/read-only config path left the user editing view
// settings that were never actually persisted, with zero on-screen signal.
// Surface the FIRST failure of the session via the notice bar so the user
// notices at all, but don't nag on every subsequent keystroke-driven
// autosave once they've seen it - that's what this module-level flag is for.
let saveFailureNotified = false;

// Saves get their own serialising chain, for the same reason open/close have
// one: they are fire-and-forget, and two of them in flight at once is the
// normal case (two successive edits can overlap). Without this the backend
// command runs on Tauri's threadpool in whatever order it likes, so an OLDER
// snapshot can land after a newer one and quietly undo the user's last change.
//
// It is a SEPARATE chain from databaseRequestQueue on purpose. Putting saves
// on that one would make every keystroke-driven autosave block the next
// open/close behind it; what actually has to hold is (a) saves are ordered
// among themselves and (b) each save knows its own database, which the
// captured `path` below gives it independently of any queue.
let viewConfigSaveQueue: Promise<void> = Promise.resolve();
const pendingConfigSaves = new Map<string, Promise<void>>();

let activeConfigKey: string | null = null;

async function runSaveViewConfig(path: string, identity: string, config: FileConfig) {
  try {
    await saveViewConfigCmd(config, path, identity);
  } catch (e) {
    console.error("Failed to save view config:", e);
    if (!saveFailureNotified) {
      saveFailureNotified = true;
      appState.notice = `View settings could not be saved: ${String(e)}`;
    }
  }
}

export function saveViewConfig(): Promise<void> {
  const path = appState.dbPath;
  // Nothing open: there is no file to key a config off. closeDatabase() resets
  // fileConfig to the empty default, so a save racing a close would otherwise
  // write that emptiness over the previous database's real settings.
  if (path === null) return Promise.resolve();

  // Detach a plain copy at ENQUEUE time. `appState.fileConfig` keeps mutating
  // under the user's hands and openDatabase() replaces the field wholesale, so
  // a queued save holding a live reference would serialise whatever the state
  // had become by the time it ran -- the next database's config, or a
  // half-finished edit.
  //
  // A JSON round trip rather than `$state.snapshot`: this value crosses IPC as
  // JSON regardless, so the round trip cannot drop anything the backend would
  // have received, and unlike `$state.snapshot` it detaches unconditionally.
  // (Measured: `$state.snapshot(appState.fileConfig)` returns that same object
  // here, not a clone, so later edits still reached the queued save.)
  const config = JSON.parse(JSON.stringify(appState.fileConfig)) as FileConfig;

  const key = activeConfigKey ?? path;
  const task = viewConfigSaveQueue.then(() => runSaveViewConfig(path, key, config));
  viewConfigSaveQueue = task.catch(() => {});
  pendingConfigSaves.set(key, task);
  return task.finally(() => {
    if (pendingConfigSaves.get(key) === task) pendingConfigSaves.delete(key);
  });
}

/**
 * A brand-new ViewConfig whose nested containers are owned by exactly one
 * caller. Every call builds fresh arrays/objects ON PURPOSE — this is the one
 * thing that must not be "DRY-ed up" into a spread of `defaultViewConfig`.
 * That default is a single frozen object shared by every unconfigured table
 * (see `getTableConfig`), and `Object.freeze` is shallow, so spreading it into
 * a per-table entry would copy the same `hidden_columns` array and the same
 * `pinned_filters` / `column_colors` / `column_widths` objects into every
 * table — silently, without ever throwing. Callers mutate those in place
 * through `updateTableConfig` (`cfg.pinned_filters[col] = ...`), so one
 * table's pinned filter, column color or width would show up on all of them.
 */
function freshViewConfig(): ViewConfig {
  return {
    hidden_columns: [],
    column_colors: {},
    sort_column: null,
    sort_asc: true,
    column_order: [],
    pinned_filters: {},
    pinned_global_filter: null,
    column_widths: {},
    column_presets: [],
  };
}

/**
 * Read-only stand-in handed out for tables that have no saved config. A single
 * shared instance, so `getTableConfig` returns the identical object for every
 * unconfigured table; frozen so a stray top-level write is loud rather than
 * corrupting that shared value.
 */
const defaultViewConfig: ViewConfig = Object.freeze(freshViewConfig());

/** Read-only access — safe to call from templates/derived. */
export function getTableConfig(tableName: string): ViewConfig {
  const tables = appState.fileConfig.tables;
  return Object.hasOwn(tables, tableName) ? tables[tableName] : defaultViewConfig;
}

/**
 * Re-publish a table config into appState after mutating its fields. Svelte 5's
 * `$state` proxies are deep-reactive, but reassigning the entry with a fresh
 * object is the most robust way to make sure every consumer (derived state,
 * effects) sees the change — especially when a caller mutated multiple nested
 * fields before publishing.
 */
function commitTableConfig(tableName: string, cfg: ViewConfig) {
  appState.fileConfig.tables = { ...appState.fileConfig.tables, [tableName]: { ...cfg } };
}

/**
 * Mutate a table's config and persist it in one step. Every caller wants both
 * the in-memory publish (`commitTableConfig`) and the on-disk save
 * (`saveViewConfig`) — no caller has ever skipped the save — so this folds
 * them together instead of pairing two calls at every site.
 */
export function updateTableConfig(
  tableName: string,
  mutate: (cfg: ViewConfig) => void,
): ViewConfig {
  const cfg = ensureTableConfig(tableName);
  mutate(cfg);
  commitTableConfig(tableName, cfg);
  void saveViewConfig();
  return cfg;
}

/**
 * Ensures a mutable config entry exists. Call from event handlers only.
 *
 * Each new table gets its own `freshViewConfig()` — never a copy of
 * `defaultViewConfig` — so its nested arrays/maps are unshared. See the
 * factory's comment for what aliasing them would do.
 */
export function ensureTableConfig(tableName: string): ViewConfig {
  if (!Object.hasOwn(appState.fileConfig.tables, tableName)) {
    appState.fileConfig.tables = { ...appState.fileConfig.tables, [tableName]: freshViewConfig() };
  }
  return appState.fileConfig.tables[tableName];
}
