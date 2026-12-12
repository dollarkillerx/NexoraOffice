// Small pieces the side panels share: loading a value with a retry, the
// "nothing here" and "could not load" lines, and copying text.

import { useEffect, useState } from "react";
import { useT } from "./ctx";

/** Load something, show a state for loading and for failing, and reload on demand. */
export function useLoaded<T>(load: () => Promise<T>, deps: unknown[]): { data: T | null; error: boolean; loading: boolean; reload: () => void } {
  const [state, setState] = useState<{ data: T | null; error: boolean; loading: boolean }>({ data: null, error: false, loading: true });
  const [n, setN] = useState(0);
  useEffect(() => {
    let alive = true;
    load().then(
      (data) => alive && setState({ data, error: false, loading: false }),
      () => alive && setState((s) => ({ ...s, error: true, loading: false })),
    );
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [...deps, n]);
  return { ...state, reload: () => setN((x) => x + 1) };
}

export function Empty({ children }: { children: React.ReactNode }) {
  return <p className="panel-empty">{children}</p>;
}

export function LoadError({ onRetry }: { onRetry: () => void }) {
  const t = useT();
  return (
    <div className="panel-empty">
      <p>{t("panel.loadFailed")}</p>
      <button type="button" className="btn" onClick={onRetry}>{t("common.retry")}</button>
    </div>
  );
}


export function copyToClipboard(text: string): Promise<boolean> {
  if (navigator.clipboard?.writeText && window.isSecureContext) {
    return navigator.clipboard.writeText(text).then(() => true, () => false);
  }
  const ta = document.createElement("textarea");
  ta.value = text;
  ta.style.position = "fixed";
  ta.style.opacity = "0";
  document.body.appendChild(ta);
  ta.select();
  let ok = false;
  try {
    ok = document.execCommand("copy");
  } catch {
    ok = false;
  }
  ta.remove();
  return Promise.resolve(ok);
}

