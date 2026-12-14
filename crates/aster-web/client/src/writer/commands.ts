// What the toolbar and the keys do to the Word document: each command reads
// the blocks and the selection from the store, asks a planner in edits.ts what
// to change and hands the result to the session. No DOM and no React here, so
// the commands can be tested with a session and a fake server.

import type { LookPatch, ParaPatch } from "../protocol";
import type { WriterSession } from "../store/writerSession";
import type { WriterStore } from "../store/writerStore";
import * as E from "./edits";
import { isSafeLink } from "./apply";
import { caretAt, isCollapsed } from "./position";

export class WriterCommands {
  constructor(
    private readonly store: WriterStore,
    private readonly session: WriterSession,
  ) {}

  /** Do what a plan says; returns whether something was done. */
  run(plan: E.Plan): boolean {
    const store = this.store;
    switch (plan.kind) {
      case "default":
      case "none":
        return false;
      case "typing": {
        const sel = store.selection;
        if (!sel || store.readOnly) return false;
        const pos = sel.head;
        const same = store.typingLook && store.typingLook.pos.block === pos.block && store.typingLook.pos.at === pos.at;
        store.typingLook = { pos, set: { ...(same ? store.typingLook!.set : {}), ...plan.set } };
        store.notify();
        return true;
      }
      case "ops": {
        const op = plan.ops.length === 1 ? plan.ops[0]! : { type: "batch" as const, ops: plan.ops };
        return this.session.change(op, plan.selection);
      }
    }
  }

  /** The look the next typed text gets, when the person set one at this caret. */
  typingAt(): LookPatch | null {
    const { typingLook: t, selection: sel } = this.store;
    return t && sel && isCollapsed(sel) && t.pos.block === sel.head.block && t.pos.at === sel.head.at ? t.set : null;
  }

  private with(f: (sel: NonNullable<WriterStore["selection"]>) => E.Plan): boolean {
    const { selection, readOnly } = this.store;
    if (!selection || readOnly) return false;
    return this.run(f(selection));
  }

  toggle(flag: "b" | "i" | "u" | "s"): boolean {
    return this.with((sel) => E.planToggle(this.store.doc, sel, flag));
  }

  look(set: LookPatch): boolean {
    return this.with((sel) => E.planLook(this.store.doc, sel, set));
  }

  para(set: ParaPatch): boolean {
    return this.with((sel) => E.planPara(this.store.doc, sel, set));
  }

  list(kind: "bullet" | "number"): boolean {
    return this.with((sel) => E.planList(this.store.doc, sel, kind));
  }

  indent(by: 1 | -1): boolean {
    return this.para({ level: by });
  }

  align(a: "left" | "center" | "right" | "justify"): boolean {
    return this.para({ align: a });
  }

  style(id: string): boolean {
    return this.para({ style: id });
  }

  /** Link the selected text to an address, or take the link off with an empty one; false for an address the contract refuses. */
  link(address: string): boolean {
    const a = address.trim();
    if (a !== "" && !isSafeLink(a)) return false;
    return this.look({ link: a === "" ? null : a });
  }

  clear(): boolean {
    const styles = this.store.info?.styles ?? [];
    const plain = (styles.find((s) => s.default) ?? styles.find((s) => s.heading === undefined))?.id ?? null;
    return this.with((sel) => E.planClear(this.store.doc, sel, plain));
  }

  insertTable(rows = 3, cols = 3): boolean {
    return this.with((sel) => E.planInsertTable(this.store.doc, sel, rows, cols, () => this.session.makeBlockId()));
  }

  table(command: E.TableCommand): boolean {
    return this.with((sel) => E.planTable(this.store.doc, sel, command));
  }

  undo(): Promise<boolean> {
    return this.session.undoRedo("undo");
  }

  redo(): Promise<boolean> {
    return this.session.undoRedo("redo");
  }

  selectAll(): void {
    const all = E.allOf(this.store.shown);
    if (all) this.session.setSelection(all);
  }

  /** Put the caret in a paragraph (for tests and for opening a document). */
  caretAt(block: string, at: number): void {
    this.session.setSelection(caretAt({ block, at }));
  }
}
