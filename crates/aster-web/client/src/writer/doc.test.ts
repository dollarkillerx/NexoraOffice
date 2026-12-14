import { describe, expect, it } from "vitest";
import type { BlockView, ParaView, TableView } from "../protocol";
import { WriterDoc, tableOrigin } from "./doc";
import { applyOp } from "./apply";

const p = (id: string, t: string): ParaView => ({ id, type: "p", look: {}, spans: t ? [{ t }] : [] });
const table = (id: string, ...cells: ParaView[]): TableView => ({ id, type: "table", cols: [100, 100], rows: [{ cells: cells.map((c) => ({ blocks: [c] })) }] });
const rules = { styles: [], makeId: () => "~x", textWidth: 600 };

describe("a document made from another", () => {
  const blocks: BlockView[] = [p("a", "one"), table("t", p("c1", "x"), p("c2", "y")), p("b", "two")];

  it("shares every view, and a change in the copy leaves the original as it was", () => {
    const base = WriterDoc.from(blocks);
    const copy = base.fork();
    expect(copy.get("a")).toBe(base.get("a"));
    applyOp(copy, { type: "text", block: "a", edits: [{ at: 0, del: 0, ins: "!" }] }, rules);
    applyOp(copy, { type: "text", block: "c1", edits: [{ at: 1, del: 0, ins: "?" }] }, rules);
    expect(base.para("a")!.spans[0]!.t).toBe("one");
    expect((base.table("t")!.rows[0]!.cells[0]!.blocks[0] as ParaView).spans[0]!.t).toBe("x");
    expect(copy.para("c1")!.spans[0]!.t).toBe("x?");
    // What was not changed is the same view, and a table copied only for a cell in it is the same table to the drawing code.
    expect(copy.get("b")).toBe(base.get("b"));
    expect(copy.get("c2")).toBe(base.get("c2"));
    expect(copy.get("t")).not.toBe(base.get("t"));
    expect(tableOrigin(copy.table("t")!)).toBe(base.table("t"));
  });

  it("changes the lists of a table in place only after making them its own", () => {
    const base = WriterDoc.from(blocks);
    const copy = base.fork();
    copy.insertAfter("c1", [p("c3", "z")]);
    copy.remove("c2");
    expect(base.paragraphIds()).toEqual(["a", "c1", "c2", "b"]);
    expect(copy.paragraphIds()).toEqual(["a", "c1", "c3", "b"]);
    expect(base.nextOf("c1")).toBeNull();
  });

  it("makes a replaced table a table of its own", () => {
    const base = WriterDoc.from(blocks);
    const copy = base.fork();
    copy.replace({ ...base.table("t")! });
    expect(tableOrigin(copy.table("t")!)).not.toBe(tableOrigin(base.table("t")!));
  });

  it("is cheap for a long document: a copy and a keystroke in it", () => {
    const many = Array.from({ length: 3000 }, (_, i) => p(`p${i}`, `line ${i}`));
    const base = WriterDoc.from(many);
    const t0 = performance.now();
    for (let i = 0; i < 20; i++) {
      const copy = base.fork();
      applyOp(copy, { type: "text", block: "p1500", edits: [{ at: 0, del: 0, ins: "x" }] }, rules);
    }
    const each = (performance.now() - t0) / 20;
    expect(each).toBeLessThan(15);
  });
});
