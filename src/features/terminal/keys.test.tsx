/**
 * The terminal's keys on each system: which go to the shell, which the app takes (leave,
 * the palette, copy, paste), and which go on to the window, through the real `XtermHost`
 * over a stand-in for xterm.js that runs the custom key handler as xterm.js does.
 */
import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { setOsForTests } from "../../platform";

/** The stand-in terminal made last: what reached the shell, what was pasted, its selection. */
const made = vi.hoisted(() => ({ last: null as null | { sent: string[]; pasted: string[]; selection: string; textarea: HTMLTextAreaElement } }));
vi.mock("@xterm/xterm", () => ({
  Terminal: class {
    cols = 80;
    rows = 24;
    sent: string[] = [];
    pasted: string[] = [];
    selection = "";
    textarea!: HTMLTextAreaElement;
    private handler: (e: KeyboardEvent) => boolean = () => true;
    options = {};
    constructor() {
      made.last = this;
    }
    open(element: HTMLElement) {
      this.textarea = document.createElement("textarea");
      // As xterm.js: the custom handler first; a key it lets through is the shell's.
      for (const type of ["keydown", "keyup"] as const)
        this.textarea.addEventListener(type, (e) => {
          if (this.handler(e) && type === "keydown") this.sent.push(e.key);
        });
      element.append(this.textarea);
    }
    attachCustomKeyEventHandler(h: (e: KeyboardEvent) => boolean) {
      this.handler = h;
    }
    getSelection() {
      return this.selection;
    }
    paste(text: string) {
      this.pasted.push(text);
    }
    write() {}
    focus() {}
    loadAddon() {}
    onData() {}
    onBinary() {}
    onResize() {}
    dispose() {}
  },
}));
vi.mock("@xterm/addon-fit", () => ({ FitAddon: class { fit() {} } }));
vi.mock("@xterm/xterm/css/xterm.css", () => ({}));
const told = vi.hoisted(() => vi.fn());
vi.mock("../oplog/Notice", async (actual) => ({ ...(await actual<object>()), notifyError: told }));

import XtermHost, { disposeTerminal } from "./XtermHost";
import { leaveLabel, reachesWindow, terminalKey } from "./keys";

const clipboard = { writeText: vi.fn(), readText: vi.fn() };
const io = { ready: vi.fn(), input: vi.fn(), resize: vi.fn(), leave: vi.fn() };
const flush = () => new Promise<void>((r) => setTimeout(r, 0));

beforeEach(() => {
  vi.clearAllMocks();
  clipboard.writeText.mockResolvedValue(undefined);
  clipboard.readText.mockResolvedValue("git status");
  vi.stubGlobal("navigator", { ...navigator, clipboard });
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
});
afterEach(() => {
  disposeTerminal(1);
  cleanup();
  vi.unstubAllGlobals();
  setOsForTests("macos");
});

/** Shows the screen; returns the stand-in terminal and a spy on what reaches the window. */
function show() {
  render(<XtermHost repoId={1} io={io} />);
  const t = made.last!;
  const reached = vi.fn();
  window.addEventListener("keydown", reached);
  const press = (init: KeyboardEventInit) => {
    fireEvent.keyDown(t.textarea, init);
    fireEvent.keyUp(t.textarea, init);
  };
  return { t, reached, press, stop: () => window.removeEventListener("keydown", reached) };
}

test("macOS: keys without ⌘ are the shell's (Ctrl+K, Ctrl+Z, Ctrl+C included); ⌘ Esc leaves; ⌘K is the palette's; other ⌘ keys go on to the window", () => {
  const { t, reached, press, stop } = show();
  for (const k of [{ key: "k", ctrlKey: true }, { key: "z", ctrlKey: true }, { key: "c", ctrlKey: true }, { key: "Escape" }, { key: "E", ctrlKey: true, shiftKey: true }]) press(k);
  expect(t.sent).toEqual(["k", "z", "c", "Escape", "E"]);
  expect(reached).not.toHaveBeenCalled();
  press({ key: "Escape", metaKey: true });
  expect(io.leave).toHaveBeenCalledTimes(1);
  press({ key: "k", metaKey: true });
  expect(t.sent).toEqual(["k", "z", "c", "Escape", "E"]);
  expect(reached).toHaveBeenCalledTimes(2);
  press({ key: ",", metaKey: true });
  expect(t.sent).toEqual(["k", "z", "c", "Escape", "E", ","]);
  expect(reached).toHaveBeenCalledTimes(3);
  // No copy or paste of the terminal's own: the Edit menu's ⌘C and ⌘V do it.
  press({ key: "V", ctrlKey: true, shiftKey: true });
  press({ key: "Insert", shiftKey: true });
  expect(clipboard.readText).not.toHaveBeenCalled();
  stop();
  expect(leaveLabel()).toBe("⌘ Esc");
});

for (const which of ["windows", "linux"] as const) {
  test(`${which}: every key is the shell's (Ctrl+K, Ctrl+Z, Ctrl+C, Ctrl+V, Ctrl+Esc included) but the app's Ctrl+Shift chords`, () => {
    setOsForTests(which);
    const { t, reached, press, stop } = show();
    for (const k of [
      { key: "k", ctrlKey: true },
      { key: "z", ctrlKey: true },
      { key: "c", ctrlKey: true },
      { key: "v", ctrlKey: true },
      { key: "r", ctrlKey: true },
      { key: "Escape", ctrlKey: true },
      { key: "Escape" },
      { key: "k", metaKey: true },
      { key: "Escape", metaKey: true },
      { key: "Z", ctrlKey: true, shiftKey: true },
    ]) {
      press(k);
    }
    expect(t.sent).toEqual(["k", "z", "c", "v", "r", "Escape", "Escape", "k", "Escape", "Z"]);
    expect(reached).not.toHaveBeenCalled();
    expect(io.leave).not.toHaveBeenCalled();
    stop();
  });

  test(`${which}: Ctrl+Shift+E leaves, Ctrl+Shift+K goes to the window for the palette; neither reaches the shell`, () => {
    setOsForTests(which);
    const { t, reached, press, stop } = show();
    press({ key: "E", ctrlKey: true, shiftKey: true });
    expect(io.leave).toHaveBeenCalledTimes(1);
    expect(reached).not.toHaveBeenCalled();
    press({ key: "K", ctrlKey: true, shiftKey: true });
    expect(reached).toHaveBeenCalledTimes(1);
    expect(t.sent).toEqual([]);
    stop();
    expect(leaveLabel()).toBe("Ctrl+Shift+E");
  });

  test(`${which}: Ctrl+Shift+C copies the selection; Ctrl+Shift+V and Shift+Insert paste the clipboard into the shell`, async () => {
    setOsForTests(which);
    const { t, reached, press, stop } = show();
    press({ key: "C", ctrlKey: true, shiftKey: true });
    expect(clipboard.writeText).not.toHaveBeenCalled(); // nothing selected: nothing copied
    t.selection = "a1b2c3";
    press({ key: "C", ctrlKey: true, shiftKey: true });
    await flush();
    expect(clipboard.writeText).toHaveBeenCalledWith("a1b2c3");
    press({ key: "V", ctrlKey: true, shiftKey: true });
    await flush();
    press({ key: "Insert", shiftKey: true });
    await flush();
    expect(t.pasted).toEqual(["git status", "git status"]);
    expect(t.sent).toEqual([]);
    expect(reached).not.toHaveBeenCalled();
    // The browser's own paste is cancelled, so the text does not arrive twice.
    const paste = new KeyboardEvent("keydown", { key: "V", ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true });
    t.textarea.dispatchEvent(paste);
    expect(paste.defaultPrevented).toBe(true);
    await flush();
    stop();
  });

  test(`${which}: a clipboard that refuses is told`, async () => {
    setOsForTests(which);
    clipboard.readText.mockRejectedValue(new Error("denied"));
    clipboard.writeText.mockRejectedValue(new Error("denied"));
    const { t, press, stop } = show();
    t.selection = "x";
    press({ key: "C", ctrlKey: true, shiftKey: true });
    press({ key: "V", ctrlKey: true, shiftKey: true });
    await flush();
    await flush();
    expect(t.pasted).toEqual([]);
    expect(told.mock.calls.map(([e]) => (e as { message: string }).message)).toEqual([
      "Could not copy. Select the text and press Ctrl+C.",
      "Could not paste: the clipboard could not be read.",
    ]);
    stop();
  });
}

test("terminalKey and reachesWindow, per system", () => {
  expect(terminalKey({ key: "Escape", metaKey: true })).toBe("leave");
  expect(terminalKey({ key: "k", metaKey: true })).toBe("palette");
  expect(terminalKey({ key: "k", ctrlKey: true })).toBe("shell");
  expect(terminalKey({ key: "E", ctrlKey: true, shiftKey: true })).toBe("shell");
  expect(reachesWindow({ key: "a", metaKey: true })).toBe(true);
  expect(reachesWindow({ key: "a", ctrlKey: true })).toBe(false);
  setOsForTests("windows");
  expect(terminalKey({ key: "E", ctrlKey: true, shiftKey: true })).toBe("leave");
  expect(terminalKey({ key: "K", ctrlKey: true, shiftKey: true })).toBe("palette");
  expect(terminalKey({ key: "C", ctrlKey: true, shiftKey: true })).toBe("copy");
  expect(terminalKey({ key: "V", ctrlKey: true, shiftKey: true })).toBe("paste");
  expect(terminalKey({ key: "Insert", shiftKey: true })).toBe("paste");
  expect(terminalKey({ key: "Insert", shiftKey: true, ctrlKey: true })).toBe("shell");
  expect(terminalKey({ key: "K", ctrlKey: true, shiftKey: true, altKey: true })).toBe("shell");
  expect(terminalKey({ key: "Escape", metaKey: true })).toBe("shell");
  expect(reachesWindow({ key: "K", ctrlKey: true, shiftKey: true })).toBe(true);
  expect(reachesWindow({ key: "a", metaKey: true })).toBe(false);
  expect(reachesWindow({ key: "E", ctrlKey: true, shiftKey: true })).toBe(false);
});
