// The Markdown source: a plain textarea (the phone's and the input methods'
// own editing stays native) wired to the text session. What the person types
// is taken as the difference between the field and the text on screen; what
// others type is written into the field with the caret, the selection, the
// scroll position and the focus left as they were. Undo and redo are ours.
// Other people's carets are drawn on a copy of the text laid under the field.

import { forwardRef, useEffect, useImperativeHandle, useLayoutEffect, useRef, useState } from "react";
import { trackCarets, isFresh, nextFade, type SeenCaret } from "../md/carets";
import { keyAction, inputAction } from "../md/keys";
import { onEnter, onTab, runFormat, type FormatCommand } from "../md/format";
import type { TextSession } from "../store/textSession";
import type { TextStore } from "../store/textStore";
import { valueDiff } from "../text/diff";
import type { Selection } from "../text/ot";
import { useT } from "./ctx";
import { useSelector } from "./hooks";

export type SourceApi = {
  focus: () => void;
  /** Run a command of the formatting bar on the text and the selection as they are now. */
  format: (command: FormatCommand) => void;
};

type Props = {
  store: TextStore;
  session: TextSession;
  /** The field's scroll position changed (to keep the preview in step). */
  onScroll?: (el: HTMLTextAreaElement) => void;
  phone: boolean;
};

function selectionOf(el: HTMLTextAreaElement): Selection {
  const a = el.selectionStart;
  const b = el.selectionEnd;
  return el.selectionDirection === "backward" ? { anchor: b, head: a } : { anchor: a, head: b };
}

function select(el: HTMLTextAreaElement, s: Selection): void {
  const lo = Math.min(s.anchor, s.head);
  const hi = Math.max(s.anchor, s.head);
  el.setSelectionRange(lo, hi, s.head < s.anchor ? "backward" : "forward");
}

export const MarkdownSource = forwardRef<SourceApi, Props>(function MarkdownSource({ store, session, onScroll, phone }, ref) {
  const t = useT();
  const field = useRef<HTMLTextAreaElement>(null);
  const composing = useRef(false);
  const shown = useSelector(store, (s) => s.shown);
  const readOnly = useSelector(store, (s) => s.readOnly);
  // The version of the store the field was last written for: a change that is not the field's own is written to it.
  useLayoutEffect(() => {
    const el = field.current;
    if (!el || composing.current || el.value === shown) return;
    const top = el.scrollTop;
    const left = el.scrollLeft;
    el.value = shown;
    select(el, store.selection);
    el.scrollTop = top;
    el.scrollLeft = left;
  }, [shown, store]);

  /** Take what is in the field as the person's change. */
  const commit = (el: HTMLTextAreaElement) => {
    const diff = valueDiff(store.text, el.value);
    if (diff && !session.edit([diff], selectionOf(el), "field")) {
      // The gate refused (a version is on show, or the role dropped): the field goes back to what is true.
      el.value = store.shown;
      select(el, store.selection);
    } else if (!diff) session.setSelection(selectionOf(el), el.value);
  };

  const act = (a: "undo" | "redo") => {
    if (a === "undo") session.undo();
    else session.redo();
  };

  const format = (command: FormatCommand) => {
    const el = field.current;
    if (!el) return;
    const r = runFormat(command, store.text, selectionOf(el), [t("md.column", { n: 1 }), t("md.column", { n: 2 })]);
    session.edit(r.edits, r.selection, "command");
  };

  useImperativeHandle(ref, () => ({ focus: () => field.current?.focus({ preventScroll: true }), format }));

  return (
    <div className="md-source">
      <CaretLayer store={store} field={field} />
      <textarea
        ref={field}
        className="md-field"
        defaultValue={shown}
        readOnly={readOnly}
        aria-label={t("md.sourceLabel")}
        aria-readonly={readOnly}
        spellCheck={false}
        autoCapitalize="off"
        autoCorrect="off"
        onInput={(e) => {
          if (composing.current) return;
          commit(e.currentTarget);
        }}
        onCompositionStart={() => {
          composing.current = true;
          session.holdRemote(true);
        }}
        onCompositionEnd={(e) => {
          composing.current = false;
          // The composed text becomes one edit; then what waited from other people is applied.
          commit(e.currentTarget);
          session.holdRemote(false);
        }}
        onBeforeInput={(e) => {
          const a = inputAction((e.nativeEvent as InputEvent).inputType);
          if (a) {
            e.preventDefault();
            act(a);
          }
        }}
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing || e.keyCode === 229 || readOnly) return;
          const a = keyAction(e);
          if (a) {
            e.preventDefault();
            if (a === "undo" || a === "redo") act(a);
            else format(a);
            return;
          }
          const el = e.currentTarget;
          if (e.key === "Enter" && !e.shiftKey && !e.altKey && !e.ctrlKey && !e.metaKey) {
            const r = onEnter(store.text, selectionOf(el));
            if (r) {
              e.preventDefault();
              session.edit(r.edits, r.selection, "command");
            }
          } else if (e.key === "Tab" && !e.altKey && !e.ctrlKey && !e.metaKey) {
            const r = onTab(store.text, selectionOf(el), e.shiftKey);
            if (r) {
              e.preventDefault();
              session.edit(r.edits, r.selection, "command");
            }
          }
        }}
        onSelect={(e) => {
          if (!composing.current) session.setSelection(selectionOf(e.currentTarget), e.currentTarget.value);
        }}
        onScroll={(e) => onScroll?.(e.currentTarget)}
        enterKeyHint="enter"
        data-phone={phone || undefined}
      />
    </div>
  );
});

/** Other people's carets and selections, drawn on copies of the text that lie under the field and scroll with it. */
function CaretLayer({ store, field }: { store: TextStore; field: React.RefObject<HTMLTextAreaElement | null> }) {
  const carets = useSelector(store, (s) => s.otherCarets(), sameCarets);
  const text = useSelector(store, (s) => s.shown);
  const seen = useRef<Map<string, SeenCaret>>(new Map());
  const [now, setNow] = useState(() => Date.now());
  const [view, setView] = useState({ top: 0, width: 0 });

  // Stamp the carets that moved and wake up when the next one is to fade.
  const tracked = trackCarets(seen.current, carets.map((c) => ({ id: c.user.id, anchor: c.anchor, head: c.head })), now);
  seen.current = tracked;
  const fade = nextFade(tracked, now);
  useEffect(() => {
    if (fade === null) return;
    const id = setTimeout(() => setNow(Date.now()), fade + 20);
    return () => clearTimeout(id);
  }, [fade, carets]);
  // A caret that moved just now was stamped with the time of the render before it: show it from this moment on.
  useEffect(() => {
    setNow(Date.now());
  }, [carets]);

  useEffect(() => {
    const el = field.current;
    if (!el) return;
    const measure = () => setView({ top: el.scrollTop, width: el.clientWidth });
    measure();
    el.addEventListener("scroll", measure, { passive: true });
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => {
      el.removeEventListener("scroll", measure);
      ro.disconnect();
    };
  }, [field]);

  // The caret and the selection stay drawn while the person is there; only the name tag fades.
  const visible = carets;
  if (visible.length === 0) return null;
  return (
    <div className="md-mirror" aria-hidden="true">
      <div className="md-mirror-inner" style={{ transform: `translateY(${-view.top}px)`, width: view.width || undefined }}>
        {visible.map((c) => {
          const lo = Math.min(c.anchor, c.head, text.length);
          const hi = Math.min(Math.max(c.anchor, c.head), text.length);
          const seenCaret = tracked.get(c.user.id);
          const named = !seenCaret || isFresh(seenCaret, now);
          const mark = <span className="md-caret" style={{ ["--caret" as string]: c.user.color }}><span className={`md-caret-name${named ? "" : " faded"}`}>{c.user.name}</span></span>;
          return (
            <div key={c.user.id} className="md-mirror-layer">
              {text.slice(0, lo)}
              {c.head === lo && mark}
              {hi > lo && <span className="md-sel" style={{ ["--caret" as string]: c.user.color }}>{text.slice(lo, hi)}</span>}
              {c.head === hi && c.head !== lo && mark}
            </div>
          );
        })}
      </div>
    </div>
  );
}

function sameCarets(a: { user: { id: string }; anchor: number; head: number }[], b: typeof a): boolean {
  return a.length === b.length && a.every((c, i) => c.user.id === b[i]!.user.id && c.anchor === b[i]!.anchor && c.head === b[i]!.head);
}
