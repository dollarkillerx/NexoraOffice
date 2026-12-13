// What the person can do to the selection, shared by the keyboard, the
// toolbar, the context menu and the phone's action sheet: move, extend,
// edit, clear, format, copy and paste, insert and delete.

import type { Align, Range, StylePatch } from "../protocol";
import { MAX_CELLS_PER_OP, MAX_COLS, MAX_ROWS } from "../protocol";
import { isSingleCell, normalizeRange } from "../store/a1";
import { fillCells, parseTsv, pasteCells, toTsv } from "../store/clipboard";
import type { Cell, DocStore } from "../store/doc";
import type { Session } from "../store/session";
import { type Dir, enterStep, jumpToEdge, stepDir, stepInSelection, tabStep } from "./nav";

export const ALL: Range = { r0: 0, c0: 0, r1: MAX_ROWS - 1, c1: MAX_COLS - 1 };

export function isWholeRows(r: Range): boolean {
  return r.c0 === 0 && r.c1 >= MAX_COLS - 1;
}

export function isWholeCols(r: Range): boolean {
  return r.r0 === 0 && r.r1 >= MAX_ROWS - 1;
}

export type SelectionKind = "cell" | "range" | "rows" | "cols" | "all";

export function selectionKind(r: Range): SelectionKind {
  if (isWholeRows(r) && isWholeCols(r)) return "all";
  if (isWholeRows(r)) return "rows";
  if (isWholeCols(r)) return "cols";
  return isSingleCell(r) ? "cell" : "range";
}

// Selecting ----------------------------------------------------------------------------

export function selectCell(store: DocStore, cell: Cell): void {
  const m = store.mergeIndex().find(cell.r, cell.c);
  if (m) store.select({ r: m.r0, c: m.c0 }, { r: m.r1, c: m.c1 }, m);
  else store.select(cell, cell);
}

/** Extend from the active cell to `cell`; merged blocks in the way are included. */
export function extendTo(store: DocStore, cell: Cell): void {
  const range = store.mergeIndex().expand(normalizeRange(store.active, cell));
  store.select(store.active, cell, range);
}

export function selectRows(store: DocStore, a: number, b: number, firstCol: number): void {
  const r0 = Math.min(a, b);
  const r1 = Math.max(a, b);
  store.select({ r: a, c: firstCol }, { r: b, c: firstCol }, { r0, c0: 0, r1, c1: MAX_COLS - 1 });
}

export function selectCols(store: DocStore, a: number, b: number, firstRow: number): void {
  const c0 = Math.min(a, b);
  const c1 = Math.max(a, b);
  store.select({ r: firstRow, c: a }, { r: firstRow, c: b }, { r0: 0, c0, r1: MAX_ROWS - 1, c1 });
}

export function selectAll(store: DocStore, firstRow = 0, firstCol = 0): void {
  store.select({ r: firstRow, c: firstCol }, { r: firstRow, c: firstCol }, ALL);
}

function filledFn(store: DocStore) {
  const sheet = store.activeSheet;
  return (r: number, c: number) => {
    const t = store.resolve(sheet, r, c).view?.t;
    return t !== undefined && t !== "";
  };
}

/** Where a movement key leads from `from`. */
export function target(store: DocStore, from: Cell, dir: Dir, jump: boolean): Cell {
  const merges = store.mergeIndex();
  if (!jump) return stepDir(from, dir, merges);
  const meta = store.currentMeta();
  return jumpToEdge(from, dir, filledFn(store), Math.max(0, (meta?.rows ?? 1) - 1), Math.max(0, (meta?.cols ?? 1) - 1));
}

/** Arrow keys: move the active cell, or with Shift the moving corner. Returns the cell to bring into view. */
export function moveSelection(store: DocStore, dir: Dir, opts: { extend: boolean; jump: boolean }): Cell {
  if (opts.extend) {
    const next = target(store, store.focus, dir, opts.jump);
    extendTo(store, next);
    return next;
  }
  const next = target(store, store.active, dir, opts.jump);
  selectCell(store, next);
  return next;
}

export function moveBy(store: DocStore, dr: number, dc: number, extend: boolean): Cell {
  const from = extend ? store.focus : store.active;
  const merges = store.mergeIndex();
  let cell = from;
  const n = Math.max(Math.abs(dr), Math.abs(dc));
  const dir: Dir = dr > 0 ? "down" : dr < 0 ? "up" : dc > 0 ? "right" : "left";
  for (let i = 0; i < n; i++) cell = stepDir(cell, dir, merges);
  if (extend) extendTo(store, cell);
  else selectCell(store, cell);
  return cell;
}

/** Tab or Enter: inside a multi-cell selection they walk through it, else they move the cell. */
export function advance(store: DocStore, kind: "tab" | "enter", backwards: boolean): Cell {
  const inside = stepInSelection(store.active, store.range, backwards, kind === "tab");
  if (inside) {
    store.select(inside, store.focus, store.range);
    return inside;
  }
  const merges = store.mergeIndex();
  if (kind === "tab") {
    const t = tabStep(store.active, store.tabRun, backwards, merges);
    selectCell(store, t.cell);
    store.tabRun = t.run; // selectCell ended the run; this one goes on
    return t.cell;
  }
  const next = enterStep(store.active, store.tabRun, backwards, merges);
  selectCell(store, next);
  return next;
}

// Editing --------------------------------------------------------------------------------------

/** Finish the edit: send the text unless nothing changed, then move as asked. */
export function commitEdit(store: DocStore, session: Session, move: "enter" | "shift-enter" | "tab" | "shift-tab" | null): Cell | null {
  const edit = store.edit;
  if (!edit) return null;
  const same = store.editTextAt(edit.r, edit.c) === edit.text;
  store.endEdit();
  if (!same && !store.readOnly) session.setCells([{ r: edit.r, c: edit.c, input: edit.text }], edit.sheet);
  if (!move) return null;
  return advance(store, move === "tab" || move === "shift-tab" ? "tab" : "enter", move.startsWith("shift"));
}

/**
 * The phone's Return: commit, move one row down and go on editing that cell
 * in the same bar. The edit is a new one in the store, but the phone's bar
 * stays mounted (the store tells it twice in one event, React draws once), so
 * the keyboard stays up. When nothing can be edited (read-only) the edit just
 * ends, as with a plain commit.
 */
export function commitAndEditNext(store: DocStore, session: Session): Cell | null {
  const next = commitEdit(store, session, "enter");
  if (next && !store.readOnly) store.beginEdit(store.editTextAt(next.r, next.c), "bar");
  return next;
}

export function clearContents(store: DocStore, session: Session): void {
  if (store.readOnly) return;
  session.clear(store.range, "contents");
}

// Formatting -----------------------------------------------------------------------------------------

export function format(store: DocStore, session: Session, patch: StylePatch): void {
  if (store.readOnly) return;
  session.format(store.range, patch);
}

export function toggleFlag(store: DocStore, session: Session, key: "bold" | "italic" | "underline" | "strike" | "wrap"): void {
  const cur = store.resolve(store.activeSheet, store.active.r, store.active.c).style[key];
  format(store, session, { [key]: cur ? null : true });
}

export function setAlign(store: DocStore, session: Session, align: Align): void {
  const cur = store.resolve(store.activeSheet, store.active.r, store.active.c).style.align;
  format(store, session, { align: cur === align ? null : align });
}

// Clipboard ---------------------------------------------------------------------------------------------

/** The selection as clipboard text; at most 50,000 cells, rows and columns beyond the used range are left out. */
export function selectionText(store: DocStore): string {
  const meta = store.currentMeta();
  const r = store.range;
  const r1 = Math.min(r.r1, Math.max(r.r0, (meta?.rows ?? 1) - 1));
  const c1 = Math.min(r.c1, Math.max(r.c0, (meta?.cols ?? 1) - 1));
  const rows: string[][] = [];
  let cells = 0;
  for (let rr = r.r0; rr <= r1; rr++) {
    const row: string[] = [];
    for (let cc = r.c0; cc <= c1; cc++) {
      const v = store.resolve(store.activeSheet, rr, cc).view;
      row.push(v ? (v.i ?? v.t ?? "") : "");
    }
    cells += row.length;
    rows.push(row);
    if (cells > MAX_CELLS_PER_OP) break;
  }
  return toTsv(rows);
}

/** Paste: one value fills a multi-cell selection, anything else is placed from the top-left cell. Returns false when too much would change. */
export function pasteText(store: DocStore, session: Session, text: string): boolean {
  if (store.readOnly) return false;
  const rows = parseTsv(text);
  const range = store.range;
  const single = rows.length === 1 && rows[0]!.length === 1;
  const cells = single && !isSingleCell(range)
    ? fillCells(rows[0]![0]!, session.clampToUsed(range, store.activeSheet))
    : pasteCells(rows, range.r0, range.c0);
  if (cells.length > MAX_CELLS_PER_OP) return false;
  session.setCells(cells);
  if (!single) {
    const last = cells[cells.length - 1];
    if (last) store.select({ r: range.r0, c: range.c0 }, { r: last.r, c: last.c });
  }
  return true;
}

// Rows and columns --------------------------------------------------------------------------------------------

export function insertBefore(store: DocStore, session: Session, axis: "row" | "col"): void {
  const r = store.range;
  const count = axis === "row" ? r.r1 - r.r0 + 1 : r.c1 - r.c0 + 1;
  if (count > 1000) return;
  session.apply({ type: "insert", sheet: store.activeSheet, axis, index: axis === "row" ? r.r0 : r.c0, count });
}

export function deleteSelected(store: DocStore, session: Session, axis: "row" | "col"): void {
  const r = store.range;
  const count = axis === "row" ? r.r1 - r.r0 + 1 : r.c1 - r.c0 + 1;
  if (count > 1000) return;
  session.apply({ type: "delete", sheet: store.activeSheet, axis, index: axis === "row" ? r.r0 : r.c0, count });
}
