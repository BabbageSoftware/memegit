/**
 * The terminal as a member of the bottom panel, with the real `XtermHost` over a
 * stand-in for xterm.js (which needs a real browser): switching members keeps the
 * session and its screen, a hidden screen is never fitted, focus goes in when it is
 * chosen, its keys stay in it, it is inert under every layer above, and it follows the
 * theme.
 */
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const commands = await vi.hoisted(async () => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  ...(await import("../../test/steps")).stepsStandIns(),
  termOpen: vi.fn(),
  termWrite: vi.fn(),
  termResize: vi.fn(),
  termClose: vi.fn(),
  termAck: vi.fn(),
  oplogList: vi.fn(),
  settingsGet: vi.fn(),
  settingsSetTheme: vi.fn(),
  promptCurrent: vi.fn(() => Promise.resolve([])),
  promptAnswer: vi.fn(() => Promise.resolve(null)),
  githubStatus: vi.fn(() => Promise.resolve({ set_up: false, connected: false, login: null, key_fingerprint: null, notice: null })),
}));
type Listener = (e: { payload: unknown }) => void;
const events = vi.hoisted(() => ({ map: new Map<string, Listener[]>() }));
vi.mock("../../ipc/bindings", () => {
  const event = (name: string) => ({
    listen: (cb: Listener) => {
      events.map.set(name, [...(events.map.get(name) ?? []), cb]);
      return Promise.resolve(() => events.map.set(name, (events.map.get(name) ?? []).filter((l) => l !== cb)));
    },
  });
  return {
    commands,
    events: { stepsChanged: { listen: () => Promise.resolve(() => {}) }, promptRequested: event("requested"), promptWithdrawn: event("withdrawn"), opLogAdded: event("oplog") },
  };
});

const channels = vi.hoisted(() => [] as { onmessage: (m: ArrayBuffer) => void }[]);
vi.mock("@tauri-apps/api/core", () => ({
  Channel: class {
    onmessage: (m: ArrayBuffer) => void = () => {};
    constructor() {
      channels.push(this);
    }
  },
}));

/** Each stand-in terminal made, newest last. Its screen is 10 px a column, 20 px a row. */
const made = vi.hoisted(
  () =>
    [] as {
      options: Record<string, unknown>;
      cols: number;
      rows: number;
      textarea: HTMLTextAreaElement | null;
      fits: number;
      written: number[];
      themes: unknown[];
    }[],
);
vi.mock("@xterm/xterm", () => ({
  Terminal: class {
    cols = 80;
    rows = 24;
    textarea: HTMLTextAreaElement | null = null;
    fits = 0;
    written: number[] = [];
    themes: unknown[] = [];
    private resized: ((s: { cols: number; rows: number }) => void)[] = [];
    private data: ((d: string) => void)[] = [];
    options: Record<string, unknown>;
    constructor(options: Record<string, unknown>) {
      const self = this;
      const stored: Record<string, unknown> = { ...options };
      this.themes.push(options.theme);
      this.options = new Proxy(stored, {
        set(target, key, value) {
          target[key as string] = value;
          if (key === "theme") self.themes.push(value);
          return true;
        },
      });
      made.push(this);
    }
    open(element: HTMLElement) {
      this.textarea = document.createElement("textarea");
      this.textarea.addEventListener("keydown", (e) => {
        if (!e.metaKey) for (const d of this.data) d(e.key);
      });
      element.append(this.textarea);
    }
    write(bytes: Uint8Array, done: () => void) {
      this.written.push(...bytes);
      done();
    }
    focus() {
      this.textarea?.focus();
    }
    loadAddon(addon: { activate: (t: unknown) => void }) {
      addon.activate(this);
    }
    onData(cb: (d: string) => void) {
      this.data.push(cb);
    }
    onBinary() {}
    onResize(cb: (s: { cols: number; rows: number }) => void) {
      this.resized.push(cb);
    }
    attachCustomKeyEventHandler() {}
    dispose() {}
    resize(cols: number, rows: number) {
      if (cols === this.cols && rows === this.rows) return;
      this.cols = cols;
      this.rows = rows;
      for (const r of this.resized) r({ cols, rows });
    }
  },
}));
vi.mock("@xterm/addon-fit", () => ({
  FitAddon: class {
    term: { textarea: HTMLElement | null; fits: number; resize: (c: number, r: number) => void } | null = null;
    activate(t: never) {
      this.term = t;
    }
    // What the real one does: size the screen to its element, whatever that is.
    fit() {
      const t = this.term!;
      const element = t.textarea!.parentElement!;
      t.fits++;
      t.resize(Math.floor(element.clientWidth / 10), Math.floor(element.clientHeight / 20));
    }
  },
}));
vi.mock("@xterm/xterm/css/xterm.css", () => ({}));

import { confirm } from "../confirm/confirm";
import { ConfirmDialog } from "../confirm/ConfirmDialog";
import { BottomPanel } from "../layout/BottomPanel";
import { chooseMember, resetBottomPanel } from "../layout/panelState";
import { PromptLayer, resetPromptsForTests } from "../remotes/PromptDialog";
import { SettingsDialog } from "../settings/SettingsDialog";
import { resetTheme, startTheme } from "../settings/theme";
import { closeTerminal } from "./sessions";
import { setOsForTests } from "../../platform";

/** The window's size as the panel's elements see it: 0 for anything off the page. */
let width = 400;
const height = 200;
let observers: ResizeObserverCallback[] = [];
let osDark = false;
let osListeners: (() => void)[] = [];

const settle = () => act(async () => void (await new Promise((r) => setTimeout(r, 0))));
const button = (name: string) => screen.getByRole("button", { name });
const pressed = (name: string) => button(name).getAttribute("aria-pressed") === "true";
const term = () => made[made.length - 1];

beforeEach(() => {
  vi.clearAllMocks();
  made.length = 0;
  channels.length = 0;
  observers = [];
  width = 400;
  osDark = false;
  osListeners = [];
  events.map.clear();
  resetBottomPanel();
  resetPromptsForTests();
  resetTheme();
  delete document.documentElement.dataset.theme;
  commands.termOpen.mockResolvedValue(7);
  commands.termWrite.mockResolvedValue(true);
  commands.termResize.mockResolvedValue(true);
  commands.termClose.mockResolvedValue(null);
  commands.termAck.mockResolvedValue(null);
  commands.oplogList.mockResolvedValue([]);
  commands.settingsGet.mockResolvedValue({ theme: "System" });
  commands.settingsSetTheme.mockResolvedValue(null);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockImplementation(function (this: HTMLElement) {
    return this.isConnected ? width : 0;
  });
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockImplementation(function (this: HTMLElement) {
    return this.isConnected ? height : 0;
  });
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(private cb: ResizeObserverCallback) {}
      observe() {
        observers.push(this.cb);
      }
      disconnect() {
        observers = observers.filter((o) => o !== this.cb);
      }
      unobserve() {}
    },
  );
  vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => setTimeout(() => cb(0), 0) as unknown as number);
  vi.stubGlobal("cancelAnimationFrame", (id: number) => clearTimeout(id));
  vi.stubGlobal("matchMedia", (query: string) => ({
    media: query,
    get matches() {
      return query === "(prefers-color-scheme: dark)" && osDark;
    },
    addEventListener: (_: string, cb: () => void) => osListeners.push(cb),
    removeEventListener: (_: string, cb: () => void) => (osListeners = osListeners.filter((l) => l !== cb)),
  }));
  // Theme tokens the terminal's colours are read from; `black` differs by theme.
  document.documentElement.style.setProperty("--mg-border", "#111111");
  document.documentElement.style.setProperty("--mg-fg", "#eeeeee");
});
afterEach(() => {
  closeTerminal(1);
  closeTerminal(2);
  cleanup();
  resetTheme();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

/** Renders tab 1's bottom panel and shows its terminal from the strip. */
async function showTerminal() {
  render(<BottomPanel repoId={1} />);
  button("Terminal").focus();
  fireEvent.click(button("Terminal"));
  await waitFor(() => expect(commands.termOpen).toHaveBeenCalledTimes(1));
  await settle(); // the session id is in
}

test("the terminal's code loads, and its shell starts, only when the terminal is first shown", async () => {
  render(<BottomPanel repoId={1} />);
  await settle();
  expect(made).toHaveLength(0);
  expect(commands.termOpen).not.toHaveBeenCalled();
  fireEvent.click(button("Operation log"));
  await settle();
  expect(made).toHaveLength(0);
  expect(commands.termOpen).not.toHaveBeenCalled();

  fireEvent.click(button("Terminal"));
  await waitFor(() => expect(commands.termOpen).toHaveBeenCalledTimes(1));
  expect(made).toHaveLength(1);
  expect(commands.termOpen).toHaveBeenCalledWith(1, 40, 10, expect.anything());
});

test("switching members or collapsing keeps the session, its screen and its acknowledgements", async () => {
  await showTerminal();
  const first = term();
  act(() => channels[0].onmessage(new Uint8Array([104, 105]).buffer));
  await waitFor(() => expect(commands.termAck).toHaveBeenLastCalledWith(7, 2));

  fireEvent.click(button("Operation log"));
  await settle();
  expect(pressed("Operation log")).toBe(true);
  expect(screen.queryByRole("region", { name: "Terminal" })).toBeNull();
  // A build still running prints while the log is shown: all of it is taken and acknowledged.
  act(() => channels[0].onmessage(new Uint8Array([33, 33, 33]).buffer));
  await waitFor(() => expect(commands.termAck).toHaveBeenLastCalledWith(7, 3));

  fireEvent.click(button("Collapse the bottom panel"));
  act(() => channels[0].onmessage(new Uint8Array([10]).buffer));
  await waitFor(() => expect(commands.termAck).toHaveBeenLastCalledWith(7, 1));

  fireEvent.click(button("Expand the bottom panel"));
  fireEvent.click(button("Terminal"));
  await settle();
  expect(screen.getByRole("region", { name: "Terminal" })).toBeTruthy();
  expect(made).toHaveLength(1);
  expect(term()).toBe(first);
  expect(first.written).toEqual([104, 105, 33, 33, 33, 10]);
  expect(commands.termOpen).toHaveBeenCalledTimes(1);
  expect(commands.termClose).not.toHaveBeenCalled();
});

test("a hidden terminal is never fitted to nothing, and is fitted again when shown", async () => {
  await showTerminal();
  expect(term().cols).toBe(40);
  const fits = term().fits;

  fireEvent.click(button("Operation log"));
  await settle();
  // The window changes while the terminal is hidden; nothing it observed is still watched.
  width = 600;
  for (const o of observers) o([], {} as ResizeObserver);
  await settle();
  expect(term().fits).toBe(fits);
  expect(commands.termResize).not.toHaveBeenCalledWith(7, 0, expect.anything());
  expect(commands.termResize).not.toHaveBeenCalledWith(7, expect.anything(), 0);

  fireEvent.click(button("Terminal"));
  await settle();
  expect(term().fits).toBe(fits + 1);
  expect(commands.termResize).toHaveBeenLastCalledWith(7, 60, 10);
});

test("choosing the terminal puts focus in it, and its keys stay in it", async () => {
  await showTerminal();
  expect(document.activeElement).toBe(term().textarea);

  const reached = vi.fn();
  window.addEventListener("keydown", reached);
  fireEvent.keyDown(term().textarea!, { key: "Escape" });
  fireEvent.keyDown(term().textarea!, { key: "Enter" });
  fireEvent.keyDown(term().textarea!, { key: "f" });
  expect(reached).not.toHaveBeenCalled();
  await waitFor(() => expect(commands.termWrite).toHaveBeenCalled());
  // ⌘ combinations are the app's.
  fireEvent.keyDown(term().textarea!, { key: ",", metaKey: true });
  expect(reached).toHaveBeenCalledTimes(1);
  window.removeEventListener("keydown", reached);

  // Shown again from the strip, focus goes in again.
  fireEvent.click(button("Operation log"));
  button("Terminal").focus();
  fireEvent.click(button("Terminal"));
  await settle();
  expect(document.activeElement).toBe(term().textarea);
});

test("the strip has the terminal and the operation log; a tab with nothing chosen shows only the strip and starts no shell", async () => {
  const { container } = render(<BottomPanel repoId={1} />);
  await settle();
  expect(screen.getAllByRole("button", { pressed: false }).map((b) => b.textContent)).toEqual(["Terminal", "Operation log"]);
  expect(screen.queryByRole("button", { name: "Diff" })).toBeNull();
  expect(container.firstElementChild!.children).toHaveLength(1);
  expect(commands.termOpen).not.toHaveBeenCalled();
  // The operation log still shows when chosen, and the terminal after it.
  act(() => chooseMember("oplog", 1));
  await settle();
  expect(pressed("Operation log")).toBe(true);
  fireEvent.click(button("Terminal"));
  await waitFor(() => expect(commands.termOpen).toHaveBeenCalledTimes(1));
  expect(screen.getByRole("region", { name: "Terminal" })).toBeTruthy();
});

test("each tab chooses its own member: showing one tab's terminal starts no shell in another", async () => {
  await showTerminal();
  cleanup();
  render(<BottomPanel repoId={2} />);
  await settle();
  expect(pressed("Terminal")).toBe(false);
  expect(pressed("Operation log")).toBe(false);
  expect(commands.termOpen).toHaveBeenCalledTimes(1);
  cleanup();
  render(<BottomPanel repoId={1} />);
  await settle();
  expect(pressed("Terminal")).toBe(true);
  expect(commands.termOpen).toHaveBeenCalledTimes(1);
});

test("choosing a theme in the settings re-themes an open terminal, and so does System following the OS", async () => {
  startTheme(vi.fn());
  await settle();
  expect(document.documentElement.dataset.theme).toBe("light");
  await showTerminal();
  const black = () => (term().themes[term().themes.length - 1] as { black: string }).black;
  expect(black()).toBe("#eeeeee");

  const { unmount } = render(<SettingsDialog onClose={() => {}} />);
  fireEvent.click(screen.getByRole("button", { name: "Appearance" }));
  fireEvent.click(screen.getByRole("radio", { name: "Dark" }));
  await settle();
  expect(commands.settingsSetTheme).toHaveBeenCalledWith("Dark");
  expect(document.documentElement.dataset.theme).toBe("dark");
  expect(black()).toBe("#111111");

  fireEvent.click(screen.getByRole("radio", { name: "System" }));
  await settle();
  expect(black()).toBe("#eeeeee");
  unmount();

  act(() => {
    osDark = true;
    for (const l of osListeners) l();
  });
  await settle();
  expect(document.documentElement.dataset.theme).toBe("dark");
  expect(black()).toBe("#111111");
});

test("a terminal shown with no room is not fitted until it has some", async () => {
  width = 0;
  await showTerminal();
  expect(term().fits).toBe(0);
  expect(commands.termOpen).toHaveBeenCalledWith(1, 80, 24, expect.anything());
  width = 300;
  for (const o of observers) o([], {} as ResizeObserver);
  await settle();
  expect(term().fits).toBe(1);
  expect(commands.termResize).toHaveBeenLastCalledWith(7, 30, 10);
  expect(commands.termResize).not.toHaveBeenCalledWith(7, 0, expect.anything());
});

/** Whether the terminal's input is inside an inert subtree. */
const inert = () => term().textarea!.closest("[inert]") !== null;

test("the terminal takes no key under the settings dialog", async () => {
  startTheme(vi.fn());
  await showTerminal();
  expect(inert()).toBe(false);
  const { unmount } = render(<SettingsDialog onClose={() => {}} />);
  await settle();
  expect(inert()).toBe(true);
  expect(document.activeElement).not.toBe(term().textarea);
  unmount();
  await settle();
  expect(inert()).toBe(false);
});

test("the terminal takes no key under a confirmation, and has focus again when it closes", async () => {
  await showTerminal();
  expect(document.activeElement).toBe(term().textarea);
  render(<ConfirmDialog />);
  let answered: boolean | null = null;
  act(() => void confirm({ title: "Drop stash", body: "b", action: "Drop", danger: true }).then((a) => (answered = a)));
  await settle();
  expect(inert()).toBe(true);
  // A key aimed at the terminal under the layer reaches neither the shell nor the dialog.
  const written = commands.termWrite.mock.calls.length;
  fireEvent.keyDown(term().textarea!, { key: "y" });
  fireEvent.keyDown(term().textarea!, { key: "Escape" });
  await settle();
  expect(commands.termWrite.mock.calls.length).toBe(written);
  expect(answered).toBe(null);
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await settle();
  expect(answered).toBe(false);
  expect(inert()).toBe(false);
  expect(document.activeElement).toBe(term().textarea);
});

test("the terminal takes no key under a credential prompt, nor under its withdrawn notice", async () => {
  await showTerminal();
  render(<PromptLayer />);
  await settle();
  const emit = async (name: string, payload: unknown) => {
    await act(async () => (events.map.get(name) ?? []).forEach((l) => l({ payload })));
    await settle();
  };
  // The terminal has focus as the prompt comes up; the prompt takes it.
  term().textarea!.focus();
  await emit("requested", {
    prompt_id: 1,
    text: "Password for 'https://git.example.com': ",
    secret: true,
    context: { op_id: null, operation: "Fetch", asker: { kind: "Repository", id: 1, name: "app" } },
  });
  expect(inert()).toBe(true);
  expect(document.activeElement).not.toBe(term().textarea);
  await emit("withdrawn", { prompt_id: 1 });
  expect(screen.getByText(/no longer needs this/)).toBeTruthy();
  expect(inert()).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "Close" }), { detail: 1 });
  await settle();
  expect(inert()).toBe(false);
});

test("the panel names the key that leaves the terminal: ⌘ Esc on macOS, Ctrl+Shift+E on Windows and Linux", async () => {
  await showTerminal();
  expect(screen.getByText("⌘ Esc leaves the terminal")).toBeTruthy();
  cleanup();
  for (const which of ["windows", "linux"] as const) {
    setOsForTests(which);
    try {
      render(<BottomPanel repoId={1} />);
      await settle();
      expect(screen.getByText("Ctrl+Shift+E leaves the terminal")).toBeTruthy();
      cleanup();
    } finally {
      setOsForTests("macos");
    }
  }
});
