<script lang="ts">
  import { onDestroy, tick, untrack } from "svelte";
  import { createCellSelection, createViewChangeDetector } from "./cellSelection.svelte";
  import { createDragReorder } from "./dragReorder.svelte";
  import { buildSelectionData, type SelectionData } from "./selectionData";
  import type { RowCountState } from "./browseQuery.svelte";
  import {
    beginClipboardCopy,
    serializeClipboardTable,
    writeClipboardTable,
  } from "./clipboardTable";
  import { buildSelectionStats, DEFAULT_MAX_STATS_ROWS } from "./selectionStats";
  import {
    buildGridTemplate,
    rowIndexToVirtualTop,
    scrollTopToRevealRow,
    virtualScrollGeometry,
    virtualScrollTopToDataScroll,
    visibleRowIndices as getVisibleRowIndices,
  } from "./gridGeometry";
  import { shouldHandleWindowCopy } from "./copyGate";
  import { pinGlyphPath } from "./pinGlyph";
  import ContextMenu from "./ContextMenu.svelte";
  import { pinToggleLabel, type PinState } from "./pinLabel";
  import { filterAfterListPaste, hasIncompleteOperator } from "./filterOperators";
  import { findCell, makeCellMatcher, type FindDirection } from "./gridFind";

  const ROW_HEIGHT = 26;
  const OVERSCAN = 20;
  const MAX_SCROLL_SPACER_HEIGHT = 20_000_000;

  type GridMode =
    | { kind: "static"; rows: (string | null)[][] }
    | {
        kind: "virtual";
        totalRows: number;
        /** Render read: a miss schedules a background chunk fetch. */
        getRow: (index: number) => (string | null)[] | null;
        /** Cached-only read: never fetches. Used by the statistics bar. */
        peekRow: (index: number) => (string | null)[] | null;
        getRows: (start: number, end: number) => Promise<(string | null)[][]>;
        /** Rows this pass rendered, so a chunk scrolled past is not fetched. */
        setVisibleWindow: (firstRow: number, lastRow: number) => void;
        /** Bumped when a chunk lands; the statistics bar recomputes on it. */
        rowsVersion: number;
        /** Changes whenever the view (table, filters, sort, session) is
         *  reloaded. A find that sees it change stops instead of selecting a
         *  cell in a view it did not search. */
        viewToken: () => number;
        /** Only a known count permits operations over the entire view. */
        countState: RowCountState;
      };

  // Props. The grid runs in two modes: mode.kind === "virtual" (BrowseData,
  // which wires up all three optional groups below) and "static" (ExecuteSQL,
  // which wires up none of them). A group's presence/absence therefore *is* the
  // virtual-vs-static feature contract, made explicit instead of implied by a
  // flat wall of 20+ optional props:
  //   - filtering: the column-filter row (input + regex toggle).
  //   - columnOps: hide / color / reorder / resize / auto-fit management.
  //   - pinning:   pinned (persistent) filter affordances.
  // Static mode supports none of these; it uses only the core props below
  // (columns, mode, columnColors, sort*, onExport/onNotice/onError, locateRequest).

  /** Column-filter row: live filter values + edit callbacks. */
  interface FilteringProps {
    columnFilters?: Record<string, { value: string; is_regex: boolean }>;
    onFilterInput?: (col: string, value: string) => void;
    onToggleRegex?: (col: string) => void;
    /** Replaces a column's filter outright (value and mode), e.g. after a list paste. */
    onSetFilter?: (col: string, filter: { value: string; is_regex: boolean }) => void;
  }
  /** Column management: hide/color/reorder plus persisted widths (px). */
  interface ColumnOpsProps {
    onHideColumn?: (col: string) => void;
    onSetColumnColor?: (col: string, color: string) => void;
    onReorderColumn?: (fromCol: string, toCol: string) => void;
    colorPresets?: string[];
    // Drives initial layout; emits back via `onResizeColumn` on drag-end.
    initialColumnWidths?: Record<string, number>;
    onResizeColumn?: (col: string, width: number) => void;
    onResetColumnWidths?: () => void;
  }
  /** Pinned (persistent) filter state + its three toggle/revert/clear actions. */
  interface PinningProps {
    pinStates?: Record<string, PinState>;
    onTogglePinFilter?: (col: string) => void;
    onRevertFilter?: (col: string) => void;
    onClearFilter?: (col: string) => void;
  }

  interface Props {
    columns: string[];
    mode: GridMode;
    // Core (both modes): column colors + sort state/callback.
    columnColors?: Record<string, string>;
    sortColumn?: string | null;
    sortAsc?: boolean;
    onSort?: (col: string) => void;
    // Feature groups (virtual mode only; see the note above).
    filtering?: FilteringProps;
    columnOps?: ColumnOpsProps;
    pinning?: PinningProps;
    // Core (both modes): export selected cells + notice/error reporting. Owners
    // provide the app-level backend call so this grid stays a presentational leaf.
    onExport?: (data: SelectionData) => Promise<void>;
    onNotice?: (message: string) => void;
    onError?: (message: string) => void;
    // Locate-column signal. Bumping `n` re-triggers the effect for the same
    // column (e.g. user invokes Find on the same column twice).
    locateRequest?: { col: string; n: number } | null;
  }

  let {
    columns,
    mode,
    columnColors = {},
    sortColumn = null,
    sortAsc = true,
    onSort = undefined,
    filtering = undefined,
    columnOps = undefined,
    pinning = undefined,
    onExport = undefined,
    onNotice = undefined,
    onError = undefined,
    locateRequest = null,
  }: Props = $props();

  function pinStateOf(col: string): PinState {
    const states = pinning?.pinStates;
    return states && Object.hasOwn(states, col) ? states[col] : "none";
  }

  function filterFor(col: string) {
    const filters = filtering?.columnFilters;
    return filters && Object.hasOwn(filters, col) ? filters[col] : undefined;
  }

  function incompleteFilter(col: string) {
    const f = filterFor(col);
    return f && hasIncompleteOperator(f.value, f.is_regex);
  }

  // A pasted multi-line list becomes a regex matching any of its lines; see
  // filterAfterListPaste. Anything else is left to the input's own paste.
  function handleFilterPaste(e: ClipboardEvent, col: string) {
    const onSetFilter = filtering?.onSetFilter;
    if (!onSetFilter) return;
    const input = e.currentTarget as HTMLInputElement;
    const next = filterAfterListPaste(
      filterFor(col),
      input.selectionStart,
      input.selectionEnd,
      e.clipboardData?.getData("text/plain") ?? "",
    );
    if (next === null) return;
    e.preventDefault();
    onSetFilter(col, next);
  }

  let showFilters = $derived(filtering?.columnFilters != null);
  let stickyHeight = $state(0);

  let rowCount = $derived(mode.kind === "virtual" ? mode.totalRows : mode.rows.length);
  let scrollGeometry = $derived(
    virtualScrollGeometry({
      rowCount,
      rowHeight: ROW_HEIGHT,
      maxSpacerHeight: MAX_SCROLL_SPACER_HEIGHT,
    }),
  );

  function getRowData(index: number): (string | null)[] | null {
    if (mode.kind === "virtual") return mode.getRow(index);
    return mode.rows[index] ?? null;
  }

  /** Cached-only read. MUST be what any non-render computation uses: see the
   *  selection-statistics block below. */
  function peekRowData(index: number): (string | null)[] | null {
    if (mode.kind === "virtual") return mode.peekRow(index);
    return mode.rows[index] ?? null;
  }

  // Scroll state
  let scrollTop = $state(0);
  let viewportHeight = $state(600);
  const dataViewportHeight = $derived(Math.max(0, viewportHeight - stickyHeight));
  let scrollContainer: HTMLDivElement | undefined = $state();

  // Scroll is coalesced to one frame. A trackpad or a smooth-scrolling wheel
  // fires scroll events far faster than the grid can render, and each one wrote
  // `scrollTop` -- a `$state` every visible row depends on -- so the whole
  // virtual window (and every getRow miss under it) was recomputed per event
  // rather than per frame.
  let scrollFrame: number | null = null;
  let pendingScrollTop = 0;

  function handleScroll(e: Event) {
    pendingScrollTop = (e.target as HTMLDivElement).scrollTop;
    if (scrollFrame !== null) return;
    const schedule =
      typeof requestAnimationFrame === "function"
        ? requestAnimationFrame
        : (fn: FrameRequestCallback) => setTimeout(() => fn(0), 16) as unknown as number;
    scrollFrame = schedule(() => {
      scrollFrame = null;
      scrollTop = pendingScrollTop;
    });
  }

  function visibleRowIndices(): number[] {
    const indices = getVisibleRowIndices({
      rowCount,
      rowHeight: ROW_HEIGHT,
      scrollTop: virtualScrollTopToDataScroll(scrollTop, scrollGeometry, dataViewportHeight),
      stickyHeight,
      viewportHeight,
      overscan: OVERSCAN,
    });
    // Tell the row source what is actually on screen. Called from the render
    // pass and writes only plain (non-reactive) state on the other side, the
    // same discipline `touchRecency` follows there.
    if (mode.kind === "virtual" && indices.length > 0) {
      mode.setVisibleWindow(indices[0], indices[indices.length - 1]);
    }
    return indices;
  }

  // Column widths — plain object, not reactive. The `$effect` below seeds
  // this from `initialColumnWidths` so a reopened table reuses prior sizing.
  // SQL aliases can repeat. Only Browse persists widths by column name.
  const widthKeys = $derived(mode.kind === "static" ? columns.map((_, i) => String(i)) : columns);
  let columnWidths: Record<string, number> = {};
  let gridContainer: HTMLDivElement | undefined = $state();

  function syncGridTplToDOM() {
    if (gridContainer) {
      gridContainer.style.setProperty("--grid-tpl", buildGridTemplate(widthKeys, columnWidths));
    }
  }

  // Column resize
  let resizeCol: string | null = null;
  let resizeStartX = 0;
  let resizeStartW = 0;

  function onResizeStart(e: MouseEvent, col: string) {
    e.preventDefault();
    e.stopPropagation();
    resizeCol = col;
    resizeStartX = e.clientX;
    const header = (e.target as HTMLElement).parentElement;
    resizeStartW = header ? header.getBoundingClientRect().width : 150;
    document.addEventListener("mousemove", onResizeMove);
    document.addEventListener("mouseup", onResizeEnd);
  }

  function onResizeMove(e: MouseEvent) {
    if (resizeCol === null) return;
    columnWidths = {
      ...columnWidths,
      [resizeCol]: Math.max(50, resizeStartW + (e.clientX - resizeStartX)),
    };
    syncGridTplToDOM();
  }

  function onResizeEnd() {
    // Persist the final width once the drag ends (avoids thrashing
    // saveViewConfig on every mousemove).
    if (resizeCol !== null) {
      const w = columnWidths[resizeCol];
      if (w) columnOps?.onResizeColumn?.(resizeCol, Math.round(w));
    }
    resizeCol = null;
    document.removeEventListener("mousemove", onResizeMove);
    document.removeEventListener("mouseup", onResizeEnd);
  }

  // Selection (extracted to cellSelection.ts)
  const selection = createCellSelection();
  const sel = $derived(selection.sel);

  // A selection names cells of one view, so a new view drops it; see
  // createViewChangeDetector for what a stale one broke. The virtual-mode
  // token (the virtualRows epoch) is plain state, so the effect depends on
  // `rowsVersion`, which every reload and reset bumps when it clears the
  // cache, and reads the token untracked. Chunk arrivals bump it too and are
  // filtered out by the token comparison. The write happens here, in an
  // effect, never in a `$derived` or a template read.
  function viewIdentity(): unknown {
    return mode.kind === "virtual" ? mode.viewToken() : mode.rows;
  }

  const viewChanged = createViewChangeDetector();
  $effect(() => {
    void (mode.kind === "virtual" ? mode.rowsVersion : mode.rows);
    const cols = columns;
    const token = untrack(viewIdentity);
    if (viewChanged(token, cols)) {
      untrack(() => selection.clear());
      findStatus = "";
    }
  });

  function countIsProvisional(): boolean {
    return mode.kind === "virtual" && mode.countState !== "known";
  }

  // Selection statistics are an explicit, debounced computation over CACHED
  // rows -- never a `$derived` reading `getRowData`.
  //
  // As a derived it called `getRow`, which starts an IPC fetch on a cache miss.
  // So Ctrl+A on a numeric table walked: derived runs, misses at the first
  // unloaded row, fires a fetch, returns "pending"; the chunk lands, the
  // derived re-runs, walks to the next missing chunk, fires again -- up to 200
  // chunks serially, rescanning up to 100k rows each time, to produce a
  // Sum/Avg the user did not ask to wait for. `peekRowData` cannot do that:
  // it reports `numericPending` for a row that is not loaded and stops.
  //
  // `selStats` is written from a timer callback, which is outside the effect's
  // tracked scope, and the effect never reads it -- so this cannot become the
  // self-triggering shape that produced `effect_update_depth_exceeded` in
  // 26.7.5.
  const STATS_DEBOUNCE_MS = 80;
  let selStats = $state<ReturnType<typeof buildSelectionStats>>(null);
  let statsTimer: ReturnType<typeof setTimeout> | null = null;

  $effect(() => {
    // Recompute when the selection changes, and again as chunks arrive.
    void selection.sel;
    void (mode.kind === "virtual" ? mode.rowsVersion : mode.rows);
    if (statsTimer) clearTimeout(statsTimer);
    statsTimer = setTimeout(() => {
      statsTimer = null;
      selStats = buildSelectionStats({
        selection: selection.sel,
        getRow: peekRowData,
        isSelected: selection.isSelected,
        selectedRowCount: selection.selectedRowCount,
        selectedColumnCount: selection.selectedColumnCount,
        hasMultipleSelectedCells: selection.hasMultipleSelectedCells,
      });
    }, STATS_DEBOUNCE_MS);
  });

  const statFormat = new Intl.NumberFormat(undefined, { maximumSignificantDigits: 15 });
  const smallStatFormat = new Intl.NumberFormat(undefined, {
    notation: "scientific",
    maximumSignificantDigits: 15,
  });

  function fmtNum(n: number): string {
    if (Number.isInteger(n)) return n.toLocaleString();
    return (Math.abs(n) < 1e-6 ? smallStatFormat : statFormat).format(n);
  }

  // Context menu
  let ctxMenu = $state<{ x: number; y: number } | null>(null);
  let copying = $state(false);
  let exporting = $state(false);
  let materializingSelection = $derived(copying || exporting);

  function handleContextMenu(e: MouseEvent, rowIdx: number) {
    const pos = selection.handleContextMenu(e, rowIdx);
    if (pos) ctxMenu = pos;
  }

  function closeContextMenu() {
    ctxMenu = null;
  }

  const MAX_COPY_ROWS = 100_000;

  let disposed = false;
  async function materializeSelection() {
    const source = viewIdentity();
    const headers = columns;
    const data = await buildSelectionData({
      ...selection.snapshot(),
      columns,
      getRow: getRowData,
      getRows: mode.kind === "virtual" ? mode.getRows : undefined,
      maxRows: MAX_COPY_ROWS,
    });
    // Export reads the current column types. A completed range from a replaced
    // table must never reach that callback under the new table's schema.
    return !disposed && viewIdentity() === source && columns === headers ? data : null;
  }

  let copyRequest = 0;
  async function copySelection(withHeaders: boolean) {
    const request = ++copyRequest;
    const publish = beginClipboardCopy();
    copying = true;
    try {
      const data = await materializeSelection();
      if (!data || request !== copyRequest) return;
      // Serialization is delegated because it is not a join: a cell holding a
      // tab or a newline used to become extra spreadsheet columns or rows while
      // the copy reported success. See clipboardTable.ts.
      const copied = await publish(() =>
        writeClipboardTable(
          serializeClipboardTable(withHeaders ? data.headers : null, data.rows),
          navigator.clipboard,
        ),
      );
      if (!copied) return;
      if (data.truncated) {
        onNotice?.(
          `Selection copied with the first ${data.rows.length.toLocaleString()} selected row(s) only.`,
        );
      }
      ctxMenu = null;
    } catch (e) {
      if (request === copyRequest) onError?.(String(e));
    } finally {
      if (request === copyRequest) copying = false;
    }
  }

  async function exportSelection() {
    if (!onExport) return;
    exporting = true;
    try {
      const data = await materializeSelection();
      if (!data) return;
      await onExport(data);
      ctxMenu = null;
    } catch (e) {
      onError?.(String(e));
    } finally {
      exporting = false;
    }
  }

  // Re-seed column widths when the column set changes (table switch / new
  // file) or when initialColumnWidths is updated externally (e.g. auto-fit).
  // Drag-end saves cause a harmless resync (same values) — acceptable cost
  // for letting auto-size updates propagate without an extra signalling prop.
  $effect(() => {
    void columns;
    columnWidths = { ...(columnOps?.initialColumnWidths ?? {}) };
    void tick().then(syncGridTplToDOM);
  });

  // Locate-column: scroll the requested header into horizontal view and
  // pulse a flash overlay on it. Triggered by parent bumping locateRequest.n;
  // tick() lets a just-unhidden column render before we query the DOM.
  // We track the previously-flashed header so a rapid second locate doesn't
  // leave the first header stuck with the class (the timer for it would have
  // been cleared by the new invocation).
  let flashTimer: ReturnType<typeof setTimeout> | null = null;
  let lastLocatedHeader: HTMLElement | null = null;
  $effect(() => {
    if (!locateRequest) return;
    const target = locateRequest.col;
    void locateRequest.n;
    void tick().then(() => {
      if (!gridContainer) return;
      const idx = columns.indexOf(target);
      if (idx < 0) return;
      const header = gridContainer.querySelector<HTMLElement>(`.col-header[data-colidx="${idx}"]`);
      if (!header) return;
      if (lastLocatedHeader && lastLocatedHeader !== header) {
        lastLocatedHeader.classList.remove("locate-flash");
      }
      header.scrollIntoView({ inline: "center", block: "nearest", behavior: "auto" });
      header.classList.remove("locate-flash");
      // Force reflow so the animation restarts even if class was just removed
      void header.offsetWidth;
      header.classList.add("locate-flash");
      lastLocatedHeader = header;
      if (flashTimer) clearTimeout(flashTimer);
      flashTimer = setTimeout(() => header.classList.remove("locate-flash"), 1100);
    });
  });

  onDestroy(() => {
    disposed = true;
    document.removeEventListener("mousemove", onResizeMove);
    document.removeEventListener("mouseup", onResizeEnd);
    selection.cleanup();
    reorder.destroy();
    if (flashTimer) clearTimeout(flashTimer);
    if (statsTimer) clearTimeout(statsTimer);
    if (scrollFrame !== null && typeof cancelAnimationFrame === "function") {
      cancelAnimationFrame(scrollFrame);
    }
  });

  function getColor(col: string): string {
    return Object.hasOwn(columnColors, col) ? columnColors[col] : "";
  }

  // Header context menu (color/hide)
  let headerCtx = $state<{ x: number; y: number; col: string } | null>(null);

  function handleHeaderContextMenu(e: MouseEvent, col: string) {
    e.preventDefault();
    e.stopPropagation();
    headerCtx = { x: e.clientX, y: e.clientY, col };
  }

  function closeHeaderCtx() {
    headerCtx = null;
  }

  // Copies the name exactly as the header shows it, unquoted: the usual target
  // is a filter, a spreadsheet or a message, not an SQL identifier.
  async function copyColumnName(col: string) {
    closeHeaderCtx();
    try {
      const publish = beginClipboardCopy();
      await publish(() => navigator.clipboard.writeText(col));
    } catch (e) {
      onError?.(String(e));
    }
  }

  // Find in grid (see gridFind.ts). Only the match itself is highlighted, by
  // selecting it, so the search adds no per-cell render work.
  const FIND_BLOCK_ROWS = 2000;
  const FIND_PROGRESS_DELAY_MS = 300;
  let findOpen = $state(false);
  let findQuery = $state("");
  let findStatus = $state("");
  let findBusy = $state(false);
  let findInput: HTMLInputElement | undefined = $state();
  // Plain counter: a search that is no longer the latest one publishes nothing.
  let findSearchId = 0;

  function openFind() {
    findOpen = true;
    void tick().then(() => {
      findInput?.focus();
      findInput?.select();
    });
  }

  function cancelFind() {
    findSearchId++;
    findBusy = false;
  }

  function closeFind() {
    cancelFind();
    findOpen = false;
    findStatus = "";
    scrollContainer?.focus();
  }

  async function runFind(direction: FindDirection) {
    if (findQuery.trim() === "") {
      openFind();
      return;
    }
    const myId = ++findSearchId;
    // Everything the search depends on is captured now; if any of it changes
    // while the search runs, the search stops instead of publishing.
    const m = mode;
    const cols = columns;
    const total = rowCount;
    const token = viewIdentity();
    const isCancelled = () => myId !== findSearchId || viewIdentity() !== token || columns !== cols;
    const loadRows =
      m.kind === "virtual"
        ? m.getRows
        : (first: number, last: number) => Promise.resolve(m.rows.slice(first, last + 1));
    const startedAt = Date.now();
    findBusy = true;
    findStatus = "";
    try {
      const result = await findCell({
        rowCount: total,
        colCount: cols.length,
        start: sel ? { row: sel.r0, col: sel.c0 } : null,
        direction,
        matches: makeCellMatcher(findQuery),
        loadRows,
        blockRows: FIND_BLOCK_ROWS,
        isCancelled,
        isCountPending: countIsProvisional,
        currentRowCount: () => rowCount,
        onProgress: (searched) => {
          if (myId !== findSearchId || Date.now() - startedAt < FIND_PROGRESS_DELAY_MS) return;
          findStatus = `Searching... row ${searched.toLocaleString()} of ${total.toLocaleString()}`;
        },
      });
      if (myId !== findSearchId) return;
      if (result.kind === "cancelled") {
        findStatus = "Search stopped: the view changed.";
      } else if (result.kind === "incomplete") {
        findStatus =
          mode.kind === "virtual" && mode.countState === "failed"
            ? "Search incomplete. Retry the row count to search all rows."
            : "Still counting rows. Search again when the count is in.";
      } else if (result.kind === "none") {
        findStatus = "No match";
      } else {
        selection.setSelection(
          { row: result.row, col: result.col },
          { row: result.row, col: result.col },
        );
        revealCell(result.row, result.col);
        findStatus = result.wrapped
          ? direction === 1
            ? "Wrapped to top"
            : "Wrapped to bottom"
          : "";
      }
    } catch {
      if (myId !== findSearchId) return;
      // A chunk failure is already on the error banner (virtualRows reports
      // it); the bar only has to say the search did not cover every row.
      findStatus = isCancelled()
        ? "Search stopped: the view changed."
        : "Search stopped: some rows could not be loaded.";
    } finally {
      if (myId === findSearchId) findBusy = false;
    }
  }

  // Scrolls so the cell is fully visible: vertically through the (possibly
  // compressed) spacer geometry, horizontally by hand, because scrollIntoView
  // would also scroll the overflow:hidden ancestors.
  function revealCell(row: number, col: number) {
    const viewport = scrollContainer;
    if (!viewport) return;
    const next = scrollTopToRevealRow({
      row,
      rowHeight: ROW_HEIGHT,
      geometry: scrollGeometry,
      viewportHeight,
      stickyHeight,
      scrollTop: viewport.scrollTop,
    });
    if (next !== null) {
      viewport.scrollTop = next;
      pendingScrollTop = next;
      scrollTop = next;
    }
    const header = gridContainer?.querySelector<HTMLElement>(`.col-header[data-colidx="${col}"]`);
    if (!header) return;
    const h = header.getBoundingClientRect();
    const v = viewport.getBoundingClientRect();
    const rowNumWidth = viewport.querySelector<HTMLElement>(".row-num-header")?.offsetWidth ?? 0;
    const viewLeft = v.left + rowNumWidth;
    const viewRight = v.left + viewport.clientWidth;
    if (h.left < viewLeft) viewport.scrollLeft -= viewLeft - h.left;
    else if (h.right > viewRight)
      viewport.scrollLeft += Math.min(h.right - viewRight, h.left - viewLeft);
  }

  function handleFindInputKeydown(e: KeyboardEvent) {
    if (e.key === "Enter") {
      e.preventDefault();
      void runFind(e.shiftKey ? -1 : 1);
    } else if (e.key === "Escape") {
      e.preventDefault();
      closeFind();
    }
  }

  // Ctrl/Cmd+F opens the bar; F3 / Ctrl+G go to the next match, with Shift to
  // the previous one. Window-level like Ctrl+C, and only for the grid that is
  // on screen: Browse and SQL each keep a mounted grid. A key the SQL editor
  // already handled (CodeMirror has its own search) arrives defaultPrevented.
  function handleFindKeydown(e: KeyboardEvent) {
    if (e.defaultPrevented || gridContainer?.offsetParent == null) return;
    const mod = e.ctrlKey || e.metaKey;
    const key = e.key.toLowerCase();
    if (mod && !e.shiftKey && !e.altKey && key === "f") {
      e.preventDefault();
      openFind();
    } else if (e.key === "F3" || (mod && !e.altKey && key === "g")) {
      e.preventDefault();
      void runFind(e.shiftKey ? -1 : 1);
    } else if (e.key === "Escape" && findBusy) {
      cancelFind();
      findStatus = "Search cancelled";
    }
  }

  // Header mouse-based reorder (extracted to dragReorder.ts)
  const reorder = createDragReorder(
    () => columns,
    () => columnOps?.onReorderColumn,
  );

  function handleGridKeydown(e: KeyboardEvent) {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a") {
      // Let inputs/textareas handle Ctrl+A natively (select all text)
      const tag = (e.target as HTMLElement)?.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA") return;
      e.preventDefault();
      // While the count runs, rowCount is at most one chunk: selecting
      // 0..rowCount-1 would silently select only the rows loaded so far.
      if (countIsProvisional()) {
        onNotice?.(
          mode.kind === "virtual" && mode.countState === "failed"
            ? "Retry the row count to select all rows."
            : "Still counting rows. Select all again when the count is in.",
        );
        return;
      }
      if (rowCount > 0 && columns.length > 0) {
        selection.setSelection({ row: 0, col: 0 }, { row: rowCount - 1, col: columns.length - 1 });
      }
    }
  }

  // Ctrl+C copies the active selection. Attached at window level because the
  // viewport isn't focusable — clicking a cell doesn't move focus there, so a
  // listener on the viewport never sees the keystroke. We gate on "selection
  // exists" and "not typing in an input" to avoid clobbering native copy
  // behavior inside filter inputs, SQL editor, etc.
  function handleWindowKeydown(e: KeyboardEvent) {
    // Case-insensitive: with Caps Lock on (or Shift held), the webview reports
    // e.key as 'C', which a bare `!== 'c'` would wrongly reject.
    if (!(e.ctrlKey || e.metaKey) || e.key.toLowerCase() !== "c") return;
    const active = document.activeElement as HTMLElement | null;
    const textSel = window.getSelection();
    if (
      !shouldHandleWindowCopy({
        hasSelection: selection.sel != null,
        targetTag: (e.target as HTMLElement)?.tagName,
        isContentEditable: active?.isContentEditable ?? false,
        hasTextSelection: textSel != null && textSel.toString().length > 0,
        gridVisible: gridContainer?.offsetParent != null,
      })
    )
      return;
    e.preventDefault();
    void copySelection(false);
  }

  function handleHeaderKeydown(e: KeyboardEvent, col: string) {
    if (!onSort) return;
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      onSort(col);
    }
  }

  // Pin button context menu (right-click on a filter pin)
  let pinCtx = $state<{ x: number; y: number; col: string } | null>(null);

  function handlePinContextMenu(e: MouseEvent, col: string) {
    e.preventDefault();
    e.stopPropagation();
    pinCtx = { x: e.clientX, y: e.clientY, col };
  }
  function closePinCtx() {
    pinCtx = null;
  }
</script>

<svelte:window
  onkeydown={(e) => {
    handleWindowKeydown(e);
    handleFindKeydown(e);
  }}
/>

<div class="grid-container" bind:this={gridContainer}>
  {#if findOpen}
    <div class="find-bar" role="search">
      <input
        bind:this={findInput}
        bind:value={findQuery}
        oninput={() => {
          cancelFind();
          findStatus = "";
        }}
        onkeydown={handleFindInputKeydown}
        class="find-input"
        type="text"
        placeholder="Find in visible columns"
        aria-label="Find in grid"
      />
      <button
        class="find-btn"
        onclick={() => runFind(-1)}
        disabled={findQuery.trim() === ""}
        title="Previous match (Shift+F3)"
      >
        Previous
      </button>
      <button
        class="find-btn"
        onclick={() => runFind(1)}
        disabled={findQuery.trim() === ""}
        title="Next match (F3)"
      >
        Next
      </button>
      <span class="find-status">{findStatus}</span>
      <button
        class="find-btn find-close"
        onclick={closeFind}
        title="Close (Esc)"
        aria-label="Close find"
      >
        &times;
      </button>
    </div>
  {/if}
  <div
    class="scroll-viewport"
    role="grid"
    tabindex="0"
    bind:this={scrollContainer}
    bind:clientHeight={viewportHeight}
    onscroll={handleScroll}
    onkeydown={handleGridKeydown}
  >
    <!-- Sticky header stack: header row + (optional) filter row pinned together
         to avoid 1px subpixel drift between two independently-sticky elements -->
    <div class="sticky-header" bind:clientHeight={stickyHeight}>
      <div class="grid-row header-row" role="row">
        <div class="grid-cell row-num-header" role="columnheader">#</div>
        {#each columns as col, colIdx (colIdx)}
          <div
            class="grid-cell col-header"
            role="columnheader"
            tabindex={onSort ? 0 : -1}
            aria-sort={sortColumn === col ? (sortAsc ? "ascending" : "descending") : "none"}
            class:sortable={onSort != null}
            class:has-active-filter={(filterFor(col)?.value ?? "").trim() !== ""}
            class:crosshair={selection.colSelected(colIdx)}
            class:drag-over-header={reorder.reorderOverCol === col && reorder.reorderCol !== col}
            class:dragging={reorder.reorderCol === col}
            data-colidx={colIdx}
            onclick={() => {
              if (reorder.consumeReorder()) return;
              onSort?.(col);
            }}
            onkeydown={(e) => handleHeaderKeydown(e, col)}
            oncontextmenu={(e) => handleHeaderContextMenu(e, col)}
            onmousedown={(e) =>
              columnOps?.onReorderColumn ? reorder.onMouseDown(e, col) : undefined}
            style={getColor(col) ? `background: ${getColor(col)};` : ""}
          >
            <span class="cell-text">{col}</span>{#if pinStateOf(col) !== "none"}<span
                class="header-pin-glyph"
                class:modified={pinStateOf(col) === "modified"}
                title={pinStateOf(col) === "modified"
                  ? "Pinned filter (modified)"
                  : "Pinned filter"}
              >
                <svg viewBox="0 0 16 16" width="9" height="9" aria-hidden="true">
                  <path
                    d={pinGlyphPath}
                    fill="currentColor"
                    stroke="currentColor"
                    stroke-width="1.2"
                    stroke-linejoin="round"
                  />
                </svg>
              </span>{/if}{#if sortColumn === col}<span class="sort-indicator">
                {sortAsc ? " \u25B2" : " \u25BC"}
              </span>{/if}
            <!-- svelte-ignore a11y_no_static_element_interactions -->
            <!-- svelte-ignore a11y_click_events_have_key_events -->
            <div
              class="resize-handle"
              onmousedown={(e) => onResizeStart(e, widthKeys[colIdx])}
              onclick={(e) => e.stopPropagation()}
            ></div>
          </div>
        {/each}
      </div>

      {#if showFilters}
        <div class="grid-row filter-row" role="row" tabindex="-1">
          <div class="grid-cell row-num-header" role="gridcell" tabindex="-1"></div>
          {#each columns as col, colPos (colPos)}
            {@const f = filterFor(col)}
            {@const ps = pinStateOf(col)}
            <div class="grid-cell filter-cell" role="gridcell" tabindex="-1" data-pin-state={ps}>
              <input
                type="text"
                class="col-filter-input"
                placeholder="Filter..."
                value={f?.value ?? ""}
                oninput={(e) =>
                  filtering?.onFilterInput?.(col, (e.target as HTMLInputElement).value)}
                onpaste={(e) => handleFilterPaste(e, col)}
              />
              <button
                class="regex-toggle"
                class:active={f?.is_regex ?? false}
                title={f?.is_regex
                  ? "Regex mode (e.g. foo|bar matches either). Pasting a multi-line list matches any line."
                  : "Text mode — use ; for OR (foo;bar). Toggle for regex (foo|bar). Pasting a multi-line list switches to regex and matches any line."}
                onclick={() => filtering?.onToggleRegex?.(col)}
              >
                .*
              </button>
              {#if pinning?.onTogglePinFilter}
                <button
                  class="pin-btn filter-pin-btn"
                  data-pin-state={ps}
                  aria-disabled={incompleteFilter(col)}
                  title={incompleteFilter(col)
                    ? "Complete the filter before saving"
                    : ps === "pinned"
                      ? "Filter is saved — click to unpin"
                      : ps === "modified"
                        ? "Saved filter exists — click to update, right-click to revert"
                        : "Save filter as default for this column"}
                  onclick={() => {
                    if (!incompleteFilter(col)) pinning?.onTogglePinFilter?.(col);
                  }}
                  oncontextmenu={(e) => handlePinContextMenu(e, col)}
                  aria-label="Pin column filter"
                >
                  <svg viewBox="0 0 16 16" width="11" height="11" aria-hidden="true">
                    <path
                      d={pinGlyphPath}
                      fill={ps === "none" ? "none" : "currentColor"}
                      stroke="currentColor"
                      stroke-width="1.2"
                      stroke-linejoin="round"
                    />
                  </svg>
                </button>
              {/if}
            </div>
          {/each}
        </div>
      {/if}
    </div>

    <!-- Data rows -->
    <div class="scroll-spacer" style="height: {scrollGeometry.spacerHeight}px;">
      {#each visibleRowIndices() as rowIdx (rowIdx)}
        {@const row = getRowData(rowIdx)}
        {@const rowInSel = selection.rowSelected(rowIdx)}
        <div
          class="grid-row data-row"
          role="row"
          tabindex="-1"
          style="position: absolute; top: {rowIndexToVirtualTop(
            rowIdx,
            ROW_HEIGHT,
            scrollGeometry,
            dataViewportHeight,
            scrollTop,
          )}px; height: {ROW_HEIGHT}px; width: 100%;"
          oncontextmenu={(e) => handleContextMenu(e, rowIdx)}
          onmousedown={(e) => selection.onCellMouseDown(e, rowIdx)}
        >
          <div class="grid-cell row-num" class:crosshair={rowInSel} role="gridcell" tabindex="-1">
            {rowIdx + 1}
          </div>
          {#each columns as col, vi (vi)}
            {@const cell = selection.cellFlags(rowIdx, vi)}
            <div
              class="grid-cell data-cell"
              role="gridcell"
              tabindex="-1"
              data-col={vi}
              class:selected={cell.selected}
              class:crosshair={rowInSel || selection.colSelected(vi)}
              class:sel-top={cell.top}
              class:sel-bottom={cell.bottom}
              class:sel-left={cell.left}
              class:sel-right={cell.right}
              style={getColor(col) ? `background: ${getColor(col)};` : ""}
              onmouseenter={() => selection.onCellMouseEnter(rowIdx, vi)}
            >
              {#if !row}{:else if row[vi] === null}<span class="null-value">NULL</span>{:else}<span
                  class="cell-text"
                >
                  {row[vi]}
                </span>{/if}
            </div>
          {/each}
        </div>
      {/each}
    </div>
  </div>
</div>

{#if selStats}
  <div class="sel-status-bar">
    <span>{selStats.rows.toLocaleString()} row(s), {selStats.cols} column(s)</span>
    {#if selStats.capped}
      <span class="sel-stat">
        (first {DEFAULT_MAX_STATS_ROWS.toLocaleString()} rows scanned - sum/avg/min/max unavailable)
      </span>
    {:else if selStats.sum !== null}
      <span class="sel-stat">Sum: {fmtNum(selStats.sum)}</span>
      <span class="sel-stat">Avg: {fmtNum(selStats.avg!)}</span>
      <span class="sel-stat">Min: {fmtNum(selStats.min!)}</span>
      <span class="sel-stat">Max: {fmtNum(selStats.max!)}</span>
    {:else if selStats.precisionLimited}
      <span class="sel-stat">Numeric stats unavailable at this precision</span>
    {:else if selStats.numericPending}
      <span class="sel-stat">Numeric stats loading</span>
    {/if}
  </div>
{/if}

{#if ctxMenu}
  <ContextMenu x={ctxMenu.x} y={ctxMenu.y} onClose={closeContextMenu}>
    <button class="ctx-item" disabled={materializingSelection} onclick={() => copySelection(false)}>
      Copy
    </button>
    <button class="ctx-item" disabled={materializingSelection} onclick={() => copySelection(true)}>
      Copy with headers
    </button>
    <div class="ctx-sep"></div>
    {#if onExport}
      <button class="ctx-item" disabled={materializingSelection} onclick={exportSelection}>
        Open in Excel
      </button>
    {/if}
  </ContextMenu>
{/if}

{#if pinCtx}
  <ContextMenu x={pinCtx.x} y={pinCtx.y} onClose={closePinCtx}>
    {@const ctxState = pinStateOf(pinCtx.col)}
    <button
      class="ctx-item"
      disabled={incompleteFilter(pinCtx.col)}
      onclick={() => {
        pinning?.onTogglePinFilter?.(pinCtx!.col);
        closePinCtx();
      }}
    >
      {pinToggleLabel(ctxState, "filter")}
    </button>
    {#if ctxState === "modified" && pinning?.onRevertFilter}
      <button
        class="ctx-item"
        onclick={() => {
          pinning?.onRevertFilter?.(pinCtx!.col);
          closePinCtx();
        }}
      >
        Revert to pinned value
      </button>
    {/if}
    {#if pinning?.onClearFilter}
      <div class="ctx-sep"></div>
      <button
        class="ctx-item"
        onclick={() => {
          pinning?.onClearFilter?.(pinCtx!.col);
          closePinCtx();
        }}
      >
        Clear filter
      </button>
    {/if}
  </ContextMenu>
{/if}

{#if headerCtx}
  <ContextMenu x={headerCtx.x} y={headerCtx.y} onClose={closeHeaderCtx}>
    <button class="ctx-item" onclick={() => copyColumnName(headerCtx!.col)}>
      Copy column name
    </button>
    {#if columnOps?.onResetColumnWidths || columnOps?.onHideColumn}
      <div class="ctx-sep"></div>
    {/if}
    {#if columnOps?.onResetColumnWidths}
      <button
        class="ctx-item"
        onclick={() => {
          columnOps?.onResetColumnWidths?.();
          closeHeaderCtx();
        }}
      >
        Auto-fit column widths
      </button>
    {/if}
    {#if columnOps?.onHideColumn}
      <button
        class="ctx-item"
        onclick={() => {
          columnOps?.onHideColumn?.(headerCtx!.col);
          closeHeaderCtx();
        }}
      >
        Hide column
      </button>
    {/if}
    {#if columnOps?.onSetColumnColor && columnOps.colorPresets}
      <div class="ctx-sep"></div>
      <div class="ctx-color-label">Color</div>
      <div class="ctx-color-row">
        {#each columnOps.colorPresets ?? [] as color, colorIdx (colorIdx)}
          <button
            class="ctx-swatch"
            class:active={getColor(headerCtx.col) === color}
            style="background: {color || 'transparent'}; {!color
              ? 'border: 1px dashed var(--text-muted);'
              : ''}"
            onclick={() => {
              columnOps?.onSetColumnColor?.(headerCtx!.col, color);
              closeHeaderCtx();
            }}
            title={color || "No color"}
          ></button>
        {/each}
      </div>
    {/if}
  </ContextMenu>
{/if}

<style>
  .grid-container {
    flex: 1;
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  .find-bar {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 4px 8px;
    border-bottom: 1px solid var(--border-color);
    background: var(--bg-secondary);
    font-size: 12px;
    flex-shrink: 0;
  }
  .find-input {
    width: 240px;
    font-size: 12px;
    padding: 2px 6px;
  }
  .find-btn {
    font-size: 11px;
    padding: 1px 8px;
  }
  .find-status {
    color: var(--text-muted);
    font-size: 11px;
  }
  .find-close {
    margin-left: auto;
  }

  .sel-status-bar {
    display: flex;
    gap: 16px;
    padding: 3px 12px;
    font-size: 11px;
    font-family: "Cascadia Code", "Cascadia Mono", "Fira Code", "Consolas", monospace;
    color: var(--text-secondary);
    background: var(--bg-tertiary);
    border-top: 1px solid var(--border-color);
    flex-shrink: 0;
  }

  .sel-stat {
    color: var(--text-muted);
  }

  .grid-row {
    display: grid;
    align-items: stretch;
    grid-template-columns: var(--grid-tpl);
  }

  .grid-cell {
    padding: 2px 8px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    font-size: 12px;
    font-family: "Cascadia Code", "Cascadia Mono", "Fira Code", "Consolas", monospace;
    min-width: 0;
    border-right: 1px solid var(--border-color);
    display: flex;
    align-items: center;
  }

  /* `text-overflow` on .grid-cell itself does nothing: a flex container never
     draws an ellipsis, so an over-long value was cut mid-glyph and looked like
     the window clipped the column. The text sits in its own box instead. The
     header's pin glyph and sort arrow keep their size and the name shrinks. */
  .cell-text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .col-header > :not(.cell-text) {
    flex-shrink: 0;
  }

  .sticky-header {
    position: sticky;
    top: 0;
    z-index: 2;
    /* Must be at least as wide as its grid-row children so the sticky region
       spans the full horizontal scroll range. */
    min-width: fit-content;
  }

  .header-row {
    border-bottom: 1px solid var(--border-color);
    min-width: fit-content;
  }

  .col-header {
    background: var(--bg-tertiary);
    font-weight: 600;
    padding: 5px 8px 5px 4px;
    user-select: none;
    position: relative;
  }
  .col-header.sortable {
    cursor: pointer;
  }
  .col-header.sortable:hover {
    color: var(--accent);
  }
  .col-header.has-active-filter {
    box-shadow: inset 0 -3px 0 var(--accent);
  }

  .resize-handle {
    position: absolute;
    right: 0;
    top: 0;
    bottom: 0;
    width: 5px;
    cursor: col-resize;
    z-index: 1;
  }
  .resize-handle:hover {
    background: var(--accent);
    opacity: 0.4;
  }

  .row-num-header {
    background: var(--bg-tertiary);
    font-weight: 600;
    padding: 5px 8px;
    text-align: right;
    color: var(--text-muted);
  }

  .filter-row {
    border-bottom: 1px solid var(--border-color);
    min-width: fit-content;
  }

  .filter-cell {
    background: var(--bg-secondary);
    padding: 2px 4px;
    display: flex;
    align-items: center;
    gap: 2px;
  }

  .col-filter-input {
    flex: 1;
    min-width: 0;
    padding: 1px 4px;
    font-size: 11px;
    border: 1px solid var(--border-color);
    border-radius: 3px;
    background: var(--bg-primary);
    color: var(--text-primary);
    height: 22px;
  }
  .col-filter-input:focus {
    outline: none;
    border-color: var(--accent);
  }

  .regex-toggle {
    padding: 1px 4px;
    font-size: 10px;
    font-family: monospace;
    border: 1px solid var(--border-color);
    border-radius: 3px;
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
    height: 22px;
    flex-shrink: 0;
  }
  .regex-toggle.active {
    background: var(--accent);
    color: var(--bg-primary);
    border-color: var(--accent);
  }

  .filter-cell[data-pin-state="pinned"] {
    box-shadow: inset 2px 0 0 var(--accent);
  }
  .filter-cell[data-pin-state="modified"] {
    box-shadow: inset 2px 0 0 var(--warning);
  }

  /* base .pin-btn (layout/color/hover-to-accent) promoted to app.css;
     padding/height/opacity here are this call site's local overrides. */
  .pin-btn {
    padding: 0 3px;
    height: 22px;
    flex-shrink: 0;
  }
  .pin-btn[data-pin-state="none"] {
    opacity: 0.35;
  }
  .filter-cell:hover .pin-btn[data-pin-state="none"] {
    opacity: 0.7;
  }

  .header-pin-glyph {
    display: inline-flex;
    align-items: center;
    margin-left: 4px;
    color: var(--accent);
    vertical-align: middle;
  }
  .header-pin-glyph.modified {
    color: var(--warning);
  }

  .sort-indicator {
    color: var(--accent);
    font-size: 11px;
  }

  .scroll-viewport {
    flex: 1;
    overflow: auto;
    position: relative;
  }

  .scroll-spacer {
    position: relative;
    width: 100%;
    min-width: fit-content;
  }

  /* Row separator lives on each cell (not on .data-row) so that selected cells
   * can override it via the box-shadow stack below. Keep `.data-cell.selected`
   * declared AFTER this rule — same specificity (0,2,0), source order wins. */
  .data-row .grid-cell {
    box-shadow: inset 0 -1px 0 0 color-mix(in srgb, var(--border-color) 40%, transparent);
  }

  .data-row:hover .grid-cell {
    background: var(--bg-hover);
  }

  .row-num {
    color: var(--text-muted);
    font-size: 11px;
    text-align: right;
    padding-right: 12px;
  }

  .data-cell {
    padding: 3px 8px 3px 4px;
    user-select: none;
  }

  /* Crosshair: the rows and columns the selection spans stay marked after the
   * selected cell scrolls out of view. The tint is an inset shadow painted
   * over the cell's background, not a background of its own, so a user
   * column color (set inline) still shows through. Selected cells keep their
   * own, stronger styling below. */
  .data-row .data-cell.crosshair:not(.selected) {
    box-shadow:
      inset 0 -1px 0 0 color-mix(in srgb, var(--border-color) 40%, transparent),
      inset 0 0 0 999px color-mix(in srgb, var(--accent) 7%, transparent);
  }
  .data-row .row-num.crosshair,
  .col-header.crosshair {
    color: var(--accent);
    font-weight: 600;
    box-shadow: inset 0 0 0 999px color-mix(in srgb, var(--accent) 18%, transparent);
  }
  .col-header.crosshair.has-active-filter {
    box-shadow:
      inset 0 -3px 0 var(--accent),
      inset 0 0 0 999px color-mix(in srgb, var(--accent) 18%, transparent);
  }

  .null-value {
    color: var(--text-muted);
    font-style: italic;
    opacity: 0.6;
  }

  .data-cell.selected {
    background: color-mix(in srgb, var(--accent) 20%, transparent) !important;
    border-color: transparent;
    /* Selection edges drawn as inset box-shadows so they don't shrink the
     * content box and shift the cell text by 1px. The four edges compose
     * via CSS custom properties below. */
    /* Baseline bottom shadow in selection-fill color keeps the row separator
     * continuous across selected cells adjacent to non-selected cells (no
     * 1px notch at the selection boundary). sel-bottom overrides it below. */
    box-shadow:
      inset 0 -1px 0 0 color-mix(in srgb, var(--accent) 20%, transparent),
      inset 0 var(--sel-t, 0px) 0 0 var(--accent),
      inset calc(-1 * var(--sel-r, 0px)) 0 0 0 var(--accent),
      inset 0 calc(-1 * var(--sel-b, 0px)) 0 0 var(--accent),
      inset var(--sel-l, 0px) 0 0 0 var(--accent);
  }
  .data-cell.selected.sel-bottom {
    box-shadow:
      inset 0 var(--sel-t, 0px) 0 0 var(--accent),
      inset calc(-1 * var(--sel-r, 0px)) 0 0 0 var(--accent),
      inset 0 -1px 0 0 var(--accent),
      inset var(--sel-l, 0px) 0 0 0 var(--accent);
  }

  .data-cell.sel-top {
    --sel-t: 1px;
  }
  .data-cell.sel-bottom {
    --sel-b: 1px;
  }
  .data-cell.sel-left {
    --sel-l: 1px;
  }
  .data-cell.sel-right {
    --sel-r: 1px;
  }

  /* .ctx-backdrop, .ctx-menu, .ctx-item, .ctx-sep promoted to app.css */

  .ctx-color-label {
    font-size: 10px;
    font-weight: 600;
    color: var(--text-muted);
    text-transform: uppercase;
    padding: 2px 12px;
  }

  .ctx-color-row {
    display: flex;
    gap: 3px;
    padding: 4px 12px 6px;
  }

  .ctx-swatch {
    width: 18px;
    height: 18px;
    border-radius: 3px;
    border: 1px solid var(--border-color);
    padding: 0;
    cursor: pointer;
  }
  .ctx-swatch.active {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }

  .col-header.drag-over-header {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .col-header.dragging {
    opacity: 0.4;
  }

  /* Locate-column flash: a 1s tinted overlay so the user can spot the
     scrolled-to column. The `locate-flash` class is added via JS in the
     locate effect, so it must be `:global` — otherwise Svelte's CSS scoping
     would rename it and the rule would silently fail to apply. */
  .col-header:global(.locate-flash)::after {
    content: "";
    position: absolute;
    inset: 0;
    pointer-events: none;
    background: color-mix(in srgb, var(--accent) 45%, transparent);
    animation: col-locate-flash-fade 1000ms ease-out forwards;
  }
  @keyframes col-locate-flash-fade {
    from {
      opacity: 1;
    }
    to {
      opacity: 0;
    }
  }
</style>
