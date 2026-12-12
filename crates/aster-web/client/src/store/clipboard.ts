// The text a copy puts on the clipboard and a paste reads back: tab-separated
// columns, one line per row, with fields quoted when they hold a tab, a line
// break or a quote. This is the format Excel and Numbers use, so both ways
// work with them.

import type { Range } from "../protocol";
import { MAX_COLS, MAX_ROWS } from "../protocol";

function quoteField(value: string): string {
  return /[\t\r\n"]/.test(value) ? `"${value.replace(/"/g, '""')}"` : value;
}

export function toTsv(rows: string[][]): string {
  return rows.map((row) => row.map(quoteField).join("\t")).join("\n");
}

/**
 * Split clipboard text into rows of fields. A field that starts with a quote
 * runs to the closing quote, and may hold tabs, line breaks and "" for a
 * quote. Line breaks may be \n, \r\n or \r; one at the very end is not a row.
 */
export function parseTsv(text: string): string[][] {
  const rows: string[][] = [];
  let row: string[] = [];
  let field = "";
  let i = 0;
  const n = text.length;
  let atFieldStart = true;
  while (i < n) {
    const ch = text[i]!;
    if (atFieldStart && ch === '"') {
      // A quoted field.
      i++;
      for (;;) {
        if (i >= n) break;
        const q = text[i]!;
        if (q === '"') {
          if (text[i + 1] === '"') {
            field += '"';
            i += 2;
            continue;
          }
          i++;
          break;
        }
        field += q;
        i++;
      }
      atFieldStart = false;
      continue;
    }
    if (ch === "\t") {
      row.push(field);
      field = "";
      atFieldStart = true;
      i++;
    } else if (ch === "\n" || ch === "\r") {
      row.push(field);
      rows.push(row);
      row = [];
      field = "";
      atFieldStart = true;
      i += ch === "\r" && text[i + 1] === "\n" ? 2 : 1;
      if (i >= n) return rows; // a break at the very end does not start a row
    } else {
      field += ch;
      atFieldStart = false;
      i++;
    }
  }
  row.push(field);
  rows.push(row);
  return rows;
}

/** The cells a paste writes: the rows placed from (r0, c0), clipped to the sheet. */
export function pasteCells(rows: string[][], r0: number, c0: number): { r: number; c: number; input: string }[] {
  const out: { r: number; c: number; input: string }[] = [];
  rows.forEach((row, dr) => {
    row.forEach((input, dc) => {
      if (r0 + dr < MAX_ROWS && c0 + dc < MAX_COLS) out.push({ r: r0 + dr, c: c0 + dc, input });
    });
  });
  return out;
}

/** One value pasted onto a selection of several cells fills all of them. */
export function fillCells(value: string, range: Range): { r: number; c: number; input: string }[] {
  const out: { r: number; c: number; input: string }[] = [];
  for (let r = range.r0; r <= range.r1; r++) for (let c = range.c0; c <= range.c1; c++) out.push({ r, c, input: value });
  return out;
}
