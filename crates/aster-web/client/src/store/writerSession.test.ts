import { describe, expect, it } from "vitest";
import type { WriterOp } from "../protocol";
import { textOf } from "../writer/spans";
import { caretAt } from "../writer/position";
import { makeWriterEnv, para } from "./writerEnv";

const text = (id: string, s: { store: { doc: { para(id: string): { spans: { t: string }[] } | undefined } } }) => textOf(s.store.doc.para(id)?.spans ?? []);

describe("a Word document session", () => {
  it("joins and reads the blocks", async () => {
    const env = await makeWriterEnv();
    const { store } = env.owner;
    expect(store.loadState).toBe("ready");
    expect(store.doc.body.map((b) => b.id)).toEqual(["b1", "b2"]);
    expect(store.info?.styles.length).toBeGreaterThan(1);
    expect(store.role).toBe("owner");
  });

  it("reads a long document by pages", async () => {
    const blocks = Array.from({ length: 1234 }, (_, i) => para(`b${i + 1}`, `line ${i}`));
    const env = await makeWriterEnv({}, blocks);
    expect(env.owner.store.doc.body.length).toBe(1234);
    expect(env.server.calls.filter((c) => c.method === "writer.blocks").length).toBe(3);
  });

  it("shows typing at once and sends it as a text change", async () => {
    const env = await makeWriterEnv();
    const a = env.owner;
    const op: WriterOp = { type: "text", block: "b1", edits: [{ at: 5, del: 0, ins: "!" }] };
    expect(a.session.change(op)).toBe(true);
    expect(text("b1", a)).toBe("Hello! world");
    expect(a.store.unsaved).toBeGreaterThan(0);
    await env.quiet();
    expect(a.store.unsaved).toBe(0);
    expect(textOf((env.serverBlocks()[0] as { spans: { t: string }[] }).spans)).toBe("Hello! world");
  });

  it("joins what is typed meanwhile into one waiting change, sent as one", async () => {
    const env = await makeWriterEnv({ latencyMs: 3 });
    const a = env.owner;
    a.session.change({ type: "text", block: "b1", edits: [{ at: 0, del: 0, ins: "A" }] });
    for (let i = 1; i <= 3; i++) a.session.change({ type: "text", block: "b1", edits: [{ at: i, del: 0, ins: "xyz"[i - 1]! }] });
    a.session.change({ type: "split", block: "b2", at: 3, id: "nSplit00000001" });
    a.session.change({ type: "text", block: "nSplit00000001", edits: [{ at: 0, del: 0, ins: "Q" }] });
    expect(a.store.waiting.map((o) => o.type)).toEqual(["text", "split", "text"]);
    await env.quiet();
    const applies = env.server.calls.filter((c) => c.method === "op.apply");
    expect(applies.length).toBe(2);
    expect((applies[1]!.params as { op: WriterOp }).op.type).toBe("batch");
    expect(env.serverBlocks().map((b) => b.id)).toEqual(["b1", "b2", "nSplit00000001"]);
    expect(text("nSplit00000001", a)).toBe("Qond paragraph");
  });

  it("moves another person's typing in the same paragraph through its own", async () => {
    const env = await makeWriterEnv({ latencyMs: 2 });
    const a = env.owner;
    const b = await env.add("Mika");
    a.session.change({ type: "text", block: "b1", edits: [{ at: 0, del: 0, ins: "AAA" }] });
    b.session.change({ type: "text", block: "b1", edits: [{ at: 11, del: 0, ins: "BBB" }] });
    await env.quiet();
    expect(text("b1", a)).toBe("AAAHello worldBBB");
    expect(text("b1", b)).toBe("AAAHello worldBBB");
    expect(env.peers.every((p) => p.errors.length === 0)).toBe(true);
  });

  it("takes the view of a block its own changes do not name", async () => {
    const env = await makeWriterEnv({ latencyMs: 2 });
    const a = env.owner;
    const b = await env.add("Mika");
    a.session.change({ type: "text", block: "b1", edits: [{ at: 0, del: 0, ins: "A" }] });
    b.session.change({ type: "text", block: "b2", edits: [{ at: 0, del: 0, ins: "B" }] });
    await env.quiet();
    expect(text("b2", a)).toBe("BSecond paragraph");
    expect(text("b1", b)).toBe("AHello world");
  });

  it("moves its caret with another person's text", async () => {
    const env = await makeWriterEnv();
    const a = env.owner;
    const b = await env.add("Mika");
    a.session.setSelection(caretAt({ block: "b1", at: 6 }));
    b.session.change({ type: "text", block: "b1", edits: [{ at: 0, del: 0, ins: "12345" }] });
    await env.quiet();
    expect(a.store.selection?.head).toEqual({ block: "b1", at: 11 });
  });

  it("puts a caret whose paragraph went away at the start of the next one", async () => {
    const env = await makeWriterEnv({}, [para("b1", "one"), para("b2", "two"), para("b3", "three")]);
    const a = env.owner;
    const b = await env.add("Mika");
    a.session.setSelection(caretAt({ block: "b2", at: 2 }));
    b.session.change({ type: "remove", blocks: ["b2"] });
    await env.quiet();
    expect(a.store.doc.body.map((x) => x.id)).toEqual(["b1", "b3"]);
    expect(a.store.selection?.head).toEqual({ block: "b3", at: 0 });
  });

  it("answers a conflict by reading the document again and says what was lost", async () => {
    const env = await makeWriterEnv({ latencyMs: 2 });
    const a = env.owner;
    const b = await env.add("Mika");
    // Mika splits b1; the owner, not yet knowing, types into the paragraph and joins it with the next.
    b.session.change({ type: "split", block: "b1", at: 3, id: "nMikaSplit0001" });
    await new Promise((r) => setTimeout(r, 0));
    a.session.change({ type: "join", block: "b1", next: "b2" });
    await env.quiet();
    expect(env.peers.every((p) => JSON.stringify(p.store.doc.body) === JSON.stringify(env.serverBlocks()))).toBe(true);
  });

  it("undoes through the server and puts the caret where the text changed", async () => {
    const env = await makeWriterEnv();
    const a = env.owner;
    a.session.change({ type: "text", block: "b2", edits: [{ at: 6, del: 0, ins: "XX" }] }, caretAt({ block: "b2", at: 8 }));
    await env.quiet();
    expect(text("b2", a)).toBe("SecondXX paragraph");
    expect(await a.session.undoRedo("undo")).toBe(true);
    await env.quiet();
    expect(text("b2", a)).toBe("Second paragraph");
    expect(a.store.selection?.head).toEqual({ block: "b2", at: 6 });
    expect(await a.session.undoRedo("redo")).toBe(true);
    await env.quiet();
    expect(text("b2", a)).toBe("SecondXX paragraph");
  });

  it("sends what waits before it undoes", async () => {
    const env = await makeWriterEnv({ latencyMs: 2 });
    const a = env.owner;
    a.session.change({ type: "text", block: "b1", edits: [{ at: 0, del: 0, ins: "1" }] });
    a.session.change({ type: "text", block: "b2", edits: [{ at: 0, del: 0, ins: "2" }] });
    const ok = await a.session.undoRedo("undo");
    expect(ok).toBe(true);
    await env.quiet();
    // The last step is the typing in b2 (a different paragraph from the first).
    expect(text("b1", a)).toBe("1Hello world");
    expect(text("b2", a)).toBe("Second paragraph");
  });

  it("refuses input when the role is view", async () => {
    const env = await makeWriterEnv();
    const v = await env.add("Viewer", "view");
    expect(v.store.readOnly).toBe(true);
    expect(v.session.change({ type: "text", block: "b1", edits: [{ at: 0, del: 0, ins: "x" }] })).toBe(false);
    expect(env.server.calls.filter((c) => c.method === "op.apply").length).toBe(0);
  });

  it("does not apply another person's changes to a paragraph while it is being composed", async () => {
    const env = await makeWriterEnv();
    const a = env.owner;
    const b = await env.add("Mika");
    a.session.holdRemote(true);
    b.session.change({ type: "text", block: "b1", edits: [{ at: 0, del: 0, ins: "Z" }] });
    await new Promise((r) => setTimeout(r, 20));
    expect(text("b1", a)).toBe("Hello world");
    a.session.change({ type: "text", block: "b1", edits: [{ at: 11, del: 0, ins: "!" }] });
    a.session.holdRemote(false);
    await env.quiet();
    expect(text("b1", a)).toBe("ZHello world!");
    expect(text("b1", b)).toBe("ZHello world!");
  });

  it("keeps its unanswered change over a lost connection and sends it again", async () => {
    const env = await makeWriterEnv({ latencyMs: 3 });
    const a = env.owner;
    a.transport.autoReconnectMs = 5;
    a.session.change({ type: "text", block: "b1", edits: [{ at: 0, del: 0, ins: "A" }] });
    a.transport.drop();
    expect(a.session.change({ type: "text", block: "b1", edits: [{ at: 0, del: 0, ins: "no" }] })).toBe(false);
    await env.quiet();
    expect(textOf((env.serverBlocks()[0] as { spans: { t: string }[] }).spans)).toBe("AHello world");
    expect(text("b1", a)).toBe("AHello world");
  });

  it("reads the document again after a lost connection when it missed changes, and still sends the unanswered one", async () => {
    const env = await makeWriterEnv({ latencyMs: 3 });
    const a = env.owner;
    const b = await env.add("Mika");
    a.transport.autoReconnectMs = 30;
    a.session.change({ type: "text", block: "b1", edits: [{ at: 0, del: 0, ins: "A" }] });
    a.transport.drop();
    b.session.change({ type: "text", block: "b2", edits: [{ at: 0, del: 0, ins: "B" }] });
    await new Promise((r) => setTimeout(r, 15));
    b.session.change({ type: "text", block: "b2", edits: [{ at: 1, del: 0, ins: "C" }] });
    await env.quiet();
    expect(env.peers.every((p) => JSON.stringify(p.store.doc.body) === JSON.stringify(env.serverBlocks()))).toBe(true);
    expect(text("b1", a)).toBe("AHello world");
    expect(text("b2", a)).toBe("BCSecond paragraph");
  });

  it("starts again on doc.reset", async () => {
    const env = await makeWriterEnv();
    const a = env.owner;
    const v = env.server.saveNamedVersion(env.docId, "first", env.ai);
    void v;
    a.session.change({ type: "text", block: "b1", edits: [{ at: 0, del: 0, ins: "A" }] });
    await env.quiet();
    const list = env.server.docs.get(env.docId)!.versions;
    await a.client.request("version.restore", { doc: env.docId, version: list[0]!.info.id });
    await env.quiet();
    expect(text("b1", a)).toBe("Hello world");
  });

  it("shows a saved version read-only", async () => {
    const env = await makeWriterEnv();
    const a = env.owner;
    a.session.change({ type: "text", block: "b1", edits: [{ at: 0, del: 0, ins: "A" }] });
    await env.quiet();
    env.server.saveNamedVersion(env.docId, "v", env.ai);
    a.session.change({ type: "text", block: "b1", edits: [{ at: 0, del: 0, ins: "B" }] });
    await env.quiet();
    const versions = (await a.client.request("version.list", { doc: env.docId })).versions;
    await a.session.openPreview(versions[0]!);
    expect(a.store.readOnly).toBe(true);
    expect(textOf(a.store.shown.para("b1")!.spans)).toBe("AHello world");
    expect(a.session.change({ type: "text", block: "b1", edits: [{ at: 0, del: 0, ins: "C" }] })).toBe(false);
    a.session.closePreview();
    expect(textOf(a.store.shown.para("b1")!.spans)).toBe("BAHello world");
  });

  it("keeps the server's document apart from what is on screen", async () => {
    const env = await makeWriterEnv({ latencyMs: 3 });
    const a = env.owner;
    const b = await env.add("Mika");
    a.session.change({ type: "text", block: "b1", edits: [{ at: 0, del: 0, ins: "AAA" }] });
    expect(text("b1", a)).toBe("AAAHello world");
    // The server's blocks are not touched by what the person typed.
    expect(textOf(a.store.confirmed.para("b1")!.spans)).toBe("Hello world");
    b.session.change({ type: "text", block: "b1", edits: [{ at: 11, del: 0, ins: "BBB" }] });
    await new Promise((r) => setTimeout(r, 4));
    await env.quiet();
    expect(JSON.stringify(a.store.confirmed.body)).toBe(JSON.stringify(env.serverBlocks()));
    expect(JSON.stringify(a.store.doc.body)).toBe(JSON.stringify(env.serverBlocks()));
  });

  it("shows its own change moved through a change that came meanwhile, before its answer", async () => {
    const env = await makeWriterEnv({ latencyMs: 4, notifyBeforeReply: false });
    const a = env.owner;
    const b = await env.add("Mika");
    b.session.change({ type: "text", block: "b1", edits: [{ at: 0, del: 0, ins: "12345" }] });
    a.session.change({ type: "text", block: "b1", edits: [{ at: 5, del: 0, ins: "!" }] });
    a.session.setSelection(caretAt({ block: "b1", at: 6 }));
    // Mika's change reaches the owner first; its own is still unanswered.
    for (let i = 0; i < 100 && text("b1", a) !== "12345Hello! world"; i++) await new Promise((r) => setTimeout(r, 1));
    expect(text("b1", a)).toBe("12345Hello! world");
    expect(a.store.selection?.head).toEqual({ block: "b1", at: 11 });
    await env.quiet();
    expect(text("b1", a)).toBe("12345Hello! world");
  });

  it("drops what waits, and tells, when moving ends in conflict; the unanswered change stays when it is the waiting one that does", async () => {
    const env = await makeWriterEnv({ latencyMs: 4 });
    const a = env.owner;
    const b = await env.add("Mika");
    b.session.change({ type: "split", block: "b1", at: 3, id: "nMikaSplit0001" });
    a.session.change({ type: "text", block: "b2", edits: [{ at: 0, del: 0, ins: "ok " }] });
    a.session.change({ type: "text", block: "b1", edits: [{ at: 0, del: 0, ins: "lost" }] });
    expect(a.store.waiting.length).toBe(1);
    await env.quiet();
    expect(a.events.some((e) => e.type === "unsaved")).toBe(true);
    expect(text("b2", a)).toBe("ok Second paragraph");
    expect(text("b1", a)).toBe("Hel");
    expect(a.errors.length).toBe(0);
  });

  it("shows the server's document when a change is refused, without reading it again", async () => {
    const env = await makeWriterEnv({ latencyMs: 2 });
    const a = env.owner;
    const reads = () => env.server.calls.filter((c) => c.method === "writer.blocks").length;
    const before = reads();
    // A change that no longer fits and that the client cannot know of: the block is taken away on the server behind its back.
    env.server.docs.get(env.docId)!.writer!.doc.remove("b2");
    a.session.change({ type: "text", block: "b2", edits: [{ at: 0, del: 0, ins: "x" }] });
    await env.quiet();
    expect(a.store.inflight).toBeNull();
    expect(a.store.waiting.length).toBe(0);
    expect(text("b2", a)).toBe("Second paragraph");
    expect(reads()).toBe(before);
    expect(a.events.some((e) => e.type === "unsaved")).toBe(true);
  });

  it("costs little per keystroke in a document of 3,000 paragraphs", async () => {
    const blocks = Array.from({ length: 3000 }, (_, i) => para(`b${i + 1}`, `line number ${i}`));
    const env = await makeWriterEnv({}, blocks);
    const a = env.owner;
    const b = await env.add("Mika");
    const t0 = performance.now();
    for (let i = 0; i < 100; i++) a.session.change({ type: "text", block: "b1500", edits: [{ at: i, del: 0, ins: "k" }] });
    const mine = (performance.now() - t0) / 100;
    await env.quiet();
    // The same keystrokes of someone else, taken in one by one with its own change waiting.
    a.session.change({ type: "text", block: "b10", edits: [{ at: 0, del: 0, ins: "z" }] });
    const t1 = performance.now();
    for (let i = 0; i < 20; i++) {
      b.session.change({ type: "text", block: "b2000", edits: [{ at: i, del: 0, ins: "m" }] });
      await new Promise((r) => setTimeout(r, 0));
    }
    await env.quiet();
    const theirs = (performance.now() - t1) / 20;
    // eslint-disable-next-line no-console
    console.log(`3000 paragraphs: ${mine.toFixed(2)} ms per own keystroke, ${theirs.toFixed(2)} ms per keystroke of someone else (including the wait)`);
    expect(mine).toBeLessThan(5);
    expect(JSON.stringify(a.store.doc.body.length)).toBe("3000");
  }, 30_000);
});
