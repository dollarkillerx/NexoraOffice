import { describe, expect, it } from "vitest";
import type { Account } from "../protocol";
import type { Route } from "./router";
import { decideScreen, type LinkInfo, type Me, type Screen } from "./screen";

const account = (over: Partial<Account> = {}): Account => ({
  id: "a_1", username: "lin", display_name: "Lin", admin: false, disabled: false, must_change_password: false, created_at: 1, ...over,
});

const out: Me = { account: null, guest: null, setup: null };
const user: Me = { account: account(), guest: null, setup: null };
const admin: Me = { account: account({ admin: true }), guest: null, setup: null };
const mustChange: Me = { account: account({ must_change_password: true }), guest: null, setup: null };
const guest: Me = { account: null, guest: { name: "Wang" }, setup: null };
const setup: Me = { account: null, guest: null, setup: { code_needed: true } };
const setupLoopback: Me = { account: null, guest: null, setup: { code_needed: false } };

const home: Route = { page: "home" };
const editor: Route = { page: "editor", id: "wb_1" };
const link: Route = { page: "share", secret: "Zx81LmN0pXyTa4f9Qc_7bQ" };
const accounts: Route = { page: "accounts" };
const nothing: Route = { page: "unknown" };

const unknown: LinkInfo = { state: "unknown" };
const takesGuests: LinkInfo = { state: "peeked", guests: true, title: "Sales" };
const accountsOnly: LinkInfo = { state: "peeked", guests: false, title: null };
const gone: LinkInfo = { state: "gone" };
const guestRefused: LinkInfo = { state: "needs_account" };

type Row = [string, { route: Route; me: Me | null; link?: LinkInfo; signInWanted?: boolean }, Screen];

const rows: Row[] = [
  // Before auth.me has answered
  ["nothing known yet", { route: home, me: null }, { kind: "loading" }],
  ["nothing known yet, on a link", { route: link, me: null }, { kind: "loading" }],

  // The first account
  ["new server", { route: home, me: setup }, { kind: "setup", codeNeeded: true }],
  ["new loopback-only server needs no code", { route: home, me: setupLoopback }, { kind: "setup", codeNeeded: false }],
  ["new server beats a link", { route: link, me: setup, link: takesGuests }, { kind: "setup", codeNeeded: true }],

  // Signing in
  ["signed out on the list", { route: home, me: out }, { kind: "sign_in" }],
  ["signed out on a workbook", { route: editor, me: out }, { kind: "sign_in" }],
  ["signed out on the accounts page", { route: accounts, me: out }, { kind: "sign_in" }],
  ["signed out on an unknown address", { route: nothing, me: out }, { kind: "sign_in" }],

  // A forced password change comes before everything else
  ["must change on the list", { route: home, me: mustChange }, { kind: "change_password" }],
  ["must change on a workbook", { route: editor, me: mustChange }, { kind: "change_password" }],
  ["must change on a link", { route: link, me: mustChange }, { kind: "change_password" }],
  ["must change on accounts", { route: accounts, me: mustChange }, { kind: "change_password" }],

  // Signed in
  ["account on the list", { route: home, me: user }, { kind: "home" }],
  ["guest on the list", { route: home, me: guest }, { kind: "home" }],
  ["account on a workbook", { route: editor, me: user }, { kind: "workbook", id: "wb_1" }],
  ["guest on a workbook", { route: editor, me: guest }, { kind: "workbook", id: "wb_1" }],
  ["administrator on the accounts page", { route: accounts, me: admin }, { kind: "accounts" }],
  ["plain account on the accounts page", { route: accounts, me: user }, { kind: "unknown" }],
  ["guest on the accounts page", { route: accounts, me: guest }, { kind: "unknown" }],
  ["signed in on an unknown address", { route: nothing, me: user }, { kind: "unknown" }],

  // Share links, signed out
  ["link not looked up yet", { route: link, me: out, link: unknown }, { kind: "loading" }],
  ["link that takes guests", { route: link, me: out, link: takesGuests }, { kind: "guest_card", secret: link.secret, title: "Sales" }],
  ["link for accounts only", { route: link, me: out, link: accountsOnly }, { kind: "needs_account", secret: link.secret }],
  ["link that does not exist", { route: link, me: out, link: gone }, { kind: "link_gone" }],
  ["guest card, sign in instead", { route: link, me: out, link: takesGuests, signInWanted: true }, { kind: "sign_in" }],
  ["accounts-only link, sign in", { route: link, me: out, link: accountsOnly, signInWanted: true }, { kind: "sign_in" }],

  // Share links, signed in
  ["account opens a link", { route: link, me: user, link: unknown }, { kind: "opening_link", secret: link.secret }],
  ["account opens a link after peeking", { route: link, me: user, link: takesGuests }, { kind: "opening_link", secret: link.secret }],
  ["guest opens a link", { route: link, me: guest, link: unknown }, { kind: "opening_link", secret: link.secret }],
  ["account on a gone link", { route: link, me: user, link: gone }, { kind: "link_gone" }],
  ["guest on a link that needs an account", { route: link, me: guest, link: guestRefused }, { kind: "needs_account", secret: link.secret }],
  ["that guest chose to sign in", { route: link, me: guest, link: guestRefused, signInWanted: true }, { kind: "sign_in" }],
];

describe("decideScreen", () => {
  it.each(rows)("%s", (_name, input, expected) => {
    expect(decideScreen({ link: unknown, signInWanted: false, ...input })).toEqual(expected);
  });

  it("covers every kind of screen", () => {
    const kinds = new Set(rows.map((r) => r[2].kind));
    expect([...kinds].sort()).toEqual(
      ["accounts", "change_password", "guest_card", "home", "link_gone", "loading", "needs_account", "opening_link", "setup", "sign_in", "unknown", "workbook"],
    );
  });
});
