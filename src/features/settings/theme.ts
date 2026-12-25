/**
 * The theme (§7.6 Appearance): Light, Dark, or System, which follows the OS live. The
 * one switch is `data-theme` on `<html>` ("light" or "dark"); the stylesheet, the
 * graph, the diff editor and the terminal all read it.
 *
 * The choice lives in the core's settings: `startTheme` reads it at launch, and
 * `chooseTheme` applies a new one only once the core has saved it. Before the first
 * paint, `public/theme-boot.js` has already set `data-theme` from the OS colour scheme,
 * which the core gave the window's saved appearance at launch.
 */
import { useSyncExternalStore } from "react";
import { commands, type Settings, type Theme } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";

const DARK_QUERY = "(prefers-color-scheme: dark)";

let choice: Theme = "System";
/** Increases with each choice, so a launch read answered late never undoes one. */
let chosen = 0;
let query: MediaQueryList | null = null;
const listeners = new Set<() => void>();

function apply() {
  const dark = choice === "Dark" || (choice === "System" && (query?.matches ?? false));
  document.documentElement.dataset.theme = dark ? "dark" : "light";
}

function set(next: Theme) {
  choice = next;
  apply();
  for (const l of [...listeners]) l();
}

/**
 * Applies the system theme now, follows the OS, then the saved choice once `read` (a
 * settings read; by default one of its own) answers. A failed read is reported.
 */
export function startTheme(report: (e: unknown) => void, read: Promise<Settings> = commands.settingsGet()): void {
  if (!query) {
    query = window.matchMedia(DARK_QUERY);
    query.addEventListener("change", apply);
  }
  apply();
  const asked = chosen;
  read.then(
    (s) => asked === chosen && set(s.theme),
    (e) => report(toCoreError(e)),
  );
}

/** Saves `theme`; applies it once saved. A failure changes nothing and is reported. */
export function chooseTheme(theme: Theme, report: (e: unknown) => void): void {
  const asked = ++chosen;
  commands.settingsSetTheme(theme).then(
    () => asked === chosen && set(theme),
    (e) => report(toCoreError(e)),
  );
}

/** The saved choice, as the core confirmed it. */
export function useThemeChoice(): Theme {
  return useSyncExternalStore(
    (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    () => choice,
  );
}

/** Stops following the OS and forgets the choice. For tests. */
export function resetTheme(): void {
  query?.removeEventListener("change", apply);
  query = null;
  choice = "System";
  chosen = 0;
  for (const l of [...listeners]) l();
}
