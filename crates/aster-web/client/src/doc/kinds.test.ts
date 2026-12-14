import { describe, expect, it } from "vitest";
import { ACCEPT, isOpenable, kindOfFileName, titleFromFileName } from "./kinds";

describe("kinds of file", () => {
  it("tells the kind by the extension, in any case", () => {
    expect(kindOfFileName("销售.xlsx")).toBe("sheet");
    expect(kindOfFileName("Report.DOCX")).toBe("writer");
    expect(kindOfFileName("Report.XLSX")).toBe("sheet");
    expect(kindOfFileName("Deck.PPTX")).toBe("slides");
    expect(kindOfFileName("notes.md")).toBe("markdown");
    expect(kindOfFileName("README.markdown")).toBe("markdown");
    expect(kindOfFileName("a.MD")).toBe("markdown");
  });

  it("refuses everything else", () => {
    for (const n of ["a.doc", "a.ppt", "a.xls", "a.txt", "a", "md", "a.md.exe", "xlsx", ""]) expect(kindOfFileName(n), n).toBeNull();
  });

  it("makes a title from the name without the extension", () => {
    expect(titleFromFileName("销售 统计.XLSX")).toBe("销售 统计");
    expect(titleFromFileName("notes.md")).toBe("notes");
    expect(titleFromFileName("a.b.markdown")).toBe("a.b");
    expect(titleFromFileName("  plain  ")).toBe("plain");
  });

  it("offers the known extensions to the file chooser", () => {
    expect(ACCEPT.split(",")).toEqual([".xlsx", ".md", ".markdown", ".docx", ".pptx"]);
  });

  it("lists a document of an unknown kind but does not offer to open it", () => {
    expect(isOpenable({ kind: "sheet" })).toBe(true);
    expect(isOpenable({ kind: "markdown" })).toBe(true);
    expect(isOpenable({ kind: "word" })).toBe(false);
    expect(isOpenable({ kind: "" })).toBe(false);
  });
});
