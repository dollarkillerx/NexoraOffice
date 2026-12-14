// The presentation of the in-memory server: the slides, every state after a
// change (so a test can ask what the server had at a `seq`), undo and redo as
// section 4 ("Presentations") says them, and the patch an applied change
// tells the others. The rules of the changes are the client's own
// (`slides/apply.ts`) with the server's checks switched on, and the patch is
// the difference between the presentation before and after. A model for the
// developer page and the tests, not the real server: where the contract is
// silent it takes the careful way.

import type {
  HistoryEntry, ShapeId, ShapeView, SlideId, SlideView, SlidesInfo, SlidesOp, SlidesPatch, User,
} from "../protocol";
import { OpFail, applyOp, type ApplyOptions } from "../slides/apply";
import { docFrom, slideList, type SDoc } from "../slides/model";
import { plainBody } from "../slides/text";

export const SLIDE_SIZE = { width: 1280, height: 720 };
export const LAYOUTS = [
  { id: 1, name: "Title Slide" },
  { id: 2, name: "Title and Content" },
  { id: 3, name: "Title Only" },
  { id: 4, name: "Blank" },
];

/** What the layouts put on a new slide: placeholders with ids the server makes. */
export function placeholdersOf(layout: number | undefined): ShapeView[] {
  const body = (size: number, over: Partial<ShapeView["text"] & object> = {}) => ({ ...plainBody("", { size }), ...over });
  const title = (h: number, y: number): ShapeView => ({
    id: 2, kind: "shape", placeholder: "title", x: 88, y, w: 1104, h, text: body(40, { anchor: "middle" }),
  });
  switch (layout) {
    case 1:
      return [
        { ...title(180, 200), text: body(54, { anchor: "bottom" }) },
        { id: 3, kind: "shape", placeholder: "body", x: 160, y: 400, w: 960, h: 120, text: { ...body(24), anchor: "top" } },
      ];
    case 2:
      return [title(110, 40), { id: 3, kind: "shape", placeholder: "body", x: 88, y: 180, w: 1104, h: 480, text: body(28) }];
    case 3:
      return [title(110, 40)];
    default:
      return [];
  }
}

/** What a new presentation holds: one slide with a title and a subtitle to fill in. */
export function blankSlides(): SlideView[] {
  return [{ id: 256, layout: 1, notes: "", background: null, inherited: [], shapes: placeholdersOf(1) }];
}

export const OPTIONS: ApplyOptions = { strict: true, size: SLIDE_SIZE, placeholders: placeholdersOf, defaultLayout: 1 };

/** The set of things a change touched: used to tell whether someone else has changed what an undo would put back. */
type Touch = { list: boolean; slides: Set<SlideId>; shapes: Map<SlideId, Set<ShapeId>> };
type Step = { seq: number; at: number; touch: Touch; before: SDoc; textOf: string | null };
type Redo = { seq: number; touch: Touch; snapshot: SDoc };
type Stack = { undo: Step[]; redo: Redo[] };
type Change = { seq: number; by: string; touch: Touch };

const noTouch = (): Touch => ({ list: false, slides: new Set(), shapes: new Map() });
const isEmpty = (t: Touch) => !t.list && t.slides.size === 0 && t.shapes.size === 0;

const sameJson = (a: unknown, b: unknown) => a === b || JSON.stringify(a) === JSON.stringify(b);

function slideOwn(s: SlideView): Omit<SlideView, "shapes"> {
  const { shapes: _shapes, ...rest } = s;
  return rest;
}

/** What differs between two presentations. */
export function touchOf(a: SDoc, b: SDoc): Touch {
  const t = noTouch();
  t.list = a.order.length !== b.order.length || a.order.some((id, i) => id !== b.order[i]);
  for (const id of new Set([...a.slides.keys(), ...b.slides.keys()])) {
    const x = a.slides.get(id);
    const y = b.slides.get(id);
    if (x === y) continue;
    if (!x || !y) {
      t.slides.add(id);
      continue;
    }
    if (!sameJson(slideOwn(x), slideOwn(y))) t.slides.add(id);
    const ids = new Set<ShapeId>();
    const ox = new Map(x.shapes.map((s, i) => [s.id, { s, i }]));
    const oy = new Map(y.shapes.map((s, i) => [s.id, { s, i }]));
    for (const [sid, e] of ox) {
      const f = oy.get(sid);
      if (!f || e.i !== f.i || (e.s !== f.s && !sameJson(e.s, f.s))) ids.add(sid);
    }
    for (const sid of oy.keys()) if (!ox.has(sid)) ids.add(sid);
    if (ids.size) t.shapes.set(id, ids);
  }
  return t;
}

/** The difference between two presentations, as a patch. */
export function diffDoc(a: SDoc, b: SDoc): SlidesPatch {
  const patch: SlidesPatch = {};
  if (a.order.length !== b.order.length || a.order.some((id, i) => id !== b.order[i])) patch.order = [...b.order];
  const whole: SlideView[] = [];
  const shapes: NonNullable<SlidesPatch["shapes"]> = [];
  for (const id of b.order) {
    const y = b.slides.get(id)!;
    const x = a.slides.get(id);
    if (x === y) continue;
    if (!x || !sameJson(slideOwn(x), slideOwn(y)) || !sameJson(x.inherited, y.inherited)) {
      whole.push(y);
      continue;
    }
    const old = new Map(x.shapes.map((s) => [s.id, s]));
    const set = y.shapes.filter((s) => {
      const o = old.get(s.id);
      return !o || (o !== s && !sameJson(o, s));
    });
    const orderChanged = x.shapes.length !== y.shapes.length || x.shapes.some((s, i) => s.id !== y.shapes[i]!.id);
    if (set.length === 0 && !orderChanged) continue;
    shapes.push({ slide: id, set, ...(orderChanged ? { order: y.shapes.map((s) => s.id) } : {}) });
  }
  if (whole.length) patch.slides = whole;
  if (shapes.length) patch.shapes = shapes;
  return patch;
}

export type SlidesApplied = { op: SlidesOp | { type: "undo" | "redo"; target_seq: number }; patch: SlidesPatch };

/** Put back what `touch` names, as it was in `from`, into `cur`. */
function restoreInto(cur: SDoc, from: SDoc, touch: Touch): SDoc {
  const slides = new Map(cur.slides);
  let order = [...cur.order];
  if (touch.list) {
    order = [...from.order];
    for (const id of cur.order) if (!from.slides.has(id)) slides.delete(id);
  }
  for (const id of touch.slides) {
    const f = from.slides.get(id);
    const c = slides.get(id);
    if (!f) {
      slides.delete(id);
      order = order.filter((x) => x !== id);
    } else if (!c) slides.set(id, f);
    else slides.set(id, { ...f, shapes: c.shapes });
  }
  for (const [id, ids] of touch.shapes) {
    const c = slides.get(id);
    const f = from.slides.get(id);
    if (!c || !f) continue;
    const rest = c.shapes.filter((s) => !ids.has(s.id));
    const put = f.shapes.map((s, i) => ({ s, i })).filter((e) => ids.has(e.s.id));
    const out = [...rest];
    for (const e of put) out.splice(Math.min(e.i, out.length), 0, e.s);
    slides.set(id, { ...c, shapes: out });
  }
  order = order.filter((id) => slides.has(id));
  return { order, slides };
}

const overlaps = (a: Touch, b: Touch): boolean => {
  if (a.list && b.list) return true;
  for (const id of a.slides) if (b.slides.has(id)) return true;
  for (const [id, ids] of a.shapes) {
    if (b.slides.has(id) && a.slides.has(id)) return true;
    const o = b.shapes.get(id);
    if (o) for (const s of ids) if (o.has(s)) return true;
  }
  // A slide removed or added by one and shapes of it changed by the other.
  for (const id of a.slides) if (b.shapes.has(id)) return true;
  for (const id of b.slides) if (a.shapes.has(id)) return true;
  return false;
};

export class SlidesServer {
  doc: SDoc;
  /** The presentation after each `seq` the server has seen (an immutable value each, so cheap). */
  readonly states = new Map<number, SDoc>();
  private changes: Change[] = [];
  private stacks = new Map<string, Stack>();

  constructor(slides: readonly SlideView[] = [], seq = 0, private readonly now: () => number = () => Date.now()) {
    this.doc = docFrom(slides);
    this.states.set(seq, this.doc);
  }

  info(id: string, title: string, seq: number, doc: SDoc = this.doc): SlidesInfo {
    return { id, title, seq, size: { ...SLIDE_SIZE }, slides: [...doc.order], layouts: LAYOUTS.map((l) => ({ ...l })) };
  }

  read(from: number, limit: number, doc: SDoc = this.doc): { total: number; slides: SlideView[] } {
    const all = slideList(doc);
    return { total: all.length, slides: all.slice(from, from + limit) };
  }

  snapshot(): SlideView[] {
    return slideList(this.doc);
  }

  /** Put a saved state back, as a restore does: the undo lists are emptied. */
  restore(slides: readonly SlideView[], seq: number): void {
    this.doc = docFrom(slides);
    this.stacks.clear();
    this.changes = [];
    this.states.set(seq, this.doc);
  }

  at(seq: number): SDoc | undefined {
    return this.states.get(seq);
  }

  /** Apply a change as `user` at `seq`; throws `OpFail`. Slides and shapes that are gone are left out of what was applied. */
  apply(user: User, baseSeq: number, op: SlidesOp, seq: number): SlidesApplied {
    if (!Number.isInteger(baseSeq) || baseSeq < 0) throw new OpFail("invalid_op", "out_of_range");
    if ((op.type === "set_shapes" && (op.shapes.length < 1 || op.shapes.length > 500)) || (op.type === "batch" && (op.ops.length < 1 || op.ops.length > 500))) {
      throw new OpFail("invalid_op", "bad_edits");
    }
    const before = this.doc;
    const applied = leaveOut(before, op);
    const after = applyOp(before, applied, OPTIONS);
    const touch = touchOf(before, after);
    this.commit(user, seq, before, after, touch, applied);
    return { op: applied, patch: diffDoc(before, after) };
  }

  private commit(user: User, seq: number, before: SDoc, after: SDoc, touch: Touch, op: SlidesOp | null): void {
    this.doc = after;
    this.states.set(seq, after);
    this.changes.push({ seq, by: user.id, touch });
    if (this.changes.length > 5000) this.changes.shift();
    const stack = this.stack(user.id);
    if (op) {
      stack.redo = [];
      if (!isEmpty(touch)) {
        const top = stack.undo[stack.undo.length - 1];
        const target = op.type === "set_text" ? `${op.slide}:${op.shape}:${op.cell ? `${op.cell.row},${op.cell.col}` : ""}` : null;
        const quiet = top && !this.changes.some((c) => c.seq > top.seq && c.seq < seq && c.by !== user.id);
        if (top && target !== null && top.textOf === target && this.now() - top.at < 2000 && quiet) {
          top.seq = seq;
          top.at = this.now();
        } else stack.undo.push({ seq, at: this.now(), touch, before, textOf: target });
      }
    }
  }

  private stack(userId: string): Stack {
    let s = this.stacks.get(userId);
    if (!s) this.stacks.set(userId, (s = { undo: [], redo: [] }));
    return s;
  }

  /** `op.undo` and `op.redo`. A step someone else has since touched is `conflict` and leaves the list. */
  undo(user: User, redo: boolean, seq: number): SlidesApplied {
    const stack = this.stack(user.id);
    const list = redo ? stack.redo : stack.undo;
    const top = list[list.length - 1];
    if (!top) throw new OpFail("invalid_op", redo ? "nothing_to_redo" : "nothing_to_undo");
    list.pop();
    const others = this.changes.filter((c) => c.seq > top.seq && c.by !== user.id);
    if (others.some((c) => overlaps(top.touch, c.touch))) throw new OpFail("conflict", "someone else changed it since");
    const cur = this.doc;
    const target = redo ? (top as Redo).snapshot : (top as Step).before;
    const next = restoreInto(cur, target, top.touch);
    const touch = touchOf(cur, next);
    this.commit(user, seq, cur, next, touch, null);
    if (redo) stack.undo.push({ seq, at: this.now(), touch: top.touch, before: cur, textOf: null });
    else stack.redo.push({ seq, touch: top.touch, snapshot: cur });
    return { op: { type: redo ? "redo" : "undo", target_seq: top.seq }, patch: diffDoc(cur, next) };
  }

  static entry(seq: number, at: number, by: User, applied: { type: HistoryEntry["type"] }): HistoryEntry {
    return { seq, at, by, type: applied.type, sheet_name: null, range: null, cells: 0, detail: null };
  }
}

/** The change as it is applied: what names a slide or shape that is gone is left out (`set_shapes`, `delete_*`, `move_slides`, `order`). */
function leaveOut(doc: SDoc, op: SlidesOp): SlidesOp {
  switch (op.type) {
    case "set_shapes": {
      const s = doc.slides.get(op.slide);
      return s ? { ...op, shapes: op.shapes.filter((x) => s.shapes.some((y) => y.id === x.id)) } : { ...op, shapes: [] };
    }
    case "delete_shapes": case "order": {
      const s = doc.slides.get(op.slide);
      return { ...op, shapes: s ? op.shapes.filter((id) => s.shapes.some((y) => y.id === id)) : [] };
    }
    case "delete_slides":
      return { ...op, slides: op.slides.filter((id) => doc.slides.has(id)) };
    case "move_slides":
      return { ...op, slides: op.slides.filter((id) => doc.slides.has(id)) };
    case "batch": {
      let cur = doc;
      const ops: SlidesOp[] = [];
      for (const m of op.ops) {
        const a = m.type === "batch" ? m : leaveOut(cur, m);
        ops.push(a);
        cur = applyOp(cur, a, { ...OPTIONS });
      }
      return { ...op, ops };
    }
    default:
      return op;
  }
}

