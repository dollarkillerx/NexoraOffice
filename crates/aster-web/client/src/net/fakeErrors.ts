// The errors the fake server answers, built exactly as section 3 of
// protocol.md says: a JSON-RPC code, an English message for logs, and the
// `data.code` and `data.reason` a client reads.

import type { ErrorCode, ErrorReason } from "../protocol";
import { RpcError } from "./transport";

export const CODES: Record<ErrorCode, number> = {
  not_found: -32001, not_joined: -32002, forbidden: -32003, conflict: -32004,
  invalid_op: -32005, too_large: -32006, unauthorized: -32007, bad_file: -32008, auth_failed: -32009,
};

export function fail(code: ErrorCode, message: string, reason?: ErrorReason, extra?: { retry_after?: number }): never {
  throw new RpcError({ code: CODES[code], message, data: { code, ...(reason ? { reason } : {}), ...(extra ?? {}) } });
}
