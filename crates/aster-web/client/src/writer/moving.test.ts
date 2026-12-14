import { describe, expect, it } from "vitest";
import type { WriterOp } from "../protocol";
import { Moving, MovingConflict, effectOf, isEmpty, lengthBefore, mapPos, type Effect, type Member } from "./moving";

const lens = (m: Record<string, number>) => (id: string) => m[id];
const text = (block: string, at: number, del: number, ins: string): Member => ({ type: "text", block, edits: [{ at, del, ins }] });
const none = { blocks: [], removed: [] as string[] };

function moved(l: Effect[], len: Record<string, number>, ...members: Member[]): Member[] {
  const m = new Moving(l, lens(len));
  return members.map((x) => m.member(x));
}

describe("what a change did (effectOf)", () => {
  it("lists text edits per paragraph, a join as the text it put in, a split as hard", () => {
    const e = effectOf({ type: "batch", ops: [text("a", 2, 0, "xy"), { type: "join", block: "a", next: "b" }, { type: "split", block: "c", at: 1, id: "d" }] }, { blocks: [], removed: ["b"] }, lens({ a: 5, b: 3, c: 4 }));
    expect(e.events.map(([id, ed]) => [id, ed.map((x) => [x.at, x.del, x.ins.length])])).toEqual([["a", [[2, 0, 2]]], ["a", [[7, 0, 3]]]]);
    expect([...e.removed]).toEqual(["b"]);
    expect([...e.hard]).toEqual(["c"]);
  });

  it("makes every block of an undo hard, and the tables in it tables", () => {
    const e = effectOf({ type: "undo" }, { blocks: [{ id: "t", type: "table", cols: [1], rows: [{ cells: [{ blocks: [{ id: "x", type: "p", look: {}, spans: [] }] }] }] }, { id: "p", type: "p", look: {}, spans: [] }], removed: [] }, () => undefined);
    expect([...e.hard].sort()).toEqual(["p", "t", "x"]);
    expect([...e.tables]).toEqual(["t"]);
  });

  it("works out the length a paragraph had before the changes", () => {
    const e = effectOf(text("a", 0, 0, "abc"), none, lens({ a: 4 }));
    expect(lengthBefore(7, [e], "a")).toBe(4);
  });
});

describe("moving a change through another (the server's rules 1 to 4)", () => {
  const typed = effectOf(text("a", 2, 0, "XY"), none, lens({ a: 10 }));

  it("moves a text edit behind text put in before it, and one at the same place behind it", () => {
    expect(moved([typed], { a: 10 }, text("a", 5, 0, "!"), text("a", 2, 0, "?"))).toEqual([text("a", 7, 0, "!"), text("a", 4, 0, "?")]);
  });

  it("moves the other change through each text member before the next one", () => {
    const [x, y] = moved([typed], { a: 10 }, text("a", 0, 0, "ab"), text("a", 4, 0, "!"));
    // The second member is made after the first one: place 4 counts the two units it put in; XY then comes at 4 in the text as the first member left it, so it goes in at 4 and the member behind it at 6... of the text as it is now.
    expect(x).toEqual(text("a", 0, 0, "ab"));
    expect(y).toEqual(text("a", 6, 0, "!"));
  });

  it("keeps a look range before text put in at its ends, and drops the member for a range left empty", () => {
    const [look] = moved([typed], { a: 10 }, { type: "look", block: "a", from: 2, to: 6, set: { b: true } });
    expect(look).toEqual({ type: "look", block: "a", from: 2, to: 6 + 2, set: { b: true } });
    const gone = effectOf(text("a", 2, 4, ""), none, lens({ a: 10 }));
    const [empty] = moved([gone], { a: 10 }, { type: "look", block: "a", from: 3, to: 5, set: { b: true } });
    expect(isEmpty(empty!)).toBe(true);
  });

  it("moves a split place past text put in at it", () => {
    const [s] = moved([typed], { a: 10 }, { type: "split", block: "a", at: 2, id: "n1" });
    expect(s).toEqual({ type: "split", block: "a", at: 4, id: "n1" });
  });

  it("refuses a later member that names a half of a split or join whose paragraph the other changed", () => {
    expect(() => moved([typed], { a: 10 }, { type: "split", block: "a", at: 5, id: "n1" }, text("n1", 0, 0, "q"))).toThrow(MovingConflict);
    expect(() => moved([typed], { a: 10 }, { type: "split", block: "a", at: 5, id: "n1" }, text("a", 0, 0, "q"))).toThrow(MovingConflict);
    const other = effectOf(text("b", 0, 0, "z"), none, lens({ b: 3 }));
    expect(() => moved([other], { b: 3 }, { type: "join", block: "a", next: "b" }, text("a", 0, 0, "q"))).toThrow(MovingConflict);
    // Where the other change touched neither half, the members that follow are fine.
    expect(moved([other], { b: 3, a: 1 }, { type: "split", block: "c", at: 0, id: "n2" }, text("c", 0, 0, "q"))).toHaveLength(2);
  });

  it("refuses text, look, split and join on a paragraph the other split, or an undo changed", () => {
    const split = effectOf({ type: "split", block: "a", at: 3, id: "z" }, none, lens({ a: 10 }));
    for (const m of [text("a", 0, 0, "q"), { type: "look", block: "a", from: 0, to: 1, set: { b: true } } as Member, { type: "split", block: "a", at: 1, id: "n" } as Member, { type: "join", block: "x", next: "a" } as Member]) {
      expect(() => moved([split], { a: 10 }, m)).toThrow(MovingConflict);
    }
    const undone = effectOf({ type: "undo" }, { blocks: [{ id: "a", type: "p", look: {}, spans: [] }], removed: [] }, () => undefined);
    expect(() => moved([undone], {}, text("a", 0, 0, "q"))).toThrow(MovingConflict);
  });

  it("leaves removed blocks out of para and remove, and refuses everything else that names one", () => {
    const rm = effectOf({ type: "remove", blocks: ["a"] }, { blocks: [], removed: ["a"] }, () => undefined);
    const [p, r] = moved([rm], {}, { type: "para", blocks: ["a", "b"], set: { align: "center" } }, { type: "remove", blocks: ["a"] });
    expect(p).toEqual({ type: "para", blocks: ["b"], set: { align: "center" } });
    expect(isEmpty(r!)).toBe(true);
    expect(() => moved([rm], {}, { type: "add", at: { after: "a" }, blocks: [{ id: "n", type: "p" }] })).toThrow(MovingConflict);
    expect(() => moved([rm], {}, text("a", 0, 0, "q"))).toThrow(MovingConflict);
  });

  it("refuses rows and columns on a table whose rows or columns the other changed", () => {
    const t = effectOf({ type: "rows", table: "t", at: 0, count: 1, do: "insert" } as WriterOp, none, () => undefined);
    expect(() => moved([t], {}, { type: "columns", table: "t", at: 0, count: 1, do: "insert" })).toThrow(MovingConflict);
    expect(moved([t], {}, { type: "rows", table: "u", at: 0, count: 1, do: "insert" })).toHaveLength(1);
  });

  it("moves through a join: text at the end of the first paragraph stays before what was appended", () => {
    const join = effectOf({ type: "join", block: "a", next: "b" }, { blocks: [], removed: ["b"] }, lens({ a: 4, b: 3 }));
    expect(moved([join], { a: 4 }, text("a", 4, 0, "!"))).toEqual([text("a", 7, 0, "!")]);
  });

  it("refuses an edit that reaches past the text the other change was made on", () => {
    expect(() => moved([typed], { a: 10 }, text("a", 9, 5, ""))).toThrow(MovingConflict);
  });
});

describe("mapPos (the server's map_pos)", () => {
  const edits = [{ at: 2, del: 3, ins: "XY" }];
  it("stays before text put in at it, goes after with past, and a place inside what was taken out goes to the end of what replaced it", () => {
    expect(mapPos(edits, 2, false)).toBe(2);
    expect(mapPos(edits, 2, true)).toBe(4);
    expect(mapPos(edits, 3, false)).toBe(4);
    expect(mapPos(edits, 5, false)).toBe(4);
    expect(mapPos(edits, 6, false)).toBe(5);
    expect(mapPos([{ at: 2, del: 0, ins: "ab" }], 2, false)).toBe(2);
  });
});
