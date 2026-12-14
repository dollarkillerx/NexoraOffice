// Several sessions make random changes, text edits in the same paragraph
// among them, with a model of the server that follows the contract's moving
// rules. Whatever happens (changes that are moved, refused as a conflict and
// read again), every session ends with the server's blocks. Fixed seeds.

import { describe, expect, it } from "vitest";
import type { BlockView, ParaView, WriterOp } from "../protocol";
import { settle } from "./testEnv";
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


async function run(seed: number, steps: number, peersN: number): Promise<{ env: WriterEnv; applied: number }> {
  const rand = rng(seed);
  const env = await makeWriterEnv({ latencyMs: 1, notifyBeforeReply: rand() < 0.5 }, structuredClone(INITIAL));
  for (let i = 1; i < peersN; i++) await env.add(`Peer${i}`);
  let applied = 0;
  for (let s = 0; s < steps; s++) {
    const peer = env.peers[Math.floor(rand() * env.peers.length)]!;
    if (!peer.session.live) {
      await new Promise((r) => setTimeout(r, 3));
      continue;
    }
    if (rand() < 0.03) await peer.session.undoRedo(rand() < 0.7 ? "undo" : "redo");
    else {
      const op = randomOp(peer, rand);
      if (op && peer.session.change(op)) applied++;
    }
    const w = rand();
    if (w < 0.25) await settle(1);
    else if (w < 0.4) await new Promise((r) => setTimeout(r, 1 + Math.floor(rand() * 4)));
  }
  await env.quiet();
  return { env, applied };
}

describe("several people changing a Word document at once", () => {
  for (const seed of Array.from({ length: 24 }, (_, i) => i + 1)) {
    it(`ends with the server's blocks (seed ${seed})`, async () => {
      const { env, applied } = await run(seed, 70, seed % 3 === 0 ? 3 : 2);
      const server = JSON.stringify(env.serverBlocks());
      for (const p of env.peers) {
        expect(compact(p.store.doc.body), `${p.account.username}`).toEqual(compact(env.serverBlocks()));
        expect(JSON.stringify(p.store.doc.body), `${p.account.username}`).toBe(server);
      }
      expect(applied).toBeGreaterThan(20);
      expect(env.server.docs.get(env.docId)!.seq).toBeGreaterThan(5);
    }, 20_000);
  }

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
