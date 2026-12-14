// The toolbar of the presentation editor. On the desktop a row under the top
// bar; on a phone the strip at the bottom, which scrolls sideways. Buttons
// keep the focus where it is (the text being typed keeps its caret). What is
// shown depends on what is selected: shape looks for a selected shape, text
// looks while typing in a shape or when a text shape is selected.

import type { SlidesCommands, InsertKind } from "../slides/commands";
import type { SlidesStore } from "../store/slidesStore";
import { IconButton } from "./common";
import { useT } from "./ctx";
import { shallowEqual, useSelector } from "./hooks";
import {
  IconAlignCenter, IconAlignLeft, IconAlignRight, IconArrowShape, IconBold, IconBullet, IconCopy, IconEllipse, IconFill, IconItalic,
  IconLineColor, IconLineShape, IconNumbered, IconPlay, IconRect, IconRedo, IconRoundRect, IconTextBox, IconTextColor, IconToBack,
  IconToFront, IconTrash, IconTriangle, IconUnderline, IconUndo,
} from "./icons";
import { ColorButton, TEXT_COLORS } from "./Toolbar";

const SIZES = [10, 12, 14, 16, 18, 20, 24, 28, 32, 36, 44, 54, 66, 80];
const WIDTHS = [1, 2, 3, 4, 6, 8, 12];
const SHAPE_COLORS = ["#4472c4", "#2f528f", "#ed7d31", "#ffc000", "#70ad47", "#5b9bd5", "#7c5ce0", "#c00000", "#262626", "#7f7f7f", "#d9d9d9", "#ffffff"];

const INSERTS: { kind: InsertKind; icon: React.ReactNode; label: "s.insertText" | "s.insertRect" | "s.insertRound" | "s.insertEllipse" | "s.insertTriangle" | "s.insertArrow" | "s.insertLine" }[] = [
  { kind: "text", icon: <IconTextBox />, label: "s.insertText" },
  { kind: "rect", icon: <IconRect />, label: "s.insertRect" },
  { kind: "round_rect", icon: <IconRoundRect />, label: "s.insertRound" },
  { kind: "ellipse", icon: <IconEllipse />, label: "s.insertEllipse" },
  { kind: "triangle", icon: <IconTriangle />, label: "s.insertTriangle" },
  { kind: "right_arrow", icon: <IconArrowShape />, label: "s.insertArrow" },
  { kind: "line", icon: <IconLineShape />, label: "s.insertLine" },
];

type Props = { store: SlidesStore; commands: SlidesCommands; phone: boolean; onShow: () => void; refocus: () => void };

export function SlidesBar({ store, commands, phone, onShow, refocus }: Props) {
  const t = useT();
  const s = useSelector(
    store,
    () => ({ ...commands.state(), ro: store.readOnly, can: commands.canEdit, busy: store.busy, empty: store.shown.order.length === 0 }),
    shallowEqual,
  );
  // Follow the commands (the caret moves) as well as the store.
  useSelector(commands, (c) => c.getVersion());
  const big = phone ? "big" : "";
  const sep = <span className="tb-sep" aria-hidden="true" />;
  const run = (f: () => unknown) => () => {
    f();
    refocus();
  };
  const dis = !s.can;
  const btn = (label: string, on: boolean, f: () => unknown, icon: React.ReactNode, disabled = dis) => (
    <IconButton key={label} label={label} keepFocus pressed={on} disabled={disabled} className={big} onClick={run(f)}>{icon}</IconButton>
  );
  const show = (
    <IconButton label={t("s.show")} className={`${big} s-show-btn`} disabled={s.empty} onClick={onShow}>
      <IconPlay />
    </IconButton>
  );
  if (s.ro) {
    return <div className={`toolbar s-bar${phone ? " phone" : ""}`} role="toolbar" aria-label={t("s.barLabel")}>{show}<span className="s-show-label">{t("s.show")}</span></div>;
  }
  const state = commands.state();
  const sizes = state.size !== null && !SIZES.includes(state.size) ? [...SIZES, state.size].sort((a, b) => a - b) : SIZES;
  return (
    <div className={`toolbar s-bar${phone ? " phone" : ""}`} role="toolbar" aria-label={t("s.barLabel")}>
      <IconButton label={t("s.undo")} keepFocus disabled={dis} className={big} onClick={() => void commands.undo()}><IconUndo /></IconButton>
      <IconButton label={t("s.redo")} keepFocus disabled={dis} className={big} onClick={() => void commands.redo()}><IconRedo /></IconButton>
      {sep}
      {INSERTS.map((i) => btn(t(i.label), false, () => {
        const id = commands.insert(i.kind);
        if (id !== null && i.kind === "text") {
          const slide = store.currentSlide;
          if (slide !== null) commands.session.startTyping({ slide, shape: id });
        }
      }, i.icon))}
      {s.hasShape && (
        <>
          {sep}
          <ColorButton label={t("s.fill")} icon={<IconFill />} colors={SHAPE_COLORS} current={state.fill ?? ""} disabled={dis || !state.hasLook} phone={phone}
            noneLabel={t("s.noFill")} onPick={(c) => { commands.fill(c); refocus(); }} />
          <ColorButton label={t("s.lineColor")} icon={<IconLineColor />} colors={SHAPE_COLORS} current={state.line ?? ""} disabled={dis || !state.hasLook} phone={phone}
            noneLabel={t("s.noLine")} onPick={(c) => { commands.lineColor(c); refocus(); }} />
          <select className="tb-select s-width" aria-label={t("s.lineWidth")} disabled={dis || !state.hasLook} value={state.lineWidth ?? ""} onChange={(e) => { commands.lineWidth(Number(e.target.value)); refocus(); }}>
            {state.lineWidth === null && <option value="" />}
            {(state.lineWidth !== null && !WIDTHS.includes(state.lineWidth) ? [...WIDTHS, state.lineWidth].sort((a, b) => a - b) : WIDTHS).map((w) => <option key={w} value={w}>{w}</option>)}
          </select>
          {btn(t("s.toFront"), false, () => commands.order("front"), <IconToFront />)}
          {btn(t("s.toBack"), false, () => commands.order("back"), <IconToBack />)}
          {btn(t("s.duplicate"), false, () => commands.duplicate(), <IconCopy />)}
          {btn(t("s.delete"), false, () => commands.remove(), <IconTrash />)}
        </>
      )}
      {state.hasText && (
        <>
          {sep}
          {btn(t("s.bold"), state.b, () => commands.toggle("b"), <IconBold />)}
          {btn(t("s.italic"), state.i, () => commands.toggle("i"), <IconItalic />)}
          {btn(t("s.underline"), state.u, () => commands.toggle("u"), <IconUnderline />)}
          <select className="tb-select s-size" aria-label={t("s.size")} disabled={dis} value={state.size ?? ""} onChange={(e) => { commands.look({ size: Number(e.target.value) }); refocus(); }}>
            {state.size === null && <option value="" />}
            {sizes.map((n) => <option key={n} value={n}>{n}</option>)}
          </select>
          <ColorButton label={t("s.textColor")} icon={<IconTextColor />} colors={TEXT_COLORS} current={state.color ?? ""} disabled={dis} phone={phone}
            noneLabel={t("s.defaultColor")} onPick={(c) => { commands.look({ color: c ?? "#262626" }); refocus(); }} />
          {btn(t("s.alignLeft"), state.align === "left", () => commands.align("left"), <IconAlignLeft />)}
          {btn(t("s.alignCenter"), state.align === "center", () => commands.align("center"), <IconAlignCenter />)}
          {btn(t("s.alignRight"), state.align === "right", () => commands.align("right"), <IconAlignRight />)}
          {btn(t("s.bullet"), state.list === "bullet", () => commands.list("bullet"), <IconBullet />)}
          {btn(t("s.number"), state.list === "number", () => commands.list("number"), <IconNumbered />)}
        </>
      )}
      {sep}
      {show}
    </div>
  );
}
