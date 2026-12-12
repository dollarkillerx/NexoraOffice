// A tiny router: two routes, the History API, and nothing else.

import { useEffect, useState } from "react";

export type Route = { page: "home" } | { page: "editor"; id: string } | { page: "unknown" };

export function parseRoute(pathname: string): Route {
  if (pathname === "/" || pathname === "") return { page: "home" };
  const m = /^\/w\/([A-Za-z0-9_-]+)\/?$/.exec(pathname);
  if (m) return { page: "editor", id: m[1]! };
  return { page: "unknown" };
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
