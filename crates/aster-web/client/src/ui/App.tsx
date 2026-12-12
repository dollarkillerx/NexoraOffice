// The root: identity and language, the connection, toasts, confirmations and
// the two routes. Everything below reads what it needs through `useApp()`.

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { WorkbookSummary } from "../protocol";
import { LANG_STORAGE_KEY, type Lang, detectLang, makeT } from "../i18n";
import { Client } from "../net/client";
import { type StoredIdentity, loadIdentity, saveIdentity, withName } from "../net/identity";
import { UploadError, uploadWorkbook } from "../net/upload";
import { WebSocketTransport, defaultSocketUrl } from "../net/ws";
import type { AppError } from "../store/session";
import { createFakeServer, startSimulation, type Simulation } from "../dev/fakeApp";
import { DevBar } from "../dev/DevBar";
import { ConfirmProvider } from "./confirm";
import { AppContext, type AppContextValue, type FakeControls } from "./ctx";
import { errorText } from "./errors";
import { Editor } from "./Editor";
import { Home } from "./Home";
import { NameCard } from "./NameCard";
import { UnknownPage } from "./Pages";
import { navigate, useRoute } from "./router";
import { type Toast, ToastHost } from "./Toasts";

type Connection = { client: Client; fake: FakeControls | null; sim: Simulation | null };
let connection: Connection | null = null;

/** One connection for the life of the page; made when the person's name is known. */
function getConnection(identity: StoredIdentity, useFake: boolean): Connection {
  if (connection) return connection;
  if (useFake) {
    const { server, transport } = createFakeServer();
    const sim = startSimulation(server);
    connection = { client: new Client(transport, identity), fake: { server, transport }, sim };
  } else {
    const transport = new WebSocketTransport({ url: defaultSocketUrl(window.location) });
    const nudge = () => transport.nudge();
    window.addEventListener("online", nudge);
    document.addEventListener("visibilitychange", () => {
      if (document.visibilityState === "visible") nudge();
    });
    connection = { client: new Client(transport, identity), fake: null, sim: null };
  }
  return connection;
}

export function App({ fake }: { fake: boolean }) {
  const [identity, setIdentity] = useState<StoredIdentity | null>(() => loadIdentity(window.localStorage));
  const [lang, setLangState] = useState<Lang>(() => detectLang(navigator.languages ?? [navigator.language], safeGet(LANG_STORAGE_KEY)));
  const t = useMemo(() => makeT(lang), [lang]);
  const tRef = useRef(t);
  tRef.current = t;
  const [toasts, setToasts] = useState<Toast[]>([]);
  const nextToast = useRef(1);
  const route = useRoute();

  useEffect(() => {
    document.documentElement.lang = lang === "zh-Hans" ? "zh-Hans" : lang;
  }, [lang]);

  const setLang = useCallback((l: Lang) => {
    setLangState(l);
    try {
      window.localStorage.setItem(LANG_STORAGE_KEY, l);
    } catch {
      /* private mode */
    }
  }, []);

  const toast = useCallback((text: string, kind: "info" | "error" = "info") => {
    setToasts((list) => (list.some((x) => x.text === text) ? list : [...list.slice(-2), { id: nextToast.current++, text, kind }]));
  }, []);
  const dismiss = useCallback((id: number) => setToasts((list) => list.filter((x) => x.id !== id)), []);
  const showError = useCallback((e: AppError) => toast(errorText(tRef.current, e), "error"), [toast]);

  const conn = identity ? getConnection(identity, fake) : null;

  const value = useMemo<AppContextValue | null>(() => {
    if (!identity || !conn) return null;
    return {
      client: conn.client,
      name: identity.name,
      setName: (name: string) => {
        const next = withName(identity, name);
        saveIdentity(window.localStorage, next);
        setIdentity(next);
        void conn.client.rename(next.name).catch(() => {});
      },
      lang,
      setLang,
      t,
      toast,
      showError,
      navigate,
      upload: async (file: File): Promise<WorkbookSummary> => {
        if (conn.fake) {
          // The developer page has no upload endpoint: make an empty workbook named after the file.
          const r = await conn.client.request("workbook.create", { title: file.name.replace(/\.xlsx$/i, "") });
          return r.workbook;
        }
        try {
          return await uploadWorkbook(file);
        } catch (e) {
          if (e instanceof UploadError) throw e;
          throw new UploadError({ kind: "unknown" });
        }
      },
      downloadUrl: (workbook, version) =>
        conn.fake ? "#" : version ? `/api/workbooks/${workbook}/versions/${version}/download` : `/api/workbooks/${workbook}/download`,
      origin: window.location.origin,
      fake: conn.fake,
    };
  }, [identity, conn, lang, setLang, t, toast, showError]);

  if (!identity || !value) {
    return (
      <>
        <NameCard t={t} lang={lang} setLang={setLang} onDone={(name) => {
          const next = withName(null, name);
          saveIdentity(window.localStorage, next);
          setIdentity(next);
        }} />
      </>
    );
  }

  return (
    <AppContext.Provider value={value}>
      <ConfirmProvider>
        {route.page === "home" && <Home />}
        {route.page === "editor" && <Editor key={route.id} workbookId={route.id} />}
        {route.page === "unknown" && <UnknownPage onBack={() => navigate("/")} />}
      </ConfirmProvider>
      <ToastHost toasts={toasts} dismiss={dismiss} />
      {conn?.fake && conn.sim && <DevBar fake={conn.fake} sim={conn.sim} />}
    </AppContext.Provider>
  );
}

function safeGet(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}
