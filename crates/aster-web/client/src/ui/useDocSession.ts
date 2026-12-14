// Make the store and the session of one document, start the session, show
// what it says (errors, changes of the person's role, access taken away) and
// dispose of it when the page goes. Both editors use it; what they make is
// their own.

import { useEffect, useRef, useState } from "react";
import type { Client } from "../net/client";
import type { DocSession, DocShell } from "../store/shell";
import { useApp } from "./ctx";

type Made<S extends DocShell, K extends DocSession> = { store: S; session: K & { start(): void } };

export function useDocSession<S extends DocShell, K extends DocSession>(
  docId: string,
  make: (client: Client) => Made<S, K>,
): { ctx: { store: S; session: K } | null; retry: () => void } {
  const app = useApp();
  const [ctx, setCtx] = useState<{ store: S; session: K } | null>(null);
  const [attempt, setAttempt] = useState(0);
  const makeRef = useRef(make);
  makeRef.current = make;

  useEffect(() => {
    const { store, session } = makeRef.current(app.client);
    const off = session.errors.on(app.showError);
    const offEvents = session.events.on((e) => {
      if (e.type === "removed") {
        // The owner took the access away: the document is gone from under us, so say so and go to the list.
        app.toast(app.t("access.removed"), "error");
        app.navigate("/");
      } else if (e.type === "unsaved") {
        app.toast(app.t("text.unsaved"), "error");
      } else {
        app.toast(app.t(e.role === "view" ? "access.nowView" : e.role === "edit" ? "access.nowEdit" : "access.nowOwner"));
      }
    });
    session.start();
    setCtx({ store, session });
    return () => {
      off();
      offEvents();
      session.dispose();
      setCtx(null);
    };
    // `app.showError` is stable for the life of the app.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [docId, app.client, attempt]);

  return { ctx, retry: () => setAttempt((n) => n + 1) };
}
