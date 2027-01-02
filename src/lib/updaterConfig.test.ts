import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { describe, expect, it } from "vitest";

// Repo root, two levels up from src/lib.
const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");

function readJson(file: string): Record<string, unknown> {
  return JSON.parse(readFileSync(join(root, file), "utf8")) as Record<string, unknown>;
}

function readText(file: string): string {
  return readFileSync(join(root, file), "utf8");
}

/**
 * Placeholder committed alongside the updater wiring so the config is complete
 * and reviewable before the signing key exists. This test is what stops it from
 * reaching a release: a build with a placeholder pubkey produces artifacts no
 * client can verify, and the failure would otherwise surface as "the update
 * silently never installs" on users' machines rather than here.
 */
const PUBKEY_PLACEHOLDER = "REPLACE_WITH_TAURI_SIGNER_PUBLIC_KEY";

/**
 * The updater's correctness depends on three files agreeing, and each fails
 * silently in its own way: a missing pubkey fails only on a user's machine, a
 * missing permission fails only at runtime in a packaged build, and an upload
 * can succeed even when a platform is absent from `latest.json`.
 * These are cheap file assertions precisely because the real feedback loop is
 * a published release nobody can update from.
 */
describe("updater configuration", () => {
  const conf = readJson("src-tauri/tauri.conf.json");
  const bundle = conf.bundle as Record<string, unknown>;
  const updater = (conf.plugins as Record<string, unknown>).updater as Record<string, unknown>;

  it("emits updater artifacts from the bundler", () => {
    // Without this the release builds no .app.tar.gz/.nsis.zip/.AppImage and no
    // .sig, so tauri-action has nothing to put in latest.json and skips it
    // entirely — a release that looks fine and updates nobody.
    expect(bundle.createUpdaterArtifacts).toBe(true);
  });

  it("carries a real signing public key", () => {
    const pubkey = updater.pubkey;
    expect(typeof pubkey).toBe("string");
    expect(pubkey).not.toBe(PUBKEY_PLACEHOLDER);
    expect((pubkey as string).length).toBeGreaterThan(0);
  });

  it("fetches the manifest over https from this repo's releases", () => {
    const endpoints = updater.endpoints as string[];
    expect(Array.isArray(endpoints)).toBe(true);
    expect(endpoints.length).toBeGreaterThan(0);
    for (const endpoint of endpoints) {
      // Plain http would let a network attacker serve a manifest; the minisign
      // signature still gates installation, but https costs nothing here. Tauri
      // validates this while deserializing the config, so a plain-http endpoint
      // makes the packaged app panic on startup rather than merely warn.
      expect(endpoint.startsWith("https://")).toBe(true);
    }
    expect(endpoints).toContain(
      "https://github.com/tstone-1/dblitz/releases/latest/download/latest.json",
    );
  });

  it("does not ship the insecure-transport escape hatch", () => {
    // Only ever acceptable in a throwaway local test build (see BUILD.md's
    // local verification recipe), which is exactly why it is easy to leave
    // behind. It would let a network attacker serve the manifest.
    expect(updater.dangerousInsecureTransportProtocol).toBeUndefined();
  });

  it("grants the main window updater and restart permissions", () => {
    const capability = readJson("src-tauri/capabilities/default.json");
    const permissions = capability.permissions as string[];
    expect(permissions).toContain("updater:default");
    expect(permissions).toContain("process:allow-restart");
  });
});

describe("release workflow updater wiring", () => {
  const workflow = readText(".github/workflows/release.yml")
    .split("\n")
    .filter((line) => !line.trimStart().startsWith("#"))
    .join("\n");
  const build = workflow.slice(workflow.indexOf("\n  build:"), workflow.indexOf("\n  publish:"));

  it("allows parallel builds and waits for the entire matrix before publishing", () => {
    expect(build).toMatch(/^ {4}strategy:\n {6}fail-fast: false\n {6}matrix:$/m);
    expect(build).not.toMatch(/^ +max-parallel:/m);
    const targets = [
      ...build.matchAll(/^ {10}- os: (.+)\n {12}target: (.+)\n {12}signs-windows: false$/gm),
    ];
    expect(new Set(targets.map(([, os, target]) => `${os}/${target}`)).size).toBe(3);
    expect(workflow).toMatch(/^ {2}publish:\n {4}needs: build$/m);
  });

  it("uses the action's manifest retries without retrying signing failures", () => {
    const upload = build
      .split(/\n {6}- /)
      .find((step) => step.includes("uses: tauri-apps/tauri-action@"));
    expect(upload).toContain("releaseId: ${{ needs.create-release.outputs.release_id }}");
    expect(upload).not.toMatch(/^ +retryAttempts:/m);
  });

  it("passes the signing key to the build", () => {
    // Without these, tauri-action logs "Signature not found for the updater
    // JSON. Skipping upload..." and SUCCEEDS. The release ships with installers
    // and no manifest, and the only symptom is users never updating.
    expect(build).toContain("TAURI_SIGNING_PRIVATE_KEY:");
    expect(build).toContain("TAURI_SIGNING_PRIVATE_KEY_PASSWORD:");
  });

  it("refuses to publish a release whose manifest is missing a platform", () => {
    // A leg that uploads no updater entry is green, so the manifest is read
    // back on the draft before `publish` flips it.
    const publish = workflow.slice(
      workflow.indexOf("\n  publish:"),
      workflow.indexOf("\n  update-tap:"),
    );
    const check = publish.indexOf("- name: Check the updater manifest covers every platform");
    const flip = publish.indexOf("- name: Publish release");
    expect(check).toBeGreaterThan(-1);
    expect(flip).toBeGreaterThan(check);
    const verify = publish.slice(check, flip);
    expect(verify).not.toMatch(/^ +(?:if|continue-on-error):/m);
    expect(verify).toContain(
      'python3 scripts/verify-update-manifest.py manifest "${GITHUB_REF_NAME#v}" src-tauri/tauri.conf.json',
    );
    expect(verify).toContain("repos/$GITHUB_REPOSITORY/releases/$release_id/assets?per_page=100");
    expect(verify).toContain("| jq -e 'add");
    expect(verify).toContain(
      'python3 scripts/verify-update-manifest.py manifest "${GITHUB_REF_NAME#v}" manifest/previous-config.json',
    );
  });

  it("points the Windows manifest entry at the NSIS installer", () => {
    // Defaults to false, which would put an MSI in latest.json. An MSI update
    // on top of an NSIS install produces a second, parallel installation
    // instead of an upgrade. No MSI is built any more (windowsSigning.test.ts),
    // so this holds the line only if one comes back.
    expect(workflow).toMatch(/updaterJsonPreferNsis:\s*true/);
  });
});
