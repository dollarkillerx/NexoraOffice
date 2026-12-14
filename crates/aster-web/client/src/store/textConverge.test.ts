import { describe, expect, it } from "vitest";
import type { TextEdit } from "../protocol";
import { hasLoneSurrogate } from "../text/ot";
import { makeTextEnv, type Peer } from "./textEnv";

// Several sessions type at once against the fake server, some lose their
// connection or hold back remote changes as an input method would, and a
// writer without a connection (an AI token) changes the text from a stale
// `base_seq`. Whatever the order, every session ends with the server's text.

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

const PIECES = ["a", "b", "c", " ", "\n", "你", "好", "\u{1F600}", "\u{1D11E}", "# ", "ab", "xyz"];

function onBoundary(text: string, pos: number): number {
  if (pos > 0 && pos < text.length && text.charCodeAt(pos) >= 0xdc00 && text.charCodeAt(pos) <= 0xdfff && text.charCodeAt(pos - 1) >= 0xd800 && text.charCodeAt(pos - 1) <= 0xdbff) return pos - 1;
  return pos;
}

function randomEdits(text: string, rand: () => number): TextEdit[] {
  const n = 1 + Math.floor(rand() * 3);
  const cuts = Array.from({ length: n * 2 }, () => onBoundary(text, Math.floor(rand() * (text.length + 1)))).sort((x, y) => x - y);
  const out: TextEdit[] = [];
  let prevEnd = -1;
  for (let i = 0; i < n; i++) {
    const at = cuts[i * 2]!;
    let end = cuts[i * 2 + 1]!;
    if (at <= prevEnd) continue;
    const del = rand() < 0.5 ? 0 : end - at;
    end = at + del;
    const insText = rand() < 0.3 && del > 0 ? "" : PIECES[Math.floor(rand() * PIECES.length)]!;
    if (del === 0 && insText === "") continue;
    out.push({ at, del, ins: insText });
    prevEnd = end;
  }
  return out;
}

async function run(seed: number): Promise<void> {
  const rand = rng(seed);
  const latencyMs = [0, 0, 1, 3][seed % 4]!;
  const env = await makeTextEnv({ latencyMs, notifyBeforeReply: seed % 2 === 0 }, "# 标题\nstart 😀\n");
  const peers: Peer[] = [env.owner, await env.add("Bea"), await env.add("Cai")];
  const holding = new Set<Peer>();
  const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));

  for (let step = 0; step < 90; step++) {
    const p = peers[Math.floor(rand() * peers.length)]!;
    const r = rand();
    if (r < 0.55) {
      p.session.edit(randomEdits(p.store.text, rand));
    } else if (r < 0.65) {
      if (rand() < 0.5) p.session.undo();
      else p.session.redo();
    } else if (r < 0.78) {
      // Someone without a connection writes on a text a few changes old.
      const wb = env.server.docs.get(env.docId)!;
      const base = Math.max(wb.restoreSeq, wb.seq - Math.floor(rand() * 4));
      const old = wb.texts.get(base) ?? wb.text;
      const edits = randomEdits(old, rand);
      if (edits.length > 0) env.server.applyAs(env.docId, env.ai, { type: "edit", edits }, undefined, base);
    } else if (r < 0.84) {
      if (p.transport.state === "open") p.transport.drop();
      else p.transport.reconnect();
    } else if (r < 0.9) {
      // An input-method composition: remote changes wait, then the composed text is an edit and they apply.
      if (holding.has(p)) {
        p.session.edit(randomEdits(p.store.text, rand));
        p.session.holdRemote(false);
        holding.delete(p);
      } else {
        p.session.holdRemote(true);
        holding.add(p);
      }
    } else {
      await pause(Math.floor(rand() * 4));
    }
  }

  for (const p of holding) p.session.holdRemote(false);
  for (const p of peers) if (p.transport.state !== "open") p.transport.reconnect();
  await env.quiet();
  const server = env.serverText();
  for (const [i, p] of peers.entries()) {
    expect(p.store.text, `seed ${seed} peer ${i}`).toBe(server);
    expect(p.store.base, `seed ${seed} peer ${i} base`).toBe(server);
    expect(p.store.unsaved, `seed ${seed} peer ${i} unsaved`).toBe(0);
    expect(hasLoneSurrogate(server), `seed ${seed}: the server's text is well formed`).toBe(false);
    expect(server.includes("\r") || server.includes("\0")).toBe(false);
  }
}

describe("several sessions typing at once", () => {
  for (let seed = 1; seed <= 24; seed++) {
    it(`ends with the server's text everywhere (seed ${seed})`, async () => {
      await run(seed);
    }, 20_000);
  }
});
