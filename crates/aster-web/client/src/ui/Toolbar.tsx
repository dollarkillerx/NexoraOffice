// The formatting toolbar. The same buttons serve the desktop bar and the
// phone's scrolling row; they never take the keyboard focus from the grid.

import { useRef, useState } from "react";
import type { Align } from "../protocol";
import { format, setAlign, toggleFlag } from "../grid/actions";
import type { GridApi } from "../grid/GridView";
import type { DocStore } from "../store/doc";
import type { Session } from "../store/session";
import { type FormatChoice, formatChoiceOf, formatCode } from "../store/style";
import { IconButton, Popover } from "./common";
import { useT } from "./ctx";
import { useSelector, shallowEqual } from "./hooks";
import {
  IconAlignCenter, IconAlignLeft, IconAlignRight, IconBold, IconFill, IconItalic, IconRedo, IconStrike, IconTextColor,
  IconUnderline, IconUndo, IconWrap,
} from "./icons";

export const TEXT_COLORS = ["#0b0b0b", "#5a5a58", "#c2410c", "#d9730d", "#b7791f", "#4d7c0f", "#1f9d8b", "#2563eb", "#7c5ce0", "#be185d", "#b91c1c", "#ffffff"];
export const FILL_COLORS = ["#ddd5f7", "#fde2e2", "#fde8cf", "#fdf3c4", "#dcf0d0", "#d0efe9", "#d4e4fb", "#ead9f7", "#fbd5e5", "#e6e6e4", "#c9c9c6", "#0b0b0b"];

export function Toolbar({ store, session, api, phone }: { store: DocStore; session: Session; api: React.RefObject<GridApi | null>; phone: boolean }) {
  const t = useT();
  const s = useSelector(
    store,
    (st) => {
      const r = st.resolve(st.activeSheet, st.active.r, st.active.c).style;
      return {
        bold: !!r.bold, italic: !!r.italic, underline: !!r.underline, strike: !!r.strike, wrap: !!r.wrap,
        align: r.align ?? "", fmt: formatChoiceOf(r.number_format), canUndo: st.canUndo, canRedo: st.canRedo, ro: st.readOnly,
        color: r.color ?? "", fill: r.fill ?? "",
      };
    },
    shallowEqual,
  );
  const refocus = () => api.current?.focus();
  const currency = t("fmt.currencySymbol");
  const sep = <span className="tb-sep" aria-hidden="true" />;

  const flag = (key: "bold" | "italic" | "underline" | "strike" | "wrap", label: string, icon: React.ReactNode) => (
    <IconButton label={label} pressed={s[key]} disabled={s.ro} keepFocus onClick={() => toggleFlag(store, session, key)}>{icon}</IconButton>
  );
  const align = (a: Align, label: string, icon: React.ReactNode) => (
    <IconButton label={label} pressed={s.align === a} disabled={s.ro} keepFocus onClick={() => setAlign(store, session, a)}>{icon}</IconButton>
  );

  return (
    <div className={`toolbar${phone ? " phone" : ""}`} role="toolbar" aria-label={t("toolbar.label")}>
      <IconButton label={t("toolbar.undo")} disabled={!s.canUndo} keepFocus onClick={() => session.undo()}><IconUndo /></IconButton>
      <IconButton label={t("toolbar.redo")} disabled={!s.canRedo} keepFocus onClick={() => session.redo()}><IconRedo /></IconButton>
      {sep}
      {flag("bold", t("toolbar.bold"), <IconBold />)}
      {flag("italic", t("toolbar.italic"), <IconItalic />)}
      {flag("underline", t("toolbar.underline"), <IconUnderline />)}
      {flag("strike", t("toolbar.strike"), <IconStrike />)}
      {sep}
      <ColorButton label={t("toolbar.textColor")} icon={<IconTextColor />} colors={TEXT_COLORS} current={s.color} disabled={s.ro} phone={phone}
        noneLabel={t("toolbar.noColor")} onPick={(c) => { format(store, session, { color: c }); refocus(); }} />
      <ColorButton label={t("toolbar.fillColor")} icon={<IconFill />} colors={FILL_COLORS} current={s.fill} disabled={s.ro} phone={phone}
        noneLabel={t("toolbar.noColor")} onPick={(c) => { format(store, session, { fill: c }); refocus(); }} />
      {sep}
      {align("left", t("toolbar.alignLeft"), <IconAlignLeft />)}
      {align("center", t("toolbar.alignCenter"), <IconAlignCenter />)}
      {align("right", t("toolbar.alignRight"), <IconAlignRight />)}
      {flag("wrap", t("toolbar.wrap"), <IconWrap />)}
      {sep}
      <select
        className="tb-select"
        aria-label={t("toolbar.numberFormat")}
        value={s.fmt}
        disabled={s.ro}
        onChange={(e) => {
          format(store, session, { number_format: formatCode(e.target.value as FormatChoice, currency) });
          refocus();
        }}
      >
        {(["general", "number", "percent", "currency", "date", "text"] as const).map((k) => (
          <option key={k} value={k}>{t(`fmt.${k}` as const)}</option>
        ))}
      </select>
    </div>
  );
}

export function ColorButton({ label, icon, colors, current, onPick, disabled, noneLabel, phone }: {
  label: string; icon: React.ReactNode; colors: string[]; current: string; disabled: boolean; noneLabel: string; phone: boolean;
  onPick: (color: string | null) => void;
}) {
  const [anchor, setAnchor] = useState<DOMRect | null>(null);
  const ref = useRef<HTMLButtonElement>(null);
  return (
    <>
      <IconButton label={label} disabled={disabled} keepFocus expanded={anchor !== null} buttonRef={ref}
        onClick={() => setAnchor(anchor ? null : ref.current!.getBoundingClientRect())}>
        <span className="color-icon">{icon}<span className="color-bar" style={{ background: current || "transparent" }} /></span>
      </IconButton>
      {anchor && (
        <Popover anchor={anchor} placement={phone ? "above" : "below"} onClose={() => setAnchor(null)} className="palette">
          <div className="swatches">
            {colors.map((c) => (
              <button key={c} type="button" className={`swatch${c === current ? " on" : ""}`} style={{ background: c }} aria-label={c}
                onMouseDown={(e) => e.preventDefault()} onClick={() => { setAnchor(null); onPick(c); }} />
            ))}
          </div>
          <button type="button" className="btn wide" onMouseDown={(e) => e.preventDefault()} onClick={() => { setAnchor(null); onPick(null); }}>{noneLabel}</button>
        </Popover>
      )}
    </>
  );
}
