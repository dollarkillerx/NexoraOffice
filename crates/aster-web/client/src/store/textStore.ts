// What the Markdown editor reads: the server's text, the person's own changes
// laid over it (one sent and not yet answered, one waiting to be sent), the
// caret and selection, other people's carets, and the undo list. No React and
// no DOM in here; TextSession fills it from the network and the component
// shows `shown` in a text field.

import type { Presence, TextCursor, User } from "../protocol";
import { isTextPresence } from "../protocol";
import { compose, invert, mapPosition, type Edit, type Selection } from "../text/ot";
import { UndoHistory } from "../text/history";
import { DocShell } from "./shell";

export type { Selection };

/** The change that was sent and has no `op.applied` yet. */
export type Inflight = { opId: string; edits: Edit[]; baseSeq: number };

/** A saved version on show: its text, read-only. */
export type TextPreview = { text: string; seq: number };

export class TextStore extends DocShell {
  /** True once the text has been read from the server. */
  loaded = false;
  /** The server's text as of `seq`. */
  base = "";
  appliedSeq = 0;
  /** The text on screen: `base` with `inflight` and `waiting` applied. */
  text = "";
  inflight: Inflight | null = null;
  /** What was typed since `inflight` was sent: positions are in the text after `inflight`. */
  waiting: Edit[] | null = null;
  selection: Selection = { anchor: 0, head: 0 };
  preview: TextPreview | null = null;
  readonly history = new UndoHistory();
  /** Counts the times a change from outside (not typed here) altered `text`, so the field knows to be written to. */
  externalVersion = 0;
  /** Where other people's carets are, in the server's text at `appliedSeq`, by user id. */
  carets = new Map<string, Selection>();

  get seq(): number {
    return this.appliedSeq;
  }

  get unsaved(): number {
    return (this.inflight ? 1 : 0) + (this.waiting ? 1 : 0);
  }

  get readOnly(): boolean {
    return this.preview !== null || !this.canEdit;
  }

  /** What the field shows: the text, or the saved version being looked at. */
  get shown(): string {
    return this.preview ? this.preview.text : this.text;
  }

  /** Everything the person did that the server has not confirmed, as one edit list on the server's text. */
  pending(): Edit[] {
    return compose(this.inflight?.edits ?? [], this.waiting ?? []);
  }

  /** A position in the text on screen, as it is in the server's text (what a report of the caret says). */
  toServer(pos: number): number {
    const pending = this.pending();
    return pending.length === 0 ? pos : mapPosition(pos, invert(this.base, pending));
  }

  /** A position in the server's text, as it is on screen. */
  toScreen(pos: number): number {
    const pending = this.pending();
    return pending.length === 0 ? pos : mapPosition(pos, pending);
  }

  /** Everyone else's caret and selection, in positions of the text on screen. */
  otherCarets(): { user: User; anchor: number; head: number }[] {
    if (this.preview) return [];
    const out: { user: User; anchor: number; head: number }[] = [];
    const seen = new Set<string>();
    for (const p of this.users) {
      if (p.user.id === this.me?.id || seen.has(p.user.id)) continue;
      const c = this.carets.get(p.user.id);
      if (!c) continue;
      seen.add(p.user.id);
      out.push({ user: p.user, anchor: this.toScreen(c.anchor), head: this.toScreen(c.head) });
    }
    return out;
  }

  /** The cursor of a presence, when it is a text one and has reported. */
  static cursorOf(p: Presence): TextCursor | null {
    return isTextPresence(p) ? p.cursor : null;
  }
}
