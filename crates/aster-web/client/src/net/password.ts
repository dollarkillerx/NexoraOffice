// The "generate" button of the accounts page: a password an administrator can
// read out or paste into a message. It comes only from the browser's secure
// random source, and it is shown to the administrator once, never stored.

/** Letters and digits without the pairs people misread (0 O, 1 l I), so it survives being read aloud. */
export const PASSWORD_ALPHABET = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";

export const GENERATED_PASSWORD_LENGTH = 16;

export type RandomBytes = (bytes: Uint8Array<ArrayBuffer>) => void;

/**
 * `length` characters chosen uniformly from the alphabet. A byte that falls
 * past the largest multiple of the alphabet size is thrown away, so no
 * character is likelier than another.
 */
export function generatePassword(length = GENERATED_PASSWORD_LENGTH, random: RandomBytes = (b) => {
    crypto.getRandomValues(b);
  }): string {
  const size = PASSWORD_ALPHABET.length;
  const limit = 256 - (256 % size);
  let out = "";
  const buffer = new Uint8Array(length * 2);
  while (out.length < length) {
    random(buffer);
    for (const b of buffer) {
      if (b >= limit) continue;
      out += PASSWORD_ALPHABET[b % size];
      if (out.length === length) break;
    }
  }
  return out;
}
