// The fake server stands in for the real one in every other test, so its
// rules are checked here against section 4 of protocol.md: roles, sharing,
// guests, signing in and the accounts methods, with the same errors and
// reasons the real server answers.

import { describe, expect, it } from "vitest";
import type { Account } from "../protocol";
import { settle } from "../store/testEnv";
import { Client } from "./client";
import { FakeServer, type FakeBrowser } from "./fake";
import { RpcError } from "./transport";

const sleep = (ms = 5) => new Promise((r) => setTimeout(r, ms));

async function rejection(p: Promise<unknown>): Promise<RpcError> {
  const e = await p.then(() => null, (err: unknown) => err);
  expect(e).toBeInstanceOf(RpcError);
  return e as RpcError;
}

/** A server with an administrator (Lin) who owns a workbook, and a signed-in client for her. */
async function world() {
  const server = new FakeServer();
  const lin = server.auth.add({ username: "lin", displayName: "Lin", password: "lin-password-1", admin: true });
  const wb = server.createWorkbook("Sales", lin.id);
  const browser = server.signedInBrowser(lin);
  const rpc = server.rpc(browser);
  async function person(username: string, name: string) {
    const account = server.auth.add({ username, displayName: name, password: `${username}-password-1` });
    const b = server.signedInBrowser(account);
    const client = new Client(server.connect(b));
    await settle();
    return { account, browser: b, client, rpc: server.rpc(b) };
  }
  const owner = new Client(server.connect(browser));
  await settle();
  return { server, lin, wb, browser, rpc, owner, person };
}

describe("fake server: roles", () => {
  it("refuses a viewer's change with read_only, and a stranger gets not_found", async () => {
    const w = await world();
    const viewer = await w.person("yang", "Yang");
    const stranger = await w.person("zed", "Zed");
    await w.owner.request("share.add", { workbook: w.wb.id, username: "yang", role: "view" });

    const joined = await viewer.client.request("session.join", { workbook: w.wb.id });
    expect(joined.role).toBe("view");
    const sheet = joined.info.sheets[0]!.id;
    const change = { workbook: w.wb.id, op_id: "op_viewer_attempt_0001", base_seq: 0, op: { type: "set_cells" as const, sheet, cells: [{ r: 0, c: 0, input: "x" }] } };
    const refused = await rejection(viewer.client.request("op.apply", change));
    expect(refused.kind).toBe("forbidden");
    expect(refused.reason).toBe("read_only");
    for (const m of ["workbook.rename", "version.create"] as const) {
      const params = m === "workbook.rename" ? { workbook: w.wb.id, title: "x" } : { workbook: w.wb.id, name: "x" };
      expect((await rejection(viewer.client.request(m, params as never))).reason).toBe("read_only");
    }
    expect((await rejection(viewer.client.request("share.list", { workbook: w.wb.id }))).reason).toBe("owner_only");
    // Reading is fine.
    await expect(viewer.client.request("version.list", { workbook: w.wb.id })).resolves.toBeDefined();
    await expect(viewer.client.request("history.list", { workbook: w.wb.id })).resolves.toBeDefined();

    // Someone with no role cannot tell the workbook exists.
    for (const call of [
      stranger.client.request("session.join", { workbook: w.wb.id }),
      stranger.client.request("workbook.info", { workbook: w.wb.id }),
      stranger.client.request("share.list", { workbook: w.wb.id }),
      stranger.client.request("token.list", { workbook: w.wb.id }),
    ]) {
      expect((await rejection(call)).kind).toBe("not_found");
    }
    expect((await stranger.client.request("workbook.list", {})).workbooks).toEqual([]);
    expect((await viewer.client.request("workbook.list", {})).workbooks.map((x) => [x.id, x.role, x.owner])).toEqual([[w.wb.id, "view", "Lin"]]);
  });

  it("lets an editor change cells but not share, and keeps AI tokens to the maker unless the owner asks", async () => {
    const w = await world();
    const mika = await w.person("mika", "Mika");
    const ana = await w.person("ana", "Ana");
    await w.owner.request("share.add", { workbook: w.wb.id, username: "mika", role: "edit" });
    await w.owner.request("share.add", { workbook: w.wb.id, username: "ana", role: "edit" });
    await mika.client.request("session.join", { workbook: w.wb.id });
    expect((await rejection(mika.client.request("share.add", { workbook: w.wb.id, username: "ana", role: "view" }))).reason).toBe("owner_only");
    const t = await mika.client.request("token.create", { workbook: w.wb.id, name: "Claude", scope: "edit" });
    expect(t.token.by).toBe("Mika");
    expect((await ana.client.request("token.list", { workbook: w.wb.id })).tokens).toEqual([]);
    expect((await w.owner.request("token.list", { workbook: w.wb.id })).tokens.map((x) => x.by)).toEqual(["Mika"]);
    expect((await rejection(ana.client.request("token.revoke", { workbook: w.wb.id, token: t.token.id }))).kind).toBe("not_found");
  });

  it("answers account_only to a guest for tokens and workbook.create", async () => {
    const w = await world();
    const link = (await w.owner.request("share.link_create", { workbook: w.wb.id, role: "edit", guests: true })).link;
    const browser: FakeBrowser = w.server.auth.newBrowser();
    const guestRpc = w.server.rpc(browser);
    await guestRpc("auth.guest", { name: "Wang", secret: link.secret });
    const guest = new Client(w.server.connect(browser));
    await settle();
    expect((await guest.request("session.join", { workbook: w.wb.id })).role).toBe("edit");
    expect((await rejection(guest.request("token.list", { workbook: w.wb.id }))).reason).toBe("account_only");
    expect((await rejection(guest.request("workbook.create", {}))).reason).toBe("account_only");
    expect(guest.user?.guest).toBe(true);
  });
});

describe("fake server: sharing", () => {
  it("adds by exact username, answers no_such_account and is_owner, and changes an existing member's role", async () => {
    const w = await world();
    await w.person("mika", "Mika");
    const add = (username: string, role: "edit" | "view") => w.owner.request("share.add", { workbook: w.wb.id, username, role });
    expect((await rejection(add("nobody", "edit"))).reason).toBe("no_such_account");
    expect((await rejection(add("lin", "edit"))).reason).toBe("is_owner");
    expect((await add("Mika", "view")).member).toMatchObject({ username: "mika", role: "view", via_link: null });
    expect((await add("mika", "edit")).member.role).toBe("edit");
    const list = await w.owner.request("share.list", { workbook: w.wb.id });
    expect(list.owner).toEqual({ username: "lin", display_name: "Lin" });
    expect(list.members.map((m) => [m.username, m.role])).toEqual([["mika", "edit"]]);
    // A disabled account is as good as unknown.
    const mikaId = w.server.auth.byUsername("mika")!.id;
    await w.rpc("account.update", { account: mikaId, disabled: true });
    expect((await rejection(add("mika", "edit"))).reason).toBe("no_such_account");
  });

  it("tells a connection its new role at once, and takes a removed one out", async () => {
    const w = await world();
    const mika = await w.person("mika", "Mika");
    const seen: unknown[] = [];
    mika.client.onNotification((n) => n.method === "access.changed" && seen.push(n.params));
    await w.owner.request("share.add", { workbook: w.wb.id, username: "mika", role: "edit" });
    await mika.client.request("session.join", { workbook: w.wb.id });
    await w.owner.request("share.add", { workbook: w.wb.id, username: "mika", role: "view" });
    await sleep();
    expect(seen).toEqual([{ workbook: w.wb.id, role: "view" }]);
    await w.owner.request("share.remove", { workbook: w.wb.id, account: mika.account.id });
    await sleep();
    expect(seen).toEqual([{ workbook: w.wb.id, role: "view" }, { workbook: w.wb.id, role: null }]);
    // Out of the room: the server no longer sends it anything about the workbook.
    expect((await rejection(mika.client.request("session.presence", { sheet: null, selection: null, active: null, editing: false }))).kind).toBe("not_joined");
  });

  it("links: a guest's role is the link's, changes with it, and ends when the link is revoked or shut to guests", async () => {
    const w = await world();
    const { link } = await w.owner.request("share.link_create", { workbook: w.wb.id, role: "view", guests: true });
    expect(link.secret).toHaveLength(22);
    expect(await w.rpc("share.peek", { secret: link.secret })).toEqual({ role: "view", guests: true, title: "Sales" });

    const browser = w.server.auth.newBrowser();
    const guestRpc = w.server.rpc(browser);
    await guestRpc("auth.guest", { name: "Wang", secret: link.secret });
    const guest = new Client(w.server.connect(browser));
    await settle();
    const seen: unknown[] = [];
    guest.onNotification((n) => n.method === "access.changed" && seen.push(n.params.role));
    expect((await guest.request("session.join", { workbook: w.wb.id })).role).toBe("view");
    await w.owner.request("share.link_update", { workbook: w.wb.id, link: link.id, role: "edit" });
    await w.owner.request("share.link_update", { workbook: w.wb.id, link: link.id, guests: false });
    await sleep();
    expect(seen).toEqual(["edit", null]);
    // Peek hides the title once guests are shut out.
    expect(await w.rpc("share.peek", { secret: link.secret })).toEqual({ role: "edit", guests: false, title: null });
    expect((await rejection(guestRpc("auth.guest", { name: "Wang", secret: link.secret }))).reason).toBe("sign_in_required");
    expect((await rejection(w.server.rpc(w.server.auth.newBrowser())("auth.guest", { name: "Wang" }))).code).toBe(-32602);
    await w.owner.request("share.link_revoke", { workbook: w.wb.id, link: link.id });
    expect((await rejection(w.rpc("share.peek", { secret: link.secret }))).kind).toBe("not_found");
  });

  it("makes an account that opens a link a member through it, and removes them when the link goes", async () => {
    const w = await world();
    const mika = await w.person("mika", "Mika");
    const { link } = await w.owner.request("share.link_create", { workbook: w.wb.id, role: "edit", guests: false });
    const opened = await mika.rpc("share.open", { secret: link.secret });
    expect(opened.workbook).toMatchObject({ id: w.wb.id, role: "edit", owner: "Lin" });
    const members = (await w.owner.request("share.list", { workbook: w.wb.id })).members;
    expect(members.map((m) => [m.username, m.via_link])).toEqual([["mika", link.id]]);
    // The owner opening their own link changes nothing.
    await w.rpc("share.open", { secret: link.secret });
    expect((await w.owner.request("share.list", { workbook: w.wb.id })).members).toHaveLength(1);
    await w.owner.request("share.link_revoke", { workbook: w.wb.id, link: link.id });
    expect((await mika.client.request("workbook.list", {})).workbooks).toEqual([]);
  });
});

describe("fake server: signing in", () => {
  it("is in setup until the first account, which is an administrator and takes the workbooks nobody owns", async () => {
    const server = new FakeServer({ setupCode: "CODE-1" });
    const orphan = server.createWorkbook("Old");
    const rpc = server.rpc();
    expect((await rpc("auth.me", {})).setup).toEqual({ code_needed: true });
    const params = { username: "Lin", display_name: "Lin", password: "long-enough-1" };
    expect((await rejection(rpc("auth.setup", { ...params, code: "nope" }))).reason).toBe("bad_setup_code");
    expect((await rejection(rpc("auth.setup", { ...params, username: "x", code: "CODE-1" }))).reason).toBe("bad_username");
    expect((await rejection(rpc("auth.setup", { ...params, password: "short", code: "CODE-1" }))).reason).toBe("bad_password");
    const { account } = await rpc("auth.setup", { ...params, code: "CODE-1" });
    expect(account).toMatchObject({ username: "lin", admin: true });
    expect(orphan.ownerId).toBe(account.id);
    const me = await rpc("auth.me", {});
    expect(me.account?.id).toBe(account.id);
    expect(me.setup).toBeNull();
    expect((await rejection(rpc("auth.setup", { ...params, code: "CODE-1" }))).reason).toBe("setup_done");
  });

  it("asks for no code on a loopback-only server", async () => {
    const server = new FakeServer();
    expect((await server.rpc()("auth.me", {})).setup).toEqual({ code_needed: false });
  });

  it("answers the same to an unknown username and a wrong password, locks out after six failures, and says how long", async () => {
    let now = 1_000_000;
    const server = new FakeServer({ now: () => now });
    server.auth.add({ username: "mika", displayName: "Mika", password: "right-password-1" });
    const rpc = server.rpc();
    expect((await rejection(rpc("auth.login", { username: "ghost", password: "whatever-1" }))).reason).toBe("bad_credentials");
    for (let i = 0; i < 6; i++) expect((await rejection(rpc("auth.login", { username: "mika", password: "wrong-password" }))).reason).toBe("bad_credentials");
    // Even the right password is refused now, and the error carries the wait.
    const locked = await rejection(rpc("auth.login", { username: "mika", password: "right-password-1" }));
    expect(locked.reason).toBe("too_many_attempts");
    expect(locked.retryAfter).toBeGreaterThan(0);
    expect(locked.retryAfter).toBeLessThanOrEqual(600);
    now += 10 * 60_000 + 1;
    expect((await rpc("auth.login", { username: "Mika", password: "right-password-1" })).account.username).toBe("mika");
  });

  it("says disabled only to someone who knows the password", async () => {
    const w = await world();
    const mika = await w.person("mika", "Mika");
    await w.rpc("account.update", { account: mika.account.id, disabled: true });
    const rpc = w.server.rpc(w.server.auth.newBrowser());
    expect((await rejection(rpc("auth.login", { username: "mika", password: "mika-password-1" }))).reason).toBe("disabled");
    expect((await rejection(rpc("auth.login", { username: "mika", password: "wrong-password" }))).reason).toBe("bad_credentials");
  });

  it("ends the session on logout, so the open socket gets unauthorized and is dropped", async () => {
    const w = await world();
    const mika = await w.person("mika", "Mika");
    await mika.rpc("auth.logout", {});
    await settle();
    expect(mika.client.status).toBe("offline");
    expect((await w.server.rpc(mika.browser)("auth.me", {})).account).toBeNull();
  });

  it("forces a password change before anything else, and clears it when it is changed", async () => {
    const w = await world();
    const { account } = await w.rpc("account.create", { username: "ana", display_name: "Ana", password: "temporary-pass-1" });
    expect(account.must_change_password).toBe(true);
    const rpc = w.server.rpc(w.server.auth.newBrowser());
    await rpc("auth.login", { username: "ana", password: "temporary-pass-1" });
    expect((await rpc("auth.me", {})).account?.must_change_password).toBe(true);
    expect((await rejection(rpc("share.open", { secret: "abc" }))).reason).toBe("password_change_required");
    expect((await rejection(rpc("auth.update_profile", { display_name: "Ana B" }))).reason).toBe("password_change_required");
    expect((await rejection(rpc("auth.change_password", { old_password: "temporary-pass-1", new_password: "short" }))).reason).toBe("bad_password");
    expect((await rejection(rpc("auth.change_password", { old_password: "not-the-one", new_password: "a-new-password-1" }))).reason).toBe("bad_credentials");
    await rpc("auth.change_password", { old_password: "temporary-pass-1", new_password: "a-new-password-1" });
    expect((await rpc("auth.me", {})).account?.must_change_password).toBe(false);
    expect((await rpc("auth.update_profile", { display_name: "Ana B" })).account.display_name).toBe("Ana B");
  });
});

describe("fake server: accounts", () => {
  it("is for administrators only", async () => {
    const w = await world();
    const mika = await w.person("mika", "Mika");
    for (const call of [mika.rpc("account.list", {}), mika.rpc("account.create", { username: "zed", display_name: "Zed", password: "long-enough-1" })]) {
      expect((await rejection(call)).reason).toBe("admin_only");
    }
  });

  it("creates, validates, updates and resets", async () => {
    const w = await world();
    const create = (over: object = {}) => w.rpc("account.create", { username: "mika", display_name: "Mika", password: "long-enough-1", ...over });
    expect((await rejection(create({ username: "no spaces" }))).reason).toBe("bad_username");
    expect((await rejection(create({ password: "short" }))).reason).toBe("bad_password");
    expect((await rejection(create({ display_name: "  " }))).reason).toBe("bad_name");
    const { account } = await create({ username: "Mika" });
    expect(account).toMatchObject({ username: "mika", admin: false, disabled: false, must_change_password: true });
    expect((await rejection(create())).reason).toBe("username_taken");
    expect((await w.rpc("account.update", { account: account.id, display_name: "Mika K.", admin: true })).account).toMatchObject({ display_name: "Mika K.", admin: true });
    await w.rpc("account.set_password", { account: account.id, password: "another-pass-1" });
    expect((await w.rpc("account.list", {})).accounts.map((a: Account) => a.username)).toEqual(["lin", "mika"]);
    const rpc = w.server.rpc(w.server.auth.newBrowser());
    expect((await rpc("auth.login", { username: "mika", password: "another-pass-1" })).account.must_change_password).toBe(true);
  });

  it("refuses an administrator's change of their own rights or password with own_account", async () => {
    const w = await world();
    for (const call of [
      w.rpc("account.update", { account: w.lin.id, admin: false }),
      w.rpc("account.update", { account: w.lin.id, disabled: true }),
      w.rpc("account.set_password", { account: w.lin.id, password: "long-enough-1" }),
    ]) {
      const e = await rejection(call);
      expect(e.kind).toBe("invalid_op");
      expect(e.reason).toBe("own_account");
    }
    // Renaming oneself is fine.
    expect((await w.rpc("account.update", { account: w.lin.id, display_name: "Lin L." })).account.display_name).toBe("Lin L.");
  });

  it("disabling signs the person out at once", async () => {
    const w = await world();
    const mika = await w.person("mika", "Mika");
    await w.rpc("account.update", { account: mika.account.id, disabled: true });
    await settle();
    expect(mika.client.status).toBe("offline");
    expect((await w.server.rpc(mika.browser)("auth.me", {})).account).toBeNull();
  });
});

describe("fake server: the two carriers", () => {
  it("answers method not found to auth and account calls on the WebSocket, and not_joined to session calls over HTTP", async () => {
    const w = await world();
    const bad = await rejection(w.owner.request("auth.me" as never, {} as never));
    expect(bad.code).toBe(-32601);
    expect(await rejection(w.rpc("session.leave" as never, {} as never))).toMatchObject({ kind: "not_joined" });
  });

  it("answers unauthorized to a socket opened without a session, and tells the client", async () => {
    const server = new FakeServer();
    const client = new Client(server.connect());
    let ended = 0;
    client.onUnauthorized(() => (ended += 1));
    await settle();
    expect(ended).toBe(1);
    expect(client.status).toBe("offline");
  });
});
