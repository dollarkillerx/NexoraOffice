import { describe, expect, it } from "vitest";
import { applyEdits, type Selection } from "../text/ot";
import {
  insertRule, insertTable, onEnter, onTab, setHeading, toggleCodeBlock, toggleInline, toggleLink, toggleList, toggleQuote,
  type FormatResult,
} from "./format";

// A text with its selection written in: ⟦ and ⟧ mark the ends, ⟨⟩ a caret.
function parse(marked: string): { text: string; sel: Selection } {
  if (marked.includes("⟨⟩")) {
    const at = marked.indexOf("⟨⟩");
    return { text: marked.replace("⟨⟩", ""), sel: { anchor: at, head: at } };
  }
  const a = marked.indexOf("⟦");
  const b = marked.indexOf("⟧") - 1;
  return { text: marked.replace("⟦", "").replace("⟧", ""), sel: { anchor: a, head: b } };
}

function show(text: string, sel: Selection): string {
  const a = Math.min(sel.anchor, sel.head);
  const b = Math.max(sel.anchor, sel.head);
  return a === b ? `${text.slice(0, a)}⟨⟩${text.slice(a)}` : `${text.slice(0, a)}⟦${text.slice(a, b)}⟧${text.slice(b)}`;
}

function run(marked: string, fn: (text: string, sel: Selection) => FormatResult | null): string {
  const { text, sel } = parse(marked);
  const r = fn(text, sel);
  if (!r) return "null";
  return show(applyEdits(text, r.edits), r.selection);
}

/** Apply a toggle twice; the text (not the selection) must be what it was. */
function twice(marked: string, fn: (text: string, sel: Selection) => FormatResult): { once: string; text: string } {
  const { text, sel } = parse(marked);
  const first = fn(text, sel);
  const once = applyEdits(text, first.edits);
  const second = fn(once, first.selection);
  return { once, text: applyEdits(once, second.edits) };
}

describe("inline marks", () => {
  const bold = (t: string, s: Selection) => toggleInline(t, s, "bold");
  const italic = (t: string, s: Selection) => toggleInline(t, s, "italic");
  const strike = (t: string, s: Selection) => toggleInline(t, s, "strike");
  const code = (t: string, s: Selection) => toggleInline(t, s, "code");

  it("wraps the selection and keeps it selected", () => {
    expect(run("a ⟦word⟧ b", bold)).toBe("a **⟦word⟧** b");
    expect(run("a ⟦word⟧ b", italic)).toBe("a *⟦word⟧* b");
    expect(run("a ⟦word⟧ b", strike)).toBe("a ~~⟦word⟧~~ b");
    expect(run("a ⟦word⟧ b", code)).toBe("a `⟦word⟧` b");
  });

  it("takes the mark off again, however the selection sits", () => {
    expect(run("a **⟦word⟧** b", bold)).toBe("a ⟦word⟧ b");
    expect(run("a ⟦**word**⟧ b", bold)).toBe("a ⟦word⟧ b");
    expect(run("a ~~⟦word⟧~~ b", strike)).toBe("a ⟦word⟧ b");
    expect(run("a `⟦word⟧` b", code)).toBe("a ⟦word⟧ b");
  });

  it("toggles twice back to the text", () => {
    for (const f of [bold, italic, strike, code]) {
      for (const t of ["a ⟦word⟧ b", "⟦all of it⟧", "x ⟦你好世界⟧ y", "⟦😀⟧", "line one\nline ⟦two⟧\nthree"]) {
        const { once, text } = twice(t, f);
        expect(once, t).not.toBe(parse(t).text);
        expect(text, t).toBe(parse(t).text);
      }
    }
  });

  it("tells bold from italic when the asterisks sit together", () => {
    expect(run("**⟦x⟧**", italic)).toBe("***⟦x⟧***");
    expect(run("***⟦x⟧***", italic)).toBe("**⟦x⟧**");
    expect(run("***⟦x⟧***", bold)).toBe("*⟦x⟧*");
    expect(run("*⟦x⟧*", bold)).toBe("***⟦x⟧***");
    expect(run("*⟦x⟧*", italic)).toBe("⟦x⟧");
  });

  it("marks the word at the caret", () => {
    expect(run("hello wor⟨⟩ld there", bold)).toBe("hello **⟦world⟧** there");
    expect(run("hello world⟨⟩ there", italic)).toBe("hello *⟦world⟧* there");
  });

  it("puts a pair of marks with the caret between where there is no word, and takes an empty pair away", () => {
    expect(run("a ⟨⟩ b", bold)).toBe("a **⟨⟩** b");
    expect(run("a **⟨⟩** b", bold)).toBe("a ⟨⟩ b");
    expect(run("你好⟨⟩世界", bold)).toBe("你好**⟨⟩**世界");
  });

  it("leaves spaces at the ends of the selection outside the marks", () => {
    expect(run("a⟦ word ⟧b", bold)).toBe("a **⟦word⟧** b");
  });

  it("works with a backward selection", () => {
    const { text } = parse("a word b");
    const r = toggleInline(text, { anchor: 6, head: 2 }, "bold");
    expect(applyEdits(text, r.edits)).toBe("a **word** b");
  });
});

describe("headings", () => {
  it("sets the level on the line with the caret and changes one that is there", () => {
    expect(run("one⟨⟩ line", (t, s) => setHeading(t, s, 2))).toBe("## one⟨⟩ line");
    expect(run("# ti⟨⟩tle", (t, s) => setHeading(t, s, 3))).toBe("### ti⟨⟩tle");
  });

  it("takes the same level off again, and level 0 makes the line plain", () => {
    expect(run("## ti⟨⟩tle", (t, s) => setHeading(t, s, 2))).toBe("ti⟨⟩tle");
    expect(run("### ti⟨⟩tle", (t, s) => setHeading(t, s, 0))).toBe("ti⟨⟩tle");
  });

  it("toggles twice back to the text", () => {
    for (const level of [1, 2, 3, 4, 5, 6]) {
      for (const t of ["a⟨⟩bc", "⟦first\nsecond⟧", "x\n⟦y⟧\nz", "你好⟨⟩"]) {
        expect(twice(t, (x, s) => setHeading(x, s, level)).text, `${level} ${t}`).toBe(parse(t).text);
      }
    }
  });

  it("does every line of a selection and skips the blank ones", () => {
    expect(run("⟦a\n\nb⟧", (t, s) => setHeading(t, s, 1))).toBe("⟦# a\n\n# b⟧");
  });

  it("does not touch the next line when the selection ends right after a line break", () => {
    const { text } = parse("one\ntwo\nthree");
    const r = setHeading(text, { anchor: 0, head: 4 }, 1);
    expect(applyEdits(text, r.edits)).toBe("# one\ntwo\nthree");
  });
});

describe("quote and lists", () => {
  it("quotes lines and unquotes them", () => {
    expect(run("⟦a\nb⟧", toggleQuote)).toBe("⟦> a\n> b⟧");
    expect(run("> a⟨⟩", toggleQuote)).toBe("a⟨⟩");
    expect(run("> ⟦a\n> b⟧", toggleQuote)).toBe("⟦a\nb⟧");
    expect(run("> a\n⟦b⟧", toggleQuote)).toBe("> a\n⟦> b⟧"); // not all quoted: quote the rest
  });

  it("makes bullet, numbered and task lists", () => {
    expect(run("⟦a\nb\nc⟧", (t, s) => toggleList(t, s, "bullet"))).toBe("⟦- a\n- b\n- c⟧");
    expect(run("⟦a\nb\nc⟧", (t, s) => toggleList(t, s, "number"))).toBe("⟦1. a\n2. b\n3. c⟧");
    expect(run("⟦a\nb⟧", (t, s) => toggleList(t, s, "task"))).toBe("⟦- [ ] a\n- [ ] b⟧");
  });

  it("changes one kind of list into another and takes a list off", () => {
    expect(run("⟦- a\n- b⟧", (t, s) => toggleList(t, s, "number"))).toBe("⟦1. a\n2. b⟧");
    expect(run("⟦1. a\n2. b⟧", (t, s) => toggleList(t, s, "task"))).toBe("⟦- [ ] a\n- [ ] b⟧");
    expect(run("⟦- a\n- b⟧", (t, s) => toggleList(t, s, "bullet"))).toBe("⟦a\nb⟧");
    expect(run("- [x] a⟨⟩", (t, s) => toggleList(t, s, "task"))).toBe("a⟨⟩");
    expect(run("  - a⟨⟩", (t, s) => toggleList(t, s, "bullet"))).toBe("  a⟨⟩");
  });

  it("toggles twice back to the text", () => {
    const fns = [toggleQuote, (t: string, s: Selection) => toggleList(t, s, "bullet"), (t: string, s: Selection) => toggleList(t, s, "number"), (t: string, s: Selection) => toggleList(t, s, "task")];
    for (const f of fns) {
      for (const t of ["a⟨⟩bc", "⟦first\nsecond\nthird⟧", "x\n⟦y\nz⟧", "  ⟦indented⟧", "⟦你好\n世界⟧", "⟨⟩"]) {
        expect(twice(t, f).text, t).toBe(parse(t).text);
      }
    }
  });
});

describe("code block", () => {
  it("fences the lines and takes the fences off again", () => {
    expect(run("⟦let a = 1;\nlet b = 2;⟧", toggleCodeBlock)).toBe("```\n⟦let a = 1;\nlet b = 2;⟧\n```");
    expect(run("```\n⟦code⟧\n```", toggleCodeBlock)).toBe("⟦code⟧");
  });

  it("puts the caret between the fences on an empty line", () => {
    expect(run("text\n⟨⟩\nmore", toggleCodeBlock)).toBe("text\n```\n⟨⟩\n```\nmore");
  });

  it("toggles twice back to the text", () => {
    for (const t of ["a⟨⟩bc", "⟦one\ntwo⟧", "x\n⟦y⟧\nz", "⟦你好⟧\n", "⟨⟩"]) {
      expect(twice(t, toggleCodeBlock).text, t).toBe(parse(t).text);
    }
  });

  it("takes fences with a language off too", () => {
    expect(run("```js\n⟦code⟧\n```", toggleCodeBlock)).toBe("⟦code⟧");
  });
});

describe("link", () => {
  it("wraps the selection and selects the address to type", () => {
    expect(run("see ⟦this page⟧ now", toggleLink)).toBe("see [this page](⟦url⟧) now");
  });

  it("uses a selected address as the target", () => {
    expect(run("⟦https://example.org⟧", toggleLink)).toBe("[⟨⟩](https://example.org)");
  });

  it("puts a link with a placeholder at a caret", () => {
    expect(run("a ⟨⟩ b", toggleLink)).toBe("a [⟦text⟧](url) b");
  });

  it("takes the link off again", () => {
    expect(run("a [⟦label⟧](https://x.org) b", toggleLink)).toBe("a ⟦label⟧ b");
    expect(run("a [la⟨⟩bel](https://x.org \"t\") b", toggleLink)).toBe("a ⟦label⟧ b");
  });

  it("toggles twice back to the text", () => {
    for (const t of ["see ⟦this⟧ now", "⟦你好⟧", "a ⟨⟩ b", "⟦https://example.org⟧"]) {
      expect(twice(t, toggleLink).text, t).toBe(parse(t).text);
    }
  });
});

describe("table and rule", () => {
  it("puts a table of two columns on lines of its own and selects the first heading", () => {
    expect(run("⟨⟩", (t, s) => insertTable(t, s))).toBe("| ⟦Column 1⟧ | Column 2 |\n| --- | --- |\n|  |  |");
    expect(run("para⟨⟩graph\nnext", (t, s) => insertTable(t, s, ["A", "B"]))).toBe("paragraph\n\n| ⟦A⟧ | B |\n| --- | --- |\n|  |  |\n\nnext".replace("\n\nnext", "\n\nnext"));
  });

  it("puts a rule with blank lines around it", () => {
    expect(run("para⟨⟩graph", insertRule)).toBe("paragraph\n\n---⟨⟩");
    expect(run("one\n\n⟨⟩\n\ntwo", insertRule)).toBe("one\n\n---⟨⟩\n\ntwo");
    expect(run("one\n⟨⟩", insertRule)).toBe("one\n\n---⟨⟩");
  });
});

describe("Enter", () => {
  it("carries a list on", () => {
    expect(run("- one⟨⟩", onEnter)).toBe("- one\n- ⟨⟩");
    expect(run("* one⟨⟩", onEnter)).toBe("* one\n* ⟨⟩");
    expect(run("3. three⟨⟩", onEnter)).toBe("3. three\n4. ⟨⟩");
    expect(run("  - nested⟨⟩", onEnter)).toBe("  - nested\n  - ⟨⟩");
    expect(run("- [x] done⟨⟩", onEnter)).toBe("- [x] done\n- [ ] ⟨⟩");
  });

  it("splits an item when the caret is in the middle of it", () => {
    expect(run("- ab⟨⟩cd", onEnter)).toBe("- ab\n- ⟨⟩cd");
  });

  it("ends the list on an empty item", () => {
    expect(run("- one\n- ⟨⟩", onEnter)).toBe("- one\n⟨⟩");
    expect(run("1. one\n2. ⟨⟩", onEnter)).toBe("1. one\n⟨⟩");
    expect(run("- [ ] ⟨⟩", onEnter)).toBe("⟨⟩");
  });

  it("moves an empty nested item out one level instead of ending the list", () => {
    expect(run("- a\n  - ⟨⟩", onEnter)).toBe("- a\n- ⟨⟩");
  });

  it("carries a quote on, and ends it on an empty line", () => {
    expect(run("> said⟨⟩", onEnter)).toBe("> said\n> ⟨⟩");
    expect(run("> > deep⟨⟩", onEnter)).toBe("> > deep\n> > ⟨⟩");
    expect(run("> said\n> ⟨⟩", onEnter)).toBe("> said\n⟨⟩");
  });

  it("leaves everything else to the field", () => {
    expect(run("plain⟨⟩", onEnter)).toBe("null");
    expect(run("⟦- sel⟧", onEnter)).toBe("null");
    expect(run("-⟨⟩ item", onEnter)).toBe("null");
    expect(run("a - b⟨⟩", onEnter)).toBe("null");
  });
});

describe("Tab", () => {
  it("moves a list item in and out", () => {
    expect(run("- a\n- b⟨⟩", (t, s) => onTab(t, s, false))).toBe("- a\n  - b⟨⟩");
    expect(run("1. a\n1. b⟨⟩", (t, s) => onTab(t, s, false))).toBe("1. a\n   1. b⟨⟩");
    expect(run("- a\n  - b⟨⟩", (t, s) => onTab(t, s, true))).toBe("- a\n- b⟨⟩");
  });

  it("moves several items at once and leaves the other lines", () => {
    expect(run("⟦- a\ntext\n- b⟧", (t, s) => onTab(t, s, false))).toBe("⟦  - a\ntext\n  - b⟧");
  });

  it("does nothing for an item that is not indented when moving out", () => {
    const { text, sel } = parse("- a⟨⟩");
    expect(onTab(text, sel, true)?.edits).toEqual([]);
  });

  it("leaves Tab to the field outside lists", () => {
    expect(run("plain⟨⟩", (t, s) => onTab(t, s, false))).toBe("null");
  });
});
