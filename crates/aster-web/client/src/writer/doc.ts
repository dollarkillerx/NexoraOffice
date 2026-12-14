// A Word document as the client holds it: the body's blocks in order, tables
// with the blocks of their cells, and an index from block id to where the block
// is. Block views are immutable values: a change puts a new view in the place of
// the old one, and a document made from another (`fork`) shares every view that
// has not changed. A table's rows, cells and lists are arrays inside the view,
// so the first change inside a table of a document makes that document a copy
// of the table (`own`) and leaves the shared one as it was. A drawn block is
// told from a changed one by the identity of its view; no DOM here.

import type { BlockId, BlockView, Look, ParaView, TableView } from "../protocol";

/** Where a block is: the list it stands in (the body or one cell) and the table that cell belongs to. */
export type Loc = { block: BlockView; list: BlockView[]; table: BlockId | null };

/** The table a copy was made from (a copy made only to change a cell inside it is the same table to the drawing code). */
const origins = new WeakMap<TableView, TableView>();
export const tableOrigin = (t: TableView): TableView => origins.get(t) ?? t;

export class WriterDoc {
  body: BlockView[] = [];
  private index = new Map<BlockId, Loc>();
  /** The table views this document made copies of, which it may change in place. */
  private owned = new Set<TableView>();
  /** Ids of blocks changed since `takeTouched`. */
  private touchedIds = new Set<BlockId>();

  static from(blocks: readonly BlockView[]): WriterDoc {
    const d = new WriterDoc();
    d.body = blocks.slice();
    for (const b of d.body) d.register(b, d.body, null);
    d.touchedIds.clear();
    return d;
  }

  /** A document of its own that shares every view with this one. The cost is the number of blocks, not their size. */
  fork(): WriterDoc {
    return WriterDoc.from(this.body);
  }

  clone(): WriterDoc {
    return this.fork();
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
    this.touchedIds.add(b.id);
    if (b.type === "table") {
      for (const row of b.rows) for (const cell of row.cells) for (const c of cell.blocks) this.register(c, cell.blocks, b.id);
    }
  }

  private unregister(b: BlockView): void {
    this.index.delete(b.id);
    this.touchedIds.delete(b.id);
    if (b.type === "table") for (const row of b.rows) for (const cell of row.cells) for (const c of cell.blocks) this.unregister(c);
  }

  /**
   * Make the lists of the tables that hold this block this document's own,
   * so they can be changed in place. Call it before reading `locOf` for a
   * change; the lists of a table that was owned already stay the same.
   */
  own(id: BlockId): void {
    const chain: BlockId[] = [];
    let loc = this.index.get(id);
    while (loc && loc.table !== null) {
      chain.push(loc.table);
      loc = this.index.get(loc.table);
    }
    for (let i = chain.length - 1; i >= 0; i--) this.ownTable(chain[i]!);
  }

  private ownTable(id: BlockId): void {
    const loc = this.index.get(id);
    if (!loc || loc.block.type !== "table" || this.owned.has(loc.block)) return;
    const view = loc.block;
    const copy: TableView = { ...view, rows: view.rows.map((r) => ({ ...r, cells: r.cells.map((c) => ({ ...c, blocks: [...c.blocks] })) })) };
    origins.set(copy, tableOrigin(view));
    this.owned.add(copy);
    const at = loc.list.indexOf(view);
    if (at >= 0) loc.list[at] = copy;
    this.index.set(id, { block: copy, list: loc.list, table: loc.table });
    // The blocks directly in its cells are now in the copy's lists (the blocks themselves are the same views).
    for (const row of copy.rows) for (const cell of row.cells) for (const c of cell.blocks) this.index.set(c.id, { block: c, list: cell.blocks, table: id });
  }

  /** Note that a block changed without a new value (the drawing code draws it again): a copy of its view takes its place. */
  touch(id: BlockId): void {
    const b = this.get(id);
    if (b) this.replace({ ...b } as BlockView);
  }

  /** Put a new view in the place of the block with the same id. For a table the blocks inside are indexed again. */
  replace(view: BlockView): boolean {
    this.own(view.id);
    const loc = this.index.get(view.id);
    if (!loc) return false;
    const i = loc.list.indexOf(loc.block);
    if (i < 0) return false;
    if (loc.block.type === "table") this.unregister(loc.block);
    loc.list[i] = view;
    this.register(view, loc.list, loc.table);
    return true;
  }

  /** Put blocks into a list. `table` is the table whose cell the list is, null for the body. The list must come from `locOf` after `own`. */
  insertInto(list: BlockView[], table: BlockId | null, at: number, blocks: BlockView[]): void {
    list.splice(at, 0, ...blocks);
    for (const b of blocks) this.register(b, list, table);
  }

  insertAfter(ref: BlockId, blocks: BlockView[]): boolean {
    this.own(ref);
    const loc = this.index.get(ref);
    if (!loc) return false;
    this.insertInto(loc.list, loc.table, loc.list.indexOf(loc.block) + 1, blocks);
    return true;
  }

  insertBefore(ref: BlockId, blocks: BlockView[]): boolean {
    this.own(ref);
    const loc = this.index.get(ref);
    if (!loc) return false;
    this.insertInto(loc.list, loc.table, loc.list.indexOf(loc.block), blocks);
    return true;
  }

  /** Take a block out, with the blocks inside it; returns it. */
  remove(id: BlockId): BlockView | undefined {
    this.own(id);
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
