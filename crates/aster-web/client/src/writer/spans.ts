// The text of one paragraph as a list of spans, and the changes the contract
// makes to it (section 4, "Word documents"): text edits, look patches, joining
// and splitting. Positions are UTF-16 units of the paragraph's text; an object
// (a picture, a note mark) is the one character U+FFFC. No DOM here.

import type { Look, LookPatch, ParaView, Span, TextEdit } from "../protocol";

export const OBJ = "￼";

export const LOOK_KEYS = ["font", "size", "b", "i", "u", "s", "va", "color", "bg"] as const satisfies readonly (keyof Look)[];
type LookKey = (typeof LOOK_KEYS)[number];

export const spanLength = (s: Span): number => s.t.length;
export const textOf = (spans: readonly Span[]): string => spans.map((s) => s.t).join("");
export const lengthOf = (spans: readonly Span[]): number => spans.reduce((n, s) => n + s.t.length, 0);

/** Two values of one look field are the same: a missing flag is false, a missing colour is the automatic one. */
function sameField(key: LookKey, a: unknown, b: unknown): boolean {
  switch (key) {
    case "b": case "i": case "u": case "s": return (a ?? false) === (b ?? false);
    case "va": case "color": case "bg": return (a ?? null) === (b ?? null);
    default: return a === b;
  }
}

export const sameLook = (a: Look, b: Look): boolean => LOOK_KEYS.every((k) => sameField(k, a[k], b[k]));

/** What a span looks like: its paragraph's look with the span's own fields over it. */
export function effectiveLook(plook: Look, span: Span): Look {
  const out: Look = { ...plook };
  for (const k of LOOK_KEYS) if (k in span) (out as Record<string, unknown>)[k] = span[k];
  return out;
}

function sameSpanFormat(a: Span, b: Span): boolean {
  if (a.obj || b.obj) return false;
  if ((a.link ?? null) !== (b.link ?? null)) return false;
  return LOOK_KEYS.every((k) => (k in a) === (k in b) && sameField(k, a[k], b[k]));
}

/** Drop the fields a span gives that its paragraph's look says already, empty spans, and join neighbours that look alike. */
export function normalizeSpans(spans: readonly Span[], plook: Look): Span[] {
  const out: Span[] = [];
  for (const s of spans) {
    if (s.t === "") continue;
    const c: Span = { ...s };
    for (const k of LOOK_KEYS) if (k in c && sameField(k, c[k], plook[k])) delete c[k];
    const last = out[out.length - 1];
    if (last && sameSpanFormat(last, c)) last.t += c.t;
    else out.push(c);
  }
  return out;
}

/** The spans of [from, to). A span cut in two keeps its fields in both halves. */
export function sliceSpans(spans: readonly Span[], from: number, to: number): Span[] {
  const out: Span[] = [];
  let pos = 0;
  for (const s of spans) {
    const end = pos + s.t.length;
    if (end > from && pos < to) {
      const a = Math.max(from, pos) - pos;
      const b = Math.min(to, end) - pos;
      out.push(a === 0 && b === s.t.length ? { ...s } : { ...s, t: s.t.slice(a, b) });
    }
    pos = end;
    if (pos >= to) break;
  }
  return out;
}

/** The span that holds the character at index `i`, or undefined. */
function spanAtChar(spans: readonly Span[], i: number): Span | undefined {
  let pos = 0;
  for (const s of spans) {
    if (i >= pos && i < pos + s.t.length) return s;
    pos += s.t.length;
  }
  return undefined;
}

/** What text put in at `at` looks like (the contract: like the character before it; at the start like the one after; in an empty paragraph like the paragraph). */
export function inheritedFormat(spans: readonly Span[], at: number): Omit<Span, "t"> {
  const len = lengthOf(spans);
  const src = len === 0 ? undefined : spanAtChar(spans, at > 0 ? at - 1 : 0);
  if (!src) return {};
  const out: Omit<Span, "t"> = {};
  for (const k of LOOK_KEYS) if (k in src) (out as Record<string, unknown>)[k] = src[k];
  // It is part of a link only when the characters on both sides are part of that link.
  if (src.link && at > 0 && at < len && spanAtChar(spans, at)?.link === src.link) out.link = src.link;
  return out;
}

/** Apply edits (positions in the paragraph before them) to a paragraph's spans. */
export function applyTextEdits(spans: readonly Span[], plook: Look, edits: readonly TextEdit[]): Span[] {
  let cur: Span[] = spans.map((s) => ({ ...s }));
  // From the last edit to the first, so the positions of the ones before stay right.
  for (let i = edits.length - 1; i >= 0; i--) {
    const e = edits[i]!;
    const len = lengthOf(cur);
    const head = sliceSpans(cur, 0, e.at);
    const tail = sliceSpans(cur, e.at + e.del, len);
    const rest = [...head, ...tail];
    if (e.ins === "") {
      cur = rest;
      continue;
    }
    const format = inheritedFormat(rest, e.at);
    cur = [...head, { t: e.ins, ...format }, ...tail];
  }
  return normalizeSpans(cur, plook);
}

/** Change how the text from `from` to `to` looks. */
export function applyLookPatch(spans: readonly Span[], plook: Look, from: number, to: number, set: LookPatch): Span[] {
  const len = lengthOf(spans);
  const head = sliceSpans(spans, 0, from);
  const mid = sliceSpans(spans, from, to);
  const tail = sliceSpans(spans, to, len);
  for (const s of mid) {
    if (set.clear) for (const k of LOOK_KEYS) delete s[k];
    for (const k of ["b", "i", "u", "s", "va", "color", "bg", "font"] as const) {
      if (k in set) (s as Record<string, unknown>)[k] = set[k];
    }
    if (set.size !== undefined) s.size = Math.min(400, Math.max(1, Math.round(set.size * 2) / 2));
    if ("link" in set && !s.obj) {
      if (set.link) s.link = set.link;
      else delete s.link;
    }
  }
  return normalizeSpans([...head, ...mid, ...tail], plook);
}

/** The spans written against another paragraph look: the text keeps its appearance. */
export function rebaseSpans(spans: readonly Span[], from: Look, to: Look): Span[] {
  return normalizeSpans(
    spans.map((s) => {
      const eff = effectiveLook(from, s);
      const out: Span = { ...s };
      for (const k of LOOK_KEYS) {
        if (!sameField(k, eff[k], to[k])) (out as Record<string, unknown>)[k] = eff[k] ?? null;
        else delete out[k];
      }
      return out;
    }),
    to,
  );
}

/** The paragraph's text with an object as U+FFFC, line breaks and tabs as they are. */
export const paraText = (p: ParaView): string => textOf(p.spans);
export const paraLength = (p: ParaView): number => lengthOf(p.spans);

/** Whether every character in [from, to) satisfies `on`; false for an empty range. */
export function allChars(p: ParaView, from: number, to: number, on: (look: Look, span: Span) => boolean): boolean {
  if (to <= from) return false;
  let pos = 0;
  let seen = false;
  for (const s of p.spans) {
    const end = pos + s.t.length;
    if (end > from && pos < to) {
      seen = true;
      if (!on(effectiveLook(p.look, s), s)) return false;
    }
    pos = end;
  }
  return seen;
}

/** The look at one place, for the toolbar to show: the character before the place, or the one after at the start. */
export function lookAt(p: ParaView, at: number): { look: Look; span: Span | null } {
  const len = paraLength(p);
  if (len === 0) return { look: p.look, span: null };
  const s = spanAtChar(p.spans, at > 0 ? at - 1 : 0)!;
  return { look: effectiveLook(p.look, s), span: s };
}
