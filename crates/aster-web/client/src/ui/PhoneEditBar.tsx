// The phone's edit bar: a text field with a check and a cross, sitting
// directly above the on-screen keyboard (the editor's layout follows the
// visual viewport, so the bar ends up there). Return commits, moves one row
// down and goes on editing that cell in the same input: iOS keeps the keyboard
// up only while the same focused input stays mounted, and it ignores focus()
// calls that are not from a tap, so the input is never remounted and focus()
// is only called when an edit starts (from a tap).

import { useEffect, useLayoutEffect, useRef } from "react";
import { commitAndEditNext, commitEdit } from "../grid/actions";
import type { GridApi } from "../grid/GridView";
import { cellName } from "../store/a1";
import type { DocStore } from "../store/doc";
import type { Session } from "../store/session";
import { IconButton } from "./common";
import { useT } from "./ctx";
import { useSelector } from "./hooks";
import { IconCheck, IconClose } from "./icons";

export function PhoneEditBar({ store, session, api }: { store: DocStore; session: Session; api: React.RefObject<GridApi | null> }) {
  const t = useT();
  const edit = useSelector(store, (s) => s.edit);
  const input = useRef<HTMLInputElement>(null);
  const started = edit !== null;
  useEffect(() => {
    if (started) {
      const el = input.current;
      el?.focus({ preventScroll: true });
      const n = el?.value.length ?? 0;
      el?.setSelectionRange(n, n);
    }
  }, [started]);
  // Return leads to another cell with the same input: put the caret at the end of its text (no focus() call).
  const cellKey = edit ? `${edit.sheet}:${edit.r}:${edit.c}` : "";
  useLayoutEffect(() => {
    const el = input.current;
    if (!cellKey || !el) return;
    const n = el.value.length;
    el.setSelectionRange(n, n);
  }, [cellKey]);
  if (!edit) return null;
  const finish = (move: "enter" | null) => {
    const next = move ? commitAndEditNext(store, session) : commitEdit(store, session, null);
    if (next) api.current?.reveal(next);
  };
  return (
    <div className="edit-bar">
      <IconButton label={t("common.cancel")} className="big" onClick={() => store.endEdit()}><IconClose /></IconButton>
      <span className="edit-addr">{cellName(edit.r, edit.c)}</span>
      <input
        ref={input}
        className="edit-input"
        aria-label={t("bar.content")}
        value={edit.text}
        enterKeyHint="enter"
        autoCapitalize="off"
        autoCorrect="off"
        spellCheck={false}
        onChange={(e) => store.setEditText(e.target.value)}
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing || e.keyCode === 229) return;
          if (e.key === "Enter") {
            e.preventDefault();
            finish("enter");
          } else if (e.key === "Escape") store.endEdit();
        }}
      />
      <IconButton label={t("common.done")} className="big primary" onClick={() => finish(null)}><IconCheck /></IconButton>
    </div>
  );
}
