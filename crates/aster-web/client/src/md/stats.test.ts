import { describe, expect, it } from "vitest";
import { textStats } from "./stats";

describe("textStats", () => {
  it("counts an empty text as no characters and one line", () => {
    expect(textStats("")).toEqual({ characters: 0, words: 0, lines: 1 });
  });

  it("counts words by spaces and lines by line breaks", () => {
    expect(textStats("one two  three\nfour\n")).toEqual({ characters: 20, words: 4, lines: 3 });
  });

  it("counts every CJK character as one word", () => {
    expect(textStats("你好，世界")).toEqual({ characters: 5, words: 4, lines: 1 });
    expect(textStats("こんにちは")).toMatchObject({ words: 5 });
    expect(textStats("한국어")).toMatchObject({ words: 3 });
    expect(textStats("使用 Markdown 写作")).toMatchObject({ words: 5 });
  });

  it("counts an emoji as one character", () => {
    expect(textStats("😀😀").characters).toBe(2);
    expect(textStats("a 😀 b")).toMatchObject({ characters: 5, words: 2 });
  });

  it("keeps a contraction or a hyphenated word whole", () => {
    expect(textStats("don't well-known")).toMatchObject({ words: 2 });
  });

  it("does not count Markdown marks as words", () => {
    expect(textStats("# Title\n\n- [ ] item")).toMatchObject({ words: 2 });
  });
});
