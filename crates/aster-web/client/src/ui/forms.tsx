// Pieces the sign-in screens and the account dialogs share: the password
// field (hidden, with a show/hide button and the right `autocomplete`), the
// error line, and the limits the server will check again.

import { useId, useState } from "react";
import type { TFunction } from "../i18n";
import { errorText, toAppError } from "./errors";

export const USERNAME_PATTERN = /^[a-z0-9_.-]{3,32}$/;

export function usernameOk(raw: string): boolean {
  return USERNAME_PATTERN.test(raw.trim().toLowerCase());
}

export function displayNameOk(raw: string): boolean {
  const n = [...raw.trim()].length;
  return n >= 1 && n <= 40;
}

export function passwordOk(p: string): boolean {
  return p.length >= 8 && p.length <= 128;
}

type PasswordFieldProps = {
  t: TFunction;
  label: string;
  value: string;
  onChange: (v: string) => void;
  autoComplete: "current-password" | "new-password";
  /** Shown as plain text; the parent owns it when it needs to reveal a password it generated. */
  visible?: boolean;
  onVisibleChange?: (v: boolean) => void;
  autoFocus?: boolean;
  /** A line under the field. */
  hint?: string;
};

/** A password input that is `type="password"` until the person asks to see it. The value lives only in the form's state. */
export function PasswordField({ t, label, value, onChange, autoComplete, visible, onVisibleChange, autoFocus, hint }: PasswordFieldProps) {
  const [own, setOwn] = useState(false);
  const shown = visible ?? own;
  const setShown = onVisibleChange ?? setOwn;
  // Ids made by useId can hold characters that are awkward in references: keep letters, digits and dashes.
  const base = `pw-${useId().replace(/[^A-Za-z0-9_-]/g, "")}`;
  const id = base;
  const labelId = `${base}-label`;
  return (
    <div className="field">
      <label htmlFor={id} id={labelId}><span>{label}</span></label>
      <div className="pw-row">
        <input
          id={id}
          aria-labelledby={labelId}
          type={shown ? "text" : "password"}
          value={value}
          autoComplete={autoComplete}
          autoCapitalize="none"
          autoCorrect="off"
          spellCheck={false}
          autoFocus={autoFocus}
          maxLength={128}
          onChange={(e) => onChange(e.target.value)}
        />
        <button type="button" className="btn pw-toggle" aria-pressed={shown} onClick={() => setShown(!shown)}>
          {shown ? t("auth.hide") : t("auth.show")}
        </button>
      </div>
      {hint ? <small className="field-hint">{hint}</small> : null}
    </div>
  );
}

/** The one line a failed form shows. Nothing from the request, a password least of all, ends up in it. */
export function FormError({ t, error }: { t: TFunction; error: unknown }) {
  if (error === null || error === undefined) return null;
  return <p className="form-error" role="alert">{errorText(t, toAppError(error))}</p>;
}
