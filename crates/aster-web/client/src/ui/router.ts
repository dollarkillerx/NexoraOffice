// A tiny router: the few routes of the client, the History API, and nothing else.

import { useEffect, useState } from "react";

export type Route =
  | { page: "home" }
  /** `/d/{id}`; `/w/{id}` is its older address. The kind of document is not in the address. */
  | { page: "doc"; id: string }
  /** `/s/{secret}`: a share link. */
  | { page: "share"; secret: string }
  | { page: "accounts" }
  | { page: "unknown" };

export function parseRoute(pathname: string): Route {
  if (pathname === "/" || pathname === "") return { page: "home" };
  if (/^\/accounts\/?$/.test(pathname)) return { page: "accounts" };
  const m = /^\/[dw]\/([A-Za-z0-9_-]+)\/?$/.exec(pathname);
  if (m) return { page: "doc", id: m[1]! };

  const s = /^\/s\/([A-Za-z0-9_-]+)\/?$/.exec(pathname);
  if (s) return { page: "share", secret: s[1]! };
  return { page: "unknown" };
}

/** The address of a document's page. */
export function docPath(id: string): string {
  return `/d/${id}`;
}

/** The link a person copies to share a doc: the server's own address and the link's secret. */
export function shareLinkUrl(origin: string, secret: string): string {
  return `${origin}/s/${secret}`;
}

/** What links for other people start with: the address the server says it is reached at, else the page's own origin. */
export function linkOrigin(publicUrl: string | undefined, pageOrigin: string): string {
  return publicUrl ? publicUrl.replace(/\/+$/, "") : pageOrigin;
}

export function navigate(path: string, replace = false): void {
  // Keep the query (?fake=1 must survive moving between pages).
  const url = path + window.location.search;
  if (replace) window.history.replaceState(null, "", url);
  else window.history.pushState(null, "", url);
  window.dispatchEvent(new PopStateEvent("popstate"));
}

export function useRoute(): Route {
  const [route, setRoute] = useState<Route>(() => parseRoute(window.location.pathname));
  useEffect(() => {
    const h = () => setRoute(parseRoute(window.location.pathname));
    window.addEventListener("popstate", h);
    return () => window.removeEventListener("popstate", h);
  }, []);
  return route;
}
