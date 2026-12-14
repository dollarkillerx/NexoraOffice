// The text of a shape as the person sees and changes it: how a `set_text`
// (paragraphs of spans, fields absent where the text keeps its look) turns the
// old text into the new one by the server's own rule of what stayed, and the
// plain pieces the editor needs (formatting a range, list marks, the safe
// links). No DOM and no React in here.

import type { ParaSet, SlidePara, SlideSpan, SpanSet, TextBody } from "../protocol";

export const DEFAULT_SIZE = 18;
export const DEFAULT_COLOR = "#262626";
export const INSETS: [number, number, number, number] = [9.6, 4.8, 9.6, 4.8];
/** Width of one level of a list, CSS pixels. */
export const LEVEL_STEP = 27;
/** Points to CSS pixels. */
export const PT = 96 / 72;

/** Separates paragraphs where a text is one string; it cannot occur in a text (`\r` is refused). */
const SEP = "\r";

export type Look = Omit<SlideSpan, "t">;

export function paraPlain(p: SlidePara): string {
  let s = "";
  for (const sp of p.spans) s += sp.t;
  return s;
}

export function bodyPlain(b: TextBody): string {
  return b.paras.map(paraPlain).join("\n");
}

export function bodyIsEmpty(b: TextBody): boolean {
  return b.paras.every((p) => p.spans.every((s) => s.t === ""));
}

/** A link address a page may use: only http, https and mailto. */
export function safeLink(address: string | undefined): string | null {
  if (!address) return null;
  try {
    const u = new URL(address);
    return u.protocol === "http:" || u.protocol === "https:" || u.protocol === "mailto:" ? u.href : null;
  } catch {
    return null;
  }
}

export function listMetrics(level: number, list: SlidePara["list"]): { margin: number; indent: number } {
  return list ? { margin: LEVEL_STEP * (level + 1), indent: -LEVEL_STEP } : { margin: LEVEL_STEP * level, indent: 0 };
}

export function emptyPara(size = DEFAULT_SIZE, over: Partial<SlidePara> = {}): SlidePara {
  return { align: "left", level: 0, margin: 0, indent: 0, spans: [], end_size: size, ...over };
}

/** A text body of `text` ("\n" between paragraphs) in one look. */
export function plainBody(text: string, look: Partial<Look> = {}, over: Partial<TextBody> = {}, para: Partial<SlidePara> = {}): TextBody {
  const size = look.size ?? DEFAULT_SIZE;
  const full: Look = { size, color: DEFAULT_COLOR, ...look };
  const lines = text === "" ? [""] : text.split("\n");
  return {
    insets: [...INSETS], anchor: "top", wrap: true,
    paras: lines.map((l) => emptyPara(size, { ...para, spans: l === "" ? [] : [{ t: l, ...full }] })),
    ...over,
  };
}

const isLow = (c: number) => c >= 0xdc00 && c <= 0xdfff;

/** Number the paragraphs of numbered lists again, level by level, and give marks to bullets. */
export function renumber(paras: SlidePara[]): SlidePara[] {
  const counters: number[] = [];
  let changed = false;
  const out = paras.map((p) => {
    let mark: string | undefined;
    if (p.list === "number") {
      counters.length = Math.min(counters.length, p.level + 1);
      while (counters.length <= p.level) counters.push(0);
      counters[p.level] = (counters[p.level] ?? 0) + 1;
      mark = `${counters[p.level]}.`;
    } else {
      counters.length = Math.min(counters.length, p.level);
      if (p.list === "bullet") mark = p.mark && p.mark !== "" && !/^\d/.test(p.mark) ? p.mark : "•";
    }
    if (mark === p.mark) return p;
    changed = true;
    const { mark: _old, ...rest } = p;
    return mark === undefined ? rest : { ...rest, mark };
  });
  return changed ? out : paras;
}

type Src = { look: Look; para: number };

/**
 * The text after a `set_text`: what the server does with it, as far as the
 * client can tell without asking. The longest common start and end of the old
 * and the new text of the shape stay as they were; new text takes the look of
 * the text before it; fields that are present are set on top.
 */
export function applySetText(body: TextBody, sets: readonly ParaSet[]): TextBody {
  // The old text as one string, with the look and paragraph of each unit.
  let old = "";
  const srcs: Src[] = [];
  body.paras.forEach((p, pi) => {
    if (pi > 0) {
      const prev = body.paras[pi - 1]!;
      const last = prev.spans[prev.spans.length - 1];
      srcs.push({ look: last ? lookOf(last) : endLook(prev), para: pi - 1 });
      old += SEP;
    }
    if (p.spans.length === 0) return;
    for (const sp of p.spans) {
      const l = lookOf(sp);
      for (let i = 0; i < sp.t.length; i++) srcs.push({ look: l, para: pi });
      old += sp.t;
    }
  });
  const lastPara = body.paras.length - 1;
  const lastP = body.paras[lastPara]!;
  const lastSpan = lastP.spans[lastP.spans.length - 1];
  srcs.push({ look: lastSpan ? lookOf(lastSpan) : endLook(lastP), para: lastPara }); // the end of the text

  let next = "";
  const starts: number[] = [];
  sets.forEach((ps, k) => {
    if (k > 0) next += SEP;
    starts.push(next.length);
    for (const sp of ps.spans) next += sp.t;
  });

  let p = 0;
  const max = Math.min(old.length, next.length);
  while (p < max && old.charCodeAt(p) === next.charCodeAt(p)) p++;
  if (p > 0 && p < next.length && isLow(next.charCodeAt(p))) p--;
  let s = 0;
  while (s < max - p && old.charCodeAt(old.length - 1 - s) === next.charCodeAt(next.length - 1 - s)) s++;
  if (s > 0 && isLow(next.charCodeAt(next.length - s))) s--;

  const srcIndex = (i: number): number => {
    if (i < p) return i;
    if (i >= next.length - s) return old.length - (next.length - i);
    return p > 0 ? p - 1 : 0;
  };
  const srcAt = (i: number): Src => srcs[Math.min(srcIndex(i), srcs.length - 1)]!;

  const paras: SlidePara[] = sets.map((ps, k) => {
    const st = starts[k]!;
    const src = srcAt(st);
    const oldPara = body.paras[Math.min(src.para, lastPara)]!;
    const align = ps.align ?? oldPara.align;
    const level = ps.level ?? oldPara.level;
    const list = ps.list === undefined ? oldPara.list : ps.list === null ? undefined : ps.list;
    const metrics = ps.level !== undefined || ps.list !== undefined ? listMetrics(level, list) : { margin: oldPara.margin, indent: oldPara.indent };
    const base: SlidePara = { ...oldPara, align, level, ...metrics, spans: [] };
    delete base.list;
    delete base.mark;
    if (list) {
      base.list = list;
      if (oldPara.mark && oldPara.list === list) base.mark = oldPara.mark;
    }
    const spans: SlideSpan[] = [];
    let at = st;
    for (const sp of ps.spans) {
      // Cut the span where the old looks change.
      let i = 0;
      while (i < sp.t.length) {
        const here = srcAt(at + i);
        let j = i + 1;
        while (j < sp.t.length && srcAt(at + j).look === here.look) j++;
        spans.push(setLook({ t: sp.t.slice(i, j), ...here.look }, sp));
        i = j;
      }
      at += sp.t.length;
    }
    const merged = mergeSpans(spans);
    if (merged.length === 0) {
      const at0 = srcAt(Math.max(0, Math.min(st, next.length)));
      return { ...base, spans: [], end_size: at0.look.size || oldPara.end_size };
    }
    return { ...base, spans: merged, end_size: merged[merged.length - 1]!.size };
  });
  return { ...body, paras: renumber(paras) };
}

function lookOf(sp: SlideSpan): Look {
  const { t: _t, ...look } = sp;
  return look;
}

function endLook(p: SlidePara): Look {
  return { size: p.end_size, color: DEFAULT_COLOR };
}

/** Fields of a `SpanSet` that are present are set; `null` and `false` take a field away. */
function setLook(sp: SlideSpan, set: SpanSet | Omit<SpanSet, "t">): SlideSpan {
  const out: SlideSpan = { ...sp };
  if (set.size !== undefined) out.size = set.size;
  if (set.color !== undefined) out.color = set.color;
  if (set.font !== undefined) out.font = set.font;
  for (const k of ["b", "i", "u", "s"] as const) {
    const v = set[k];
    if (v === true) out[k] = true;
    else if (v === false) delete out[k];
  }
  if (set.va !== undefined) {
    if (set.va === null) delete out.va;
    else out.va = set.va;
  }
  if (set.bg !== undefined) {
    if (set.bg === null) delete out.bg;
    else out.bg = set.bg;
  }
  if (set.link !== undefined) {
    if (set.link === null) delete out.link;
    else out.link = set.link;
  }
  return out;
}

const LOOK_KEYS = ["size", "b", "i", "u", "s", "va", "color", "bg", "font", "link"] as const;

export function sameLook(a: Look, b: Look): boolean {
  return LOOK_KEYS.every((k) => a[k] === b[k]);
}

export function mergeSpans(spans: SlideSpan[]): SlideSpan[] {
  const out: SlideSpan[] = [];
  for (const sp of spans) {
    if (sp.t === "") continue;
    const last = out[out.length - 1];
    if (last && sameLook(last, sp)) out[out.length - 1] = { ...last, t: last.t + sp.t };
    else out.push(sp);
  }
  return out;
}

/** The text as `ParaSet`s that say everything: what a client sends to change looks. */
export function toParaSets(body: TextBody): ParaSet[] {
  return body.paras.map((p) => ({
    align: p.align, level: p.level, list: p.list ?? null,
    spans: p.spans.map((sp) => ({
      t: sp.t, size: sp.size, b: !!sp.b, i: !!sp.i, u: !!sp.u, s: !!sp.s, va: sp.va ?? null, color: sp.color,
      bg: sp.bg ?? null, ...(sp.font !== undefined ? { font: sp.font } : {}), link: sp.link ?? null,
    })),
  }));
}

/** A place in the text of a shape: paragraph, and UTF-16 units into its text (a line break counts one). */
export type TextPos = { p: number; o: number };
export type TextRange = { from: TextPos; to: TextPos };

const before = (a: TextPos, b: TextPos) => a.p < b.p || (a.p === b.p && a.o < b.o);

export function orderRange(r: TextRange): TextRange {
  return before(r.to, r.from) ? { from: r.to, to: r.from } : r;
}

/** Set the look of the units in `range` (the whole text when null); spans are cut where it starts and ends. */
export function formatBody(body: TextBody, range: TextRange | null, set: Omit<SpanSet, "t">): TextBody {
  const r = range ? orderRange(range) : null;
  const paras = body.paras.map((p, pi) => {
    if (r && (pi < r.from.p || pi > r.to.p)) return p;
    const from = r && pi === r.from.p ? r.from.o : 0;
    const to = r && pi === r.to.p ? r.to.o : Infinity;
    if (p.spans.length === 0) {
      // An empty paragraph: its line height is the look.
      return !r || (from === 0) ? { ...p, end_size: set.size ?? p.end_size } : p;
    }
    const spans: SlideSpan[] = [];
    let at = 0;
    for (const sp of p.spans) {
      const a = Math.max(from - at, 0);
      const b = Math.min(to - at, sp.t.length);
      if (b <= a) spans.push(sp);
      else {
        if (a > 0) spans.push({ ...sp, t: sp.t.slice(0, a) });
        spans.push(setLook({ ...sp, t: sp.t.slice(a, b) }, set));
        if (b < sp.t.length) spans.push({ ...sp, t: sp.t.slice(b) });
      }
      at += sp.t.length;
    }
    const merged = mergeSpans(spans);
    return { ...p, spans: merged, end_size: merged.length ? merged[merged.length - 1]!.size : p.end_size };
  });
  return { ...body, paras };
}

/** Change paragraph settings of the paragraphs `range` touches (all of them when null). */
export function formatParas(body: TextBody, range: TextRange | null, set: { align?: SlidePara["align"]; list?: "bullet" | "number" | null; level?: number }): TextBody {
  const r = range ? orderRange(range) : null;
  const paras = body.paras.map((p, pi) => {
    if (r && (pi < r.from.p || pi > r.to.p)) return p;
    const level = set.level ?? p.level;
    const list = set.list === undefined ? p.list : set.list === null ? undefined : set.list;
    const out: SlidePara = { ...p, align: set.align ?? p.align, level, ...(set.level !== undefined || set.list !== undefined ? listMetrics(level, list) : {}) };
    delete out.list;
    delete out.mark;
    if (list) out.list = list;
    return out;
  });
  return { ...body, paras: renumber(paras) };
}

/** The look all of the text shares in one field, or undefined when it differs (for the toolbar's state). */
export function sharedLook<K extends keyof Look>(body: TextBody, key: K, range: TextRange | null): Look[K] | undefined {
  const r = range ? orderRange(range) : null;
  let value: Look[K] | undefined;
  let seen = false;
  for (let pi = 0; pi < body.paras.length; pi++) {
    if (r && (pi < r.from.p || pi > r.to.p)) continue;
    const p = body.paras[pi]!;
    const from = r && pi === r.from.p ? r.from.o : 0;
    const to = r && pi === r.to.p ? r.to.o : Infinity;
    let at = 0;
    for (const sp of p.spans) {
      const overlaps = at < Math.max(to, from + 1) && at + sp.t.length > from;
      if (overlaps) {
        if (seen && value !== sp[key]) return undefined;
        value = sp[key];
        seen = true;
      }
      at += sp.t.length;
    }
  }
  return value;
}
