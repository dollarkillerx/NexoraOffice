// Turning what a text field did into an edit: compare the value before and
// after, keep the common start and end, and describe what is left in the
// middle as one edit. The common parts never cut a surrogate pair in two, so
// the edit is always valid for the protocol.

import type { Edit } from "./ot";

const isHigh = (u: number) => u >= 0xd800 && u <= 0xdbff;
const isLow = (u: number) => u >= 0xdc00 && u <= 0xdfff;

/** The one edit that turns `before` into `after`, or null when they are the same. */
export function valueDiff(before: string, after: string): Edit | null {
  if (before === after) return null;
  const limit = Math.min(before.length, after.length);
  let start = 0;
  while (start < limit && before.charCodeAt(start) === after.charCodeAt(start)) start++;
  // The first different unit may be the second half of a pair whose first half is shared: take the pair along.
  if (start > 0 && isHigh(before.charCodeAt(start - 1))) start--;
  let end = 0;
  while (end < limit - start && before.charCodeAt(before.length - 1 - end) === after.charCodeAt(after.length - 1 - end)) end++;
  // The kept tail must not begin with the second half of a pair.
  if (end > 0 && isLow(before.charCodeAt(before.length - end))) end--;
  return { at: start, del: before.length - start - end, ins: after.slice(start, after.length - end) };
}
