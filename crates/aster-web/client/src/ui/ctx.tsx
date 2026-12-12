// What every component can reach: the connection, the person's name, the
// language, toasts and navigation. Provided once by App.

import { createContext, useContext } from "react";
import type { WorkbookSummary } from "../protocol";
import type { Client } from "../net/client";
import type { FakeServer, FakeTransport } from "../net/fake";
import type { Lang, TFunction } from "../i18n";
import type { AppError } from "../store/session";

export type FakeControls = { server: FakeServer; transport: FakeTransport };

export type AppContextValue = {
  client: Client;
  name: string;
  setName(name: string): void;
  lang: Lang;
  setLang(lang: Lang): void;
  t: TFunction;
  toast(text: string, kind?: "info" | "error"): void;
  showError(e: AppError): void;
  navigate(path: string, replace?: boolean): void;
  upload(file: File): Promise<WorkbookSummary>;
  /** The URL that downloads a workbook (or one of its versions) as .xlsx. */
  downloadUrl(workbook: string, version?: string): string;
  /** The address of this server, for the command that connects an AI client. */
  origin: string;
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
