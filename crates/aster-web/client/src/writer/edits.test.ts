import { describe, expect, it } from "vitest";
import type { BlockView, ParaView, Span, WriterOp } from "../protocol";
import { applyOp, type Rules } from "./apply";
import { WriterDoc } from "./doc";
import * as E from "./edits";
import { caretAt, type WSelection } from "./position";
import { paraText } from "./spans";

const plook = { font: "Calibri", size: 11, b: false, i: false, u: false, s: false, va: null, color: null, bg: null };
const p = (id: string, text: string, extra: Partial<ParaView> = {}, spans?: Span[]): ParaView => ({
  id, type: "p", look: { ...plook }, spans: spans ?? (text ? [{ t: text }] : []), ...extra,
});
const rules: Rules = { styles: [{ id: "Normal", name: "Normal" }, { id: "Heading1", name: "Heading 1", heading: 1 }], makeId: (() => { let n = 0; return () => `b${100 + ++n}`; })(), textWidth: 600, strict: true, clientIds: true };
let ids = 0;
const newId = () => `nTestBlock${String(++ids).padStart(6, "0")}`;

function run(blocks: BlockView[], plan: E.Plan): { doc: WriterDoc; sel: WSelection } {
  const doc = WriterDoc.from(blocks);
  if (plan.kind !== "ops") throw new Error(`plan is ${plan.kind}`);
  for (const op of plan.ops) applyOp(doc, op, rules);
  return { doc, sel: plan.selection };
}
const texts = (doc: WriterDoc) => doc.body.map((b) => (b.type === "p" ? paraText(b) : "[table]"));

describe("Return", () => {
  const blocks = () => [p("b1", "Hello world"), p("b2", "Next")];
  it("splits in the middle and puts the caret at the start of the new paragraph", () => {
    const doc = WriterDoc.from(blocks());
    const plan = E.planReturn(doc, caretAt({ block: "b1", at: 5 }), newId);
    const r = run(blocks(), plan);
    expect(texts(r.doc)).toEqual(["Hello", " world", "Next"]);
    expect(r.sel.head).toEqual({ block: r.doc.body[1]!.id, at: 0 });
  });

  it("splits at the end into an empty paragraph", () => {
    const doc = WriterDoc.from(blocks());
    const r = run(blocks(), E.planReturn(doc, caretAt({ block: "b1", at: 11 }), newId));
    expect(texts(r.doc)).toEqual(["Hello world", "", "Next"]);
  });

  it("leaves the list in an empty list item instead of splitting", () => {
    const list = { kind: "bullet" as const, level: 0, label: "•" };
    const b = [p("b1", "one", { list }), p("b2", "", { list })];
    const doc = WriterDoc.from(b);
    const plan = E.planReturn(doc, caretAt({ block: "b2", at: 0 }), newId);
    expect(plan.kind === "ops" && plan.ops).toEqual([{ type: "para", blocks: ["b2"], set: { list: null } }]);
    const r = run(b, plan);
    expect(r.doc.para("b2")?.list).toBeUndefined();
    expect(r.doc.body.length).toBe(2);
  });

  it("splits a list item that has text, and the new item is in the list", () => {
    const list = { kind: "bullet" as const, level: 0, label: "•" };
    const b = [p("b1", "one two", { list })];
    const r = run(b, E.planReturn(WriterDoc.from(b), caretAt({ block: "b1", at: 3 }), newId));
    expect(texts(r.doc)).toEqual(["one", " two"]);
    expect(r.doc.para(r.doc.body[1]!.id)?.list?.kind).toBe("bullet");
  });

  it("deletes a selection first and then splits", () => {
    const sel: WSelection = { anchor: { block: "b1", at: 2 }, head: { block: "b2", at: 1 } };
    const r = run(blocks(), E.planReturn(WriterDoc.from(blocks()), sel, newId));
    expect(texts(r.doc)).toEqual(["He", "ext"]);
  });

  it("sends Shift+Return as a line break in the text", () => {
    const plan = E.planLineBreak(WriterDoc.from(blocks()), caretAt({ block: "b1", at: 5 }), null);
    const r = run(blocks(), plan);
    expect(texts(r.doc)[0]).toBe("Hello\n world");
    expect(r.sel.head).toEqual({ block: "b1", at: 6 });
  });
});

describe("Backspace and Delete", () => {
  it("joins a paragraph with the one before it at its start", () => {
    const b = [p("b1", "Hello"), p("b2", "World")];
    const plan = E.planBackspace(WriterDoc.from(b), caretAt({ block: "b2", at: 0 }));
    const r = run(b, plan);
    expect(texts(r.doc)).toEqual(["HelloWorld"]);
    expect(r.sel.head).toEqual({ block: "b1", at: 5 });
  });

  it("leaves a list first when the item is at its start", () => {
    const b = [p("b1", "Hello"), p("b2", "World", { list: { kind: "number", level: 0, label: "1." } })];
    const plan = E.planBackspace(WriterDoc.from(b), caretAt({ block: "b2", at: 0 }));
    expect(plan.kind === "ops" && plan.ops).toEqual([{ type: "para", blocks: ["b2"], set: { list: null } }]);
  });

  it("removes an empty paragraph before instead of joining into it", () => {
    const b = [p("b1", ""), p("b2", "World", { style: "Heading1", heading: 1 })];
    const r = run(b, E.planBackspace(WriterDoc.from(b), caretAt({ block: "b2", at: 0 })));
    expect(r.doc.body.map((x) => x.id)).toEqual(["b2"]);
  });

  it("does nothing at the very start of the document or of a cell, and next to a table", () => {
    const t: BlockView = { id: "t", type: "table", cols: [100], rows: [{ cells: [{ blocks: [p("c1", "x")] }] }] };
    const doc = WriterDoc.from([p("b1", "a"), t, p("b2", "b")]);
    expect(E.planBackspace(doc, caretAt({ block: "b1", at: 0 })).kind).toBe("none");
    expect(E.planBackspace(doc, caretAt({ block: "c1", at: 0 })).kind).toBe("none");
    expect(E.planBackspace(doc, caretAt({ block: "b2", at: 0 })).kind).toBe("none");
    expect(E.planDelete(doc, caretAt({ block: "b1", at: 1 })).kind).toBe("none");
  });

  it("leaves the key to the browser inside a paragraph", () => {
    const doc = WriterDoc.from([p("b1", "abc")]);
    expect(E.planBackspace(doc, caretAt({ block: "b1", at: 2 })).kind).toBe("default");
    expect(E.planDelete(doc, caretAt({ block: "b1", at: 1 })).kind).toBe("default");
  });

  it("joins the next paragraph in at the end with Delete", () => {
    const b = [p("b1", "Hello"), p("b2", "World")];
    const r = run(b, E.planDelete(WriterDoc.from(b), caretAt({ block: "b1", at: 5 })));
    expect(texts(r.doc)).toEqual(["HelloWorld"]);
    expect(r.sel.head).toEqual({ block: "b1", at: 5 });
  });
});

describe("a selection over several paragraphs", () => {
  const b = () => [p("b1", "First one"), p("b2", "Middle"), p("b3", "Third one"), p("b4", "Last")];
  const sel: WSelection = { anchor: { block: "b1", at: 6 }, head: { block: "b3", at: 5 } };

  it("is replaced by a letter as one batch", () => {
    const plan = E.planInsert(WriterDoc.from(b()), sel, "X", null);
    expect(plan.kind).toBe("ops");
    const r = run(b(), plan);
    expect(texts(r.doc)).toEqual(["First X one", "Last"]);
    expect(r.sel.head).toEqual({ block: "b1", at: 7 });
  });

  it("is deleted by Backspace", () => {
    const r = run(b(), E.planBackspace(WriterDoc.from(b()), sel));
    expect(texts(r.doc)).toEqual(["First  one", "Last"]);
  });

  it("works with the ends the other way round", () => {
    const back: WSelection = { anchor: sel.head, head: sel.anchor };
    const r = run(b(), E.planInsert(WriterDoc.from(b()), back, "X", null));
    expect(texts(r.doc)).toEqual(["First X one", "Last"]);
  });

  it("keeps the first paragraph's formatting", () => {
    const blocks = [p("b1", "Title", { style: "Heading1", heading: 1 }), p("b2", "body")];
    const r = run(blocks, E.planDeleteSelection(WriterDoc.from(blocks), { anchor: { block: "b1", at: 2 }, head: { block: "b2", at: 2 } }));
    expect(texts(r.doc)).toEqual(["Tidy"]);
    expect(r.doc.para("b1")?.style).toBe("Heading1");
  });

  it("is refused when the ends are in different cells", () => {
    const t: BlockView = { id: "t", type: "table", cols: [1, 1], rows: [{ cells: [{ blocks: [p("c1", "x")] }, { blocks: [p("c2", "y")] }] }] };
    const doc = WriterDoc.from([t]);
    expect(E.planDeleteSelection(doc, { anchor: { block: "c1", at: 0 }, head: { block: "c2", at: 1 } }).kind).toBe("none");
  });

  it("removes a table between the ends", () => {
    const t: BlockView = { id: "t", type: "table", cols: [100], rows: [{ cells: [{ blocks: [p("c1", "x")] }] }] };
    const blocks = [p("b1", "one"), t, p("b2", "two")];
    // The ends are in the body, the table lies between them.
    const doc = WriterDoc.from(blocks);
    const plan = E.planDeleteSelection(doc, { anchor: { block: "b1", at: 1 }, head: { block: "b2", at: 1 } });
    const r = run(blocks, plan);
    expect(texts(r.doc)).toEqual(["owo"]);
  });
});

describe("paste", () => {
  it("makes three lines three paragraphs at the end of a paragraph, as text and add in one batch", () => {
    const b = [p("b1", "Start"), p("b2", "After")];
    const plan = E.planPaste(WriterDoc.from(b), caretAt({ block: "b1", at: 5 }), "one\ntwo\nthree", newId, null);
    expect(plan.kind === "ops" && plan.ops.map((o) => o.type)).toEqual(["text", "add", "add"]);
    const r = run(b, plan);
    expect(texts(r.doc)).toEqual(["Startone", "two", "three", "After"]);
    expect(r.sel.head.at).toBe(5);
  });

  it("carries the rest of the paragraph to the last new one", () => {
    const b = [p("b1", "Start end")];
    const r = run(b, E.planPaste(WriterDoc.from(b), caretAt({ block: "b1", at: 5 }), "x\ny\nz", newId, null));
    expect(texts(r.doc)).toEqual(["Startx", "y", "z end"]);
    expect(r.sel.head).toEqual({ block: r.doc.body[2]!.id, at: 1 });
  });

  it("takes CRLF and a final line break", () => {
    const b = [p("b1", "")];
    const r = run(b, E.planPaste(WriterDoc.from(b), caretAt({ block: "b1", at: 0 }), "a\r\nb\r\n", newId, null));
    expect(texts(r.doc)).toEqual(["a", "b", ""]);
  });

  it("replaces a selection and pastes one line as plain text", () => {
    const b = [p("b1", "Hello world")];
    const r = run(b, E.planPaste(WriterDoc.from(b), { anchor: { block: "b1", at: 0 }, head: { block: "b1", at: 5 } }, "Bye", newId, null));
    expect(texts(r.doc)).toEqual(["Bye world"]);
  });
});

describe("formatting", () => {
  it("makes a selection bold, and plain again when all of it is bold", () => {
    const b = [p("b1", "abcdef")];
    const sel: WSelection = { anchor: { block: "b1", at: 1 }, head: { block: "b1", at: 4 } };
    const r = run(b, E.planToggle(WriterDoc.from(b), sel, "b"));
    expect(r.doc.para("b1")?.spans.map((s) => [s.t, !!s.b])).toEqual([["a", false], ["bcd", true], ["ef", false]]);
    const again = E.planToggle(r.doc, sel, "b");
    expect(again.kind === "ops" && again.ops[0]).toMatchObject({ type: "look", set: { b: false } });
  });

  it("sets a typing look at a bare caret", () => {
    const doc = WriterDoc.from([p("b1", "abc")]);
    expect(E.planToggle(doc, caretAt({ block: "b1", at: 3 }), "i")).toEqual({ kind: "typing", set: { i: true } });
  });

  it("puts a typing look on the text typed", () => {
    const b = [p("b1", "abc")];
    const r = run(b, E.planInsert(WriterDoc.from(b), caretAt({ block: "b1", at: 3 }), "XY", { b: true }));
    expect(r.doc.para("b1")?.spans.map((s) => [s.t, !!s.b])).toEqual([["abc", false], ["XY", true]]);
  });

  it("switches a list on and off", () => {
    const b = [p("b1", "a"), p("b2", "b")];
    const sel: WSelection = { anchor: { block: "b1", at: 0 }, head: { block: "b2", at: 1 } };
    const on = run(b, E.planList(WriterDoc.from(b), sel, "bullet"));
    expect(on.doc.para("b2")?.list?.kind).toBe("bullet");
    const off = E.planList(on.doc, sel, "bullet");
    expect(off.kind === "ops" && off.ops[0]).toMatchObject({ set: { list: null } });
  });

  it("clears formatting and a heading style", () => {
    const b = [p("b1", "", { style: "Heading1", heading: 1 }, [{ t: "abc", b: true, color: "#ff0000" }])];
    const sel: WSelection = { anchor: { block: "b1", at: 0 }, head: { block: "b1", at: 3 } };
    const plan = E.planClear(WriterDoc.from(b), sel, "Normal");
    expect(plan.kind === "ops" && plan.ops.map((o) => o.type)).toEqual(["look", "para"]);
  });

  it("reads the look at the caret for the toolbar", () => {
    const doc = WriterDoc.from([p("b1", "", {}, [{ t: "ab", b: true }, { t: "cd" }])]);
    expect(E.lookState(doc, caretAt({ block: "b1", at: 1 }), null).b).toBe(true);
    expect(E.lookState(doc, caretAt({ block: "b1", at: 3 }), null).b).toBe(false);
    expect(E.lookState(doc, caretAt({ block: "b1", at: 3 }), { b: true }).b).toBe(true);
  });
});

describe("tables", () => {
  const t: BlockView = {
    id: "t", type: "table", cols: [100, 100],
    rows: [{ cells: [{ blocks: [p("c1", "a")] }, { blocks: [p("c2", "b")] }] }, { cells: [{ blocks: [p("c3", "c")] }, { blocks: [p("c4", "d")] }] }],
  };
  it("finds the row and the column of a cell and plans row and column changes", () => {
    const doc = WriterDoc.from([p("b1", "x"), t]);
    expect(E.tableSpot(doc, "c4")).toMatchObject({ row: 1, col: 1 });
    expect(E.planTable(doc, caretAt({ block: "c4", at: 0 }), "rowBelow")).toMatchObject({ ops: [{ type: "rows", table: "t", at: 2, do: "insert" }] });
    expect(E.planTable(doc, caretAt({ block: "c2", at: 0 }), "columnLeft")).toMatchObject({ ops: [{ type: "columns", table: "t", at: 1, do: "insert" }] });
    expect(E.planTable(doc, caretAt({ block: "b1", at: 0 }), "rowBelow").kind).toBe("none");
  });

  it("inserts a table after the block the caret is in, from inside a cell too", () => {
    const doc = WriterDoc.from([p("b1", "x"), t]);
    expect(E.planInsertTable(doc, caretAt({ block: "b1", at: 0 }), 2, 3, newId)).toMatchObject({ ops: [{ type: "add", at: { after: "b1" } }] });
    expect(E.planInsertTable(doc, caretAt({ block: "c1", at: 0 }), 2, 3, newId)).toMatchObject({ ops: [{ type: "add", at: { after: "t" } }] });
  });
});

describe("Tab in a table", () => {
  const cell = (...blocks: BlockView[]) => ({ blocks });
  const table: BlockView = { id: "t", type: "table", cols: [100, 100], rows: [{ cells: [cell(p("c1", "a")), cell(p("c2", "b"))] }, { cells: [cell(p("c3", "c")), cell(p("c4", "d"))] }] };
  const doc = WriterDoc.from([p("b1", "x"), table, p("b2", "y")]);

  it("goes to the start of the next cell, across rows, and back with Shift", () => {
    expect(E.tabCell(doc, "c1", false)).toEqual(caretAt({ block: "c2", at: 0 }));
    expect(E.tabCell(doc, "c2", false)).toEqual(caretAt({ block: "c3", at: 0 }));
    expect(E.tabCell(doc, "c3", true)).toEqual(caretAt({ block: "c2", at: 0 }));
  });

  it("does nothing in the last cell going on, or the first going back, and is null outside a table", () => {
    expect(E.tabCell(doc, "c4", false)).toBe("edge");
    expect(E.tabCell(doc, "c1", true)).toBe("edge");
    expect(E.tabCell(doc, "b1", false)).toBeNull();
  });
});

describe("the selected text", () => {
  it("joins paragraphs with a line break and leaves objects out", () => {
    const doc = WriterDoc.from([p("b1", "", {}, [{ t: "ab" }, { t: "￼", obj: { type: "note", label: "1" } }, { t: "cd" }]), p("b2", "ef")]);
    expect(E.selectedText(doc, { anchor: { block: "b1", at: 1 }, head: { block: "b2", at: 1 } })).toBe("bcd\ne");
  });
});

export type { WriterOp };
