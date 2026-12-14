// What the Word editor reads: the blocks as they are on screen (the server's
// with the person's unanswered and waiting changes laid over them), the
// person's selection, other people's carets, and the state of the change in
// flight. No React and no DOM in here; WriterSession fills it from the network
// and the editor draws it.

import type { LookPatch, User, WriterInfo, WriterOp } from "../protocol";
import type { WSelection } from "../writer/position";
import type { WriterPos } from "../protocol";
import { WriterDoc } from "../writer/doc";
import { DocShell } from "./shell";

/** The change that was sent and has no answer yet. */
export type Inflight = {
  opId: string;
  /** What the change is made of, as members of a batch; moved as other people's changes arrive. */
  ops: WriterOp[];
  baseSeq: number;
  kind: "change" | "undo" | "redo";
  /** Whether the document on screen already shows its effect (not after the document was read again). */
  shown: boolean;
  /** The `seq` the answer to `op.apply` gave, once it came. */
  ackedSeq?: number;
};

/** A saved version on show: its blocks, read-only. */
export type WriterPreview = { doc: WriterDoc; info: WriterInfo; seq: number };

export class WriterStore extends DocShell {
  loaded = false;
  info: WriterInfo | null = null;
  /** The blocks on screen. */
  doc = new WriterDoc();
  appliedSeq = 0;
  inflight: Inflight | null = null;
  /** What was done since `inflight` was sent, in order; one change when sent. */
  waiting: WriterOp[] = [];
  selection: WSelection | null = null;
  /** Where other people's carets are, in the blocks on screen, by user id. */
  carets = new Map<string, WSelection>();
  preview: WriterPreview | null = null;
  /** The look the next typed text gets, set by a command at a bare caret. */
  typingLook: { pos: WriterPos; set: LookPatch } | null = null;

  get seq(): number {
    return this.appliedSeq;
  }

  get unsaved(): number {
    return (this.inflight ? 1 : 0) + (this.waiting.length > 0 ? 1 : 0);
  }

  /** An undo or redo is on its way: the editor takes no input until it is answered. */
  get busy(): boolean {
    return this.inflight !== null && this.inflight.kind !== "change";
  }

  get readOnly(): boolean {
    return this.preview !== null || !this.canEdit;
  }

  /** Everyone else's caret and selection, in the blocks on screen. */
  otherCarets(): { user: User; sel: WSelection }[] {
    if (this.preview) return [];
    const out: { user: User; sel: WSelection }[] = [];
    const seen = new Set<string>();
    for (const p of this.users) {
      if (p.user.id === this.me?.id || seen.has(p.user.id)) continue;
      const sel = this.carets.get(p.user.id);
      if (!sel) continue;
      seen.add(p.user.id);
      out.push({ user: p.user, sel });
    }
    return out;
  }

  /** The document the editor draws: the saved version on show, or the live one. */
  get shown(): WriterDoc {
    return this.preview ? this.preview.doc : this.doc;
  }

  get shownInfo(): WriterInfo | null {
    return this.preview ? this.preview.info : this.info;
  }
}
