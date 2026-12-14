import { describe, expect, it } from "vitest";
import { UndoHistory } from "./history";
import { applyEdits, invert, type Edit } from "./ot";

/** A tiny document that records its own changes in a history, the way the session does. */
class Doc {
  history = new UndoHistory();
  constructor(public text: string, public now = 0) {}
  change(edits: Edit[]): void {
    this.history.record(edits, invert(this.text, edits), this.now);
    this.text = applyEdits(this.text, edits);
  }
  remote(edits: Edit[]): void {
    this.text = applyEdits(this.text, edits);
    this.history.moveThrough(edits);
  }
  undo(): void {
    const e = this.history.popUndo();
    if (!e) return;
    this.history.pushRedo(invert(this.text, e));
    this.text = applyEdits(this.text, e);
  }
  redo(): void {
    const e = this.history.popRedo();
    if (!e) return;
    this.history.pushUndo(invert(this.text, e));
    this.text = applyEdits(this.text, e);
  }
}

const ins = (at: number, s: string): Edit[] => [{ at, del: 0, ins: s }];
const del = (at: number, n: number): Edit[] => [{ at, del: n, ins: "" }];

describe("UndoHistory", () => {
  it("joins typing that follows on into one entry", () => {
    const d = new Doc("");
    for (const [i, ch] of [..."abc"].entries()) {
      d.now += 200;
      d.change(ins(i, ch));
    }
    expect(d.history.undoCount).toBe(1);
    d.undo();
    expect(d.text).toBe("");
    d.redo();
    expect(d.text).toBe("abc");
  });

  it("starts a new entry after a pause, at a different place, or for a different kind of change", () => {
    const d = new Doc("");
    d.change(ins(0, "ab"));
    d.now += 2000;
    d.change(ins(2, "c")); // a pause
    d.now += 100;
    d.change(ins(0, "x")); // somewhere else
    d.now += 100;
    d.change(del(1, 1)); // deleting is not typing
    expect(d.history.undoCount).toBe(4);
  });

  it("joins backspacing into one entry", () => {
    const d = new Doc("hello");
    for (const at of [4, 3, 2]) {
      d.now += 100;
      d.change(del(at, 1));
    }
    expect(d.text).toBe("he");
    expect(d.history.undoCount).toBe(1);
    d.undo();
    expect(d.text).toBe("hello");
  });

  it("never joins a line break or a long paste", () => {
    const d = new Doc("");
    d.change(ins(0, "a"));
    d.now += 10;
    d.change(ins(1, "\n"));
    d.now += 10;
    d.change(ins(2, "x".repeat(40)));
    expect(d.history.undoCount).toBe(3);
  });

  it("clears redo when a new change is made", () => {
    const d = new Doc("");
    d.change(ins(0, "a"));
    d.undo();
    expect(d.history.redoCount).toBe(1);
    d.change(ins(0, "b"));
    expect(d.history.redoCount).toBe(0);
  });

  it("moves entries through other people's changes, top entry first", () => {
    const d = new Doc("one two");
    d.change(ins(7, " three"));
    d.now += 5000;
    d.change(del(0, 4)); // "two three"
    d.remote(ins(0, ">> ")); // ">> two three"
    d.remote(ins(12, "!")); // ">> two three!"
    d.undo(); // takes "one " back
    expect(d.text).toBe(">> one two three!");
    d.undo(); // takes " three" out
    expect(d.text).toBe(">> one two!");
    d.redo();
    d.redo();
    expect(d.text).toBe(">> two three!");
  });

  it("leaves an entry empty when others removed what it would touch", () => {
    const d = new Doc("abc");
    d.change(ins(1, "XYZ")); // "aXYZbc"
    d.remote(del(1, 3)); // "abc"
    const e = d.history.popUndo();
    expect(e).toEqual([]);
  });

  it("keeps at most 200 entries", () => {
    const d = new Doc("");
    for (let i = 0; i < 250; i++) {
      d.now += 5000;
      d.change(ins(i, "x"));
    }
    expect(d.history.undoCount).toBe(200);
  });

  it("breaks the run when the caret is moved by hand", () => {
    const d = new Doc("");
    d.now = 100;
    d.change(ins(0, "a"));
    d.history.breakRun();
    d.now = 200;
    d.change(ins(1, "b"));
    expect(d.history.undoCount).toBe(2);
  });
});
