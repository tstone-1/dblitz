import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { describe, expect, it } from "vitest";

import { importedDlls, redistributableDlls } from "../../scripts/check-windows-imports.mjs";

/** A 64-bit PE file with one section, holding only the two import tables. */
function pe(imports: string[], delayed: string[] = []): Buffer {
  const file = Buffer.alloc(0x1000);
  const raw = 0x400;
  const rva = 0x2000;
  file.write("MZ", 0);
  file.writeUInt32LE(0x80, 0x3c);
  file.write("PE\0\0", 0x80, "latin1");
  file.writeUInt16LE(1, 0x86); // sections
  file.writeUInt16LE(240, 0x94); // size of the optional header
  const optional = 0x98;
  file.writeUInt16LE(0x20b, optional);
  const section = optional + 240;
  file.writeUInt32LE(rva, section + 12);
  file.writeUInt32LE(0x800, section + 16);
  file.writeUInt32LE(raw, section + 20);
  let text = 0x400;
  const table = (directory: number, start: number, size: number, name: number, dlls: string[]) => {
    if (dlls.length === 0) return;
    file.writeUInt32LE(rva + start, optional + 112 + directory * 8);
    dlls.forEach((dll, i) => {
      file.writeUInt32LE(rva + text, raw + start + i * size + name);
      file.write(dll, raw + text, "latin1");
      text += dll.length + 1;
    });
  };
  table(1, 0, 20, 12, imports);
  table(13, 0x200, 32, 4, delayed);
  return file;
}

describe("the Windows import check", () => {
  it("has the linker setting in the tracked config, not in src-tauri's ignored one", () => {
    const config = readFileSync(".cargo/config.toml", "utf8").replaceAll("\r\n", "\n");
    expect(config).toContain(
      `\n[target.'cfg(all(windows, target_env = "msvc"))']\n` +
        `rustflags = ["-C", "target-feature=+crt-static"]\n`,
    );
  });

  it("reads both import tables", () => {
    expect(importedDlls(pe(["KERNEL32.dll", "MSVCP140.dll"], ["VCRUNTIME140_1.dll"]))).toEqual([
      "KERNEL32.dll",
      "MSVCP140.dll",
      "VCRUNTIME140_1.dll",
    ]);
  });

  it.each([
    "MSVCP140.dll",
    "msvcp140_atomic_wait.dll",
    "MSVCP140D.dll",
    "VCRUNTIME140.dll",
    "VCRUNTIME140_1.dll",
    "CONCRT140.dll",
    "VCOMP140.DLL",
    "ucrtbased.dll",
  ])("refuses %s", (dll) => {
    expect(redistributableDlls(["KERNEL32.dll", dll])).toEqual([dll]);
  });

  it("accepts what Windows itself ships", () => {
    const windows = ["kernel32.dll", "ucrtbase.dll", "api-ms-win-crt-heap-l1-1-0.dll", "ole32.dll"];
    expect(redistributableDlls(windows)).toEqual([]);
  });

  it("refuses a file it could not read instead of passing it", () => {
    expect(() => redistributableDlls([])).toThrow("kernel32.dll");
    expect(() => importedDlls(Buffer.alloc(0x200))).toThrow("not a PE file");
  });

  it("reports the verdict through the exit code of the command", () => {
    const dir = mkdtempSync(join(tmpdir(), "dblitz imports "));
    try {
      const run = (...args: string[]) =>
        spawnSync(process.execPath, ["scripts/check-windows-imports.mjs", ...args], {
          encoding: "utf8",
        });
      const good = join(dir, "good.exe");
      const bad = join(dir, "bad.exe");
      writeFileSync(good, pe(["KERNEL32.dll"]));
      writeFileSync(bad, pe(["KERNEL32.dll", "MSVCP140.dll"]));
      expect(run(good)).toMatchObject({ status: 0, stderr: "" });
      expect(run(good).stdout).toContain("[OK]");
      // The bad file first: a later good one must not clear the failure.
      expect(run(bad, good).status).toBe(1);
      expect(run(bad).stderr).toContain("MSVCP140.dll");
      expect(run().status).toBe(1);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});
