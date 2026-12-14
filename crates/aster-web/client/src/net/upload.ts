// Uploading a file (.xlsx or .md): a plain HTTP POST with the file as the body.

import type { DocKind, DocSummary } from "../protocol";
import { titleFromFileName } from "../doc/kinds";
import type { AppError } from "../store/shell";

export class UploadError extends Error {
  constructor(readonly appError: AppError) {
    super(`upload failed: ${appError.kind}`);
    this.name = "UploadError";
  }
}

export async function uploadDoc(file: File, kind: DocKind, fetchFn: typeof fetch = (...a) => fetch(...a)): Promise<DocSummary> {
  const headers: Record<string, string> = { "Content-Type": "application/octet-stream", "X-Aster-Kind": kind };
  const title = titleFromFileName(file.name);
  if (title) headers["X-Aster-Title"] = encodeURIComponent(title);
  let res: Response;
  try {
    res = await fetchFn("/api/docs", { method: "POST", headers, body: file });
  } catch {
    throw new UploadError({ kind: "offline" });
  }
  if (res.ok) {
    const body = (await res.json()) as { doc?: DocSummary };
    if (!body.doc) throw new UploadError({ kind: "unknown" });
    return body.doc;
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
