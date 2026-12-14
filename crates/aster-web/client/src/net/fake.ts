// An in-memory server that speaks the protocol well enough to drive the whole
// client without a real one. Tests use it to check the rules of section 6 of
// protocol.md; `?fake=1` uses it so a developer can click through the UI with
// simulated co-editors. It stores what people typed, numbers the changes,
// sends `op.applied`, and computes nothing: a formula shows its own text.
// It is not a model of the real server's limits or speed.

import type {
  Account, AppliedOp, BlockView, CellView, DocKind, DocSummary, HistoryEntry, HttpMethodName, MethodName, Member, Methods, Notification,
  Op, Patch, SlidesPatch, Presence, Range, Role, ShareLink, SheetMeta, SheetOp, Style, StylePatch, StyleTable, TextChange, TextEdit,
  SlideView, SlidesOp, TokenInfo, User, Version, WorkbookInfo, WriterOp,
} from "../protocol";
import { DOC_KINDS } from "../protocol";
import { applyEdits, hasLoneSurrogate, normalize, sizeOf, transform } from "../text/ot";
import { MAX_CELLS_PER_OP, MAX_CELLS_PER_READ, MAX_COLS, MAX_ROWS } from "../protocol";
import { FakeAuth, checkDisplayName, type Caller, type FakeBrowser } from "./fakeAuth";
import { OpError } from "../writer/apply";
import { fail } from "./fakeErrors";
import { WriterServer, blankBlocks } from "./fakeWriter";
import { SlidesServer, blankSlides } from "./fakeSlides";
import { OpFail } from "../slides/apply";
import { viewCell } from "./fakeFormat";
import type { RpcCall } from "./rpc";
import { Emitter, OfflineError, RpcError, type ConnectionState, type Transport } from "./transport";

export type { FakeBrowser } from "./fakeAuth";

const key = (r: number, c: number) => r * MAX_COLS + c;
const keyRow = (k: number) => Math.floor(k / MAX_COLS);
const keyCol = (k: number) => k % MAX_COLS;

type Stored = { input: string; style: number };

type FakeSheet = {
  id: number;
  name: string;
  cells: Map<number, Stored>;
  /** Cells that exist without being stored (a generated big sheet); the map wins, an empty input erases. */
  base?: { rows: number; cols: number; input: (r: number, c: number) => string | undefined };
  rowHeights: Map<number, number>;
  colWidths: Map<number, number>;
  defaultRowHeight: number;
  defaultColWidth: number;
  frozenRows: number;
  frozenCols: number;
  merges: Range[];
};

type Snapshot = { sheets: FakeSheet[]; nextSheetId: number; text: string; blocks: BlockView[] | null; slides: SlideView[] | null };

type CellsEntry = { kind: "cells"; seq: number; sheet: number; before: Map<number, Stored | null>; after: Map<number, Stored | null> };
type ResizeEntry = { kind: "resize"; seq: number; sheet: number; axis: "row" | "col"; index: number; count: number; before: number[]; after: number };
type UndoEntry = CellsEntry | ResizeEntry | { kind: "dead"; seq: number; sheet: number };
type NewEntry = Omit<CellsEntry, "seq"> | Omit<ResizeEntry, "seq">;

type Stack = { undo: UndoEntry[]; redo: UndoEntry[] };

type FakeDoc = {
  id: string;
  kind: DocKind;
  title: string;
  seq: number;
  updatedAt: number;
  sheets: FakeSheet[];
  nextSheetId: number;
  styles: Style[]; // the style id is the index; 0 is the default
  styleIds: Map<string, number>;
  opResults: Map<string, number>;
  stacks: Map<string, Stack>;
  log: HistoryEntry[];
  versions: { info: Version; snapshot: Snapshot }[];
  nextVersion: number;
  tokens: TokenInfo[];
  /** Who made each token (token id to account id): the owner sees all of them, anyone else only their own. */
  tokenMakers: Map<string, string>;
  /** The account that owns the doc; null for one that existed before the first account. */
  ownerId: string | null;
  /** Everyone it is shared with by name or through a link, by account id. */
  members: Map<string, Member>;
  links: ShareLink[];
  nextLink: number;
  /** Markdown: the current text, the text after every change (index = seq; changes before the first are not kept), the changes, and the seq of the last restore. */
  text: string;
  texts: Map<number, string>;
  changes: TextChange[];
  restoreSeq: number;
  /** Word documents: the blocks, the log and the undo lists. */
  writer: WriterServer | null;
  /** Presentations: the slides, the log and the undo lists. */
  slides: SlidesServer | null;
};

export type FakeOptions = {
  /** Milliseconds between a call and its answer; 0 answers on the next microtask turn. */
  latencyMs?: number;
  /** Send `op.applied` before the answer of `op.apply` (true) or after it (false); the client must cope with both. */
  notifyBeforeReply?: boolean;
  now?: () => number;
  /**
   * Replaces the timers: every delivery (a call reaching the server, an answer or a notification reaching a client) is handed to this function, with the name of its lane (one per connection and direction; a lane must stay in order). For tests that choose the order in which things happen.
   */
  schedule?: (run: () => void, lane: string) => void;
  /** The code `auth.setup` asks for (a server open to other machines); null (the default) asks for none. */
  setupCode?: string | null;
};

const RANK: Record<Role, number> = { view: 1, edit: 2, owner: 3 };

const WRITER_OPS = new Set(["text", "look", "para", "split", "join", "add", "remove", "rows", "columns", "batch"]);
const SLIDES_OPS = new Set([
  "add_slide", "duplicate_slide", "delete_slides", "move_slides", "set_slide", "add_shape", "duplicate_shapes", "set_shapes", "delete_shapes", "order", "set_text",
]);

/** The kind of document a change is for, by its type. */
function opKind(op: Op): DocKind {
  if (op.type === "edit") return "markdown";
  if (SLIDES_OPS.has(op.type)) return "slides";
  return WRITER_OPS.has(op.type) ? "writer" : "sheet";
}

const PALETTE = ["#7c5ce0", "#1f9d8b", "#d9730d", "#c2410c", "#2563eb", "#be185d", "#4d7c0f", "#0e7490"];
const AI_COLOR = "#d9730d";

type Connection = {
  id: number;
  transport: FakeTransport;
  /** The session cookie the browser sent when the socket opened. */
  token: string | null;
  user: User | null;
  doc: string | null;
  presence: Presence | null;
};

function blankSheet(id: number, name: string): FakeSheet {
  return {
    id, name, cells: new Map(), rowHeights: new Map(), colWidths: new Map(),
    defaultRowHeight: 20, defaultColWidth: 64, frozenRows: 0, frozenCols: 0, merges: [],
  };
}

function cloneSheet(s: FakeSheet): FakeSheet {
  return {
    ...s,
    cells: new Map([...s.cells].map(([k, v]) => [k, { ...v }])),
    rowHeights: new Map(s.rowHeights),
    colWidths: new Map(s.colWidths),
    merges: s.merges.map((m) => ({ ...m })),
  };
}

export class FakeServer {
  readonly docs = new Map<string, FakeDoc>();
  readonly options: Required<Omit<FakeOptions, "schedule">> & Pick<FakeOptions, "schedule">;
  private connections = new Map<number, Connection>();
  private nextConn = 1;
  private nextDoc = 1;
  /** Every call that arrived, for tests: method names in order. */
  readonly calls: { method: string; params: unknown }[] = [];
  readonly auth: FakeAuth;
  /** The browser a plain `connect()` and `rpc()` use. */
  readonly browser: FakeBrowser;
  private colors = new Map<string, string>();

  constructor(options: FakeOptions = {}) {
    this.options = { latencyMs: 0, notifyBeforeReply: true, now: () => Date.now(), setupCode: null, ...options };
    this.auth = new FakeAuth(
      this.options.now,
      this.options.setupCode,
      (tokens) => this.endSessions(tokens),
      (account) => {
        for (const wb of this.docs.values()) if (wb.ownerId === null) wb.ownerId = account.id;
      },
    );
    this.browser = this.auth.newBrowser();
  }

  // Connections ---------------------------------------------------------

  /** A new client connection in a browser (the server's own by default); it opens on the next turn like a real socket. */
  connect(browser: FakeBrowser = this.browser): FakeTransport {
    return new FakeTransport(this, browser);
  }

  /** The HTTP carrier (`POST /rpc`) of a browser, as the client's own `RpcCall`. */
  rpc(browser: FakeBrowser = this.browser, onUnauthorized?: () => void): RpcCall {
    const noSession = new Set(["auth.me", "auth.setup", "auth.login", "auth.guest", "share.peek"]);
    return (method, params) =>
      new Promise((resolve, reject) => {
        const run = () => {
          try {
            resolve(this.http(browser, method, params) as never);
          } catch (e) {
            if (e instanceof RpcError && e.kind === "unauthorized" && !noSession.has(method)) onUnauthorized?.();
            reject(e);
          }
        };
        const ms = this.options.latencyMs;
        if (ms > 0) setTimeout(run, ms);
        else queueMicrotask(run);
      });
  }

  /** Make an account and a browser that is signed in as it (tests and the developer page). */
  signedInBrowser(account: Account): FakeBrowser {
    const browser = this.auth.newBrowser();
    this.auth.signIn(browser, account.id);
    return browser;
  }

  /** @internal */
  register(transport: FakeTransport, browser: FakeBrowser): Connection {
    const conn: Connection = { id: this.nextConn++, transport, token: browser.session, user: null, doc: null, presence: null };
    this.connections.set(conn.id, conn);
    return conn;
  }

  /** @internal */
  unregister(conn: Connection): void {
    this.connections.delete(conn.id);
    this.leave(conn);
  }

  /** Cut every connection, as a network failure would. */
  dropAll(): void {
    for (const c of [...this.connections.values()]) c.transport.drop();
  }

  // Docs -----------------------------------------------------------

  createDoc(title = "Untitled", ownerId: string | null = null, kind: DocKind = "sheet", text = "", blocks?: readonly BlockView[], slideViews?: readonly SlideView[]): FakeDoc {
    const id = `wb_${this.nextDoc++}${Math.random().toString(36).slice(2, 6)}`;
    const wb: FakeDoc = {
      id, kind, title, seq: 0, updatedAt: this.options.now(), sheets: kind === "sheet" ? [blankSheet(1, "Sheet1")] : [],
      nextSheetId: kind === "sheet" ? 2 : 1,
      styles: [{}], styleIds: new Map(), opResults: new Map(), stacks: new Map(), log: [], versions: [],
      nextVersion: 1, tokens: [], tokenMakers: new Map(), ownerId, members: new Map(), links: [], nextLink: 1,
      text, texts: new Map([[0, text]]), changes: [], restoreSeq: 0,
      writer: kind === "writer" ? new WriterServer(blocks ?? blankBlocks(), undefined, this.options.now) : null,
      slides: kind === "slides" ? new SlidesServer(slideViews ?? blankSlides(), 0, this.options.now) : null,
    };
    this.docs.set(id, wb);
    return wb;
  }

  private doc(id: string): FakeDoc {
    return this.docs.get(id) ?? fail("not_found", "no such doc");
  }

  summary(wb: FakeDoc, role: Role): DocSummary {
    return { id: wb.id, kind: wb.kind, title: wb.title, seq: wb.seq, updated_at: wb.updatedAt, role, owner: this.ownerName(wb) };
  }

  private ownerName(wb: FakeDoc): string {
    return (wb.ownerId && this.auth.byId(wb.ownerId)?.display_name) || "";
  }

  // Who may do what ---------------------------------------------------------

  /** What a caller may do with a doc: its owner, a member, or a guest through a link that still takes guests. */
  roleOf(wb: FakeDoc, caller: Caller): Role | null {
    if (caller.kind === "account") return wb.ownerId === caller.account.id ? "owner" : (wb.members.get(caller.account.id)?.role ?? null);
    let best: Role | null = null;
    for (const l of wb.links) {
      if (caller.links.has(l.id) && l.guests && (best === null || RANK[l.role] > RANK[best])) best = l.role;
    }
    return best;
  }

  /** The doc, if the caller has at least the role `need`: no role at all is `not_found`, too low a one is `forbidden`. */
  private open(caller: Caller, id: string, need: "view" | "edit" | "owner"): { wb: FakeDoc; role: Role } {
    const wb = this.docs.get(id);
    const role = wb ? this.roleOf(wb, caller) : null;
    if (!wb || !role) fail("not_found", "no such doc");
    if (RANK[role] < RANK[need]) fail("forbidden", need === "owner" ? "only the owner may do that" : "this needs the edit role", need === "owner" ? "owner_only" : "read_only");
    return { wb, role };
  }

  /** The signed-in account; a guest gets `account_only`. */
  private accountOnly(caller: Caller): Account {
    if (caller.kind !== "account") fail("forbidden", "an account is needed", "account_only");
    return caller.account;
  }

  userOf(caller: Caller): User {
    const id = caller.kind === "account" ? caller.account.id : caller.id;
    let color = this.colors.get(id);
    if (!color) this.colors.set(id, (color = PALETTE[this.colors.size % PALETTE.length]!));
    return caller.kind === "account"
      ? { id, name: caller.account.display_name, color, kind: "person" }
      : { id, name: caller.name, color, kind: "person", guest: true };
  }

  private endSessions(tokens: string[]): void {
    for (const c of [...this.connections.values()]) if (c.token && tokens.includes(c.token)) c.transport.drop();
  }

  private styleId(wb: FakeDoc, style: Style): number {
    const clean = JSON.stringify(Object.fromEntries(Object.entries(style).filter(([, v]) => v !== undefined)));
    if (clean === "{}") return 0;
    let id = wb.styleIds.get(clean);
    if (id === undefined) {
      id = wb.styles.length;
      wb.styles.push(JSON.parse(clean) as Style);
      wb.styleIds.set(clean, id);
    }
    return id;
  }

  private meta(s: FakeSheet): SheetMeta {
    let rows = 0;
    let cols = 0;
    for (const [k, v] of s.cells) {
      if (v.input === "" && !v.style) continue;
      rows = Math.max(rows, keyRow(k) + 1);
      cols = Math.max(cols, keyCol(k) + 1);
    }
    if (s.base) {
      rows = Math.max(rows, s.base.rows);
      cols = Math.max(cols, s.base.cols);
    }
    return {
      id: s.id, name: s.name, rows, cols,
      default_row_height: s.defaultRowHeight, default_col_width: s.defaultColWidth,
      row_heights: [...s.rowHeights].sort((a, b) => a[0] - b[0]),
      col_widths: [...s.colWidths].sort((a, b) => a[0] - b[0]),
      frozen_rows: s.frozenRows, frozen_cols: s.frozenCols, merges: s.merges.map((m) => ({ ...m })),
    };
  }

  private info(wb: FakeDoc, sheets: FakeSheet[] = wb.sheets): WorkbookInfo {
    return { id: wb.id, title: wb.title, seq: wb.seq, sheets: sheets.map((s) => this.meta(s)) };
  }

  private stored(s: FakeSheet, r: number, c: number): Stored | undefined {
    const own = s.cells.get(key(r, c));
    if (own) return own;
    const input = s.base?.input(r, c);
    return input === undefined ? undefined : { input, style: 0 };
  }

  private viewOf(wb: FakeDoc, s: FakeSheet, r: number, c: number): CellView {
    const st = this.stored(s, r, c);
    if (!st) return { r, c };
    return viewCell(r, c, st.input, st.style, wb.styles[st.style]) ?? { r, c };
  }

  private stylesFor(wb: FakeDoc, cells: CellView[]): StyleTable {
    const out: StyleTable = {};
    for (const v of cells) if (v.s) out[String(v.s)] = wb.styles[v.s] ?? {};
    return out;
  }

  private readRange(wb: FakeDoc, s: FakeSheet, range: Range): { range: Range; cells: CellView[]; styles: StyleTable } {
    const width = range.c1 - range.c0 + 1;
    const maxRows = Math.max(1, Math.floor(MAX_CELLS_PER_READ / width));
    const r1 = Math.min(range.r1, range.r0 + maxRows - 1);
    const answered = { ...range, r1 };
    const cells: CellView[] = [];
    // Walk whichever is smaller: the range, or the stored cells.
    const area = (r1 - range.r0 + 1) * width;
    if (!s.base && s.cells.size < area) {
      for (const [k, v] of s.cells) {
        const r = keyRow(k);
        const c = keyCol(k);
        if (r < range.r0 || r > r1 || c < range.c0 || c > range.c1) continue;
        const view = viewCell(r, c, v.input, v.style, wb.styles[v.style]);
        if (view) cells.push(view);
      }
    } else {
      for (let r = range.r0; r <= r1; r++) {
        for (let c = range.c0; c <= range.c1; c++) {
          const st = this.stored(s, r, c);
          if (!st) continue;
          const view = viewCell(r, c, st.input, st.style, wb.styles[st.style]);
          if (view) cells.push(view);
        }
      }
    }
    return { range: answered, cells, styles: this.stylesFor(wb, cells) };
  }

  /** A method of one kind of document answers `wrong_kind` for another. */
  private ofKind(wb: FakeDoc, kind: DocKind): FakeDoc {
    if (wb.kind !== kind) fail("invalid_op", `this is a ${wb.kind} document`, "wrong_kind");
    return wb;
  }

  private sheet(wb: FakeDoc, id: number): FakeSheet {
    return wb.sheets.find((s) => s.id === id) ?? fail("not_found", "no such sheet");
  }

  // Calls ---------------------------------------------------------------

  /** @internal Runs one call for a connection; returns the result or throws an RpcError. */
  handle(conn: Connection, method: string, params: unknown): { result: unknown; after?: () => void } {
    this.calls.push({ method, params });
    const p = params as Record<string, unknown>;
    // `auth.*` and `account.*` set the cookie and carry passwords: they exist only over HTTP.
    if (/^(auth|account)\./.test(method)) throw new RpcError({ code: -32601, message: "method not found" });
    const caller = this.auth.callerOf(conn.token) ?? fail("unauthorized", "sign in first");
    if (caller.kind === "account" && caller.account.must_change_password) fail("forbidden", "change your password first", "password_change_required");
    if (method === "session.hello") {
      const u = this.userOf(caller);
      conn.user = u;
      if (conn.presence) conn.presence.user = u;
      if (conn.doc) this.broadcastUsers(conn.doc);
      return { result: { user: u, server: { version: "fake" } } };
    }
    const user = conn.user;
    if (!user) fail("unauthorized", "say hello first");

    switch (method as MethodName) {
      case "session.join": {
        const { wb, role } = this.open(caller, (p as Methods["session.join"]["params"]).doc, "view");
        this.leave(conn);
        conn.doc = wb.id;
        conn.presence = wb.kind === "sheet" ? { user, sheet: null, selection: null, active: null, editing: false }
          : wb.kind === "slides" ? { user, slide: null, shapes: [], editing: null } : { user, cursor: null };
        return {
          result: { doc: this.summary(wb, role), ...(wb.kind === "sheet" ? { info: this.info(wb) } : {}), users: this.presences(wb.id), role },
          after: () => this.broadcastUsers(wb.id, conn),
        };
      }
      case "session.leave":
        this.leave(conn);
        return { result: {} };
      case "session.presence": {
        if (!conn.doc || !conn.presence) fail("not_joined", "join a doc first");
        const q = p as Methods["session.presence"]["params"];
        const sheetKind = "sheet" in conn.presence;
        if (sheetKind !== ("sheet" in q)) fail("invalid_op", "that presence is for another kind of document", "wrong_kind");
        conn.presence = { user: conn.presence.user, ...q } as Presence;
        const presence = conn.presence;
        const wbId = conn.doc;
        return { result: {}, after: () => this.broadcast(wbId, { method: "presence.changed", params: { doc: wbId, presence } }, conn) };
      }
      case "doc.list": {
        const mine: DocSummary[] = [];
        for (const w of [...this.docs.values()].sort((a, b) => b.updatedAt - a.updatedAt)) {
          const role = this.roleOf(w, caller);
          if (role) mine.push(this.summary(w, role));
        }
        return { result: { docs: mine } };
      }
      case "doc.create": {
        const account = this.accountOnly(caller);
        const q = p as Methods["doc.create"]["params"];
        const kind = q.kind ?? "sheet";
        if (!DOC_KINDS.includes(kind)) throw new RpcError({ code: -32602, message: "unknown kind" });
        const wb = this.createDoc((q.title ?? "Untitled").slice(0, 200), account.id, kind);
        return { result: { doc: this.summary(wb, "owner") } };
      }
      case "doc.get": {
        const { wb, role } = this.open(caller, (p as Methods["doc.get"]["params"]).doc, "view");
        return { result: { doc: this.summary(wb, role) } };
      }
      case "doc.rename": {
        const q = p as Methods["doc.rename"]["params"];
        const { wb } = this.open(caller, q.doc, "edit");
        wb.title = q.title;
        wb.updatedAt = this.options.now();
        return { result: {}, after: () => this.broadcast(wb.id, { method: "doc.renamed", params: { doc: wb.id, title: q.title } }) };
      }
      case "workbook.info": {
        const q = p as Methods["workbook.info"]["params"];
        const { wb } = this.open(caller, q.doc, "view");
        this.ofKind(wb, "sheet");
        if (q.version) {
          const v = wb.versions.find((x) => x.info.id === q.version) ?? fail("not_found", "no such version");
          return { result: { info: { ...this.info(wb, v.snapshot.sheets), seq: v.info.seq } } };
        }
        return { result: { info: this.info(wb) } };
      }
      case "sheet.cells": {
        const q = p as Methods["sheet.cells"]["params"];
        const { wb } = this.open(caller, q.doc, "view");
        this.ofKind(wb, "sheet");
        const snap = q.version ? (wb.versions.find((x) => x.info.id === q.version) ?? fail("not_found", "no such version")) : null;
        const s = (snap ? snap.snapshot.sheets : wb.sheets).find((x) => x.id === q.sheet) ?? fail("not_found", "no such sheet");
        const r = q.range;
        if (r.r0 < 0 || r.c0 < 0 || r.r1 < r.r0 || r.c1 < r.c0 || r.r1 >= MAX_ROWS || r.c1 >= MAX_COLS) fail("invalid_op", "bad range", "out_of_range");
        return { result: { seq: snap ? snap.info.seq : wb.seq, ...this.readRange(wb, s, r) } };
      }
      case "op.apply": {
        const q = p as Methods["op.apply"]["params"];
        this.open(caller, q.doc, "edit");
        return this.applyOp(conn, user, q.doc, q.op_id, q.op, q.base_seq);
      }
      case "op.undo":
      case "op.redo": {
        const q = p as Methods["op.undo"]["params"];
        const { wb } = this.open(caller, q.doc, "edit");
        if (wb.kind === "writer") return this.writerUndo(conn, user, wb, q.op_id, method === "op.redo");
        if (wb.kind === "slides") return this.slidesUndo(conn, user, wb, q.op_id, method === "op.redo");
        this.ofKind(wb, "sheet");
        return this.applyUndo(conn, user, q.doc, q.op_id, method === "op.undo");
      }
      case "writer.info": {
        const q = p as Methods["writer.info"]["params"];
        const { wb } = this.open(caller, q.doc, "view");
        this.ofKind(wb, "writer");
        if (q.version) {
          const v = wb.versions.find((x) => x.info.id === q.version) ?? fail("not_found", "no such version");
          const tmp = new WriterServer(v.snapshot.blocks ?? [], wb.writer!.styles);
          return { result: { info: tmp.info(wb.id, wb.title, v.info.seq) } };
        }
        return { result: { info: wb.writer!.info(wb.id, wb.title, wb.seq) } };
      }
      case "writer.blocks": {
        const q = p as Methods["writer.blocks"]["params"];
        const { wb } = this.open(caller, q.doc, "view");
        this.ofKind(wb, "writer");
        const from = Math.max(0, q.from ?? 0);
        const limit = Math.min(2000, Math.max(1, q.limit ?? 500));
        if (q.version) {
          const v = wb.versions.find((x) => x.info.id === q.version) ?? fail("not_found", "no such version");
          const tmp = new WriterServer(v.snapshot.blocks ?? [], wb.writer!.styles);
          return { result: { seq: v.info.seq, ...tmp.blocks(from, limit) } };
        }
        return { result: { seq: wb.seq, ...wb.writer!.blocks(from, limit) } };
      }
      case "slides.info": {
        const q = p as Methods["slides.info"]["params"];
        const { wb } = this.open(caller, q.doc, "view");
        this.ofKind(wb, "slides");
        if (q.version) {
          const v = wb.versions.find((x) => x.info.id === q.version) ?? fail("not_found", "no such version");
          return { result: { info: new SlidesServer(v.snapshot.slides ?? []).info(wb.id, wb.title, v.info.seq) } };
        }
        return { result: { info: wb.slides!.info(wb.id, wb.title, wb.seq) } };
      }
      case "slides.read": {
        const q = p as Methods["slides.read"]["params"];
        const { wb } = this.open(caller, q.doc, "view");
        this.ofKind(wb, "slides");
        const from = Math.max(0, q.from ?? 0);
        const limit = Math.min(100, Math.max(1, q.limit ?? 20));
        if (q.version) {
          const v = wb.versions.find((x) => x.info.id === q.version) ?? fail("not_found", "no such version");
          return { result: { seq: v.info.seq, ...new SlidesServer(v.snapshot.slides ?? []).read(from, limit) } };
        }
        return { result: { seq: wb.seq, ...wb.slides!.read(from, limit) } };
      }
      case "text.read": {
        const q = p as Methods["text.read"]["params"];
        const { wb } = this.open(caller, q.doc, "view");
        this.ofKind(wb, "markdown");
        if (q.version) {
          const v = wb.versions.find((x) => x.info.id === q.version) ?? fail("not_found", "no such version");
          return { result: { seq: v.info.seq, text: v.snapshot.text } };
        }
        return { result: { seq: wb.seq, text: wb.text } };
      }
      case "text.changes": {
        const q = p as Methods["text.changes"]["params"];
        const { wb } = this.open(caller, q.doc, "view");
        this.ofKind(wb, "markdown");
        if (q.after_seq < wb.restoreSeq) fail("conflict", "a version was restored since");
        const limit = Math.min(1000, q.limit ?? 500);
        const later = wb.changes.filter((c) => c.seq > q.after_seq);
        return { result: { changes: later.slice(0, limit), more: later.length > limit } };
      }
      case "version.list": {
        const { wb } = this.open(caller, (p as Methods["version.list"]["params"]).doc, "view");
        return { result: { versions: wb.versions.map((v) => v.info).reverse() } };
      }
      case "version.create": {
        const q = p as Methods["version.create"]["params"];
        const { wb } = this.open(caller, q.doc, "edit");
        const v = this.saveVersion(wb, q.name, "named", user);
        return { result: { version: v }, after: () => this.broadcast(wb.id, { method: "versions.changed", params: { doc: wb.id } }) };
      }
      case "version.restore": {
        const q = p as Methods["version.restore"]["params"];
        const { wb } = this.open(caller, q.doc, "edit");
        const v = wb.versions.find((x) => x.info.id === q.version) ?? fail("not_found", "no such version");
        this.saveVersion(wb, "", "before_restore", user);
        const copy = { sheets: v.snapshot.sheets.map(cloneSheet), nextSheetId: v.snapshot.nextSheetId };
        wb.sheets = copy.sheets;
        wb.nextSheetId = Math.max(wb.nextSheetId, copy.nextSheetId);
        wb.stacks.clear();
        wb.seq += 1;
        wb.updatedAt = this.options.now();
        if (wb.kind === "markdown") {
          wb.text = v.snapshot.text;
          wb.texts.set(wb.seq, wb.text);
          wb.restoreSeq = wb.seq;
        }
        if (wb.writer && v.snapshot.blocks) wb.writer.restore(v.snapshot.blocks, wb.seq);
        if (wb.slides && v.snapshot.slides) wb.slides.restore(v.snapshot.slides, wb.seq);
        wb.log.push({ seq: wb.seq, at: wb.updatedAt, by: user, type: "restore", sheet_name: null, range: null, cells: 0, detail: v.info.name || null });
        const seq = wb.seq;
        return {
          result: { seq },
          after: () => {
            this.broadcast(wb.id, { method: "doc.reset", params: { doc: wb.id, seq, by: this.roomUser(wb.id, user), ...(wb.kind === "sheet" ? { info: this.info(wb) } : {}) } });
            this.broadcast(wb.id, { method: "versions.changed", params: { doc: wb.id } });
          },
        };
      }
      case "history.list": {
        const q = p as Methods["history.list"]["params"];
        const { wb } = this.open(caller, q.doc, "view");
        const limit = Math.min(200, q.limit ?? 50);
        const all = this.groupHistory(wb, wb.log.filter((e) => q.before_seq === undefined || e.seq < q.before_seq)).reverse();
        return { result: { entries: all.slice(0, limit), more: all.length > limit } };
      }
      case "token.list": {
        const account = this.accountOnly(caller);
        const { wb, role } = this.open(caller, (p as Methods["token.list"]["params"]).doc, "edit");
        const visible = wb.tokens.filter((t) => role === "owner" || wb.tokenMakers.get(t.id) === account.id);
        return { result: { tokens: [...visible].reverse() } };
      }
      case "token.create": {
        const q = p as Methods["token.create"]["params"];
        const account = this.accountOnly(caller);
        const { wb } = this.open(caller, q.doc, "edit");
        const name = q.name.trim();
        if (name.length < 1 || name.length > 40) fail("invalid_op", "bad name", "bad_name");
        const token: TokenInfo = {
          id: `t_${wb.tokens.length + 1}`, name, scope: q.scope, created_at: this.options.now(), last_used_at: null, calls: 0,
          revoked: false, by: account.display_name,
        };
        wb.tokens.push(token);
        wb.tokenMakers.set(token.id, account.id);
        const bytes = new Uint8Array(32);
        crypto.getRandomValues(bytes);
        const secret = `ast_${btoa(String.fromCharCode(...bytes)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "")}`;
        return { result: { token, secret } };
      }
      case "token.revoke": {
        const q = p as Methods["token.revoke"]["params"];
        const account = this.accountOnly(caller);
        const { wb, role } = this.open(caller, q.doc, "edit");
        const t = wb.tokens.find((x) => x.id === q.token && (role === "owner" || wb.tokenMakers.get(x.id) === account.id)) ?? fail("not_found", "no such token");
        t.revoked = true;
        return { result: {} };
      }
      case "share.list": {
        const { wb } = this.open(caller, (p as Methods["share.list"]["params"]).doc, "owner");
        const owner = wb.ownerId ? this.auth.byId(wb.ownerId) : undefined;
        const members = [...wb.members.values()].sort((a, b) => a.display_name.localeCompare(b.display_name));
        return { result: { owner: { username: owner?.username ?? "", display_name: owner?.display_name ?? "" }, members, links: wb.links.map((l) => ({ ...l })) } };
      }
      case "share.add": {
        const q = p as Methods["share.add"]["params"];
        const { wb } = this.open(caller, q.doc, "owner");
        const target = this.auth.byUsername(String(q.username).trim());
        if (!target || target.disabled) fail("not_found", "no account has that username", "no_such_account");
        if (target.id === wb.ownerId) fail("invalid_op", "the owner needs no share", "is_owner");
        const before = this.roomRoles(wb.id);
        const member: Member = {
          account: target.id, username: target.username, display_name: target.display_name, role: q.role, via_link: null,
          added_at: wb.members.get(target.id)?.added_at ?? this.options.now(),
        };
        wb.members.set(target.id, member);
        return { result: { member }, after: () => this.notifyAccess(wb.id, before) };
      }
      case "share.remove": {
        const q = p as Methods["share.remove"]["params"];
        const { wb } = this.open(caller, q.doc, "owner");
        if (!wb.members.has(q.account)) fail("not_found", "not a member");
        const before = this.roomRoles(wb.id);
        wb.members.delete(q.account);
        return { result: {}, after: () => this.notifyAccess(wb.id, before) };
      }
      case "share.link_create": {
        const q = p as Methods["share.link_create"]["params"];
        const { wb } = this.open(caller, q.doc, "owner");
        const bytes = new Uint8Array(16);
        crypto.getRandomValues(bytes);
        const secret = btoa(String.fromCharCode(...bytes)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
        const link: ShareLink = { id: `l_${wb.nextLink++}`, secret, role: q.role, guests: q.guests, created_at: this.options.now(), opens: 0 };
        wb.links.push(link);
        return { result: { link: { ...link } } };
      }
      case "share.link_update": {
        const q = p as Methods["share.link_update"]["params"];
        const { wb } = this.open(caller, q.doc, "owner");
        const link = wb.links.find((l) => l.id === q.link) ?? fail("not_found", "no such link");
        const before = this.roomRoles(wb.id);
        if (q.role !== undefined) {
          link.role = q.role;
          for (const m of wb.members.values()) if (m.via_link === link.id) m.role = q.role;
        }
        if (q.guests !== undefined) link.guests = q.guests;
        return { result: { link: { ...link } }, after: () => this.notifyAccess(wb.id, before) };
      }
      case "share.link_revoke": {
        const q = p as Methods["share.link_revoke"]["params"];
        const { wb } = this.open(caller, q.doc, "owner");
        if (!wb.links.some((l) => l.id === q.link)) fail("not_found", "no such link");
        const before = this.roomRoles(wb.id);
        wb.links = wb.links.filter((l) => l.id !== q.link);
        for (const [id, m] of [...wb.members]) if (m.via_link === q.link) wb.members.delete(id);
        return { result: {}, after: () => this.notifyAccess(wb.id, before) };
      }
      case "share.peek":
        return { result: this.peek((p as Methods["share.peek"]["params"]).secret) };
      case "share.open":
        return { result: this.openLink(conn.token, (p as Methods["share.open"]["params"]).secret) };
      default:
        throw new RpcError({ code: -32601, message: "method not found" });
    }
  }

  // Sharing links ---------------------------------------------------------------

  private findLink(secret: string): { wb: FakeDoc; link: ShareLink } | undefined {
    for (const wb of this.docs.values()) {
      const link = wb.links.find((l) => l.secret === secret);
      if (link) return { wb, link };
    }
    return undefined;
  }

  private peek(secret: string): Methods["share.peek"]["result"] {
    const found = this.findLink(String(secret)) ?? fail("not_found", "no such link");
    return { role: found.link.role, guests: found.link.guests, title: found.link.guests ? found.wb.title : null };
  }

  private openLink(token: string | null, secret: string): Methods["share.open"]["result"] {
    const caller = this.auth.callerOf(token) ?? fail("unauthorized", "sign in first");
    if (caller.kind === "account" && caller.account.must_change_password) fail("forbidden", "change your password first", "password_change_required");
    const found = this.findLink(String(secret)) ?? fail("not_found", "no such link");
    const { wb, link } = found;
    if (caller.kind === "guest") {
      if (!link.guests) fail("forbidden", "this link needs an account", "sign_in_required");
      this.auth.updateGuest(token!, null, [link.id]);
    } else {
      const have = this.roleOf(wb, caller);
      if (!have || RANK[have] < RANK[link.role]) {
        wb.members.set(caller.account.id, {
          account: caller.account.id, username: caller.account.username, display_name: caller.account.display_name,
          role: link.role, via_link: link.id, added_at: this.options.now(),
        });
      }
    }
    link.opens += 1;
    return { doc: this.summary(wb, this.roleOf(wb, caller)!) };
  }

  /** Each joined connection's role now, to compare after a change of who may do what. */
  private roomRoles(wbId: string): Map<number, Role | null> {
    const out = new Map<number, Role | null>();
    const wb = this.docs.get(wbId);
    for (const c of this.connections.values()) {
      if (c.doc !== wbId || !wb) continue;
      const caller = this.auth.callerOf(c.token);
      out.set(c.id, caller ? this.roleOf(wb, caller) : null);
    }
    return out;
  }

  /** Tell each connection whose role changed (`access.changed`); one that lost its role leaves the room, as the real server does. */
  private notifyAccess(wbId: string, before: Map<number, Role | null>): void {
    const now = this.roomRoles(wbId);
    for (const [id, role] of now) {
      if (role === before.get(id)) continue;
      const conn = this.connections.get(id);
      if (!conn) continue;
      if (role === null) this.leave(conn);
      conn.transport.deliverNotification({ method: "access.changed", params: { doc: wbId, role } });
    }
  }

  // The HTTP carrier ---------------------------------------------------------------

  /** @internal Runs one call of `POST /rpc` for a browser; returns the result or throws an RpcError. */
  http(browser: FakeBrowser, method: HttpMethodName | string, params: unknown): unknown {
    this.calls.push({ method, params });
    const a = this.auth;
    switch (method) {
      case "auth.me": return a.me(browser);
      case "auth.setup": return a.setup(browser, params as Methods["auth.setup"]["params"]);
      case "auth.login": return a.login(browser, params as Methods["auth.login"]["params"]);
      case "auth.logout": return a.logout(browser);
      case "auth.guest": return this.guest(browser, params as Methods["auth.guest"]["params"]);
      case "auth.change_password": return a.changePassword(browser, params as Methods["auth.change_password"]["params"]);
      case "auth.update_profile": return a.updateProfile(browser, params as Methods["auth.update_profile"]["params"]);
      case "account.list": return a.accountList(browser);
      case "account.create": return a.accountCreate(browser, params as Methods["account.create"]["params"]);
      case "account.update": return a.accountUpdate(browser, params as Methods["account.update"]["params"]);
      case "account.set_password": return a.accountSetPassword(browser, params as Methods["account.set_password"]["params"]);
      case "share.peek": return this.peek((params as Methods["share.peek"]["params"]).secret);
      case "share.open": return this.openLink(browser.session, (params as Methods["share.open"]["params"]).secret);
      default:
        // The session methods need a WebSocket; the rest of the methods the real server also answers here are not needed by the client.
        if (method.startsWith("session.")) fail("not_joined", "join over the WebSocket");
        throw new RpcError({ code: -32601, message: "method not found" });
    }
  }

  private guest(browser: FakeBrowser, p: Methods["auth.guest"]["params"]): Methods["auth.guest"]["result"] {
    const caller = this.auth.callerOf(browser.session);
    // An account opens links with `share.open`.
    if (caller?.kind === "account") fail("forbidden", "accounts use share.open");
    const name = checkDisplayName(p.name);
    let link: ShareLink | undefined;
    if (p.secret !== undefined) {
      link = (this.findLink(p.secret) ?? fail("not_found", "no such link")).link;
      if (!link.guests) fail("forbidden", "this link needs an account", "sign_in_required");
    }
    if (caller?.kind === "guest") {
      const guest = this.auth.updateGuest(browser.session!, name, link ? [link.id] : []);
      if (link) link.opens += 1;
      return { guest };
    }
    // No session and no link: there is nothing to be a guest of (invalid params, JSON-RPC -32602).
    if (!link) throw new RpcError({ code: -32602, message: "a secret is needed" });
    link.opens += 1;
    this.auth.signInGuest(browser, name, [link.id]);
    return { guest: { name } };
  }

  private presences(wbId: string): Presence[] {
    return [...this.connections.values()]
      .filter((c) => c.doc === wbId && c.presence)
      .map((c) => ({ ...c.presence!, user: this.roomUser(wbId, c.presence!.user) }));
  }

  /**
   * Inside one doc everyone present has a different colour, and it can
   * differ from the one `session.hello` answered. The first to join keeps
   * theirs; a later one that clashes gets the first palette colour still free.
   */
  private roomUser(wbId: string, user: User): User {
    const taken = new Set<string>();
    const present = [...this.connections.values()].filter((c) => c.doc === wbId && c.presence).sort((a, b) => a.id - b.id);
    for (const c of present) {
      const u = c.presence!.user;
      let color = u.color;
      if (taken.has(color)) color = PALETTE.find((x) => !taken.has(x)) ?? color;
      taken.add(color);
      if (u.id === user.id) return color === user.color ? user : { ...user, color };
    }
    return user;
  }

  /** For tests: give a person's usual colour, so two people can clash. */
  setBaseColor(name: string, color: string): void {
    for (const a of this.auth.list()) if (a.display_name === name) this.colors.set(a.id, color);
    // Someone who has said hello already keeps the object they were given, as the old identity kept it.
    for (const c of this.connections.values()) if (c.user?.name === name) c.user.color = color;
  }

  private leave(conn: Connection): void {
    const wb = conn.doc;
    conn.doc = null;
    conn.presence = null;
    if (wb) this.broadcastUsers(wb);
  }

  private broadcastUsers(wbId: string, except?: Connection): void {
    this.broadcast(wbId, { method: "users.changed", params: { doc: wbId, users: this.presences(wbId) } }, except);
  }

  /** Send a notification to everyone who joined the doc (except one connection). Also used by tests to inject their own. */
  broadcast(wbId: string, n: Notification, except?: Connection): void {
    for (const c of this.connections.values()) {
      if (c.doc === wbId && c !== except) c.transport.deliverNotification(n);
    }
  }

  private saveVersion(wb: FakeDoc, name: string, kind: Version["kind"], by: User): Version {
    const info: Version = {
      id: `v_${wb.nextVersion++}`, seq: wb.seq, name, kind, created_at: this.options.now(),
      by: kind === "auto" ? null : { name: by.name, kind: by.kind },
      size: wb.kind === "markdown" ? new TextEncoder().encode(wb.text).length
        : wb.writer ? 6000 + JSON.stringify(wb.writer.doc.body).length : wb.slides ? 30000 + JSON.stringify(wb.slides.snapshot()).length : 8000 + wb.sheets.reduce((n, s) => n + s.cells.size * 12, 0),
    };
    wb.versions.push({ info, snapshot: { sheets: wb.sheets.map(cloneSheet), nextSheetId: wb.nextSheetId, text: wb.text, blocks: wb.writer ? wb.writer.snapshot() : null, slides: wb.slides ? wb.slides.snapshot() : null } });
    return info;
  }

  // Changes -------------------------------------------------------------

  /**
   * Apply a change as someone who is not a connection: an AI token in the
   * simulated page, or a test that needs a second author. Notifies everyone.
   */
  applyAs(wbId: string, by: User, op: Op, opId = `op_${Math.random().toString(36).slice(2, 12)}_sim`, baseSeq?: number): number {
    const out = this.applyOp(null, by, wbId, opId, op, baseSeq);
    out.after?.();
    return (out.result as { seq: number }).seq;
  }

  private applyOp(conn: Connection | null, user: User, wbId: string, opId: string, op: Op, baseSeq?: number): { result: { seq: number }; after?: () => void } {
    const wb = this.doc(wbId);
    if (conn && conn.doc !== wbId) fail("not_joined", "join a doc first");
    const done = wb.opResults.get(opId);
    if (done !== undefined) return { result: { seq: done } };
    if (wb.slides && (SLIDES_OPS.has(op.type) || op.type === "batch")) return this.applySlides(user, wb, opId, baseSeq ?? wb.seq, op as SlidesOp);
    if (opKind(op) !== wb.kind) fail("invalid_op", `this is a ${wb.kind} document`, "wrong_kind");
    if (op.type === "edit") return this.applyText(user, wb, opId, baseSeq ?? wb.seq, op.edits);
    if (wb.writer) return this.applyWriter(user, wb, opId, baseSeq ?? wb.seq, structuredClone(op) as WriterOp);
    const { patch, applied, entry, log } = this.mutate(wb, user, op as SheetOp);
    wb.seq += 1;
    wb.updatedAt = this.options.now();
    const seq = wb.seq;
    wb.opResults.set(opId, seq);
    if (entry) {
      const stack = this.stack(wb, user.id);
      stack.undo.push({ ...entry, seq } as UndoEntry);
      stack.redo = [];
    }
    if (op.type !== "set_cells" && op.type !== "clear" && op.type !== "format" && op.type !== "resize") this.killUndo(wb, "sheet" in op ? op.sheet : -1);
    wb.log.push({ seq, at: wb.updatedAt, by: user, type: op.type, ...log });
    const note: Notification = { method: "op.applied", params: { doc: wb.id, seq, op_id: opId, by: this.roomUser(wb.id, user), op: applied, patch } };
    // The caller gets the notification too, before or after its own answer
    // (see `notifyBeforeReply`): the client has to cope with both.
    return { result: { seq }, after: () => this.broadcast(wb.id, note) };
  }

  /** The change checks of section 4: normal form, well-formed text, positions inside the text it was made on. */
  private checkEdits(base: string, edits: TextEdit[]): void {
    if (edits.length < 1 || edits.length > 1000) fail("invalid_op", "bad edits", "bad_edits");
    let end = -1;
    for (const e of edits) {
      if (!Number.isInteger(e.at) || !Number.isInteger(e.del) || e.at < 0 || e.del < 0 || typeof e.ins !== "string") fail("invalid_op", "bad edits", "bad_edits");
      if (e.del === 0 && e.ins === "") fail("invalid_op", "an empty edit", "bad_edits");
      if (e.at <= end) fail("invalid_op", "edits out of order or touching", "bad_edits");
      end = e.at + e.del;
    }
    for (const e of edits) {
      if (e.ins.includes("\r") || e.ins.includes("\0") || hasLoneSurrogate(e.ins)) fail("invalid_op", "bad text", "bad_text");
    }
    const inPair = (i: number) => i > 0 && i < base.length && /[\uDC00-\uDFFF]/.test(base[i]!) && /[\uD800-\uDBFF]/.test(base[i - 1]!);
    for (const e of edits) {
      if (e.at + e.del > base.length || inPair(e.at) || inPair(e.at + e.del)) fail("invalid_op", "out of range", "out_of_range");
    }
  }

  /** A text change: checked against the text it was made on, moved through what came after, applied, stored and announced. */
  private applyText(user: User, wb: FakeDoc, opId: string, baseSeq: number, edits: TextEdit[]): { result: { seq: number }; after?: () => void } {
    if (!Number.isInteger(baseSeq) || baseSeq < 0 || baseSeq > wb.seq) fail("invalid_op", "base_seq is ahead of the document", "out_of_range");
    if (baseSeq < wb.restoreSeq) fail("conflict", "a version was restored since");
    this.checkEdits(wb.texts.get(baseSeq) ?? wb.text, edits);
    let moved = normalize(edits);
    for (const c of wb.changes) if (c.seq > baseSeq) moved = transform(c.op.edits, moved).secondMoved;
    const text = applyEdits(wb.text, moved);
    if (text.length > 2_000_000) fail("too_large", "the text is too long");
    wb.text = text;
    wb.seq += 1;
    wb.updatedAt = this.options.now();
    const seq = wb.seq;
    wb.opResults.set(opId, seq);
    wb.texts.set(seq, text);
    const by = this.roomUser(wb.id, user);
    wb.changes.push({ seq, op_id: opId, by, op: { type: "edit", edits: moved } });
    const size = sizeOf(moved);
    wb.log.push({ seq, at: wb.updatedAt, by: user, type: "edit", sheet_name: null, range: null, cells: 0, detail: null, added: size.added, removed: size.removed });
    const note: Notification = { method: "op.applied", params: { doc: wb.id, seq, op_id: opId, by, op: { type: "edit", edits: moved } } };
    return { result: { seq }, after: () => this.broadcast(wb.id, note) };
  }

  /** A change of a Word document: moved through what came after its `base_seq`, applied, stored and announced. */
  private applyWriter(user: User, wb: FakeDoc, opId: string, baseSeq: number, op: WriterOp): { result: { seq: number }; after?: () => void } {
    if (!Number.isInteger(baseSeq) || baseSeq < 0 || baseSeq > wb.seq) fail("invalid_op", "base_seq is ahead of the document", "out_of_range");
    const seq = wb.seq + 1;
    let done;
    try {
      done = wb.writer!.apply(user, baseSeq, op, seq);
    } catch (e) {
      this.rethrow(e);
    }
    wb.seq = seq;
    wb.updatedAt = this.options.now();
    wb.opResults.set(opId, seq);
    wb.log.push(WriterServer.entry(seq, wb.updatedAt, user, done.op, "target_seq" in done.op ? null : done.op));
    const by = this.roomUser(wb.id, user);
    const note: Notification = { method: "op.applied", params: { doc: wb.id, seq, op_id: opId, by, op: done.op, patch: done.patch } };
    return { result: { seq }, after: () => this.broadcast(wb.id, note) };
  }

  /** A change of a presentation: checked, applied by the client's own rules with the server's checks on, stored and announced. */
  private applySlides(user: User, wb: FakeDoc, opId: string, baseSeq: number, op: SlidesOp): { result: { seq: number }; after?: () => void } {
    if (!Number.isInteger(baseSeq) || baseSeq < 0 || baseSeq > wb.seq) fail("invalid_op", "base_seq is ahead of the document", "out_of_range");
    const seq = wb.seq + 1;
    let done;
    try {
      done = wb.slides!.apply(user, baseSeq, structuredClone(op) as SlidesOp, seq);
    } catch (e) {
      this.rethrow(e);
    }
    return this.finishSlides(user, wb, opId, seq, done);
  }

  private slidesUndo(conn: Connection, user: User, wb: FakeDoc, opId: string, redo: boolean): { result: { seq: number }; after?: () => void } {
    if (conn.doc !== wb.id) fail("not_joined", "join a doc first");
    const done = wb.opResults.get(opId);
    if (done !== undefined) return { result: { seq: done } };
    const seq = wb.seq + 1;
    let out;
    try {
      out = wb.slides!.undo(user, redo, seq);
    } catch (e) {
      this.rethrow(e);
    }
    return this.finishSlides(user, wb, opId, seq, out);
  }

  private finishSlides(user: User, wb: FakeDoc, opId: string, seq: number, done: { op: AppliedOp; patch: SlidesPatch }): { result: { seq: number }; after?: () => void } {
    wb.seq = seq;
    wb.updatedAt = this.options.now();
    wb.opResults.set(opId, seq);
    wb.log.push(SlidesServer.entry(seq, wb.updatedAt, user, done.op as { type: HistoryEntry["type"] }));
    const note: Notification = { method: "op.applied", params: { doc: wb.id, seq, op_id: opId, by: this.roomUser(wb.id, user), op: done.op, patch: done.patch } };
    return { result: { seq }, after: () => this.broadcast(wb.id, note) };
  }

  private writerUndo(conn: Connection, user: User, wb: FakeDoc, opId: string, redo: boolean): { result: { seq: number }; after?: () => void } {
    if (conn.doc !== wb.id) fail("not_joined", "join a doc first");
    const done = wb.opResults.get(opId);
    if (done !== undefined) return { result: { seq: done } };
    const seq = wb.seq + 1;
    let out;
    try {
      out = wb.writer!.undo(user, redo, seq);
    } catch (e) {
      this.rethrow(e);
    }
    wb.seq = seq;
    wb.updatedAt = this.options.now();
    wb.opResults.set(opId, seq);
    wb.log.push({ seq, at: wb.updatedAt, by: user, type: redo ? "redo" : "undo", sheet_name: null, range: null, cells: 0, detail: null });
    const note: Notification = { method: "op.applied", params: { doc: wb.id, seq, op_id: opId, by: this.roomUser(wb.id, user), op: out.op, patch: out.patch } };
    return { result: { seq }, after: () => this.broadcast(wb.id, note) };
  }

  /** What the Word rules refuse becomes the server's answer. */
  private rethrow(e: unknown): never {
    if (e instanceof OpFail) {
      if (e.code === "conflict") return fail("conflict", "the change no longer fits");
      if (e.code === "too_large") return fail("too_large", "too much");
      return fail("invalid_op", e.message, e.reason as never);
    }
    if (e instanceof OpError) {
      if (e.code === "conflict") return fail("conflict", "the change no longer fits");
      if (e.reason === "too_large") return fail("too_large", "the paragraph is too long");
      return fail("invalid_op", "invalid change", (e.reason === "empty_set" ? "bad_edits" : e.reason) as never);
    }
    throw e;
  }

  /** Changes by one author less than a minute apart, with no one else's change between, are one entry. */
  private groupHistory(wb: FakeDoc, log: HistoryEntry[]): HistoryEntry[] {
    if (wb.kind === "writer") {
      const out: HistoryEntry[] = [];
      for (const e of log) {
        const last = out[out.length - 1];
        if (last && last.by.id === e.by.id && e.at - last.at < 60_000) {
          out[out.length - 1] = {
            ...e, from_seq: last.from_seq ?? last.seq,
            added: (last.added ?? 0) + (e.added ?? 0), removed: (last.removed ?? 0) + (e.removed ?? 0),
          };
        } else out.push({ ...e });
      }
      return out;
    }
    if (wb.kind !== "markdown") return log;
    const out: HistoryEntry[] = [];
    for (const e of log) {
      const last = out[out.length - 1];
      if (last && last.type === "edit" && e.type === "edit" && last.by.id === e.by.id && e.at - last.at < 60_000) {
        out[out.length - 1] = {
          ...last, seq: e.seq, from_seq: last.from_seq ?? last.seq, at: e.at,
          added: (last.added ?? 0) + (e.added ?? 0), removed: (last.removed ?? 0) + (e.removed ?? 0),
        };
      } else out.push({ ...e });
    }
    return out;
  }

  private stack(wb: FakeDoc, userId: string): Stack {
    let s = wb.stacks.get(userId);
    if (!s) wb.stacks.set(userId, (s = { undo: [], redo: [] }));
    return s;
  }

  private killUndo(wb: FakeDoc, sheet: number): void {
    for (const st of wb.stacks.values()) {
      for (const list of [st.undo, st.redo]) {
        for (let i = 0; i < list.length; i++) if (list[i]!.sheet === sheet || sheet === -1) list[i] = { kind: "dead", seq: list[i]!.seq, sheet: list[i]!.sheet };
      }
    }
  }

  private applyUndo(conn: Connection, user: User, wbId: string, opId: string, undo: boolean): { result: { seq: number }; after?: () => void } {
    const wb = this.doc(wbId);
    if (conn.doc !== wbId) fail("not_joined", "join a doc first");
    const done = wb.opResults.get(opId);
    if (done !== undefined) return { result: { seq: done } };
    const stack = this.stack(wb, user.id);
    const from = undo ? stack.undo : stack.redo;
    const entry = from.pop() ?? fail("invalid_op", undo ? "nothing to undo" : "nothing to redo", undo ? "nothing_to_undo" : "nothing_to_redo");
    if (entry.kind === "dead") fail("conflict", "the sheet changed since");
    const sheet = this.sheet(wb, entry.sheet);
    const changed: CellView[] = [];
    let patchSheets: SheetMeta[] | undefined;
    let range: Range | null = null;
    let cellCount = 0;
    if (entry.kind === "cells") {
      const expect = undo ? entry.after : entry.before;
      const target = undo ? entry.before : entry.after;
      for (const [k, want] of expect) {
        const cur = sheet.cells.get(k);
        if ((cur?.input ?? "") !== (want?.input ?? "") || (cur?.style ?? 0) !== (want?.style ?? 0)) fail("conflict", "someone changed those cells");
      }
      for (const [k, v] of target) {
        if (v) sheet.cells.set(k, { ...v });
        else sheet.cells.delete(k);
        changed.push(this.viewOf(wb, sheet, keyRow(k), keyCol(k)));
      }
      cellCount = target.size;
      range = this.boundsOf([...target.keys()]);
    } else {
      const map = entry.axis === "row" ? sheet.rowHeights : sheet.colWidths;
      const def = entry.axis === "row" ? sheet.defaultRowHeight : sheet.defaultColWidth;
      for (let i = 0; i < entry.count; i++) {
        const size = undo ? entry.before[i]! : entry.after;
        if (size === def) map.delete(entry.index + i);
        else map.set(entry.index + i, size);
      }
      patchSheets = wb.sheets.map((s) => this.meta(s));
    }
    (undo ? stack.redo : stack.undo).push({ ...entry, seq: wb.seq + 1 } as UndoEntry);
    wb.seq += 1;
    wb.updatedAt = this.options.now();
    const seq = wb.seq;
    wb.opResults.set(opId, seq);
    wb.log.push({ seq, at: wb.updatedAt, by: user, type: undo ? "undo" : "redo", sheet_name: sheet.name, range: range ? rangeText(range) : null, cells: cellCount, detail: null });
    const patch: Patch = { cells: changed.length ? [{ sheet: sheet.id, cells: changed }] : [], styles: this.stylesFor(wb, changed), ...(patchSheets ? { sheets: patchSheets } : {}) };
    const applied: AppliedOp = { type: undo ? "undo" : "redo", target_seq: entry.seq };
    const note: Notification = { method: "op.applied", params: { doc: wb.id, seq, op_id: opId, by: this.roomUser(wb.id, user), op: applied, patch } };
    return { result: { seq }, after: () => this.broadcast(wb.id, note) };
  }

  private boundsOf(keys: number[]): Range | null {
    if (!keys.length) return null;
    let r0 = Infinity, c0 = Infinity, r1 = -1, c1 = -1;
    for (const k of keys) {
      r0 = Math.min(r0, keyRow(k)); r1 = Math.max(r1, keyRow(k));
      c0 = Math.min(c0, keyCol(k)); c1 = Math.max(c1, keyCol(k));
    }
    return { r0, c0, r1, c1 };
  }

  private mutate(wb: FakeDoc, user: User, op: SheetOp): {
    patch: Patch; applied: AppliedOp; entry?: NewEntry;
    log: { sheet_name: string | null; range: string | null; cells: number; detail: string | null };
  } {
    void user;
    const noLog = { sheet_name: null, range: null, cells: 0, detail: null };
    switch (op.type) {
      case "set_cells": {
        const s = this.sheet(wb, op.sheet);
        if (op.cells.length > MAX_CELLS_PER_OP) fail("invalid_op", "too many cells", "too_many_cells");
        for (const c of op.cells) if (c.r < 0 || c.c < 0 || c.r >= MAX_ROWS || c.c >= MAX_COLS) fail("invalid_op", "out of range", "out_of_range");
        for (const c of op.cells) if (/^=\s*(WEBSERVICE|DDE)\b/i.test(c.input)) fail("invalid_op", "formula reaches outside", "formula_reaches_outside");
        const before = new Map<number, Stored | null>();
        const after = new Map<number, Stored | null>();
        const views: CellView[] = [];
        for (const c of op.cells) {
          const k = key(c.r, c.c);
          const cur = this.stored(s, c.r, c.c);
          if (!before.has(k)) before.set(k, cur ? { ...cur } : null);
          if (c.input === "" && !(cur?.style)) {
            // An erased generated cell must stay erased: keep an empty entry.
            if (s.base) s.cells.set(k, { input: "", style: 0 });
            else s.cells.delete(k);
          } else s.cells.set(k, { input: c.input, style: cur?.style ?? 0 });
          const now = s.cells.get(k);
          after.set(k, now ? { ...now } : null);
          views.push(this.viewOf(wb, s, c.r, c.c));
        }
        return {
          patch: { cells: [{ sheet: s.id, cells: views }], styles: this.stylesFor(wb, views) }, applied: op,
          entry: { kind: "cells", sheet: s.id, before, after },
          log: { sheet_name: s.name, range: rangeText(this.boundsOf([...after.keys()])!), cells: op.cells.length, detail: null },
        };
      }
      case "clear":
      case "format": {
        const s = this.sheet(wb, op.sheet);
        const r = op.range;
        if (r.r0 < 0 || r.c0 < 0 || r.r1 < r.r0 || r.c1 < r.c0 || r.r1 >= MAX_ROWS || r.c1 >= MAX_COLS) fail("invalid_op", "out of range", "out_of_range");
        const area = (r.r1 - r.r0 + 1) * (r.c1 - r.c0 + 1);
        if (area > MAX_CELLS_PER_OP) fail("invalid_op", "too many cells", "too_many_cells");
        const before = new Map<number, Stored | null>();
        const after = new Map<number, Stored | null>();
        const views: CellView[] = [];
        const visit = (rr: number, cc: number) => {
          const k = key(rr, cc);
          const cur = this.stored(s, rr, cc);
          if (op.type === "clear" && !cur) return;
          before.set(k, cur ? { ...cur } : null);
          let next: Stored | null;
          if (op.type === "clear") {
            next = { input: op.what === "formats" ? cur!.input : "", style: op.what === "contents" ? cur!.style : 0 };
            if (!next.input && !next.style) next = null;
          } else {
            const merged = this.mergeStyle(wb.styles[cur?.style ?? 0] ?? {}, op.style);
            next = { input: cur?.input ?? "", style: this.styleId(wb, merged) };
            if (!next.input && !next.style) next = null;
          }
          if (next) s.cells.set(k, next);
          else if (s.base) s.cells.set(k, { input: "", style: 0 });
          else s.cells.delete(k);
          after.set(k, next);
          views.push(this.viewOf(wb, s, rr, cc));
        };
        if (!s.base && op.type === "clear" && s.cells.size < area) {
          for (const k of [...s.cells.keys()]) {
            const rr = keyRow(k), cc = keyCol(k);
            if (rr >= r.r0 && rr <= r.r1 && cc >= r.c0 && cc <= r.c1) visit(rr, cc);
          }
        } else {
          for (let rr = r.r0; rr <= r.r1; rr++) for (let cc = r.c0; cc <= r.c1; cc++) visit(rr, cc);
        }
        return {
          patch: { cells: [{ sheet: s.id, cells: views }], styles: this.stylesFor(wb, views) }, applied: op,
          entry: { kind: "cells", sheet: s.id, before, after },
          log: { sheet_name: s.name, range: rangeText(r), cells: views.length, detail: null },
        };
      }
      case "resize": {
        const s = this.sheet(wb, op.sheet);
        const map = op.axis === "row" ? s.rowHeights : s.colWidths;
        const def = op.axis === "row" ? s.defaultRowHeight : s.defaultColWidth;
        if (op.index < 0 || op.count < 1 || op.size < 0 || op.size > 5000) fail("invalid_op", "bad size", "out_of_range");
        const before: number[] = [];
        for (let i = 0; i < op.count; i++) {
          before.push(map.get(op.index + i) ?? def);
          if (op.size === def) map.delete(op.index + i);
          else map.set(op.index + i, op.size);
        }
        const range = op.axis === "row" ? `${op.index + 1}:${op.index + op.count}` : `${colLetters(op.index)}:${colLetters(op.index + op.count - 1)}`;
        return {
          patch: { cells: [], styles: {}, sheets: wb.sheets.map((x) => this.meta(x)) }, applied: op,
          entry: { kind: "resize", sheet: s.id, axis: op.axis, index: op.index, count: op.count, before, after: op.size },
          log: { sheet_name: s.name, range, cells: 0, detail: null },
        };
      }
      case "insert":
      case "delete": {
        const s = this.sheet(wb, op.sheet);
        if (s.base) fail("invalid_op", "the generated sheet cannot move rows", "out_of_range");
        if (op.index < 0 || op.count < 1) fail("invalid_op", "out of range", "out_of_range");
        const sign = op.type === "insert" ? 1 : -1;
        const row = op.axis === "row";
        const next = new Map<number, Stored>();
        for (const [k, v] of s.cells) {
          const pos = row ? keyRow(k) : keyCol(k);
          let np = pos;
          if (pos >= op.index) {
            if (sign < 0 && pos < op.index + op.count) continue;
            np = pos + sign * op.count;
          }
          next.set(row ? key(np, keyCol(k)) : key(keyRow(k), np), v);
        }
        s.cells = next;
        const shiftMap = (m: Map<number, number>) => {
          const n = new Map<number, number>();
          for (const [i, v] of m) {
            if (i < op.index) n.set(i, v);
            else if (sign > 0) n.set(i + op.count, v);
            else if (i >= op.index + op.count) n.set(i - op.count, v);
          }
          return n;
        };
        if (row) s.rowHeights = shiftMap(s.rowHeights);
        else s.colWidths = shiftMap(s.colWidths);
        const range = row ? `${op.index + 1}:${op.index + op.count}` : `${colLetters(op.index)}:${colLetters(op.index + op.count - 1)}`;
        return {
          patch: { cells: [], styles: {}, sheets: wb.sheets.map((x) => this.meta(x)), reload: [s.id] }, applied: op,
          log: { sheet_name: s.name, range, cells: 0, detail: null },
        };
      }
      case "add_sheet": {
        let name = op.name?.trim();
        if (name !== undefined && (name === "" || name.length > 31 || /[\\/?*[\]:]/.test(name))) fail("invalid_op", "bad sheet name", "bad_sheet_name");
        if (!name) {
          let n = wb.sheets.length + 1;
          while (wb.sheets.some((s) => s.name === `Sheet${n}`)) n++;
          name = `Sheet${n}`;
        }
        if (wb.sheets.some((s) => s.name.toLowerCase() === name!.toLowerCase())) fail("invalid_op", "name taken", "name_taken");
        wb.sheets.push(blankSheet(wb.nextSheetId++, name));
        return { patch: { cells: [], styles: {}, sheets: wb.sheets.map((x) => this.meta(x)) }, applied: op, log: { ...noLog, sheet_name: name, detail: name } };
      }
      case "rename_sheet": {
        const s = this.sheet(wb, op.sheet);
        const name = op.name.trim();
        if (name === "" || name.length > 31 || /[\\/?*[\]:]/.test(name)) fail("invalid_op", "bad sheet name", "bad_sheet_name");
        if (wb.sheets.some((x) => x !== s && x.name.toLowerCase() === name.toLowerCase())) fail("invalid_op", "name taken", "name_taken");
        s.name = name;
        return { patch: { cells: [], styles: {}, sheets: wb.sheets.map((x) => this.meta(x)) }, applied: op, log: { ...noLog, sheet_name: name, detail: name } };
      }
      case "delete_sheet": {
        const s = this.sheet(wb, op.sheet);
        if (wb.sheets.length === 1) fail("invalid_op", "last sheet", "last_sheet");
        wb.sheets = wb.sheets.filter((x) => x !== s);
        return { patch: { cells: [], styles: {}, sheets: wb.sheets.map((x) => this.meta(x)) }, applied: op, log: { ...noLog, sheet_name: s.name } };
      }
    }
  }

  private mergeStyle(base: Style, patch: StylePatch): Style {
    const out: Record<string, unknown> = { ...base };
    for (const [k, v] of Object.entries(patch)) {
      if (v === null) delete out[k];
      else if (v !== undefined) out[k] = v;
    }
    return out as Style;
  }

  // For the developer page and tests ---------------------------------------

  /** Save a named version straight away (the developer page seeds one this way). */
  saveNamedVersion(wbId: string, name: string, by: User): void {
    this.saveVersion(this.doc(wbId), name, "named", by);
  }

  /** An AI author, as the real server names one after its token. */
  aiUser(name: string): User {
    return { id: `t_${name}`, name, color: AI_COLOR, kind: "ai" };
  }
}

function colLetters(c: number): string {
  let n = c + 1;
  let s = "";
  while (n > 0) {
    s = String.fromCharCode(65 + ((n - 1) % 26)) + s;
    n = Math.floor((n - 1) / 26);
  }
  return s;
}

function rangeText(r: Range): string {
  const a = `${colLetters(r.c0)}${r.r0 + 1}`;
  return r.r0 === r.r1 && r.c0 === r.c1 ? a : `${a}:${colLetters(r.c1)}${r.r1 + 1}`;
}

/** A transport that talks to a FakeServer in memory. */
export class FakeTransport implements Transport {
  private static count = 0;
  private readonly lane = `c${++FakeTransport.count}`;
  state: ConnectionState = "connecting";
  private notifications = new Emitter<Notification>();
  private states = new Emitter<ConnectionState>();
  private conn: Connection | null = null;
  private waiting = new Set<(e: Error) => void>();
  private chain = 0; // bumps on every drop so late deliveries from an old life are ignored
  /** Automatic reconnection after a drop (the developer page sets it); null leaves it to the caller. */
  autoReconnectMs: number | null = null;
  private timer: ReturnType<typeof setTimeout> | null = null;

  constructor(
    private readonly server: FakeServer,
    /** The browser's cookie jar: the session is read from it each time the socket opens. */
    private readonly browser: FakeBrowser,
  ) {
    this.open();
  }

  private open(): void {
    this.setState("connecting");
    this.conn = this.server.register(this, this.browser);
    const life = this.chain;
    const later = this.server.options.latencyMs;
    const go = () => {
      if (life !== this.chain || !this.conn) return;
      this.setState("open");
    };
    if (later > 0) setTimeout(go, later);
    else queueMicrotask(go);
  }

  private setState(s: ConnectionState): void {
    if (this.state === s) return;
    this.state = s;
    this.states.emit(s);
  }

  private later(fn: () => void, dir: "up" | "down" = "down"): void {
    const life = this.chain;
    const run = () => {
      if (life === this.chain) fn();
    };
    const schedule = this.server.options.schedule;
    if (schedule) {
      schedule(run, this.lane + dir);
      return;
    }
    const ms = this.server.options.latencyMs;
    if (ms > 0) setTimeout(run, ms);
    else queueMicrotask(run);
  }

  request<M extends MethodName>(method: M, params: Methods[M]["params"]): Promise<Methods[M]["result"]> {
    const conn = this.conn;
    if (this.state !== "open" || !conn) return Promise.reject(new OfflineError());
    return new Promise((resolve, reject) => {
      this.waiting.add(reject);
      // The server sees the call after the latency, and the answer takes the same way back.
      this.later(() => {
        let out: ReturnType<FakeServer["handle"]>;
        try {
          out = this.server.handle(conn, method, params);
        } catch (e) {
          this.later(() => {
            this.waiting.delete(reject);
            reject(e);
          });
          return;
        }
        const reply = () => this.later(() => {
          this.waiting.delete(reject);
          resolve(out.result as Methods[M]["result"]);
        });
        if (this.server.options.notifyBeforeReply) {
          out.after?.();
          reply();
        } else {
          reply();
          out.after?.();
        }
      }, "up");
    });
  }

  /** @internal */
  deliverNotification(n: Notification): void {
    this.later(() => this.notifications.emit(n));
  }

  onNotification(handler: (n: Notification) => void): () => void {
    return this.notifications.on(handler);
  }

  onState(handler: (state: ConnectionState) => void): () => void {
    return this.states.on(handler);
  }

  /** Lose the connection: waiting calls fail, nothing in flight arrives. */
  drop(): void {
    if (this.state === "closed") return;
    this.chain += 1;
    const conn = this.conn;
    this.conn = null;
    if (conn) this.server.unregister(conn);
    const waiting = [...this.waiting];
    this.waiting.clear();
    for (const reject of waiting) reject(new OfflineError("connection lost"));
    this.setState("closed");
    if (this.autoReconnectMs !== null) this.timer = setTimeout(() => this.reconnect(), this.autoReconnectMs);
  }

  /** Come back after a drop. */
  reconnect(): void {
    if (this.state !== "closed" || this.closedForGood) return;
    this.open();
  }

  private closedForGood = false;

  close(): void {
    this.closedForGood = true;
    if (this.timer) clearTimeout(this.timer);
    this.drop();
  }
}
