import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { describe, expect, it } from "vitest";

// Repo root, two levels up from src/lib.
const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");

function readText(file: string): string {
  return readFileSync(join(root, file), "utf8");
}

function readJson(file: string): Record<string, unknown> {
  return JSON.parse(readText(file)) as Record<string, unknown>;
}

const release = readText(".github/workflows/release.yml");
const rehearsal = readText(".github/workflows/sign-rehearsal.yml");

/** The `build` job of release.yml, from its key to the next job's. */
const build = release.slice(release.indexOf("\n  build:"), release.indexOf("\n  publish:"));

/** The steps of a job, each from its `- ` line to the next one's. */
function steps(job: string): string[] {
  return job.split(/\n {6}- /).slice(1);
}

/**
 * The Windows release is signed with a certificate whose key cannot be
 * exported: what the workflow holds is a login. None of this can be run on a
 * development machine, and every part of it fails quietly when it is wrong: an
 * unsigned uninstaller builds green, a login passed to a leg that does not
 * sign is simply there, and an MSI that cannot be signed is uploaded like any
 * other file. These are file assertions because the real feedback loop is a
 * tag.
 */
describe("Windows signing configuration", () => {
  it("documents the release and the two files signed only in the rehearsal", () => {
    const readme = readText("README.md");
    const policy = readme.split("## Code signing policy")[1]?.split("### Privacy")[0];
    expect(policy).toContain("(.github/workflows/release.yml)");
    expect(policy).toContain("(.github/workflows/sign-rehearsal.yml)");
    expect(policy?.replace(/\s+/g, " ")).toContain(
      "a copy of the signing client and an old unsigned installer",
    );
    expect(rehearsal).toContain("Copy-Item (Get-Command ssign).Source work\\plain.exe");
    expect(rehearsal).toContain("--pattern '*_x64-setup.exe'");
  });
  it("names the sign command in an overlay, not in the main config", () => {
    const overlay = readJson("src-tauri/tauri.signing.conf.json");
    const windows = (overlay.bundle as Record<string, unknown>).windows as Record<string, unknown>;
    // `%1` is the placeholder Tauri replaces with the file's path.
    expect(windows.signCommand).toEqual({ cmd: "sign-windows.cmd", args: ["%1"] });

    // In tauri.conf.json it would make every local Windows build ask for the
    // signing login.
    const main = readJson("src-tauri/tauri.conf.json");
    const mainWindows = (main.bundle as Record<string, unknown>).windows as
      Record<string, unknown> | undefined;
    expect(mainWindows?.signCommand).toBeUndefined();
  });

  it("builds no MSI on Windows and leaves the other platforms alone", () => {
    // The signing client signs executables only, and a release with a signed
    // installer beside an unsigned package is worse than one without it.
    const windows = readJson("src-tauri/tauri.windows.conf.json");
    expect((windows.bundle as Record<string, unknown>).targets).toEqual(["nsis"]);
    // dmg, AppImage, deb and rpm still come from "all".
    const main = readJson("src-tauri/tauri.conf.json");
    expect((main.bundle as Record<string, unknown>).targets).toBe("all");
  });

  it("finds the signing script through the environment, not beside the wrapper", () => {
    // makensis starts the wrapper by name through PATH from its own folder,
    // where %~dp0 is that folder: the uninstaller then stays unsigned and the
    // build stays green.
    const commands = readText("scripts/sign-windows.cmd")
      .split(/\r?\n/)
      .filter((line) => !/^\s*rem\b/i.test(line));
    expect(commands.length).toBeGreaterThan(3);
    expect(commands.join("\n")).not.toContain("%~dp0");
    expect(commands.join("\n")).toContain('"%DBLITZ_SIGN_SCRIPT%" %1');
    for (const workflow of [build, rehearsal]) {
      expect(workflow).toContain(
        "DBLITZ_SIGN_SCRIPT: ${{ github.workspace }}/scripts/sign-windows.ps1",
      );
    }
  });

  it("signs into a separate folder and copies back", () => {
    // ssign replaces a file by rename, which fails while Tauri still has the
    // file open.
    const script = readText("scripts/sign-windows.ps1");
    expect(script).toContain("ssign --verbose --output-dir $signed $Path");
    expect(script).toContain("Copy-Item -LiteralPath $copy -Destination $Path -Force");
  });
});

describe("release workflow Windows signing", () => {
  it("reads the build job", () => {
    // Emptiness control for the slice every assertion below reads.
    expect(build).toContain("Build and upload artifacts");
    expect(steps(build).length).toBeGreaterThan(10);
  });

  it("marks the two Windows legs as signing, and no other", () => {
    const legs = build.split(/\n {10}- os: /).slice(1);
    expect(legs.length).toBe(5);
    const signing = legs.filter((leg) => /^\s*signs-windows: true$/m.test(leg));
    expect(signing.map((leg) => leg.split("\n")[0])).toEqual(["windows-latest", "windows-11-arm"]);
    for (const leg of legs) {
      expect(leg).toMatch(/^\s*signs-windows: (true|false)$/m);
    }
  });

  it("builds Windows on ARM natively and names each Windows leg's architecture", () => {
    const legs = build.split(/\n {10}- os: /).slice(1);
    const arch = (os: string) => {
      const leg = legs.find((l) => l.startsWith(`${os}\n`));
      expect(leg).toBeDefined();
      // No `--target`: the Windows steps read `target/release`, where only a
      // build for the runner's own architecture lands.
      expect(leg).toMatch(/^\s*target: ''$/m);
      return /^\s*windows-arch: (\w+)$/m.exec(leg ?? "")?.[1];
    };
    expect(arch("windows-latest")).toBe("x64");
    expect(arch("windows-11-arm")).toBe("arm64");
  });

  it("gives the signing environment to that leg only", () => {
    expect(build).toContain("environment: ${{ matrix.signs-windows && 'signing' || '' }}");
  });

  it("hands the Certum login to no step that runs on another leg", () => {
    const withLogin = steps(build).filter((step) => step.includes("secrets.CERTUM_"));
    // The check step, the build step, and the step that signs the portable
    // exe after the build.
    expect(withLogin.length).toBe(3);
    for (const step of withLogin) {
      const guardedStep = /^ {8}if: matrix\.signs-windows$/m.test(step);
      const lines = step.split("\n").filter((line) => line.includes("secrets.CERTUM_"));
      const guardedLines = lines.every((line) =>
        /\$\{\{ matrix\.signs-windows && secrets\.CERTUM_\w+ \|\| '' \}\}/.test(line),
      );
      expect(guardedStep || guardedLines).toBe(true);
    }
    // And nowhere outside the build job.
    expect(release.split("secrets.CERTUM_").length).toBe(build.split("secrets.CERTUM_").length);
  });

  it("applies the signing overlay on that leg only, with a path built in the step", () => {
    // `github.workspace` is empty inside a matrix, so a path put together
    // there starts at the drive's root.
    expect(build).toContain(
      "${{ matrix.signs-windows && format('--config {0}/src-tauri/tauri.signing.conf.json', github.workspace) || '' }}",
    );
    const matrix = build.slice(build.indexOf("matrix:"), build.indexOf("runs-on:"));
    expect(matrix).toContain("signs-windows: true");
    expect(
      matrix
        .split("\n")
        .filter((l) => !l.trim().startsWith("#"))
        .join("\n"),
    ).not.toContain("github.workspace");
  });

  it("leaves no token in the checkout of the job that builds the signing client", () => {
    const checkout = steps(build)[0];
    expect(checkout).toContain("actions/checkout@");
    expect(checkout).toContain("persist-credentials: false");
  });

  it("removes the signing session and prints the log even when the build failed", () => {
    for (const name of [
      "Remove the Windows signing session",
      "Show what the signing client said",
    ]) {
      const step = steps(build).find((s) => s.startsWith(`name: ${name}\n`));
      expect(step).toBeDefined();
      expect(step).toMatch(/^ {8}if: always\(\) && matrix\.signs-windows$/m);
    }
  });

  it("reads the signatures back before the portable exe is uploaded", () => {
    const names = steps(build).map((step) => step.split("\n")[0]);
    const verify = names.indexOf("name: Verify the Windows build is signed");
    const upload = names.indexOf("name: Upload portable exe");
    const built = names.indexOf("name: Build and upload artifacts");
    const portable = names.indexOf("name: Sign the portable exe");
    const forget = names.indexOf("name: Remove the Windows signing session");
    expect(built).toBeGreaterThan(-1);
    // Tauri puts the unsigned executable back after packing it, so the
    // portable exe is signed by a step of its own: after the build, inside
    // the session the build opened, and before that session is removed.
    expect(portable).toBeGreaterThan(built);
    expect(forget).toBeGreaterThan(portable);
    expect(verify).toBeGreaterThan(forget);
    expect(upload).toBeGreaterThan(verify);
    const sign = steps(build)[portable];
    expect(sign).toMatch(/^ {8}if: matrix\.signs-windows$/m);
    expect(sign).toContain("CERTUM_OTP: ${{ secrets.CERTUM_OTP_URI }}");
    expect(sign).toContain("DBLITZ_SIGN_SCRIPT: ${{ github.workspace }}/scripts/sign-windows.ps1");
    expect(sign).toContain('"src-tauri/target/release/$($conf.productName).exe"');
    expect(sign).toContain("if ($before -eq 'Valid') { exit 0 }");
    expect(sign).toContain('cmd /c "`"sign-windows.cmd`" `"$portable`""');
    expect(sign).toContain("if ($code -ne 0)");

    const step = steps(build)[verify];
    expect(step).toMatch(/^ {8}if: matrix\.signs-windows$/m);
    expect(step).toContain("$signer = 'Open Source Developer Timo Stein'");
    // The installer and the portable exe, then what the installer leaves on
    // the disk, the uninstaller among it.
    expect(step).toContain("scripts/verify-signature.ps1 -Signer $signer -Path $setup, $portable");
    expect(step).toContain("'uninstall.exe'");
    expect(step).toContain(
      "scripts/verify-signature.ps1 -Signer $signer -Path $installed.FullName",
    );
    // The installer is found by the leg's architecture, and the executable
    // is checked to be built for it.
    expect(step).toContain("WINDOWS_ARCH: ${{ matrix.windows-arch }}");
    expect(step).toContain(
      '$setup = "$bundle/nsis/${name}_$($conf.version)_$($env:WINDOWS_ARCH)-setup.exe"',
    );
    expect(step).toContain("$machines = @{ x64 = 0x8664; arm64 = 0xAA64 }");
    expect(step).toContain("$machine -ne $machines[$env:WINDOWS_ARCH]");
    // The upload takes the file the step read.
    expect(steps(build)[upload]).toContain("src-tauri/target/release/dblitz.exe");
    expect(step).toContain('$portable = "src-tauri/target/release/$name.exe"');
  });

  it("uploads one portable exe per Windows leg, under names that do not collide", () => {
    const upload = steps(build).find((s) => s.startsWith("name: Upload portable exe\n"));
    expect(upload).toBeDefined();
    // Both Windows legs, not only the one on `windows-latest`.
    expect(upload).toMatch(/^ {8}if: matrix\.signs-windows$/m);
    expect(upload).toContain("WINDOWS_ARCH: ${{ matrix.windows-arch }}");
    // x64 keeps `dblitz.exe`; any other arch is renamed before the upload,
    // because `--clobber` would otherwise replace the other leg's file.
    expect(upload).toContain("if ($env:WINDOWS_ARCH -ne 'x64') {");
    expect(upload).toContain('"dblitz-$($env:WINDOWS_ARCH).exe"');
    expect(upload).toContain("gh release upload $env:GITHUB_REF_NAME $portable --clobber");
  });
});

describe("everything that signs logs in one at a time, with the same client", () => {
  it("shares one concurrency group that cancels nothing", () => {
    expect(build).toContain(
      "    concurrency:\n" +
        "      group: ${{ matrix.signs-windows && 'certum-signing' || format('release-build-{0}-{1}-{2}', github.run_id, matrix.os, matrix.target) }}\n" +
        "      cancel-in-progress: false",
    );
    expect(rehearsal).toMatch(
      /^concurrency:\n {2}group: certum-signing\n {2}cancel-in-progress: false$/m,
    );
  });

  it("builds the same pinned commit of the signing client in both workflows", () => {
    const pins = [build, rehearsal].map((text) => /SSIGN_REV: ([0-9a-f]{40})$/m.exec(text)?.[1]);
    expect(pins[0]).toBeDefined();
    expect(pins[0]).toBe(pins[1]);
    for (const text of [build, rehearsal]) {
      expect(text).toContain(
        "cargo install --locked --git https://github.com/Le-Syl21/ssign --rev $env:SSIGN_REV --root $root ssign",
      );
    }
  });

  it("writes the pinned commit once in each workflow", () => {
    // A second copy is a second place to change, and the cache key would then
    // name one commit while the build compiles another.
    for (const text of [release, rehearsal]) {
      expect(text.match(/^\s*SSIGN_REV: /gm)?.length).toBe(1);
    }
    // In the build job's `env:`, where the cache step's `with:` can read it. A
    // step's own `env:` is not visible to another step.
    expect(build).toMatch(/^ {4}env:\n(?: {6}#.*\n)* {6}SSIGN_REV: [0-9a-f]{40}$/m);
    expect(rehearsal).toMatch(/^ {4}env:\n(?: {6}#.*\n)* {6}SSIGN_REV: [0-9a-f]{40}$/m);
  });

  it("keeps the built client in a cache whose key is the pinned commit", () => {
    const jobs: [string, string, string][] = [
      [build, "Restore the Windows signing client", "Build the Windows signing client"],
      [rehearsal, "Restore ssign", "Build ssign from the pinned commit"],
    ];
    for (const [job, restoreName, buildName] of jobs) {
      const names = steps(job).map((step) => step.split("\n")[0]);
      const restore = names.indexOf(`name: ${restoreName}`);
      const install = names.indexOf(`name: ${buildName}`);
      expect(restore).toBeGreaterThan(-1);
      // Restored immediately before the step that would otherwise build it.
      expect(install).toBe(restore + 1);

      const cache = steps(job)[restore];
      expect(cache).toMatch(/^ {8}id: ssign$/m);
      expect(cache).toMatch(/^ {8}uses: actions\/cache@[0-9a-f]{40} # v\d/m);
      // The folder `cargo install --root` writes to, and nothing else: the
      // cache holds this one program.
      expect(cache).toMatch(/^ {10}path: \$\{\{ runner\.temp \}\}\\ssign-client$/m);
      expect(cache).toMatch(
        /^ {10}key: ssign-\$\{\{ runner\.os \}\}-\$\{\{ runner\.arch \}\}-\$\{\{ env\.SSIGN_REV \}\}$/m,
      );
      // A fallback key would hand the login to a client built from another
      // commit. Read from the whole job, comments left out.
      const code = job
        .split("\n")
        .filter((line) => !line.trimStart().startsWith("#"))
        .join("\n");
      expect(code).toContain("key: ssign-");
      expect(code).not.toContain("restore-keys");

      const step = steps(job)[install];
      expect(step).toContain("$root = Join-Path $env:RUNNER_TEMP 'ssign-client'");
      expect(step).toContain("CACHED: ${{ steps.ssign.outputs.cache-hit }}");
      // Only the compile is left out on a hit. The client is started and the
      // wrapper copied in every run: a restored client that does not start
      // stops the job here, before anything is signed, and the wrapper is this
      // commit's and not the one the cache was saved with.
      const lines = step.split("\n").map((line) => line.trim());
      const hit = lines.indexOf("if ($env:CACHED -eq 'true') {");
      const miss = lines.indexOf("} else {");
      const end = lines.indexOf("}", miss);
      const at = (text: string) => lines.findIndex((line) => line.startsWith(text));
      expect(hit).toBeGreaterThan(-1);
      expect(miss).toBeGreaterThan(hit);
      expect(end).toBeGreaterThan(miss);
      expect(at("cargo install --locked")).toBeGreaterThan(miss);
      expect(at("cargo install --locked")).toBeLessThan(end);
      expect(at("& (Join-Path $bin 'ssign.exe') --version")).toBeGreaterThan(end);
      expect(
        at("Copy-Item (Join-Path $env:GITHUB_WORKSPACE 'scripts\\sign-windows.cmd') $bin -Force"),
      ).toBeGreaterThan(end);
      expect(at("Add-Content -Path $env:GITHUB_PATH -Value $bin")).toBeGreaterThan(end);
    }
    // In the release the cache step runs on the signing leg only.
    const restore = steps(build).find((s) =>
      s.startsWith("name: Restore the Windows signing client\n"),
    );
    expect(restore).toMatch(/^ {8}if: matrix\.signs-windows$/m);
  });

  it("says in BUILD.md which cache a release reads", () => {
    // The rule is not visible in the workflow: a release that finds no cache
    // builds the client and is green, so only the document says to run the
    // rehearsal on main after the commit changes.
    const doc = readText("BUILD.md").replace(/\s+/g, " ");
    expect(doc).toContain("### The cache of the signing client");
    expect(doc).toContain("only caches saved on the default branch");
    expect(doc).toContain("After changing `SSIGN_REV`, run the rehearsal on `main` once");
    expect(doc).not.toMatch(/built from (the|its) (pinned commit|source) in every run/);
    expect(readText("docs/agent-notes.md")).not.toMatch(
      /built from the pinned commit in every run/,
    );
  });

  it("keeps the rehearsal away from pull requests and inside the environment", () => {
    expect(rehearsal).toMatch(/^on:\n {2}workflow_dispatch:$/m);
    expect(rehearsal).not.toContain("pull_request");
    expect(rehearsal).toMatch(/^ {4}environment: signing$/m);
    expect(rehearsal).toContain("persist-credentials: false");
    expect(rehearsal).toMatch(/- name: Remove the cached session\n {8}if: always\(\)/);
  });
});
