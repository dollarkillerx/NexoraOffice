import { describe, expect, it } from "vitest";
import type { ShapeView } from "../protocol";
import {
  boundsOf, centreOf, meets, moveSets, nudge, resizeMany, resizeOne, rotate, selectionBox, turnTo, withGroups, type Handle,
} from "./geometry";

const shape = (id: number, x: number, y: number, w: number, h: number, extra: Partial<ShapeView> = {}): ShapeView => ({ id, kind: "shape", x, y, w, h, ...extra });
const near = (a: number, b: number, digits = 1) => expect(a).toBeCloseTo(b, digits);

describe("moving", () => {
  it("moves every shape by the same amount, rounded to hundredths", () => {
    expect(moveSets([shape(1, 10, 20, 5, 5), shape(2, 0.333, 0.666, 5, 5)], 3.14159, -4)).toEqual([
      { id: 1, x: 13.14, y: 16 }, { id: 2, x: 3.47, y: -3.33 },
    ]);
  });

  it("nudges one pixel, ten with shift, and only for arrow keys", () => {
    expect(nudge("ArrowLeft", false)).toEqual({ x: -1, y: 0 });
    expect(nudge("ArrowDown", true)).toEqual({ x: 0, y: 10 });
    expect(nudge("a", false)).toBeNull();
  });

  it("selects the other shapes of a group with it", () => {
    const list = [shape(1, 0, 0, 1, 1, { group: 7 }), shape(2, 0, 0, 1, 1), shape(3, 0, 0, 1, 1, { group: 7 }), shape(4, 0, 0, 1, 1, { group: 8 })];
    expect(withGroups(list, [3])).toEqual([1, 3]);
    expect(withGroups(list, [2])).toEqual([2]);
    expect(withGroups(list, [2, 4])).toEqual([2, 4]);
  });
});

describe("resizing a shape that is not turned", () => {
  const s = shape(1, 100, 100, 200, 100);
  it("pulls a corner and keeps the opposite one", () => {
    expect(resizeOne(s, "se", { x: 400, y: 250 })).toEqual({ id: 1, x: 100, y: 100, w: 300, h: 150 });
    expect(resizeOne(s, "nw", { x: 50, y: 60 })).toEqual({ id: 1, x: 50, y: 60, w: 250, h: 140 });
  });

  it("pulls a side and leaves the other dimension alone", () => {
    expect(resizeOne(s, "e", { x: 500, y: 9999 })).toEqual({ id: 1, x: 100, y: 100, w: 400, h: 100 });
    expect(resizeOne(s, "n", { x: -9999, y: 50 })).toEqual({ id: 1, x: 100, y: 50, w: 200, h: 150 });
  });

  it("keeps the ratio with a corner, following the larger change, and with a side about its middle", () => {
    const r = resizeOne(s, "se", { x: 500, y: 150 }, true);
    expect(r.w! / r.h!).toBeCloseTo(2, 5);
    expect(r).toMatchObject({ x: 100, y: 100, w: 400, h: 200 });
    const side = resizeOne(s, "e", { x: 300 + 100, y: 0 }, true);
    expect(side).toMatchObject({ w: 300, h: 150 });
    expect(side.x).toBe(100);
    near(side.y!, 75, 5);
  });

  it("goes no smaller than one pixel and can be pulled over to the other side", () => {
    expect(resizeOne(s, "e", { x: -50, y: 0 })).toMatchObject({ w: 1, x: 100 });
  });
});

describe("resizing a shape that is turned", () => {
  it("keeps the opposite corner where it is on the slide, whatever the turn", () => {
    for (const rot of [30, 90, 135, 270]) {
      const s = shape(1, 100, 100, 200, 100, { rot });
      const c = centreOf(s);
      const corner = (b: { x: number; y: number; w: number; h: number }, which: "nw" | "se") =>
        rotate(which === "nw" ? { x: b.x, y: b.y } : { x: b.x + b.w, y: b.y + b.h }, centreOf(b), rot);
      const fixed = corner(s, "nw");
      // Drag the south-east corner to where it would be if the box grew by 50 and 20 in its own frame.
      const target = rotate({ x: c.x + 100 + 50, y: c.y + 50 + 20 }, c, rot);
      const r = resizeOne(s, "se", target);
      near(r.w!, 250, 1);
      near(r.h!, 120, 1);
      const after = corner({ x: r.x!, y: r.y!, w: r.w!, h: r.h! }, "nw");
      near(after.x, fixed.x, 1);
      near(after.y, fixed.y, 1);
    }
  });

  it("changes the width along the shape's own axis, not the slide's", () => {
    const s = shape(1, 100, 100, 200, 100, { rot: 90 });
    const c = centreOf(s);
    // Turned a quarter: the shape's east is the slide's south. Pull it 40 pixels further south.
    const r = resizeOne(s, "e", { x: c.x, y: c.y + 100 + 40 });
    near(r.w!, 240, 1);
    near(r.h!, 100, 5);
  });
});

describe("resizing a selection or a group", () => {
  const a = shape(1, 0, 0, 100, 100);
  const b = shape(2, 100, 0, 100, 50);

  it("scales every shape with the box around them", () => {
    expect(selectionBox([a, b])).toEqual({ x: 0, y: 0, w: 200, h: 100 });
    const sets = resizeMany([a, b], "se", { x: 400, y: 200 });
    expect(sets).toEqual([{ id: 1, x: 0, y: 0, w: 200, h: 200 }, { id: 2, x: 200, y: 0, w: 200, h: 100 }]);
  });

  it("keeps the fixed side when pulling the left or top", () => {
    const sets = resizeMany([a, b], "nw", { x: -200, y: -100 });
    expect(sets[0]).toEqual({ id: 1, x: -200, y: -100, w: 200, h: 200 });
    expect(sets[1]).toEqual({ id: 2, x: 0, y: -100, w: 200, h: 100 });
  });

  it("keeps the ratio of the whole box", () => {
    const sets = resizeMany([a, b], "se", { x: 400, y: 120 }, true);
    expect(sets[0]).toMatchObject({ w: 200, h: 200 });
    expect(sets[1]).toMatchObject({ x: 200, w: 200, h: 100 });
  });

  it("swaps width and height of a shape turned a quarter", () => {
    const t = shape(3, 0, 0, 100, 40, { rot: 90 });
    const other = shape(4, 100, 0, 100, 100);
    const sets = resizeMany([t, other], "e", { x: 400, y: 0 });
    // The box was 170 wide, from 30 (the turned shape is 40 wide on the slide), and reaches 400 now.
    const r = sets[0]!;
    near(r.h!, 40 * (370 / 170), 1);
    near(r.w!, 100, 5);
  });
});

describe("turning", () => {
  it("is 0 straight above the centre, 90 to the right, 180 below, 270 to the left", () => {
    const c = { x: 100, y: 100 };
    expect(turnTo(c, { x: 100, y: 0 })).toBe(0);
    expect(turnTo(c, { x: 200, y: 100 })).toBe(90);
    expect(turnTo(c, { x: 100, y: 200 })).toBe(180);
    expect(turnTo(c, { x: 0, y: 100 })).toBe(270);
  });

  it("snaps to 15 degrees with shift", () => {
    expect(turnTo({ x: 0, y: 0 }, { x: 100, y: -90 }, true)).toBe(45);
    expect(turnTo({ x: 0, y: 0 }, { x: 100, y: -97 }, true)).toBe(45);
  });

  it("finds the box a turned shape covers and whether it meets a rubber band", () => {
    const s = shape(1, 0, 0, 100, 20, { rot: 90 });
    const b = boundsOf({ x: 0, y: 0, w: 100, h: 20 }, 90);
    near(b.w, 20);
    near(b.h, 100);
    near(b.x, 40);
    near(b.y, -40);
    expect(meets(s, { x: 45, y: 40, w: 5, h: 5 })).toBe(true);
    expect(meets(s, { x: 0, y: 0, w: 10, h: 10 })).toBe(false);
  });
});
