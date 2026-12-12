// The top bar: desktop (back, title, people, panel buttons, menu) and phone
// (back, title, people count, menu), and the menu itself.

import { useRef, useState } from "react";
import { LANGUAGES, type Lang } from "../i18n";
import { commitEdit } from "../grid/actions";
import type { DocStore } from "../store/doc";
import type { Session } from "../store/session";
import { useAccountMenu } from "./account";
import { Avatar, FullSheet, IconButton, MenuList, Popover, type MenuItem } from "./common";
import { useApp, useT } from "./ctx";
import { useSelector, shallowEqual } from "./hooks";
import { IconAi, IconBack, IconDownload, IconGlobe, IconHistory, IconMenu, IconPeople, IconShare, IconVersions } from "./icons";
import { type PanelKind, userList } from "./Panels";
import { ConnectionDot } from "./StatusBar";

type Props = {
  store: DocStore;
  session: Session;
  panel: PanelKind | null;
  setPanel: (p: PanelKind | null) => void;
  phone: boolean;
};

function useTitle(store: DocStore, session: Session) {
  const title = useSelector(store, (s) => s.title);
  const readOnly = useSelector(store, (s) => s.readOnly);
  const [draft, setDraft] = useState<string | null>(null);
  const finish = (save: boolean) => {
    const text = (draft ?? "").trim();
    setDraft(null);
    if (!save || !text || text === title) return;
    session.renameWorkbook(text);
  };
  return { title, draft, setDraft, finish, readOnly };
}

function Title({ store, session }: { store: DocStore; session: Session }) {
  const t = useT();
  const { title, draft, setDraft, finish, readOnly } = useTitle(store, session);
  if (draft !== null) {
    return (
      <input
        className="title-input"
        aria-label={t("top.title")}
        autoFocus
        value={draft}
        maxLength={200}
        onFocus={(e) => e.target.select()}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={() => finish(true)}
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing || e.keyCode === 229) return;
          if (e.key === "Enter") finish(true);
          else if (e.key === "Escape") finish(false);
        }}
      />
    );
  }
  return (
    <button type="button" className="title-btn" title={t("top.rename")} disabled={readOnly} onClick={() => setDraft(title)}>
      {title || t("home.untitled")}
    </button>
  );
}

/** The quiet tag that says this person can look but not change. */
function ReadOnlyTag({ store }: { store: DocStore }) {
  const t = useT();
  const viewOnly = useSelector(store, (s) => s.viewOnly);
  return viewOnly ? <span className="readonly-tag" title={t("top.readOnlyHint")}>{t("top.readOnly")}</span> : null;
}

/** What the panel buttons offer this person: sharing for the owner, AI access for accounts that can edit. */
function useOffers(store: DocStore): { share: boolean; ai: boolean } {
  const { guest } = useApp();
  const role = useSelector(store, (s) => s.role);
  return { share: role === "owner", ai: !guest && (role === "owner" || role === "edit") };
}

function People({ store, onClick }: { store: DocStore; onClick: () => void }) {
  const t = useT();
  const users = useSelector(store, (s) => userList(s.users), (a, b) => a.length === b.length && a.every((u, i) => shallowEqual(u, b[i]!)));
  const shown = users.slice(0, 4);
  return (
    <button type="button" className="people-btn" onClick={onClick} aria-label={t("top.people", { n: users.length })} title={users.map((u) => (u.guest ? `${u.name} (${t("people.guest")})` : u.name)).join(", ")}>
      {shown.map((u) => <Avatar key={u.id} name={u.name} color={u.color} ai={u.kind === "ai"} />)}
      {users.length > shown.length ? <span className="more-count">+{users.length - shown.length}</span> : null}
    </button>
  );
}

export function TopBar({ store, session, panel, setPanel, phone }: Props) {
  const t = useT();
  const { navigate, downloadUrl, fake, toast } = useApp();
  const offers = useOffers(store);
  const account = useAccountMenu();
  const [menu, setMenu] = useState<DOMRect | null>(null);
  const menuBtn = useRef<HTMLButtonElement>(null);
  const users = useSelector(store, (s) => userList(s.users).length);
  const back = () => {
    commitEdit(store, session, null);
    navigate("/");
  };
  const toggle = (k: PanelKind) => setPanel(panel === k ? null : k);

  if (phone) {
    return (
      <header className="top-bar phone">
        <IconButton label={t("top.back")} onClick={back} className="big"><IconBack /></IconButton>
        <div className="title-wrap"><Title store={store} session={session} /></div>
        <ReadOnlyTag store={store} />
        <ConnectionPill store={store} />
        <button type="button" className="people-count" onClick={() => setPanel("people")} aria-label={t("top.people", { n: users })}>
          <IconPeople /> {users}
        </button>
        <IconButton label={t("menu.title")} onClick={() => setPanel("menu")} className="big"><IconMenu /></IconButton>
        {panel === "menu" && <MenuSheet session={session} setPanel={setPanel} offers={offers} />}
      </header>
    );
  }
  return (
    <header className="top-bar">
      <IconButton label={t("top.back")} onClick={back}><IconBack /></IconButton>
      <div className="title-wrap"><Title store={store} session={session} /></div>
      <ReadOnlyTag store={store} />
      <People store={store} onClick={() => toggle("people")} />
      <span className="top-sep" aria-hidden="true" />
      <IconButton label={t("panel.versions")} pressed={panel === "versions"} onClick={() => toggle("versions")}><IconVersions /></IconButton>
      <IconButton label={t("panel.history")} pressed={panel === "history"} onClick={() => toggle("history")}><IconHistory /></IconButton>
      {offers.ai && <IconButton label={t("panel.access")} pressed={panel === "access"} onClick={() => toggle("access")}><IconAi /></IconButton>}
      {offers.share && <IconButton label={t("panel.share")} pressed={panel === "share"} onClick={() => toggle("share")}><IconShare /></IconButton>}
      <a
        className="icon-btn"
        href={downloadUrl(session.workbookId)}
        download
        aria-label={t("top.download")}
        title={t("top.download")}
        onClick={(e) => {
          if (fake) {
            e.preventDefault();
            toast(t("fake.noDownload"));
          }
        }}
      >
        <IconDownload />
      </a>
      <IconButton label={t("menu.title")} buttonRef={menuBtn} expanded={menu !== null} onClick={() => setMenu(menu ? null : menuBtn.current!.getBoundingClientRect())}><IconMenu /></IconButton>
      {menu && (
        <Popover anchor={menu} align="end" onClose={() => setMenu(null)}>
          <AppMenuItems onClose={() => setMenu(null)} accountItems={account.items} />
        </Popover>
      )}
      {account.dialogs}
    </header>
  );
}

function ConnectionPill({ store }: { store: DocStore }) {
  const online = useSelector(store, (s) => s.connection === "online");
  return online ? null : <ConnectionDot store={store} />;
}

/** Language and the account entries (name, password, accounts, sign out): the desktop popover. */
export function AppMenuItems({ onClose, accountItems }: { onClose: () => void; accountItems: (MenuItem | "sep")[] }) {
  const { lang, setLang } = useApp();
  return (
    <MenuList
      onClose={onClose}
      items={[
        ...(Object.keys(LANGUAGES) as Lang[]).map((code) => ({ label: LANGUAGES[code].label, checked: lang === code, onSelect: () => setLang(code) })),
        "sep" as const,
        ...accountItems,
      ]}
    />
  );
}

/** The phone's menu: the panels and the download, then language and the account entries. */
function MenuSheet({ session, setPanel, offers }: { session: Session; setPanel: (p: PanelKind | null) => void; offers: { share: boolean; ai: boolean } }) {
  const t = useT();
  const { downloadUrl, fake, toast, lang, setLang } = useApp();
  const account = useAccountMenu();
  const go = (k: PanelKind) => setPanel(k);
  return (
    <FullSheet title={t("menu.title")} onClose={() => setPanel(null)}>
      <div className="menu-sheet">
        <button type="button" className="big-row" onClick={() => go("versions")}><IconVersions /> {t("panel.versions")}</button>
        <button type="button" className="big-row" onClick={() => go("history")}><IconHistory /> {t("panel.history")}</button>
        {offers.share && <button type="button" className="big-row" onClick={() => go("share")}><IconShare /> {t("panel.share")}</button>}
        {offers.ai && <button type="button" className="big-row" onClick={() => go("access")}><IconAi /> {t("panel.access")}</button>}
        <a className="big-row" href={downloadUrl(session.workbookId)} download onClick={(e) => { if (fake) { e.preventDefault(); toast(t("fake.noDownload")); } }}>
          <IconDownload /> {t("top.download")}
        </a>
        <h3 className="group-title"><IconGlobe /> {t("menu.language")}</h3>
        <div className="seg">
          {(Object.keys(LANGUAGES) as Lang[]).map((code) => (
            <button key={code} type="button" className={`seg-btn${lang === code ? " on" : ""}`} aria-pressed={lang === code} onClick={() => setLang(code)}>
              {LANGUAGES[code].label}
            </button>
          ))}
        </div>
        {account.items.map((it, i) =>
          it === "sep" ? null : (
            <button key={i} type="button" className={`big-row${it.danger ? " danger" : ""}`} onClick={it.onSelect}>{it.label}</button>
          ),
        )}
      </div>
      {account.dialogs}
    </FullSheet>
  );
}
