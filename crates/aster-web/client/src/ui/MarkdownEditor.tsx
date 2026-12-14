// The Markdown editor: builds the store and the session for one document and
// lays out the desktop (source and preview side by side, or either alone) or
// the phone (one pane at a time, the formatting bar above the keyboard).
// A document that cannot be edited (a view role, a saved version on show)
// opens on its preview.

import { useCallback, useEffect, useRef, useState } from "react";
import { textStats } from "../md/stats";
import { TextSession } from "../store/textSession";
import { TextStore } from "../store/textStore";
import { IconButton } from "./common";
import { useApp, useT } from "./ctx";
import { useLayoutMode, useSelector, useVisualViewport } from "./hooks";
import { IconImage } from "./icons";
import { MarkdownBar } from "./MarkdownBar";
import { MarkdownPreview } from "./MarkdownPreview";
import { MarkdownSource, type SourceApi } from "./MarkdownSource";
import { FailedPage, NotFoundPage } from "./Pages";
import { type PanelKind, PanelHost } from "./Panels";
import { PreviewBanner } from "./PreviewBanner";
import { ConnectionDot } from "./StatusBar";
import { TopBar } from "./TopBar";
import { useDocSession } from "./useDocSession";

export type MarkdownView = "source" | "both" | "preview";

export function MarkdownEditor({ docId }: { docId: string }) {
  const { ctx, retry } = useDocSession(docId, (client) => {
    const store = new TextStore();
    return { store, session: new TextSession(client, store, docId) };
  });
  if (!ctx) return <div className="page-loading" aria-busy="true" />;
  return <EditorBody key={docId} store={ctx.store} session={ctx.session} onRetry={retry} />;
}

/** Keep two scrolling panes at the same proportion; a scroll one pane was moved to by the other is not passed back. */
function useScrollSync() {
  const source = useRef<HTMLTextAreaElement | null>(null);
  const preview = useRef<HTMLDivElement | null>(null);
  const echo = useRef<HTMLElement | null>(null);
  const follow = (from: HTMLElement, to: HTMLElement | null) => {
    if (echo.current === from) {
      echo.current = null;
      return;
    }
    if (!to) return;
    const range = from.scrollHeight - from.clientHeight;
    const target = to.scrollHeight - to.clientHeight;
    if (range <= 0 || target <= 0) return;
    const next = Math.round((from.scrollTop / range) * target);
    if (Math.abs(to.scrollTop - next) < 1) return;
    echo.current = to;
    to.scrollTop = next;
  };
  return {
    source,
    preview,
    onSourceScroll: (el: HTMLTextAreaElement) => follow(el, preview.current),
    onPreviewScroll: (el: HTMLDivElement) => follow(el, source.current),
  };
}

function EditorBody({ store, session, onRetry }: { store: TextStore; session: TextSession; onRetry: () => void }) {
  const t = useT();
  const { navigate, guest, downloadUrl } = useApp();
  const layout = useLayoutMode();
  const loadState = useSelector(store, (s) => s.loadState);
  const title = useSelector(store, (s) => s.title);
  const role = useSelector(store, (s) => s.role);
  const readOnly = useSelector(store, (s) => s.readOnly);
  const [panel, setPanel] = useState<PanelKind | null>(null);
  const [chosen, setChosen] = useState<MarkdownView | null>(null);
  const [allPictures, setAllPictures] = useState(false);
  const [loaded, setLoaded] = useState<ReadonlySet<string>>(new Set());
  const api = useRef<SourceApi>(null);
  const sync = useScrollSync();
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

  const loadPicture = useCallback((href: string) => setLoaded((s) => new Set(s).add(href)), []);

  if (loadState === "not_found") return <NotFoundPage onBack={() => navigate("/")} />;
  if (loadState === "failed") return <FailedPage onRetry={onRetry} onBack={() => navigate("/")} />;
  if (loadState === "removed") return <div className="page-loading" aria-busy="true" />;
  if (loadState === "loading") return <div className="page-loading" aria-busy="true" role="status"><span className="spinner" />{t("common.loading")}</div>;

  // Which panes show: what the person chose, else the preview alone for a document that cannot be edited, else source (phone) or both (desktop).
  const defaultView: MarkdownView = readOnly ? "preview" : layout.phone ? "source" : "both";
  const view: MarkdownView = chosen ? (layout.phone && chosen === "both" ? "source" : chosen) : defaultView;
  const downloads = [
    { label: t("md.downloadMd"), href: downloadUrl(session.docId) },
    { label: t("md.downloadHtml"), href: downloadUrl(session.docId, { format: "html" }) },
  ];
  const dockedPanel = panel && panel !== "menu";
  const showSource = view !== "preview";
  const showPreview = view !== "source";
  const formatting = !readOnly && showSource;
  return (
    <div className={`editor md-editor ${layout.phone ? "phone" : "desktop"}`}>
      <TopBar store={store} session={session} panel={panel} setPanel={setPanel} phone={layout.phone} downloads={downloads} downloadLabel={t("md.download")} />
      {!layout.phone && formatting && <MarkdownBar store={store} session={session} format={(c) => api.current?.format(c)} phone={false} />}
      <ViewRow view={view} setView={setChosen} phone={layout.phone} allPictures={allPictures} setAllPictures={setAllPictures} showPictures={showPreview} />
      <PreviewBanner store={store} session={session} />
      <div className="editor-main">
        <div className={`md-area view-${view}`}>
          {showSource && (
            <div className="md-pane md-pane-source">
              <MarkdownSource
                ref={api} store={store} session={session} phone={layout.phone}
                onScroll={(el) => { sync.source.current = el; if (showPreview) sync.onSourceScroll(el); }}
              />
            </div>
          )}
          {showPreview && (
            <div className="md-pane md-pane-preview">
              <MarkdownPreview
                ref={sync.preview} store={store} session={session} allPictures={allPictures} loaded={loaded} loadPicture={loadPicture}
                onScroll={showSource ? sync.onPreviewScroll : undefined}
              />
            </div>
          )}
        </div>
        {dockedPanel && <PanelHost kind={panel} phone={layout.phone} overlay={layout.overlay} onClose={() => setPanel(null)} store={store} session={session} />}
      </div>
      <div className="md-bottom">
        <StatusLine store={store} />
        {layout.phone && formatting && <MarkdownBar store={store} session={session} format={(c) => api.current?.format(c)} phone />}
      </div>
    </div>
  );
}

/** The switch between the panes, and the switch that lets pictures from the web load. */
function ViewRow({ view, setView, phone, allPictures, setAllPictures, showPictures }: {
  view: MarkdownView; setView: (v: MarkdownView) => void; phone: boolean;
  allPictures: boolean; setAllPictures: (on: boolean) => void; showPictures: boolean;
}) {
  const t = useT();
  const options: { value: MarkdownView; label: string }[] = phone
    ? [{ value: "source", label: t("md.view.edit") }, { value: "preview", label: t("md.view.preview") }]
    : [{ value: "source", label: t("md.view.source") }, { value: "both", label: t("md.view.both") }, { value: "preview", label: t("md.view.preview") }];
  return (
    <div className="md-viewrow">
      <div className="md-switch" role="group" aria-label={t("md.view.label")}>
        {options.map((o) => (
          <button key={o.value} type="button" className={view === o.value ? "on" : ""} aria-pressed={view === o.value} onClick={() => setView(o.value)}>
            {o.label}
          </button>
        ))}
      </div>
      <span className="spacer" />
      {showPictures && (
        <IconButton label={t("md.loadPictures")} pressed={allPictures} className={phone ? "big" : ""} onClick={() => setAllPictures(!allPictures)}>
          <IconImage />
        </IconButton>
      )}
    </div>
  );
}

/** Characters, words and lines; whether what was typed is saved; the connection. */
function StatusLine({ store }: { store: TextStore }) {
  const t = useT();
  const text = useSelector(store, (s) => s.shown);
  const unsaved = useSelector(store, (s) => s.unsaved);
  const stats = textStats(text);
  return (
    <div className="status-bar md-status">
      <span className="stats">{t("md.stats", { chars: stats.characters, words: stats.words, lines: stats.lines })}</span>
      <span className="saved">{unsaved > 0 ? t("md.saving") : t("md.saved")}</span>
      <ConnectionDot store={store} />
    </div>
  );
}
