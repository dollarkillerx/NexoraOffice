// Uploading an .xlsx: a plain HTTP POST with the file as the body.

import type { WorkbookSummary } from "../protocol";
import type { AppError } from "../store/session";

export class UploadError extends Error {
  constructor(readonly appError: AppError) {
    super(`upload failed: ${appError.kind}`);
    this.name = "UploadError";
  }
}

/** The title a file name suggests: the name without its .xlsx. */
export function titleFromFileName(fileName: string): string {
  return fileName.replace(/\.xlsx$/i, "").trim().slice(0, 200);
}

export async function uploadWorkbook(file: File, fetchFn: typeof fetch = (...a) => fetch(...a)): Promise<WorkbookSummary> {
  const headers: Record<string, string> = { "Content-Type": "application/octet-stream" };
  const title = titleFromFileName(file.name);
  if (title) headers["X-Aster-Title"] = encodeURIComponent(title);
  let res: Response;
  try {
    res = await fetchFn("/api/workbooks", { method: "POST", headers, body: file });
  } catch {
    throw new UploadError({ kind: "offline" });
  }
  if (res.ok) {
    const body = (await res.json()) as { workbook?: WorkbookSummary };
    if (!body.workbook) throw new UploadError({ kind: "unknown" });
    return body.workbook;
  }
  if (res.status === 413) throw new UploadError({ kind: "too_large" });
  // The server may answer with the same error shape as the rpc methods.
  try {
    const body = (await res.json()) as { error?: { data?: { code?: AppError["kind"] } } };
    const code = body.error?.data?.code;
    if (code) throw new UploadError({ kind: code });
  } catch (e) {
    if (e instanceof UploadError) throw e;
  }
  throw new UploadError({ kind: res.status === 400 || res.status === 415 || res.status === 422 ? "bad_file" : "unknown" });
}
