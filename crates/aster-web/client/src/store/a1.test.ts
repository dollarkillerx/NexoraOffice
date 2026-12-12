import { describe, expect, it } from "vitest";
import { cellName, colIndex, colName, parseCell, parseRangeName, rangeName } from "./a1";

describe("A1 names", () => {
  it("names columns", () => {
    expect(colName(0)).toBe("A");
    expect(colName(25)).toBe("Z");
    expect(colName(26)).toBe("AA");
    expect(colName(51)).toBe("AZ");
    expect(colName(52)).toBe("BA");
    expect(colName(701)).toBe("ZZ");
    expect(colName(702)).toBe("AAA");
    expect(colName(16383)).toBe("XFD");
  });

  it("reads column names back", () => {
    for (const c of [0, 1, 25, 26, 27, 701, 702, 16383]) expect(colIndex(colName(c))).toBe(c);
    expect(colIndex("xfd")).toBe(16383);
    expect(colIndex("")).toBeNull();
    expect(colIndex("A1")).toBeNull();
    expect(colIndex("ABCD")).toBeNull();
  });

  it("names and parses cells", () => {
    expect(cellName(0, 0)).toBe("A1");
    expect(cellName(1048575, 16383)).toBe("XFD1048576");
    expect(parseCell("B3")).toEqual({ r: 2, c: 1 });
    expect(parseCell(" $c$10 ")).toEqual({ r: 9, c: 2 });
    expect(parseCell("A0")).toBeNull();
    expect(parseCell("hello")).toBeNull();
  });

  it("names and parses ranges, including whole rows and columns", () => {
    expect(rangeName({ r0: 1, c0: 1, r1: 8, c1: 3 })).toBe("B2:D9");
    expect(rangeName({ r0: 1, c0: 1, r1: 1, c1: 1 })).toBe("B2");
    expect(parseRangeName("B2:D9", 100, 26)).toEqual({ r0: 1, c0: 1, r1: 8, c1: 3 });
    expect(parseRangeName("D9:B2", 100, 26)).toEqual({ r0: 1, c0: 1, r1: 8, c1: 3 });
    expect(parseRangeName("B2", 100, 26)).toEqual({ r0: 1, c0: 1, r1: 1, c1: 1 });
    expect(parseRangeName("3:5", 100, 26)).toEqual({ r0: 2, c0: 0, r1: 4, c1: 25 });
    expect(parseRangeName("C:C", 100, 26)).toEqual({ r0: 0, c0: 2, r1: 99, c1: 2 });
    expect(parseRangeName("nonsense", 100, 26)).toBeNull();
  });
});
