// The seven shapes a person can insert: their outlines as path data in the
// shape's own box, and how a new one looks. The server makes the same for its
// own presentation; here it is what a new shape shows before the answer, and
// what the developer page's server uses.

import type { NewShape, ShapePath, ShapeView } from "../protocol";
import { DEFAULT_SIZE, INSETS, emptyPara, plainBody } from "./text";

const n = (v: number): string => String(Math.round(v * 100) / 100);

export function outline(kind: NewShape["kind"], w: number, h: number): ShapePath[] | undefined {
  switch (kind) {
    case "text":
      return undefined;
    case "rect":
      return [{ d: `M0 0 L${n(w)} 0 L${n(w)} ${n(h)} L0 ${n(h)} Z`, fill: true, stroke: true }];
    case "round_rect": {
      const r = Math.min(w, h) * 0.1667;
      return [{
        d: `M${n(r)} 0 L${n(w - r)} 0 A${n(r)} ${n(r)} 0 0 1 ${n(w)} ${n(r)} L${n(w)} ${n(h - r)} A${n(r)} ${n(r)} 0 0 1 ${n(w - r)} ${n(h)} L${n(r)} ${n(h)} A${n(r)} ${n(r)} 0 0 1 0 ${n(h - r)} L0 ${n(r)} A${n(r)} ${n(r)} 0 0 1 ${n(r)} 0 Z`,
        fill: true, stroke: true,
      }];
    }
    case "ellipse":
      return [{ d: `M0 ${n(h / 2)} A${n(w / 2)} ${n(h / 2)} 0 1 1 ${n(w)} ${n(h / 2)} A${n(w / 2)} ${n(h / 2)} 0 1 1 0 ${n(h / 2)} Z`, fill: true, stroke: true }];
    case "triangle":
      return [{ d: `M${n(w / 2)} 0 L${n(w)} ${n(h)} L0 ${n(h)} Z`, fill: true, stroke: true }];
    case "right_arrow":
      return [{
        d: `M0 ${n(h * 0.25)} L${n(w * 0.6)} ${n(h * 0.25)} L${n(w * 0.6)} 0 L${n(w)} ${n(h / 2)} L${n(w * 0.6)} ${n(h)} L${n(w * 0.6)} ${n(h * 0.75)} L0 ${n(h * 0.75)} Z`,
        fill: true, stroke: true,
      }];
    case "line":
      return [{ d: `M0 0 L${n(w)} ${n(h)}`, fill: false, stroke: true }];
  }
}

export const NEW_FILL = "#4472c4";
export const NEW_LINE = "#2f528f";

/** A new shape as the desktop application makes one: a text box has no fill or line, the others a blue fill and its darker line. */
export function newShapeView(id: number, ns: NewShape): ShapeView {
  const base = { id, x: ns.x, y: ns.y, w: ns.w, h: ns.h };
  if (ns.kind === "line") {
    return { ...base, kind: "line", paths: outline("line", ns.w, ns.h)!, line: { color: NEW_FILL, width: 3 } };
  }
  if (ns.kind === "text") {
    const body = plainBody(ns.text ?? "");
    return { ...base, kind: "shape", text: { ...body, insets: [...INSETS] } };
  }
  const body = plainBody(ns.text ?? "", { color: "#ffffff" }, { anchor: "middle" }, { align: "center" });
  if (ns.text === undefined || ns.text === "") body.paras = [emptyPara(DEFAULT_SIZE, { align: "center" })];
  return {
    ...base, kind: "shape", paths: outline(ns.kind, ns.w, ns.h)!,
    fill: { type: "solid", color: NEW_FILL }, line: { color: NEW_LINE, width: 1.33 }, text: body,
  };
}

/** Scale path data in absolute commands (M L H V C Q A Z) to a new box. */
export function scalePathData(d: string, sx: number, sy: number): string {
  const tokens = d.match(/[A-Za-z]|-?\d*\.?\d+(?:e-?\d+)?/g) ?? [];
  const out: string[] = [];
  let cmd = "";
  let k = 0;
  for (const t of tokens) {
    if (/[A-Za-z]/.test(t)) {
      cmd = t;
      k = 0;
      out.push(t);
      continue;
    }
    const v = Number(t);
    let r = v;
    switch (cmd) {
      case "H": r = v * sx; break;
      case "V": r = v * sy; break;
      case "A": {
        const i = k % 7;
        r = i === 0 || i === 5 ? v * sx : i === 1 || i === 6 ? v * sy : v;
        break;
      }
      default: r = k % 2 === 0 ? v * sx : v * sy;
    }
    k++;
    out.push(n(r));
  }
  return out.join(" ").replace(/([A-Za-z]) /g, "$1");
}
