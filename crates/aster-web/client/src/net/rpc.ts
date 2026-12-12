// Calls over plain HTTP (`POST /rpc`): signing in, accounts, and the share
// link lookups that run before there is a WebSocket. The browser sends the
// session cookie by itself; this code never reads or stores it, and it never
// logs a request, so a password in `params` goes nowhere but to the server.

import type { HttpMethodName, Methods, RpcErrorBody } from "../protocol";
import { OfflineError, RpcError } from "./transport";

export type RpcCall = <M extends HttpMethodName>(method: M, params: Methods[M]["params"]) => Promise<Methods[M]["result"]>;

/** Calls that are allowed with no session, so an `unauthorized` answer to them does not mean a session ended. */
const OPEN_METHODS: ReadonlySet<string> = new Set(["auth.me", "auth.setup", "auth.login", "auth.guest", "share.peek"]);

export type HttpRpcOptions = {
  fetchFn?: typeof fetch;
  /** Called when a call that needs a session was answered `unauthorized`. */
  onUnauthorized?: () => void;
};

export function createHttpRpc({ fetchFn = (...a) => fetch(...a), onUnauthorized }: HttpRpcOptions = {}): RpcCall {
  let nextId = 1;
  return async <M extends HttpMethodName>(method: M, params: Methods[M]["params"]) => {
    let res: Response;
    try {
      res = await fetchFn("/rpc", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        credentials: "same-origin",
        body: JSON.stringify({ jsonrpc: "2.0", id: nextId++, method, params }),
      });
    } catch {
      throw new OfflineError();
    }
    type Answer = { result?: unknown; error?: RpcErrorBody };
    let body: Answer | null = null;
    try {
      body = (await res.json()) as Answer;
    } catch {
      /* not JSON: handled below */
    }
    // The refusals that are not JSON-RPC (a bad Host or Origin) carry the same `error` object.
    if (body?.error) {
      const err = new RpcError(body.error);
      if (err.kind === "unauthorized" && !OPEN_METHODS.has(method)) onUnauthorized?.();
      throw err;
    }
    if (!res.ok || !body || body.result === undefined) throw new RpcError({ code: -32603, message: `unexpected answer (${res.status})` });
    return body.result as Methods[M]["result"];
  };
}
