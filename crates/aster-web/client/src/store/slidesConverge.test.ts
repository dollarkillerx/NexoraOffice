// Several people change one presentation at once, over connections that delay
// every message in each direction by a random number of ticks (in order), so
// that a person's own changes overlap other people's. The server is a model
// that follows the contract: ids, what names a gone slide or shape left out or
// `conflict`, the later change standing, undo and redo by the server. After
// every step each session's copy of the server's presentation must equal the
// server's at that `seq`; at the end what each shows equals the server's.
// Fixed seeds.

import { describe, expect, it } from "vitest";
import type { ParaSet, SlideId, SlideView, SlidesOp, TableCellView } from "../protocol";
import { readingOrder } from "../slides/cells";
import { sameDoc } from "../slides/model";
import { bodyPlain, plainBody } from "../slides/text";
import { makeSlidesEnv, rng, titledSlide, type SPeer, type SlidesEnv } from "./slidesEnv";

const PIECES = ["a", "bc", "漢字", "😀", " ", "xyz", "Q", "\n"];
const KINDS = ["text", "rect", "round_rect", "ellipse", "triangle", "right_arrow", "line"] as const;

let overlapped = 0;
const errorKinds: Record<string, number> = {};
let finalSeq = 0;
let undone = 0;
let redone = 0;
let delayed = 0;
let cellTyped = 0;
let cellsChanged = 0;
const typesSeen = new Set<string>();

function randomParas(rand: () => number): ParaSet[] {
  const n = 1 + Math.floor(rand() * 3);
  const out: ParaSet[] = [];
  for (let i = 0; i < n; i++) {
    let t = "";
    const k = Math.floor(rand() * 4);
    for (let j = 0; j < k; j++) t += PIECES[Math.floor(rand() * PIECES.length)]!;
    out.push({ ...(rand() < 0.2 ? { align: "center" as const } : {}), ...(rand() < 0.2 ? { list: "bullet" as const } : {}), spans: t === "" ? [] : [{ t, ...(rand() < 0.3 ? { b: true } : {}) }] });
  }
  return out;
}

/** A slide with a table: a header merged over two columns (and the covered cell under it), then two plain rows. */
function tableSlide(id: number): SlideView {
  const cell = (t: string, extra: Partial<TableCellView> = {}): TableCellView => ({ text: plainBody(t, { size: 20 }), ...extra });
  const table = {
    cols: [100, 100, 100],
    rows: [
      { height: 40, cells: [cell("Head", { span: 2 }), cell("", { covered: true }), cell("x")] },
      { height: 40, cells: [cell("a"), cell("b"), cell("c")] },
      { height: 40, cells: [cell("d", { row_span: 1 }), cell("e"), cell("f")] },
    ],
  };
  return { id, layout: 2, notes: "", background: null, inherited: [], shapes: [{ id: 2, kind: "table", x: 50, y: 50, w: 300, h: 120, table }] };
}

function act(peer: SPeer, rand: () => number): void {
  const { session, store } = peer;
  const view = store.view;
  const pick = <T,>(xs: readonly T[]): T | undefined => xs[Math.floor(rand() * xs.length)];
  const slides = [...view.order];
  const slideId = (): SlideId | undefined => pick(slides);
  const sl = slideId();
  const shapesOf = (id: SlideId | undefined) => (id === undefined ? [] : (view.slides.get(id)?.shapes ?? []));
  const shape = pick(shapesOf(sl));
  const send = (op: SlidesOp) => {
    typesSeen.add(op.type);
    session.change(op);
  };
  const r = rand();
  const int = (n: number) => Math.floor(rand() * n);
  if (r < 0.05) send({ type: "add_slide", id: session.newSlideId(), after: slides.length && rand() < 0.8 ? pick(slides)! : null, ...(rand() < 0.7 ? { layout: 1 + int(4) } : {}) });
  else if (r < 0.08) {
    if (sl !== undefined) send({ type: "duplicate_slide", slide: sl, id: session.newSlideId() });
  } else if (r < 0.1) {
    if (slides.length > 2 && sl !== undefined) send({ type: "delete_slides", slides: [sl] });
  } else if (r < 0.13) {
    if (sl !== undefined) send({ type: "move_slides", slides: [sl], after: rand() < 0.3 ? null : (pick(slides.filter((x) => x !== sl)) ?? null) });
  } else if (r < 0.18) {
    if (sl !== undefined) {
      const k = int(4);
      send({
        type: "set_slide", slide: sl,
        ...(k === 0 ? { hidden: rand() < 0.5 } : k === 1 ? { notes: `notes ${int(100)}\n第二行` } : k === 2 ? { layout: 1 + int(4) } : { background: rand() < 0.5 ? null : { type: "solid" as const, color: "#f4f1ff" } }),
      });
    }
  } else if (r < 0.3) {
    if (sl !== undefined) {
      send({ type: "add_shape", slide: sl, id: session.newShapeId(sl), shape: { kind: pick(KINDS)!, x: int(1000), y: int(600), w: 20 + int(300), h: rand() < 0.2 ? 0 : 20 + int(200), ...(rand() < 0.4 ? { text: "hi 你好" } : {}) } });
    }
  } else if (r < 0.34) {
    if (sl !== undefined && shape) {
      const to = rand() < 0.4 ? pick(slides) : undefined;
      send({ type: "duplicate_shapes", slide: sl, shapes: [shape.id], ids: [session.newShapeId(to ?? sl)], ...(to !== undefined ? { to } : {}), dx: 10 + int(30), dy: 10 + int(30) });
    }
  } else if (r < 0.5) {
    if (sl !== undefined && shape) {
      const others = shapesOf(sl).filter((s) => s.id !== shape.id && rand() < 0.3);
      send({
        type: "set_shapes", slide: sl,
        shapes: [shape, ...others].map((s) => ({
          id: s.id,
          ...(rand() < 0.7 ? { x: int(1100), y: int(600) } : {}),
          ...(rand() < 0.4 ? { w: 10 + int(300), h: 10 + int(200) } : {}),
          ...(rand() < 0.2 && !s.table ? { rot: int(360), flip_h: rand() < 0.5 } : {}),
          ...(rand() < 0.2 && !s.table ? { fill: rand() < 0.3 ? null : { type: "solid" as const, color: "#c0392b" } } : {}),
          ...(rand() < 0.2 && !s.table ? { line: { color: "#000000", width: 1 + int(4) } } : {}),
        })).map((s) => (Object.keys(s).length === 1 ? { ...s, x: 5 } : s)),
      });
    }
  } else if (r < 0.56) {
    if (sl !== undefined && shape) send({ type: "delete_shapes", slide: sl, shapes: [shape.id] });
  } else if (r < 0.62) {
    if (sl !== undefined && shape) send({ type: "order", slide: sl, shapes: [shape.id], to: pick(["front", "back", "forward", "backward"] as const)! });
  } else if (r < 0.76) {
    const texty = shapesOf(sl).filter((s) => s.kind === "shape");
    const t = pick(texty);
    const tableSlides = slides.filter((id) => shapesOf(id).some((s) => s.table));
    const tsl = rand() < 0.85 ? pick(tableSlides) : undefined;
    const tb = pick(shapesOf(tsl ?? sl).filter((s) => s.table));
    if (tb && (tsl !== undefined || !t)) {
      const sl = tsl ?? slideId()!;
      // Typing happens on the slide in view: go there first (a draft on another slide is dropped, as in the editor).
      session.setSlide(sl);
      // Typing in a cell of a table, sometimes moving to another cell first (Tab hands the draft on).
      const cells = readingOrder(tb.table!);
      const cell = pick(cells)!;
      session.startTyping({ slide: sl, shape: tb.id, cell });
      session.typeText({ slide: sl, shape: tb.id, cell }, randomParas(rand));
      cellTyped += 1;
      typesSeen.add("set_text:cell");
      if (rand() < 0.4) {
        const next = pick(cells)!;
        session.startTyping({ slide: sl, shape: tb.id, cell: next });
        session.typeText({ slide: sl, shape: tb.id, cell: next }, randomParas(rand));
      }
      if (rand() < 0.5) session.flushDraft();
      if (rand() < 0.3) session.stopTyping();
    } else if (sl !== undefined && t) {
      session.startTyping({ slide: sl, shape: t.id });
      session.typeText({ slide: sl, shape: t.id }, randomParas(rand));
      typesSeen.add("set_text");
      if (rand() < 0.5) session.flushDraft();
      if (rand() < 0.3) session.stopTyping();
    }
  } else if (r < 0.8) {
    if (sl !== undefined) {
      const id = session.newShapeId(sl);
      send({ type: "batch", ops: [{ type: "add_shape", slide: sl, id, shape: { kind: "rect", x: 10, y: 10, w: 100, h: 50 } }, { type: "set_text", slide: sl, shape: id, paras: randomParas(rand) }] });
    }
  } else if (r < 0.9) {
    typesSeen.add("undo");
    void session.undoRedo("undo");
  } else {
    typesSeen.add("redo");
    void session.undoRedo("redo");
  }
}

function checkCopies(env: SlidesEnv, checked: Map<SPeer, number>): void {
  const model = env.server.docs.get(env.docId)!.slides!;
  for (const p of env.peers) {
    if (checked.get(p) === p.store.appliedSeq) continue;
    checked.set(p, p.store.appliedSeq);
    const want = model.at(p.store.appliedSeq);
    expect(want, `${p.account.username} at ${p.store.appliedSeq}`).toBeDefined();
    if (!sameDoc(p.store.server, want!)) throw new Error(`${p.account.username}'s copy differs from the server's at seq ${p.store.appliedSeq}`);
  }
}

async function run(seed: number, steps: number): Promise<SlidesEnv> {
  const rand = rng(seed);
  const env = await makeSlidesEnv({
    delay: { rand: rng(seed * 7 + 1), max: 4 }, random: rng(seed * 13 + 5),
    slides: [titledSlide(256, "Welcome", "First point"), titledSlide(257, "Second", "More"), tableSlide(258)],
  });
  await env.add("Ann");
  await env.add("Bob");
  const checked = new Map<SPeer, number>();
  for (let i = 0; i < steps; i++) {
    const who = env.peers[Math.floor(rand() * env.peers.length)]!;
    if (rand() < 0.7) act(who, rand);
    await env.step();
    checkCopies(env, checked);
  }
  for (const p of env.peers) p.session.stopTyping();
  await env.quiet();
  checkCopies(env, checked);
  for (const p of env.peers) for (const e of p.errors) errorKinds[`${e.kind}${e.reason ? ":" + e.reason : ""}`] = (errorKinds[`${e.kind}${e.reason ? ":" + e.reason : ""}`] ?? 0) + 1;
  // Typed cell text reached the server: some table cell no longer says what it said at the start.
  const first = tableSlide(0).shapes[0]!.table!;
  for (const sl of env.serverDoc().slides.values()) for (const sh of sl.shapes) if (sh.table) sh.table.rows.forEach((r, ri) => r.cells.forEach((c, ci) => { if (!c.covered && bodyPlain(c.text) !== bodyPlain(first.rows[ri]?.cells[ci]?.text ?? c.text)) cellsChanged += 1; }));
  finalSeq += env.server.docs.get(env.docId)!.seq;
  for (const e of env.server.docs.get(env.docId)!.log) if (e.type === "undo") undone += 1; else if (e.type === "redo") redone += 1;
  overlapped += env.stats.overlapped;
  delayed += env.stats.delayed;
  return env;
}

describe("several people changing a presentation at once", () => {
  const seeds = Array.from({ length: 300 }, (_, i) => i + 1);
  it.each(seeds)("keeps every copy equal to the server's, and ends with what the server has (seed %i)", async (seed) => {
    const env = await run(seed, 70);
    const server = env.serverDoc();
    for (const p of env.peers) {
      expect(p.store.unsaved, p.account.username).toBe(0);
      if (!sameDoc(p.store.view, server)) {
        const a = JSON.stringify(p.store.view.order), b = JSON.stringify(server.order);
        let diff = a === b ? "" : `order ${a} vs ${b}`;
        for (const id of server.order) { const x = JSON.stringify(p.store.view.slides.get(id)), y = JSON.stringify(server.slides.get(id)); if (x !== y) { let i = 0; while (x && x[i] === y![i]) i++; diff += ` slide ${id} @${i}: ${x?.slice(Math.max(0, i - 80), i + 80)} || ${y?.slice(Math.max(0, i - 80), i + 80)}`; } }
        throw new Error(`${p.account.username}: ${diff} editing=${JSON.stringify(p.store.editing)} errors=${JSON.stringify(p.errors)}`);
      }
      expect(sameDoc(p.store.server, server)).toBe(true);
      expect(p.store.slide === null || p.store.view.slides.has(p.store.slide)).toBe(true);
    }
  }, 20_000);

  it("had people's own changes overlap other people's, and used every kind of change", () => {
    expect(undone).toBeGreaterThan(100);
    expect(redone).toBeGreaterThan(30);
    expect(errorKinds["conflict"]).toBeGreaterThan(50);
    void finalSeq;
    expect(delayed).toBeGreaterThan(1000);
    expect(overlapped).toBeGreaterThan(300);
    expect(cellTyped).toBeGreaterThan(300);
    expect(cellsChanged).toBeGreaterThan(300);
    for (const t of [
      "set_text:cell", "add_slide", "duplicate_slide", "delete_slides", "move_slides", "set_slide", "add_shape", "duplicate_shapes", "set_shapes", "delete_shapes",
      "order", "set_text", "batch", "undo", "redo",
    ]) expect(typesSeen.has(t), t).toBe(true);
  });
});

