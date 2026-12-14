// What the session of any kind of document does the same way: report an error
// in the person's terms, rename the document, save and restore versions, and
// turn the role gate into the server's own answer. The sheet Session and the
// TextSession extend it and add what only their kind needs.

import type { DocKind, Presence, Version } from "../protocol";
import { Emitter, OfflineError, RpcError } from "../net/transport";
import type { Client } from "../net/client";
import type { AppError, DocSession, DocShell, SessionEvent } from "./shell";

/** What the server answers to a change that needs more than the person's role; also what the gate itself answers. */
export function readOnlyError(): RpcError {
  return new RpcError({ code: -32003, message: "this needs the edit role", data: { code: "forbidden", reason: "read_only" } });
}

export abstract class SessionBase<S extends DocShell> implements DocSession {
  readonly errors = new Emitter<AppError>();
  readonly events = new Emitter<SessionEvent>();
  abstract readonly kind: DocKind;

  constructor(
    readonly client: Client,
    readonly store: S,
    readonly docId: string,
  ) {}

  abstract openPreview(version: Version): Promise<void>;
  abstract closePreview(): void;
  abstract placeOf(p: Presence): { cell: string } | { line: number } | { paragraph: number } | { slide: number } | null;
  abstract dispose(): void;

  protected report(e: unknown): void {
    if (e instanceof OfflineError) this.errors.emit({ kind: "offline" });
    else if (e instanceof RpcError) {
      this.errors.emit({
        kind: e.kind ?? "unknown",
        ...(e.reason ? { reason: e.reason } : {}),
        ...(e.retryAfter !== undefined ? { retryAfter: e.retryAfter } : {}),
      });
    } else this.errors.emit({ kind: "unknown" });
  }

  /** Rename the document; refused here, with the server's own answer, when the role is `view`. */
  renameDoc(title: string): void {
    const store = this.store;
    if (!store.canEdit) {
      this.report(readOnlyError());
      return;
    }
    const previous = store.title;
    store.title = title;
    store.notify();
    this.client.request("doc.rename", { doc: this.docId, title }).catch((e: unknown) => {
      store.title = previous;
      store.notify();
      this.report(e);
    });
  }

  /** Save a named version. Rejects with a `read_only` answer when the role is `view`; no call is made. */
  async saveVersion(name: string): Promise<Version> {
    if (!this.store.canEdit) throw readOnlyError();
    return (await this.client.request("version.create", { doc: this.docId, name })).version;
  }

  /** Put a saved version back. Rejects with a `read_only` answer when the role is `view`; no call is made. */
  async restoreVersion(version: string): Promise<void> {
    if (!this.store.canEdit) throw readOnlyError();
    this.closePreview();
    await this.client.request("version.restore", { doc: this.docId, version });
  }
}
