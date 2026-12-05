import { readdirSync, readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

/**
 * The NSIS installer keeps the install folder under
 * `HKCU\Software\<publisher>\<productName>`, and an upgrade reads that key to
 * find the installed copy. With no `bundle.publisher`, Tauri takes the
 * publisher from the second part of the identifier, so it is `tstone`. The
 * winget manifest declares the same value. See "The NSIS publisher must not
 * change" in docs/agent-notes.md before changing anything asserted here.
 */
type Config = { identifier?: string; productName?: string; bundle?: { publisher?: string } };

const srcTauri = new URL("../../src-tauri/", import.meta.url);
// Every config file, platform files and overlays included, read from the
// folder so that a new one is covered. Tauri accepts JSON5 and TOML too.
const files = readdirSync(srcTauri).filter((name) => /^tauri\..*(json5?|toml)$/i.test(name));
const read = (name: string): Config => JSON.parse(readFileSync(new URL(name, srcTauri), "utf8"));

describe("NSIS publisher", () => {
  it("derives from an unchanged identifier and product name", () => {
    const main = read("tauri.conf.json");
    expect(main.identifier).toBe("com.tstone.dblitz");
    expect(main.productName).toBe("dblitz");
  });

  it("reads every config file, all of them JSON", () => {
    expect(files).toEqual(
      expect.arrayContaining([
        "tauri.conf.json",
        "tauri.macos.conf.json",
        "tauri.signing.conf.json",
        "tauri.windows.conf.json",
      ]),
    );
    // A JSON5 or TOML config would not be parsed below.
    expect(files.filter((name) => !name.endsWith(".json"))).toEqual([]);
  });

  it.each(files)("%s sets no publisher of its own", (name) => {
    expect(read(name).bundle ?? {}).not.toHaveProperty("publisher");
  });

  it.each(files.filter((name) => name !== "tauri.conf.json"))(
    "%s overrides neither the identifier nor the product name",
    (name) => {
      const overlay = read(name);
      expect(overlay).not.toHaveProperty("identifier");
      expect(overlay).not.toHaveProperty("productName");
    },
  );
});
