// The changes of section 4 ("Word documents") applied to a document. The
// browser uses this to show what the person did at once (it can only guess what
// the server will make of it), and the in-memory server of the developer page
// and the tests uses the same rules for its own state. With `strict` the checks
// the server makes are made too, and a refused change throws an `OpError`.

import type { BlockId, BlockView, Look, LookPatch, NewBlock, ParaPatch, ParaView, TableCell, TableView, WriterOp } from "../protocol";
import { MAX_BATCH } from "../protocol";
import { hasLoneSurrogate } from "../text/ot";
import { WriterDoc, emptyParagraph, idsIn } from "./doc";
import { OBJ, applyLookPatch, applyTextEdits, lengthOf, normalizeSpans, rebaseSpans, sliceSpans, textOf } from "./spans";

export type StyleInfo = { id: string; name: string; heading?: number; default?: true };

export type Rules = {
  styles: readonly StyleInfo[];
  /** Ids for the paragraphs the change makes itself (in new table cells, in a body left empty). */
  makeId(): string;
  /** The width of the page's text, for a new table's columns. */
  textWidth: number;
  /** Make the server's checks too. */
  strict?: boolean;
  /** The ids of blocks put in by a client must have the client's form (`n` and 12 or more letters and digits). */
  clientIds?: boolean;
};

/** What the change did beyond changing blocks: the blocks it made and the ones it took away. */
export type Effect = { created: BlockId[]; removed: BlockId[] };

export type OpErrorCode = "conflict" | "invalid_op";

export class OpError extends Error {
  constructor(
    readonly code: OpErrorCode,
    readonly reason?: string,
  ) {
    super(`${code}${reason ? `: ${reason}` : ""}`);
    this.name = "OpError";
  }
}

const bad = (reason: string): never => {
  throw new OpError("invalid_op", reason);
};
const conflict = (): never => {
  throw new OpError("conflict");
};

export const CLIENT_ID = /^n[A-Za-z0-9]{12,39}$/;
const ANY_ID = /^[A-Za-z0-9_-]{1,40}$/;

export function newBlockId(random: () => number = Math.random): string {
  const chars = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
  let s = "n";
  for (let i = 0; i < 14; i++) s += chars[Math.floor(random() * chars.length)];
  return s;
}

// Checks ----------------------------------------------------------------------------------

/** The checks of "Text" and of the paragraph rules: normal form, well-formed text, positions inside the text. */
export function checkTextEdits(base: string, edits: readonly { at: number; del: number; ins: string }[]): void {
  if (edits.length < 1 || edits.length > 1000) bad("bad_edits");
  let end = -1;
  for (const e of edits) {
    if (!Number.isInteger(e.at) || !Number.isInteger(e.del) || e.at < 0 || e.del < 0 || typeof e.ins !== "string") bad("bad_edits");
    if (e.del === 0 && e.ins === "") bad("bad_edits");
    if (e.at <= end) bad("bad_edits");
    end = e.at + e.del;
  }
  for (const e of edits) {
    if (e.ins.includes("\r") || e.ins.includes("\0") || e.ins.includes(OBJ) || hasLoneSurrogate(e.ins)) bad("bad_text");
  }
  const inPair = (i: number) => i > 0 && i < base.length && /[\uDC00-\uDFFF]/.test(base[i]!) && /[\uD800-\uDBFF]/.test(base[i - 1]!);
  for (const e of edits) {
    if (e.at + e.del > base.length || inPair(e.at) || inPair(e.at + e.del)) bad("out_of_range");
  }
  let size = base.length;
  for (const e of edits) size += e.ins.length - e.del;
  if (size > 100_000) throw new OpError("invalid_op", "too_large");
}

function checkId(id: string, rules: Rules, doc: WriterDoc): void {
  if (!(rules.clientIds ? CLIENT_ID : ANY_ID).test(id)) bad("bad_id");
  if (doc.has(id)) bad("id_taken");
}

export function isSafeLink(link: string): boolean {
  if (link.length > 2000) return false;
  return /^(https?:|mailto:)/i.test(link);
}

// Lookups ------------------------------------------------------------------------------------

function needPara(doc: WriterDoc, id: BlockId): ParaView {
  const b = doc.get(id);
  if (!b) return conflict();
  if (b.type !== "p") return bad("wrong_block");
  return b;
}

// Lists ----------------------------------------------------------------------------------------

const BULLETS = ["•", "◦", "▪"];

/** Number the run of list paragraphs that holds `id` again, the way a person expects (1. 2. 3., restarting under a bullet). */
export function renumberAround(doc: WriterDoc, id: BlockId): void {
  doc.own(id);
  const loc = doc.locOf(id);
  if (!loc) return;
  const list = loc.list;
  const at = list.indexOf(loc.block);
  if (at < 0) return;
  let s = at;
  while (s > 0 && isListPara(list[s - 1]!)) s--;
  let e = at;
  while (e + 1 < list.length && isListPara(list[e + 1]!)) e++;
  const counters: number[] = [];
  for (let i = s; i <= e; i++) {
    const p = list[i] as ParaView;
    const l = p.list;
    if (!l) continue;
    const level = l.level;
    let label = l.label;
    // A label the server made in another style ("(a)", "I.") is left alone.
    const guessable = label === "" || /^\d+\.$/.test(label) || BULLETS.includes(label);
    if (l.kind === "number") {
      counters.length = level + 1;
      counters[level] = (counters[level] ?? 0) + 1;
      if (guessable) label = `${counters[level]}.`;
    } else {
      counters.length = 0;
      if (guessable) label = BULLETS[level % 3]!;
    }
    if (label !== l.label) doc.replace({ ...p, list: { ...l, label } });
  }
}

const isListPara = (b: BlockView): boolean => b.type === "p" && b.list !== undefined;

/** A guess at how a heading looks: the plain look, bold, larger the nearer it is to level 1. */
export function headingLook(plain: Look, level: number): Look {
  const scale = [1.7, 1.4, 1.2, 1.1, 1.05, 1][Math.min(Math.max(level, 1), 6) - 1]!;
  const size = Math.round((plain.size ?? 11) * scale * 2) / 2;
  return { ...plain, b: true, size };
}

function patchParagraph(doc: WriterDoc, p: ParaView, set: ParaPatch, rules: Rules): ParaView {
  const out: ParaView = { ...p };
  if (set.style !== undefined) {
    const st = rules.styles.find((s) => s.id === set.style);
    if (!st && rules.strict) bad("bad_style");
    const wasHeading = p.heading !== undefined;
    out.style = set.style;
    if (st?.heading) out.heading = st.heading;
    else delete out.heading;
    if (st?.heading) out.look = headingLook(doc.defaultLook(), st.heading);
    else if (wasHeading) out.look = doc.defaultLook();
  }
  if (set.align !== undefined) out.align = set.align;
  if ("list" in set) {
    if (set.list === null || set.list === undefined) delete out.list;
    else if (out.list?.kind !== set.list) out.list = { kind: set.list, level: p.list?.level ?? 0, label: "" };
  }
  if (set.level !== undefined) {
    if (out.list) out.list = { ...out.list, level: Math.min(8, Math.max(0, out.list.level + set.level)) };
    else {
      const ind = out.indent ?? { left: 0, right: 0, first: 0 };
      const left = Math.max(0, ind.left + 36 * set.level);
      out.indent = { ...ind, left };
    }
  }
  if (set.page_break === true) out.page_break = true;
  else if (set.page_break === false) delete out.page_break;
  return out;
}

// Tables ----------------------------------------------------------------------------------------

function newCell(doc: WriterDoc, rules: Rules, like: TableCell | undefined, effect: Effect): TableCell {
  const first = like ? firstPara(like.blocks) : undefined;
  const p = emptyParagraph(rules.makeId(), first?.look ?? doc.defaultLook());
  if (first?.style) p.style = first.style;
  effect.created.push(p.id);
  const cell: TableCell = { blocks: [p] };
  if (like?.bg) cell.bg = like.bg;
  if (like?.valign) cell.valign = like.valign;
  if (like?.borders) cell.borders = like.borders.map((b) => (b ? { ...b } : null)) as TableCell["borders"];
  return cell;
}

function firstPara(blocks: readonly BlockView[]): ParaView | undefined {
  for (const b of blocks) {
    if (b.type === "p") return b;
    for (const row of b.rows) for (const cell of row.cells) {
      const p = firstPara(cell.blocks);
      if (p) return p;
    }
  }
  return undefined;
}

function buildTable(doc: WriterDoc, id: BlockId, rows: number, cols: number, rules: Rules, effect: Effect): TableView {
  const width = Math.max(cols, Math.floor(rules.textWidth / cols));
  const table: TableView = { id, type: "table", cols: Array.from({ length: cols }, () => width), rows: [] };
  for (let r = 0; r < rows; r++) {
    const cells: TableCell[] = [];
    for (let c = 0; c < cols; c++) cells.push(newCell(doc, rules, undefined, effect));
    table.rows.push({ cells });
  }
  return table;
}

/** The grid column each cell of a row starts at. */
export function cellStarts(cells: readonly TableCell[]): number[] {
  const out: number[] = [];
  let at = 0;
  for (const c of cells) {
    out.push(at);
    at += c.span ?? 1;
  }
  return out;
}

function tableChange(doc: WriterDoc, op: Extract<WriterOp, { type: "rows" | "columns" }>, rules: Rules, effect: Effect): void {
  const b = doc.get(op.table);
  if (!b) return conflict();
  if (b.type !== "table") return bad("wrong_block");
  if (!Number.isInteger(op.at) || !Number.isInteger(op.count) || op.count < 1 || op.count > 100) bad("out_of_range");
  // Work on a copy and put it in place as a whole, so the index of the blocks inside is made again.
  const t = structuredClone(b);
  if (op.type === "rows") {
    if (op.do === "insert") {
      if (op.at < 0 || op.at > t.rows.length) bad("out_of_range");
      const like = t.rows[op.at > 0 ? op.at - 1 : 0]!;
      const fresh = Array.from({ length: op.count }, () => ({
        ...(like.height ? { height: like.height } : {}),
        cells: like.cells.map((c) => {
          const n = newCell(doc, rules, c, effect);
          if (c.span) n.span = c.span;
          return n;
        }),
      }));
      t.rows.splice(op.at, 0, ...fresh);
    } else {
      if (op.at < 0 || op.at + op.count > t.rows.length) bad("out_of_range");
      if (op.count >= t.rows.length) bad("last_cell");
      const gone = t.rows.splice(op.at, op.count);
      for (const row of gone) for (const cell of row.cells) for (const blk of cell.blocks) effect.removed.push(...idsIn(blk));
      const after = t.rows[op.at];
      if (after) for (const cell of after.cells) if (cell.merge === "cont") cell.merge = "start";
    }
  } else {
    if (op.do === "insert") {
      if (op.at < 0 || op.at > t.cols.length) bad("out_of_range");
      const widthLike = t.cols[op.at > 0 ? op.at - 1 : 0] ?? 100;
      for (const row of t.rows) {
        const starts = cellStarts(row.cells);
        let pos = row.cells.length;
        for (let i = 0; i < row.cells.length; i++) {
          const s = starts[i]!;
          const span = row.cells[i]!.span ?? 1;
          if (s < op.at && op.at < s + span) bad("structure_blocked");
          if (s >= op.at) {
            pos = i;
            break;
          }
        }
        const like = row.cells[pos > 0 ? pos - 1 : 0];
        const fresh: TableCell[] = [];
        for (let k = 0; k < op.count; k++) fresh.push(newCell(doc, rules, like, effect));
        row.cells.splice(pos, 0, ...fresh);
      }
      t.cols.splice(op.at, 0, ...Array.from({ length: op.count }, () => widthLike));
    } else {
      if (op.at < 0 || op.at + op.count > t.cols.length) bad("out_of_range");
      if (op.count >= t.cols.length) bad("last_cell");
      const hi = op.at + op.count;
      for (const row of t.rows) {
        const starts = cellStarts(row.cells);
        for (let i = 0; i < row.cells.length; i++) {
          const s = starts[i]!;
          const e = s + (row.cells[i]!.span ?? 1);
          const inside = s >= op.at && e <= hi;
          const outside = e <= op.at || s >= hi;
          if (!inside && !outside) bad("structure_blocked");
        }
      }
      for (const row of t.rows) {
        const starts = cellStarts(row.cells);
        const keep: TableCell[] = [];
        row.cells.forEach((cell, i) => {
          const s = starts[i]!;
          const e = s + (cell.span ?? 1);
          if (s >= op.at && e <= hi) for (const blk of cell.blocks) effect.removed.push(...idsIn(blk));
          else keep.push(cell);
        });
        row.cells = keep;
      }
      t.cols.splice(op.at, op.count);
    }
  }
  doc.replace(t);
}

// The change ---------------------------------------------------------------------------------------

export function applyOp(doc: WriterDoc, op: WriterOp, rules: Rules, effect: Effect = { created: [], removed: [] }): Effect {
  switch (op.type) {
    case "text": {
      const p = needPara(doc, op.block);
      if (rules.strict) checkTextEdits(textOf(p.spans), op.edits);
      doc.replace({ ...p, spans: applyTextEdits(p.spans, p.look, op.edits) });
      return effect;
    }
    case "look": {
      const p = needPara(doc, op.block);
      const len = lengthOf(p.spans);
      if (!(op.from < op.to) || op.from < 0 || op.to > len) bad("out_of_range");
      const keys = Object.keys(op.set);
      if (keys.length === 0) throw new OpError("invalid_op", "empty_set");
      if (op.set.link && !isSafeLink(op.set.link)) bad("bad_link");
      if (op.set.size !== undefined && (op.set.size < 1 || op.set.size > 400)) bad("bad_style");
      doc.replace({ ...p, spans: applyLookPatch(p.spans, p.look, op.from, op.to, op.set) });
      return effect;
    }
    case "para": {
      if (op.blocks.length < 1 || op.blocks.length > 2000) bad("out_of_range");
      const changed: BlockId[] = [];
      for (const id of op.blocks) {
        const b = doc.get(id);
        if (!b) continue;
        if (b.type !== "p") {
          if (rules.strict) bad("wrong_block");
          continue;
        }
        doc.replace(patchParagraph(doc, b, op.set, rules));
        changed.push(id);
      }
      if ("list" in op.set || op.set.level !== undefined) for (const id of changed) renumberAround(doc, id);
      return effect;
    }
    case "split": {
      const p = needPara(doc, op.block);
      const len = lengthOf(p.spans);
      if (!Number.isInteger(op.at) || op.at < 0 || op.at > len) bad("out_of_range");
      if (rules.strict) checkId(op.id, rules, doc);
      else if (doc.has(op.id)) bad("id_taken");
      const tail = sliceSpans(p.spans, op.at, len);
      const head = sliceSpans(p.spans, 0, op.at);
      const fresh: ParaView = { ...p, id: op.id, spans: [] };
      delete fresh.page_break;
      if (p.heading !== undefined) {
        delete fresh.style;
        delete fresh.heading;
        fresh.look = doc.defaultLook();
      }
      if (p.list) fresh.list = { ...p.list };
      fresh.spans = normalizeSpans(tail, fresh.look);
      doc.replace({ ...p, spans: normalizeSpans(head, p.look) });
      doc.insertAfter(p.id, [fresh]);
      effect.created.push(op.id);
      renumberAround(doc, op.id);
      return effect;
    }
    case "join": {
      const a = needPara(doc, op.block);
      const b = needPara(doc, op.next);
      if (doc.nextOf(a.id)?.id !== b.id) conflict();
      const spans = normalizeSpans([...a.spans, ...rebaseSpans(b.spans, b.look, a.look)], a.look);
      doc.remove(b.id);
      doc.replace({ ...a, spans });
      effect.removed.push(b.id);
      renumberAround(doc, a.id);
      return effect;
    }
    case "add": {
      if (op.blocks.length < 1 || op.blocks.length > 500) bad("out_of_range");
      const ref = "after" in op.at ? op.at.after : op.at.before;
      if (!doc.has(ref)) conflict();
      const seen = new Set<string>();
      const views: BlockView[] = [];
      for (const nb of op.blocks) {
        if (rules.strict) checkId(nb.id, rules, doc);
        else if (doc.has(nb.id)) bad("id_taken");
        if (seen.has(nb.id)) bad("id_taken");
        seen.add(nb.id);
        views.push(newBlock(doc, nb, rules, effect));
      }
      if ("after" in op.at) doc.insertAfter(ref, views);
      else doc.insertBefore(ref, views);
      for (const v of views) effect.created.push(v.id);
      return effect;
    }
    case "remove": {
      if (op.blocks.length < 1 || op.blocks.length > 2000) bad("out_of_range");
      const lists = new Set<BlockView[]>();
      const owners = new Map<BlockView[], BlockId | null>();
      for (const id of op.blocks) {
        doc.own(id);
        const loc = doc.locOf(id);
        if (!loc) continue;
        lists.add(loc.list);
        owners.set(loc.list, loc.table);
        const gone = doc.remove(id);
        // The ids of everything inside a table go with it.
        effect.removed.push(...(gone ? idsIn(gone) : [id]));
      }
      // A body or a cell with nothing left gets an empty paragraph.
      for (const list of lists) {
        if (list.length === 0) {
          const p = emptyParagraph(rules.makeId(), doc.defaultLook());
          doc.insertInto(list, owners.get(list) ?? null, 0, [p]);
          effect.created.push(p.id);
        }
      }
      return effect;
    }
    case "rows":
    case "columns":
      tableChange(doc, op, rules, effect);
      return effect;
    case "batch": {
      if (op.ops.length < 1 || op.ops.length > MAX_BATCH) bad("out_of_range");
      for (const o of op.ops) {
        if (o.type === "batch") bad("bad_edits");
        applyOp(doc, o, rules, effect);
      }
      return effect;
    }
  }
}

function newBlock(doc: WriterDoc, nb: NewBlock, rules: Rules, effect: Effect): BlockView {
  if (nb.type === "table") {
    if (rules.strict && (nb.rows < 1 || nb.rows > 200 || nb.cols < 1 || nb.cols > 30)) bad("out_of_range");
    return buildTable(doc, nb.id, nb.rows, nb.cols, rules, effect);
  }
  const base = doc.defaultLook();
  const p: ParaView = { id: nb.id, type: "p", look: base, spans: [] };
  if (nb.style) {
    const st = rules.styles.find((s) => s.id === nb.style);
    if (!st && rules.strict) bad("bad_style");
    p.style = nb.style;
    if (st?.heading) {
      p.heading = st.heading;
      p.look = headingLook(base, st.heading);
    }
  }
  if (nb.text) {
    if (rules.strict && (/[\r\0￼]/.test(nb.text) || hasLoneSurrogate(nb.text))) bad("bad_text");
    const patch: LookPatch = nb.look ?? {};
    p.spans = applyLookPatch([{ t: nb.text }], p.look, 0, nb.text.length, patch);
    if (Object.keys(patch).length === 0) p.spans = normalizeSpans([{ t: nb.text }], p.look);
  }
  return p;
}
