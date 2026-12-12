// The grid on screen: one canvas pinned inside a native scroll container (so
// scrolling, momentum and trackpads are the browser's own), the pointer and
// touch input, the keyboard, and the real <textarea> over the active cell that
// input methods need. Painting and loading cells are scheduled from here;
// the pure parts live in geometry.ts, nav.ts, actions.ts and paint.ts.

import { type MutableRefObject, useEffect, useLayoutEffect, useRef } from "react";
import type { Range } from "../protocol";
import { MAX_COLS, MAX_ROWS } from "../protocol";
import { cellName } from "../store/a1";
import type { Cell, DocStore } from "../store/doc";
import type { Session } from "../store/session";
import { useSelector } from "../ui/hooks";
import { useT } from "../ui/ctx";
import {
  advance, clearContents, commitEdit, extendTo, moveBy, moveSelection, pasteText, selectAll, selectCell,
  selectCols, selectRows, selectionText, toggleFlag,
} from "./actions";
import {
  type SheetGeometry, type SheetLayout, cellRect, contentSize, edgeHit, grownExtent, hitTest, layoutSheet,
  makeGeometry, rangeRect, rowHeaderWidth, scrollMetrics, scrollToShow, visibleRanges,
} from "./geometry";
import { paint } from "./paint";
import { readTheme } from "./theme";
import type { Dir } from "./nav";

export type GridApi = {
  /** Put the keyboard focus back on the grid. */
  focus(): void;
  /** Scroll so this cell is fully visible. */
  reveal(cell: Cell): void;
  /** Select a range (on the sheet shown) and scroll to it. */
  showRange(range: Range): void;
  /** Start editing the active cell in place (desktop) or in the edit bar (phone). */
  startEdit(): void;
};

export type MenuRequest = { x: number; y: number };

type Props = {
  store: DocStore;
  session: Session;
  phone: boolean;
  apiRef: MutableRefObject<GridApi | null>;
  onMenu: (req: MenuRequest) => void;
};

const IS_MAC = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);
const TOUCH_SLOP = 8;
const LONG_PRESS_MS = 520;
const DOUBLE_TAP_MS = 350;

type Gesture =
  | { type: "select"; mode: "cell" | "col" | "row"; anchor: number }
  | { type: "resize"; axis: "row" | "col"; index: number; start: number; startSize: number; size: number }
  | { type: "handle"; fixed: Cell; offX: number; offY: number }
  | {
      type: "touch"; x0: number; y0: number; t0: number; sx: number; sy: number; moved: boolean;
      timer: ReturnType<typeof setTimeout> | null; fired: boolean; hit: ReturnType<typeof hitTest>;
    };

export function GridView({ store, session, phone, apiRef, onMenu }: Props) {
  const t = useT();
  const hostRef = useRef<HTMLDivElement>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  const spacerRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const proxyRef = useRef<HTMLTextAreaElement>(null);
  const focusProxyRef = useRef<HTMLInputElement>(null);
  const handleARef = useRef<HTMLDivElement>(null);
  const handleBRef = useRef<HTMLDivElement>(null);

  const edit = useSelector(store, (s) => s.edit);
  const editing = edit !== null && edit.origin === "cell";
  const announcement = useSelector(store, (s) => {
    const v = s.resolve(s.activeSheet, s.active.r, s.active.c).view;
    return `${cellName(s.active.r, s.active.c)}${v?.t ? `: ${v.t}` : ""}`;
  });

  // The engine: painting, scrolling, loading and input. It lives in one effect
  // because its state (layout, gesture, timers) belongs to one mounted grid.
  useEffect(() => {
    const scroll = scrollRef.current!;
    const spacer = spacerRef.current!;
    const canvas = canvasRef.current!;
    const proxy = proxyRef.current;
    const handleA = handleARef.current;
    const handleB = handleBRef.current;
    const ctx = canvas.getContext("2d", { alpha: false })!;

    const darkQuery = window.matchMedia("(prefers-color-scheme: dark)");
    const motionQuery = window.matchMedia("(prefers-reduced-motion: reduce)");
    let theme = readTheme(scroll, darkQuery.matches);
    let w = 0;
    let h = 0;
    let dpr = window.devicePixelRatio || 1;
    let layout: SheetLayout | null = null;
    let geoCache: { meta: unknown; headerW: number; geo: SheetGeometry } | null = null;
    let scale = { x: 1, y: 1 };
    let logical = { x: 0, y: 0 };
    let raf = 0;
    let disposed = false;
    let ensureTimer: ReturnType<typeof setTimeout> | null = null;
    let ensureKey = "";
    let presenceKey = "";
    let lastSheet = store.activeSheet;
    let gesture: Gesture | null = null;
    let pointerId = -1;
    let last = { x: 0, y: 0 };
    let autoscroll = 0;
    let lastTap = { t: 0, r: -1, c: -1 };

    const schedule = () => {
      if (!raf && !disposed) raf = requestAnimationFrame(frame);
    };

    function resizeCanvas() {
      w = scroll.clientWidth;
      h = scroll.clientHeight;
      dpr = window.devicePixelRatio || 1;
      canvas.width = Math.max(1, Math.round(w * dpr));
      canvas.height = Math.max(1, Math.round(h * dpr));
      canvas.style.width = `${w}px`;
      canvas.style.height = `${h}px`;
      theme = readTheme(scroll, darkQuery.matches);
    }

    function computeLayout(): SheetLayout | null {
      const meta = store.currentMeta();
      if (!meta || w <= 0 || h <= 0) return null;
      const sheet = store.activeSheet;
      const ext = store.extentOf(sheet);
      const headerW = rowHeaderWidth(ext.rows, phone ? 38 : 46);
      const headerH = phone ? 30 : 24;
      if (!geoCache || geoCache.meta !== meta || geoCache.headerW !== headerW) {
        geoCache = { meta, headerW, geo: makeGeometry(meta, headerW, headerH) };
      }
      const geo = geoCache.geo;
      const cw = contentSize(geo.cols, headerW, ext.cols);
      const ch = contentSize(geo.rows, headerH, ext.rows);
      const mx = scrollMetrics(cw, w);
      const my = scrollMetrics(ch, h);
      const ew = `${mx.element}px`;
      const eh = `${my.element}px`;
      if (spacer.style.width !== ew) spacer.style.width = ew;
      if (spacer.style.height !== eh) spacer.style.height = eh;
      // When the extent grows on a huge sheet the scale changes; keep the logical position.
      if (mx.scale !== scale.x) scroll.scrollLeft = logical.x / mx.scale;
      if (my.scale !== scale.y) scroll.scrollTop = logical.y / my.scale;
      scale = { x: mx.scale, y: my.scale };
      logical = {
        x: Math.min(scroll.scrollLeft * scale.x, Math.max(0, cw - w)),
        y: Math.min(scroll.scrollTop * scale.y, Math.max(0, ch - h)),
      };
      return layoutSheet(geo, w, h, logical.x, logical.y, ext.rows, ext.cols);
    }

    function frame() {
      raf = 0;
      if (disposed) return;
      if (scroll.clientWidth !== w || scroll.clientHeight !== h || (window.devicePixelRatio || 1) !== dpr) resizeCanvas();
      layout = computeLayout();
      if (!layout) {
        ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
        ctx.fillStyle = theme.bg;
        ctx.fillRect(0, 0, w, h);
        return;
      }
      const sheet = store.activeSheet;
      const ext = store.extentOf(sheet);
      const rows = grownExtent(ext.rows, layout.rows.last, MAX_ROWS, 100);
      const cols = grownExtent(ext.cols, layout.cols.last, MAX_COLS, 26);
      if (rows > ext.rows || cols > ext.cols) {
        store.growExtent(sheet, rows, cols);
        schedule();
      }
      const result = paint({ ctx, dpr, layout, store, sheet, theme, now: Date.now(), reducedMotion: motionQuery.matches, compact: phone });
      positionOverlays(layout);
      requestEnsure(layout);
      if (result.animating) schedule();
    }

    // Loading cells ---------------------------------------------------------------

    function requestEnsure(l: SheetLayout) {
      const sheet = store.activeSheet;
      const key = `${sheet}|${l.rows.first}|${l.rows.last}|${l.cols.first}|${l.cols.last}|${l.geo.frozenRows}|${l.geo.frozenCols}|${store.preview ? "p" : "l"}`;
      if (key === ensureKey) return;
      const first = ensureKey === "";
      ensureKey = key;
      if (ensureTimer) clearTimeout(ensureTimer);
      const run = () => {
        ensureTimer = null;
        if (!layout || disposed) return;
        const mr = Math.max(20, layout.rows.last - layout.rows.first + 1);
        const mc = Math.max(6, layout.cols.last - layout.cols.first + 1);
        session.ensure(store.activeSheet, visibleRanges(layout, mr, mc));
      };
      if (first) run();
      else ensureTimer = setTimeout(run, 60);
    }

    // Overlays: the input proxy over the active cell, the phone's selection handles --------

    function positionOverlays(l: SheetLayout) {
      const a = store.active;
      const g = cellRect(l, a.r, a.c);
      const visible = g.x + g.w > l.geo.headerW && g.y + g.h > l.geo.headerH && g.x < w && g.y < h;
      if (proxy) {
        const e = store.edit;
        const sheetOk = !e || e.sheet === store.activeSheet;
        if (e && e.origin === "cell" && sheetOk) {
          ctx.font = `13px ${theme.font}`;
          const lines = e.text.split("\n");
          const textW = Math.max(...lines.map((s) => ctx.measureText(s).width));
          const width = Math.min(Math.max(g.w, textW + 28), Math.max(g.w, w - g.x - 4));
          const height = Math.max(g.h, lines.length * 18 + 6);
          proxy.style.left = `${g.x}px`;
          proxy.style.top = `${g.y}px`;
          proxy.style.width = `${width}px`;
          proxy.style.height = `${height}px`;
        } else if (visible) {
          proxy.style.left = `${g.x}px`;
          proxy.style.top = `${g.y}px`;
          proxy.style.width = `${Math.max(2, g.w)}px`;
          proxy.style.height = `${Math.max(2, g.h)}px`;
        } else {
          proxy.style.left = "-100px";
          proxy.style.top = "0px";
        }
      }
      if (handleA && handleB) {
        const r = store.range;
        const huge = r.c1 - r.c0 > 2000 || r.r1 - r.r0 > 100000;
        const rect = rangeRect(l, l.geo.merges.expand(r));
        const tl = { x: rect.x, y: rect.y };
        const br = { x: rect.x + rect.w, y: rect.y + rect.h };
        const inside = (p: { x: number; y: number }) => p.x >= l.geo.headerW - 2 && p.y >= l.geo.headerH - 2 && p.x <= w + 2 && p.y <= h + 2;
        const show = phone && !huge && !store.edit;
        for (const [el, p] of [[handleA, tl], [handleB, br]] as const) {
          if (show && inside(p)) {
            el.style.display = "block";
            el.style.transform = `translate(${p.x}px, ${p.y}px)`;
          } else {
            el.style.display = "none";
          }
        }
      }
    }

    // Scrolling to a cell -----------------------------------------------------------

    function reveal(cell: Cell) {
      if (!layout) layout = computeLayout();
      if (!layout) return;
      const sheet = store.activeSheet;
      const m = layout.geo.merges.find(cell.r, cell.c);
      const r = m ? m.r0 : cell.r;
      const c = m ? m.c0 : cell.c;
      if (store.growExtent(sheet, r + 100, c + 26)) layout = computeLayout();
      if (!layout) return;
      const nx = scrollToShow(layout.cols, c);
      const ny = scrollToShow(layout.rows, r);
      if (nx !== layout.cols.scroll) scroll.scrollLeft = nx / scale.x;
      if (ny !== layout.rows.scroll) scroll.scrollTop = ny / scale.y;
      schedule();
    }

    function focusProxy() {
      if (phone) return;
      proxy?.focus({ preventScroll: true });
    }

    // Input: pointer --------------------------------------------------------------------

    const local = (e: { clientX: number; clientY: number }) => {
      const r = scroll.getBoundingClientRect();
      return { x: e.clientX - r.left, y: e.clientY - r.top };
    };

    function firstVisible(): Cell {
      return layout ? { r: layout.rows.frozen > 0 ? 0 : layout.rows.first, c: layout.cols.frozen > 0 ? 0 : layout.cols.first } : { r: 0, c: 0 };
    }

    function commitIfEditing() {
      if (store.edit) commitEdit(store, session, null);
    }

    function startEdit() {
      if (store.readOnly) return;
      const text = store.editTextAt(store.active.r, store.active.c);
      if (phone) {
        focusProxyRef.current?.focus({ preventScroll: true });
        store.beginEdit(text, "bar", "edit");
      } else {
        reveal(store.active);
        store.beginEdit(text, "cell", "edit");
      }
    }

    function selectAtPoint(p: { x: number; y: number }, g: Extract<Gesture, { type: "select" }>) {
      if (!layout) return;
      const cx = Math.max(layout.geo.headerW + 1, Math.min(w - 1, p.x));
      const cy = Math.max(layout.geo.headerH + 1, Math.min(h - 1, p.y));
      const sheetFirst = firstVisible();
      if (g.mode === "cell") {
        const hit = hitTest(layout, cx, cy);
        if (hit.kind === "cell") extendTo(store, { r: hit.r, c: hit.c });
      } else if (g.mode === "col") {
        const c = layout.cols.hit(cx);
        if (c >= 0) selectCols(store, g.anchor, c, sheetFirst.r);
      } else {
        const r = layout.rows.hit(cy);
        if (r >= 0) selectRows(store, g.anchor, r, sheetFirst.c);
      }
    }

    function moveHandle(p: { x: number; y: number }, g: Extract<Gesture, { type: "handle" }>) {
      if (!layout) return;
      const cx = Math.max(layout.geo.headerW + 1, Math.min(w - 1, p.x + g.offX));
      const cy = Math.max(layout.geo.headerH + 1, Math.min(h - 1, p.y + g.offY));
      const hit = hitTest(layout, cx, cy);
      if (hit.kind !== "cell") return;
      const range = layout.geo.merges.expand({
        r0: Math.min(g.fixed.r, hit.r), c0: Math.min(g.fixed.c, hit.c), r1: Math.max(g.fixed.r, hit.r), c1: Math.max(g.fixed.c, hit.c),
      });
      store.select(g.fixed, { r: hit.r, c: hit.c }, range);
    }

    // While a drag is near an edge the grid scrolls by itself.
    function autoscrollTick() {
      autoscroll = 0;
      if (!gesture || !layout || (gesture.type !== "select" && gesture.type !== "handle")) return;
      const margin = 28;
      let dx = 0;
      let dy = 0;
      const left = layout.cols.scrollStart;
      const top = layout.rows.scrollStart;
      if (last.x > w - margin) dx = Math.min(30, (last.x - (w - margin)) / 2 + 4);
      else if (last.x < left + margin) dx = -Math.min(30, (left + margin - last.x) / 2 + 4);
      if (last.y > h - margin) dy = Math.min(30, (last.y - (h - margin)) / 2 + 4);
      else if (last.y < top + margin) dy = -Math.min(30, (top + margin - last.y) / 2 + 4);
      if (gesture.type === "select" && gesture.mode === "col") dy = 0;
      if (gesture.type === "select" && gesture.mode === "row") dx = 0;
      if (dx || dy) {
        scroll.scrollLeft += dx / scale.x;
        scroll.scrollTop += dy / scale.y;
        layout = computeLayout();
        if (gesture.type === "select") selectAtPoint(last, gesture);
        else moveHandle(last, gesture);
        autoscroll = requestAnimationFrame(autoscrollTick);
      }
    }

    function onPointerDown(e: PointerEvent) {
      if (!layout) return;
      const p = local(e);
      if (p.x > scroll.clientWidth || p.y > scroll.clientHeight) return; // on a scrollbar
      last = p;
      if (e.pointerType === "touch") {
        const hit = hitTest(layout, p.x, p.y);
        const g: Extract<Gesture, { type: "touch" }> = {
          type: "touch", x0: p.x, y0: p.y, t0: performance.now(), sx: scroll.scrollLeft, sy: scroll.scrollTop,
          moved: false, timer: null, fired: false, hit,
        };
        g.timer = setTimeout(() => {
          g.timer = null;
          if (g.moved || gesture !== g) return;
          g.fired = true;
          if (g.hit.kind === "cell") {
            const inRange = g.hit.r >= store.range.r0 && g.hit.r <= store.range.r1 && g.hit.c >= store.range.c0 && g.hit.c <= store.range.c1;
            if (!inRange) selectCell(store, { r: g.hit.r, c: g.hit.c });
          } else if (g.hit.kind === "row") selectRows(store, g.hit.r, g.hit.r, firstVisible().c);
          else if (g.hit.kind === "col") selectCols(store, g.hit.c, g.hit.c, firstVisible().r);
          navigator.vibrate?.(8);
          onMenu({ x: e.clientX, y: e.clientY });
        }, LONG_PRESS_MS);
        gesture = g;
        pointerId = e.pointerId;
        return;
      }
      if (e.button !== 0) return;
      commitIfEditing();
      e.preventDefault();
      focusProxy();
      const edge = store.readOnly ? null : edgeHit(layout, p.x, p.y, 4);
      if (edge) {
        const l = edge.axis === "col" ? layout.cols : layout.rows;
        gesture = { type: "resize", axis: edge.axis, index: edge.index, start: edge.axis === "col" ? p.x : p.y, startSize: l.size(edge.index), size: l.size(edge.index) };
      } else {
        const hit = hitTest(layout, p.x, p.y);
        if (hit.kind === "cell") {
          if (e.shiftKey) extendTo(store, { r: hit.r, c: hit.c });
          else selectCell(store, { r: hit.r, c: hit.c });
          gesture = { type: "select", mode: "cell", anchor: 0 };
        } else if (hit.kind === "col") {
          if (e.shiftKey) selectCols(store, store.active.c, hit.c, store.active.r);
          else selectCols(store, hit.c, hit.c, firstVisible().r);
          gesture = { type: "select", mode: "col", anchor: e.shiftKey ? store.active.c : hit.c };
        } else if (hit.kind === "row") {
          if (e.shiftKey) selectRows(store, store.active.r, hit.r, store.active.c);
          else selectRows(store, hit.r, hit.r, firstVisible().c);
          gesture = { type: "select", mode: "row", anchor: e.shiftKey ? store.active.r : hit.r };
        } else if (hit.kind === "corner") {
          const f = firstVisible();
          selectAll(store, f.r, f.c);
        }
      }
      if (gesture) {
        pointerId = e.pointerId;
        try {
          scroll.setPointerCapture(e.pointerId);
        } catch {
          /* the pointer is gone already */
        }
      }
    }

    function onPointerMove(e: PointerEvent) {
      const p = local(e);
      last = p;
      const g = gesture;
      if (!g) {
        if (e.pointerType === "mouse" && layout) {
          // The cell under the pointer shows the name tag of anyone who is on it.
          const h = hitTest(layout, p.x, p.y);
          const cell = h.kind === "cell" ? { r: h.r, c: h.c } : null;
          const was = store.hoverCell;
          if (cell?.r !== was?.r || cell?.c !== was?.c) {
            store.hoverCell = cell;
            if (store.users.length > 1) schedule();
          }
        }
        if (e.pointerType === "mouse" && layout && !store.readOnly) {
          const edge = edgeHit(layout, p.x, p.y, 4);
          scroll.style.cursor = edge ? (edge.axis === "col" ? "col-resize" : "row-resize") : "";
        }
        return;
      }
      if (e.pointerId !== pointerId) return;
      if (g.type === "touch") {
        if (!g.moved && (Math.abs(p.x - g.x0) > TOUCH_SLOP || Math.abs(p.y - g.y0) > TOUCH_SLOP)) {
          g.moved = true;
          if (g.timer) clearTimeout(g.timer);
          g.timer = null;
        }
        return;
      }
      if (g.type === "select") {
        selectAtPoint(p, g);
        if (!autoscroll) autoscroll = requestAnimationFrame(autoscrollTick);
      } else if (g.type === "handle") {
        moveHandle(p, g);
        if (!autoscroll) autoscroll = requestAnimationFrame(autoscrollTick);
      } else if (g.type === "resize" && layout) {
        const pos = g.axis === "col" ? p.x : p.y;
        g.size = Math.max(g.axis === "col" ? 12 : 8, Math.round(g.startSize + pos - g.start));
        store.resizeGuide = { axis: g.axis, index: g.index, size: g.size };
        store.notify();
      }
    }

    function onPointerUp(e: PointerEvent) {
      const g = gesture;
      if (!g || e.pointerId !== pointerId) return;
      gesture = null;
      if (autoscroll) cancelAnimationFrame(autoscroll);
      autoscroll = 0;
      if (g.type === "resize") {
        store.resizeGuide = null;
        store.notify();
        if (g.size !== g.startSize) {
          // Resizing one of several selected rows or columns resizes them all.
          const r = store.range;
          const whole = g.axis === "col" ? r.r0 === 0 && r.r1 >= MAX_ROWS - 1 : r.c0 === 0 && r.c1 >= MAX_COLS - 1;
          const lo = g.axis === "col" ? r.c0 : r.r0;
          const hi = g.axis === "col" ? r.c1 : r.r1;
          const all = whole && g.index >= lo && g.index <= hi;
          session.apply({ type: "resize", sheet: store.activeSheet, axis: g.axis, index: all ? lo : g.index, count: all ? hi - lo + 1 : 1, size: g.size });
        }
        return;
      }
      if (g.type !== "touch") return;
      if (g.timer) clearTimeout(g.timer);
      if (g.fired || g.moved) return;
      if (scroll.scrollLeft !== g.sx || scroll.scrollTop !== g.sy) return;
      if (performance.now() - g.t0 > 600) return;
      onTap(g.hit);
    }

    function onTap(hit: ReturnType<typeof hitTest>) {
      const now = performance.now();
      if (hit.kind === "cell") {
        const sameAsActive = store.active.r === hit.r && store.active.c === hit.c;
        const single = store.range.r0 === store.range.r1 && store.range.c0 === store.range.c1;
        const merged = store.mergeIndex().find(hit.r, hit.c);
        const isActive = sameAsActive || (merged !== undefined && merged.r0 === store.active.r && merged.c0 === store.active.c);
        const doubleTap = lastTap.r === hit.r && lastTap.c === hit.c && now - lastTap.t < DOUBLE_TAP_MS;
        lastTap = { t: now, r: hit.r, c: hit.c };
        if (store.edit) commitEdit(store, session, null);
        if ((isActive && single) || doubleTap) {
          selectCell(store, { r: hit.r, c: hit.c });
          startEdit();
        } else {
          selectCell(store, { r: hit.r, c: hit.c });
        }
      } else {
        if (store.edit) commitEdit(store, session, null);
        const f = firstVisible();
        if (hit.kind === "col") selectCols(store, hit.c, hit.c, f.r);
        else if (hit.kind === "row") selectRows(store, hit.r, hit.r, f.c);
        else if (hit.kind === "corner") selectAll(store, f.r, f.c);
      }
    }

    function onDoubleClick(e: MouseEvent) {
      if (!layout || phone) return;
      const p = local(e);
      const hit = hitTest(layout, p.x, p.y);
      if (hit.kind === "cell") startEdit();
    }

    function onContextMenu(e: MouseEvent) {
      e.preventDefault();
      if (!layout) return;
      const p = local(e);
      const hit = hitTest(layout, p.x, p.y);
      const inside = (r: number, c: number) => r >= store.range.r0 && r <= store.range.r1 && c >= store.range.c0 && c <= store.range.c1;
      if (hit.kind === "cell" && !inside(hit.r, hit.c)) selectCell(store, { r: hit.r, c: hit.c });
      else if (hit.kind === "col" && !(store.range.r0 === 0 && store.range.r1 >= MAX_ROWS - 1 && hit.c >= store.range.c0 && hit.c <= store.range.c1)) selectCols(store, hit.c, hit.c, firstVisible().r);
      else if (hit.kind === "row" && !(store.range.c0 === 0 && store.range.c1 >= MAX_COLS - 1 && hit.r >= store.range.r0 && hit.r <= store.range.r1)) selectRows(store, hit.r, hit.r, firstVisible().c);
      else if (hit.kind === "corner" || hit.kind === "none") return;
      focusProxy();
      onMenu({ x: e.clientX, y: e.clientY });
    }

    // Selection handles on the phone.
    function onHandleDown(which: "a" | "b", e: PointerEvent) {
      if (!layout) return;
      e.preventDefault();
      e.stopPropagation();
      const r = layout.geo.merges.expand(store.range);
      const rect = rangeRect(layout, r);
      const el = which === "a" ? handleA! : handleB!;
      const corner = which === "a" ? { x: rect.x, y: rect.y } : { x: rect.x + rect.w, y: rect.y + rect.h };
      const p = local(e);
      const fixed: Cell = which === "a" ? { r: r.r1, c: r.c1 } : { r: r.r0, c: r.c0 };
      gesture = { type: "handle", fixed, offX: corner.x - p.x + (which === "a" ? 6 : -6), offY: corner.y - p.y + (which === "a" ? 6 : -6) };
      pointerId = e.pointerId;
      last = p;
      el.setPointerCapture(e.pointerId);
    }
    const downA = (e: PointerEvent) => onHandleDown("a", e);
    const downB = (e: PointerEvent) => onHandleDown("b", e);
    const handleMove = (e: PointerEvent) => {
      if (gesture?.type === "handle" && e.pointerId === pointerId) {
        const p = local(e);
        last = p;
        moveHandle(p, gesture);
        if (!autoscroll) autoscroll = requestAnimationFrame(autoscrollTick);
      }
    };
    const handleUp = (e: PointerEvent) => {
      if (gesture?.type === "handle" && e.pointerId === pointerId) {
        gesture = null;
        if (autoscroll) cancelAnimationFrame(autoscroll);
        autoscroll = 0;
      }
    };

    // Input: keyboard ------------------------------------------------------------------------

    function afterMove(cell: Cell) {
      reveal(cell);
      focusProxy();
    }

    function onKeyDown(e: KeyboardEvent) {
      if (e.isComposing || e.keyCode === 229) return;
      const mod = IS_MAC ? e.metaKey : e.ctrlKey;
      const ed = store.edit;
      if (ed) {
        if (ed.origin !== "cell") return;
        const arrow = ({ ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right" } as Record<string, Dir>)[e.key];
        if (e.key === "Enter") {
          e.preventDefault();
          if (e.altKey && proxy) {
            proxy.setRangeText("\n", proxy.selectionStart, proxy.selectionEnd, "end");
            store.setEditText(proxy.value);
            return;
          }
          const next = commitEdit(store, session, e.shiftKey ? "shift-enter" : "enter");
          if (next) afterMove(next);
        } else if (e.key === "Tab") {
          e.preventDefault();
          const next = commitEdit(store, session, e.shiftKey ? "shift-tab" : "tab");
          if (next) afterMove(next);
        } else if (e.key === "Escape") {
          e.preventDefault();
          store.endEdit();
          store.tabRun = null;
        } else if (arrow && ed.mode === "enter" && !e.shiftKey && !mod && !e.altKey) {
          e.preventDefault();
          commitEdit(store, session, null);
          afterMove(moveSelection(store, arrow, { extend: false, jump: false }));
        }
        return;
      }
      const shift = e.shiftKey;
      const arrow = ({ ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right" } as Record<string, Dir>)[e.key];
      if (arrow) {
        e.preventDefault();
        afterMove(moveSelection(store, arrow, { extend: shift, jump: mod }));
        return;
      }
      switch (e.key) {
        case "Enter":
          e.preventDefault();
          afterMove(advance(store, "enter", shift));
          return;
        case "Tab":
          e.preventDefault();
          afterMove(advance(store, "tab", shift));
          return;
        case "Home": {
          e.preventDefault();
          const r = mod ? 0 : store.active.r;
          const cell = { r, c: 0 };
          if (shift) {
            extendTo(store, cell);
          } else selectCell(store, cell);
          afterMove(cell);
          return;
        }
        case "End": {
          if (!mod) return;
          e.preventDefault();
          const meta = store.currentMeta();
          const cell = { r: Math.max(0, (meta?.rows ?? 1) - 1), c: Math.max(0, (meta?.cols ?? 1) - 1) };
          if (shift) extendTo(store, cell);
          else selectCell(store, cell);
          afterMove(cell);
          return;
        }
        case "PageDown":
        case "PageUp": {
          e.preventDefault();
          if (!layout) return;
          const n = Math.max(1, layout.rows.last - layout.rows.first - 1);
          const sign = e.key === "PageDown" ? 1 : -1;
          const cell = moveBy(store, sign * n, 0, shift);
          afterMove(cell);
          return;
        }
        case "Delete":
        case "Backspace":
          e.preventDefault();
          clearContents(store, session);
          return;
        case "F2":
          e.preventDefault();
          startEdit();
          return;
        case "Escape":
          store.tabRun = null;
          return;
      }
      if (mod) {
        const k = e.key.toLowerCase();
        if (k === "a") {
          e.preventDefault();
          selectAll(store, 0, 0);
        } else if (k === "z") {
          e.preventDefault();
          if (shift) session.redo();
          else session.undo();
        } else if (k === "y" && !IS_MAC) {
          e.preventDefault();
          session.redo();
        } else if (k === "b" || k === "i" || k === "u") {
          e.preventDefault();
          toggleFlag(store, session, k === "b" ? "bold" : k === "i" ? "italic" : "underline");
        }
      }
    }

    // An input method starts composing in the (empty) proxy before any `input` event.
    function onCompositionStart() {
      if (!store.edit && !store.readOnly) {
        reveal(store.active);
        store.beginEdit("", "cell", "enter");
      }
    }

    function onCopy(e: ClipboardEvent) {
      if (store.edit) return;
      e.preventDefault();
      e.clipboardData?.setData("text/plain", selectionText(store));
    }
    function onCut(e: ClipboardEvent) {
      if (store.edit) return;
      e.preventDefault();
      e.clipboardData?.setData("text/plain", selectionText(store));
      clearContents(store, session);
    }
    function onPaste(e: ClipboardEvent) {
      if (store.edit) return;
      e.preventDefault();
      const text = e.clipboardData?.getData("text/plain") ?? "";
      if (!pasteText(store, session, text)) session.errors.emit({ kind: "invalid_op", reason: "too_many_cells" });
    }
    function onProxyBlur(e: FocusEvent) {
      // Clicking somewhere else finishes the edit, as in other spreadsheets; leaving the window does not.
      const next = e.relatedTarget as Node | null;
      if (store.edit?.origin === "cell" && document.hasFocus() && !(next && hostRef.current?.contains(next))) {
        commitEdit(store, session, null);
      }
    }

    // Store changes -------------------------------------------------------------------------------

    const unsubscribe = store.subscribe(() => {
      if (store.activeSheet !== lastSheet) {
        lastSheet = store.activeSheet;
        scroll.scrollLeft = 0;
        scroll.scrollTop = 0;
        ensureKey = "";
      }
      const key = `${store.activeSheet}|${store.range.r0},${store.range.c0},${store.range.r1},${store.range.c1}|${store.active.r},${store.active.c}|${store.edit ? 1 : 0}`;
      if (key !== presenceKey) {
        presenceKey = key;
        session.reportPresence();
      }
      schedule();
    });

    const ro = new ResizeObserver(() => {
      schedule();
      if (store.edit) requestAnimationFrame(() => reveal(store.active));
    });
    ro.observe(scroll);
    const onScroll = () => schedule();
    scroll.addEventListener("scroll", onScroll, { passive: true });
    scroll.addEventListener("pointerdown", onPointerDown);
    scroll.addEventListener("pointermove", onPointerMove);
    const onPointerLeave = () => {
      if (store.hoverCell) {
        store.hoverCell = null;
        schedule();
      }
    };
    scroll.addEventListener("pointerleave", onPointerLeave);
    scroll.addEventListener("pointerup", onPointerUp);
    scroll.addEventListener("pointercancel", onPointerUp);
    scroll.addEventListener("dblclick", onDoubleClick);
    scroll.addEventListener("contextmenu", onContextMenu);
    handleA?.addEventListener("pointerdown", downA);
    handleB?.addEventListener("pointerdown", downB);
    for (const el of [handleA, handleB]) {
      el?.addEventListener("pointermove", handleMove);
      el?.addEventListener("pointerup", handleUp);
      el?.addEventListener("pointercancel", handleUp);
    }
    proxy?.addEventListener("keydown", onKeyDown);
    proxy?.addEventListener("compositionstart", onCompositionStart);
    proxy?.addEventListener("copy", onCopy);
    proxy?.addEventListener("cut", onCut);
    proxy?.addEventListener("paste", onPaste);
    proxy?.addEventListener("blur", onProxyBlur);
    const onTheme = () => {
      theme = readTheme(scroll, darkQuery.matches);
      schedule();
    };
    darkQuery.addEventListener("change", onTheme);
    motionQuery.addEventListener("change", schedule);

    apiRef.current = {
      focus: focusProxy,
      reveal,
      startEdit,
      showRange: (range) => {
        store.select({ r: range.r0, c: range.c0 }, { r: range.r1, c: range.c1 }, range);
        reveal({ r: range.r0, c: range.c0 });
      },
    };
    resizeCanvas();
    schedule();
    focusProxy();

    return () => {
      disposed = true;
      if (raf) cancelAnimationFrame(raf);
      if (autoscroll) cancelAnimationFrame(autoscroll);
      if (ensureTimer) clearTimeout(ensureTimer);
      unsubscribe();
      ro.disconnect();
      scroll.removeEventListener("scroll", onScroll);
      scroll.removeEventListener("pointerdown", onPointerDown);
      scroll.removeEventListener("pointermove", onPointerMove);
      scroll.removeEventListener("pointerleave", onPointerLeave);
      scroll.removeEventListener("pointerup", onPointerUp);
      scroll.removeEventListener("pointercancel", onPointerUp);
      scroll.removeEventListener("dblclick", onDoubleClick);
      scroll.removeEventListener("contextmenu", onContextMenu);
      handleA?.removeEventListener("pointerdown", downA);
      handleB?.removeEventListener("pointerdown", downB);
      for (const el of [handleA, handleB]) {
        el?.removeEventListener("pointermove", handleMove);
        el?.removeEventListener("pointerup", handleUp);
        el?.removeEventListener("pointercancel", handleUp);
      }
      proxy?.removeEventListener("keydown", onKeyDown);
      proxy?.removeEventListener("compositionstart", onCompositionStart);
      proxy?.removeEventListener("copy", onCopy);
      proxy?.removeEventListener("cut", onCut);
      proxy?.removeEventListener("paste", onPaste);
      proxy?.removeEventListener("blur", onProxyBlur);
      darkQuery.removeEventListener("change", onTheme);
      motionQuery.removeEventListener("change", schedule);
      apiRef.current = null;
    };
  }, [store, session, phone, apiRef, onMenu]);

  // The caret goes to the end of the text when an edit starts in the cell.
  useLayoutEffect(() => {
    const el = proxyRef.current;
    if (editing && el) {
      el.focus({ preventScroll: true });
      const n = el.value.length;
      el.setSelectionRange(n, n);
    }
  }, [editing]);

  const style = edit?.origin === "cell" ? "grid-proxy editing" : "grid-proxy";
  return (
    <div className={`grid-host${phone ? " phone" : ""}`} ref={hostRef}>
      <div className="grid-scroll" ref={scrollRef}>
        <div className="grid-spacer" ref={spacerRef}>
          <canvas ref={canvasRef} className="grid-canvas" />
        </div>
      </div>
      {phone ? (
        <>
          <input ref={focusProxyRef} className="grid-focus-proxy" aria-hidden="true" tabIndex={-1} readOnly />
          <div ref={handleARef} className="sel-handle" aria-hidden="true"><span /></div>
          <div ref={handleBRef} className="sel-handle" aria-hidden="true"><span /></div>
        </>
      ) : (
        <textarea
          ref={proxyRef}
          className={style}
          aria-label={t("grid.label")}
          value={edit?.origin === "cell" ? edit.text : ""}
          onChange={(e) => {
            if (store.readOnly) return;
            if (store.edit) store.setEditText(e.target.value);
            else store.beginEdit(e.target.value, "cell", "enter");
          }}
          spellCheck={false}
          autoComplete="off"
          autoCorrect="off"
          autoCapitalize="off"
          rows={1}
          wrap="off"
        />
      )}
      <div className="sr-only" aria-live="polite" role="status">{announcement}</div>
    </div>
  );
}

