// The state the interface reads: the confirmed workbook (DocData), the edits
// that were made here and not yet confirmed (laid over the cells), who else
// is in the workbook, and the person's own view (sheet, selection, edit box).
// No React and no DOM in here; Session fills it from the network and the
// components read it through `useSelector`.

import type { CellView, Op, Presence, Range, Role, SheetMeta, Style, User, WorkbookInfo } from "../protocol";
import { MAX_COLS, MAX_ROWS } from "../protocol";
import { normalizeRange, rangeContains } from "./a1";
import { MergeIndex } from "../grid/geometry";
import { DocData, cellKey } from "./data";
import { EMPTY_STYLE, applyStylePatch, guessView } from "./style";

export type Cell = { r: number; c: number };

export type PendingOp = {
  opId: string;
  kind: "op" | "undo" | "redo";
  op?: Op;
  baseSeq: number;
  /** queued: not sent (offline or joining); sent: waiting for the answer; acked: answered, waiting for `op.applied`. */
  state: "queued" | "sent" | "acked";
  ackSeq?: number;
  /** For set_cells: the typed text by cell, for the overlay. */
  inputs?: Map<number, string>;
};

export type EditState = {
  sheet: number;
  r: number;
  c: number;
  text: string;
  /** Where the caret is: the cell itself or the formula bar / phone edit bar. */
  origin: "cell" | "bar";
  /** "enter": started by typing, so the arrow keys finish the edit; "edit": started by F2 or a double click, so they move the caret. */
  mode: "enter" | "edit";
};

export type Flash = { sheet: number; r: number; c: number; color: string; name: string | null; at: number };

export type Connection = "connecting" | "online" | "offline";
/** `removed`: the owner took this person's access away while the workbook was open. */
export type LoadState = "loading" | "ready" | "not_found" | "failed" | "removed";

/** What the painter and the toolbar get for one cell: the confirmed cell with pending edits laid over it. */
export type Resolved = { view: CellView | undefined; style: Style; pending: boolean };

export const FLASH_MS = 1100;
const MARGIN_ROWS = 100;
const MARGIN_COLS = 26;

type Listener = () => void;

export class DocStore {
  live: DocData | null = null;
  preview: DocData | null = null;
  previewVersion: { id: string; name: string; at: number; by: string | null } | null = null;
  title = "";
  connection: Connection = "connecting";
  loadState: LoadState = "loading";
  me: User | null = null;
  /** What this person may do here, as the server last said (`session.join`, `access.changed`). */
  role: Role | null = null;
  users: Presence[] = [];
  /** When each other person last moved their selection or started to edit; their name tag shows for a few seconds after. */
  activity = new Map<string, number>();
  /** The cell the pointer is over (mouse only); it shows the name tag of whoever is there. */
  hoverCell: Cell | null = null;
  pending: PendingOp[] = [];
  /** Counts the changes to `pending`, for caches that depend on it. */
  pendingVersion = 0;
  versionsTick = 0;

  // The person's own view.
  activeSheet = 0;
  active: Cell = { r: 0, c: 0 };
  focus: Cell = { r: 0, c: 0 };
  range: Range = { r0: 0, c0: 0, r1: 0, c1: 0 };
  edit: EditState | null = null;
  flashes: Flash[] = [];
  /** The guide line shown while a header edge is dragged. */
  resizeGuide: { axis: "row" | "col"; index: number; size: number } | null = null;

  undoCount = 0;
  redoCount = 0;
  /** The server said there is nothing to undo; stays true until this person makes a change. */
  undoEmpty = false;

  private extents = new Map<number, { rows: number; cols: number }>();
  private metaCache = new Map<number, { info: WorkbookInfo; pv: number; meta: SheetMeta }>();
  private listeners = new Set<Listener>();
  private version = 0;
  private scratch: Resolved = { view: undefined, style: EMPTY_STYLE, pending: false };

  // Subscription ----------------------------------------------------------

  subscribe = (l: Listener): (() => void) => {
    this.listeners.add(l);
    return () => {
      this.listeners.delete(l);
    };
  };

  getVersion = (): number => this.version;

  notify(): void {
    this.version += 1;
    for (const l of [...this.listeners]) l();
  }

  // The data the grid shows --------------------------------------------------

  /** The preview of a saved version while one is open, else the live workbook. */
  get data(): DocData | null {
    return this.preview ?? this.live;
  }

  /** The role `view`: nothing that changes the workbook is offered, and the session sends no change. */
  get viewOnly(): boolean {
    return this.role === "view";
  }

  /** The person may change the workbook (role `edit` or `owner`), whether or not a saved version is on show. */
  get canEdit(): boolean {
    return this.loadState === "ready" && (this.role === "edit" || this.role === "owner");
  }

  /** Nothing can be changed right now: a saved version is on show, the workbook is not loaded, or the role is `view`. */
  get readOnly(): boolean {
    return this.preview !== null || !this.canEdit;
  }

  sheetList(): SheetMeta[] {
    const data = this.data;
    if (!data) return [];
    return data.info.sheets.map((s) => this.sheetMeta(s.id)!);
  }

  /** A sheet's meta with this person's pending resizes applied. */
  sheetMeta(sheetId: number): SheetMeta | undefined {
    const data = this.data;
    const base = data?.meta(sheetId);
    if (!data || !base) return undefined;
    if (this.preview) return base;
    const cached = this.metaCache.get(sheetId);
    if (cached && cached.info === data.info && cached.pv === this.pendingVersion) return cached.meta;
    let meta = base;
    for (const p of this.pending) {
      const op = p.op;
      if (op?.type !== "resize" || op.sheet !== sheetId) continue;
      const key = op.axis === "row" ? "row_heights" : "col_widths";
      const sizes = new Map(meta[key]);
      const def = op.axis === "row" ? meta.default_row_height : meta.default_col_width;
      for (let i = 0; i < op.count; i++) {
        if (op.size === def) sizes.delete(op.index + i);
        else sizes.set(op.index + i, op.size);
      }
      meta = { ...meta, [key]: [...sizes].sort((a, b) => a[0] - b[0]) };
    }
    this.metaCache.set(sheetId, { info: data.info, pv: this.pendingVersion, meta });
    return meta;
  }

  currentMeta(): SheetMeta | undefined {
    return this.sheetMeta(this.activeSheet);
  }

  private mergeCache: { merges: SheetMeta["merges"]; index: MergeIndex } | null = null;

  /** The merged blocks of the sheet being shown, indexed for lookups. */
  mergeIndex(): MergeIndex {
    const merges = this.currentMeta()?.merges ?? [];
    if (!this.mergeCache || this.mergeCache.merges !== merges) this.mergeCache = { merges, index: new MergeIndex(merges) };
    return this.mergeCache.index;
  }

  /** The cell with pending edits laid over it. The returned object is reused by the next call. */
  resolve(sheetId: number, r: number, c: number): Resolved {
    const data = this.data;
    const out = this.scratch;
    let view = data?.cell(sheetId, r, c);
    let style: Style = (view && data?.style(view.s)) || EMPTY_STYLE;
    let pending = false;
    if (!this.preview && this.pending.length > 0) {
      for (const p of this.pending) {
        const op = p.op;
        if (!op || (op.type !== "set_cells" && op.type !== "clear" && op.type !== "format")) continue;
        if (op.sheet !== sheetId) continue;
        if (op.type === "set_cells") {
          const input = p.inputs?.get(cellKey(r, c));
          if (input !== undefined) {
            view = guessView(r, c, input, view?.s);
            pending = true;
          }
        } else if (rangeContains(op.range, r, c)) {
          if (op.type === "clear") {
            if (op.what !== "formats") view = view?.s !== undefined ? { r, c, s: view.s } : undefined;
            if (op.what !== "contents") {
              if (view) view = { ...view, s: undefined };
              style = EMPTY_STYLE;
            }
          } else {
            style = applyStylePatch(style, op.style);
          }
          pending = true;
        }
      }
    }
    out.view = view;
    out.style = style;
    out.pending = pending;
    return out;
  }

  // Extent: how far the scrollable area goes ----------------------------------

  extentOf(sheetId: number): { rows: number; cols: number } {
    const meta = this.sheetMeta(sheetId);
    const stored = this.extents.get(sheetId);
    const rows = Math.max(stored?.rows ?? 0, (meta?.rows ?? 0) + MARGIN_ROWS, MARGIN_ROWS);
    const cols = Math.max(stored?.cols ?? 0, (meta?.cols ?? 0) + MARGIN_COLS, MARGIN_COLS);
    return { rows: Math.min(rows, MAX_ROWS), cols: Math.min(cols, MAX_COLS) };
  }

  /** Make the sheet's extent at least this big (it never shrinks); true when it grew. */
  growExtent(sheetId: number, rows: number, cols: number): boolean {
    const cur = this.extentOf(sheetId);
    const next = { rows: Math.min(MAX_ROWS, Math.max(cur.rows, rows)), cols: Math.min(MAX_COLS, Math.max(cur.cols, cols)) };
    if (next.rows === cur.rows && next.cols === cur.cols) return false;
    this.extents.set(sheetId, next);
    return true;
  }

  // Selection -------------------------------------------------------------------

  /** Select with `active` as the cell that receives typing and `focus` as the moving corner. */
  /**
   * The column where the current run of Tabs began (null when no run is going).
   * Any other move ends the run; `advance` sets it again after its own move.
   */
  tabRun: number | null = null;

  select(active: Cell, focus: Cell = active, range?: Range): void {
    this.tabRun = null;
    this.active = active;
    this.focus = focus;
    this.range = range ?? normalizeRange(active, focus);
    this.notify();
  }

  /** The sheet can only be switched with `setActiveSheet`, which also resets the selection. */
  setActiveSheet(id: number): void {
    if (this.activeSheet === id) return;
    this.activeSheet = id;
    this.tabRun = null;
    this.edit = null;
    this.active = { r: 0, c: 0 };
    this.focus = { r: 0, c: 0 };
    this.range = { r0: 0, c0: 0, r1: 0, c1: 0 };
    this.notify();
  }

  /** After the sheet list changed: stay on a sheet that still exists. */
  ensureSheet(): void {
    const sheets = this.data?.info.sheets ?? [];
    if (sheets.length === 0) return;
    if (!sheets.some((s) => s.id === this.activeSheet)) {
      this.activeSheet = sheets[0]!.id;
      this.edit = null;
      this.active = { r: 0, c: 0 };
      this.focus = { r: 0, c: 0 };
      this.range = { r0: 0, c0: 0, r1: 0, c1: 0 };
    }
  }

  // Editing ------------------------------------------------------------------------

  beginEdit(text: string, origin: EditState["origin"], mode: EditState["mode"] = "edit"): void {
    if (this.readOnly) return;
    this.edit = { sheet: this.activeSheet, r: this.active.r, c: this.active.c, text, origin, mode };
    this.notify();
  }

  setEditText(text: string): void {
    if (!this.edit || this.edit.text === text) return;
    this.edit = { ...this.edit, text };
    this.notify();
  }

  setEditOrigin(origin: EditState["origin"]): void {
    if (!this.edit || this.edit.origin === origin) return;
    this.edit = { ...this.edit, origin };
    this.notify();
  }

  endEdit(): void {
    if (!this.edit) return;
    this.edit = null;
    this.notify();
  }

  /** What the edit box starts with for the active cell: the full text of a formula or number, else what it shows. */
  editTextAt(r: number, c: number): string {
    const cell = this.resolve(this.activeSheet, r, c).view;
    return cell ? (cell.i ?? cell.t ?? "") : "";
  }

  // Flashes --------------------------------------------------------------------------

  addFlashes(sheet: number, cells: { r: number; c: number }[], by: User, now: number): void {
    const limit = 400;
    const list = cells.length > limit ? cells.slice(0, limit) : cells;
    const first = list[0];
    list.forEach((cell, i) => {
      this.flashes.push({ sheet, r: cell.r, c: cell.c, color: by.color, name: by.kind === "ai" && i === 0 ? by.name : null, at: now });
    });
    if (first) this.pruneFlashes(now);
    this.notify();
  }

  pruneFlashes(now: number): boolean {
    const before = this.flashes.length;
    this.flashes = this.flashes.filter((f) => now - f.at < FLASH_MS * (f.name ? 2.5 : 1));
    return this.flashes.length !== before;
  }

  // Pending edits -----------------------------------------------------------------------

  addPending(p: PendingOp): void {
    this.pending.push(p);
    this.pendingVersion += 1;
  }

  removePending(opId: string): PendingOp | undefined {
    const i = this.pending.findIndex((p) => p.opId === opId);
    if (i < 0) return undefined;
    const [p] = this.pending.splice(i, 1);
    this.pendingVersion += 1;
    return p;
  }

  // Undo ----------------------------------------------------------------------------------

  get canUndo(): boolean {
    return !this.readOnly && (this.undoCount > 0 || !this.undoEmpty);
  }

  get canRedo(): boolean {
    return !this.readOnly && this.redoCount > 0;
  }

  // People ------------------------------------------------------------------------------------

  /** Everyone else's presence on the sheet being shown. */
  othersOnSheet(): Presence[] {
    // A saved version shows the past: nobody's cursor belongs on it.
    if (this.preview) return [];
    return this.users.filter((u) => u.user.id !== this.me?.id && u.sheet === this.activeSheet && u.selection);
  }

  /**
   * Colours belong to the room: take ours (and anyone's) from what the room
   * says, never from `session.hello`, which cannot know who else is here.
   */
  adoptColor(u: User): void {
    if (this.me && u.id === this.me.id && u.color !== this.me.color) this.me = { ...this.me, color: u.color };
  }

  adoptColors(users: { user: User }[]): void {
    for (const p of users) this.adoptColor(p.user);
  }

  /** Replace the whole list (join, `users.changed`), noting who moved or began editing. */
  setUsers(users: Presence[], now = Date.now()): void {
    for (const u of users) this.noteActivity(this.users.find((o) => o.user.id === u.user.id), u, now);
    this.users = users;
    this.adoptColors(users);
  }

  /** A change by someone counts as activity: their tag shows where they wrote. */
  bump(userId: string, now = Date.now()): void {
    this.activity.set(userId, now);
  }

  private noteActivity(before: Presence | undefined, after: Presence, now: number): void {
    const same =
      before !== undefined &&
      before.sheet === after.sheet &&
      before.editing === after.editing &&
      before.active?.r === after.active?.r &&
      before.active?.c === after.active?.c &&
      before.selection?.r1 === after.selection?.r1 &&
      before.selection?.c1 === after.selection?.c1;
    if (!same) this.activity.set(after.user.id, now);
  }

  setPresence(p: Presence, now = Date.now()): void {
    this.noteActivity(this.users.find((o) => o.user.id === p.user.id), p, now);
    this.adoptColor(p.user);
    const i = this.users.findIndex((u) => u.user.id === p.user.id);
    if (i >= 0) this.users = this.users.map((u, j) => (j === i ? p : u));
    else this.users = [...this.users, p];
  }
}
