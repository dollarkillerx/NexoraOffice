// The text steps of section 6 of protocol.md, in one place: join a Markdown
// document and read its text; keep at most one change unanswered and join
// whatever is typed meanwhile into one waiting change; move other people's
// changes through both; catch up with `text.changes` after a gap or a lost
// connection; fall back to reading the text again when it cannot; and keep
// the person's undo list. Every change the person makes goes through `edit`,
// the one place that checks the role. It fills a TextStore and knows nothing
// of React or the DOM.

import type { Notification, Notifications, Presence, Role, TextChange, Version } from "../protocol";
import { isTextPresence } from "../protocol";
import { OfflineError, RpcError } from "../net/transport";
import type { Client, ClientStatus } from "../net/client";
import { newOpId } from "../net/ids";
import { applyEdits, compose, endOfEdits, invert, mapPosition, normalize, transform, type Edit, type Selection } from "../text/ot";
import { SessionBase } from "./sessionBase";
import { TextStore, type Inflight } from "./textStore";

/** Behind by more than this many changes: read the text again instead of catching up. */
const MAX_CATCH_UP = 5000;
/** How many recent changes are kept to move other people's carets that were reported a little earlier. */
const RECENT = 1000;
const PRESENCE_DELAY_MS = 120;

type State = "idle" | "joining" | "joined" | "catching";

export class TextSession extends SessionBase<TextStore> {
  readonly kind = "markdown" as const;
  private state: State = "idle";
  private epoch = 0;
  private buffer: Notification[] = [];
  private unsubscribers: (() => void)[] = [];
  private recent: { seq: number; edits: Edit[] }[] = [];
  private presenceTimer: ReturnType<typeof setTimeout> | null = null;
  private disposed = false;
  /** While an input-method composition runs, changes from the server wait here (step 7), in `seq` order. */
  private holding = false;
  private held: TextChange[] = [];

  constructor(
    client: Client,
    store: TextStore,
    docId: string,
    private readonly now: () => number = () => Date.now(),
    private readonly newId: () => string = newOpId,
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

  // Connection ----------------------------------------------------------------

  private onStatus(status: ClientStatus): void {
    if (this.disposed) return;
    if (status === "ready") {
      void this.join();
      return;
    }
    this.state = "idle";
    this.epoch += 1;
    this.store.connection = status === "connecting" && this.store.loadState === "loading" ? "connecting" : "offline";
    this.store.notify();
  }

  /** Step 1 and, after a lost connection, step 6: join, then read the text or catch up with the changes. */
  private async join(): Promise<void> {
    const epoch = ++this.epoch;
    const store = this.store;
    this.state = "joining";
    this.buffer = [];
    try {
      const res = await this.client.request("session.join", { doc: this.docId });
      if (epoch !== this.epoch || this.disposed) return;
      if (res.doc.kind !== "markdown") {
        this.state = "idle";
        store.loadState = "failed";
        this.report(new RpcError({ code: -32005, message: "not a text document", data: { code: "invalid_op", reason: "wrong_kind" } }));
        store.notify();
        return;
      }
      store.me = this.client.user;
      store.role = res.role;
      store.title = res.doc.title;
      store.users = res.users;
      store.adoptColors(res.users);
      if (store.loaded) await this.catchUp(epoch);
      else await this.readText(epoch);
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

  /** The text is in step with the server: go live, apply what arrived meanwhile, send what is unanswered. */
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
      if (epoch !== this.epoch) return; // a gap among them started another catch-up
      this.handle(n);
    }
    if (epoch !== this.epoch || this.state !== "joined") return;
    this.sendInflight();
    this.pump();
    this.reportPresenceNow();
  }

  /** `text.read`: the whole text and its `seq`, replacing what is held (the first join, step 5, `doc.reset`). */
  private async readText(epoch: number): Promise<void> {
    const res = await this.client.request("text.read", { doc: this.docId });
    if (epoch !== this.epoch || this.disposed) return;
    const store = this.store;
    store.base = res.text;
    store.appliedSeq = res.seq;
    store.text = res.text;
    store.inflight = null;
    store.waiting = null;
    store.history.clear();
    store.loaded = true;
    store.externalVersion += 1;
    store.selection = clampSelection(store.selection, res.text.length);
    this.recent = [];
    this.held = [];
  }

  /** `text.changes` from the last `seq` applied until there is no more; the changes go through the same path as notifications. */
  private async catchUp(epoch: number): Promise<void> {
    let behind = 0;
    for (;;) {
      let res;
      try {
        res = await this.client.request("text.changes", { doc: this.docId, after_seq: this.lastSeq() });
      } catch (e) {
        if (e instanceof RpcError && e.kind === "conflict") return this.fallBack(epoch);
        throw e;
      }
      if (epoch !== this.epoch || this.disposed) return;
      behind += res.changes.length;
      if (behind > MAX_CATCH_UP) return this.fallBack(epoch);
      for (const c of res.changes) {
        if (c.seq === this.lastSeq() + 1) this.applyChange(c);
      }
      if (!res.more || res.changes.length === 0) return;
    }
  }

  /** The `seq` of the last change taken in, whether it is on screen yet or waits for a composition to end. */
  private lastSeq(): number {
    return this.held.length > 0 ? this.held[this.held.length - 1]!.seq : this.store.appliedSeq;
  }

  /**
   * Step 7: while the person composes with an input method, changes from the
   * server are not put on screen. They are kept in order and applied when
   * `holdRemote(false)` is called, after the composed text became an edit.
   */
  holdRemote(on: boolean): void {
    if (on) {
      this.holding = true;
      return;
    }
    this.holding = false;
    const queued = this.held;
    this.held = [];
    for (const c of queued) this.applyChange(c);
  }

  /** Step 5: what is on screen no longer follows from the server's text. Drop what is unanswered, read the text again, say so. */
  private async fallBack(epoch: number): Promise<void> {
    const store = this.store;
    const lost = store.inflight !== null || store.waiting !== null;
    await this.readText(epoch);
    if (epoch !== this.epoch || this.disposed) return;
    if (lost) this.events.emit({ type: "unsaved" });
  }

  // Notifications ----------------------------------------------------------------

  private onNotification(n: Notification): void {
    if (this.disposed || n.params.doc !== this.docId) return;
    if (this.state === "joining" || this.state === "catching") this.buffer.push(n);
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
        void this.onReset();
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

  private onApplied(p: Notifications["op.applied"]): void {
    if (p.op.type !== "edit") return;
    const last = this.lastSeq();
    if (p.seq <= last) return; // already included in what was read or caught up
    if (p.seq > last + 1) {
      // A gap: ask for the changes in between instead of joining again.
      this.buffer = [{ method: "op.applied", params: p }];
      void this.resync("changes");
      return;
    }
    this.applyChange({ seq: p.seq, op_id: p.op_id, by: p.by, op: p.op });
  }

  /** Read the text again (`doc.reset`, step 5) or catch up (a gap); notifications that arrive meanwhile wait. */
  private async resync(how: "reload" | "changes"): Promise<void> {
    const epoch = ++this.epoch;
    this.state = "catching";
    try {
      if (how === "reload") await this.fallBack(epoch);
      else await this.catchUp(epoch);
    } catch (e) {
      if (epoch !== this.epoch || this.disposed) return;
      this.state = "idle";
      if (!(e instanceof OfflineError)) this.report(e);
      return;
    }
    if (epoch !== this.epoch || this.disposed) return;
    this.finishSync();
  }

  private async onReset(): Promise<void> {
    // The text the person's unanswered changes were made on is gone.
    await this.resync("reload");
  }

  /** The role changed. A new role takes effect at once; `view` drops what was not confirmed; `null` takes the person out. */
  private onAccess(role: Role | null): void {
    const store = this.store;
    if (role === null) {
      store.role = null;
      store.loadState = "removed";
      this.state = "idle";
      this.epoch += 1;
      store.notify();
      this.events.emit({ type: "removed" });
      return;
    }
    if (role === store.role) return;
    store.role = role;
    store.notify();
    this.events.emit({ type: "role", role });
    if (role === "view" && (store.inflight || store.waiting)) void this.resync("reload");
  }

  // Applying changes ----------------------------------------------------------------

  /** Step 3 and 4: one change, in `seq` order, from the server (our own among them, told by `op_id`). */
  private applyChange(c: TextChange): void {
    const store = this.store;
    if (this.holding) {
      this.held.push(c);
      return;
    }
    const edits = c.op.edits;
    store.adoptColor(c.by);
    store.base = applyEdits(store.base, edits);
    store.appliedSeq = c.seq;
    this.recent.push({ seq: c.seq, edits });
    if (this.recent.length > RECENT) this.recent.shift();
    for (const [id, sel] of store.carets) {
      store.carets.set(id, { anchor: mapPosition(sel.anchor, edits), head: mapPosition(sel.head, edits) });
    }
    if (store.inflight && c.op_id === store.inflight.opId) {
      // Our own change: it is on screen already. What was typed meanwhile goes out next.
      store.inflight = null;
      store.notify();
      this.pump();
      return;
    }
    // Someone else's: move it through our unanswered change and our waiting one, and the other way round.
    let screen = edits;
    if (store.inflight) {
      const t = transform(edits, store.inflight.edits);
      store.inflight = { ...store.inflight, edits: t.secondMoved };
      screen = t.firstMoved;
    }
    if (store.waiting) {
      const t = transform(screen, store.waiting);
      const moved = t.secondMoved;
      store.waiting = moved.length > 0 ? moved : null;
      screen = t.firstMoved;
    }
    store.text = applyEdits(store.text, screen);
    store.selection = {
      anchor: mapPosition(store.selection.anchor, screen),
      head: mapPosition(store.selection.head, screen),
    };
    store.history.moveThrough(screen);
    store.externalVersion += 1;
    store.bump(c.by.id, this.now());
    store.notify();
  }

  // Making changes ----------------------------------------------------------------------

  /**
   * The person changed the text: `edits` are positions in the text on screen.
   * This is the one gate: a `view` role, a saved version on show, or a text
   * not yet loaded makes no change. Returns whether the change was taken.
   */
  edit(edits: readonly Edit[], selection?: Selection, from: "field" | "command" = "field"): boolean {
    const store = this.store;
    if (store.readOnly || !store.loaded) return false;
    const forward = normalize(edits);
    if (forward.length === 0) return true;
    store.history.record(forward, invert(store.text, forward), this.now());
    this.applyLocal(forward, selection, from);
    return true;
  }

  undo(): boolean {
    return this.step("undo");
  }

  redo(): boolean {
    return this.step("redo");
  }

  /** Undo or redo: take the next stored edit that still changes something, and send it as an ordinary edit. */
  private step(which: "undo" | "redo"): boolean {
    const store = this.store;
    if (store.readOnly || !store.loaded) return false;
    for (;;) {
      const edits = which === "undo" ? store.history.popUndo() : store.history.popRedo();
      if (!edits) return false;
      if (edits.length === 0) continue;
      const opposite = invert(store.text, edits);
      if (which === "undo") store.history.pushRedo(opposite);
      else store.history.pushUndo(opposite);
      const caret = endOfEdits(edits);
      this.applyLocal(edits, { anchor: caret, head: caret }, "command");
      return true;
    }
  }

  /** Put a change of the person's own on screen and in the waiting change, and send it when nothing is unanswered. */
  private applyLocal(edits: Edit[], selection: Selection | undefined, from: "field" | "command"): void {
    const store = this.store;
    store.text = applyEdits(store.text, edits);
    store.waiting = store.waiting ? compose(store.waiting, edits) : edits;
    if (store.waiting.length === 0) store.waiting = null;
    if (selection) store.selection = clampSelection(selection, store.text.length);
    else {
      store.selection = {
        anchor: mapPosition(store.selection.anchor, edits, true),
        head: mapPosition(store.selection.head, edits, true),
      };
    }
    // A change that did not come from the field (an undo, a toolbar button) has to be written to it.
    if (from === "command") store.externalVersion += 1;
    store.notify();
    this.pump();
    this.reportPresence();
  }

  /** Step 2: when nothing is unanswered, the waiting change becomes the unanswered one and is sent. */
  private pump(): void {
    const store = this.store;
    if (this.state !== "joined" || store.inflight || !store.waiting) return;
    store.inflight = { opId: this.newId(), edits: store.waiting, baseSeq: store.appliedSeq };
    store.waiting = null;
    this.sendInflight();
  }

  /** Send the unanswered change (again, after a reconnect, with its old `op_id` and the last `seq` applied). */
  private sendInflight(): void {
    const store = this.store;
    const p = store.inflight;
    if (!p || this.state !== "joined") return;
    p.baseSeq = store.appliedSeq;
    void this.send(p);
  }

  private async send(p: Inflight): Promise<void> {
    const epoch = this.epoch;
    try {
      await this.client.request("op.apply", { doc: this.docId, op_id: p.opId, base_seq: p.baseSeq, op: { type: "edit", edits: p.edits } });
    } catch (e) {
      if (e instanceof OfflineError) return; // sent again after the next join
      if (epoch !== this.epoch || this.disposed || this.store.inflight?.opId !== p.opId) return;
      // Step 5: the text on screen no longer follows from the server's.
      this.report(e);
      void this.resync("reload");
    }
  }

  /**
   * The caret was moved by hand, or the field's own selection changed: remember it and tell the others.
   * `fieldText` is the text the field holds when the selection was read. A selection read from a field that
   * does not show the text on screen (a command's change is not written to it yet, and its events still
   * carry the old caret) is positions in another text and is dropped: the store's selection is the truth.
   */
  setSelection(sel: Selection, fieldText: string): void {
    const store = this.store;
    if (fieldText !== store.shown) return;
    const max = store.shown.length;
    store.selection = clampSelection(sel, max);
    this.reportPresence();
  }

  // Presence ------------------------------------------------------------------------------

  /** Tell the others where the caret is (at most a few times a second). */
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
    const cursor = { anchor: s.toServer(s.selection.anchor), head: s.toServer(s.selection.head), seq: s.appliedSeq };
    void this.client.request("session.presence", { cursor }).catch(() => {});
  }

  /** Where a person's caret was reported, in positions of the server's text now. */
  private cursorPositions(p: Presence): Selection | null {
    if (!isTextPresence(p) || !p.cursor) return null;
    const c = p.cursor;
    const store = this.store;
    const oldest = this.recent[0]?.seq ?? store.appliedSeq + 1;
    if (c.seq > store.appliedSeq) return { anchor: clampPos(c.anchor, store.base.length), head: clampPos(c.head, store.base.length) };
    // Reported before changes we know of: move it through them.
    let anchor = c.anchor;
    let head = c.head;
    if (c.seq + 1 >= oldest) {
      for (const r of this.recent) {
        if (r.seq <= c.seq) continue;
        anchor = mapPosition(anchor, r.edits);
        head = mapPosition(head, r.edits);
      }
    }
    return { anchor: clampPos(anchor, store.base.length), head: clampPos(head, store.base.length) };
  }

  private setPresence(p: Presence): void {
    const store = this.store;
    const was = store.carets.get(p.user.id);
    const now = this.cursorPositions(p);
    if (now) store.carets.set(p.user.id, now);
    else store.carets.delete(p.user.id);
    if (now && (was?.anchor !== now.anchor || was?.head !== now.head)) store.bump(p.user.id, this.now());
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
      const now = this.cursorPositions(p);
      if (!now) continue;
      store.carets.set(p.user.id, now);
      const was = before.get(p.user.id);
      if (was && (was.anchor !== now.anchor || was.head !== now.head)) store.bump(p.user.id, this.now());
    }
    store.adoptColors(users);
  }

  // Versions ---------------------------------------------------------------------------------

  async openPreview(version: Version): Promise<void> {
    const store = this.store;
    try {
      const res = await this.client.request("text.read", { doc: this.docId, version: version.id });
      store.preview = { text: res.text, seq: res.seq };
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
    store.externalVersion += 1;
    store.notify();
  }

  placeOf(p: Presence): { line: number } | null {
    const c = this.store.carets.get(p.user.id);
    if (!c) return null;
    const at = Math.min(this.store.toScreen(c.head), this.store.text.length);
    let line = 1;
    for (let i = this.store.text.indexOf("\n"); i !== -1 && i < at; i = this.store.text.indexOf("\n", i + 1)) line++;
    return { line };
  }
}

function clampPos(p: number, max: number): number {
  return Math.max(0, Math.min(p, max));
}

function clampSelection(s: Selection, max: number): Selection {
  return { anchor: clampPos(s.anchor, max), head: clampPos(s.head, max) };
}
