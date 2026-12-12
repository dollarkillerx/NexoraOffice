// A1-style names: column letters, cell addresses and range text.

import type { Range } from "../protocol";

/** 0 -> "A", 25 -> "Z", 26 -> "AA", 16383 -> "XFD". */
export function colName(c: number): string {
  let n = c + 1;
  let s = "";
  while (n > 0) {
    const rem = (n - 1) % 26;
    s = String.fromCharCode(65 + rem) + s;
    n = Math.floor((n - 1) / 26);
  }
  return s;
}

/** "A" -> 0, "XFD" -> 16383; null when the text is not column letters. */
export function colIndex(name: string): number | null {
  if (!/^[A-Za-z]{1,3}$/.test(name)) return null;
  let n = 0;
  for (const ch of name.toUpperCase()) n = n * 26 + (ch.charCodeAt(0) - 64);
  return n - 1;
}

/** (0, 0) -> "A1". */
export function cellName(r: number, c: number): string {
  return `${colName(c)}${r + 1}`;
}

/** "B3" -> {r: 2, c: 1}; null when it is not a cell address. */
export function parseCell(text: string): { r: number; c: number } | null {
  const m = /^\$?([A-Za-z]{1,3})\$?(\d{1,7})$/.exec(text.trim());
  if (!m) return null;
  const c = colIndex(m[1]!);
  const r = Number(m[2]) - 1;
  if (c === null || r < 0) return null;
  return { r, c };
}

export function normalizeRange(a: { r: number; c: number }, b: { r: number; c: number }): Range {
  return { r0: Math.min(a.r, b.r), c0: Math.min(a.c, b.c), r1: Math.max(a.r, b.r), c1: Math.max(a.c, b.c) };
}

export function isSingleCell(range: Range): boolean {
  return range.r0 === range.r1 && range.c0 === range.c1;
}

export function rangeContains(range: Range, r: number, c: number): boolean {
  return r >= range.r0 && r <= range.r1 && c >= range.c0 && c <= range.c1;
}

export function rangesIntersect(a: Range, b: Range): boolean {
  return a.r0 <= b.r1 && b.r0 <= a.r1 && a.c0 <= b.c1 && b.c0 <= a.c1;
}

export function rangeCells(range: Range): number {
  return (range.r1 - range.r0 + 1) * (range.c1 - range.c0 + 1);
}

/** "B2:D9", or just "B2" for one cell. */
export function rangeName(range: Range): string {
  const a = cellName(range.r0, range.c0);
  return isSingleCell(range) ? a : `${a}:${cellName(range.r1, range.c1)}`;
}

/**
 * Parse the range text a history entry carries: "B2:D9", "B2", "3:5" (rows)
 * or "C:C" (columns). Whole rows and columns need the sheet's limits.
 */
export function parseRangeName(text: string, maxRows: number, maxCols: number): Range | null {
  const t = text.trim();
  let m = /^(\d+):(\d+)$/.exec(t);
  if (m) {
    const a = Number(m[1]) - 1;
    const b = Number(m[2]) - 1;
    if (a < 0 || b < 0) return null;
    return { r0: Math.min(a, b), c0: 0, r1: Math.max(a, b), c1: maxCols - 1 };
  }
  m = /^([A-Za-z]{1,3}):([A-Za-z]{1,3})$/.exec(t);
  if (m) {
    const a = colIndex(m[1]!);
    const b = colIndex(m[2]!);
    if (a === null || b === null) return null;
    return { r0: 0, c0: Math.min(a, b), r1: maxRows - 1, c1: Math.max(a, b) };
  }
  const parts = t.split(":");
  if (parts.length > 2) return null;
  const first = parseCell(parts[0]!);
  const second = parts.length === 2 ? parseCell(parts[1]!) : first;
  if (!first || !second) return null;
  return normalizeRange(first, second);
}
