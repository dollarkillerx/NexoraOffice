// The screens before anyone is signed in, and the ones that stand in the way
// of the list: first-account setup, sign in, the forced change of a
// password, the guest name card, "this link needs an account" and "this link
// does not exist any more". They take what they need as props, because the
// app's context only exists once there is a session.

import { useState, type FormEvent, type ReactNode } from "react";
import type { Account } from "../protocol";
import { LANGUAGES, type Lang, type TFunction } from "../i18n";
import type { RpcCall } from "../net/rpc";
import { FormError, PasswordField, displayNameOk, passwordOk, usernameOk } from "./forms";

export type AuthEnv = {
  t: TFunction;
  lang: Lang;
  setLang: (l: Lang) => void;
  rpc: RpcCall;
  /** Something changed on the server (a sign-in, a new password): ask who the caller is again. */
  onChanged: () => void;
};

/** The card every one of these screens sits in. */
export function AuthCard({ env, title, children }: { env: Pick<AuthEnv, "t" | "lang" | "setLang">; title: string; children: ReactNode }) {
  return (
    <main className="welcome">
      <div className="welcome-card">
        <div className="logo big" aria-hidden="true">✦</div>
        <h1>{title}</h1>
        {children}
        <div className="welcome-lang">
          {(Object.keys(LANGUAGES) as Lang[]).map((c) => (
            <button key={c} type="button" className={`link${c === env.lang ? " on" : ""}`} onClick={() => env.setLang(c)}>{LANGUAGES[c].label}</button>
          ))}
        </div>
      </div>
    </main>
  );
}

/** Run a call from a form: one at a time, with its error kept for the form to show. */
function useSubmit() {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const run = async (task: () => Promise<void>): Promise<boolean> => {
    if (busy) return false;
    setBusy(true);
    setError(null);
    try {
      await task();
      return true;
    } catch (e) {
      setError(e);
      return false;
    } finally {
      setBusy(false);
    }
  };
  return { busy, error, run };
}

export function SetupPage({ env, codeNeeded }: { env: AuthEnv; codeNeeded: boolean }) {
  const { t, rpc } = env;
  const [username, setUsername] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [password, setPassword] = useState("");
  const [again, setAgain] = useState("");
  const [code, setCode] = useState("");
  const { busy, error, run } = useSubmit();
  const mismatch = again !== "" && again !== password;
  const ok = usernameOk(username) && displayNameOk(displayName) && passwordOk(password) && password === again && (!codeNeeded || code.trim() !== "");
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!ok) return;
    void run(async () => {
      await rpc("auth.setup", {
        username: username.trim(), display_name: displayName.trim(), password, ...(codeNeeded ? { code: code.trim() } : {}),
      });
      env.onChanged();
    });
  };
  return (
    <AuthCard env={env} title={t("setup.title")}>
      <p>{t("setup.body")}</p>
      <form className="auth-form" onSubmit={submit}>
        {codeNeeded && (
          <label className="field">
            <span>{t("setup.code")}</span>
            <input value={code} autoFocus autoComplete="off" autoCapitalize="characters" spellCheck={false} onChange={(e) => setCode(e.target.value)} />
            <small className="field-hint">{t("setup.codeWhere")}</small>
          </label>
        )}
        <label className="field">
          <span>{t("auth.username")}</span>
          <input value={username} autoFocus={!codeNeeded} autoComplete="username" autoCapitalize="none" autoCorrect="off" spellCheck={false} maxLength={32} onChange={(e) => setUsername(e.target.value)} />
          <small className="field-hint">{t("auth.usernameHint")}</small>
        </label>
        <label className="field">
          <span>{t("name.label")}</span>
          <input value={displayName} autoComplete="name" maxLength={40} onChange={(e) => setDisplayName(e.target.value)} />
        </label>
        <PasswordField t={t} label={t("auth.password")} value={password} onChange={setPassword} autoComplete="new-password" hint={t("auth.passwordHint")} />
        <PasswordField t={t} label={t("auth.passwordRepeat")} value={again} onChange={setAgain} autoComplete="new-password" />
        {mismatch && <p className="form-error" role="alert">{t("auth.passwordMismatch")}</p>}
        <FormError t={t} error={error} />
        <button type="submit" className="btn primary big wide" disabled={!ok || busy}>{t("setup.go")}</button>
      </form>
    </AuthCard>
  );
}

export function SignInPage({ env, notice }: { env: AuthEnv; notice: "ended" | null }) {
  const { t, rpc } = env;
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const { busy, error, run } = useSubmit();
  const ok = username.trim() !== "" && password !== "";
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!ok) return;
    void run(async () => {
      try {
        await rpc("auth.login", { username: username.trim(), password });
      } catch (err) {
        // A wrong password is not worth keeping in the form for another try.
        setPassword("");
        throw err;
      }
      env.onChanged();
    });
  };
  return (
    <AuthCard env={env} title={t("signin.title")}>
      {notice === "ended" ? <p className="form-note" role="status">{t("signin.ended")}</p> : <p>{t("signin.body")}</p>}
      <form className="auth-form" onSubmit={submit}>
        <label className="field">
          <span>{t("auth.username")}</span>
          <input value={username} autoFocus autoComplete="username" autoCapitalize="none" autoCorrect="off" spellCheck={false} maxLength={32} onChange={(e) => setUsername(e.target.value)} />
        </label>
        <PasswordField t={t} label={t("auth.password")} value={password} onChange={setPassword} autoComplete="current-password" />
        <FormError t={t} error={error} />
        <button type="submit" className="btn primary big wide" disabled={!ok || busy}>{t("signin.go")}</button>
      </form>
    </AuthCard>
  );
}

/** The three fields of a password change, for the forced page and for the dialog in the menu. */
export function ChangePasswordForm({ env, id, onDone, children }: { env: AuthEnv; id?: string; onDone: () => void; children?: ReactNode }) {
  const { t, rpc } = env;
  const [oldPassword, setOld] = useState("");
  const [password, setPassword] = useState("");
  const [again, setAgain] = useState("");
  const { busy, error, run } = useSubmit();
  const [tried, setTried] = useState(false);
  const mismatch = again !== "" && again !== password;
  const ok = oldPassword !== "" && passwordOk(password) && password === again;
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!ok) {
      // The dialog's own button is never disabled, so say what is missing.
      setTried(true);
      return;
    }
    void run(async () => {
      await rpc("auth.change_password", { old_password: oldPassword, new_password: password });
      onDone();
    });
  };
  return (
    <form id={id} className="auth-form" onSubmit={submit}>
      <PasswordField t={t} label={t("auth.passwordOld")} value={oldPassword} onChange={setOld} autoComplete="current-password" autoFocus />
      <PasswordField t={t} label={t("auth.passwordNew")} value={password} onChange={setPassword} autoComplete="new-password" hint={t("auth.passwordHint")} />
      <PasswordField t={t} label={t("auth.passwordRepeat")} value={again} onChange={setAgain} autoComplete="new-password" />
      {mismatch && <p className="form-error" role="alert">{t("auth.passwordMismatch")}</p>}
      {tried && !ok && !mismatch && <p className="form-error" role="alert">{t("auth.fillAll")}</p>}
      <FormError t={t} error={error} />
      {children ?? <button type="submit" className="btn primary big wide" disabled={!ok || busy}>{t("changepw.go")}</button>}
    </form>
  );
}

/** Shown while `must_change_password` is true: nothing else works until it is done. */
export function ChangePasswordPage({ env, account, onSignOut }: { env: AuthEnv; account: Account; onSignOut: () => void }) {
  const { t } = env;
  return (
    <AuthCard env={env} title={t("changepw.title")}>
      <p>{t("changepw.forced", { name: account.display_name })}</p>
      <ChangePasswordForm env={env} onDone={env.onChanged} />
      <button type="button" className="link" onClick={onSignOut}>{t("auth.signOut")}</button>
    </AuthCard>
  );
}

export function GuestCard({ env, secret, title, onSignIn }: { env: AuthEnv; secret: string; title: string; onSignIn: () => void }) {
  const { t, rpc } = env;
  const [text, setText] = useState("");
  const { busy, error, run } = useSubmit();
  const name = text.trim();
  const ok = displayNameOk(name);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!ok) return;
    void run(async () => {
      await rpc("auth.guest", { name, secret });
      env.onChanged();
    });
  };
  return (
    <AuthCard env={env} title={t("guestcard.title", { title: title || t("home.untitled") })}>
      <p>{t("guestcard.body")}</p>
      <form className="auth-form" onSubmit={submit}>
        <label className="field">
          <span>{t("name.label")}</span>
          <input autoFocus value={text} maxLength={40} placeholder={t("guestcard.placeholder")} autoComplete="nickname" onChange={(e) => setText(e.target.value)} />
        </label>
        <FormError t={t} error={error} />
        <button type="submit" className="btn primary big wide" disabled={!ok || busy}>{t("guestcard.go")}</button>
      </form>
      <button type="button" className="link" onClick={onSignIn}>{t("guestcard.signIn")}</button>
    </AuthCard>
  );
}

export function NeedsAccountPage({ env, onSignIn }: { env: AuthEnv; onSignIn: () => void }) {
  const { t } = env;
  return (
    <AuthCard env={env} title={t("needsaccount.title")}>
      <p>{t("needsaccount.body")}</p>
      <button type="button" className="btn primary big wide" onClick={onSignIn}>{t("needsaccount.go")}</button>
    </AuthCard>
  );
}

export function LinkGonePage({ env, onBack }: { env: AuthEnv; onBack: () => void }) {
  const { t } = env;
  return (
    <AuthCard env={env} title={t("linkgone.title")}>
      <p>{t("linkgone.body")}</p>
      <button type="button" className="btn primary big wide" onClick={onBack}>{t("notfound.back")}</button>
    </AuthCard>
  );
}

/** The server could not be asked who the caller is. */
export function UnreachablePage({ env, onRetry }: { env: Pick<AuthEnv, "t" | "lang" | "setLang">; onRetry: () => void }) {
  const { t } = env;
  return (
    <AuthCard env={env} title={t("auth.unreachableTitle")}>
      <p>{t("auth.unreachable")}</p>
      <button type="button" className="btn primary big wide" onClick={onRetry}>{t("common.retry")}</button>
    </AuthCard>
  );
}
