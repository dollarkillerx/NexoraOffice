// Several sessions make random changes, text edits in the same paragraph
// among them, with a model of the server that follows the contract's moving
// rules. Whatever happens (changes that are moved, refused as a conflict and
// read again), every session ends with the server's blocks. Fixed seeds.

import { describe, expect, it } from "vitest";
import type { BlockView, ParaView, WriterOp } from "../protocol";
import { isTempId } from "./writerSession";
import { makeWriterEnv, para, type WPeer, type WriterEnv } from "./writerEnv";

function rng(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const PIECES = ["a", "bc", "漢字", "😀", " ", "xyz", "\n", "Q"];

/** Not inside a surrogate pair. */
function safe(text: string, i: number): number {
  return i > 0 && i < text.length && /[\uDC00-\uDFFF]/.test(text[i]!) && /[\uD800-\uDBFF]/.test(text[i - 1]!) ? i - 1 : i;
}

function randomOp(peer: WPeer, rand: () => number): WriterOp | null {
  const doc = peer.store.doc;
  const pick = <T,>(xs: T[]): T | undefined => xs[Math.floor(rand() * xs.length)];
  const paras = [...doc.paragraphs()].filter((p) => !isTempId(p.id));
  const p = pick(paras);
  if (!p) return null;
  const text = p.spans.map((s) => s.t).join("");
  const r = rand();
  if (r < 0.34) {
    const at = safe(text, Math.floor(rand() * (text.length + 1)));
    return { type: "text", block: p.id, edits: [{ at, del: 0, ins: pick(PIECES)! }] };
  }
  if (r < 0.46) {
    if (text.length === 0) return null;
    const at = safe(text, Math.floor(rand() * text.length));
    const end = safe(text, Math.min(text.length, at + 1 + Math.floor(rand() * 3)));
    if (end <= at) return null;
    return { type: "text", block: p.id, edits: [{ at, del: end - at, ins: rand() < 0.3 ? "R" : "" }] };
  }
  if (r < 0.54) {
    if (text.length < 2) return null;
    const from = safe(text, Math.floor(rand() * (text.length - 1)));
    const to = safe(text, from + 1 + Math.floor(rand() * (text.length - from - 1)));
    if (to <= from) return null;
    return { type: "look", block: p.id, from, to, set: pick([{ b: true }, { i: true }, { color: "#c0392b" }, { b: false }, { clear: true as const }])! };
  }
  if (r < 0.58) return { type: "para", blocks: [p.id], set: pick([{ list: "bullet" as const }, { list: "number" as const }, { list: null }, { align: "center" as const }, { style: "Heading1" }, { style: "Normal" }])! };
  if (r < 0.68) return { type: "split", block: p.id, at: safe(text, Math.floor(rand() * (text.length + 1))), id: peer.session.makeBlockId() };
  if (r < 0.75) {
    const next = doc.nextOf(p.id);
    if (!next || next.type !== "p" || isTempId(next.id)) return null;
    return { type: "join", block: p.id, next: next.id };
  }
  if (r < 0.8) return { type: "add", at: rand() < 0.5 ? { after: p.id } : { before: p.id }, blocks: [{ id: peer.session.makeBlockId(), type: "p", text: "new" }] };
  if (r < 0.84) {
    const top = pick(doc.body);
    if (!top || doc.body.length < 5 || isTempId(top.id) || containsTemp(top)) return null;
    return { type: "remove", blocks: [top.id] };
  }
  if (r < 0.87) return { type: "add", at: { after: p.id }, blocks: [{ id: peer.session.makeBlockId(), type: "table", rows: 2, cols: 2 }] };
  const tables = doc.body.filter((b) => b.type === "table");
  const t = pick(tables);
  if (!t || t.type !== "table") return null;
  if (r < 0.92) return { type: "rows", table: t.id, at: Math.floor(rand() * (t.rows.length + 1)), count: 1, do: "insert" };
  if (r < 0.95) return t.rows.length > 1 ? { type: "rows", table: t.id, at: Math.floor(rand() * t.rows.length), count: 1, do: "delete" } : null;
  if (r < 0.98) return { type: "columns", table: t.id, at: Math.floor(rand() * (t.cols.length + 1)), count: 1, do: "insert" };
  return t.cols.length > 1 ? { type: "columns", table: t.id, at: Math.floor(rand() * t.cols.length), count: 1, do: "delete" } : null;
}

function containsTemp(b: BlockView): boolean {
  if (b.type === "p") return isTempId(b.id);
  return b.rows.some((r) => r.cells.some((c) => c.blocks.some(containsTemp)));
}

/** The blocks in a form short enough to read in a failure message. */
function compact(blocks: readonly BlockView[]): unknown[] {
  return blocks.map((b) =>
    b.type === "p"
      ? `${b.id}${b.style ? `[${b.style}]` : ""}${b.list ? `(${b.list.kind}${b.list.level}${b.list.label})` : ""}${b.align ? `<${b.align}>` : ""}: ${b.spans.map((s) => `${s.b ? "*" : ""}${s.color ? "#" : ""}${JSON.stringify(s.t)}`).join("|")}`
      : { table: b.id, cols: b.cols.length, rows: b.rows.map((r) => r.cells.map((c) => compact(c.blocks))) },
  );
}

const INITIAL: ParaView[] = [para("b1", "Hello world"), para("b2", "Second paragraph"), para("b3", "漢字 and 😀 emoji"), para("b4", "")];


/** Everything the world counted over all runs. */
const totals = { runs: 0, applied: 0, pending: 0, text: 0, look: 0, split: 0, join: 0, serverText: 0, serverLook: 0, serverSplit: 0, serverJoin: 0, lost: 0, refused: 0, compared: 0, undo: 0 };

/**
 * Runs the world by ticks: every delivery (a call reaching the server, an
 * answer or a notification reaching a client) waits a random number of ticks,
 * one lane per connection and direction staying in order, so that changes
 * really overlap each other.
 */
async function run(seed: number, steps: number, peersN: number): Promise<{ env: WriterEnv; applied: number }> {
  const rand = rng(seed);
  let manual = false;
  let tick = 0;
  let order = 0;
  const lastDue = new Map<string, number>();
  const queue: { due: number; n: number; run: () => void }[] = [];
  const maxDelay = 1 + Math.floor(rand() * 6);
  const schedule = (fn: () => void, lane: string) => {
    if (!manual) {
      queueMicrotask(fn);
      return;
    }
    const due = Math.max(tick + 1 + Math.floor(rand() * maxDelay), lastDue.get(lane) ?? 0);
    lastDue.set(lane, due);
    queue.push({ due, n: order++, run: fn });
  };
  const env = await makeWriterEnv({ schedule, notifyBeforeReply: rand() < 0.5 }, structuredClone(INITIAL));
  for (let i = 1; i < peersN; i++) await env.add(`Peer${i}`);
  const wb = env.server.docs.get(env.docId)!;
  const model = wb.writer!;
  const snapshots = new Map<number, string>();
  const snap = () => {
    if (!snapshots.has(wb.seq)) snapshots.set(wb.seq, JSON.stringify(model.doc.body));
  };
  snap();
  const mine = { pending: 0, text: 0, look: 0, split: 0, join: 0 };
  const theirs = { text: 0, look: 0, split: 0, join: 0 };
  for (const p of env.peers) p.session.moveHook = (k) => { mine[k]++; };
  model.moveHook = (k) => { if (k !== "pending") theirs[k]++; };
  // What the client showed just before its own answer came, with its change moved through what came meanwhile, is what the server made of it (the text, and the blocks and where they are).
  // Where the text is bold or coloured: the places a `look` change was moved to (the looks of text typed meanwhile are the client\'s guess and are left out).
  const look = (b: BlockView & { type: "p" }): string => {
    let at = 0;
    const out: string[] = [];
    for (const sp of b.spans) {
      if (sp.b || sp.i || sp.color) out.push(`${at}-${at + sp.t.length}`);
      at += sp.t.length;
    }
    return out.join(",");
  };
  const sign = (doc: { body: readonly BlockView[] }): string => {
    const id = (x: string) => (/^~/.test(x) || (/^b\d+$/.test(x) && Number(x.slice(1)) > 4) ? "?" : x);
    const one = (b: BlockView, inCell: boolean): unknown =>
      b.type === "p" ? [inCell ? "" : id(b.id), b.spans.map((s) => s.t).join(""), look(b)] : ["table", b.cols.length, b.rows.map((r) => r.cells.map((c) => c.blocks.map((x) => one(x, true))))];
    return JSON.stringify(doc.body.map((b) => one(b, false)));
  };
  const mismatches: string[] = [];
  const LOG: string[] = [];
  for (const p of env.peers) {
    p.session.ackHook = (shown, confirmed, info) => {
      // Moving had ended in conflict here, and the server took the change all the same.
      if (!info.shown && info.kind === "change") { mismatches.push(`${p.account.username} dropped a change the server took`); LOG.push("MISMATCH dropped " + p.account.username); }
      if (info.waiting > 0 || !info.shown || info.kind !== "change") return;
      totals.compared++;
      if (sign(shown) !== sign(confirmed)) mismatches.push(`${p.account.username} at ${confirmed === p.store.confirmed ? p.store.appliedSeq : "?"}\n  shown     ${sign(shown)}\n  confirmed ${sign(confirmed)}`);
    };
    // The server refused a change the client still showed: moving did not end in conflict here.
    p.session.failHook = (e, shown) => {
      totals.refused++;
      if (shown) { mismatches.push(`${p.account.username} showed a change the server refused: ${String(e)}`); LOG.push("MISMATCH refused " + p.account.username); }
    };
  }
  const orig = model.apply.bind(model);
  model.apply = (u, b, op, sq) => {
    try {
      const r = orig(u, b, op, sq);
      LOG.push(`S seq${sq} by ${u.name} base ${b} ${JSON.stringify(op)} => ${JSON.stringify(r.op)}`);
      return r;
    } catch (e) {
      LOG.push(`S REFUSE by ${u.name} base ${b} ${JSON.stringify(op)}`);
      throw e;
    }
  };
  for (const p of env.peers) {
    p.client.onNotification((n) => {
      if (n.method === "op.applied") LOG.push(`${p.account.username} got #${n.params.seq} ${n.params.op_id.slice(0, 5)} ${JSON.stringify(n.params.op)} | after: inflight=${p.store.inflight ? p.store.inflight.opId.slice(0, 5) + (p.store.inflight.shown ? "" : "(hidden)") + JSON.stringify(p.store.inflight.ops) : "-"} waiting=${JSON.stringify(p.store.waiting)}`);
    });
  }
  manual = true;

  const flush = async () => {
    for (let i = 0; i < 12; i++) await Promise.resolve();
  };
  const check = (where: string) => {
    for (const p of env.peers) {
      if (!p.session.live) continue;
      const confirmed = snapshots.get(p.store.appliedSeq);
      expect(JSON.stringify(p.store.confirmed.body), `${p.account.username} confirmed at ${p.store.appliedSeq} ${where}`).toBe(confirmed);
    }
  };
  const step = async () => {
    tick++;
    queue.sort((a, b) => a.due - b.due || a.n - b.n);
    while (queue.length > 0 && queue[0]!.due <= tick) {
      queue.shift()!.run();
      snap();
      await flush();
    }
    check(`tick ${tick}`);
  };

  let applied = 0;
  for (let s = 0; s < steps; s++) {
    const acts = Math.floor(rand() * 3);
    for (let k = 0; k < acts; k++) {
      const peer = env.peers[Math.floor(rand() * env.peers.length)]!;
      if (!peer.session.live) continue;
      if (rand() < 0.05) {
        totals.undo++;
        void peer.session.undoRedo(rand() < 0.65 ? "undo" : "redo");
      } else {
        const op = randomOp(peer, rand);
        if (op && peer.session.change(op)) { applied++; LOG.push(`${peer.account.username} does ${JSON.stringify(op)}`); }
      }
    }
    await step();
  }
  // Let everything arrive.
  for (let i = 0; i < 4000; i++) {
    if (queue.length === 0 && env.peers.every((p) => p.store.unsaved === 0 && p.session.live)) break;
    await step();
  }
  await flush();
  expect(queue.length, "the world settled").toBe(0);
  if (mismatches.length > 0) { const i = LOG.findIndex((l) => l.startsWith("MISMATCH")); throw new Error(mismatches.join("\n") + "\n" + LOG.filter((_l, k) => k >= i - 12 && k <= i + 1).join("\n")); }
  expect(mismatches, "what a client showed of its change is what the server made of it").toEqual([]);
  totals.runs++;
  totals.applied += applied;
  totals.pending += mine.pending;
  totals.text += mine.text; totals.look += mine.look; totals.split += mine.split; totals.join += mine.join;
  totals.serverText += theirs.text; totals.serverLook += theirs.look; totals.serverSplit += theirs.split; totals.serverJoin += theirs.join;
  for (const p of env.peers) totals.lost += p.events.filter((e) => e.type === "unsaved").length;
  return { env, applied };
}

describe("several people changing a Word document at once", () => {
  for (const seed of Array.from({ length: 300 }, (_, i) => i + 1)) {
    it(`ends with the server's blocks (seed ${seed})`, async () => {
      const { env, applied } = await run(seed, 90, seed % 3 === 0 ? 3 : 2);
      const server = JSON.stringify(env.serverBlocks());
      for (const p of env.peers) {
        expect(p.session.live, `${p.account.username} is live`).toBe(true);
        expect(compact(p.store.confirmed.body), `${p.account.username} confirmed`).toEqual(compact(env.serverBlocks()));
        expect(compact(p.store.doc.body), `${p.account.username} shown`).toEqual(compact(env.serverBlocks()));
        expect(JSON.stringify(p.store.doc.body), `${p.account.username}`).toBe(server);
      }
      expect(applied).toBeGreaterThan(5);
    }, 30_000);
  }

  it("really moved changes through each other, of every kind", () => {
    // eslint-disable-next-line no-console
    console.log("converge totals", JSON.stringify(totals));
    expect(totals.runs).toBeGreaterThanOrEqual(300);
    // A change of someone else's arrived while the client had changes of its own that had no answer yet.
    expect(totals.pending).toBeGreaterThan(300);
    // Answers whose change was shown moved and could be compared with what the server made of it.
    expect(totals.compared).toBeGreaterThan(2000);
    for (const kind of ["text", "look", "split", "join"] as const) {
      expect(totals[kind], `clients moved ${kind}`).toBeGreaterThan(20);
      const server = { text: totals.serverText, look: totals.serverLook, split: totals.serverSplit, join: totals.serverJoin }[kind];
      expect(server, `the server moved ${kind}`).toBeGreaterThan(20);
    }
  });

  it("keeps the change in flight when the connection drops", async () => {
    const rand = rng(77);
    const env = await makeWriterEnv({ latencyMs: 2 }, structuredClone(INITIAL));
    const b = await env.add("Peer1");
    env.owner.transport.autoReconnectMs = 8;
    for (let s = 0; s < 50; s++) {
      const peer = env.peers[Math.floor(rand() * 2)]!;
      if (peer.session.live) {
        const op = randomOp(peer, rand);
        if (op) peer.session.change(op);
      }
      if (s % 11 === 5) env.owner.transport.drop();
      await new Promise((r) => setTimeout(r, Math.floor(rand() * 4)));
    }
    await env.quiet();
    const server = JSON.stringify(env.serverBlocks());
    expect(JSON.stringify(env.owner.store.doc.body)).toBe(server);
    expect(JSON.stringify(b.store.doc.body)).toBe(server);
  }, 20_000);
});
