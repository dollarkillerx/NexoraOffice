// The connection as the app uses it: a Transport plus the `session.hello`
// handshake, redone after every reconnect. Everything above this (the home
// page, the editor session) waits for "ready" and starts again on each new one.

import type { MethodName, Methods, Notification, User } from "../protocol";
import { Emitter, OfflineError, type ConnectionState, type Transport } from "./transport";

export type ClientStatus = "connecting" | "ready" | "offline";

export type Identity = { clientId: string; name: string };

export class Client {
  status: ClientStatus = "connecting";
  user: User | null = null;
  /** Counts the times the connection became ready, so a listener can tell a reconnect from the first connect. */
  epoch = 0;
  private statusEmitter = new Emitter<ClientStatus>();
  private unsubscribe: () => void;
  private identity: Identity;

  constructor(
    readonly transport: Transport,
    identity: Identity,
  ) {
    this.identity = identity;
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
      const res = await transport.request("session.hello", {
        client_id: this.identity.clientId,
        name: this.identity.name,
      });
      if (transport.state !== "open") return;
      this.user = res.user;
      this.epoch += 1;
      this.setStatus("ready");
    } catch (e) {
      // A refused hello (a bad name) leaves the person offline; the name
      // form validates first, so this is a server problem worth showing.
      if (!(e instanceof OfflineError)) this.setStatus("offline");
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
    return this.transport.request(method, params);
  }

  /** The person changed their name: say hello again so everyone sees it. */
  async rename(name: string): Promise<void> {
    this.identity = { ...this.identity, name };
    if (this.status === "ready") {
      const res = await this.transport.request("session.hello", {
        client_id: this.identity.clientId,
        name,
      });
      this.user = res.user;
    }
  }

  close(): void {
    this.unsubscribe();
    this.transport.close();
  }
}
