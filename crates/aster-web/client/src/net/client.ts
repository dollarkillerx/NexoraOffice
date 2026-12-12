// The connection as the app uses it: a Transport plus the `session.hello`
// handshake, redone after every reconnect. Everything above this (the home
// page, the editor session) waits for "ready" and starts again on each new one.
// Who the person is does not come from here: the server knows it from the
// session cookie that came with the WebSocket, and `session.hello` only
// tells us.

import type { MethodName, Methods, Notification, User } from "../protocol";
import { Emitter, OfflineError, RpcError, type ConnectionState, type Transport } from "./transport";

export type ClientStatus = "connecting" | "ready" | "offline";

export class Client {
  status: ClientStatus = "connecting";
  user: User | null = null;
  /** Counts the times the connection became ready, so a listener can tell a reconnect from the first connect. */
  epoch = 0;
  private statusEmitter = new Emitter<ClientStatus>();
  private unauthorizedEmitter = new Emitter<void>();
  private unsubscribe: () => void;

  constructor(readonly transport: Transport) {
    this.unsubscribe = transport.onState((s) => this.onTransportState(s));
    this.onTransportState(transport.state);
  }

  private onTransportState(state: ConnectionState): void {
    if (state === "open") {
      this.setStatus("connecting");
      void this.hello();
    } else {
      this.user = null;
      this.setStatus(state === "connecting" && this.epoch === 0 ? "connecting" : "offline");
    }
  }

  private async hello(): Promise<void> {
    const transport = this.transport;
    try {
      const res = await transport.request("session.hello", {});
      if (transport.state !== "open") return;
      this.user = res.user;
      this.epoch += 1;
      this.setStatus("ready");
    } catch (e) {
      if (e instanceof OfflineError) return;
      // A socket opened without a valid session: the person has to sign in again.
      this.setStatus("offline");
      this.noteFailure(e);
    }
  }

  private setStatus(status: ClientStatus): void {
    if (this.status === status) return;
    this.status = status;
    this.statusEmitter.emit(status);
  }

  onStatus(handler: (s: ClientStatus) => void): () => void {
    return this.statusEmitter.on(handler);
  }

  onNotification(handler: (n: Notification) => void): () => void {
    return this.transport.onNotification(handler);
  }

  request<M extends MethodName>(method: M, params: Methods[M]["params"]): Promise<Methods[M]["result"]> {
    if (this.status !== "ready") return Promise.reject(new OfflineError());
    return this.transport.request(method, params).catch((e: unknown) => {
      this.noteFailure(e);
      throw e;
    });
  }

  /** Fires when any call was answered `unauthorized`: the session has ended and nothing on this connection will work again. */
  onUnauthorized(handler: () => void): () => void {
    return this.unauthorizedEmitter.on(handler);
  }

  private noteFailure(e: unknown): void {
    if (e instanceof RpcError && e.kind === "unauthorized") this.unauthorizedEmitter.emit();
  }

  /** The name changed on the server (`auth.guest`, `auth.update_profile`): say hello again, so everyone in the workbook sees it. */
  async refreshUser(): Promise<void> {
    if (this.status !== "ready") return;
    const res = await this.request("session.hello", {});
    this.user = res.user;
  }

  close(): void {
    this.unsubscribe();
    this.transport.close();
  }
}
