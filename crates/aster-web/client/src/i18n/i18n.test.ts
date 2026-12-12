import { describe, expect, it } from "vitest";
import { LANGUAGES, detectLang, timeAgo, translate } from "./index";
import { en } from "./en";
import type { Key } from "./index";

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

  it("has a sentence for every error the protocol can answer", () => {
    const codes = ["not_found", "not_joined", "forbidden", "conflict", "invalid_op", "too_large", "unauthorized", "bad_file", "offline", "unknown"];
    const reasons = ["bad_sheet_name", "name_taken", "last_sheet", "out_of_range", "too_many_cells", "formula_reaches_outside", "nothing_to_undo", "nothing_to_redo", "bad_style", "bad_name"];
    for (const c of codes) expect(en, c).toHaveProperty(`err.${c}`);
    for (const r of reasons) expect(en, r).toHaveProperty(`err.reason.${r}`);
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
    expect(timeAgo(now - 3 * 60_000, now, "en")).toBe("3 minutes ago");
    expect(timeAgo(now - 3 * 60_000, now, "zh-Hans")).toBe("3分钟前");
    expect(timeAgo(now - 5_000, now, "en")).toBe("now");
  });
});
