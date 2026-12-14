// What a client does with a change of someone else's that names a block its
// own unanswered or waiting changes name too (step 3 of "A Word document" in
// section 6 of protocol.md): when both sides only made `text`, `look` and `para`
// changes to the paragraph, each side's changes are moved through the other's,
// as the server does. Pure functions on lists of changes; no document, no DOM.

import type { BlockId, WriterOp } from "../protocol";
import { normalize, transform } from "../text/ot";
import { mapRange } from "./position";

export type Member = Exclude<WriterOp, { type: "batch" }>;

export const flatten = (op: WriterOp): Member[] => (op.type === "batch" ? op.ops.flatMap(flatten) : [op]);

/** Which blocks a list of changes names, and whether it names each one only with `text`, `look` and `para`. */
export function namedBlocks(ops: readonly WriterOp[]): Map<BlockId, boolean> {
  const out = new Map<BlockId, boolean>();
  const name = (id: BlockId, plain: boolean) => out.set(id, (out.get(id) ?? true) && plain);
  for (const o of ops.flatMap(flatten)) {
    switch (o.type) {
      case "text": case "look": name(o.block, true); break;
      case "para": for (const id of o.blocks) name(id, true); break;
      case "split": name(o.block, false); name(o.id, false); break;
      case "join": name(o.block, false); name(o.next, false); break;
      case "remove": for (const id of o.blocks) name(id, false); break;
      case "rows": case "columns": name(o.table, false); break;
      case "add": for (const b of o.blocks) name(b.id, false); break;
    }
  }
  return out;
}

/** The members of a change that name one block. */
export function membersOn(op: WriterOp, block: BlockId): Member[] {
  return flatten(op).filter((m) => {
    switch (m.type) {
      case "text": case "look": return m.block === block;
      case "para": return m.blocks.includes(block);
      case "split": return m.block === block || m.id === block;
      case "join": return m.block === block || m.next === block;
      case "remove": return m.blocks.includes(block);
      case "rows": case "columns": return m.table === block;
      case "add": return m.blocks.some((b) => b.id === block);
    }
  });
}

/** Whether a change touches the block in no way but `text`, `look` and `para`. */
export function onlyPlain(op: WriterOp, block: BlockId): boolean {
  return membersOn(op, block).every((m) => m.type === "text" || m.type === "look" || m.type === "para");
}

/**
 * Move our own changes to one paragraph and the other's through each other.
 * `groups` are our changes in order as lists of members (the unanswered
 * change's, then the waiting ones, which together are one chain); only the
 * members that name `block` are looked at. The result is the groups with our
 * members moved (those left with nothing are dropped) and what to do to what
 * is on screen, which already shows ours.
 */
export function mergeOwn(groups: readonly (readonly WriterOp[])[], block: BlockId, others: readonly Member[]): { groups: WriterOp[][]; apply: WriterOp[] } {
  let mine: ({ g: number; op: WriterOp } | null)[] = groups.flatMap((ops, g) => ops.map((op) => ({ g, op })));
  const apply: WriterOp[] = [];
  const isOn = (m: { op: WriterOp } | null): m is { g: number; op: Extract<WriterOp, { type: "text" | "look" }> } =>
    m !== null && (m.op.type === "text" || m.op.type === "look") && m.op.block === block;
  for (const o of others) {
    if (o.type === "text") {
      let e = normalize(o.edits);
      mine = mine.map((m) => {
        if (!isOn(m)) return m;
        const op = m.op;
        if (op.type === "text") {
          const t = transform(e, normalize(op.edits));
          e = t.firstMoved;
          return t.secondMoved.length > 0 ? { g: m.g, op: { ...op, edits: t.secondMoved } } : null;
        }
        const r = mapRange(op.from, op.to, e);
        return r ? { g: m.g, op: { ...op, from: r.from, to: r.to } } : null;
      });
      if (e.length > 0) apply.push({ type: "text", block, edits: e });
    } else if (o.type === "look") {
      let range: { from: number; to: number } | null = { from: o.from, to: o.to };
      for (const m of mine) {
        if (range && isOn(m) && m.op.type === "text") range = mapRange(range.from, range.to, m.op.edits);
      }
      if (range) apply.push({ ...o, from: range.from, to: range.to });
    } else if (o.type === "para") {
      apply.push({ type: "para", blocks: [block], set: o.set });
    }
  }
  const out: WriterOp[][] = groups.map(() => []);
  for (const m of mine) if (m) out[m.g]!.push(m.op);
  return { groups: out, apply };
}
