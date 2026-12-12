// The sheet tabs at the bottom: switch, add, rename (double click or the
// menu on the active tab) and delete (from that menu, after a confirmation).

import { useRef, useState } from "react";
import { commitEdit } from "../grid/actions";
import type { DocStore } from "../store/doc";
import type { Session } from "../store/session";
import { IconButton, MenuList } from "./common";
import { Popover } from "./common";
import { useApp, useT } from "./ctx";
import { useSelector } from "./hooks";
import { IconChevron, IconPlus } from "./icons";
import { useConfirm } from "./confirm";

export function SheetTabs({ store, session }: { store: DocStore; session: Session }) {
  const t = useT();
  const { toast } = useApp();
  const confirm = useConfirm();
  const sheets = useSelector(store, (s) => s.data?.info.sheets ?? []);
  const active = useSelector(store, (s) => s.activeSheet);
  const readOnly = useSelector(store, (s) => s.readOnly);
  const [renaming, setRenaming] = useState<{ id: number; text: string } | null>(null);
  const [menu, setMenu] = useState<DOMRect | null>(null);
  const chevron = useRef<HTMLButtonElement>(null);

  const select = (id: number) => {
    if (id === active) return;
    commitEdit(store, session, null);
    store.setActiveSheet(id);
  };
  const finishRename = (save: boolean) => {
    const r = renaming;
    setRenaming(null);
    if (!r || !save) return;
    const name = r.text.trim();
    const current = sheets.find((s) => s.id === r.id)?.name;
    if (name && name !== current) session.apply({ type: "rename_sheet", sheet: r.id, name });
  };

  return (
    <div className="sheet-tabs" role="tablist" aria-label={t("tabs.label")}>
      <IconButton label={t("tabs.add")} disabled={readOnly} onClick={() => session.apply({ type: "add_sheet" })}><IconPlus /></IconButton>
      <div className="tabs-scroll">
        {sheets.map((s) => {
          const on = s.id === active;
          if (renaming?.id === s.id) {
            return (
              <input
                key={s.id}
                className="tab-rename"
                aria-label={t("tabs.rename")}
                autoFocus
                value={renaming.text}
                maxLength={31}
                onFocus={(e) => e.target.select()}
                onChange={(e) => setRenaming({ id: s.id, text: e.target.value })}
                onBlur={() => finishRename(true)}
                onKeyDown={(e) => {
                  if (e.nativeEvent.isComposing || e.keyCode === 229) return;
                  if (e.key === "Enter") finishRename(true);
                  else if (e.key === "Escape") finishRename(false);
                }}
              />
            );
          }
          return (
            <div key={s.id} className={`tab${on ? " on" : ""}`}>
              <button
                type="button"
                role="tab"
                aria-selected={on}
                className="tab-btn"
                onClick={() => select(s.id)}
                onDoubleClick={() => !readOnly && setRenaming({ id: s.id, text: s.name })}
              >
                {s.name}
              </button>
              {on && !readOnly && (
                <button ref={chevron} type="button" className="tab-more" aria-label={t("tabs.menu")} aria-expanded={menu !== null}
                  onClick={() => setMenu(menu ? null : chevron.current!.getBoundingClientRect())}>
                  <IconChevron />
                </button>
              )}
            </div>
          );
        })}
      </div>
      {menu && (
        <Popover anchor={menu} placement="above" onClose={() => setMenu(null)}>
          <MenuList
            onClose={() => setMenu(null)}
            items={[
              { label: t("tabs.rename"), onSelect: () => setRenaming({ id: active, text: sheets.find((s) => s.id === active)?.name ?? "" }) },
              {
                label: t("tabs.delete"),
                danger: true,
                disabled: sheets.length < 2,
                onSelect: async () => {
                  const name = sheets.find((s) => s.id === active)?.name ?? "";
                  if (await confirm({ title: t("tabs.deleteTitle", { name }), message: t("tabs.deleteBody"), confirm: t("tabs.delete"), danger: true })) {
                    session.apply({ type: "delete_sheet", sheet: active });
                  } else toast(t("common.cancelled"));
                },
              },
            ]}
          />
        </Popover>
      )}
    </div>
  );
}
