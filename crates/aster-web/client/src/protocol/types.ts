// The types of the wire protocol, written by hand from api/protocol.md.
// protocol.test.ts checks them against api/examples.json, so a drift between
// the contract and this file fails a test instead of failing in a browser.

/** Rows and columns are zero-based; both ends are inclusive. */
export type Range = { r0: number; c0: number; r1: number; c1: number };

/** What the server says about itself. `public_url` is there only when it was started with `--public-url`: an origin like `http://192.168.1.20:8787`. */
export type ServerInfo = { version: string; public_url?: string };

export type User = {
  id: string;
  name: string;
  color: string;
  kind: "person" | "ai";
  /** Present for a guest: someone without an account who came in through a share link. */
  guest?: true;
};

export type Role = "owner" | "edit" | "view";

export type WorkbookSummary = {
  id: string;
  title: string;
  seq: number;
  updated_at: number;
  /** What the caller may do with it. */
  role: Role;
  /** The owner's display name. */
  owner: string;
};

export type Account = {
  id: string;
  username: string;
  display_name: string;
  admin: boolean;
  disabled: boolean;
  must_change_password: boolean;
  created_at: number;
};

export type Guest = { name: string };

/** Someone a workbook is shared with by name or through a link. */
export type Member = {
  account: string;
  username: string;
  display_name: string;
  role: "edit" | "view";
  /** The link they came through, null when they were added by name. */
  via_link: string | null;
  added_at: number;
};

export type ShareLink = {
  id: string;
  /** The link is `<origin>/s/<secret>`. */
  secret: string;
  role: "edit" | "view";
  /** False: only signed-in accounts may use it. */
  guests: boolean;
  created_at: number;
  opens: number;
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
  | "bad_file"
  | "auth_failed";

// The `data.reason` values of section 3, as lists so a test and the
// dictionary check can walk them.
export const INVALID_OP_REASONS = [
  "bad_sheet_name", "name_taken", "last_sheet", "out_of_range", "too_many_cells", "formula_reaches_outside",
  "bad_formula", "structure_blocked", "sheet_held", "nothing_to_undo", "nothing_to_redo", "bad_style",
  "bad_name", "bad_username", "username_taken", "bad_password", "own_account", "is_owner",
] as const;
export const FORBIDDEN_REASONS = [
  "read_only", "owner_only", "admin_only", "account_only", "sign_in_required", "password_change_required",
] as const;
export const AUTH_FAILED_REASONS = ["bad_credentials", "disabled", "too_many_attempts", "bad_setup_code", "setup_done"] as const;
/** `not_found` carries this one when `share.add` names nobody. */
export const NOT_FOUND_REASONS = ["no_such_account"] as const;

export type InvalidOpReason = (typeof INVALID_OP_REASONS)[number];
export type ForbiddenReason = (typeof FORBIDDEN_REASONS)[number];
export type AuthFailedReason = (typeof AUTH_FAILED_REASONS)[number];
export type ErrorReason = InvalidOpReason | ForbiddenReason | AuthFailedReason | (typeof NOT_FOUND_REASONS)[number];

export type RpcErrorBody = {
  code: number;
  message: string;
  data?: { code: ErrorCode; reason?: ErrorReason; retry_after?: number };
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
  /** The display name of the account that made it. */
  by: string;
};

// Methods ---------------------------------------------------------------

export type Methods = {
  "session.hello": { params: Record<string, never>; result: { user: User; server: ServerInfo } };
  "session.join": { params: { workbook: string }; result: { info: WorkbookInfo; users: Presence[]; role: Role } };
  "session.leave": { params: Record<string, never>; result: Record<string, never> };
  "session.presence": {
    params: { sheet: number | null; selection: Range | null; active: { r: number; c: number } | null; editing: boolean };
    result: Record<string, never>;
  };
  "auth.me": {
    params: Record<string, never>;
    result: { account: Account | null; guest: Guest | null; setup: { code_needed: boolean } | null; server: ServerInfo };
  };
  "auth.setup": {
    params: { username: string; display_name: string; password: string; code?: string };
    result: { account: Account };
  };
  "auth.login": { params: { username: string; password: string }; result: { account: Account } };
  "auth.logout": { params: Record<string, never>; result: Record<string, never> };
  "auth.guest": { params: { name: string; secret?: string }; result: { guest: Guest } };
  "auth.change_password": { params: { old_password: string; new_password: string }; result: Record<string, never> };
  "auth.update_profile": { params: { display_name: string }; result: { account: Account } };
  "account.list": { params: Record<string, never>; result: { accounts: Account[] } };
  "account.create": {
    params: { username: string; display_name: string; password: string; admin?: boolean };
    result: { account: Account };
  };
  "account.update": {
    params: { account: string; display_name?: string; admin?: boolean; disabled?: boolean };
    result: { account: Account };
  };
  "account.set_password": { params: { account: string; password: string }; result: Record<string, never> };
  "share.list": {
    params: { workbook: string };
    result: { owner: { username: string; display_name: string }; members: Member[]; links: ShareLink[] };
  };
  "share.add": { params: { workbook: string; username: string; role: "edit" | "view" }; result: { member: Member } };
  "share.remove": { params: { workbook: string; account: string }; result: Record<string, never> };
  "share.link_create": { params: { workbook: string; role: "edit" | "view"; guests: boolean }; result: { link: ShareLink } };
  "share.link_update": {
    params: { workbook: string; link: string; role?: "edit" | "view"; guests?: boolean };
    result: { link: ShareLink };
  };
  "share.link_revoke": { params: { workbook: string; link: string }; result: Record<string, never> };
  "share.peek": { params: { secret: string }; result: { role: "edit" | "view"; guests: boolean; title: string | null } };
  "share.open": { params: { secret: string }; result: { workbook: WorkbookSummary } };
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

/**
 * The methods the client sends as `POST /rpc` calls: they set or need the
 * cookie, or run before there is a WebSocket. Everything else goes over the
 * WebSocket.
 */
export const HTTP_METHODS = [
  "auth.me", "auth.setup", "auth.login", "auth.logout", "auth.guest", "auth.change_password", "auth.update_profile",
  "account.list", "account.create", "account.update", "account.set_password", "share.peek", "share.open",
] as const satisfies readonly MethodName[];
export type HttpMethodName = (typeof HTTP_METHODS)[number];

export type Notifications = {
  "op.applied": { workbook: string; seq: number; op_id: string; by: User; op: AppliedOp; patch: Patch };
  "cells.updated": { workbook: string; seq: number; patch: Patch };
  "presence.changed": { workbook: string; presence: Presence };
  "users.changed": { workbook: string; users: Presence[] };
  "workbook.renamed": { workbook: string; title: string };
  "workbook.reset": { workbook: string; seq: number; by: User; info: WorkbookInfo };
  "versions.changed": { workbook: string };
  "access.changed": { workbook: string; role: Role | null };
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
