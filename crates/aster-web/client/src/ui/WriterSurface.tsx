// The page of a Word document: one contenteditable element with one element
// per block (writer/dom.ts builds them). Typing and deleting inside a
// paragraph are left to the browser and read back afterwards as the
// difference between the paragraph's text and the model's (so input methods,
// spell-checking and the phone's keyboard work as they do anywhere). Return,
// Backspace and Delete at an edge, a selection over several paragraphs, paste,
// cut and every formatting command are taken over in `beforeinput` or in the
// key handler and made into changes by writer/edits.ts. Nothing is drawn while
// an input method is composing. Other people's carets are drawn over the page.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { isFresh, nextFade, trackCarets, type SeenCaret } from "../md/carets";
import type { WriterSession } from "../store/writerSession";
import { isTempId } from "../store/writerSession";
import type { WriterStore } from "../store/writerStore";
import { valueDiff } from "../text/diff";
import type { WriterCommands } from "../writer/commands";
import {
  WriterPage, paragraphOf, paragraphText, pointOf, positionOf, showsModel, type DElement, type DFactory,
} from "../writer/dom";
import * as E from "../writer/edits";
import { isCollapsed, sameSel, type WSelection } from "../writer/position";
import { useSelector } from "./hooks";

type Props = {
  store: WriterStore;
  session: WriterSession;
  commands: WriterCommands;
  /** Where a picture of the document is fetched from. */
  media: (media: string) => string;
  /** The width of the text column, CSS pixels. */
  textWidth: number;
  /** The width of the page and of its side margin: the text column is as wide as `textWidth` when the screen has room for the whole page, and the margins shrink before it does. */
  pageWidth: number;
  marginX: number;
  phone: boolean;
  /** Cmd/Ctrl+K: ask for a link address. */
  onLink: () => void;
  label: string;
  /** Filled with a function that puts the focus back on the page, at the person's selection. */
  focusRef: React.MutableRefObject<(() => void) | null>;
};

type Mark = {
  id: string;
  name: string;
  color: string;
  caret: { x: number; y: number; h: number } | null;
  rects: { x: number; y: number; w: number; h: number }[];
  named: boolean;
};

const factory: DFactory = {
  createElement: (tag) => document.createElement(tag) as unknown as DElement,
  createTextNode: (text) => document.createTextNode(text) as unknown as ReturnType<DFactory["createTextNode"]>,
};

const asDom = (n: unknown): Node => n as Node;

/** Stands for the live document in `drawnDoc`. */
const LIVE = {};

export function WriterSurface({ store, session, commands, media, textWidth, pageWidth, marginX, phone, onLink, label, focusRef }: Props) {
  const root = useRef<HTMLDivElement>(null);
  const wrap = useRef<HTMLDivElement>(null);
  const composing = useRef(false);
  const suspended = useRef(false);
  const dirty = useRef(false);
  const drawnDoc = useRef<object | null>(null);
  const readOnly = useSelector(store, (s) => s.readOnly);
  const page = useMemo(() => new WriterPage({ f: factory, editable: !readOnly, media }), [readOnly, media]);
  const [marks, setMarks] = useState<Mark[]>([]);
  const seen = useRef<Map<string, SeenCaret>>(new Map());
  const [now, setNow] = useState(() => Date.now());

  const rootEl = (): DElement | null => (root.current as unknown as DElement | null);

  /** The person's selection as the DOM has it, in positions of the document; null when it is not in the page. */
  const readSelection = useCallback((): WSelection | null => {
    const el = root.current;
    const s = document.getSelection();
    if (!el || !s || s.rangeCount === 0 || !s.anchorNode || !s.focusNode) return null;
    if (!el.contains(s.anchorNode) || !el.contains(s.focusNode)) return null;
    const a = positionOf(s.anchorNode as never, s.anchorOffset);
    const h = positionOf(s.focusNode as never, s.focusOffset);
    return a && h ? { anchor: a, head: h } : null;
  }, []);

  const hasFocus = (): boolean => !!root.current && root.current.contains(document.activeElement);

  /** Put the DOM selection where the store says, when it is somewhere else. */
  const restoreSelection = useCallback((scroll: boolean): void => {
    const el = rootEl();
    const sel = store.selection;
    if (!el || !sel || !hasFocus()) return;
    const now = readSelection();
    if (now && sameSel(now, sel)) return;
    const a = pointOf(el, sel.anchor);
    const h = pointOf(el, sel.head);
    if (!a || !h) return;
    document.getSelection()?.setBaseAndExtent(asDom(a.node), a.offset, asDom(h.node), h.offset);
    if (scroll) {
      const p = h ? paragraphOf(h.node) : null;
      if (p) (p as unknown as HTMLElement).scrollIntoView({ block: "nearest" });
    }
  }, [store, readSelection]);

  const measure = useCallback((): void => {
    const el = rootEl();
    const box = wrap.current;
    if (!el || !box) return;
    const origin = box.getBoundingClientRect();
    const out: Mark[] = [];
    const tracked = trackCarets(
      seen.current,
      store.otherCarets().map((c) => ({ id: c.user.id, anchor: place(c.sel.anchor), head: place(c.sel.head) })),
      Date.now(),
    );
    seen.current = tracked;
    for (const c of store.otherCarets()) {
      const mark = markFor(el, store, c.sel, origin);
      if (!mark) continue;
      const t = tracked.get(c.user.id);
      out.push({ id: c.user.id, name: c.user.name, color: c.user.color, ...mark, named: !t || isFresh(t, Date.now()) });
    }
    setMarks((old) => (JSON.stringify(old) === JSON.stringify(out) ? old : out));
    function place(p: { block: string; at: number }): number {
      return Math.max(0, store.shown.paragraphIds().indexOf(p.block)) * 1_000_000 + p.at;
    }
  }, [store]);

  /** Draw the document into the page. */
  const sync = useCallback((): void => {
    const el = rootEl();
    if (!el) return;
    if (composing.current || suspended.current) {
      dirty.current = true;
      return;
    }
    dirty.current = false;
    const doc = store.shown;
    // The blocks on screen are a new object after every change that arrives; what is drawn is kept by the views in it. Only another document (a saved version on show, or back) starts from nothing.
    const source: object = store.preview ?? LIVE;
    if (drawnDoc.current !== source) {
      const r = root.current!;
      while (r.firstChild) r.removeChild(r.firstChild);
      page.reset();
      drawnDoc.current = source;
    }
    page.isTemp = isTempId;
    const had = hasFocus();
    const redrawn = page.sync(el, doc);
    // A table drawn again takes the focused cell with it: the focus goes back to the page.
    if (had && !hasFocus()) root.current?.focus({ preventScroll: true });
    restoreSelection(redrawn.length > 0);
    measure();
  }, [store, page, restoreSelection, measure]);

  useEffect(() => {
    focusRef.current = () => {
      root.current?.focus({ preventScroll: true });
      restoreSelection(false);
    };
    return () => {
      focusRef.current = null;
    };
  }, [focusRef, restoreSelection]);

  // Draw when the page object changes (another role, another saved version) and whenever the store changes.
  useLayoutEffect(() => {
    drawnDoc.current = null;
    if (root.current) while (root.current.firstChild) root.current.removeChild(root.current.firstChild);
    sync();
    return store.subscribe(sync);
  }, [store, sync]);

  // Other people's carets: wake up when the next name tag is to fade, and again when the page changes size.
  useEffect(() => {
    const fade = nextFade(seen.current, Date.now());
    if (fade === null) return;
    const id = setTimeout(() => {
      setNow(Date.now());
      measure();
    }, fade + 20);
    return () => clearTimeout(id);
  }, [marks, measure, now]);
  useEffect(() => {
    const el = root.current;
    if (!el) return;
    const ro = new ResizeObserver(() => measure());
    ro.observe(el);
    return () => ro.disconnect();
  }, [measure]);

  // The person's own handling of the page ----------------------------------------------------------------------

  useEffect(() => {
    const el = root.current;
    if (!el) return;
    const ids = () => ({ newId: () => session.makeBlockId() });

    /** Read the selection from the DOM into the store, and answer it. */
    const take = (): WSelection | null => {
      const sel = readSelection();
      if (sel) session.setSelection(sel);
      return sel;
    };

    const finish = (plan: E.Plan, event: Event): void => {
      if (plan.kind === "default") return;
      event.preventDefault();
      commands.run(plan);
    };

    const onBeforeInput = (e: InputEvent) => {
      if (store.readOnly) {
        e.preventDefault();
        return;
      }
      const type = e.inputType;
      if (type === "insertCompositionText" || type === "deleteCompositionText" || type === "insertFromComposition") return;
      if (composing.current) return;
      const sel = take();
      const doc = store.doc;
      if (!sel || [sel.anchor.block, sel.head.block].some(isTempId)) {
        e.preventDefault();
        return;
      }
      const oneParagraph = sel.anchor.block === sel.head.block;
      const typing = commands.typingAt();
      switch (type) {
        case "insertText":
        case "insertReplacementText": {
          const text = e.data ?? e.dataTransfer?.getData("text/plain") ?? "";
          if (oneParagraph && !typing) return; // the browser types it; `input` reads it back
          finish(E.planInsert(doc, sel, text, typing), e);
          if (!e.defaultPrevented) e.preventDefault();
          return;
        }
        case "insertParagraph":
          finish(E.planReturn(doc, sel, ids().newId), e);
          if (!e.defaultPrevented) e.preventDefault();
          return;
        case "insertLineBreak":
          finish(E.planLineBreak(doc, sel, typing), e);
          if (!e.defaultPrevented) e.preventDefault();
          return;
        case "deleteContentBackward":
        case "deleteWordBackward":
        case "deleteSoftLineBackward":
        case "deleteHardLineBackward": {
          const plan = E.planBackspace(doc, sel);
          if (plan.kind === "default" && !oneParagraph) {
            finish(E.planDeleteSelection(doc, sel), e);
            return;
          }
          finish(plan, e);
          if (plan.kind === "none") e.preventDefault();
          return;
        }
        case "deleteContentForward":
        case "deleteWordForward":
        case "deleteSoftLineForward":
        case "deleteHardLineForward": {
          const plan = E.planDelete(doc, sel);
          if (plan.kind === "default" && !oneParagraph) {
            finish(E.planDeleteSelection(doc, sel), e);
            return;
          }
          finish(plan, e);
          if (plan.kind === "none") e.preventDefault();
          return;
        }
        case "deleteContent":
        case "deleteByCut":
          if (oneParagraph) return;
          finish(E.planDeleteSelection(doc, sel), e);
          return;
        case "historyUndo":
          e.preventDefault();
          void commands.undo();
          return;
        case "historyRedo":
          e.preventDefault();
          void commands.redo();
          return;
        case "formatBold": e.preventDefault(); commands.toggle("b"); return;
        case "formatItalic": e.preventDefault(); commands.toggle("i"); return;
        case "formatUnderline": e.preventDefault(); commands.toggle("u"); return;
        case "formatStrikeThrough": e.preventDefault(); commands.toggle("s"); return;
        default:
          // Paste and drop come by their own events; every other kind of input the page does not take.
          e.preventDefault();
      }
    };

    /** The browser changed a paragraph itself: make the difference a change, and keep the DOM when it shows the model. */
    const readBack = (): void => {
      const s = document.getSelection();
      const node = s?.focusNode;
      const p = node && el.contains(node) ? paragraphOf(node as never) : null;
      if (!p) return;
      const id = p.getAttribute("data-id");
      const model = id ? store.doc.para(id) : undefined;
      if (!id || !model || isTempId(id)) return;
      const before = model.spans.map((x) => x.t).join("");
      const after = paragraphText(p);
      const edit = valueDiff(before, after);
      const sel = readSelection();
      if (!edit) {
        if (!showsModel(p, model)) {
          // Foreign markup with the same text: draw the paragraph again from the model.
          store.doc.touch(id);
          sync();
        }
        return;
      }
      suspended.current = true;
      let ok = false;
      try {
        ok = session.change({ type: "text", block: id, edits: [edit] }, sel);
      } finally {
        suspended.current = false;
      }
      if (!ok) {
        // Not accepted (the connection dropped, the role changed): draw what the model says.
        store.doc.touch(id);
      } else {
        const now = store.doc.para(id);
        if (now && showsModel(p, now)) page.adopt(id, store.doc, p);
      }
      sync();
    };

    const onInput = (e: Event) => {
      if (composing.current || (e as InputEvent).isComposing) return;
      readBack();
    };
    const onCompositionStart = () => {
      composing.current = true;
      session.holdRemote(true);
      take();
    };
    const onCompositionEnd = () => {
      composing.current = false;
      readBack();
      session.holdRemote(false);
      if (dirty.current) sync();
    };

    const onPaste = (e: ClipboardEvent) => {
      e.preventDefault();
      if (store.readOnly) return;
      const sel = take();
      const text = e.clipboardData?.getData("text/plain") ?? "";
      if (!sel || !text) return;
      commands.run(E.planPaste(store.doc, sel, text, ids().newId, commands.typingAt()));
    };
    const onCopy = (e: ClipboardEvent) => {
      const sel = readSelection();
      if (!sel || isCollapsed(sel)) return;
      e.preventDefault();
      e.clipboardData?.setData("text/plain", E.selectedText(store.shown, sel));
    };
    const onCut = (e: ClipboardEvent) => {
      const sel = readSelection();
      if (!sel || isCollapsed(sel)) return;
      e.preventDefault();
      if (store.readOnly) return;
      e.clipboardData?.setData("text/plain", E.selectedText(store.doc, sel));
      session.setSelection(sel);
      commands.run(E.planDeleteSelection(store.doc, sel));
    };
    const refuse = (e: Event) => e.preventDefault();

    const onKeyDown = (e: KeyboardEvent) => {
      if (composing.current || e.isComposing) return;
      const mod = e.metaKey || e.ctrlKey;
      const k = e.key.toLowerCase();
      if (mod && !e.altKey) {
        if (store.readOnly) return;
        if (k === "b") { e.preventDefault(); take(); commands.toggle("b"); }
        else if (k === "i") { e.preventDefault(); take(); commands.toggle("i"); }
        else if (k === "u") { e.preventDefault(); take(); commands.toggle("u"); }
        else if (k === "z" && !e.shiftKey) { e.preventDefault(); void commands.undo(); }
        else if ((k === "z" && e.shiftKey) || (k === "y" && !e.metaKey)) { e.preventDefault(); void commands.redo(); }
        else if (k === "k") { e.preventDefault(); take(); onLink(); }
        return;
      }
      if (e.key === "Tab" && !e.altKey && !store.readOnly) {
        const sel = take();
        if (!sel) return;
        e.preventDefault();
        const p = store.doc.para(sel.head.block);
        const cell = E.tabCell(store.doc, sel.head.block, e.shiftKey);
        if (cell !== null) {
          // In a table: on to the next cell (back to the one before); nothing in the last (first) one.
          if (cell !== "edge" && !isTempId(cell.head.block)) {
            session.setSelection(cell);
            restoreSelection(true);
          }
        } else if (p?.list && sel.anchor.block === sel.head.block) commands.indent(e.shiftKey ? -1 : 1);
        else if (!e.shiftKey) commands.run(E.planInsert(store.doc, sel, "\t", commands.typingAt()));
      }
    };

    const onClick = (e: MouseEvent) => {
      if (!(e.metaKey || e.ctrlKey)) return;
      const link = (e.target as Element | null)?.closest?.("[data-href]");
      const href = link?.getAttribute("data-href");
      if (href) {
        e.preventDefault();
        window.open(href, "_blank", "noopener,noreferrer");
      }
    };

    const onSelectionChange = () => {
      if (composing.current) return;
      const sel = readSelection();
      if (!sel) return;
      const cur = store.selection;
      if (cur && sameSel(cur, sel)) return;
      session.setSelection(sel);
    };

    el.addEventListener("beforeinput", onBeforeInput as EventListener);
    el.addEventListener("input", onInput);
    el.addEventListener("compositionstart", onCompositionStart);
    el.addEventListener("compositionend", onCompositionEnd);
    el.addEventListener("paste", onPaste as EventListener);
    el.addEventListener("copy", onCopy as EventListener);
    el.addEventListener("cut", onCut as EventListener);
    el.addEventListener("drop", refuse);
    el.addEventListener("dragover", refuse);
    el.addEventListener("dragstart", refuse);
    el.addEventListener("keydown", onKeyDown as EventListener);
    el.addEventListener("click", onClick as EventListener);
    document.addEventListener("selectionchange", onSelectionChange);
    return () => {
      el.removeEventListener("beforeinput", onBeforeInput as EventListener);
      el.removeEventListener("input", onInput);
      el.removeEventListener("compositionstart", onCompositionStart);
      el.removeEventListener("compositionend", onCompositionEnd);
      el.removeEventListener("paste", onPaste as EventListener);
      el.removeEventListener("copy", onCopy as EventListener);
      el.removeEventListener("cut", onCut as EventListener);
      el.removeEventListener("drop", refuse);
      el.removeEventListener("dragover", refuse);
      el.removeEventListener("dragstart", refuse);
      el.removeEventListener("keydown", onKeyDown as EventListener);
      el.removeEventListener("click", onClick as EventListener);
      document.removeEventListener("selectionchange", onSelectionChange);
    };
  }, [store, session, commands, page, readSelection, sync, onLink]);

  /** A click beside or below the paragraphs (the margins, the page's empty end) puts the caret in the nearest paragraph, and below the last one at its end. */
  const onBackgroundDown = (e: React.MouseEvent): void => {
    const el = root.current;
    if (!el || readOnly || e.button !== 0) return;
    if (e.target instanceof Node && el.contains(e.target)) return;
    const paras = [...el.querySelectorAll<HTMLElement>('[data-k="p"]')];
    if (paras.length === 0) return;
    e.preventDefault();
    let best = paras[0]!;
    let bestD = Infinity;
    for (const p of paras) {
      const r = p.getBoundingClientRect();
      const d = e.clientY < r.top ? r.top - e.clientY : e.clientY > r.bottom ? e.clientY - r.bottom : 0;
      const dx = e.clientX < r.left ? r.left - e.clientX : e.clientX > r.right ? e.clientX - r.right : 0;
      if (d + dx / 1000 < bestD) {
        best = p;
        bestD = d + dx / 1000;
      }
    }
    const r = best.getBoundingClientRect();
    const last = paras[paras.length - 1] === best;
    const first = paras[0] === best;
    // Inside the paragraph's own box the browser finds the place; outside it the click counts as at the nearest edge.
    const x = last && e.clientY > r.bottom ? r.right - 1 : first && e.clientY < r.top ? r.left + 1 : Math.min(Math.max(e.clientX, r.left + 1), r.right - 1);
    const y = Math.min(Math.max(e.clientY, r.top + 1), r.bottom - 1);
    el.focus({ preventScroll: true });
    const range = rangeAtPoint(x, y);
    const sel = document.getSelection();
    if (range && best.contains(range.startContainer) && sel) {
      sel.removeAllRanges();
      sel.addRange(range);
    } else if (sel) {
      sel.selectAllChildren(best);
      sel.collapseToEnd();
    }
  };

  return (
    <div className="w-scroll" onMouseDown={onBackgroundDown}>
      <div ref={wrap} className={`w-page${phone ? " phone" : ""}${readOnly ? " readonly" : ""}`} style={{ ["--w-width" as string]: `${textWidth}px`, ["--w-pagew" as string]: `${pageWidth}px`, ["--w-mx" as string]: `${marginX}px` }}>
        <div
          ref={root} className="w-root" role="textbox" aria-multiline="true" aria-label={label}
          contentEditable={!readOnly} suppressContentEditableWarning spellCheck autoCapitalize="sentences"
        />
        <div className="w-overlay" aria-hidden="true">
          {marks.map((m) => (
            <div key={m.id} style={{ ["--caret" as string]: m.color }}>
              {m.rects.map((r, i) => <span key={i} className="w-sel" style={{ left: r.x, top: r.y, width: r.w, height: r.h }} />)}
              {m.caret && (
                <span className="w-caret" style={{ left: m.caret.x, top: m.caret.y, height: m.caret.h }}>
                  <span className={`w-caret-name${m.named ? "" : " faded"}`}>{m.name}</span>
                </span>
              )}
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}

/** The collapsed range at a point of the page, in the browsers that can say. */
function rangeAtPoint(x: number, y: number): Range | null {
  const d = document as Document & { caretPositionFromPoint?: (x: number, y: number) => { offsetNode: Node; offset: number } | null; caretRangeFromPoint?: (x: number, y: number) => Range | null };
  if (d.caretRangeFromPoint) return d.caretRangeFromPoint(x, y);
  const pos = d.caretPositionFromPoint?.(x, y);
  if (!pos) return null;
  const range = document.createRange();
  range.setStart(pos.offsetNode, pos.offset);
  range.collapse(true);
  return range;
}

/** The caret and the selection rectangles of one other person, relative to the page box; null when their place is not on the page. */
function markFor(el: DElement, store: WriterStore, sel: WSelection, origin: DOMRect): Pick<Mark, "caret" | "rects"> | null {
  const doc = store.shown;
  if (!doc.para(sel.head.block) || !doc.para(sel.anchor.block)) return null;
  const head = pointOf(el, sel.head);
  const anchor = pointOf(el, sel.anchor);
  if (!head || !anchor) return null;
  const caretAt = (pt: { node: unknown; offset: number }, blockId: string): { x: number; y: number; h: number } | null => {
    const r = document.createRange();
    try {
      r.setStart(asDom(pt.node), pt.offset);
    } catch {
      return null;
    }
    r.collapse(true);
    let rect: DOMRect | undefined = r.getClientRects()[0];
    if (!rect || (rect.width === 0 && rect.height === 0)) {
      const p = (el as unknown as HTMLElement).querySelector(`[data-k="p"][data-id="${CSS.escape(blockId)}"]`);
      const pr = p?.getBoundingClientRect();
      if (!pr) return null;
      const line = parseFloat(getComputedStyle(p!).lineHeight) || 20;
      return { x: pr.left - origin.left, y: pr.top - origin.top, h: Math.min(pr.height, line) };
    }
    return { x: rect.left - origin.left, y: rect.top - origin.top, h: rect.height };
  };
  const caret = caretAt(head, sel.head.block);
  const rects: Mark["rects"] = [];
  if (!(sel.anchor.block === sel.head.block && sel.anchor.at === sel.head.at)) {
    const r = E.ordered(doc, sel);
    if (r) {
      const a = pointOf(el, r.start);
      const b = pointOf(el, r.end);
      if (a && b) {
        const range = document.createRange();
        try {
          range.setStart(asDom(a.node), a.offset);
          range.setEnd(asDom(b.node), b.offset);
          for (const q of Array.from(range.getClientRects())) {
            if (q.width < 1 || q.height < 1) continue;
            rects.push({ x: q.left - origin.left, y: q.top - origin.top, w: q.width, h: q.height });
          }
        } catch {
          /* a place that cannot be a range boundary: show the caret only */
        }
      }
    }
  }
  void anchor;
  return caret || rects.length > 0 ? { caret, rects } : null;
}
