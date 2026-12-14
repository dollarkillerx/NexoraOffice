import { describe, expect, it } from "vitest";
import type { ParaSet, SlidePara, TextBody } from "../protocol";
import { applySetText, bodyPlain, formatBody, formatParas, plainBody, renumber, safeLink, sharedLook, toParaSets } from "./text";

const span = (t: string, extra: Partial<SlidePara["spans"][number]> = {}) => ({ t, size: 20, color: "#111111", ...extra });
const mk = (...paras: { spans: ReturnType<typeof span>[]; extra?: Partial<SlidePara> }[]): TextBody => ({
  insets: [0, 0, 0, 0], anchor: "top", wrap: true,
  paras: paras.map((p) => ({ align: "left" as const, level: 0, margin: 0, indent: 0, spans: p.spans, end_size: 20, ...p.extra })),
});
const looks = (b: TextBody) => b.paras.map((p) => p.spans.map((s) => [s.t, !!s.b, s.size, s.color, s.va ?? null]));

describe("what a set_text does to the text", () => {
  const b = mk({ spans: [span("Hello ", { b: true, size: 30 }), span("world", { color: "#c00000" })] });

  it("keeps the look of the start and the end that stayed and gives new text the look of the text before it", () => {
    const after = applySetText(b, [{ spans: [{ t: "Hello brave world" }] }]);
    expect(looks(after)).toEqual([[["Hello brave ", true, 30, "#111111", null], ["world", false, 20, "#c00000", null]]]);
  });

  it("gives text put in at the very start the look of the first text", () => {
    const after = applySetText(b, [{ spans: [{ t: ">> Hello world" }] }]);
    expect(after.paras[0]!.spans[0]).toMatchObject({ t: ">> Hello ", b: true, size: 30 });
  });

  it("sets the fields that are present on top, and takes a field away with null or false", () => {
    const after = applySetText(b, [{ spans: [{ t: "Hello world", b: false, color: "#00ff00", va: "sup", link: "https://example.com" }] }]);
    expect(after.paras[0]!.spans.map((s) => [s.t, s.size, !!s.b, s.color, s.va, s.link])).toEqual([
      ["Hello ", 30, false, "#00ff00", "sup", "https://example.com"], ["world", 20, false, "#00ff00", "sup", "https://example.com"],
    ]);
    const back = applySetText(after, [{ spans: [{ t: "Hello world", va: null, link: null, b: true }] }]);
    for (const s of back.paras[0]!.spans) {
      expect(s).not.toHaveProperty("va");
      expect(s).not.toHaveProperty("link");
      expect(s).toMatchObject({ b: true });
    }
  });

  it("does not cut a surrogate pair where the old and new text agree on half of it", () => {
    const e = mk({ spans: [span("a😀b", { b: true })] });
    const after = applySetText(e, [{ spans: [{ t: "a😁b" }] }]);
    expect(bodyPlain(after)).toBe("a😁b");
    for (const s of after.paras[0]!.spans) expect(/[\ud800-\udbff]$/.test(s.t) || /^[\udc00-\udfff]/.test(s.t)).toBe(false);
  });

  it("splits a paragraph where the new text has one more, both halves keeping the paragraph's settings", () => {
    const e = mk({ spans: [span("onetwo")], extra: { align: "center", list: "bullet", mark: "•", margin: 27, indent: -27 } });
    const after = applySetText(e, [{ spans: [{ t: "one" }] }, { spans: [{ t: "two" }] }]);
    expect(after.paras.length).toBe(2);
    for (const p of after.paras) expect(p).toMatchObject({ align: "center", list: "bullet", mark: "•", margin: 27 });
    expect(bodyPlain(after)).toBe("one\ntwo");
  });

  it("joins two paragraphs and keeps the first one's settings", () => {
    const e = mk({ spans: [span("one")], extra: { align: "right" } }, { spans: [span("two")], extra: { align: "center" } });
    const after = applySetText(e, [{ spans: [{ t: "onetwo" }] }]);
    expect(after.paras.length).toBe(1);
    expect(after.paras[0]!.align).toBe("right");
  });

  it("makes an empty paragraph when all text goes, keeping the line height, and fills an empty shape", () => {
    const e = mk({ spans: [span("gone", { size: 33 })] });
    const empty = applySetText(e, [{ spans: [] }]);
    expect(empty.paras[0]).toMatchObject({ spans: [], end_size: 33 });
    const filled = applySetText(empty, [{ spans: [{ t: "again" }] }]);
    expect(filled.paras[0]!.spans[0]).toMatchObject({ t: "again", size: 33 });
  });

  it("sets align, level and list, with the margin of the level, and numbers lists again", () => {
    const e = mk({ spans: [span("a")] }, { spans: [span("b")] }, { spans: [span("c")] });
    const sets: ParaSet[] = [
      { list: "number", spans: [{ t: "a" }] }, { list: "number", spans: [{ t: "b" }] }, { list: null, level: 1, align: "center", spans: [{ t: "c" }] },
    ];
    const after = applySetText(e, sets);
    expect(after.paras.map((p) => [p.list, p.mark, p.level, p.align, p.margin])).toEqual([["number", "1.", 0, "left", 27], ["number", "2.", 0, "left", 27], [undefined, undefined, 1, "center", 27]]);
  });

  it("is the identity when nothing changes, however the looks are said", () => {
    const e = mk({ spans: [span("same", { b: true })] });
    expect(applySetText(e, toParaSets(e))).toEqual(e);
  });

  it("handles a text of many paragraphs of CJK characters", () => {
    const lines = Array.from({ length: 50 }, (_, i) => `第${i}行 😀`);
    const e = plainBody(lines.join("\n"));
    const sets: ParaSet[] = lines.map((l, i) => ({ spans: [{ t: i === 25 ? `${l}改` : l }] }));
    expect(bodyPlain(applySetText(e, sets))).toBe(sets.map((s) => s.spans[0]!.t).join("\n"));
  });
});

describe("formatting a range", () => {
  const b = mk({ spans: [span("abcdef")] }, { spans: [span("ghij")] });

  it("cuts spans where the range starts and ends and sets the look in between", () => {
    const r = formatBody(b, { from: { p: 0, o: 2 }, to: { p: 1, o: 1 } }, { b: true, size: 24 });
    expect(looks(r)).toEqual([[["ab", false, 20, "#111111", null], ["cdef", true, 24, "#111111", null]], [["g", true, 24, "#111111", null], ["hij", false, 20, "#111111", null]]]);
  });

  it("takes a backwards range as the same range, and the whole text with none", () => {
    const fwd = formatBody(b, { from: { p: 0, o: 1 }, to: { p: 0, o: 3 } }, { i: true });
    const back = formatBody(b, { from: { p: 0, o: 3 }, to: { p: 0, o: 1 } }, { i: true });
    expect(back).toEqual(fwd);
    expect(formatBody(b, null, { u: true }).paras.every((p) => p.spans.every((s) => s.u))).toBe(true);
  });

  it("tells what the range shares, for the buttons", () => {
    const r = formatBody(b, { from: { p: 0, o: 2 }, to: { p: 0, o: 4 } }, { b: true });
    expect(sharedLook(r, "b", { from: { p: 0, o: 2 }, to: { p: 0, o: 4 } })).toBe(true);
    expect(sharedLook(r, "b", null)).toBeUndefined();
    expect(sharedLook(r, "size", null)).toBe(20);
  });

  it("changes the paragraphs the range touches", () => {
    const r = formatParas(b, { from: { p: 1, o: 0 }, to: { p: 1, o: 0 } }, { list: "bullet", align: "center" });
    expect(r.paras.map((p) => [p.list, p.mark, p.align])).toEqual([[undefined, undefined, "left"], ["bullet", "•", "center"]]);
    expect(renumber(r.paras)).toBe(r.paras);
  });
});

describe("links", () => {
  it("uses an address only when it is http, https or mailto", () => {
    expect(safeLink("https://example.com/a?b=1")).toBe("https://example.com/a?b=1");
    expect(safeLink("http://example.com")).toBe("http://example.com/");
    expect(safeLink("mailto:a@example.com")).toBe("mailto:a@example.com");
    for (const bad of ["javascript:alert(1)", "JaVaScRiPt:alert(1)", "data:text/html,x", "file:///etc/passwd", "//example.com", "example.com", "", "vbscript:x", " javascript:alert(1)"]) {
      expect(safeLink(bad), bad).toBeNull();
    }
    expect(safeLink(undefined)).toBeNull();
  });
});
