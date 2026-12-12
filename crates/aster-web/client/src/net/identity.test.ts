import { describe, expect, it } from "vitest";
import { loadIdentity, saveIdentity, withName } from "./identity";

const memory = () => {
  const m = new Map<string, string>();
  return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v) };
};

describe("identity", () => {
  it("makes an id in the form the server wants and keeps it when the name changes", () => {
    const a = withName(null, "  小林  ");
    expect(a.name).toBe("小林");
    expect(a.clientId).toMatch(/^[A-Za-z0-9_-]{16,64}$/);
    expect(withName(a, "Mika").clientId).toBe(a.clientId);
  });

  it("round-trips through storage and ignores damaged values", () => {
    const s = memory();
    expect(loadIdentity(s)).toBeNull();
    const id = withName(null, "Ann");
    saveIdentity(s, id);
    expect(loadIdentity(s)).toEqual(id);
    s.setItem("aster.identity", "{not json");
    expect(loadIdentity(s)).toBeNull();
    s.setItem("aster.identity", JSON.stringify({ clientId: "short", name: "x" }));
    expect(loadIdentity(s)).toBeNull();
  });
});
