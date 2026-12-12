// What the status bar shows for a selection: how many numbers, their sum and
// their average. Only cells that are loaded count.

import type { CellView, Range } from "../protocol";
import { MAX_COLS } from "../protocol";
import { keyCol, keyRow } from "./data";
import { numericValue } from "./style";

export type SelectionStats = { count: number; sum: number; average: number | null };

export function selectionStats(cells: ReadonlyMap<number, CellView>, range: Range): SelectionStats {
  let count = 0;
  let sum = 0;
  const area = (range.r1 - range.r0 + 1) * (range.c1 - range.c0 + 1);
  const take = (v: CellView | undefined) => {
    if (!v) return;
    const n = numericValue(v);
    if (n === null) return;
    count++;
    sum += n;
  };
  if (area <= cells.size) {
    for (let r = range.r0; r <= range.r1; r++) for (let c = range.c0; c <= range.c1; c++) take(cells.get(r * MAX_COLS + c));
  } else {
    for (const [k, v] of cells) {
      const r = keyRow(k);
      const c = keyCol(k);
      if (r >= range.r0 && r <= range.r1 && c >= range.c0 && c <= range.c1) take(v);
    }
  }
  return { count, sum, average: count > 0 ? sum / count : null };
}
