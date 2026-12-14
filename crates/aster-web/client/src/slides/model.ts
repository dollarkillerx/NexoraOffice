// A presentation as an immutable value: the order of the slides and the
// slides by id. Changing it makes new objects only along the way to what
// changed, so a slide or a shape nobody touched is the very same object and a
// view that compares objects draws only what changed. No React, no DOM.

import type { ShapeId, ShapeView, SlideId, SlideView, SlidesPatch } from "../protocol";

export type SDoc = {
  readonly order: readonly SlideId[];
  readonly slides: ReadonlyMap<SlideId, SlideView>;
};

export const EMPTY_DOC: SDoc = { order: [], slides: new Map() };

/** A shape as this client keeps it: while a resize is unanswered the paths it has are stretched from the box they were made for. */
export type LocalShape = ShapeView & { stretch?: { w: number; h: number } };

export function docFrom(slides: readonly SlideView[]): SDoc {
  return { order: slides.map((s) => s.id), slides: new Map(slides.map((s) => [s.id, s])) };
}

export function slideList(doc: SDoc): SlideView[] {
  const out: SlideView[] = [];
  for (const id of doc.order) {
    const s = doc.slides.get(id);
    if (s) out.push(s);
  }
  return out;
}

export function findShape(slide: SlideView | undefined, id: ShapeId): ShapeView | undefined {
  return slide?.shapes.find((s) => s.id === id);
}

export function replaceSlide(doc: SDoc, slide: SlideView): SDoc {
  if (doc.slides.get(slide.id) === slide) return doc;
  const slides = new Map(doc.slides);
  slides.set(slide.id, slide);
  return { order: doc.order, slides };
}

function sameList<T>(a: readonly T[], b: readonly T[]): boolean {
  return a.length === b.length && a.every((x, i) => x === b[i]);
}

/** The shapes of a slide after a patch entry: `set` replaces or adds by id; `order`, when given, is the whole drawing order. */
function patchShapes(slide: SlideView, set: readonly ShapeView[], order: readonly ShapeId[] | undefined): SlideView {
  const byId = new Map(set.map((s) => [s.id, s]));
  let shapes: ShapeView[];
  if (order) {
    const old = new Map(slide.shapes.map((s) => [s.id, s]));
    shapes = [];
    for (const id of order) {
      const v = byId.get(id) ?? old.get(id);
      if (v) shapes.push(v);
    }
  } else {
    shapes = slide.shapes.map((s) => byId.get(s.id) ?? s);
    const have = new Set(slide.shapes.map((s) => s.id));
    for (const s of set) if (!have.has(s.id)) shapes.push(s);
  }
  return sameList(shapes, slide.shapes) ? slide : { ...slide, shapes };
}

/** Section 6, step 5: the order, whole slides, then shapes replaced or added by id and the drawing order. */
export function applyPatch(doc: SDoc, patch: SlidesPatch): SDoc {
  let slides = doc.slides as Map<SlideId, SlideView>;
  let copied = false;
  const edit = (): Map<SlideId, SlideView> => {
    if (!copied) {
      slides = new Map(slides);
      copied = true;
    }
    return slides;
  };
  let order = doc.order;
  const whole = new Set<SlideId>();
  for (const s of patch.slides ?? []) {
    edit().set(s.id, s);
    whole.add(s.id);
  }
  if (patch.order) {
    const keep = new Set(patch.order);
    for (const id of [...slides.keys()]) if (!keep.has(id)) edit().delete(id);
    const next = patch.order.filter((id) => slides.has(id));
    order = sameList(next, doc.order) ? doc.order : next;
  }
  for (const e of patch.shapes ?? []) {
    if (whole.has(e.slide)) continue;
    const slide = slides.get(e.slide);
    if (!slide) continue;
    const next = patchShapes(slide, e.set, e.order);
    if (next !== slide) edit().set(e.slide, next);
  }
  return !copied && order === doc.order ? doc : { order, slides };
}

/** Two presentations that say the same, whichever objects hold it. */
export function sameDoc(a: SDoc, b: SDoc): boolean {
  if (a === b) return true;
  if (!sameList(a.order, b.order)) return false;
  for (const id of a.order) if (JSON.stringify(a.slides.get(id)) !== JSON.stringify(b.slides.get(id))) return false;
  return a.slides.size === b.slides.size;
}

/** The first slide of a presentation that is not hidden, from `from` on; or null. */
export function visibleSlides(doc: SDoc): SlideView[] {
  return slideList(doc).filter((s) => !s.hidden);
}
