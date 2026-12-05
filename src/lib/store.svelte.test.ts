import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import {
  appState,
  ensureTableConfig,
  loadSqlHistory,
  loadTheme,
  appendSqlHistory,
  openDatabase,
  saveViewConfig,
} from "./store.svelte";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn().mockResolvedValue(undefined),
}));

describe("store localStorage loaders", () => {
  const storage = new Map<string, string>();

  beforeEach(() => {
    storage.clear();
    Object.defineProperty(globalThis, "window", {
      configurable: true,
      value: {
        localStorage: {
          get length() {
            return storage.size;
          },
          key: (index: number) => [...storage.keys()][index] ?? null,
          clear: () => storage.clear(),
          getItem: (key: string) => storage.get(key) ?? null,
          removeItem: (key: string) => {
            storage.delete(key);
          },
          setItem: (key: string, value: string) => {
            storage.set(key, value);
          },
        },
      },
    });
  });

  it("recovers from corrupt SQL history without throwing", () => {
    window.localStorage.setItem("dblitz-sql-history", "{bad json");

    expect(loadSqlHistory()).toEqual([]);
    expect(window.localStorage.getItem("dblitz-sql-history")).toBeNull();
  });

  it("keeps a history write error outside the SQL result path", () => {
    vi.spyOn(window.localStorage, "setItem").mockImplementationOnce(() => {
      throw new Error("Quota");
    });
    expect(() => appendSqlHistory({ sql: "SELECT 1", timestamp: 1, error: false })).not.toThrow();
    expect(appState.notice).toContain("history could not be saved");
  });

  it("keeps concurrent same-timestamp appends and the newest 100 entries across windows", () => {
    const entry = (sql: string) => ({ sql, timestamp: 1, error: false });
    window.localStorage.setItem("dblitz-sql-history", JSON.stringify([entry("legacy")]));
    const setItem = window.localStorage.setItem.bind(window.localStorage);
    // Interleave B after A has chosen an ordering key but before A writes it.
    vi.spyOn(window.localStorage, "setItem").mockImplementationOnce((key, value) => {
      appendSqlHistory(entry("B"));
      setItem(key, value);
    });
    appendSqlHistory(entry("A"));
    expect(
      loadSqlHistory()
        .map((e) => e.sql)
        .sort(),
    ).toEqual(["A", "B", "legacy"]);
    for (let i = 0; i < 101; i++) appendSqlHistory(entry(String(i)));
    expect(loadSqlHistory().map((e) => e.sql)).toEqual(
      Array.from({ length: 100 }, (_, i) => String(100 - i)),
    );
    expect(window.localStorage.length).toBe(100);
  });

  it("filters malformed SQL history entries", () => {
    window.localStorage.setItem(
      "dblitz-sql-history",
      JSON.stringify([
        { sql: "SELECT 1", timestamp: 1, error: false },
        { sql: "SELECT 2", timestamp: "bad", error: false },
        null,
      ]),
    );

    expect(loadSqlHistory()).toEqual([{ sql: "SELECT 1", timestamp: 1, error: false }]);
  });

  it("only accepts supported theme values", () => {
    window.localStorage.setItem("dblitz-theme", "solarized");
    expect(loadTheme()).toBe("light");

    window.localStorage.setItem("dblitz-theme", "dark");
    expect(loadTheme()).toBe("dark");
  });
});

// saveViewConfig() used to swallow failures into console.error only,
// leaving a broken/read-only config path with zero on-screen signal.
describe("saveViewConfig failure notice", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
    appState.notice = null;
    // A save with no database open is a deliberate no-op (there is no file to
    // key the config off), so give these cases something to save against.
    appState.dbPath = "A.db";
  });

  it("surfaces the first failure via appState.notice but does not re-notify on a second failure", async () => {
    vi.mocked(invoke).mockRejectedValue(new Error("disk full"));
    const errorSpy = vi.spyOn(console, "error").mockImplementation(() => {});

    await saveViewConfig();
    expect(appState.notice).toBe("View settings could not be saved: Error: disk full");
    expect(errorSpy).toHaveBeenCalledTimes(1);

    // Simulate the user dismissing the notice, then a second save failure.
    appState.notice = null;
    await saveViewConfig();

    // console.error still fires every time (nothing is swallowed silently),
    // but the notice bar is a once-per-session nag, not a per-keystroke one.
    expect(errorSpy).toHaveBeenCalledTimes(2);
    expect(appState.notice).toBeNull();

    errorSpy.mockRestore();
  });
});

describe("database open sequencing", () => {
  it("keeps a completed native swap when the next queued open fails", async () => {
    let connected: string | null = null;
    const swapped = Promise.withResolvers<void>();
    const metadata = Promise.withResolvers<void>();
    vi.mocked(invoke)
      .mockReset()
      .mockImplementation(async (command, args) => {
        if (command === "open_database") {
          const { path } = args as { path: string };
          if (path === "B.db") await swapped.promise;
          if (path === "missing.db") throw new Error("file missing");
          connected = path;
          return [{ name: path, row_count: 1 }];
        }
        if (command === "load_view_config") {
          if (connected === "B.db") await metadata.promise;
          return { tables: {}, tint: null, label: connected };
        }
        if (command === "get_columns") return [{ name: connected, col_type: "TEXT" }];
        return undefined;
      });
    await openDatabase("A.db");
    const generation = appState.dbOpenGeneration;
    const openingB = openDatabase("B.db");
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("open_database", { path: "B.db" }));
    const failing = openDatabase("missing.db");
    swapped.resolve();
    await vi.waitFor(() => expect(connected).toBe("B.db"));
    expect(appState.dbOpenGeneration).toBeGreaterThan(generation);
    expect(appState.dbPath).toBeNull();
    expect(appState.tables).toEqual([]);
    await saveViewConfig();
    expect(invoke).not.toHaveBeenCalledWith("save_view_config", expect.anything());

    metadata.resolve();
    await Promise.all([openingB, failing]);
    expect(appState.dbPath).toBe(connected);
    expect(appState.tables[0].name).toBe(connected);
    expect(appState.tableColumns["B.db"]).toEqual([connected]);
    expect(appState.fileConfig.label).toBe(connected);
    expect(appState.error).toContain("file missing");
    expect(appState.loading).toBe(false);
  });

  it("retires the old session even if loading settings and cleanup both fail", async () => {
    vi.mocked(invoke)
      .mockReset()
      .mockImplementation(async (command) => {
        if (command === "open_database") return [{ name: "new_table", row_count: 1 }];
        if (command === "load_view_config") throw new Error("settings failed");
        if (command === "close_database") throw new Error("cleanup failed");
        return undefined;
      });
    appState.dbPath = "A.db";
    const generation = appState.dbOpenGeneration;
    await openDatabase("B.db");
    expect(appState.dbPath).toBeNull();
    expect(appState.tables).toEqual([]);
    expect(appState.dbOpenGeneration).toBeGreaterThan(generation);
    expect(appState.error).toContain("settings failed");
    expect(appState.error).toContain("cleanup failed");
    expect(appState.loading).toBe(false);
  });

  it("publishes the last successful overlapping open", async () => {
    let resolveFirst!: (tables: { name: string; row_count: number }[]) => void;
    const firstOpen = new Promise<{ name: string; row_count: number }[]>((resolve) => {
      resolveFirst = resolve;
    });
    vi.mocked(invoke).mockImplementation((command, args) => {
      if (command === "open_database") {
        return (args as { path: string }).path === "A.db"
          ? firstOpen
          : Promise.resolve([{ name: "b_table", row_count: 1 }]);
      }
      if (command === "load_view_config") {
        return Promise.resolve({ tables: {}, tint: null, label: null });
      }
      if (command === "get_columns") {
        return Promise.resolve([
          {
            cid: 0,
            name: "b_col",
            col_type: "TEXT",
            notnull: false,
            default_value: null,
            pk: false,
          },
        ]);
      }
      return Promise.resolve(undefined);
    });

    const openingA = openDatabase("A.db");
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("open_database", { path: "A.db" }));
    const openingB = openDatabase("B.db");
    resolveFirst([{ name: "a_table", row_count: 1 }]);
    await Promise.all([openingA, openingB]);

    expect(appState.dbPath).toBe("B.db");
    expect(appState.tables).toEqual([{ name: "b_table", row_count: 1 }]);
    expect(appState.tableColumns).toEqual({ b_table: ["b_col"] });
  });
});

// Reopening the already-open file reopens the backend connection (clearing its
// caches) but leaves dbPath unchanged, so dbPath alone can't tell the frontend
// to drop its stale caches. dbOpenGeneration is the signal that DOES bump on
// every successful open, same-path included.
describe("database open generation", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
    vi.mocked(invoke).mockImplementation((command) => {
      if (command === "open_database") return Promise.resolve([{ name: "t", row_count: 1 }]);
      if (command === "load_view_config")
        return Promise.resolve({ tables: {}, tint: null, label: null });
      if (command === "get_columns") return Promise.resolve([]);
      return Promise.resolve(undefined);
    });
  });

  it("bumps dbOpenGeneration on every successful open, reopening the same path included", async () => {
    const before = appState.dbOpenGeneration;

    await openDatabase("A.db");
    expect(appState.dbOpenGeneration).toBe(before + 1);
    expect(appState.dbPath).toBe("A.db");

    await openDatabase("A.db"); // same path -- still a fresh session
    expect(appState.dbOpenGeneration).toBe(before + 2);
    expect(appState.dbPath).toBe("A.db");
  });
});

// A view-config save is fire-and-forget and runs on Tauri's threadpool, so
// without its own ordering it can land after the database has changed (writing
// A's settings under B's key) or out of order against itself (an older snapshot
// overwriting a newer one). Both are silent: the user sees settings they never
// chose, on a file they may not have open.
describe("view-config save sequencing", () => {
  type Call = { command: string; args: Record<string, unknown> };

  function harness() {
    const calls: Call[] = [];
    const gates: Array<() => void> = [];
    vi.mocked(invoke).mockReset();
    vi.mocked(invoke).mockImplementation((command, args) => {
      calls.push({ command, args: (args ?? {}) as Record<string, unknown> });
      if (command === "view_config_identity")
        return Promise.resolve(String((args as { path: string }).path).replace("junction/", ""));
      if (command === "save_view_config") {
        return new Promise<void>((resolve) => gates.push(() => resolve()));
      }
      if (command === "open_database") return Promise.resolve([{ name: "t", row_count: 1 }]);
      if (command === "load_view_config") {
        return Promise.resolve({ tables: {}, tint: null, label: null });
      }
      if (command === "get_columns") return Promise.resolve([]);
      return Promise.resolve(undefined);
    });
    const saves = () => calls.filter((c) => c.command === "save_view_config");
    return { calls, gates, saves };
  }

  it("saves under the database that was open when the change was made, not the one open when it dispatches", async () => {
    const { gates, saves } = harness();
    await openDatabase("A.db");

    // Park one save in flight so the NEXT one is still queued -- undispatched --
    // when the database changes underneath it. Without that, the save has
    // already handed its arguments to the backend before the open happens and
    // the race this guards cannot occur.
    const blocking = saveViewConfig();
    await vi.waitFor(() => expect(saves()).toHaveLength(1));

    appState.fileConfig.label = "from-A";
    const queuedForA = saveViewConfig();
    expect(saves()).toHaveLength(1); // still queued

    // The user opens another database before that save gets its turn.
    await openDatabase("B.db");
    expect(appState.dbPath).toBe("B.db");

    gates[0]();
    await blocking;
    await vi.waitFor(() => expect(saves()).toHaveLength(2));
    gates[1]();
    await queuedForA;

    // A's settings went to A, even though B was open when the save dispatched.
    expect(saves()[1].args).toMatchObject({ path: "A.db", identity: "A.db" });
    expect((saves()[1].args.config as { label: string | null }).label).toBe("from-A");
  });

  it("serializes saves so an older snapshot cannot overwrite a newer one", async () => {
    const { gates, saves } = harness();
    await openDatabase("A.db");

    appState.fileConfig.label = "first";
    const first = saveViewConfig();
    await vi.waitFor(() => expect(saves()).toHaveLength(1));

    appState.fileConfig.label = "second";
    const second = saveViewConfig();

    // The second save must not have been dispatched yet: it is queued behind
    // the first, which is what stops the backend seeing them out of order.
    expect(saves()).toHaveLength(1);

    gates[0]();
    await first;
    await vi.waitFor(() => expect(saves()).toHaveLength(2));
    gates[1]();
    await second;

    const labels = saves().map((c) => (c.args.config as { label: string | null }).label);
    expect(labels).toEqual(["first", "second"]);
  });

  it("waits for pending settings before reopening a Windows junction alias", async () => {
    const { gates, saves, calls } = harness();
    await openDatabase("same.db");
    appState.fileConfig.label = "edited";
    const save = saveViewConfig();
    await vi.waitFor(() => expect(saves()).toHaveLength(1));
    const reopen = openDatabase("junction/same.db");
    await vi.waitFor(() =>
      expect(calls.filter((c) => c.command === "open_database")).toHaveLength(2),
    );
    expect(calls.filter((c) => c.command === "load_view_config")).toHaveLength(1);
    gates[0]();
    await Promise.all([save, reopen]);
    expect(calls.filter((c) => c.command === "load_view_config")).toHaveLength(2);
    expect(calls.filter((c) => c.command === "load_view_config").at(-1)?.args.identity).toBe(
      "same.db",
    );
    const saveViaAlias = saveViewConfig();
    await vi.waitFor(() => expect(saves()).toHaveLength(2));
    expect(saves()[1].args).toMatchObject({ path: "junction/same.db", identity: "same.db" });
    gates[1]();
    await saveViaAlias;
  });

  it("captures the config at enqueue time rather than at dispatch", async () => {
    const { gates, saves } = harness();
    await openDatabase("A.db");

    appState.fileConfig.label = "queued";
    const queued = saveViewConfig();
    await vi.waitFor(() => expect(saves()).toHaveLength(1));

    // Later edits must not retroactively change what an in-flight save sends,
    // or a save could carry a state the user has not finished making.
    appState.fileConfig.label = "edited-after";
    gates[0]();
    await queued;

    expect((saves()[0].args.config as { label: string | null }).label).toBe("queued");
  });

  it("does not save when no database is open", async () => {
    const { saves } = harness();
    appState.dbPath = null;

    await saveViewConfig();

    // closeDatabase() resets fileConfig to the empty default, so a save racing
    // a close would otherwise write that emptiness over real settings.
    expect(saves()).toHaveLength(0);
  });
});

it("creates owned settings for tables named after object properties", () => {
  appState.fileConfig.tables = {};
  for (const key of ["constructor", "__proto__"]) {
    expect(ensureTableConfig(key).pinned_filters).toEqual({});
    expect(Object.hasOwn(appState.fileConfig.tables, key)).toBe(true);
  }
});
