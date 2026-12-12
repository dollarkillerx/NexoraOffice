// The types of the wire protocol, written by hand from api/protocol.md.
// protocol.test.ts checks them against api/examples.json, so a drift between
// the contract and this file fails a test instead of failing in a browser.

/** Rows and columns are zero-based; both ends are inclusive. */
export type Range = { r0: number; c0: number; r1: number; c1: number };

export type User = {
  id: string;
  name: string;
  color: string;
  kind: "person" | "ai";
};

export type WorkbookSummary = {
  id: string;
  title: string;
  seq: number;
  updated_at: number;
};

export type SheetMeta = {
  id: number;
  name: string;
  rows: number;
  cols: number;
  default_row_height: number;
  default_col_width: number;
  row_heights: [number, number][];
  col_widths: [number, number][];
  frozen_rows: number;
  frozen_cols: number;
  merges: Range[];
};

export type WorkbookInfo = {
  id: string;
  title: string;
  seq: number;
  sheets: SheetMeta[];
};

export type BorderStyle = "thin" | "medium" | "thick" | "dashed" | "dotted" | "double";
export type Border = { style: BorderStyle; color: string };
export type Align = "left" | "center" | "right";
export type VAlign = "top" | "middle" | "bottom";

export type Style = {
  bold?: boolean;
  italic?: boolean;
  underline?: boolean;
  strike?: boolean;
  color?: string;
  fill?: string;
  align?: Align;
  valign?: VAlign;
  wrap?: boolean;
  font?: string;
  font_size?: number;
  number_format?: string;
  border?: { top?: Border; right?: Border; bottom?: Border; left?: Border };
};

export type CellKind = "text" | "number" | "bool" | "error" | "date";

export type CellView = {
  r: number;
  c: number;
  t?: string;
  k?: CellKind;
  i?: string;
  s?: number;
  tc?: string;
};

export type Presence = {
  user: User;
  sheet: number | null;
  selection: Range | null;
  active: { r: number; c: number } | null;
  editing: boolean;
};

export type StyleTable = { [id: string]: Style };

// Errors ----------------------------------------------------------------

export type ErrorCode =
  | "not_found"
  | "not_joined"
  | "forbidden"
  | "conflict"
  | "invalid_op"
  | "too_large"
  | "unauthorized"
  | "bad_file";

export type InvalidOpReason =
  | "bad_sheet_name"
  | "name_taken"
  | "last_sheet"
  | "out_of_range"
  | "too_many_cells"
  | "formula_reaches_outside"
  | "nothing_to_undo"
  | "nothing_to_redo"
  | "bad_style"
  | "bad_name";

export type RpcErrorBody = {
  code: number;
  message: string;
  data?: { code: ErrorCode; reason?: InvalidOpReason };
};

// Changes ---------------------------------------------------------------

/** Fields present are set; a field given as null goes back to the default. */
export type StylePatch = {
  bold?: boolean | null;
  italic?: boolean | null;
  underline?: boolean | null;
  strike?: boolean | null;
  color?: string | null;
  fill?: string | null;
  align?: Align | null;
  valign?: VAlign | null;
  wrap?: boolean | null;
  font_size?: number | null;
  number_format?: string | null;
};

export type Op =
  | { type: "set_cells"; sheet: number; cells: { r: number; c: number; input: string }[] }
  | { type: "clear"; sheet: number; range: Range; what: "contents" | "formats" | "all" }
  | { type: "format"; sheet: number; range: Range; style: StylePatch }
  | { type: "resize"; sheet: number; axis: "row" | "col"; index: number; count: number; size: number }
  | { type: "insert"; sheet: number; axis: "row" | "col"; index: number; count: number }
  | { type: "delete"; sheet: number; axis: "row" | "col"; index: number; count: number }
  | { type: "add_sheet"; name?: string }
  | { type: "rename_sheet"; sheet: number; name: string }
  | { type: "delete_sheet"; sheet: number };

export type AppliedOp = Op | { type: "undo"; target_seq: number } | { type: "redo"; target_seq: number };

export type Patch = {
  cells: { sheet: number; cells: CellView[] }[];
  styles: StyleTable;
  sheets?: SheetMeta[];
  reload?: number[];
};

// Versions, history, tokens ---------------------------------------------

export type Author = { name: string; kind: "person" | "ai" };

export type Version = {
  id: string;
  seq: number;
  name: string;
  kind: "named" | "auto" | "before_restore";
  created_at: number;
  by: Author | null;
  size: number;
};

export type HistoryEntry = {
  seq: number;
  at: number;
  by: User;
  type: Op["type"] | "undo" | "redo" | "restore";
  sheet_name: string | null;
  range: string | null;
  cells: number;
  detail: string | null;
};

export type TokenInfo = {
  id: string;
  name: string;
  scope: "read" | "edit";
  created_at: number;
  last_used_at: number | null;
  calls: number;
  revoked: boolean;
};

// Methods ---------------------------------------------------------------

export type Methods = {
  "session.hello": { params: { client_id: string; name: string }; result: { user: User; server: { version: string } } };
  "session.join": { params: { workbook: string }; result: { info: WorkbookInfo; users: Presence[] } };
  "session.leave": { params: Record<string, never>; result: Record<string, never> };
  "session.presence": {
    params: { sheet: number | null; selection: Range | null; active: { r: number; c: number } | null; editing: boolean };
    result: Record<string, never>;
  };
  "workbook.list": { params: Record<string, never>; result: { workbooks: WorkbookSummary[] } };
  "workbook.create": { params: { title?: string }; result: { workbook: WorkbookSummary } };
  "workbook.rename": { params: { workbook: string; title: string }; result: Record<string, never> };
  "workbook.info": { params: { workbook: string; version?: string }; result: { info: WorkbookInfo } };
  "sheet.cells": {
    params: { workbook: string; sheet: number; range: Range; version?: string };
    result: { seq: number; range: Range; cells: CellView[]; styles: StyleTable };
  };
  "op.apply": { params: { workbook: string; op_id: string; base_seq: number; op: Op }; result: { seq: number } };
  "op.undo": { params: { workbook: string; op_id: string }; result: { seq: number } };
  "op.redo": { params: { workbook: string; op_id: string }; result: { seq: number } };
  "version.list": { params: { workbook: string }; result: { versions: Version[] } };
  "version.create": { params: { workbook: string; name: string }; result: { version: Version } };
  "version.restore": { params: { workbook: string; version: string }; result: { seq: number } };
  "history.list": {
    params: { workbook: string; before_seq?: number; limit?: number };
    result: { entries: HistoryEntry[]; more: boolean };
  };
  "token.list": { params: { workbook: string }; result: { tokens: TokenInfo[] } };
  "token.create": {
    params: { workbook: string; name: string; scope: "read" | "edit" };
    result: { token: TokenInfo; secret: string };
  };
  "token.revoke": { params: { workbook: string; token: string }; result: Record<string, never> };
};

export type MethodName = keyof Methods;

export type Notifications = {
  "op.applied": { workbook: string; seq: number; op_id: string; by: User; op: AppliedOp; patch: Patch };
  "cells.updated": { workbook: string; seq: number; patch: Patch };
  "presence.changed": { workbook: string; presence: Presence };
  "users.changed": { workbook: string; users: Presence[] };
  "workbook.renamed": { workbook: string; title: string };
  "workbook.reset": { workbook: string; seq: number; by: User; info: WorkbookInfo };
  "versions.changed": { workbook: string };
};

export type NotificationName = keyof Notifications;

/** One notification as the transport hands it on: name and params together. */
export type Notification = {
  [K in NotificationName]: { method: K; params: Notifications[K] };
}[NotificationName];

/** The sheet size limits of the spreadsheet model (Excel's own). */
export const MAX_ROWS = 1_048_576;
export const MAX_COLS = 16_384;
/** Limits from section 3 of the protocol. */
export const MAX_CELLS_PER_OP = 50_000;
export const MAX_CELLS_PER_READ = 20_000;
