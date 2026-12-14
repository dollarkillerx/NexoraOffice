import { describe, expect, it } from "vitest";
import vectors from "../../../api/text-vectors.json";
import { applyEdits, compose, invert, mapPosition, normalize, transform, type Edit } from "./ot";

const e = (at: number, del: number, ins: string): Edit => ({ at, del, ins });

describe("text-vectors.json: transform", () => {
  it("has the three groups", () => {
    expect(vectors.transform.length).toBeGreaterThan(100);
    expect(vectors.compose.length).toBeGreaterThan(50);
    expect(vectors.invert.length).toBeGreaterThan(20);
  });

  it("moves each op through the other and reaches the same text either way", () => {
    for (const [i, v] of vectors.transform.entries()) {
      const { firstMoved, secondMoved } = transform(v.first, v.second);
      expect(secondMoved, `case ${i}: second moved`).toEqual(v.second_moved);
      expect(firstMoved, `case ${i}: first moved`).toEqual(v.first_moved);
      expect(applyEdits(applyEdits(v.text, v.first), secondMoved), `case ${i}: server order`).toBe(v.result);
      expect(applyEdits(applyEdits(v.text, v.second), firstMoved), `case ${i}: client order`).toBe(v.result);
    }
  });
});

describe("text-vectors.json: compose", () => {
  it("joins two ops into one", () => {
    for (const [i, v] of vectors.compose.entries()) {
      const joined = compose(v.a, v.b);
      expect(joined, `case ${i}`).toEqual(v.joined);
      expect(applyEdits(v.text, joined), `case ${i}: result`).toBe(v.result);
      expect(applyEdits(applyEdits(v.text, v.a), v.b), `case ${i}: step by step`).toBe(v.result);
    }
  });
});

describe("text-vectors.json: invert", () => {
  it("turns an op round", () => {
    for (const [i, v] of vectors.invert.entries()) {
      const inverse = invert(v.text, v.op);
      expect(inverse, `case ${i}`).toEqual(v.inverse);
      expect(applyEdits(v.result, inverse), `case ${i}: gives the text back`).toBe(v.text);
    }
  });
});

describe("normal form", () => {
  it("drops empty edits and joins edits that touch", () => {
    expect(normalize([e(1, 0, ""), e(2, 1, "x"), e(3, 2, "y"), e(8, 0, "z")])).toEqual([e(2, 3, "xy"), e(8, 0, "z")]);
    expect(normalize([e(0, 0, "")])).toEqual([]);
  });

  it("applies edits in order, with positions in the original text", () => {
    expect(applyEdits("abcdef", [e(0, 1, "X"), e(3, 0, "--"), e(5, 1, "")])).toBe("Xbc--de");
  });
});

describe("mapPosition", () => {
  it("moves a position with what is put in and taken out before it", () => {
    expect(mapPosition(5, [e(1, 0, "ab")])).toBe(7);
    expect(mapPosition(5, [e(1, 2, "")])).toBe(3);
    expect(mapPosition(5, [e(7, 0, "ab")])).toBe(5);
  });

  it("puts a position inside removed text after what replaces it", () => {
    expect(mapPosition(3, [e(1, 4, "xy")])).toBe(3);
    expect(mapPosition(2, [e(1, 4, "xyz")])).toBe(4);
  });

  it("keeps a position before text put in at that very place, unless asked", () => {
    expect(mapPosition(2, [e(2, 0, "abc")])).toBe(2);
    expect(mapPosition(2, [e(2, 0, "abc")], true)).toBe(5);
  });
});
