// Places in a Word document and where they go when the document changes.
// A place is a paragraph and a UTF-16 offset in its text.

import type { BlockId, WriterOp, WriterPos } from "../protocol";
import { mapPosition } from "../text/ot";

export type { WriterPos };

/** What the person has selected: where it started and where the caret is (the head may come first). */
export type WSelection = { anchor: WriterPos; head: WriterPos };

export const samePos = (a: WriterPos, b: WriterPos): boolean => a.block === b.block && a.at === b.at;
export const sameSel = (a: WSelection, b: WSelection): boolean => samePos(a.anchor, b.anchor) && samePos(a.head, b.head);
export const caretAt = (pos: WriterPos): WSelection => ({ anchor: pos, head: pos });
export const isCollapsed = (s: WSelection): boolean => samePos(s.anchor, s.head);

/**
 * Where a place goes when `op` was applied. `lenOf` says how long a
 * paragraph's text was before the change (for a join). A place in a paragraph
 * that a `remove` took away is not mapped: null, and the caller decides. With
 * `after` a place at the very spot where text is put in moves behind it.
 */
export function mapPos(pos: WriterPos, op: WriterOp, lenOf: (id: BlockId) => number, after = false): WriterPos | null {
  switch (op.type) {
    case "text":
      return pos.block === op.block ? { block: pos.block, at: mapPosition(pos.at, op.edits, after) } : pos;
    case "split":
      return pos.block === op.block && pos.at > op.at ? { block: op.id, at: pos.at - op.at } : pos;
    case "join":
      return pos.block === op.next ? { block: op.block, at: pos.at + lenOf(op.block) } : pos;
    case "remove":
      return op.blocks.includes(pos.block) ? null : pos;
    case "batch": {
      let cur: WriterPos | null = pos;
      for (const o of op.ops) {
        if (!cur) return null;
        cur = mapPos(cur, o, lenOf, after);
      }
      return cur;
    }
    default:
      return pos;
  }
}

/** A range [from, to) moved through text edits: both ends stay before text put in at them. A range left empty is null. */
export function mapRange(from: number, to: number, edits: readonly { at: number; del: number; ins: string }[]): { from: number; to: number } | null {
  const f = mapPosition(from, edits);
  const t = mapPosition(to, edits);
  return f < t ? { from: f, to: t } : null;
}
