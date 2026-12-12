// The top bar: desktop (back, title, people, panel buttons, menu) and phone
// (back, title, people count, menu), and the menu itself.

import { useRef, useState } from "react";
import { LANGUAGES, type Lang } from "../i18n";
import { commitEdit } from "../grid/actions";
import type { DocStore } from "../store/doc";
import type { Session } from "../store/session";
import { Avatar, FullSheet, IconButton, MenuList, Modal, Popover } from "./common";
import { useApp, useT } from "./ctx";
import { useSelector, shallowEqual } from "./hooks";
import { IconAi, IconBack, IconDownload, IconGlobe, IconHistory, IconMenu, IconPeople, IconVersions } from "./icons";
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
  const { showError } = useApp();
  const [draft, setDraft] = useState<string | null>(null);
  const finish = (save: boolean) => {
    const text = (draft ?? "").trim();
    setDraft(null);
    if (!save || !text || text === title) return;
    store.title = text;
    store.notify();
    session.client.request("workbook.rename", { workbook: session.workbookId, title: text }).catch((e) => {
      store.title = title;
      store.notify();
      showError({ kind: "unknown" });
      void e;
    });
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

function People({ store, onClick }: { store: DocStore; onClick: () => void }) {
  const t = useT();
  const users = useSelector(store, (s) => userList(s.users), (a, b) => a.length === b.length && a.every((u, i) => shallowEqual(u, b[i]!)));
  const shown = users.slice(0, 4);
  return (
    <button type="button" className="people-btn" onClick={onClick} aria-label={t("top.people", { n: users.length })} title={users.map((u) => u.name).join(", ")}>
      {shown.map((u) => <Avatar key={u.id} name={u.name} color={u.color} ai={u.kind === "ai"} />)}
      {users.length > shown.length ? <span className="more-count">+{users.length - shown.length}</span> : null}
    </button>
  );
}

export function TopBar({ store, session, panel, setPanel, phone }: Props) {
  const t = useT();
  const { navigate, downloadUrl, fake, toast } = useApp();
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
        <ConnectionPill store={store} />
        <button type="button" className="people-count" onClick={() => setPanel("people")} aria-label={t("top.people", { n: users })}>
          <IconPeople /> {users}
        </button>
        <IconButton label={t("menu.title")} onClick={() => setPanel("menu")} className="big"><IconMenu /></IconButton>
        {panel === "menu" && <MenuSheet session={session} setPanel={setPanel} />}
      </header>
    );
  }
  return (
    <header className="top-bar">
      <IconButton label={t("top.back")} onClick={back}><IconBack /></IconButton>
      <div className="title-wrap"><Title store={store} session={session} /></div>
      <People store={store} onClick={() => toggle("people")} />
      <span className="top-sep" aria-hidden="true" />
      <IconButton label={t("panel.versions")} pressed={panel === "versions"} onClick={() => toggle("versions")}><IconVersions /></IconButton>
      <IconButton label={t("panel.history")} pressed={panel === "history"} onClick={() => toggle("history")}><IconHistory /></IconButton>
      <IconButton label={t("panel.access")} pressed={panel === "access"} onClick={() => toggle("access")}><IconAi /></IconButton>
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
          <AppMenuItems onClose={() => setMenu(null)} />
        </Popover>
      )}
    </header>
  );
}

function ConnectionPill({ store }: { store: DocStore }) {
  const online = useSelector(store, (s) => s.connection === "online");
  return online ? null : <ConnectionDot store={store} />;
}

/** Language and name: shared by the desktop popover and the phone sheet. */
export function AppMenuItems({ onClose }: { onClose: () => void }) {
  const t = useT();
  const { lang, setLang } = useApp();
  const [naming, setNaming] = useState(false);
  return (
    <>
      <MenuList
        onClose={onClose}
        items={[
          ...(Object.keys(LANGUAGES) as Lang[]).map((code) => ({ label: LANGUAGES[code].label, checked: lang === code, onSelect: () => setLang(code) })),
          "sep" as const,
          { label: t("menu.changeName"), onSelect: () => setNaming(true) },
        ]}
      />
      {naming && <NameDialog onClose={() => setNaming(false)} />}
    </>
  );
}

export function NameDialog({ onClose }: { onClose: () => void }) {
  const t = useT();
  const { name, setName } = useApp();
  const [text, setText] = useState(name);
  const ok = text.trim().length >= 1 && text.trim().length <= 40;
  const save = () => {
    if (!ok) return;
    setName(text.trim());
    onClose();
  };
  return (
    <Modal
      title={t("menu.changeName")}
      onClose={onClose}
      actions={
        <>
          <button type="button" className="btn" onClick={onClose}>{t("common.cancel")}</button>
          <button type="button" className="btn primary" disabled={!ok} onClick={save}>{t("common.save")}</button>
        </>
      }
    >
      <label className="field">
        <span>{t("name.label")}</span>
        <input value={text} maxLength={40} autoFocus onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => { if (e.key === "Enter" && !e.nativeEvent.isComposing) save(); }} />
      </label>
    </Modal>
  );
}

/** The phone's menu: the panels and the download, then language and name. */
function MenuSheet({ session, setPanel }: { session: Session; setPanel: (p: PanelKind | null) => void }) {
  const t = useT();
  const { downloadUrl, fake, toast, lang, setLang } = useApp();
  const [naming, setNaming] = useState(false);
  const go = (k: PanelKind) => setPanel(k);
  return (
    <FullSheet title={t("menu.title")} onClose={() => setPanel(null)}>
      <div className="menu-sheet">
        <button type="button" className="big-row" onClick={() => go("versions")}><IconVersions /> {t("panel.versions")}</button>
        <button type="button" className="big-row" onClick={() => go("history")}><IconHistory /> {t("panel.history")}</button>
        <button type="button" className="big-row" onClick={() => go("access")}><IconAi /> {t("panel.access")}</button>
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
        <button type="button" className="big-row" onClick={() => setNaming(true)}>{t("menu.changeName")}</button>
      </div>
      {naming && <NameDialog onClose={() => setNaming(false)} />}
    </FullSheet>
  );
}
