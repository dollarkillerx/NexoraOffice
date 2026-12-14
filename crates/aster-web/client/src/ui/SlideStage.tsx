// The stage: the slide in view, scaled to the space there is, with what the
// person does on it. Pointer events carry everything (mouse, pen, touch):
// a press selects, a drag moves, a handle resizes or turns; arrows nudge;
// a double click, Enter, or a second tap on the selected shape types in it.
// A table is typed in cell by cell: the editor is drawn inside the cell, so it
// sits exactly where the cell's text was; Tab and Shift+Tab move between cells.
// While a gesture is on, the shapes drawn are stand-ins held here; the one
// change is sent when the pointer goes up.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { ShapeId, ShapeView, SlideView, TextBody } from "../protocol";
import type { SlidesCommands, EditorHandle } from "../slides/commands";
import {
  centreOf, fitScale, HANDLES, resizeMany, resizeOne, rotate, selectionBox, turnTo, withGroups, type Box, type Handle, type Pt,
} from "../slides/geometry";
import { cellAtPoint, coveringCell, readingOrder, stepCell, type CellPos } from "../slides/cells";
import type { LocalShape } from "../slides/model";
import { pointAt, positionOf, readParas } from "../slides/readback";
import { applySetText, bodyPlain, toParaSets, type TextRange } from "../slides/text";
import type { SlidesSession } from "../store/slidesSession";
import type { SlidesStore, TextTarget } from "../store/slidesStore";
import { useT } from "./ctx";
import { useConfirm } from "./confirm";
import { useSelector } from "./hooks";
import { SlideCanvas, TextParas, type CellEdit, type MediaUrl } from "./SlideDraw";

type Gesture =
  | { kind: "move"; start: Pt; cx: number; cy: number; shapes: ShapeView[]; moved: boolean; tapToEdit: ShapeId | null; tapCell: CellPos | null }
  | { kind: "resize"; handle: Handle; shapes: ShapeView[]; cx: number; cy: number; moved: boolean }
  | { kind: "turn"; shape: ShapeView; cx: number; cy: number; moved: boolean };

const THRESHOLD = 3;

/** Whether `p` (slide pixels) is on `s`: inside its turned box, or near the stroke of a line. */
export function hits(s: ShapeView, p: Pt, slop: number): boolean {
  const c = centreOf(s);
  const q = rotate(p, c, -(s.rot ?? 0));
  const lx = q.x - s.x;
  const ly = q.y - s.y;
  if (s.kind === "line") {
    const x0 = s.flip_h ? s.w : 0;
    const x1 = s.flip_h ? 0 : s.w;
    const y0 = s.flip_v ? s.h : 0;
    const y1 = s.flip_v ? 0 : s.h;
    const dx = x1 - x0;
    const dy = y1 - y0;
    const len2 = dx * dx + dy * dy;
    const t = len2 === 0 ? 0 : Math.max(0, Math.min(1, ((lx - x0) * dx + (ly - y0) * dy) / len2));
    const d = Math.hypot(lx - (x0 + t * dx), ly - (y0 + t * dy));
    return d <= Math.max(slop, (s.line?.width ?? 1) / 2 + slop / 2);
  }
  const pad = Math.max(0, slop - Math.min(s.w, s.h) / 2);
  return lx >= -pad && lx <= s.w + pad && ly >= -pad && ly <= s.h + pad;
}

export function topShapeAt(slide: SlideView | undefined, p: Pt, slop: number): ShapeView | null {
  if (!slide) return null;
  for (let i = slide.shapes.length - 1; i >= 0; i--) {
    const s = slide.shapes[i]!;
    if (hits(s, p, slop)) return s;
  }
  return null;
}

type Props = {
  store: SlidesStore;
  session: SlidesSession;
  commands: SlidesCommands;
  media: MediaUrl;
  phone: boolean;
};

export function SlideStage({ store, session, commands, media, phone }: Props) {
  const t = useT();
  const confirm = useConfirm();
  const wrap = useRef<HTMLDivElement>(null);
  const slideEl = useRef<HTMLDivElement>(null);
  const [avail, setAvail] = useState({ w: 800, h: 450 });
  const [override, setOverride] = useState<ReadonlyMap<number, LocalShape> | null>(null);
  const gesture = useRef<Gesture | null>(null);
  const info = useSelector(store, (s) => s.shownInfo);
  const slideId = useSelector(store, (s) => s.currentSlide);
  const slide = useSelector(store, (s) => (s.currentSlide === null ? undefined : s.shown.slides.get(s.currentSlide)));
  const selection = useSelector(store, (s) => s.selection);
  const editing = useSelector(store, (s) => s.editing);
  const readOnly = useSelector(store, (s) => s.readOnly);
  const others = useSelector(
    store,
    (s) => s.others().filter((o) => o.slide === s.currentSlide),
    (a, b) => JSON.stringify(a) === JSON.stringify(b),
  );

  const size = info?.size ?? { width: 1280, height: 720 };
  const margin = phone ? 10 : 24;
  const k = Math.max(0.05, fitScale({ w: avail.w - 2 * margin, h: avail.h - 2 * margin }, size));

  useLayoutEffect(() => {
    const el = wrap.current;
    if (!el) return;
    const measure = () => setAvail({ w: el.clientWidth, h: el.clientHeight });
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const toSlide = useCallback((e: { clientX: number; clientY: number }): Pt => {
    const r = slideEl.current!.getBoundingClientRect();
    const f = r.width / size.width || 1;
    return { x: (e.clientX - r.left) / f, y: (e.clientY - r.top) / f };
  }, [size.width]);

  const selected = useMemo(() => (slide ? slide.shapes.filter((s) => selection.includes(s.id)) : []), [slide, selection]);
  const editingShape = editing && slide && editing.slide === slideId ? slide.shapes.find((s) => s.id === editing.shape) : undefined;
  const editingCell = editing?.cell && editingShape?.table ? editingShape.table.rows[editing.cell.row]?.cells[editing.cell.col] : undefined;
  // The cell being typed in is gone (or covered): stop.
  useEffect(() => {
    if (editing?.cell && editingShape && (!editingCell || editingCell.covered)) session.stopTyping();
  }, [editing, editingShape, editingCell, session]);

  /** The cell of `shape`'s table under the press: the drawn cell first (a row may be drawn taller than stored), else by the stored sizes; a covered position gives the merged cell over it. */
  const cellAt = (shape: ShapeView, target: HTMLElement, p: Pt): CellPos | null => {
    const grid = shape.table;
    if (!grid) return null;
    const td = target.closest<HTMLElement>("td[data-cell]");
    if (td && td.closest<HTMLElement>("[data-shape]")?.dataset.shape === String(shape.id)) {
      const [r, c] = td.dataset.cell!.split(":").map(Number);
      return coveringCell(grid, r!, c!);
    }
    const q = rotate(p, centreOf(shape), -(shape.rot ?? 0));
    return cellAtPoint(grid, shape.w, shape.h, q.x - shape.x, q.y - shape.y);
  };

  const beginEdit = useCallback(async (shape: ShapeView, cell?: CellPos) => {
    if (!commands.canEdit || slideId === null) return;
    if (shape.table ? !cell : !shape.text) return;
    const now = store.editing;
    if (now && now.slide === slideId && now.shape === shape.id && now.cell?.row === cell?.row && now.cell?.col === cell?.col) return;
    const other = store.typingIn(slideId, shape.id);
    if (other) {
      const ok = await confirm({ title: t("s.typingTitle"), message: t("s.typingNotice", { name: other.name }), confirm: t("s.typeAnyway") });
      if (!ok) return;
    }
    session.startTyping({ slide: slideId, shape: shape.id, ...(cell ? { cell } : {}) });
  }, [commands, confirm, session, slideId, store, t]);

  const cancelGesture = useCallback(() => {
    gesture.current = null;
    setOverride(null);
  }, []);

  // A gesture's stand-ins ------------------------------------------------------------------------------

  const standIns = (g: Gesture, p: Pt, shift: boolean): Map<number, LocalShape> => {
    const out = new Map<number, LocalShape>();
    if (g.kind === "move") {
      const dx = p.x - g.start.x;
      const dy = p.y - g.start.y;
      for (const s of g.shapes) out.set(s.id, { ...s, x: s.x + dx, y: s.y + dy });
    } else if (g.kind === "resize") {
      const sets = g.shapes.length === 1 ? [resizeOne(g.shapes[0]!, g.handle, p, shift)] : resizeMany(g.shapes, g.handle, p, shift);
      for (const set of sets) {
        const s = g.shapes.find((x) => x.id === set.id)!;
        const own = s as LocalShape;
        out.set(s.id, { ...s, x: set.x ?? s.x, y: set.y ?? s.y, w: set.w ?? s.w, h: set.h ?? s.h, stretch: own.stretch ?? { w: s.w, h: s.h } });
      }
    } else {
      const s = g.shape;
      out.set(s.id, { ...s, rot: turnTo(centreOf(s), p, shift) });
    }
    return out;
  };

  const finish = (g: Gesture, over: ReadonlyMap<number, LocalShape>) => {
    if (slideId === null) return;
    const sets = [...over.values()].map((s) => {
      const before = g.kind === "turn" ? g.shape : g.shapes.find((x) => x.id === s.id)!;
      const r = (v: number) => Math.round(v * 100) / 100;
      return {
        id: s.id,
        ...(s.x !== before.x ? { x: r(s.x) } : {}), ...(s.y !== before.y ? { y: r(s.y) } : {}),
        ...(s.w !== before.w ? { w: r(s.w) } : {}), ...(s.h !== before.h ? { h: r(s.h) } : {}),
        ...((s.rot ?? 0) !== (before.rot ?? 0) ? { rot: s.rot ?? 0 } : {}),
      };
    }).filter((s) => Object.keys(s).length > 1);
    if (sets.length > 0) session.change({ type: "set_shapes", slide: slideId, shapes: sets });
  };

  // Pointer events ---------------------------------------------------------------------------------------

  const onPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.pointerType === "mouse" && e.button !== 0) return;
    const target = e.target as HTMLElement;
    if (target.closest(".ed")) return; // typing: the browser's
    wrap.current?.focus({ preventScroll: true });
    const p = toSlide(e);
    const canEdit = commands.canEdit;
    const handle = target.closest<HTMLElement>("[data-handle]")?.dataset.handle;
    if (handle && canEdit && selected.length > 0) {
      e.preventDefault();
      slideEl.current?.setPointerCapture(e.pointerId);
      if (handle === "turn") gesture.current = { kind: "turn", shape: selected[0]!, cx: e.clientX, cy: e.clientY, moved: false };
      else gesture.current = { kind: "resize", handle: handle as Handle, shapes: selected, cx: e.clientX, cy: e.clientY, moved: false };
      return;
    }
    const slop = (e.pointerType === "touch" ? 10 : 4) / k;
    const hit = topShapeAt(slide, p, slop);
    if (!hit) {
      if (editing) session.stopTyping();
      if (!e.shiftKey) session.setSelection([]);
      return;
    }
    if (hit.table && canEdit && !e.shiftKey && editing && editing.slide === slideId && editing.shape === hit.id) {
      // Typing in this table: a press on a cell types there (the press on the cell being typed in never gets here: it is the editor's).
      const cell = cellAt(hit, target, p);
      if (cell) {
        e.preventDefault();
        if (editing.cell?.row !== cell.row || editing.cell?.col !== cell.col) session.startTyping({ slide: slide!.id, shape: hit.id, cell });
        refocusEditor();
        return;
      }
    }
    e.preventDefault();
    const ids = withGroups(slide!.shapes, [hit.id]);
    const was = selection.includes(hit.id);
    if (e.shiftKey) {
      session.setSelection(was ? selection.filter((id) => !ids.includes(id)) : [...new Set([...selection, ...ids])]);
      return;
    }
    if (!was) session.setSelection(ids);
    if (!canEdit) return;
    const now = was ? selection : ids;
    const shapes = slide!.shapes.filter((s) => now.includes(s.id));
    slideEl.current?.setPointerCapture(e.pointerId);
    gesture.current = {
      kind: "move", start: p, cx: e.clientX, cy: e.clientY, shapes, moved: false,
      tapToEdit: was && e.pointerType !== "mouse" && now.length === 1 && (hit.text || hit.table) ? hit.id : null,
      tapCell: hit.table ? cellAt(hit, target, p) : null,
    };
  };

  const onPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const g = gesture.current;
    if (!g) return;
    if (!g.moved && Math.hypot(e.clientX - g.cx, e.clientY - g.cy) < THRESHOLD) return;
    g.moved = true;
    setOverride(standIns(g, toSlide(e), e.shiftKey));
  };

  const onPointerUp = (e: React.PointerEvent<HTMLDivElement>) => {
    const g = gesture.current;
    gesture.current = null;
    if (!g) return;
    if (g.moved) {
      const over = standIns(g, toSlide(e), e.shiftKey);
      finish(g, over);
      setOverride(null);
    } else if (g.kind === "move" && g.tapToEdit !== null) {
      const s = slide?.shapes.find((x) => x.id === g.tapToEdit);
      if (s) void beginEdit(s, g.tapCell ?? undefined);
    }
  };

  /** After a press moved the typing to a cell the browser may have taken the focus to the stage: give it back to the editor, caret at the end. */
  const refocusEditor = () => {
    requestAnimationFrame(() => {
      const el = slideEl.current?.querySelector<HTMLElement>(".ed");
      if (!el || el.contains(document.activeElement)) return;
      el.focus({ preventScroll: true });
      const sel = window.getSelection();
      sel?.selectAllChildren(el);
      sel?.collapseToEnd();
    });
  };

  const onDoubleClick = (e: React.MouseEvent<HTMLDivElement>) => {
    if ((e.target as HTMLElement).closest(".ed")) return;
    const p = toSlide(e);
    const hit = topShapeAt(slide, p, 4 / k);
    if (!hit) return;
    if (hit.table) {
      const cell = cellAt(hit, e.target as HTMLElement, p);
      if (cell) void beginEdit(hit, cell);
    } else void beginEdit(hit);
  };

  // Keys ----------------------------------------------------------------------------------------------------

  const onKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.target !== wrap.current) return;
    const mod = e.metaKey || e.ctrlKey;
    if (e.key === "Escape") {
      if (gesture.current) cancelGesture();
      else session.setSelection([]);
      return;
    }
    if (mod && e.key.toLowerCase() === "z") {
      e.preventDefault();
      void (e.shiftKey ? commands.redo() : commands.undo());
      return;
    }
    if (mod && e.key.toLowerCase() === "y") {
      e.preventDefault();
      void commands.redo();
      return;
    }
    if (readOnly) return;
    if (mod && e.key.toLowerCase() === "d") {
      e.preventDefault();
      commands.duplicate();
    } else if (e.key === "Delete" || e.key === "Backspace") {
      e.preventDefault();
      commands.remove();
    } else if (e.key === "Enter" && selected.length === 1 && selected[0]!.text) {
      e.preventDefault();
      void beginEdit(selected[0]!);
    } else if (e.key === "Enter" && selected.length === 1 && selected[0]!.table) {
      e.preventDefault();
      const first = readingOrder(selected[0]!.table!)[0];
      if (first) void beginEdit(selected[0]!, first);
    } else if (e.key.startsWith("Arrow") && commands.nudgeBy(e.key, e.shiftKey)) {
      e.preventDefault();
    }
  };

  // Leaving the text: a press anywhere but on the stage and the bars ends the typing.
  useEffect(() => {
    if (!editing) return;
    const h = (ev: PointerEvent) => {
      const el = ev.target as HTMLElement | null;
      if (!el || el.closest(".stage-slide, .toolbar, .popover, .modal-backdrop")) return;
      session.stopTyping();
    };
    document.addEventListener("pointerdown", h, true);
    return () => document.removeEventListener("pointerdown", h, true);
  }, [editing, session]);

  // The typing ended and took the focus with it (the editor is gone): the stage takes it, so that Delete, the arrows and undo go on working. A focus the person put elsewhere (the notes, a field of a panel) stays.
  const typing = editing !== null;
  const wasTyping = useRef(false);
  useEffect(() => {
    if (wasTyping.current && !typing && (document.activeElement === document.body || document.activeElement === null)) wrap.current?.focus({ preventScroll: true });
    wasTyping.current = typing;
  }, [typing]);

  useEffect(() => cancelGesture, [cancelGesture, slideId]);

  // Overlay -------------------------------------------------------------------------------------------------

  const stepTyping = (dir: 1 | -1) => {
    if (!editing?.cell || !editingShape?.table) return;
    const next = stepCell(editingShape.table, editing.cell, dir);
    // The ends stop: the client cannot add rows.
    if (next) session.startTyping({ slide: editing.slide, shape: editing.shape, cell: next });
  };
  const cellEdit: CellEdit | null = editing?.cell && editingShape?.table && editingCell && !editingCell.covered
    ? {
      shape: editingShape.id, row: editing.cell.row, col: editing.cell.col,
      node: <TextEditor key={`${editingShape.id}:${editing.cell.row}:${editing.cell.col}`} body={editingCell.text} shape={editingShape} target={editing} session={session} commands={commands} onTab={stepTyping} />,
    }
    : null;

  const shownSelected = selected.map((s) => override?.get(s.id) ?? s);
  const showHandles = !readOnly && editing === null && shownSelected.length > 0 && commands.canEdit;
  const multi = shownSelected.length > 1;
  const union: Box | null = multi ? selectionBox(shownSelected) : null;
  const style = { "--hs": `${(phone ? 18 : 11) / k}px`, "--k": k } as React.CSSProperties;

  return (
    <div ref={wrap} className="stage-wrap" tabIndex={0} onKeyDown={onKeyDown} aria-label={t("s.stage")} role="application">
      <div className="stage-box" style={{ width: size.width * k, height: size.height * k }}>
        <div
          ref={slideEl} className="stage-slide" style={{ width: size.width, height: size.height, transform: `scale(${k})`, ...style }}
          onPointerDown={onPointerDown} onPointerMove={onPointerMove} onPointerUp={onPointerUp} onPointerCancel={cancelGesture} onDoubleClick={onDoubleClick}
        >
          <SlideCanvas slide={slide} width={size.width} height={size.height} media={media} override={override ?? undefined} hideTextOf={editingShape && !editing?.cell ? editingShape.id : null} cellEdit={cellEdit} />
          {others.map((o) =>
            o.shapes.map((id) => {
              const s = slide?.shapes.find((x) => x.id === id);
              return s ? <Frame key={`${o.user.id}-${id}`} shape={s} color={o.user.color} label={o.editing === id ? o.user.name : undefined} /> : null;
            }),
          )}
          {shownSelected.map((s) => <Frame key={s.id} shape={s} color="var(--accent)" mine />)}
          {union && <Frame box={union} color="var(--accent)" mine />}
          {showHandles && (multi ? <Handles box={union!} rot={0} turn={false} /> : <Handles box={shownSelected[0]!} rot={shownSelected[0]!.rot ?? 0} turn={shownSelected[0]!.kind !== "table"} />)}
          {editingShape?.text && editing && !editing.cell && (
            <TextEditor key={editingShape.id} body={editingShape.text} shape={editingShape} target={editing} session={session} commands={commands} />
          )}
        </div>
      </div>
    </div>
  );
}

function Frame({ shape, box, color, label, mine }: { shape?: ShapeView; box?: Box; color: string; label?: string; mine?: boolean }) {
  const b = shape ?? box!;
  const rot = shape?.rot ?? 0;
  return (
    <div
      className={`s-frame${mine ? " mine" : ""}`}
      style={{ left: b.x, top: b.y, width: b.w, height: b.h, transform: rot ? `rotate(${rot}deg)` : undefined, borderColor: color }}
    >
      {label && <span className="s-frame-name" style={{ background: color }}>{label}</span>}
    </div>
  );
}

const HANDLE_AT: Record<Handle, [number, number]> = { nw: [0, 0], n: [0.5, 0], ne: [1, 0], e: [1, 0.5], se: [1, 1], s: [0.5, 1], sw: [0, 1], w: [0, 0.5] };
const HANDLE_CURSOR: Record<Handle, string> = { nw: "nwse-resize", se: "nwse-resize", ne: "nesw-resize", sw: "nesw-resize", n: "ns-resize", s: "ns-resize", e: "ew-resize", w: "ew-resize" };

function Handles({ box, rot, turn }: { box: Box; rot: number; turn: boolean }) {
  return (
    <div className="s-handles" style={{ left: box.x, top: box.y, width: box.w, height: box.h, transform: rot ? `rotate(${rot}deg)` : undefined }}>
      {HANDLES.map((h) => (
        <span key={h} className="s-handle" data-handle={h} style={{ left: `${HANDLE_AT[h][0] * 100}%`, top: `${HANDLE_AT[h][1] * 100}%`, cursor: HANDLE_CURSOR[h] }} />
      ))}
      {turn && <span className="s-handle s-turn" data-handle="turn" style={{ left: "50%", top: "calc(var(--hs) * -3)" }} />}
    </div>
  );
}

// Typing -----------------------------------------------------------------------------------------------------

/**
 * A contenteditable over the shape. React draws its content once (per
 * generation) and never again while the person types, so the browser, and
 * the input method, own the DOM; every input is read back into paragraphs.
 */
function TextEditor({ body: text, shape, target, session, commands, onTab }: { body: TextBody; shape: ShapeView; target: TextTarget; session: SlidesSession; commands: SlidesCommands; onTab?: (dir: 1 | -1) => void }) {
  const root = useRef<HTMLDivElement>(null);
  const [gen, setGen] = useState(0);
  const base = useRef(text);
  const cache = useRef(text);
  const lastPlain = useRef(bodyPlain(text));
  const pending = useRef<{ range: TextRange | null } | null>({ range: null });
  const composing = useRef(false);
  const content = useMemo(() => <TextParas body={base.current} editable />, [gen]); // eslint-disable-line react-hooks/exhaustive-deps

  const currentRange = useCallback((): TextRange | null => {
    const el = root.current;
    const sel = window.getSelection();
    if (!el || !sel || sel.rangeCount === 0 || !sel.anchorNode || !sel.focusNode || !el.contains(sel.anchorNode) || !el.contains(sel.focusNode)) return null;
    const from = positionOf(el, sel.anchorNode, sel.anchorOffset);
    const to = positionOf(el, sel.focusNode, sel.focusOffset);
    return from && to ? { from, to } : null;
  }, []);

  const commit = useCallback(() => {
    const el = root.current;
    if (!el || composing.current) return;
    const paras = readParas(el, base.current);
    const body = applySetText(base.current, paras);
    cache.current = body;
    lastPlain.current = bodyPlain(body);
    session.typeText(target, paras);
    commands.setRange(currentRange());
  }, [commands, currentRange, session, target]);

  // The handle the toolbar uses.
  useEffect(() => {
    const handle: EditorHandle = {
      body: () => cache.current,
      apply: (next, range) => {
        session.typeText(target, toParaSets(next));
        base.current = next;
        cache.current = next;
        lastPlain.current = bodyPlain(next);
        pending.current = { range };
        setGen((g) => g + 1);
      },
    };
    commands.editor = handle;
    return () => {
      if (commands.editor === handle) commands.editor = null;
      commands.setRange(null);
    };
  }, [commands, session, target]);

  // Put the caret where it belongs after each generation is drawn.
  useLayoutEffect(() => {
    const el = root.current;
    if (!el) return;
    el.focus({ preventScroll: true });
    const sel = window.getSelection();
    if (!sel) return;
    const want = pending.current?.range ?? null;
    pending.current = null;
    const a = want ? pointAt(el, want.from) : null;
    const b = want ? pointAt(el, want.to) : null;
    if (a && b) sel.setBaseAndExtent(a.node as Node, a.offset, b.node as Node, b.offset);
    else {
      sel.selectAllChildren(el);
      sel.collapseToEnd();
    }
    commands.setRange(currentRange());
  }, [gen, commands, currentRange]);

  // Somebody else (an undo, another person) changed the text under the typing: draw it again.
  const plain = bodyPlain(text);
  useLayoutEffect(() => {
    if (plain === lastPlain.current || composing.current) return;
    base.current = text;
    cache.current = text;
    lastPlain.current = plain;
    pending.current = { range: null };
    setGen((g) => g + 1);
  }, [plain, text]);

  useEffect(() => {
    const h = () => {
      const r = currentRange();
      if (r) commands.setRange(r);
    };
    document.addEventListener("selectionchange", h);
    return () => document.removeEventListener("selectionchange", h);
  }, [commands, currentRange]);

  const inCell = target.cell !== undefined;
  const rot = shape.rot ?? 0;
  const body = text;
  const [l, tp, r, b] = body.insets;
  const box = body.box ?? { x: 0, y: 0, w: shape.w, h: shape.h };
  const host = (
        <div
          key={gen} ref={root} className={inCell ? "ed ed-cell" : "ed"} contentEditable suppressContentEditableWarning spellCheck={false} role="textbox" aria-multiline="true"
          onInput={commit}
          onCompositionStart={() => { composing.current = true; }}
          onCompositionEnd={() => { composing.current = false; commit(); }}
          onPaste={(e) => {
            e.preventDefault();
            const text = e.clipboardData.getData("text/plain");
            if (text) document.execCommand("insertText", false, text);
          }}
          onDrop={(e) => e.preventDefault()}
          onKeyDown={(e) => {
            e.stopPropagation();
            const mod = e.metaKey || e.ctrlKey;
            const key = e.key.toLowerCase();
            if (e.key === "Escape") {
              e.preventDefault();
              session.stopTyping();
            } else if (inCell && e.key === "Tab" && !mod && !e.altKey) {
              e.preventDefault();
              if (!composing.current && !e.nativeEvent.isComposing) onTab?.(e.shiftKey ? -1 : 1);
            } else if (mod && key === "z") {
              e.preventDefault();
              void (e.shiftKey ? commands.redo() : commands.undo());
            } else if (mod && key === "y") {
              e.preventDefault();
              void commands.redo();
            } else if (mod && (key === "b" || key === "i" || key === "u")) {
              e.preventDefault();
              commands.toggle(key);
            }
          }}
        >
          {content}
        </div>
  );
  // In a cell the editor is a child of the cell, so the cell's own box, insets and anchor apply as they did to its text.
  if (inCell) return host;
  return (
    <div className="sh ed-shape" style={{ left: shape.x, top: shape.y, width: shape.w, height: shape.h, transform: rot ? `rotate(${rot}deg)` : undefined }}>
      <div
        className="sh-text"
        style={{
          left: box.x, top: box.y, width: box.w, height: box.h, padding: `${tp}px ${r}px ${b}px ${l}px`,
          justifyContent: body.anchor === "middle" ? "center" : body.anchor === "bottom" ? "flex-end" : "flex-start",
          whiteSpace: body.wrap ? "pre-wrap" : "pre", writingMode: body.vertical ? "vertical-rl" : undefined,
        }}
      >
        {host}
      </div>
    </div>
  );
}
