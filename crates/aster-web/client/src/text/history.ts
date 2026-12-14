// The person's own undo and redo for a text document. The server has none for
// text: this keeps, for each of the person's own changes, the edit that takes
// it back, and moves those edits through every change that arrives afterwards.
// Typing that follows on from the last change joins its entry, so one undo
// takes back a run of typing, not one letter. Pure; no DOM.

import { compose, transform, type Edit } from "./ot";

/** Where the last change of an entry left off, to tell whether the next one carries on from it. */
type Run = { kind: "type" | "back" | "forward"; at: number; end: number; time: number };

type Entry = { edits: Edit[]; run: Run | null };

const RUN_GAP_MS = 1000;
const MAX_ENTRIES = 200;
const MAX_TYPED = 30;

export class UndoHistory {
  private undoList: Entry[] = [];
  private redoList: Entry[] = [];

  get undoCount(): number {
    return this.undoList.length;
  }

  get redoCount(): number {
    return this.redoList.length;
  }

  clear(): void {
    this.undoList = [];
    this.redoList = [];
  }

  /** The person made a change: `forward` is what was done to the text, `inverse` (made on the text before it) takes it back. Clears redo. */
  record(forward: readonly Edit[], inverse: readonly Edit[], now: number): void {
    this.redoList = [];
    const run = runOf(forward, now);
    const top = this.undoList[this.undoList.length - 1];
    if (top?.run && run && carriesOn(top.run, run, forward[0]!, now)) {
      top.edits = compose(inverse, top.edits);
      top.run = nextRun(top.run, run);
      return;
    }
    this.undoList.push({ edits: [...inverse], run });
    if (this.undoList.length > MAX_ENTRIES) this.undoList.shift();
  }

  /** What takes back the latest change, valid on the text as it is now; null when there is nothing to undo. */
  popUndo(): Edit[] | null {
    return this.undoList.pop()?.edits ?? null;
  }

  popRedo(): Edit[] | null {
    return this.redoList.pop()?.edits ?? null;
  }

  /** After an undo: the edit that puts the change back. */
  pushRedo(edits: Edit[]): void {
    this.redoList.push({ edits, run: null });
  }

  /** After a redo: the edit that takes it back again. Does not clear redo. */
  pushUndo(edits: Edit[]): void {
    this.undoList.push({ edits, run: null });
  }

  /** Someone else's change arrived (positions in the text as it is now): move every stored edit through it. */
  moveThrough(remote: readonly Edit[]): void {
    for (const list of [this.undoList, this.redoList]) {
      let cur = [...remote];
      for (let i = list.length - 1; i >= 0; i--) {
        const entry = list[i]!;
        const moved = transform(cur, entry.edits);
        entry.edits = moved.secondMoved;
        entry.run = null;
        cur = moved.firstMoved;
      }
    }
  }

  /** The caret was moved by hand: the next change starts an entry of its own. */
  breakRun(): void {
    for (const e of this.undoList) e.run = null;
  }
}

/** Typing, or deleting backwards or forwards, as a run; null for any other change. */
function runOf(forward: readonly Edit[], now: number): Run | null {
  if (forward.length !== 1) return null;
  const e = forward[0]!;
  if (e.del === 0 && e.ins !== "" && e.ins.length <= MAX_TYPED && !e.ins.includes("\n")) {
    return { kind: "type", at: e.at, end: e.at + e.ins.length, time: now };
  }
  if (e.ins === "" && e.del > 0 && e.del <= 2) return { kind: "back", at: e.at, end: e.at, time: now };
  return null;
}

function carriesOn(prev: Run, next: Run, e: Edit, now: number): boolean {
  if (now - prev.time > RUN_GAP_MS || prev.kind !== next.kind) return false;
  if (next.kind === "type") return e.at === prev.end;
  // Deleting backwards ends where the last deletion began; deleting forwards stays at the same place.
  return e.at + e.del === prev.at || e.at === prev.at;
}

function nextRun(prev: Run, next: Run): Run {
  if (next.kind === "type") return { kind: "type", at: prev.at, end: next.end, time: next.time };
  return { kind: "back", at: next.at, end: next.at, time: next.time };
}
