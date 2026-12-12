import { describe, expect, it } from "vitest";
import type { Range, SheetMeta } from "../protocol";
import { MAX_COLS, MAX_ROWS } from "../protocol";
import {
  Axis, MAX_ELEMENT_PX, MergeIndex, cellRect, contentSize, edgeHit, grownExtent, hitTest, layoutSheet,
  makeGeometry, rangeRect, rowHeaderWidth, scrollMetrics, scrollToShow, visibleRanges,
} from "./geometry";

const meta = (over: Partial<SheetMeta> = {}): SheetMeta => ({
  id: 1, name: "S", rows: 10, cols: 5, default_row_height: 20, default_col_width: 64,
  row_heights: [], col_widths: [], frozen_rows: 0, frozen_cols: 0, merges: [], ...over,
});

describe("Axis", () => {
  it("is plain multiplication without overrides", () => {
    const a = new Axis(20, []);
    expect(a.offset(0)).toBe(0);
    expect(a.offset(7)).toBe(140);
    expect(a.size(7)).toBe(20);
    expect(a.indexAt(139.9)).toBe(6);
    expect(a.indexAt(140)).toBe(7);
    expect(a.indexAt(-5)).toBe(0);
  });

  it("accounts for sparse sizes", () => {
    const a = new Axis(20, [[2, 50], [5, 0], [6, 30]]);
    expect(a.offset(2)).toBe(40);
    expect(a.offset(3)).toBe(90);
    expect(a.offset(5)).toBe(130);
    expect(a.offset(6)).toBe(130); // the row before has no height
    expect(a.offset(7)).toBe(160);
    expect(a.size(2)).toBe(50);
    expect(a.size(5)).toBe(0);
    expect(a.end(6)).toBe(160);
  });

  it("finds the index at a position, whatever the overrides", () => {
    const a = new Axis(20, [[2, 50], [5, 0], [6, 30], [9, 10]]);
    for (let i = 0; i < 40; i++) {
      if (a.size(i) === 0) continue;
      const s = a.offset(i);
      expect(a.indexAt(s)).toBe(i);
      expect(a.indexAt(s + a.size(i) - 0.001)).toBe(i);
    }
  });

  it("is exact at the limits of the sheet", () => {
    const rows = new Axis(20, [[0, 28], [1_048_575, 40], [500_000, 100]]);
    const total = rows.offset(MAX_ROWS);
    expect(total).toBe(MAX_ROWS * 20 + 8 + 20 + 80);
    expect(rows.indexAt(total - 1)).toBe(MAX_ROWS - 1);
    expect(rows.indexAt(rows.offset(500_000) + 99)).toBe(500_000);
    expect(rows.indexAt(rows.offset(500_001))).toBe(500_001);
    const cols = new Axis(64, [[0, 120], [16_383, 200]]);
    expect(cols.offset(MAX_COLS)).toBe(MAX_COLS * 64 + 56 + 136);
    expect(cols.indexAt(cols.offset(16_383))).toBe(16_383);
  });
});

describe("MergeIndex", () => {
  const merges: Range[] = [
    { r0: 0, c0: 0, r1: 0, c1: 2 },
    { r0: 100, c0: 1, r1: 103, c1: 1 },
    { r0: 10, c0: 5, r1: 9000, c1: 5 },
  ];
  const idx = new MergeIndex(merges);

  it("finds the block that covers a cell, tall ones included", () => {
    expect(idx.find(0, 1)).toBe(merges[0]);
    expect(idx.find(1, 1)).toBeUndefined();
    expect(idx.find(102, 1)).toBe(merges[1]);
    expect(idx.find(8000, 5)).toBe(merges[2]);
    expect(idx.find(8000, 6)).toBeUndefined();
  });

  it("lists the blocks that touch a range and grows a range to cut none in two", () => {
    expect(idx.within({ r0: 0, c0: 2, r1: 5, c1: 3 })).toEqual([merges[0]]);
    expect(idx.expand({ r0: 0, c0: 1, r1: 0, c1: 1 })).toEqual({ r0: 0, c0: 0, r1: 0, c1: 2 });
    expect(idx.expand({ r0: 3, c0: 3, r1: 4, c1: 4 })).toEqual({ r0: 3, c0: 3, r1: 4, c1: 4 });
  });
});

describe("layout, hit testing and visible ranges", () => {
  const geo = makeGeometry(meta({ col_widths: [[0, 100]], row_heights: [[0, 30]], merges: [{ r0: 2, c0: 1, r1: 3, c1: 2 }] }), 40, 24);

  it("places cells after the headers and shifts them by the scroll position", () => {
    const l = layoutSheet(geo, 400, 300, 0, 0);
    expect(l.cols.pos(0)).toBe(40);
    expect(l.cols.pos(1)).toBe(140);
    expect(l.rows.pos(1)).toBe(54);
    const s = layoutSheet(geo, 400, 300, 70, 25);
    expect(s.cols.pos(1)).toBe(70);
    expect(s.rows.pos(1)).toBe(29);
  });

  it("hits headers, the corner and cells, and a merged block answers its top-left", () => {
    const l = layoutSheet(geo, 400, 300, 0, 0);
    expect(hitTest(l, 10, 10)).toEqual({ kind: "corner" });
    expect(hitTest(l, 100, 10)).toEqual({ kind: "col", c: 0 });
    expect(hitTest(l, 10, 100)).toEqual({ kind: "row", r: 3 });
    expect(hitTest(l, 50, 30)).toEqual({ kind: "cell", r: 0, c: 0 });
    // Row 3, column 2 is inside the merge that starts at row 2, column 1.
    const x = l.cols.pos(2) + 5;
    const y = l.rows.pos(3) + 5;
    expect(hitTest(l, x, y)).toEqual({ kind: "cell", r: 2, c: 1 });
    expect(cellRect(l, 3, 2)).toEqual({ x: l.cols.pos(1), y: l.rows.pos(2), w: 128, h: 40 });
    expect(rangeRect(l, { r0: 0, c0: 0, r1: 1, c1: 1 })).toEqual({ x: 40, y: 24, w: 164, h: 50 });
  });

  it("lists first and last visible indexes", () => {
    const l = layoutSheet(geo, 400, 300, 0, 0);
    expect(l.cols.first).toBe(0);
    expect(l.cols.last).toBe(5); // 40 + 100 + 64 * 4 = 396 < 400: index 5 starts at 396
    const s = layoutSheet(geo, 400, 300, 164, 0);
    expect(s.cols.first).toBe(2);
  });

  it("keeps the frozen part in place while the rest scrolls", () => {
    const g = makeGeometry(meta({ frozen_rows: 2, frozen_cols: 1, col_widths: [[0, 100]] }), 40, 24);
    const l = layoutSheet(g, 400, 300, 128, 60);
    expect(l.cols.pos(0)).toBe(40);
    expect(l.rows.pos(1)).toBe(44);
    // The first scrolling column is the one at content offset 100 + 128.
    expect(l.cols.first).toBe(3);
    expect(l.cols.pos(3)).toBe(40 + (100 + 64 + 64) - 128);
    expect(l.rows.first).toBe(5);
    // Hits: over the frozen strip the frozen index, past it the scrolled one.
    expect(hitTest(l, 60, 100)).toMatchObject({ kind: "cell", c: 0 });
    expect(hitTest(l, 160, 30)).toMatchObject({ kind: "cell", r: 0 });
    expect(hitTest(l, 150, 100)).toEqual({ kind: "cell", r: l.rows.hit(100), c: l.cols.hit(150) });
  });

  it("asks for the scrolling window with a margin and the frozen strips on their own", () => {
    const g = makeGeometry(meta({ frozen_rows: 1, frozen_cols: 1 }), 40, 24);
    const l = layoutSheet(g, 400, 300, 0, 2000);
    const ranges = visibleRanges(l, 10, 5);
    expect(ranges.length).toBe(4);
    expect(ranges[0]).toEqual({ r0: l.rows.first - 10, c0: 1, r1: l.rows.last + 10, c1: l.cols.last + 5 });
    expect(ranges[1]).toEqual({ r0: 0, c0: 1, r1: 0, c1: l.cols.last + 5 });
    expect(ranges[3]).toEqual({ r0: 0, c0: 0, r1: 0, c1: 0 });
  });

  it("works at the far end of a maximal sheet", () => {
    const g = makeGeometry(meta(), 56, 24);
    const total = g.rows.offset(MAX_ROWS);
    const l = layoutSheet(g, 1000, 800, 0, total - 800 + 24);
    expect(l.rows.last).toBe(MAX_ROWS - 1);
    expect(hitTest(l, 100, 790)).toEqual({ kind: "cell", r: MAX_ROWS - 1, c: 0 });
    expect(hitTest(l, 100, 799.99)).toMatchObject({ r: MAX_ROWS - 1 });
    const c = layoutSheet(g, 1000, 800, g.cols.offset(MAX_COLS) - 1000 + 56, 0);
    expect(c.cols.last).toBe(MAX_COLS - 1);
    expect(visibleRanges(c, 50, 50)[0]!.c1).toBe(MAX_COLS - 1);
  });
});

describe("resize handles", () => {
  const geo = makeGeometry(meta(), 40, 24);
  const l = layoutSheet(geo, 400, 300, 0, 0);

  it("finds a column edge on the header and a row edge on the row numbers", () => {
    expect(edgeHit(l, 40 + 64 + 2, 10, 4)).toEqual({ axis: "col", index: 0 });
    expect(edgeHit(l, 40 + 64 - 3, 10, 4)).toEqual({ axis: "col", index: 0 });
    expect(edgeHit(l, 40 + 64 + 10, 10, 4)).toBeNull();
    expect(edgeHit(l, 20, 24 + 20 + 1, 4)).toEqual({ axis: "row", index: 0 });
    expect(edgeHit(l, 20, 94, 4)).toBeNull();
    expect(edgeHit(l, 100, 100, 4)).toBeNull();
  });
});

describe("scrolling and extent", () => {
  it("shows a header width that fits the biggest row number", () => {
    expect(rowHeaderWidth(100, 40)).toBe(40);
    expect(rowHeaderWidth(MAX_ROWS, 40)).toBe(14 + 7 * 8);
  });

  it("uses the content size directly while it is small", () => {
    expect(scrollMetrics(5000, 800)).toEqual({ element: 5000, scale: 1 });
    expect(scrollMetrics(100, 800).element).toBe(800);
  });

  it("scales the scroll position when the sheet is taller than an element may be", () => {
    const geo = makeGeometry(meta(), 56, 24);
    const content = contentSize(geo.rows, 24, MAX_ROWS);
    expect(content).toBeGreaterThan(MAX_ELEMENT_PX);
    const m = scrollMetrics(content, 800);
    expect(m.element).toBe(MAX_ELEMENT_PX);
    // The last DOM position maps to the last logical position.
    expect((MAX_ELEMENT_PX - 800) * m.scale).toBeCloseTo(content - 800, 3);
  });

  it("grows the extent when the end comes near, never shrinks it and stops at the limit", () => {
    expect(grownExtent(200, 50, MAX_ROWS, 100)).toBe(200);
    expect(grownExtent(200, 160, MAX_ROWS, 100)).toBe(260);
    expect(grownExtent(200, 10, MAX_ROWS, 100)).toBe(200);
    expect(grownExtent(MAX_ROWS - 10, MAX_ROWS - 1, MAX_ROWS, 100)).toBe(MAX_ROWS);
  });

  it("works out the scroll position that brings an index into view", () => {
    const geo = makeGeometry(meta(), 40, 24);
    const at = (scroll: number) => layoutSheet(geo, 400, 224, 0, scroll).rows; // 200 px of rows = 10 rows
    expect(scrollToShow(at(0), 5)).toBe(0);
    expect(scrollToShow(at(0), 12)).toBe(13 * 20 - 200);
    expect(scrollToShow(at(100), 2)).toBe(40);
    expect(scrollToShow(at(100), 8)).toBe(100);
  });
});
