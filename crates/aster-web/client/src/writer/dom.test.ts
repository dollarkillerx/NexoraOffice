import { describe, expect, it } from "vitest";
import type { ParaView, Span } from "../protocol";
import { valueDiff } from "../text/diff";
import { WriterDoc } from "./doc";
import {
  WriterPage, domText, findParagraph, paragraphText, placeIn, pointOf, positionOf, renderParagraph, showsModel, type DElement, type RenderEnv,
} from "./dom";
import { OBJ } from "./spans";
import { FElement, FText, fakeFactory, fakeRoot, textNodes } from "./testDom";

const env: RenderEnv = { f: fakeFactory, editable: true, media: (m) => `/media/${m}` };
const plook = { font: "Calibri", size: 11, b: false, i: false, u: false, s: false, va: null, color: null, bg: null };
const para = (id: string, spans: Span[], extra: Partial<ParaView> = {}): ParaView => ({ id, type: "p", look: { ...plook }, spans, ...extra });
const pic: Span = { t: OBJ, obj: { type: "picture", media: "m1", width: 40, height: 30, alt: "x" } };

function drawn(p: ParaView): FElement {
  return renderParagraph(env, p, false) as FElement;
}

describe("the text of a paragraph in the DOM", () => {
  it("counts text, a line break, an object and a filler as the model does", () => {
    const e = drawn(para("b1", [{ t: "ab\ncd" }, pic, { t: "ef", b: true }]));
    expect(paragraphText(e)).toBe(`ab\ncd${OBJ}ef`);
    expect(paragraphText(drawn(para("b2", [])))).toBe("");
    expect(paragraphText(drawn(para("b3", [{ t: "end\n" }])))).toBe("end\n");
  });

  it("treats a lone plain <br> the browser leaves behind as no text", () => {
    const e = fakeFactory.createElement("div");
    e.setAttribute("data-k", "p");
    e.appendChild(fakeFactory.createElement("br"));
    expect(paragraphText(e)).toBe("");
  });

  it("finds the edit between the model and what the browser left, for CJK, an emoji and a picture's character", () => {
    const model = `你好😀${OBJ}世界`;
    const p = para("b1", [{ t: "你好😀" }, pic, { t: "世界" }]);
    const e = drawn(p);
    // Typing after the emoji, in the first span's text.
    const t = textNodes(e)[0]!;
    t.data = "你好😀嗨";
    expect(valueDiff(model, paragraphText(e))).toEqual({ at: 4, del: 0, ins: "嗨" });
    // Deleting the emoji takes both halves of its pair.
    t.data = "你好";
    expect(valueDiff(model, paragraphText(e))).toEqual({ at: 2, del: 2, ins: "" });
    // Deleting the picture.
    t.data = "你好😀";
    e.removeChild(e.kids[1]!);
    expect(valueDiff(model, paragraphText(e))).toEqual({ at: 4, del: 1, ins: "" });
  });
});

describe("positions and DOM places", () => {
  const p = para("b1", [{ t: "ab", b: true }, { t: "cd" }, pic, { t: "e\nf" }]);
  const root = fakeRoot();
  root.appendChild(drawn(p));
  const e = findParagraph(root, "b1") as DElement;

  it("goes to a place and back for every position", () => {
    for (let at = 0; at <= 8; at++) {
      const pt = placeIn(e, at);
      expect(positionOf(pt.node, pt.offset), `at ${at}`).toEqual({ block: "b1", at });
    }
  });

  it("prefers the end of the text before a style change", () => {
    const pt = placeIn(e, 2);
    expect(pt.node).toBe(textNodes(e)[0]);
    expect(pt.offset).toBe(2);
  });

  it("puts a place after a line break at the start of the text after it", () => {
    const pt = placeIn(e, 7);
    expect((pt.node as FText).data).toBe("f");
    expect(pt.offset).toBe(0);
  });

  it("maps a point on an element, not in text", () => {
    expect(positionOf(e, 0)).toEqual({ block: "b1", at: 0 });
    expect(positionOf(e, 5)).toEqual({ block: "b1", at: 7 });
  });

  it("maps a point on the page between blocks to the nearest paragraph", () => {
    const two = fakeRoot();
    two.appendChild(drawn(para("a", [{ t: "one" }])));
    two.appendChild(drawn(para("b", [{ t: "two" }])));
    expect(positionOf(two, 1)).toEqual({ block: "b", at: 0 });
    expect(positionOf(two, 2)).toEqual({ block: "b", at: 3 });
  });

  it("finds a point from a position", () => {
    expect(pointOf(root, { block: "b1", at: 3 })).not.toBeNull();
    expect(pointOf(root, { block: "nope", at: 0 })).toBeNull();
  });

  it("puts the caret of an empty paragraph before its filler", () => {
    const empty = drawn(para("c", []));
    expect(placeIn(empty, 0)).toEqual({ node: empty, offset: 0 });
  });
});

describe("telling whether the DOM still shows the model", () => {
  it("accepts what was drawn, and the same text typed into a span", () => {
    const p = para("b1", [{ t: "ab", b: true }, { t: "cd" }]);
    const e = drawn(p);
    expect(showsModel(e, p)).toBe(true);
    textNodes(e)[0]!.data = "abX";
    expect(showsModel(e, para("b1", [{ t: "abX", b: true }, { t: "cd" }]))).toBe(true);
    expect(showsModel(e, p)).toBe(false);
  });

  it("refuses text the browser put outside the spans, or markup of its own", () => {
    const p = para("b1", [{ t: "ab" }]);
    const e = drawn(p);
    e.appendChild(new FText("loose"));
    expect(showsModel(e, para("b1", [{ t: "abloose" }]))).toBe(false);
    const f = drawn(p);
    const b = new FElement("b");
    b.appendChild(new FText("x"));
    f.appendChild(b);
    expect(showsModel(f, para("b1", [{ t: "abx" }]))).toBe(false);
  });

  it("sees a style the DOM lacks", () => {
    const e = drawn(para("b1", [{ t: "ab" }]));
    expect(showsModel(e, para("b1", [{ t: "ab", b: true }]))).toBe(false);
  });
});

describe("drawing", () => {
  it("draws every block and leaves unchanged ones alone", () => {
    const doc = WriterDoc.from([
      para("b1", [{ t: "one" }]),
      {
        id: "t1", type: "table", cols: [100, 100],
        rows: [{ cells: [{ blocks: [para("c1", [{ t: "x" }])] }, { blocks: [para("c2", [])] }] }],
      },
      para("b2", [{ t: "two" }], { list: { kind: "bullet", level: 0, label: "•" } }),
    ]);
    const page = new WriterPage(env);
    const root = fakeRoot();
    expect(page.sync(root, doc).sort()).toEqual(["b1", "b2", "c1", "c2"]);
    expect(root.kids.length).toBe(3);
    const first = page.elementOf("b1");
    expect(page.sync(root, doc)).toEqual([]);
    expect(page.elementOf("b1")).toBe(first);
    expect(findParagraph(root, "c1")).not.toBeNull();
    expect(findParagraph(root, "b2")?.getAttribute("data-label")).toBe("•");
  });

  it("draws a changed paragraph again and a moved one in its new place", () => {
    const doc = WriterDoc.from([para("b1", [{ t: "one" }]), para("b2", [{ t: "two" }])]);
    const page = new WriterPage(env);
    const root = fakeRoot();
    page.sync(root, doc);
    const before = page.elementOf("b2");
    doc.replace(para("b1", [{ t: "ONE" }]));
    expect(page.sync(root, doc)).toEqual(["b1"]);
    expect(page.elementOf("b2")).toBe(before);
    doc.remove("b1");
    page.sync(root, doc);
    expect(root.kids.length).toBe(1);
  });

  it("leaves a paragraph the browser changed alone once it is adopted", () => {
    const doc = WriterDoc.from([para("b1", [{ t: "one" }])]);
    const page = new WriterPage(env);
    const root = fakeRoot();
    page.sync(root, doc);
    const e = page.elementOf("b1")!;
    textNodes(e)[0]!.data = "onex";
    doc.replace(para("b1", [{ t: "onex" }]));
    page.adopt("b1", doc, e);
    expect(page.sync(root, doc)).toEqual([]);
    expect(page.elementOf("b1")).toBe(e);
  });

  it("builds elements, never markup: text with angle brackets stays text", () => {
    const e = drawn(para("b1", [{ t: "<img src=x onerror=alert(1)>" }]));
    expect(e.kids.length).toBe(1);
    expect(textNodes(e)[0]!.data).toBe("<img src=x onerror=alert(1)>");
  });

  it("draws only safe link addresses as links", () => {
    const ok = drawn(para("b1", [{ t: "a", link: "https://example.com/x" }]));
    expect((ok.kids[0] as FElement).getAttribute("data-href")).toBe("https://example.com/x");
    const bad = drawn(para("b2", [{ t: "a", link: "javascript:alert(1)" }]));
    expect((bad.kids[0] as FElement).getAttribute("data-href")).toBeNull();
  });

  it("keeps a font name or a colour from breaking out of the style", () => {
    const e = drawn(para("b1", [{ t: "a", font: 'x";background:url(//e)', color: "red;x" }]));
    const style = (e.kids[0] as FElement).getAttribute("style") ?? "";
    expect(style).not.toContain("url(");
    expect(style).not.toContain("red");
  });

  it("makes the picture an <img> from the media address and notes and others chips", () => {
    const e = drawn(para("b1", [pic, { t: OBJ, obj: { type: "note", label: "1" } }, { t: OBJ, obj: { type: "other", label: "Chart" } }]));
    const img = (e.kids[0] as FElement).kids[0] as FElement;
    expect(img.nodeName).toBe("IMG");
    expect(img.getAttribute("src")).toBe("/media/m1");
    expect(domText(e)).toBe(OBJ + OBJ + OBJ);
    expect((e.kids[1] as FElement).getAttribute("contenteditable")).toBe("false");
  });
});
