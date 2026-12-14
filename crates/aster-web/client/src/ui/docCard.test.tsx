import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { makeT } from "../i18n";
import type { DocSummary } from "../protocol";
import { DocCard } from "./Home";

const doc = (kind: string, extra: Partial<DocSummary> = {}): DocSummary => ({
  id: "d1", title: "Plan", kind, role: "owner", owner: "lin", updated_at: 0, ...extra,
} as DocSummary);

const render = (d: DocSummary, lang: "en" | "zh-Hans" = "en") =>
  renderToStaticMarkup(<DocCard doc={d} now={60_000} lang={lang} t={makeT(lang)} search="" onOpen={() => {}} />);

describe("a document on the list", () => {
  it("links a spreadsheet and a Markdown document to the page of the document, with the name of the kind", () => {
    const sheet = render(doc("sheet"));
    expect(sheet).toContain('href="/d/d1"');
    expect(sheet).toContain("Spreadsheet");
    const md = render(doc("markdown"));
    expect(md).toContain('href="/d/d1"');
    expect(md).toContain("Markdown");
  });

  it("lists a document of an unknown kind but does not offer it for opening", () => {
    const out = render(doc("whiteboard"));
    expect(out).toContain("Plan");
    expect(out).not.toContain("<a");
    expect(out).not.toContain("href");
    expect(out).toContain('aria-disabled="true"');
    expect(out).toContain("cannot be opened here");
  });

  it("says the kind in Chinese too", () => {
    expect(render(doc("sheet"), "zh-Hans")).toContain("表格");
    expect(render(doc("future"), "zh-Hans")).toContain("这里无法打开");
  });

  it("keeps the query of the page on the link, and shows a shared document's role", () => {
    const out = renderToStaticMarkup(<DocCard doc={doc("markdown", { role: "view", owner: "mika" })} now={60_000} lang="en" t={makeT("en")} search="?fake=1" onOpen={() => {}} />);
    expect(out).toContain('href="/d/d1?fake=1"');
    expect(out).toContain("by mika");
  });
});
