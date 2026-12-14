// Moving, resizing and turning shapes on the stage: plain arithmetic on
// numbers in slide pixels, no DOM. A shape's box (x, y, w, h) is before
// turning; `rot` is degrees clockwise about its centre. A group, or any
// selection of more than one shape, moves and resizes as one box: the
// bounding box of the shapes as they are turned.

import type { ShapeId, ShapeSet, ShapeView } from "../protocol";

export type Box = { x: number; y: number; w: number; h: number };
export type Pt = { x: number; y: number };

/** The eight handles, by which sides they pull: -1 left or top, 1 right or bottom, 0 neither. */
export type Handle = "nw" | "n" | "ne" | "e" | "se" | "s" | "sw" | "w";
export const HANDLES: readonly Handle[] = ["nw", "n", "ne", "e", "se", "s", "sw", "w"];
const SIDES: Record<Handle, [number, number]> = {
  nw: [-1, -1], n: [0, -1], ne: [1, -1], e: [1, 0], se: [1, 1], s: [0, 1], sw: [-1, 1], w: [-1, 0],
};

const RAD = Math.PI / 180;

export function rotate(p: Pt, c: Pt, deg: number): Pt {
  if (!deg) return p;
  const s = Math.sin(deg * RAD);
  const k = Math.cos(deg * RAD);
  const dx = p.x - c.x;
  const dy = p.y - c.y;
  return { x: c.x + dx * k - dy * s, y: c.y + dx * s + dy * k };
}

export const centreOf = (b: Box): Pt => ({ x: b.x + b.w / 2, y: b.y + b.h / 2 });

/** The four corners of a turned box. */
export function corners(b: Box, rot = 0): Pt[] {
  const c = centreOf(b);
  return [
    { x: b.x, y: b.y }, { x: b.x + b.w, y: b.y }, { x: b.x + b.w, y: b.y + b.h }, { x: b.x, y: b.y + b.h },
  ].map((p) => rotate(p, c, rot));
}

/** The smallest upright box that holds a turned one. */
export function boundsOf(b: Box, rot = 0): Box {
  const cs = corners(b, rot);
  const xs = cs.map((p) => p.x);
  const ys = cs.map((p) => p.y);
  const x = Math.min(...xs);
  const y = Math.min(...ys);
  return { x, y, w: Math.max(...xs) - x, h: Math.max(...ys) - y };
}

export function unionBox(boxes: Box[]): Box | null {
  if (boxes.length === 0) return null;
  const x0 = Math.min(...boxes.map((b) => b.x));
  const y0 = Math.min(...boxes.map((b) => b.y));
  const x1 = Math.max(...boxes.map((b) => b.x + b.w));
  const y1 = Math.max(...boxes.map((b) => b.y + b.h));
  return { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
}

export const boxOf = (s: Pick<ShapeView, "x" | "y" | "w" | "h">): Box => ({ x: s.x, y: s.y, w: s.w, h: s.h });

/** The bounding box of shapes as they stand turned. */
export function selectionBox(shapes: readonly ShapeView[]): Box | null {
  return unionBox(shapes.map((s) => boundsOf(boxOf(s), s.rot ?? 0)));
}

const round = (v: number): number => Math.round(v * 100) / 100;

/** The shapes of a selection together with the others of their groups. */
export function withGroups(shapes: readonly ShapeView[], ids: readonly ShapeId[]): ShapeId[] {
  const groups = new Set<number>();
  const chosen = new Set(ids);
  for (const s of shapes) if (chosen.has(s.id) && s.group !== undefined) groups.add(s.group);
  return shapes.filter((s) => chosen.has(s.id) || (s.group !== undefined && groups.has(s.group))).map((s) => s.id);
}

/** Move shapes by (dx, dy): the `set_shapes` entries. */
export function moveSets(shapes: readonly ShapeView[], dx: number, dy: number): ShapeSet[] {
  return shapes.map((s) => ({ id: s.id, x: round(s.x + dx), y: round(s.y + dy) }));
}

export type Resize = { box: Box; sets: ShapeSet[] };

/**
 * Pull `handle` of one shape to the pointer `p` (slide pixels). The side
 * opposite the handle stays where it is, turned or not; `keepRatio` keeps the
 * shape's proportions (a corner follows the larger change, a side changes the
 * other dimension about its middle). The size never goes under `min`.
 */
export function resizeOne(s: ShapeView, handle: Handle, p: Pt, keepRatio = false, min = 1): ShapeSet {
  const rot = s.rot ?? 0;
  const c = centreOf(s);
  const [hx, hy] = SIDES[handle];
  // The pointer in the shape's own frame, with the origin at its centre.
  const q = rotate(p, c, -rot);
  const lx = q.x - c.x;
  const ly = q.y - c.y;
  // The fixed side or corner, in the same frame.
  const ax = -hx * (s.w / 2);
  const ay = -hy * (s.h / 2);
  let w = hx === 0 ? s.w : Math.max(min, hx * (lx - ax));
  let h = hy === 0 ? s.h : Math.max(min, hy * (ly - ay));
  if (keepRatio && s.w > 0 && s.h > 0) {
    const ratio = s.w / s.h;
    if (hx !== 0 && hy !== 0) {
      const k = Math.max(w / s.w, h / s.h);
      w = Math.max(min, s.w * k);
      h = Math.max(min, w / ratio);
      w = h * ratio;
    } else if (hx !== 0) h = Math.max(min, w / ratio);
    else w = Math.max(min, h * ratio);
  }
  // The new centre in the shape's frame: the fixed side stays; on a side with no handle the middle stays.
  const ncx = hx === 0 ? 0 : ax + (hx * w) / 2;
  const ncy = hy === 0 ? 0 : ay + (hy * h) / 2;
  const nc = rotate({ x: c.x + ncx, y: c.y + ncy }, c, rot);
  return { id: s.id, x: round(nc.x - w / 2), y: round(nc.y - h / 2), w: round(w), h: round(h) };
}

/**
 * Pull `handle` of the box around several shapes: every shape is scaled
 * with it, about the opposite side. Turned shapes keep their turn and
 * are scaled in their own boxes, which is exact for a quarter turn and a close
 * guess otherwise.
 */
export function resizeMany(shapes: readonly ShapeView[], handle: Handle, p: Pt, keepRatio = false): ShapeSet[] {
  const box = selectionBox(shapes);
  if (!box) return [];
  const [hx, hy] = SIDES[handle];
  const ax = hx === 0 ? box.x : hx < 0 ? box.x + box.w : box.x;
  const ay = hy === 0 ? box.y : hy < 0 ? box.y + box.h : box.y;
  let nw = hx === 0 ? box.w : Math.max(1, hx * (p.x - ax));
  let nh = hy === 0 ? box.h : Math.max(1, hy * (p.y - ay));
  if (keepRatio && box.w > 0 && box.h > 0) {
    const k = hx !== 0 && hy !== 0 ? Math.max(nw / box.w, nh / box.h) : hx !== 0 ? nw / box.w : nh / box.h;
    nw = box.w * k;
    nh = box.h * k;
  }
  const sx = box.w > 0 ? nw / box.w : 1;
  const sy = box.h > 0 ? nh / box.h : 1;
  // The new box keeps the fixed side.
  const nx = hx < 0 ? ax - nw : ax;
  const ny = hy < 0 ? ay - nh : ay;
  return shapes.map((s) => {
    const c = centreOf(s);
    const ncx = nx + (c.x - box.x) * sx;
    const ncy = ny + (c.y - box.y) * sy;
    const quarter = Math.abs(Math.round((s.rot ?? 0) / 90)) % 2 === 1 && Math.abs(((s.rot ?? 0) % 90)) < 0.01;
    const w = Math.max(s.kind === "line" ? 0 : 1, s.w * (quarter ? sy : sx));
    const h = Math.max(s.kind === "line" ? 0 : 1, s.h * (quarter ? sx : sy));
    return { id: s.id, x: round(ncx - w / 2), y: round(ncy - h / 2), w: round(w), h: round(h) };
  });
}

/** The angle the rotation handle gives a shape whose centre is `c` when the pointer is at `p`: straight up is 0. Shift snaps to 15 degrees. */
export function turnTo(c: Pt, p: Pt, snap = false): number {
  let deg = Math.atan2(p.y - c.y, p.x - c.x) / RAD + 90;
  if (snap) deg = Math.round(deg / 15) * 15;
  deg = ((deg % 360) + 360) % 360;
  return round(deg) % 360;
}

/** Arrow keys: one pixel, ten with shift. */
export function nudge(key: string, shift: boolean): Pt | null {
  const d = shift ? 10 : 1;
  switch (key) {
    case "ArrowLeft": return { x: -d, y: 0 };
    case "ArrowRight": return { x: d, y: 0 };
    case "ArrowUp": return { x: 0, y: -d };
    case "ArrowDown": return { x: 0, y: d };
    default: return null;
  }
}

/** Whether a turned shape's box meets an upright rectangle (the rubber band). */
export function meets(s: ShapeView, r: Box): boolean {
  const b = boundsOf(boxOf(s), s.rot ?? 0);
  return b.x <= r.x + r.w && b.x + b.w >= r.x && b.y <= r.y + r.h && b.y + b.h >= r.y;
}

/** The scale that fits a slide into the space it has, never over 1 for a thumbnail's sake unless `grow`. */
export function fitScale(avail: { w: number; h: number }, slide: { width: number; height: number }, grow = true): number {
  if (avail.w <= 0 || avail.h <= 0) return 0.1;
  const k = Math.min(avail.w / slide.width, avail.h / slide.height);
  return grow ? k : Math.min(1, k);
}
