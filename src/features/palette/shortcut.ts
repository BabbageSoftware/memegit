/**
 * Cmd+K, the palette's shortcut, from anywhere in the window: a text field, the graph,
 * the terminal (which lets ⌘ keys through to the window and keeps this one from the
 * shell). It opens the palette only while no dialog, confirmation or prompt is open; a
 * held key's repeats open nothing. Cmd+K while the palette is open is the palette's own
 * (it closes it) and does not reach this listener.
 */
import { topLayer } from "../layout/layers";
import { openPalette } from "./store";

/** The parts of a key event the shortcut test reads, so a test can pass a plain object. */
type Keys = { key: string; metaKey?: boolean; ctrlKey?: boolean; altKey?: boolean };

/** Whether the key is Cmd+K (either case of K) with neither Ctrl nor Option held; Shift does not matter. */
export function isPaletteShortcut(e: Keys): boolean {
  return !!e.metaKey && !e.ctrlKey && !e.altKey && e.key.toLowerCase() === "k";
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
