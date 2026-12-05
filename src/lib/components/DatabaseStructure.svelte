<script lang="ts">
  import { getSchema, getColumns, type ColumnInfo, type SchemaEntry } from "#lib/ipc.ts";
  import { appState } from "#lib/store.svelte.ts";
  import { createAutoSelectFirstTable } from "./autoSelectFirstTable.svelte";
  import { createDbGenerationReset } from "./dbGenerationReset.svelte";
  import { createSessionOwnedRequest } from "./sessionOwnedRequest";

  let selectedTable = $state<string | null>(null);
  let columns = $state<ColumnInfo[]>([]);
  let columnsMessage = $state("");
  let schema = $state<SchemaEntry[]>([]);
  let schemaView = $state(false);

  // Re-fetch the schema on every open, same-path reopen included. Reading
  // dbOpenGeneration registers it as a dependency so reopening the already-open
  // file (which reopens the backend connection) re-runs loadSchema instead of
  // leaving the previous connection's schema on screen.
  $effect(() => {
    void appState.dbOpenGeneration;
    if (appState.dbPath) {
      void loadSchema();
    }
  });

  // Auto-select the only table for single-table databases — mirrors the
  // same affordance in BrowseData so users don't have to click the lone
  // table just to see its columns.
  const checkAutoSelect = createAutoSelectFirstTable((name) => void selectTable(name));

  // Each close, swap or same-path reopen retires the previous schema.
  const checkDbReset = createDbGenerationReset({
    getGeneration: () => appState.dbOpenGeneration,
    onReset: () => resetForNewDatabase(),
  });

  // Reset runs BEFORE checkAutoSelect in one effect so a single-table DB's
  // auto-selection is never clobbered by the reset that opening it triggered.
  $effect(() => {
    checkDbReset();
    checkAutoSelect();
  });

  function resetForNewDatabase() {
    selectedTable = null;
    columns = [];
    columnsMessage = "";
    schema = [];
  }

  // Publication ownership for the two async reads on this panel. Both used to
  // assign their response unconditionally, so a slow response could label one
  // table with another table's columns, and a response from a closed database
  // could repopulate a panel the session reset had just cleared. Each read gets
  // its own guard so they never supersede each other - see sessionOwnedRequest.
  const requestSchema = createSessionOwnedRequest<SchemaEntry[]>({
    getGeneration: () => appState.dbOpenGeneration,
    publish: (value) => {
      schema = value;
    },
    onError: (message) => {
      appState.error = message;
    },
  });
  const requestColumns = createSessionOwnedRequest<ColumnInfo[]>({
    getGeneration: () => appState.dbOpenGeneration,
    publish: (value) => {
      columns = value;
      columnsMessage = "";
    },
    onError: (message) => {
      columnsMessage = "Could not load columns.";
      appState.error = message;
    },
  });

  async function loadSchema() {
    await requestSchema(() => getSchema());
  }

  async function selectTable(name: string) {
    selectedTable = name;
    columns = [];
    columnsMessage = "Loading columns...";
    await requestColumns(() => getColumns(name));
  }

  function typeColor(t: string): string {
    const upper = t.toUpperCase();
    if (upper.includes("INT")) return "var(--accent)";
    if (upper.includes("TEXT") || upper.includes("CHAR") || upper.includes("CLOB"))
      return "var(--success)";
    if (upper.includes("REAL") || upper.includes("FLOAT") || upper.includes("DOUBLE"))
      return "var(--warning)";
    if (upper.includes("BLOB")) return "var(--error)";
    // DuckDB (Parquet) names: VARCHAR matches CHAR above, BIGINT and friends
    // INT. These are the ones the SQLite substrings miss.
    if (upper.includes("DECIMAL") || upper.includes("NUMERIC")) return "var(--warning)";
    return "var(--text-secondary)";
  }
</script>

{#if !appState.dbPath}
  <div class="empty">
    Open a SQLite database, or a Parquet, CSV or JSON file, to view its structure.
  </div>
{:else}
  <div class="structure-layout">
    <div class="toggle-bar">
      <button class:active={!schemaView} onclick={() => (schemaView = false)}>
        Tables & Columns
      </button>
      <button class:active={schemaView} onclick={() => (schemaView = true)}>
        Raw Schema (SQL)
      </button>
    </div>

    {#if schemaView}
      <div class="schema-list">
        {#each schema as entry, entryIdx (entryIdx)}
          {#if entry.sql}
            <div class="schema-entry">
              <div class="schema-header">
                <span class="schema-type">{entry.obj_type}</span>
                <span class="schema-name">{entry.name}</span>
              </div>
              <pre class="schema-sql">{entry.sql};</pre>
            </div>
          {/if}
        {/each}
      </div>
    {:else}
      <div class="tables-columns">
        <div class="table-list">
          <div class="section-title">Tables</div>
          {#each appState.tables as table (table.name)}
            <button
              class="table-item"
              class:selected={selectedTable === table.name}
              onclick={() => selectTable(table.name)}
            >
              <span class="table-name">{table.name}</span>
              <span class="row-count">
                {table.row_count < 0 ? "? rows" : `${table.row_count.toLocaleString()} rows`}
              </span>
            </button>
          {/each}
        </div>

        <div class="column-list">
          {#if selectedTable}
            <div class="section-title">Columns in "{selectedTable}"</div>
            <table>
              <thead>
                <tr>
                  <th>#</th>
                  <th>Name</th>
                  <th>Type</th>
                  <th>NOT NULL</th>
                  <th>Default</th>
                  <th>PK</th>
                </tr>
              </thead>
              <tbody>
                {#if columnsMessage}
                  <tr><td colspan="6"><span role="status">{columnsMessage}</span></td></tr>
                {/if}
                {#each columns as col, colIdx (colIdx)}
                  <tr>
                    <td class="cid">{col.cid}</td>
                    <td class="col-name">{col.name}</td>
                    <td>
                      <span class="type-badge" style="color: {typeColor(col.col_type)}">
                        {col.col_type || "ANY"}
                      </span>
                    </td>
                    <td class="center">{col.notnull ? "YES" : ""}</td>
                    <td class="default-val">{col.default_value ?? ""}</td>
                    <td class="center">{col.pk ? "PK" : ""}</td>
                  </tr>
                {/each}
              </tbody>
            </table>
          {:else}
            <div class="empty-columns">Select a table to view its columns.</div>
          {/if}
        </div>
      </div>
    {/if}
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

  .structure-layout {
    display: flex;
    flex-direction: column;
    height: 100%;
  }

  .toggle-bar {
    display: flex;
    gap: 4px;
    padding: 8px 12px;
    border-bottom: 1px solid var(--border-color);
  }

  .toggle-bar button {
    font-size: 12px;
    padding: 3px 12px;
  }

  .toggle-bar button.active {
    background: var(--accent);
    color: var(--bg-primary);
  }

  .tables-columns {
    display: flex;
    flex: 1;
    overflow: hidden;
  }

  .table-list {
    width: 260px;
    border-right: 1px solid var(--border-color);
    overflow-y: auto;
    flex-shrink: 0;
  }

  .section-title {
    padding: 8px 12px;
    font-size: 11px;
    font-weight: 600;
    color: var(--text-muted);
    text-transform: uppercase;
    letter-spacing: 0.5px;
  }

  .table-item {
    display: flex;
    justify-content: space-between;
    width: 100%;
    padding: 6px 12px;
    border: none;
    border-radius: 0;
    text-align: left;
    background: transparent;
  }

  .table-item:hover {
    background: var(--bg-hover);
  }

  .table-item.selected {
    background: var(--bg-tertiary);
    border-left: 3px solid var(--accent);
  }

  .table-name {
    font-weight: 500;
  }

  .row-count {
    color: var(--text-muted);
    font-size: 11px;
  }

  .column-list {
    flex: 1;
    overflow: auto;
    padding: 0;
  }

  .cid {
    color: var(--text-muted);
    width: 30px;
  }

  .col-name {
    font-weight: 500;
  }

  .type-badge {
    font-family: "Cascadia Code", "Fira Code", monospace;
    font-size: 12px;
  }

  .center {
    text-align: center;
  }

  .default-val {
    color: var(--text-secondary);
    font-family: monospace;
    font-size: 12px;
  }

  .empty-columns {
    display: flex;
    align-items: center;
    justify-content: center;
    height: 100%;
    color: var(--text-muted);
  }

  .schema-list {
    flex: 1;
    overflow-y: auto;
    padding: 12px;
  }

  .schema-entry {
    margin-bottom: 16px;
  }

  .schema-header {
    margin-bottom: 4px;
  }

  .schema-type {
    display: inline-block;
    padding: 1px 6px;
    background: var(--bg-tertiary);
    border-radius: 3px;
    font-size: 10px;
    text-transform: uppercase;
    color: var(--accent);
    margin-right: 8px;
  }

  .schema-name {
    font-weight: 600;
  }

  .schema-sql {
    background: var(--bg-input);
    padding: 8px 12px;
    border-radius: 4px;
    font-family: "Cascadia Code", "Fira Code", monospace;
    font-size: 12px;
    white-space: pre-wrap;
    word-break: break-all;
    color: var(--text-secondary);
    border: 1px solid var(--border-color);
  }
</style>
