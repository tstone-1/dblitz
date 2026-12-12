// @vitest-environment jsdom
import { flushSync, mount, unmount } from "svelte";
import { expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { appState, openDatabase, getTableConfig } from "#lib/store.svelte.ts";
import BrowseData from "./BrowseData.svelte";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

it("opens a constructor table and filters its constructor column", async () => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
    measureText: () => ({ width: 30 }),
  } as unknown as CanvasRenderingContext2D);
  vi.mocked(invoke).mockImplementation(async (command: string) => {
    if (command === "query_table")
      return { columns: ["constructor"], rows: [["alpha"]], total_rows: 1, offset: 0 };
    if (command === "count_rows") return 1;
  });
  vi.useFakeTimers();
  appState.dbOpenGeneration++;
  appState.dbPath = "example.sqlite";
  appState.tables = [{ name: "constructor", row_count: 1 }];
  appState.tableColumns = { ["constructor"]: ["constructor"] };
  appState.fileConfig.tables = {};
  const target = document.createElement("div");
  const view = mount(BrowseData, { target });
  try {
    flushSync();
    await vi.advanceTimersByTimeAsync(0);
    expect(target.querySelector(".data-cell")?.textContent?.trim()).toBe("alpha");
    const input = target.querySelector<HTMLInputElement>(".col-filter-input")!;
    input.value = "alpha";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    target.querySelector<HTMLButtonElement>(".regex-toggle")!.click();
    await vi.advanceTimersByTimeAsync(500);
    expect(invoke).toHaveBeenCalledWith(
      "query_table",
      expect.objectContaining({
        filters: [{ column: "constructor", value: "alpha", is_regex: true }],
      }),
    );
  } finally {
    await unmount(view);
    vi.useRealTimers();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  }
});

it("applies hidden pins and presets, then discards pending edits on a same-table file switch", async () => {
  vi.useFakeTimers();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
      unobserve() {}
    },
  );
  const target = document.body.appendChild(document.createElement("div"));
  const calls: unknown[] = [];
  let path = "";
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    switch (command) {
      case "open_database":
        path = (args as { path: string }).path;
        return [{ name: "items", row_count: 2 }];
      case "view_config_identity":
        return path;
      case "load_view_config":
        return {
          tables: {
            items: {
              column_widths: { id: 100, name: 100 },
              hidden_columns: [],
              column_order: [],
              column_colors: {},
              column_presets: [],
              pinned_filters: {},
              pinned_global_filter: null,
              sort_column: null,
              sort_asc: true,
            },
          },
        };
      case "get_columns":
        return ["id", "name"].map((name) => ({ name, col_type: "TEXT" }));
      case "sql_engine":
        return "sqlite";
      case "query_table": {
        calls.push(args);
        const { filters, globalFilter } = args as {
          filters: { column: string; value: string }[];
          globalFilter: string;
        };
        const source =
          path === "first.db"
            ? [
                ["1", "apple"],
                ["2", "pear"],
              ]
            : [
                ["3", "plum"],
                ["4", "lime"],
              ];
        const rows = source.filter(
          ([id, name]) =>
            filters.every((f) => f.column === "id" && id === f.value) &&
            name.includes(globalFilter),
        );
        return { columns: ["id", "name"], rows, offset: 0, total_rows: rows.length };
      }
      case "cancel_queries":
      case "save_view_config":
        return;
      default:
        throw new Error(command);
    }
  });
  const grid = mount(BrowseData, { target });
  function click(selector: string) {
    target.querySelector<HTMLElement>(selector)!.click();
    flushSync();
  }
  function type(selector: string, value: string) {
    const field = target.querySelector<HTMLInputElement>(selector)!;
    field.value = value;
    field.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
  }
  async function settle() {
    await vi.advanceTimersByTimeAsync(510);
    flushSync();
    expect(appState.error).toBeFalsy();
  }
  const cells = () =>
    Array.from(target.querySelectorAll(".data-cell"), (cell) => cell.textContent.trim());
  try {
    await openDatabase("first.db");
    await settle();
    expect(invoke).toHaveBeenCalledWith("cancel_queries", { tab: "browse" });
    expect(cells()).toEqual(["1", "apple", "2", "pear"]);
    type(".col-filter-input", "2");
    click(".filter-pin-btn");
    await settle();
    const pin = { column: "id", value: "2", is_regex: false };
    expect(calls.at(-1)).toMatchObject({ table: "items", filters: [pin], globalFilter: "" });
    expect(cells()).toEqual(["2", "pear"]);
    click(".settings-btn");
    click('.column-settings input[type="checkbox"]');
    expect(cells()).toEqual(["pear"]);
    type(".preset-name", "names");
    click('.presets-row button[title="Save the columns shown now"]');
    expect(getTableConfig("items").column_presets).toEqual([{ name: "names", columns: ["name"] }]);
    click(".settings-header button");
    expect(cells()).toEqual(["2", "pear"]);
    type(".col-filter-input", ">");
    click(".preset-apply");
    type(".global-filter", "app");
    await settle();
    expect(calls.at(-1)).toMatchObject({ filters: [], globalFilter: "app" });
    expect(cells()).toEqual(["apple"]);
    click(".reset-filters-btn");
    await settle();
    expect(calls.at(-1)).toMatchObject({ filters: [pin], globalFilter: "" });
    expect(cells()).toEqual(["pear"]);
    type(".global-filter", "stale");
    const count = calls.length;
    await openDatabase("second.db");
    await settle();
    expect(calls.slice(count)).toEqual([
      expect.objectContaining({ table: "items", filters: [], globalFilter: "" }),
    ]);
    expect(cells()).toEqual(["3", "plum", "4", "lime"]);
    expect(getTableConfig("items").column_presets).toEqual([]);
  } finally {
    await unmount(grid);
    target.remove();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  }
});
