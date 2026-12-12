import { describe, expect, it } from "vitest";
import { LANGUAGES, detectLang, timeAgo, translate } from "./index";
import { en } from "./en";
import type { Key } from "./index";
import {
  AUTH_FAILED_REASONS, FORBIDDEN_REASONS, INVALID_OP_REASONS, NOT_FOUND_REASONS, type ErrorCode,
} from "../protocol";

// Every source file of the client as text, to find the keys it asks for.
const sources = import.meta.glob("../**/*.{ts,tsx}", { query: "?raw", import: "default", eager: true }) as Record<string, string>;

describe("dictionary", () => {
  it("has the same keys in every language and no empty text", () => {
    const keys = Object.keys(en).sort();
    for (const [code, lang] of Object.entries(LANGUAGES)) {
      expect(Object.keys(lang.dict).sort(), code).toEqual(keys);
      for (const k of keys) expect((lang.dict as Record<string, string>)[k], `${code}:${k}`).not.toBe("");
    }
  });

  it("uses the same placeholders in every language", () => {
    const slots = (s: string) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();
    for (const [code, lang] of Object.entries(LANGUAGES)) {
      for (const k of Object.keys(en) as Key[]) {
        expect(slots(lang.dict[k]), `${code}:${k}`).toEqual(slots(en[k]));
      }
    }
  });

  it("has a sentence for every error code and every reason the protocol can answer", () => {
    const codes: (ErrorCode | "offline" | "unknown")[] = [
      "not_found", "not_joined", "forbidden", "conflict", "invalid_op", "too_large", "unauthorized", "bad_file", "auth_failed",
      "offline", "unknown",
    ];
    for (const c of codes) expect(en, c).toHaveProperty(`err.${c}`);
    for (const r of [...INVALID_OP_REASONS, ...FORBIDDEN_REASONS, ...AUTH_FAILED_REASONS, ...NOT_FOUND_REASONS]) {
      expect(en, r).toHaveProperty(`err.reason.${r}`);
    }
  });

  it("says the wait after too many sign-in attempts in minutes", () => {
    expect(translate(en, "err.reason.too_many_attempts", { minutes: 7 })).toContain("7 minutes");
    expect(translate(LANGUAGES["zh-Hans"].dict, "err.reason.too_many_attempts", { minutes: 7 })).toContain("7 分钟");
  });

  it("uses only keys that exist: every t(\"...\") in the sources", () => {
    const used = new Set<string>();
    for (const [file, text] of Object.entries(sources)) {
      if (/\.test\.tsx?$/.test(file)) continue;
      for (const m of text.matchAll(/\bt\("([a-zA-Z0-9_.]+)"/g)) used.add(m[1]!);
    }
    expect(used.size).toBeGreaterThan(100);
    for (const k of used) expect(en, k).toHaveProperty(k);
  });
});

describe("translate and detectLang", () => {
  it("fills placeholders and leaves unknown ones", () => {
    expect(translate(en, "top.people", { n: 3 })).toBe("3 people here");
    expect(translate(en, "top.people")).toBe("{n} people here");
  });

  it("picks the saved language, else the first browser language we have, else English", () => {
    expect(detectLang(["fr-FR", "zh-CN"], null)).toBe("zh-Hans");
    expect(detectLang(["zh-Hans-CN"], null)).toBe("zh-Hans");
    expect(detectLang(["en-GB"], null)).toBe("en");
    expect(detectLang(["fr"], null)).toBe("en");
    expect(detectLang(["zh-CN"], "en")).toBe("en");
    expect(detectLang(["fr"], "nonsense")).toBe("en");
  });

  it("says how long ago in the language's own words", () => {
    const now = 1_800_000_000_000;
    const ago = (sec: number, lang: "en" | "zh-Hans") => timeAgo(now - sec * 1000, now, lang);
    expect(ago(5, "en")).toBe("just now");
    expect(ago(5, "zh-Hans")).toBe("刚刚");
    expect(ago(-30, "zh-Hans")).toBe("刚刚"); // a clock a little ahead
    expect(ago(60, "en")).toBe("1 minute ago");
    expect(ago(180, "en")).toBe("3 minutes ago");
    expect(ago(180, "zh-Hans")).toBe("3分钟前");
    expect(ago(60, "zh-Hans")).toBe("1分钟前");
    expect(ago(7200, "en")).toBe("2 hours ago");
    expect(ago(7200, "zh-Hans")).toBe("2小时前");
    expect(ago(86400, "en")).toBe("yesterday");
    expect(ago(86400, "zh-Hans")).toBe("昨天");
    expect(ago(3 * 86400, "en")).toBe("3 days ago");
  });
});
