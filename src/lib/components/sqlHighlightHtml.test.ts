// @vitest-environment jsdom
import { expect, it } from "vitest";
import { highlightSqlHtml, SQL_MONO_STYLE } from "./sqlHighlightHtml";

/** [text, style] for every span, in order. */
function spans(html: string): [string, string][] {
  return [...html.matchAll(/<span style="([^"]*)">([^<]*)<\/span>/g)].map((m) => [m[2], m[1]]);
}

it("colours keywords, strings, numbers and comments, each in the monospace font", () => {
  const html = highlightSqlHtml("SELECT 'a<b', 42 -- note\nFROM t");
  const byText = Object.fromEntries(spans(html));
  expect(byText["SELECT"]).toContain("color:#0000ff;font-weight:bold;");
  expect(byText["FROM"]).toContain("color:#0000ff;font-weight:bold;");
  expect(byText["'a&lt;b'"]).toContain("color:#a31515;");
  expect(byText["42"]).toContain("color:#098658;");
  expect(byText["-- note"]).toContain("font-style:italic;");
  for (const [, style] of spans(html)) expect(style.startsWith(SQL_MONO_STYLE)).toBe(true);
});

it("reproduces the query text exactly, line breaks included", () => {
  const sql = "SELECT a,\n  b < 3\nFROM \"t\" WHERE x = 'it''s'";
  const html = highlightSqlHtml(sql);
  // Parsed as HTML, so every entity escapeHtml writes is decoded, not just two.
  const host = document.createElement("div");
  host.innerHTML = html;
  expect(host.textContent).toBe(sql);
});
