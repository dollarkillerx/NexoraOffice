import { describe, expect, it } from "vitest";
import { cellKey } from "./data";
import { addPerson, makeEnv, settle, shareWith, textAt } from "./testEnv";

describe("joining", () => {
  it("joins, takes the workbook info and becomes ready", async () => {
    const env = await makeEnv();
    expect(env.store.loadState).toBe("ready");
    expect(env.store.connection).toBe("online");
    expect(env.store.title).toBe("Test");
    expect(env.store.activeSheet).toBe(env.sheetId);
    expect(env.store.users.length).toBe(1);
  });

  it("says not found for a workbook that does not exist", async () => {
    const env = await makeEnv();
    const { Session } = await import("./session");
    const { DocStore } = await import("./doc");
    const store = new DocStore();
    const s = new Session(env.client, store, "wb_nope");
    s.start();
    await settle();
    expect(store.loadState).toBe("not_found");
  });
});

describe("reading cells", () => {
  it("fetches a window once and never again while it is valid", async () => {
    const env = await makeEnv();
    env.otherApply({ type: "set_cells", sheet: env.sheetId, cells: [{ r: 1, c: 1, input: "hello" }] });
    await settle();
    const range = { r0: 0, c0: 0, r1: 40, c1: 10 };
    env.session.ensure(env.sheetId, range);
    await settle();
    const reads = () => env.server.calls.filter((c) => c.method === "sheet.cells").length;
    expect(reads()).toBe(1);
    expect(textAt(env, 1, 1)).toBe("hello");
    env.session.ensure(env.sheetId, range);
    env.session.ensure(env.sheetId, { r0: 5, c0: 2, r1: 30, c1: 8 });
    await settle();
    expect(reads()).toBe(1);
    expect(env.store.data!.isLoaded(env.sheetId, 5, 5)).toBe(true);
    expect(env.store.data!.isLoaded(env.sheetId, 500, 5)).toBe(false);
  });

  it("does not ask twice for a block that is still on its way", async () => {
    const env = await makeEnv();
    const range = { r0: 0, c0: 0, r1: 10, c1: 10 };
    env.session.ensure(env.sheetId, range);
    env.session.ensure(env.sheetId, range);
    await settle();
    expect(env.server.calls.filter((c) => c.method === "sheet.cells").length).toBe(1);
  });

  it("asks again for the rest when the server answers a smaller range", async () => {
    const env = await makeEnv();
    const big = env.server.workbooks.get(env.wbId)!.sheets[0]!;
    big.base = { rows: 1000, cols: 600, input: (r, c) => `${r},${c}` };
    // A block is 64 x 32 cells; make the server answer 20 rows at a time by asking from a 600-wide sheet.
    env.session.ensure(env.sheetId, { r0: 0, c0: 0, r1: 63, c1: 31 });
    await settle(5);
    expect(textAt(env, 63, 31)).toBe("63,31");
  });
});

describe("local edits", () => {
  it("shows an edit at once, then confirms it", async () => {
    const env = await makeEnv();
    env.session.setCells([{ r: 0, c: 0, input: "42" }]);
    // Before any answer: shown, and marked pending.
    const r = env.store.resolve(env.sheetId, 0, 0);
    expect(r.view?.t).toBe("42");
    expect(r.view?.k).toBe("number");
    expect(r.pending).toBe(true);
    expect(env.store.pending.length).toBe(1);
    await settle();
    expect(env.store.pending.length).toBe(0);
    const after = env.store.resolve(env.sheetId, 0, 0);
    expect(after.pending).toBe(false);
    expect(after.view?.t).toBe("42");
    expect(env.store.live!.seq).toBe(1);
  });

  it("confirms the same way when the answer comes before the notification", async () => {
    const env = await makeEnv({ notifyBeforeReply: false });
    env.session.setCells([{ r: 0, c: 0, input: "x" }]);
    await settle();
    expect(env.store.pending.length).toBe(0);
    expect(textAt(env, 0, 0)).toBe("x");
    expect(env.store.live!.seq).toBe(1);
  });

  it("rolls an edit back when the server refuses it", async () => {
    const env = await makeEnv();
    env.session.setCells([{ r: 0, c: 0, input: "keep" }]);
    await settle();
    env.session.apply({ type: "rename_sheet", sheet: env.sheetId, name: "bad/name" });
    env.session.setCells([{ r: 0, c: 0, input: "=WEBSERVICE(\"x\")" }]);
    expect(textAt(env, 0, 0)).toContain("WEBSERVICE");
    await settle();
    expect(textAt(env, 0, 0)).toBe("keep");
    expect(env.store.pending.length).toBe(0);
    expect(env.errors.map((e) => e.reason)).toEqual(["bad_sheet_name", "formula_reaches_outside"]);
  });

  it("keeps the local edit on top while someone else changes the same cell, then the later one wins", async () => {
    const env = await makeEnv({ latencyMs: 5 });
    env.session.setCells([{ r: 0, c: 0, input: "mine" }]);
    // The other person's change gets in first at the server.
    env.otherApply({ type: "set_cells", sheet: env.sheetId, cells: [{ r: 0, c: 0, input: "theirs" }] });
    await new Promise((r) => setTimeout(r, 7));
    // Their notification (5 ms) has arrived; ours (10 ms) has not, and is still shown.
    expect(env.store.data!.cell(env.sheetId, 0, 0)?.t).toBe("theirs");
    expect(textAt(env, 0, 0)).toBe("mine");
    await new Promise((r) => setTimeout(r, 40));
    expect(env.store.pending.length).toBe(0);
    expect(textAt(env, 0, 0)).toBe("mine");
    expect(env.server.workbooks.get(env.wbId)!.seq).toBe(2);
  });

  it("flashes changes from other people only", async () => {
    const env = await makeEnv();
    env.session.setCells([{ r: 0, c: 0, input: "a" }]);
    await settle();
    expect(env.store.flashes.length).toBe(0);
    env.otherApply({ type: "set_cells", sheet: env.sheetId, cells: [{ r: 1, c: 0, input: "b" }, { r: 2, c: 0, input: "c" }] });
    await settle();
    expect(env.store.flashes.map((f) => [f.r, f.c, f.color])).toEqual([[1, 0, "#1f9d8b"], [2, 0, "#1f9d8b"]]);
  });

  it("shows a pending format and a pending clear over the confirmed cell", async () => {
    const env = await makeEnv({ latencyMs: 5 });
    env.session.setCells([{ r: 0, c: 0, input: "x" }]);
    await new Promise((r) => setTimeout(r, 40));
    env.session.format({ r0: 0, c0: 0, r1: 0, c1: 0 }, { bold: true });
    expect(env.store.resolve(env.sheetId, 0, 0).style.bold).toBe(true);
    env.session.clear({ r0: 0, c0: 0, r1: 0, c1: 0 }, "contents");
    expect(env.store.resolve(env.sheetId, 0, 0).view?.t).toBeUndefined();
    expect(env.store.resolve(env.sheetId, 0, 0).style.bold).toBe(true);
    await new Promise((r) => setTimeout(r, 60));
    expect(env.store.pending.length).toBe(0);
    expect(env.store.resolve(env.sheetId, 0, 0).style.bold).toBe(true);
  });

  it("lays a pending resize over the sheet's sizes", async () => {
    const env = await makeEnv({ latencyMs: 5 });
    env.session.apply({ type: "resize", sheet: env.sheetId, axis: "col", index: 2, count: 1, size: 120 });
    expect(env.store.sheetMeta(env.sheetId)!.col_widths).toEqual([[2, 120]]);
    await new Promise((r) => setTimeout(r, 40));
    expect(env.store.sheetMeta(env.sheetId)!.col_widths).toEqual([[2, 120]]);
    expect(env.store.pending.length).toBe(0);
  });

  it("does not send changes while the workbook is read-only (a preview)", async () => {
    const env = await makeEnv();
    env.store.preview = env.store.live;
    expect(env.session.apply({ type: "add_sheet" })).toBeNull();
  });
});

describe("undo and redo", () => {
  it("undoes and redoes the person's own change and tracks what is available", async () => {
    const env = await makeEnv();
    expect(env.store.canRedo).toBe(false);
    env.session.setCells([{ r: 0, c: 0, input: "one" }]);
    await settle();
    expect(env.store.undoCount).toBe(1);
    env.session.undo();
    await settle();
    expect(textAt(env, 0, 0)).toBeUndefined();
    expect(env.store.undoCount).toBe(0);
    expect(env.store.redoCount).toBe(1);
    expect(env.store.canRedo).toBe(true);
    env.session.redo();
    await settle();
    expect(textAt(env, 0, 0)).toBe("one");
    expect(env.store.redoCount).toBe(0);
  });

  it("reports nothing to undo and disables undo until the next change", async () => {
    const env = await makeEnv();
    env.session.undo();
    await settle();
    expect(env.errors.map((e) => e.reason)).toEqual(["nothing_to_undo"]);
    expect(env.store.canUndo).toBe(false);
    env.session.setCells([{ r: 0, c: 0, input: "x" }]);
    await settle();
    expect(env.store.canUndo).toBe(true);
  });

  it("answers a conflict when someone else changed the cell since", async () => {
    const env = await makeEnv();
    env.session.setCells([{ r: 0, c: 0, input: "mine" }]);
    await settle();
    env.otherApply({ type: "set_cells", sheet: env.sheetId, cells: [{ r: 0, c: 0, input: "theirs" }] });
    await settle();
    env.session.undo();
    await settle();
    expect(env.errors.map((e) => e.kind)).toEqual(["conflict"]);
    expect(textAt(env, 0, 0)).toBe("theirs");
    expect(env.store.undoCount).toBe(0);
  });
});

describe("a gap in seq", () => {
  it("joins again and reads the cells again", async () => {
    const env = await makeEnv();
    env.session.ensure(env.sheetId, { r0: 0, c0: 0, r1: 20, c1: 10 });
    await settle();
    const joins = () => env.server.calls.filter((c) => c.method === "session.join").length;
    expect(joins()).toBe(1);
    // Change 1 happens without the client hearing about it (its notification is lost): inject a later one.
    const wb = env.server.workbooks.get(env.wbId)!;
    wb.seq = 1;
    wb.sheets[0]!.cells.set(cellKey(0, 0), { input: "lost", style: 0 });
    env.otherApply({ type: "set_cells", sheet: env.sheetId, cells: [{ r: 1, c: 0, input: "seen" }] });
    await settle(6);
    expect(joins()).toBe(2);
    expect(env.store.live!.seq).toBe(2);
    expect(textAt(env, 0, 0)).toBe("lost");
    expect(textAt(env, 1, 0)).toBe("seen");
  });

  it("ignores a notification it already has", async () => {
    const env = await makeEnv();
    env.otherApply({ type: "set_cells", sheet: env.sheetId, cells: [{ r: 0, c: 0, input: "a" }] });
    await settle();
    const n = { method: "op.applied" as const, params: { workbook: env.wbId, seq: 1, op_id: "op_old_old_old_old_x", by: env.other, op: { type: "add_sheet" as const }, patch: { cells: [], styles: {} } } };
    env.server.broadcast(env.wbId, n);
    await settle();
    expect(env.store.live!.seq).toBe(1);
    expect(env.server.calls.filter((c) => c.method === "session.join").length).toBe(1);
  });
});

describe("reload and reset", () => {
  it("reads a sheet again when a patch says reload", async () => {
    const env = await makeEnv();
    env.otherApply({ type: "set_cells", sheet: env.sheetId, cells: [{ r: 2, c: 0, input: "row3" }] });
    await settle();
    env.session.ensure(env.sheetId, { r0: 0, c0: 0, r1: 20, c1: 10 });
    await settle();
    expect(textAt(env, 2, 0)).toBe("row3");
    env.otherApply({ type: "insert", sheet: env.sheetId, axis: "row", index: 0, count: 1 });
    await settle(5);
    expect(textAt(env, 3, 0)).toBe("row3");
    expect(textAt(env, 2, 0)).toBeUndefined();
    expect(env.server.calls.filter((c) => c.method === "sheet.cells").length).toBe(2);
  });

  it("drops everything on workbook.reset and reads again", async () => {
    const env = await makeEnv();
    env.session.setCells([{ r: 0, c: 0, input: "first" }]);
    await settle();
    env.session.ensure(env.sheetId, { r0: 0, c0: 0, r1: 20, c1: 10 });
    await settle();
    const created = await env.client.request("version.create", { workbook: env.wbId, name: "v1" });
    env.otherApply({ type: "set_cells", sheet: env.sheetId, cells: [{ r: 0, c: 0, input: "second" }] });
    await settle();
    expect(textAt(env, 0, 0)).toBe("second");
    await env.client.request("version.restore", { workbook: env.wbId, version: created.version.id });
    await settle(6);
    expect(textAt(env, 0, 0)).toBe("first");
    expect(env.store.live!.seq).toBe(env.server.workbooks.get(env.wbId)!.seq);
    expect(env.store.undoCount).toBe(0);
  });

  it("moves to another sheet when the one shown is deleted", async () => {
    const env = await makeEnv();
    env.otherApply({ type: "add_sheet", name: "Two" });
    await settle();
    const second = env.store.data!.info.sheets[1]!.id;
    env.store.setActiveSheet(second);
    env.otherApply({ type: "delete_sheet", sheet: second });
    await settle();
    expect(env.store.activeSheet).toBe(env.sheetId);
  });
});

describe("a lost connection", () => {
  it("shows the state, reconnects, joins again and sends the unanswered change again with its old op id", async () => {
    const env = await makeEnv({ latencyMs: 5 });
    await new Promise((r) => setTimeout(r, 30));
    env.session.setCells([{ r: 0, c: 0, input: "offline edit" }]);
    const opId = env.store.pending[0]!.opId;
    env.transport.drop();
    await new Promise((r) => setTimeout(r, 20));
    expect(env.store.connection).toBe("offline");
    // Still shown, still pending.
    expect(env.store.pending.length).toBe(1);
    expect(textAt(env, 0, 0)).toBe("offline edit");
    env.session.setCells([{ r: 1, c: 0, input: "second offline" }]);
    env.transport.reconnect();
    await new Promise((r) => setTimeout(r, 120));
    expect(env.store.connection).toBe("online");
    expect(env.store.pending.length).toBe(0);
    const sent = env.server.calls.filter((c) => c.method === "op.apply").map((c) => (c.params as { op_id: string }).op_id);
    expect(sent[0]).toBe(opId);
    expect(new Set(sent).size).toBe(2);
    const wb = env.server.workbooks.get(env.wbId)!;
    expect(wb.seq).toBe(2);
    expect(textAt(env, 0, 0)).toBe("offline edit");
    expect(textAt(env, 1, 0)).toBe("second offline");
  });

  it("applies a change only once when the answer was lost but the server had it", async () => {
    const env = await makeEnv({ latencyMs: 5 });
    await new Promise((r) => setTimeout(r, 30));
    env.session.setCells([{ r: 0, c: 0, input: "once" }]);
    // The server gets it (5 ms), the answer is lost because the connection drops before it arrives.
    await new Promise((r) => setTimeout(r, 7));
    env.transport.drop();
    await new Promise((r) => setTimeout(r, 20));
    expect(env.server.workbooks.get(env.wbId)!.seq).toBe(1);
    env.transport.reconnect();
    await new Promise((r) => setTimeout(r, 120));
    expect(env.server.workbooks.get(env.wbId)!.seq).toBe(1);
    expect(env.store.pending.length).toBe(0);
    expect(env.store.live!.seq).toBe(1);
    env.session.ensure(env.sheetId, { r0: 0, c0: 0, r1: 10, c1: 10 });
    await new Promise((r) => setTimeout(r, 40));
    expect(textAt(env, 0, 0)).toBe("once");
  });

  it("catches up on changes made while it was away", async () => {
    const env = await makeEnv();
    env.session.ensure(env.sheetId, { r0: 0, c0: 0, r1: 10, c1: 10 });
    await settle();
    env.transport.drop();
    await settle();
    env.otherApply({ type: "set_cells", sheet: env.sheetId, cells: [{ r: 3, c: 3, input: "while away" }] });
    env.transport.reconnect();
    await settle(8);
    expect(env.store.connection).toBe("online");
    expect(textAt(env, 3, 3)).toBe("while away");
    expect(env.store.live!.seq).toBe(1);
  });
});

describe("cells.updated", () => {
  it("applies recalculated results without moving seq", async () => {
    const env = await makeEnv();
    env.otherApply({ type: "set_cells", sheet: env.sheetId, cells: [{ r: 0, c: 0, input: "1" }] });
    await settle();
    env.server.broadcast(env.wbId, {
      method: "cells.updated",
      params: { workbook: env.wbId, seq: 1, patch: { cells: [{ sheet: env.sheetId, cells: [{ r: 5, c: 5, t: "9.00", k: "number" }] }], styles: {} } },
    });
    await settle();
    expect(textAt(env, 5, 5)).toBe("9.00");
    expect(env.store.live!.seq).toBe(1);
  });
});

describe("people and titles", () => {
  it("follows presence, users and renames", async () => {
    const env = await makeEnv();
    const { transport: second, client: c2, account: annAccount } = addPerson(env, "Ann");
    shareWith(env, annAccount.id, "edit");
    await settle();
    await c2.request("session.join", { workbook: env.wbId });
    await c2.request("session.presence", { sheet: env.sheetId, selection: { r0: 1, c0: 1, r1: 2, c1: 2 }, active: { r: 1, c: 1 }, editing: true });
    await settle();
    expect(env.store.users.map((u) => u.user.name).sort()).toEqual(["Ann", "Tester"]);
    expect(env.store.othersOnSheet().map((u) => [u.user.name, u.editing])).toEqual([["Ann", true]]);
    await c2.request("workbook.rename", { workbook: env.wbId, title: "Renamed" });
    await settle();
    expect(env.store.title).toBe("Renamed");
    second.close();
    await settle();
    expect(env.store.users.length).toBe(1);
  });
});

describe("version preview", () => {
  it("reads the cells of a saved version into a separate copy", async () => {
    const env = await makeEnv();
    env.session.setCells([{ r: 0, c: 0, input: "old" }]);
    await settle();
    const { version } = await env.client.request("version.create", { workbook: env.wbId, name: "v" });
    env.session.setCells([{ r: 0, c: 0, input: "new" }]);
    await settle();
    await env.session.openPreview(version);
    env.session.ensure(env.sheetId, { r0: 0, c0: 0, r1: 10, c1: 10 });
    await settle();
    expect(env.store.readOnly).toBe(true);
    expect(textAt(env, 0, 0)).toBe("old");
    env.session.closePreview();
    env.session.ensure(env.sheetId, { r0: 0, c0: 0, r1: 10, c1: 10 });
    await settle();
    expect(textAt(env, 0, 0)).toBe("new");
  });
});

describe("colours", () => {
  it("come from the room: a clashing second person gets another colour, ours included", async () => {
    const env = await makeEnv();
    // Both say hello with the same colour; the room has to tell them apart.
    env.server.setBaseColor("Tester", "#2563eb");
    const { transport: second, client: c2, account: annAccount } = addPerson(env, "Ann");
    shareWith(env, annAccount.id, "edit");
    await settle();
    env.server.setBaseColor("Ann", "#2563eb");
    expect(env.store.me?.color).toBe("#2563eb");
    await c2.request("session.join", { workbook: env.wbId });
    await settle();
    const colors = env.store.users.map((u) => u.user.color);
    expect(new Set(colors).size).toBe(2);
    const ann = env.store.users.find((u) => u.user.name === "Ann")!;
    expect(ann.user.color).not.toBe("#2563eb");
    // The one who was there first keeps theirs, and the notice from the room is what we believe.
    expect(env.store.me?.color).toBe("#2563eb");
    expect(env.client.user?.color).toBe(env.store.me?.color);

    // The second person is the one whose own idea of their colour is wrong: they learn it from the room.
    const store2 = new (await import("./doc")).DocStore();
    const { Session } = await import("./session");
    const s2 = new Session(c2, store2, env.wbId);
    s2.start();
    await settle();
    expect(store2.me?.color).toBe(ann.user.color);
    expect(c2.user?.color).toBe("#2563eb");

    // And a change they make is attributed to that room colour.
    s2.setCells([{ r: 0, c: 0, input: "x" }]);
    await settle();
    expect(env.store.flashes[0]?.color).toBe(ann.user.color);
    second.close();
  });
});

describe("roles", () => {
  /** A second person in the owner's workbook with the given role, joined, with their own store. */
  async function joined(env: Awaited<ReturnType<typeof makeEnv>>, role: "edit" | "view") {
    const person = addPerson(env, role === "view" ? "Vera" : "Eddie");
    shareWith(env, person.account.id, role);
    const { DocStore } = await import("./doc");
    const { Session } = await import("./session");
    const store = new DocStore();
    const session = new Session(person.client, store, env.wbId);
    const errors: unknown[] = [];
    const events: unknown[] = [];
    session.errors.on((e) => errors.push(e));
    session.events.on((e) => events.push(e));
    session.start();
    await settle(6);
    return { ...person, store, session, errors, events };
  }
  const changes = (env: Awaited<ReturnType<typeof makeEnv>>) =>
    env.server.calls.filter((c) => /^(op\.|workbook\.rename|version\.(create|restore))/.test(c.method)).map((c) => c.method);

  it("takes the role from session.join", async () => {
    const env = await makeEnv();
    expect(env.store.role).toBe("owner");
    expect(env.store.readOnly).toBe(false);
    const viewer = await joined(env, "view");
    expect(viewer.store.role).toBe("view");
    expect(viewer.store.viewOnly).toBe(true);
    expect(viewer.store.readOnly).toBe(true);
    expect((await joined(env, "edit")).store.readOnly).toBe(false);
  });

  it("sends nothing that changes the workbook in the role view", async () => {
    const env = await makeEnv();
    const v = await joined(env, "view");
    const before = changes(env).length;
    const { session, store } = v;
    const r = { r0: 0, c0: 0, r1: 1, c1: 1 };
    expect(session.apply({ type: "set_cells", sheet: env.sheetId, cells: [{ r: 0, c: 0, input: "x" }] })).toBeNull();
    session.setCells([{ r: 0, c: 0, input: "x" }]);
    session.format(r, { bold: true });
    session.clear(r, "all");
    session.apply({ type: "resize", sheet: env.sheetId, axis: "col", index: 0, count: 1, size: 100 });
    session.apply({ type: "add_sheet" });
    session.apply({ type: "rename_sheet", sheet: env.sheetId, name: "Other" });
    session.apply({ type: "delete_sheet", sheet: env.sheetId });
    session.undo();
    session.redo();
    store.beginEdit("typed", "cell");
    expect(store.edit).toBeNull();
    session.renameWorkbook("Renamed");
    await expect(session.saveVersion("v")).rejects.toMatchObject({ kind: "forbidden", reason: "read_only" });
    await expect(session.restoreVersion("v_1")).rejects.toMatchObject({ kind: "forbidden", reason: "read_only" });
    await settle();
    expect(changes(env).length).toBe(before);
    expect(store.pending).toEqual([]);
    expect(store.title).toBe("Test");
    expect(store.canUndo).toBe(false);
    expect(store.canRedo).toBe(false);
  });

  it("still lets a viewer select, read, switch sheets, preview versions and be seen", async () => {
    const env = await makeEnv();
    env.otherApply({ type: "set_cells", sheet: env.sheetId, cells: [{ r: 1, c: 1, input: "seen" }] });
    await env.client.request("version.create", { workbook: env.wbId, name: "first" });
    const v = await joined(env, "view");
    v.session.ensure(env.sheetId, { r0: 0, c0: 0, r1: 5, c1: 5 });
    await settle();
    expect(v.store.resolve(env.sheetId, 1, 1).view?.t).toBe("seen");
    v.store.select({ r: 2, c: 2 });
    v.session.reportPresence();
    await new Promise((r) => setTimeout(r, 160));
    expect(env.store.users.find((u) => u.user.name === "Vera")?.active).toEqual({ r: 2, c: 2 });
    const { versions } = await v.client.request("version.list", { workbook: env.wbId });
    await v.session.openPreview(versions[0]!);
    expect(v.store.previewVersion?.name).toBe("first");
    v.session.closePreview();
    await expect(v.client.request("history.list", { workbook: env.wbId })).resolves.toBeDefined();
    expect(v.errors).toEqual([]);
  });

  it("sends changes in the role edit, and names them as by the person", async () => {
    const env = await makeEnv();
    const e = await joined(env, "edit");
    e.session.setCells([{ r: 0, c: 0, input: "from edit" }]);
    await settle();
    expect(changes(env)).toContain("op.apply");
    expect(e.errors).toEqual([]);
    expect(env.store.live!.seq).toBe(1);
  });

  describe("access.changed", () => {
    it("lowered to view: takes effect at once, drops what was not confirmed yet, and says so", async () => {
      const env = await makeEnv({ latencyMs: 30 });
      const e = await joined(env, "edit");
      await new Promise((r) => setTimeout(r, 200));
      e.session.setCells([{ r: 0, c: 0, input: "pending" }]);
      expect(e.store.pending.length).toBe(1);
      e.transport.deliverNotification({ method: "access.changed", params: { workbook: env.wbId, role: "view" } });
      await new Promise((r) => setTimeout(r, 45));
      expect(e.store.role).toBe("view");
      expect(e.store.readOnly).toBe(true);
      expect(e.store.pending).toEqual([]);
      expect(e.store.resolve(env.sheetId, 0, 0).pending).toBe(false);
      expect(e.events).toEqual([{ type: "role", role: "view" }]);
      e.session.setCells([{ r: 1, c: 1, input: "after" }]);
      expect(e.store.pending).toEqual([]);
    });

    it("raised to edit: offers editing at once", async () => {
      const env = await makeEnv();
      const v = await joined(env, "view");
      await env.client.request("share.add", { workbook: env.wbId, username: v.account.username, role: "edit" });
      await settle(6);
      expect(v.store.role).toBe("edit");
      expect(v.store.readOnly).toBe(false);
      expect(v.events).toEqual([{ type: "role", role: "edit" }]);
      v.session.setCells([{ r: 0, c: 0, input: "now allowed" }]);
      await settle();
      expect(env.store.resolve(env.sheetId, 0, 0).view?.t).toBe("now allowed");
    });

    it("null: leaves the workbook, says removed, and ignores everything after", async () => {
      const env = await makeEnv();
      const e = await joined(env, "edit");
      await env.client.request("share.remove", { workbook: env.wbId, account: e.account.id });
      await settle(6);
      expect(e.store.role).toBeNull();
      expect(e.store.loadState).toBe("removed");
      expect(e.events).toEqual([{ type: "removed" }]);
      const before = changes(env).length;
      e.session.setCells([{ r: 0, c: 0, input: "gone" }]);
      env.otherApply({ type: "set_cells", sheet: env.sheetId, cells: [{ r: 3, c: 3, input: "unseen" }] });
      await settle();
      expect(changes(env).length).toBe(before); // the removed person sent nothing (the other change went in directly)
      expect(e.store.resolve(env.sheetId, 3, 3).view?.t).toBeUndefined();
    });

    it("the same role again says nothing", async () => {
      const env = await makeEnv();
      const e = await joined(env, "edit");
      e.transport.deliverNotification({ method: "access.changed", params: { workbook: env.wbId, role: "edit" } });
      await settle();
      expect(e.events).toEqual([]);
    });
  });
});

describe("a session that has ended", () => {
  it("is reported by a call on the open socket and by a call over HTTP, and the screen goes back to sign-in", async () => {
    const env = await makeEnv();
    let ended = 0;
    env.client.onUnauthorized(() => (ended += 1));
    let endedHttp = 0;
    const rpc = env.server.rpc(env.browser, () => (endedHttp += 1));
    env.server.auth.expire(env.browser);
    await expect(env.client.request("workbook.list", {})).rejects.toMatchObject({ kind: "unauthorized" });
    await expect(rpc("share.open", { secret: "abc" })).rejects.toMatchObject({ kind: "unauthorized" });
    expect([ended, endedHttp]).toEqual([1, 1]);
    // Step 0 again: nobody is signed in, so the sign-in page is next.
    const { decideScreen } = await import("../ui/screen");
    const me = await rpc("auth.me", {});
    expect(endedHttp).toBe(1); // auth.me answers without a session; it is not a sign that one ended
    expect(decideScreen({ route: { page: "editor", id: env.wbId }, me, link: { state: "unknown" }, signInWanted: false })).toEqual({ kind: "sign_in" });
  });

  it("is reported when the first hello finds no session", async () => {
    const env = await makeEnv();
    const bare = env.server.connect(env.server.auth.newBrowser());
    const { Client } = await import("../net/client");
    const c = new Client(bare);
    let ended = 0;
    c.onUnauthorized(() => (ended += 1));
    await settle();
    expect(ended).toBe(1);
  });
});
