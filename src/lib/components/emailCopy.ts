/**
 * "Copy for email" on the SQL tab: the executed query and its result as one
 * clipboard item, laid out to paste into an email client (Outlook in
 * particular) as a readable block rather than a spreadsheet range.
 *
 * Outlook's paste goes through Word's HTML import, which drops `<style>`
 * blocks and most class-based styling, so every style here is inline and
 * limited to properties Word keeps: borders, padding, background, font and
 * text alignment. The plain-text form (query, blank line, tab-separated table)
 * is what plain-text editors and chat clients take.
 *
 * NULL is written as `NULL`, as the grid shows it, because a reader of the
 * email cannot tell an empty string from a missing value otherwise. The grid's
 * own Ctrl+C writes NULL as an empty cell, which is right for a spreadsheet.
 *
 * Rows are capped at EMAIL_ROW_LIMIT: a SQL result can hold 50,000 rows, and
 * Outlook takes minutes to lay out a pasted table that size. The email states
 * how many rows it shows when it shows fewer than the query returned.
 */

import { escapeHtml, htmlCell, quoteField, type ClipboardTable } from "./clipboardTable";

export const EMAIL_ROW_LIMIT = 1000;

export interface EmailCopyInput {
  sql: string;
  columns: string[];
  /** Aligned 1:1 with `columns`; numeric columns are right-aligned. */
  columnTypes: string[];
  rows: (string | null)[][];
  /** The backend stopped at its result cap, so `rows` is not the whole result. */
  resultTruncated: boolean;
  /** `sql` already rendered as highlighted HTML (see sqlHighlightHtml.ts).
   *  Without it the query is copied escaped, in one colour. */
  sqlHtml?: string;
}

const FONT = "font-family:Calibri,Arial,sans-serif;font-size:10pt";
const MONO = "font-family:Consolas,'Courier New',monospace;font-size:10pt";
const CELL = "border:1px solid #bfbfbf;padding:3px 6px;vertical-align:top";

/**
 * SQLite and DuckDB numeric type names. Anchored so `INTERVAL`, `POINT` and
 * list types such as `BIGINT[]` stay left-aligned.
 */
const NUMERIC_TYPE =
  /^(U?(TINY|SMALL|BIG|HUGE)?INT(EGER)?\d*|REAL|DOUBLE|FLOAT\d*|(DECIMAL|NUMERIC)(\(.*\))?)$/i;

export function isNumericType(type: string): boolean {
  return NUMERIC_TYPE.test(type.trim());
}

function rowCountLine(shown: number, returned: number, resultTruncated: boolean): string {
  const noun = (n: number) => `${n.toLocaleString("en-US")} row${n === 1 ? "" : "s"}`;
  if (shown < returned)
    return `First ${noun(shown)} of ${noun(returned)}${resultTruncated ? " (result cap reached)" : ""}`;
  return resultTruncated ? `First ${noun(shown)} (result cap reached)` : noun(shown);
}

export function serializeQueryForEmail(input: EmailCopyInput): ClipboardTable {
  const { sql, columns, columnTypes, resultTruncated } = input;
  const rows = input.rows.slice(0, EMAIL_ROW_LIMIT);
  const countLine = rowCountLine(rows.length, input.rows.length, resultTruncated);
  const align = columns.map((_, i) => (isNumericType(columnTypes[i] ?? "") ? "right" : "left"));

  const textLines = [sql, "", columns.map(quoteField).join("\t")];
  for (const row of rows) textLines.push(row.map((c) => quoteField(c ?? "NULL")).join("\t"));
  textLines.push("", countLine);

  const head = columns
    .map(
      (c, i) =>
        `<th style="${CELL};background:#d9e1f2;text-align:${align[i]};font-weight:bold">${htmlCell(c)}</th>`,
    )
    .join("");
  const body = rows
    .map(
      (row) =>
        `<tr>${row
          .map((c, i) =>
            c === null
              ? `<td style="${CELL};text-align:${align[i]};color:#808080;font-style:italic">NULL</td>`
              : `<td style="${CELL};text-align:${align[i]};white-space:pre-wrap">${htmlCell(c)}</td>`,
          )
          .join("")}</tr>`,
    )
    .join("");

  const html =
    `<div style="${FONT}">` +
    `<table style="border-collapse:collapse;margin:0 0 10px 0" cellspacing="0" cellpadding="0"><tr>` +
    `<td style="background:#f6f8fa;border:1px solid #d0d7de;padding:6px 8px">` +
    `<pre style="${MONO};margin:0;white-space:pre-wrap">${input.sqlHtml ?? `<span style="${MONO}">${escapeHtml(sql)}</span>`}</pre>` +
    `</td></tr></table>` +
    `<table style="${FONT};border-collapse:collapse" border="1" cellspacing="0" cellpadding="0">` +
    `<tr>${head}</tr>${body}</table>` +
    `<p style="${FONT};color:#595959;margin:6px 0 0 0">${escapeHtml(countLine)}</p>` +
    `</div>`;

  return { text: textLines.join("\r\n"), html };
}
