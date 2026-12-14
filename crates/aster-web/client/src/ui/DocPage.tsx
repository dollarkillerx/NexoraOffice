// The page of one document. The address does not say what kind it is, so ask
// `doc.get` first and then mount the editor of that kind: the spreadsheet
// editor, the Markdown editor, the Word editor or the presentation editor. A kind this client does not know is told so,
// not opened. A third kind is one more branch here.

import { useEffect, useState } from "react";
import type { DocSummary } from "../protocol";
import { isKnownKind } from "../doc/kinds";
import { RpcError } from "../net/transport";
import { useApp, useT } from "./ctx";
import { MarkdownEditor } from "./MarkdownEditor";
import { FailedPage, NotFoundPage } from "./Pages";
import { SheetEditor } from "./SheetEditor";
import { SlidesEditor } from "./SlidesEditor";
import { WriterEditor } from "./WriterEditor";

type Found = { state: "loading" } | { state: "found"; doc: DocSummary } | { state: "not_found" } | { state: "failed" };

export function DocPage({ docId }: { docId: string }) {
  const { client, navigate } = useApp();
  const t = useT();
  const [found, setFound] = useState<Found>({ state: "loading" });
  const [status, setStatus] = useState(client.status);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => client.onStatus(setStatus), [client]);
  useEffect(() => {
    if (status !== "ready" || found.state === "found") return;
    let alive = true;
    client.request("doc.get", { doc: docId }).then(
      (r) => alive && setFound({ state: "found", doc: r.doc }),
      (e: unknown) => alive && setFound(e instanceof RpcError && e.kind === "not_found" ? { state: "not_found" } : { state: "failed" }),
    );
    return () => {
      alive = false;
    };
  }, [client, status, docId, attempt, found.state]);

  if (found.state === "not_found") return <NotFoundPage onBack={() => navigate("/")} />;
  if (found.state === "failed") return <FailedPage onRetry={() => { setFound({ state: "loading" }); setAttempt((n) => n + 1); }} onBack={() => navigate("/")} />;
  if (found.state === "loading") return <div className="page-loading" aria-busy="true" role="status"><span className="spinner" />{t("common.loading")}</div>;

  const kind = found.doc.kind;
  if (!isKnownKind(kind)) return <UnsupportedKindPage onBack={() => navigate("/")} />;
  return kind === "sheet" ? <SheetEditor docId={docId} /> : kind === "writer" ? <WriterEditor docId={docId} /> : kind === "slides" ? <SlidesEditor docId={docId} /> : <MarkdownEditor docId={docId} />;
}

function UnsupportedKindPage({ onBack }: { onBack: () => void }) {
  const t = useT();
  return (
    <main className="page-message">
      <div className="big-mark" aria-hidden="true">?</div>
      <h1>{t("kind.unsupportedTitle")}</h1>
      <p>{t("kind.unsupportedBody")}</p>
      <button type="button" className="btn primary" onClick={onBack}>{t("notfound.back")}</button>
    </main>
  );
}
