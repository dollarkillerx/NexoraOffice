import { describe, expect, it } from "vitest";
import type { SlideView, SlidesOp } from "../protocol";
import { MAX_NEW_ID, MIN_NEW_ID } from "../protocol";
import { findShape } from "../slides/model";
import { plainBody, bodyPlain } from "../slides/text";
import { TYPING_PAUSE_MS } from "./slidesSession";
import { makeSlidesEnv, titledSlide } from "./slidesEnv";

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const applies = (env: { server: { calls: { method: string; params: unknown }[] } }) =>
  env.server.calls.filter((c) => c.method === "op.apply").map((c) => (c.params as { op: SlidesOp; op_id: string; base_seq: number }));
const textOf = (s: SlideView | undefined, id: number) => {
  const t = findShape(s, id)?.text;
  return t ? bodyPlain(t) : undefined;
};

describe("a presentation session", () => {
  it("joins, reads the slides and has the first one in front", async () => {
    const env = await makeSlidesEnv();
    const { store } = env.owner;
    expect(store.loadState).toBe("ready");
    expect(store.view.order).toEqual([256]);
    expect(store.info?.size.width).toBe(1280);
    expect(store.slide).toBe(256);
    expect(store.role).toBe("owner");
  });

  it("reads many slides by pages", async () => {
    const slides = Array.from({ length: 120 }, (_, i) => titledSlide(1000 + i, `Slide ${i}`));
    const env = await makeSlidesEnv({ slides });
    expect(env.owner.store.view.order.length).toBe(120);
    expect(env.server.calls.filter((c) => c.method === "slides.read").length).toBe(3);
  });

  it("makes ids of new slides and shapes at random in the contract's range, never one in use", async () => {
    const env = await makeSlidesEnv();
    const { session } = env.owner;
    const seen = new Set<number>();
    for (let i = 0; i < 200; i++) {
      const id = session.newSlideId();
      expect(id).toBeGreaterThanOrEqual(MIN_NEW_ID);
      expect(id).toBeLessThanOrEqual(MAX_NEW_ID);
      expect(Number.isInteger(id)).toBe(true);
      seen.add(id);
    }
    expect(seen.size).toBeGreaterThan(190);
    // A random source that first gives an id that is in use is asked again.
    const fixed = [0, 0, 0.5];
    const env2 = await makeSlidesEnv({ random: () => fixed.shift() ?? 0.25 });
    const a = env2.owner;
    const first = MIN_NEW_ID;
    a.session.change({ type: "add_slide", id: first, after: null });
    // 0, 0 -> MIN_NEW_ID which is in use now; the third value is taken.
    expect(a.session.newSlideId()).toBe(MIN_NEW_ID + Math.floor(0.5 * (MAX_NEW_ID - MIN_NEW_ID + 1)));
  });

  it("shows a change at once and keeps one unanswered, the others waiting in order and sent one by one", async () => {
    const env = await makeSlidesEnv({ latencyMs: 4 });
    const a = env.owner;
    const ids = [1_100_000, 1_100_001, 1_100_002];
    for (const id of ids) expect(a.session.change({ type: "add_slide", id, after: null })).toBe(true);
    expect(a.store.view.order.slice(0, 3)).toEqual([1_100_002, 1_100_001, 1_100_000]);
    expect(a.store.inflight?.op).toMatchObject({ id: 1_100_000 });
    expect(a.store.waiting.length).toBe(2);
    await wait(6); // the call reaches the server after 4 ms; its answer is not back before 8
    expect(applies(env).length).toBe(1);
    await env.quiet();
    expect(applies(env).map((x) => (x.op as { id: number }).id)).toEqual(ids);
    expect(applies(env).map((x) => x.base_seq)).toEqual([0, 1, 2]);
    expect(env.serverDoc().order.slice(0, 3)).toEqual([1_100_002, 1_100_001, 1_100_000]);
  });

  it("joins consecutive moves of the same shapes that wait into one", async () => {
    const env = await makeSlidesEnv({ latencyMs: 4 });
    const a = env.owner;
    a.session.change({ type: "set_slide", slide: 256, notes: "first" }); // takes the unanswered place
    for (let i = 1; i <= 5; i++) a.session.change({ type: "set_shapes", slide: 256, shapes: [{ id: 2, x: 10 * i, y: 5 }] });
    expect(a.store.waiting.length).toBe(1);
    await env.quiet();
    expect(applies(env).length).toBe(2);
    expect(findShape(env.serverDoc().slides.get(256), 2)).toMatchObject({ x: 50, y: 5 });
  });

  describe("typing in a shape (step 4)", () => {
    it("keeps one waiting set_text, the newest replacing the one before, and sends it when typing has paused for 400 ms", async () => {
      const env = await makeSlidesEnv();
      const a = env.owner;
      const target = { slide: 256, shape: 2 };
      a.session.startTyping(target);
      for (const t of ["H", "He", "Hello 你好😀"]) a.session.typeText(target, [{ spans: [{ t }] }]);
      expect(textOf(a.store.view.slides.get(256), 2)).toBe("Hello 你好😀");
      expect(a.store.waiting.length).toBe(0);
      expect(a.store.draft).not.toBeNull();
      await wait(TYPING_PAUSE_MS - 150);
      expect(applies(env).length).toBe(0);
      await wait(250);
      await env.quiet();
      const sent = applies(env);
      expect(sent.length).toBe(1);
      expect(sent[0]!.op).toMatchObject({ type: "set_text", shape: 2 });
      expect(textOf(env.serverDoc().slides.get(256), 2)).toBe("Hello 你好😀");
    });

    it("keeps the pause going while keys come, and sends when the person leaves the shape", async () => {
      const env = await makeSlidesEnv();
      const a = env.owner;
      const target = { slide: 256, shape: 3 };
      a.session.startTyping(target);
      a.session.typeText(target, [{ spans: [{ t: "x" }] }]);
      await wait(300);
      a.session.typeText(target, [{ spans: [{ t: "xy" }] }]);
      await wait(300);
      expect(applies(env).length).toBe(0);
      a.session.stopTyping();
      await env.quiet();
      expect(applies(env).length).toBe(1);
      expect(a.store.editing).toBeNull();
    });

    it("sends the typed text before any other change", async () => {
      const env = await makeSlidesEnv({ latencyMs: 3 });
      const a = env.owner;
      const target = { slide: 256, shape: 2 };
      a.session.startTyping(target);
      a.session.typeText(target, [{ spans: [{ t: "Title" }] }]);
      a.session.change({ type: "set_slide", slide: 256, notes: "n" });
      expect(a.store.inflight?.op?.type).toBe("set_text");
      expect(a.store.waiting.map((o) => o.type)).toEqual(["set_slide"]);
      await env.quiet();
      expect(applies(env).map((x) => x.op.type)).toEqual(["set_text", "set_slide"]);
    });

    it("keeps a look the text had and gives new text the look of the text before it", async () => {
      const env = await makeSlidesEnv();
      const a = env.owner;
      a.session.change({ type: "set_text", slide: 256, shape: 2, paras: [{ spans: [{ t: "ab", b: true, size: 30 }, { t: "cd", color: "#c00000" }] }] });
      await env.quiet();
      const target = { slide: 256, shape: 2 };
      a.session.startTyping(target);
      a.session.typeText(target, [{ spans: [{ t: "abXcd" }] }]);
      a.session.stopTyping();
      await env.quiet();
      const spans = findShape(env.serverDoc().slides.get(256), 2)!.text!.paras[0]!.spans;
      expect(spans.map((s) => [s.t, !!s.b, s.color])).toEqual([["abX", true, "#262626"], ["cd", false, "#c00000"]]);
    });
  });

  it("leaves out of what is shown a change that names a slide or shape the server no longer has", async () => {
    const env = await makeSlidesEnv({ latencyMs: 3 });
    const a = env.owner;
    const b = await env.add("Mika");
    a.session.change({ type: "add_slide", id: 1_200_000, after: 256 });
    await env.quiet();
    // b deletes the slide while a has a change on it waiting behind another one.
    a.session.change({ type: "set_slide", slide: 256, notes: "x" });
    a.session.change({ type: "add_shape", slide: 1_200_000, id: 1_300_000, shape: { kind: "rect", x: 1, y: 1, w: 50, h: 50 } });
    expect(findShape(a.store.view.slides.get(1_200_000), 1_300_000)).toBeDefined();
    b.session.change({ type: "delete_slides", slides: [1_200_000] });
    await env.quiet();
    expect(a.store.view.slides.has(1_200_000)).toBe(false);
    // The add_shape was answered `conflict` by the server: dropped, and the person was told.
    expect(a.errors.some((e) => e.kind === "conflict")).toBe(true);
    expect(a.events.some((e) => e.type === "unsaved") || a.errors.length > 0).toBe(true);
    expect(a.store.waiting.length).toBe(0);
    expect(a.store.view).toBe(a.store.server);
  });

  it("shows the server's presentation after a conflict and says the last change was not taken", async () => {
    const env = await makeSlidesEnv({ latencyMs: 2 });
    const a = env.owner;
    const b = await env.add("Mika");
    b.session.change({ type: "delete_shapes", slide: 256, shapes: [3] });
    a.session.change({ type: "set_slide", slide: 256, hidden: true });
    a.session.change({ type: "set_text", slide: 256, shape: 3, paras: [{ spans: [{ t: "late" }] }] });
    await env.quiet();
    expect(a.errors.map((e) => e.kind)).toContain("conflict");
    expect(a.events.map((e) => e.type)).toContain("unsaved");
    expect(findShape(a.store.view.slides.get(256), 3)).toBeUndefined();
    expect(a.store.view.slides.get(256)!.hidden).toBe(true);
  });

  it("takes someone else's change by patch and moves nothing: the later change in the server's order stands", async () => {
    const env = await makeSlidesEnv({ latencyMs: 2 });
    const a = env.owner;
    const b = await env.add("Mika");
    a.session.change({ type: "set_shapes", slide: 256, shapes: [{ id: 2, x: 100 }] });
    b.session.change({ type: "set_shapes", slide: 256, shapes: [{ id: 2, x: 200 }] });
    await env.quiet();
    const x = findShape(env.serverDoc().slides.get(256), 2)!.x;
    expect([100, 200]).toContain(x);
    expect(findShape(a.store.view.slides.get(256), 2)!.x).toBe(x);
    expect(findShape(b.store.view.slides.get(256), 2)!.x).toBe(x);
  });

  it("deselects a shape that is gone and moves to the slide that took the place of one that is gone", async () => {
    const env = await makeSlidesEnv({ slides: [titledSlide(256, "A"), titledSlide(257, "B"), titledSlide(258, "C")] });
    const a = env.owner;
    const b = await env.add("Mika");
    a.session.setSlide(257);
    a.session.setSelection([2, 3]);
    b.session.change({ type: "delete_shapes", slide: 257, shapes: [3] });
    await env.quiet();
    expect(a.store.selection).toEqual([2]);
    b.session.change({ type: "delete_slides", slides: [257] });
    await env.quiet();
    expect(a.store.slide).toBe(258);
    expect(a.store.selection).toEqual([]);
    b.session.change({ type: "delete_slides", slides: [258] });
    await env.quiet();
    expect(a.store.slide).toBe(256);
  });

  describe("undo and redo", () => {
    it("send what waits first, then ask the server, and take the answer like any change", async () => {
      const env = await makeSlidesEnv({ latencyMs: 2 });
      const a = env.owner;
      a.session.change({ type: "set_shapes", slide: 256, shapes: [{ id: 2, x: 5, y: 6 }] });
      a.session.change({ type: "set_slide", slide: 256, notes: "n" });
      const done = a.session.undoRedo("undo");
      await done;
      await env.quiet();
      const methods = env.server.calls.map((c) => c.method).filter((m) => m === "op.apply" || m === "op.undo" || m === "op.redo");
      expect(methods).toEqual(["op.apply", "op.apply", "op.undo"]);
      expect(env.serverDoc().slides.get(256)!.notes).toBe("");
      await a.session.undoRedo("redo");
      await env.quiet();
      expect(env.serverDoc().slides.get(256)!.notes).toBe("n");
      expect(a.store.view).toBe(a.store.server);
    });

    it("answers nothing_to_undo and takes no change meanwhile", async () => {
      const env = await makeSlidesEnv();
      const a = env.owner;
      expect(await a.session.undoRedo("undo")).toBe(true);
      await env.quiet();
      expect(a.errors.some((e) => e.reason === "nothing_to_undo")).toBe(true);
    });

    it("an undo that someone else's change would be overwritten by is a conflict", async () => {
      const env = await makeSlidesEnv();
      const a = env.owner;
      const b = await env.add("Mika");
      a.session.change({ type: "set_shapes", slide: 256, shapes: [{ id: 2, x: 5 }] });
      await env.quiet();
      b.session.change({ type: "set_shapes", slide: 256, shapes: [{ id: 2, x: 77 }] });
      await env.quiet();
      await a.session.undoRedo("undo");
      await env.quiet();
      expect(a.errors.map((e) => e.kind)).toContain("conflict");
      expect(findShape(a.store.view.slides.get(256), 2)!.x).toBe(77);
    });
  });

  describe("a lost connection (step 9)", () => {
    it("sends the unanswered change again with its id; it is applied once", async () => {
      const env = await makeSlidesEnv({ latencyMs: 4 });
      const a = env.owner;
      a.session.change({ type: "set_slide", slide: 256, notes: "kept" });
      const opId = a.store.inflight!.opId;
      a.transport.drop();
      await wait(20);
      expect(a.store.connection).toBe("offline");
      expect(a.session.change({ type: "set_slide", slide: 256, notes: "no input offline" })).toBe(false);
      a.transport.reconnect();
      await env.quiet();
      const same = applies(env).filter((x) => x.op_id === opId);
      expect(same.length).toBeGreaterThanOrEqual(1);
      expect(env.server.docs.get(env.docId)!.seq).toBe(1);
      expect(env.serverDoc().slides.get(256)!.notes).toBe("kept");
      expect(a.store.view).toBe(a.store.server);
    });

    it("reads everything again when the server went on while the connection was down, and keeps what waited", async () => {
      const env = await makeSlidesEnv({ latencyMs: 2 });
      const a = env.owner;
      const b = await env.add("Mika");
      a.transport.drop();
      await wait(15);
      b.session.change({ type: "add_slide", id: 1_400_000, after: 256 });
      b.session.change({ type: "set_slide", slide: 256, hidden: true });
      await wait(40);
      const reads = env.server.calls.filter((c) => c.method === "slides.read").length;
      a.transport.reconnect();
      await env.quiet();
      expect(env.server.calls.filter((c) => c.method === "slides.read").length).toBeGreaterThan(reads);
      expect(a.store.view.order).toEqual(env.serverDoc().order.slice());
      expect(a.store.view.slides.get(256)!.hidden).toBe(true);
    });
  });

  it("drops its own changes and reads again on doc.reset, and says so", async () => {
    const env = await makeSlidesEnv({ latencyMs: 2 });
    const a = env.owner;
    const b = await env.add("Mika");
    b.session.change({ type: "add_slide", id: 1_500_000, after: 256 });
    await env.quiet();
    const v = await b.client.request("version.create", { doc: env.docId, name: "before" });
    b.session.change({ type: "set_slide", slide: 256, notes: "after the version" });
    await env.quiet();
    a.session.change({ type: "set_slide", slide: 1_500_000, notes: "mine" });
    await b.client.request("version.restore", { doc: env.docId, version: v.version.id });
    await env.quiet();
    expect(env.serverDoc().slides.get(256)!.notes).toBe("");
    expect(a.store.view.slides.get(256)!.notes).toBe("");
    expect(a.store.unsaved).toBe(0);
  });

  it("reads again after a gap in the changes", async () => {
    const env = await makeSlidesEnv();
    const a = env.owner;
    const b = await env.add("Mika");
    b.session.change({ type: "set_slide", slide: 256, notes: "one" });
    await env.quiet();
    // A change the client never hears of, then one it does: the gap.
    env.server.docs.get(env.docId)!.slides!.apply(env.server.aiUser("Claude"), 1, { type: "set_shapes", slide: 256, shapes: [{ id: 2, x: 123 }] }, 2);
    const wb = env.server.docs.get(env.docId)!;
    wb.seq = 2;
    env.server.applyAs(env.docId, env.server.aiUser("Claude"), { type: "set_shapes", slide: 256, shapes: [{ id: 3, x: 321 }] });
    await env.quiet();
    expect(a.store.appliedSeq).toBe(3);
    // The patch of the change it did hear of holds only that one shape: the other comes from reading again.
    const shapes = a.store.view.slides.get(256)!.shapes;
    expect([shapes.find((x) => x.id === 2)!.x, shapes.find((x) => x.id === 3)!.x]).toEqual([123, 321]);
  });

  describe("roles and versions", () => {
    it("takes no change, and sends nothing, with the role view", async () => {
      const env = await makeSlidesEnv();
      const v = await env.add("Viewer", "view");
      const before = env.server.calls.length;
      expect(v.session.change({ type: "set_slide", slide: 256, notes: "x" })).toBe(false);
      v.session.startTyping({ slide: 256, shape: 2 });
      v.session.typeText({ slide: 256, shape: 2 }, [{ spans: [{ t: "x" }] }]);
      expect(v.store.draft).toBeNull();
      expect(await v.session.undoRedo("undo")).toBe(false);
      expect(env.server.calls.slice(before).some((c) => c.method === "op.apply" || c.method === "op.undo")).toBe(false);
      // Looking is allowed.
      v.session.setSlide(256);
      v.session.setSelection([2]);
      expect(v.store.selection).toEqual([2]);
    });

    it("previews a saved version, read-only, and returns to the live one", async () => {
      const env = await makeSlidesEnv();
      const a = env.owner;
      const { version } = await a.client.request("version.create", { doc: env.docId, name: "v1" });
      a.session.change({ type: "set_slide", slide: 256, notes: "later" });
      await env.quiet();
      await a.session.openPreview(version);
      expect(a.store.shown.slides.get(256)!.notes).toBe("");
      expect(a.store.readOnly).toBe(true);
      expect(a.session.change({ type: "set_slide", slide: 256, notes: "no" })).toBe(false);
      expect(env.server.calls.some((c) => c.method === "slides.read" && (c.params as { version?: string }).version === version.id)).toBe(true);
      a.session.closePreview();
      expect(a.store.shown.slides.get(256)!.notes).toBe("later");
    });
  });

  describe("other people", () => {
    it("shows where they are, and who types in a shape", async () => {
      const env = await makeSlidesEnv({ slides: [titledSlide(256, "A"), titledSlide(257, "B")] });
      const a = env.owner;
      const b = await env.add("Mika");
      b.session.setSlide(257);
      b.session.setSelection([3]);
      b.session.startTyping({ slide: 257, shape: 3 });
      await wait(250);
      await env.quiet();
      const others = a.store.others();
      expect(others.length).toBe(1);
      expect(others[0]).toMatchObject({ slide: 257, shapes: [3], editing: 3 });
      expect(a.store.typingIn(257, 3)?.name).toBe("Mika");
      expect(a.store.typingIn(257, 2)).toBeNull();
      expect(a.session.placeOf(a.store.users.find((u) => u.user.name === "Mika")!)).toEqual({ slide: 2 });
    });
  });

  it("builds a text body the way the server does for a new shape", () => {
    expect(bodyPlain(plainBody("a\nb"))).toBe("a\nb");
  });
});
