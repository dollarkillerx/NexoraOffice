// What the presentation editor reads: the server's presentation, the person's
// own changes the server has not answered, and what is on screen made of both
// (`view`), plus where the person is (slide, selection, the shape being typed
// in) and a saved version on show. No React and no DOM in here; SlidesSession
// fills it from the network and the editor draws it.

import type { ParaSet, ShapeId, SlideId, SlidesInfo, SlidesOp } from "../protocol";
import { isSlidesPresence, type Presence, type User } from "../protocol";
import { EMPTY_DOC, type SDoc } from "../slides/model";
import { DocShell } from "./shell";

/** A shape (or one cell of a table) being typed in. */
export type TextTarget = { slide: SlideId; shape: ShapeId; cell?: { row: number; col: number } };

/** The change that was sent and has no answer yet. */
export type Inflight = {
  opId: string;
  /** What it does; null for an undo or redo, whose effect the server's patch brings. */
  op: SlidesOp | null;
  baseSeq: number;
  kind: "change" | "undo" | "redo";
  /** The `seq` the answer to the call gave, once it came. */
  ackedSeq?: number;
};

/** The text the person has typed since the last time it was handed on: one waiting `set_text`, the newest replacing the one before. */
export type Draft = { target: TextTarget; paras: ParaSet[] };

export type SlidesPreview = { doc: SDoc; info: SlidesInfo; seq: number };

export class SlidesStore extends DocShell {
  loaded = false;
  info: SlidesInfo | null = null;
  /** The presentation exactly as the server has it after the last change applied; changed only by patches. */
  server: SDoc = EMPTY_DOC;
  appliedSeq = 0;
  inflight: Inflight | null = null;
  /** What the person did since `inflight` was sent, in order. */
  waiting: SlidesOp[] = [];
  draft: Draft | null = null;
  /** The server's presentation with the person's changes made on top: what is drawn. */
  view: SDoc = EMPTY_DOC;
  slide: SlideId | null = null;
  /** Where `slide` stood in the order when it was last there: if it goes, the slide that took its place is the one at this index. */
  slideIndex = 0;
  selection: ShapeId[] = [];
  editing: TextTarget | null = null;
  preview: SlidesPreview | null = null;

  get seq(): number {
    return this.appliedSeq;
  }

  get unsaved(): number {
    return (this.inflight ? 1 : 0) + this.waiting.length + (this.draft ? 1 : 0);
  }

  /** An undo or redo is on its way: nothing is taken until it is answered. */
  get busy(): boolean {
    return this.inflight !== null && this.inflight.kind !== "change";
  }

  get readOnly(): boolean {
    return this.preview !== null || !this.canEdit;
  }

  /** The presentation on screen: the saved version being looked at, or the live one. */
  get shown(): SDoc {
    return this.preview ? this.preview.doc : this.view;
  }

  get shownInfo(): SlidesInfo | null {
    return this.preview ? this.preview.info : this.info;
  }

  /** The slide the stage shows: `slide` when the presentation on screen has it, else the first. */
  get currentSlide(): SlideId | null {
    const doc = this.shown;
    if (this.slide !== null && doc.slides.has(this.slide)) return this.slide;
    return doc.order[0] ?? null;
  }

  /** Everyone else, with where they are (slides presences only). */
  others(): { user: User; slide: SlideId | null; shapes: ShapeId[]; editing: ShapeId | null }[] {
    if (this.preview) return [];
    const out: { user: User; slide: SlideId | null; shapes: ShapeId[]; editing: ShapeId | null }[] = [];
    const seen = new Set<string>();
    for (const p of this.users) {
      if (p.user.id === this.me?.id || seen.has(p.user.id) || !isSlidesPresence(p)) continue;
      seen.add(p.user.id);
      out.push({ user: p.user, slide: p.slide, shapes: p.shapes, editing: p.editing });
    }
    return out;
  }

  /** Who is typing in a shape, other than this person. */
  typingIn(slide: SlideId, shape: ShapeId): User | null {
    for (const o of this.others()) if (o.slide === slide && o.editing === shape) return o.user;
    return null;
  }
}

export type { Presence };
