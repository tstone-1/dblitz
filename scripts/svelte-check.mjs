// Runs svelte-check and fails unless it says that it finished.
//
// Usage: node scripts/svelte-check.mjs [svelte-check arguments]
//
// svelte-check 4.8.1 exits 1 when it throws. If its work never settles, Node
// runs out of things to do and exits 0 with no output, and a gate that reads
// only the exit code calls that a pass. So the summary line is required too.
//
// There is no "am I the main script" test here on purpose: one that answered
// wrongly would skip the check and exit 0.
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { checkVerdict } from "./svelte-check-verdict.mjs";

// Started through Node rather than by name: Windows would need a shell for that.
const program = fileURLToPath(
  new URL("../node_modules/svelte-check/bin/svelte-check", import.meta.url),
);
const run = spawnSync(
  process.execPath,
  [program, ...process.argv.slice(2), "--output", "machine"],
  { encoding: "utf8", maxBuffer: 64 * 1024 * 1024, stdio: ["ignore", "pipe", "inherit"] },
);
process.stdout.write(run.stdout ?? "");
if (run.error) console.error(run.error);

const code = run.error ? 1 : checkVerdict(run.status, run.stdout);
if (code !== 0 && run.status === 0) {
  console.error("[FAIL] svelte-check exited 0 without reporting a finished, error-free run.");
}
// Not `process.exit`: that can cut off output still queued for a pipe.
process.exitCode = code;
