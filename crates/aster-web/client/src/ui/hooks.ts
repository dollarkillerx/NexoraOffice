// Small React hooks shared by the components.

import { useEffect, useRef, useState, useSyncExternalStore } from "react";


/** A store a component can follow: the sheet's DocStore and the text's TextStore both are. */
export type Subscribable = { subscribe: (l: () => void) => () => void; getVersion: () => number };

/**
 * Read a value derived from the store. The selector may build a new object
 * on every call; `equal` says when two results are the same, so a change in
 * something else does not re-render the component.
 */
export function useSelector<S extends Subscribable, T>(store: S, select: (s: S) => T, equal: (a: T, b: T) => boolean = Object.is): T {
  const last = useRef<{ value: T } | null>(null);
  const getSnapshot = (): T => {
    const next = select(store);
    if (last.current && equal(last.current.value, next)) return last.current.value;
    last.current = { value: next };
    return next;
  };
  return useSyncExternalStore(store.subscribe, getSnapshot, getSnapshot);
}

export function shallowEqual<T extends object>(a: T, b: T): boolean {
  const ka = Object.keys(a) as (keyof T)[];
  if (ka.length !== Object.keys(b).length) return false;
  return ka.every((k) => Object.is(a[k], b[k]));
}

export function useMedia(query: string): boolean {
  const subscribe = (cb: () => void) => {
    const m = window.matchMedia(query);
    m.addEventListener("change", cb);
    return () => m.removeEventListener("change", cb);
  };
  return useSyncExternalStore(
    subscribe,
    () => window.matchMedia(query).matches,
    () => false,
  );
}

export type LayoutMode = {
  /** Width below 700 px, or a touch screen narrower than 900 px: the phone layout. */
  phone: boolean;
  /** Between 700 and 900 px: the desktop layout with side panels laid over the grid. */
  overlay: boolean;
};

export function useLayoutMode(): LayoutMode {
  const narrow = useMedia("(max-width: 699px)");
  const touchSmall = useMedia("(pointer: coarse) and (max-width: 899px)");
  const mid = useMedia("(max-width: 899px)");
  const phone = narrow || touchSmall;
  return { phone, overlay: !phone && mid };
}

/** Re-render now and then, so "3 minutes ago" stays true. */
export function useTick(ms: number): number {
  const [n, setN] = useState(0);
  useEffect(() => {
    const id = setInterval(() => setN((x) => x + 1), ms);
    return () => clearInterval(id);
  }, [ms]);
  return n;
}

/**
 * Keep `--vv-h` and `--vv-top` on the root element equal to the visual
 * viewport, so a layout pinned to them sits above the on-screen keyboard.
 */
export function useVisualViewport(active: boolean): void {
  useEffect(() => {
    const vv = window.visualViewport;
    const root = document.documentElement;
    if (!active || !vv) return;
    const update = () => {
      root.style.setProperty("--vv-h", `${vv.height}px`);
      root.style.setProperty("--vv-top", `${vv.offsetTop}px`);
    };
    update();
    vv.addEventListener("resize", update);
    vv.addEventListener("scroll", update);
    return () => {
      vv.removeEventListener("resize", update);
      vv.removeEventListener("scroll", update);
      root.style.removeProperty("--vv-h");
      root.style.removeProperty("--vv-top");
    };
  }, [active]);
}

export function useEscape(onEscape: () => void, active = true): void {
  useEffect(() => {
    if (!active) return;
    const h = (e: KeyboardEvent) => {
      if (e.key === "Escape") onEscape();
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, [onEscape, active]);
}

/** Close a popover when a pointer goes down outside of it. */
export function useOutsideClose(ref: React.RefObject<HTMLElement | null>, onClose: () => void, active = true): void {
  useEffect(() => {
    if (!active) return;
    const h = (e: PointerEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) onClose();
    };
    document.addEventListener("pointerdown", h, true);
    return () => document.removeEventListener("pointerdown", h, true);
  }, [ref, onClose, active]);
}
