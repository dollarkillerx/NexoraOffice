// Turning what the server said into a sentence in the person's language,
// chosen by `data.code` and `data.reason` as the protocol asks.

import type { Key, TFunction } from "../i18n";
import type { AppError } from "../store/session";

export function errorText(t: TFunction, e: AppError): string {
  if (e.reason) {
    const key = `err.reason.${e.reason}` as Key;
    return t(key);
  }
  const key = `err.${e.kind}` as Key;
  return t(key);
}
