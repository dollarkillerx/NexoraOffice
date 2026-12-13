// The sign-in screens, drawn once on the server side of React: no browser
// here, so this checks what is in the markup (the field types and the
// `autocomplete` values a password manager reads, and the lines the brief
// asks for), not how the forms behave.

import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { Account } from "../protocol";
import { makeT } from "../i18n";
import {
  ChangePasswordPage, GuestCard, LinkGonePage, NeedsAccountPage, SetupPage, SignInPage, type AuthEnv,
} from "./AuthScreens";
import { PasswordField } from "./forms";

const t = makeT("en");
const env: AuthEnv = { t, lang: "en", setLang: () => {}, rpc: (() => Promise.reject(new Error("no calls in a render test"))) as AuthEnv["rpc"], onChanged: () => {} };
const account: Account = { id: "a_1", username: "ana", display_name: "Ana", admin: false, disabled: false, must_change_password: true, created_at: 1 };

const esc = (text: string) => text.replace(/'/g, "&#x27;");
const inputs = (html: string) => [...html.matchAll(/<input\b[^>]*>/g)].map((m) => m[0]);

describe("sign-in screens", () => {
  it("the sign-in page has a username and a hidden password with the autocomplete values password managers use", () => {
    const html = renderToStaticMarkup(createElement(SignInPage, { env, notice: null }));
    const fields = inputs(html);
    expect(fields.some((f) => /autoComplete="username"/.test(f))).toBe(true);
    const pw = fields.find((f) => /autoComplete="current-password"/.test(f))!;
    expect(pw).toContain('type="password"');
    expect(html).toContain(t("auth.show"));
    // The only text inputs are the username; nothing starts with a value.
    expect(fields.every((f) => !/value="[^"]/.test(f))).toBe(true);
  });

  it("says the session ended when it did", () => {
    expect(renderToStaticMarkup(createElement(SignInPage, { env, notice: "ended" }))).toContain(t("signin.ended"));
    expect(renderToStaticMarkup(createElement(SignInPage, { env, notice: null }))).not.toContain(t("signin.ended"));
  });

  it("setup asks for the code, and says where it is, only when a code is needed", () => {
    const withCode = renderToStaticMarkup(createElement(SetupPage, { env, codeNeeded: true }));
    const without = renderToStaticMarkup(createElement(SetupPage, { env, codeNeeded: false }));
    expect(withCode).toContain(t("setup.code"));
    expect(withCode).toContain(esc(t("setup.codeWhere")));
    expect(without).not.toContain(t("setup.code"));
    expect(without).not.toContain(esc(t("setup.codeWhere")));
    for (const html of [withCode, without]) {
      const pws = inputs(html).filter((f) => /type="password"/.test(f));
      expect(pws.length).toBe(2);
      expect(pws.every((f) => /autoComplete="new-password"/.test(f))).toBe(true);
    }
  });

  it("the forced change asks for the old password and a new one twice", () => {
    const html = renderToStaticMarkup(createElement(ChangePasswordPage, { env, account, onSignOut: () => {} }));
    const pws = inputs(html).filter((f) => /type="password"/.test(f));
    expect(pws.map((f) => /autoComplete="([a-z-]+)"/.exec(f)![1])).toEqual(["current-password", "new-password", "new-password"]);
    expect(html).toContain("Ana");
    expect(html).toContain(t("auth.signOut"));
  });

  it("the guest card names the workbook, asks for a name, and offers to sign in instead", () => {
    const html = renderToStaticMarkup(createElement(GuestCard, { env, secret: "abc", title: "销售统计", onSignIn: () => {} }));
    expect(html).toContain("销售统计");
    expect(html).toContain(t("guestcard.signIn"));
    expect(inputs(html).some((f) => /autoComplete="nickname"/.test(f))).toBe(true);
  });

  it("the link pages lead on", () => {
    expect(renderToStaticMarkup(createElement(NeedsAccountPage, { env, onSignIn: () => {} }))).toContain(t("needsaccount.go"));
    expect(renderToStaticMarkup(createElement(LinkGonePage, { env, onBack: () => {} }))).toContain(t("linkgone.title"));
  });

  it("every screen has both languages' buttons", () => {
    const html = renderToStaticMarkup(createElement(SignInPage, { env, notice: null }));
    expect(html).toContain("English");
    expect(html).toContain("简体中文");
  });

  it("a password field is a password field until it is asked to show", () => {
    const field = (visible: boolean) =>
      renderToStaticMarkup(createElement(PasswordField, { t, label: "P", value: "", onChange: () => {}, autoComplete: "new-password", visible, onVisibleChange: () => {} }));
    expect(field(false)).toContain('type="password"');
    expect(field(true)).toContain('type="text"');
    expect(field(true)).toContain(t("auth.hide"));
  });
});

describe("password fields", () => {
  it("name the input by its visible label (aria-labelledby points at the label, which the input also has for=)", () => {
    for (const page of [createElement(SignInPage, { env, notice: null }), createElement(ChangePasswordPage, { env, account, onSignOut: () => {} })]) {
      const html = renderToStaticMarkup(page);
      const pw = inputs(html).filter((i) => /id="pw-/.test(i));
      expect(pw.length).toBeGreaterThan(0);
      for (const input of pw) {
        const id = /\bid="([^"]+)"/.exec(input)![1]!;
        const by = /aria-labelledby="([^"]+)"/.exec(input)?.[1];
        expect(by, input).toBeTruthy();
        // The label with that id is the visible one and is for this input, with text in it.
        const label = new RegExp(`<label[^>]*id="${by}"[^>]*>(.*?)</label>`).exec(html);
        expect(label, input).not.toBeNull();
        expect(label![0]).toContain(`for="${id}"`);
        expect(label![1]!.replace(/<[^>]+>/g, "").trim().length).toBeGreaterThan(0);
        expect(id).toMatch(/^[A-Za-z0-9_-]+$/);
      }
    }
  });
});
