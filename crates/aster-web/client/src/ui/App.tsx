// The root: who is signed in, language, the connection, toasts, confirmations
// and the routes. Step 0 of section 6 of protocol.md lives here: ask
// `auth.me`, let `decideScreen` pick the screen, and open the WebSocket only
// once there is a session. Everything below reads what it needs through
// `useApp()`. Who the person is is the server's cookie; nothing about it is
// read or kept here.

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { DocKind, DocSummary } from "../protocol";
import { titleFromFileName } from "../doc/kinds";
import { LANG_STORAGE_KEY, type Lang, detectLang, makeT } from "../i18n";
import { Client } from "../net/client";
import { createHttpRpc, type RpcCall } from "../net/rpc";
import { UploadError, uploadDoc } from "../net/upload";
import { WebSocketTransport, defaultSocketUrl } from "../net/ws";
import type { AppError } from "../store/shell";
import { createFakeWorld, fakePictureUrl, parseFakeStart, type FakeWorld } from "../dev/fakeApp";
import { DevBar } from "../dev/DevBar";
import { AccountsPage } from "./AccountsPage";
import {
  ChangePasswordPage, GuestCard, LinkGonePage, NeedsAccountPage, SetupPage, SignInPage, UnreachablePage, type AuthEnv,
} from "./AuthScreens";
import { ConfirmProvider } from "./confirm";
import { AppContext, type AppContextValue, type FakeControls } from "./ctx";
import { errorText, toAppError } from "./errors";
import { DocPage } from "./DocPage";
import { Home } from "./Home";
import { UnknownPage } from "./Pages";
import { docPath, linkOrigin, navigate, useRoute } from "./router";
import { decideScreen, type LinkInfo, type Me } from "./screen";
import { type Toast, ToastHost } from "./Toasts";

type Connection = { client: Client; fake: FakeControls | null; dispose(): void };

/** The developer page's world is made once and lives as long as the page. */
let fakeWorld: FakeWorld | null = null;
function getFakeWorld(): FakeWorld {
  return (fakeWorld ??= createFakeWorld(parseFakeStart(window.location.search)));
}

/** A new connection for a session that now exists: the WebSocket reads the cookie when it opens. */
function connect(world: FakeWorld | null): Connection {
  if (world) {
    const transport = world.server.connect(world.browser);
    transport.autoReconnectMs = 1500;
    const client = new Client(transport);
    return { client, fake: { server: world.server, transport, world }, dispose: () => client.close() };
  }
  const transport = new WebSocketTransport({ url: defaultSocketUrl(window.location) });
  const nudge = () => transport.nudge();
  window.addEventListener("online", nudge);
  const visible = () => {
    if (document.visibilityState === "visible") nudge();
  };
  document.addEventListener("visibilitychange", visible);
  const client = new Client(transport);
  return {
    client,
    fake: null,
    // The listeners go with the connection, or a signed-out page keeps nudging a closed socket.
    dispose: () => {
      window.removeEventListener("online", nudge);
      document.removeEventListener("visibilitychange", visible);
      client.close();
    },
  };
}

export function App({ fake }: { fake: boolean }) {
  const [lang, setLangState] = useState<Lang>(() => detectLang(navigator.languages ?? [navigator.language], safeGet(LANG_STORAGE_KEY)));
  const t = useMemo(() => makeT(lang), [lang]);
  const tRef = useRef(t);
  tRef.current = t;
  const [toasts, setToasts] = useState<Toast[]>([]);
  const nextToast = useRef(1);
  const route = useRoute();
  const world = fake ? getFakeWorld() : null;

  // Who the server says we are; null until `auth.me` answers.
  const [me, setMe] = useState<Me | null>(null);
  const [meFailed, setMeFailed] = useState(false);
  const [notice, setNotice] = useState<"ended" | null>(null);
  const [signInWanted, setSignInWanted] = useState(false);
  const [linkInfo, setLinkInfo] = useState<{ key: string; info: LinkInfo } | null>(null);
  const [conn, setConn] = useState<Connection | null>(null);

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

  // Calls over HTTP. An `unauthorized` answer to one that needs a session ends the session.
  const endedRef = useRef<() => void>(() => {});
  const rpc = useMemo<RpcCall>(() => {
    const onUnauthorized = () => endedRef.current();
    return world ? world.server.rpc(world.browser, onUnauthorized) : createHttpRpc({ onUnauthorized });
  }, [world]);

  const loadMe = useCallback(async () => {
    try {
      const r = await rpc("auth.me", {});
      setMe({ account: r.account, guest: r.guest, setup: r.setup, ...(r.server.public_url ? { publicUrl: r.server.public_url } : {}) });
      setMeFailed(false);
    } catch {
      setMeFailed(true);
    }
  }, [rpc]);
  useEffect(() => {
    void loadMe();
  }, [loadMe]);

  /** The session is over (the server said so, or the person signed out): drop everything open and ask again. */
  const endSession = useCallback((why: "ended" | null) => {
    setNotice(why);
    setSignInWanted(false);
    setLinkInfo(null);
    // The connection closes with the effect below, once there is no session to keep it for.
    setMe(null);
    void loadMe();
  }, [loadMe]);
  endedRef.current = () => endSession("ended");

  const link = route.page === "share" ? route.secret : null;
  const identityKey = me?.account ? `a:${me.account.id}` : me?.guest ? "g" : "-";
  const linkKey = `${link}|${identityKey}`;
  const linkNow: LinkInfo = linkInfo && linkInfo.key === linkKey ? linkInfo.info : { state: "unknown" };
  const screen = decideScreen({ route, me, link: linkNow, signInWanted });

  // The share link of the address: look it up while signed out.
  useEffect(() => {
    if (!link || !me || me.setup || me.account || me.guest || linkNow.state !== "unknown") return;
    let alive = true;
    rpc("share.peek", { secret: link }).then(
      (r) => alive && setLinkInfo({ key: linkKey, info: { state: "peeked", guests: r.guests, title: r.title } }),
      (e: unknown) => alive && setLinkInfo({ key: linkKey, info: toAppError(e).kind === "not_found" ? { state: "gone" } : { state: "unknown" } }),
    );
    return () => {
      alive = false;
    };
  }, [rpc, link, me, linkNow.state, linkKey]);

  // Signed in on a link: open it (`share.open`: an account becomes a member, a guest gets the link), then go on to the doc.
  const openingSecret = screen.kind === "opening_link" ? screen.secret : null;
  useEffect(() => {
    if (!openingSecret) return;
    let alive = true;
    rpc("share.open", { secret: openingSecret }).then(
      (r) => alive && navigate(docPath(r.doc.id), true),
      (e: unknown) => {
        if (!alive) return;
        const err = toAppError(e);
        if (err.kind === "not_found") setLinkInfo({ key: linkKey, info: { state: "gone" } });
        else if (err.reason === "sign_in_required") setLinkInfo({ key: linkKey, info: { state: "needs_account" } });
        else {
          showError(err);
          navigate("/", true);
        }
      },
    );
    return () => {
      alive = false;
    };
  }, [rpc, openingSecret, linkKey, showError]);

  // The WebSocket: opened once there is a session to send with it, closed when the session ends.
  const connectable = me && !me.setup && ((me.account && !me.account.must_change_password) || me.guest) ? identityKey : null;
  useEffect(() => {
    if (!connectable) return;
    const c = connect(world);
    const off = c.client.onUnauthorized(() => endedRef.current());
    setConn(c);
    return () => {
      off();
      c.dispose();
      setConn((now) => (now === c ? null : now));
    };
  }, [connectable, world]);

  const signOut = useCallback(async () => {
    try {
      await rpc("auth.logout", {});
    } catch {
      /* the session is dropped here either way */
    }
    navigate("/", true);
    endSession(null);
  }, [rpc, endSession]);

  const authEnv: AuthEnv = { t, lang, setLang, rpc, onChanged: () => void loadMe() };

  const value = useMemo<AppContextValue | null>(() => {
    if (!conn || !me || (!me.account && !me.guest)) return null;
    return {
      client: conn.client,
      rpc,
      account: me.account,
      guest: me.guest,
      name: me.account?.display_name ?? me.guest?.name ?? "",
      isAdmin: me.account?.admin === true,
      changeName: async (name: string) => {
        const next = name.trim();
        if (me.account) {
          const r = await rpc("auth.update_profile", { display_name: next });
          setMe({ ...me, account: r.account });
        } else {
          await rpc("auth.guest", { name: next });
          setMe({ ...me, guest: { name: next } });
        }
        // Everyone in the open doc sees the new name once the socket says hello again.
        await conn.client.refreshUser().catch(() => {});
      },
      reloadMe: loadMe,
      signOut,
      lang,
      setLang,
      t,
      toast,
      showError,
      navigate,
      upload: async (file: File, kind: DocKind): Promise<DocSummary> => {
        if (conn.fake) {
          // The developer page has no upload endpoint: make an empty doc of that kind named after the file.
          const r = await conn.client.request("doc.create", { kind, title: titleFromFileName(file.name) });
          return r.doc;
        }
        try {
          return await uploadDoc(file, kind);
        } catch (e) {
          if (e instanceof UploadError) throw e;
          throw new UploadError({ kind: "unknown" });
        }
      },
      downloadUrl: (doc, options) =>
        conn.fake ? "#" : options?.version ? `/api/docs/${doc}/versions/${options.version}/download` : `/api/docs/${doc}/download${options?.format ? `?format=${options.format}` : ""}`,
      mediaUrl: (doc, media, version) =>
        conn.fake ? fakePictureUrl(media) : `/api/docs/${encodeURIComponent(doc)}/media/${encodeURIComponent(media)}${version ? `?version=${encodeURIComponent(version)}` : ""}`,
      origin: window.location.origin,
      shareOrigin: linkOrigin(me?.publicUrl, window.location.origin),
      fake: conn.fake,
    };
  }, [conn, me, rpc, loadMe, signOut, lang, setLang, t, toast, showError]);

  let body: React.ReactNode;
  switch (screen.kind) {
    case "loading":
      body = meFailed ? <UnreachablePage env={authEnv} onRetry={() => void loadMe()} /> : <div className="page-loading" aria-busy="true" role="status"><span className="spinner" />{t("common.loading")}</div>;
      break;
    case "setup":
      body = <SetupPage env={authEnv} codeNeeded={screen.codeNeeded} />;
      break;
    case "sign_in":
      body = <SignInPage env={authEnv} notice={notice} />;
      break;
    case "change_password":
      body = <ChangePasswordPage env={authEnv} account={me!.account!} onSignOut={() => void signOut()} />;
      break;
    case "guest_card":
      body = <GuestCard env={authEnv} secret={screen.secret} title={screen.title} onSignIn={() => setSignInWanted(true)} />;
      break;
    case "needs_account":
      body = <NeedsAccountPage env={authEnv} onSignIn={() => setSignInWanted(true)} />;
      break;
    case "link_gone":
      body = <LinkGonePage env={authEnv} onBack={() => navigate("/", true)} />;
      break;
    default:
      // Signed in: the list, a doc, the accounts page, or the step that opens a link. They wait for the connection.
      body = value ? (
        <AppContext.Provider value={value}>
          <ConfirmProvider>
            {screen.kind === "home" && <Home />}
            {screen.kind === "doc" && <DocPage key={screen.id} docId={screen.id} />}
            {screen.kind === "accounts" && <AccountsPage />}
            {screen.kind === "unknown" && <UnknownPage onBack={() => navigate("/")} />}
            {screen.kind === "opening_link" && <div className="page-loading" aria-busy="true" role="status"><span className="spinner" />{t("common.loading")}</div>}
          </ConfirmProvider>
        </AppContext.Provider>
      ) : (
        <div className="page-loading" aria-busy="true" role="status"><span className="spinner" />{t("common.loading")}</div>
      );
  }

  return (
    <>
      {body}
      <ToastHost toasts={toasts} dismiss={dismiss} />
      {world && <DevBar world={world} transport={conn?.fake?.transport ?? null} />}
    </>
  );
}

function safeGet(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}
