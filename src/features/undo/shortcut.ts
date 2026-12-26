/**
 * The undo key, ⌘Z on macOS and Ctrl+Z on Windows and Linux: undo of the newest step in
 * the active repository, from anywhere in the window where nothing else owns the key: it
 * asks the undo dialog to open (`requestUndo`).
 *
 * It does nothing, and leaves the key to whoever has it, when focus is where text is
 * edited (a text field, the commit box, the diff or conflict editor, the terminal) or in
 * a menu, while a dialog, confirmation, prompt or the palette is open (the layer stack
 * takes keys first), during an input method's composition, on a held key's repeats, with
 * no repository open, and with Shift (the undo key with Shift redoes nothing here).
 */
import type { RepoId } from "../../ipc/bindings";
import { modPressed } from "../../platform";
import { editable, topLayer } from "../layout/layers";
import { isComposing } from "../palette/shortcut";
import { requestUndo } from "../steps/store";

/** The parts of a key event the shortcut test reads, so a test can pass a plain object. */
type Keys = { key: string; metaKey?: boolean; shiftKey?: boolean; ctrlKey?: boolean; altKey?: boolean };

/**
 * Whether the key is the shortcut modifier with Z (either case): ⌘ without Ctrl on macOS,
 * Ctrl without the system key elsewhere; never with Shift or Option (Alt).
 */
export function isUndoShortcut(e: Keys): boolean {
  return modPressed(e) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "z";
}

/** Where the key belongs to what has focus: text being edited, or a menu. */
function ownsTheKey(el: Element | null): boolean {
  return el !== null && (editable(el) || el.closest(".cm-editor, .xterm, [role='menu']") !== null);
}

/** Listens on the window (bubble phase); returns the function that stops. */
export function installUndoShortcut(active: () => RepoId | null): () => void {
  const onKey = (e: KeyboardEvent) => {
    if (!isUndoShortcut(e) || e.repeat || isComposing(e) || topLayer() !== null) return;
    const id = active();
    if (id === null || ownsTheKey(document.activeElement)) return;
    e.preventDefault();
    requestUndo(id);
  };
  window.addEventListener("keydown", onKey);
  return () => window.removeEventListener("keydown", onKey);
}
