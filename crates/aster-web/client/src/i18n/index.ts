// The dictionary: every string the interface shows lives in one file per
// language. `en.ts` is the reference; every other language is typed as
// `Dict`, so a missing key is a compile error. To add a language: copy
// `en.ts` to `<code>.ts`, translate the values, and add one line to
// LANGUAGES below.

import { en, type Dict } from "./en";
import { zhHans } from "./zh-Hans";

export type { Dict };
export type Key = keyof Dict;
export type Vars = Record<string, string | number>;
export type TFunction = (key: Key, vars?: Vars) => string;

export const LANGUAGES = {
  en: { label: "English", dict: en, locale: "en" },
  "zh-Hans": { label: "简体中文", dict: zhHans, locale: "zh-Hans" },
} as const satisfies Record<string, { label: string; dict: Dict; locale: string }>;

export type Lang = keyof typeof LANGUAGES;

export const LANG_STORAGE_KEY = "aster.lang";

/** The language to use: the one the person chose, else the first browser language we have, else English. */
export function detectLang(preferred: readonly string[], saved: string | null): Lang {
  if (saved && saved in LANGUAGES) return saved as Lang;
  for (const p of preferred) {
    const lower = p.toLowerCase();
    for (const code of Object.keys(LANGUAGES) as Lang[]) {
      const c = code.toLowerCase();
      if (lower === c || lower.startsWith(`${c.split("-")[0]}-`) || lower === c.split("-")[0]) return code;
    }
  }
  return "en";
}

export function translate(dict: Dict, key: Key, vars?: Vars): string {
  const template = dict[key];
  if (!vars) return template;
  return template.replace(/\{(\w+)\}/g, (m, name: string) => (name in vars ? String(vars[name]) : m));
}

export function makeT(lang: Lang): TFunction {
  const dict = LANGUAGES[lang].dict;
  return (key, vars) => translate(dict, key, vars);
}

/**
 * "just now", "1 minute ago", "3 hours ago", "yesterday", in the language's own
 * words. Minutes and hours are always numbers ("1 minute ago", never "in 0
 * minutes"); days may be words ("yesterday"). Times a little in the future
 * (clocks differ) count as now.
 */
export function timeAgo(ms: number, now: number, lang: Lang): string {
  const diff = Math.round((ms - now) / 1000);
  const abs = Math.abs(diff);
  if (diff > -45) return LANGUAGES[lang].dict["time.now"];
  const locale = LANGUAGES[lang].locale;
  if (abs < 3600) return new Intl.RelativeTimeFormat(locale, { numeric: "always" }).format(Math.round(diff / 60), "minute");
  if (abs < 86400) return new Intl.RelativeTimeFormat(locale, { numeric: "always" }).format(Math.round(diff / 3600), "hour");
  if (abs < 86400 * 30) return new Intl.RelativeTimeFormat(locale, { numeric: "auto" }).format(Math.round(diff / 86400), "day");
  return new Intl.DateTimeFormat(locale, { dateStyle: "medium" }).format(ms);
}

export function dateTime(ms: number, lang: Lang): string {
  return new Intl.DateTimeFormat(LANGUAGES[lang].locale, { dateStyle: "medium", timeStyle: "short" }).format(ms);
}

export function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}
