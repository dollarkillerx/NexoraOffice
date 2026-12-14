// The kinds of document the client knows: which file extensions belong to
// which kind, how a file name becomes a title, and whether the client can
// open a document of a kind the server listed. A third kind (Word,
// PowerPoint) is one more line in each table here, one more mark on the list
// page and one more editor in `ui/DocPage.tsx`.

import type { DocKind, DocSummary } from "../protocol";
import { DOC_KINDS } from "../protocol";

/** Extensions by kind, lower case, with the dot. The first one is what a new file of that kind is called. */
export const EXTENSIONS: Record<DocKind, readonly string[]> = {
  sheet: [".xlsx"],
  markdown: [".md", ".markdown"],
  writer: [".docx"],
  slides: [".pptx"],
};

/** The value of the `accept` attribute of the upload input. */
export const ACCEPT = Object.values(EXTENSIONS).flat().join(",");

export function isKnownKind(kind: string): kind is DocKind {
  return (DOC_KINDS as readonly string[]).includes(kind);
}

/** The kind a file name says it is, or null when it is none the client can upload. */
export function kindOfFileName(name: string): DocKind | null {
  const lower = name.toLowerCase();
  for (const kind of DOC_KINDS) {
    if (EXTENSIONS[kind].some((ext) => lower.endsWith(ext))) return kind;
  }
  return null;
}

/** The title a file name suggests: the name without its extension. */
export function titleFromFileName(name: string): string {
  const lower = name.toLowerCase();
  for (const ext of Object.values(EXTENSIONS).flat()) {
    if (lower.endsWith(ext)) return name.slice(0, name.length - ext.length).trim().slice(0, 200);
  }
  return name.trim().slice(0, 200);
}

/** A listed document the client can open: it is of a kind it knows. The rest are shown, but not offered. */
export function isOpenable(doc: Pick<DocSummary, "kind">): boolean {
  return isKnownKind(doc.kind);
}
