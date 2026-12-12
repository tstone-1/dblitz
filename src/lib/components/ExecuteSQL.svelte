<script lang="ts">
  import {
    executeSql as executeSqlCmd,
    cancelQueries,
    exportToXlsx,
    type SqlResult,
  } from "#lib/ipc.ts";
  import { appState, getTableConfig, appendSqlHistory } from "#lib/store.svelte.ts";
  import DataGrid from "./DataGrid.svelte";
  import { exportNotice } from "./exportNotice";
  import { selectionColumnTypes, type SelectionData } from "./selectionData";
  import { createDbGenerationReset } from "./dbGenerationReset.svelte";
  import { createSqlExecution } from "./sqlExecution";
  import { currentModKeyLabel } from "./platformKeys";
  import { resolveResultColumnColors } from "./sqlTable";
  import { blockReasonFor, type CheckReport, type RunnableRange } from "./sqlLint";
  import { beginClipboardCopy, writeClipboardTable } from "./clipboardTable";
  import { EMAIL_ROW_LIMIT, serializeQueryForEmail } from "./emailCopy";

  let sql = $state("");
  // What the editor says Execute would run: the selection, the statement at
  // the cursor when there are several, or all of it. Null until the editor
  // has loaded, when the whole text is the only answer.
  let runnable = $state<RunnableRange | null>(null);
  // The editor's latest live-check verdict (see sqlLint.ts).
  let lastCheck = $state<CheckReport | null>(null);
  let runnableKind = $derived(runnable?.kind ?? "all");
  let runnableSql = $derived(runnable ? runnable.text : sql);
  // Non-null only while the verdict is about exactly the text Execute would
  // run, in the open database. A verdict still pending for newer text blocks
  // nothing.
  let blockReason = $derived(blockReasonFor(lastCheck, runnableSql, appState.dbOpenGeneration));
  let result = $state<SqlResult | null>(null);
  // The query that produced `result` — the editor `sql` may change afterwards,
  // so color lookup must key off what actually ran, not the current text.
  let executedSql = $state("");
  let running = $state(false);
  let showHistory = $state(false);

  // CodeMirror is 370 kB of JavaScript — more than two thirds of the client
  // bundle — and all three tab panels are mounted at startup (they are hidden
  // with CSS, not unmounted), so a static import made every launch pay for an
  // editor most sessions never open. It is pulled in on the first activation of
  // the SQL tab instead; `sqlEditorLoad` is a plain `let` so the import fires
  // exactly once.
  let SqlEditorComponent = $state<typeof import("./SqlEditor.svelte").default | null>(null);
  let sqlEditorLoad: Promise<unknown> | null = null;
  $effect(() => {
    if (appState.activeTab !== "sql" || sqlEditorLoad) return;
    sqlEditorLoad = import("./SqlEditor.svelte").then((module) => {
      SqlEditorComponent = module.default;
    });
  });

  // Platform-correct name for the execute shortcut. The binding itself accepts
  // both Ctrl+Enter and Cmd+Enter (see sqlEditorExtensions.ts); only the label
  // has to pick one, and naming Ctrl on a Mac names the combination nobody
  // presses there.
  const modKey = currentModKeyLabel();

  // Reuse the per-table column colors from Browse Data for result columns that
  // came from the query's primary (FROM) table. The resolution logic lives in
  // `resolveResultColumnColors` (pure + tested); this derived just feeds it
  // reactive state so a recolor in Browse Data updates the SQL grid live.
  let resultColumnColors = $derived.by<Record<string, string>>(() =>
    result
      ? resolveResultColumnColors({
          sql: executedSql,
          columns: result.columns,
          tableNames: appState.tables.map((t) => t.name),
          theme: appState.theme,
          getColumnColors: (t) => getTableConfig(t).column_colors,
        })
      : {},
  );

  // Clear results on a database-session change. Without this the SQL tab keeps
  // showing the previous database's rows under the new DB's context, and
  // resultColumnColors re-resolves the stale executedSql against the new DB's
  // tables. The typed `sql` text is deliberately KEPT -- re-running the same
  // query against the just-opened database is a natural next step; only the
  // executed result and the query it was resolved against are dropped.
  const checkDbReset = createDbGenerationReset({
    getGeneration: () => appState.dbOpenGeneration,
    onReset: () => {
      result = null;
      executedSql = "";
    },
  });
  $effect(() => {
    checkDbReset();
  });

  // The execute action, including its publication guard, lives in
  // sqlExecution.ts so the "does this answer still belong to the open session?"
  // rule is testable. Everything reactive stays here and is injected.
  const executeSql = createSqlExecution({
    getGeneration: () => appState.dbOpenGeneration,
    getSql: () => runnableSql,
    getBlockReason: (statement) => blockReasonFor(lastCheck, statement, appState.dbOpenGeneration),
    isRunning: () => running,
    setRunning: (value) => {
      running = value;
    },
    setResult: (value) => {
      result = value;
    },
    setExecutedSql: (value) => {
      executedSql = value;
    },
    executeSql: (statement) => executeSqlCmd(statement),
    addHistoryEntry: appendSqlHistory,
  });

  async function cancelExecution() {
    // The backend cancel_queries command flips the cancellation token for the
    // in-flight statement; execute_sql then returns whatever rows it had
    // fetched so far (partial results this component already renders). `running`
    // clears in executeSql's finally when that resolves.
    try {
      await cancelQueries("sql");
    } catch (e) {
      appState.error = String(e);
    }
  }

  function loadFromHistory(entry: { sql: string }) {
    sql = entry.sql;
    // Panel stays open so the user can keep browsing/comparing entries.
  }

  function loadAndRunFromHistory(entry: { sql: string }) {
    sql = entry.sql;
    void executeSql(entry.sql);
  }

  function formatTime(ts: number): string {
    return new Date(ts).toLocaleTimeString();
  }

  async function exportSelection(data: SelectionData) {
    // Types are recovered by POSITION, never by header name. A result set can
    // repeat a column name with different types (`SELECT a.value, b.value`),
    // and the previous name search started at column 0 - so selecting only the
    // second `value` resolved the first one's type and exported text like
    // `00123` as the number 123. `columnIndices` carries the answer.
    const columnTypes = selectionColumnTypes(data.columnIndices, result?.column_types ?? []);
    const written = await exportToXlsx({
      engine: appState.sqlEngine,
      headers: data.headers,
      rows: data.rows,
      columnTypes,
    });
    appState.notice = exportNotice(written, data.truncated ? data.rows.length : undefined);
  }

  // The executed query plus the whole result (not the grid selection), laid
  // out for an email. See emailCopy.ts.
  async function copyForEmail() {
    if (!result) return;
    const shown = result;
    const sql = executedSql;
    const publish = beginClipboardCopy();
    try {
      // Dynamic: the SQL parser belongs to the lazily loaded editor chunk. A
      // failed load costs the colours only, never the copy.
      const sqlHtml = await import("./sqlHighlightHtml")
        .then((m) => m.highlightSqlHtml(sql))
        .catch(() => undefined);
      const table = serializeQueryForEmail({
        sql,
        sqlHtml,
        columns: shown.columns,
        columnTypes: shown.column_types,
        rows: shown.rows,
        resultTruncated: shown.truncated,
      });
      if (!(await publish(() => writeClipboardTable(table, navigator.clipboard)))) return;
      appState.notice =
        shown.rows.length > EMAIL_ROW_LIMIT
          ? `Query and the first ${EMAIL_ROW_LIMIT.toLocaleString()} rows copied for email.`
          : "Query and results copied for email.";
    } catch (e) {
      appState.error = String(e);
    }
  }
</script>

{#if !appState.dbPath}
  <div class="empty">Open a SQLite database, or a Parquet, CSV or JSON file, to execute SQL.</div>
{:else}
  <div class="sql-layout">
    <div class="editor-area">
      <div class="editor-header">
        {#if blockReason}
          <span class="hint block-reason" title={blockReason}>{blockReason}</span>
        {:else if runnableKind === "selection"}
          <span class="hint">Read-only — {modKey}+Enter runs the selection</span>
        {:else if runnableKind === "statement"}
          <span class="hint">Read-only — {modKey}+Enter runs the highlighted statement</span>
        {:else}
          <span class="hint">
            Read-only — {modKey}+Enter to execute · Ctrl+Space for suggestions
          </span>
        {/if}
        <button onclick={() => (showHistory = !showHistory)} class="history-btn">
          History ({appState.sqlHistory.length})
        </button>
        {#if running}
          <button onclick={cancelExecution} class="run-btn cancel-btn"> Cancel </button>
        {:else}
          <button
            onclick={() => executeSql()}
            class="run-btn"
            disabled={!runnableSql.trim() || !!blockReason}
            title={blockReason ?? undefined}
          >
            {runnableKind === "selection"
              ? "Execute selection"
              : runnableKind === "statement"
                ? "Execute statement"
                : "Execute"}
          </button>
        {/if}
      </div>
      {#if SqlEditorComponent}
        <SqlEditorComponent
          bind:value={sql}
          onrunnable={(r) => (runnable = r)}
          onexecute={executeSql}
          oncheck={(report) => (lastCheck = report)}
          placeholder="Enter a SELECT query (read-only)..."
        />
      {:else}
        <div class="editor-loading">Loading editor...</div>
      {/if}
    </div>

    {#if showHistory}
      <div class="history-panel">
        <div class="history-title">
          Query History <span class="history-hint">— click to load, double-click to run</span>
        </div>
        {#if appState.sqlHistory.length === 0}
          <div class="history-empty">No queries yet.</div>
        {:else}
          {#each appState.sqlHistory as entry, entryIdx (entryIdx)}
            <button
              class="history-entry"
              class:error={entry.error}
              title="Click to load into editor — double-click to load and run"
              onclick={() => loadFromHistory(entry)}
              ondblclick={() => loadAndRunFromHistory(entry)}
            >
              <span class="history-time">{formatTime(entry.timestamp)}</span>
              <span class="history-sql">{entry.sql}</span>
            </button>
          {/each}
        {/if}
      </div>
    {/if}

    <div class="result-area">
      {#if result}
        {#if result.error}
          <div class="result-error">{result.error}</div>
        {/if}
        {#if !result.error}
          <div class="result-info">
            <span>
              {#if result.rows.length > 0}
                {result.rows.length} row{result.rows.length !== 1 ? "s" : ""} returned
              {:else}
                Query executed successfully
              {/if}
            </span>
            {#if result.columns.length > 0}
              <button
                class="copy-email-btn"
                onclick={copyForEmail}
                title="Copy the query and its results as a formatted table, to paste into an email"
              >
                Copy for email
              </button>
            {/if}
          </div>
          {#if result.truncated}
            <div class="result-warning">
              Showing the first {result.rows.length.toLocaleString()} rows (result cap) — narrow your
              query or page with OFFSET to see more.
            </div>
          {/if}
        {:else if result.rows.length > 0}
          <!-- A mid-iteration SQL error still leaves already-fetched rows -
               show them below the error banner instead of hiding them. -->
          <div class="result-warning">
            Showing the {result.rows.length.toLocaleString()} row{result.rows.length !== 1
              ? "s"
              : ""}
            fetched before the error above — results are partial.
          </div>
        {/if}
        {#if result.columns.length > 0 && (!result.error || result.rows.length > 0)}
          <DataGrid
            columns={result.columns}
            mode={{ kind: "static", rows: result.rows }}
            columnColors={resultColumnColors}
            onExport={exportSelection}
            onNotice={(message) => (appState.notice = message)}
            onError={(message) => (appState.error = message)}
          />
        {/if}
      {/if}
    </div>
  </div>
{/if}

<style>
  .empty {
    display: flex;
    align-items: center;
    justify-content: center;
    height: 100%;
    color: var(--text-muted);
    font-size: 14px;
  }

  .sql-layout {
    display: flex;
    flex-direction: column;
    height: 100%;
    overflow: hidden;
  }

  .editor-area {
    display: flex;
    flex-direction: column;
    flex-shrink: 0;
  }

  .editor-header {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 8px;
    border-bottom: 1px solid var(--border-color);
  }

  .hint {
    color: var(--text-muted);
    font-size: 11px;
    margin-right: auto;
  }

  .block-reason {
    color: var(--error);
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .editor-loading {
    display: flex;
    align-items: center;
    padding: 0 10px;
    height: 120px;
    color: var(--text-muted);
    font-size: 12px;
    border-bottom: 1px solid var(--border-color);
  }

  .history-btn {
    font-size: 12px;
    padding: 3px 10px;
  }

  .run-btn {
    background: var(--accent);
    color: var(--bg-primary);
    font-weight: 600;
    border: none;
    padding: 4px 16px;
  }

  .run-btn:hover {
    background: var(--accent-hover);
  }

  .run-btn:disabled {
    opacity: 0.5;
    cursor: default;
  }

  .cancel-btn {
    background: var(--error);
  }

  .cancel-btn:hover {
    background: var(--error);
    opacity: 0.85;
  }

  .history-panel {
    max-height: 200px;
    overflow-y: auto;
    border-bottom: 1px solid var(--border-color);
    background: var(--bg-secondary);
    flex-shrink: 0;
  }

  .history-title {
    padding: 6px 8px;
    font-size: 11px;
    font-weight: 600;
    color: var(--text-muted);
    text-transform: uppercase;
    border-bottom: 1px solid var(--border-color);
  }

  .history-hint {
    font-weight: 400;
    text-transform: none;
    opacity: 0.75;
    margin-left: 4px;
  }

  .history-empty {
    padding: 12px;
    color: var(--text-muted);
    font-size: 12px;
  }

  .history-entry {
    display: flex;
    gap: 8px;
    width: 100%;
    padding: 4px 8px;
    border: none;
    border-radius: 0;
    text-align: left;
    background: transparent;
    font-size: 12px;
    border-bottom: 1px solid var(--border-color);
  }

  .history-entry:hover {
    background: var(--bg-hover);
  }

  .history-entry.error {
    border-left: 3px solid var(--error);
  }

  .history-time {
    color: var(--text-muted);
    font-size: 10px;
    flex-shrink: 0;
    width: 70px;
  }

  .history-sql {
    font-family: monospace;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .result-area {
    flex: 1;
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }

  .result-error {
    padding: 8px 12px;
    background: rgba(243, 139, 168, 0.15);
    color: var(--error);
    font-family: monospace;
    font-size: 12px;
    border-bottom: 1px solid var(--error);
  }

  .result-info {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 4px 8px;
    color: var(--success);
    font-size: 12px;
    border-bottom: 1px solid var(--border-color);
    flex-shrink: 0;
  }

  .copy-email-btn {
    font-size: 11px;
    padding: 1px 8px;
  }

  .result-warning {
    padding: 4px 8px;
    background: rgba(249, 226, 175, 0.15);
    color: var(--warning);
    font-size: 12px;
    border-bottom: 1px solid var(--border-color);
    flex-shrink: 0;
  }
</style>
