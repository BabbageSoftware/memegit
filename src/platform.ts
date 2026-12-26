/**
 * The one place that knows which system the app runs on: the one it was built for,
 * compiled in as `__MG_OS__` (`vite.config.ts`, `buildOs.ts`), so it is known from the
 * first line of the first module and nothing is asked at launch. Under Vitest it is macOS
 * unless a test injects another (`setOsForTests`). No other source asks the web engine (a
 * test forbids it).
 *
 * The modifier of the app's shortcuts is ⌘ on macOS and Control on Windows and Linux
 * (`modPressed`), and every label that names one is made by `keyLabel`.
 */
import type { BuildOs } from "./buildOs";

/** The systems the interface knows: the build-time source's type, its one definition. */
export type Os = BuildOs;

let current: Os = __MG_OS__;

/** The system the app runs on. */
export function os(): Os {
  return current;
}

/** Whether the app runs on macOS. */
export function isMac(): boolean {
  return current === "macos";
}

/** Sets the system for a test; tests set "macos" back when they end. */
export function setOsForTests(next: Os): void {
  current = next;
}

/** The modifier keys of a key or pointer event, as the tests here read them. */
type Mods = { metaKey?: boolean; ctrlKey?: boolean };

/** Whether the shortcut modifier is held: ⌘ without Control on macOS, Control without the system key elsewhere. */
export function modPressed(e: Mods): boolean {
  return current === "macos" ? !!e.metaKey && !e.ctrlKey : !!e.ctrlKey && !e.metaKey;
}

/**
 * The label of the shortcut modifier with `chord`: a key ("K", "Enter", "Esc"), with
 * "Shift+" before it when Shift is held too. macOS: `⌘K`, `⇧⌘E`, `⌘↩`, `⌘ Esc`;
 * Windows and Linux: `Ctrl+K`, `Ctrl+Shift+E`, `Ctrl+Enter`, `Ctrl+Esc`.
 */
export function keyLabel(chord: string): string {
  const shift = chord.startsWith("Shift+");
  const key = shift ? chord.slice("Shift+".length) : chord;
  if (current !== "macos") return `Ctrl+${shift ? "Shift+" : ""}${key}`;
  const mac = key === "Enter" ? "↩" : key === "Esc" ? " Esc" : key;
  return `${shift ? "⇧" : ""}⌘${mac}`;
}

/** Whether a keydown is one of the web engine's own keys on Windows: reload, print, find, inspect. */
function browserKey(e: KeyboardEvent): boolean {
  if (e.key === "F5") return true;
  if (!e.ctrlKey || e.altKey || e.metaKey) return false;
  const key = e.key.toLowerCase();
  return e.shiftKey ? key === "r" || key === "i" : key === "r" || key === "p" || key === "f" || key === "g";
}

/**
 * On Windows, cancels the default of the web engine's own keys (F5, Ctrl+R, Ctrl+Shift+R,
 * Ctrl+P, Ctrl+F, Ctrl+G, Ctrl+Shift+I) before anything else hears them, and stops nothing:
 * every listener still gets the key, and the terminal still sends it to the shell. On
 * macOS and Linux it listens to nothing. `App` installs it with the window's other guards.
 * Returns the function that stops.
 */
export function installBrowserKeyGuard(): () => void {
  if (current !== "windows") return () => {};
  const onKey = (e: KeyboardEvent) => {
    if (browserKey(e)) e.preventDefault();
  };
  window.addEventListener("keydown", onKey, true);
  return () => window.removeEventListener("keydown", onKey, true);
}
