// Shared setup for the presentation tests: a fake server with a presentation
// and any number of people, each with a client, a SlidesStore and a
// SlidesSession joined to it, optionally over a transport that delays every
// message in each direction by a number of ticks, in order, so that people's
// own changes overlap other people's. Not used by the app itself.

import type { Account, MethodName, Methods, Notification, Role, SlideView } from "../protocol";
import { Client } from "../net/client";
import { FakeServer, type FakeOptions, type FakeTransport } from "../net/fake";
import { OfflineError, Emitter, type ConnectionState, type Transport } from "../net/transport";
import { placeholdersOf } from "../net/fakeSlides";
import { plainBody } from "../slides/text";
import type { AppError, SessionEvent } from "./shell";
import { SlidesSession } from "./slidesSession";
import { SlidesStore } from "./slidesStore";

type Item = { due: number; run: () => void };

/** One direction of a connection: messages leave in the order they came, each after its own delay. */
class Lane {
  private items: Item[] = [];
  push(due: number, run: () => void): void {
    this.items.push({ due, run });
  }
  /** Run what is due, in order; stops at the first that is not. */
  pump(now: number): boolean {
    let any = false;
    while (this.items.length && this.items[0]!.due <= now) {
      this.items.shift()!.run();
      any = true;
    }
    return any;
  }
  get size(): number {
    return this.items.length;
  }
}

export type DelayStats = { overlapped: number; delayed: number };

/** Wraps a transport: calls, answers and notifications each wait a random number of ticks, each direction in order. */
export class DelayedTransport implements Transport {
  private out = new Lane();
  private answers = new Lane();
  private notes = new Lane();
  private notifications = new Emitter<Notification>();
  private now = 0;

  constructor(readonly inner: FakeTransport, private readonly rand: () => number, private readonly max: number) {
    inner.onNotification((n) => this.notes.push(this.now + this.delay(), () => this.notifications.emit(n)));
  }

  private delay(): number {
    return Math.floor(this.rand() * (this.max + 1));
  }

  get state(): ConnectionState {
    return this.inner.state;
  }

  request<M extends MethodName>(method: M, params: Methods[M]["params"]): Promise<Methods[M]["result"]> {
    if (this.inner.state !== "open") return Promise.reject(new OfflineError());
    return new Promise((resolve, reject) => {
      this.out.push(this.now + this.delay(), () => {
        this.inner.request(method, params).then(
          (r) => this.answers.push(this.now + this.delay(), () => resolve(r)),
          (e: unknown) => this.answers.push(this.now + this.delay(), () => reject(e)),
        );
      });
    });
  }

  /** One tick: everything that is due is delivered. */
  tick(): boolean {
    this.now += 1;
    let any = false;
    for (let i = 0; i < 4; i++) {
      const a = this.out.pump(this.now);
      const b = this.answers.pump(this.now);
      const c = this.notes.pump(this.now);
      any = a || b || c || any;
    }
    return any;
  }

  get pending(): number {
    return this.out.size + this.answers.size + this.notes.size;
  }

  onNotification(handler: (n: Notification) => void): () => void {
    return this.notifications.on(handler);
  }

  onState(handler: (state: ConnectionState) => void): () => void {
    return this.inner.onState(handler);
  }

  close(): void {
    this.inner.close();
  }
}

// Node's, which the tests run in (the app's types do not name it).
declare const setImmediate: (fn: () => void) => unknown;
let slow = false;
const later = (): Promise<void> => new Promise((r) => (slow ? setTimeout(r, 1) : setImmediate(r)));

export type SPeer = {
  account: Account;
  transport: FakeTransport;
  delayed: DelayedTransport | null;
  client: Client;
  store: SlidesStore;
  session: SlidesSession;
  errors: AppError[];
  events: SessionEvent[];
};

export type SlidesEnv = {
  server: FakeServer;
  docId: string;
  owner: SPeer;
  peers: SPeer[];
  stats: DelayStats;
  add(name: string, role?: Role): Promise<SPeer>;
  /** One tick of every delayed connection, then let promises run. */
  step(): Promise<void>;
  /** Run until every peer has nothing unanswered, every message is delivered and all have the server's last change. */
  quiet(): Promise<void>;
  /** The server's presentation. */
  serverDoc(): import("../slides/model").SDoc;
};

export function rng(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** A slide with a title and a body text, as the tests start from. */
export function titledSlide(id: number, title: string, body = ""): SlideView {
  const shapes = placeholdersOf(2).map((s) => ({ ...s, text: s.id === 2 ? plainBody(title, { size: 40 }) : plainBody(body, { size: 28 }) }));
  return { id, layout: 2, notes: "", background: null, inherited: [], shapes };
}

export type EnvOptions = FakeOptions & { delay?: { rand: () => number; max: number }; slides?: SlideView[]; random?: () => number };

export async function makeSlidesEnv(options: EnvOptions = {}): Promise<SlidesEnv> {
  slow = (options.latencyMs ?? 0) > 0;
  const server = new FakeServer(options);
  const peers: SPeer[] = [];
  const stats: DelayStats = { overlapped: 0, delayed: 0 };
  const doc = { id: "" };

  const connect = async (account: Account): Promise<SPeer> => {
    const browser = server.signedInBrowser(account);
    const transport = server.connect(browser);
    const delayed = options.delay ? new DelayedTransport(transport, options.delay.rand, options.delay.max) : null;
    const client = new Client(delayed ?? transport);
    const store = new SlidesStore();
    let n = 0;
    const idRand = options.random ?? Math.random;
    const session = new SlidesSession(client, store, doc.id, undefined, () => `n${account.username}${String(++n).padStart(8, "0")}`, idRand);
    const errors: AppError[] = [];
    const events: SessionEvent[] = [];
    session.errors.on((e) => errors.push(e));
    session.events.on((e) => events.push(e));
    // Registered before the session's own handler: what the person has unanswered when someone else's change arrives.
    client.onNotification((note) => {
      if (note.method === "op.applied" && note.params.by.id !== client.user?.id && store.inflight !== null) stats.overlapped += 1;
    });
    session.start();
    const peer: SPeer = { account, transport, delayed, client, store, session, errors, events };
    peers.push(peer);
    for (let i = 0; i < 2000 && store.loadState === "loading"; i++) {
      for (const p of peers) p.delayed?.tick();
      await later();
    }
    for (let i = 0; i < 6; i++) await later();
    return peer;
  };

  const ownerAccount = server.auth.add({ username: "owner", displayName: "Owner", password: "test-password-1" });
  doc.id = server.createDoc("Deck", ownerAccount.id, "slides", "", undefined, options.slides ?? [titledSlide(256, "Welcome", "First point")]).id;
  const owner = await connect(ownerAccount);

  const step = async () => {
    for (const p of peers) if (p.delayed?.tick()) stats.delayed += 1;
    await later();
  };

  const quiet = async () => {
    for (let i = 0; i < 2000; i++) {
      await step();
      const seq = server.docs.get(doc.id)!.seq;
      const calm = peers.every((p) => p.store.unsaved === 0 && p.session.live && p.transport.state === "open" && p.store.appliedSeq === seq && (p.delayed?.pending ?? 0) === 0);
      if (calm) {
        for (let k = 0; k < 4; k++) await later();
        if (peers.every((p) => p.store.unsaved === 0 && p.store.appliedSeq === server.docs.get(doc.id)!.seq && (p.delayed?.pending ?? 0) === 0)) return;
      }
    }
  };

  return {
    server, docId: doc.id, owner, peers, stats,
    async add(name, role = "edit") {
      const account = server.auth.add({ username: name.toLowerCase(), displayName: name, password: "test-password-2" });
      const wb = server.docs.get(doc.id)!;
      wb.members.set(account.id, { account: account.id, username: account.username, display_name: name, role: role === "owner" ? "edit" : role, via_link: null, added_at: 1 });
      return connect(account);
    },
    step,
    quiet,
    serverDoc: () => server.docs.get(doc.id)!.slides!.doc,
  };
}
