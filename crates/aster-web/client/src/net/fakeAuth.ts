// Accounts and sessions of the fake server: who may sign in, who is signed in
// in which browser, and the rules of the `auth.*` and `account.*` methods
// (section 4 of protocol.md). The fake keeps no password: only a short
// salted hash, so a heap dump of the test page does not show one. It is a
// stand-in for tests and the developer page, not a model of the real
// server's hashing.

import type { Account, Guest, Methods } from "../protocol";
import { fail } from "./fakeErrors";

/** The cookie jar of one browser: the session it holds, if any. Never read by the client's own code. */
export type FakeBrowser = { session: string | null };

export type Caller =
  | { kind: "account"; account: Account }
  | { kind: "guest"; id: string; name: string; links: Set<string> };

type SessionRecord = { token: string; kind: "account"; accountId: string } | { token: string; kind: "guest"; id: string; name: string; links: Set<string> };

type Stored = { account: Account; hash: string };

const USERNAME = /^[a-z0-9_.-]{3,32}$/;
const MAX_FAILURES = 6;
const WINDOW_MS = 10 * 60_000;

/** A salted, cheap, one-way fingerprint. Enough to keep clear text out of memory; not a password hash. */
function fingerprint(salt: string, password: string): string {
  let h = 2166136261;
  for (const ch of `${salt}:${password}`) {
    h ^= ch.codePointAt(0)!;
    h = Math.imul(h, 16777619) >>> 0;
  }
  return `${salt}$${h.toString(16)}`;
}

function randomToken(): string {
  const bytes = new Uint8Array(32);
  crypto.getRandomValues(bytes);
  return btoa(String.fromCharCode(...bytes)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

export function checkDisplayName(name: string): string {
  const trimmed = name.trim();
  if (trimmed.length < 1 || [...trimmed].length > 40) fail("invalid_op", "bad name", "bad_name");
  return trimmed;
}

function checkPassword(password: string): void {
  if (typeof password !== "string" || password.length < 8 || password.length > 128) fail("invalid_op", "bad password", "bad_password");
}

function checkUsername(raw: string): string {
  const username = String(raw).toLowerCase();
  if (!USERNAME.test(username)) fail("invalid_op", "bad username", "bad_username");
  return username;
}

export class FakeAuth {
  private accounts = new Map<string, Stored>();
  private sessions = new Map<string, SessionRecord>();
  private failures = new Map<string, number[]>();
  private nextAccount = 1;
  private nextGuest = 1;

  constructor(
    private readonly now: () => number,
    /** The code `auth.setup` asks for; null for a server that only listens on the loopback address. */
    readonly setupCode: string | null,
    /** Called with the tokens of sessions that ended, so the server can close their sockets. */
    private readonly onEnded: (tokens: string[]) => void,
    /** Called when the first account is made, so it can take over the workbooks nobody owns. */
    private readonly onFirstAccount: (account: Account) => void,
  ) {}

  // Directory --------------------------------------------------------------

  get accountCount(): number {
    return this.accounts.size;
  }

  list(): Account[] {
    return [...this.accounts.values()].map((s) => ({ ...s.account })).sort((a, b) => a.username.localeCompare(b.username));
  }

  byId(id: string): Account | undefined {
    const s = this.accounts.get(id);
    return s ? { ...s.account } : undefined;
  }

  byUsername(username: string): Account | undefined {
    const name = username.toLowerCase();
    for (const s of this.accounts.values()) if (s.account.username === name) return { ...s.account };
    return undefined;
  }

  /** Make an account directly (tests and the developer page; the protocol's way is `account.create`). */
  add(spec: { username: string; displayName: string; password: string; admin?: boolean; mustChange?: boolean }): Account {
    const username = checkUsername(spec.username);
    if (this.byUsername(username)) fail("invalid_op", "username taken", "username_taken");
    const id = `a_${(this.nextAccount++).toString(36).padStart(3, "0")}`;
    const account: Account = {
      id, username, display_name: checkDisplayName(spec.displayName), admin: spec.admin ?? false, disabled: false,
      must_change_password: spec.mustChange ?? false, created_at: this.now(),
    };
    this.accounts.set(id, { account, hash: fingerprint(id, spec.password) });
    return { ...account };
  }

  // Browsers and sessions ---------------------------------------------------

  newBrowser(): FakeBrowser {
    return { session: null };
  }

  /** Put a session for the account in the browser's cookie jar, replacing what it held. */
  signIn(browser: FakeBrowser, accountId: string): void {
    this.dropOwn(browser);
    const token = randomToken();
    this.sessions.set(token, { token, kind: "account", accountId });
    browser.session = token;
  }

  signInGuest(browser: FakeBrowser, name: string, links: Iterable<string>): void {
    this.dropOwn(browser);
    const token = randomToken();
    this.sessions.set(token, { token, kind: "guest", id: `g_${(this.nextGuest++).toString(36).padStart(3, "0")}`, name: checkDisplayName(name), links: new Set(links) });
    browser.session = token;
  }

  /** The session runs out on the server (30 days unused) with nobody told: the browser still holds its cookie. For tests. */
  expire(browser: FakeBrowser): void {
    if (browser.session) this.sessions.delete(browser.session);
  }

  private dropOwn(browser: FakeBrowser): void {
    if (browser.session) this.sessions.delete(browser.session);
    browser.session = null;
  }

  /** Who a session token belongs to now; null when it ended or its account is disabled. */
  callerOf(token: string | null): Caller | null {
    const s = token ? this.sessions.get(token) : undefined;
    if (!s) return null;
    if (s.kind === "guest") return { kind: "guest", id: s.id, name: s.name, links: s.links };
    const stored = this.accounts.get(s.accountId);
    if (!stored || stored.account.disabled) return null;
    return { kind: "account", account: { ...stored.account } };
  }

  /** Change a guest's name, or add links to what the guest may open. */
  updateGuest(token: string, name: string | null, links: Iterable<string>): Guest {
    const s = this.sessions.get(token);
    if (!s || s.kind !== "guest") fail("unauthorized", "sign in first");
    if (name !== null) s.name = checkDisplayName(name);
    for (const l of links) s.links.add(l);
    return { name: s.name };
  }

  private endSessionsOf(accountId: string, except: string | null = null): void {
    const ended: string[] = [];
    for (const s of [...this.sessions.values()]) {
      if (s.kind === "account" && s.accountId === accountId && s.token !== except) {
        this.sessions.delete(s.token);
        ended.push(s.token);
      }
    }
    if (ended.length) this.onEnded(ended);
  }

  /** The signed-in account of a browser, or `unauthorized`. */
  private accountOf(browser: FakeBrowser): Account {
    const c = this.callerOf(browser.session);
    if (!c || c.kind !== "account") fail("unauthorized", "sign in first");
    return c.account;
  }

  private adminOf(browser: FakeBrowser): Account {
    const account = this.accountOf(browser);
    if (account.must_change_password) fail("forbidden", "change your password first", "password_change_required");
    if (!account.admin) fail("forbidden", "administrators only", "admin_only");
    return account;
  }

  private patch(id: string, change: Partial<Account>): Account {
    const s = this.accounts.get(id) ?? fail("not_found", "no such account");
    s.account = { ...s.account, ...change };
    return { ...s.account };
  }

  // Sign-in failures: six in ten minutes lock the username out -----------------

  private recent(username: string): number[] {
    const now = this.now();
    const list = (this.failures.get(username) ?? []).filter((t) => now - t < WINDOW_MS);
    this.failures.set(username, list);
    return list;
  }

  private checkLock(username: string): void {
    const list = this.recent(username);
    if (list.length >= MAX_FAILURES) {
      const wait = Math.ceil((list[0]! + WINDOW_MS - this.now()) / 1000);
      fail("auth_failed", "too many attempts", "too_many_attempts", { retry_after: Math.max(1, wait) });
    }
  }

  private noteFailure(username: string): void {
    this.recent(username).push(this.now());
  }

  private checkPasswordOf(account: Account, password: string): boolean {
    const s = this.accounts.get(account.id)!;
    return s.hash === fingerprint(account.id, password);
  }

  // The methods ---------------------------------------------------------------

  me(browser: FakeBrowser): Methods["auth.me"]["result"] {
    const c = this.callerOf(browser.session);
    return {
      account: c?.kind === "account" ? c.account : null,
      guest: c?.kind === "guest" ? { name: c.name } : null,
      setup: this.accounts.size === 0 ? { code_needed: this.setupCode !== null } : null,
      server: { version: "fake" },
    };
  }

  setup(browser: FakeBrowser, p: Methods["auth.setup"]["params"]): Methods["auth.setup"]["result"] {
    if (this.accounts.size > 0) fail("auth_failed", "there is an account already", "setup_done");
    if (this.setupCode !== null && p.code !== this.setupCode) fail("auth_failed", "wrong setup code", "bad_setup_code");
    checkUsername(p.username);
    checkPassword(p.password);
    const account = this.add({ username: p.username, displayName: p.display_name, password: p.password, admin: true });
    this.signIn(browser, account.id);
    this.onFirstAccount(account);
    return { account };
  }

  login(browser: FakeBrowser, p: Methods["auth.login"]["params"]): Methods["auth.login"]["result"] {
    const username = String(p.username).toLowerCase();
    this.checkLock(username);
    const account = this.byUsername(username);
    if (!account || !this.checkPasswordOf(account, p.password)) {
      this.noteFailure(username);
      fail("auth_failed", "wrong username or password", "bad_credentials");
    }
    if (account.disabled) fail("auth_failed", "this account is disabled", "disabled");
    this.signIn(browser, account.id);
    return { account };
  }

  logout(browser: FakeBrowser): Record<string, never> {
    const token = browser.session;
    this.dropOwn(browser);
    if (token) this.onEnded([token]);
    return {};
  }

  changePassword(browser: FakeBrowser, p: Methods["auth.change_password"]["params"]): Record<string, never> {
    const account = this.accountOf(browser);
    this.checkLock(account.username);
    if (!this.checkPasswordOf(account, p.old_password)) {
      this.noteFailure(account.username);
      fail("auth_failed", "wrong password", "bad_credentials");
    }
    checkPassword(p.new_password);
    this.accounts.get(account.id)!.hash = fingerprint(account.id, p.new_password);
    this.patch(account.id, { must_change_password: false });
    this.endSessionsOf(account.id, browser.session);
    return {};
  }

  updateProfile(browser: FakeBrowser, p: Methods["auth.update_profile"]["params"]): Methods["auth.update_profile"]["result"] {
    const account = this.accountOf(browser);
    if (account.must_change_password) fail("forbidden", "change your password first", "password_change_required");
    return { account: this.patch(account.id, { display_name: checkDisplayName(p.display_name) }) };
  }

  accountList(browser: FakeBrowser): Methods["account.list"]["result"] {
    this.adminOf(browser);
    return { accounts: this.list() };
  }

  accountCreate(browser: FakeBrowser, p: Methods["account.create"]["params"]): Methods["account.create"]["result"] {
    this.adminOf(browser);
    checkUsername(p.username);
    checkPassword(p.password);
    return { account: this.add({ username: p.username, displayName: p.display_name, password: p.password, admin: p.admin ?? false, mustChange: true }) };
  }

  accountUpdate(browser: FakeBrowser, p: Methods["account.update"]["params"]): Methods["account.update"]["result"] {
    const me = this.adminOf(browser);
    const target = this.byId(p.account) ?? fail("not_found", "no such account");
    // An administrator cannot take their own rights away, so one working administrator always remains.
    if (target.id === me.id && (p.admin !== undefined || p.disabled !== undefined)) fail("invalid_op", "not on your own account", "own_account");
    const change: Partial<Account> = {};
    if (p.display_name !== undefined) change.display_name = checkDisplayName(p.display_name);
    if (p.admin !== undefined) change.admin = p.admin;
    if (p.disabled !== undefined) change.disabled = p.disabled;
    const account = this.patch(target.id, change);
    if (p.disabled === true) this.endSessionsOf(target.id);
    return { account };
  }

  accountSetPassword(browser: FakeBrowser, p: Methods["account.set_password"]["params"]): Methods["account.set_password"]["result"] {
    const me = this.adminOf(browser);
    const target = this.byId(p.account) ?? fail("not_found", "no such account");
    if (target.id === me.id) fail("invalid_op", "not on your own account", "own_account");
    checkPassword(p.password);
    this.accounts.get(target.id)!.hash = fingerprint(target.id, p.password);
    this.patch(target.id, { must_change_password: true });
    this.endSessionsOf(target.id);
    return {};
  }
}
