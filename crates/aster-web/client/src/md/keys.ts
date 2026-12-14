// Which keys and which input events of the Markdown field mean one of our own
// actions. The browser's own undo is never allowed to run: it knows nothing of
// other people's changes and would undo into them. Undo and redo are ours.

import type { FormatCommand } from "./format";

export type KeyAction = "undo" | "redo" | FormatCommand;

export type KeyLike = { key: string; ctrlKey: boolean; metaKey: boolean; shiftKey: boolean; altKey: boolean };

/** The action a key press asks for, or null to leave it to the field. */
export function keyAction(e: KeyLike): KeyAction | null {
  if (e.altKey) return null;
  const key = e.key.toLowerCase();
  const mod = e.metaKey || e.ctrlKey;
  if (key === "z" && mod) return e.shiftKey ? "redo" : "undo";
  if (key === "y" && e.ctrlKey && !e.metaKey && !e.shiftKey) return "redo";
  if (!mod || e.shiftKey) return null;
  if (key === "b") return "bold";
  if (key === "i") return "italic";
  if (key === "k") return "link";
  return null;
}

/** The `inputType` of a `beforeinput` event that is the browser's own undo or redo: ours takes its place. */
export function inputAction(inputType: string): "undo" | "redo" | null {
  if (inputType === "historyUndo") return "undo";
  if (inputType === "historyRedo") return "redo";
  return null;
}
