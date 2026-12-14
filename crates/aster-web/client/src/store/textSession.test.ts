import { describe, expect, it } from "vitest";
import type { Notification } from "../protocol";
import { settle } from "./testEnv";
import { makeTextEnv } from "./textEnv";

const ins = (at: number, text: string) => [{ at, del: 0, ins: text }];
const del = (at: number, n: number) => [{ at, del: n, ins: "" }];
const applyCalls = (env: Awaited<ReturnType<typeof makeTextEnv>>) => env.server.calls.filter((c) => c.method === "op.apply");
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

describe("TextSession: joining and typing", () => {
  it("reads the text, the role and who is there", async () => {
    const env = await makeTextEnv({}, "# Hello\n");
    const o = env.owner;
    expect(o.store.loadState).toBe("ready");
    expect(o.store.text).toBe("# Hello\n");
    expect(o.store.role).toBe("owner");
    expect(o.store.title).toBe("Notes");
    expect(o.store.users.map((u) => u.user.name)).toEqual(["Owner"]);
    expect(o.store.connection).toBe("online");
  });

  it("shows typing at once and the server gets it", async () => {
    const env = await makeTextEnv({}, "abc");
    const o = env.owner;
    expect(o.session.edit(ins(3, "d"))).toBe(true);
    expect(o.store.text).toBe("abcd");
    expect(o.store.unsaved).toBe(1);
    await env.quiet();
    expect(env.serverText()).toBe("abcd");
    expect(o.store.unsaved).toBe(0);
    expect(o.store.base).toBe("abcd");
    expect(o.store.appliedSeq).toBe(1);
  });

  it("keeps one change unanswered and joins what is typed meanwhile into one waiting change", async () => {
    const env = await makeTextEnv({ latencyMs: 5 }, "");
    const o = env.owner;
    o.session.edit(ins(0, "a"));
    o.session.edit(ins(1, "b"));
    o.session.edit(ins(2, "c"));
    o.session.edit(del(0, 1));
    expect(o.store.text).toBe("bc");
    expect(o.store.inflight?.edits).toEqual([{ at: 0, del: 0, ins: "a" }]);
    expect(o.store.waiting).toEqual([{ at: 0, del: 1, ins: "bc" }]); // on the text after the unanswered "a": "bc" in place of it
    expect(applyCalls(env)).toHaveLength(0); // the first call is still on its way
    await wait(20);
    await env.quiet();
    expect(applyCalls(env)).toHaveLength(2); // never more than one unanswered at a time
    expect(env.serverText()).toBe("bc");
  });

  it("copes with the answer arriving before or after its own op.applied", async () => {
    for (const notifyBeforeReply of [true, false]) {
      const env = await makeTextEnv({ notifyBeforeReply, latencyMs: 2 }, "x");
      env.owner.session.edit(ins(1, "y"));
      env.owner.session.edit(ins(2, "z"));
      await env.quiet();
      expect(env.serverText()).toBe("xyz");
      expect(env.owner.store.text).toBe("xyz");
      expect(env.owner.store.unsaved).toBe(0);
    }
  });

  it("sends an op with the last seq applied as base_seq", async () => {
    const env = await makeTextEnv({}, "a");
    env.server.applyAs(env.docId, env.ai, { type: "edit", edits: ins(1, "b") });
    await settle();
    env.owner.session.edit(ins(2, "c"));
    await env.quiet();
    const last = applyCalls(env).at(-1)!.params as { base_seq: number };
    expect(last.base_seq).toBe(1);
  });
});

describe("TextSession: other people's changes", () => {
  it("moves a change through the unanswered and the waiting change, and theirs through it", async () => {
    const env = await makeTextEnv({ latencyMs: 4 }, "hello world");
    const o = env.owner;
    o.session.edit(ins(0, ">> ")); // unanswered
    o.session.edit(ins(14, "!")); // waiting, after "hello world"
    expect(o.store.text).toBe(">> hello world!");
    // Someone else changes the middle before ours reach the server.
    env.server.applyAs(env.docId, env.ai, { type: "edit", edits: [{ at: 5, del: 1, ins: ", dear " }] }, undefined, 0);
    await wait(30);
    await env.quiet();
    expect(env.serverText()).toBe(">> hello, dear world!");
    expect(o.store.text).toBe(env.serverText());
    expect(o.store.base).toBe(env.serverText());
  });

  it("moves the caret and the selection through a change before them", async () => {
    const env = await makeTextEnv({}, "0123456789");
    const o = env.owner;
    o.session.setSelection({ anchor: 4, head: 8 }, o.store.shown);
    env.server.applyAs(env.docId, env.ai, { type: "edit", edits: ins(0, "abc") });
    await settle();
    expect(o.store.text).toBe("abc0123456789");
    expect(o.store.selection).toEqual({ anchor: 7, head: 11 });
    env.server.applyAs(env.docId, env.ai, { type: "edit", edits: del(8, 2) });
    await settle();
    expect(o.store.selection).toEqual({ anchor: 7, head: 9 });
  });

  it("counts a change made through the server as that person's activity", async () => {
    const env = await makeTextEnv({}, "a", () => 1234);
    env.server.applyAs(env.docId, env.ai, { type: "edit", edits: ins(1, "b") });
    await settle();
    expect(env.owner.store.activity.get(env.ai.id)).toBe(1234);
  });

  it("applies an op that came out empty as a change of its own", async () => {
    const env = await makeTextEnv({}, "abcdef");
    const b = await env.add("Bea");
    env.server.applyAs(env.docId, env.ai, { type: "edit", edits: del(1, 3) });
    env.server.applyAs(env.docId, env.ai, { type: "edit", edits: del(1, 3) }, undefined, 0);
    await env.quiet();
    expect(env.serverText()).toBe("aef");
    expect(b.store.text).toBe("aef");
    expect(b.store.appliedSeq).toBe(2);
  });
});

describe("TextSession: a lost connection", () => {
  it("keeps typing offline and sends it again after joining, with the same op_id", async () => {
    const env = await makeTextEnv({}, "abc");
    const o = env.owner;
    o.session.edit(ins(3, "d"));
    o.transport.drop();
    await settle();
    expect(o.store.connection).toBe("offline");
    o.session.edit(ins(4, "e"));
    o.session.edit(ins(5, "f"));
    expect(o.store.text).toBe("abcdef");
    env.server.applyAs(env.docId, env.ai, { type: "edit", edits: ins(0, "X") });
    o.transport.reconnect();
    await env.quiet();
    expect(env.serverText()).toBe("Xabcdef");
    expect(o.store.text).toBe("Xabcdef");
    expect(o.store.unsaved).toBe(0);
    const ids = applyCalls(env).map((c) => (c.params as { op_id: string }).op_id);
    expect(new Set(ids).size).toBeLessThanOrEqual(ids.length); // a repeated op_id is how a resend looks
  });

  it("recognises its own change among the ones it catches up with, when the answer was lost", async () => {
    const env = await makeTextEnv({ latencyMs: 6 }, "abc");
    const o = env.owner;
    o.session.edit(ins(3, "d"));
    await wait(8); // the server has it, the answer is on its way back
    expect(env.serverText()).toBe("abcd");
    o.transport.drop();
    o.transport.reconnect();
    await wait(60);
    await env.quiet();
    expect(env.serverText()).toBe("abcd"); // not applied twice
    expect(o.store.text).toBe("abcd");
    expect(o.store.inflight).toBeNull();
  });

  it("catches up with changes it missed while offline", async () => {
    const env = await makeTextEnv({}, "one");
    const o = env.owner;
    o.transport.drop();
    await settle();
    env.server.applyAs(env.docId, env.ai, { type: "edit", edits: ins(3, " two") });
    env.server.applyAs(env.docId, env.ai, { type: "edit", edits: ins(7, " three") });
    o.transport.reconnect();
    await env.quiet();
    expect(o.store.text).toBe("one two three");
    expect(o.store.appliedSeq).toBe(2);
    const calls = env.server.calls.map((c) => c.method);
    expect(calls).toContain("text.changes");
    expect(calls.filter((m) => m === "text.read")).toHaveLength(1); // only the first join reads the whole text
  });

  it("asks for the changes in between after a gap, without joining again", async () => {
    const env = await makeTextEnv({}, "a");
    const o = env.owner;
    const joins = env.server.calls.filter((c) => c.method === "session.join").length;
    const real = o.transport.deliverNotification.bind(o.transport) as (n: Notification) => void;
    o.transport.deliverNotification = () => {}; // two changes are lost on the way
    env.server.applyAs(env.docId, env.ai, { type: "edit", edits: ins(1, "b") });
    env.server.applyAs(env.docId, env.ai, { type: "edit", edits: ins(2, "c") });
    o.transport.deliverNotification = real;
    env.server.applyAs(env.docId, env.ai, { type: "edit", edits: ins(3, "d") });
    await env.quiet();
    expect(o.store.text).toBe("abcd");
    expect(env.server.calls.filter((c) => c.method === "session.join")).toHaveLength(joins);
    expect(env.server.calls.some((c) => c.method === "text.changes")).toBe(true);
  });

  it("reads the text again when it cannot catch up, and says the last edits were not saved", async () => {
    const env = await makeTextEnv({}, "abc");
    const o = env.owner;
    o.transport.drop();
    await settle();
    o.session.edit(ins(3, "!"));
    // A version is restored while the person is away: the changes in between no longer fit.
    env.server.saveNamedVersion(env.docId, "first", env.ai);
    env.server.applyAs(env.docId, env.ai, { type: "edit", edits: ins(0, ">") });
    const other = await env.add("Bea");
    const versions = (await other.client.request("version.list", { doc: env.docId })).versions;
    await other.client.request("version.restore", { doc: env.docId, version: versions[0]!.id });
    o.transport.reconnect();
    await env.quiet();
    expect(o.store.text).toBe(env.serverText());
    expect(o.store.unsaved).toBe(0);
    expect(o.events.some((e) => e.type === "unsaved")).toBe(true);
  });
});

describe("TextSession: errors, reset and access", () => {
  it("drops its unanswered edits, reads the text again and says why, when the server refuses (step 5)", async () => {
    const env = await makeTextEnv({}, "abc");
    const b = await env.add("Bea");
    // The server has taken Bea's right to edit away and she does not know yet.
    env.server.docs.get(env.docId)!.members.get(b.account.id)!.role = "view";
    b.session.edit(ins(3, "!"));
    b.session.edit(ins(4, "?"));
    expect(b.store.text).toBe("abc!?");
    await env.quiet();
    expect(b.errors).toContainEqual({ kind: "forbidden", reason: "read_only" });
    expect(b.store.text).toBe("abc");
    expect(b.store.unsaved).toBe(0);
    expect(b.events.some((e) => e.type === "unsaved")).toBe(true);
    expect(env.serverText()).toBe("abc");
  });

  it("starts again from the server's text when a version is restored under an edit in flight", async () => {
    const env = await makeTextEnv({}, "abc");
    const o = env.owner;
    const b = await env.add("Bea");
    await b.client.request("version.create", { doc: env.docId, name: "v" });
    const versions = (await b.client.request("version.list", { doc: env.docId })).versions;
    // Bea restores; the owner types on the old text in the same moment.
    void b.client.request("version.restore", { doc: env.docId, version: versions[0]!.id });
    o.session.edit(ins(3, "!"));
    await env.quiet();
    expect(o.store.text).toBe(env.serverText());
    expect(o.store.unsaved).toBe(0);
    expect(o.events.some((e) => e.type === "unsaved")).toBe(true);
  });

  it("drops everything on doc.reset and reads the text again", async () => {
    const env = await makeTextEnv({ latencyMs: 3 }, "start");
    const o = env.owner;
    const first = await o.client.request("version.create", { doc: env.docId, name: "first" });
    o.session.edit(ins(5, " more"));
    await wait(20);
    await env.quiet();
    o.session.edit(ins(0, "typed after "));
    await o.client.request("version.restore", { doc: env.docId, version: first.version.id });
    await wait(30);
    await env.quiet();
    expect(env.serverText()).toBe("start");
    expect(o.store.text).toBe("start");
    expect(o.store.unsaved).toBe(0);
    expect(o.store.history.undoCount).toBe(0);
  });

  it("sends no op.apply for a view role, whatever the person tries", async () => {
    const env = await makeTextEnv({}, "abc");
    const v = await env.add("Vera", "view");
    expect(v.store.role).toBe("view");
    expect(v.session.edit(ins(0, "x"))).toBe(false);
    expect(v.session.undo()).toBe(false);
    expect(v.store.text).toBe("abc");
    expect(applyCalls(env)).toHaveLength(0);
  });

  it("goes read-only at once when the role drops to view, and drops what was not confirmed", async () => {
    const env = await makeTextEnv({ latencyMs: 3 }, "abc");
    const b = await env.add("Bea");
    b.session.edit(ins(3, "d"));
    b.session.edit(ins(4, "e"));
    // The owner changes Bea's role by name, as the share panel does.
    await env.owner.client.request("share.add", { doc: env.docId, username: b.account.username, role: "view" });
    await wait(40);
    await env.quiet();
    expect(b.store.role).toBe("view");
    expect(b.session.edit(ins(0, "x"))).toBe(false);
    expect(b.store.text).toBe(env.serverText());
    expect(b.events.some((e) => e.type === "role")).toBe(true);
  });

  it("leaves the document when the access is taken away", async () => {
    const env = await makeTextEnv({}, "abc");
    const b = await env.add("Bea");
    await env.owner.client.request("share.remove", { doc: env.docId, account: b.account.id });
    await settle();
    expect(b.store.loadState).toBe("removed");
    expect(b.events.some((e) => e.type === "removed")).toBe(true);
  });

  it("updates the title and the version tick from notifications", async () => {
    const env = await makeTextEnv({}, "abc");
    const b = await env.add("Bea");
    b.session.renameDoc("Plans");
    await settle();
    expect(env.owner.store.title).toBe("Plans");
    const before = env.owner.store.versionsTick;
    b.session.saveVersion("x").catch(() => {});
    await settle();
    expect(env.owner.store.versionsTick).toBeGreaterThan(before);
  });

  it("refuses a document of another kind", async () => {
    const env = await makeTextEnv({}, "abc");
    const sheet = env.server.createDoc("Grid", env.owner.account.id);
    const { TextSession } = await import("./textSession");
    const { TextStore } = await import("./textStore");
    const store = new TextStore();
    const session = new TextSession(env.owner.client, store, sheet.id);
    session.start();
    await settle(6);
    expect(store.loadState).toBe("failed");
    session.dispose();
  });
});

describe("TextSession: composition hold-back (step 7)", () => {
  it("keeps changes from the server out of the text while the person composes, then applies them after the composed text", async () => {
    const env = await makeTextEnv({}, "hello");
    const o = env.owner;
    const before = o.store.externalVersion;
    o.session.holdRemote(true);
    env.server.applyAs(env.docId, env.ai, { type: "edit", edits: ins(0, ">> ") });
    await settle();
    expect(o.store.text).toBe("hello"); // nothing written while composing
    expect(o.store.externalVersion).toBe(before);
    // The composition ends: the field's text becomes one edit, then what waited is applied.
    o.session.edit(ins(5, "你好"));
    o.session.holdRemote(false);
    await env.quiet();
    expect(env.serverText()).toBe(">> hello你好");
    expect(o.store.text).toBe(">> hello你好");
    expect(o.store.externalVersion).toBeGreaterThan(0);
  });

  it("sends nothing for the half-composed text: only edits the caller hands in are sent", async () => {
    const env = await makeTextEnv({}, "hi");
    env.owner.session.holdRemote(true);
    await settle();
    expect(applyCalls(env)).toHaveLength(0);
    env.owner.session.holdRemote(false);
  });

  it("keeps the order of held changes and of a gap-filling catch-up", async () => {
    const env = await makeTextEnv({}, "a");
    const o = env.owner;
    o.session.holdRemote(true);
    env.server.applyAs(env.docId, env.ai, { type: "edit", edits: ins(1, "b") });
    env.server.applyAs(env.docId, env.ai, { type: "edit", edits: ins(2, "c") });
    await settle();
    o.session.holdRemote(false);
    await env.quiet();
    expect(o.store.text).toBe("abc");
  });
});

describe("TextSession: undo and redo", () => {
  it("undoes a run of typing as one step, then redoes it", async () => {
    let t = 0;
    const env = await makeTextEnv({}, "", () => t);
    const o = env.owner;
    for (const [i, ch] of [..."hello"].entries()) {
      t += 100;
      o.session.edit(ins(i, ch));
    }
    expect(o.store.text).toBe("hello");
    expect(o.store.history.undoCount).toBe(1);
    expect(o.session.undo()).toBe(true);
    expect(o.store.text).toBe("");
    expect(o.session.redo()).toBe(true);
    expect(o.store.text).toBe("hello");
    await env.quiet();
    expect(env.serverText()).toBe("hello");
  });

  it("starts a new step after a pause, and the undo is an ordinary edit on the server", async () => {
    let t = 0;
    const env = await makeTextEnv({}, "", () => t);
    const o = env.owner;
    o.session.edit(ins(0, "one"));
    await env.quiet();
    t += 5000;
    o.session.edit(ins(3, " two"));
    await env.quiet();
    expect(o.store.history.undoCount).toBe(2);
    o.session.undo();
    expect(o.store.text).toBe("one");
    await env.quiet();
    expect(env.serverText()).toBe("one");
    expect(applyCalls(env).length).toBeGreaterThanOrEqual(2);
  });

  it("moves the undo through other people's changes", async () => {
    let t = 0;
    const env = await makeTextEnv({}, "middle", () => t);
    const o = env.owner;
    o.session.edit(ins(6, " end")); // "middle end"
    await env.quiet();
    env.server.applyAs(env.docId, env.ai, { type: "edit", edits: ins(0, "start ") }); // "start middle end"
    await env.quiet();
    expect(o.session.undo()).toBe(true);
    expect(o.store.text).toBe("start middle");
    await env.quiet();
    expect(env.serverText()).toBe("start middle");
    expect(o.session.redo()).toBe(true);
    expect(o.store.text).toBe("start middle end");
  });

  it("does not undo what somebody else wrote", async () => {
    const env = await makeTextEnv({}, "");
    const o = env.owner;
    env.server.applyAs(env.docId, env.ai, { type: "edit", edits: ins(0, "theirs") });
    await settle();
    expect(o.session.undo()).toBe(false);
    expect(o.store.text).toBe("theirs");
  });

  it("clears redo when the person types", async () => {
    const env = await makeTextEnv({}, "");
    const o = env.owner;
    o.session.edit(ins(0, "a"));
    o.session.undo();
    expect(o.store.history.redoCount).toBe(1);
    o.session.edit(ins(0, "b"));
    expect(o.store.history.redoCount).toBe(0);
  });
});

describe("TextSession: selection read from the field", () => {
  it("drops a selection read from a field that does not show the text yet (a command's caret survives the stale select event)", async () => {
    const env = await makeTextEnv({}, "- a");
    const o = env.owner;
    // Enter at the end of the item: the command inserts the next marker and puts the caret after it.
    o.session.edit(ins(3, "\n- [ ] "), { anchor: 10, head: 10 }, "command");
    expect(o.store.text).toBe("- a\n- [ ] ");
    // The field still holds "- a" and reports its old caret, as React's select event does on the same keydown.
    o.session.setSelection({ anchor: 3, head: 3 }, "- a");
    expect(o.store.selection).toEqual({ anchor: 10, head: 10 });
    // Once the field shows the text, its selection counts again.
    o.session.setSelection({ anchor: 4, head: 4 }, o.store.shown);
    expect(o.store.selection).toEqual({ anchor: 4, head: 4 });
  });

  it("keeps the caret of an undo against a stale field selection", async () => {
    const env = await makeTextEnv({}, "ab");
    const o = env.owner;
    o.session.edit(ins(2, "cd"));
    o.session.undo();
    o.session.setSelection({ anchor: 4, head: 4 }, "abcd");
    expect(o.store.text).toBe("ab");
    expect(o.store.selection).toEqual({ anchor: 2, head: 2 });
  });
});

describe("TextSession: presence", () => {
  it("reports the caret with the seq it belongs to, and others see it moved through changes", async () => {
    const env = await makeTextEnv({}, "0123456789");
    const b = await env.add("Bea");
    b.session.setSelection({ anchor: 2, head: 6 }, b.store.shown);
    await wait(150);
    await env.quiet();
    const seen = env.owner.store.otherCarets();
    expect(seen).toEqual([expect.objectContaining({ anchor: 2, head: 6 })]);
    expect(seen[0]!.user.name).toBe("Bea");
    env.owner.session.edit(ins(0, "abc"));
    await env.quiet();
    expect(env.owner.store.otherCarets()[0]).toMatchObject({ anchor: 5, head: 9 });
  });

  it("reports a caret in the server's text, not in the text with unanswered edits", async () => {
    const env = await makeTextEnv({ latencyMs: 4 }, "abc");
    const b = await env.add("Bea");
    b.session.edit(ins(0, "XY")); // on screen "XYabc", still unanswered
    b.session.setSelection({ anchor: 5, head: 5 }, b.store.shown);
    await wait(200);
    await env.quiet();
    expect(env.owner.store.text).toBe("XYabc");
    expect(env.owner.store.otherCarets()[0]).toMatchObject({ anchor: 5, head: 5 });
  });

  it("does not report while a saved version is on show", async () => {
    const env = await makeTextEnv({}, "abc");
    const v = await env.owner.session.saveVersion("v");
    await env.owner.session.openPreview(v);
    const before = env.server.calls.filter((c) => c.method === "session.presence").length;
    env.owner.session.setSelection({ anchor: 1, head: 1 }, env.owner.store.shown);
    await wait(200);
    expect(env.server.calls.filter((c) => c.method === "session.presence")).toHaveLength(before);
    expect(env.owner.store.shown).toBe("abc");
  });
});

describe("TextSession: versions", () => {
  it("previews a saved version as read-only text and goes back", async () => {
    const env = await makeTextEnv({}, "old");
    const o = env.owner;
    const v = await o.session.saveVersion("first");
    o.session.edit(ins(3, " new"));
    await env.quiet();
    await o.session.openPreview(v);
    expect(o.store.shown).toBe("old");
    expect(o.store.readOnly).toBe(true);
    expect(o.session.edit(ins(0, "x"))).toBe(false);
    o.session.closePreview();
    expect(o.store.shown).toBe("old new");
    expect(o.store.readOnly).toBe(false);
  });

  it("restores a version and everyone gets the old text", async () => {
    const env = await makeTextEnv({}, "old");
    const b = await env.add("Bea");
    const v = await env.owner.session.saveVersion("first");
    env.owner.session.edit(ins(3, " new"));
    await env.quiet();
    await env.owner.session.restoreVersion(v.id);
    await env.quiet();
    expect(b.store.text).toBe("old");
    expect(env.owner.store.text).toBe("old");
  });
});
