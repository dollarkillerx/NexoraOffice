// The Word editor's page as DOM: one element per block, built from the blocks
// (never from markup), and the way back from what the browser left in a
// paragraph to its text and to positions. The code here uses only a small
// slice of the DOM (the interfaces below) so the tests run it on a tiny fake.
//
// What a paragraph element holds, and what each part counts for in the
// paragraph's text (positions are UTF-16 units, see the contract):
//   <span data-k="s">   text of one span, its look as style; its own length
//   <br data-k="br">    a line break inside the paragraph; "\n", 1
//   <span data-k="obj"> a picture, a note mark or another object; U+FFFC, 1
//   <br data-k="fill">  keeps an empty line open; 0
// Text the browser puts anywhere else is counted too (it is still text), but
// the paragraph is then drawn again from the model ("foreign markup").

import type { BlockId, BlockView, Look, ParaView, Span, TableView, WriterObject, WriterPos } from "../protocol";
import { WriterDoc, tableOrigin } from "./doc";
import { OBJ, effectiveLook } from "./spans";

// The slice of the DOM used -----------------------------------------------------------------

export interface DNode {
  readonly nodeType: number;
  readonly nodeName: string;
  readonly parentNode: DElement | null;
  readonly nextSibling: DNode | null;
}
export interface DText extends DNode {
  data: string;
}
export interface DElement extends DNode {
  readonly childNodes: ArrayLike<DNode>;
  readonly firstChild: DNode | null;
  getAttribute(name: string): string | null;
  setAttribute(name: string, value: string): void;
  removeAttribute(name: string): void;
  appendChild(child: DNode): DNode;
  insertBefore(child: DNode, ref: DNode | null): DNode;
  removeChild(child: DNode): DNode;
}
export interface DFactory {
  createElement(tag: string): DElement;
  createTextNode(text: string): DText;
}

const ELEMENT = 1;
const TEXT = 3;

const isText = (n: DNode): n is DText => n.nodeType === TEXT;
const isElement = (n: DNode): n is DElement => n.nodeType === ELEMENT;
const kindOf = (n: DNode): string | null => (isElement(n) ? n.getAttribute("data-k") : null);
const isBreak = (n: DNode): boolean => isElement(n) && (kindOf(n) === "br" || (kindOf(n) === null && n.nodeName === "BR"));
const children = (e: DElement): DNode[] => Array.from(e.childNodes);

// Text and positions of a paragraph ------------------------------------------------------------

/** The paragraph's text as the DOM holds it: a break is "\n", an object is U+FFFC, a filler counts nothing. */
export function domText(node: DNode): string {
  if (isText(node)) return node.data;
  if (!isElement(node)) return "";
  const k = kindOf(node);
  if (k === "fill") return "";
  if (k === "obj") return OBJ;
  if (isBreak(node)) return "\n";
  let out = "";
  for (const c of children(node)) out += domText(c);
  return out;
}

/**
 * The text of a paragraph element. A plain `<br>` the browser leaves as the
 * last thing of an otherwise empty line is a placeholder, not a break.
 */
export function paragraphText(p: DElement): string {
  const kids = children(p);
  const text = kids.map(domText).join("");
  if (text === "\n" && kids.length === 1 && kids[0]!.nodeName === "BR" && kindOf(kids[0]!) === null) return "";
  return text;
}

const length = (n: DNode): number => domText(n).length;

function contains(root: DNode, node: DNode): boolean {
  for (let n: DNode | null = node; n; n = n.parentNode) if (n === root) return true;
  return false;
}

/** The offset into the text of `root` of a DOM point inside it; null when the point is not inside. */
export function offsetIn(root: DElement, node: DNode, offset: number): number | null {
  if (!contains(root, node)) return null;
  const go = (el: DNode): number => {
    if (el === node) {
      if (isText(el)) return Math.min(offset, el.data.length);
      if (isElement(el)) {
        if (kindOf(el) === "obj") return offset > 0 ? 1 : 0;
        return children(el).slice(0, offset).reduce((n, c) => n + length(c), 0);
      }
      return 0;
    }
    if (!isElement(el)) return 0;
    let acc = 0;
    for (const c of children(el)) {
      if (contains(c, node)) {
        if (kindOf(c) === "obj") return acc + (node === c ? (offset > 0 ? 1 : 0) : 0);
        return acc + go(c);
      }
      acc += length(c);
    }
    return acc;
  };
  return go(root);
}

/** A DOM point for a position in the paragraph's text, preferring the end of the text before it (typing there takes that text's look). */
export function placeIn(p: DElement, at: number): { node: DNode; offset: number } {
  const kids = children(p);
  if (length(p) === 0) return { node: p, offset: 0 };
  const find = (el: DElement, rest: number): { node: DNode; offset: number } | null => {
    let acc = 0;
    const list = children(el);
    for (let i = 0; i < list.length; i++) {
      const c = list[i]!;
      const len = length(c);
      if (isText(c)) {
        if (rest <= acc + len) return { node: c, offset: rest - acc };
      } else if (isElement(c)) {
        const k = kindOf(c);
        if (k === "fill") continue;
        if (k === "obj" || isBreak(c)) {
          if (rest === acc) return { node: el, offset: i };
        } else if (rest <= acc + len) {
          const r = find(c, rest - acc);
          if (r) return r;
        }
      }
      acc += len;
    }
    return null;
  };
  return find(p, at) ?? { node: p, offset: kids.length };
}

// Where a DOM point is in the document -------------------------------------------------------------

/** The paragraph element that holds a node, if any. */
export function paragraphOf(node: DNode): DElement | null {
  for (let n: DNode | null = node; n; n = n.parentNode) if (isElement(n) && kindOf(n) === "p") return n;
  return null;
}

function firstParagraph(node: DNode): DElement | null {
  if (isElement(node)) {
    if (kindOf(node) === "p") return node;
    for (const c of children(node)) {
      const r = firstParagraph(c);
      if (r) return r;
    }
  }
  return null;
}

function lastParagraph(node: DNode): DElement | null {
  if (isElement(node)) {
    if (kindOf(node) === "p") return node;
    const kids = children(node);
    for (let i = kids.length - 1; i >= 0; i--) {
      const r = lastParagraph(kids[i]!);
      if (r) return r;
    }
  }
  return null;
}

/** A DOM point as a position in a block of the document; a point between blocks goes to the nearest paragraph. */
export function positionOf(node: DNode, offset: number): WriterPos | null {
  const p = paragraphOf(node);
  if (p) {
    const at = offsetIn(p, node, offset);
    const id = p.getAttribute("data-id");
    return at === null || id === null ? null : { block: id, at: Math.min(at, paragraphText(p).length) };
  }
  if (!isElement(node)) return null;
  const kids = children(node);
  const after = kids[offset];
  if (after) {
    const q = firstParagraph(after);
    if (q) return { block: q.getAttribute("data-id") ?? "", at: 0 };
  }
  for (let i = Math.min(offset, kids.length) - 1; i >= 0; i--) {
    const q = lastParagraph(kids[i]!);
    if (q) return { block: q.getAttribute("data-id") ?? "", at: paragraphText(q).length };
  }
  return null;
}

/** The paragraph element with an id, searched from a root. */
export function findParagraph(root: DElement, id: BlockId): DElement | null {
  const go = (el: DElement): DElement | null => {
    for (const c of children(el)) {
      if (!isElement(c)) continue;
      if (kindOf(c) === "p") {
        if (c.getAttribute("data-id") === id) return c;
      } else {
        const r = go(c);
        if (r) return r;
      }
    }
    return null;
  };
  return go(root);
}

/** A DOM point for a position in the document. */
export function pointOf(root: DElement, pos: WriterPos): { node: DNode; offset: number } | null {
  const p = findParagraph(root, pos.block);
  return p ? placeIn(p, pos.at) : null;
}

// Looks as CSS -----------------------------------------------------------------------------------------

const COLOR = /^#[0-9a-fA-F]{6}$/;

/** Whether a "#rrggbb" fill is light enough for dark text. */
function isLight(hex: string): boolean {
  const n = parseInt(hex.slice(1), 16);
  return 0.299 * ((n >> 16) & 255) + 0.587 * ((n >> 8) & 255) + 0.114 * (n & 255) > 140;
}
const FONT_CHARS = /[^\p{L}\p{N} _.-]/gu;

/** A font name made safe to put in a style: letters, digits, spaces, underscore, dot and hyphen only. */
const cleanFont = (f: string): string => f.replace(FONT_CHARS, "").trim().slice(0, 60);

function lookCss(look: Look, base: Look | null): string[] {
  const css: string[] = [];
  const differs = <K extends keyof Look>(k: K, norm: (v: Look[K]) => unknown): boolean => base === null || norm(look[k]) !== norm(base[k]);
  const flag = (v: boolean | undefined) => v === true;
  if (look.font && differs("font", (v) => v ?? null)) {
    const f = cleanFont(look.font);
    if (f) css.push(`font-family:"${f}",sans-serif`);
  }
  if (look.size !== undefined && differs("size", (v) => v ?? null)) css.push(`font-size:${Math.max(1, Math.min(400, look.size))}pt`);
  if (differs("b", flag) && (base !== null || look.b)) css.push(`font-weight:${look.b ? 700 : 400}`);
  if (differs("i", flag) && (base !== null || look.i)) css.push(`font-style:${look.i ? "italic" : "normal"}`);
  const deco = [look.u ? "underline" : "", look.s ? "line-through" : ""].filter(Boolean).join(" ");
  const baseDeco = base ? [base.u ? "underline" : "", base.s ? "line-through" : ""].filter(Boolean).join(" ") : "";
  if (deco !== baseDeco || (base === null && deco)) css.push(`text-decoration:${deco || "none"}`);
  if (differs("va", (v) => v ?? null) && (base !== null || look.va)) {
    css.push(look.va === "sup" ? "vertical-align:super;font-size:smaller" : look.va === "sub" ? "vertical-align:sub;font-size:smaller" : "vertical-align:baseline");
  }
  if (differs("color", (v) => v ?? null) && (base !== null || look.color) && (look.color === null || look.color === undefined || COLOR.test(look.color))) {
    css.push(`color:${look.color ?? "inherit"}`);
  }
  if (differs("bg", (v) => v ?? null) && (base !== null || look.bg) && (look.bg === null || look.bg === undefined || COLOR.test(look.bg))) {
    css.push(`background-color:${look.bg ?? "transparent"}`);
  }
  return css;
}

const px = (n: number): string => `${Math.max(-2000, Math.min(2000, Math.round(n)))}px`;

function paragraphCss(p: ParaView): string {
  const css = lookCss(p.look, null);
  if (p.align) css.push(`text-align:${p.align}`);
  if (p.indent) {
    css.push(`margin-left:${px(p.indent.left)}`, `margin-right:${px(p.indent.right)}`, `text-indent:${px(p.indent.first)}`, `--w-first:${px(p.indent.first)}`);
  } else if (p.list) css.push(`margin-left:${px(28 + p.list.level * 24)}`);
  if (p.space) css.push(`margin-top:${px(p.space.before)}`, `margin-bottom:${px(p.space.after)}`);
  if (p.line && p.line > 0 && p.line < 10) css.push(`line-height:${p.line}`);
  return css.join(";");
}

/** The style of one span: the fields that differ from its paragraph's look. */
function spanCss(p: ParaView, s: Span): string {
  return lookCss(effectiveLook(p.look, s), p.look).join(";");
}

/** A link is drawn as a link only when its address is one the contract allows. */
export function safeHref(link: string | undefined): string | null {
  if (!link) return null;
  try {
    const u = new URL(link);
    return u.protocol === "http:" || u.protocol === "https:" || u.protocol === "mailto:" ? u.href : null;
  } catch {
    return null;
  }
}

// What a paragraph should look like, as tokens ----------------------------------------------------------

/** The parts of a paragraph in order, one token each (adjacent pieces of text with one style are one): used to tell whether the DOM still shows the model. */
export function modelTokens(p: ParaView): string[] {
  const out: string[] = [];
  const push = (key: string, text: string) => {
    const last = out[out.length - 1];
    if (last !== undefined && last.startsWith(`s|${key}|`)) out[out.length - 1] = last + text;
    else out.push(`s|${key}|${text}`);
  };
  for (const s of p.spans) {
    if (s.obj) {
      out.push(`o|${objKey(s.obj)}`);
      continue;
    }
    const key = `${spanCss(p, s)}|${safeHref(s.link) ?? ""}`;
    const parts = s.t.split("\n");
    parts.forEach((part, i) => {
      if (i > 0) out.push("br");
      if (part !== "") push(key, part);
    });
  }
  return out;
}

export function domTokens(p: DElement): string[] {
  const out: string[] = [];
  for (const c of children(p)) {
    const k = kindOf(c);
    if (k === "fill") continue;
    if (k === "obj") out.push(`o|${(c as DElement).getAttribute("data-obj") ?? ""}`);
    else if (isBreak(c)) out.push("br");
    else if (isText(c)) out.push(`?|${c.data}`);
    else if (isElement(c)) {
      const key = `${c.getAttribute("style") ?? ""}|${c.getAttribute("data-href") ?? ""}`;
      const text = domText(c);
      const inner = children(c);
      // Anything inside a span but its one text node is foreign.
      if (k !== "s" || inner.some((n) => !isText(n))) out.push(`?|${text}`);
      else if (text !== "") {
        const last = out[out.length - 1];
        if (last !== undefined && last.startsWith(`s|${key}|`)) out[out.length - 1] = last + text;
        else out.push(`s|${key}|${text}`);
      }
    }
  }
  return out;
}

/** Whether the paragraph element still shows exactly what the model has (nothing foreign, same text, same looks). */
export function showsModel(p: DElement, model: ParaView): boolean {
  const a = domTokens(p);
  const b = modelTokens(model);
  return a.length === b.length && a.every((t, i) => t === b[i]);
}

function objKey(o: WriterObject): string {
  return o.type === "picture" ? `picture:${o.media}:${o.width}x${o.height}` : `${o.type}:${o.label}`;
}

// Building elements ---------------------------------------------------------------------------------------

export type RenderEnv = {
  f: DFactory;
  /** Whether the person can type in table cells (a table box is not editable itself, its cells are). */
  editable: boolean;
  /** Where a picture of the document is fetched from. */
  media(media: string): string;
};

function el(f: DFactory, tag: string, attrs: Record<string, string> = {}): DElement {
  const e = f.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
  return e;
}

function renderObject(env: RenderEnv, o: WriterObject, style: string): DElement {
  const base = { "data-k": "obj", contenteditable: "false", "data-obj": objKey(o) };
  if (o.type === "picture") {
    const box = el(env.f, "span", { ...base, class: "w-obj w-pic", ...(style ? { style } : {}) });
    const w = Math.max(1, Math.min(4000, Math.round(o.width)));
    const h = Math.max(1, Math.min(4000, Math.round(o.height)));
    const img = el(env.f, "img", { src: env.media(o.media), alt: o.alt ?? "", width: String(w), height: String(h), draggable: "false", loading: "lazy" });
    box.appendChild(img);
    return box;
  }
  const chip = el(env.f, "span", { ...base, class: `w-obj w-chip w-${o.type}`, ...(style ? { style } : {}) });
  chip.appendChild(env.f.createTextNode(o.label));
  return chip;
}

/** Fill a paragraph element with its spans. */
export function fillParagraph(env: RenderEnv, e: DElement, p: ParaView): void {
  for (const c of children(e)) e.removeChild(c);
  let needsFill = true;
  for (const s of p.spans) {
    if (s.obj) {
      e.appendChild(renderObject(env, s.obj, spanCss(p, s)));
      needsFill = false;
      continue;
    }
    const css = spanCss(p, s);
    const href = safeHref(s.link);
    const parts = s.t.split("\n");
    parts.forEach((part, i) => {
      if (i > 0) e.appendChild(el(env.f, "br", { "data-k": "br" }));
      if (part === "") return;
      const span = el(env.f, "span", { "data-k": "s", ...(css ? { style: css } : {}), ...(href ? { "data-href": href, class: "w-link" } : {}) });
      span.appendChild(env.f.createTextNode(part));
      e.appendChild(span);
    });
    needsFill = needsFill && s.t === "";
  }
  const last = p.spans[p.spans.length - 1];
  // An empty paragraph, or one that ends in a line break, needs something to keep its last line open.
  if (p.spans.length === 0 || (last && !last.obj && last.t.endsWith("\n")) || needsFill) e.appendChild(el(env.f, "br", { "data-k": "fill" }));
}

export function renderParagraph(env: RenderEnv, p: ParaView, temp: boolean): DElement {
  const cls = ["w-p"];
  if (p.heading) cls.push(`w-h${Math.min(p.heading, 6)}`);
  if (p.list) cls.push("w-li");
  if (p.page_break) cls.push("w-pb");
  const style = paragraphCss(p);
  const e = el(env.f, "div", {
    "data-k": "p",
    "data-id": p.id,
    class: cls.join(" "),
    ...(style ? { style } : {}),
    ...(p.list ? { "data-label": p.list.label } : {}),
    ...(temp ? { "data-temp": "1" } : {}),
  });
  fillParagraph(env, e, p);
  return e;
}

// Keeping the page in step with the document --------------------------------------------------------------------

type Entry = { el: DElement; view: BlockView };

/**
 * Draws a WriterDoc into a root element and keeps it drawn: a block whose
 * view is the one drawn is left alone (its element, caret and all), a
 * changed paragraph is filled again, a table that is the one drawn (or a copy
 * made to change a cell of it) keeps its elements and has its cells brought up
 * to date, a table that was replaced is built again.
 */
export class WriterPage {
  private entries = new Map<BlockId, Entry>();
  /** Which paragraph ids are made here and not yet the server's (the editor does not let them be typed in). */
  isTemp: (id: BlockId) => boolean = () => false;

  constructor(private readonly env: RenderEnv) {}

  /** Draw `doc` into `root`; returns the ids of the paragraphs drawn again. */
  sync(root: DElement, doc: WriterDoc): BlockId[] {
    const redrawn: BlockId[] = [];
    this.syncList(root, doc.body, doc, redrawn);
    // Forget blocks that are gone.
    for (const id of [...this.entries.keys()]) if (!doc.has(id)) this.entries.delete(id);
    return redrawn;
  }

  /** The element drawn for a block, when there is one. */
  elementOf(id: BlockId): DElement | null {
    return this.entries.get(id)?.el ?? null;
  }

  /** The browser changed this paragraph itself and the DOM shows what the model now says: do not draw it again. */
  adopt(id: BlockId, doc: WriterDoc, e: DElement): void {
    const view = doc.get(id);
    if (view) this.entries.set(id, { el: e, view });
  }

  /** Throw away what is drawn (another document is shown). */
  reset(): void {
    this.entries.clear();
  }

  private syncList(parent: DElement, blocks: readonly BlockView[], doc: WriterDoc, redrawn: BlockId[]): void {
    const wanted: DElement[] = blocks.map((b) => this.blockElement(b, doc, redrawn));
    let ref: DNode | null = parent.firstChild;
    for (const w of wanted) {
      if (ref === w) ref = ref.nextSibling;
      else parent.insertBefore(w, ref);
    }
    while (ref) {
      const next: DNode | null = ref.nextSibling;
      parent.removeChild(ref);
      ref = next;
    }
  }

  private blockElement(b: BlockView, doc: WriterDoc, redrawn: BlockId[]): DElement {
    const old = this.entries.get(b.id);
    if (b.type === "p") {
      if (old && old.view === b) return old.el;
      const e = renderParagraph(this.env, b, this.isTemp(b.id));
      this.entries.set(b.id, { el: e, view: b });
      redrawn.push(b.id);
      return e;
    }
    // The table that is drawn, or a copy made to change a cell of it, keeps its elements (and so the person's focus): only the blocks in its cells are brought up to date.
    if (old && old.view.type === "table" && tableOrigin(old.view) === tableOrigin(b) && this.syncCells(old.el, b, doc, redrawn)) {
      this.entries.set(b.id, { el: old.el, view: b });
      return old.el;
    }
    const e = this.renderTable(b, doc, redrawn);
    this.entries.set(b.id, { el: e, view: b });
    return e;
  }

  /** Bring the blocks in the cells of a drawn table up to date; false when the drawn table does not have the shape of the model (it is drawn again). */
  private syncCells(box: DElement, t: TableView, doc: WriterDoc, redrawn: BlockId[]): boolean {
    const table = children(box).find(isElement);
    const body = table ? children(table).filter(isElement).find((c) => c.nodeName === "TBODY") : undefined;
    if (!body) return false;
    const trs = children(body).filter(isElement);
    if (trs.length !== t.rows.length) return false;
    const pairs: [DElement, TableView["rows"][number]["cells"][number]][] = [];
    for (let r = 0; r < trs.length; r++) {
      const tds = children(trs[r]!).filter(isElement);
      const cells = t.rows[r]!.cells.filter((c) => c.merge !== "cont");
      if (tds.length !== cells.length) return false;
      cells.forEach((c, i) => pairs.push([tds[i]!, c]));
    }
    for (const [td, cell] of pairs) this.syncList(td, cell.blocks, doc, redrawn);
    return true;
  }

  private renderTable(t: TableView, doc: WriterDoc, redrawn: BlockId[]): DElement {
    const f = this.env.f;
    const box = el(f, "div", { "data-k": "table", "data-id": t.id, class: "w-tablebox", contenteditable: "false" });
    const total = t.cols.reduce((n, w) => n + Math.max(1, Math.round(w)), 0);
    const table = el(f, "table", { class: "w-table", style: `width:${Math.min(total, 20000)}px` });
    const colgroup = el(f, "colgroup");
    for (const w of t.cols) colgroup.appendChild(el(f, "col", { style: `width:${total > 0 ? Math.max(1, Math.round(w)) : 100}px` }));
    table.appendChild(colgroup);
    const body = el(f, "tbody");
    for (const row of t.rows) {
      const tr = el(f, "tr", row.height ? { style: `height:${px(row.height)}` } : {});
      for (const cell of row.cells) {
        if (cell.merge === "cont") continue;
        const css: string[] = [];
        if (cell.bg && COLOR.test(cell.bg)) {
          // Text of automatic colour reads on the fill, as in Word: dark on a light fill, light on a dark one, in either theme.
          css.push(`background-color:${cell.bg}`, `color:${isLight(cell.bg) ? "#111111" : "#ffffff"}`);
        }
        if (cell.valign) css.push(`vertical-align:${cell.valign}`);
        borders(cell.borders, css);
        const td = el(f, "td", { "data-k": "cell", contenteditable: this.env.editable ? "true" : "false", ...(css.length ? { style: css.join(";") } : {}) });
        if (cell.span && cell.span > 1) td.setAttribute("colspan", String(Math.min(cell.span, 1000)));
        if (cell.merge === "start") td.setAttribute("rowspan", String(rowSpanOf(t, row, cell)));
        this.syncList(td, cell.blocks, doc, redrawn);
        tr.appendChild(td);
      }
      body.appendChild(tr);
    }
    table.appendChild(body);
    box.appendChild(table);
    return box;
  }
}

function borders(b: readonly (({ width: number; color: string }) | null)[] | undefined, css: string[]): void {
  if (!b) return;
  ["top", "right", "bottom", "left"].forEach((side, i) => {
    const line = b[i];
    if (line === undefined) return;
    if (line === null) css.push(`border-${side}:none`);
    else if (COLOR.test(line.color)) css.push(`border-${side}:${Math.max(0, Math.min(20, line.width))}px solid ${line.color}`);
  });
}

/** How many rows a cell that starts a vertical merge covers: itself and the `cont` cells below it in the same column. */
function rowSpanOf(t: TableView, row: TableView["rows"][number], cell: TableView["rows"][number]["cells"][number]): number {
  const ri = t.rows.indexOf(row);
  let col = 0;
  for (const c of row.cells) {
    if (c === cell) break;
    col += c.span ?? 1;
  }
  let n = 1;
  for (let r = ri + 1; r < t.rows.length; r++) {
    let at = 0;
    let found: TableView["rows"][number]["cells"][number] | null = null;
    for (const c of t.rows[r]!.cells) {
      if (at === col) {
        found = c;
        break;
      }
      at += c.span ?? 1;
    }
    if (found && found.merge === "cont") n++;
    else break;
  }
  return n;
}

/** The ids of the paragraphs of a view, for tests and the editor. */
export function paragraphIdsOf(b: BlockView): BlockId[] {
  if (b.type === "p") return [b.id];
  return b.rows.flatMap((r) => r.cells.flatMap((c) => c.blocks.flatMap(paragraphIdsOf)));
}
