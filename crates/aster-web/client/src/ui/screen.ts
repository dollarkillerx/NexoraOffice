// Which screen the client shows. One pure function decides it from the route,
// who the server says the caller is (`auth.me`) and what is known about a
// share link (`share.peek`, or the answer of opening it), so the whole table
// of cases can be tested without a browser. Step 0 of section 6 of
// protocol.md is this function plus the calls that feed it.

import type { Account, Guest } from "../protocol";
import type { Route } from "./router";

/** The answer of `auth.me`, minus the server version. */
export type Me = { account: Account | null; guest: Guest | null; setup: { code_needed: boolean } | null;
  /** The server's `public_url`, when it has one (see `linkOrigin`). */
  publicUrl?: string;
};

/** What is known about the share link in the address, if there is one. */
export type LinkInfo =
  | { state: "unknown" }
  | { state: "peeked"; guests: boolean; title: string | null }
  /** `share.peek` or `share.open` said there is no such link. */
  | { state: "gone" }
  /** `share.open` said the link does not take guests, and the caller is one. */
  | { state: "needs_account" };

export type Screen =
  | { kind: "loading" }
  | { kind: "setup"; codeNeeded: boolean }
  | { kind: "sign_in" }
  | { kind: "change_password" }
  | { kind: "guest_card"; secret: string; title: string }
  | { kind: "needs_account"; secret: string }
  | { kind: "link_gone" }
  /** Signed in on a link: `share.open` runs, then the workbook opens. */
  | { kind: "opening_link"; secret: string }
  | { kind: "home" }
  | { kind: "workbook"; id: string }
  | { kind: "accounts" }
  | { kind: "unknown" };

export type ScreenInput = {
  route: Route;
  /** Null until `auth.me` has answered. */
  me: Me | null;
  link: LinkInfo;
  /** The person asked to sign in instead (from the guest card, or from "this link needs an account"). */
  signInWanted: boolean;
};

export function decideScreen({ route, me, link, signInWanted }: ScreenInput): Screen {
  if (!me) return { kind: "loading" };
  if (me.setup) return { kind: "setup", codeNeeded: me.setup.code_needed };
  if (me.account?.must_change_password) return { kind: "change_password" };

  const signedIn = me.account !== null || me.guest !== null;
  if (route.page === "share") {
    if (signedIn) {
      if (link.state === "gone") return { kind: "link_gone" };
      if (link.state === "needs_account") return signInWanted ? { kind: "sign_in" } : { kind: "needs_account", secret: route.secret };
      return { kind: "opening_link", secret: route.secret };
    }
    if (signInWanted) return { kind: "sign_in" };
    if (link.state === "gone") return { kind: "link_gone" };
    if (link.state !== "peeked") return { kind: "loading" };
    return link.guests ? { kind: "guest_card", secret: route.secret, title: link.title ?? "" } : { kind: "needs_account", secret: route.secret };
  }

  if (!signedIn) return { kind: "sign_in" };
  switch (route.page) {
    case "home": return { kind: "home" };
    case "editor": return { kind: "workbook", id: route.id };
    // A guest, or an account that is not an administrator, has no accounts page: it is as if the address were wrong.
    case "accounts": return me.account?.admin ? { kind: "accounts" } : { kind: "unknown" };
    default: return { kind: "unknown" };
  }
}
