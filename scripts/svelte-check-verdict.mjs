// The rule svelte-check.mjs applies, apart from it so that a test can import the
// rule without starting a type check.

// `svelte-check --output machine` ends a finished run with
// `<timestamp> COMPLETED <n> FILES <n> ERRORS <n> WARNINGS ...`.
const FINISHED_CLEAN = /^\d+ COMPLETED [1-9]\d* FILES 0 ERRORS \d+ WARNINGS\b/m;

/**
 * The exit code for one run, from svelte-check's own code and its stdout.
 * @param {number | null} status
 * @param {string} stdout
 * @returns {number}
 */
export function checkVerdict(status, stdout) {
  if (status !== 0) return status ?? 1;
  return FINISHED_CLEAN.test(stdout) ? 0 : 1;
}
