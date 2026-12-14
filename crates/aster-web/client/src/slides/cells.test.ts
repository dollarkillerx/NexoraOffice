import { describe, expect, it } from "vitest";
import type { TableCellView, TableGrid } from "../protocol";
import { cellAtPoint, coveringCell, readingOrder, stepCell } from "./cells";

const body = { insets: [0, 0, 0, 0] as [number, number, number, number], anchor: "top" as const, wrap: true, paras: [] };
const cell = (extra: Partial<TableCellView> = {}): TableCellView => ({ text: body, ...extra });
const cov = (): TableCellView => cell({ covered: true });

// A 3 x 4 grid: a header merged over the first three columns, a cell merged down two rows in the last column.
//   [H  H  H  a]
//   [b  c  d  M]
//   [e  f  g  M]
const grid: TableGrid = {
  cols: [100, 100, 100, 100],
  rows: [
    { height: 50, cells: [cell({ span: 3 }), cov(), cov(), cell()] },
    { height: 50, cells: [cell(), cell(), cell(), cell({ row_span: 2 })] },
    { height: 100, cells: [cell(), cell(), cell(), cov()] },
  ],
};

describe("covering cell", () => {
  it("is the cell itself when not covered", () => {
    expect(coveringCell(grid, 1, 1)).toEqual({ row: 1, col: 1 });
  });
  it("finds the merged cell over a covered position, across and down", () => {
    expect(coveringCell(grid, 0, 2)).toEqual({ row: 0, col: 0 });
    expect(coveringCell(grid, 2, 3)).toEqual({ row: 1, col: 3 });
  });
  it("finds a block merged both ways", () => {
    const g: TableGrid = { cols: [1, 1, 1], rows: [{ height: 1, cells: [cell({ span: 2, row_span: 2 }), cov(), cell()] }, { height: 1, cells: [cov(), cov(), cell()] }] };
    expect(coveringCell(g, 1, 1)).toEqual({ row: 0, col: 0 });
    expect(coveringCell(g, 1, 0)).toEqual({ row: 0, col: 0 });
  });
  it("is null outside the grid", () => {
    expect(coveringCell(grid, 3, 0)).toBeNull();
    expect(coveringCell(grid, 0, 9)).toBeNull();
  });
});

describe("reading order", () => {
  it("skips covered cells", () => {
    expect(readingOrder(grid).map((p) => `${p.row}${p.col}`)).toEqual(["00", "03", "10", "11", "12", "13", "20", "21", "22"]);
  });
  it("steps forward and back, and stops at the ends", () => {
    expect(stepCell(grid, { row: 0, col: 0 }, 1)).toEqual({ row: 0, col: 3 });
    expect(stepCell(grid, { row: 1, col: 3 }, 1)).toEqual({ row: 2, col: 0 });
    expect(stepCell(grid, { row: 2, col: 0 }, -1)).toEqual({ row: 1, col: 3 });
    expect(stepCell(grid, { row: 2, col: 2 }, 1)).toBeNull();
    expect(stepCell(grid, { row: 0, col: 0 }, -1)).toBeNull();
  });
  it("knows nothing of a covered position", () => {
    expect(stepCell(grid, { row: 0, col: 1 }, 1)).toBeNull();
  });
});

describe("cell at a point", () => {
  it("finds the cell by the stored sizes", () => {
    expect(cellAtPoint(grid, 400, 200, 150, 75)).toEqual({ row: 1, col: 1 });
    expect(cellAtPoint(grid, 400, 200, 10, 10)).toEqual({ row: 0, col: 0 });
  });
  it("gives the merged cell for a covered area", () => {
    expect(cellAtPoint(grid, 400, 200, 250, 20)).toEqual({ row: 0, col: 0 });
    expect(cellAtPoint(grid, 400, 200, 350, 180)).toEqual({ row: 1, col: 3 });
  });
  it("stretches the columns and rows over the table's size", () => {
    expect(cellAtPoint(grid, 800, 400, 700, 10)).toEqual({ row: 0, col: 3 });
  });
  it("is null outside", () => {
    expect(cellAtPoint(grid, 400, 200, -1, 5)).toBeNull();
    expect(cellAtPoint(grid, 400, 200, 5, 201)).toBeNull();
  });
});
