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

/** The kinds of document this client knows. A server may list others; those are shown but not opened. */
export type DocKind = "sheet" | "markdown" | "writer" | "slides";
export const DOC_KINDS: readonly DocKind[] = ["sheet", "markdown", "writer", "slides"];

export type DocSummary = {
  id: string;
  /** A string, not a `DocKind`: a newer server may have kinds this client does not know. */
  kind: string;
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

/** Someone a doc is shared with by name or through a link. */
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

export type SheetPresence = {
  sheet: number | null;
  selection: Range | null;
  active: { r: number; c: number } | null;
  editing: boolean;
};

/** Positions are UTF-16 offsets in the text as it was after change `seq`; null before the first report. */
export type TextCursor = { anchor: number; head: number; seq: number };
export type TextPresence = { cursor: TextCursor | null };

/** A place in a paragraph of a Word document: UTF-16 units of its text. */
export type WriterPos = { block: string; at: number };
/** Both places are in paragraphs as they were after change `seq`; null before the first report. */
export type WriterCursor = { anchor: WriterPos; head: WriterPos; seq: number };
export type WriterPresence = { cursor: WriterCursor | null };

/** Where someone is in a document; the second half goes by the document's kind. */
export type Presence = { user: User } & (SheetPresence | TextPresence | WriterPresence | SlidesPresence);

export function isSheetPresence(p: Presence): p is { user: User } & SheetPresence {
  return "sheet" in p;
}
export function isTextPresence(p: Presence): p is { user: User } & TextPresence {
  return "cursor" in p && (p.cursor === null || typeof p.cursor.anchor === "number");
}
export function isWriterPresence(p: Presence): p is { user: User } & WriterPresence {
  return "cursor" in p && (p.cursor === null || typeof p.cursor.anchor === "object");
}

export function isSlidesPresence(p: Presence): p is { user: User } & SlidesPresence {
  return "slide" in p && "shapes" in p;
}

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
  "bad_name", "bad_username", "username_taken", "bad_password", "own_account", "is_owner", "wrong_kind",
  "bad_edits", "bad_text", "bad_id", "id_taken", "wrong_block", "bad_link", "last_cell", "wrong_shape",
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

export type TextEdit = { at: number; del: number; ins: string };
export type TextOp = { type: "edit"; edits: TextEdit[] };

export type SheetOp =
  | { type: "set_cells"; sheet: number; cells: { r: number; c: number; input: string }[] }
  | { type: "clear"; sheet: number; range: Range; what: "contents" | "formats" | "all" }
  | { type: "format"; sheet: number; range: Range; style: StylePatch }
  | { type: "resize"; sheet: number; axis: "row" | "col"; index: number; count: number; size: number }
  | { type: "insert"; sheet: number; axis: "row" | "col"; index: number; count: number }
  | { type: "delete"; sheet: number; axis: "row" | "col"; index: number; count: number }
  | { type: "add_sheet"; name?: string }
  | { type: "rename_sheet"; sheet: number; name: string }
  | { type: "delete_sheet"; sheet: number };

// Word documents ---------------------------------------------------------

export type BlockId = string;

export type WriterInfo = {
  id: string;
  title: string;
  seq: number;
  blocks: number;
  /** The first section, CSS pixels. */
  page: { width: number; height: number; margin: { top: number; right: number; bottom: number; left: number } };
  styles: { id: string; name: string; heading?: number; default?: true }[];
  /** In the file and kept, but not shown by this client. */
  kept: { headers_footers: boolean; footnotes: number; comments: number; tracked_changes: boolean; drawings: number };
};

/** How text looks. In a paragraph's `look` every field that applies is given; a span gives only what differs. */
export type Look = {
  font?: string;
  size?: number;
  b?: boolean;
  i?: boolean;
  u?: boolean;
  s?: boolean;
  va?: "sup" | "sub" | null;
  color?: string | null;
  bg?: string | null;
};

export type WriterObject =
  | { type: "picture"; media: string; width: number; height: number; alt?: string }
  | { type: "note"; label: string }
  | { type: "other"; label: string };

export type Span = Look & {
  t: string;
  link?: string;
  /** With `t === "\uFFFC"`. */
  obj?: WriterObject;
};

export type ParaView = {
  id: BlockId;
  type: "p";
  style?: string;
  heading?: number;
  align?: "left" | "center" | "right" | "justify";
  indent?: { left: number; right: number; first: number };
  space?: { before: number; after: number };
  line?: number;
  list?: { kind: "bullet" | "number"; level: number; label: string };
  page_break?: true;
  look: Look;
  spans: Span[];
};

export type Line = { width: number; color: string } | null;

export type TableCell = {
  span?: number;
  merge?: "start" | "cont";
  bg?: string;
  valign?: "top" | "middle" | "bottom";
  borders?: [Line, Line, Line, Line];
  blocks: BlockView[];
};

export type TableView = {
  id: BlockId;
  type: "table";
  cols: number[];
  rows: { height?: number; cells: TableCell[] }[];
};

export type BlockView = ParaView | TableView;

export type LookPatch = {
  b?: boolean;
  i?: boolean;
  u?: boolean;
  s?: boolean;
  va?: "sup" | "sub" | null;
  color?: string | null;
  bg?: string | null;
  size?: number;
  font?: string;
  link?: string | null;
  clear?: true;
};

export type ParaPatch = {
  style?: string;
  align?: "left" | "center" | "right" | "justify";
  list?: "bullet" | "number" | null;
  level?: 1 | -1;
  page_break?: boolean;
};

export type NewBlock =
  | { id: BlockId; type: "p"; text?: string; style?: string; look?: LookPatch }
  | { id: BlockId; type: "table"; rows: number; cols: number };

export type WriterOp =
  | { type: "text"; block: BlockId; edits: TextEdit[] }
  | { type: "look"; block: BlockId; from: number; to: number; set: LookPatch }
  | { type: "para"; blocks: BlockId[]; set: ParaPatch }
  | { type: "split"; block: BlockId; at: number; id: BlockId }
  | { type: "join"; block: BlockId; next: BlockId }
  | { type: "add"; at: { after: BlockId } | { before: BlockId }; blocks: NewBlock[] }
  | { type: "remove"; blocks: BlockId[] }
  | { type: "rows"; table: BlockId; at: number; count: number; do: "insert" | "delete" }
  | { type: "columns"; table: BlockId; at: number; count: number; do: "insert" | "delete" }
  | { type: "batch"; ops: WriterOp[] };

export type WriterPatch = {
  blocks: BlockView[];
  placed: ({ id: BlockId; after: BlockId } | { id: BlockId; before: BlockId })[];
  removed: BlockId[];
};

export type Op = SheetOp | TextOp | WriterOp | SlidesOp;

export type AppliedOp = Op | { type: "undo"; target_seq: number } | { type: "redo"; target_seq: number };

export type Patch = {
  cells: { sheet: number; cells: CellView[] }[];
  styles: StyleTable;
  sheets?: SheetMeta[];
  reload?: number[];
};

// Presentations ----------------------------------------------------------

export type SlideId = number;
/** Unique among the shapes of one slide; above 0 (0 in `inherited`). */
export type ShapeId = number;

export type SlidesInfo = {
  id: string;
  title: string;
  seq: number;
  /** Of every slide, CSS pixels (96 to the inch). */
  size: { width: number; height: number };
  slides: SlideId[];
  layouts: { id: number; name: string }[];
};

/** "#rrggbb" or "#rrggbbaa". */
export type Color = string;
export type Fill =
  | { type: "solid"; color: Color }
  /** `angle` in degrees clockwise from left-to-right; `at` from 0 to 1. */
  | { type: "gradient"; angle: number; stops: { at: number; color: Color }[] }
  | { type: "picture"; media: string };
export type ArrowHead = "triangle" | "arrow" | "stealth" | "diamond" | "oval";
export type Stroke = {
  color: Color;
  width: number;
  dash?: "dash" | "dot" | "dash_dot";
  /** At the start and at the end of the line. */
  head?: ArrowHead;
  tail?: ArrowHead;
};

export type ShapePath = {
  /** SVG path data in the shape's own box (0..w, 0..h). */
  d: string;
  fill: boolean;
  stroke: boolean;
  shade?: "darken" | "darken_less" | "lighten" | "lighten_less";
};

export type SlideSpan = {
  /** "\n" is a line break inside the paragraph. */
  t: string;
  /** Points. */
  size: number;
  b?: true;
  i?: true;
  u?: true;
  s?: true;
  va?: "sup" | "sub";
  color: Color;
  bg?: Color;
  font?: string;
  /** http:, https: or mailto:. */
  link?: string;
};

export type SlidePara = {
  align: "left" | "center" | "right" | "justify";
  /** 0 to 8. */
  level: number;
  list?: "bullet" | "number";
  /** The bullet or number as it shows ("•", "2."). */
  mark?: string;
  /** Left edge of the text, CSS pixels. */
  margin: number;
  /** Of the first line against the margin; negative when the mark hangs. */
  indent: number;
  /** Line height as a multiple of the font's. */
  line?: number;
  before?: number;
  after?: number;
  spans: SlideSpan[];
  /** Points: the height of an empty paragraph's line. */
  end_size: number;
};

export type TextBody = {
  /** Where the text goes inside the shape's box; absent: all of it. */
  box?: { x: number; y: number; w: number; h: number };
  /** Left, top, right, bottom. */
  insets: [number, number, number, number];
  anchor: "top" | "middle" | "bottom";
  wrap: boolean;
  /** Every size is multiplied by it, when not 1. */
  scale?: number;
  vertical?: true;
  paras: SlidePara[];
};

export type TableCellView = {
  span?: number;
  row_span?: number;
  covered?: true;
  fill?: Fill;
  /** Top, right, bottom, left. */
  borders?: [Stroke | null, Stroke | null, Stroke | null, Stroke | null];
  text: TextBody;
};

export type TableGrid = { cols: number[]; rows: { height: number; cells: TableCellView[] }[] };

export type ShapeView = {
  id: ShapeId;
  kind: "shape" | "line" | "picture" | "table" | "chart" | "other";
  placeholder?: "title" | "body" | "footer" | "other";
  /** Shapes of one group carry the same number. */
  group?: number;
  /** CSS pixels, before turning. */
  x: number;
  y: number;
  w: number;
  h: number;
  /** Degrees clockwise about the centre. */
  rot?: number;
  flip_h?: true;
  flip_v?: true;
  paths?: ShapePath[];
  fill?: Fill;
  line?: Stroke;
  text?: TextBody;
  /** `crop`: shares cut off left, top, right, bottom. */
  picture?: { media: string; crop?: [number, number, number, number] };
  table?: TableGrid;
  /** For "chart" and "other": what it is, in English. */
  label?: string;
};

export type SlideView = {
  id: SlideId;
  hidden?: true;
  layout?: number;
  /** "\n" between paragraphs. */
  notes: string;
  /** null is white. */
  background: Fill | null;
  /** What the layout and the master draw behind the slide's own shapes; shown, never changed. */
  inherited: ShapeView[];
  /** The slide's own, in drawing order. */
  shapes: ShapeView[];
};

export type NewShape = {
  kind: "text" | "rect" | "round_rect" | "ellipse" | "triangle" | "right_arrow" | "line";
  x: number;
  y: number;
  w: number;
  h: number;
  /** "\n" between paragraphs. */
  text?: string;
};

export type ShapeSet = {
  id: ShapeId;
  x?: number;
  y?: number;
  w?: number;
  h?: number;
  rot?: number;
  flip_h?: boolean;
  flip_v?: boolean;
  fill?: { type: "solid"; color: Color } | null;
  line?: { color: Color; width: number } | null;
};

export type SpanSet = {
  t: string;
  size?: number;
  b?: boolean;
  i?: boolean;
  u?: boolean;
  s?: boolean;
  va?: "sup" | "sub" | null;
  color?: Color;
  bg?: Color | null;
  font?: string;
  link?: string | null;
};

export type ParaSet = {
  align?: "left" | "center" | "right" | "justify";
  level?: number;
  list?: "bullet" | "number" | null;
  spans: SpanSet[];
};

export type SlidesOp =
  | { type: "add_slide"; id: SlideId; after: SlideId | null; layout?: number }
  | { type: "duplicate_slide"; slide: SlideId; id: SlideId }
  | { type: "delete_slides"; slides: SlideId[] }
  | { type: "move_slides"; slides: SlideId[]; after: SlideId | null }
  | {
      type: "set_slide";
      slide: SlideId;
      hidden?: boolean;
      notes?: string;
      layout?: number;
      background?: { type: "solid"; color: Color } | null;
    }
  | { type: "add_shape"; slide: SlideId; id: ShapeId; shape: NewShape }
  | { type: "duplicate_shapes"; slide: SlideId; shapes: ShapeId[]; ids: ShapeId[]; to?: SlideId; dx: number; dy: number }
  | { type: "set_shapes"; slide: SlideId; shapes: ShapeSet[] }
  | { type: "delete_shapes"; slide: SlideId; shapes: ShapeId[] }
  | { type: "order"; slide: SlideId; shapes: ShapeId[]; to: "front" | "back" | "forward" | "backward" }
  | { type: "set_text"; slide: SlideId; shape: ShapeId; cell?: { row: number; col: number }; paras: ParaSet[] }
  | { type: "batch"; ops: SlidesOp[] };

export type SlidesPatch = {
  /** Present when slides were added, removed or moved: all of them, in order. */
  order?: SlideId[];
  /** Slides that are new, or changed in more than their own shapes: whole. */
  slides?: SlideView[];
  /** For slides not in `slides`. */
  shapes?: {
    slide: SlideId;
    /** Shapes that are new or changed. */
    set: ShapeView[];
    /** Present when shapes were added, removed or moved in the drawing order: all of them; one not in it is gone. */
    order?: ShapeId[];
  }[];
};

/** Where someone is in a presentation. */
export type SlidesPresence = {
  slide: SlideId | null;
  shapes: ShapeId[];
  editing: ShapeId | null;
};

/** Ids of new slides and shapes are the client's: from here to there, at random. */
export const MIN_NEW_ID = 1_048_576;
export const MAX_NEW_ID = 2_147_483_647;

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
  /** The oldest change, when the entry stands for more than one. */
  from_seq?: number;
  at: number;
  by: User;
  type: Op["type"] | "undo" | "redo" | "restore";
  sheet_name: string | null;
  range: string | null;
  cells: number;
  detail: string | null;
  /** Text documents: UTF-16 units put in and taken out (summed over a grouped entry). */
  added?: number;
  removed?: number;
};

export type TextChange = { seq: number; op_id: string; by: User; op: TextOp };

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
  "session.join": { params: { doc: string }; result: { doc: DocSummary; users: Presence[]; role: Role; info?: WorkbookInfo } };
  "session.leave": { params: Record<string, never>; result: Record<string, never> };
  "session.presence": { params: SheetPresence | TextPresence | WriterPresence | SlidesPresence; result: Record<string, never> };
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
    params: { doc: string };
    result: { owner: { username: string; display_name: string }; members: Member[]; links: ShareLink[] };
  };
  "share.add": { params: { doc: string; username: string; role: "edit" | "view" }; result: { member: Member } };
  "share.remove": { params: { doc: string; account: string }; result: Record<string, never> };
  "share.link_create": { params: { doc: string; role: "edit" | "view"; guests: boolean }; result: { link: ShareLink } };
  "share.link_update": {
    params: { doc: string; link: string; role?: "edit" | "view"; guests?: boolean };
    result: { link: ShareLink };
  };
  "share.link_revoke": { params: { doc: string; link: string }; result: Record<string, never> };
  "share.peek": { params: { secret: string }; result: { role: "edit" | "view"; guests: boolean; title: string | null } };
  "share.open": { params: { secret: string }; result: { doc: DocSummary } };
  "doc.list": { params: Record<string, never>; result: { docs: DocSummary[] } };
  "doc.create": { params: { kind?: DocKind; title?: string }; result: { doc: DocSummary } };
  "doc.get": { params: { doc: string }; result: { doc: DocSummary } };
  "doc.rename": { params: { doc: string; title: string }; result: Record<string, never> };
  "workbook.info": { params: { doc: string; version?: string }; result: { info: WorkbookInfo } };
  "sheet.cells": {
    params: { doc: string; sheet: number; range: Range; version?: string };
    result: { seq: number; range: Range; cells: CellView[]; styles: StyleTable };
  };
  "text.read": { params: { doc: string; version?: string }; result: { seq: number; text: string } };
  "text.changes": { params: { doc: string; after_seq: number; limit?: number }; result: { changes: TextChange[]; more: boolean } };
  "writer.info": { params: { doc: string; version?: string }; result: { info: WriterInfo } };
  "writer.blocks": {
    params: { doc: string; from?: number; limit?: number; version?: string };
    result: { seq: number; total: number; blocks: BlockView[] };
  };
  "slides.info": { params: { doc: string; version?: string }; result: { info: SlidesInfo } };
  "slides.read": {
    params: { doc: string; from?: number; limit?: number; version?: string };
    result: { seq: number; total: number; slides: SlideView[] };
  };
  "op.apply": { params: { doc: string; op_id: string; base_seq: number; op: Op }; result: { seq: number } };
  "op.undo": { params: { doc: string; op_id: string }; result: { seq: number } };
  "op.redo": { params: { doc: string; op_id: string }; result: { seq: number } };
  "version.list": { params: { doc: string }; result: { versions: Version[] } };
  "version.create": { params: { doc: string; name: string }; result: { version: Version } };
  "version.restore": { params: { doc: string; version: string }; result: { seq: number } };
  "history.list": {
    params: { doc: string; before_seq?: number; limit?: number };
    result: { entries: HistoryEntry[]; more: boolean };
  };
  "token.list": { params: { doc: string }; result: { tokens: TokenInfo[] } };
  "token.create": {
    params: { doc: string; name: string; scope: "read" | "edit" };
    result: { token: TokenInfo; secret: string };
  };
  "token.revoke": { params: { doc: string; token: string }; result: Record<string, never> };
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
  "op.applied": { doc: string; seq: number; op_id: string; by: User; op: AppliedOp; patch?: Patch | WriterPatch | SlidesPatch };
  "cells.updated": { doc: string; seq: number; patch: Patch };
  "presence.changed": { doc: string; presence: Presence };
  "users.changed": { doc: string; users: Presence[] };
  "doc.renamed": { doc: string; title: string };
  "doc.reset": { doc: string; seq: number; by: User; info?: WorkbookInfo };
  "versions.changed": { doc: string };
  "access.changed": { doc: string; role: Role | null };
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
/** Word documents: at most this many ops in one `batch`. */
export const MAX_BATCH = 500;
