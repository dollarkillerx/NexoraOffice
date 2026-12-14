import { describe, expect, it } from "vitest";
import { docPath, linkOrigin, parseRoute, shareLinkUrl } from "./router";

describe("parseRoute", () => {
  it("knows the five pages", () => {
    expect(parseRoute("/")).toEqual({ page: "home" });
    expect(parseRoute("/d/wb_Zk3v9Qp1")).toEqual({ page: "doc", id: "wb_Zk3v9Qp1" });
    expect(parseRoute("/d/wb_Zk3v9Qp1/")).toEqual({ page: "doc", id: "wb_Zk3v9Qp1" });
    expect(parseRoute("/s/Zx81LmN0pXyTa4f9Qc_7bQ")).toEqual({ page: "share", secret: "Zx81LmN0pXyTa4f9Qc_7bQ" });
    expect(parseRoute("/accounts")).toEqual({ page: "accounts" });
  });

  it("still takes the older address of a document", () => {
    expect(parseRoute("/w/wb_Zk3v9Qp1")).toEqual({ page: "doc", id: "wb_Zk3v9Qp1" });
    expect(parseRoute("/w/wb_Zk3v9Qp1/")).toEqual({ page: "doc", id: "wb_Zk3v9Qp1" });
    expect(parseRoute(docPath("wb_1"))).toEqual({ page: "doc", id: "wb_1" });
  });

  it("calls anything else unknown", () => {
    for (const p of ["/s/", "/s", "/w/", "/d/", "/d/a b", "/accounts/x", "/s/a b", "/nothing"]) expect(parseRoute(p), p).toEqual({ page: "unknown" });
  });
});

describe("shareLinkUrl", () => {
  it("is the origin, /s/ and the secret", () => {
    expect(shareLinkUrl("https://office.example.org", "Zx81LmN0pXyTa4f9Qc_7bQ")).toBe("https://office.example.org/s/Zx81LmN0pXyTa4f9Qc_7bQ");
    expect(shareLinkUrl("http://localhost:5173", "abc")).toBe("http://localhost:5173/s/abc");
  });

  it("is read back by the router as the same secret", () => {
    const url = new URL(shareLinkUrl("http://127.0.0.1:8787", "Zx81LmN0pXyTa4f9Qc_7bQ"));
    expect(parseRoute(url.pathname)).toEqual({ page: "share", secret: "Zx81LmN0pXyTa4f9Qc_7bQ" });
  });
});

describe("linkOrigin", () => {
  it("prefers the server's public address and falls back to the page's origin", () => {
    expect(linkOrigin("http://192.168.1.20:8787", "http://localhost:8787")).toBe("http://192.168.1.20:8787");
    expect(linkOrigin(undefined, "http://localhost:8787")).toBe("http://localhost:8787");
    expect(shareLinkUrl(linkOrigin("http://192.168.1.20:8787", "http://localhost:8787"), "abc")).toBe("http://192.168.1.20:8787/s/abc");
  });
});
