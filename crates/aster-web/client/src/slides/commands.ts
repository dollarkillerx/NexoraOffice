// What the editor's buttons and keys do to the presentation: one place that
// knows how to turn "make this bold", "add a rectangle" or "move the selected
// shapes" into the changes of the contract, and what the buttons should show.
// It follows the store and the DOM editor of the text being typed (through
// `EditorHandle`) and itself can be followed (`subscribe`), so a bar redraws
// when the caret moves into bold text. No React in here.

import type { NewShape, ShapeId, ShapeSet, ShapeView, SlideId, SlideView, SlidesOp, SpanSet, TextBody } from "../protocol";
import type { SlidesSession } from "../store/slidesSession";
import type { SlidesStore } from "../store/slidesStore";
import { moveSets, nudge, withGroups } from "./geometry";
import { NEW_LINE } from "./outlines";
import { formatBody, formatParas, sharedLook, toParaSets, type TextRange } from "./text";

/** The text being typed, as the commands see it. */
export interface EditorHandle {
  /** The text as it is now, typed characters included. */
  body(): TextBody;
  /** Take `body` as the text now: it is sent as a `set_text`, shown again, and `range` (if any) is put back. */
  apply(body: TextBody, range: TextRange | null): void;
}

export type InsertKind = NewShape["kind"];

/** What the formatting buttons show. */
export type LookState = {
  hasText: boolean;
  b: boolean; i: boolean; u: boolean;
  size: number | null;
  color: string | null;
  align: "left" | "center" | "right" | "justify" | null;
  list: "bullet" | "number" | null;
  fill: string | null;
  line: string | null;
  lineWidth: number | null;
  hasShape: boolean;
  /** One of them can have a fill and an outline (not a picture, not a table). */
  hasLook: boolean;
};

const SIZES_OF: Record<InsertKind, { w: number; h: number }> = {
  text: { w: 360, h: 72 }, rect: { w: 240, h: 150 }, round_rect: { w: 240, h: 150 }, ellipse: { w: 200, h: 150 },
  triangle: { w: 200, h: 170 }, right_arrow: { w: 240, h: 120 }, line: { w: 300, h: 0 },
};

const takesLook = (s: ShapeView): boolean => s.kind !== "picture" && s.kind !== "table";

export class SlidesCommands {
  /** Raised whenever what the buttons show may have changed. */
  private version = 0;
  private listeners = new Set<() => void>();
  editor: EditorHandle | null = null;
  /** The selection inside the text being typed; null when there is none (the whole text is meant). */
  range: TextRange | null = null;

  constructor(readonly store: SlidesStore, readonly session: SlidesSession) {
    store.subscribe(() => this.bump());
  }

  subscribe = (l: () => void): (() => void) => {
    this.listeners.add(l);
    return () => this.listeners.delete(l);
  };
  getVersion = (): number => this.version;
  bump(): void {
    this.version++;
    for (const l of [...this.listeners]) l();
  }

  setRange(r: TextRange | null): void {
    this.range = r;
    this.bump();
  }

  // The context --------------------------------------------------------------------------------------

  get slide(): SlideView | undefined {
    const id = this.store.currentSlide;
    return id === null ? undefined : this.store.shown.slides.get(id);
  }

  /** The shapes of the selection on the slide in view, in drawing order. */
  selected(): ShapeView[] {
    const sel = new Set(this.store.selection);
    return this.slide?.shapes.filter((s) => sel.has(s.id)) ?? [];
  }

  get canEdit(): boolean {
    return this.session.editable;
  }

  private ids(): ShapeId[] {
    return this.selected().map((s) => s.id);
  }

  /** The text the look buttons act on: the one being typed in, else the text of the one selected text shape. */
  private textNow(): TextBody | null {
    if (this.store.editing && this.editor) return this.editor.body();
    const one = this.selected().filter((s) => s.text);
    return one.length === 1 ? one[0]!.text! : null;
  }

  state(): LookState {
    const body = this.textNow();
    const sel = this.selected();
    const first = sel.find(takesLook);
    const caret = this.range && !this.sameSpot(this.range) ? this.range : null;
    const pick = <K extends "b" | "i" | "u" | "size" | "color">(k: K) => (body ? sharedLook(body, k, caret) : undefined);
    const para = body ? body.paras[Math.min(this.range?.from.p ?? 0, body.paras.length - 1)] : undefined;
    return {
      hasText: body !== null || sel.some((s) => s.text),
      b: !!pick("b"), i: !!pick("i"), u: !!pick("u"),
      size: body ? pick("size") ?? null : null,
      color: body ? pick("color") ?? null : null,
      align: para?.align ?? null,
      list: para?.list ?? null,
      fill: first?.fill?.type === "solid" ? first.fill.color : null,
      line: first?.line?.color ?? null,
      lineWidth: first?.line?.width ?? null,
      hasShape: sel.length > 0,
      hasLook: sel.some(takesLook),
    };
  }

  private sameSpot(r: TextRange): boolean {
    return r.from.p === r.to.p && r.from.o === r.to.o;
  }

  // Looks of the text ---------------------------------------------------------------------------------

  /** Set a look on the typed-in range, or on all the text of each selected shape. */
  look(set: Omit<SpanSet, "t">): void {
    this.textChange((body, range) => formatBody(body, range, set));
  }

  toggle(key: "b" | "i" | "u"): void {
    const now = this.state()[key];
    this.look({ [key]: !now });
  }

  align(align: "left" | "center" | "right" | "justify"): void {
    this.textChange((body, range) => formatParas(body, range, { align }), true);
  }

  list(kind: "bullet" | "number"): void {
    const cur = this.state().list;
    this.textChange((body, range) => formatParas(body, range, { list: cur === kind ? null : kind }), true);
  }

  private textChange(f: (body: TextBody, range: TextRange | null) => TextBody, paragraphs = false): void {
    if (!this.canEdit) return;
    const editing = this.store.editing;
    if (editing && this.editor) {
      const body = this.editor.body();
      const caret = this.range && !this.sameSpot(this.range) ? this.range : null;
      // Paragraph changes use the caret's paragraph even when collapsed.
      const range = this.range ?? null;
      const next = f(body, paragraphs ? range : caret);
      this.editor.apply(next, range);
      return;
    }
    const slide = this.store.currentSlide;
    if (slide === null) return;
    const ops: SlidesOp[] = [];
    for (const s of this.selected()) {
      if (!s.text) continue;
      ops.push({ type: "set_text", slide, shape: s.id, paras: toParaSets(f(s.text, null)) });
    }
    if (ops.length === 1) this.session.change(ops[0]!);
    else if (ops.length > 1) this.session.change({ type: "batch", ops });
  }

  // Looks of the shape ----------------------------------------------------------------------------------

  /** A fill or an outline for the selected shapes that can have one: the server refuses them for a picture and a table, and one refusal would take the others' change with it. */
  private setShapes(set: (s: ShapeView) => ShapeSet): void {
    const slide = this.store.currentSlide;
    const sel = this.selected().filter(takesLook);
    if (slide === null || sel.length === 0) return;
    this.session.change({ type: "set_shapes", slide, shapes: sel.map(set) });
  }

  fill(color: string | null): void {
    this.setShapes((s) => ({ id: s.id, fill: color === null ? null : { type: "solid", color } }));
  }

  lineColor(color: string | null): void {
    this.setShapes((s) => ({ id: s.id, line: color === null ? null : { color, width: s.line?.width ?? 1.33 } }));
  }

  lineWidth(width: number): void {
    this.setShapes((s) => ({ id: s.id, line: { color: s.line?.color ?? NEW_LINE, width } }));
  }

  // Shapes ---------------------------------------------------------------------------------------------

  insert(kind: InsertKind): ShapeId | null {
    const slide = this.store.currentSlide;
    const info = this.store.shownInfo;
    if (slide === null || !info || !this.canEdit) return null;
    const size = SIZES_OF[kind];
    const n = this.slide?.shapes.length ?? 0;
    const off = (n % 6) * 24;
    const x = Math.round((info.size.width - size.w) / 2 + off);
    const y = Math.round((info.size.height - size.h) / 2 + off);
    const id = this.session.newShapeId(slide);
    const shape: NewShape = { kind, x, y, w: size.w, h: size.h };
    if (!this.session.change({ type: "add_shape", slide, id, shape })) return null;
    this.session.setSelection([id]);
    return id;
  }

  remove(): void {
    const slide = this.store.currentSlide;
    const ids = withGroups(this.slide?.shapes ?? [], this.ids());
    if (slide === null || ids.length === 0) return;
    this.session.change({ type: "delete_shapes", slide, shapes: ids });
    this.session.setSelection([]);
  }

  duplicate(): void {
    const slide = this.store.currentSlide;
    const ids = this.ids();
    if (slide === null || ids.length === 0 || !this.canEdit) return;
    const fresh = ids.map(() => this.session.newShapeId(slide));
    // Ids must differ from each other too: newShapeId looks at the slide only.
    const used = new Set<number>(this.slide?.shapes.map((s) => s.id));
    for (let i = 0; i < fresh.length; i++) {
      while (used.has(fresh[i]!)) fresh[i] = this.session.newShapeId(slide);
      used.add(fresh[i]!);
    }
    if (this.session.change({ type: "duplicate_shapes", slide, shapes: ids, ids: fresh, dx: 24, dy: 24 })) this.session.setSelection(fresh);
  }

  order(to: "front" | "back" | "forward" | "backward"): void {
    const slide = this.store.currentSlide;
    const ids = this.ids();
    if (slide === null || ids.length === 0) return;
    this.session.change({ type: "order", slide, shapes: ids, to });
  }

  /** Arrow keys. */
  nudgeBy(key: string, shift: boolean): boolean {
    const d = nudge(key, shift);
    const slide = this.store.currentSlide;
    const sel = this.selected();
    if (!d || slide === null || sel.length === 0) return false;
    return this.session.change({ type: "set_shapes", slide, shapes: moveSets(sel, d.x, d.y) });
  }

  // Slides --------------------------------------------------------------------------------------------------

  addSlide(layout?: number): SlideId | null {
    const store = this.store;
    const after = store.currentSlide;
    const id = this.session.newSlideId();
    if (!this.session.change({ type: "add_slide", id, after, ...(layout !== undefined ? { layout } : {}) })) return null;
    this.session.setSlide(id);
    return id;
  }

  duplicateSlide(slide: SlideId): void {
    const id = this.session.newSlideId();
    if (this.session.change({ type: "duplicate_slide", slide, id })) this.session.setSlide(id);
  }

  deleteSlide(slide: SlideId): void {
    this.session.change({ type: "delete_slides", slides: [slide] });
  }

  hideSlide(slide: SlideId, hidden: boolean): void {
    this.session.change({ type: "set_slide", slide, hidden });
  }

  /** Move a slide to stand after `after` (null: first). */
  moveSlide(slide: SlideId, after: SlideId | null): void {
    this.session.change({ type: "move_slides", slides: [slide], after });
  }

  /** One place up or down in the order. */
  shiftSlide(slide: SlideId, by: -1 | 1): void {
    const order = this.store.view.order;
    const i = order.indexOf(slide);
    if (i < 0) return;
    const j = i + by;
    if (j < 0 || j >= order.length) return;
    // Moving up: after the one two places before; moving down: after the one that was below.
    const after = by < 0 ? (order[i - 2] ?? null) : order[i + 1]!;
    this.moveSlide(slide, after);
  }

  setNotes(slide: SlideId, notes: string): void {
    this.session.change({ type: "set_slide", slide, notes });
  }

  // History ---------------------------------------------------------------------------------------------------

  async undo(): Promise<void> {
    this.session.stopTyping();
    await this.session.undoRedo("undo");
  }

  async redo(): Promise<void> {
    this.session.stopTyping();
    await this.session.undoRedo("redo");
  }
}
