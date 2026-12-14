// The preview: the document's Markdown as React elements (md/render.tsx makes
// them; nothing here sets HTML). Pictures stay placeholders until asked for,
// one by one or all at once; a click on a task box changes the source.

import { forwardRef, useMemo } from "react";
import { renderMarkdown, toggleTaskEdit } from "../md/render";
import type { TextSession } from "../store/textSession";
import type { TextStore } from "../store/textStore";
import { useT } from "./ctx";
import { useSelector } from "./hooks";

type Props = {
  store: TextStore;
  session: TextSession;
  /** The document's switch: every remote picture may load. */
  allPictures: boolean;
  /** Pictures asked for one by one. */
  loaded: ReadonlySet<string>;
  loadPicture: (href: string) => void;
  onScroll?: (el: HTMLDivElement) => void;
};

export const MarkdownPreview = forwardRef<HTMLDivElement, Props>(function MarkdownPreview({ store, session, allPictures, loaded, loadPicture, onScroll }, ref) {
  const t = useT();
  const shown = useSelector(store, (s) => s.shown);
  const editable = useSelector(store, (s) => !s.readOnly);
  const words = useMemo(() => ({ loadPicture: t("md.loadPicture"), picture: t("md.picture"), task: t("md.task") }), [t]);
  const content = useMemo(
    () =>
      renderMarkdown(shown, {
        imageLoaded: (href) => allPictures || loaded.has(href),
        loadImage: loadPicture,
        toggleTask: editable
          ? (offset) => {
              const edit = toggleTaskEdit(store.text, offset);
              if (edit) session.edit([edit], undefined, "command");
            }
          : undefined,
        words,
      }),
    [shown, allPictures, loaded, loadPicture, editable, store, session, words],
  );
  return (
    <div ref={ref} className="md-preview" role="document" aria-label={t("md.previewLabel")} onScroll={(e) => onScroll?.(e.currentTarget)}>
      <article className="md-body">{content}</article>
    </div>
  );
});
