// The confirmed state of one workbook as the server told it: sheet meta,
// styles and a sparse cache of cells filled window by window. No pending
// edits are mixed in here; those are laid over by DocStore. The same class
// holds a read-only version preview, which is a second copy of the same shape.

import type { CellView, Patch, Range, SheetMeta, Style, StyleTable, WorkbookInfo } from "../protocol";
import { MAX_COLS } from "../protocol";

/** Cells are fetched in aligned blocks, so "already asked for this" is one map lookup. */
export const BLOCK_ROWS = 64;
export const BLOCK_COLS = 32;
const BLOCK_STRIDE = MAX_COLS / BLOCK_COLS;

export const cellKey = (r: number, c: number): number => r * MAX_COLS + c;
export const keyRow = (k: number): number => Math.floor(k / MAX_COLS);
export const keyCol = (k: number): number => k % MAX_COLS;

export const blockKey = (br: number, bc: number): number => br * BLOCK_STRIDE + bc;

export function blockRange(br: number, bc: number): Range {
  return {
    r0: br * BLOCK_ROWS,
    c0: bc * BLOCK_COLS,
    r1: (br + 1) * BLOCK_ROWS - 1,
    c1: (bc + 1) * BLOCK_COLS - 1,
  };
}

/** The blocks that cover a range, as [br, bc] pairs. */
export function blocksOf(range: Range): [number, number][] {
  const out: [number, number][] = [];
  for (let br = Math.floor(range.r0 / BLOCK_ROWS); br <= Math.floor(range.r1 / BLOCK_ROWS); br++) {
    for (let bc = Math.floor(range.c0 / BLOCK_COLS); bc <= Math.floor(range.c1 / BLOCK_COLS); bc++) {
      out.push([br, bc]);
    }
  }
  return out;
}

/**
 * "loading": a request is out. "loaded": answered. "stale": has data from
 * before a reload, to be asked again but still shown meanwhile.
 */
export type BlockState = { state: "loading" | "loaded" | "stale"; hasData: boolean };

export type SheetData = {
  id: number;
  cells: Map<number, CellView>;
  blocks: Map<number, BlockState>;
};

/** A cell as the server sends it with nothing in it. */
export function isBlankView(v: CellView): boolean {
  return v.t === undefined && v.k === undefined && v.i === undefined && v.s === undefined && v.tc === undefined;
}

export type PatchEffect = {
  /** Every cell the patch touched. */
  cells: { sheet: number; r: number; c: number }[];
  /** Sheets whose cells must be read again. */
  reload: number[];
};

export class DocData {
  info: WorkbookInfo;
  readonly styles = new Map<number, Style>();
  readonly sheets = new Map<number, SheetData>();
  /** The saved version this copy shows, or undefined for the live workbook. */
  readonly version?: string;
  /** Bumped whenever cached cells are thrown away, so late answers can be recognised. */
  generation = 0;

  constructor(info: WorkbookInfo, version?: string) {
    this.info = info;
    this.version = version;
    this.syncSheets();
  }

  private syncSheets(): void {
    const live = new Set(this.info.sheets.map((s) => s.id));
    for (const id of live) {
      if (!this.sheets.has(id)) this.sheets.set(id, { id, cells: new Map(), blocks: new Map() });
    }
    for (const id of [...this.sheets.keys()]) if (!live.has(id)) this.sheets.delete(id);
  }

  get seq(): number {
    return this.info.seq;
  }

  setSeq(seq: number): void {
    this.info = { ...this.info, seq };
  }

  setTitle(title: string): void {
    this.info = { ...this.info, title };
  }

  /** Take new workbook info (a join, a reset): sheets that are gone are dropped. */
  setInfo(info: WorkbookInfo): void {
    this.info = info;
    this.syncSheets();
  }

  meta(sheetId: number): SheetMeta | undefined {
    return this.info.sheets.find((s) => s.id === sheetId);
  }

  mergeStyles(styles: StyleTable): void {
    for (const [id, st] of Object.entries(styles)) this.styles.set(Number(id), st);
  }

  style(id: number | undefined): Style | undefined {
    return id === undefined ? undefined : this.styles.get(id);
  }

  cell(sheetId: number, r: number, c: number): CellView | undefined {
    return this.sheets.get(sheetId)?.cells.get(cellKey(r, c));
  }

  blockState(sheetId: number, br: number, bc: number): BlockState | undefined {
    return this.sheets.get(sheetId)?.blocks.get(blockKey(br, bc));
  }

  /** True when the cache has data for this cell or knows it is blank. */
  isLoaded(sheetId: number, r: number, c: number): boolean {
    const b = this.blockState(sheetId, Math.floor(r / BLOCK_ROWS), Math.floor(c / BLOCK_COLS));
    return b !== undefined && (b.state !== "loading" || b.hasData);
  }

  markLoading(sheetId: number, br: number, bc: number): void {
    const sheet = this.sheets.get(sheetId);
    if (!sheet) return;
    const prev = sheet.blocks.get(blockKey(br, bc));
    sheet.blocks.set(blockKey(br, bc), { state: "loading", hasData: prev?.hasData ?? false });
  }

  /** The request failed or was cancelled: forget that it was out. */
  unmarkLoading(sheetId: number, br: number, bc: number): void {
    const sheet = this.sheets.get(sheetId);
    const b = sheet?.blocks.get(blockKey(br, bc));
    if (!sheet || !b) return;
    if (b.hasData) sheet.blocks.set(blockKey(br, bc), { state: "stale", hasData: true });
    else sheet.blocks.delete(blockKey(br, bc));
  }

  /** An answer to `sheet.cells`: replaces everything inside `range`. */
  applyRange(sheetId: number, range: Range, cells: CellView[], styles: StyleTable): void {
    const sheet = this.sheets.get(sheetId);
    if (!sheet) return;
    this.mergeStyles(styles);
    const area = (range.r1 - range.r0 + 1) * (range.c1 - range.c0 + 1);
    if (area <= sheet.cells.size) {
      for (let r = range.r0; r <= range.r1; r++) for (let c = range.c0; c <= range.c1; c++) sheet.cells.delete(cellKey(r, c));
    } else {
      for (const k of [...sheet.cells.keys()]) {
        const r = keyRow(k);
        const c = keyCol(k);
        if (r >= range.r0 && r <= range.r1 && c >= range.c0 && c <= range.c1) sheet.cells.delete(k);
      }
    }
    for (const v of cells) if (!isBlankView(v)) sheet.cells.set(cellKey(v.r, v.c), v);
  }

  markLoaded(sheetId: number, br: number, bc: number): void {
    this.sheets.get(sheetId)?.blocks.set(blockKey(br, bc), { state: "loaded", hasData: true });
  }

  /** Every block of a sheet is to be read again; what is cached stays on screen until then. */
  invalidate(sheetId?: number): void {
    this.generation += 1;
    for (const sheet of this.sheets.values()) {
      if (sheetId !== undefined && sheet.id !== sheetId) continue;
      for (const [k, b] of sheet.blocks) sheet.blocks.set(k, { state: "stale", hasData: b.hasData });
    }
  }

  /** Apply the patch of `op.applied` or `cells.updated`. */
  applyPatch(patch: Patch): PatchEffect {
    this.mergeStyles(patch.styles);
    if (patch.sheets) {
      this.info = { ...this.info, sheets: patch.sheets };
      this.syncSheets();
    }
    const touched: PatchEffect["cells"] = [];
    for (const group of patch.cells) {
      const sheet = this.sheets.get(group.sheet);
      if (!sheet) continue;
      for (const v of group.cells) {
        if (isBlankView(v)) sheet.cells.delete(cellKey(v.r, v.c));
        else sheet.cells.set(cellKey(v.r, v.c), v);
        touched.push({ sheet: group.sheet, r: v.r, c: v.c });
      }
    }
    const reload = (patch.reload ?? []).filter((id) => this.sheets.has(id));
    for (const id of reload) this.invalidate(id);
    return { cells: touched, reload };
  }

  /** `workbook.reset`: drop every cell and style and start again from the new info. */
  reset(info: WorkbookInfo): void {
    this.styles.clear();
    this.sheets.clear();
    this.generation += 1;
    this.info = info;
    this.syncSheets();
  }
}
