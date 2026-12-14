// The presentation editor: builds the store, the session and the commands for
// one document and lays out the slides panel, the stage, the notes and the
// bar (a row on the desktop, a strip at the bottom on a phone).

import { useCallback, useEffect, useMemo, useState } from "react";
import "../slides.css";
import { SlidesCommands } from "../slides/commands";
import { SlidesSession } from "../store/slidesSession";
import { SlidesStore } from "../store/slidesStore";
import { useApp, useT } from "./ctx";
import { useLayoutMode, useSelector, useVisualViewport } from "./hooks";
import { FailedPage, NotFoundPage } from "./Pages";
import { type PanelKind, PanelHost } from "./Panels";
import { PreviewBanner } from "./PreviewBanner";
import { SlideShow } from "./SlideShow";
import { SlideStage } from "./SlideStage";
import { SlidesBar } from "./SlidesBar";
import { Notes, SlidesPanel } from "./SlidesPanel";
import { ConnectionDot } from "./StatusBar";
import { TopBar } from "./TopBar";
import { useDocSession } from "./useDocSession";

export function SlidesEditor({ docId }: { docId: string }) {
  const { ctx, retry } = useDocSession(docId, (client) => {
    const store = new SlidesStore();
    return { store, session: new SlidesSession(client, store, docId) };
  });
  if (!ctx) return <div className="page-loading" aria-busy="true" />;
  return <EditorBody key={docId} store={ctx.store} session={ctx.session} onRetry={retry} />;
}

function EditorBody({ store, session, onRetry }: { store: SlidesStore; session: SlidesSession; onRetry: () => void }) {
  const t = useT();
  const { navigate, guest, downloadUrl, mediaUrl } = useApp();
  const layout = useLayoutMode();
  const loadState = useSelector(store, (s) => s.loadState);
  const title = useSelector(store, (s) => s.title);
  const role = useSelector(store, (s) => s.role);
  const typing = useSelector(store, (s) => s.editing !== null);
  const previewId = useSelector(store, (s) => s.previewVersion?.id ?? null);
  const [panel, setPanel] = useState<PanelKind | null>(null);
  const [show, setShow] = useState(false);
  const commands = useMemo(() => new SlidesCommands(store, session), [store, session]);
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
  const refocus = useCallback(() => document.querySelector<HTMLElement>(".stage-wrap")?.focus({ preventScroll: true }), []);
  const closeShow = useCallback(() => setShow(false), []);
  const openShow = useCallback(() => {
    session.stopTyping();
    setShow(true);
  }, [session]);

  if (loadState === "not_found") return <NotFoundPage onBack={() => navigate("/")} />;
  if (loadState === "failed") return <FailedPage onRetry={onRetry} onBack={() => navigate("/")} />;
  if (loadState === "removed") return <div className="page-loading" aria-busy="true" />;
  if (loadState === "loading") return <div className="page-loading" aria-busy="true" role="status"><span className="spinner" />{t("common.loading")}</div>;

  const downloads = [{ label: t("s.downloadPptx"), href: downloadUrl(session.docId) }];
  const dockedPanel = panel && panel !== "menu";
  return (
    <div className={`editor md-editor s-editor ${layout.phone ? "phone" : "desktop"}${layout.phone && typing ? " s-typing" : ""}`}>
      <TopBar
        store={store} session={session} panel={panel} setPanel={setPanel} phone={layout.phone} downloads={downloads} downloadLabel={t("s.download")}
        beforeLeave={() => session.stopTyping()}
      />
      {!layout.phone && <SlidesBar store={store} commands={commands} phone={false} onShow={openShow} refocus={refocus} />}
      <PreviewBanner store={store} session={session} />
      <div className="editor-main s-main">
        {!layout.phone && <SlidesPanel store={store} commands={commands} media={media} phone={false} onPick={refocus} />}
        <div className="s-center">
          <SlideStage store={store} session={session} commands={commands} media={media} phone={layout.phone} />
          <Notes store={store} commands={commands} phone={layout.phone} />
          {layout.phone && <SlidesPanel store={store} commands={commands} media={media} phone onPick={refocus} />}
        </div>
        {dockedPanel && <PanelHost kind={panel} phone={layout.phone} overlay={layout.overlay} onClose={() => setPanel(null)} store={store} session={session} />}
      </div>
      <div className="md-bottom">
        <StatusLine store={store} />
        {layout.phone && <SlidesBar store={store} commands={commands} phone onShow={openShow} refocus={refocus} />}
      </div>
      {show && <SlideShow store={store} media={media} onClose={closeShow} />}
    </div>
  );
}

/** How many slides; whether what was done is saved; the connection. */
function StatusLine({ store }: { store: SlidesStore }) {
  const t = useT();
  const n = useSelector(store, (s) => s.shown.order.length);
  const at = useSelector(store, (s) => s.shown.order.indexOf(s.currentSlide ?? -1) + 1);
  const unsaved = useSelector(store, (s) => s.unsaved);
  return (
    <div className="status-bar md-status">
      <span className="stats">{t("s.count", { at, n })}</span>
      <span className="saved">{unsaved > 0 ? t("s.saving") : t("s.saved")}</span>
      <ConnectionDot store={store} />
    </div>
  );
}
