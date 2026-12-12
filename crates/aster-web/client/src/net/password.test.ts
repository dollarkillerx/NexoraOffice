import { describe, expect, it, vi } from "vitest";
import { GENERATED_PASSWORD_LENGTH, PASSWORD_ALPHABET, generatePassword } from "./password";

describe("generatePassword", () => {
  it("makes 16 characters from the alphabet, a different one each time", () => {
    const seen = new Set<string>();
    for (let i = 0; i < 50; i++) {
      const p = generatePassword();
      expect(p).toHaveLength(GENERATED_PASSWORD_LENGTH);
      expect(GENERATED_PASSWORD_LENGTH).toBe(16);
      for (const ch of p) expect(PASSWORD_ALPHABET).toContain(ch);
      seen.add(p);
    }
    expect(seen.size).toBe(50);
  });

  it("leaves out the characters people misread", () => {
    for (const ch of "0O1lI") expect(PASSWORD_ALPHABET).not.toContain(ch);
  });

  it("does not use Math.random", () => {
    const spy = vi.spyOn(Math, "random").mockImplementation(() => {
      throw new Error("Math.random must not be used for passwords");
    });
    try {
      expect(generatePassword()).toHaveLength(16);
    } finally {
      spy.mockRestore();
    }
  });

  it("asks the secure source, and throws away bytes that would favour some characters", () => {
    const size = PASSWORD_ALPHABET.length;
    const limit = 256 - (256 % size);
    let calls = 0;
    // First batch: all bytes past the limit (all thrown away); then bytes 0, 1, 2, ...
    const p = generatePassword(5, (b) => {
      calls += 1;
      if (calls === 1) b.fill(limit);
      else b.forEach((_, i) => (b[i] = i));
    });
    expect(calls).toBe(2);
    expect(p).toBe(PASSWORD_ALPHABET.slice(0, 5));
  });

  it("uses every character of the alphabet when asked for many", () => {
    const all = new Set(generatePassword(5000));
    expect(all.size).toBe(PASSWORD_ALPHABET.length);
  });
});
