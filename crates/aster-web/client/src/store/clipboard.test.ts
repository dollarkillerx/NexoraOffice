import { describe, expect, it } from "vitest";
import { fillCells, parseTsv, pasteCells, toTsv } from "./clipboard";

describe("toTsv", () => {
  it("joins columns with tabs and rows with line breaks", () => {
    expect(toTsv([["a", "b"], ["c", "d"]])).toBe("a\tb\nc\td");
  });

  it("quotes fields with a tab, a line break or a quote", () => {
    expect(toTsv([["a\tb", 'say "hi"', "two\nlines", "plain"]])).toBe('"a\tb"\t"say ""hi"""\t"two\nlines"\tplain');
  });
});

describe("parseTsv", () => {
  it("reads tab-separated rows, with any kind of line break", () => {
    expect(parseTsv("a\tb\nc\td")).toEqual([["a", "b"], ["c", "d"]]);
    expect(parseTsv("a\tb\r\nc\td\r\n")).toEqual([["a", "b"], ["c", "d"]]);
    expect(parseTsv("a\rb")).toEqual([["a"], ["b"]]);
  });

  it("reads a single value", () => {
    expect(parseTsv("hello")).toEqual([["hello"]]);
    expect(parseTsv("")).toEqual([[""]]);
  });

  it("keeps empty fields", () => {
    expect(parseTsv("a\t\tc\n\t\t")).toEqual([["a", "", "c"], ["", "", ""]]);
  });

  it("reads quoted fields with tabs, line breaks and doubled quotes", () => {
    expect(parseTsv('"a\tb"\t"two\nlines"\t"say ""hi"""')).toEqual([["a\tb", "two\nlines", 'say "hi"']]);
    expect(parseTsv('x\t"y\r\nz"\r\nnext')).toEqual([["x", "y\r\nz"], ["next"]]);
  });

  it("leaves a quote that is in the middle of a field alone", () => {
    expect(parseTsv('5" pipe\tb')).toEqual([['5" pipe', "b"]]);
  });

  it("round-trips what toTsv writes", () => {
    const rows = [["a", 'q"uote', "tab\there"], ["", "line\nbreak", "end"]];
    expect(parseTsv(toTsv(rows))).toEqual(rows);
  });
});

describe("pasting", () => {
  it("places rows from the top-left cell and clips at the edge of the sheet", () => {
    expect(pasteCells([["a", "b"], ["c"]], 2, 3)).toEqual([
      { r: 2, c: 3, input: "a" }, { r: 2, c: 4, input: "b" }, { r: 3, c: 3, input: "c" },
    ]);
    expect(pasteCells([["a", "b"]], 0, 16_383)).toEqual([{ r: 0, c: 16_383, input: "a" }]);
  });

  it("fills a selection with one value", () => {
    expect(fillCells("x", { r0: 0, c0: 0, r1: 1, c1: 1 }).length).toBe(4);
  });
});
