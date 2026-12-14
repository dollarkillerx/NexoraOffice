// The steps of "A Word document" in section 6 of protocol.md, in one place:
// join and read the blocks by pages; keep the server's document (`confirmed`,
// changed only by a patch) apart from the person's own changes that are not
// answered yet (one unanswered, the rest waiting in a list, sent as one change);
// move those through a change of someone else's by the server's rules and show
// the server's document with them made on top; take the answer to the
// person's own change in; undo and redo through the server; read the document
// again after a reset or a gap; and keep the person's selection and other
// people's carets with the text. Every change the person makes goes through
// `change`, the one place that checks the role. It fills a WriterStore and knows
// nothing of React or the DOM.

import type { BlockId, BlockView, Notification, Notifications, ParaView, Presence, Role, Version, WriterOp, WriterPatch, WriterPos } from "../protocol";
import { isWriterPresence } from "../protocol";
import { OfflineError, RpcError } from "../net/transport";
import type { Client, ClientStatus } from "../net/client";
import { newOpId } from "../net/ids";
import { compose } from "../text/ot";
import { OpError, applyOp, newBlockId, type Rules } from "../writer/apply";
import { WriterDoc } from "../writer/doc";
import { Moving, MovingConflict, effectOf, flatten, isEmpty, type MovedHook, type Member } from "../writer/moving";
import { mapPos, sameSel, type WSelection } from "../writer/position";
import { paraLength, paraText } from "../writer/spans";
import { SessionBase } from "./sessionBase";
import { WriterStore, type Inflight } from "./writerStore";

const PRESENCE_DELAY_MS = 120;
const PAGE_SIZE = 500;
const RECENT = 100;
const SETTLE_TIMEOUT_MS = 10_000;

type State = "idle" | "joining" | "joined" | "reloading";
type Applied = Notifications["op.applied"];
type AnyOp = Applied["op"];

const isWriterOp = (op: AnyOp): op is WriterOp =>
  ["text", "look", "para", "split", "join", "add", "remove", "rows", "columns", "batch"].includes(op.type);

/** An id made here for a block the server will give another id (cells of a new table); never sent. */
export const isTempId = (id: BlockId): boolean => id.startsWith("~");

const toOp = (ops: readonly Member[]): WriterOp | null => (ops.length === 0 ? null : ops.length === 1 ? ops[0]! : { type: "batch", ops: [...ops] });

export class WriterSession extends SessionBase<WriterStore> {
  readonly kind = "writer" as const;
  private state: State = "idle";
  private epoch = 0;
  private buffer: Notification[] = [];
  private unsubscribers: (() => void)[] = [];
  private recent: { seq: number; op: AnyOp }[] = [];
  private presenceTimer: ReturnType<typeof setTimeout> | null = null;
  private presenceDirty = false;
  private disposed = false;
  /** Step 8: while the person composes, changes from the server wait here, in `seq` order. */
  private holding = false;
  private held: Applied[] = [];
  private resent = false;
  /** The numbers of the ids made here for blocks the server will give other ids (the paragraphs of new table cells); counted again at every rebuild. */
  private tempN = 0;
  /** Told which kinds of change were really moved through a change of someone else's (the tests count them). */
  moveHook?: MovedHook;
  /** Told when the server refused the unanswered change, and whether the screen still showed it (when moving it had ended in conflict here too, it did not). */
  failHook?: (error: unknown, shown: boolean) => void;
  /** Told, when the answer to our own change comes, what was on screen (with the change moved through everything that came meanwhile) and the server's document with the answer in it. The tests compare the two. */
  ackHook?: (shown: WriterDoc, confirmed: WriterDoc, info: { waiting: number; shown: boolean; kind: "change" | "undo" | "redo" }) => void;
  private idle: ((ok: boolean) => void)[] = [];

  constructor(
    client: Client,
    store: WriterStore,
    docId: string,
    private readonly now: () => number = () => Date.now(),
    private readonly newId: () => string = newOpId,
    private readonly newBlock: () => string = newBlockId,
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
    this.settleAll(false);
    if (this.state === "joined") void this.client.request("session.leave", {}).catch(() => {});
    this.state = "idle";
  }

  /** Joined and in step with the server: not joining, not reading the document again. */
  get live(): boolean {
    return this.state === "joined";
  }

  /** A fresh id for a block this client makes. */
  makeBlockId(): string {
    return this.newBlock();
  }

  private rules(): Rules {
    const info = this.store.info;
    const page = info?.page;
    return {
      styles: info?.styles ?? [],
      makeId: () => `~${++this.tempN}`,
      textWidth: page ? page.width - page.margin.left - page.margin.right : 600,
    };
  }

  // Connection ----------------------------------------------------------------------------------

  private onStatus(status: ClientStatus): void {
    if (this.disposed) return;
    if (status === "ready") {
      void this.join();
      return;
    }
    // Step 7: while the connection is lost the editor takes no input.
    this.state = "idle";
    this.epoch += 1;
    this.settleAll(false);
    this.store.connection = status === "connecting" && this.store.loadState === "loading" ? "connecting" : "offline";
    this.store.notify();
  }

  /** Step 1, and step 7 after a lost connection. */
  private async join(): Promise<void> {
    const epoch = ++this.epoch;
    const store = this.store;
    this.state = "joining";
    this.buffer = [];
    try {
      const res = await this.client.request("session.join", { doc: this.docId });
      if (epoch !== this.epoch || this.disposed) return;
      if (res.doc.kind !== "writer") {
        this.state = "idle";
        store.loadState = "failed";
        this.report(new RpcError({ code: -32005, message: "not a Word document", data: { code: "invalid_op", reason: "wrong_kind" } }));
        store.notify();
        return;
      }
      store.me = this.client.user;
      store.role = res.role;
      store.title = res.doc.title;
      store.users = res.users;
      store.adoptColors(res.users);
      if (store.loaded) await this.catchUp(epoch, res.doc.seq);
      else await this.load(epoch);
    } catch (e) {
      if (epoch !== this.epoch || this.disposed) return;
      this.state = "idle";
      if (e instanceof OfflineError) return; // the next "ready" joins again
      if (e instanceof RpcError && e.kind === "not_found") store.loadState = "not_found";
      else if (store.loadState === "loading") store.loadState = "failed";
      this.report(e);
      store.notify();
      return;
    }
    if (epoch !== this.epoch || this.disposed) return;
    this.finishSync();
  }

  /** The blocks are in step with the server: go live, apply what arrived meanwhile, send what is unanswered. */
  private finishSync(): void {
    const store = this.store;
    store.loadState = "ready";
    store.connection = "online";
    this.state = "joined";
    this.setUsers(store.users);
    store.notify();
    const buffered = this.buffer;
    this.buffer = [];
    const epoch = this.epoch;
    for (const n of buffered) {
      if (epoch !== this.epoch) return; // a gap among them started another read
      this.handle(n);
    }
    if (epoch !== this.epoch || this.state !== "joined") return;
    if (!this.resent) this.sendInflight();
    this.resent = false;
    this.pump();
    this.reportPresenceNow();
    this.checkIdle();
  }

  /** `writer.info` and the blocks by pages; a page that comes with another `seq` starts the reading again. */
  private async load(epoch: number): Promise<void> {
    for (let attempt = 0; attempt < 5; attempt++) {
      const { info } = await this.client.request("writer.info", { doc: this.docId });
      const first = await this.client.request("writer.blocks", { doc: this.docId, from: 0, limit: PAGE_SIZE });
      if (epoch !== this.epoch || this.disposed) return;
      const blocks: BlockView[] = [...first.blocks];
      let steady = true;
      while (blocks.length < first.total) {
        const page = await this.client.request("writer.blocks", { doc: this.docId, from: blocks.length, limit: PAGE_SIZE });
        if (epoch !== this.epoch || this.disposed) return;
        if (page.seq !== first.seq) {
          steady = false;
          break;
        }
        if (page.blocks.length === 0) break;
        blocks.push(...page.blocks);
      }
      if (!steady) continue;
      this.install(info, first.seq, blocks);
      return;
    }
    throw new RpcError({ code: -32603, message: "the document keeps changing while it is read", data: { code: "conflict" } });
  }

  private install(info: NonNullable<WriterStore["info"]>, seq: number, blocks: BlockView[]): void {
    const store = this.store;
    store.info = info;
    store.confirmed = WriterDoc.from(blocks);
    store.appliedSeq = seq;
    store.loaded = true;
    store.typingLook = null;
    store.carets = new Map();
    this.recent = [];
    this.held = [];
    this.rebuild();
    store.selection = store.selection ? this.keepSelection(store.selection) : null;
  }

  /** The selection where it still can be: in the same paragraphs, at the same places or the end. */
  private keepSelection(sel: WSelection): WSelection | null {
    const fix = (p: WriterPos): WriterPos | null => {
      const para = this.store.doc.para(p.block);
      return para ? { block: p.block, at: Math.min(p.at, paraLength(para)) } : null;
    };
    const a = fix(sel.anchor);
    const h = fix(sel.head);
    return a && h ? { anchor: a, head: h } : null;
  }

  /**
   * Step 7 after a reconnect. When the document's `seq` is the last one
   * applied nothing was missed: the unanswered change is sent again and the
   * editor goes on. Otherwise it is sent again all the same, what waited is
   * dropped, and the document is read again.
   */
  private async catchUp(epoch: number, seq: number): Promise<void> {
    const store = this.store;
    if (seq === store.appliedSeq) return;
    const lost = store.waiting.length > 0;
    store.waiting = [];
    const p = store.inflight;
    if (p && p.kind === "change") {
      p.baseSeq = store.appliedSeq;
      void this.send(p);
      this.resent = true;
      p.shown = false;
    } else store.inflight = null;
    await this.load(epoch);
    if (epoch !== this.epoch || this.disposed) return;
    this.settleInflight();
    if (lost) this.events.emit({ type: "unsaved" });
  }

  /** After a read: an unanswered change whose answer came and lies inside what was read is done. */
  private settleInflight(): void {
    const p = this.store.inflight;
    if (p && p.ackedSeq !== undefined && p.ackedSeq <= this.store.appliedSeq && !p.shown) this.store.inflight = null;
  }

  /** Step 5 and 9: what is on screen no longer follows from the server's. Drop what is unanswered and waiting, read again. */
  private async fallBack(epoch: number): Promise<void> {
    const store = this.store;
    const lost = store.inflight !== null && store.inflight.kind === "change" || store.waiting.length > 0;
    store.inflight = null;
    store.waiting = [];
    this.settleAll(false);
    await this.load(epoch);
    if (epoch !== this.epoch || this.disposed) return;
    if (lost) this.events.emit({ type: "unsaved" });
  }

  private async resync(how: "reload" | "gap"): Promise<void> {
    const epoch = ++this.epoch;
    this.state = "reloading";
    try {
      if (how === "reload") await this.fallBack(epoch);
      else await this.catchUp(epoch, -1);
    } catch (e) {
      if (epoch !== this.epoch || this.disposed) return;
      this.state = "idle";
      if (!(e instanceof OfflineError)) this.report(e);
      return;
    }
    if (epoch !== this.epoch || this.disposed) return;
    this.finishSync();
  }

  // Notifications ------------------------------------------------------------------------------------

  private onNotification(n: Notification): void {
    if (this.disposed || n.params.doc !== this.docId) return;
    if (this.state === "joining" || this.state === "reloading") this.buffer.push(n);
    else if (this.state === "joined") this.handle(n);
  }

  private handle(n: Notification): void {
    const store = this.store;
    switch (n.method) {
      case "op.applied":
        this.onApplied(n.params);
        break;
      case "presence.changed":
        this.setPresence(n.params.presence);
        store.notify();
        break;
      case "users.changed":
        this.setUsers(n.params.users);
        store.notify();
        break;
      case "doc.renamed":
        store.title = n.params.title;
        store.notify();
        break;
      case "doc.reset":
        // Step 9: the blocks the person's changes were made on are gone.
        void this.resync("reload");
        break;
      case "versions.changed":
        store.versionsTick += 1;
        store.notify();
        break;
      case "access.changed":
        this.onAccess(n.params.role);
        break;
      case "cells.updated":
        break;
    }
  }

  private onApplied(p: Applied): void {
    if (!p.patch || !("blocks" in p.patch)) return;
    if (this.holding) {
      this.held.push(p);
      return;
    }
    const last = this.store.appliedSeq;
    if (p.seq <= last) return; // already inside what was read
    if (p.seq > last + 1) {
      // A gap: join again and read the document again.
      this.buffer = [{ method: "op.applied", params: p }];
      void this.resync("gap");
      return;
    }
    this.applyServerChange(p, p.patch);
  }

  /**
   * Step 8: while the person composes with an input method in a paragraph,
   * changes from the server wait; `holdRemote(false)` applies them in order.
   */
  holdRemote(on: boolean): void {
    if (on) {
      this.holding = true;
      return;
    }
    this.holding = false;
    const queued = this.held;
    this.held = [];
    for (const p of queued) this.onApplied(p);
  }

  private onAccess(role: Role | null): void {
    const store = this.store;
    if (role === null) {
      store.role = null;
      store.loadState = "removed";
      this.state = "idle";
      this.epoch += 1;
      this.settleAll(false);
      store.notify();
      this.events.emit({ type: "removed" });
      return;
    }
    if (role === store.role) return;
    store.role = role;
    store.notify();
    this.events.emit({ type: "role", role });
    if (role === "view" && (store.inflight || store.waiting.length > 0)) void this.resync("reload");
  }

  // Taking a change in ----------------------------------------------------------------------------------

  private lenIn(doc: WriterDoc, id: BlockId): number | undefined {
    const p = doc.para(id);
    return p ? paraLength(p) : undefined;
  }

  /** The person's own changes the server has not answered: the unanswered one (when the screen shows it) and then the waiting ones. */
  private pending(): Member[] {
    const i = this.store.inflight;
    return [...(i && i.shown ? i.ops : []), ...this.store.waiting];
  }

  /** What is on screen: the server's document with the pending changes made on top by the local rules. Returns the place in `pending()` of the change that cannot be made (-1: all could). */
  private rebuild(): number {
    const shown = this.store.confirmed.fork();
    this.tempN = 0;
    const rules = this.rules();
    const members = this.pending();
    for (let i = 0; i < members.length; i++) {
      try {
        applyOp(shown, members[i]!, rules);
      } catch (e) {
        if (e instanceof OpError) return i;
        throw e;
      }
    }
    this.store.doc = shown;
    return -1;
  }

  /** Show the server's document with the pending changes on top. When one of them cannot be made, it is a conflict: the waiting changes go, and the unanswered one too when it is the one that fails. */
  private rebuildOrLose(): void {
    const failed = this.rebuild();
    if (failed < 0) return;
    const inf = this.store.inflight;
    const own = inf && inf.shown ? inf.ops.length : 0;
    if (failed >= own) {
      this.store.waiting = [];
      this.rebuild();
      this.events.emit({ type: "unsaved" });
    } else this.loseChanges();
  }

  /** Step 4, moving ended in conflict: the waiting changes go, the unanswered one is no longer shown (its answer is awaited), the person is told. */
  private loseChanges(): void {
    const store = this.store;
    const lost = store.waiting.length > 0 || (store.inflight !== null && store.inflight.kind === "change" && store.inflight.shown);
    store.waiting = [];
    if (store.inflight && store.inflight.kind === "change") store.inflight.shown = false;
    this.rebuild();
    if (lost) this.events.emit({ type: "unsaved" });
  }

  /** Step 6: the server did not take the change. Everything unanswered goes and the server's document is shown; nothing is read again. */
  private failChange(e: unknown): void {
    const store = this.store;
    this.failHook?.(e, store.inflight?.shown ?? false);
    this.report(e);
    const lost = store.inflight !== null || store.waiting.length > 0;
    store.inflight = null;
    store.waiting = [];
    this.rebuild();
    store.selection = store.selection ? this.keepSelection(store.selection) : null;
    this.settleAll(false);
    if (lost) this.events.emit({ type: "unsaved" });
    store.notify();
    this.afterAnswer();
  }

  private applyServerChange(p: Applied, patch: WriterPatch): void {
    const store = this.store;
    store.adoptColor(p.by);
    store.appliedSeq = p.seq;
    this.recent.push({ seq: p.seq, op: p.op });
    if (this.recent.length > RECENT) this.recent.shift();
    const inflight = store.inflight;
    if (inflight && inflight.opId === p.op_id) {
      // Step 5: our own change comes back: its patch goes into the server's document, nothing else.
      const before = inflight.kind === "change" ? null : this.snapshotParas(patch);
      const shownBefore = store.doc;
      if (!this.patchConfirmed(patch)) return;
      this.ackHook?.(shownBefore, store.confirmed, { waiting: store.waiting.length, shown: inflight.shown, kind: inflight.kind });
      const unseen = !inflight.shown && store.waiting.length > 0;
      store.inflight = null;
      if (unseen) {
        // The waiting changes were made without this one on screen: they do not follow from the server's document.
        store.waiting = [];
        this.events.emit({ type: "unsaved" });
      }
      this.rebuildOrLose();
      if (before) this.placeCaretAfterUndo(patch, before);
      store.notify();
      this.afterAnswer();
      return;
    }
    this.foreign(p, patch);
    store.bump(p.by.id, this.now());
    store.notify();
  }

  /** Apply a patch to the server's document: views replace the blocks of their ids, the places of new blocks are done in order, then the removals. False when a place is not there (the document is read again). */
  private patchConfirmed(patch: WriterPatch): boolean {
    const doc = this.store.confirmed;
    const views = new Map<BlockId, BlockView>();
    for (const v of patch.blocks) {
      views.set(v.id, v);
      if (doc.has(v.id)) doc.replace(v);
    }
    let fits = true;
    for (const pl of patch.placed) {
      const v = views.get(pl.id);
      if (!v || doc.has(pl.id)) continue;
      const ok = "after" in pl ? doc.insertAfter(pl.after, [v]) : doc.insertBefore(pl.before, [v]);
      if (!ok) fits = false;
    }
    for (const id of patch.removed) doc.remove(id);
    if (!fits) {
      void this.resync("gap");
      return false;
    }
    return true;
  }

  private snapshotParas(patch: WriterPatch): Map<BlockId, ParaView> {
    const out = new Map<BlockId, ParaView>();
    for (const v of patch.blocks) {
      const old = this.store.doc.para(v.id);
      if (old) out.set(v.id, old);
    }
    return out;
  }

  /** Step 7: the caret goes to the first place where a block the undo changed differs from before. */
  private placeCaretAfterUndo(patch: WriterPatch, before: Map<BlockId, ParaView>): void {
    const store = this.store;
    const ids = new Set(patch.blocks.map((b) => b.id));
    for (const p of store.doc.paragraphs()) {
      if (!ids.has(p.id)) continue;
      const old = before.get(p.id);
      let at = 0;
      if (old) {
        const a = paraText(old);
        const b = paraText(p);
        if (a === b && JSON.stringify(old.spans) === JSON.stringify(p.spans) && JSON.stringify(old.look) === JSON.stringify(p.look)) continue;
        while (at < a.length && at < b.length && a[at] === b[at]) at++;
        if (a === b) at = 0;
      }
      store.selection = { anchor: { block: p.id, at }, head: { block: p.id, at } };
      return;
    }
  }

  /**
   * Step 4: a change of someone else's. Our own changes (the unanswered one
   * and the waiting ones, one sequence) are moved through it by the server's
   * rules; its patch goes into the server's document; what is on screen is
   * the server's document with the moved changes made on top again.
   */
  private foreign(p: Applied, patch: WriterPatch): void {
    const store = this.store;
    const op = p.op;
    const writerOp = isWriterOp(op) ? op : null;
    const effect = effectOf(writerOp ?? { type: op.type === "redo" ? "redo" : "undo" }, patch, (id) => this.lenIn(store.confirmed, id));
    const pending = this.pending();
    let moving: Moving | null = null;
    // The pending changes as moved so far, and where moving ended in conflict (-1: it did not).
    const moved: Member[] = [];
    let failedAt = -1;
    if (pending.length > 0) {
      this.moveHook?.("pending");
      moving = new Moving([effect], (id) => this.lenIn(store.confirmed, id), this.moveHook);
      for (let i = 0; i < pending.length; i++) {
        try {
          moved.push(moving.member(pending[i]!));
        } catch (e) {
          if (!(e instanceof MovingConflict)) throw e;
          failedAt = i;
          break;
        }
      }
    }

    // Where the person's places and other people's carets go, worked out on the blocks as they are now.
    const lenOf = (id: BlockId): number => this.lenIn(store.doc, id) ?? 0;
    const members = writerOp ? flatten(writerOp) : [];
    const through = (pos: WriterPos): WriterPos | null => {
      let cur: WriterPos | null = pos;
      const seen = new Map<BlockId, number>();
      for (const m of members) {
        if (!cur) return null;
        let mm: Member = m;
        if (m.type === "text") {
          // The edits as they read on top of our own pending changes, when they were moved through them.
          const i = seen.get(m.block) ?? 0;
          seen.set(m.block, i + 1);
          const e = moving?.movedEvents(m.block)?.[i];
          if (e && failedAt < 0) mm = { ...m, edits: e };
        } else if (m.type === "join") seen.set(m.block, (seen.get(m.block) ?? 0) + 1);
        cur = mapPos(cur, mm, lenOf);
      }
      return cur;
    };
    const gone = new Set(patch.removed);
    const landing = this.landing(gone);
    const sel = store.selection;
    const newSel = sel ? this.mapSelectionWith(sel, through, landing) : null;
    const newCarets = new Map<string, WSelection>();
    for (const [id, c] of store.carets) {
      const a = through(c.anchor);
      const h = through(c.head);
      if (a && h && !gone.has(a.block) && !gone.has(h.block)) newCarets.set(id, { anchor: a, head: h });
    }

    if (!this.patchConfirmed(patch)) return;
    const inf = store.inflight;
    const own = inf && inf.shown ? inf.ops.length : 0;
    if (failedAt < 0) {
      if (inf && inf.shown) inf.ops = moved.slice(0, own).filter((m) => !isEmpty(m));
      store.waiting = moved.slice(own).filter((m) => !isEmpty(m));
      this.rebuildOrLose();
    } else if (failedAt >= own) {
      // The unanswered change was moved all the way (the server will take it); only what waited meets the conflict.
      if (inf && inf.shown) inf.ops = moved.slice(0, own).filter((m) => !isEmpty(m));
      store.waiting = [];
      this.rebuild();
      this.events.emit({ type: "unsaved" });
    } else this.loseChanges();
    store.selection = newSel ? this.keepSelection(newSel) : null;
    store.carets = newCarets;
  }

  /** For every paragraph that is going away: the start of the paragraph after it (or the end of the one before). */
  private landing(gone: ReadonlySet<BlockId>): Map<BlockId, WriterPos> {
    const out = new Map<BlockId, WriterPos>();
    if (gone.size === 0) return out;
    const sel = this.store.selection;
    const carets = [...this.store.carets.values()];
    const wanted = new Set<BlockId>();
    for (const s of sel ? [sel] : []) for (const p of [s.anchor, s.head]) if (!this.store.doc.has(p.block) || gone.has(p.block)) wanted.add(p.block);
    void carets;
    if (wanted.size === 0) return out;
    const doc = this.store.doc;
    const inGone = (id: BlockId): boolean => {
      let loc = doc.locOf(id);
      if (gone.has(id)) return true;
      while (loc && loc.table !== null) {
        if (gone.has(loc.table)) return true;
        loc = doc.locOf(loc.table);
      }
      return false;
    };
    const order = doc.paragraphIds();
    for (const id of wanted) {
      const i = order.indexOf(id);
      if (i < 0) continue;
      const next = order.slice(i + 1).find((o) => !inGone(o));
      if (next) out.set(id, { block: next, at: 0 });
      else {
        const prev = order.slice(0, i).reverse().find((o) => !inGone(o));
        if (prev) out.set(id, { block: prev, at: paraLength(doc.para(prev)!) });
      }
    }
    return out;
  }

  private mapSelectionWith(sel: WSelection, map: (p: WriterPos) => WriterPos | null, landing: Map<BlockId, WriterPos>): WSelection | null {
    const one = (p: WriterPos): WriterPos | null => {
      const m = map(p);
      if (m) return m;
      return landing.get(p.block) ?? null;
    };
    const a = one(sel.anchor);
    const h = one(sel.head);
    const goneA = landing.get(sel.anchor.block);
    const goneH = landing.get(sel.head.block);
    // A selection whose block went away is put at the start of the block after it.
    return a && h ? { anchor: goneA ?? a, head: goneH ?? h } : null;
  }

  // Making changes ----------------------------------------------------------------------------------------

  /**
   * The person did something: `op` is a change of the blocks on screen. This
   * is the one gate: a `view` role, a saved version on show, a document not
   * loaded, a lost connection or an undo on its way make no change. The change
   * is shown at once by the local rules and joins the waiting list. Returns
   * whether it was taken.
   */
  change(op: WriterOp, selection?: WSelection | null): boolean {
    const store = this.store;
    if (store.readOnly || !store.loaded || store.busy || this.state !== "joined" || store.connection !== "online") return false;
    const rules = this.rules();
    const doc = store.doc;
    const lenOf = (id: BlockId): number => {
      const p = doc.para(id);
      return p ? paraLength(p) : 0;
    };
    let sel = store.selection;
    let carets = store.carets;
    const waitingBefore = store.waiting.slice();
    for (const m of flatten(op)) {
      if (selection === undefined && sel) {
        const a = mapPos(sel.anchor, m, lenOf, true);
        const h = mapPos(sel.head, m, lenOf, true);
        sel = a && h ? { anchor: a, head: h } : null;
      }
      const moved = new Map<string, WSelection>();
      for (const [id, c] of carets) {
        const a = mapPos(c.anchor, m, lenOf);
        const h = mapPos(c.head, m, lenOf);
        if (a && h) moved.set(id, { anchor: a, head: h });
      }
      carets = moved;
      try {
        applyOp(doc, m, rules);
      } catch (e) {
        if (!(e instanceof OpError)) throw e;
        // The rules refused what the editor planned: none of it is made, and what is on screen is built again without it.
        store.waiting = waitingBefore;
        this.rebuildOrLose();
        store.notify();
        return false;
      }
      this.addWaiting(m);
    }
    store.carets = carets;
    store.selection = selection !== undefined ? selection : sel;
    store.typingLook = null;
    store.notify();
    this.pump();
    this.reportPresence();
    return true;
  }

  /** Consecutive `text` changes to one paragraph become one. */
  private addWaiting(m: Member): void {
    const w = this.store.waiting;
    const last = w[w.length - 1];
    if (last && last.type === "text" && m.type === "text" && last.block === m.block) {
      const edits = compose(last.edits, m.edits);
      if (edits.length > 0) w[w.length - 1] = { ...last, edits };
      else w.pop();
    } else w.push(m);
  }

  /** Step 2: when nothing is unanswered, what waits becomes the unanswered change (one change) and is sent. */
  private pump(): void {
    const store = this.store;
    if (this.state !== "joined" || store.inflight || store.waiting.length === 0) return;
    const ops = store.waiting.splice(0, 500);
    store.inflight = { opId: this.newId(), ops, baseSeq: store.appliedSeq, kind: "change", shown: true };
    this.sendInflight();
  }

  private sendInflight(): void {
    const p = this.store.inflight;
    if (!p || this.state !== "joined" || p.kind !== "change") return;
    p.baseSeq = this.store.appliedSeq;
    void this.send(p);
  }

  private async send(p: Inflight): Promise<void> {
    const epoch = this.epoch;
    const op = toOp(p.ops);
    if (!op) {
      // Everything it did was already done by someone else.
      if (this.store.inflight?.opId === p.opId) {
        this.store.inflight = null;
        this.store.notify();
        this.afterAnswer();
      }
      return;
    }
    try {
      const r = await this.client.request("op.apply", { doc: this.docId, op_id: p.opId, base_seq: p.baseSeq, op });
      if (epoch !== this.epoch || this.disposed || this.store.inflight?.opId !== p.opId) return;
      p.ackedSeq = r.seq;
      // The answer can be all there is of it: its `op.applied` lay inside what a new read took in.
      if (!p.shown && r.seq <= this.store.appliedSeq) {
        this.store.inflight = null;
        this.store.notify();
        this.afterAnswer();
      }
    } catch (e) {
      if (e instanceof OfflineError) return; // sent again after the next join
      if (epoch !== this.epoch || this.disposed || this.store.inflight?.opId !== p.opId) return;
      // Step 6: nothing of what is unanswered is kept; the server's document is shown.
      this.failChange(e);
    }
  }

  private afterAnswer(): void {
    this.pump();
    this.checkIdle();
    if (this.presenceDirty && !this.store.inflight && this.store.waiting.length === 0) this.reportPresence();
  }

  private checkIdle(): void {
    const s = this.store;
    if (!s.inflight && s.waiting.length === 0) this.settleAll(true);
  }

  private settleAll(ok: boolean): void {
    const w = this.idle;
    this.idle = [];
    for (const f of w) f(ok);
  }

  /** Resolves when nothing is unanswered and nothing waits; false when the connection or the document was lost first. */
  settled(): Promise<boolean> {
    const s = this.store;
    if (!s.inflight && s.waiting.length === 0) return Promise.resolve(true);
    this.pump();
    return new Promise((resolve) => {
      const timer = setTimeout(() => {
        this.idle = this.idle.filter((f) => f !== done);
        resolve(false);
      }, SETTLE_TIMEOUT_MS);
      const done = (ok: boolean) => {
        clearTimeout(timer);
        resolve(ok);
      };
      this.idle.push(done);
    });
  }

  /** Step 6: send what waits and let it be answered, then `op.undo` or `op.redo`; the caret goes where the change shows. */
  async undoRedo(which: "undo" | "redo"): Promise<boolean> {
    const store = this.store;
    if (store.readOnly || !store.loaded || store.busy || this.state !== "joined") return false;
    if (!(await this.settled())) return false;
    if (store.inflight || this.state !== "joined" || store.readOnly) return false;
    const opId = this.newId();
    store.inflight = { opId, ops: [], baseSeq: store.appliedSeq, kind: which, shown: false };
    store.notify();
    const epoch = this.epoch;
    try {
      const r = await this.client.request(which === "undo" ? "op.undo" : "op.redo", { doc: this.docId, op_id: opId });
      if (epoch !== this.epoch || store.inflight?.opId !== opId) return true;
      store.inflight.ackedSeq = r.seq;
      if (r.seq <= store.appliedSeq) {
        store.inflight = null;
        store.notify();
        this.afterAnswer();
      }
      return true;
    } catch (e) {
      if (store.inflight?.opId === opId) {
        store.inflight = null;
        store.notify();
        this.afterAnswer();
      }
      if (!(e instanceof OfflineError)) this.report(e);
      return false;
    }
  }

  // Selection and presence -----------------------------------------------------------------------------------

  /** The caret was moved by hand: remember it and tell the others. */
  setSelection(sel: WSelection | null): void {
    const store = this.store;
    const before = store.selection;
    store.selection = sel;
    const look = store.typingLook;
    if (look && (!sel || sel.anchor.block !== look.pos.block || sel.anchor.at !== look.pos.at || sel.head.at !== look.pos.at)) store.typingLook = null;
    if (!before !== !sel || (before && sel && !sameSel(before, sel))) store.notify();
    this.reportPresence();
  }

  reportPresence(): void {
    if (this.presenceTimer || this.state !== "joined") return;
    this.presenceTimer = setTimeout(() => {
      this.presenceTimer = null;
      this.reportPresenceNow();
    }, PRESENCE_DELAY_MS);
  }

  private reportPresenceNow(): void {
    const s = this.store;
    if (this.state !== "joined" || this.disposed || s.preview || !s.selection) return;
    // Places in the blocks on screen are not places in the server's while changes are on their way: say it when they are answered.
    if (s.inflight || s.waiting.length > 0) {
      this.presenceDirty = true;
      return;
    }
    this.presenceDirty = false;
    const { anchor, head } = s.selection;
    if (isTempId(anchor.block) || isTempId(head.block)) return;
    void this.client.request("session.presence", { cursor: { anchor, head, seq: s.appliedSeq } }).catch(() => {});
  }

  /** Where a person's caret was reported, in the blocks on screen. */
  private place(p: Presence): WSelection | null {
    if (!isWriterPresence(p) || !p.cursor) return null;
    const c = p.cursor;
    const store = this.store;
    const doc = store.doc;
    const lenOf = (id: BlockId): number => {
      const q = doc.para(id);
      return q ? paraLength(q) : 0;
    };
    const through = (pos: WriterPos): WriterPos | null => {
      let cur: WriterPos | null = pos;
      for (const r of this.recent) if (r.seq > c.seq && cur && isWriterOp(r.op)) cur = mapPos(cur, r.op, lenOf);
      for (const op of this.pending()) if (cur) cur = mapPos(cur, op, lenOf);
      return cur;
    };
    const a = through(c.anchor);
    const h = through(c.head);
    if (!a || !h) return null;
    const pa = doc.para(a.block);
    const ph = doc.para(h.block);
    if (!pa || !ph) return null; // a caret in a block that went away is not drawn
    return { anchor: { block: a.block, at: Math.min(a.at, paraLength(pa)) }, head: { block: h.block, at: Math.min(h.at, paraLength(ph)) } };
  }

  private setPresence(p: Presence): void {
    const store = this.store;
    const was = store.carets.get(p.user.id);
    const now = this.place(p);
    if (now) store.carets.set(p.user.id, now);
    else store.carets.delete(p.user.id);
    if (now && (was?.head.block !== now.head.block || was?.head.at !== now.head.at)) store.bump(p.user.id, this.now());
    store.adoptColor(p.user);
    const i = store.users.findIndex((u) => u.user.id === p.user.id);
    store.users = i >= 0 ? store.users.map((u, j) => (j === i ? p : u)) : [...store.users, p];
  }

  private setUsers(users: Presence[]): void {
    const store = this.store;
    const before = store.carets;
    store.carets = new Map();
    store.users = users;
    for (const p of users) {
      if (p.user.id === store.me?.id) continue;
      const now = this.place(p);
      if (!now) continue;
      store.carets.set(p.user.id, now);
      const was = before.get(p.user.id);
      if (was && (was.head.block !== now.head.block || was.head.at !== now.head.at)) store.bump(p.user.id, this.now());
    }
    store.adoptColors(users);
  }

  // Versions -----------------------------------------------------------------------------------------------------

  async openPreview(version: Version): Promise<void> {
    const store = this.store;
    try {
      const { info } = await this.client.request("writer.info", { doc: this.docId, version: version.id });
      const blocks: BlockView[] = [];
      let seq = version.seq;
      for (;;) {
        const page = await this.client.request("writer.blocks", { doc: this.docId, from: blocks.length, limit: PAGE_SIZE, version: version.id });
        seq = page.seq;
        blocks.push(...page.blocks);
        if (blocks.length >= page.total || page.blocks.length === 0) break;
      }
      store.preview = { doc: WriterDoc.from(blocks), info, seq };
      store.previewVersion = { id: version.id, name: version.name, at: version.created_at, by: version.by?.name ?? null };
      store.notify();
    } catch (e) {
      this.report(e);
    }
  }

  closePreview(): void {
    const store = this.store;
    if (!store.preview) return;
    store.preview = null;
    store.previewVersion = null;
    store.notify();
  }

  placeOf(p: Presence): { paragraph: number } | null {
    const c = this.store.carets.get(p.user.id);
    if (!c) return null;
    const ids = this.store.doc.paragraphIds();
    const i = ids.indexOf(c.head.block);
    return i < 0 ? null : { paragraph: i + 1 };
  }
}
