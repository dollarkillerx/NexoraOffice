// Moving a change through one that was applied before it ("Moving a change
// through earlier ones" in section 4 of protocol.md, and step 4 of "A Word
// document" in section 6). The server does it to a change that was made on an
// older state; the client does it to its own unanswered and waiting changes
// when someone else's change arrives. The structure is that of the server's
// `word/moving.rs` (`Effect`, `Moving`, `Moving::member`, `map_pos`), so the two
// can be read side by side. Pure functions; no document, no DOM.

import type { BlockId, BlockView, TextEdit, WriterOp, WriterPatch } from "../protocol";
import { normalize, transform } from "../text/ot";

export type Member = Exclude<WriterOp, { type: "batch" }>;
type Edit = TextEdit;

export const flatten = (op: WriterOp): Member[] => (op.type === "batch" ? op.ops.flatMap(flatten) : [op]);

/** Stands for the text a join appended: only its length matters, no one reads it. */
const APPENDED = "";

/** What a change that others are moved through did: the ids it took away, the paragraphs it cut in two or that an undo or redo changed, the tables whose rows or columns changed, and what happened to the text of paragraphs, in order. */
export type Effect = {
  removed: Set<BlockId>;
  hard: Set<BlockId>;
  tables: Set<BlockId>;
  /** Edits to the text of a paragraph, each on the text the ones before left; a join is an edit that puts the text of the next paragraph in at the end. */
  events: [BlockId, Edit[]][];
};

const sizeDelta = (edits: readonly Edit[]): number => edits.reduce((n, e) => n + e.ins.length - e.del, 0);

export class MovingConflict extends Error {
  constructor() {
    super("conflict");
    this.name = "MovingConflict";
  }
}

const conflict = (): never => {
  throw new MovingConflict();
};

/**
 * What `op` (as applied) and its `patch` did. `lenBefore` says how long a
 * paragraph's text was before the change, in UTF-16 units. An undo or redo
 * counts as having changed every block of its patch.
 */
export function effectOf(op: WriterOp | { type: "undo" | "redo" }, patch: Pick<WriterPatch, "blocks" | "removed">, lenBefore: (id: BlockId) => number | undefined): Effect {
  const effect: Effect = { removed: new Set(patch.removed), hard: new Set(), tables: new Set(), events: [] };
  if (op.type === "undo" || op.type === "redo") {
    const all = (b: BlockView): void => {
      effect.hard.add(b.id);
      if (b.type === "table") {
        effect.tables.add(b.id);
        for (const r of b.rows) for (const c of r.cells) for (const x of c.blocks) all(x);
      }
    };
    for (const b of patch.blocks) all(b);
    return effect;
  }
  const len = new Map<BlockId, number>();
  const lenOf = (id: BlockId): number | undefined => len.get(id) ?? lenBefore(id);
  for (const m of flatten(op as WriterOp)) {
    switch (m.type) {
      case "text": {
        const at = lenOf(m.block);
        if (at === undefined) break;
        const edits = normalize(m.edits);
        effect.events.push([m.block, edits]);
        len.set(m.block, at + sizeDelta(edits));
        break;
      }
      case "join": {
        const at = lenOf(m.block);
        const n = lenOf(m.next);
        effect.removed.add(m.next);
        if (at === undefined || n === undefined) break;
        effect.events.push([m.block, n > 0 ? [{ at, del: 0, ins: APPENDED.repeat(n) }] : []]);
        len.set(m.block, at + n);
        break;
      }
      case "split":
        effect.hard.add(m.block);
        break;
      case "rows":
      case "columns":
        effect.tables.add(m.table);
        break;
      default:
        break;
    }
  }
  return effect;
}

/**
 * Where `pos` goes when `edits` are done first. A place at which text is put
 * in stays before it, or with `past` moves after it (a place inside text that
 * is taken out goes to the end of what replaces it). The server's `map_pos`.
 */
export function mapPos(edits: readonly Edit[], pos: number, past: boolean): number {
  let shift = 0;
  for (const e of edits) {
    if (pos < e.at) break;
    if (pos === e.at && e.ins.length > 0 && !past) return e.at + shift;
    if (pos < e.at + e.del) return e.at + shift + e.ins.length;
    shift += e.ins.length - e.del;
  }
  return pos + shift;
}

/** Which kinds of member were really moved, for the tests: "text", "look", "split", "join"; a client also says "pending" for a change of someone else's that came while it had changes of its own to move. */
export type MovedHook = (kind: "text" | "look" | "split" | "join" | "pending") => void;

type Walks = { len: number; walks: Edit[][] };

export class Moving {
  private readonly removed = new Set<BlockId>();
  private readonly hard = new Set<BlockId>();
  private readonly tables = new Set<BlockId>();
  /** The edits of L per paragraph, which are moved through the text members of the change as they come. */
  readonly events = new Map<BlockId, Walks>();
  /** Paragraphs whose edits no longer fit what comes next. */
  private readonly broken = new Set<BlockId>();

  /**
   * `unseen` are the changes (oldest first) the changes to move were made
   * before. `lenBefore` is a paragraph's length before the first of the
   * unseen changes that touched its text.
   */
  constructor(unseen: readonly Effect[], lenBefore: (id: BlockId) => number | undefined, private readonly hook?: MovedHook) {
    for (const e of unseen) {
      for (const id of e.removed) this.removed.add(id);
      for (const id of e.hard) this.hard.add(id);
      for (const id of e.tables) this.tables.add(id);
    }
    for (const e of unseen) {
      for (const [id, edits] of e.events) {
        if (this.removed.has(id)) continue;
        const entry = this.events.get(id);
        if (entry) entry.walks.push(edits);
        else {
          const len = lenBefore(id);
          if (len !== undefined) this.events.set(id, { len, walks: [edits] });
        }
      }
    }
  }

  private check(id: BlockId): void {
    if (this.removed.has(id) || this.hard.has(id) || this.broken.has(id)) conflict();
  }

  /** The member as it must be made now; throws `MovingConflict`. A member left with nothing to do comes back empty (no edits, no blocks, an empty range). */
  member(op: Member): Member {
    switch (op.type) {
      case "text": {
        this.check(op.block);
        const entry = this.events.get(op.block);
        if (!entry) return op;
        let mine = normalize(op.edits);
        for (const e of mine) if (e.at + e.del > entry.len) conflict();
        const delta = sizeDelta(mine);
        for (let i = 0; i < entry.walks.length; i++) {
          const t = transform(entry.walks[i]!, mine);
          entry.walks[i] = t.firstMoved;
          mine = t.secondMoved;
        }
        entry.len += delta;
        this.hook?.("text");
        return { ...op, edits: mine };
      }
      case "look": {
        this.check(op.block);
        let f = op.from;
        let t = op.to;
        const entry = this.events.get(op.block);
        if (entry) {
          for (const w of entry.walks) {
            f = mapPos(w, f, false);
            t = mapPos(w, t, false);
          }
          this.hook?.("look");
        }
        return { ...op, from: f, to: t };
      }
      case "para":
        return { ...op, blocks: op.blocks.filter((b) => !this.removed.has(b)) };
      case "split": {
        this.check(op.block);
        let place = op.at;
        const entry = this.events.get(op.block);
        if (entry) {
          this.events.delete(op.block);
          for (const w of entry.walks) place = mapPos(w, place, true);
          // The text of both halves is no longer what the later members of the change were made on: places in them cannot be trusted.
          this.broken.add(op.block);
          this.broken.add(op.id);
          this.hook?.("split");
        }
        return { ...op, at: place };
      }
      case "join": {
        this.check(op.block);
        this.check(op.next);
        // Either half having other text than the change was made on makes places in the joined paragraph untrustworthy for the members that follow.
        const first = this.events.delete(op.block);
        const second = this.events.delete(op.next);
        if (first || second) {
          this.broken.add(op.block);
          this.hook?.("join");
        }
        return op;
      }
      case "add": {
        const anchor = "after" in op.at ? op.at.after : op.at.before;
        if (this.removed.has(anchor)) conflict();
        return op;
      }
      case "remove":
        return { ...op, blocks: op.blocks.filter((b) => !this.removed.has(b)) };
      case "rows":
      case "columns":
        if (this.removed.has(op.table) || this.tables.has(op.table)) conflict();
        return op;
    }
  }

  /** The edits of each paragraph that L made, as they read on top of the members moved so far. */
  movedEvents(id: BlockId): readonly Edit[][] | undefined {
    return this.events.get(id)?.walks;
  }
}

/** A member that does nothing (everything it named was taken away, or the text it changed is not there). */
export function isEmpty(m: Member): boolean {
  switch (m.type) {
    case "text": return m.edits.length === 0;
    case "look": return !(m.from < m.to);
    case "para": case "remove": return m.blocks.length === 0;
    default: return false;
  }
}

/** The length a paragraph had before the unseen changes, when it is known only as it is now. */
export function lengthBefore(now: number, unseen: readonly Effect[], id: BlockId): number {
  let total = 0;
  for (const e of unseen) for (const [b, edits] of e.events) if (b === id) total += sizeDelta(edits);
  return now - total;
}
