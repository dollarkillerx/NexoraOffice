// The text rules of section 4 of protocol.md ("Text"): edit lists in normal
// form, applying them, moving one list through another (what the server and
// every client do with concurrent changes), joining two lists into one and
// turning one round. Positions count UTF-16 code units. Pure functions; no
// DOM and no network. `text-vectors.json` next to the protocol holds the cases
// ot.test.ts runs.

import type { TextEdit } from "../protocol";

export type Edit = TextEdit;

/** A caret or a selection in a text field: where it started and where the caret is (the head may be before the anchor). */
export type Selection = { anchor: number; head: number };

/** One piece of the walk over a text: keep some units, take some out, or put some in. */
type Step = { k: "keep"; n: number } | { k: "del"; n: number } | { k: "ins"; s: string };

/**
 * Normal form: no empty edit, rising order, and edits that touch (the next
 * `at` is not above the end of the one before) are one edit. A list that
 * overlaps is not valid input; the result is only meaningful for valid ones.
 */
export function normalize(edits: readonly Edit[]): Edit[] {
  const out: Edit[] = [];
  for (const e of edits) {
    if (e.del === 0 && e.ins === "") continue;
    const last = out[out.length - 1];
    if (last && e.at <= last.at + last.del) {
      last.del += e.del + (e.at - (last.at + last.del));
      last.ins += e.ins;
    } else {
      out.push({ at: e.at, del: e.del, ins: e.ins });
    }
  }
  return out;
}

export function applyEdits(text: string, edits: readonly Edit[]): string {
  let out = "";
  let pos = 0;
  for (const e of edits) {
    out += text.slice(pos, e.at) + e.ins;
    pos = e.at + e.del;
  }
  return out + text.slice(pos);
}

/** The walk of an op over the text it was made on; the rest of the text after the last step is kept. */
function toSteps(edits: readonly Edit[]): Step[] {
  const steps: Step[] = [];
  let pos = 0;
  for (const e of edits) {
    if (e.at > pos) steps.push({ k: "keep", n: e.at - pos });
    if (e.ins !== "") steps.push({ k: "ins", s: e.ins });
    if (e.del > 0) steps.push({ k: "del", n: e.del });
    pos = e.at + e.del;
  }
  return steps;
}

/** Steps back to an edit list in normal form: positions are in the text the steps start from. */
function fromSteps(steps: readonly Step[]): Edit[] {
  const out: Edit[] = [];
  let pos = 0;
  let cur: Edit | null = null;
  const flush = () => {
    if (cur && (cur.del > 0 || cur.ins !== "")) out.push(cur);
    cur = null;
  };
  for (const s of steps) {
    if (s.k === "keep") {
      flush();
      pos += s.n;
    } else {
      cur ??= { at: pos, del: 0, ins: "" };
      if (s.k === "ins") cur.ins += s.s;
      else {
        cur.del += s.n;
        pos += s.n;
      }
    }
  }
  flush();
  return normalize(out);
}

/** A cursor over steps that hands out pieces of the step it is on. */
class Walk {
  private i = 0;
  private used = 0;
  constructor(private readonly steps: readonly Step[]) {}

  /** The step being worked on, with what is left of it; null when the walk is over (the rest is kept). */
  peek(): Step | null {
    const s = this.steps[this.i];
    if (!s) return null;
    if (s.k === "ins") return this.used === 0 ? s : { k: "ins", s: s.s.slice(this.used) };
    return { k: s.k, n: s.n - this.used };
  }

  /** Use `n` units of the current step (the whole of an insertion when `n` is omitted). */
  take(n?: number): void {
    const s = this.steps[this.i]!;
    const left = s.k === "ins" ? s.s.length - this.used : s.n - this.used;
    const use = n === undefined ? left : Math.min(n, left);
    this.used += use;
    if (this.used >= (s.k === "ins" ? s.s.length : s.n)) {
      this.i += 1;
      this.used = 0;
    }
  }
}

/**
 * `first` was applied first and `second` was made on the same text. Returns
 * `second` moved through `first` (what the server applies) and `first` moved
 * through `second` (what a client that holds `second` applies). Where both put
 * text in at one place, `first`'s text stands first.
 */
export function transform(first: readonly Edit[], second: readonly Edit[]): { firstMoved: Edit[]; secondMoved: Edit[] } {
  const b = new Walk(toSteps(first));
  const a = new Walk(toSteps(second));
  const bOut: Step[] = [];
  const aOut: Step[] = [];
  for (;;) {
    const bs = b.peek();
    const as = a.peek();
    if (!bs && !as) break;
    if (bs?.k === "ins") {
      bOut.push({ k: "ins", s: bs.s });
      aOut.push({ k: "keep", n: bs.s.length });
      b.take();
    } else if (as?.k === "ins") {
      aOut.push({ k: "ins", s: as.s });
      bOut.push({ k: "keep", n: as.s.length });
      a.take();
    } else {
      // Both next steps keep or take out (a finished walk keeps everything).
      const bn = bs ? (bs as { n: number }).n : Infinity;
      const an = as ? (as as { n: number }).n : Infinity;
      const n = Math.min(bn, an);
      const bk = bs ? bs.k : "keep";
      const ak = as ? as.k : "keep";
      if (bk === "keep" && ak === "keep") {
        bOut.push({ k: "keep", n });
        aOut.push({ k: "keep", n });
      } else if (bk === "del" && ak === "keep") {
        bOut.push({ k: "del", n });
      } else if (bk === "keep" && ak === "del") {
        aOut.push({ k: "del", n });
      }
      if (bs) b.take(n);
      if (as) a.take(n);
    }
  }
  return { firstMoved: fromSteps(bOut), secondMoved: fromSteps(aOut) };
}

/** One edit list that does `a` and then `b` (made on the text after `a`). */
export function compose(a: readonly Edit[], b: readonly Edit[]): Edit[] {
  const wa = new Walk(toSteps(a));
  const wb = new Walk(toSteps(b));
  const out: Step[] = [];
  for (;;) {
    const as = wa.peek();
    const bs = wb.peek();
    if (!as && !bs) break;
    if (as?.k === "del") {
      // Taken out of the original text before `b` ever sees it.
      out.push({ k: "del", n: as.n });
      wa.take();
    } else if (bs?.k === "ins") {
      out.push({ k: "ins", s: bs.s });
      wb.take();
    } else {
      // `b` keeps or takes out text of the text after `a`: what `a` kept or put in.
      const an = as ? (as as { n?: number; s?: string }).n ?? (as as { s: string }).s.length : Infinity;
      const bn = bs ? (bs as { n: number }).n : Infinity;
      const n = Math.min(an, bn);
      const bk = bs ? bs.k : "keep";
      if (!as || as.k === "keep") {
        out.push({ k: bk === "del" ? "del" : "keep", n });
      } else if (as.k === "ins" && bk === "keep") {
        out.push({ k: "ins", s: as.s.slice(0, n) });
      }
      // An insertion of `a` that `b` takes out again leaves nothing.
      if (as) wa.take(n);
      if (bs) wb.take(n);
    }
  }
  return fromSteps(out);
}

/** The edits that give `text` back after `edits` were applied to it; their positions are in the text after `edits`. */
export function invert(text: string, edits: readonly Edit[]): Edit[] {
  const out: Edit[] = [];
  let shift = 0;
  for (const e of edits) {
    out.push({ at: e.at + shift, del: e.ins.length, ins: text.slice(e.at, e.at + e.del) });
    shift += e.ins.length - e.del;
  }
  return normalize(out);
}

/**
 * Where a position goes when `edits` are applied. A position inside text that
 * is taken out goes to the end of what replaces it. A position at the very
 * place where text is put in stays before it, unless `after` is set.
 */
export function mapPosition(pos: number, edits: readonly Edit[], after = false): number {
  let shift = 0;
  for (const e of edits) {
    if (pos < e.at || (pos === e.at && e.del === 0 && !after)) break;
    if (pos >= e.at + e.del) shift += e.ins.length - e.del;
    else return e.at + shift + e.ins.length;
  }
  return pos + shift;
}

/** Where the end of the last edit lands in the text after `edits`: a good place for the caret after an undo. */
export function endOfEdits(edits: readonly Edit[]): number {
  let shift = 0;
  let end = 0;
  for (const e of edits) {
    end = e.at + shift + e.ins.length;
    shift += e.ins.length - e.del;
  }
  return end;
}

/** True when the string has half of a surrogate pair, which the protocol does not allow in a change. */
export function hasLoneSurrogate(s: string): boolean {
  return /[\uD800-\uDBFF](?![\uDC00-\uDFFF])|(?<![\uD800-\uDBFF])[\uDC00-\uDFFF]/.test(s);
}

/** How many units an edit list puts in and takes out (for the status of a change). */
export function sizeOf(edits: readonly Edit[]): { added: number; removed: number } {
  let added = 0;
  let removed = 0;
  for (const e of edits) {
    added += e.ins.length;
    removed += e.del;
  }
  return { added, removed };
}
