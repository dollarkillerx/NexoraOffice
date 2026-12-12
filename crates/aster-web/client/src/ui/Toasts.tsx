// Short messages that fade by themselves, announced politely to screen readers.

import { useEffect } from "react";

export type Toast = { id: number; text: string; kind: "info" | "error" };

export function ToastHost({ toasts, dismiss }: { toasts: Toast[]; dismiss: (id: number) => void }) {
  return (
    <div className="toast-host" aria-live="polite" role="status">
      {toasts.map((t) => (
        <ToastItem key={t.id} toast={t} dismiss={dismiss} />
      ))}
    </div>
  );
}

function ToastItem({ toast, dismiss }: { toast: Toast; dismiss: (id: number) => void }) {
  useEffect(() => {
    const id = setTimeout(() => dismiss(toast.id), toast.kind === "error" ? 6000 : 3500);
    return () => clearTimeout(id);
  }, [toast, dismiss]);
  return (
    <button type="button" className={`toast ${toast.kind}`} onClick={() => dismiss(toast.id)}>
      {toast.text}
    </button>
  );
}
