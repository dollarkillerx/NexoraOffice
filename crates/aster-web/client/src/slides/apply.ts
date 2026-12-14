// The rules of a change to a presentation (section 4, "Presentations"), as a
// function from a presentation to the next one. The client uses it, leniently,
// to show what the person did before the server has answered: a slide or a
// shape that is gone is left out. The developer page's server uses it
// strictly: the same change that the client skips is `conflict` there, a bad
// id or size is an error, and a `batch` is all or nothing. Nothing is moved:
// changes name what they change.

import type {
  NewShape, ParaSet, ShapeId, ShapeSet, ShapeView, SlideId, SlideView, SlidesOp, TableGrid, TextBody,
} from "../protocol";
import { MAX_NEW_ID, MIN_NEW_ID } from "../protocol";
import { replaceSlide, type LocalShape, type SDoc } from "./model";
import { newShapeView, scalePathData } from "./outlines";
import { applySetText, plainBody } from "./text";

/** What the server refuses with. The developer page's server turns it into an answer. */
export class OpFail extends Error {
  constructor(readonly code: "conflict" | "invalid_op" | "too_large", readonly reason?: string) {
    super(`${code}${reason ? `: ${reason}` : ""}`);
    this.name = "OpFail";
  }
}

export type ApplyOptions = {
  /** Refuse what the server refuses; without it what names something gone is left out. */
  strict?: boolean;
  /** Of every slide, for the range of a shape's place. */
  size?: { width: number; height: number };
  /** What a new slide of this layout starts with (the server makes the placeholders; a client does not know them). */
  placeholders?: (layout: number | undefined, id: SlideId) => ShapeView[];
  /** The layout a new slide takes when none is named and there is none before it. */
  defaultLayout?: number;
};

export const MAX_SLIDES = 2000;
export const MAX_SHAPES = 2000;

function ok(id: number): boolean {
  return Number.isInteger(id) && id >= MIN_NEW_ID && id <= MAX_NEW_ID;
}

function slideOf(doc: SDoc, id: SlideId, o: ApplyOptions): SlideView | null {
  const s = doc.slides.get(id);
  if (s) return s;
  if (o.strict) throw new OpFail("conflict", "no such slide");
  return null;
}

function withShapes(slide: SlideView, shapes: ShapeView[]): SlideView {
  return shapes.length === slide.shapes.length && shapes.every((s, i) => s === slide.shapes[i]) ? slide : { ...slide, shapes };
}

function setShapeFields(s: ShapeView, set: ShapeSet, o: ApplyOptions): ShapeView {
  if (o.strict && (s.kind === "picture" || s.kind === "table") && ("fill" in set || "line" in set)) throw new OpFail("invalid_op", "wrong_shape");
  // A table is a frame in the file: it has no turn or flip.
  if (o.strict && s.kind === "table" && ((set.rot !== undefined && set.rot % 360 !== 0) || set.flip_h === true || set.flip_v === true)) throw new OpFail("invalid_op", "wrong_shape");
  const out: LocalShape = { ...s };
  const w = set.w ?? s.w;
  const h = set.h ?? s.h;
  if (o.strict) checkBox(set.x ?? s.x, set.y ?? s.y, w, h, s.kind === "line", o);
  for (const k of ["x", "y", "rot"] as const) if (set[k] !== undefined) out[k] = set[k]!;
  if (set.rot === 0) delete out.rot;
  if (w !== s.w || h !== s.h) {
    out.w = w;
    out.h = h;
    if (s.paths) {
      if (o.strict) {
        const sx = s.w > 0 ? w / s.w : 1;
        const sy = s.h > 0 ? h / s.h : 1;
        out.paths = s.paths.map((p) => ({ ...p, d: scalePathData(p.d, sx, sy) }));
      } else if (!(s as LocalShape).stretch) out.stretch = { w: s.w, h: s.h };
    }
  }
  for (const k of ["flip_h", "flip_v"] as const) {
    if (set[k] === true) out[k] = true;
    else if (set[k] === false) delete out[k];
  }
  if (set.fill !== undefined) {
    if (set.fill === null) delete out.fill;
    else out.fill = set.fill;
  }
  if (set.line !== undefined) {
    if (set.line === null) delete out.line;
    else out.line = { ...s.line, color: set.line.color, width: set.line.width };
  }
  return out;
}

function checkBox(x: number, y: number, w: number, h: number, line: boolean, o: ApplyOptions): void {
  const min = line ? 0 : 1;
  if (![x, y, w, h].every(Number.isFinite) || w < min || h < min) throw new OpFail("invalid_op", "out_of_range");
  if (o.size) {
    const far = 10 * Math.max(o.size.width, o.size.height);
    if (x < -far || y < -far || x > o.size.width + far || y > o.size.height + far || w > far || h > far) throw new OpFail("invalid_op", "out_of_range");
  }
}

function reorder(shapes: ShapeView[], ids: ReadonlySet<ShapeId>, to: "front" | "back" | "forward" | "backward"): ShapeView[] {
  const moved = shapes.filter((s) => ids.has(s.id));
  if (moved.length === 0) return shapes;
  const rest = shapes.filter((s) => !ids.has(s.id));
  if (to === "front") return [...rest, ...moved];
  if (to === "back") return [...moved, ...rest];
  const out = shapes.slice();
  if (to === "forward") {
    for (let i = out.length - 2; i >= 0; i--) if (ids.has(out[i]!.id) && !ids.has(out[i + 1]!.id)) [out[i], out[i + 1]] = [out[i + 1]!, out[i]!];
  } else {
    for (let i = 1; i < out.length; i++) if (ids.has(out[i]!.id) && !ids.has(out[i - 1]!.id)) [out[i], out[i - 1]] = [out[i - 1]!, out[i]!];
  }
  return out;
}

function checkParas(paras: readonly ParaSet[]): void {
  if (paras.length < 1 || paras.length > 2000) throw new OpFail("invalid_op", "bad_text");
  let units = 0;
  for (const p of paras) {
    for (const sp of p.spans) {
      units += sp.t.length;
      if (sp.t.includes("\r") || sp.t.includes("\0")) throw new OpFail("invalid_op", "bad_text");
    }
  }
  if (units > 100_000) throw new OpFail("too_large");
}

function cellBody(g: TableGrid, row: number, col: number): TextBody | null {
  const c = g.rows[row]?.cells[col];
  return c ? c.text : null;
}

function setText(s: ShapeView, cell: { row: number; col: number } | undefined, paras: readonly ParaSet[], o: ApplyOptions): ShapeView | null {
  if (s.kind === "table") {
    if (!s.table || !cell) {
      if (o.strict) throw new OpFail("invalid_op", "wrong_shape");
      return null;
    }
    const body = cellBody(s.table, cell.row, cell.col);
    if (!body) {
      if (o.strict) throw new OpFail("conflict", "no such cell");
      return null;
    }
    const next = applySetText(body, paras);
    const rows = s.table.rows.map((r, ri) => (ri !== cell.row ? r : { ...r, cells: r.cells.map((c, ci) => (ci !== cell.col ? c : { ...c, text: next })) }));
    return { ...s, table: { ...s.table, rows } };
  }
  if (cell || s.kind !== "shape") {
    if (o.strict) throw new OpFail("invalid_op", "wrong_shape");
    return null;
  }
  return { ...s, text: applySetText(s.text ?? plainBody(""), paras) };
}

/** Apply one change. Returns `doc` itself when nothing changed. */
export function applyOp(doc: SDoc, op: SlidesOp, o: ApplyOptions = {}): SDoc {
  switch (op.type) {
    case "add_slide": {
      if (o.strict) {
        if (!ok(op.id)) throw new OpFail("invalid_op", "bad_id");
        if (doc.slides.has(op.id)) throw new OpFail("invalid_op", "id_taken");
        if (op.after !== null && !doc.slides.has(op.after)) throw new OpFail("conflict", "no such slide");
        if (doc.order.length >= MAX_SLIDES) throw new OpFail("too_large");
      } else if (doc.slides.has(op.id) || (op.after !== null && !doc.slides.has(op.after))) return doc;
      const prev = op.after === null ? undefined : doc.slides.get(op.after);
      const layout = op.layout ?? prev?.layout ?? o.defaultLayout;
      const slide: SlideView = {
        id: op.id, ...(layout !== undefined ? { layout } : {}), notes: "", background: null, inherited: [],
        shapes: o.placeholders ? o.placeholders(layout, op.id) : [],
      };
      return insertAfter(doc, [slide], op.after);
    }
    case "duplicate_slide": {
      const src = slideOf(doc, op.slide, o);
      if (!src) return doc;
      if (o.strict) {
        if (!ok(op.id)) throw new OpFail("invalid_op", "bad_id");
        if (doc.order.length >= MAX_SLIDES) throw new OpFail("too_large");
      }
      if (doc.slides.has(op.id)) {
        if (o.strict) throw new OpFail("invalid_op", "id_taken");
        return doc;
      }
      return insertAfter(doc, [{ ...src, id: op.id }], op.slide);
    }
    case "delete_slides": {
      const gone = new Set(op.slides.filter((id) => doc.slides.has(id)));
      if (gone.size === 0) return doc;
      const slides = new Map(doc.slides);
      for (const id of gone) slides.delete(id);
      return { order: doc.order.filter((id) => !gone.has(id)), slides };
    }
    case "move_slides": {
      const moving = new Set(op.slides.filter((id) => doc.slides.has(id)));
      if (moving.size === 0 || (op.after !== null && (!doc.slides.has(op.after) || moving.has(op.after)))) return doc;
      const picked = doc.order.filter((id) => moving.has(id));
      const rest = doc.order.filter((id) => !moving.has(id));
      const at = op.after === null ? 0 : rest.indexOf(op.after) + 1;
      const order = [...rest.slice(0, at), ...picked, ...rest.slice(at)];
      return order.every((id, i) => id === doc.order[i]) ? doc : { order, slides: doc.slides };
    }
    case "set_slide": {
      const s = slideOf(doc, op.slide, o);
      if (!s) return doc;
      const next: SlideView = { ...s };
      if (op.hidden === true) next.hidden = true;
      else if (op.hidden === false) delete next.hidden;
      if (op.notes !== undefined) {
        if (o.strict && (op.notes.includes("\r") || op.notes.includes("\0"))) throw new OpFail("invalid_op", "bad_text");
        next.notes = op.notes;
      }
      if (op.layout !== undefined) next.layout = op.layout;
      if (op.background !== undefined) next.background = op.background;
      return JSON.stringify(next) === JSON.stringify(s) ? doc : replaceSlide(doc, next);
    }
    case "add_shape": {
      const s = slideOf(doc, op.slide, o);
      if (!s) return doc;
      if (o.strict) {
        if (!ok(op.id)) throw new OpFail("invalid_op", "bad_id");
        if (s.shapes.some((x) => x.id === op.id)) throw new OpFail("invalid_op", "id_taken");
        if (s.shapes.length >= MAX_SHAPES) throw new OpFail("too_large");
        checkBox(op.shape.x, op.shape.y, op.shape.w, op.shape.h, op.shape.kind === "line", o);
        if (op.shape.text !== undefined && (op.shape.text.includes("\r") || op.shape.text.includes("\0"))) throw new OpFail("invalid_op", "bad_text");
      } else if (s.shapes.some((x) => x.id === op.id)) return doc;
      return replaceSlide(doc, { ...s, shapes: [...s.shapes, newShapeView(op.id, op.shape as NewShape)] });
    }
    case "duplicate_shapes": {
      const from = slideOf(doc, op.slide, o);
      if (!from) return doc;
      const to = op.to === undefined ? from : slideOf(doc, op.to, o);
      if (!to) return doc;
      if (o.strict) {
        if (op.ids.length !== op.shapes.length) throw new OpFail("invalid_op", "bad_id");
        for (const id of op.ids) if (!ok(id) || to.shapes.some((x) => x.id === id)) throw new OpFail("invalid_op", ok(id) ? "id_taken" : "bad_id");
        if (new Set(op.ids).size !== op.ids.length) throw new OpFail("invalid_op", "id_taken");
        for (const id of op.shapes) if (!from.shapes.some((x) => x.id === id)) throw new OpFail("conflict", "no such shape");
        if (to.shapes.length + op.shapes.length > MAX_SHAPES) throw new OpFail("too_large");
      }
      const newId = new Map<ShapeId, ShapeId>();
      op.shapes.forEach((id, i) => newId.set(id, op.ids[i]!));
      let groupBase = Math.max(0, ...to.shapes.map((x) => x.group ?? 0));
      const groups = new Map<number, number>();
      const copies: ShapeView[] = [];
      for (const s of from.shapes) {
        const id = newId.get(s.id);
        if (id === undefined || to.shapes.some((x) => x.id === id)) continue;
        const c: ShapeView = { ...s, id, x: s.x + op.dx, y: s.y + op.dy };
        if (s.group !== undefined) {
          const named = from.shapes.filter((x) => x.group === s.group).every((x) => newId.has(x.id));
          if (named) {
            if (!groups.has(s.group)) groups.set(s.group, ++groupBase);
            c.group = groups.get(s.group)!;
          } else delete c.group;
        }
        copies.push(c);
      }
      if (copies.length === 0) return doc;
      return replaceSlide(doc, { ...to, shapes: [...to.shapes, ...copies] });
    }
    case "set_shapes": {
      const s = doc.slides.get(op.slide);
      if (!s) return doc;
      const sets = new Map(op.shapes.map((x) => [x.id, x]));
      const shapes = s.shapes.map((sh) => {
        const set = sets.get(sh.id);
        return set ? setShapeFields(sh, set, o) : sh;
      });
      return replaceSlide(doc, withShapes(s, shapes));
    }
    case "delete_shapes": {
      const s = doc.slides.get(op.slide);
      if (!s) return doc;
      const gone = new Set(op.shapes);
      return replaceSlide(doc, withShapes(s, s.shapes.filter((x) => !gone.has(x.id))));
    }
    case "order": {
      const s = doc.slides.get(op.slide);
      if (!s) return doc;
      return replaceSlide(doc, withShapes(s, reorder(s.shapes, new Set(op.shapes), op.to)));
    }
    case "set_text": {
      const s = slideOf(doc, op.slide, o);
      if (!s) return doc;
      if (o.strict) checkParas(op.paras);
      const sh = s.shapes.find((x) => x.id === op.shape);
      if (!sh) {
        if (o.strict) throw new OpFail("conflict", "no such shape");
        return doc;
      }
      const next = setText(sh, op.cell, op.paras, o);
      if (!next) return doc;
      return replaceSlide(doc, { ...s, shapes: s.shapes.map((x) => (x === sh ? next : x)) });
    }
    case "batch": {
      let cur = doc;
      for (const m of op.ops) {
        if (m.type === "batch") {
          if (o.strict) throw new OpFail("invalid_op", "bad_edits");
          continue;
        }
        cur = applyOp(cur, m, o);
      }
      return cur;
    }
  }
}

function insertAfter(doc: SDoc, slides: SlideView[], after: SlideId | null): SDoc {
  const at = after === null ? 0 : doc.order.indexOf(after) + 1;
  const map = new Map(doc.slides);
  for (const s of slides) map.set(s.id, s);
  return { order: [...doc.order.slice(0, at), ...slides.map((s) => s.id), ...doc.order.slice(at)], slides: map };
}
