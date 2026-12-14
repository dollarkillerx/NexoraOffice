// The formatting bar of the Markdown editor: undo and redo, the marks, the
// heading menu, lists, quote, code, link, table and rule. On the desktop it is
// a row under the top bar; on the phone it is the strip that sits directly
// above the on-screen keyboard (the editor's layout follows the visual
// viewport) and scrolls sideways. The buttons keep the field focused, so the
// keyboard stays up and the selection stays.

import { useRef, useState } from "react";
import { HEADING_COMMANDS, type FormatCommand } from "../md/format";
import type { TextSession } from "../store/textSession";
import type { TextStore } from "../store/textStore";
import { IconButton, MenuList, Popover } from "./common";
import { useT } from "./ctx";
import { useSelector } from "./hooks";
import {
  IconBold, IconBullet, IconCodeBlock, IconHeading, IconInlineCode, IconItalic, IconLink, IconNumbered, IconQuote, IconRedo,
  IconRule, IconStrike, IconTable, IconTask, IconUndo,
} from "./icons";

type Props = {
  store: TextStore;
  session: TextSession;
  format: (command: FormatCommand) => void;
  phone: boolean;
};

function UndoRedo({ store, session, phone }: { store: TextStore; session: TextSession; phone: boolean }) {
  const t = useT();
  const { canUndo, canRedo } = useSelector(store, (s) => ({ canUndo: s.history.undoCount > 0, canRedo: s.history.redoCount > 0 }), (a, b) => a.canUndo === b.canUndo && a.canRedo === b.canRedo);
  const readOnly = useSelector(store, (s) => s.readOnly);
  return (
    <>
      <IconButton label={t("md.undo")} keepFocus disabled={readOnly || !canUndo} className={phone ? "big" : ""} onClick={() => session.undo()}><IconUndo /></IconButton>
      <IconButton label={t("md.redo")} keepFocus disabled={readOnly || !canRedo} className={phone ? "big" : ""} onClick={() => session.redo()}><IconRedo /></IconButton>
    </>
  );
}

export function MarkdownBar({ store, session, format, phone }: Props) {
  const t = useT();
  const [anchor, setAnchor] = useState<DOMRect | null>(null);
  const headingButton = useRef<HTMLButtonElement>(null);
  const button = (label: string, command: FormatCommand, icon: React.ReactNode) => (
    <IconButton key={command} label={label} keepFocus onClick={() => format(command)}>{icon}</IconButton>
  );
  const headingLabel = (command: FormatCommand): string => (command === "paragraph" ? t("md.fmt.paragraph") : t("md.fmt.heading", { n: command.slice(-1) }));
  return (
    <div className={`toolbar md-bar${phone ? " phone" : ""}`} role="toolbar" aria-label={t("md.barLabel")}>
      <UndoRedo store={store} session={session} phone={phone} />
      <span className="tb-sep" aria-hidden="true" />
      {button(t("md.fmt.bold"), "bold", <IconBold />)}
      {button(t("md.fmt.italic"), "italic", <IconItalic />)}
      {button(t("md.fmt.strike"), "strike", <IconStrike />)}
      {button(t("md.fmt.code"), "code", <IconInlineCode />)}
      <span className="tb-sep" aria-hidden="true" />
      <IconButton
        label={t("md.fmt.headings")} keepFocus buttonRef={headingButton} expanded={anchor !== null}
        onClick={() => setAnchor(anchor ? null : headingButton.current!.getBoundingClientRect())}
      >
        <IconHeading />
      </IconButton>
      {anchor && (
        <Popover anchor={anchor} placement={phone ? "above" : "below"} onClose={() => setAnchor(null)}>
          <MenuList
            onClose={() => setAnchor(null)}
            items={HEADING_COMMANDS.map(({ command }) => ({ label: headingLabel(command), onSelect: () => format(command) }))}
          />
        </Popover>
      )}
      {button(t("md.fmt.bullet"), "bullet", <IconBullet />)}
      {button(t("md.fmt.number"), "number", <IconNumbered />)}
      {button(t("md.fmt.task"), "task", <IconTask />)}
      {button(t("md.fmt.quote"), "quote", <IconQuote />)}
      <span className="tb-sep" aria-hidden="true" />
      {button(t("md.fmt.codeblock"), "codeblock", <IconCodeBlock />)}
      {button(t("md.fmt.link"), "link", <IconLink />)}
      {button(t("md.fmt.table"), "table", <IconTable />)}
      {button(t("md.fmt.rule"), "rule", <IconRule />)}
    </div>
  );
}
