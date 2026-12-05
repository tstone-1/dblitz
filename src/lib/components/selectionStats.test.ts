import { describe, expect, it } from "vitest";
import { buildSelectionStats, DEFAULT_MAX_STATS_ROWS } from "./selectionStats";

describe("buildSelectionStats", () => {
  it("returns no stats for an empty or single-cell selection", () => {
    expect(buildSelectionStats({ selection: null, getRow: () => [] })).toBeNull();
    expect(
      buildSelectionStats({
        selection: { r0: 0, r1: 0, c0: 0, c1: 0 },
        getRow: () => ["1"],
      }),
    ).toBeNull();
  });

  it("summarizes numeric selections while ignoring blanks and nulls", () => {
    const rows = [
      ["1", "2", ""],
      ["3", null, "4"],
    ];

    expect(
      buildSelectionStats({
        selection: { r0: 0, r1: 1, c0: 0, c1: 2 },
        getRow: (index) => rows[index] ?? null,
      }),
    ).toEqual({
      rows: 2,
      cols: 3,
      sum: 10,
      avg: 2.5,
      min: 1,
      max: 4,
      numericPending: false,
      capped: false,
    });
  });

  it("ignores whitespace but counts numeric zero", () => {
    const stats = (row: string[]) =>
      buildSelectionStats({
        selection: { r0: 0, r1: 0, c0: 0, c1: row.length - 1 },
        getRow: () => row,
      });
    expect(stats(["8", " ", "\t"])).toMatchObject({ avg: 8, min: 8 });
    expect(stats(["8", " 0 "])).toMatchObject({ avg: 4, min: 0 });
  });

  it("suppresses numeric aggregates when any loaded value is non-numeric", () => {
    expect(
      buildSelectionStats({
        selection: { r0: 0, r1: 0, c0: 0, c1: 1 },
        getRow: () => ["1", "not-a-number"],
      }),
    ).toEqual({
      rows: 1,
      cols: 2,
      sum: null,
      avg: null,
      min: null,
      max: null,
      numericPending: false,
      capped: false,
    });
  });

  it("returns null numeric aggregates when the selection has no numeric cells", () => {
    expect(
      buildSelectionStats({
        selection: { r0: 0, r1: 1, c0: 0, c1: 1 },
        getRow: (index) => (index === 0 ? ["", null] : [null, ""]),
      }),
    ).toEqual({
      rows: 2,
      cols: 2,
      sum: null,
      avg: null,
      min: null,
      max: null,
      numericPending: false,
      capped: false,
    });
  });

  it("tracks negative and decimal values", () => {
    expect(
      buildSelectionStats({
        selection: { r0: 0, r1: 1, c0: 0, c1: 1 },
        getRow: (index) => (index === 0 ? ["-1.5", "2.5"] : ["0", "-3"]),
      }),
    ).toEqual({
      rows: 2,
      cols: 2,
      sum: -2,
      avg: -0.5,
      min: -3,
      max: 2.5,
      numericPending: false,
      capped: false,
    });
  });

  it("marks numeric stats as pending when a selected row is not loaded", () => {
    expect(
      buildSelectionStats({
        selection: { r0: 0, r1: 1, c0: 0, c1: 0 },
        getRow: (index) => (index === 0 ? ["1"] : null),
      }),
    ).toEqual({
      rows: 2,
      cols: 1,
      sum: null,
      avg: null,
      min: null,
      max: null,
      numericPending: true,
      capped: false,
    });
  });

  it("counts only selected cells and distinct rows/cols for a disjoint selection", () => {
    // Bounding box 0..2 x 0..2; selected cells (0,0)=1, (0,2)=10, (2,1)=4.
    const grid = [
      ["1", "99", "10"],
      ["99", "99", "99"],
      ["99", "4", "99"],
    ];
    const selected = new Set(["0,0", "0,2", "2,1"]);
    expect(
      buildSelectionStats({
        selection: { r0: 0, r1: 2, c0: 0, c1: 2 },
        getRow: (index) => grid[index] ?? null,
        isSelected: (r, c) => selected.has(`${r},${c}`),
      }),
    ).toEqual({
      rows: 2, // distinct selected rows: 0 and 2
      cols: 3, // distinct selected cols: 0, 1, 2
      sum: 15,
      avg: 5,
      min: 1,
      max: 10,
      numericPending: false,
      capped: false,
    });
  });

  it("returns null for a single-cell disjoint selection", () => {
    expect(
      buildSelectionStats({
        selection: { r0: 0, r1: 0, c0: 0, c1: 0 },
        getRow: () => ["1"],
        isSelected: (r, c) => r === 0 && c === 0,
      }),
    ).toBeNull();
  });

  it("caps scanned rows while reporting full selection dimensions and suppressing partial aggregates", () => {
    const rows = [["1"], ["2"], ["not-scanned"]];

    expect(
      buildSelectionStats({
        selection: { r0: 0, r1: 2, c0: 0, c1: 0 },
        getRow: (index) => rows[index] ?? null,
        maxRows: 2,
      }),
    ).toEqual({
      rows: 3,
      cols: 1,
      // Capped: only rows 0-1 were ever scanned, so the aggregates would be
      // partial. Row/col counts stay exact because this is a plain
      // rectangle (no `isSelected`), which is pure geometry regardless of
      // how much of it was scanned for data.
      sum: null,
      avg: null,
      min: null,
      max: null,
      numericPending: false,
      capped: true,
    });
  });

  it("reports exact supplied geometry for a capped Ctrl+A selection", () => {
    // Mirrors what Ctrl+A actually produces (see cellSelection.svelte.ts's
    // `setSelection`): a single filled rectangle exposed through
    // `isSelected`, spanning more rows than the aggregate-scan cap. Every
    // cell within the scanned window is selected; rectangle geometry supplies
    // the exact count independently of the aggregate scan cap.
    const totalRows = 5;
    const maxRows = 3;
    const rows = Array.from({ length: totalRows }, (_, r) => [String(r), String(r * 10)]);

    expect(
      buildSelectionStats({
        selection: { r0: 0, r1: totalRows - 1, c0: 0, c1: 1 },
        getRow: (index) => rows[index] ?? null,
        maxRows,
        isSelected: () => true,
        selectedRowCount: totalRows,
        selectedColumnCount: 2,
      }),
    ).toEqual({
      rows: totalRows, // true count, not the scanned/capped 3
      cols: 2,
      sum: null,
      avg: null,
      min: null,
      max: null,
      numericPending: false,
      capped: true,
    });
  });

  it("falls back to the scanned-only count for a capped, genuinely sparse disjoint selection", () => {
    // A Ctrl+Click disjoint selection only ever selects a handful of cells,
    // so it shows gaps well inside the scanned window -- the density check
    // fails and we can only report what was actually proven selected.
    const selected = new Set(["0,0", "2,0"]); // rows 0 and 2 only, out of a 0..4 box
    const rows = [["1"], ["2"], ["3"], ["4"], ["5"]];

    expect(
      buildSelectionStats({
        selection: { r0: 0, r1: 4, c0: 0, c1: 0 },
        getRow: (index) => rows[index] ?? null,
        maxRows: 3, // caps the scan at row 2 (rows 3-4 never visited)
        isSelected: (r, c) => selected.has(`${r},${c}`),
      }),
    ).toEqual({
      rows: 2, // only what was actually scanned & proven (rows 0 and 2)
      cols: 1,
      sum: null,
      avg: null,
      min: null,
      max: null,
      numericPending: false,
      capped: true,
    });
  });

  it("uses exact disjoint geometry instead of extrapolating a dense prefix", () => {
    const selected = new Set(["0,0", "1,0", "2,0", "5,0"]);
    const rows = Array.from({ length: 6 }, (_, row) => [String(row)]);

    expect(
      buildSelectionStats({
        selection: { r0: 0, r1: 5, c0: 0, c1: 0 },
        getRow: (index) => rows[index] ?? null,
        maxRows: 3,
        isSelected: (row, col) => selected.has(`${row},${col}`),
        selectedRowCount: 4,
        selectedColumnCount: 1,
      }),
    ).toMatchObject({ rows: 4, cols: 1, capped: true });
  });

  it("skips the per-cell geometry scan when exact counts are supplied", () => {
    // Ctrl+A on a wide table. The caller already knows the exact geometry from
    // the selection rectangles, so the only work left is the numeric scan --
    // and that stops at the first unloaded row. Without the skip this walked
    // every selected cell to maxRows, synchronously inside a `$derived`, on
    // every render pass.
    const cols = 40;
    const totalRows = 5_000;
    let isSelectedCalls = 0;

    const stats = buildSelectionStats({
      selection: { r0: 0, r1: totalRows - 1, c0: 0, c1: cols - 1 },
      // Only row 0 is loaded; the rest is still being fetched.
      getRow: (index) => (index === 0 ? Array.from({ length: cols }, () => "1") : null),
      isSelected: () => {
        isSelectedCalls++;
        return true;
      },
      selectedRowCount: totalRows,
      selectedColumnCount: cols,
      hasMultipleSelectedCells: true,
    });

    expect(stats).toEqual({
      rows: totalRows,
      cols,
      sum: null,
      avg: null,
      min: null,
      max: null,
      numericPending: true,
      capped: false,
    });
    // Row 0: one membership probe (breaks at the first hit) + its numeric
    // pass across the columns. Row 1: one membership probe, then the numeric
    // scan stops on the unloaded row and the loop ends.
    expect(isSelectedCalls).toBeLessThanOrEqual(cols + 2);
  });

  it("still counts a row with no selected cells as unscanned rather than pending", () => {
    // With exact counts the loop keeps only its "does this row contain a
    // selected cell?" probe. That probe is load-bearing: without it an
    // unloaded row that holds no selected cell at all would set
    // numericPending and suppress otherwise-complete aggregates.
    const selected = new Set(["0,0", "2,0"]);
    const rows: Array<(string | null)[] | null> = [["4"], null, ["6"]];

    expect(
      buildSelectionStats({
        selection: { r0: 0, r1: 2, c0: 0, c1: 0 },
        getRow: (index) => rows[index] ?? null,
        isSelected: (r, c) => selected.has(`${r},${c}`),
        selectedRowCount: 2,
        selectedColumnCount: 1,
        hasMultipleSelectedCells: true,
      }),
    ).toEqual({
      rows: 2,
      cols: 1,
      sum: 10,
      avg: 5,
      min: 4,
      max: 6,
      numericPending: false,
      capped: false,
    });
  });

  it("exposes the default cap as DEFAULT_MAX_STATS_ROWS for callers to reference in UI copy", () => {
    expect(DEFAULT_MAX_STATS_ROWS).toBe(100_000);
  });
});

it.each([
  ["9007199254740993", "-9007199254740992"],
  ["9007199254740991", "2"],
  ["4503599627370496.25", "-4503599627370496"],
])("withholds rounded totals for %s and %s", (a, b) => {
  const stats = buildSelectionStats({
    selection: { r0: 0, r1: 0, c0: 0, c1: 1 },
    getRow: () => [a, b],
  });
  expect(stats).toMatchObject({ sum: null, avg: null, precisionLimited: true });
});

it("sums ordinary decimals without rounding the running total", () => {
  const stats = buildSelectionStats({
    selection: { r0: 0, r1: 0, c0: 0, c1: 2 },
    getRow: () => ["1.25", "-1", "0.05"],
  });
  expect(stats?.sum).toBe(0.3);
});
