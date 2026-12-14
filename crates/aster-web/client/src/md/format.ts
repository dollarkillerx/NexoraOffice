// What the formatting bar and the keyboard do to Markdown source. Each is a
// pure function from the text and the selection to the edits to make and the
// selection to leave, with no DOM. A toggle done twice gives the text back:
// bold on a word, bold again; a heading, the same heading again; a quote, a
// list, a code block, a link. Inserting a table or a rule is not a toggle.

import { mapPosition, normalize, type Edit, type Selection } from "../text/ot";

export type FormatResult = { edits: Edit[]; selection: Selection };

type Span = { from: number; to: number };

const span = (sel: Selection): Span => ({ from: Math.min(sel.anchor, sel.head), to: Math.max(sel.anchor, sel.head) });
const caret = (at: number): Selection => ({ anchor: at, head: at });
const range = (from: number, to: number): Selection => ({ anchor: from, head: to });

/** The result of edits, with the selection carried through them; what is put in right at its ends stays outside it unless `startAfter`. */
function carried(edits: Edit[], from: number, to: number, startAfter = false): FormatResult {
  const list = normalize(edits);
  // A start inside text an edit replaces goes back to where the edit begins, not to its end.
  const replaced = list.find((e) => e.del > 0 && e.at <= from && from <= e.at + e.del);
  const shift = replaced ? list.filter((e) => e.at < replaced.at).reduce((n, e) => n + e.ins.length - e.del, 0) : 0;
  const start = replaced && !startAfter ? replaced.at + shift : mapPosition(from, list, startAfter);
  return { edits: list, selection: range(start, mapPosition(to, list, false)) };
}

// Inline marks ------------------------------------------------------------------

export type InlineMark = "bold" | "italic" | "strike" | "code";
const MARKERS: Record<InlineMark, string> = { bold: "**", italic: "*", strike: "~~", code: "`" };

const CJK = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}]/u;
const WORD = /[\p{L}\p{N}_]/u;
const isWordChar = (ch: string) => WORD.test(ch) && !CJK.test(ch);

function charBefore(text: string, pos: number): string {
  if (pos <= 0) return "";
  const lo = text.charCodeAt(pos - 1);
  return lo >= 0xdc00 && lo <= 0xdfff && pos >= 2 ? text.slice(pos - 2, pos) : text[pos - 1]!;
}

function charAt(text: string, pos: number): string {
  if (pos >= text.length) return "";
  const hi = text.charCodeAt(pos);
  return hi >= 0xd800 && hi <= 0xdbff && pos + 1 < text.length ? text.slice(pos, pos + 2) : text[pos]!;
}

/** The word around a caret, or null when the caret is not in or next to one (CJK text has no words here: each character stands alone). */
function wordAround(text: string, pos: number): Span | null {
  let from = pos;
  while (from > 0 && isWordChar(charBefore(text, from))) from -= charBefore(text, from).length;
  let to = pos;
  while (to < text.length && isWordChar(charAt(text, to))) to += charAt(text, to).length;
  return from === to ? null : { from, to };
}

function runBefore(text: string, pos: number, ch: string): number {
  let n = 0;
  while (pos - n > 0 && text[pos - n - 1] === ch) n++;
  return n;
}

function runAfter(text: string, pos: number, ch: string): number {
  let n = 0;
  while (pos + n < text.length && text[pos + n] === ch) n++;
  return n;
}

/** How many characters of the mark sit on each side, and whether outside the range or at its two ends; null when the range is not marked. */
function wrappedBy(text: string, from: number, to: number, marker: string): { strip: number; outside: boolean } | null {
  if (marker === "*" || marker === "**") {
    // A run of three asterisks is bold and italic together: the odd one out is the italic.
    const count = (run: number) => (marker === "*" ? (run % 2 === 1 ? 1 : 0) : run >= 2 ? 2 : 0);
    const outside = count(Math.min(runBefore(text, from, "*"), runAfter(text, to, "*")));
    if (outside > 0) return { strip: outside, outside: true };
    const inner = text.slice(from, to);
    const lead = runAfter(inner, 0, "*");
    const trail = runBefore(inner, inner.length, "*");
    const inside = lead + trail >= inner.length ? 0 : count(Math.min(lead, trail));
    return inside > 0 ? { strip: inside, outside: false } : null;
  }
  const len = marker.length;
  if (text.slice(from - len, from) === marker && text.slice(to, to + len) === marker) return { strip: len, outside: true };
  const inner = text.slice(from, to);
  return inner.length >= 2 * len && inner.startsWith(marker) && inner.endsWith(marker) ? { strip: len, outside: false } : null;
}

/** Bold, italic, strikethrough or inline code on the selection (or the word at the caret): wraps it, or takes the mark off again. */
export function toggleInline(text: string, sel: Selection, mark: InlineMark): FormatResult {
  const marker = MARKERS[mark];
  let { from, to } = span(sel);
  if (from === to) {
    const word = wordAround(text, from);
    if (!word) return emptyMark(text, from, marker);
    ({ from, to } = word);
  } else {
    // Emphasis does not work with a space inside its marker: leave the spaces outside.
    while (from < to && /\s/.test(text[from]!)) from++;
    while (to > from && /\s/.test(text[to - 1]!)) to--;
    if (from === to) return emptyMark(text, span(sel).from, marker);
  }
  const found = wrappedBy(text, from, to, marker);
  if (found?.outside) {
    const n = found.strip;
    return { edits: [{ at: from - n, del: n, ins: "" }, { at: to, del: n, ins: "" }], selection: range(from - n, to - n) };
  }
  if (found) {
    const n = found.strip;
    return { edits: [{ at: from, del: n, ins: "" }, { at: to - n, del: n, ins: "" }], selection: range(from, to - 2 * n) };
  }
  return {
    edits: [{ at: from, del: 0, ins: marker }, { at: to, del: 0, ins: marker }],
    selection: range(from + marker.length, to + marker.length),
  };
}

/** No selection and no word: put a pair of marks with the caret between, or take an empty pair away. */
function emptyMark(text: string, at: number, marker: string): FormatResult {
  const len = marker.length;
  if (text.slice(at - len, at) === marker && text.slice(at, at + len) === marker) {
    return { edits: [{ at: at - len, del: 2 * len, ins: "" }], selection: caret(at - len) };
  }
  return { edits: [{ at, del: 0, ins: marker + marker }], selection: caret(at + len) };
}

// Lines ---------------------------------------------------------------------------

type Line = { start: number; end: number; text: string };

/** The whole lines a selection touches; a selection that ends right after a line break does not touch the next line. */
function linesOf(text: string, from: number, to: number): Line[] {
  const start = from === 0 ? 0 : text.lastIndexOf("\n", from - 1) + 1;
  const last = to > from && text[to - 1] === "\n" ? to - 1 : to;
  const nl = text.indexOf("\n", last);
  const end = nl === -1 ? text.length : nl;
  const lines: Line[] = [];
  let at = start;
  for (const piece of text.slice(start, end).split("\n")) {
    lines.push({ start: at, end: at + piece.length, text: piece });
    at += piece.length + 1;
  }
  return lines;
}

/** The lines an edit applies to: blank ones are left alone when there are several. */
function workLines(lines: Line[]): Line[] {
  return lines.length > 1 ? lines.filter((l) => l.text.trim() !== "") : lines;
}

const LIST = /^(\s*)(?:([-*+])|(\d+)([.)]))\s+(?:\[([ xX])\]\s+)?/;
const QUOTE = /^( {0,3}>[ ]?)/;
const HEADING = /^(#{1,6})(?:[ \t]+|$)/;

export function setHeading(text: string, sel: Selection, level: number): FormatResult {
  const { from, to } = span(sel);
  const lines = workLines(linesOf(text, from, to));
  const prefix = level > 0 ? `${"#".repeat(level)} ` : "";
  const same = level > 0 && lines.every((l) => HEADING.exec(l.text)?.[1]?.length === level);
  const edits: Edit[] = lines.map((l) => {
    const old = HEADING.exec(l.text)?.[0] ?? "";
    return { at: l.start, del: old.length, ins: same ? "" : prefix };
  });
  return carried(edits, from, to);
}

export function toggleQuote(text: string, sel: Selection): FormatResult {
  const { from, to } = span(sel);
  const lines = workLines(linesOf(text, from, to));
  const all = lines.every((l) => QUOTE.test(l.text));
  const edits: Edit[] = lines.map((l) => (all ? { at: l.start, del: QUOTE.exec(l.text)![1]!.length, ins: "" } : { at: l.start, del: 0, ins: "> " }));
  return carried(edits, from, to);
}

export type ListKind = "bullet" | "number" | "task";

function kindOfLine(l: Line): ListKind | null {
  const m = LIST.exec(l.text);
  if (!m) return null;
  if (m[3] !== undefined) return "number";
  return m[5] !== undefined ? "task" : "bullet";
}

/** A bullet, numbered or task list on the selected lines: makes them one, or (when they all are) makes them plain again. */
export function toggleList(text: string, sel: Selection, kind: ListKind): FormatResult {
  const { from, to } = span(sel);
  const lines = workLines(linesOf(text, from, to));
  const all = lines.every((l) => kindOfLine(l) === kind);
  let n = 1;
  const edits: Edit[] = lines.map((l) => {
    const m = LIST.exec(l.text);
    const indent = m ? m[1]! : /^\s*/.exec(l.text)![0];
    const old = m ? m[0].length : indent.length;
    if (all) return { at: l.start, del: old, ins: indent };
    const marker = kind === "number" ? `${n++}. ` : kind === "task" ? "- [ ] " : "- ";
    return { at: l.start, del: old, ins: indent + marker };
  });
  return carried(edits, from, to);
}

/** A fenced code block around the selected lines, or the fences taken away again. */
export function toggleCodeBlock(text: string, sel: Selection): FormatResult {
  const { from, to } = span(sel);
  const lines = linesOf(text, from, to);
  const first = lines[0]!;
  const last = lines[lines.length - 1]!;
  const before = first.start > 0 ? linesOf(text, first.start - 1, first.start - 1)[0]! : null;
  const after = last.end < text.length ? linesOf(text, last.end + 1, last.end + 1)[0]! : null;
  if (before && after && /^```/.test(before.text) && after.text.trim() === "```" && before.text.trim().length >= 3) {
    return carried([{ at: before.start, del: before.end - before.start + 1, ins: "" }, { at: last.end, del: after.end - last.end, ins: "" }], from, to);
  }
  const fenced = [{ at: first.start, del: 0, ins: "```\n" }, { at: last.end, del: 0, ins: "\n```" }];
  const result = carried(fenced, from, to, true);
  // An empty line gets the caret between the fences.
  if (lines.length === 1 && first.text === "") result.selection = caret(first.start + 4);
  return result;
}

// Links -----------------------------------------------------------------------------

const LINK = /\[([^[\]]*)\]\(([^()\s]*(?:\s+"[^"]*")?)\)/g;

/** A link around the selection, or the link syntax taken off again when the selection is inside one. */
export function toggleLink(text: string, sel: Selection): FormatResult {
  const { from, to } = span(sel);
  const [line] = linesOf(text, from, from);
  for (const m of line!.text.matchAll(LINK)) {
    const at = line!.start + m.index!;
    if (from < at || to > at + m[0].length) continue;
    const label = m[1]!;
    // The placeholders a link just made carries: undoing it leaves nothing behind.
    if (label === "text" && m[2] === "url") return { edits: [{ at, del: m[0].length, ins: "" }], selection: caret(at) };
    // A link with no label was made from a selected address: that address is what comes back.
    const back = label === "" ? m[2]! : label;
    return { edits: [{ at, del: m[0].length, ins: back }], selection: range(at, at + back.length) };
  }
  if (from === to) return { edits: [{ at: from, del: 0, ins: "[text](url)" }], selection: range(from + 1, from + 5) };
  const picked = text.slice(from, to);
  if (/^(https?:\/\/|mailto:)/i.test(picked)) return { edits: [{ at: from, del: to - from, ins: `[](${picked})` }], selection: caret(from + 1) };
  const url = from + picked.length + 3;
  return { edits: [{ at: from, del: to - from, ins: `[${picked}](url)` }], selection: range(url, url + 3) };
}

// Blocks put in --------------------------------------------------------------------------

/** Put a block at the caret on lines of its own, with a blank line before it and one after. */
function insertBlock(text: string, at: number, block: string): { edits: Edit[]; start: number } {
  const [line] = linesOf(text, at, at);
  const empty = line!.text === "";
  const where = empty ? line!.start : line!.end;
  const beforeText = text.slice(0, where);
  const pre = empty ? (beforeText === "" || beforeText.endsWith("\n\n") ? "" : "\n") : "\n\n";
  const after = text.slice(where);
  const post = empty || after === "" || after.startsWith("\n\n") || after === "\n" ? "" : "\n";
  return { edits: [{ at: where, del: 0, ins: pre + block + post }], start: where + pre.length };
}

/** An empty table of two columns at the caret, with the first heading selected. */
export function insertTable(text: string, sel: Selection, labels: readonly [string, string] = ["Column 1", "Column 2"]): FormatResult {
  const block = `| ${labels[0]} | ${labels[1]} |\n| --- | --- |\n|  |  |`;
  const { edits, start } = insertBlock(text, span(sel).from, block);
  return { edits, selection: range(start + 2, start + 2 + labels[0].length) };
}

export function insertRule(text: string, sel: Selection): FormatResult {
  const { edits, start } = insertBlock(text, span(sel).from, "---");
  return { edits, selection: caret(start + 3) };
}

// The keyboard ----------------------------------------------------------------------------

/**
 * Enter at the end of a list item or a quote line carries the list on (the
 * next number, an unchecked box), and on an empty one ends it (or, when the
 * item is indented, moves it out one level). Null: do what the field does.
 */
export function onEnter(text: string, sel: Selection): FormatResult | null {
  if (sel.anchor !== sel.head) return null;
  const at = sel.head;
  const [line] = linesOf(text, at, at);
  const before = line!.text.slice(0, at - line!.start);
  const list = LIST.exec(line!.text);
  if (list) {
    const prefix = list[0];
    if (before.length < prefix.length) return null; // the caret is inside the marker
    const content = line!.text.slice(prefix.length);
    if (content.trim() === "" && at === line!.end) {
      const indent = list[1]!;
      if (indent.length > 0) {
        const cut = Math.min(indent.length, list[3] !== undefined ? 3 : 2);
        return { edits: [{ at: line!.start, del: cut, ins: "" }], selection: caret(at - cut) };
      }
      return { edits: [{ at: line!.start, del: line!.end - line!.start, ins: "" }], selection: caret(line!.start) };
    }
    const marker = list[3] !== undefined ? `${Number(list[3]) + 1}${list[4]} ` : `${list[2]} `;
    const box = list[5] !== undefined ? "[ ] " : "";
    const next = `\n${list[1]}${marker}${box}`;
    return { edits: [{ at, del: 0, ins: next }], selection: caret(at + next.length) };
  }
  const quote = /^( {0,3}(?:>[ ]?)+)/.exec(line!.text);
  if (quote) {
    const prefix = quote[1]!;
    if (before.length < prefix.length) return null;
    if (line!.text.slice(prefix.length).trim() === "" && at === line!.end) {
      return { edits: [{ at: line!.start, del: line!.end - line!.start, ins: "" }], selection: caret(line!.start) };
    }
    const next = `\n${prefix}`;
    return { edits: [{ at, del: 0, ins: next }], selection: caret(at + next.length) };
  }
  return null;
}

/** Tab and Shift+Tab on list items move them in and out one level. Null when no selected line is a list item: Tab does what it always does. */
export function onTab(text: string, sel: Selection, outdent: boolean): FormatResult | null {
  const { from, to } = span(sel);
  const items = linesOf(text, from, to).filter((l) => LIST.test(l.text));
  if (items.length === 0) return null;
  const edits: Edit[] = [];
  for (const l of items) {
    const m = LIST.exec(l.text)!;
    const width = m[3] !== undefined ? 3 : 2;
    if (!outdent) edits.push({ at: l.start, del: 0, ins: " ".repeat(width) });
    else {
      const have = /^ */.exec(l.text)![0].length;
      if (have > 0) edits.push({ at: l.start, del: Math.min(width, have), ins: "" });
      else if (l.text.startsWith("\t")) edits.push({ at: l.start, del: 1, ins: "" });
    }
  }
  if (edits.length === 0) return { edits: [], selection: sel };
  return carried(edits, from, to);
}

// The commands of the formatting bar ------------------------------------------------------------

export type FormatCommand =
  | "bold" | "italic" | "strike" | "code"
  | "heading1" | "heading2" | "heading3" | "heading4" | "heading5" | "heading6" | "paragraph"
  | "bullet" | "number" | "task" | "quote" | "codeblock" | "link" | "table" | "rule";

/** The headings in the order the bar's menu lists them, with the level each sets (0 makes the line plain). */
export const HEADING_COMMANDS: readonly { command: FormatCommand; level: number }[] = [
  { command: "paragraph", level: 0 },
  { command: "heading1", level: 1 },
  { command: "heading2", level: 2 },
  { command: "heading3", level: 3 },
  { command: "heading4", level: 4 },
  { command: "heading5", level: 5 },
  { command: "heading6", level: 6 },
];

/** Run a command of the bar on the text and selection. `table` labels the first row of a new table. */
export function runFormat(command: FormatCommand, text: string, sel: Selection, table?: readonly [string, string]): FormatResult {
  switch (command) {
    case "bold": return toggleInline(text, sel, "bold");
    case "italic": return toggleInline(text, sel, "italic");
    case "strike": return toggleInline(text, sel, "strike");
    case "code": return toggleInline(text, sel, "code");
    case "bullet": return toggleList(text, sel, "bullet");
    case "number": return toggleList(text, sel, "number");
    case "task": return toggleList(text, sel, "task");
    case "quote": return toggleQuote(text, sel);
    case "codeblock": return toggleCodeBlock(text, sel);
    case "link": return toggleLink(text, sel);
    case "table": return insertTable(text, sel, table);
    case "rule": return insertRule(text, sel);
    default: return setHeading(text, sel, HEADING_COMMANDS.find((h) => h.command === command)!.level);
  }
}
