// Turning what the server said into a sentence in the person's language,
// chosen by `data.code` and `data.reason` as the protocol asks.

import type { Key, TFunction } from "../i18n";
import { OfflineError, RpcError } from "../net/transport";
import type { AppError } from "../store/session";

export function errorText(t: TFunction, e: AppError): string {
  if (e.reason === "too_many_attempts") {
    // The server says in seconds; the person reads minutes.
    return t("err.reason.too_many_attempts", { minutes: Math.max(1, Math.ceil((e.retryAfter ?? 60) / 60)) });
  }
  if (e.reason) {
    const key = `err.reason.${e.reason}` as Key;
    return t(key);
  }
  const key = `err.${e.kind}` as Key;
  return t(key);
}

/** Anything a call can throw, as the `AppError` the interface knows how to say. */
export function toAppError(e: unknown): AppError {
  if (e instanceof RpcError) {
    return {
      kind: e.kind ?? "unknown",
      ...(e.reason ? { reason: e.reason } : {}),
      ...(e.retryAfter !== undefined ? { retryAfter: e.retryAfter } : {}),
    };
  }
  if (e instanceof OfflineError) return { kind: "offline" };
  return { kind: "unknown" };
}
