// @vitest-environment jsdom
import { expect, it, vi } from "vitest";
import { flushSync, mount, unmount } from "svelte";
import { invoke } from "@tauri-apps/api/core";
import { appState, openDatabase, getTableConfig } from "../store.svelte";
import BrowseData from "./BrowseData.svelte";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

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
