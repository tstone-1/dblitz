/**
 * SQL as syntax-highlighted HTML with inline colours, for "Copy for email".
 *
 * Uses the same Lezer SQL parser (SQLite dialect) as the editor, so the copy
 * colours the same tokens. The editor's own colours are CSS variables, which
 * mean nothing in an email, so this has a fixed palette chosen for a white
 * mail background.
 *
 * Every token span carries the monospace font itself: Outlook's paste runs
 * through Word's HTML import, which can replace the font of a `<pre>` with its
 * own "HTML Preformatted" style, but keeps the font of an inline span.
 *
 * Imported dynamically from ExecuteSQL.svelte: `@codemirror/lang-sql` belongs
 * to the lazily loaded editor chunk and must not move into the startup bundle.
 */

import { SQLite } from "@codemirror/lang-sql";
import { highlightCode, tagHighlighter, tags } from "@lezer/highlight";
import { escapeHtml } from "./clipboardTable";

export const SQL_MONO_STYLE = "font-family:Consolas,'Courier New',monospace;font-size:10pt;";

// tagHighlighter joins the "classes" of every matching rule with a space; each
// value ends with ";" so a joined pair is still valid inline CSS.
const highlighter = tagHighlighter([
  { tag: tags.keyword, class: "color:#0000ff;font-weight:bold;" },
  { tag: tags.typeName, class: "color:#0000ff;" },
  { tag: tags.string, class: "color:#a31515;" },
  { tag: tags.number, class: "color:#098658;" },
  { tag: tags.bool, class: "color:#0000ff;" },
  { tag: tags.null, class: "color:#0000ff;" },
  { tag: tags.comment, class: "color:#008000;font-style:italic;" },
  { tag: tags.operator, class: "color:#666666;" },
  { tag: tags.special(tags.name), class: "color:#795e26;" },
]);

/** The query as HTML spans with inline styles; newlines are kept as `\n`. */
export function highlightSqlHtml(sql: string): string {
  const out: string[] = [];
  const tree = SQLite.language.parser.parse(sql);
  highlightCode(
    sql,
    tree,
    highlighter,
    (text, styles) => {
      out.push(`<span style="${SQL_MONO_STYLE}${styles}">${escapeHtml(text)}</span>`);
    },
    () => out.push("\n"),
  );
  return out.join("");
}
