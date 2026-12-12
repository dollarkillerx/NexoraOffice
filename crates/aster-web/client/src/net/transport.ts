// What the rest of the client knows about the network: a Transport sends a
// request and gets a promise, hands on notifications, and says whether it is
// connected. The WebSocket and the in-memory fake server both implement it.

import type { ErrorCode, ErrorReason, MethodName, Methods, Notification, RpcErrorBody } from "../protocol";

export type ConnectionState = "connecting" | "open" | "closed";

export interface Transport {
  readonly state: ConnectionState;
  /** Rejects with an RpcError when the server answers an error, with an OfflineError when the connection is not there. */
  request<M extends MethodName>(method: M, params: Methods[M]["params"]): Promise<Methods[M]["result"]>;
  onNotification(handler: (n: Notification) => void): () => void;
  /** Called for every change of state, never with the state it is already in. */
  onState(handler: (state: ConnectionState) => void): () => void;
  close(): void;
}

/** The server answered with an error. */
export class RpcError extends Error {
  readonly code: number;
  readonly data: RpcErrorBody["data"];

  constructor(body: RpcErrorBody) {
    super(body.message);
    this.name = "RpcError";
    this.code = body.code;
    this.data = body.data;
  }

  get kind(): ErrorCode | undefined {
    return this.data?.code;
  }

  get reason(): ErrorReason | undefined {
    return this.data?.reason;
  }

  /** Seconds to wait before trying again, when the server says so (`too_many_attempts`). */
  get retryAfter(): number | undefined {
    return this.data?.retry_after;
  }
}

/** The request could not be answered because the connection is down or went down. The request may or may not have reached the server. */
export class OfflineError extends Error {
  constructor(message = "not connected") {
    super(message);
    this.name = "OfflineError";
  }
}

/** Handlers kept in a set, with the unsubscribe function every `on…` method returns. */
export class Emitter<T> {
  private handlers = new Set<(value: T) => void>();

  on(handler: (value: T) => void): () => void {
    this.handlers.add(handler);
    return () => {
      this.handlers.delete(handler);
    };
  }

  emit(value: T): void {
    for (const h of [...this.handlers]) h(value);
  }
}
