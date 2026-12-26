/**
 * The window's one guard on text selection. The style rules (`styles/theme.css`,
 * `@layer base`) keep a press and drag from selecting text outside text entry, the
 * editors and text marked `select-text`; Select All (⌘A and the Edit menu on macOS, the
 * web engine's Ctrl+A on Windows and Linux) with the focus outside a field still asks to
 * select the whole page. Every selection starts with a
 * `selectstart`, so one listener cancels each that does not start in a place where text
 * may be selected: text entry, a CodeMirror view, the terminal (xterm keeps its own
 * selection), and text marked `select-text` (a refusal carries the mark itself; being an
 * alert is not enough, as a live error notice's title and buttons select nothing). Select
 * All with no field focused starts on the page itself (the body or the document), which
 * is none of these.
 */
import { TEXT_ENTRY } from "../menu/contextGuard";

/** Where a selection may start. */
const SELECTABLE = `${TEXT_ENTRY}, .cm-editor, .xterm, .select-text`;

/** Whether a selection may start at `target`; a text node counts as its parent. */
export function selectable(target: EventTarget | null): boolean {
  const el = target instanceof Element ? target : target instanceof Node ? target.parentElement : null;
  return el?.closest(SELECTABLE) != null;
}

/** Listens on the document (capture phase); returns the function that stops. */
export function installSelectionGuard(): () => void {
  const start = (e: Event) => {
    if (!selectable(e.target)) e.preventDefault();
  };
  document.addEventListener("selectstart", start, true);
  return () => document.removeEventListener("selectstart", start, true);
}
