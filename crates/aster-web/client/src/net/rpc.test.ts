import { describe, expect, it, vi } from "vitest";
import { createHttpRpc } from "./rpc";
import { OfflineError, RpcError } from "./transport";

function answer(body: unknown, status = 200): typeof fetch {
  return vi.fn(async () => new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } })) as unknown as typeof fetch;
}

describe("createHttpRpc", () => {
  it("posts a JSON-RPC call to /rpc with the cookie going along by itself, and returns the result", async () => {
    const fetchFn = answer({ jsonrpc: "2.0", id: 1, result: { guest: { name: "Wang" } } });
    const rpc = createHttpRpc({ fetchFn });
    await expect(rpc("auth.guest", { name: "Wang", secret: "abc" })).resolves.toEqual({ guest: { name: "Wang" } });
    const [url, init] = (fetchFn as unknown as { mock: { calls: [string, RequestInit][] } }).mock.calls[0]!;
    expect(url).toBe("/rpc");
    expect(init.method).toBe("POST");
    expect(init.credentials).toBe("same-origin");
    expect((init.headers as Record<string, string>)["Content-Type"]).toBe("application/json");
    // The client never sets a Cookie or Authorization header: the browser owns the session.
    expect(Object.keys(init.headers as object).map((h) => h.toLowerCase())).toEqual(["content-type"]);
    expect(JSON.parse(init.body as string)).toMatchObject({ jsonrpc: "2.0", method: "auth.guest", params: { name: "Wang", secret: "abc" } });
  });

  it("throws the server's error with its code, reason and wait", async () => {
    const rpc = createHttpRpc({
      fetchFn: answer({ jsonrpc: "2.0", id: 1, error: { code: -32009, message: "too many attempts", data: { code: "auth_failed", reason: "too_many_attempts", retry_after: 412 } } }),
    });
    const err = await rpc("auth.login", { username: "mika", password: "x" }).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(RpcError);
    expect((err as RpcError).kind).toBe("auth_failed");
    expect((err as RpcError).reason).toBe("too_many_attempts");
    expect((err as RpcError).retryAfter).toBe(412);
  });

  it("reads the error body of a refusal that is not JSON-RPC (a bad Origin: HTTP 403)", async () => {
    const rpc = createHttpRpc({ fetchFn: answer({ error: { code: -32003, message: "bad origin", data: { code: "forbidden" } } }, 403) });
    await expect(rpc("auth.me", {})).rejects.toMatchObject({ kind: "forbidden" });
  });

  it("calls onUnauthorized when a call that needs a session says so, and for no other", async () => {
    const unauthorized = { jsonrpc: "2.0", id: 1, error: { code: -32007, message: "sign in first", data: { code: "unauthorized" } } };
    const onUnauthorized = vi.fn();
    const rpc = createHttpRpc({ fetchFn: answer(unauthorized), onUnauthorized });
    await expect(rpc("account.list", {})).rejects.toMatchObject({ kind: "unauthorized" });
    await expect(rpc("share.open", { secret: "abc" })).rejects.toMatchObject({ kind: "unauthorized" });
    await expect(rpc("auth.update_profile", { display_name: "x" })).rejects.toBeInstanceOf(RpcError);
    expect(onUnauthorized).toHaveBeenCalledTimes(3);
    // These work without a session; their answer does not mean one ended.
    for (const m of ["auth.me", "auth.login", "auth.guest", "share.peek"] as const) {
      await rpc(m, {} as never).catch(() => {});
    }
    expect(onUnauthorized).toHaveBeenCalledTimes(3);
  });

  it("is offline when there is no network, and an error when the answer is not an answer", async () => {
    const down = createHttpRpc({ fetchFn: (async () => { throw new TypeError("network"); }) as typeof fetch });
    await expect(down("auth.me", {})).rejects.toBeInstanceOf(OfflineError);
    const html = createHttpRpc({ fetchFn: (async () => new Response("<html>", { status: 502 })) as typeof fetch });
    await expect(html("auth.me", {})).rejects.toBeInstanceOf(RpcError);
  });

  it("puts nothing it was given into a log or an error message", async () => {
    const log = vi.spyOn(console, "log").mockImplementation(() => {});
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    try {
      const rpc = createHttpRpc({ fetchFn: answer({ jsonrpc: "2.0", id: 1, error: { code: -32009, message: "wrong username or password", data: { code: "auth_failed", reason: "bad_credentials" } } }) });
      const err = await rpc("auth.login", { username: "mika", password: "hunter2-hunter2" }).then(() => new Error("no error"), (e: unknown) => e as Error);
      expect(err.message).not.toContain("hunter2");
      for (const spy of [log, warn, error]) expect(spy).not.toHaveBeenCalled();
    } finally {
      log.mockRestore();
      warn.mockRestore();
      error.mockRestore();
    }
  });
});
