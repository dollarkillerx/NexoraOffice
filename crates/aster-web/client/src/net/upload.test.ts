import { describe, expect, it } from "vitest";
import { UploadError, uploadDoc } from "./upload";

const file = (name: string) => new File([new Uint8Array([1, 2, 3])], name);
const answer = (status: number, body: unknown) => (async () => new Response(JSON.stringify(body), { status })) as unknown as typeof fetch;

describe("uploadDoc", () => {
  it("names the doc after the file and sends the title percent-encoded", async () => {
    let seen: { url?: string; init?: RequestInit } = {};
    const f = (async (url: string, init: RequestInit) => {
      seen = { url, init };
      return new Response(JSON.stringify({ doc: { id: "wb_1", title: "x", seq: 0, updated_at: 1 } }), { status: 200 });
    }) as unknown as typeof fetch;
    const wb = await uploadDoc(file("销售.xlsx"), "sheet", f);
    expect(wb.id).toBe("wb_1");
    expect(seen.url).toBe("/api/docs");
    expect(seen.init?.method).toBe("POST");
    expect((seen.init?.headers as Record<string, string>)["X-Aster-Title"]).toBe(encodeURIComponent("销售"));
    expect((seen.init?.headers as Record<string, string>)["X-Aster-Kind"]).toBe("sheet");
  });

  it("says the kind of a Markdown file and names it without the extension", async () => {
    let headers: Record<string, string> = {};
    const f = (async (_url: string, init: RequestInit) => {
      headers = init.headers as Record<string, string>;
      return new Response(JSON.stringify({ doc: { id: "wb_2", kind: "markdown", title: "说明", seq: 0, updated_at: 1 } }), { status: 200 });
    }) as unknown as typeof fetch;
    const doc = await uploadDoc(file("说明.md"), "markdown", f);
    expect(doc.kind).toBe("markdown");
    expect(headers["X-Aster-Kind"]).toBe("markdown");
    expect(headers["X-Aster-Title"]).toBe(encodeURIComponent("说明"));
  });

  it("maps failures to the app's error kinds", async () => {
    await expect(uploadDoc(file("a.xlsx"), "sheet", answer(413, {}))).rejects.toMatchObject({ appError: { kind: "too_large" } });
    await expect(uploadDoc(file("a.xlsx"), "sheet", answer(400, { error: { data: { code: "bad_file" } } }))).rejects.toMatchObject({ appError: { kind: "bad_file" } });
    await expect(uploadDoc(file("a.xlsx"), "sheet", answer(415, {}))).rejects.toMatchObject({ appError: { kind: "bad_file" } });
    await expect(uploadDoc(file("a.xlsx"), "sheet", answer(500, {}))).rejects.toBeInstanceOf(UploadError);
    const down = (async () => { throw new TypeError("network"); }) as unknown as typeof fetch;
    await expect(uploadDoc(file("a.xlsx"), "sheet", down)).rejects.toMatchObject({ appError: { kind: "offline" } });
  });
});
