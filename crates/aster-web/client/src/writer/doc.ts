// A Word document as the client holds it: the body's blocks in order, tables
// with the blocks of their cells, and an index from block id to where the block
// is. Paragraph views are replaced, never edited in place, so a view that was
// drawn can be told from a changed one by identity; `rev` says when each block
// last changed, which is what the drawing code compares. No DOM here.

import type { BlockId, BlockView, Look, ParaView, TableView } from "../protocol";

/** Where a block is: the list it stands in (the body or one cell) and the table that cell belongs to. */
export type Loc = { block: BlockView; list: BlockView[]; table: BlockId | null };

export class WriterDoc {
  body: BlockView[] = [];
  private index = new Map<BlockId, Loc>();
  /** The `version` at which each block last changed. */
  readonly rev = new Map<BlockId, number>();
  version = 0;
  /** Ids of blocks changed since `takeTouched`. */
  private touchedIds = new Set<BlockId>();

  static from(blocks: readonly BlockView[]): WriterDoc {
    const d = new WriterDoc();
    d.body = blocks.map((b) => structuredClone(b));
    for (const b of d.body) d.register(b, d.body, null);
    d.touchedIds.clear();
    return d;
  }

  clone(): WriterDoc {
    return WriterDoc.from(this.body);
  }

  // Reading -----------------------------------------------------------------------------

  has(id: BlockId): boolean {
    return this.index.has(id);
  }

  get(id: BlockId): BlockView | undefined {
    return this.index.get(id)?.block;
  }

  para(id: BlockId): ParaView | undefined {
    const b = this.index.get(id)?.block;
    return b?.type === "p" ? b : undefined;
  }

  table(id: BlockId): TableView | undefined {
    const b = this.index.get(id)?.block;
    return b?.type === "table" ? b : undefined;
  }

  locOf(id: BlockId): Loc | undefined {
    return this.index.get(id);
  }

  /** The block's neighbours in its own list, or null. */
  prevOf(id: BlockId): BlockView | null {
    const loc = this.index.get(id);
    if (!loc) return null;
    const i = loc.list.indexOf(loc.block);
    return i > 0 ? loc.list[i - 1]! : null;
  }

  nextOf(id: BlockId): BlockView | null {
    const loc = this.index.get(id);
    if (!loc) return null;
    const i = loc.list.indexOf(loc.block);
    return i >= 0 && i + 1 < loc.list.length ? loc.list[i + 1]! : null;
  }

  /** The block of the body that holds this one (the block itself when it is in the body). */
  topOf(id: BlockId): BlockView | undefined {
    let loc = this.index.get(id);
    while (loc && loc.table !== null) loc = this.index.get(loc.table);
    return loc?.block;
  }

  get size(): number {
    return this.index.size;
  }

  /** Every paragraph in reading order, table cells included. */
  *paragraphs(): Generator<ParaView> {
    function* walk(list: readonly BlockView[]): Generator<ParaView> {
      for (const b of list) {
        if (b.type === "p") yield b;
        else for (const row of b.rows) for (const cell of row.cells) yield* walk(cell.blocks);
      }
    }
    yield* walk(this.body);
  }

  paragraphIds(): BlockId[] {
    const out: BlockId[] = [];
    for (const p of this.paragraphs()) out.push(p.id);
    return out;
  }

  /** The look the document's ordinary paragraphs have: the first plain paragraph's, else an empty one. */
  defaultLook(): Look {
    for (const p of this.paragraphs()) if (!p.heading && !p.list) return { ...p.look };
    return {};
  }

  // Changes ------------------------------------------------------------------------------

  private register(b: BlockView, list: BlockView[], table: BlockId | null): void {
    this.index.set(b.id, { block: b, list, table });
    this.bump(b.id);
    if (b.type === "table") {
      for (const row of b.rows) for (const cell of row.cells) for (const c of cell.blocks) this.register(c, cell.blocks, b.id);
    }
  }

  private unregister(b: BlockView): void {
    this.index.delete(b.id);
    this.rev.delete(b.id);
    this.touchedIds.delete(b.id);
    if (b.type === "table") for (const row of b.rows) for (const cell of row.cells) for (const c of cell.blocks) this.unregister(c);
  }

  private bump(id: BlockId): void {
    this.rev.set(id, ++this.version);
    this.touchedIds.add(id);
  }

  /** Note that a block changed without replacing it (a table whose rows or columns were edited in place). */
  touch(id: BlockId): void {
    if (this.index.has(id)) this.bump(id);
  }

  /** Put a new view in the place of the block with the same id. For a table the blocks inside are indexed again. */
  replace(view: BlockView): boolean {
    const loc = this.index.get(view.id);
    if (!loc) return false;
    const i = loc.list.indexOf(loc.block);
    if (i < 0) return false;
    if (loc.block.type === "table") this.unregister(loc.block);
    loc.list[i] = view;
    this.register(view, loc.list, loc.table);
    return true;
  }

  /** Put blocks into a list. `table` is the table whose cell the list is, null for the body. */
  insertInto(list: BlockView[], table: BlockId | null, at: number, blocks: BlockView[]): void {
    list.splice(at, 0, ...blocks);
    for (const b of blocks) this.register(b, list, table);
  }

  insertAfter(ref: BlockId, blocks: BlockView[]): boolean {
    const loc = this.index.get(ref);
    if (!loc) return false;
    this.insertInto(loc.list, loc.table, loc.list.indexOf(loc.block) + 1, blocks);
    return true;
  }

  insertBefore(ref: BlockId, blocks: BlockView[]): boolean {
    const loc = this.index.get(ref);
    if (!loc) return false;
    this.insertInto(loc.list, loc.table, loc.list.indexOf(loc.block), blocks);
    return true;
  }

  /** Take a block out, with the blocks inside it; returns it. */
  remove(id: BlockId): BlockView | undefined {
    const loc = this.index.get(id);
    if (!loc) return undefined;
    const i = loc.list.indexOf(loc.block);
    if (i >= 0) loc.list.splice(i, 1);
    this.unregister(loc.block);
    return loc.block;
  }

  /** The ids changed since the last call, those still in the document. */
  takeTouched(): BlockId[] {
    const out = [...this.touchedIds].filter((id) => this.index.has(id));
    this.touchedIds.clear();
    return out;
  }
}

/** The ids of a block and of every block inside it. */
export function idsIn(b: BlockView): BlockId[] {
  if (b.type === "p") return [b.id];
  const out: BlockId[] = [b.id];
  for (const row of b.rows) for (const cell of row.cells) for (const c of cell.blocks) out.push(...idsIn(c));
  return out;
}

export function emptyParagraph(id: BlockId, look: Look): ParaView {
  return { id, type: "p", look: { ...look }, spans: [] };
}
