// Small helpers on styles and on what a typed value will look like.

import type { CellKind, CellView, Style, StylePatch } from "../protocol";

export const EMPTY_STYLE: Style = Object.freeze({});

/** Fields present are set; fields that are null go back to the default. */
export function applyStylePatch(style: Style, patch: StylePatch): Style {
  const out: Record<string, unknown> = { ...style };
  for (const [k, v] of Object.entries(patch)) {
    if (v === null) delete out[k];
    else if (v !== undefined) out[k] = v;
  }
  return out as Style;
}

/**
 * What a typed input will probably show, before the server answers: enough to
 * pick the alignment (numbers right, text left, booleans centred) and to show
 * the text. The server's answer replaces it.
 */
export function guessView(r: number, c: number, input: string, style?: number): CellView {
  const view: CellView = { r, c };
  if (style !== undefined) view.s = style;
  if (input === "") return view;
  view.t = input;
  view.k = guessKind(input);
  if (view.k === "text") delete view.k;
  return view;
}

export function guessKind(input: string): CellKind {
  const t = input.trim();
  if (/^[+-]?(\d[\d,]*\.?\d*|\.\d+)(e[+-]?\d+)?%?$/i.test(t)) return "number";
  if (/^(true|false)$/i.test(t)) return "bool";
  if (/^\d{4}[-/]\d{1,2}[-/]\d{1,2}$/.test(t)) return "date";
  return "text";
}

/** The number a cell holds, from its full-precision text when it has one. */
export function numericValue(cell: CellView): number | null {
  if (cell.k !== "number") return null;
  const raw = (cell.i ?? cell.t ?? "").trim();
  if (raw === "" || raw.startsWith("=")) {
    // A formula: its result is only available as the displayed text.
    return parseDisplayed(cell.t ?? "");
  }
  const n = Number(raw);
  return Number.isFinite(n) ? n : parseDisplayed(raw);
}

function parseDisplayed(text: string): number | null {
  const t = text.replace(/[,\s]/g, "").replace(/^[^\d+\-.(]+/, "");
  const percent = t.endsWith("%");
  const n = Number(percent ? t.slice(0, -1) : t);
  if (!Number.isFinite(n) || t === "") return null;
  return percent ? n / 100 : n;
}

/** The number formats the toolbar offers; `null` means General. */
export type FormatChoice = "general" | "number" | "percent" | "currency" | "date" | "text";

export function formatCode(choice: FormatChoice, currencySymbol: string): string | null {
  switch (choice) {
    case "general": return null;
    case "number": return "#,##0.00";
    case "percent": return "0.00%";
    case "currency": return `"${currencySymbol}"#,##0.00`;
    case "date": return "yyyy-mm-dd";
    case "text": return "@";
  }
}

/** Which toolbar choice a format code is, for showing the current one. */
export function formatChoiceOf(code: string | undefined): FormatChoice {
  if (!code || code.toLowerCase() === "general") return "general";
  if (code === "@") return "text";
  if (code.includes("%")) return "percent";
  if (/y|d{1,2}.*m|m.*d/i.test(code.replace(/"[^"]*"/g, ""))) return "date";
  if (/[$¥€£]/.test(code)) return "currency";
  if (/[0#]/.test(code)) return "number";
  return "general";
}
