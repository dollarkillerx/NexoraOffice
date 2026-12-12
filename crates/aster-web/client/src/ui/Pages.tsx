// Pages that are not the editor or the list: a workbook that does not exist,
// a failure to open one, and an address the client does not know.

import { useT } from "./ctx";

export function NotFoundPage({ onBack }: { onBack: () => void }) {
  const t = useT();
  return (
    <main className="page-message">
      <div className="big-mark" aria-hidden="true">?</div>
      <h1>{t("notfound.title")}</h1>
      <p>{t("notfound.body")}</p>
      <button type="button" className="btn primary" onClick={onBack}>{t("notfound.back")}</button>
    </main>
  );
}

export function FailedPage({ onRetry, onBack }: { onRetry: () => void; onBack: () => void }) {
  const t = useT();
  return (
    <main className="page-message">
      <div className="big-mark" aria-hidden="true">!</div>
      <h1>{t("failed.title")}</h1>
      <p>{t("failed.body")}</p>
      <div className="row-actions">
        <button type="button" className="btn" onClick={onBack}>{t("notfound.back")}</button>
        <button type="button" className="btn primary" onClick={onRetry}>{t("common.retry")}</button>
      </div>
    </main>
  );
}

export function UnknownPage({ onBack }: { onBack: () => void }) {
  const t = useT();
  return (
    <main className="page-message">
      <div className="big-mark" aria-hidden="true">404</div>
      <h1>{t("unknown.title")}</h1>
      <p>{t("unknown.body")}</p>
      <button type="button" className="btn primary" onClick={onBack}>{t("notfound.back")}</button>
    </main>
  );
}
