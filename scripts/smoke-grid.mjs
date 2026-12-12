// Expected values are independent of the database reader and the webview.
import { deepStrictEqual } from "node:assert";

/**
 * @param {{path: string, cells: string[]}} state
 * @param {string} name
 */
export function checkGrid(state, name) {
  const expected = {
    "smoke.sqlite": ["1", "alice", "ALICE", "2", "bravo", "BRAVO", "3", "carol", "CAROL"],
    "smoke.parquet": ["1", "alice", "[1, 2]", "2", "bravo", "[3]", "3", "carol", "[]"],
  };
  if (name !== "smoke.sqlite" && name !== "smoke.parquet") throw new Error("Unknown fixture");
  if (state.path.split(/[\\/]/).at(-1) !== name)
    throw new Error(`Wrong toolbar path: ${state.path}`);
  deepStrictEqual(state.cells, expected[name]);
}
