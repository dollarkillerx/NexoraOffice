// Typed text, read back. While a person types in a shape the browser owns the
// DOM of the text (so input methods work); this reads what it left into the
// `ParaSet`s of a `set_text`: one paragraph per block element, a line break
// where there is a `<br>` or a "\n", and the look of each span kept where the
// text stayed: a text node inside `<span data-s="j">` of paragraph
// `<div data-p="i">` gets the look of span j of paragraph i of the text the
// editor started from, set explicitly. Text the browser made elsewhere gets no
// look and takes that of the text before it. The positions of a selection
// count the same way (`TextPos`). Only a slice of the DOM is used, so the
// tests run it on a tiny fake.

import type { ParaSet, SlidePara, SpanSet, TextBody } from "../protocol";
import type { TextPos, TextRange } from "./text";

export interface RNode {
  readonly nodeType: number;
  readonly nodeName: string;
  readonly childNodes?: ArrayLike<RNode>;
  readonly data?: string;
  getAttribute?(name: string): string | null;
}

const ELEMENT = 1;
const TEXT = 3;
const BLOCKS = new Set(["DIV", "P", "LI", "H1", "H2", "H3", "BLOCKQUOTE"]);

const kids = (n: RNode): RNode[] => (n.childNodes ? Array.from(n.childNodes) : []);
const attr = (n: RNode, name: string): string | null => (n.nodeType === ELEMENT && n.getAttribute ? n.getAttribute(name) : null);
const isBlock = (n: RNode): boolean => n.nodeType === ELEMENT && BLOCKS.has(n.nodeName.toUpperCase());
const isBr = (n: RNode): boolean => n.nodeType === ELEMENT && n.nodeName.toUpperCase() === "BR";

type Token = { text: string; span: number | null; node: RNode; br: boolean };

/** The text and line breaks inside one paragraph element, in order, each with the span of the starting text it sits in. */
function tokens(p: RNode[], within: RNode | null): Token[] {
  const out: Token[] = [];
  const walk = (n: RNode, span: number | null) => {
    if (n.nodeType === TEXT) {
      const data = n.data ?? "";
      // A newline inside a text node is a line break too.
      if (data !== "") out.push({ text: data, span, node: n, br: false });
      return;
    }
    if (n.nodeType !== ELEMENT) return;
    if (isBr(n)) {
      // A break belongs to the text before it, so that text on both sides of it stays one span.
      out.push({ text: "\n", span: out.length ? out[out.length - 1]!.span : span, node: n, br: true });
      return;
    }
    const s = attr(n, "data-s");
    const next = s !== null && /^\d+$/.test(s) ? Number(s) : span;
    for (const c of kids(n)) walk(c, next);
  };
  for (const n of p) walk(n, null);
  void within;
  return out;
}

/** The paragraphs of the editable root: one per block child; loose inline nodes between blocks make one more. */
function paragraphs(root: RNode): { nodes: RNode[]; el: RNode | null }[] {
  const out: { nodes: RNode[]; el: RNode | null }[] = [];
  let loose: RNode[] = [];
  const flush = () => {
    if (loose.length) out.push({ nodes: loose, el: null });
    loose = [];
  };
  for (const c of kids(root)) {
    if (isBlock(c)) {
      flush();
      out.push({ nodes: kids(c), el: c });
    } else loose.push(c);
  }
  flush();
  return out;
}

/** The placeholder `<br>` a browser keeps at the end of a paragraph, so an empty last line stays open, counts nothing. */
function withoutPlaceholder(t: Token[]): Token[] {
  const last = t[t.length - 1];
  return last && last.br ? t.slice(0, -1) : t;
}

function clean(s: string): string {
  return s
    .replace(/[\r\0​]/g, "")
    .replace(/ /g, " ")
    .replace(/[\ud800-\udbff](?![\udc00-\udfff])|(?<![\ud800-\udbff])[\udc00-\udfff]/g, "�");
}

function spanLook(base: SlidePara | undefined, j: number | null): Omit<SpanSet, "t"> | null {
  const sp = base && j !== null ? base.spans[j] : undefined;
  if (!sp) return null;
  return {
    size: sp.size, b: !!sp.b, i: !!sp.i, u: !!sp.u, s: !!sp.s, va: sp.va ?? null, color: sp.color, bg: sp.bg ?? null,
    ...(sp.font !== undefined ? { font: sp.font } : {}), link: sp.link ?? null,
  };
}

/** What the editable root holds now, as the paragraphs of a `set_text`; `base` is the text the editor started from. */
export function readParas(root: RNode, base: TextBody): ParaSet[] {
  const paras: ParaSet[] = [];
  for (const { nodes, el } of paragraphs(root).slice(0, 2000)) {
    const pi = el ? attr(el, "data-p") : null;
    const bp = pi !== null && /^\d+$/.test(pi) ? base.paras[Number(pi)] : undefined;
    const toks = withoutPlaceholder(tokens(nodes, el));
    const spans: SpanSet[] = [];
    let lastRef: number | null | undefined;
    for (const tk of toks) {
      const t = clean(tk.text);
      if (t === "") continue;
      const prev = spans[spans.length - 1];
      if (prev && lastRef === tk.span) {
        prev.t += t;
        continue;
      }
      const look = spanLook(bp, tk.span);
      spans.push({ t, ...(look ?? {}) });
      lastRef = tk.span;
    }
    paras.push({
      ...(bp ? { align: bp.align, level: bp.level, list: bp.list ?? null } : {}),
      spans,
    });
  }
  if (paras.length === 0) paras.push({ spans: [] });
  return paras;
}

// Positions ---------------------------------------------------------------------------------------

/** The paragraph element's tokens by paragraph index, to count positions the way `readParas` reads. */
function paraTokens(root: RNode): Token[][] {
  return paragraphs(root).map((p) => withoutPlaceholder(tokens(p.nodes, p.el)));
}

/** Where a DOM point (a node and an offset into it) is in the text; null when it is not inside the root. */
export function positionOf(root: RNode, node: RNode, offset: number): TextPos | null {
  const ps = paragraphs(root);
  const toks = paraTokens(root);
  for (let pi = 0; pi < ps.length; pi++) {
    const para = ps[pi]!;
    const inside = (n: RNode): boolean => para.nodes.some((c) => c === n || contains(c, n)) || para.el === n;
    if (!inside(node)) continue;
    let o = 0;
    for (const tk of toks[pi]!) {
      if (tk.node === node) return { p: pi, o: o + (tk.br ? 0 : Math.min(offset, tk.text.length)) };
      if (contains(node, tk.node)) {
        // The point is an element holding the token; offset counts children.
        const idx = kids(node).findIndex((c) => c === tk.node || contains(c, tk.node));
        if (idx >= offset) return { p: pi, o };
      }
      o += tk.text.length;
    }
    return { p: pi, o };
  }
  return null;
}

function contains(a: RNode, b: RNode): boolean {
  for (const c of kids(a)) if (c === b || contains(c, b)) return true;
  return false;
}

/** The DOM point for a position: a text node and an offset, or an element and the number of children before the point. */
export function pointAt(root: RNode, pos: TextPos): { node: RNode; offset: number } | null {
  const ps = paragraphs(root);
  const p = ps[pos.p];
  if (!p) return null;
  const toks = paraTokens(root)[pos.p]!;
  let o = 0;
  for (const tk of toks) {
    const end = o + tk.text.length;
    if (!tk.br && tk.text.length > 0 && pos.o >= o && pos.o <= end) {
      return { node: tk.node, offset: pos.o - o };
    }
    if (tk.br && pos.o === o) {
      const parent = parentOf(root, tk.node);
      return parent ? { node: parent, offset: kids(parent).indexOf(tk.node) } : null;
    }
    o = end;
  }
  const el = p.el ?? root;
  return { node: el, offset: kids(el).length };
}

function parentOf(root: RNode, n: RNode): RNode | null {
  for (const c of kids(root)) {
    if (c === n) return root;
    const r = parentOf(c, n);
    if (r) return r;
  }
  return null;
}

/** The selection of a DOM `Range`-like pair of points as a range of text. */
export function rangeOf(root: RNode, a: { node: RNode; offset: number }, b: { node: RNode; offset: number }): TextRange | null {
  const from = positionOf(root, a.node, a.offset);
  const to = positionOf(root, b.node, b.offset);
  return from && to ? { from, to } : null;
}
