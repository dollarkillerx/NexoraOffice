// What the Word editor does when the person does something the browser's own
// editing would get wrong: Return, Backspace and Delete at the edge of a
// paragraph, a selection over several paragraphs, paste, cut, formatting. Each
// planner reads the blocks and the selection and answers with the changes to
// send and where the selection goes, or says to leave the key to the browser.
// Pure functions of the document: no DOM, no network.

import type { BlockId, BlockView, Look, LookPatch, ParaPatch, ParaView, TableView, WriterOp, WriterPos } from "../protocol";

import type { WriterDoc } from "./doc";
import { caretAt, isCollapsed, type WSelection } from "./position";
import { cellStarts } from "./apply";
import { OBJ, allChars, paraLength, paraText } from "./spans";

export type Plan =
  /** Leave it to the browser (an edit inside one paragraph). */
  | { kind: "default" }
  /** Do nothing (the key has no meaning here). */
  | { kind: "none" }
  | { kind: "ops"; ops: WriterOp[]; selection: WSelection }
  /** A command at a bare caret: the look the next typed text gets. */
  | { kind: "typing"; set: LookPatch };

/** The most changes one paste makes (the session sends them in batches of the contract's size). */
const MAX_PASTE_OPS = 6000;

export const DEFAULT: Plan = { kind: "default" };
export const NONE: Plan = { kind: "none" };

const ops = (list: WriterOp[], selection: WSelection): Plan => (list.length === 0 ? NONE : { kind: "ops", ops: list, selection });

/** The paragraphs of the document in reading order, with each id's place in that order. */
function orderOf(doc: WriterDoc): Map<BlockId, number> {
  const m = new Map<BlockId, number>();
  doc.paragraphIds().forEach((id, i) => m.set(id, i));
  return m;
}

/** The two ends of a selection in reading order. */
export function ordered(doc: WriterDoc, sel: WSelection): { start: WriterPos; end: WriterPos } | null {
  const o = orderOf(doc);
  const a = o.get(sel.anchor.block);
  const h = o.get(sel.head.block);
  if (a === undefined || h === undefined) return null;
  if (a < h || (a === h && sel.anchor.at <= sel.head.at)) return { start: sel.anchor, end: sel.head };
  return { start: sel.head, end: sel.anchor };
}

const isTemp = (id: BlockId): boolean => id.startsWith("~");

/** The paragraphs a selection covers, each with the part of it that is selected. */
export function coveredParagraphs(doc: WriterDoc, sel: WSelection): { block: BlockId; from: number; to: number }[] {
  const r = ordered(doc, sel);
  if (!r) return [];
  const ids = doc.paragraphIds();
  const i = ids.indexOf(r.start.block);
  const j = ids.indexOf(r.end.block);
  const out: { block: BlockId; from: number; to: number }[] = [];
  for (let k = i; k <= j; k++) {
    const p = doc.para(ids[k]!)!;
    out.push({ block: p.id, from: k === i ? r.start.at : 0, to: k === j ? r.end.at : paraLength(p) });
  }
  return out;
}

/** The text a selection covers, paragraphs apart by a line break; an object counts as nothing. */
export function selectedText(doc: WriterDoc, sel: WSelection): string {
  return coveredParagraphs(doc, sel)
    .map((c) => paraText(doc.para(c.block)!).slice(c.from, c.to).split(OBJ).join(""))
    .join("\n");
}

// Deleting and replacing a range ------------------------------------------------------------------------

/**
 * Take the selected range out and put `insert` in its place. Inside one
 * paragraph that is one `text` change; over several it is the tail of the
 * first paragraph, the blocks between, the head of the last and the join of the
 * two, as the Word model does it. Only a range whose ends are in one list of
 * blocks (the body, or one table cell) can be taken out.
 */
export function replaceRange(doc: WriterDoc, sel: WSelection, insert: string): { ops: WriterOp[]; caret: WriterPos } | null {
  const r = ordered(doc, sel);
  if (!r) return null;
  const { start, end } = r;
  const first = doc.para(start.block);
  const last = doc.para(end.block);
  if (!first || !last || isTemp(start.block) || isTemp(end.block)) return null;
  const caret = { block: start.block, at: start.at + insert.length };
  if (start.block === end.block) {
    if (start.at === end.at && insert === "") return { ops: [], caret };
    return { ops: [{ type: "text", block: start.block, edits: [{ at: start.at, del: end.at - start.at, ins: insert }] }], caret };
  }
  const a = doc.locOf(start.block);
  const b = doc.locOf(end.block);
  if (!a || !b || a.list !== b.list) return null;
  const out: WriterOp[] = [];
  const tail = paraLength(first) - start.at;
  if (tail > 0 || insert !== "") out.push({ type: "text", block: start.block, edits: [{ at: start.at, del: tail, ins: insert }] });
  const i = a.list.indexOf(a.block);
  const j = a.list.indexOf(b.block);
  const between = a.list.slice(i + 1, j).map((x) => x.id);
  if (between.some(isTemp)) return null;
  if (between.length > 0) out.push({ type: "remove", blocks: between });
  if (end.at > 0) out.push({ type: "text", block: end.block, edits: [{ at: 0, del: end.at, ins: "" }] });
  out.push({ type: "join", block: start.block, next: end.block });
  return { ops: out, caret };
}

/** Typed text, or a character the browser would put in: replaces the selection. */
export function planInsert(doc: WriterDoc, sel: WSelection, text: string, look: LookPatch | null): Plan {
  if (text === "") return NONE;
  const r = replaceRange(doc, sel, text);
  if (!r) return NONE;
  const list = r.ops.slice();
  if (look) {
    const at = r.caret.at - text.length;
    // The look is set on what was typed, in the paragraph the text went into.
    list.splice(firstTextIndex(list) + 1, 0, { type: "look", block: r.caret.block, from: at, to: at + text.length, set: look });
  }
  return ops(list, caretAt(r.caret));
}

const firstTextIndex = (list: WriterOp[]): number => Math.max(0, list.findIndex((o) => o.type === "text"));

export function planDeleteSelection(doc: WriterDoc, sel: WSelection): Plan {
  const r = replaceRange(doc, sel, "");
  return r ? ops(r.ops, caretAt(r.caret)) : NONE;
}

// Return -----------------------------------------------------------------------------------------------------

export function planReturn(doc: WriterDoc, sel: WSelection, newId: () => string): Plan {
  const list: WriterOp[] = [];
  let at: WriterPos = sel.head;
  if (!isCollapsed(sel)) {
    const r = replaceRange(doc, sel, "");
    if (!r) return NONE;
    list.push(...r.ops);
    at = r.caret;
  }
  const p = doc.para(at.block);
  if (!p || isTemp(p.id)) return NONE;
  // Return in an empty list item leaves the list.
  if (isCollapsed(sel) && p.list && paraLength(p) === 0) {
    return ops([{ type: "para", blocks: [p.id], set: { list: null } }], caretAt({ block: p.id, at: 0 }));
  }
  const id = newId();
  list.push({ type: "split", block: at.block, at: at.at, id });
  return ops(list, caretAt({ block: id, at: 0 }));
}

/** Shift+Return: a line break inside the paragraph. */
export function planLineBreak(doc: WriterDoc, sel: WSelection, look: LookPatch | null): Plan {
  return planInsert(doc, sel, "\n", look);
}

// Backspace and Delete at the edge of a paragraph ----------------------------------------------------------------

export function planBackspace(doc: WriterDoc, sel: WSelection): Plan {
  if (!isCollapsed(sel)) return planDeleteSelection(doc, sel);
  const { block, at } = sel.head;
  const p = doc.para(block);
  if (!p || isTemp(block)) return NONE;
  if (at > 0) return DEFAULT;
  if (p.list) return ops([{ type: "para", blocks: [block], set: { list: null } }], sel);
  const prev = doc.prevOf(block);
  if (!prev || prev.type !== "p" || isTemp(prev.id)) return NONE;
  // An empty paragraph before is removed, so the paragraph keeps its own formatting.
  if (paraLength(prev) === 0) return ops([{ type: "remove", blocks: [prev.id] }], sel);
  return ops([{ type: "join", block: prev.id, next: block }], caretAt({ block: prev.id, at: paraLength(prev) }));
}

export function planDelete(doc: WriterDoc, sel: WSelection): Plan {
  if (!isCollapsed(sel)) return planDeleteSelection(doc, sel);
  const { block, at } = sel.head;
  const p = doc.para(block);
  if (!p || isTemp(block)) return NONE;
  if (at < paraLength(p)) return DEFAULT;
  const next = doc.nextOf(block);
  if (!next || next.type !== "p" || isTemp(next.id)) return NONE;
  if (paraLength(p) === 0) return ops([{ type: "remove", blocks: [block] }], caretAt({ block: next.id, at: 0 }));
  return ops([{ type: "join", block, next: next.id }], sel);
}

// Paste ----------------------------------------------------------------------------------------------------------

/** Plain text pasted: the lines become paragraphs. Returns null for nothing to paste. */
export function planPaste(doc: WriterDoc, sel: WSelection, raw: string, newId: () => string, look: LookPatch | null): Plan {
  const text = raw.replace(/\r\n?/g, "\n").replace(/\u0000/g, "");
  if (text === "") return NONE;
  const lines = text.split("\n");
  if (lines.length === 1) return planInsert(doc, sel, text, look);
  const r = replaceRange(doc, sel, "");
  if (!r) return NONE;
  const list = r.ops.slice();
  const o = ordered(doc, sel)!;
  const p0 = doc.para(o.start.block)!;
  const at0 = r.caret.at;
  // What is after the caret once the selection is gone: it goes along to the last new paragraph.
  const kept = o.start.block === o.end.block ? paraLength(p0) - (o.end.at - o.start.at) : o.start.at + paraLength(doc.para(o.end.block)!) - o.end.at;
  const hasTail = kept - at0 > 0;
  let cur = r.caret.block;
  let pos = at0;
  let caret: WriterPos = r.caret;
  const first = lines[0]!;
  if (first !== "") {
    list.push({ type: "text", block: cur, edits: [{ at: pos, del: 0, ins: first }] });
    if (look) list.push({ type: "look", block: cur, from: at0, to: at0 + first.length, set: look });
  }
  pos += first.length;
  caret = { block: cur, at: pos };
  for (let i = 1; i < lines.length; i++) {
    const line = lines[i]!;
    const id = newId();
    if (hasTail) {
      list.push({ type: "split", block: cur, at: pos, id });
      if (line !== "") list.push({ type: "text", block: id, edits: [{ at: 0, del: 0, ins: line }] });
    } else {
      // Nothing of the old paragraph is left to carry along: the new paragraph is added with its text.
      list.push({ type: "add", at: { after: cur }, blocks: [{ id, type: "p", ...(line !== "" ? { text: line } : {}) }] });
    }
    if (look && line !== "") list.push({ type: "look", block: id, from: 0, to: line.length, set: look });
    cur = id;
    pos = line.length;
    caret = { block: id, at: line.length };
  }
  if (list.length > MAX_PASTE_OPS) return NONE;
  return ops(list, caretAt(caret));
}

// Formatting -------------------------------------------------------------------------------------------------------

type Flag = "b" | "i" | "u" | "s";

/** The look patches over the selected text. */
function lookOps(doc: WriterDoc, sel: WSelection, set: LookPatch): WriterOp[] {
  const out: WriterOp[] = [];
  for (const c of coveredParagraphs(doc, sel)) {
    if (c.to > c.from && !isTemp(c.block)) out.push({ type: "look", block: c.block, from: c.from, to: c.to, set });
  }
  return out;
}

/** Bold, italic, underline and strike toggle: on unless everything selected has it already. */
export function planToggle(doc: WriterDoc, sel: WSelection, flag: Flag): Plan {
  if (isCollapsed(sel)) {
    const p = doc.para(sel.head.block);
    if (!p) return NONE;
    const on = isOnAt(p, sel.head.at, flag);
    return { kind: "typing", set: { [flag]: !on } };
  }
  const covered = coveredParagraphs(doc, sel);
  const allOn = covered.every((c) => c.to <= c.from || allChars(doc.para(c.block)!, c.from, c.to, (look) => !!look[flag]));
  return ops(lookOps(doc, sel, { [flag]: !allOn }), sel);
}

/** Whether the look at a place has a flag: the character before it, or after at the start. */
export function isOnAt(p: ParaView, at: number, flag: Flag): boolean {
  const len = paraLength(p);
  if (len === 0) return !!p.look[flag];
  const k = at > 0 ? at - 1 : 0;
  return allChars(p, k, k + 1, (look) => !!look[flag]);
}

/** A set of fields over the selection (colour, highlight, size, link); at a bare caret they wait for the next typed text. */
export function planLook(doc: WriterDoc, sel: WSelection, set: LookPatch): Plan {
  if (isCollapsed(sel)) return { kind: "typing", set };
  return ops(lookOps(doc, sel, set), sel);
}

/** Paragraph fields (style, alignment, list, level) on every paragraph the selection touches. */
export function planPara(doc: WriterDoc, sel: WSelection, set: ParaPatch): Plan {
  const blocks = coveredParagraphs(doc, sel).map((c) => c.block).filter((id) => !isTemp(id));
  if (blocks.length === 0) return NONE;
  return ops([{ type: "para", blocks, set }], sel);
}

/** A list button: on unless every paragraph has that kind already. */
export function planList(doc: WriterDoc, sel: WSelection, kind: "bullet" | "number"): Plan {
  const ids = coveredParagraphs(doc, sel).map((c) => c.block);
  const all = ids.length > 0 && ids.every((id) => doc.para(id)?.list?.kind === kind);
  return planPara(doc, sel, { list: all ? null : kind });
}

/** Clear formatting: every look field of the selection (or the paragraph at a bare caret) back to the paragraph's, and a styled paragraph back to the default style. */
export function planClear(doc: WriterDoc, sel: WSelection, defaultStyle: string | null): Plan {
  const list: WriterOp[] = [];
  const range = isCollapsed(sel) ? { anchor: { block: sel.head.block, at: 0 }, head: { block: sel.head.block, at: paraLength(doc.para(sel.head.block) ?? ({ spans: [] } as unknown as ParaView)) } } : sel;
  list.push(...lookOps(doc, range, { clear: true }));
  if (defaultStyle) {
    const styled = coveredParagraphs(doc, sel).map((c) => doc.para(c.block)!).filter((p) => p.style && p.style !== defaultStyle).map((p) => p.id);
    if (styled.length > 0) list.push({ type: "para", blocks: styled, set: { style: defaultStyle } });
  }
  return ops(list, sel);
}

// Tables -------------------------------------------------------------------------------------------------------------

/** A new table after the block the caret is in (at the top level of the page). */
export function planInsertTable(doc: WriterDoc, sel: WSelection, rows: number, cols: number, newId: () => string): Plan {
  const top = doc.topOf(sel.head.block);
  if (!top) return NONE;
  return ops([{ type: "add", at: { after: top.id }, blocks: [{ id: newId(), type: "table", rows, cols }] }], sel);
}

export type TableSpot = { table: TableView; row: number; col: number };

/** The table the caret is in, with the row and the column of its cell. */
export function tableSpot(doc: WriterDoc, block: BlockId): TableSpot | null {
  const loc = doc.locOf(block);
  if (!loc || loc.table === null) return null;
  const table = doc.table(loc.table);
  if (!table) return null;
  for (let r = 0; r < table.rows.length; r++) {
    const cells = table.rows[r]!.cells;
    const starts = cellStarts(cells);
    for (let c = 0; c < cells.length; c++) if (cells[c]!.blocks === loc.list) return { table, row: r, col: starts[c]! };
  }
  return null;
}

/**
 * Tab (Shift+Tab) in a table: a caret at the start of the first paragraph of
 * the next (previous) cell in reading order; "edge" when there is none (the
 * last cell, the first cell); null when the caret is not in a table.
 */
export function tabCell(doc: WriterDoc, block: BlockId, back: boolean): WSelection | "edge" | null {
  const loc = doc.locOf(block);
  if (!loc || loc.table === null) return null;
  const table = doc.table(loc.table);
  if (!table) return null;
  const cells = table.rows.flatMap((r) => r.cells.filter((c) => c.merge !== "cont"));
  const i = cells.findIndex((c) => c.blocks === loc.list);
  if (i < 0) return null;
  const to = cells[back ? i - 1 : i + 1];
  const first = to ? firstParagraph(to.blocks) : undefined;
  return first ? { anchor: { block: first.id, at: 0 }, head: { block: first.id, at: 0 } } : "edge";
}

function firstParagraph(blocks: readonly BlockView[]): ParaView | undefined {
  for (const b of blocks) {
    if (b.type === "p") return b;
    for (const row of b.rows) for (const cell of row.cells) {
      const p = firstParagraph(cell.blocks);
      if (p) return p;
    }
  }
  return undefined;
}

export type TableCommand = "rowAbove" | "rowBelow" | "columnLeft" | "columnRight" | "deleteRow" | "deleteColumn";

export function planTable(doc: WriterDoc, sel: WSelection, command: TableCommand): Plan {
  const spot = tableSpot(doc, sel.head.block);
  if (!spot) return NONE;
  const { table, row, col } = spot;
  const t = table.id;
  switch (command) {
    case "rowAbove": return ops([{ type: "rows", table: t, at: row, count: 1, do: "insert" }], sel);
    case "rowBelow": return ops([{ type: "rows", table: t, at: row + 1, count: 1, do: "insert" }], sel);
    case "columnLeft": return ops([{ type: "columns", table: t, at: col, count: 1, do: "insert" }], sel);
    case "columnRight": return ops([{ type: "columns", table: t, at: col + 1, count: 1, do: "insert" }], sel);
    case "deleteRow": return table.rows.length > 1 ? ops([{ type: "rows", table: t, at: row, count: 1, do: "delete" }], sel) : NONE;
    case "deleteColumn": return table.cols.length > 1 ? ops([{ type: "columns", table: t, at: col, count: 1, do: "delete" }], sel) : NONE;
  }
}

// Reading the look at the selection, for the toolbar ----------------------------------------------------------------

export type LookState = {
  b: boolean; i: boolean; u: boolean; s: boolean;
  size: number | null;
  color: string | null;
  bg: string | null;
  align: NonNullable<ParaView["align"]>;
  list: "bullet" | "number" | null;
  style: string | null;
  link: string | null;
  inTable: boolean;
};

export function lookState(doc: WriterDoc, sel: WSelection | null, typing: LookPatch | null): LookState {
  const none: LookState = { b: false, i: false, u: false, s: false, size: null, color: null, bg: null, align: "left", list: null, style: null, link: null, inTable: false };
  if (!sel) return none;
  const p = doc.para(sel.head.block);
  if (!p) return none;
  const at = sel.head.at;
  const len = paraLength(p);
  const k = len === 0 ? -1 : at > 0 ? at - 1 : 0;
  const span = k >= 0 ? spanAt(p, k) : null;
  const look: Look = span ? { ...p.look, ...pickLook(span) } : p.look;
  const out: LookState = {
    b: !!look.b, i: !!look.i, u: !!look.u, s: !!look.s,
    size: look.size ?? null, color: look.color ?? null, bg: look.bg ?? null,
    align: p.align ?? "left", list: p.list?.kind ?? null, style: p.style ?? null,
    link: span?.link ?? null,
    inTable: (doc.locOf(p.id)?.table ?? null) !== null,
  };
  if (typing && isCollapsed(sel)) {
    for (const f of ["b", "i", "u", "s"] as const) if (f in typing) out[f] = !!typing[f];
    if ("size" in typing && typing.size !== undefined) out.size = typing.size;
    if ("color" in typing) out.color = typing.color ?? null;
    if ("bg" in typing) out.bg = typing.bg ?? null;
  }
  return out;
}

function spanAt(p: ParaView, char: number) {
  let pos = 0;
  for (const s of p.spans) {
    const end = pos + s.t.length;
    if (char < end) return s;
    pos = end;
  }
  return null;
}

function pickLook(s: ParaView["spans"][number]): Look {
  const out: Look = {};
  for (const k of ["font", "size", "b", "i", "u", "s", "va", "color", "bg"] as const) if (k in s) (out as Record<string, unknown>)[k] = s[k];
  return out;
}

/** Everything in the document the person could select for "select all". */
export function allOf(doc: WriterDoc): WSelection | null {
  const ids = doc.paragraphIds();
  if (ids.length === 0) return null;
  const last = doc.para(ids[ids.length - 1]!)!;
  return { anchor: { block: ids[0]!, at: 0 }, head: { block: last.id, at: paraLength(last) } };
}

export type { BlockView };
