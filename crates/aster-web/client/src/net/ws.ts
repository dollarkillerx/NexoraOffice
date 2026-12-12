// The WebSocket transport: one JSON-RPC message per text frame, reconnecting
// by itself with a growing, jittered delay. It only carries messages; the
// handshake (`session.hello`, `session.join`) belongs to the layers above,
// which redo it every time the state turns back to "open".

import type { MethodName, Methods, Notification } from "../protocol";
import { Emitter, OfflineError, RpcError, type ConnectionState, type Transport } from "./transport";

/** The part of the browser's WebSocket this file uses, so a test can stand in for it. */
export interface SocketLike {
  readyState: number;
  onopen: ((ev: unknown) => void) | null;
  onclose: ((ev: unknown) => void) | null;
  onerror: ((ev: unknown) => void) | null;
  onmessage: ((ev: { data: unknown }) => void) | null;
  send(data: string): void;
  close(): void;
}

export type SocketFactory = (url: string) => SocketLike;

const OPEN = 1;

/** Reconnect delay in ms for the n-th failed attempt (0-based): 0.5 s, 1 s, 2 s … up to 15 s, each cut by up to half at random. */
export function reconnectDelay(attempt: number, random: number): number {
  const base = Math.min(15_000, 500 * 2 ** Math.min(attempt, 10));
  return Math.round(base * (0.5 + 0.5 * random));
}

export type WebSocketOptions = {
  url: string;
  factory?: SocketFactory;
  random?: () => number;
  /** A request that gets no answer in this time drops the connection (a phone that slept leaves half-open sockets). */
  requestTimeoutMs?: number;
};

type Waiting = {
  resolve: (v: never) => void;
  reject: (e: Error) => void;
  timer: ReturnType<typeof setTimeout>;
};

export class WebSocketTransport implements Transport {
  state: ConnectionState = "connecting";
  private socket: SocketLike | null = null;
  private nextId = 1;
  private waiting = new Map<number, Waiting>();
  private notifications = new Emitter<Notification>();
  private states = new Emitter<ConnectionState>();
  private attempt = 0;
  private retryTimer: ReturnType<typeof setTimeout> | null = null;
  private closedByUs = false;
  private readonly opts: Required<Omit<WebSocketOptions, "url">> & { url: string };

  constructor(options: WebSocketOptions) {
    this.opts = {
      factory: (url) => new WebSocket(url) as unknown as SocketLike,
      random: Math.random,
      requestTimeoutMs: 20_000,
      ...options,
    };
    this.connect();
  }

  /** Try now instead of waiting for the retry timer: the network came back or the page became visible. */
  nudge(): void {
    if (this.state === "closed" && !this.closedByUs) {
      this.clearRetry();
      this.connect();
    }
  }

  private connect(): void {
    this.setState("connecting");
    let socket: SocketLike;
    try {
      socket = this.opts.factory(this.opts.url);
    } catch {
      this.scheduleRetry();
      return;
    }
    this.socket = socket;
    socket.onopen = () => {
      if (this.socket !== socket) return;
      this.attempt = 0;
      this.setState("open");
    };
    socket.onmessage = (ev) => {
      if (this.socket === socket && typeof ev.data === "string") this.receive(ev.data);
    };
    socket.onerror = () => {
      /* the close event that follows does the work */
    };
    socket.onclose = () => {
      if (this.socket !== socket) return;
      this.socket = null;
      this.failAll();
      if (!this.closedByUs) this.scheduleRetry();
      else this.setState("closed");
    };
  }

  private scheduleRetry(): void {
    this.setState("closed");
    const delay = reconnectDelay(this.attempt++, this.opts.random());
    this.retryTimer = setTimeout(() => {
      this.retryTimer = null;
      this.connect();
    }, delay);
  }

  private clearRetry(): void {
    if (this.retryTimer !== null) clearTimeout(this.retryTimer);
    this.retryTimer = null;
  }

  private setState(state: ConnectionState): void {
    if (this.state === state) return;
    this.state = state;
    this.states.emit(state);
  }

  private failAll(): void {
    const all = [...this.waiting.values()];
    this.waiting.clear();
    for (const w of all) {
      clearTimeout(w.timer);
      w.reject(new OfflineError("connection lost"));
    }
  }

  private receive(text: string): void {
    let msg: unknown;
    try {
      msg = JSON.parse(text);
    } catch {
      return;
    }
    if (!msg || typeof msg !== "object") return;
    const m = msg as { id?: unknown; result?: unknown; error?: unknown; method?: unknown; params?: unknown };
    if (typeof m.id === "number") {
      const w = this.waiting.get(m.id);
      if (!w) return;
      this.waiting.delete(m.id);
      clearTimeout(w.timer);
      if (m.error) w.reject(new RpcError(m.error as ConstructorParameters<typeof RpcError>[0]));
      else w.resolve(m.result as never);
    } else if (m.id === undefined && typeof m.method === "string") {
      this.notifications.emit({ method: m.method, params: m.params } as Notification);
    }
  }

  request<M extends MethodName>(method: M, params: Methods[M]["params"]): Promise<Methods[M]["result"]> {
    const socket = this.socket;
    if (!socket || socket.readyState !== OPEN || this.state !== "open") {
      return Promise.reject(new OfflineError());
    }
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        // No answer: the socket is probably dead. Closing it fails every waiting call and starts the retry.
        socket.close();
        this.waiting.delete(id);
        reject(new OfflineError("no answer"));
        if (this.socket === socket) {
          this.socket = null;
          this.failAll();
          if (!this.closedByUs) this.scheduleRetry();
        }
      }, this.opts.requestTimeoutMs);
      this.waiting.set(id, { resolve: resolve as (v: never) => void, reject, timer });
      try {
        socket.send(JSON.stringify({ jsonrpc: "2.0", id, method, params }));
      } catch {
        clearTimeout(timer);
        this.waiting.delete(id);
        reject(new OfflineError("send failed"));
      }
    });
  }

  onNotification(handler: (n: Notification) => void): () => void {
    return this.notifications.on(handler);
  }

  onState(handler: (state: ConnectionState) => void): () => void {
    return this.states.on(handler);
  }

  close(): void {
    this.closedByUs = true;
    this.clearRetry();
    const socket = this.socket;
    this.socket = null;
    this.failAll();
    socket?.close();
    this.setState("closed");
  }
}

/** The address of the server's WebSocket, on the same origin as the page. */
export function defaultSocketUrl(loc: { protocol: string; host: string }): string {
  return `${loc.protocol === "https:" ? "wss:" : "ws:"}//${loc.host}/ws`;
}
