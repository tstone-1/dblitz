import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { checkVerdict } from "../../scripts/svelte-check-verdict.mjs";

const completed = "1790240993419 COMPLETED 12 FILES 0 ERRORS 0 WARNINGS 0 FILES_WITH_PROBLEMS\n";

describe("svelte-check wrapper", () => {
  it("passes a run that finished clean", () => {
    expect(checkVerdict(0, `1 START "x"\n${completed}`)).toBe(0);
  });

  it("fails a zero exit with no summary, which is how a check that never settles ends", () => {
    expect(checkVerdict(0, "")).toBe(1);
    expect(checkVerdict(0, '1 START "x"\n')).toBe(1);
  });

  it("fails a zero exit that contradicts the summary", () => {
    expect(checkVerdict(0, completed.replace("0 ERRORS", "10 ERRORS"))).toBe(1);
    expect(checkVerdict(0, completed.replace("12 FILES", "0 FILES"))).toBe(1);
  });

  it("keeps svelte-check's own failure code", () => {
    expect(checkVerdict(1, completed.replace("0 ERRORS", "2 ERRORS"))).toBe(1);
    expect(checkVerdict(null, "")).toBe(1);
  });

  it("is what npm run check runs, through npm run typecheck", () => {
    const pkg = JSON.parse(readFileSync("package.json", "utf8"));
    expect(pkg.scripts.check).toMatch(/^npm run typecheck( &&|$)/);
    expect(pkg.scripts.typecheck).toContain("node scripts/svelte-check.mjs");
    expect(pkg.scripts.typecheck).not.toMatch(/&&\s*svelte-check\b/);
    expect(pkg.scripts.check).not.toMatch(/&&\s*svelte-check\b/);
  });
});
