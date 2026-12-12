// How the fake server turns what someone typed into what a cell shows. It
// is far simpler than the real server: it recognises plain numbers, dates and
// booleans, formats numbers for the few format codes the toolbar offers, and
// shows a formula as its own text because it computes nothing.

import type { CellKind, CellView, Style } from "../protocol";

const NUMBER = /^[+-]?(\d+\.?\d*|\.\d+)$/;
const DATE = /^\d{4}-\d{1,2}-\d{1,2}$/;

export type Parsed = { kind: CellKind; value: number | null };

export function parseInput(input: string): Parsed {
  const t = input.trim();
  if (t.startsWith("=")) return { kind: "text", value: null };
  if (NUMBER.test(t)) return { kind: "number", value: Number(t) };
  if (/^[+-]?(\d+\.?\d*|\.\d+)%$/.test(t)) return { kind: "number", value: Number(t.slice(0, -1)) / 100 };
  if (/^(true|false)$/i.test(t)) return { kind: "bool", value: null };
  if (DATE.test(t)) return { kind: "date", value: null };
  return { kind: "text", value: null };
}

/** Supports "0", "0.00", "0.00%", "#,##0.00" and a quoted or `$` prefix such as `"¥"#,##0.00`. */
export function formatNumber(value: number, code: string | undefined): string {
  if (!code || code.toLowerCase() === "general") return String(value);
  const prefix = /^(?:"([^"]*)"|(\$))/.exec(code);
  const lead = prefix ? (prefix[1] ?? prefix[2] ?? "") : "";
  const body = prefix ? code.slice(prefix[0].length) : code;
  const percent = body.endsWith("%");
  const digits = /\.(0+)/.exec(body)?.[1]?.length ?? 0;
  const grouped = body.includes(",");
  const scaled = percent ? value * 100 : value;
  let text = Math.abs(scaled).toFixed(digits);
  if (grouped) {
    const [whole = "", frac] = text.split(".");
    text = whole.replace(/\B(?=(\d{3})+(?!\d))/g, ",") + (frac ? `.${frac}` : "");
  }
  return `${scaled < 0 ? "-" : ""}${lead}${text}${percent ? "%" : ""}`;
}

/** The view of one stored cell; null for a cell with neither content nor style. */
export function viewCell(r: number, c: number, input: string, styleId: number, style: Style | undefined): CellView | null {
  const view: CellView = { r, c };
  if (styleId) view.s = styleId;
  if (input === "") return styleId ? view : null;
  if (style?.number_format === "@") {
    view.t = input;
    return view;
  }
  const parsed = parseInput(input);
  if (parsed.kind === "number" && parsed.value !== null) {
    view.k = "number";
    view.t = formatNumber(parsed.value, style?.number_format);
    const full = String(parsed.value);
    if (full !== view.t) view.i = full;
    if (parsed.value < 0 && style?.number_format?.includes("0.00")) view.tc = "#d4380d";
  } else if (parsed.kind === "bool") {
    view.k = "bool";
    view.t = input.trim().toUpperCase();
  } else if (parsed.kind === "date") {
    view.k = "date";
    view.t = input.trim();
  } else {
    view.t = input;
  }
  return view;
}
