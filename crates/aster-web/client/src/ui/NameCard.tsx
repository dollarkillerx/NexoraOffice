// The friendly first-run card that asks for a name once.

import { useState } from "react";
import type { Lang, TFunction } from "../i18n";
import { LANGUAGES } from "../i18n";

export function NameCard({ t, lang, setLang, onDone }: { t: TFunction; lang: Lang; setLang: (l: Lang) => void; onDone: (name: string) => void }) {
  const [text, setText] = useState("");
  const name = text.trim();
  const ok = name.length >= 1 && name.length <= 40;
  return (
    <main className="welcome">
      <form className="welcome-card" onSubmit={(e) => { e.preventDefault(); if (ok) onDone(name); }}>
        <div className="logo big" aria-hidden="true">✦</div>
        <h1>{t("welcome.title")}</h1>
        <p>{t("welcome.body")}</p>
        <label className="field">
          <span>{t("name.label")}</span>
          <input autoFocus value={text} maxLength={40} placeholder={t("welcome.placeholder")} onChange={(e) => setText(e.target.value)} autoComplete="nickname" />
        </label>
        <button type="submit" className="btn primary big wide" disabled={!ok}>{t("welcome.go")}</button>
        <div className="welcome-lang">
          {(Object.keys(LANGUAGES) as Lang[]).map((c) => (
            <button key={c} type="button" className={`link${c === lang ? " on" : ""}`} onClick={() => setLang(c)}>{LANGUAGES[c].label}</button>
          ))}
        </div>
      </form>
    </main>
  );
}
