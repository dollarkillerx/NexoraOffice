// The address of the active cell and its content. Typing in the content box
// edits the cell; the address box jumps to a cell or range typed into it.

import { useState } from "react";
import { MAX_COLS, MAX_ROWS } from "../protocol";
import { parseRangeName, rangeName } from "../store/a1";
import { commitEdit } from "../grid/actions";
import type { GridApi } from "../grid/GridView";
import type { DocStore } from "../store/doc";
import type { Session } from "../store/session";
import type { Range } from "../protocol";
import type { TFunction } from "../i18n";
import { useT } from "./ctx";
import { useSelector } from "./hooks";

/** The text of the address box: A1 names, "3:5" for whole rows, "All" for the whole sheet. */
export function addressText(r: Range, t: TFunction): string {
  if (r.c0 === 0 && r.c1 >= MAX_COLS - 1 && r.r0 === 0 && r.r1 >= MAX_ROWS - 1) return t("bar.all");
  if (r.c0 === 0 && r.c1 >= MAX_COLS - 1) return r.r0 === r.r1 ? `${r.r0 + 1}:${r.r0 + 1}` : `${r.r0 + 1}:${r.r1 + 1}`;
  if (r.r0 === 0 && r.r1 >= MAX_ROWS - 1) return rangeName({ ...r, r0: 0, r1: 0 }).replace(/1/g, "");
  return rangeName(r);
}

/**
 * Phone only: one slim line under the top bar with the active cell's address
 * and content, so a formula can be read without editing. Its height is fixed,
 * so it never moves the grid when the selection changes. Tapping starts editing.
 */
export function PhoneCellStrip({ store, api }: { store: DocStore; api: React.RefObject<GridApi | null> }) {
  const t = useT();
  const address = useSelector(store, (s) => addressText(s.range, t));
  const content = useSelector(store, (s) => (s.edit ? s.edit.text : s.editTextAt(s.active.r, s.active.c)));
  const readOnly = useSelector(store, (s) => s.readOnly);
  return (
    <button type="button" className="cell-strip" aria-label={t("bar.content")} disabled={readOnly} onClick={() => api.current?.startEdit()}>
      <span className="cell-strip-addr">{address}</span>
      <span className="cell-strip-text">{content}</span>
    </button>
  );
}

export function FormulaBar({ store, session, api }: { store: DocStore; session: Session; api: React.RefObject<GridApi | null> }) {
  const t = useT();
  const address = useSelector(store, (s) => addressText(s.range, t));
  const content = useSelector(store, (s) => (s.edit ? s.edit.text : s.editTextAt(s.active.r, s.active.c)));
  const readOnly = useSelector(store, (s) => s.readOnly);
  const [jump, setJump] = useState<string | null>(null);

  const go = () => {
    const text = (jump ?? "").trim();
    setJump(null);
    const m = store.currentMeta();
    const range = parseRangeName(text, MAX_ROWS, MAX_COLS);
    if (range && m) {
      store.select({ r: range.r0, c: range.c0 }, { r: range.r1, c: range.c1 }, range);
      api.current?.reveal({ r: range.r0, c: range.c0 });
    }
    api.current?.focus();
  };

  return (
    <div className="formula-bar">
      <input
        className="name-box"
        aria-label={t("bar.address")}
        value={jump ?? address}
        onFocus={(e) => e.target.select()}
        onChange={(e) => setJump(e.target.value)}
        onBlur={() => setJump(null)}
        onKeyDown={(e) => {
          if (e.key === "Enter") go();
          else if (e.key === "Escape") {
            setJump(null);
            api.current?.focus();
          }
        }}
      />
      <span className="fx" aria-hidden="true">fx</span>
      <input
        className="content-box"
        aria-label={t("bar.content")}
        value={content}
        readOnly={readOnly}
        spellCheck={false}
        autoComplete="off"
        onFocus={() => {
          if (!store.edit && !store.readOnly) store.beginEdit(store.editTextAt(store.active.r, store.active.c), "bar", "edit");
        }}
        onChange={(e) => {
          if (store.readOnly) return;
          if (!store.edit) store.beginEdit(e.target.value, "bar", "edit");
          else {
            store.setEditText(e.target.value);
            store.setEditOrigin("bar");
          }
        }}
        onBlur={() => {
          if (store.edit?.origin === "bar" && document.hasFocus()) commitEdit(store, session, null);
        }}
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing || e.keyCode === 229) return;
          if (e.key === "Enter") {
            e.preventDefault();
            const next = commitEdit(store, session, e.shiftKey ? "shift-enter" : "enter");
            if (next) api.current?.reveal(next);
            api.current?.focus();
          } else if (e.key === "Escape") {
            e.preventDefault();
            store.endEdit();
            api.current?.focus();
          }
        }}
      />
    </div>
  );
}

