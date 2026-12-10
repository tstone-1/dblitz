import { describe, expect, it } from "vitest";
import { EMAIL_ROW_LIMIT, isNumericType, serializeQueryForEmail } from "./emailCopy";

const base = {
  sql: "SELECT name, qty FROM items WHERE note <> '<b>'",
  columns: ["name", "qty"],
  columnTypes: ["TEXT", "INTEGER"],
  rows: [
    ["a\tb", "3"],
    [null, "12"],
  ] as (string | null)[][],
  resultTruncated: false,
};

describe("serializeQueryForEmail", () => {
  it("puts the query, a header row and every row in the plain text", () => {
    const { text } = serializeQueryForEmail(base);
    expect(text.split("\r\n")).toEqual([
      base.sql,
      "",
      "name\tqty",
      '"a\tb"\t3',
      "NULL\t12",
      "",
      "2 rows",
    ]);
  });

  it("escapes the query and the cells in the HTML", () => {
    const { html } = serializeQueryForEmail({ ...base, rows: [["<x>&", "1"]] });
    expect(html).toContain("note &lt;&gt; '&lt;b&gt;'</span></pre>");
    expect(html).toContain(">&lt;x&gt;&amp;</td>");
    expect(html).not.toContain("<x>");
  });

  it("uses the highlighted query HTML when given", () => {
    const { html, text } = serializeQueryForEmail({ ...base, sqlHtml: "<span>HL</span>" });
    expect(html).toContain("<span>HL</span></pre>");
    expect(html).not.toContain("FROM items");
    expect(text.startsWith(base.sql)).toBe(true);
  });

  it("marks NULL as NULL, distinct from an empty string", () => {
    const { html } = serializeQueryForEmail({ ...base, rows: [[null, ""]] });
    expect(html).toMatch(/font-style:italic">NULL<\/td>/);
    expect(html).toMatch(/white-space:pre-wrap"><\/td>/);
  });

  it("right-aligns numeric columns only", () => {
    const { html } = serializeQueryForEmail({ ...base, rows: [["x", "1"]] });
    const cells = html.match(/<td style="[^"]*text-align:(\w+)/g) ?? [];
    expect(cells.map((c) => c.split("text-align:")[1])).toEqual(["left", "right"]);
  });

  it("caps the rows and says how many it shows", () => {
    const rows = Array.from({ length: EMAIL_ROW_LIMIT + 5 }, (_, i) => [`r${i}`, String(i)]);
    const { text, html } = serializeQueryForEmail({ ...base, rows });
    // One row for the query box, one for the header.
    expect((html.match(/<tr>/g) ?? []).length).toBe(EMAIL_ROW_LIMIT + 2);
    expect(text).toContain(`r${EMAIL_ROW_LIMIT - 1}\t`);
    expect(text).not.toContain(`r${EMAIL_ROW_LIMIT}\t`);
    expect(text.endsWith("First 1,000 rows of 1,005 rows")).toBe(true);
  });

  it("says so when the backend result cap was reached", () => {
    const { text } = serializeQueryForEmail({ ...base, resultTruncated: true });
    expect(text.endsWith("First 2 rows (result cap reached)")).toBe(true);
  });

  it("writes a header-only table for an empty result", () => {
    const { text, html } = serializeQueryForEmail({ ...base, rows: [] });
    expect(text.endsWith("name\tqty\r\n\r\n0 rows")).toBe(true);
    expect((html.match(/<tr>/g) ?? []).length).toBe(2);
  });
});

describe("isNumericType", () => {
  it.each([
    "INTEGER",
    "int",
    "BIGINT",
    "UBIGINT",
    "HUGEINT",
    "REAL",
    "DOUBLE",
    "FLOAT4",
    "DECIMAL(18,3)",
    "NUMERIC",
  ])("%s is numeric", (t) => expect(isNumericType(t)).toBe(true));
  it.each(["TEXT", "", "BLOB", "BIGINT[]", "INTERVAL", "POINT", "VARCHAR"])(
    "%s is not numeric",
    (t) => expect(isNumericType(t)).toBe(false),
  );
});
