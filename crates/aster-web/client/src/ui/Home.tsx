// The home page: who is signed in, their workbooks and the ones shared with
// them, a new spreadsheet and an upload (also by dropping a file on the page).
// A guest sees only what their links open, and cannot make or upload.

import { useEffect, useRef, useState } from "react";
import type { WorkbookSummary } from "../protocol";
import { LANGUAGES, type Lang, timeAgo } from "../i18n";
import { UploadError } from "../net/upload";
import { IconPlus, IconSheet, IconUpload } from "./icons";
import { AccountMenu } from "./account";
import { useApp, useT } from "./ctx";
import { useLayoutMode, useMedia, useTick } from "./hooks";
import { ConnectionBanner } from "./ConnectionBanner";

export function Home() {
  const app = useApp();
  const { client, navigate, upload, showError, lang, setLang, guest, signOut } = app;
  const t = useT();
  // Nobody drags a file onto a phone or a touch screen, so the hint would only be noise.
  const coarse = useMedia("(pointer: coarse)");
  const touch = coarse || useLayoutMode().phone;
  const now = (useTick(30_000), Date.now());
  const [list, setList] = useState<WorkbookSummary[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState<"new" | "upload" | null>(null);
  const [dragging, setDragging] = useState(false);
  const [status, setStatus] = useState(client.status);
  const file = useRef<HTMLInputElement>(null);
  const [reloadKey, setReloadKey] = useState(0);

  useEffect(() => client.onStatus(setStatus), [client]);
  useEffect(() => {
    if (status !== "ready") return;
    let alive = true;
    client.request("workbook.list", {}).then(
      (r) => {
        if (!alive) return;
        setList(r.workbooks);
        setFailed(false);
      },
      () => alive && setFailed(true),
    );
    return () => {
      alive = false;
    };
  }, [client, status, reloadKey]);
  useEffect(() => {
    document.title = "Aster Office";
  }, []);

  const create = async () => {
    if (busy) return;
    setBusy("new");
    try {
      const r = await client.request("workbook.create", { title: t("home.untitled") });
      navigate(`/w/${r.workbook.id}`);
    } catch (e) {
      showError({ kind: "unknown" });
      void e;
    } finally {
      setBusy(null);
    }
  };

  const doUpload = async (f: File | undefined) => {
    if (!f || busy || guest) return;
    setBusy("upload");
    try {
      const wb = await upload(f);
      navigate(`/w/${wb.id}`);
    } catch (e) {
      showError(e instanceof UploadError ? e.appError : { kind: "unknown" });
    } finally {
      setBusy(null);
    }
  };

  // Dropping a file anywhere on the page uploads it.
  useEffect(() => {
    let depth = 0;
    const hasFiles = (e: DragEvent) => Array.from(e.dataTransfer?.types ?? []).includes("Files");
    const enter = (e: DragEvent) => {
      if (!hasFiles(e) || guest) return;
      depth++;
      setDragging(true);
    };
    const leave = () => {
      depth = Math.max(0, depth - 1);
      if (depth === 0) setDragging(false);
    };
    const over = (e: DragEvent) => {
      if (hasFiles(e)) e.preventDefault();
    };
    const drop = (e: DragEvent) => {
      if (!hasFiles(e) || guest) return;
      e.preventDefault();
      depth = 0;
      setDragging(false);
      void doUpload(e.dataTransfer?.files[0]);
    };
    window.addEventListener("dragenter", enter);
    window.addEventListener("dragleave", leave);
    window.addEventListener("dragover", over);
    window.addEventListener("drop", drop);
    return () => {
      window.removeEventListener("dragenter", enter);
      window.removeEventListener("dragleave", leave);
      window.removeEventListener("dragover", over);
      window.removeEventListener("drop", drop);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [busy, guest]);

  const offline = status !== "ready";
  const own = list?.filter((w) => w.role === "owner") ?? [];
  const shared = list?.filter((w) => w.role !== "owner") ?? [];
  return (
    <main className="home">
      <header className="home-head">
        <div className="brand"><span className="logo" aria-hidden="true">✦</span> Aster Office</div>
        <div className="home-tools">
          <select className="lang-select" aria-label={t("menu.language")} value={lang} onChange={(e) => setLang(e.target.value as Lang)}>
            {(Object.keys(LANGUAGES) as Lang[]).map((c) => <option key={c} value={c}>{LANGUAGES[c].label}</option>)}
          </select>
          <AccountMenu />
        </div>
      </header>

      <section className="home-main">
        <div className="home-title">
          <h1>{t("home.title")}</h1>
          {!guest && (
            <div className="home-actions">
              <button type="button" className="btn primary big" disabled={busy !== null || offline} onClick={() => void create()}>
                <IconPlus /> {t("home.new")}
              </button>
              <button type="button" className="btn big" disabled={busy !== null || offline} onClick={() => file.current?.click()}>
                <IconUpload /> {t("home.upload")}
              </button>
              <input ref={file} type="file" hidden accept=".xlsx,application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
                onChange={(e) => { void doUpload(e.target.files?.[0]); e.target.value = ""; }} />
            </div>
          )}
        </div>

        {guest && (
          <p className="banner guest-line">
            <span>{t("home.guestHint")}</span>
            <button type="button" className="link" onClick={() => void signOut()}>{t("home.guestSignIn")}</button>
          </p>
        )}

        <ConnectionBanner status={status} />

        {list === null && !failed ? (
          <ul className="wb-list" aria-busy="true" aria-label={t("common.loading")}>
            {[0, 1, 2].map((i) => <li key={i} className="wb-card skeleton"><span /><span /></li>)}
          </ul>
        ) : null}
        {failed && list === null ? (
          <div className="empty-state">
            <p>{t("home.loadFailed")}</p>
            <button type="button" className="btn" onClick={() => setReloadKey((k) => k + 1)}>{t("common.retry")}</button>
          </div>
        ) : null}
        {list && list.length === 0 ? (
          <div className="empty-state">
            <div className="empty-art" aria-hidden="true"><IconSheet /></div>
            <h2>{guest ? t("home.guestEmptyTitle") : t("home.emptyTitle")}</h2>
            <p>{guest ? t("home.guestEmptyBody") : t("home.emptyBody")}</p>
          </div>
        ) : null}
        {own.length > 0 ? <WorkbookGroup title={shared.length > 0 ? t("home.mine") : null} list={own} now={now} /> : null}
        {shared.length > 0 ? <WorkbookGroup title={t("home.shared")} list={shared} now={now} /> : null}
        {!touch && !guest && <p className="home-hint">{t("home.dropHint")}</p>}
      </section>

      {dragging && <div className="drop-overlay" aria-hidden="true"><div><IconUpload /> {t("home.drop")}</div></div>}
    </main>
  );
}

/** A heading and the cards of some workbooks; a workbook someone else owns says whose, and what the person may do with it. */
function WorkbookGroup({ title, list, now }: { title: string | null; list: WorkbookSummary[]; now: number }) {
  const t = useT();
  const { navigate, lang } = useApp();
  return (
    <section className="wb-group">
      {title ? <h2 className="group-heading">{title}</h2> : null}
      <ul className="wb-list">
        {list.map((w) => (
          <li key={w.id}>
            <a className="wb-card" href={`/w/${w.id}${window.location.search}`} onClick={(e) => {
              if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
              e.preventDefault();
              navigate(`/w/${w.id}`);
            }}>
              <span className="wb-icon" aria-hidden="true"><IconSheet /></span>
              <span className="wb-text">
                <strong>{w.title || t("home.untitled")}</strong>
                <span className="meta">
                  {w.role !== "owner" ? `${t("home.owner", { name: w.owner })} · ` : ""}
                  {t("home.changed", { when: timeAgo(w.updated_at, now, lang) })}
                </span>
              </span>
              {w.role !== "owner" ? <span className={`badge role-${w.role}`}>{t(w.role === "edit" ? "role.edit" : "role.view")}</span> : null}
            </a>
          </li>
        ))}
      </ul>
    </section>
  );
}
