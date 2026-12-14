// The top bar: desktop (back, title, people, panel buttons, download, menu) and
// phone (back, title, people count, menu), and the menu itself. It serves every
// kind of document through DocShell and DocSession; what differs by kind (the
// files a download offers, what leaving the page must settle first) is handed
// in by the page.

import { useRef, useState } from "react";
import { LANGUAGES, type Lang } from "../i18n";
import type { DocSession, DocShell } from "../store/shell";
import { useAccountMenu } from "./account";
import { Avatar, FullSheet, IconButton, MenuList, Popover, type MenuItem } from "./common";
import { useApp, useT } from "./ctx";
import { useSelector, shallowEqual } from "./hooks";
import { IconAi, IconBack, IconDownload, IconGlobe, IconHistory, IconMenu, IconPeople, IconShare, IconVersions } from "./icons";
import { type PanelKind, userList } from "./Panels";
import { ConnectionDot } from "./StatusBar";

/** One file a document can be downloaded as. */
export type Download = { label: string; href: string };

type Props = {
  store: DocShell;
  session: DocSession;
  panel: PanelKind | null;
  setPanel: (p: PanelKind | null) => void;
  phone: boolean;
  /** The files offered by the download button; more than one makes it a menu. */
  downloads: Download[];
  /** The download button's name, by the document's kind; the workbook's when absent. */
  downloadLabel?: string;
  /** Called before leaving for the list: a sheet finishes the cell being edited. */
  beforeLeave?: () => void;
};

function useTitle(store: DocShell, session: DocSession) {
  const title = useSelector(store, (s) => s.title);
  const readOnly = useSelector(store, (s) => s.readOnly);
  const [draft, setDraft] = useState<string | null>(null);
  const finish = (save: boolean) => {
    const text = (draft ?? "").trim();
    setDraft(null);
    if (!save || !text || text === title) return;
    session.renameDoc(text);
  };
  return { title, draft, setDraft, finish, readOnly };
}

function Title({ store, session }: { store: DocShell; session: DocSession }) {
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
function ReadOnlyTag({ store }: { store: DocShell }) {
  const t = useT();
  const viewOnly = useSelector(store, (s) => s.viewOnly);
  return viewOnly ? <span className="readonly-tag" title={t("top.readOnlyHint")}>{t("top.readOnly")}</span> : null;
}

/** What the panel buttons offer this person: sharing for the owner, AI access for accounts that can edit. */
function useOffers(store: DocShell): { share: boolean; ai: boolean } {
  const { guest } = useApp();
  const role = useSelector(store, (s) => s.role);
  return { share: role === "owner", ai: !guest && (role === "owner" || role === "edit") };
}

function People({ store, onClick }: { store: DocShell; onClick: () => void }) {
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

export function TopBar({ store, session, panel, setPanel, phone, downloads, downloadLabel, beforeLeave }: Props) {
  const t = useT();
  const { navigate } = useApp();
  const offers = useOffers(store);
  const account = useAccountMenu();
  const [menu, setMenu] = useState<DOMRect | null>(null);
  const menuBtn = useRef<HTMLButtonElement>(null);
  const users = useSelector(store, (s) => userList(s.users).length);
  const back = () => {
    beforeLeave?.();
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
        {panel === "menu" && <MenuSheet downloads={downloads} downloadLabel={downloadLabel} setPanel={setPanel} offers={offers} />}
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
      <DownloadButton downloads={downloads} label={downloadLabel} />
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

function ConnectionPill({ store }: { store: DocShell }) {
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
function MenuSheet({ downloads, downloadLabel, setPanel, offers }: { downloads: Download[]; downloadLabel?: string; setPanel: (p: PanelKind | null) => void; offers: { share: boolean; ai: boolean } }) {
  const t = useT();
  const { fake, toast, lang, setLang } = useApp();
  const account = useAccountMenu();
  const go = (k: PanelKind) => setPanel(k);
  return (
    <FullSheet title={t("menu.title")} onClose={() => setPanel(null)}>
      <div className="menu-sheet">
        <button type="button" className="big-row" onClick={() => go("versions")}><IconVersions /> {t("panel.versions")}</button>
        <button type="button" className="big-row" onClick={() => go("history")}><IconHistory /> {t("panel.history")}</button>
        {offers.share && <button type="button" className="big-row" onClick={() => go("share")}><IconShare /> {t("panel.share")}</button>}
        {offers.ai && <button type="button" className="big-row" onClick={() => go("access")}><IconAi /> {t("panel.access")}</button>}
        {downloads.map((d) => (
          <a key={d.label} className="big-row" href={d.href} download onClick={(e) => { if (fake) { e.preventDefault(); toast(t("fake.noDownload")); } }}>
            <IconDownload /> {downloads.length > 1 ? d.label : downloadLabel ?? t("top.download")}
          </a>
        ))}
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

/** One file: a link that downloads it. Several: a button that opens a menu of them. */
function DownloadButton({ downloads, label }: { downloads: Download[]; label?: string }) {
  const t = useT();
  const name = label ?? t("top.download");
  const { fake, toast } = useApp();
  const [anchor, setAnchor] = useState<DOMRect | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  const onFake = (e: React.MouseEvent) => {
    if (fake) {
      e.preventDefault();
      toast(t("fake.noDownload"));
    }
  };
  if (downloads.length === 1) {
    return (
      <a className="icon-btn" href={downloads[0]!.href} download aria-label={name} title={name} onClick={onFake}>
        <IconDownload />
      </a>
    );
  }
  return (
    <>
      <IconButton label={name} buttonRef={button} expanded={anchor !== null} onClick={() => setAnchor(anchor ? null : button.current!.getBoundingClientRect())}>
        <IconDownload />
      </IconButton>
      {anchor && (
        <Popover anchor={anchor} align="end" onClose={() => setAnchor(null)}>
          <ul className="menu-list">
            {downloads.map((d) => (
              <li key={d.label} role="none">
                <a className="menu-item" role="menuitem" href={d.href} download onClick={(e) => { onFake(e); setAnchor(null); }}><span className="menu-check" />{d.label}</a>
              </li>
            ))}
          </ul>
        </Popover>
      )}
    </>
  );
}
