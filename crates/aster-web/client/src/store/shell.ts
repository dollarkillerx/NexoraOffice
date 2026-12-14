// What every kind of document shows the shared chrome: the title, who is in
// the document, the connection, the person's role, the saved versions and a
// preview of one. The sheet's DocStore and the Markdown TextStore both extend
// `DocShell`, and both sessions implement `DocSession`, so the top bar and
// the panels (versions, history, AI access, sharing, people) serve any kind
// without knowing the sheet or the text. No React and no DOM in here.

import type { DocKind, ErrorCode, ErrorReason, Presence, Role, User, Version } from "../protocol";
import type { Client } from "../net/client";
import type { Emitter } from "../net/transport";

/** What went wrong, for the interface to turn into a sentence in the person's language. */
export type AppError = { kind: ErrorCode | "offline" | "unknown"; reason?: ErrorReason; retryAfter?: number };

/** Things that happen to the person's access while the document is open. */
export type SessionEvent =
  | { type: "role"; role: Role }
  | { type: "removed" }
  /** Text documents: changes of the person's that were not confirmed were dropped (step 5 of the protocol). */
  | { type: "unsaved" };

export type Connection = "connecting" | "online" | "offline";
/** `removed`: the owner took this person's access away while the document was open. */
export type LoadState = "loading" | "ready" | "not_found" | "failed" | "removed";

/** A saved version on show instead of the live document. */
export type PreviewInfo = { id: string; name: string; at: number; by: string | null };

type Listener = () => void;

export abstract class DocShell {
  title = "";
  connection: Connection = "connecting";
  loadState: LoadState = "loading";
  me: User | null = null;
  /** What this person may do here, as the server last said (`session.join`, `access.changed`). */
  role: Role | null = null;
  users: Presence[] = [];
  /** When each other person last moved or wrote; their name tag shows for a few seconds after. */
  activity = new Map<string, number>();
  previewVersion: PreviewInfo | null = null;
  versionsTick = 0;

  private listeners = new Set<Listener>();
  private version = 0;

  subscribe = (l: Listener): (() => void) => {
    this.listeners.add(l);
    return () => {
      this.listeners.delete(l);
    };
  };

  getVersion = (): number => this.version;

  notify(): void {
    this.version += 1;
    for (const l of [...this.listeners]) l();
  }

  /** The number of the last change applied to the live document. */
  abstract get seq(): number;
  /** How many of this person's changes are not yet confirmed. */
  abstract get unsaved(): number;
  /** Nothing can be changed right now: a saved version is on show, the document is not loaded, or the role is `view`. */
  abstract get readOnly(): boolean;

  /** The role `view`: nothing that changes the document is offered, and the session sends no change. */
  get viewOnly(): boolean {
    return this.role === "view";
  }

  /** The person may change the document (role `edit` or `owner`), whether or not a saved version is on show. */
  get canEdit(): boolean {
    return this.loadState === "ready" && (this.role === "edit" || this.role === "owner");
  }

  /**
   * Colours belong to the room: take ours (and anyone's) from what the room
   * says, never from `session.hello`, which cannot know who else is here.
   */
  adoptColor(u: User): void {
    if (this.me && u.id === this.me.id && u.color !== this.me.color) this.me = { ...this.me, color: u.color };
  }

  adoptColors(users: { user: User }[]): void {
    for (const p of users) this.adoptColor(p.user);
  }

  /** A change by someone counts as activity: their tag shows where they wrote. */
  bump(userId: string, now = Date.now()): void {
    this.activity.set(userId, now);
  }
}

/** What the top bar and the panels need of a session, whatever the kind of document. */
export interface DocSession {
  readonly docId: string;
  readonly kind: DocKind;
  readonly client: Client;
  readonly errors: Emitter<AppError>;
  readonly events: Emitter<SessionEvent>;
  renameDoc(title: string): void;
  saveVersion(name: string): Promise<Version>;
  restoreVersion(version: string): Promise<void>;
  openPreview(version: Version): Promise<void>;
  closePreview(): void;
  /** Where a person is, for the people panel: a cell name or a line number. */
  placeOf(p: Presence): { cell: string } | { line: number } | { paragraph: number } | { slide: number } | null;
  dispose(): void;
}
