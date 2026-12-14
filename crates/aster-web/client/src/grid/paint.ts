// The canvas painter: one function that draws the visible part of a sheet.
// It paints column letters and row numbers, grid lines, fills, borders, text
// (clipped, wrapped, running over empty neighbours, or "####"), merged cells,
// frozen panes, the selection, other people's selections and flashes. It reads
// the store and the layout and keeps no state of its own except a cache of
// measured text widths.

import type { CellKind, Presence, Range, SheetPresence } from "../protocol";
import { MAX_COLS } from "../protocol";
import { colName, rangeContains } from "../store/a1";
import { FLASH_MS, type DocStore } from "../store/doc";
import { type AxisLayout, type CellRect, type SheetLayout, cellRect, rangeRect } from "./geometry";
import { type Theme, textColor } from "./theme";

export type PaintParams = {
  ctx: CanvasRenderingContext2D;
  dpr: number;
  layout: SheetLayout;
  store: DocStore;
  sheet: number;
  theme: Theme;
  now: number;
  reducedMotion: boolean;
  /** Draw the phone's larger header text. */
  compact: boolean;
};

const PAD = 4;
const widths = new Map<string, number>();

function measure(ctx: CanvasRenderingContext2D, font: string, text: string): number {
  const key = `${font}\u0000${text}`;
  let w = widths.get(key);
  if (w === undefined) {
    if (widths.size > 20_000) widths.clear();
    ctx.font = font;
    w = ctx.measureText(text).width;
    widths.set(key, w);
  }
  return w;
}

/** The part of one axis that a zone covers: the frozen indexes, or the scrolling ones that are on screen. */
type Zone = { start: number; end: number; from: number; to: number };

function zonesOf(l: AxisLayout, size: number): { frozen: Zone | null; scroll: Zone | null } {
  let frozen: Zone | null = null;
  if (l.frozen > 0) {
    let end = l.frozen - 1;
    // Only as many frozen indexes as fit; the rest are out of the viewport.
    while (end > 0 && l.pos(end) >= size) end--;
    frozen = { start: 0, end, from: l.header, to: Math.min(size, l.scrollStart) };
  }
  const scrollFrom = l.scrollStart;
  const scroll: Zone | null = l.last >= l.first && scrollFrom < size ? { start: l.first, end: l.last, from: scrollFrom, to: size } : null;
  return { frozen, scroll };
}

export type PaintResult = { animating: boolean };

export function paint(p: PaintParams): PaintResult {
  const { ctx, dpr, layout, theme } = p;
  const { width, height } = layout;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.fillStyle = theme.bg;
  ctx.fillRect(0, 0, width, height);
  ctx.textBaseline = "middle";

  const rz = zonesOf(layout.rows, height);
  const cz = zonesOf(layout.cols, width);
  const rowZones = [rz.frozen, rz.scroll].filter((z): z is Zone => z !== null);
  const colZones = [cz.frozen, cz.scroll].filter((z): z is Zone => z !== null);
  const sel = selectionRange(p);

  for (const rzone of rowZones) {
    for (const czone of colZones) {
      ctx.save();
      ctx.beginPath();
      ctx.rect(czone.from, rzone.from, czone.to - czone.from, rzone.to - rzone.from);
      ctx.clip();
      paintZone(p, rzone, czone, sel);
      ctx.restore();
    }
  }
  const animating = paintOverlays(p, sel);
  paintHeaders(p, rz, cz, sel);
  paintFrozenLines(p);
  paintGuide(p);
  return { animating };
}

function selectionRange(p: PaintParams): Range {
  return p.store.range;
}

// Cells -----------------------------------------------------------------------------------

type Cached = { x: number; y: number; w: number; h: number };

function paintZone(p: PaintParams, rzone: Zone, czone: Zone, sel: Range): void {
  const { ctx, layout, store, sheet, theme } = p;
  const data = store.data;
  if (!data) return;
  const { rows, cols } = layout;
  const colX: number[] = [];
  const colW: number[] = [];
  for (let c = czone.start; c <= czone.end; c++) {
    colX.push(cols.pos(c));
    colW.push(cols.size(c));
  }
  const rowY: number[] = [];
  const rowH: number[] = [];
  for (let r = rzone.start; r <= rzone.end; r++) {
    rowY.push(rows.pos(r));
    rowH.push(rows.size(r));
  }
  const cell = (r: number, c: number): Cached => ({ x: colX[c - czone.start]!, y: rowY[r - rzone.start]!, w: colW[c - czone.start]!, h: rowH[r - rzone.start]! });

  // 1. grid lines (every cell's right and bottom pixel)
  ctx.fillStyle = theme.grid;
  for (let i = 0; i < colX.length; i++) {
    if (colW[i]! > 0) ctx.fillRect(colX[i]! + colW[i]! - 1, rzone.from, 1, rzone.to - rzone.from);
  }
  for (let i = 0; i < rowY.length; i++) {
    if (rowH[i]! > 0) ctx.fillRect(czone.from, rowY[i]! + rowH[i]! - 1, czone.to - czone.from, 1);
  }

  const merges = layout.geo.merges.within({ r0: rzone.start, c0: czone.start, r1: rzone.end, c1: czone.end });
  const inMerge = (r: number, c: number) => merges.some((m) => rangeContains(m, r, c));

  // 2. placeholders for cells that were not loaded yet, and fills
  for (let r = rzone.start; r <= rzone.end; r++) {
    for (let c = czone.start; c <= czone.end; c++) {
      if (inMerge(r, c)) continue;
      const g = cell(r, c);
      if (g.w <= 0 || g.h <= 0) continue;
      if (!data.isLoaded(sheet, r, c)) {
        ctx.fillStyle = theme.placeholder;
        ctx.fillRect(g.x, g.y, g.w - 1, g.h - 1);
        continue;
      }
      const res = store.resolve(sheet, r, c);
      if (res.style.fill) {
        ctx.fillStyle = res.style.fill;
        ctx.fillRect(g.x, g.y, g.w, g.h);
      }
    }
  }
  for (const m of merges) {
    const g = cellRect(layout, m.r0, m.c0);
    const res = store.resolve(sheet, m.r0, m.c0);
    ctx.fillStyle = res.style.fill ?? theme.bg;
    ctx.fillRect(g.x, g.y, g.w, g.h);
    ctx.fillStyle = theme.grid;
    ctx.fillRect(g.x + g.w - 1, g.y, 1, g.h);
    ctx.fillRect(g.x, g.y + g.h - 1, g.w, 1);
  }

  // 3. selection fill (under the text, so the text stays readable)
  if (!(sel.r0 === sel.r1 && sel.c0 === sel.c1) && !p.store.edit) {
    const rect = rangeRect(layout, layout.geo.merges.expand(sel));
    ctx.fillStyle = theme.accentFill;
    ctx.fillRect(rect.x, rect.y, rect.w, rect.h);
  }

  // 4. text
  const zoneRect = { x: czone.from, y: rzone.from, w: czone.to - czone.from, h: rzone.to - rzone.from };
  for (let r = rzone.start; r <= rzone.end; r++) {
    for (let c = czone.start; c <= czone.end; c++) {
      if (inMerge(r, c)) continue;
      const g = cell(r, c);
      if (g.w <= 0 || g.h <= 0) continue;
      paintCellContent(p, r, c, g, zoneRect, czone.end, colW, czone.start);
    }
  }
  for (const m of merges) {
    paintCellContent(p, m.r0, m.c0, cellRect(layout, m.r0, m.c0), zoneRect, m.c0, [], 0, true);
  }

  // 5. borders (a merged block takes the borders of its top-left cell, around the whole block)
  for (const m of merges) {
    const b = store.resolve(sheet, m.r0, m.c0).style.border;
    if (b) paintBorders(ctx, b, cellRect(layout, m.r0, m.c0));
  }
  for (let r = rzone.start; r <= rzone.end; r++) {
    for (let c = czone.start; c <= czone.end; c++) {
      const res = store.resolve(sheet, r, c);
      const b = res.style.border;
      if (!b) continue;
      const g = inMerge(r, c) ? null : cell(r, c);
      if (g) paintBorders(ctx, b, g);
    }
  }
}

function paintBorders(ctx: CanvasRenderingContext2D, b: NonNullable<import("../protocol").Style["border"]>, g: CellRect): void {
  const side = (s: { style: string; color: string } | undefined, x0: number, y0: number, x1: number, y1: number) => {
    if (!s) return;
    ctx.save();
    ctx.strokeStyle = s.color;
    ctx.lineWidth = s.style === "medium" ? 2 : s.style === "thick" ? 3 : 1;
    if (s.style === "dashed") ctx.setLineDash([4, 3]);
    else if (s.style === "dotted") ctx.setLineDash([1, 2]);
    ctx.beginPath();
    ctx.moveTo(x0, y0);
    ctx.lineTo(x1, y1);
    ctx.stroke();
    if (s.style === "double") {
      ctx.beginPath();
      const dx = y0 === y1 ? 0 : 2;
      const dy = y0 === y1 ? 2 : 0;
      ctx.moveTo(x0 - dx, y0 - dy);
      ctx.lineTo(x1 - dx, y1 - dy);
      ctx.stroke();
    }
    ctx.restore();
  };
  const { x, y, w, h } = g;
  side(b.top, x, y + 0.5, x + w, y + 0.5);
  side(b.bottom, x, y + h - 0.5, x + w, y + h - 0.5);
  side(b.left, x + 0.5, y, x + 0.5, y + h);
  side(b.right, x + w - 0.5, y, x + w - 0.5, y + h);
}

function defaultAlign(kind: CellKind | undefined): "left" | "center" | "right" {
  if (kind === "number" || kind === "date") return "right";
  if (kind === "bool" || kind === "error") return "center";
  return "left";
}

function paintCellContent(
  p: PaintParams, r: number, c: number, g: CellRect, zone: CellRect, lastCol: number, colW: number[], firstCol: number, merged = false,
): void {
  const { ctx, store, sheet, theme } = p;
  const res = store.resolve(sheet, r, c);
  const view = res.view;
  const pending = res.pending;
  const style = res.style;
  if (!view || view.t === undefined || view.t === "") {
    if (pending) pendingMark(ctx, g, theme);
    return;
  }
  const px = style.font_size ? Math.round((style.font_size * 96) / 72) : 13;
  const font = `${style.italic ? "italic " : ""}${style.bold ? "600 " : ""}${px}px ${theme.font}`;
  const align = style.align ?? defaultAlign(view.k);
  const color = textColor(style, theme, view.tc);
  const lineH = Math.round(px * 1.3);
  // A line break only shows as a break in a cell that wraps; otherwise the text stays on one line.
  const text = style.wrap ? view.t : view.t.replace(/\s*[\r\n]+\s*/g, " ");
  const innerW = g.w - PAD * 2;
  ctx.font = font;
  ctx.fillStyle = color;
  ctx.textAlign = align;

  let lines: string[];
  let clipX = g.x;
  let clipW = g.w;
  const textW = measure(ctx, font, text);
  const isText = view.k === undefined || view.k === "text";

  if (style.wrap && isText) {
    lines = wrapText(ctx, font, text, innerW);
  } else if ((view.k === "number" || view.k === "date") && textW > innerW) {
    // A number that does not fit shows as ####, as in Excel, never as a cut-off digit string.
    const hash = measure(ctx, font, "#");
    lines = ["#".repeat(Math.max(1, Math.floor(innerW / hash)))];
  } else {
    lines = [text];
    if (isText && textW > innerW && !merged && align !== "center") {
      // Run over empty neighbours: to the right for left-aligned text, to the left for right-aligned,
      // as far as the zone goes and until a cell with something in it.
      let avail = g.w;
      if (align === "left") {
        let j = c + 1;
        while (avail - PAD * 2 < textW && j <= lastCol && j - firstCol < colW.length) {
          if (hasContent(store, sheet, r, j)) break;
          avail += colW[j - firstCol]!;
          j++;
        }
        clipW = Math.min(avail, zone.x + zone.w - g.x);
      } else {
        let j = c - 1;
        while (avail - PAD * 2 < textW && j >= firstCol && j - firstCol >= 0) {
          if (hasContent(store, sheet, r, j)) break;
          avail += colW[j - firstCol]!;
          j--;
        }
        clipX = Math.max(zone.x, g.x + g.w - avail);
        clipW = g.x + g.w - clipX;
      }
    }
  }

  const total = lines.length * lineH;
  const valign = style.valign ?? "bottom";
  let y0 = valign === "top" ? g.y + 2 : valign === "middle" ? g.y + (g.h - total) / 2 : g.y + g.h - 2 - total;
  y0 = Math.max(y0, g.y + 1);
  const x = align === "left" ? g.x + PAD : align === "right" ? g.x + g.w - PAD : g.x + g.w / 2;

  ctx.save();
  ctx.beginPath();
  ctx.rect(clipX, g.y, clipW - 1, g.h - 1);
  ctx.clip();
  lines.forEach((line, i) => {
    const y = y0 + i * lineH + lineH / 2;
    ctx.fillText(line, x, y);
    if (style.underline || style.strike) {
      const w = measure(ctx, font, line);
      const x0 = align === "left" ? x : align === "right" ? x - w : x - w / 2;
      ctx.fillRect(x0, Math.round(y + (style.underline ? px * 0.45 : -px * 0.05)), w, 1);
    }
  });
  ctx.restore();
  if (pending) pendingMark(ctx, g, theme);
}

function pendingMark(ctx: CanvasRenderingContext2D, g: CellRect, theme: Theme): void {
  ctx.fillStyle = theme.accent;
  ctx.beginPath();
  ctx.moveTo(g.x + g.w - 6, g.y);
  ctx.lineTo(g.x + g.w, g.y);
  ctx.lineTo(g.x + g.w, g.y + 6);
  ctx.closePath();
  ctx.fill();
}

function hasContent(store: DocStore, sheet: number, r: number, c: number): boolean {
  const v = store.resolve(sheet, r, c).view;
  return v !== undefined && v.t !== undefined && v.t !== "";
}

/** Greedy wrapping; a line also breaks inside a word that is too long, and between CJK characters. */
export function wrapText(ctx: CanvasRenderingContext2D, font: string, text: string, maxW: number): string[] {
  const out: string[] = [];
  for (const para of text.split("\n")) {
    let line = "";
    for (const token of para.split(/(?<=[\s　-鿿＀-￯])|(?=[　-鿿＀-￯])/)) {
      if (token === "") continue;
      if (measure(ctx, font, line + token) <= maxW || line === "") {
        line += token;
        // A single token longer than the cell is cut by characters.
        while (measure(ctx, font, line) > maxW && line.length > 1) {
          let cut = line.length - 1;
          while (cut > 1 && measure(ctx, font, line.slice(0, cut)) > maxW) cut--;
          out.push(line.slice(0, cut));
          line = line.slice(cut);
        }
      } else {
        out.push(line.trimEnd());
        line = token.trimStart();
      }
    }
    out.push(line.trimEnd());
  }
  return out;
}

// Selection, other people, flashes ----------------------------------------------------------------

function paintOverlays(p: PaintParams, sel: Range): boolean {
  const { ctx, layout, store, theme } = p;
  const { width, height } = layout;
  ctx.save();
  ctx.beginPath();
  ctx.rect(layout.geo.headerW, layout.geo.headerH, width - layout.geo.headerW, height - layout.geo.headerH);
  ctx.clip();

  // Flashes of changes by other people.
  let animating = false;
  const now = p.now;
  store.pruneFlashes(now);
  const tags: { rect: CellRect; color: string; name: string; alpha: number }[] = [];
  for (const f of store.preview ? [] : store.flashes) {
    if (f.sheet !== p.sheet) continue;
    const age = now - f.at;
    const life = FLASH_MS * (f.name ? 2.5 : 1);
    const g = cellRect(layout, f.r, f.c);
    if (g.x > width || g.y > height || g.x + g.w < 0 || g.y + g.h < 0) continue;
    const alpha = p.reducedMotion ? 0.22 : 0.4 * (1 - age / life);
    ctx.globalAlpha = Math.max(0, alpha);
    ctx.fillStyle = f.color;
    ctx.fillRect(g.x, g.y, g.w, g.h);
    ctx.globalAlpha = 1;
    if (f.name) tags.push({ rect: g, color: f.color, name: f.name, alpha: 1 });
    if (!p.reducedMotion) animating = true;
  }
  if (store.flashes.some((f) => f.sheet === p.sheet) && p.reducedMotion) animating = true; // repaint once more at the end
  for (const t of tags) drawTag(ctx, theme, t.rect, t.color, t.name, width, t.alpha);

  // Other people's selections.
  const people = store.othersOnSheet();
  const drawnTags: { rect: CellRect; color: string; name: string; alpha: number }[] = [];
  for (const u of people) if (paintPerson(p, u, drawnTags)) animating = true;

  // This person's own selection.
  if (!store.edit || store.edit.origin === "bar") paintOwnSelection(p, sel);
  ctx.restore();
  for (const t of drawnTags) {
    ctx.save();
    ctx.beginPath();
    ctx.rect(layout.geo.headerW, layout.geo.headerH, width - layout.geo.headerW, height - layout.geo.headerH);
    ctx.clip();
    drawTag(ctx, theme, t.rect, t.color, t.name, width, t.alpha);
    ctx.restore();
  }
  return animating;
}

/** How long a name tag stays after someone moves or edits, and how long it takes to fade. */
export const TAG_MS = 3000;
export const TAG_FADE_MS = 400;

/** How visible a name tag is: full for a few seconds, then it fades (at once with reduced motion); full again while hovered. */
export function tagAlpha(ageMs: number, hovered: boolean, reducedMotion: boolean): number {
  if (hovered || ageMs < TAG_MS) return 1;
  return reducedMotion ? 0 : Math.max(0, 1 - (ageMs - TAG_MS) / TAG_FADE_MS);
}

/** Draws one other person's selection; returns true while their tag is still fading, so the painter keeps going. */
function paintPerson(p: PaintParams, u: Presence & SheetPresence, tags: { rect: CellRect; color: string; name: string; alpha: number }[]): boolean {
  const { ctx, layout, store } = p;
  if (!u.selection || !u.active) return false;
  const range = layout.geo.merges.expand(u.selection);
  const rect = rangeRect(layout, range);
  ctx.save();
  ctx.fillStyle = u.user.color;
  ctx.globalAlpha = 0.1;
  ctx.fillRect(rect.x, rect.y, rect.w, rect.h);
  ctx.globalAlpha = 1;
  ctx.strokeStyle = u.user.color;
  ctx.lineWidth = 1.5;
  ctx.strokeRect(rect.x + 0.75, rect.y + 0.75, rect.w - 1.5, rect.h - 1.5);
  const a = cellRect(layout, u.active.r, u.active.c);
  ctx.lineWidth = 2;
  if (u.editing) ctx.setLineDash([4, 3]);
  ctx.strokeRect(a.x + 1, a.y + 1, a.w - 2, a.h - 2);
  if (u.editing) {
    ctx.setLineDash([]);
    ctx.fillStyle = u.user.color;
    ctx.globalAlpha = 0.16;
    ctx.fillRect(a.x, a.y, a.w, a.h);
  }
  // After the tag fades only the border and a small corner mark remain, so the cell above stays readable.
  const age = p.now - (store.activity.get(u.user.id) ?? -Infinity);
  const hover = store.hoverCell;
  const hovered = hover !== null && sameCellOrMerge(layout, hover, u.active);
  const alpha = tagAlpha(age, hovered, p.reducedMotion);
  if (alpha > 0) tags.push({ rect: a, color: u.user.color, name: u.editing ? `${u.user.name} ✎` : u.user.name, alpha });
  if (alpha < 1) {
    ctx.fillStyle = u.user.color;
    ctx.globalAlpha = 1 - alpha;
    ctx.beginPath();
    ctx.moveTo(a.x, a.y);
    ctx.lineTo(a.x + 7, a.y);
    ctx.lineTo(a.x, a.y + 7);
    ctx.closePath();
    ctx.fill();
  }
  ctx.restore();
  return !hovered && age < TAG_MS + TAG_FADE_MS;
}

function sameCellOrMerge(layout: SheetLayout, hover: { r: number; c: number }, active: { r: number; c: number }): boolean {
  const m = layout.geo.merges.find(active.r, active.c);
  if (m) return rangeContains(m, hover.r, hover.c);
  return hover.r === active.r && hover.c === active.c;
}

function drawTag(ctx: CanvasRenderingContext2D, theme: Theme, g: CellRect, color: string, name: string, viewW: number, alpha = 1): void {
  ctx.save();
  ctx.globalAlpha = alpha;
  ctx.font = `600 11px ${theme.font}`;
  ctx.textBaseline = "middle";
  ctx.textAlign = "left";
  const w = Math.ceil(ctx.measureText(name).width) + 10;
  const h = 16;
  let x = g.x;
  if (x + w > viewW) x = viewW - w;
  const y = g.y - h >= 0 ? g.y - h : g.y + g.h;
  ctx.fillStyle = color;
  ctx.beginPath();
  ctx.roundRect(x, y, w, h, 3);
  ctx.fill();
  ctx.fillStyle = "#ffffff";
  ctx.fillText(name, x + 5, y + h / 2 + 0.5);
  ctx.restore();
}

function paintOwnSelection(p: PaintParams, sel: Range): void {
  const { ctx, layout, store, theme } = p;
  const geo = layout.geo;
  const range = geo.merges.expand(sel);
  const rect = rangeRect(layout, range);
  ctx.save();
  ctx.strokeStyle = theme.accent;
  ctx.lineWidth = 1;
  const single = sel.r0 === sel.r1 && sel.c0 === sel.c1;
  if (!single) ctx.strokeRect(rect.x + 0.5, rect.y + 0.5, rect.w - 1, rect.h - 1);
  const a = cellRect(layout, store.active.r, store.active.c);
  ctx.lineWidth = 2;
  ctx.strokeRect(a.x + 1, a.y + 1, a.w - 2, a.h - 2);
  ctx.restore();
}

// Headers -------------------------------------------------------------------------------------------

function paintHeaders(p: PaintParams, rz: ReturnType<typeof zonesOf>, cz: ReturnType<typeof zonesOf>, sel: Range): void {
  const { ctx, layout, theme } = p;
  const { headerW, headerH } = layout.geo;
  const { width, height } = layout;
  const fontPx = p.compact ? 12 : 11.5;
  ctx.font = `${fontPx}px ${theme.font}`;
  ctx.textBaseline = "middle";
  ctx.textAlign = "center";

  const wholeCols = sel.r0 === 0 && sel.r1 >= 1_048_575;
  const wholeRows = sel.c0 === 0 && sel.c1 >= MAX_COLS - 1;

  const strip = (horizontal: boolean, z: Zone | null, l: AxisLayout, s0: number, s1: number, whole: boolean) => {
    if (!z) return;
    ctx.save();
    ctx.beginPath();
    if (horizontal) ctx.rect(z.from, 0, z.to - z.from, headerH);
    else ctx.rect(0, z.from, headerW, z.to - z.from);
    ctx.clip();
    for (let i = z.start; i <= z.end; i++) {
      const pos = l.pos(i);
      const size = l.size(i);
      if (size <= 0) continue;
      const selected = i >= s0 && i <= s1;
      ctx.fillStyle = selected ? theme.headerSelectedBg : theme.headerBg;
      if (horizontal) ctx.fillRect(pos, 0, size, headerH);
      else ctx.fillRect(0, pos, headerW, size);
      ctx.fillStyle = theme.headerBorder;
      if (horizontal) ctx.fillRect(pos + size - 1, 0, 1, headerH);
      else ctx.fillRect(0, pos + size - 1, headerW, 1);
      if (selected && whole) {
        ctx.fillStyle = theme.accent;
        if (horizontal) ctx.fillRect(pos, headerH - 2, size, 2);
        else ctx.fillRect(headerW - 2, pos, 2, size);
      } else if (selected) {
        ctx.fillStyle = theme.accent;
        if (horizontal) ctx.fillRect(pos, headerH - 2, size, 2);
        else ctx.fillRect(headerW - 2, pos, 2, size);
      }
      ctx.fillStyle = selected ? theme.headerSelectedText : theme.headerText;
      const label = horizontal ? colName(i) : String(i + 1);
      if (horizontal) ctx.fillText(label, pos + size / 2, headerH / 2 + 0.5);
      else if (size >= 10) ctx.fillText(label, headerW / 2, pos + size / 2 + 0.5);
    }
    ctx.restore();
  };
  // Background of the strips first (also where no header cell reaches).
  ctx.fillStyle = theme.headerBg;
  ctx.fillRect(0, 0, width, headerH);
  ctx.fillRect(0, 0, headerW, height);
  strip(true, cz.frozen, layout.cols, sel.c0, sel.c1, wholeCols);
  strip(true, cz.scroll, layout.cols, sel.c0, sel.c1, wholeCols);
  strip(false, rz.frozen, layout.rows, sel.r0, sel.r1, wholeRows);
  strip(false, rz.scroll, layout.rows, sel.r0, sel.r1, wholeRows);
  // Corner with the select-all mark.
  ctx.fillStyle = theme.headerBg;
  ctx.fillRect(0, 0, headerW, headerH);
  ctx.fillStyle = theme.headerBorder;
  ctx.fillRect(headerW - 1, 0, 1, headerH);
  ctx.fillRect(0, headerH - 1, headerW, 1);
  ctx.fillStyle = theme.gridStrong;
  ctx.beginPath();
  ctx.moveTo(headerW - 5, headerH - 14);
  ctx.lineTo(headerW - 5, headerH - 5);
  ctx.lineTo(headerW - 14, headerH - 5);
  ctx.closePath();
  ctx.fill();
}

function paintFrozenLines(p: PaintParams): void {
  const { ctx, layout, theme } = p;
  ctx.fillStyle = theme.gridStrong;
  if (layout.geo.frozenCols > 0) ctx.fillRect(layout.cols.scrollStart - 1, 0, 2, layout.height);
  if (layout.geo.frozenRows > 0) ctx.fillRect(0, layout.rows.scrollStart - 1, layout.width, 2);
}

function paintGuide(p: PaintParams): void {
  const g = p.store.resizeGuide;
  if (!g) return;
  const { ctx, layout, theme } = p;
  ctx.save();
  ctx.strokeStyle = theme.accent;
  ctx.lineWidth = 1.5;
  ctx.setLineDash([5, 4]);
  ctx.beginPath();
  if (g.axis === "col") {
    const x = layout.cols.pos(g.index) + g.size;
    ctx.moveTo(x, 0);
    ctx.lineTo(x, layout.height);
  } else {
    const y = layout.rows.pos(g.index) + g.size;
    ctx.moveTo(0, y);
    ctx.lineTo(layout.width, y);
  }
  ctx.stroke();
  ctx.restore();
}
