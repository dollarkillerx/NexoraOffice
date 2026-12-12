// Building blocks of the chrome: icon buttons, popovers that escape clipped
// scroll areas, and the full-screen sheet / modal frame.

import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { IconClose } from "./icons";
import { useEscape, useOutsideClose } from "./hooks";
import { useT } from "./ctx";

type ButtonProps = {
  label: string;
  onClick?: (e: React.MouseEvent<HTMLButtonElement>) => void;
  children: ReactNode;
  pressed?: boolean;
  disabled?: boolean;
  className?: string;
  /** Do not take the keyboard focus from the grid (toolbar buttons). */
  keepFocus?: boolean;
  title?: string;
  expanded?: boolean;
  buttonRef?: React.Ref<HTMLButtonElement>;
};

export function IconButton({ label, onClick, children, pressed, disabled, className = "", keepFocus, title, expanded, buttonRef }: ButtonProps) {
  return (
    <button
      type="button"
      ref={buttonRef}
      className={`icon-btn ${className}`}
      aria-label={label}
      title={title ?? label}
      aria-pressed={pressed}
      aria-expanded={expanded}
      disabled={disabled}
      onMouseDown={keepFocus ? (e) => e.preventDefault() : undefined}
      onClick={onClick}
    >
      {children}
    </button>
  );
}

/** A box placed next to an anchor rectangle with `position: fixed`, so a scrolling parent cannot clip it. */
export function Popover({ anchor, placement = "below", onClose, children, className = "", align = "start" }: {
  anchor: DOMRect;
  placement?: "below" | "above";
  align?: "start" | "end";
  onClose: () => void;
  children: ReactNode;
  className?: string;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ left: number; top?: number; bottom?: number }>({ left: anchor.left, top: anchor.bottom + 4 });
  useOutsideClose(ref, onClose);
  useEscape(onClose);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const width = el.offsetWidth;
    let left = align === "end" ? anchor.right - width : anchor.left;
    left = Math.max(8, Math.min(left, window.innerWidth - width - 8));
    setPos(placement === "below" ? { left, top: anchor.bottom + 4 } : { left, bottom: window.innerHeight - anchor.top + 4 });
  }, [anchor, placement, align]);
  return createPortal(
    <div ref={ref} className={`popover ${className}`} style={pos} role="menu">
      {children}
    </div>,
    document.body,
  );
}

export type MenuItem = { label: string; onSelect: () => void; danger?: boolean; disabled?: boolean; icon?: ReactNode; checked?: boolean };

export function MenuList({ items, onClose }: { items: (MenuItem | "sep")[]; onClose: () => void }) {
  return (
    <ul className="menu-list">
      {items.map((it, i) =>
        it === "sep" ? (
          <li key={`s${i}`} className="menu-sep" role="separator" />
        ) : (
          <li key={it.label} role="none">
            <button
              type="button"
              role="menuitem"
              className={`menu-item${it.danger ? " danger" : ""}`}
              disabled={it.disabled}
              onClick={() => {
                onClose();
                it.onSelect();
              }}
            >
              <span className="menu-check">{it.checked ? "✓" : it.icon}</span>
              <span>{it.label}</span>
            </button>
          </li>
        ),
      )}
    </ul>
  );
}

/** A context menu at a pointer position (desktop). */
export function ContextMenu({ x, y, items, onClose }: { x: number; y: number; items: (MenuItem | "sep")[]; onClose: () => void }) {
  const rect = new DOMRect(x, y, 0, 0);
  return (
    <Popover anchor={rect} onClose={onClose} className="context-menu">
      <MenuList items={items} onClose={onClose} />
    </Popover>
  );
}

/** A bottom action sheet (phone). */
export function ActionSheet({ items, onClose, title }: { items: (MenuItem | "sep")[]; onClose: () => void; title?: string }) {
  const t = useT();
  useEscape(onClose);
  return createPortal(
    <div className="sheet-backdrop" onPointerDown={onClose}>
      <div className="action-sheet" role="dialog" aria-label={title} onPointerDown={(e) => e.stopPropagation()}>
        <MenuList items={items} onClose={onClose} />
        <button type="button" className="btn wide" onClick={onClose}>{t("common.cancel")}</button>
      </div>
    </div>,
    document.body,
  );
}

/** A full-screen sheet with a clear close button (phone panels). */
export function FullSheet({ title, onClose, children, actions }: { title: string; onClose: () => void; children: ReactNode; actions?: ReactNode }) {
  const t = useT();
  useEscape(onClose);
  return createPortal(
    <div className="full-sheet" role="dialog" aria-modal="true" aria-label={title}>
      <header className="sheet-head">
        <h2>{title}</h2>
        <div className="sheet-actions">{actions}</div>
        <IconButton label={t("common.close")} onClick={onClose} className="big"><IconClose /></IconButton>
      </header>
      <div className="sheet-body">{children}</div>
    </div>,
    document.body,
  );
}

/** `full`: on a phone the dialog fills the screen (account forms); other dialogs stay a small box. */
export function Modal({ title, children, onClose, actions, full }: { title: string; children: ReactNode; onClose: () => void; actions: ReactNode; full?: boolean }) {
  useEscape(onClose);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    ref.current?.querySelector<HTMLElement>("input, button.primary")?.focus();
  }, []);
  return createPortal(
    <div className="modal-backdrop" onPointerDown={onClose}>
      <div ref={ref} className={`modal${full ? " full" : ""}`} role="dialog" aria-modal="true" aria-label={title} onPointerDown={(e) => e.stopPropagation()}>
        <h2>{title}</h2>
        <div className="modal-body">{children}</div>
        <div className="modal-actions">{actions}</div>
      </div>
    </div>,
    document.body,
  );
}

/** The small round avatar: the first letter on the person's colour, with a mark for AI. */
export function Avatar({ name, color, ai, size = 28 }: { name: string; color: string; ai?: boolean; size?: number }) {
  const letter = [...name.trim()][0]?.toUpperCase() ?? "?";
  return (
    <span className="avatar" style={{ background: color, width: size, height: size, fontSize: size * 0.45 }} aria-hidden="true">
      {letter}
      {ai ? <span className="avatar-ai">✦</span> : null}
    </span>
  );
}
