// The panels: versions, history, AI access and people. On the desktop they
// open in a column on the right; on the phone they are full-screen sheets.
// Each one loads its own data through the session's connection.

import { useEffect, useRef, useState } from "react";
import type { HistoryEntry, TokenInfo, User, Version } from "../protocol";
import { dateTime, formatBytes, timeAgo } from "../i18n";
import type { DocSession, DocShell } from "../store/shell";
import { Avatar, FullSheet, IconButton } from "./common";
import { useConfirm } from "./confirm";
import { useApp, useT } from "./ctx";
import { toAppError } from "./errors";
import { Empty, LoadError, copyToClipboard, useLoaded } from "./panelKit";
import { SharePanel } from "./SharePanel";
import { useSelector, useTick } from "./hooks";
import { IconClose, IconCopy, IconDownload, IconSparkle } from "./icons";

export type PanelKind = "versions" | "history" | "access" | "share" | "people" | "menu";

type PanelProps = {
  store: DocShell;
  session: DocSession;
  /** A sheet jumps to the range an entry of the history names; a text document has none. */
  onShowRange?: (sheetName: string | null, range: string | null) => void;
};

/** The frame of a docked or overlay panel: title and close button. */
export function PanelFrame({ title, onClose, children, overlay }: { title: string; onClose: () => void; children: React.ReactNode; overlay: boolean }) {
  const t = useT();
  return (
    <aside className={`side-panel${overlay ? " overlay" : ""}`} aria-label={title}>
      <header className="panel-head">
        <h2>{title}</h2>
        <IconButton label={t("common.close")} onClick={onClose}><IconClose /></IconButton>
      </header>
      <div className="panel-body">{children}</div>
    </aside>
  );
}

export function PanelHost({ kind, phone, overlay, onClose, ...props }: PanelProps & { kind: PanelKind; phone: boolean; overlay: boolean; onClose: () => void }) {
  const t = useT();
  const titles: Record<PanelKind, string> = {
    versions: t("panel.versions"), history: t("panel.history"), access: t("panel.access"), share: t("panel.share"),
    people: t("panel.people"), menu: t("menu.title"),
  };
  const body =
    kind === "versions" ? <VersionsPanel {...props} />
    : kind === "history" ? <HistoryPanel {...props} />
    : kind === "access" ? <AccessPanel {...props} />
    : kind === "share" ? <SharePanel {...props} />
    : kind === "people" ? <PeoplePanel {...props} />
    : null;
  if (!body) return null;
  if (phone) return <FullSheet title={titles[kind]} onClose={onClose}>{body}</FullSheet>;
  return <PanelFrame title={titles[kind]} onClose={onClose} overlay={overlay}>{body}</PanelFrame>;
}

// Versions -----------------------------------------------------------------------------------

export function VersionsPanel({ store, session }: PanelProps) {
  const t = useT();
  const { lang, toast, showError, downloadUrl } = useApp();
  const confirm = useConfirm();
  const tick = useSelector(store, (s) => s.versionsTick);
  const previewing = useSelector(store, (s) => s.previewVersion?.id ?? null);
  const canEdit = useSelector(store, (s) => s.canEdit);
  const now = (useTick(30_000), Date.now());
  const [name, setName] = useState("");
  const [saving, setSaving] = useState(false);
  const { data, error, loading, reload } = useLoaded(
    () => session.client.request("version.list", { doc: session.docId }).then((r) => r.versions),
    [tick, session],
  );

  const save = async () => {
    const n = name.trim();
    if (!n || saving) return;
    setSaving(true);
    try {
      await session.saveVersion(n);
      setName("");
      toast(t("versions.saved"));
      reload();
    } catch (e) {
      showError(toAppError(e));
    } finally {
      setSaving(false);
    }
  };

  const restore = async (v: Version) => {
    const label = v.name || t(`versions.kind.${v.kind}` as const);
    if (!(await confirm({ title: t("versions.restoreTitle", { name: label }), message: t("versions.restoreBody"), confirm: t("versions.restore") }))) return;
    try {
      await session.restoreVersion(v.id);
      toast(t("versions.restored"));
    } catch (e) {
      showError(toAppError(e));
    }
  };

  return (
    <div className="panel-stack">
      {canEdit ? (
        <form className="version-form" onSubmit={(e) => { e.preventDefault(); void save(); }}>
          <label className="field">
            <span>{t("versions.name")}</span>
            <input value={name} maxLength={80} placeholder={t("versions.namePlaceholder")} onChange={(e) => setName(e.target.value)} />
          </label>
          <button type="submit" className="btn primary" disabled={!name.trim() || saving}>{t("versions.save")}</button>
        </form>
      ) : (
        <p className="explain">{t("versions.readOnlyNote")}</p>
      )}
      {loading && !data ? <Empty>{t("common.loading")}</Empty> : null}
      {error && !data ? <LoadError onRetry={reload} /> : null}
      {data && data.length === 0 ? <Empty>{t("versions.empty")}</Empty> : null}
      <ul className="rows">
        {data?.map((v) => (
          <li key={v.id} className={`row-card${previewing === v.id ? " on" : ""}`}>
            <div className="row-main">
              <strong>{v.name || t(`versions.kind.${v.kind}` as const)}</strong>
              <span className="meta">
                {dateTime(v.created_at, lang)} · {timeAgo(v.created_at, now, lang)}
                {v.by ? ` · ${v.by.name}${v.by.kind === "ai" ? " ✦" : ""}` : ""}
                {` · ${formatBytes(v.size)}`}
              </span>
              {v.kind !== "named" ? <span className="badge">{t(`versions.kind.${v.kind}` as const)}</span> : null}
            </div>
            <div className="row-actions">
              {previewing === v.id ? (
                <button type="button" className="btn" onClick={() => session.closePreview()}>{t("versions.backToNow")}</button>
              ) : (
                <button type="button" className="btn" onClick={() => void session.openPreview(v)}>{t("versions.preview")}</button>
              )}
              {canEdit && <button type="button" className="btn" onClick={() => void restore(v)}>{t("versions.restore")}</button>}
              <a className="btn icon" href={downloadUrl(session.docId, { version: v.id })} download aria-label={t("versions.download")} title={t("versions.download")}><IconDownload /></a>
            </div>
          </li>
        ))}
      </ul>
    </div>
  );
}

// History ---------------------------------------------------------------------------------------

const PAGE = 50;

export function HistoryPanel({ store, session, onShowRange }: PanelProps) {
  const t = useT();
  const { lang } = useApp();
  const seq = useSelector(store, (s) => s.seq);
  const now = (useTick(30_000), Date.now());
  const [more, setMore] = useState<HistoryEntry[]>([]);
  const [hasMore, setHasMore] = useState<boolean | null>(null);
  const [loadingMore, setLoadingMore] = useState(false);
  const first = useLoaded(
    () => session.client.request("history.list", { doc: session.docId, limit: PAGE }).then((r) => r),
    [seq, session],
  );
  useEffect(() => {
    // New changes come in on top; what was paged in below stays.
    if (first.data && hasMore === null) setHasMore(first.data.more);
  }, [first.data, hasMore]);
  const head = first.data?.entries ?? [];
  const lastSeq = head.length ? head[head.length - 1]!.seq : 0;
  const shownSeqs = new Set(head.map((e) => e.seq));
  const entries = [...head, ...more.filter((e) => !shownSeqs.has(e.seq))];

  const loadMore = async () => {
    const before = entries.length ? entries[entries.length - 1]!.seq : lastSeq;
    setLoadingMore(true);
    try {
      const r = await session.client.request("history.list", { doc: session.docId, before_seq: before, limit: PAGE });
      setMore((m) => [...m, ...r.entries]);
      setHasMore(r.more);
    } catch {
      /* the button stays; the person can try again */
    } finally {
      setLoadingMore(false);
    }
  };

  return (
    <div className="panel-stack">
      {first.loading && !first.data ? <Empty>{t("common.loading")}</Empty> : null}
      {first.error && !first.data ? <LoadError onRetry={first.reload} /> : null}
      {first.data && entries.length === 0 ? <Empty>{t("history.empty")}</Empty> : null}
      <ul className="rows history">
        {entries.map((e) => (
          <li key={e.seq} className="hist-row" style={{ borderLeftColor: e.by.color }}>
            <button type="button" className="hist-btn" disabled={!e.range || !onShowRange} onClick={() => onShowRange?.(e.sheet_name, e.range)}>
              <span className="hist-who">
                <Avatar name={e.by.name} color={e.by.color} ai={e.by.kind === "ai"} size={20} />
                <strong>{e.by.name}</strong>
                {e.by.kind === "ai" ? <span className="badge ai"><IconSparkle /> AI</span> : null}
                {e.by.guest ? <span className="badge guest-tag">{t("people.guest")}</span> : null}
                <span className="meta">{timeAgo(e.at, now, lang)}</span>
              </span>
              <span className="hist-what">{describeEntry(e, t)}</span>
            </button>
          </li>
        ))}
      </ul>
      {hasMore ? (
        <button type="button" className="btn wide" disabled={loadingMore} onClick={() => void loadMore()}>{t("history.more")}</button>
      ) : null}
    </div>
  );
}

function describeEntry(e: HistoryEntry, t: ReturnType<typeof useT>): string {
  const range = e.range ?? "";
  const sheet = e.sheet_name ?? "";
  switch (e.type) {
    case "set_cells": return t("history.set_cells", { range, sheet, n: e.cells });
    case "clear": return t("history.clear", { range, sheet });
    case "format": return t("history.format", { range, sheet });
    case "resize": return t("history.resize", { range, sheet });
    case "insert": return t("history.insert", { range, sheet });
    case "delete": return t("history.delete", { range, sheet });
    case "add_sheet": return t("history.add_sheet", { name: e.detail ?? sheet });
    case "rename_sheet": return t("history.rename_sheet", { name: e.detail ?? sheet });
    case "delete_sheet": return t("history.delete_sheet", { name: sheet });
    case "undo": return e.sheet_name === null ? t("history.undoPlain") : t("history.undo", { range, sheet });
    case "redo": return e.sheet_name === null ? t("history.redoPlain") : t("history.redo", { range, sheet });
    case "restore": return t("history.restore", { name: e.detail ?? "" });
    case "edit": {
      const n = e.from_seq === undefined ? 1 : e.seq - e.from_seq + 1;
      return t(n > 1 ? "history.editMany" : "history.edit", { added: e.added ?? 0, removed: e.removed ?? 0, n });
    }
    case "text": {
      const n = e.from_seq === undefined ? 1 : e.seq - e.from_seq + 1;
      return t(n > 1 ? "history.editMany" : "history.edit", { added: e.added ?? 0, removed: e.removed ?? 0, n });
    }
    case "batch": return t("history.batch", { added: e.added ?? 0, removed: e.removed ?? 0 });
    case "look": return t("history.look");
    case "para": return t("history.para");
    case "split": return t("history.split");
    case "join": return t("history.join");
    case "add": return t("history.add");
    case "remove": return t("history.remove");
    case "rows": return t("history.rows");
    case "columns": return t("history.columns");
    case "add_slide": case "duplicate_slide": case "delete_slides": case "move_slides": case "set_slide": case "add_shape":
    case "duplicate_shapes": case "set_shapes": case "delete_shapes": case "order": case "set_text": return t(`history.s.${e.type}` as const);
  }
}

// AI access ----------------------------------------------------------------------------------------

/** The short name a doc goes by in `claude mcp add`: its id without the prefix, at most 8 characters. */
export function shortId(docId: string): string {
  return docId.replace(/^wb_/, "").replace(/[^A-Za-z0-9]/g, "").slice(0, 8).toLowerCase() || "doc";
}

export function mcpCommand(docId: string, origin: string, secret: string): string {
  return `claude mcp add --transport http aster-${shortId(docId)} ${origin}/mcp --header "Authorization: Bearer ${secret}"`;
}

export function AccessPanel({ session }: PanelProps) {
  const t = useT();
  const { lang, toast, showError, origin } = useApp();
  const confirm = useConfirm();
  const now = (useTick(15_000), Date.now());
  const [name, setName] = useState("Claude");
  const [scope, setScope] = useState<"read" | "edit">("edit");
  const [busy, setBusy] = useState(false);
  const [created, setCreated] = useState<{ token: TokenInfo; secret: string } | null>(null);
  const { data, error, loading, reload } = useLoaded(
    () => session.client.request("token.list", { doc: session.docId }).then((r) => r.tokens),
    [session],
  );
  // The list refreshes while the panel is open (calls and last use change).
  const reloadRef = useRef(reload);
  reloadRef.current = reload;
  useEffect(() => {
    const id = setInterval(() => reloadRef.current(), 5000);
    return () => clearInterval(id);
  }, []);

  const create = async () => {
    const n = name.trim();
    if (!n || busy) return;
    setBusy(true);
    try {
      const res = await session.client.request("token.create", { doc: session.docId, name: n, scope });
      setCreated(res);
      reload();
    } catch (e) {
      showError(toAppError(e));
    } finally {
      setBusy(false);
    }
  };
  const copy = async (text: string) => toast((await copyToClipboard(text)) ? t("access.copied") : t("access.copyFailed"), "info");
  const revoke = async (tk: TokenInfo) => {
    if (!(await confirm({ title: t("access.revokeTitle", { name: tk.name }), message: t("access.revokeBody"), confirm: t("access.revoke"), danger: true }))) return;
    try {
      await session.client.request("token.revoke", { doc: session.docId, token: tk.id });
      reload();
    } catch (e) {
      showError(toAppError(e));
    }
  };

  const command = created ? mcpCommand(session.docId, origin, created.secret) : "";
  return (
    <div className="panel-stack">
      <p className="explain">{t("access.explain")}</p>
      <form className="token-form" onSubmit={(e) => { e.preventDefault(); void create(); }}>
        <label className="field">
          <span>{t("access.name")}</span>
          <input value={name} maxLength={40} onChange={(e) => setName(e.target.value)} />
        </label>
        <fieldset className="scope">
          <legend>{t("access.scope")}</legend>
          <label><input type="radio" name="scope" checked={scope === "read"} onChange={() => setScope("read")} /> {t("access.scope.read")}</label>
          <label><input type="radio" name="scope" checked={scope === "edit"} onChange={() => setScope("edit")} /> {t("access.scope.edit")}</label>
        </fieldset>
        <button type="submit" className="btn primary" disabled={!name.trim() || busy}>{t("access.create")}</button>
      </form>

      {created && (
        <section className="secret-box" aria-live="polite">
          <h3>{t("access.secretTitle")}</h3>
          <p className="warn">{t("access.secretWarning")}</p>
          <div className="copy-row">
            <code>{created.secret}</code>
            <IconButton label={t("access.copySecret")} onClick={() => void copy(created.secret)}><IconCopy /></IconButton>
          </div>
          <p className="meta">{t("access.commandLabel")}</p>
          <div className="copy-row">
            <code className="command">{command}</code>
            <IconButton label={t("access.copyCommand")} onClick={() => void copy(command)}><IconCopy /></IconButton>
          </div>
          <button type="button" className="btn" onClick={() => setCreated(null)}>{t("access.hideSecret")}</button>
        </section>
      )}

      {loading && !data ? <Empty>{t("common.loading")}</Empty> : null}
      {error && !data ? <LoadError onRetry={reload} /> : null}
      {data && data.length === 0 ? <Empty>{t("access.empty")}</Empty> : null}
      <ul className="rows">
        {data?.map((tk) => (
          <li key={tk.id} className={`row-card${tk.revoked ? " dim" : ""}`}>
            <div className="row-main">
              <strong>{tk.name}</strong>
              <span className="badge">{t(tk.scope === "read" ? "access.scope.read" : "access.scope.edit")}</span>
              {tk.revoked ? <span className="badge danger">{t("access.revoked")}</span> : null}
              <span className="meta">{t("access.by", { name: tk.by })}</span>
              <span className="meta">
                {t("access.lastUse", { when: tk.last_used_at ? timeAgo(tk.last_used_at, now, lang) : t("access.never") })} · {t("access.calls", { n: tk.calls })}
              </span>
            </div>
            {!tk.revoked && (
              <div className="row-actions">
                <button type="button" className="btn danger-text" onClick={() => void revoke(tk)}>{t("access.revoke")}</button>
              </div>
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}

// People ---------------------------------------------------------------------------------------------------

export function PeoplePanel({ store, session }: PanelProps) {
  const t = useT();
  const users = useSelector(store, (s) => s.users);
  const me = useSelector(store, (s) => s.me);
  return (
    <ul className="rows">
      {users.map((p, i) => (
        <li key={`${p.user.id}${i}`} className="person-row">
          <Avatar name={p.user.name} color={p.user.color} ai={p.user.kind === "ai"} size={32} />
          <div className="row-main">
            <strong>
              {p.user.name}{p.user.id === me?.id ? ` (${t("people.you")})` : ""}
              {p.user.guest ? <span className="badge guest-tag">{t("people.guest")}</span> : null}
            </strong>
            <span className="meta">
              {where(session.placeOf(p), t)}
              {"editing" in p && p.editing ? ` · ${t("people.editing")}` : ""}
            </span>
          </div>
        </li>
      ))}
    </ul>
  );
}

function where(place: { cell: string } | { line: number } | { paragraph: number } | { slide: number } | null, t: ReturnType<typeof useT>): string {
  if (!place) return t("people.idle");
  if ("paragraph" in place) return t("people.atParagraph", { n: place.paragraph });
  if ("slide" in place) return t("people.atSlide", { n: place.slide });
  return "cell" in place ? t("people.at", { cell: place.cell }) : t("people.atLine", { line: place.line });
}

export function userList(users: { user: User }[]): User[] {
  const seen = new Set<string>();
  const out: User[] = [];
  for (const u of users) {
    if (!seen.has(u.user.id)) {
      seen.add(u.user.id);
      out.push(u.user);
    }
  }
  return out;
}


