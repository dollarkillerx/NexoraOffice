// A confirmation dialog as a promise: `await confirm({...})` is true when the
// person agrees. The provider renders the dialog; components only call it.

import { createContext, type ReactNode, useCallback, useContext, useState } from "react";
import { Modal } from "./common";
import { useT } from "./ctx";

export type ConfirmOptions = { title: string; message?: string; confirm: string; danger?: boolean };
type Pending = ConfirmOptions & { resolve: (ok: boolean) => void };

const ConfirmContext = createContext<((o: ConfirmOptions) => Promise<boolean>) | null>(null);

export function ConfirmProvider({ children }: { children: ReactNode }) {
  const t = useT();
  const [pending, setPending] = useState<Pending | null>(null);
  const confirm = useCallback((o: ConfirmOptions) => new Promise<boolean>((resolve) => setPending({ ...o, resolve })), []);
  const close = (ok: boolean) => {
    pending?.resolve(ok);
    setPending(null);
  };
  return (
    <ConfirmContext.Provider value={confirm}>
      {children}
      {pending && (
        <Modal
          title={pending.title}
          onClose={() => close(false)}
          actions={
            <>
              <button type="button" className="btn" onClick={() => close(false)}>{t("common.cancel")}</button>
              <button type="button" className={`btn primary${pending.danger ? " danger" : ""}`} onClick={() => close(true)}>{pending.confirm}</button>
            </>
          }
        >
          {pending.message ? <p>{pending.message}</p> : null}
        </Modal>
      )}
    </ConfirmContext.Provider>
  );
}

export function useConfirm(): (o: ConfirmOptions) => Promise<boolean> {
  const c = useContext(ConfirmContext);
  if (!c) throw new Error("outside of ConfirmProvider");
  return c;
}
