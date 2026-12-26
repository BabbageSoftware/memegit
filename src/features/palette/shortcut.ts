/**
 * The palette's shortcut, ⌘K on macOS and Ctrl+K on Windows and Linux, from anywhere in
 * the window: a text field, the graph, the terminal (on macOS it lets ⌘ keys through to
 * the window and keeps this one from the shell; on Windows and Linux Ctrl+K is the
 * shell's and Ctrl+Shift+K reaches the window). It opens the palette only while no dialog,
 * confirmation or prompt is open; a held key's repeats open nothing. The shortcut while
 * the palette is open is the palette's own (it closes it) and does not reach this listener.
 */
import { modPressed } from "../../platform";
import { topLayer } from "../layout/layers";
import { openPalette } from "./store";

/** The parts of a key event the shortcut test reads, so a test can pass a plain object. */
type Keys = { key: string; metaKey?: boolean; ctrlKey?: boolean; altKey?: boolean; shiftKey?: boolean };

/**
 * Whether the key is the shortcut modifier with K (either case): ⌘ without Ctrl on macOS,
 * Ctrl without the system key elsewhere; never with Option (Alt). Shift does not matter.
 */
export function isPaletteShortcut(e: Keys): boolean {
  return modPressed(e) && !e.altKey && e.key.toLowerCase() === "k";
}

/**
 * Whether the key belongs to an input method's composition (Japanese, Chinese, …): it is
 * the input method's, to pick or commit a candidate, never the app's.
 */
export function isComposing(e: { isComposing?: boolean; keyCode?: number }): boolean {
  return !!e.isComposing || e.keyCode === 229;
}

/** Listens on the window (bubble phase); returns the function that stops. */
export function installPaletteShortcut(): () => void {
  const onKey = (e: KeyboardEvent) => {
    if (isComposing(e) || !isPaletteShortcut(e)) return;
    e.preventDefault();
    if (!e.repeat && topLayer() === null) openPalette();
  };
  window.addEventListener("keydown", onKey);
  return () => window.removeEventListener("keydown", onKey);
}
