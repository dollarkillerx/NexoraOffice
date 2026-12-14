// The sheet editor: builds the store and the session for one spreadsheet and
// lays out the desktop or the phone chrome around the grid.

import { useCallback, useEffect, useRef, useState } from "react";
import { MAX_COLS, MAX_ROWS } from "../protocol";
import {
  clearContents, commitEdit, deleteSelected, insertBefore, pasteText, selectionKind, selectionText,
} from "../grid/actions";
import { GridView, type GridApi, type MenuRequest } from "../grid/GridView";
import { parseRangeName } from "../store/a1";
import { DocStore } from "../store/doc";
import { Session } from "../store/session";
import { useDocSession } from "./useDocSession";
import { PreviewBanner } from "./PreviewBanner";
import { ActionSheet, ContextMenu, type MenuItem } from "./common";
import { useApp, useT } from "./ctx";
import { FormulaBar, PhoneCellStrip } from "./FormulaBar";
import { useLayoutMode, useSelector, useVisualViewport } from "./hooks";
import { type PanelKind, PanelHost } from "./Panels";
import { NotFoundPage, FailedPage } from "./Pages";
import { PhoneEditBar } from "./PhoneEditBar";
import { SheetTabs } from "./SheetTabs";
import { StatusBar } from "./StatusBar";
import { Toolbar } from "./Toolbar";
import { TopBar } from "./TopBar";

export function SheetEditor({ docId }: { docId: string }) {
  const { ctx, retry } = useDocSession(docId, (client) => {
    const store = new DocStore();
    return { store, session: new Session(client, store, docId) };
  });
  if (!ctx) return <div className="page-loading" aria-busy="true" />;
  return <EditorBody key={docId} store={ctx.store} session={ctx.session} onRetry={retry} />;
}

function EditorBody({ store, session, onRetry }: { store: DocStore; session: Session; onRetry: () => void }) {
  const t = useT();
  const { navigate } = useApp();
  const layout = useLayoutMode();
  const { guest, downloadUrl } = useApp();
  const downloads = [{ label: "Excel (.xlsx)", href: downloadUrl(session.docId) }];
  const loadState = useSelector(store, (s) => s.loadState);
  const title = useSelector(store, (s) => s.title);
  const role = useSelector(store, (s) => s.role);
  const [panel, setPanel] = useState<PanelKind | null>(null);
  // A panel the new role does not offer (sharing after the owner handed over, AI access after a drop to `view`) closes.
  const panelAllowed = panel !== "share" || role === "owner";
  const aiAllowed = panel !== "access" || (!guest && (role === "owner" || role === "edit"));
  useEffect(() => {
    if (!panelAllowed || !aiAllowed) setPanel(null);
  }, [panelAllowed, aiAllowed]);
  const [menu, setMenu] = useState<MenuRequest | null>(null);
  const apiRef = useRef<GridApi | null>(null);
  useVisualViewport(layout.phone);

  useEffect(() => {
    document.title = title ? `${title} · Aster Office` : "Aster Office";
    return () => {
      document.title = "Aster Office";
    };
  }, [title]);

  const onMenu = useCallback((req: MenuRequest) => setMenu(req), []);
  const showRange = useCallback((sheetName: string | null, range: string | null) => {
    if (!range) return;
    const sheet = store.data?.info.sheets.find((s) => s.name === sheetName) ?? store.data?.info.sheets.find((s) => s.id === store.activeSheet);
    if (!sheet) return;
    const parsed = parseRangeName(range, MAX_ROWS, MAX_COLS);
    if (!parsed) return;
    const other = sheet.id !== store.activeSheet;
    store.setActiveSheet(sheet.id);
    apiRef.current?.showRange(parsed);
    // On another sheet the grid is rebuilt after this call; say it again once it has, so a far range is scrolled into view.
    if (other) setTimeout(() => apiRef.current?.showRange(parsed), 80);
    if (layout.phone) setPanel(null);
  }, [store, layout.phone]);

  if (loadState === "not_found") return <NotFoundPage onBack={() => navigate("/")} />;
  if (loadState === "failed") return <FailedPage onRetry={onRetry} onBack={() => navigate("/")} />;
  if (loadState === "removed") return <div className="page-loading" aria-busy="true" />;
  if (loadState === "loading") return <div className="page-loading" aria-busy="true" role="status"><span className="spinner" />{t("common.loading")}</div>;

  const dockedPanel = panel && panel !== "menu";
  const phoneEditing = layout.phone;
  return (
    <div className={`editor ${layout.phone ? "phone" : "desktop"}`}>
      <TopBar store={store} session={session} panel={panel} setPanel={setPanel} phone={layout.phone} downloads={downloads} beforeLeave={() => commitEdit(store, session, null)} />
      {!layout.phone && <Toolbar store={store} session={session} api={apiRef} phone={false} />}
      {!layout.phone && <FormulaBar store={store} session={session} api={apiRef} />}
      {layout.phone && <PhoneCellStrip store={store} api={apiRef} />}
      <PreviewBanner store={store} session={session} />
      <div className="editor-main">
        <div className="grid-area">
          <GridView store={store} session={session} phone={layout.phone} apiRef={apiRef} onMenu={onMenu} />
        </div>
        {dockedPanel && (
          <PanelHost kind={panel} phone={layout.phone} overlay={layout.overlay} onClose={() => setPanel(null)} store={store} session={session} onShowRange={showRange} />
        )}
      </div>
      {layout.phone ? <PhoneBottom store={store} session={session} api={apiRef} /> : (
        <div className="bottom-bar">
          <SheetTabs store={store} session={session} />
          <StatusBar store={store} phone={false} />
        </div>
      )}
      {menu && <CellMenu store={store} session={session} request={menu} phone={phoneEditing} onClose={() => { setMenu(null); apiRef.current?.focus(); }} />}
    </div>
  );
}

function PhoneBottom({ store, session, api }: { store: DocStore; session: Session; api: React.RefObject<GridApi | null> }) {
  const editing = useSelector(store, (s) => s.edit !== null);
  if (editing) return <div className="phone-bottom"><PhoneEditBar store={store} session={session} api={api} /></div>;
  return (
    <div className="phone-bottom">
      <SheetTabs store={store} session={session} />
      <Toolbar store={store} session={session} api={api} phone />
    </div>
  );
}

/** The right-click menu on the desktop and the long-press action sheet on the phone: the same actions. */
function CellMenu({ store, session, request, phone, onClose }: { store: DocStore; session: Session; request: MenuRequest; phone: boolean; onClose: () => void }) {
  const t = useT();
  const { toast } = useApp();
  const kind = selectionKind(store.range);
  const ro = store.readOnly;
  const copyNow = async () => {
    const text = selectionText(store);
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      toast(t("menu.useKeyboard"), "error");
    }
  };
  const items: (MenuItem | "sep")[] = [
    { label: t("menu.cut"), disabled: ro, onSelect: async () => { await copyNow(); clearContents(store, session); } },
    { label: t("menu.copy"), onSelect: () => void copyNow() },
    {
      label: t("menu.paste"), disabled: ro,
      onSelect: async () => {
        try {
          const text = await navigator.clipboard.readText();
          if (!pasteText(store, session, text)) session.errors.emit({ kind: "invalid_op", reason: "too_many_cells" });
        } catch {
          toast(t("menu.useKeyboard"), "error");
        }
      },
    },
    { label: t("menu.clear"), disabled: ro, onSelect: () => clearContents(store, session) },
    "sep",
    ...(kind !== "cols" && kind !== "all" ? [
      { label: t("menu.insertRow"), disabled: ro, onSelect: () => insertBefore(store, session, "row") },
    ] : []),
    ...(kind !== "rows" && kind !== "all" ? [
      { label: t("menu.insertCol"), disabled: ro, onSelect: () => insertBefore(store, session, "col") },
    ] : []),
    ...(kind !== "cols" && kind !== "all" ? [
      { label: t("menu.deleteRows"), disabled: ro, danger: true, onSelect: () => deleteSelected(store, session, "row") },
    ] : []),
    ...(kind !== "rows" && kind !== "all" ? [
      { label: t("menu.deleteCols"), disabled: ro, danger: true, onSelect: () => deleteSelected(store, session, "col") },
    ] : []),
  ];
  return phone ? <ActionSheet items={items} onClose={onClose} /> : <ContextMenu x={request.x} y={request.y} items={items} onClose={onClose} />;
}
