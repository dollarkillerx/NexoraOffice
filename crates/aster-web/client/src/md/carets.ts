// How long other people's carets stay drawn: they show when they have just
// moved and fade after a few seconds, so a still caret does not sit in the text.

export const CARET_SHOW_MS = 3000;

export type SeenCaret = { anchor: number; head: number; at: number };

/** Remember when each caret last moved: a caret not seen before, or at another place than last time, is stamped `now`. People who left are forgotten. */
export function trackCarets(
  seen: ReadonlyMap<string, SeenCaret>,
  carets: readonly { id: string; anchor: number; head: number }[],
  now: number,
): Map<string, SeenCaret> {
  const next = new Map<string, SeenCaret>();
  for (const c of carets) {
    const old = seen.get(c.id);
    next.set(c.id, old && old.anchor === c.anchor && old.head === c.head ? old : { anchor: c.anchor, head: c.head, at: now });
  }
  return next;
}

export const isFresh = (c: SeenCaret, now: number): boolean => now - c.at < CARET_SHOW_MS;

/** When the next caret to show will stop being shown, in ms from now; null when none is showing. */
export function nextFade(seen: ReadonlyMap<string, SeenCaret>, now: number): number | null {
  let soonest: number | null = null;
  for (const c of seen.values()) {
    if (!isFresh(c, now)) continue;
    const left = CARET_SHOW_MS - (now - c.at);
    if (soonest === null || left < soonest) soonest = left;
  }
  return soonest;
}
