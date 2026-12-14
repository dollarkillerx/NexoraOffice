// Cells of a table: which one covers a covered position, the reading order for
// Tab, and which one a point is on (by the stored sizes; the stage asks the
// drawn table first, because a row may be drawn taller than its stored height).
// No DOM in here.

import type { TableGrid } from "../protocol";

export type CellPos = { row: number; col: number };

const spanOf = (n: number | undefined): number => Math.max(1, n ?? 1);

/** The cell that covers `(row, col)`: itself when it is not covered, else the merged cell (with `span`/`row_span`) over it. Null when the position is outside the grid or nothing covers it. */
export function coveringCell(grid: TableGrid, row: number, col: number): CellPos | null {
  const here = grid.rows[row]?.cells[col];
  if (!here) return null;
  if (!here.covered) return { row, col };
  for (let r = row; r >= 0; r--) {
    const cells = grid.rows[r]!.cells;
    for (let c = Math.min(col, cells.length - 1); c >= 0; c--) {
      const cell = cells[c]!;
      if (cell.covered) continue;
      if (r + spanOf(cell.row_span) > row && c + spanOf(cell.span) > col) return { row: r, col: c };
    }
  }
  return null;
}

/** The cells that can be typed in, row by row, left to right, covered ones left out. */
export function readingOrder(grid: TableGrid): CellPos[] {
  const out: CellPos[] = [];
  grid.rows.forEach((row, r) => row.cells.forEach((c, col) => { if (!c.covered) out.push({ row: r, col }); }));
  return out;
}

/** The cell after (`dir` 1) or before (-1) `from` in reading order; null at the ends (no wrapping) or when `from` is not a cell. */
export function stepCell(grid: TableGrid, from: CellPos, dir: 1 | -1): CellPos | null {
  const order = readingOrder(grid);
  const i = order.findIndex((p) => p.row === from.row && p.col === from.col);
  if (i < 0) return null;
  return order[i + dir] ?? null;
}

/**
 * The cell at (`x`, `y`), in the table's own pixels before turning (origin at its top left), with the columns and rows
 * taken at their stored sizes stretched over the table's `w` by `h` (as the drawn table does with its columns). Null outside.
 */
export function cellAtPoint(grid: TableGrid, w: number, h: number, x: number, y: number): CellPos | null {
  const sumW = grid.cols.reduce((a, b) => a + b, 0);
  const sumH = grid.rows.reduce((a, r) => a + r.height, 0);
  if (x < 0 || y < 0 || x > w || y > h || sumW <= 0 || sumH <= 0) return null;
  const fx = w / sumW;
  const fy = h / sumH;
  let col = -1;
  let at = 0;
  for (let i = 0; i < grid.cols.length; i++) {
    at += grid.cols[i]! * fx;
    if (x <= at) { col = i; break; }
  }
  let row = -1;
  at = 0;
  for (let i = 0; i < grid.rows.length; i++) {
    at += grid.rows[i]!.height * fy;
    if (y <= at) { row = i; break; }
  }
  return row < 0 || col < 0 ? null : coveringCell(grid, row, col);
}
