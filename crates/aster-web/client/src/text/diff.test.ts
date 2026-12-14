import { describe, expect, it } from "vitest";
import { valueDiff } from "./diff";
import { applyEdits, hasLoneSurrogate } from "./ot";

function check(before: string, after: string) {
  const d = valueDiff(before, after);
  if (d === null) {
    expect(before).toBe(after);
    return null;
  }
  expect(applyEdits(before, [d])).toBe(after);
  // Neither end of the edit cuts a surrogate pair.
  for (const p of [d.at, d.at + d.del]) {
    const lone = p > 0 && p < before.length && before.charCodeAt(p - 1) >= 0xd800 && before.charCodeAt(p - 1) <= 0xdbff;
    expect(lone, `cut at ${p} in ${JSON.stringify(before)}`).toBe(false);
  }
  expect(hasLoneSurrogate(d.ins)).toBe(false);
  return d;
}

describe("valueDiff", () => {
  it("is null for the same text", () => {
    expect(valueDiff("abc", "abc")).toBeNull();
    expect(valueDiff("", "")).toBeNull();
  });

  it("finds an insertion, a deletion and a replacement", () => {
    expect(valueDiff("abcd", "abXcd")).toEqual({ at: 2, del: 0, ins: "X" });
    expect(valueDiff("abcd", "ad")).toEqual({ at: 1, del: 2, ins: "" });
    expect(valueDiff("abcd", "aXYd")).toEqual({ at: 1, del: 2, ins: "XY" });
    expect(valueDiff("", "hi")).toEqual({ at: 0, del: 0, ins: "hi" });
    expect(valueDiff("hi", "")).toEqual({ at: 0, del: 2, ins: "" });
  });

  it("handles repeated letters the way typing does", () => {
    // Typing an "a" next to an "a": any equivalent edit is fine, as long as it gives the text.
    check("aa", "aaa");
    check("banana", "bananana");
    check("abab", "ab");
  });

  it("counts CJK characters as one unit each and emoji as two", () => {
    expect(valueDiff("你好世界", "你好，世界")).toEqual({ at: 2, del: 0, ins: "，" });
    expect(valueDiff("a😀b", "ab")).toEqual({ at: 1, del: 2, ins: "" });
    expect(valueDiff("ab", "a😀b")).toEqual({ at: 1, del: 0, ins: "😀" });
  });

  it("never cuts a surrogate pair in two", () => {
    // Two emoji that share their first half: only the second half differs.
    check("\u{1F600}", "\u{1F601}");
    check("a\u{1F600}b", "a\u{1F601}b");
    check("\u{1F600}\u{1F600}", "\u{1F600}");
    check("x\u{1F600}", "x\u{1F4A9}\u{1F600}");
    // The tail starts with the second half of a pair that the head shares.
    check("\u{1F600}", "\u{1F4A9}\u{1F600}");
    check("\u{1D11E}\u{1D11E}", "\u{1D11E}\u{1D11F}\u{1D11E}");
    expect(valueDiff("\u{1F600}", "\u{1F601}")).toEqual({ at: 0, del: 2, ins: "\u{1F601}" });
  });

  it("keeps the pair together in a deletion in the middle of other text", () => {
    expect(valueDiff("ab\u{1F600}cd", "abcd")).toEqual({ at: 2, del: 2, ins: "" });
  });

  it("is right for an input method that replaces the half-written text", () => {
    expect(valueDiff("n", "你")).toEqual({ at: 0, del: 1, ins: "你" });
    expect(valueDiff("ni hao", "你好")).toEqual({ at: 0, del: 6, ins: "你好" });
    expect(valueDiff("今天tian", "今天天气")).toEqual({ at: 2, del: 4, ins: "天气" });
  });

  it("gives the text back for random edits", () => {
    let x = 12345;
    const rnd = (n: number) => (x = (x * 1103515245 + 12345) & 0x7fffffff) % n;
    const alphabet = ["a", "b", "\u{1F600}", "\u{1F601}", "中", "\n", " "];
    const word = (n: number) => Array.from({ length: n }, () => alphabet[rnd(alphabet.length)]).join("");
    for (let i = 0; i < 500; i++) {
      const before = word(rnd(8));
      const after = word(rnd(8));
      check(before, after);
    }
  });
});
