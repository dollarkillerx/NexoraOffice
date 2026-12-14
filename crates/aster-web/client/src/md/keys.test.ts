import { describe, expect, it } from "vitest";
import { inputAction, keyAction, type KeyLike } from "./keys";
import { HEADING_COMMANDS, runFormat } from "./format";
import { applyEdits } from "../text/ot";

const key = (k: string, mods: Partial<KeyLike> = {}): KeyLike => ({ key: k, ctrlKey: false, metaKey: false, shiftKey: false, altKey: false, ...mods });

describe("keyAction", () => {
  it("undoes on Cmd or Ctrl+Z and redoes on Shift with it, in either case of letter", () => {
    expect(keyAction(key("z", { metaKey: true }))).toBe("undo");
    expect(keyAction(key("z", { ctrlKey: true }))).toBe("undo");
    expect(keyAction(key("Z", { metaKey: true, shiftKey: true }))).toBe("redo");
    expect(keyAction(key("z", { ctrlKey: true, shiftKey: true }))).toBe("redo");
  });

  it("redoes on Ctrl+Y only", () => {
    expect(keyAction(key("y", { ctrlKey: true }))).toBe("redo");
    expect(keyAction(key("y", { metaKey: true }))).toBeNull();
    expect(keyAction(key("y"))).toBeNull();
  });

  it("has shortcuts for bold, italic and link", () => {
    expect(keyAction(key("b", { metaKey: true }))).toBe("bold");
    expect(keyAction(key("i", { ctrlKey: true }))).toBe("italic");
    expect(keyAction(key("k", { metaKey: true }))).toBe("link");
  });

  it("leaves plain typing and other chords to the field", () => {
    expect(keyAction(key("z"))).toBeNull();
    expect(keyAction(key("z", { metaKey: true, altKey: true }))).toBeNull();
    expect(keyAction(key("b", { metaKey: true, shiftKey: true }))).toBeNull();
    expect(keyAction(key("Enter"))).toBeNull();
  });
});

describe("inputAction", () => {
  it("catches the browser's own undo and redo", () => {
    expect(inputAction("historyUndo")).toBe("undo");
    expect(inputAction("historyRedo")).toBe("redo");
    expect(inputAction("insertText")).toBeNull();
  });
});

describe("runFormat", () => {
  it("does what each command of the bar says", () => {
    const sel = { anchor: 0, head: 3 };
    const apply = (c: Parameters<typeof runFormat>[0]) => applyEdits("abc", runFormat(c, "abc", sel, ["A", "B"]).edits);
    expect(apply("bold")).toBe("**abc**");
    expect(apply("italic")).toBe("*abc*");
    expect(apply("strike")).toBe("~~abc~~");
    expect(apply("code")).toBe("`abc`");
    expect(apply("bullet")).toBe("- abc");
    expect(apply("number")).toBe("1. abc");
    expect(apply("task")).toBe("- [ ] abc");
    expect(apply("quote")).toBe("> abc");
    expect(apply("codeblock")).toBe("```\nabc\n```");
    expect(apply("link")).toBe("[abc](url)");
    expect(apply("table")).toBe("abc\n\n| A | B |\n| --- | --- |\n|  |  |");
    expect(apply("rule")).toBe("abc\n\n---");
    for (const { command, level } of HEADING_COMMANDS) expect(apply(command)).toBe(level ? `${"#".repeat(level)} abc` : "abc");
  });
});
