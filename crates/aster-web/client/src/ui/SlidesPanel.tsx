// The slides panel: thumbnails of every slide (the same drawing, scaled, drawn
// only once they come into view), a column on a wide screen and a strip on a
// phone. A slide is selected by a press; the "more" menu of a slide holds
// duplicate, hide, move up and down (the touch way to reorder) and delete;
// with a mouse a slide can also be dragged to its new place. Under the stage
// the speaker notes are typed.

import { memo, useEffect, useRef, useState } from "react";
import type { SlideId, SlideView } from "../protocol";
import type { SlidesCommands } from "../slides/commands";
import { slideList } from "../slides/model";
import type { SlidesStore } from "../store/slidesStore";
import { type MediaUrl, SlideCanvas } from "./SlideDraw";
import { IconButton, MenuList, Popover } from "./common";
import { useT } from "./ctx";
import { useSelector } from "./hooks";
import { IconMore, IconPlus } from "./icons";

const THUMB_W = 176;

/** One slide, small. Drawn when it first comes into view, and again only when the slide's object changes. */
export const Thumb = memo(function Thumb({ slide, width, height, media, w }: { slide: SlideView; width: number; height: number; media: MediaUrl; w: number }) {
  const [seen, setSeen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = box.current;
    if (!el || seen) return;
    if (typeof IntersectionObserver === "undefined") {
      setSeen(true);
      return;
    }
    const io = new IntersectionObserver((entries) => {
      if (entries.some((e) => e.isIntersecting)) {
        setSeen(true);
        io.disconnect();
      }
    }, { rootMargin: "120px" });
    io.observe(el);
    return () => io.disconnect();
  }, [seen]);
  const k = w / width;
  return (
    <div ref={box} className="thumb" style={{ width: w, height: height * k }} aria-hidden="true">
      {seen && (
        <div className="thumb-in" style={{ width, height, transform: `scale(${k})` }}>
          <SlideCanvas slide={slide} width={width} height={height} media={media} />
        </div>
      )}
    </div>
  );
});

type Props = { store: SlidesStore; commands: SlidesCommands; media: MediaUrl; phone: boolean; onPick?: () => void };

export function SlidesPanel({ store, commands, media, phone, onPick }: Props) {
  const t = useT();
  const slides = useSelector(store, (s) => slideList(s.shown), (a, b) => a.length === b.length && a.every((x, i) => x === b[i]));
  const info = useSelector(store, (s) => s.shownInfo);
  const current = useSelector(store, (s) => s.currentSlide);
  const readOnly = useSelector(store, (s) => s.readOnly);
  const others = useSelector(store, (s) => s.others(), (a, b) => JSON.stringify(a) === JSON.stringify(b));
  const [menu, setMenu] = useState<{ slide: SlideId; anchor: DOMRect } | null>(null);
  const [layouts, setLayouts] = useState<DOMRect | null>(null);
  const [drag, setDrag] = useState<{ id: SlideId; after: SlideId | null } | null>(null);
  const addRef = useRef<HTMLButtonElement>(null);
  const activeRef = useRef<HTMLLIElement>(null);
  const below = (r: DOMRect) => (!phone && r.bottom < window.innerHeight - 280 ? "below" : "above") as "below" | "above";
  const size = info?.size ?? { width: 1280, height: 720 };
  const w = phone ? 132 : THUMB_W;

  useEffect(() => {
    activeRef.current?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  }, [current]);

  const order = slides.map((s) => s.id);
  const menuSlide = menu ? slides.find((s) => s.id === menu.slide) : undefined;
  const menuIndex = menu ? order.indexOf(menu.slide) : -1;

  return (
    <aside className={`s-panel${phone ? " phone" : ""}`} aria-label={t("s.slides")}>
      {!readOnly && (
        <div className="s-panel-head">
          <IconButton label={t("s.addSlide")} buttonRef={addRef} expanded={layouts !== null} onClick={() => setLayouts(layouts ? null : addRef.current!.getBoundingClientRect())} className={phone ? "big" : ""}>
            <IconPlus />
          </IconButton>
          {!phone && <span className="s-panel-title">{t("s.slides")}</span>}
        </div>
      )}
      {layouts && (
        <Popover anchor={layouts} placement={below(layouts)} onClose={() => setLayouts(null)}>
          <MenuList
            onClose={() => setLayouts(null)}
            items={[
              { label: t("s.layoutSame"), onSelect: () => commands.addSlide() },
              ...(info?.layouts ?? []).map((l) => ({ label: l.name, onSelect: () => commands.addSlide(l.id) })),
            ]}
          />
        </Popover>
      )}
      <ol className="s-list">
        {slides.map((s, i) => {
          const isCurrent = s.id === current;
          const here = others.filter((o) => o.slide === s.id);
          const dropAfter = drag && drag.after === s.id;
          const dropBefore = drag && i === 0 && drag.after === null;
          return (
            <li
              key={s.id}
              ref={isCurrent ? activeRef : undefined}
              className={`s-item${isCurrent ? " current" : ""}${s.hidden ? " hidden" : ""}${dropBefore ? " drop-before" : ""}${dropAfter ? " drop-after" : ""}`}
              draggable={!readOnly && !phone}
              onDragStart={(e) => {
                e.dataTransfer.effectAllowed = "move";
                e.dataTransfer.setData("text/plain", String(s.id));
                setDrag({ id: s.id, after: s.id });
              }}
              onDragOver={(e) => {
                if (!drag) return;
                e.preventDefault();
                const r = e.currentTarget.getBoundingClientRect();
                const upper = phone ? e.clientX < r.left + r.width / 2 : e.clientY < r.top + r.height / 2;
                const after = upper ? (order[i - 1] ?? null) : s.id;
                if (after !== drag.after) setDrag({ id: drag.id, after });
              }}
              onDrop={(e) => {
                e.preventDefault();
                if (drag && drag.after !== drag.id && order[order.indexOf(drag.id) - 1] !== drag.after && !(drag.after === null && order[0] === drag.id)) commands.moveSlide(drag.id, drag.after);
                setDrag(null);
              }}
              onDragEnd={() => setDrag(null)}
            >
              <button type="button" className="s-pick" aria-current={isCurrent ? "true" : undefined} aria-label={t("s.slideN", { n: i + 1 })} onClick={() => { commands.session.setSlide(s.id); onPick?.(); }}>
                <span className="s-num">{i + 1}</span>
                <Thumb slide={s} width={size.width} height={size.height} media={media} w={w} />
              </button>
              {s.hidden && <span className="s-hidden-mark" title={t("s.hiddenSlide")}>{t("s.hiddenShort")}</span>}
              {here.length > 0 && (
                <span className="s-people">
                  {here.map((o) => <span key={o.user.id} className="s-dot" style={{ background: o.user.color }} title={o.user.name} />)}
                </span>
              )}
              {!readOnly && (
                <IconButton label={t("s.slideMenu")} className="s-more" onClick={(e) => setMenu({ slide: s.id, anchor: e.currentTarget.getBoundingClientRect() })}>
                  <IconMore />
                </IconButton>
              )}
            </li>
          );
        })}
      </ol>
      {menu && menuSlide && (
        <Popover anchor={menu.anchor} placement={below(menu.anchor)} align="end" onClose={() => setMenu(null)}>
          <MenuList
            onClose={() => setMenu(null)}
            items={[
              { label: t("s.moveUp"), disabled: menuIndex <= 0, onSelect: () => commands.shiftSlide(menu.slide, -1) },
              { label: t("s.moveDown"), disabled: menuIndex < 0 || menuIndex >= order.length - 1, onSelect: () => commands.shiftSlide(menu.slide, 1) },
              "sep",
              { label: t("s.duplicateSlide"), onSelect: () => commands.duplicateSlide(menu.slide) },
              { label: menuSlide.hidden ? t("s.showSlide") : t("s.hideSlide"), onSelect: () => commands.hideSlide(menu.slide, !menuSlide.hidden) },
              "sep",
              { label: t("s.deleteSlide"), danger: true, disabled: order.length <= 1, onSelect: () => commands.deleteSlide(menu.slide) },
            ]}
          />
        </Popover>
      )}
    </aside>
  );
}

/** The speaker notes of the slide in view. Sent when the typing pauses and when the box is left. */
export function Notes({ store, commands, phone }: { store: SlidesStore; commands: SlidesCommands; phone: boolean }) {
  const t = useT();
  const slide = useSelector(store, (s) => s.currentSlide);
  const notes = useSelector(store, (s) => (s.currentSlide === null ? "" : s.shown.slides.get(s.currentSlide)?.notes ?? ""));
  const readOnly = useSelector(store, (s) => s.readOnly);
  const [text, setText] = useState<string | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const forSlide = useRef<SlideId | null>(null);
  const textRef = useRef<string | null>(null);
  textRef.current = text;

  const send = () => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
    const v = textRef.current;
    const id = forSlide.current;
    if (v !== null && id !== null) {
      commands.setNotes(id, v);
      setText(null);
    }
  };
  // Another slide: what was typed goes to the one it was typed on.
  useEffect(() => {
    forSlide.current = slide;
    return () => send();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [slide]);

  if (slide === null) return null;
  return (
    <div className={`s-notes${phone ? " phone" : ""}`}>
      <textarea
        aria-label={t("s.notes")} placeholder={t("s.notesHint")} readOnly={readOnly} value={text ?? notes} rows={phone ? 2 : 3}
        onChange={(e) => {
          setText(e.target.value);
          textRef.current = e.target.value;
          if (timer.current) clearTimeout(timer.current);
          timer.current = setTimeout(send, 700);
        }}
        onBlur={send}
      />
    </div>
  );
}
