// What every component can reach: the connection, who the person is, the
// language, toasts and navigation. Provided once by App, once someone is
// signed in.

import { createContext, useContext } from "react";
import type { Account, DocKind, DocSummary, Guest } from "../protocol";
import type { Client } from "../net/client";
import type { FakeServer, FakeTransport } from "../net/fake";
import type { RpcCall } from "../net/rpc";
import type { Lang, TFunction } from "../i18n";
import type { FakeWorld } from "../dev/fakeApp";
import type { AppError } from "../store/shell";

export type FakeControls = { server: FakeServer; transport: FakeTransport; world: FakeWorld };

export type AppContextValue = {
  client: Client;
  /** Calls over HTTP (`/rpc`): accounts, and the sign-in methods. */
  rpc: RpcCall;
  /** Who is signed in: an account or a guest, never both, never neither here. */
  account: Account | null;
  guest: Guest | null;
  /** The name others see: an account's display name or a guest's name. */
  name: string;
  isAdmin: boolean;
  /** Change the display name (an account) or the guest name, and tell the open doc. */
  changeName(name: string): Promise<void>;
  /** Ask the server for the account again (after a password change). */
  reloadMe(): Promise<void>;
  /** End the session on the server and go back to the sign-in page. */
  signOut(): Promise<void>;
  lang: Lang;
  setLang(lang: Lang): void;
  t: TFunction;
  toast(text: string, kind?: "info" | "error"): void;
  showError(e: AppError): void;
  navigate(path: string, replace?: boolean): void;
  upload(file: File, kind: DocKind): Promise<DocSummary>;
  /** The URL that downloads a doc as a file of its kind (or one of its versions; or a Markdown document as one HTML page). */
  downloadUrl(doc: string, options?: { version?: string; format?: "html" }): string;
  /** Where a picture of a Word document is fetched from (of a saved version, when `version` is given). */
  mediaUrl(doc: string, media: string, version?: string): string;
  /** The address of this server, for the command that connects an AI client and for share links. */
  origin: string;
  /** The address share links start with: the server's public address when it has one, else `origin`. */
  shareOrigin: string;
  fake: FakeControls | null;
};

export const AppContext = createContext<AppContextValue | null>(null);

export function useApp(): AppContextValue {
  const v = useContext(AppContext);
  if (!v) throw new Error("outside of the app");
  return v;
}

export function useT(): TFunction {
  return useApp().t;
}
