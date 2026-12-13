// The person's own account: the menu that holds their name, password, the
// accounts page for an administrator and signing out, and the two dialogs
// behind it. The home page and the editor's menu both use `useAccountMenu`.

import { useRef, useState, type ReactNode } from "react";
import { toAppError } from "./errors";
import { Avatar, MenuList, Modal, Popover, type MenuItem } from "./common";
import { useApp, useT } from "./ctx";
import { ChangePasswordForm } from "./AuthScreens";
import { displayNameOk } from "./forms";

export function NameDialog({ onClose }: { onClose: () => void }) {
  const t = useT();
  const { name, changeName, showError } = useApp();
  const [text, setText] = useState(name);
  const [busy, setBusy] = useState(false);
  const ok = displayNameOk(text);
  const save = async () => {
    if (!ok || busy) return;
    setBusy(true);
    try {
      await changeName(text.trim());
      onClose();
    } catch (e) {
      showError(toAppError(e));
      setBusy(false);
    }
  };
  return (
    <Modal
      full
      title={t("menu.changeName")}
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
        <input value={text} maxLength={40} autoFocus onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => { if (e.key === "Enter" && !e.nativeEvent.isComposing) void save(); }} />
      </label>
    </Modal>
  );
}

export function PasswordDialog({ onClose }: { onClose: () => void }) {
  const app = useApp();
  const { t, toast, reloadMe } = app;
  const form = "change-password-form";
  return (
    <Modal
      full
      title={t("changepw.dialogTitle")}
      onClose={onClose}
      actions={
        <>
          <button type="button" className="btn" onClick={onClose}>{t("common.cancel")}</button>
          <button type="submit" form={form} className="btn primary">{t("changepw.go")}</button>
        </>
      }
    >
      <ChangePasswordForm
        id={form}
        env={{ t, lang: app.lang, setLang: app.setLang, rpc: app.rpc, onChanged: () => {} }}
        onDone={() => {
          toast(t("changepw.done"));
          void reloadMe();
          onClose();
        }}
      >
        <p className="field-hint">{t("changepw.others")}</p>
      </ChangePasswordForm>
    </Modal>
  );
}

/** The account entries of a menu, and the dialogs they open (render `dialogs` next to the menu). */
export function useAccountMenu(): { items: (MenuItem | "sep")[]; dialogs: ReactNode } {
  const { t, account, isAdmin, navigate, signOut } = useApp();
  const [dialog, setDialog] = useState<"name" | "password" | null>(null);
  const items: (MenuItem | "sep")[] = [
    { label: t("menu.changeName"), onSelect: () => setDialog("name") },
    ...(account ? [{ label: t("menu.changePassword"), onSelect: () => setDialog("password" as const) }] : []),
    ...(isAdmin ? [{ label: t("menu.accounts"), onSelect: () => navigate("/accounts") }] : []),
    "sep" as const,
    { label: t("menu.signOut"), onSelect: () => void signOut() },
  ];
  const dialogs = (
    <>
      {dialog === "name" && <NameDialog onClose={() => setDialog(null)} />}
      {dialog === "password" && <PasswordDialog onClose={() => setDialog(null)} />}
    </>
  );
  return { items, dialogs };
}

/** The chip at the top of the list: who you are, and the account menu. */
export function AccountMenu() {
  const t = useT();
  const { name, account, guest } = useApp();
  const [anchor, setAnchor] = useState<DOMRect | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  const { items, dialogs } = useAccountMenu();
  const tag = guest ? t("people.guest") : account?.admin ? t("accounts.admin") : null;
  return (
    <>
      <button
        type="button" ref={button} className="chip" aria-haspopup="menu" aria-expanded={anchor !== null}
        aria-label={t("menu.account")} onClick={() => setAnchor(anchor ? null : button.current!.getBoundingClientRect())}
      >
        <Avatar name={name} color="#7c5ce0" size={24} /> <span className="chip-name">{name}</span>
        {tag ? <span className="badge">{tag}</span> : null}
      </button>
      {anchor && (
        <Popover anchor={anchor} align="end" onClose={() => setAnchor(null)}>
          {/* The name and the tag, in full: the button above hides the tag on a narrow screen and may cut a long name. */}
          <div className="menu-who"><span className="chip-name">{name}</span>{tag ? <span className="badge">{tag}</span> : null}</div>
          <MenuList items={items} onClose={() => setAnchor(null)} />
        </Popover>
      )}
      {dialogs}
    </>
  );
}
