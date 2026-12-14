// The formatting bar of the Word editor. On the desktop it is a row under the
// top bar; on the phone it is the strip directly above the on-screen keyboard
// (the editor's layout follows the visual viewport) and scrolls sideways. The
// buttons keep the page focused, so the keyboard stays up and the selection
// stays; the two selects (style and size) take the focus while open, as any
// select does, and give it back.

import { useRef, useState } from "react";
import type { WriterCommands } from "../writer/commands";
import { lookState } from "../writer/edits";
import type { WriterStore } from "../store/writerStore";
import { IconButton, MenuList, Popover } from "./common";
import { useT } from "./ctx";
import { shallowEqual, useSelector } from "./hooks";
import {
  IconAlignCenter, IconAlignJustify, IconAlignLeft, IconAlignRight, IconBold, IconBullet, IconClearFormat, IconFill, IconIndentIn,
  IconIndentOut, IconItalic, IconLink, IconNumbered, IconRedo, IconStrike, IconTable, IconTextColor, IconUnderline, IconUndo,
} from "./icons";
import { ColorButton, FILL_COLORS, TEXT_COLORS } from "./Toolbar";

/** A select keeps the focus until its change is over: give it back to the page just after. */
const later = (f: () => void): void => {
  setTimeout(f, 0);
};

const SIZES = [8, 9, 10, 10.5, 11, 12, 14, 16, 18, 20, 24, 28, 32, 36, 48, 72];

type Props = { store: WriterStore; commands: WriterCommands; phone: boolean; onLink: () => void; refocus: () => void };

export function WriterBar({ store, commands, phone, onLink, refocus }: Props) {
  const t = useT();
  const s = useSelector(
    store,
    (st) => {
      const l = lookState(st.shown, st.selection, st.typingLook?.set ?? null);
      return { ...l, ro: st.readOnly, canUndo: !st.readOnly && !st.busy, styles: st.shownInfo?.styles ?? [] };
    },
    (a, b) => shallowEqual(a, b) || (a.styles === b.styles && JSON.stringify({ ...a, styles: 0 }) === JSON.stringify({ ...b, styles: 0 })),
  );
  const [tableMenu, setTableMenu] = useState<DOMRect | null>(null);
  const tableButton = useRef<HTMLButtonElement>(null);
  const big = phone ? "big" : "";
  const run = (f: () => unknown) => () => {
    f();
    refocus();
  };
  const btn = (label: string, on: boolean, f: () => unknown, icon: React.ReactNode, disabled = s.ro) => (
    <IconButton key={label} label={label} keepFocus pressed={on} disabled={disabled} className={big} onClick={run(f)}>{icon}</IconButton>
  );
  const sizes = s.size !== null && !SIZES.includes(s.size) ? [...SIZES, s.size].sort((a, b) => a - b) : SIZES;
  const defaultStyle = (s.styles.find((x) => x.default) ?? s.styles.find((x) => x.heading === undefined))?.id ?? "";
  const style = s.style ?? defaultStyle;
  const sep = <span className="tb-sep" aria-hidden="true" />;
  return (
    <div className={`toolbar w-bar${phone ? " phone" : ""}`} role="toolbar" aria-label={t("w.barLabel")}>
      <IconButton label={t("w.undo")} keepFocus disabled={!s.canUndo} className={big} onClick={() => void commands.undo()}><IconUndo /></IconButton>
      <IconButton label={t("w.redo")} keepFocus disabled={!s.canUndo} className={big} onClick={() => void commands.redo()}><IconRedo /></IconButton>
      {sep}
      <select
        className="tb-select w-style" aria-label={t("w.style")} disabled={s.ro} value={style}
        onChange={(e) => { commands.style(e.target.value); later(refocus); }}
      >
        {s.styles.map((x) => <option key={x.id} value={x.id}>{x.name}</option>)}
        {style !== "" && !s.styles.some((x) => x.id === style) && <option value={style}>{style}</option>}
      </select>
      <select
        className="tb-select w-size" aria-label={t("w.size")} disabled={s.ro} value={s.size ?? ""}
        onChange={(e) => { commands.look({ size: Number(e.target.value) }); later(refocus); }}
      >
        {s.size === null && <option value="" />}
        {sizes.map((n) => <option key={n} value={n}>{n}</option>)}
      </select>
      {sep}
      {btn(t("w.bold"), s.b, () => commands.toggle("b"), <IconBold />)}
      {btn(t("w.italic"), s.i, () => commands.toggle("i"), <IconItalic />)}
      {btn(t("w.underline"), s.u, () => commands.toggle("u"), <IconUnderline />)}
      {btn(t("w.strike"), s.s, () => commands.toggle("s"), <IconStrike />)}
      <ColorButton label={t("w.textColor")} icon={<IconTextColor />} colors={TEXT_COLORS} current={s.color ?? ""} disabled={s.ro} phone={phone}
        noneLabel={t("w.noColor")} onPick={(c) => { commands.look({ color: c }); refocus(); }} />
      <ColorButton label={t("w.highlight")} icon={<IconFill />} colors={FILL_COLORS} current={s.bg ?? ""} disabled={s.ro} phone={phone}
        noneLabel={t("w.noColor")} onPick={(c) => { commands.look({ bg: c }); refocus(); }} />
      {sep}
      {btn(t("w.alignLeft"), s.align === "left", () => commands.align("left"), <IconAlignLeft />)}
      {btn(t("w.alignCenter"), s.align === "center", () => commands.align("center"), <IconAlignCenter />)}
      {btn(t("w.alignRight"), s.align === "right", () => commands.align("right"), <IconAlignRight />)}
      {btn(t("w.alignJustify"), s.align === "justify", () => commands.align("justify"), <IconAlignJustify />)}
      {sep}
      {btn(t("w.bullet"), s.list === "bullet", () => commands.list("bullet"), <IconBullet />)}
      {btn(t("w.number"), s.list === "number", () => commands.list("number"), <IconNumbered />)}
      {btn(t("w.outdent"), false, () => commands.indent(-1), <IconIndentOut />)}
      {btn(t("w.indent"), false, () => commands.indent(1), <IconIndentIn />)}
      {sep}
      {btn(t("w.link"), s.link !== null, onLink, <IconLink />)}
      <IconButton
        label={t("w.table")} keepFocus disabled={s.ro} buttonRef={tableButton} expanded={tableMenu !== null} className={big}
        onClick={() => setTableMenu(tableMenu ? null : tableButton.current!.getBoundingClientRect())}
      >
        <IconTable />
      </IconButton>
      {tableMenu && (
        <Popover anchor={tableMenu} placement={phone ? "above" : "below"} onClose={() => setTableMenu(null)}>
          <MenuList
            onClose={() => { setTableMenu(null); refocus(); }}
            items={[
              { label: t("w.insertTable"), onSelect: () => commands.insertTable(3, 3) },
              "sep",
              { label: t("w.rowAbove"), disabled: !s.inTable, onSelect: () => commands.table("rowAbove") },
              { label: t("w.rowBelow"), disabled: !s.inTable, onSelect: () => commands.table("rowBelow") },
              { label: t("w.columnLeft"), disabled: !s.inTable, onSelect: () => commands.table("columnLeft") },
              { label: t("w.columnRight"), disabled: !s.inTable, onSelect: () => commands.table("columnRight") },
              { label: t("w.deleteRow"), disabled: !s.inTable, onSelect: () => commands.table("deleteRow") },
              { label: t("w.deleteColumn"), disabled: !s.inTable, onSelect: () => commands.table("deleteColumn") },
            ]}
          />
        </Popover>
      )}
      {btn(t("w.clear"), false, () => commands.clear(), <IconClearFormat />)}
    </div>
  );
}
