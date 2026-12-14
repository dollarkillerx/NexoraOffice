// The steps of "A presentation" in section 6 of protocol.md, in one place:
// join and read the slides by pages; keep the server's presentation, changed
// only by patches, apart from the person's own changes it has not answered;
// at most one of those is unanswered, the others wait in order and are sent
// one by one; what the person types in a shape waits as one `set_text` that is
// sent when they stop for 400 ms, leave the shape or do anything else; undo
// and redo go through the server; a conflict or an error drops what was
// unanswered; after a lost connection the unanswered change is sent again with
// its id. Every change the person makes goes through `change`, the one place
// that checks the role. It fills a SlidesStore and knows nothing of React or
// the DOM.

import type {
  Notification, Notifications, ParaSet, ShapeId, SlideId, SlideView, SlidesInfo, SlidesOp, SlidesPatch, Version,
} from "../protocol";
import { MAX_NEW_ID, MIN_NEW_ID, isSlidesPresence, type Presence, type Role } from "../protocol";
import { OfflineError, RpcError } from "../net/transport";
import type { Client, ClientStatus } from "../net/client";
import { newOpId } from "../net/ids";
import { applyOp } from "../slides/apply";
import { applyPatch, docFrom, type SDoc } from "../slides/model";
import { SessionBase } from "./sessionBase";
import { SlidesStore, type Inflight, type TextTarget } from "./slidesStore";

const PRESENCE_DELAY_MS = 120;
/** Step 4: what the person typed is handed on when they have stopped this long. */
export const TYPING_PAUSE_MS = 400;
const PAGE_SIZE = 50;
const SETTLE_TIMEOUT_MS = 10_000;

type State = "idle" | "joining" | "joined" | "reloading";
type Applied = Notifications["op.applied"];

const sameTarget = (a: TextTarget, b: TextTarget): boolean =>
  a.slide === b.slide && a.shape === b.shape && a.cell?.row === b.cell?.row && a.cell?.col === b.cell?.col;

const sameIds = (a: readonly number[], b: readonly number[]): boolean => a.length === b.length && a.every((x, i) => x === b[i]);

/** A random whole number in the range the contract gives to ids of new things. */
function randomId(random: () => number): number {
  return MIN_NEW_ID + Math.floor(random() * (MAX_NEW_ID - MIN_NEW_ID + 1));
}

export class SlidesSession extends SessionBase<SlidesStore> {
  readonly kind = "slides" as const;
  private state: State = "idle";
  private epoch = 0;
  private buffer: Notification[] = [];
  private unsubscribers: (() => void)[] = [];
  private presenceTimer: ReturnType<typeof setTimeout> | null = null;
  private typingTimer: ReturnType<typeof setTimeout> | null = null;
  private disposed = false;
  private idle: ((ok: boolean) => void)[] = [];

  constructor(
    client: Client,
    store: SlidesStore,
    docId: string,
    private readonly now: () => number = () => Date.now(),
    private readonly newId: () => string = newOpId,
    private readonly random: () => number = () => Math.random(),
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
    if (this.typingTimer) clearTimeout(this.typingTimer);
    this.settleAll(false);
    if (this.state === "joined") void this.client.request("session.leave", {}).catch(() => {});
    this.state = "idle";
  }

  /** Joined and in step with the server: not joining, not reading the presentation again. */
  get live(): boolean {
    return this.state === "joined";
  }

  /** A fresh id for a slide this client makes: random, in the contract's range, not used by a slide of the presentation on screen. */
  newSlideId(): SlideId {
    const doc = this.store.view;
    for (;;) {
      const id = randomId(this.random);
      if (!doc.slides.has(id)) return id;
    }
  }

  /** A fresh id for a shape on `slide`. */
  newShapeId(slide: SlideId): ShapeId {
    const s = this.store.view.slides.get(slide);
    for (;;) {
      const id = randomId(this.random);
      if (!s || !s.shapes.some((x) => x.id === id)) return id;
    }
  }

  // Connection ----------------------------------------------------------------------------------

  private onStatus(status: ClientStatus): void {
    if (this.disposed) return;
    if (status === "ready") {
      void this.join();
      return;
    }
    // Step 9: while the connection is lost there is no input.
    this.state = "idle";
    this.epoch += 1;
    this.settleAll(false);
    this.store.connection = status === "connecting" && this.store.loadState === "loading" ? "connecting" : "offline";
    this.store.notify();
  }

  /** Step 1, and step 9 after a lost connection. */
  private async join(): Promise<void> {
    const epoch = ++this.epoch;
    const store = this.store;
    this.state = "joining";
    this.buffer = [];
    try {
      const res = await this.client.request("session.join", { doc: this.docId });
      if (epoch !== this.epoch || this.disposed) return;
      if (res.doc.kind !== "slides") {
        this.state = "idle";
        store.loadState = "failed";
        this.report(new RpcError({ code: -32005, message: "not a presentation", data: { code: "invalid_op", reason: "wrong_kind" } }));
        store.notify();
        return;
      }
      store.me = this.client.user;
      store.role = res.role;
      store.title = res.doc.title;
      store.users = res.users;
      store.adoptColors(res.users);
      if (store.loaded) {
        // Send the unanswered change again with its id; it may have been applied already, and then the answer says so.
        if (store.inflight) void this.send(store.inflight);
        if (res.doc.seq !== store.appliedSeq) {
          await this.load(epoch);
          this.settleInflight();
        }
      } else await this.load(epoch);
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
    this.finishSync(true);
  }

  /** The presentation is in step with the server: go live, apply what arrived meanwhile, send what waits. */
  private finishSync(sendInflight: boolean): void {
    const store = this.store;
    store.loadState = "ready";
    store.connection = "online";
    this.state = "joined";
    this.refresh();
    store.notify();
    const buffered = this.buffer;
    this.buffer = [];
    const epoch = this.epoch;
    for (const n of buffered) {
      if (epoch !== this.epoch) return; // a gap among them started another read
      this.handle(n);
    }
    if (epoch !== this.epoch || this.state !== "joined") return;
    if (!sendInflight && store.inflight) void this.send(store.inflight);
    this.pump();
    this.reportPresenceNow();
    this.checkIdle();
  }

  /** `slides.info`, then the slides by pages; a page that comes with another `seq` starts the reading again. */
  private async load(epoch: number): Promise<void> {
    for (let attempt = 0; attempt < 5; attempt++) {
      const { info } = await this.client.request("slides.info", { doc: this.docId });
      const first = await this.client.request("slides.read", { doc: this.docId, from: 0, limit: PAGE_SIZE });
      if (epoch !== this.epoch || this.disposed) return;
      const slides: SlideView[] = [...first.slides];
      let steady = true;
      while (slides.length < first.total) {
        const page = await this.client.request("slides.read", { doc: this.docId, from: slides.length, limit: PAGE_SIZE });
        if (epoch !== this.epoch || this.disposed) return;
        if (page.seq !== first.seq) {
          steady = false;
          break;
        }
        if (page.slides.length === 0) break;
        slides.push(...page.slides);
      }
      if (!steady) continue;
      this.install(info, first.seq, slides);
      return;
    }
    throw new RpcError({ code: -32603, message: "the presentation keeps changing while it is read", data: { code: "conflict" } });
  }

  private install(info: SlidesInfo, seq: number, slides: SlideView[]): void {
    const store = this.store;
    store.info = info;
    store.server = docFrom(slides);
    store.appliedSeq = seq;
    store.loaded = true;
    this.refresh();
  }

  /** After a read: an unanswered change whose answer came and lies inside what was read is done. */
  private settleInflight(): void {
    const p = this.store.inflight;
    if (p && p.ackedSeq !== undefined && p.ackedSeq <= this.store.appliedSeq) this.store.inflight = null;
  }

  /** Step 6 and `doc.reset`: what is on screen no longer follows from the server's. Drop what is unanswered and waiting, read again. */
  private async resync(how: "reload" | "gap"): Promise<void> {
    const epoch = ++this.epoch;
    const store = this.store;
    this.state = "reloading";
    let lost = false;
    if (how === "reload") {
      lost = (store.inflight !== null && store.inflight.kind === "change") || store.waiting.length > 0 || store.draft !== null;
      store.inflight = null;
      store.waiting = [];
      store.draft = null;
      this.settleAll(false);
    }
    try {
      await this.load(epoch);
      if (epoch === this.epoch && !this.disposed) this.settleInflight();
    } catch (e) {
      if (epoch !== this.epoch || this.disposed) return;
      this.state = "idle";
      if (!(e instanceof OfflineError)) this.report(e);
      return;
    }
    if (epoch !== this.epoch || this.disposed) return;
    this.finishSync(false);
    if (lost) this.events.emit({ type: "unsaved" });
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
        store.users = n.params.users;
        store.adoptColors(n.params.users);
        store.notify();
        break;
      case "doc.renamed":
        store.title = n.params.title;
        store.notify();
        break;
      case "doc.reset":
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
    const patch = p.patch as SlidesPatch | undefined;
    if (!patch) return;
    const last = this.store.appliedSeq;
    if (p.seq <= last) return; // already inside what was read
    if (p.seq > last + 1) {
      // A gap: read the presentation again.
      this.buffer = [{ method: "op.applied", params: p }];
      void this.resync("gap");
      return;
    }
    this.applyServerChange(p, patch);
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
    if (role === "view" && (store.inflight || store.waiting.length > 0 || store.draft)) void this.resync("reload");
  }

  // Taking a change in -----------------------------------------------------------------------------------

  /** Step 5: the patch goes into the server's presentation; if the change was the person's own, it is no longer waiting for its answer. */
  private applyServerChange(p: Applied, patch: SlidesPatch): void {
    const store = this.store;
    store.adoptColor(p.by);
    store.appliedSeq = p.seq;
    store.server = applyPatch(store.server, patch);
    const own = store.inflight !== null && store.inflight.opId === p.op_id;
    if (own) store.inflight = null;
    else store.bump(p.by.id, this.now());
    this.refresh();
    store.notify();
    if (own) this.afterAnswer();
  }

  /**
   * The presentation on screen: the server's with the unanswered change, the
   * waiting ones and the typed text made on top. A slide or shape the
   * server's presentation no longer has is left out of what they do. Then
   * what the person has selected is made to fit it.
   */
  private refresh(): void {
    const store = this.store;
    const d = this.compose(true);
    store.view = d;
    // A slide being looked at that is gone: the one that took its place.
    if (store.slide === null || !d.slides.has(store.slide)) {
      store.slide = d.order.length ? d.order[Math.min(store.slideIndex, d.order.length - 1)]! : null;
      store.selection = [];
    } else store.slideIndex = d.order.indexOf(store.slide);
    const slide = store.slide === null ? undefined : d.slides.get(store.slide);
    // A shape the person has selected that is gone is deselected.
    if (store.selection.length) {
      const keep = store.selection.filter((id) => slide?.shapes.some((s) => s.id === id));
      if (keep.length !== store.selection.length) store.selection = keep;
    }
    const e = store.editing;
    if (e && (e.slide !== store.slide || !slide?.shapes.some((s) => s.id === e.shape))) {
      store.editing = null;
      if (store.draft) {
        store.draft = null;
        if (this.typingTimer) clearTimeout(this.typingTimer);
        this.typingTimer = null;
        store.view = this.compose(false);
      }
    }
  }

  /** The server's presentation with the unanswered change and the waiting ones, and the typed text, made on top. */
  private compose(withDraft: boolean): SDoc {
    const store = this.store;
    let d: SDoc = store.server;
    if (store.inflight?.op) d = applyOp(d, store.inflight.op);
    for (const w of store.waiting) d = applyOp(d, w);
    if (withDraft && store.draft) d = applyOp(d, this.draftOp(store.draft.target, store.draft.paras));
    return d;
  }

  private draftOp(target: TextTarget, paras: ParaSet[]): SlidesOp {
    return { type: "set_text", slide: target.slide, shape: target.shape, ...(target.cell ? { cell: target.cell } : {}), paras };
  }

  // Making changes --------------------------------------------------------------------------------------

  /** Whether the person may change anything now: not a `view` role, no saved version on show, loaded, online and no undo on its way. */
  get editable(): boolean {
    const s = this.store;
    return !(s.readOnly || !s.loaded || s.busy || this.state !== "joined" || s.connection !== "online");
  }

  /**
   * The person did something: `op` is a change of the presentation on
   * screen. This is the one gate. What was typed and not yet handed on goes
   * first (step 4). The change is shown at once and joins the waiting list;
   * consecutive `set_shapes` of the same shapes become one. Returns whether it
   * was taken.
   */
  change(op: SlidesOp): boolean {
    if (!this.editable) return false;
    this.flushDraft();
    this.addWaiting(op);
    this.refresh();
    this.store.notify();
    this.pump();
    this.reportPresence();
    return true;
  }

  private addWaiting(op: SlidesOp): void {
    const w = this.store.waiting;
    const last = w[w.length - 1];
    if (last && last.type === "set_shapes" && op.type === "set_shapes" && last.slide === op.slide && sameIds(last.shapes.map((s) => s.id), op.shapes.map((s) => s.id))) {
      w[w.length - 1] = { ...op, shapes: last.shapes.map((s, i) => ({ ...s, ...op.shapes[i]! })) };
    } else if (last && last.type === "set_text" && op.type === "set_text" && sameTarget(last, op)) w[w.length - 1] = op;
    else w.push(op);
  }

  /** Step 4: the text typed in a shape is kept as one waiting `set_text`, the newest replacing the one before; it is handed on 400 ms after the last key. */
  typeText(target: TextTarget, paras: ParaSet[]): void {
    if (!this.editable) return;
    const store = this.store;
    if (store.draft && !sameTarget(store.draft.target, target)) this.flushDraft();
    store.draft = { target, paras };
    this.refresh();
    store.notify();
    if (this.typingTimer) clearTimeout(this.typingTimer);
    this.typingTimer = setTimeout(() => {
      this.typingTimer = null;
      this.flushDraft();
    }, TYPING_PAUSE_MS);
  }

  /** The typed text joins the waiting list and is sent when its turn comes. */
  flushDraft(): void {
    const store = this.store;
    if (this.typingTimer) clearTimeout(this.typingTimer);
    this.typingTimer = null;
    const d = store.draft;
    if (!d) return;
    store.draft = null;
    this.addWaiting(this.draftOp(d.target, d.paras));
    this.refresh();
    store.notify();
    this.pump();
  }

  /** Step 3: when nothing is unanswered, the first waiting change becomes the unanswered one and is sent. */
  private pump(): void {
    const store = this.store;
    if (this.state !== "joined" || store.inflight || store.waiting.length === 0) return;
    const op = store.waiting.shift()!;
    store.inflight = { opId: this.newId(), op, baseSeq: store.appliedSeq, kind: "change" };
    void this.send(store.inflight);
  }

  private async send(p: Inflight): Promise<void> {
    const store = this.store;
    p.baseSeq = store.appliedSeq;
    try {
      const r = p.kind === "change"
        ? await this.client.request("op.apply", { doc: this.docId, op_id: p.opId, base_seq: p.baseSeq, op: p.op! })
        : await this.client.request(p.kind === "undo" ? "op.undo" : "op.redo", { doc: this.docId, op_id: p.opId });
      if (store.inflight?.opId !== p.opId) return;
      p.ackedSeq = r.seq;
      // The answer can be all there is of it: its `op.applied` lay inside what a new read took in.
      if (r.seq <= store.appliedSeq) {
        store.inflight = null;
        this.refresh();
        store.notify();
        this.afterAnswer();
      }
    } catch (e) {
      if (e instanceof OfflineError) return; // sent again after the next join
      if (store.inflight?.opId !== p.opId) return;
      this.dropOwn(e);
    }
  }

  /** Step 6: an error answer. What was unanswered and what waits is dropped; the server's presentation is shown. */
  private dropOwn(e: unknown): void {
    const store = this.store;
    const lost = store.waiting.length > 0 || store.inflight?.kind === "change";
    store.inflight = null;
    store.waiting = [];
    this.report(e);
    this.refresh();
    store.notify();
    this.settleAll(false);
    if (lost) this.events.emit({ type: "unsaved" });
    this.checkIdle();
  }

  private afterAnswer(): void {
    this.pump();
    this.checkIdle();
  }

  private checkIdle(): void {
    const s = this.store;
    if (!s.inflight && s.waiting.length === 0 && !s.draft) this.settleAll(true);
  }

  private settleAll(ok: boolean): void {
    const w = this.idle;
    this.idle = [];
    for (const f of w) f(ok);
  }

  /** Resolves when nothing is unanswered and nothing waits; false when the connection or the presentation was lost first. */
  settled(): Promise<boolean> {
    const s = this.store;
    this.flushDraft();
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

  /** Step 8: send what waits and let it be answered, then `op.undo` or `op.redo`. */
  async undoRedo(which: "undo" | "redo"): Promise<boolean> {
    const store = this.store;
    if (store.readOnly || !store.loaded || store.busy || this.state !== "joined") return false;
    if (!(await this.settled())) return false;
    if (store.inflight || this.state !== "joined" || store.readOnly) return false;
    const p: Inflight = { opId: this.newId(), op: null, baseSeq: store.appliedSeq, kind: which };
    store.inflight = p;
    store.notify();
    await this.send(p);
    return store.inflight === null || store.inflight.opId !== p.opId;
  }

  // Where the person is -------------------------------------------------------------------------------------

  setSlide(slide: SlideId): void {
    const store = this.store;
    if (store.slide === slide) return;
    this.flushDraft();
    store.slide = slide;
    store.slideIndex = Math.max(0, store.view.order.indexOf(slide));
    store.selection = [];
    store.editing = null;
    store.notify();
    this.reportPresence();
  }

  setSelection(ids: ShapeId[]): void {
    const store = this.store;
    if (sameIds(store.selection, ids)) return;
    store.selection = ids;
    if (store.editing && !ids.includes(store.editing.shape)) this.stopTyping();
    store.notify();
    this.reportPresence();
  }

  /** The person starts typing in a shape (or a cell). */
  startTyping(target: TextTarget): void {
    if (!this.editable) return;
    const store = this.store;
    this.flushDraft();
    store.editing = target;
    store.selection = [target.shape];
    store.notify();
    this.reportPresence();
  }

  /** Step 4: leaving the shape hands on what was typed. */
  stopTyping(): void {
    const store = this.store;
    this.flushDraft();
    if (!store.editing) return;
    store.editing = null;
    store.notify();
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
    if (this.state !== "joined" || this.disposed || s.preview) return;
    void this.client.request("session.presence", { slide: s.slide, shapes: [...s.selection], editing: s.editing ? s.editing.shape : null }).catch(() => {});
  }

  private setPresence(p: Presence): void {
    const store = this.store;
    store.adoptColor(p.user);
    if (isSlidesPresence(p)) {
      const was = store.users.find((u) => u.user.id === p.user.id);
      if (!was || !isSlidesPresence(was) || was.slide !== p.slide || was.editing !== p.editing || was.shapes.join() !== p.shapes.join()) store.bump(p.user.id, this.now());
    }
    const i = store.users.findIndex((u) => u.user.id === p.user.id);
    store.users = i >= 0 ? store.users.map((u, j) => (j === i ? p : u)) : [...store.users, p];
  }

  // Versions -----------------------------------------------------------------------------------------------------

  async openPreview(version: Version): Promise<void> {
    const store = this.store;
    try {
      const { info } = await this.client.request("slides.info", { doc: this.docId, version: version.id });
      const slides: SlideView[] = [];
      let seq = version.seq;
      for (;;) {
        const page = await this.client.request("slides.read", { doc: this.docId, from: slides.length, limit: PAGE_SIZE, version: version.id });
        seq = page.seq;
        slides.push(...page.slides);
        if (slides.length >= page.total || page.slides.length === 0) break;
      }
      store.preview = { doc: docFrom(slides), info, seq };
      store.previewVersion = { id: version.id, name: version.name, at: version.created_at, by: version.by?.name ?? null };
      this.stopTyping();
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

  placeOf(p: Presence): { slide: number } | null {
    if (!isSlidesPresence(p) || p.slide === null) return null;
    const i = this.store.view.order.indexOf(p.slide);
    return i < 0 ? null : { slide: i + 1 };
  }
}
