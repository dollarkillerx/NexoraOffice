import { describe, expect, it } from "vitest";
import { CARET_SHOW_MS, isFresh, nextFade, trackCarets } from "./carets";

describe("carets", () => {
  it("stamps a caret that is new or has moved, and keeps the stamp of one that has not", () => {
    const a = trackCarets(new Map(), [{ id: "u", anchor: 1, head: 1 }], 100);
    expect(a.get("u")).toEqual({ anchor: 1, head: 1, at: 100 });
    const same = trackCarets(a, [{ id: "u", anchor: 1, head: 1 }], 900);
    expect(same.get("u")!.at).toBe(100);
    const moved = trackCarets(same, [{ id: "u", anchor: 1, head: 4 }], 1200);
    expect(moved.get("u")!.at).toBe(1200);
  });

  it("forgets people who are gone", () => {
    const a = trackCarets(new Map(), [{ id: "u", anchor: 0, head: 0 }, { id: "v", anchor: 0, head: 0 }], 0);
    expect([...trackCarets(a, [{ id: "v", anchor: 0, head: 0 }], 1).keys()]).toEqual(["v"]);
  });

  it("shows a caret for three seconds after it moved", () => {
    const c = { anchor: 0, head: 0, at: 1000 };
    expect(isFresh(c, 1000 + CARET_SHOW_MS - 1)).toBe(true);
    expect(isFresh(c, 1000 + CARET_SHOW_MS)).toBe(false);
  });

  it("says when the next one fades", () => {
    const seen = new Map([["a", { anchor: 0, head: 0, at: 0 }], ["b", { anchor: 0, head: 0, at: 1000 }]]);
    expect(nextFade(seen, 1500)).toBe(1500);
    expect(nextFade(seen, 10_000)).toBeNull();
  });
});
