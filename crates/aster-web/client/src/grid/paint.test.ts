import { describe, expect, it } from "vitest";
import { DocStore } from "../store/doc";
import type { Presence, SheetPresence } from "../protocol";
import { TAG_FADE_MS, TAG_MS, tagAlpha } from "./paint";

describe("name tags of other people", () => {
  it("show for about 3 seconds, fade, and come back on hover", () => {
    expect(tagAlpha(0, false, false)).toBe(1);
    expect(tagAlpha(TAG_MS - 1, false, false)).toBe(1);
    expect(tagAlpha(TAG_MS + TAG_FADE_MS / 2, false, false)).toBeCloseTo(0.5);
    expect(tagAlpha(TAG_MS + TAG_FADE_MS, false, false)).toBe(0);
    expect(tagAlpha(60_000, false, false)).toBe(0);
    expect(tagAlpha(60_000, true, false)).toBe(1);
    expect(tagAlpha(TAG_MS + 100, false, true)).toBe(0);
  });

  const mika = { id: "u_m", name: "Mika", color: "#1f9d8b", kind: "person" as const };
  const at = (r: number, editing = false): Presence & SheetPresence => ({ user: mika, sheet: 1, selection: { r0: r, c0: 0, r1: r, c1: 0 }, active: { r, c: 0 }, editing });

  it("the store notes when someone moved or began to edit, not when nothing changed", () => {
    const store = new DocStore();
    store.setPresence(at(2), 1000);
    expect(store.activity.get("u_m")).toBe(1000);
    store.setPresence(at(2), 5000);
    expect(store.activity.get("u_m")).toBe(1000);
    store.setPresence(at(3), 6000);
    expect(store.activity.get("u_m")).toBe(6000);
    store.setPresence(at(3, true), 9000);
    expect(store.activity.get("u_m")).toBe(9000);
    store.setUsers([at(3, true)], 12_000);
    expect(store.activity.get("u_m")).toBe(9000);
    store.bump("u_m", 15_000);
    expect(store.activity.get("u_m")).toBe(15_000);
  });

  it("draws nobody during a version preview", () => {
    const store = new DocStore();
    store.activeSheet = 1;
    store.me = { id: "u_me", name: "Me", color: "#7c5ce0", kind: "person" };
    store.users = [at(2)];
    expect(store.othersOnSheet().length).toBe(1);
    store.preview = {} as never;
    expect(store.othersOnSheet().length).toBe(0);
  });
});
