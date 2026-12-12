import { describe, expect, it } from "vitest";
import { UploadError, titleFromFileName, uploadWorkbook } from "./upload";

const file = (name: string) => new File([new Uint8Array([1, 2, 3])], name);
const answer = (status: number, body: unknown) => (async () => new Response(JSON.stringify(body), { status })) as unknown as typeof fetch;

describe("uploadWorkbook", () => {
  it("names the workbook after the file and sends the title percent-encoded", async () => {
    expect(titleFromFileName("销售 统计.XLSX")).toBe("销售 统计");
    let seen: { url?: string; init?: RequestInit } = {};
    const f = (async (url: string, init: RequestInit) => {
      seen = { url, init };
      return new Response(JSON.stringify({ workbook: { id: "wb_1", title: "x", seq: 0, updated_at: 1 } }), { status: 200 });
    }) as unknown as typeof fetch;
    const wb = await uploadWorkbook(file("销售.xlsx"), f);
    expect(wb.id).toBe("wb_1");
    expect(seen.url).toBe("/api/workbooks");
    expect(seen.init?.method).toBe("POST");
    expect((seen.init?.headers as Record<string, string>)["X-Aster-Title"]).toBe(encodeURIComponent("销售"));
  });

  it("maps failures to the app's error kinds", async () => {
    await expect(uploadWorkbook(file("a.xlsx"), answer(413, {}))).rejects.toMatchObject({ appError: { kind: "too_large" } });
    await expect(uploadWorkbook(file("a.xlsx"), answer(400, { error: { data: { code: "bad_file" } } }))).rejects.toMatchObject({ appError: { kind: "bad_file" } });
    await expect(uploadWorkbook(file("a.xlsx"), answer(415, {}))).rejects.toMatchObject({ appError: { kind: "bad_file" } });
    await expect(uploadWorkbook(file("a.xlsx"), answer(500, {}))).rejects.toBeInstanceOf(UploadError);
    const down = (async () => { throw new TypeError("network"); }) as unknown as typeof fetch;
    await expect(uploadWorkbook(file("a.xlsx"), down)).rejects.toMatchObject({ appError: { kind: "offline" } });
  });
});
