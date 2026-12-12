// The accounts page (`/accounts`, administrators): the list of accounts and
// what an administrator may do with them. A table on a desktop, cards on a
// phone. The controls the server refuses on the administrator's own account
// (`own_account`) are disabled here, with the reason said.

import { useCallback, useEffect, useState, type FormEvent } from "react";
import type { Account } from "../protocol";
import { dateTime } from "../i18n";
import { GENERATED_PASSWORD_LENGTH, generatePassword } from "../net/password";
import { Avatar, IconButton, Modal } from "./common";
import { useConfirm } from "./confirm";
import { useApp } from "./ctx";
import { toAppError } from "./errors";
import { FormError, PasswordField, displayNameOk, passwordOk, usernameOk } from "./forms";
import { useLayoutMode } from "./hooks";
import { IconBack, IconCopy, IconPlus } from "./icons";
import { copyToClipboard } from "./panelKit";

type Dialog =
  | { kind: "create" }
  | { kind: "reset"; account: Account }
  | { kind: "rename"; account: Account };

export function AccountsPage() {
  const { t, rpc, account: me, navigate, showError, toast, lang } = useApp();
  const confirm = useConfirm();
  const phone = useLayoutMode().phone;
  const [accounts, setAccounts] = useState<Account[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  const load = useCallback(() => {
    setFailed(false);
    rpc("account.list", {}).then((r) => setAccounts(r.accounts), () => setFailed(true));
  }, [rpc]);
  useEffect(() => {
    document.title = `${t("accounts.title")} · Aster Office`;
    load();
    return () => {
      document.title = "Aster Office";
    };
  }, [load, t]);

  const replace = (a: Account) => setAccounts((list) => list?.map((x) => (x.id === a.id ? a : x)) ?? list);

  const update = async (a: Account, patch: { admin?: boolean; disabled?: boolean }) => {
    setBusy(a.id);
    try {
      replace((await rpc("account.update", { account: a.id, ...patch })).account);
    } catch (e) {
      showError(toAppError(e));
    } finally {
      setBusy(null);
    }
  };
  const toggleDisabled = async (a: Account) => {
    if (!a.disabled && !(await confirm({ title: t("accounts.disableTitle", { name: a.display_name }), message: t("accounts.disableBody"), confirm: t("accounts.disable"), danger: true }))) return;
    await update(a, { disabled: !a.disabled });
  };

  const actions = (a: Account) => {
    const own = a.id === me?.id;
    const off = busy === a.id;
    return (
      <>
        <button type="button" className="btn" disabled={off} onClick={() => setDialog({ kind: "rename", account: a })}>{t("accounts.rename")}</button>
        <button type="button" className="btn" disabled={own || off} title={own ? t("accounts.ownRow") : undefined} onClick={() => setDialog({ kind: "reset", account: a })}>{t("accounts.resetPassword")}</button>
        <button type="button" className="btn" disabled={own || off} title={own ? t("accounts.ownRow") : undefined} onClick={() => void update(a, { admin: !a.admin })}>
          {a.admin ? t("accounts.removeAdmin") : t("accounts.makeAdmin")}
        </button>
        <button type="button" className={`btn${a.disabled ? "" : " danger-text"}`} disabled={own || off} title={own ? t("accounts.ownRow") : undefined} onClick={() => void toggleDisabled(a)}>
          {a.disabled ? t("accounts.enable") : t("accounts.disable")}
        </button>
      </>
    );
  };
  const tags = (a: Account) => (
    <>
      {a.admin ? <span className="badge ai">{t("accounts.admin")}</span> : null}
      {a.disabled ? <span className="badge danger">{t("accounts.disabled")}</span> : null}
      {a.must_change_password ? <span className="badge">{t("accounts.mustChange")}</span> : null}
    </>
  );

  return (
    <main className="home accounts-page">
      <header className="home-head">
        <div className="brand">
          <IconButton label={t("top.back")} onClick={() => navigate("/")}><IconBack /></IconButton>
          {t("accounts.title")}
        </div>
        <button type="button" className="btn primary big" onClick={() => setDialog({ kind: "create" })}><IconPlus /> {t("accounts.create")}</button>
      </header>
      <section className="home-main">
        {accounts === null && !failed ? <p className="panel-empty" aria-busy="true">{t("common.loading")}</p> : null}
        {failed && accounts === null ? (
          <div className="empty-state">
            <p>{t("accounts.loadFailed")}</p>
            <button type="button" className="btn" onClick={load}>{t("common.retry")}</button>
          </div>
        ) : null}
        {accounts && !phone ? (
          <table className="accounts-table">
            <thead>
              <tr>
                <th scope="col">{t("accounts.col.name")}</th>
                <th scope="col">{t("accounts.col.username")}</th>
                <th scope="col">{t("accounts.col.state")}</th>
                <th scope="col">{t("accounts.col.created")}</th>
                <th scope="col"><span className="sr-only">{t("accounts.col.actions")}</span></th>
              </tr>
            </thead>
            <tbody>
              {accounts.map((a) => (
                <tr key={a.id} className={a.disabled ? "dim" : ""}>
                  <td><span className="person-cell"><Avatar name={a.display_name} color="#7c5ce0" size={28} /> <strong>{a.display_name}</strong>{a.id === me?.id ? <span className="meta">({t("people.you")})</span> : null}</span></td>
                  <td>{a.username}</td>
                  <td><span className="tag-row">{tags(a)}</span></td>
                  <td className="meta">{dateTime(a.created_at, lang)}</td>
                  <td><div className="row-actions">{actions(a)}</div></td>
                </tr>
              ))}
            </tbody>
          </table>
        ) : null}
        {accounts && phone ? (
          <ul className="rows">
            {accounts.map((a) => (
              <li key={a.id} className={`row-card account-card${a.disabled ? " dim" : ""}`}>
                <div className="person-cell">
                  <Avatar name={a.display_name} color="#7c5ce0" size={36} />
                  <div className="row-main">
                    <strong>{a.display_name}{a.id === me?.id ? ` (${t("people.you")})` : ""}</strong>
                    <span className="meta">@{a.username}</span>
                  </div>
                </div>
                <div className="tag-row">{tags(a)}</div>
                <div className="row-actions card-actions">{actions(a)}</div>
                {a.id === me?.id ? <p className="meta">{t("accounts.ownRow")}</p> : null}
              </li>
            ))}
          </ul>
        ) : null}
        {accounts && !phone && accounts.some((a) => a.id === me?.id) ? <p className="meta">{t("accounts.ownRow")}</p> : null}
      </section>

      {dialog?.kind === "create" && (
        <CreateDialog onClose={() => setDialog(null)} onDone={(a) => { setAccounts((l) => (l ? [...l, a].sort((x, y) => x.username.localeCompare(y.username)) : l)); }} />
      )}
      {dialog?.kind === "reset" && (
        <ResetDialog account={dialog.account} onClose={() => { setDialog(null); load(); }} />
      )}
      {dialog?.kind === "rename" && (
        <RenameDialog
          account={dialog.account}
          onClose={() => setDialog(null)}
          onDone={(a) => { replace(a); toast(t("accounts.renamed", { name: a.display_name })); }}
        />
      )}
    </main>
  );
}

/** A password for the administrator to hand over: typed, or made by the generate button and shown so it can be copied. */
function HandoverPassword({ value, onChange, autoFocus }: { value: string; onChange: (v: string) => void; autoFocus?: boolean }) {
  const { t, toast } = useApp();
  const [visible, setVisible] = useState(false);
  return (
    <div className="panel-stack">
      <PasswordField
        t={t} label={t("auth.password")} value={value} onChange={onChange} autoComplete="new-password"
        visible={visible} onVisibleChange={setVisible} autoFocus={autoFocus} hint={t("auth.passwordHint")}
      />
      <div className="row-actions">
        <button type="button" className="btn" onClick={() => { onChange(generatePassword(GENERATED_PASSWORD_LENGTH)); setVisible(true); }}>{t("accounts.generate")}</button>
        <button type="button" className="btn" disabled={!value} onClick={() => void copyToClipboard(value).then((ok) => toast(ok ? t("access.copied") : t("access.copyFailed")))}>
          <IconCopy /> {t("accounts.copyPassword")}
        </button>
      </div>
      <p className="field-hint">{t("accounts.passwordNote")}</p>
    </div>
  );
}

/** Shown after the server took the password: the last time it can be read, so it can be handed over. */
function HandedOver({ title, password, onClose }: { title: string; password: string; onClose: () => void }) {
  const { t, toast } = useApp();
  return (
    <Modal full title={title} onClose={onClose} actions={<button type="button" className="btn primary" onClick={onClose}>{t("common.done")}</button>}>
      <p>{t("accounts.handOver")}</p>
      <div className="copy-row">
        <code>{password}</code>
        <IconButton label={t("accounts.copyPassword")} onClick={() => void copyToClipboard(password).then((ok) => toast(ok ? t("access.copied") : t("access.copyFailed")))}><IconCopy /></IconButton>
      </div>
    </Modal>
  );
}

function CreateDialog({ onClose, onDone }: { onClose: () => void; onDone: (a: Account) => void }) {
  const { t, rpc } = useApp();
  const [username, setUsername] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [password, setPassword] = useState("");
  const [admin, setAdmin] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [made, setMade] = useState<{ account: Account; password: string } | null>(null);
  const ok = usernameOk(username) && displayNameOk(displayName) && passwordOk(password);
  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!ok || busy) return;
    setBusy(true);
    setError(null);
    try {
      const { account } = await rpc("account.create", { username: username.trim(), display_name: displayName.trim(), password, admin });
      onDone(account);
      setMade({ account, password });
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };
  if (made) return <HandedOver title={t("accounts.created", { name: made.account.display_name })} password={made.password} onClose={onClose} />;
  return (
    <Modal
      full
      title={t("accounts.createTitle")}
      onClose={onClose}
      actions={
        <>
          <button type="button" className="btn" onClick={onClose}>{t("common.cancel")}</button>
          <button type="submit" form="create-account-form" className="btn primary" disabled={!ok || busy}>{t("accounts.create")}</button>
        </>
      }
    >
      <form id="create-account-form" className="auth-form" onSubmit={(e) => void submit(e)}>
        <label className="field">
          <span>{t("auth.username")}</span>
          <input value={username} autoFocus autoComplete="off" autoCapitalize="none" autoCorrect="off" spellCheck={false} maxLength={32} onChange={(e) => setUsername(e.target.value)} />
          <small className="field-hint">{t("auth.usernameHint")}</small>
        </label>
        <label className="field">
          <span>{t("name.label")}</span>
          <input value={displayName} autoComplete="off" maxLength={40} onChange={(e) => setDisplayName(e.target.value)} />
        </label>
        <HandoverPassword value={password} onChange={setPassword} />
        <label className="check-row"><input type="checkbox" checked={admin} onChange={(e) => setAdmin(e.target.checked)} /> {t("accounts.makeAdminCheck")}</label>
        <FormError t={t} error={error} />
      </form>
    </Modal>
  );
}

function ResetDialog({ account, onClose }: { account: Account; onClose: () => void }) {
  const { t, rpc } = useApp();
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [done, setDone] = useState<string | null>(null);
  const ok = passwordOk(password);
  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!ok || busy) return;
    setBusy(true);
    setError(null);
    try {
      await rpc("account.set_password", { account: account.id, password });
      setDone(password);
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };
  if (done !== null) return <HandedOver title={t("accounts.resetDone", { name: account.display_name })} password={done} onClose={onClose} />;
  return (
    <Modal
      full
      title={t("accounts.resetTitle", { name: account.display_name })}
      onClose={onClose}
      actions={
        <>
          <button type="button" className="btn" onClick={onClose}>{t("common.cancel")}</button>
          <button type="submit" form="reset-password-form" className="btn primary" disabled={!ok || busy}>{t("accounts.resetPassword")}</button>
        </>
      }
    >
      <form id="reset-password-form" className="auth-form" onSubmit={(e) => void submit(e)}>
        <HandoverPassword value={password} onChange={setPassword} autoFocus />
        <p className="field-hint">{t("accounts.resetEnds")}</p>
        <FormError t={t} error={error} />
      </form>
    </Modal>
  );
}

function RenameDialog({ account, onClose, onDone }: { account: Account; onClose: () => void; onDone: (a: Account) => void }) {
  const { t, rpc } = useApp();
  const [text, setText] = useState(account.display_name);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const ok = displayNameOk(text);
  const save = async () => {
    if (!ok || busy) return;
    setBusy(true);
    setError(null);
    try {
      onDone((await rpc("account.update", { account: account.id, display_name: text.trim() })).account);
      onClose();
    } catch (err) {
      setError(err);
      setBusy(false);
    }
  };
  return (
    <Modal
      full
      title={t("accounts.renameTitle", { name: account.display_name })}
      onClose={onClose}
      actions={
        <>
          <button type="button" className="btn" onClick={onClose}>{t("common.cancel")}</button>
          <button type="button" className="btn primary" disabled={!ok || busy} onClick={() => void save()}>{t("common.save")}</button>
        </>
      }
    >
      <label className="field">
        <span>{t("name.label")}</span>
        <input value={text} maxLength={40} autoFocus onChange={(e) => setText(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter" && !e.nativeEvent.isComposing) void save(); }} />
      </label>
      <FormError t={t} error={error} />
    </Modal>
  );
}
