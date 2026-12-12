// An in-memory server that speaks the protocol well enough to drive the whole
// client without a real one. Tests use it to check the rules of section 6 of
// protocol.md; `?fake=1` uses it so a developer can click through the UI with
// simulated co-editors. It stores what people typed, numbers the changes,
// sends `op.applied`, and computes nothing: a formula shows its own text.
// It is not a model of the real server's limits or speed.

import type {
  AppliedOp, CellView, ErrorCode, HistoryEntry, InvalidOpReason, MethodName, Methods, Notification,
  Op, Patch, Presence, Range, SheetMeta, Style, StylePatch, StyleTable, TokenInfo, User,
  Version, WorkbookInfo, WorkbookSummary,
} from "../protocol";
import { MAX_CELLS_PER_OP, MAX_CELLS_PER_READ, MAX_COLS, MAX_ROWS } from "../protocol";
import { viewCell } from "./fakeFormat";
import { Emitter, OfflineError, RpcError, type ConnectionState, type Transport } from "./transport";

const CODES: Record<ErrorCode, number> = {
  not_found: -32001, not_joined: -32002, forbidden: -32003, conflict: -32004,
  invalid_op: -32005, too_large: -32006, unauthorized: -32007, bad_file: -32008,
};

function fail(code: ErrorCode, message: string, reason?: InvalidOpReason): never {
  throw new RpcError({ code: CODES[code], message, data: reason ? { code, reason } : { code } });
}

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

type Snapshot = { sheets: FakeSheet[]; nextSheetId: number };

type CellsEntry = { kind: "cells"; seq: number; sheet: number; before: Map<number, Stored | null>; after: Map<number, Stored | null> };
type ResizeEntry = { kind: "resize"; seq: number; sheet: number; axis: "row" | "col"; index: number; count: number; before: number[]; after: number };
type UndoEntry = CellsEntry | ResizeEntry | { kind: "dead"; seq: number; sheet: number };
type NewEntry = Omit<CellsEntry, "seq"> | Omit<ResizeEntry, "seq">;

type Stack = { undo: UndoEntry[]; redo: UndoEntry[] };

type FakeWorkbook = {
  id: string;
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
};

export type FakeOptions = {
  /** Milliseconds between a call and its answer; 0 answers on the next microtask turn. */
  latencyMs?: number;
  /** Send `op.applied` before the answer of `op.apply` (true) or after it (false); the client must cope with both. */
  notifyBeforeReply?: boolean;
  now?: () => number;
};

const PALETTE = ["#7c5ce0", "#1f9d8b", "#d9730d", "#c2410c", "#2563eb", "#be185d", "#4d7c0f", "#0e7490"];
const AI_COLOR = "#d9730d";

type Connection = {
  id: number;
  transport: FakeTransport;
  user: User | null;
  workbook: string | null;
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
  readonly workbooks = new Map<string, FakeWorkbook>();
  readonly options: Required<FakeOptions>;
  private connections = new Map<number, Connection>();
  private nextConn = 1;
  private nextWorkbook = 1;
  private userIds = new Map<string, User>();
  /** Every call that arrived, for tests: method names in order. */
  readonly calls: { method: string; params: unknown }[] = [];

  constructor(options: FakeOptions = {}) {
    this.options = { latencyMs: 0, notifyBeforeReply: true, now: () => Date.now(), ...options };
  }

  // Connections ---------------------------------------------------------

  /** A new client connection; it opens on the next turn like a real socket. */
  connect(): FakeTransport {
    return new FakeTransport(this);
  }

  /** @internal */
  register(transport: FakeTransport): Connection {
    const conn: Connection = { id: this.nextConn++, transport, user: null, workbook: null, presence: null };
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

  // Workbooks -----------------------------------------------------------

  createWorkbook(title = "Untitled"): FakeWorkbook {
    const id = `wb_${this.nextWorkbook++}${Math.random().toString(36).slice(2, 6)}`;
    const wb: FakeWorkbook = {
      id, title, seq: 0, updatedAt: this.options.now(), sheets: [blankSheet(1, "Sheet1")], nextSheetId: 2,
      styles: [{}], styleIds: new Map(), opResults: new Map(), stacks: new Map(), log: [], versions: [],
      nextVersion: 1, tokens: [],
    };
    this.workbooks.set(id, wb);
    return wb;
  }

  private workbook(id: string): FakeWorkbook {
    return this.workbooks.get(id) ?? fail("not_found", "no such workbook");
  }

  summary(wb: FakeWorkbook): WorkbookSummary {
    return { id: wb.id, title: wb.title, seq: wb.seq, updated_at: wb.updatedAt };
  }

  private styleId(wb: FakeWorkbook, style: Style): number {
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

  private info(wb: FakeWorkbook, sheets: FakeSheet[] = wb.sheets): WorkbookInfo {
    return { id: wb.id, title: wb.title, seq: wb.seq, sheets: sheets.map((s) => this.meta(s)) };
  }

  private stored(s: FakeSheet, r: number, c: number): Stored | undefined {
    const own = s.cells.get(key(r, c));
    if (own) return own;
    const input = s.base?.input(r, c);
    return input === undefined ? undefined : { input, style: 0 };
  }

  private viewOf(wb: FakeWorkbook, s: FakeSheet, r: number, c: number): CellView {
    const st = this.stored(s, r, c);
    if (!st) return { r, c };
    return viewCell(r, c, st.input, st.style, wb.styles[st.style]) ?? { r, c };
  }

  private stylesFor(wb: FakeWorkbook, cells: CellView[]): StyleTable {
    const out: StyleTable = {};
    for (const v of cells) if (v.s) out[String(v.s)] = wb.styles[v.s] ?? {};
    return out;
  }

  private readRange(wb: FakeWorkbook, s: FakeSheet, range: Range): { range: Range; cells: CellView[]; styles: StyleTable } {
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

  private sheet(wb: FakeWorkbook, id: number): FakeSheet {
    return wb.sheets.find((s) => s.id === id) ?? fail("not_found", "no such sheet");
  }

  // Calls ---------------------------------------------------------------

  /** @internal Runs one call for a connection; returns the result or throws an RpcError. */
  handle(conn: Connection, method: string, params: unknown): { result: unknown; after?: () => void } {
    this.calls.push({ method, params });
    const p = params as Record<string, unknown>;
    const user = conn.user;
    if (method === "session.hello") {
      const { client_id, name } = p as Methods["session.hello"]["params"];
      const trimmed = String(name).trim();
      if (!/^[A-Za-z0-9_-]{16,64}$/.test(client_id) || trimmed.length < 1 || trimmed.length > 40) {
        fail("invalid_op", "bad name", "bad_name");
      }
      let u = this.userIds.get(client_id);
      if (!u) {
        u = { id: `u_${this.userIds.size.toString(16).padStart(4, "0")}`, name: trimmed, color: PALETTE[this.userIds.size % PALETTE.length]!, kind: "person" };
        this.userIds.set(client_id, u);
      }
      u.name = trimmed;
      conn.user = u;
      if (conn.presence) conn.presence.user = u;
      if (conn.workbook) this.broadcastUsers(conn.workbook);
      return { result: { user: u, server: { version: "fake" } } };
    }
    if (!user) fail("unauthorized", "say hello first");

    switch (method as MethodName) {
      case "session.join": {
        const wb = this.workbook((p as Methods["session.join"]["params"]).workbook);
        this.leave(conn);
        conn.workbook = wb.id;
        conn.presence = { user, sheet: null, selection: null, active: null, editing: false };
        return { result: { info: this.info(wb), users: this.presences(wb.id) }, after: () => this.broadcastUsers(wb.id, conn) };
      }
      case "session.leave":
        this.leave(conn);
        return { result: {} };
      case "session.presence": {
        if (!conn.workbook || !conn.presence) fail("not_joined", "join a workbook first");
        const q = p as Methods["session.presence"]["params"];
        conn.presence = { ...conn.presence, sheet: q.sheet, selection: q.selection, active: q.active, editing: q.editing };
        const presence = conn.presence;
        const wbId = conn.workbook;
        return { result: {}, after: () => this.broadcast(wbId, { method: "presence.changed", params: { workbook: wbId, presence } }, conn) };
      }
      case "workbook.list":
        return {
          result: { workbooks: [...this.workbooks.values()].sort((a, b) => b.updatedAt - a.updatedAt).map((w) => this.summary(w)) },
        };
      case "workbook.create": {
        const wb = this.createWorkbook(((p as Methods["workbook.create"]["params"]).title ?? "Untitled").slice(0, 200));
        return { result: { workbook: this.summary(wb) } };
      }
      case "workbook.rename": {
        const q = p as Methods["workbook.rename"]["params"];
        const wb = this.workbook(q.workbook);
        wb.title = q.title;
        wb.updatedAt = this.options.now();
        return { result: {}, after: () => this.broadcast(wb.id, { method: "workbook.renamed", params: { workbook: wb.id, title: q.title } }) };
      }
      case "workbook.info": {
        const q = p as Methods["workbook.info"]["params"];
        const wb = this.workbook(q.workbook);
        if (q.version) {
          const v = wb.versions.find((x) => x.info.id === q.version) ?? fail("not_found", "no such version");
          return { result: { info: { ...this.info(wb, v.snapshot.sheets), seq: v.info.seq } } };
        }
        return { result: { info: this.info(wb) } };
      }
      case "sheet.cells": {
        const q = p as Methods["sheet.cells"]["params"];
        const wb = this.workbook(q.workbook);
        const snap = q.version ? (wb.versions.find((x) => x.info.id === q.version) ?? fail("not_found", "no such version")) : null;
        const s = (snap ? snap.snapshot.sheets : wb.sheets).find((x) => x.id === q.sheet) ?? fail("not_found", "no such sheet");
        const r = q.range;
        if (r.r0 < 0 || r.c0 < 0 || r.r1 < r.r0 || r.c1 < r.c0 || r.r1 >= MAX_ROWS || r.c1 >= MAX_COLS) fail("invalid_op", "bad range", "out_of_range");
        return { result: { seq: snap ? snap.info.seq : wb.seq, ...this.readRange(wb, s, r) } };
      }
      case "op.apply": {
        const q = p as Methods["op.apply"]["params"];
        return this.applyOp(conn, user, q.workbook, q.op_id, q.op);
      }
      case "op.undo":
      case "op.redo": {
        const q = p as Methods["op.undo"]["params"];
        return this.applyUndo(conn, user, q.workbook, q.op_id, method === "op.undo");
      }
      case "version.list": {
        const wb = this.workbook((p as Methods["version.list"]["params"]).workbook);
        return { result: { versions: wb.versions.map((v) => v.info).reverse() } };
      }
      case "version.create": {
        const q = p as Methods["version.create"]["params"];
        const wb = this.workbook(q.workbook);
        const v = this.saveVersion(wb, q.name, "named", user);
        return { result: { version: v }, after: () => this.broadcast(wb.id, { method: "versions.changed", params: { workbook: wb.id } }) };
      }
      case "version.restore": {
        const q = p as Methods["version.restore"]["params"];
        const wb = this.workbook(q.workbook);
        const v = wb.versions.find((x) => x.info.id === q.version) ?? fail("not_found", "no such version");
        this.saveVersion(wb, "", "before_restore", user);
        const copy = { sheets: v.snapshot.sheets.map(cloneSheet), nextSheetId: v.snapshot.nextSheetId };
        wb.sheets = copy.sheets;
        wb.nextSheetId = Math.max(wb.nextSheetId, copy.nextSheetId);
        wb.stacks.clear();
        wb.seq += 1;
        wb.updatedAt = this.options.now();
        wb.log.push({ seq: wb.seq, at: wb.updatedAt, by: user, type: "restore", sheet_name: null, range: null, cells: 0, detail: v.info.name || null });
        const seq = wb.seq;
        return {
          result: { seq },
          after: () => {
            this.broadcast(wb.id, { method: "workbook.reset", params: { workbook: wb.id, seq, by: this.roomUser(wb.id, user), info: this.info(wb) } });
            this.broadcast(wb.id, { method: "versions.changed", params: { workbook: wb.id } });
          },
        };
      }
      case "history.list": {
        const q = p as Methods["history.list"]["params"];
        const wb = this.workbook(q.workbook);
        const limit = Math.min(200, q.limit ?? 50);
        const all = wb.log.filter((e) => q.before_seq === undefined || e.seq < q.before_seq).reverse();
        return { result: { entries: all.slice(0, limit), more: all.length > limit } };
      }
      case "token.list":
        return { result: { tokens: [...this.workbook((p as Methods["token.list"]["params"]).workbook).tokens].reverse() } };
      case "token.create": {
        const q = p as Methods["token.create"]["params"];
        const wb = this.workbook(q.workbook);
        const name = q.name.trim();
        if (name.length < 1 || name.length > 40) fail("invalid_op", "bad name", "bad_name");
        const token: TokenInfo = { id: `t_${wb.tokens.length + 1}`, name, scope: q.scope, created_at: this.options.now(), last_used_at: null, calls: 0, revoked: false };
        wb.tokens.push(token);
        const bytes = new Uint8Array(32);
        crypto.getRandomValues(bytes);
        const secret = `ast_${btoa(String.fromCharCode(...bytes)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "")}`;
        return { result: { token, secret } };
      }
      case "token.revoke": {
        const q = p as Methods["token.revoke"]["params"];
        const t = this.workbook(q.workbook).tokens.find((x) => x.id === q.token) ?? fail("not_found", "no such token");
        t.revoked = true;
        return { result: {} };
      }
      default:
        throw new RpcError({ code: -32601, message: "method not found" });
    }
  }

  private presences(wbId: string): Presence[] {
    return [...this.connections.values()]
      .filter((c) => c.workbook === wbId && c.presence)
      .map((c) => ({ ...c.presence!, user: this.roomUser(wbId, c.presence!.user) }));
  }

  /**
   * Inside one workbook everyone present has a different colour, and it can
   * differ from the one `session.hello` answered. The first to join keeps
   * theirs; a later one that clashes gets the first palette colour still free.
   */
  private roomUser(wbId: string, user: User): User {
    const taken = new Set<string>();
    const present = [...this.connections.values()].filter((c) => c.workbook === wbId && c.presence).sort((a, b) => a.id - b.id);
    for (const c of present) {
      const u = c.presence!.user;
      let color = u.color;
      if (taken.has(color)) color = PALETTE.find((x) => !taken.has(x)) ?? color;
      taken.add(color);
      if (u.id === user.id) return color === user.color ? user : { ...user, color };
    }
    return user;
  }

  /** For tests: give a person's hello colour, so two people can clash. */
  setBaseColor(name: string, color: string): void {
    for (const u of this.userIds.values()) if (u.name === name) u.color = color;
  }

  private leave(conn: Connection): void {
    const wb = conn.workbook;
    conn.workbook = null;
    conn.presence = null;
    if (wb) this.broadcastUsers(wb);
  }

  private broadcastUsers(wbId: string, except?: Connection): void {
    this.broadcast(wbId, { method: "users.changed", params: { workbook: wbId, users: this.presences(wbId) } }, except);
  }

  /** Send a notification to everyone who joined the workbook (except one connection). Also used by tests to inject their own. */
  broadcast(wbId: string, n: Notification, except?: Connection): void {
    for (const c of this.connections.values()) {
      if (c.workbook === wbId && c !== except) c.transport.deliverNotification(n);
    }
  }

  private saveVersion(wb: FakeWorkbook, name: string, kind: Version["kind"], by: User): Version {
    const info: Version = {
      id: `v_${wb.nextVersion++}`, seq: wb.seq, name, kind, created_at: this.options.now(),
      by: kind === "auto" ? null : { name: by.name, kind: by.kind }, size: 8000 + wb.sheets.reduce((n, s) => n + s.cells.size * 12, 0),
    };
    wb.versions.push({ info, snapshot: { sheets: wb.sheets.map(cloneSheet), nextSheetId: wb.nextSheetId } });
    return info;
  }

  // Changes -------------------------------------------------------------

  /**
   * Apply a change as someone who is not a connection: an AI token in the
   * simulated page, or a test that needs a second author. Notifies everyone.
   */
  applyAs(wbId: string, by: User, op: Op, opId = `op_${Math.random().toString(36).slice(2, 12)}_sim`): number {
    const out = this.applyOp(null, by, wbId, opId, op);
    out.after?.();
    return (out.result as { seq: number }).seq;
  }

  private applyOp(conn: Connection | null, user: User, wbId: string, opId: string, op: Op): { result: { seq: number }; after?: () => void } {
    const wb = this.workbook(wbId);
    if (conn && conn.workbook !== wbId) fail("not_joined", "join a workbook first");
    const done = wb.opResults.get(opId);
    if (done !== undefined) return { result: { seq: done } };
    const { patch, applied, entry, log } = this.mutate(wb, user, op);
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
    const note: Notification = { method: "op.applied", params: { workbook: wb.id, seq, op_id: opId, by: this.roomUser(wb.id, user), op: applied, patch } };
    // The caller gets the notification too, before or after its own answer
    // (see `notifyBeforeReply`): the client has to cope with both.
    return { result: { seq }, after: () => this.broadcast(wb.id, note) };
  }

  private stack(wb: FakeWorkbook, userId: string): Stack {
    let s = wb.stacks.get(userId);
    if (!s) wb.stacks.set(userId, (s = { undo: [], redo: [] }));
    return s;
  }

  private killUndo(wb: FakeWorkbook, sheet: number): void {
    for (const st of wb.stacks.values()) {
      for (const list of [st.undo, st.redo]) {
        for (let i = 0; i < list.length; i++) if (list[i]!.sheet === sheet || sheet === -1) list[i] = { kind: "dead", seq: list[i]!.seq, sheet: list[i]!.sheet };
      }
    }
  }

  private applyUndo(conn: Connection, user: User, wbId: string, opId: string, undo: boolean): { result: { seq: number }; after?: () => void } {
    const wb = this.workbook(wbId);
    if (conn.workbook !== wbId) fail("not_joined", "join a workbook first");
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
    const note: Notification = { method: "op.applied", params: { workbook: wb.id, seq, op_id: opId, by: this.roomUser(wb.id, user), op: applied, patch } };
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

  private mutate(wb: FakeWorkbook, user: User, op: Op): {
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
    this.saveVersion(this.workbook(wbId), name, "named", by);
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
  state: ConnectionState = "connecting";
  private notifications = new Emitter<Notification>();
  private states = new Emitter<ConnectionState>();
  private conn: Connection | null = null;
  private waiting = new Set<(e: Error) => void>();
  private chain = 0; // bumps on every drop so late deliveries from an old life are ignored
  /** Automatic reconnection after a drop (the developer page sets it); null leaves it to the caller. */
  autoReconnectMs: number | null = null;
  private timer: ReturnType<typeof setTimeout> | null = null;

  constructor(private readonly server: FakeServer) {
    this.open();
  }

  private open(): void {
    this.setState("connecting");
    this.conn = this.server.register(this);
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

  private later(fn: () => void): void {
    const life = this.chain;
    const run = () => {
      if (life === this.chain) fn();
    };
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
      });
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
