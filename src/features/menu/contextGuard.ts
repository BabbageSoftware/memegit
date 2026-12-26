/**
 * The window's one guard on the right button: the browser's own menu (Reload, Inspect
 * Element) never shows. A right-click gets the system's edit menu only in text entry and in
 * the terminal; everywhere else its `contextmenu` is cancelled, whether or not a component
 * opens a menu of its own there, so a place nobody thought of gets no menu at all.
 *
 * A secondary press (and, on macOS only, a Control-press, which macOS turns into a
 * right-click: `secondaryPress`) outside text entry also has its `mousedown` default
 * cancelled, so the press does not move the focus. The `contextmenu` that follows still
 * comes (WebKit sends it whatever the press's default). On macOS a Control-click's `click`
 * and `dblclick` are stopped there too, so the right-click it is selects, jumps and
 * switches nothing. On Windows and Linux a Control-click is a plain click with Control.
 *
 * macOS counts a Control-click in the click count as it counts any left press, so a plain
 * click soon after one arrives as the second of a series (`detail` 2) and is followed by a
 * `dblclick` without `ctrlKey`. A series begun by a secondary or a Control-press outside
 * text entry is therefore marked: while it is, its `dblclick` is stopped too. Its plain
 * clicks are not, whatever their count: a quick click on an entry of the menu the right
 * click opened must still choose it. The next plain primary press with `detail` 1 (any new
 * series) clears the mark.
 *
 * Text entry is `TEXT_ENTRY`, the selector of the cursor rule set's text cursor
 * (`styles/theme.css`, `@layer base`); a test pins the two equal. As there, a button or a
 * `contenteditable="false"` part inside text entry is not text entry. The terminal (xterm)
 * handles the right button on its own element: it moves its hidden textarea under the
 * pointer during the `contextmenu`, which then gives the textarea's Copy and Paste.
 */
import { isMac } from "../../platform";

/** Whether a press is a right click: a secondary button, or on macOS a Control-press. */
export function secondaryPress(e: { button: number; ctrlKey: boolean }): boolean {
  return e.button !== 0 || (isMac() && e.ctrlKey);
}

/** Text entry: keep equal to the text cursor's rule in `styles/theme.css`'s `@layer base`. */
export const TEXT_ENTRY =
  'input:is(:not([type]), [type="text"], [type="search"], [type="email"], [type="url"], [type="tel"], [type="password"], [type="number"]), textarea, [contenteditable]:not([contenteditable="false"], [aria-readonly="true"])';

/** What shows the arrow even inside text entry (the rule after it in `theme.css`). */
const NOT_TEXT = 'button, [contenteditable="false"]';

/** The terminal's root, which handles the right button itself. */
const TERMINAL = ".xterm";

/** The element an event target is, or a text node's parent; null for anything else. */
function elementOf(target: EventTarget | null): Element | null {
  if (target instanceof Element) return target;
  return target instanceof Node ? target.parentElement : null;
}

/** Whether `target` is in text entry: inside a `TEXT_ENTRY` element and not in a button or a non-editable part of it. */
export function isTextEntry(target: EventTarget | null): boolean {
  const el = elementOf(target);
  const entry = el?.closest(TEXT_ENTRY) ?? null;
  if (el === null || entry === null) return false;
  const arrow = el.closest(NOT_TEXT);
  return arrow === null || !entry.contains(arrow);
}

/** Where a right-click keeps the system's menu: text entry and the terminal. */
function keepsSystemMenu(target: EventTarget | null): boolean {
  return isTextEntry(target) || (elementOf(target)?.closest(TERMINAL) ?? null) !== null;
}

/** Listens on the window (capture phase); returns the function that stops. */
export function installContextGuard(): () => void {
  const menu = (e: MouseEvent) => {
    if (!keepsSystemMenu(e.target)) e.preventDefault();
  };
  // The click series under way began with a right click (a secondary or a Control-press).
  let rightSeries = false;
  const press = (e: MouseEvent) => {
    if (!secondaryPress(e)) {
      if (e.detail <= 1) rightSeries = false;
      return;
    }
    if (keepsSystemMenu(e.target)) return;
    rightSeries = true;
    e.preventDefault();
  };
  const click = (e: MouseEvent) => {
    const ofRightSeries = rightSeries && e.type === "dblclick";
    const controlClick = isMac() && e.ctrlKey;
    if ((!controlClick && !ofRightSeries) || keepsSystemMenu(e.target)) return;
    e.preventDefault();
    e.stopPropagation();
  };
  window.addEventListener("contextmenu", menu, true);
  window.addEventListener("mousedown", press, true);
  window.addEventListener("click", click, true);
  window.addEventListener("dblclick", click, true);
  return () => {
    window.removeEventListener("contextmenu", menu, true);
    window.removeEventListener("mousedown", press, true);
    window.removeEventListener("click", click, true);
    window.removeEventListener("dblclick", click, true);
  };
}
