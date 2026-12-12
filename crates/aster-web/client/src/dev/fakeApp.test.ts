import { afterEach, describe, expect, it } from "vitest";
import { FAKE_PEOPLE, FAKE_STARTS, createFakeWorld, parseFakeStart, type FakeWorld } from "./fakeApp";

const worlds: FakeWorld[] = [];
function make(start: (typeof FAKE_STARTS)[number]) {
  const w = createFakeWorld(start);
  worlds.push(w);
  return w;
}
afterEach(() => {
  for (const w of worlds.splice(0)) w.sim.stop();
});

describe("the developer page's starting states", () => {
  it("reads ?as= and falls back to the administrator", () => {
    expect(parseFakeStart("?fake=1")).toBe("admin");
    expect(parseFakeStart("?fake=1&as=viewer")).toBe("viewer");
    expect(parseFakeStart("?fake=1&as=nonsense")).toBe("admin");
    for (const s of FAKE_STARTS) expect(parseFakeStart(`?as=${s}`)).toBe(s);
  });

  it("starts each state as it says", async () => {
    const me = async (s: (typeof FAKE_STARTS)[number]) => {
      const w = make(s);
      return w.server.rpc(w.browser)("auth.me", {});
    };
    expect((await me("admin")).account).toMatchObject({ username: "lin", admin: true });
    expect(await me("setup")).toMatchObject({ account: null, guest: null, setup: { code_needed: true } });
    expect(await me("signedout")).toMatchObject({ account: null, guest: null, setup: null });
    expect((await me("viewer")).account).toMatchObject({ username: "yang", admin: false });
    expect((await me("guest")).guest).toEqual({ name: "Guest" });
    expect((await me("mustchange")).account).toMatchObject({ username: "ana", must_change_password: true });
  });

  it("lists what each person may open, with the roles", async () => {
    const roles = async (s: (typeof FAKE_STARTS)[number]) => {
      const w = make(s);
      const wbs = await new Promise<{ title: string; role: string }[]>((resolve, reject) => {
        const c = w.server.connect(w.browser);
        c.onState((st) => {
          if (st !== "open") return;
          c.request("session.hello", {}).then(() => c.request("workbook.list", {})).then((r) => resolve(r.workbooks), reject).finally(() => c.close());
        });
      });
      return wbs.map((x) => `${x.title.split(" ")[0]}:${x.role}`).sort();
    };
    expect(await roles("admin")).toEqual(["Big:owner", "Empty:owner", "Mika's:edit", "Read-only:view", "销售统计:owner"]);
    expect(await roles("viewer")).toEqual(["销售统计:view"]);
    expect(await roles("guest")).toEqual(["销售统计:view"]);
  });

  it("makes new passwords every time, and signs in with them", async () => {
    const a = make("signedout");
    const b = make("signedout");
    expect(a.passwords.admin).not.toBe(b.passwords.admin);
    expect(a.setupCode).not.toBe(b.setupCode);
    const rpc = a.server.rpc(a.browser);
    await expect(rpc("auth.login", { username: FAKE_PEOPLE.admin.username, password: "not-the-password" })).rejects.toMatchObject({ reason: "bad_credentials" });
    expect((await rpc("auth.login", { username: FAKE_PEOPLE.admin.username, password: a.passwords.admin })).account.admin).toBe(true);
  });

  it("has a link that takes guests and one that does not", async () => {
    const w = make("signedout");
    const rpc = w.server.rpc(w.browser);
    expect(await rpc("share.peek", { secret: w.links.guests })).toMatchObject({ guests: true, title: "销售统计 Sales" });
    expect(await rpc("share.peek", { secret: w.links.accountsOnly })).toMatchObject({ guests: false, title: null });
  });
});
