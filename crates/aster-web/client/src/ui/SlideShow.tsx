// The slide show: the slides that are not hidden, one at a time, over the
// whole window (full screen where the browser allows it). Forward and back by
// keys, a click (the left third goes back) and a swipe; Escape leaves. No
// animations. Links in the text are live here.

import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { fitScale } from "../slides/geometry";
import { slideList } from "../slides/model";
import type { SlidesStore } from "../store/slidesStore";
import { IconButton } from "./common";
import { useT } from "./ctx";
import { IconClose } from "./icons";
import { type MediaUrl, SlideCanvas } from "./SlideDraw";

export function SlideShow({ store, media, onClose }: { store: SlidesStore; media: MediaUrl; onClose: () => void }) {
  const t = useT();
  const root = useRef<HTMLDivElement>(null);
  const swipe = useRef<{ x: number; y: number } | null>(null);
  const size = store.shownInfo?.size ?? { width: 1280, height: 720 };
  const slides = useMemo(() => slideList(store.shown).filter((s) => !s.hidden), [store]);
  const [i, setI] = useState(() => {
    const all = slideList(store.shown);
    const at = Math.max(0, all.findIndex((s) => s.id === store.currentSlide));
    const next = all.slice(at).find((s) => !s.hidden);
    return Math.max(0, slides.findIndex((s) => s === next));
  });
  const [win, setWin] = useState({ w: window.innerWidth, h: window.innerHeight });
  const go = (by: number) => setI((n) => Math.max(0, Math.min(slides.length - 1, n + by)));

  useEffect(() => {
    const onResize = () => setWin({ w: window.innerWidth, h: window.innerHeight });
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  useEffect(() => {
    const el = root.current;
    let wasFull = false;
    const onFull = () => {
      if (document.fullscreenElement) wasFull = true;
      else if (wasFull) onClose();
    };
    document.addEventListener("fullscreenchange", onFull);
    void el?.requestFullscreen?.().catch(() => {});
    el?.focus();
    return () => {
      document.removeEventListener("fullscreenchange", onFull);
      wasFull = false;
      if (document.fullscreenElement) void document.exitFullscreen().catch(() => {});
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    if (slides.length === 0) onClose();
  }, [slides.length, onClose]);

  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      switch (e.key) {
        case "Escape": e.preventDefault(); onClose(); break;
        case "ArrowRight": case "ArrowDown": case "PageDown": case " ": case "Enter": e.preventDefault(); go(1); break;
        case "ArrowLeft": case "ArrowUp": case "PageUp": case "Backspace": e.preventDefault(); go(-1); break;
        case "Home": e.preventDefault(); setI(0); break;
        case "End": e.preventDefault(); setI(slides.length - 1); break;
      }
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [slides.length, onClose]);

  const slide = slides[i];
  const k = fitScale({ w: win.w, h: win.h }, size);
  return createPortal(
    <div
      ref={root} className="s-show" tabIndex={-1} role="dialog" aria-modal="true" aria-label={t("s.show")}
      onPointerDown={(e) => { swipe.current = { x: e.clientX, y: e.clientY }; }}
      onPointerUp={(e) => {
        const s = swipe.current;
        swipe.current = null;
        if (!s || (e.target as HTMLElement).closest("a, button")) return;
        const dx = e.clientX - s.x;
        const dy = e.clientY - s.y;
        if (Math.abs(dx) > 50 && Math.abs(dx) > Math.abs(dy)) go(dx < 0 ? 1 : -1);
        else if (Math.hypot(dx, dy) < 10) go(e.clientX < win.w / 3 ? -1 : 1);
      }}
    >
      <div className="s-show-slide" style={{ width: size.width * k, height: size.height * k }}>
        <div style={{ width: size.width, height: size.height, transform: `scale(${k})`, transformOrigin: "0 0" }}>
          <SlideCanvas slide={slide} width={size.width} height={size.height} media={media} links />
        </div>
      </div>
      <IconButton label={t("s.endShow")} className="s-show-close" onClick={onClose}><IconClose /></IconButton>
      <div className="s-show-count" aria-live="polite">{i + 1} / {slides.length}</div>
    </div>,
    document.body,
  );
}
