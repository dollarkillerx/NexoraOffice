// The Word editor: builds the store and the session for one document and lays
// out the page, the formatting bar (a row on the desktop, a strip above the
// keyboard on the phone), the banner for what the file holds that the editor
// does not show, and the panels.

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { WriterInfo } from "../protocol";
import { WriterSession } from "../store/writerSession";
import { WriterStore } from "../store/writerStore";
import { WriterCommands } from "../writer/commands";
import { useApp, useT } from "./ctx";
import { useLayoutMode, useSelector, useVisualViewport } from "./hooks";
import { FailedPage, NotFoundPage } from "./Pages";
import { type PanelKind, PanelHost } from "./Panels";
import { PreviewBanner } from "./PreviewBanner";
import { ConnectionDot } from "./StatusBar";
import { TopBar } from "./TopBar";
import { useDocSession } from "./useDocSession";
import { WriterBar } from "./WriterBar";
import { WriterSurface } from "./WriterSurface";

export function WriterEditor({ docId }: { docId: string }) {
  const { ctx, retry } = useDocSession(docId, (client) => {
    const store = new WriterStore();
    return { store, session: new WriterSession(client, store, docId) };
  });
  if (!ctx) return <div className="page-loading" aria-busy="true" />;
  return <EditorBody key={docId} store={ctx.store} session={ctx.session} onRetry={retry} />;
}

/** What the file holds that this editor does not show, in words; empty when nothing. */
export function keptThings(kept: WriterInfo["kept"], t: ReturnType<typeof useT>): string[] {
  const out: string[] = [];
  if (kept.headers_footers) out.push(t("w.kept.headers"));
  if (kept.footnotes > 0) out.push(t("w.kept.footnotes", { n: kept.footnotes }));
  if (kept.comments > 0) out.push(t("w.kept.comments", { n: kept.comments }));
  if (kept.tracked_changes) out.push(t("w.kept.tracked"));
  if (kept.drawings > 0) out.push(t("w.kept.drawings", { n: kept.drawings }));
  return out;
}

function KeptBanner({ store, docId }: { store: WriterStore; docId: string }) {
  const t = useT();
  const info = useSelector(store, (s) => s.shownInfo);
  const [hidden, setHidden] = useState<string | null>(() => sessionStorage.getItem(`w-kept-${docId}`));
  if (!info) return null;
  const things = keptThings(info.kept, t);
  const key = things.join("|");
  if (things.length === 0 || hidden === key) return null;
  return (
    <div className="w-kept" role="note">
      <span>{t("w.kept.lead", { list: things.join(", ") })}</span>
      <span className="spacer" />
      <button type="button" className="btn" onClick={() => { sessionStorage.setItem(`w-kept-${docId}`, key); setHidden(key); }}>{t("w.kept.hide")}</button>
    </div>
  );
}

function EditorBody({ store, session, onRetry }: { store: WriterStore; session: WriterSession; onRetry: () => void }) {
  const t = useT();
  const { navigate, guest, downloadUrl, mediaUrl, toast } = useApp();
  const layout = useLayoutMode();
  const loadState = useSelector(store, (s) => s.loadState);
  const title = useSelector(store, (s) => s.title);
  const role = useSelector(store, (s) => s.role);
  const readOnly = useSelector(store, (s) => s.readOnly);
  const info = useSelector(store, (s) => s.shownInfo);
  const previewId = useSelector(store, (s) => s.previewVersion?.id ?? null);
  const [panel, setPanel] = useState<PanelKind | null>(null);
  const [linkAsk, setLinkAsk] = useState(false);
  const commands = useMemo(() => new WriterCommands(store, session), [store, session]);
  const focusRef = useRef<(() => void) | null>(null);
  useVisualViewport(layout.phone);

  const panelAllowed = panel !== "share" || role === "owner";
  const aiAllowed = panel !== "access" || (!guest && (role === "owner" || role === "edit"));
  useEffect(() => {
    if (!panelAllowed || !aiAllowed) setPanel(null);
  }, [panelAllowed, aiAllowed]);
  useEffect(() => {
    document.title = title ? `${title} · Aster Office` : "Aster Office";
    return () => {
      document.title = "Aster Office";
    };
  }, [title]);

  const media = useCallback((m: string) => mediaUrl(session.docId, m, previewId ?? undefined), [mediaUrl, session.docId, previewId]);
  const refocus = useCallback(() => focusRef.current?.(), []);
  const openLink = useCallback(() => setLinkAsk(true), []);

  if (loadState === "not_found") return <NotFoundPage onBack={() => navigate("/")} />;
  if (loadState === "failed") return <FailedPage onRetry={onRetry} onBack={() => navigate("/")} />;
  if (loadState === "removed") return <div className="page-loading" aria-busy="true" />;
  if (loadState === "loading") return <div className="page-loading" aria-busy="true" role="status"><span className="spinner" />{t("common.loading")}</div>;

  const downloads = [{ label: t("w.downloadDocx"), href: downloadUrl(session.docId) }];
  const dockedPanel = panel && panel !== "menu";
  const pageInfo = info?.page;
  const textWidth = pageInfo ? Math.max(240, pageInfo.width - pageInfo.margin.left - pageInfo.margin.right) : 640;
  return (
    <div className={`editor md-editor w-editor ${layout.phone ? "phone" : "desktop"}`}>
      <TopBar store={store} session={session} panel={panel} setPanel={setPanel} phone={layout.phone} downloads={downloads} downloadLabel={t("w.download")} />
      {!layout.phone && !readOnly && <WriterBar store={store} commands={commands} phone={false} onLink={openLink} refocus={refocus} />}
      <PreviewBanner store={store} session={session} />
      <KeptBanner store={store} docId={session.docId} />
      <div className="editor-main">
        <WriterSurface store={store} session={session} commands={commands} media={media} textWidth={textWidth} pageWidth={pageInfo?.width ?? textWidth + 192} marginX={pageInfo?.margin.left ?? 96} phone={layout.phone} onLink={openLink} label={t("w.page")} focusRef={focusRef} />
        {dockedPanel && <PanelHost kind={panel} phone={layout.phone} overlay={layout.overlay} onClose={() => setPanel(null)} store={store} session={session} />}
        {linkAsk && !readOnly && (
          <LinkAsk
            onClose={() => { setLinkAsk(false); refocus(); }}
            onApply={(address) => {
              if (commands.link(address)) return true;
              toast(t("w.linkBad"), "error");
              return false;
            }}
          />
        )}
      </div>
      <div className="md-bottom">
        <StatusLine store={store} />
        {layout.phone && !readOnly && <WriterBar store={store} commands={commands} phone onLink={openLink} refocus={refocus} />}
      </div>
    </div>
  );
}

/** A small box to type a link address in; the page keeps its selection meanwhile. */
function LinkAsk({ onApply, onClose }: { onApply: (address: string) => boolean; onClose: () => void }) {
  const t = useT();
  const [value, setValue] = useState("https://");
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    input.current?.focus();
    input.current?.select();
  }, []);
  const apply = (address: string) => {
    if (onApply(address)) onClose();
  };
  return (
    <form
      className="w-link-ask" onSubmit={(e) => { e.preventDefault(); apply(value); }}
      onKeyDown={(e) => { if (e.key === "Escape") onClose(); }}
    >
      <label>
        <span>{t("w.linkAddress")}</span>
        <input ref={input} type="url" inputMode="url" autoCapitalize="none" autoCorrect="off" value={value} onChange={(e) => setValue(e.target.value)} />
      </label>
      <div className="w-link-actions">
        <button type="button" className="btn" onClick={() => apply("")}>{t("w.linkRemove")}</button>
        <span className="spacer" />
        <button type="button" className="btn" onClick={onClose}>{t("common.cancel")}</button>
        <button type="submit" className="btn primary">{t("w.linkApply")}</button>
      </div>
    </form>
  );
}

/** How many paragraphs; whether what was typed is saved; the connection. */
function StatusLine({ store }: { store: WriterStore }) {
  const t = useT();
  const n = useSelector(store, (s) => s.shown.paragraphIds().length);
  const unsaved = useSelector(store, (s) => s.unsaved);
  return (
    <div className="status-bar md-status">
      <span className="stats">{t("w.paragraphs", { n })}</span>
      <span className="saved">{unsaved > 0 ? t("w.saving") : t("w.saved")}</span>
      <ConnectionDot store={store} />
    </div>
  );
}
