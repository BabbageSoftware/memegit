/**
 * `platform.ts`: the system the app runs on, the modifier key it means, the labels it
 * prints, the browser keys switched off on Windows, and that no other source asks the web
 * engine which system it runs on.
 */
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative, resolve } from "node:path";
import { expect, test, vi } from "vitest";
import { installBrowserKeyGuard, isMac, keyLabel, modPressed, os, setOsForTests } from "./platform";


test("under Vitest the platform is macOS until a test injects another", () => {
  expect(os()).toBe("macos");
  expect(isMac()).toBe(true);
  setOsForTests("windows");
  expect(os()).toBe("windows");
  expect(isMac()).toBe(false);
  setOsForTests("linux");
  expect(os()).toBe("linux");
});

test("the modifier is ⌘ without Control on macOS, Control without the system key elsewhere", () => {
  expect(modPressed({ metaKey: true })).toBe(true);
  expect(modPressed({ ctrlKey: true })).toBe(false);
  expect(modPressed({ metaKey: true, ctrlKey: true })).toBe(false);
  expect(modPressed({})).toBe(false);
  for (const other of ["windows", "linux"] as const) {
    setOsForTests(other);
    expect(modPressed({ ctrlKey: true })).toBe(true);
    expect(modPressed({ metaKey: true })).toBe(false);
    expect(modPressed({ metaKey: true, ctrlKey: true })).toBe(false);
    expect(modPressed({})).toBe(false);
  }
});

test("labels: ⌘ on macOS, Ctrl+ on Windows and Linux, with the Shift, Enter and Esc forms", () => {
  expect([keyLabel("K"), keyLabel("Z"), keyLabel("Shift+E"), keyLabel("Enter"), keyLabel("Esc")]).toEqual(["⌘K", "⌘Z", "⇧⌘E", "⌘↩", "⌘ Esc"]);
  for (const other of ["windows", "linux"] as const) {
    setOsForTests(other);
    expect([keyLabel("K"), keyLabel("Z"), keyLabel("Shift+E"), keyLabel("Enter"), keyLabel("Esc")]).toEqual([
      "Ctrl+K",
      "Ctrl+Z",
      "Ctrl+Shift+E",
      "Ctrl+Enter",
      "Ctrl+Esc",
    ]);
  }
});

/** A keydown sent to the window's `target` (the body by default); whether its default was prevented. */
function press(init: KeyboardEventInit, target: EventTarget = document.body): boolean {
  const e = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init });
  target.dispatchEvent(e);
  return e.defaultPrevented;
}

const BROWSER_KEYS: KeyboardEventInit[] = [
  { key: "F5" },
  { key: "F5", ctrlKey: true },
  { key: "r", ctrlKey: true },
  { key: "R", ctrlKey: true, shiftKey: true },
  { key: "p", ctrlKey: true },
  { key: "f", ctrlKey: true },
  { key: "g", ctrlKey: true },
  { key: "I", ctrlKey: true, shiftKey: true },
];

test("on Windows the browser's own keys (reload, print, find, inspect) do nothing, and every listener still hears them", () => {
  setOsForTests("windows");
  const stop = installBrowserKeyGuard();
  const heard = vi.fn();
  window.addEventListener("keydown", heard);
  try {
    for (const init of BROWSER_KEYS) expect(press(init), JSON.stringify(init)).toBe(true);
    expect(heard).toHaveBeenCalledTimes(BROWSER_KEYS.length);
    // The app's and the terminal's chords keep their default.
    for (const init of [
      { key: "k", ctrlKey: true },
      { key: "K", ctrlKey: true, shiftKey: true },
      { key: "z", ctrlKey: true },
      { key: "E", ctrlKey: true, shiftKey: true },
      { key: "C", ctrlKey: true, shiftKey: true },
      { key: "V", ctrlKey: true, shiftKey: true },
      { key: "Insert", shiftKey: true },
      { key: "c", ctrlKey: true },
      { key: "a", ctrlKey: true },
      { key: "Enter", ctrlKey: true },
      { key: "P", ctrlKey: true, shiftKey: true },
      { key: "f", ctrlKey: true, altKey: true },
      { key: "r" },
    ]) {
      expect(press(init), JSON.stringify(init)).toBe(false);
    }
  } finally {
    stop();
    window.removeEventListener("keydown", heard);
  }
  for (const init of BROWSER_KEYS) expect(press(init)).toBe(false);
});

test("on macOS and Linux no browser key guard is installed", () => {
  for (const which of ["macos", "linux"] as const) {
    setOsForTests(which);
    const add = vi.spyOn(window, "addEventListener");
    const stop = installBrowserKeyGuard();
    expect(add).not.toHaveBeenCalled();
    for (const init of BROWSER_KEYS) expect(press(init)).toBe(false);
    stop();
    add.mockRestore();
  }
});

const SRC = __dirname;

/** Every source under `src` that is not a test. */
function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return sources(path);
    return /\.tsx?$/.test(name) && !/\.test\.tsx?$/.test(name) ? [path] : [];
  });
}

/** Where the build-time system may be named: its reader, its mapping and its declaration (the config is outside `src`). */
const KNOWS_THE_BUILD = new Set(["platform.ts", "buildOs.ts", "vite-env.d.ts"]);

test("no source but platform.ts asks the web engine which system it runs on, or reads the build's system", () => {
  const found: string[] = [];
  for (const path of sources(SRC)) {
    const file = relative(SRC, path);
    const text = readFileSync(path, "utf8");
    const words = KNOWS_THE_BUILD.has(file) ? [] : ["navigator.platform", "userAgent", "userAgentData", "__MG_OS__", "process.platform"];
    for (const word of words) if (text.includes(word)) found.push(`${file}: ${word}`);
  }
  expect(found).toEqual([]);
});

test("the scan would catch the build's system read elsewhere", () => {
  const files = sources(SRC).map((p) => relative(SRC, p));
  for (const file of KNOWS_THE_BUILD) expect(files).toContain(file);
  expect(readFileSync(resolve(SRC, "buildOs.ts"), "utf8")).toContain("TAURI_ENV_PLATFORM");
  expect(readFileSync(resolve(SRC, "platform.ts"), "utf8")).toContain("__MG_OS__");
});

test("the scan reads the sources it should", () => {
  const files = sources(SRC).map((p) => relative(SRC, p));
  expect(files).toContain("main.tsx");
  expect(files).toContain(join("features", "palette", "shortcut.ts"));
  expect(readFileSync(resolve(SRC, "platform.ts"), "utf8").length).toBeGreaterThan(0);
});

test("a test may leave another system injected…", () => {
  setOsForTests("windows");
  expect(os()).toBe("windows");
});

test("…and the next test starts on macOS again (`test/setup.ts`)", () => {
  expect(os()).toBe("macos");
});
