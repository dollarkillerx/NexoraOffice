import { describe, expect, it } from "vitest";
import type { CellView } from "../protocol";
import { MAX_COLS } from "../protocol";
import { selectionStats } from "./stats";

const cells = (list: CellView[]) => new Map(list.map((v) => [v.r * MAX_COLS + v.c, v]));

describe("selectionStats", () => {
  const data = cells([
    { r: 0, c: 0, t: "Name" },
    { r: 1, c: 0, t: "98.50", k: "number", i: "98.5" },
    { r: 2, c: 0, t: "1,200.00", k: "number", i: "1200" },
    { r: 3, c: 0, t: "TRUE", k: "bool" },
    { r: 4, c: 0, t: "12%", k: "number", i: "0.12" },
    { r: 5, c: 0, t: "86.50", k: "number", i: "=SUM(A2:A3)" },
    { r: 9, c: 9, t: "5", k: "number" },
  ]);

  it("counts, sums and averages the numbers and ignores the rest", () => {
    const s = selectionStats(data, { r0: 0, c0: 0, r1: 4, c1: 0 });
    expect(s.count).toBe(3);
    expect(s.sum).toBeCloseTo(98.5 + 1200 + 0.12);
    expect(s.average).toBeCloseTo((98.5 + 1200 + 0.12) / 3);
  });

  it("reads a formula's result from the text it shows", () => {
    expect(selectionStats(data, { r0: 5, c0: 0, r1: 5, c1: 0 }).sum).toBe(86.5);
  });

  it("has no average for no numbers, and walks the smaller of range and cache", () => {
    expect(selectionStats(data, { r0: 0, c0: 0, r1: 0, c1: 0 })).toEqual({ count: 0, sum: 0, average: null });
    expect(selectionStats(data, { r0: 0, c0: 0, r1: 1_048_575, c1: 16_383 }).count).toBe(5);
  });
});
