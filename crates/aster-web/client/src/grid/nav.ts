// Moving the selection with the keyboard, as pure functions: one step (past
// merged blocks), jumping to the edge of data, paging, and moving inside a
// selection with Tab and Enter.

import type { Range } from "../protocol";
import { MAX_COLS, MAX_ROWS } from "../protocol";
import type { Cell } from "../store/doc";
import type { MergeIndex } from "./geometry";

export type Dir = "up" | "down" | "left" | "right";

const DELTA: Record<Dir, [number, number]> = { up: [-1, 0], down: [1, 0], left: [0, -1], right: [0, 1] };

const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));

/** One step; leaving a merged block starts from its far edge, and landing in one answers its top-left. */
export function stepCell(from: Cell, dr: number, dc: number, merges: MergeIndex, maxR = MAX_ROWS - 1, maxC = MAX_COLS - 1): Cell {
  const m = merges.find(from.r, from.c);
  let r = from.r;
  let c = from.c;
  if (m) {
    if (dr > 0) r = m.r1;
    else if (dr < 0) r = m.r0;
    if (dc > 0) c = m.c1;
    else if (dc < 0) c = m.c0;
  }
  r = clamp(r + dr, 0, maxR);
  c = clamp(c + dc, 0, maxC);
  const into = merges.find(r, c);
  return into ? { r: into.r0, c: into.c0 } : { r, c };
}

export function stepDir(from: Cell, dir: Dir, merges: MergeIndex): Cell {
  const [dr, dc] = DELTA[dir];
  return stepCell(from, dr, dc, merges);
}

/**
 * Ctrl/Cmd+arrow: from a filled cell followed by a filled one, to the end of
 * that run; otherwise to the next filled cell. With nothing ahead, to the last
 * used row or column in that direction, or to the edge of the sheet when
 * already there.
 */
export function jumpToEdge(from: Cell, dir: Dir, filled: (r: number, c: number) => boolean, lastRow: number, lastCol: number): Cell {
  const [dr, dc] = DELTA[dir];
  const maxR = MAX_ROWS - 1;
  const maxC = MAX_COLS - 1;
  const inside = (r: number, c: number) => r >= 0 && c >= 0 && r <= maxR && c <= maxC;
  let r = from.r;
  let c = from.c;
  const next = () => ({ r: r + dr, c: c + dc });
  let n = next();
  if (!inside(n.r, n.c)) return from;
  if (filled(r, c) && filled(n.r, n.c)) {
    // To the end of the run.
    while (inside(n.r, n.c) && filled(n.r, n.c)) {
      r = n.r;
      c = n.c;
      n = next();
    }
    return { r, c };
  }
  // To the next filled cell, looking only as far as data can be.
  const limitR = dr > 0 ? lastRow : dr < 0 ? 0 : r;
  const limitC = dc > 0 ? lastCol : dc < 0 ? 0 : c;
  let steps = 0;
  while (inside(n.r, n.c) && steps < 2_000_000) {
    r = n.r;
    c = n.c;
    if (filled(r, c)) return { r, c };
    if ((dr > 0 && r >= limitR) || (dr < 0 && r <= limitR) || (dc > 0 && c >= limitC) || (dc < 0 && c <= limitC)) break;
    n = next();
    steps++;
  }
  // Nothing ahead: the end of the used area, or the edge of the sheet if we are already past it.
  const atEnd = (dr > 0 && from.r >= limitR) || (dr < 0 && from.r <= limitR) || (dc > 0 && from.c >= limitC) || (dc < 0 && from.c <= limitC);
  if (atEnd) return { r: dr > 0 ? maxR : dr < 0 ? 0 : from.r, c: dc > 0 ? maxC : dc < 0 ? 0 : from.c };
  return { r: dr !== 0 ? limitR : from.r, c: dc !== 0 ? limitC : from.c };
}

/** Tab / Shift+Tab (along rows) and Enter / Shift+Enter (down columns) inside a selection of several cells; null when the selection is one cell. */
export function stepInSelection(active: Cell, range: Range, backwards: boolean, alongRows: boolean): Cell | null {
  if (range.r0 === range.r1 && range.c0 === range.c1) return null;
  let { r, c } = active;
  const d = backwards ? -1 : 1;
  if (alongRows) {
    c += d;
    if (c > range.c1) {
      c = range.c0;
      r += 1;
    } else if (c < range.c0) {
      c = range.c1;
      r -= 1;
    }
    if (r > range.r1) r = range.r0;
    else if (r < range.r0) r = range.r1;
  } else {
    r += d;
    if (r > range.r1) {
      r = range.r0;
      c += 1;
    } else if (r < range.r0) {
      r = range.r1;
      c -= 1;
    }
    if (c > range.c1) c = range.c0;
    else if (c < range.c0) c = range.c1;
  }
  return { r, c };
}

/**
 * Tab moves right (Shift+Tab left) and remembers the column where the run of
 * Tabs began; `run` is that column, or null when no run is going.
 */
export function tabStep(active: Cell, run: number | null, backwards: boolean, merges: MergeIndex): { cell: Cell; run: number } {
  return { cell: stepCell(active, 0, backwards ? -1 : 1, merges), run: run ?? active.c };
}

/**
 * Enter moves down (Shift+Enter up). After a run of Tabs it goes to the row
 * below in the column where the run began, as Excel and Google Sheets do.
 */
export function enterStep(active: Cell, run: number | null, backwards: boolean, merges: MergeIndex): Cell {
  const vertical = stepCell(active, backwards ? -1 : 1, 0, merges);
  if (run === null) return vertical;
  const m = merges.find(vertical.r, run);
  return m ? { r: m.r0, c: m.c0 } : { r: vertical.r, c: run };
}
