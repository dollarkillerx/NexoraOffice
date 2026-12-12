// Where things are on a sheet, as pure functions: positions from sparse sizes,
// frozen panes, merged cells, hit testing, what is visible, and how far the
// scrollable area reaches. Nothing here touches the DOM, so it is tested at
// the limits of the spreadsheet (1,048,576 rows, 16,384 columns).

import type { Range, SheetMeta } from "../protocol";
import { MAX_COLS, MAX_ROWS } from "../protocol";

// One axis: rows or columns ------------------------------------------------------

/**
 * Sizes along one axis: every index has the default size except a few
 * overrides. Positions are answered with a binary search over prefix sums,
 * so a million rows cost nothing to hold.
 */
export class Axis {
  readonly defaultSize: number;
  private readonly idx: number[];
  private readonly sizes: number[];
  /** cum[k] is how much the first k overrides add to the plain `index * defaultSize`. */
  private readonly cum: number[];

  constructor(defaultSize: number, overrides: readonly [number, number][]) {
    this.defaultSize = Math.max(1, defaultSize);
    const sorted = [...overrides].filter(([i, s]) => i >= 0 && s >= 0).sort((a, b) => a[0] - b[0]);
    this.idx = sorted.map((o) => o[0]);
    this.sizes = sorted.map((o) => o[1]);
    this.cum = [0];
    for (let k = 0; k < sorted.length; k++) this.cum.push(this.cum[k]! + this.sizes[k]! - this.defaultSize);
  }

  /** How many overrides sit before index i. */
  private below(i: number): number {
    let lo = 0;
    let hi = this.idx.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (this.idx[mid]! < i) lo = mid + 1;
      else hi = mid;
    }
    return lo;
  }

  /** Where index i starts. */
  offset(i: number): number {
    return i * this.defaultSize + this.cum[this.below(i)]!;
  }

  size(i: number): number {
    const k = this.below(i);
    return this.idx[k] === i ? this.sizes[k]! : this.defaultSize;
  }

  /** Where index i ends (the start of i + 1). */
  end(i: number): number {
    return this.offset(i) + this.size(i);
  }

  /** The index whose span contains `pos` (clamped to 0 for negative positions). */
  indexAt(pos: number): number {
    if (pos <= 0) return 0;
    // The last override that starts at or before pos.
    let lo = 0;
    let hi = this.idx.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      const start = this.idx[mid]! * this.defaultSize + this.cum[mid]!;
      if (start <= pos) lo = mid + 1;
      else hi = mid;
    }
    const k = lo - 1;
    if (k < 0) return Math.floor(pos / this.defaultSize);
    const start = this.idx[k]! * this.defaultSize + this.cum[k]!;
    const end = start + this.sizes[k]!;
    if (pos < end) return this.idx[k]!;
    return this.idx[k]! + 1 + Math.floor((pos - end) / this.defaultSize);
  }
}

// Merged cells --------------------------------------------------------------------

const BUCKET_ROWS = 64;
const TALL = 4096;

export class MergeIndex {
  readonly merges: readonly Range[];
  private buckets = new Map<number, Range[]>();
  private tall: Range[] = [];

  constructor(merges: readonly Range[]) {
    this.merges = merges;
    for (const m of merges) {
      if (m.r1 - m.r0 > TALL) {
        this.tall.push(m);
        continue;
      }
      for (let b = Math.floor(m.r0 / BUCKET_ROWS); b <= Math.floor(m.r1 / BUCKET_ROWS); b++) {
        const list = this.buckets.get(b);
        if (list) list.push(m);
        else this.buckets.set(b, [m]);
      }
    }
  }

  /** The merged block that covers this cell, if any. */
  find(r: number, c: number): Range | undefined {
    if (this.merges.length === 0) return undefined;
    for (const m of this.buckets.get(Math.floor(r / BUCKET_ROWS)) ?? []) {
      if (r >= m.r0 && r <= m.r1 && c >= m.c0 && c <= m.c1) return m;
    }
    for (const m of this.tall) if (r >= m.r0 && r <= m.r1 && c >= m.c0 && c <= m.c1) return m;
    return undefined;
  }

  /** The merged blocks that touch a range. */
  within(range: Range): Range[] {
    const out = new Set<Range>();
    const b0 = Math.floor(range.r0 / BUCKET_ROWS);
    const b1 = Math.floor(range.r1 / BUCKET_ROWS);
    if (b1 - b0 > 2000) {
      for (const m of this.merges) if (touches(m, range)) out.add(m);
    } else {
      for (let b = b0; b <= b1; b++) for (const m of this.buckets.get(b) ?? []) if (touches(m, range)) out.add(m);
    }
    for (const m of this.tall) if (touches(m, range)) out.add(m);
    return [...out];
  }

  /** The range grown until it cuts no merged block in two. */
  expand(range: Range): Range {
    let cur = range;
    for (let n = 0; n < 8; n++) {
      let grown = cur;
      for (const m of this.within(cur)) {
        grown = { r0: Math.min(grown.r0, m.r0), c0: Math.min(grown.c0, m.c0), r1: Math.max(grown.r1, m.r1), c1: Math.max(grown.c1, m.c1) };
      }
      if (grown.r0 === cur.r0 && grown.c0 === cur.c0 && grown.r1 === cur.r1 && grown.c1 === cur.c1) break;
      cur = grown;
    }
    return cur;
  }
}

function touches(m: Range, r: Range): boolean {
  return m.r0 <= r.r1 && r.r0 <= m.r1 && m.c0 <= r.c1 && r.c0 <= m.c1;
}

// The sheet's geometry ---------------------------------------------------------------

export type SheetGeometry = {
  rows: Axis;
  cols: Axis;
  frozenRows: number;
  frozenCols: number;
  merges: MergeIndex;
  /** Width of the row-number column and height of the column-letter row, in CSS pixels. */
  headerW: number;
  headerH: number;
};

export function makeGeometry(meta: SheetMeta, headerW: number, headerH: number): SheetGeometry {
  return {
    rows: new Axis(meta.default_row_height, meta.row_heights),
    cols: new Axis(meta.default_col_width, meta.col_widths),
    frozenRows: Math.min(meta.frozen_rows, 1000),
    frozenCols: Math.min(meta.frozen_cols, 100),
    merges: new MergeIndex(meta.merges),
    headerW,
    headerH,
  };
}

/** Wide enough for the biggest row number that could be shown. */
export function rowHeaderWidth(lastRow: number, base: number): number {
  const digits = String(Math.max(1, lastRow)).length;
  return Math.max(base, 14 + digits * 8);
}

// Positions on screen -----------------------------------------------------------------

/**
 * One axis laid out in a viewport: the frozen part stays where it is, the rest
 * moves with the scroll position. `pos(i)` is where index i starts on screen
 * (in the canvas's own coordinates), the header strip included.
 */
export class AxisLayout {
  readonly frozenSize: number;
  /** First and last index drawn in the scrolling part (last is inclusive; last < first when nothing fits). */
  readonly first: number;
  readonly last: number;

  constructor(
    readonly axis: Axis,
    readonly frozen: number,
    readonly header: number,
    readonly viewport: number,
    readonly scroll: number,
    readonly limit: number,
  ) {
    this.frozenSize = axis.offset(frozen);
    const room = Math.max(0, viewport - header - this.frozenSize);
    this.first = Math.min(Math.max(frozen, axis.indexAt(this.frozenSize + scroll)), limit);
    // The last index that starts before the right/bottom edge.
    const lastAt = axis.indexAt(this.frozenSize + scroll + room - 0.0001);
    this.last = Math.min(limit - 1, lastAt);
  }

  pos(i: number): number {
    return this.header + this.axis.offset(i) - (i >= this.frozen ? this.scroll : 0);
  }

  size(i: number): number {
    return this.axis.size(i);
  }

  /** Where the scrolling part begins on screen. */
  get scrollStart(): number {
    return this.header + this.frozenSize;
  }

  /** The index under a screen position along this axis: -1 on the header strip, -2 past the end of the sheet. */
  hit(p: number): number {
    if (p < this.header) return -1;
    const i = p < this.scrollStart ? this.axis.indexAt(p - this.header) : this.axis.indexAt(p - this.header + this.scroll);
    return i >= this.limit ? -2 : i;
  }
}

export type SheetLayout = {
  geo: SheetGeometry;
  rows: AxisLayout;
  cols: AxisLayout;
  width: number;
  height: number;
};

export function layoutSheet(geo: SheetGeometry, width: number, height: number, scrollX: number, scrollY: number, maxRows = MAX_ROWS, maxCols = MAX_COLS): SheetLayout {
  return {
    geo,
    width,
    height,
    rows: new AxisLayout(geo.rows, geo.frozenRows, geo.headerH, height, scrollY, maxRows),
    cols: new AxisLayout(geo.cols, geo.frozenCols, geo.headerW, width, scrollX, maxCols),
  };
}

export type CellRect = { x: number; y: number; w: number; h: number };

/** The rectangle of a cell, or of the whole merged block when the cell is part of one. */
export function cellRect(layout: SheetLayout, r: number, c: number): CellRect {
  const m = layout.geo.merges.find(r, c);
  const r0 = m ? m.r0 : r;
  const c0 = m ? m.c0 : c;
  const r1 = m ? m.r1 : r;
  const c1 = m ? m.c1 : c;
  const x = layout.cols.pos(c0);
  const y = layout.rows.pos(r0);
  return { x, y, w: layout.cols.pos(c1) + layout.cols.size(c1) - x, h: layout.rows.pos(r1) + layout.rows.size(r1) - y };
}

export function rangeRect(layout: SheetLayout, range: Range): CellRect {
  const x = layout.cols.pos(range.c0);
  const y = layout.rows.pos(range.r0);
  return {
    x,
    y,
    w: layout.cols.pos(range.c1) + layout.cols.size(range.c1) - x,
    h: layout.rows.pos(range.r1) + layout.rows.size(range.r1) - y,
  };
}

export type Hit =
  | { kind: "cell"; r: number; c: number }
  | { kind: "col"; c: number }
  | { kind: "row"; r: number }
  | { kind: "corner" }
  | { kind: "none" };

/** What is under a point of the canvas. A cell inside a merged block answers the block's top-left. */
export function hitTest(layout: SheetLayout, x: number, y: number): Hit {
  const c = layout.cols.hit(x);
  const r = layout.rows.hit(y);
  if (c === -2 || r === -2) return { kind: "none" };
  if (c === -1 && r === -1) return { kind: "corner" };
  if (r === -1) return { kind: "col", c };
  if (c === -1) return { kind: "row", r };
  const m = layout.geo.merges.find(r, c);
  return m ? { kind: "cell", r: m.r0, c: m.c0 } : { kind: "cell", r, c };
}

/** Which header edge a point is on, for dragging a size: the index of the row or column to resize. */
export function edgeHit(layout: SheetLayout, x: number, y: number, tolerance: number): { axis: "row" | "col"; index: number } | null {
  if (y >= 0 && y < layout.geo.headerH && x >= layout.geo.headerW) {
    const i = layout.cols.hit(x);
    if (i >= 0) {
      const start = layout.cols.pos(i);
      const end = start + layout.cols.size(i);
      if (Math.abs(x - end) <= tolerance) return { axis: "col", index: i };
      if (i > 0 && Math.abs(x - start) <= tolerance && start >= layout.cols.scrollStart) return { axis: "col", index: i - 1 };
    }
  }
  if (x >= 0 && x < layout.geo.headerW && y >= layout.geo.headerH) {
    const i = layout.rows.hit(y);
    if (i >= 0) {
      const start = layout.rows.pos(i);
      const end = start + layout.rows.size(i);
      if (Math.abs(y - end) <= tolerance) return { axis: "row", index: i };
      if (i > 0 && Math.abs(y - start) <= tolerance && start >= layout.rows.scrollStart) return { axis: "row", index: i - 1 };
    }
  }
  return null;
}

/** The cells that are on screen now: the frozen part and the scrolling part, with a margin around the latter. */
export function visibleRanges(layout: SheetLayout, marginRows: number, marginCols: number, maxRows = MAX_ROWS, maxCols = MAX_COLS): Range[] {
  const { rows, cols } = layout;
  const r0 = Math.max(rows.frozen, rows.first - marginRows);
  const r1 = Math.min(maxRows - 1, rows.last + marginRows);
  const c0 = Math.max(cols.frozen, cols.first - marginCols);
  const c1 = Math.min(maxCols - 1, cols.last + marginCols);
  const out: Range[] = [];
  const fr = rows.frozen - 1;
  const fc = cols.frozen - 1;
  if (r1 >= r0 && c1 >= c0) out.push({ r0, c0, r1, c1 });
  if (fr >= 0 && c1 >= c0) out.push({ r0: 0, c0, r1: fr, c1 });
  if (fc >= 0 && r1 >= r0) out.push({ r0, c0: 0, r1, c1: fc });
  if (fr >= 0 && fc >= 0) out.push({ r0: 0, c0: 0, r1: fr, c1: fc });
  return out;
}

// Extent and scrolling -------------------------------------------------------------------

/** Browsers stop honouring elements much taller than this; beyond it the scroll position is scaled. */
export const MAX_ELEMENT_PX = 10_000_000;

export type ScrollMetrics = {
  /** The size to give the spacer element. */
  element: number;
  /** Logical scroll position = DOM scroll position * scale. */
  scale: number;
};

/**
 * `content` is the logical size of the whole scrollable area along one axis
 * (header and frozen part included), `viewport` the visible size.
 */
export function scrollMetrics(content: number, viewport: number): ScrollMetrics {
  if (content <= MAX_ELEMENT_PX) return { element: Math.max(content, viewport), scale: 1 };
  const scale = (content - viewport) / (MAX_ELEMENT_PX - viewport);
  return { element: MAX_ELEMENT_PX, scale };
}

/** The logical size of the scrollable area along an axis for an extent of `count` indexes, the header strip included. */
export function contentSize(axis: Axis, header: number, count: number): number {
  return header + axis.offset(count);
}

/**
 * Grow the extent when the person has scrolled or moved near its end: it
 * stays at least `margin` indexes ahead of the last visible one.
 */
export function grownExtent(current: number, lastVisible: number, limit: number, margin: number): number {
  if (lastVisible + margin / 2 < current) return current;
  return Math.min(limit, Math.max(current, lastVisible + margin));
}

/** The scroll position (logical) that brings index `i` fully into the scrolling part, or the current one when it already is. */
export function scrollToShow(l: AxisLayout, i: number): number {
  if (i < l.frozen) return l.scroll;
  const start = l.axis.offset(i) - l.frozenSize; // within the scrolling content
  const end = start + l.axis.size(i);
  const room = Math.max(0, l.viewport - l.header - l.frozenSize);
  if (start < l.scroll) return Math.max(0, start);
  if (end > l.scroll + room) return Math.max(0, end - room);
  return l.scroll;
}
