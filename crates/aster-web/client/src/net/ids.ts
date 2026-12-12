// Random ids: the client id kept in localStorage and the op ids of changes.

const ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-";

/** `length` characters of [A-Za-z0-9_-], from the browser's secure random source. */
export function randomId(length: number, prefix = ""): string {
  const bytes = new Uint8Array(length);
  crypto.getRandomValues(bytes);
  let s = prefix;
  for (const b of bytes) s += ALPHABET[b & 63];
  return s;
}

/** An op id: 16 to 64 characters of [A-Za-z0-9_-]. */
export function newOpId(): string {
  return randomId(20, "op_");
}

export function newClientId(): string {
  return randomId(24, "c_");
}
