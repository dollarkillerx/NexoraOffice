// The Word document of the in-memory server: the blocks, the log of changes,
// and the rules of section 4 ("Word documents") for moving a change made on an
// older state through the ones applied since, for undo and redo, and for what
// an applied change tells the others (the patch). The rules of the changes
// themselves are the client's own (`writer/apply.ts`), with the server's checks
// switched on. It is a model for the developer page and the tests, not the real
// server: where the contract is silent it takes the careful way and says
// `conflict`.

import type {
  BlockId, BlockView, HistoryEntry, User, WriterInfo, WriterOp, WriterPatch, TextEdit,
} from "../protocol";
import { compose, normalize, transform } from "../text/ot";
import { OpError, applyOp, type Effect, type Rules, type StyleInfo } from "../writer/apply";
import { WriterDoc } from "../writer/doc";
import { mapPosition } from "../text/ot";

export const WRITER_STYLES: StyleInfo[] = [
  { id: "Normal", name: "Normal" },
  { id: "Heading1", name: "Heading 1", heading: 1 },
  { id: "Heading2", name: "Heading 2", heading: 2 },
  { id: "Heading3", name: "Heading 3", heading: 3 },
  { id: "Quote", name: "Quote" },
];

/** The look of an ordinary paragraph of the model. */
export const PLAIN_LOOK = { font: "Calibri", size: 11, b: false, i: false, u: false, s: false, va: null, color: null, bg: null } as const;

/** What a new Word document holds: one empty paragraph. */
export function blankBlocks(): BlockView[] {
  return [{ id: "b1", type: "p", look: { ...PLAIN_LOOK }, spans: [] }];
}

export const PAGE = { width: 794, height: 1123, margin: { top: 96, right: 96, bottom: 96, left: 96 } };

type Member = Exclude<WriterOp, { type: "batch" }>;

/** One change in the log: what it was, by whom, and which blocks it touched. */
type LogEntry = {
  seq: number;
  by: string;
  /** The change as applied, flattened to its members; empty for an undo or redo. */
  members: Member[];
  /** For an undo or redo: the blocks it changed. */
  restored: Set<BlockId> | null;
  touched: Set<BlockId>;
};

type Snap = { before: BlockView | null; after: BlockView | null; beforeAt: Place | null; afterAt: Place | null };
type Place = { after: BlockId } | { before: BlockId };
type Step = { seq: number; blocks: Map<BlockId, Snap>; textBlock: string | null; at: number };
type Stack = { undo: Step[]; redo: Step[] };

export type Applied = { op: WriterOp | { type: "undo" | "redo"; target_seq: number }; patch: WriterPatch; touched: Set<BlockId> };

const flatten = (op: WriterOp): Member[] => (op.type === "batch" ? op.ops.flatMap(flatten) : [op]);

const KEEP = 1000;

export class WriterServer {
  doc: WriterDoc;
  private log: LogEntry[] = [];
  /** The first `base_seq` the log can still move a change from; older ones are `conflict`. */
  private logFloor = 0;
  private nextId = 1;
  private stacks = new Map<string, Stack>();
  /** A restore makes every change based before it `conflict`. */
  restoreSeq = 0;

  constructor(
    blocks: readonly BlockView[],
    readonly styles: readonly StyleInfo[] = WRITER_STYLES,
    private readonly now: () => number = () => Date.now(),
  ) {
    this.doc = WriterDoc.from(blocks);
    // Ids of blocks the server makes continue after the biggest `b` number there is.
    for (const id of this.doc.paragraphIds()) this.bumpId(id);
    const walk = (list: readonly BlockView[]) => {
      for (const b of list) {
        this.bumpId(b.id);
        if (b.type === "table") for (const r of b.rows) for (const c of r.cells) walk(c.blocks);
      }
    };
    walk(this.doc.body);
  }

  private bumpId(id: string): void {
    const m = /^b(\d+)$/.exec(id);
    if (m) this.nextId = Math.max(this.nextId, Number(m[1]) + 1);
  }

  private rules(): Rules {
    return { styles: this.styles, makeId: () => `b${this.nextId++}`, textWidth: PAGE.width - PAGE.margin.left - PAGE.margin.right, strict: true, clientIds: true };
  }

  /** What the file holds that no client shows; the developer page sets it to show the banner. */
  kept: WriterInfo["kept"] = { headers_footers: false, footnotes: 0, comments: 0, tracked_changes: false, drawings: 0 };

  info(id: string, title: string, seq: number): WriterInfo {
    return { id, title, seq, blocks: this.doc.body.length, page: PAGE, styles: [...this.styles], kept: { ...this.kept } };
  }

  blocks(from: number, limit: number): { total: number; blocks: BlockView[] } {
    return { total: this.doc.body.length, blocks: structuredClone(this.doc.body.slice(from, from + limit)) };
  }

  snapshot(): BlockView[] {
    return structuredClone(this.doc.body);
  }

  /** Put a saved state back, as a restore does: the undo lists are emptied and older changes cannot be moved any more. */
  restore(blocks: readonly BlockView[], seq: number): void {
    this.doc = WriterDoc.from(blocks);
    this.stacks.clear();
    this.log = [];
    this.logFloor = seq;
    this.restoreSeq = seq;
  }

  // Moving --------------------------------------------------------------------------------

  /**
   * `op` was made at `baseSeq`; move it through the changes applied since
   * (rules 1 to 4 of "Moving a change through earlier ones"). Throws
   * `conflict` where the contract says so. `null` is a change with nothing left.
   */
  private move(op: WriterOp, baseSeq: number): WriterOp | null {
    if (baseSeq < this.restoreSeq || baseSeq < this.logFloor) throw new OpError("conflict");
    const later = this.log.filter((e) => e.seq > baseSeq);
    if (later.length === 0) return op;
    const gone = new Set<BlockId>();
    const split = new Set<BlockId>();
    const redone = new Set<BlockId>();
    const tables = new Set<BlockId>();
    const textOf = new Map<BlockId, TextEdit[]>();
    const odd = new Set<BlockId>(); // changed in some way other than text, look and para
    for (const e of later) {
      if (e.restored) for (const id of e.restored) redone.add(id);
      for (const m of e.members) {
        switch (m.type) {
          case "text": textOf.set(m.block, compose(textOf.get(m.block) ?? [], normalize(m.edits))); break;
          case "look": case "para": break;
          case "split": split.add(m.block); break;
          case "join": gone.add(m.next); break;
          case "remove": for (const id of m.blocks) gone.add(id); break;
          case "rows": case "columns": tables.add(m.table); break;
          default: break;
        }
      }
    }
    void odd;
    const members = flatten(op);
    const out: Member[] = [];
    const splitHere = new Set<BlockId>(); // blocks this change splits, and the new ones
    for (const m of members) {
      const names: BlockId[] =
        m.type === "text" || m.type === "look" || m.type === "split" ? [m.block]
        : m.type === "join" ? [m.block, m.next]
        : m.type === "rows" || m.type === "columns" ? [m.table]
        : m.type === "add" ? ["after" in m.at ? m.at.after : m.at.before]
        : [];
      if (m.type === "para" || m.type === "remove") {
        const keep = m.blocks.filter((id) => !gone.has(id));
        if (keep.length === 0) continue; // still a change, with nothing left to do
        out.push({ ...m, blocks: keep });
        continue;
      }
      for (const id of names) {
        if (gone.has(id)) throw new OpError("conflict");
        if (m.type !== "add" && (split.has(id) || redone.has(id))) throw new OpError("conflict");
      }
      if ((m.type === "rows" || m.type === "columns") && tables.has(m.table)) throw new OpError("conflict");
      if (m.type === "add" || m.type === "rows" || m.type === "columns" || m.type === "join") {
        out.push(m);
        continue;
      }
      const e = textOf.get(m.block);
      // The contract is silent about edits to the new paragraph after a split of one that others changed.
      if (splitHere.has(m.block) && e && e.length > 0) throw new OpError("conflict");
      if (!e || e.length === 0) {
        if (m.type === "split") splitHere.add(m.block).add(m.id);
        out.push(m);
        continue;
      }
      if (m.type === "text") {
        const t = transform(e, normalize(m.edits));
        textOf.set(m.block, t.firstMoved);
        if (t.secondMoved.length > 0) out.push({ ...m, edits: t.secondMoved });
      } else if (m.type === "look") {
        const from = mapPosition(m.from, e);
        const to = mapPosition(m.to, e);
        if (from < to) out.push({ ...m, from, to });
      } else {
        out.push({ ...m, at: mapPosition(m.at, e, true) });
        splitHere.add(m.block).add(m.id);
      }
    }
    if (out.length === 0) return null;
    return op.type === "batch" ? { type: "batch", ops: out } : out[0]!;
  }

  // Changing ----------------------------------------------------------------------------------

  /** Move, check and apply a change; nothing is changed when it is refused. */
  apply(user: User, baseSeq: number, op: WriterOp, seq: number): Applied {
    const moved = this.move(op, baseSeq);
    const work = this.doc.clone();
    const effect: Effect = { created: [], removed: [] };
    // A change that came to nothing is still a change: it is applied as an empty batch would be.
    if (moved) applyOp(work, moved, this.rules(), effect);
    const applied: WriterOp = moved ?? { type: "batch", ops: [{ type: "para", blocks: [], set: {} }] };
    const touched = new Set(work.takeTouched());
    const patch = this.patchOf(work, touched, effect);
    const steps = this.stepOf(this.doc, work, touched, effect, seq, moved);
    this.doc = work;
    this.log.push({ seq, by: user.id, members: moved ? flatten(moved) : [], restored: null, touched: new Set([...touched, ...effect.removed]) });
    if (this.log.length > KEEP) {
      const dropped = this.log.shift()!;
      this.logFloor = dropped.seq;
    }
    this.record(user.id, steps);
    return { op: applied, patch, touched };
  }

  private patchOf(work: WriterDoc, touched: Set<BlockId>, effect: Effect): WriterPatch {
    const whole = new Set<BlockId>();
    for (const id of touched) if (work.get(id)?.type === "table") whole.add(id);
    const insideWhole = (id: BlockId): boolean => {
      let loc = work.locOf(id);
      while (loc && loc.table !== null) {
        if (whole.has(loc.table)) return true;
        loc = work.locOf(loc.table);
      }
      return false;
    };
    const blocks: BlockView[] = [];
    for (const id of touched) {
      const v = work.get(id);
      if (!v || insideWhole(id)) continue;
      blocks.push(structuredClone(v));
    }
    const created = new Set(effect.created);
    const placed: WriterPatch["placed"] = [];
    for (const id of effect.created) {
      if (!work.has(id) || insideWhole(id)) continue;
      const prev = work.prevOf(id);
      if (prev) {
        placed.push({ id, after: prev.id });
        continue;
      }
      let next = work.nextOf(id);
      while (next && created.has(next.id)) next = work.nextOf(next.id);
      if (next) placed.push({ id, before: next.id });
    }
    return { blocks, placed, removed: effect.removed.filter((id) => !work.has(id)) };
  }

  // Undo and redo ---------------------------------------------------------------------------------

  private placeIn(doc: WriterDoc, id: BlockId): Place | null {
    const prev = doc.prevOf(id);
    if (prev) return { after: prev.id };
    const next = doc.nextOf(id);
    return next ? { before: next.id } : null;
  }

  private stepOf(before: WriterDoc, after: WriterDoc, touched: Set<BlockId>, effect: Effect, seq: number, moved: WriterOp | null): Step {
    const ids = new Set<BlockId>([...touched, ...effect.removed]);
    const blocks = new Map<BlockId, Snap>();
    for (const id of ids) {
      const b = before.get(id);
      const a = after.get(id);
      // A block inside a table that was rebuilt as a whole is undone with the table.
      blocks.set(id, {
        before: b ? structuredClone(b) : null, after: a ? structuredClone(a) : null,
        beforeAt: b ? this.placeIn(before, id) : null, afterAt: a ? this.placeIn(after, id) : null,
      });
    }
    const only = moved && flatten(moved).every((m) => m.type === "text");
    const blocksOfText = moved ? new Set(flatten(moved).map((m) => (m.type === "text" ? m.block : ""))) : new Set<string>();
    return { seq, blocks, textBlock: only && blocksOfText.size === 1 ? [...blocksOfText][0]! : null, at: this.now() };
  }

  private stack(userId: string): Stack {
    let s = this.stacks.get(userId);
    if (!s) this.stacks.set(userId, (s = { undo: [], redo: [] }));
    return s;
  }

  private record(userId: string, step: Step): void {
    const st = this.stack(userId);
    const last = st.undo[st.undo.length - 1];
    // A text change joins the step before it: only text in the same paragraph, the last of them under a second old.
    if (last && step.textBlock !== null && last.textBlock === step.textBlock && step.at - last.at < 1000 && last.seq === this.log[this.log.length - 2]?.seq) {
      for (const [id, snap] of step.blocks) {
        const old = last.blocks.get(id);
        last.blocks.set(id, old ? { ...snap, before: old.before, beforeAt: old.beforeAt } : snap);
      }
      last.seq = step.seq;
      last.at = step.at;
    } else st.undo.push(step);
    st.redo = [];
  }

  /** Undo or redo the caller's latest step. */
  undo(user: User, redo: boolean, seq: number): Applied {
    const st = this.stack(user.id);
    const list = redo ? st.redo : st.undo;
    const step = list[list.length - 1];
    if (!step) throw new OpError("invalid_op", redo ? "nothing_to_redo" : "nothing_to_undo");
    // Someone else changed one of its blocks since: it cannot be taken back.
    const clash = this.log.some((e) => e.seq > step.seq && e.by !== user.id && [...step.blocks.keys()].some((id) => e.touched.has(id)));
    const work = this.doc.clone();
    const effect: Effect = { created: [], removed: [] };
    let ok = !clash;
    if (ok) {
      const restore = [...step.blocks].filter(([, s]) => (redo ? s.after : s.before) !== null);
      const drop = [...step.blocks].filter(([, s]) => (redo ? s.after : s.before) === null);
      for (const [id] of drop) if (work.has(id)) { work.remove(id); effect.removed.push(id); }
      // Blocks that exist are replaced; those taken away by the step are put back where they stood.
      for (const [id, s] of restore) {
        const view = structuredClone((redo ? s.after : s.before)!);
        if (work.has(id)) work.replace(view);
        else {
          const at = redo ? s.afterAt : s.beforeAt;
          if (!at) { ok = false; break; }
          const put = "after" in at ? work.insertAfter(at.after, [view]) : work.insertBefore(at.before, [view]);
          if (!put) { ok = false; break; }
          effect.created.push(id);
        }
      }
    }
    if (!ok) {
      list.pop();
      throw new OpError("conflict");
    }
    list.pop();
    (redo ? st.undo : st.redo).push(step);
    const touched = new Set(work.takeTouched());
    const patch = this.patchOf(work, touched, effect);
    this.doc = work;
    this.log.push({ seq, by: user.id, members: [], restored: new Set([...touched, ...effect.removed]), touched: new Set([...touched, ...effect.removed]) });
    return { op: { type: redo ? "redo" : "undo", target_seq: step.seq }, patch, touched };
  }

  /** The history entry of an applied change: counts of the text it put in and took out. */
  static entry(seq: number, at: number, by: User, applied: Applied["op"], op: WriterOp | null): HistoryEntry {
    let added = 0;
    let removed = 0;
    if (op) for (const m of flatten(op)) if (m.type === "text") for (const e of m.edits) { added += e.ins.length; removed += e.del; }
    return {
      seq, at, by, type: applied.type, sheet_name: null, range: null, cells: 0, detail: null, added, removed,
    };
  }
}
