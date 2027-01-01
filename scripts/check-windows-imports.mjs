// Fails when a Windows executable needs the Visual C++ Redistributable.
//
// Windows resolves the import table before the first line of the program runs,
// so a missing MSVCP140.dll cannot be reported by dblitz, and starting the
// program on a CI runner proves nothing: the runners have the runtime
// installed. This reads the table instead. The runtime is linked in by
// `crt-static` in .cargo/config.toml.
//
// Usage: node scripts/check-windows-imports.mjs <exe>...

import { isMainModule } from "./release-preflight.mjs";

// The DLLs of the Redistributable and their debug variants. The Universal CRT
// (ucrtbase.dll, api-ms-win-crt-*) is part of Windows 10 and 11; its debug
// variant is not.
const RUNTIME = /^(msvcp|msvcr|vcruntime|vccorlib|concrt|vcomp|vcamp|mfc)\d+|^ucrtbased\.dll$/i;

/**
 * Names in the import and delay-import tables of a 64-bit PE file.
 *
 * @param {Buffer} pe
 * @returns {string[]}
 */
export function importedDlls(pe) {
  const header = pe.readUInt32LE(0x3c);
  if (pe.toString("latin1", header, header + 4) !== "PE\0\0") throw new Error("not a PE file");
  const sectionCount = pe.readUInt16LE(header + 6);
  const optional = header + 24;
  if (pe.readUInt16LE(optional) !== 0x20b) throw new Error("not a 64-bit PE file");
  const sections = optional + pe.readUInt16LE(header + 20);

  /** @param {number} rva */
  const offset = (rva) => {
    for (let i = 0; i < sectionCount; i++) {
      const at = sections + i * 40;
      const start = pe.readUInt32LE(at + 12);
      if (rva >= start && rva < start + pe.readUInt32LE(at + 16))
        return rva - start + pe.readUInt32LE(at + 20);
    }
    throw new Error(`address 0x${rva.toString(16)} is in no section`);
  };

  const names = [];
  // [data directory, size of one descriptor, position of the name in it]
  for (const [directory, size, name] of [
    [1, 20, 12],
    [13, 32, 4],
  ]) {
    const table = pe.readUInt32LE(optional + 112 + directory * 8);
    if (table === 0) continue;
    for (let at = offset(table); pe.readUInt32LE(at + name) !== 0; at += size) {
      const start = offset(pe.readUInt32LE(at + name));
      names.push(pe.toString("latin1", start, pe.indexOf(0, start)));
    }
  }
  return names;
}

/**
 * @param {string[]} dlls
 * @returns {string[]}
 */
export function redistributableDlls(dlls) {
  // Every Windows program imports kernel32, so a list without it was misread.
  if (!dlls.some((dll) => dll.toLowerCase() === "kernel32.dll"))
    throw new Error("no import of kernel32.dll found, so the import table was not read");
  return dlls.filter((dll) => RUNTIME.test(dll));
}

if (isMainModule(import.meta)) {
  const { readFileSync } = await import("node:fs");
  const files = process.argv.slice(2);
  if (files.length === 0) {
    console.error("[FAIL] usage: node scripts/check-windows-imports.mjs <exe>...");
    process.exit(1);
  }
  for (const file of files) {
    const dlls = importedDlls(readFileSync(file));
    const needed = redistributableDlls(dlls);
    if (needed.length > 0) {
      console.error(`[FAIL] ${file} needs the Visual C++ Redistributable: ${needed.join(", ")}`);
      process.exitCode = 1;
    } else {
      console.log(`[OK] ${file}: ${dlls.length} imports, none from the Visual C++ Redistributable`);
    }
  }
}
