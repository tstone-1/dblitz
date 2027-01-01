import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { describe, expect, it } from "vitest";

// Repo root, two levels up from src/lib.
const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");

function readText(file: string): string {
  return readFileSync(join(root, file), "utf8");
}

const WORKFLOWS = [
  ".github/workflows/audit.yml",
  ".github/workflows/checks.yml",
  ".github/workflows/release.yml",
  ".github/workflows/sign-rehearsal.yml",
];

/**
 * The text with every comment line removed. The workflows explain themselves
 * in comments that quote the very settings the tests look for (`max-parallel:
 * 1` appears in two of them), so a match over the raw text survives deleting
 * the setting.
 */
function code(text: string): string {
  return text
    .split("\n")
    .filter((line) => !line.trimStart().startsWith("#"))
    .join("\n");
}

/** The steps of a job, each from its `- ` line to the next one's. */
function steps(job: string): string[] {
  return job.split(/\n {6}- /).slice(1);
}

/** The step whose `name:` is exactly `name`, or "" when there is none. */
function step(job: string, name: string): string {
  return steps(job).find((s) => s.startsWith(`name: ${name}\n`)) ?? "";
}

/** The jobs of a workflow by key, each from its key line to the next one's. */
function jobs(workflow: string): Map<string, string> {
  const text = workflow.split(/^jobs:$/m)[1] ?? "";
  const out = new Map<string, string>();
  for (const block of text.split(/^ {2}(?=[a-z][\w-]*:$)/m).slice(1)) {
    out.set(block.slice(0, block.indexOf(":")), block);
  }
  return out;
}

/**
 * The shell text of every `run:` in a workflow: a one-line `run: x`, or the
 * lines of a `run: |` block, which are those indented deeper than the key.
 */
function runBlocks(workflow: string): string[] {
  const lines = workflow.split("\n");
  const out: string[] = [];
  for (let i = 0; i < lines.length; i++) {
    const m = /^(\s*(?:-\s+)?)run:\s*(.*)$/.exec(lines[i]);
    if (!m) continue;
    const keyIndent = m[1].length;
    if (!/^[|>][-+]?$/.test(m[2])) {
      out.push(m[2]);
      continue;
    }
    const body: string[] = [];
    while (i + 1 < lines.length) {
      const next = lines[i + 1];
      const indent = next.length - next.trimStart().length;
      if (next.trim() !== "" && indent <= keyIndent) break;
      body.push(next);
      i++;
    }
    out.push(body.join("\n"));
  }
  return out;
}

/** Every `uses:` line, with leading whitespace and the `uses:` keyword stripped. */
function actionRefs(workflow: string): string[] {
  return workflow
    .split(/\r?\n/)
    .map((line) => /^\s*(?:-\s*)?uses:\s*(.+)$/.exec(line)?.[1]?.trim())
    .filter((ref): ref is string => ref !== undefined);
}

/**
 * The release build job holds three secrets at once: the updater's minisign
 * private key, the Apple Developer ID material, and a contents-write token. A
 * mutable tag or branch decides which code receives them, so whoever controls
 * that ref controls the key that authorizes updates on every platform — and
 * losing that key orphans every installed copy, because a new one cannot sign
 * for clients holding the old pubkey. The Windows leg also holds the login to
 * the code signing certificate (windowsSigning.test.ts).
 *
 * Pinning to a full commit SHA does not make an action trustworthy; it makes
 * the version reviewable, and makes an upstream change arrive as a diff rather
 * than as a silent swap under a tag that already passed review.
 */
describe("workflow actions are pinned to reviewed commits", () => {
  // `dtolnay/rust-toolchain@stable` was a BRANCH, not even a tag — worth
  // stating, because the shorthand reads like a toolchain channel and its
  // mutability is easy to miss. Pinning it freezes the action, not the Rust
  // channel: the pinned action still installs whatever stable is that day.
  const PIN = /^[\w.-]+\/[\w.-]+@[0-9a-f]{40} # \S/;

  for (const file of WORKFLOWS) {
    describe(file, () => {
      const refs = actionRefs(readText(file));

      it("has actions to check at all", () => {
        // Emptiness control. A regex sweep over zero lines passes every
        // assertion below while proving nothing, and a workflow rename or a
        // change to the `uses:` layout would produce exactly that.
        expect(refs.length).toBeGreaterThan(0);
      });

      it("pins every action to a full 40-character commit SHA with a version comment", () => {
        const unpinned = refs.filter((ref) => !PIN.test(ref));
        expect(unpinned).toEqual([]);
      });
    });
  }

  it("pins the actions in the secret-bearing release build job", () => {
    // Stated separately from the sweep above because this is the job the rule
    // exists for: a future workflow that legitimately uses a floating ref
    // somewhere else must not quietly relax it here.
    const release = readText(".github/workflows/release.yml");
    const build = release.slice(release.indexOf("\n  build:"), release.indexOf("\n  publish:"));
    const refs = actionRefs(build);

    expect(refs.length).toBeGreaterThan(0);
    expect(refs.some((ref) => ref.startsWith("tauri-apps/tauri-action@"))).toBe(true);
    for (const ref of refs) {
      expect(ref).toMatch(/@[0-9a-f]{40} #/);
    }
  });
});

/**
 * A skipped notarization exits 0: the bundler logs "skipping app notarization"
 * and succeeds, shipping a signed-but-unnotarized app that Gatekeeper rejects
 * on any machine that has never seen it. The two gates that catch that were
 * themselves conditioned on the signing identity being non-empty, so the exact
 * failure they exist to catch skipped both — and `publish` still ran.
 */
describe("macOS release signing fails closed in the canonical repo", () => {
  const release = readText(".github/workflows/release.yml");

  const APPLE_SECRETS = [
    "APPLE_CERTIFICATE",
    "APPLE_CERTIFICATE_PASSWORD",
    "APPLE_SIGNING_IDENTITY",
    "APPLE_API_KEY",
    "APPLE_API_ISSUER",
    "APPLE_API_KEY_P8",
  ];

  const build = jobs(release).get("build") ?? "";

  // The one step, comments left out. A slice running on to the next Apple step
  // took in the Windows steps between them, whose `exit 1` kept "refuses to
  // continue" green with the Apple step's own `exit 1` deleted.
  const prepare = code(step(build, "Prepare Apple signing and notarization"));

  it("reads the prepare step", () => {
    // Emptiness control for the slice: an empty string satisfies "does not
    // contain X" for every X, so a renamed step would silently disarm the
    // assertions below rather than failing.
    expect(prepare).toContain("Prepare Apple signing and notarization");
    expect(prepare.length).toBeGreaterThan(200);
    // And it is the one step: nothing of the Windows steps after it.
    expect(prepare).not.toContain("CERTUM");
  });

  it("requires every Apple secret, not just the certificate and the key", () => {
    // The old two-variable check let four of the six through, so a rotation
    // that landed five produced a green, unnotarized, published release.
    const loop = /^ +for v in (APPLE_[\w ]+); do$/m.exec(prepare);
    expect(loop?.[1].split(" ").sort()).toEqual([...APPLE_SECRETS].sort());
    for (const secret of APPLE_SECRETS) {
      expect(prepare).toContain(`${secret}: \${{ secrets.${secret} }}`);
    }
  });

  it("refuses to continue in the canonical repo when one is missing", () => {
    // The `exit 1` inside the canonical-repo branch, before its `fi`, and the
    // fork's `exit 0` after it: an `exit 1` anywhere else in the step proves
    // nothing about this branch.
    expect(prepare).toMatch(
      /^ {12}if \[ "\$GITHUB_REPOSITORY" = "tstone-1\/dblitz" \]; then\n(?: {14}.*\n)* {14}exit 1\n {12}fi\n {12}echo "::warning::Apple signing secrets absent.*\n {12}exit 0$/m,
    );
  });

  it("still builds ad-hoc signed in a fork", () => {
    // Forks have none of these secrets and must keep building; only the
    // canonical repo promises notarized artifacts.
    expect(prepare).toContain("::warning::Apple signing secrets absent");
  });

  it("runs the artifact verification on every canonical macOS leg", () => {
    // Not merely when an identity happens to be set — that is the condition
    // that made the check skip precisely when it was needed.
    const verify = step(build, "Verify the macOS build is signed, notarized and stapled");
    expect(verify).toContain("source=Notarized Developer ID");
    // The whole condition, not a fragment of it: with `&&` in place of `||`
    // the canonical arm only runs when an identity was exported, which is the
    // condition that made the check skip precisely when it was needed.
    expect(verify).toContain(
      [
        "        if: >-",
        "          matrix.os == 'macos-latest'",
        "          && (env.APPLE_SIGNING_IDENTITY != ''",
        "          || github.repository == 'tstone-1/dblitz')",
        "        run: |",
      ].join("\n"),
    );
  });
});

/**
 * BUILD.md is the release recipe for a PUBLIC repository, and it used to say
 * `git add -A` in two places. Blanket staging sweeps every untracked file in
 * the worktree into the release commit - a scratch script, a test database, a
 * file written for another branch - and in a public repo that is a
 * confidentiality problem as much as a tidiness one. The instruction is only
 * worth anything if it stays changed, hence this gate.
 */
describe("release instructions stage by explicit pathspec", () => {
  const build = readText("BUILD.md").split(/\r?\n/);
  // Command lines only. The document deliberately NAMES `git add -A` in prose
  // and in `#` comments to say not to use it, and that must not trip the check.
  const gitAddCommands = build
    .map((line) => line.trim())
    .filter((line) => line.startsWith("git add "));

  it("has git add commands to check at all", () => {
    // Emptiness control: a rewrite that removed the staging step entirely, or a
    // change to how the recipe is formatted, would otherwise pass silently.
    expect(gitAddCommands.length).toBeGreaterThan(0);
  });

  it("uses no blanket staging command", () => {
    const blanket = gitAddCommands.filter((line) =>
      /^git add\s+(-A\b|--all\b|\.\s*$|\.\s)/.test(line),
    );
    expect(blanket).toEqual([]);
  });
});

describe.skipIf(process.platform !== "win32")("local portable build verification", () => {
  it("rejects a failed or empty build despite an existing exe, and accepts a fresh matching one", () => {
    const dir = mkdtempSync(join(tmpdir(), "dblitz-local-build-"));
    try {
      const script = join(dir, "scripts", "build-local-windows.ps1");
      const release = join(dir, "src-tauri", "target", "release");
      const cli = join(dir, "node_modules", ".bin", "tauri.cmd");
      mkdirSync(dirname(script));
      mkdirSync(dirname(cli), { recursive: true });
      mkdirSync(release, { recursive: true });
      copyFileSync(join(root, "scripts", "build-local-windows.ps1"), script);
      const exe = join(release, "dblitz.exe");
      writeFileSync(exe, "previous test output");
      const env = { ...process.env, FIXTURE_EXE: process.execPath };
      const version = spawnSync(
        "pwsh",
        [
          "-NoProfile",
          "-Command",
          "(Get-Item -LiteralPath $env:FIXTURE_EXE).VersionInfo.ProductVersion",
        ],
        { env, encoding: "utf8" },
      );
      expect(version.status).toBe(0);
      writeFileSync(
        join(dir, "src-tauri", "tauri.conf.json"),
        JSON.stringify({ version: version.stdout.trim() }),
      );
      const run = (batch: string) => {
        writeFileSync(cli, `@echo off\r\n${batch}\r\n`);
        return spawnSync("pwsh", ["-NoProfile", "-File", script], { env, encoding: "utf8" });
      };
      for (const batch of ["exit /b 9", "exit /b 0"]) {
        expect(run(batch).status).toBe(1);
        expect(readFileSync(exe, "utf8")).toBe("previous test output");
      }
      const built = run('copy /y "%FIXTURE_EXE%" "src-tauri\\target\\release\\dblitz.exe" >nul');
      expect(built.status, built.stderr).toBe(0);
      expect(built.stdout).toContain("[OK] Built dblitz");
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  }, 30_000);
});

describe("workflow jobs are bounded and least-privileged", () => {
  for (const file of WORKFLOWS) {
    it(`gives every job in ${file} a timeout`, () => {
      // Only the `jobs:` section: the `on:` block has two-space keys too
      // (`push:`, `pull_request:`), and they are not jobs.
      const text = readText(file).split(/^jobs:$/m)[1] ?? "";
      const jobs = [...text.matchAll(/^ {2}([a-z][\w-]*):$/gm)].map((m) => m[1]);
      expect(jobs.length).toBeGreaterThan(0);
      const jobBlocks = text.split(/^ {2}(?=[a-z][\w-]*:$)/m).slice(1);
      const untimed = jobBlocks.filter((b) => !/^\s{4}timeout-minutes: \d+$/m.test(b));
      expect(untimed.map((b) => b.split(":")[0])).toEqual([]);
    });

    it(`${file} defaults to contents: read`, () => {
      expect(readText(file)).toMatch(/^permissions:\n {2}contents: read$/m);
    });
  }

  it("grants contents: write to exactly create-release, build and publish", () => {
    // The release jobs that write to the GitHub Release, and no other job in
    // any workflow: a step added to `quality` must not inherit a token that
    // can push to main.
    const writers: string[] = [];
    for (const file of WORKFLOWS) {
      const text = code(readText(file));
      // The workflow-level default is checked above; nothing before `jobs:`
      // may raise it.
      expect(text.split(/^jobs:$/m)[0]).not.toContain("contents: write");
      for (const [name, block] of jobs(text)) {
        if (/^\s+contents: write$/m.test(block)) writers.push(`${file}:${name}`);
      }
    }
    const release = ".github/workflows/release.yml";
    expect(writers.sort()).toEqual(
      [`${release}:build`, `${release}:create-release`, `${release}:publish`].sort(),
    );
    // update-tap authenticates as its own PAT throughout, so it takes nothing.
    expect(jobs(readText(release)).get("update-tap")).toMatch(/^ {4}permissions: \{\}$/m);
  });

  it("serializes releases on the workflow, not on the ref", () => {
    // Anchored to the workflow-level block: the build job has a
    // `cancel-in-progress: false` of its own, which kept a loose match green
    // with this one set to true.
    const release = readText(".github/workflows/release.yml");
    expect(release).toMatch(
      /^concurrency:\n {2}group: \$\{\{ github\.workflow \}\}\n {2}queue: max\n {2}cancel-in-progress: false$/m,
    );
  });

  it("installs Linux deps from the one shared list", () => {
    // Command lines only: the comment above each install quotes the bad form.
    const lines = WORKFLOWS.flatMap((f) => readText(f).split("\n")).filter(
      (l) => !l.trimStart().startsWith("#"),
    );
    // The publish job only needs the updater signature verifier.
    const installs = lines.filter(
      (l) => /apt-get install/.test(l) && l.trim() !== "sudo apt-get install -y minisign",
    );
    expect(installs.length).toBeGreaterThan(0);
    const inline = installs.filter((l) => !/apt-get install -y \$deps\b/.test(l));
    expect(inline).toEqual([]);
    expect(readText(".github/tauri-linux-deps.txt")).toContain("libayatana-appindicator3-dev");
  });
});

/**
 * A Linux binary runs only on a glibc at least as new as the one it was built
 * against, so the build image sets the oldest distribution the .deb and
 * AppImage support. `ubuntu-latest` moved from 24.04 to 26.04 in November 2026
 * with no change here; v26.10.5 was built on 24.04, and the first sign of the
 * move was the smoke job failing on a renamed WebDriver package. Moving the
 * image is a decision about supported distributions, so it is a diff.
 */
describe("Linux jobs run on a named Ubuntu image", () => {
  for (const file of WORKFLOWS) {
    it(`${file} never asks for ubuntu-latest`, () => {
      const lines = readText(file)
        .split("\n")
        .filter((l) => !l.trimStart().startsWith("#"));
      expect(lines.filter((l) => l.includes("ubuntu-latest"))).toEqual([]);
    });
  }

  it("builds the Linux release on the image the checks run on", () => {
    const release = readText(".github/workflows/release.yml");
    const checks = readText(".github/workflows/checks.yml");
    expect(release).toContain("- os: ubuntu-24.04");
    expect(release).toContain("if: matrix.os == 'ubuntu-24.04'");
    expect(checks).toContain("os: [ubuntu-24.04,");
  });
});

/**
 * A `${{ ... }}` expression in a `run:` block is pasted into the script text
 * before the shell sees it, so a value with a quote or a `$(` in it becomes
 * code. Runner contexts are read from the environment the runner sets
 * (`$GITHUB_REF_NAME`, `$GITHUB_REPOSITORY`, `$env:GITHUB_REF_NAME` in
 * PowerShell), and secrets and inputs are passed through a step's `env:`.
 */
describe("run blocks take runner values from the environment", () => {
  for (const file of WORKFLOWS) {
    it(`${file} interpolates no github, secrets or inputs context into a script`, () => {
      const blocks = runBlocks(readText(file));
      // Emptiness control: a parser that finds no blocks passes everything.
      expect(blocks.length).toBeGreaterThan(0);
      const interpolated = blocks.filter((b) => /\$\{\{\s*(github|secrets|inputs)\./.test(b));
      expect(interpolated).toEqual([]);
    });
  }

  it("reads the release's tag from the environment in every step that names it", () => {
    // Control for the parser: the blocks it returns are the ones that use the
    // variable, multi-line and one-line forms both.
    const blocks = runBlocks(readText(".github/workflows/release.yml"));
    expect(blocks.filter((b) => b.includes("GITHUB_REF_NAME")).length).toBeGreaterThanOrEqual(6);
    const publish = blocks.find((block) => block.includes('gh release edit "$GITHUB_REF_NAME"'));
    expect(publish).toContain("set -euo pipefail");
    expect(publish).toContain("latestRelease{tagName}");
    expect(publish).toContain('python3 scripts/release-latest.py "$GITHUB_REF_NAME"');
    expect(publish).toContain('--latest="$latest"');
  });
});

it("only exports a numeric draft ID and can retry a failed lookup", () => {
  const job = jobs(readText(".github/workflows/release.yml")).get("create-release")!;
  const block = runBlocks(job).find((body) => body.includes("gh release create"));
  expect(block).toBeDefined();
  const script = block!.replace(/^ {10}/gm, "");
  const dir = mkdtempSync(join(tmpdir(), "dblitz-draft-"));
  const simulate = (lookup: string) =>
    spawnSync(
      "bash",
      [
        "-e",
        "-c",
        [
          "export RUNNER_TEMP=. GITHUB_OUTPUT=result GITHUB_REF_NAME=v26.11.9",
          "gh() {",
          '  case "$2" in',
          "    create) (set -C; echo draft > draft) ;;",
          "    view) test -f draft || return 1",
          '          if [[ "$*" == *databaseId* ]]; then',
          '            case "$LOOKUP" in fail) return 1 ;; draft) echo 19 ;; published) return 0 ;; esac',
          "          fi ;;",
          "    *) return 1 ;;",
          "  esac",
          "}",
          script,
        ].join("\n"),
      ],
      { cwd: dir, env: { ...process.env, LOOKUP: lookup }, encoding: "utf8" },
    );
  try {
    writeFileSync(join(dir, "result"), "");
    expect(simulate("fail").status).toBe(1);
    expect(readFileSync(join(dir, "result"), "utf8")).toBe("");
    expect(readFileSync(join(dir, "draft"), "utf8").trim()).toBe("draft");
    expect(simulate("draft").status).toBe(0);
    expect(readFileSync(join(dir, "result"), "utf8").trim()).toBe("release_id=19");
    expect(simulate("published").status).toBe(1);
    expect(readFileSync(join(dir, "result"), "utf8").trim()).toBe("release_id=19");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

it("chooses Latest by numeric CalVer and fails closed on an unreadable release", () => {
  const python = process.platform === "win32" ? "python" : "python3";
  const run = (response: unknown) =>
    spawnSync(python, ["scripts/release-latest.py", "v26.11.9"], {
      cwd: root,
      input: JSON.stringify(response),
      encoding: "utf8",
    });
  for (const [tag, expected] of [
    [null, "true"],
    ["v26.11.8", "true"],
    ["v26.11.9", "true"],
    ["v26.11.10", "false"],
  ]) {
    const result = run({ data: { repository: { latestRelease: tag && { tagName: tag } } } });
    expect(result.status, result.stderr).toBe(0);
    expect(result.stdout.trim()).toBe(expected);
  }
  for (const bad of [
    { errors: [{}] },
    { data: { repository: {} } },
    { data: { repository: { latestRelease: { tagName: "invalid" } } } },
  ]) {
    expect(run(bad).status).not.toBe(0);
  }
});

it("keeps an older release retry from replacing a newer Homebrew cask", () => {
  const workflow = readText(".github/workflows/release.yml");
  const script = workflow.match(
    /python3 - "\$VERSION" "\$ARM_SHA" "\$INTEL_SHA" <<'PY'\n([\s\S]+?)\n {10}PY\n/,
  )?.[1];
  expect(script).toBeDefined();
  const source = script!.replace(/^ {10}/gm, "");
  const dir = mkdtempSync(join(tmpdir(), "dblitz-cask-"));
  try {
    mkdirSync(join(dir, "Casks"));
    const path = join(dir, "Casks", "dblitz.rb");
    const original =
      '  version "26.11.10"\n  sha256 arm:   "' +
      "0".repeat(64) +
      '",\n         intel: "' +
      "1".repeat(64) +
      '"\n';
    for (const version of ["26.11.9", "26.11.10", "26.12.0"]) {
      writeFileSync(path, original);
      const python = process.platform === "win32" ? "python" : "python3";
      const run = spawnSync(python, ["-", version, "2".repeat(64), "3".repeat(64)], {
        cwd: dir,
        input: source,
        encoding: "utf8",
      });
      expect(run.status, run.stderr).toBe(0);
      const cask = readFileSync(path, "utf8");
      if (version === "26.11.9") expect(cask).toBe(original);
      else {
        expect(cask).toContain('  version "' + version + '"');
        expect(cask).toContain("2".repeat(64));
      }
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

// Keep mutations in memory. An unrelated job always contains the same command,
// so widening the check to the entire workflow makes the negative control fail.
describe("required commands belong to their own job and step", () => {
  const fixtures = "python3 scripts/test-update-manifest.py";
  const mac = "Verify the macOS build is signed, notarized and stapled";
  const win = "Verify the Windows build is signed";
  const manifest = "Check the updater manifest covers every platform";
  const dmg = "Notarize and staple the macOS DMG";
  const checks = [
    ["frontend", "Type check", "npm run check"],
    ["frontend", "Unit tests", "npm test"],
    ["frontend", "Build", "npm run build"],
    ["frontend", "Test signed updater fixtures", fixtures],
    ["backend", "Format check", "cargo fmt --check"],
    ["backend", "Clippy", "cargo clippy --all-targets --all-features -- -D warnings"],
    ["backend", "Build native smoke binary", "npx tauri build --debug --no-bundle"],
    ["backend", "Check native webview cells", "node scripts/smoke-test.mjs --native"],
    [
      "backend",
      "Check the program needs no Visual C++ Redistributable",
      "node scripts/check-windows-imports.mjs src-tauri/target/debug/dblitz.exe",
    ],
    ["backend", "Tests", "cargo test"],
    [
      "smoke",
      "Build app (debug profile, bundled frontend assets)",
      "npx tauri build --debug --no-bundle",
    ],
    ["smoke", "Run smoke test", "xvfb-run --auto-servernum node scripts/smoke-test.mjs"],
  ];
  const release = [
    ["preflight", "Test signed updater fixtures", fixtures],
    ["quality", "Run quality gate", "npm run quality"],
    ["build", win, "scripts/verify-signature.ps1 -Signer $signer -Path $setup, $portable"],
    ["build", win, "scripts/verify-signature.ps1 -Signer $signer -Path $installed.FullName"],
    ["build", win, "node scripts/check-windows-imports.mjs $portable $program"],
    ["build", win, "$app = Start-Process $program -PassThru"],
    ["build", mac, 'xcrun stapler validate "$APP"'],
    [
      "build",
      mac,
      'codesign -dv --verbose=4 "$APP" 2>&1 | grep -q "Authority=Developer ID Application" \\',
    ],
    ["build", mac, 'codesign -dv --verbose=4 "$APP" 2>&1 | grep -q "flags=.*runtime" \\'],
    [
      "build",
      mac,
      'spctl -a -vvv -t exec "$APP" 2>&1 | grep -q "source=Notarized Developer ID" \\',
    ],
    ["build", dmg, 'xcrun stapler staple "$DMG"'],
    ["build", dmg, 'spctl -a -vvv -t open --context context:primary-signature "$DMG" 2>&1 \\'],
    ...["manifest/previous-config.json", "src-tauri/tauri.conf.json"].map((path) => [
      "publish",
      manifest,
      'python3 scripts/verify-update-manifest.py manifest "${GITHUB_REF_NAME#v}" ' + path,
    ]),
  ];
  for (const [file, requirements] of Object.entries({ checks, release })) {
    const source = readText(`.github/workflows/${file}.yml`).replaceAll("\r\n", "\n");
    it.each(requirements)(file + " / %s / %s requires %s", (job, name, command) => {
      function owner(text: string) {
        return step(jobs(text).get(job) ?? "", name);
      }
      function count(text: string) {
        return runBlocks(owner(text))
          .flatMap((block) => block.split("\n"))
          .filter((line) => line.trim() === command).length;
      }
      expect(count(source)).toBe(1);
      const block = owner(source);
      expect(source.split(block)).toHaveLength(2);
      const mutant =
        source.replace(block, () => block.replace(command, "echo removed")) +
        "\n  unrelated:\n    steps:\n      - name: Other\n        run: |\n          " +
        command +
        "\n";
      expect(mutant).toContain(command);
      expect(count(mutant)).toBe(0);
    });
  }
});
