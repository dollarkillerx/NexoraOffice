import { describe, expect, it } from "vitest";
import type { SlidePara, TextBody } from "../protocol";
import { FElement, FText, fakeFactory, fakeRoot } from "../writer/testDom";
import { pointAt, positionOf, readParas } from "./readback";
import { applySetText, bodyPlain, plainBody } from "./text";

const span = (t: string, extra: Partial<SlidePara["spans"][number]> = {}) => ({ t, size: 20, color: "#111111", ...extra });
const body = (...paras: { spans: ReturnType<typeof span>[]; align?: SlidePara["align"]; list?: "bullet" }[]): TextBody => ({
  insets: [0, 0, 0, 0], anchor: "top", wrap: true,
  paras: paras.map((p) => ({ align: p.align ?? "left", level: 0, margin: 0, indent: 0, spans: p.spans, end_size: 20, ...(p.list ? { list: p.list, mark: "•" } : {}) })),
});

const el = (tag: string, attrs: Record<string, string>, ...kids: (FElement | FText | string)[]): FElement => {
  const e = fakeFactory.createElement(tag) as FElement;
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
  for (const k of kids) e.appendChild(typeof k === "string" ? fakeFactory.createTextNode(k) : k);
  return e;
};
const root = (...kids: FElement[]) => {
  const r = fakeRoot();
  for (const k of kids) r.appendChild(k);
  return r;
};
const para = (p: number, ...kids: (FElement | string)[]) => el("div", { "data-p": String(p) }, ...kids);
const sp = (s: number, text: string) => el("span", { "data-s": String(s) }, text);

const base = body({ spans: [span("Hello ", { b: true, size: 30 }), span("world", { color: "#c00000", i: true })], align: "center", list: "bullet" });

describe("reading typed text back into the paragraphs of a set_text", () => {
  it("reads text with CJK characters and an emoji, whole, in the look of the span it was typed in", () => {
    const r = root(para(0, sp(0, "你好😀 Hello "), sp(1, "world")));
    const got = readParas(r, base);
    expect(got).toEqual([{
      align: "center", level: 0, list: "bullet",
      spans: [
        { t: "你好😀 Hello ", size: 30, b: true, i: false, u: false, s: false, va: null, color: "#111111", bg: null, link: null },
        { t: "world", size: 20, b: false, i: true, u: false, s: false, va: null, color: "#c00000", bg: null, link: null },
      ],
    }]);
  });

  it("keeps the look of a span whose text stayed, and the server rule gives it back whole", () => {
    // The person typed an "X" in the middle of the first span and an emoji at the end of the second.
    const r = root(para(0, sp(0, "HelXlo "), sp(1, "world😀")));
    const sets = readParas(r, base);
    const after = applySetText(base, sets);
    expect(after.paras[0]!.spans.map((s) => [s.t, !!s.b, s.size, s.color])).toEqual([["HelXlo ", true, 30, "#111111"], ["world😀", false, 20, "#c00000"]]);
    expect(after.paras[0]).toMatchObject({ align: "center", list: "bullet", mark: "•" });
  });

  it("makes a paragraph of each block, keeps the paragraph's settings in the copy Enter makes, and drops the placeholder break", () => {
    const r = root(para(0, sp(0, "Hel"), "​"), para(0, sp(0, "lo "), sp(1, "world"), el("br", {})), para(0, el("br", {})));
    const sets = readParas(r, base);
    expect(sets.map((p) => p.spans.map((s) => s.t))).toEqual([["Hel"], ["lo ", "world"], []]);
    expect(sets.every((p) => p.align === "center" && p.list === "bullet")).toBe(true);
    expect(sets[1]!.spans[0]).toMatchObject({ b: true, size: 30 });
  });

  it("reads a line break, from a <br> and from a newline in the text, as a newline inside the paragraph", () => {
    const r = root(para(0, sp(0, "a"), el("br", {}), sp(0, "b\nc"), el("br", {})));
    expect(readParas(r, base)[0]!.spans.map((s) => s.t)).toEqual(["a\nb\nc"]);
    // A line break at the end needs a second <br> to stay open: the last one is the placeholder.
    const end = root(para(0, sp(0, "a"), el("br", {}), el("br", {})));
    expect(readParas(end, base)[0]!.spans[0]!.t).toBe("a\n");
  });

  it("gives no look to text the browser put outside any span, so it takes the look of the text before it", () => {
    const r = root(para(0, sp(0, "ab"), "XY"));
    const sets = readParas(r, base);
    expect(sets[0]!.spans.length).toBe(2);
    expect(sets[0]!.spans[1]).toEqual({ t: "XY" });
    const after = applySetText(base, sets);
    expect(after.paras[0]!.spans.map((s) => [s.t, !!s.b])).toEqual([["abXY", true]]);
  });

  it("reads text the browser left with no paragraph element at all", () => {
    const r = fakeRoot();
    r.appendChild(fakeFactory.createTextNode("typed with no div"));
    expect(readParas(r, base)).toEqual([{ spans: [{ t: "typed with no div" }] }]);
    const empty = fakeRoot();
    expect(readParas(empty, base)).toEqual([{ spans: [] }]);
  });

  it("treats non-breaking spaces as spaces, and does not send a carriage return, a null or a lone surrogate", () => {
    const r = root(para(0, sp(0, "a b\rc\0d\ud83d")));
    expect(readParas(r, base)[0]!.spans[0]!.t).toBe("a bcd�");
  });

  it("turns what it reads into the text the person typed, for CJK, an emoji and breaks together", () => {
    const b = plainBody("第一行\nsecond 😀");
    const r = root(para(0, sp(0, "第一行")), para(1, sp(0, "second 😀 漢字")));
    expect(bodyPlain(applySetText(b, readParas(r, b)))).toBe("第一行\nsecond 😀 漢字");
  });
});

describe("positions in the typed text", () => {
  const r = root(para(0, sp(0, "ab😀"), sp(1, "cd")), para(1, sp(0, "xy"), el("br", {}), sp(0, "z")), para(2, el("br", {})));
  const pa = r.kids[0] as FElement;
  const text = (e: FElement, i: number) => (e.kids[i] as FElement).kids[0] as FText;

  it("counts units of the paragraph's text, a line break as one", () => {
    expect(positionOf(r, text(pa, 0), 3)).toEqual({ p: 0, o: 3 });
    expect(positionOf(r, text(pa, 1), 1)).toEqual({ p: 0, o: 5 });
    const p2 = r.kids[1] as FElement;
    expect(positionOf(r, text(p2, 2), 1)).toEqual({ p: 1, o: 4 });
    expect(positionOf(r, p2, 0)).toEqual({ p: 1, o: 0 });
    expect(positionOf(r, r.kids[2]!, 0)).toEqual({ p: 2, o: 0 });
  });

  it("finds the point of a position again", () => {
    expect(pointAt(r, { p: 0, o: 5 })).toMatchObject({ offset: 1 });
    expect(pointAt(r, { p: 0, o: 5 })!.node).toBe(text(pa, 1));
    const p2 = r.kids[1] as FElement;
    expect(pointAt(r, { p: 1, o: 4 })!.node).toBe(text(p2, 2));
    expect(pointAt(r, { p: 1, o: 4 })!.offset).toBe(1);
    expect(pointAt(r, { p: 2, o: 0 })).not.toBeNull();
    expect(pointAt(r, { p: 9, o: 0 })).toBeNull();
  });

  it("is not inside the root for a node outside it", () => {
    expect(positionOf(r, fakeFactory.createTextNode("x"), 0)).toBeNull();
  });
});
