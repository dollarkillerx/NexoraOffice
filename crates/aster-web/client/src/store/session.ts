// The rules of section 6 of protocol.md, in one place: join a doc, show
// local edits at once and confirm or roll them back, apply what other people
// do in `seq` order, notice a gap and join again, and after a lost connection
// send what was not answered again with the same `op_id`. It fills a DocStore
// and knows nothing of React or the DOM.

import type { CellView, Notification, Notifications, Op, Presence, Range, Role, StylePatch, Version } from "../protocol";
import { MAX_COLS, MAX_ROWS, isSheetPresence } from "../protocol";
import { OfflineError, RpcError } from "../net/transport";
import type { Client, ClientStatus } from "../net/client";
import { newOpId } from "../net/ids";
import { BLOCK_COLS, BLOCK_ROWS, DocData, blockKey, blockRange, blocksOf, cellKey } from "./data";
import { DocStore, type PendingOp } from "./doc";
import { cellName, rangeCells } from "./a1";
import { SessionBase } from "./sessionBase";

type BlockJob = { data: DocData; sheet: number; br: number; bc: number };

const MAX_PARALLEL_READS = 3;
/** A read that came back older than a patch we already applied is asked again this many times at most. */
const MAX_STALE_RETRIES = 2;

export class Session extends SessionBase<DocStore> {
  readonly kind = "sheet" as const;
  private state: "idle" | "joining" | "joined" = "idle";
  private joinEpoch = 0;
  private buffer: Notification[] = [];
  private unsubscribers: (() => void)[] = [];
  private queue: BlockJob[] = [];
  private inflight = 0;
  private wanted: { sheet: number; ranges: Range[] } | null = null;
  private presenceTimer: ReturnType<typeof setTimeout> | null = null;
  private disposed = false;

  constructor(
    client: Client,
    store: DocStore,
    docId: string,
    private readonly now: () => number = () => Date.now(),
  ) {
    super(client, store, docId);
  }

  start(): void {
    this.unsubscribers = [
      this.client.onStatus((s) => this.onStatus(s)),
      this.client.onNotification((n) => this.onNotification(n)),
    ];
    this.onStatus(this.client.status);
  }

  dispose(): void {
    this.disposed = true;
    for (const u of this.unsubscribers) u();
    this.unsubscribers = [];
    if (this.presenceTimer) clearTimeout(this.presenceTimer);
    if (this.state === "joined") void this.client.request("session.leave", {}).catch(() => {});
    this.state = "idle";
  }

  // Connection --------------------------------------------------------------------

  private onStatus(status: ClientStatus): void {
    if (this.disposed) return;
    if (status === "ready") {
      void this.join();
    } else {
      this.state = "idle";
      this.joinEpoch += 1;
      this.store.connection = status === "connecting" && this.store.loadState === "loading" ? "connecting" : "offline";
      // What was asked and not answered will be asked again after the next join.
      this.store.notify();
    }
  }

  private async join(): Promise<void> {
    const epoch = ++this.joinEpoch;
    const store = this.store;
    this.state = "joining";
    this.buffer = [];
    let res;
    try {
      res = await this.client.request("session.join", { doc: this.docId });
    } catch (e) {
      if (epoch !== this.joinEpoch || this.disposed) return;
      this.state = "idle";
      if (e instanceof OfflineError) return; // the next "ready" joins again
      if (e instanceof RpcError && e.kind === "not_found") store.loadState = "not_found";
      else if (store.loadState === "loading") store.loadState = "failed";
      this.report(e);
      store.notify();
      return;
    }
    if (epoch !== this.joinEpoch || this.disposed) return;

    const info = res.info;
    if (!info) {
      // A document of another kind: the page that opened this session asked `doc.get` first, so this is a server that changed its mind.
      this.state = "idle";
      store.loadState = "failed";
      this.report(new RpcError({ code: -32005, message: "not a sheet", data: { code: "invalid_op", reason: "wrong_kind" } }));
      store.notify();
      return;
    }
    store.me = this.client.user;
    store.role = res.role;
    if (store.live) {
      store.live.setInfo(info);
      store.live.invalidate();
    } else {
      store.live = new DocData(info);
    }
    store.title = info.title;
    store.setUsers(res.users);
    store.loadState = "ready";
    store.connection = "online";
    if (store.activeSheet === 0 && info.sheets[0]) store.activeSheet = info.sheets[0].id;
    store.ensureSheet();
    this.state = "joined";
    this.prune();
    store.notify();

    const buffered = this.buffer;
    this.buffer = [];
    for (const n of buffered) this.handle(n);
    if (epoch !== this.joinEpoch) return; // a gap in the buffered ones started another join

    this.reportPresenceNow();
    await Promise.all(store.pending.filter((p) => p.state !== "acked").map((p) => this.send(p)));
    if (epoch !== this.joinEpoch) return;
    this.reensure();
  }

  // Notifications ---------------------------------------------------------------------

  private onNotification(n: Notification): void {
    if (this.disposed || n.params.doc !== this.docId) return;
    if (this.state === "joining") this.buffer.push(n);
    else if (this.state === "joined") this.handle(n);
  }

  private handle(n: Notification): void {
    const store = this.store;
    switch (n.method) {
      case "op.applied":
        this.onApplied(n.params);
        break;
      case "cells.updated":
        // The recalculated results of a change we already have; they do not move `seq`.
        if (store.live) store.live.applyPatch(n.params.patch);
        store.notify();
        break;
      case "presence.changed":
        store.setPresence(n.params.presence);
        store.notify();
        break;
      case "users.changed":
        store.setUsers(n.params.users);
        store.notify();
        break;
      case "doc.renamed":
        store.title = n.params.title;
        store.live?.setTitle(n.params.title);
        store.notify();
        break;
      case "doc.reset":
        this.onReset(n.params);
        break;
      case "versions.changed":
        store.versionsTick += 1;
        store.notify();
        break;
      case "access.changed":
        this.onAccess(n.params.role);
        break;
    }
  }

  /**
   * The person's role changed. A new role takes effect at once. With `view`,
   * whatever they had not yet got confirmed is dropped, the way an error
   * answer drops it. With `null` they are out of the doc.
   */
  private onAccess(role: Role | null): void {
    const store = this.store;
    if (role === null) {
      store.role = null;
      store.loadState = "removed";
      store.edit = null;
      this.state = "idle";
      this.joinEpoch += 1;
      store.notify();
      this.events.emit({ type: "removed" });
      return;
    }
    if (role === store.role) return;
    store.role = role;
    if (role === "view") {
      for (const p of [...store.pending]) store.removePending(p.opId);
      store.edit = null;
      store.undoCount = 0;
      store.redoCount = 0;
    }
    store.notify();
    this.events.emit({ type: "role", role });
  }

  private onApplied(p: Notifications["op.applied"]): void {
    const store = this.store;
    const live = store.live;
    if (!live) return;
    const mine = store.removePending(p.op_id);
    if (p.seq <= live.seq) {
      // Already included in what the join answered.
      if (mine) store.notify();
      return;
    }
    if (p.seq > live.seq + 1) {
      // Something was missed: start again from a fresh join.
      if (mine) store.addPending(mine);
      void this.join();
      return;
    }
    if (!p.patch || !("cells" in p.patch)) {
      // A sheet's change always comes with its patch: this one is not for us.
      if (mine) store.notify();
      return;
    }
    store.adoptColor(p.by);
    live.setSeq(p.seq);
    const patch = p.patch;
    const effect = live.applyPatch(patch);
    const own = p.by.id === store.me?.id;
    if (own) this.countUndo(p.op.type);
    if (!own) {
      store.bump(p.by.id, this.now());
      const t = this.now();
      for (const group of patch.cells) {
        store.addFlashes(group.sheet, group.cells.map((c) => ({ r: c.r, c: c.c })), p.by, t);
      }
    }
    if (mine && p.op.type === "add_sheet" && patch.sheets) {
      const last = patch.sheets[patch.sheets.length - 1];
      if (last) store.setActiveSheet(last.id);
    }
    store.ensureSheet();
    this.prune();
    store.notify();
    if (effect.reload.length > 0) this.reensure();
  }

  private onReset(p: Notifications["doc.reset"]): void {
    const store = this.store;
    if (!p.info) return;
    store.live?.reset(p.info);
    store.live?.setSeq(p.seq);
    store.title = p.info.title;
    store.undoCount = 0;
    store.redoCount = 0;
    store.undoEmpty = false;
    this.queue = [];
    store.ensureSheet();
    store.notify();
    this.reensure();
  }

  private countUndo(type: string): void {
    const s = this.store;
    if (type === "undo") {
      s.undoCount = Math.max(0, s.undoCount - 1);
      s.redoCount += 1;
    } else if (type === "redo") {
      s.redoCount = Math.max(0, s.redoCount - 1);
      s.undoCount += 1;
    } else {
      s.undoCount += 1;
      s.redoCount = 0;
      s.undoEmpty = false;
    }
  }

  /** Answered changes whose notification has already been applied are done. */
  private prune(): void {
    const live = this.store.live;
    if (!live) return;
    for (const p of [...this.store.pending]) {
      if (p.state === "acked" && p.ackSeq !== undefined && p.ackSeq <= live.seq) this.store.removePending(p.opId);
    }
  }

  // Making changes -----------------------------------------------------------------------

  /** Apply a change: it shows at once as pending and is confirmed or rolled back later. Returns its op id. */
  apply(op: Op): string | null {
    const store = this.store;
    if (store.readOnly || !store.live) return null;
    const p: PendingOp = { opId: newOpId(), kind: "op", op, baseSeq: store.live.seq, state: "queued" };
    if (op.type === "set_cells") {
      p.inputs = new Map(op.cells.map((c) => [cellKey(c.r, c.c), c.input]));
    }
    store.addPending(p);
    store.notify();
    void this.send(p);
    return p.opId;
  }

  undo(): void {
    this.sendHistory("undo");
  }

  redo(): void {
    this.sendHistory("redo");
  }

  private sendHistory(kind: "undo" | "redo"): void {
    const store = this.store;
    if (store.readOnly || !store.live) return;
    const p: PendingOp = { opId: newOpId(), kind, baseSeq: store.live.seq, state: "queued" };
    store.addPending(p);
    store.notify();
    void this.send(p);
  }

  /** Send one pending change (again, after a reconnect, with the same op id). */
  private async send(p: PendingOp): Promise<void> {
    if (this.state !== "joined") return;
    p.state = "sent";
    try {
      const res =
        p.kind === "op"
          ? await this.client.request("op.apply", { doc: this.docId, op_id: p.opId, base_seq: p.baseSeq, op: p.op! })
          : await this.client.request(p.kind === "undo" ? "op.undo" : "op.redo", { doc: this.docId, op_id: p.opId });
      this.onAck(p, res.seq);
    } catch (e) {
      this.onFail(p, e);
    }
  }

  private onAck(p: PendingOp, seq: number): void {
    const store = this.store;
    if (!store.pending.includes(p)) return; // its notification came first and finished it
    p.state = "acked";
    p.ackSeq = seq;
    this.prune();
    store.notify();
  }

  private onFail(p: PendingOp, e: unknown): void {
    const store = this.store;
    if (e instanceof OfflineError) {
      // It may or may not have arrived: keep it, and send it again after the next join.
      if (store.pending.includes(p)) p.state = "queued";
      return;
    }
    store.removePending(p.opId);
    if (e instanceof RpcError) {
      if (p.kind === "undo") {
        if (e.reason === "nothing_to_undo") store.undoEmpty = true;
        else if (e.kind === "conflict") store.undoCount = Math.max(0, store.undoCount - 1);
      } else if (p.kind === "redo") {
        if (e.reason === "nothing_to_redo") store.redoCount = 0;
        else if (e.kind === "conflict") store.redoCount = Math.max(0, store.redoCount - 1);
      }
    }
    this.report(e);
    store.notify();
  }

  // Convenient changes ---------------------------------------------------------------------

  setCells(cells: { r: number; c: number; input: string }[], sheet = this.store.activeSheet): void {
    if (cells.length > 0) this.apply({ type: "set_cells", sheet, cells });
  }

  format(range: Range, style: StylePatch, sheet = this.store.activeSheet): void {
    this.apply({ type: "format", sheet, range: this.clampToUsed(range, sheet), style });
  }

  clear(range: Range, what: "contents" | "formats" | "all", sheet = this.store.activeSheet): void {
    this.apply({ type: "clear", sheet, range: this.clampToUsed(range, sheet), what });
  }

  /**
   * A change reaches at most 50,000 cells, so a whole row or column is cut
   * down to the part of the sheet that is in use.
   */
  clampToUsed(range: Range, sheet: number): Range {
    const meta = this.store.sheetMeta(sheet);
    let { r0, c0, r1, c1 } = range;
    if (meta && rangeCells(range) > 50_000 / 2) {
      if (r1 - r0 + 1 > 5000) r1 = Math.min(r1, Math.max(r0, meta.rows - 1, 0));
      if (c1 - c0 + 1 > 500) c1 = Math.min(c1, Math.max(c0, meta.cols - 1, 0));
      r1 = Math.min(r1, MAX_ROWS - 1);
      c1 = Math.min(c1, MAX_COLS - 1);
    }
    return { r0, c0, r1, c1 };
  }

  // Reading cells -------------------------------------------------------------------------------

  /** Ask for the blocks that cover the ranges that are not loaded or on their way; drops requests for places no longer wanted. */
  ensure(sheet: number, ranges: Range | Range[]): void {
    const data = this.store.data;
    if (!data) return;
    const list = Array.isArray(ranges) ? ranges : [ranges];
    this.wanted = { sheet, ranges: list };
    const jobs: (BlockJob & { distance: number })[] = [];
    const seen = new Set<number>();
    list.forEach((range, n) => {
      const centre = { r: (range.r0 + range.r1) / 2 / BLOCK_ROWS, c: (range.c0 + range.c1) / 2 / BLOCK_COLS };
      for (const [br, bc] of blocksOf(range)) {
        const k = blockKey(br, bc);
        if (seen.has(k)) continue;
        const state = data.blockState(sheet, br, bc)?.state;
        if (state === "loading" || state === "loaded") continue;
        seen.add(k);
        // What is on screen first (the first range), the margins after.
        jobs.push({ data, sheet, br, bc, distance: Math.hypot(br - centre.r, bc - centre.c) + n * 1000 });
      }
    });
    jobs.sort((a, b) => a.distance - b.distance);
    this.queue = jobs;
    this.pump();
  }

  private reensure(): void {
    if (this.wanted) this.ensure(this.wanted.sheet, this.wanted.ranges);
  }

  private pump(): void {
    while (this.inflight < MAX_PARALLEL_READS && this.queue.length > 0 && this.state === "joined") {
      const job = this.queue.shift()!;
      if (!job.data.sheets.has(job.sheet)) continue;
      if (job.data !== this.store.data) continue;
      job.data.markLoading(job.sheet, job.br, job.bc);
      this.inflight += 1;
      void this.readBlock(job).finally(() => {
        this.inflight -= 1;
        this.pump();
      });
    }
  }

  private async readBlock({ data, sheet, br, bc }: BlockJob): Promise<void> {
    const generation = data.generation;
    const whole = blockRange(br, bc);
    whole.r1 = Math.min(whole.r1, MAX_ROWS - 1);
    whole.c1 = Math.min(whole.c1, MAX_COLS - 1);
    let range = whole;
    let retries = 0;
    for (;;) {
      let res;
      try {
        res = await this.client.request("sheet.cells", {
          doc: this.docId,
          sheet,
          range,
          ...(data.version ? { version: data.version } : {}),
        });
      } catch {
        if (data.generation === generation) data.unmarkLoading(sheet, br, bc);
        return;
      }
      if (data.generation !== generation) return; // a reset or reload made this answer old; the new read follows
      data.applyRange(sheet, res.range, res.cells, res.styles);
      if (res.range.r1 < range.r1) {
        range = { ...range, r0: res.range.r1 + 1 };
        continue;
      }
      if (!data.version && res.seq < data.seq && retries < MAX_STALE_RETRIES) {
        // A change arrived while this read was on its way: read once more.
        retries += 1;
        range = whole;
        continue;
      }
      break;
    }
    data.markLoaded(sheet, br, bc);
    this.store.notify();
  }

  // Presence ----------------------------------------------------------------------------------------

  /** Tell the others where the selection is (at most a few times a second). */
  reportPresence(): void {
    if (this.presenceTimer || this.state !== "joined") return;
    this.presenceTimer = setTimeout(() => {
      this.presenceTimer = null;
      this.reportPresenceNow();
    }, 120);
  }

  private reportPresenceNow(): void {
    const s = this.store;
    if (this.state !== "joined" || this.disposed) return;
    void this.client
      .request("session.presence", {
        sheet: s.activeSheet || null,
        selection: s.range,
        active: s.active,
        editing: s.edit !== null,
      })
      .catch(() => {});
  }

  // Versions ---------------------------------------------------------------------------------------------

  async openPreview(version: Version): Promise<void> {
    const store = this.store;
    try {
      const res = await this.client.request("workbook.info", { doc: this.docId, version: version.id });
      store.preview = new DocData(res.info, version.id);
      store.previewVersion = { id: version.id, name: version.name, at: version.created_at, by: version.by?.name ?? null };
      store.edit = null;
      store.ensureSheet();
      store.notify();
      this.reensure();
    } catch (e) {
      this.report(e);
    }
  }

  closePreview(): void {
    const store = this.store;
    if (!store.preview) return;
    store.preview = null;
    store.previewVersion = null;
    store.ensureSheet();
    store.notify();
    this.reensure();
  }

  placeOf(p: Presence): { cell: string } | null {
    return isSheetPresence(p) && p.active ? { cell: cellName(p.active.r, p.active.c) } : null;
  }

  /** The visible cells of the active sheet, for anything that needs what is cached right now. */
  cachedCell(sheet: number, r: number, c: number): CellView | undefined {
    return this.store.data?.cell(sheet, r, c);
  }
}
