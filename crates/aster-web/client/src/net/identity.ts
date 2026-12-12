// Who this browser is: a random client id and a display name, kept in
// localStorage. The server has no accounts; this is the whole identity.

import { newClientId } from "./ids";

const KEY = "aster.identity";

export type StoredIdentity = { clientId: string; name: string };

export function loadIdentity(storage: Pick<Storage, "getItem">): StoredIdentity | null {
  try {
    const raw = storage.getItem(KEY);
    if (!raw) return null;
    const v = JSON.parse(raw) as Partial<StoredIdentity>;
    if (typeof v.clientId === "string" && /^[A-Za-z0-9_-]{16,64}$/.test(v.clientId) && typeof v.name === "string" && v.name.trim()) {
      return { clientId: v.clientId, name: v.name.trim().slice(0, 40) };
    }
  } catch {
    /* a damaged value is the same as none */
  }
  return null;
}

export function saveIdentity(storage: Pick<Storage, "setItem">, id: StoredIdentity): void {
  try {
    storage.setItem(KEY, JSON.stringify(id));
  } catch {
    /* private mode: the name lasts for this visit only */
  }
}

/** The client id is made once and kept; a new name keeps it. */
export function withName(existing: StoredIdentity | null, name: string): StoredIdentity {
  return { clientId: existing?.clientId ?? newClientId(), name: name.trim().slice(0, 40) };
}
