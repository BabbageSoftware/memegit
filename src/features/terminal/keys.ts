/**
 * The terminal's keys on each system: which the app takes from the shell, and which go on
 * from the terminal to the window. Kept apart from `XtermHost.tsx` so the panel can name
 * the leave key without loading xterm.js.
 *
 * macOS: ⌘ Esc leaves, ⌘K is the palette's; every key without ⌘ is the shell's; copy and
 * paste are the Edit menu's ⌘C and ⌘V. Windows and Linux: Ctrl+Shift+E leaves,
 * Ctrl+Shift+K is the palette's, Ctrl+Shift+C copies the selection, Ctrl+Shift+V and
 * Shift+Insert paste; every other key, Ctrl+K, Ctrl+Z, Ctrl+C and Ctrl+V included, is the
 * shell's.
 */
import { isMac, keyLabel } from "../../platform";
import { isPaletteShortcut } from "../palette/shortcut";

/** The parts of a key event read here, so a test can pass a plain object. */
type Keys = { key: string; metaKey?: boolean; ctrlKey?: boolean; altKey?: boolean; shiftKey?: boolean };

/** What a key in the terminal does: goes to the shell, leaves, opens the palette, copies or pastes. */
export type TerminalKey = "shell" | "leave" | "palette" | "copy" | "paste";

/** What key `e` does in the terminal. */
export function terminalKey(e: Keys): TerminalKey {
  if (isMac()) {
    if (e.key === "Escape" && e.metaKey) return "leave";
    return isPaletteShortcut(e) ? "palette" : "shell";
  }
  if (e.key === "Insert" && e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey) return "paste";
  if (!e.ctrlKey || !e.shiftKey || e.altKey || e.metaKey) return "shell";
  const chord: Record<string, TerminalKey> = { e: "leave", k: "palette", c: "copy", v: "paste" };
  return chord[e.key.toLowerCase()] ?? "shell";
}

/** Whether a keydown in the terminal goes on to the window: any ⌘ key on macOS, the palette's key elsewhere. */
export function reachesWindow(e: Keys): boolean {
  return isMac() ? !!e.metaKey : terminalKey(e) === "palette";
}

/** The label of the key that leaves the terminal: `⌘ Esc` on macOS, `Ctrl+Shift+E` elsewhere. */
export function leaveLabel(): string {
  return keyLabel(isMac() ? "Esc" : "Shift+E");
}
