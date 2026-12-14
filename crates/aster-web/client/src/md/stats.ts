// The numbers under a Markdown document: characters, words and lines. A
// character is a code point (an emoji is one); a word is a run of letters and
// digits, except that every Chinese, Japanese or Korean character counts as
// one word on its own, because those texts have no spaces to count by.

export type TextStats = { characters: number; words: number; lines: number };

const CJK = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}]/u;
const WORD_CHAR = /[\p{L}\p{N}\p{M}_]/u;
const JOINER = /['’-]/;

export function textStats(text: string): TextStats {
  let characters = 0;
  let words = 0;
  let inWord = false;
  let lines = 1;
  for (const ch of text) {
    characters++;
    if (ch === "\n") lines++;
    if (CJK.test(ch)) {
      words++;
      inWord = false;
    } else if (WORD_CHAR.test(ch)) {
      if (!inWord) words++;
      inWord = true;
    } else if (!(inWord && JOINER.test(ch))) {
      // An apostrophe or hyphen inside a word keeps it whole; anywhere else it ends the word.
      inWord = false;
    }
  }
  return { characters, words, lines };
}
