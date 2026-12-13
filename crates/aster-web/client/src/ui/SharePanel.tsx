// The share panel (the owner only): people added by username with a role, and
// share links with a role and a choice of whether guests may use them. Every
// change goes to the server and the list is read again, so what is shown is
// what the server holds.

import { useState } from "react";
import type { Member, ShareLink } from "../protocol";
import type { Session } from "../store/session";
import { Avatar } from "./common";
import { useConfirm } from "./confirm";
import { useApp, useT } from "./ctx";
import { toAppError } from "./errors";
import { shareLinkUrl } from "./router";
import { Empty, LoadError, copyToClipboard, useLoaded } from "./panelKit";
import { IconClose, IconCopy } from "./icons";

type ShareRole = "edit" | "view";

function RoleSelect({ value, onChange, label, disabled }: { value: ShareRole; onChange: (r: ShareRole) => void; label: string; disabled?: boolean }) {
  const t = useT();
  return (
    <select className="role-select" aria-label={label} value={value} disabled={disabled} onChange={(e) => onChange(e.target.value as ShareRole)}>
      <option value="view">{t("share.role.view")}</option>
      <option value="edit">{t("share.role.edit")}</option>
    </select>
  );
}

export function SharePanel({ session }: { session: Session }) {
  const t = useT();
  const { toast, showError, shareOrigin } = useApp();
  const confirm = useConfirm();
  const workbook = session.workbookId;
  const { data, error, loading, reload } = useLoaded(() => session.client.request("share.list", { workbook }), [session]);
  const [username, setUsername] = useState("");
  const [role, setRole] = useState<ShareRole>("edit");
  const [linkRole, setLinkRole] = useState<ShareRole>("view");
  const [linkGuests, setLinkGuests] = useState(true);
  const [busy, setBusy] = useState(false);

  /** Run a change; on failure say why, and either way show the server's list again. */
  const change = async (task: () => Promise<void>): Promise<boolean> => {
    setBusy(true);
    try {
      await task();
      return true;
    } catch (e) {
      showError(toAppError(e));
      return false;
    } finally {
      setBusy(false);
      reload();
    }
  };

  const add = async () => {
    const name = username.trim();
    if (!name || busy) return;
    const ok = await change(async () => {
      const { member } = await session.client.request("share.add", { workbook, username: name, role });
      toast(t("share.added", { name: member.display_name }));
    });
    if (ok) setUsername("");
  };
  const setMemberRole = (m: Member, next: ShareRole) =>
    change(async () => void (await session.client.request("share.add", { workbook, username: m.username, role: next })));
  const removeMember = (m: Member) => change(async () => void (await session.client.request("share.remove", { workbook, account: m.account })));
  const createLink = () =>
    change(async () => void (await session.client.request("share.link_create", { workbook, role: linkRole, guests: linkGuests })));
  const updateLink = (l: ShareLink, patch: { role?: ShareRole; guests?: boolean }) =>
    change(async () => void (await session.client.request("share.link_update", { workbook, link: l.id, ...patch })));
  const copyLink = async (l: ShareLink) => toast((await copyToClipboard(shareLinkUrl(shareOrigin, l.secret))) ? t("access.copied") : t("access.copyFailed"));
  const revokeLink = async (l: ShareLink) => {
    const names = (data?.members ?? []).filter((m) => m.via_link === l.id).map((m) => m.display_name);
    const message = names.length > 0 ? t("share.revokeBodyPeople", { names: names.join(", ") }) : t("share.revokeBodyNone");
    if (!(await confirm({ title: t("share.revokeTitle"), message, confirm: t("share.revoke"), danger: true }))) return;
    await change(async () => void (await session.client.request("share.link_revoke", { workbook, link: l.id })));
  };

  return (
    <div className="panel-stack">
      {loading && !data ? <Empty>{t("common.loading")}</Empty> : null}
      {error && !data ? <LoadError onRetry={reload} /> : null}

      <section className="panel-stack">
        <h3 className="group-title">{t("share.people")}</h3>
        {data ? <p className="meta">{t("share.owner", { name: data.owner.display_name })}</p> : null}
        <form className="share-form" onSubmit={(e) => { e.preventDefault(); void add(); }}>
          <label className="field">
            <span>{t("share.username")}</span>
            <input
              value={username} autoComplete="off" autoCapitalize="none" autoCorrect="off" spellCheck={false} maxLength={32}
              placeholder={t("share.usernamePlaceholder")} onChange={(e) => setUsername(e.target.value)}
            />
          </label>
          <div className="share-form-row">
            <RoleSelect value={role} onChange={setRole} label={t("share.role")} />
            <button type="submit" className="btn primary" disabled={!username.trim() || busy}>{t("share.add")}</button>
          </div>
        </form>
        {data && data.members.length === 0 ? <Empty>{t("share.noMembers")}</Empty> : null}
        <ul className="rows">
          {data?.members.map((m) => (
            <li key={m.account} className="member-row">
              <Avatar name={m.display_name} color="#7c5ce0" size={32} />
              <div className="row-main">
                <strong>{m.display_name}</strong>
                <span className="meta">
                  @{m.username}
                  {m.via_link ? <span className="badge">{t("share.viaLink")}</span> : null}
                </span>
              </div>
              <RoleSelect value={m.role} onChange={(r) => void setMemberRole(m, r)} label={t("share.roleOf", { name: m.display_name })} disabled={busy} />
              <button type="button" className="icon-btn big-touch" aria-label={t("share.removeNamed", { name: m.display_name })} title={t("share.remove")} disabled={busy} onClick={() => void removeMember(m)}>
                <IconClose />
              </button>
            </li>
          ))}
        </ul>
      </section>

      <section className="panel-stack">
        <h3 className="group-title">{t("share.links")}</h3>
        <div className="share-form">
          <div className="share-form-row">
            <RoleSelect value={linkRole} onChange={setLinkRole} label={t("share.role")} />
            <button type="button" className="btn primary" disabled={busy} onClick={() => void createLink()}>{t("share.createLink")}</button>
          </div>
          <label className="check-row">
            <input type="checkbox" checked={linkGuests} onChange={(e) => setLinkGuests(e.target.checked)} /> {t("share.guests")}
          </label>
        </div>
        {data && data.links.length === 0 ? <Empty>{t("share.noLinks")}</Empty> : null}
        <ul className="rows">
          {data?.links.map((l) => (
            <li key={l.id} className="row-card link-card">
              <div className="copy-row">
                <code>{shareLinkUrl(shareOrigin, l.secret)}</code>
                <button type="button" className="icon-btn big-touch" aria-label={t("share.copyLink")} title={t("share.copyLink")} onClick={() => void copyLink(l)}><IconCopy /></button>
              </div>
              <div className="link-controls">
                <RoleSelect value={l.role} onChange={(r) => void updateLink(l, { role: r })} label={t("share.linkRole")} disabled={busy} />
                <label className="check-row">
                  <input type="checkbox" checked={l.guests} disabled={busy} onChange={(e) => void updateLink(l, { guests: e.target.checked })} /> {t("share.guests")}
                </label>
              </div>
              <div className="row-actions">
                <span className="meta">{t("share.opens", { n: l.opens })}</span>
                <span className="spacer" />
                <button type="button" className="btn danger-text" disabled={busy} onClick={() => void revokeLink(l)}>{t("share.revoke")}</button>
              </div>
            </li>
          ))}
        </ul>
      </section>
    </div>
  );
}
