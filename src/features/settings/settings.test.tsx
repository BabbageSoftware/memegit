import { readFileSync } from "node:fs";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const commands = vi.hoisted(() => ({
  settingsGet: vi.fn(),
  settingsSetTheme: vi.fn(),
  promptCurrent: vi.fn(() => Promise.resolve([])),
  promptAnswer: vi.fn(() => Promise.resolve(null)),
}));
type Listener = (e: { payload: unknown }) => void;
const prompts = vi.hoisted(() => ({ map: new Map<string, Listener[]>() }));
vi.mock("../../ipc/bindings", () => {
  const event = (name: string) => ({
    listen: (cb: Listener) => {
      prompts.map.set(name, [...(prompts.map.get(name) ?? []), cb]);
      return Promise.resolve(() => prompts.map.set(name, (prompts.map.get(name) ?? []).filter((l) => l !== cb)));
    },
  });
  return { commands, events: { promptRequested: event("requested"), promptWithdrawn: event("withdrawn") } };
});

import { confirm } from "../confirm/confirm";
import { ConfirmDialog } from "../confirm/ConfirmDialog";
import { PromptLayer, resetPromptsForTests } from "../remotes/PromptDialog";
import { SettingsDialog } from "./SettingsDialog";
import { chooseTheme, resetTheme, startTheme } from "./theme";

/** A stand-in for the OS theme as the web view sees it. */
let osDark = false;
let osListeners: (() => void)[] = [];
function setOsDark(dark: boolean) {
  osDark = dark;
  for (const l of osListeners) l();
}

const settle = () => act(async () => void (await new Promise((r) => setTimeout(r, 0))));
const theme = () => document.documentElement.dataset.theme;

beforeEach(() => {
  vi.clearAllMocks();
  osDark = false;
  osListeners = [];
  vi.stubGlobal("matchMedia", (query: string) => ({
    media: query,
    get matches() {
      return query === "(prefers-color-scheme: dark)" && osDark;
    },
    addEventListener: (_: string, cb: () => void) => osListeners.push(cb),
    removeEventListener: (_: string, cb: () => void) => (osListeners = osListeners.filter((l) => l !== cb)),
  }));
  commands.settingsGet.mockResolvedValue({ theme: "System" });
  commands.settingsSetTheme.mockResolvedValue(null);
  resetTheme();
  delete document.documentElement.dataset.theme;
});
afterEach(() => {
  cleanup();
  resetTheme();
  vi.unstubAllGlobals();
});

test("choosing Dark sets data-theme and persists it", async () => {
  const report = vi.fn();
  startTheme(report);
  await settle();
  expect(theme()).toBe("light");

  const opener = document.createElement("button");
  document.body.append(opener);
  opener.focus();
  const onClose = vi.fn();
  render(<SettingsDialog onClose={onClose} onError={report} />);
  const system = screen.getByRole("radio", { name: "System" }) as HTMLInputElement;
  const dark = screen.getByRole("radio", { name: "Dark" }) as HTMLInputElement;
  expect(system.checked).toBe(true);
  expect(document.activeElement).toBe(system);

  fireEvent.click(dark);
  await settle();
  expect(commands.settingsSetTheme).toHaveBeenCalledWith("Dark");
  expect(theme()).toBe("dark");
  expect(dark.checked).toBe(true);
  // The OS theme no longer matters.
  setOsDark(false);
  expect(theme()).toBe("dark");

  // A failed save changes nothing and is reported.
  commands.settingsSetTheme.mockRejectedValueOnce({ kind: "Io", message: "Could not save settings.", detail: null });
  fireEvent.click(screen.getByRole("radio", { name: "Light" }));
  await settle();
  expect(theme()).toBe("dark");
  expect(report).toHaveBeenCalledWith(expect.objectContaining({ message: "Could not save settings." }));
  expect(report).toHaveBeenCalledTimes(1);
  opener.remove();
});

test("a saved theme read at launch is applied", async () => {
  commands.settingsGet.mockResolvedValue({ theme: "Dark" });
  startTheme(vi.fn());
  await settle();
  expect(theme()).toBe("dark");
});

test("System follows a change of the OS theme", async () => {
  startTheme(vi.fn());
  await settle();
  expect(theme()).toBe("light");
  setOsDark(true);
  expect(theme()).toBe("dark");
  setOsDark(false);
  expect(theme()).toBe("light");

  // An explicit choice stops following; choosing System again resumes.
  chooseTheme("Light", vi.fn());
  await settle();
  setOsDark(true);
  expect(theme()).toBe("light");
  chooseTheme("System", vi.fn());
  await settle();
  expect(theme()).toBe("dark");
});

test("the settings dialog traps Tab, closes on Escape, restores focus and is inert under a confirmation", async () => {
  startTheme(vi.fn());
  await settle();
  const opener = document.createElement("button");
  opener.textContent = "Settings";
  document.body.append(opener);
  opener.focus();
  const onClose = vi.fn();
  const { rerender } = render(
    <>
      <ConfirmDialog />
      <SettingsDialog onClose={onClose} />
    </>,
  );
  const system = screen.getByRole("radio", { name: "System" });
  const close = screen.getByRole("button", { name: "Close" });
  expect(document.activeElement).toBe(system);
  fireEvent.keyDown(system, { key: "Tab" });
  expect(document.activeElement).toBe(close);
  fireEvent.keyDown(close, { key: "Tab" });
  expect(document.activeElement).toBe(system);
  fireEvent.keyDown(system, { key: "Tab", shiftKey: true });
  expect(document.activeElement).toBe(close);

  // A confirmation above: the settings dialog takes no key and no press.
  let answered: boolean | null = null;
  act(() => void confirm({ title: "Drop stash", body: "b", action: "Drop", danger: true }).then((a) => (answered = a)));
  const dialog = screen.getByRole("dialog", { hidden: true });
  expect(dialog.closest("[inert]")).not.toBeNull();
  fireEvent.keyDown(dialog, { key: "Escape" });
  expect(onClose).not.toHaveBeenCalled();
  // The confirmation's own Escape answers it, not the settings dialog.
  fireEvent.keyDown(screen.getByRole("alertdialog"), { key: "Escape" });
  await settle();
  expect(answered).toBe(false);
  expect(onClose).not.toHaveBeenCalled();
  expect(screen.getByRole("dialog").closest("[inert]")).toBeNull();

  fireEvent.keyDown(screen.getByRole("radio", { name: "System" }), { key: "Escape" });
  expect(onClose).toHaveBeenCalledTimes(1);
  rerender(<ConfirmDialog />);
  expect(document.activeElement).toBe(opener);
  opener.remove();
});

test("both themes define every colour variable", () => {
  const css = readFileSync(`${process.cwd()}/src/styles/theme.css`, "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const block = (selector: string) => {
    const at = css.indexOf(selector);
    expect(at).toBeGreaterThanOrEqual(0);
    const body = css.slice(css.indexOf("{", at) + 1, css.indexOf("}", at));
    return new Set([...body.matchAll(/(--[\w-]+)\s*:/g)].map((m) => m[1]));
  };
  const light = block(':root[data-theme="light"]');
  const dark = block(':root[data-theme="dark"]');
  expect([...light].sort()).toEqual([...dark].sort());
  expect(light.size).toBeGreaterThan(10);

  // Every theme variable a rule reads is defined by both themes, or derived from them
  // in the shared block.
  const shared = block(":root {");
  const used = new Set([...css.matchAll(/var\((--mg-[\w-]+)\)/g)].map((m) => m[1]));
  for (const name of used) expect(light.has(name) || shared.has(name), name).toBe(true);
  expect(used.has("--mg-danger")).toBe(true);
});

test("the settings dialog is inert under a credential prompt and under its withdrawn notice", async () => {
  startTheme(vi.fn());
  await settle();
  resetPromptsForTests();
  const onClose = vi.fn();
  render(
    <>
      <SettingsDialog onClose={onClose} />
      <PromptLayer />
    </>,
  );
  await settle();
  const settings = () => screen.getByRole("dialog", { name: "Settings", hidden: true });
  const emit = async (name: string, payload: unknown) => {
    await act(async () => (prompts.map.get(name) ?? []).forEach((l) => l({ payload })));
    await settle();
  };
  await emit("requested", {
    prompt_id: 1,
    text: "Password for 'https://git.example.com': ",
    secret: true,
    context: { op_id: null, operation: "Fetch", asker: { kind: "Repository", id: 1, name: "app" } },
  });
  expect(settings().closest("[inert]")).not.toBeNull();
  fireEvent.keyDown(settings(), { key: "Escape" });
  fireEvent.keyDown(screen.getByRole("radio", { name: "Dark", hidden: true }), { key: " " });
  expect(onClose).not.toHaveBeenCalled();
  expect(commands.settingsSetTheme).not.toHaveBeenCalled();

  // Withdrawn, the prompt stays as a notice above: still inert.
  await emit("withdrawn", { prompt_id: 1 });
  expect(screen.getByText(/no longer needs this/)).toBeTruthy();
  expect(settings().closest("[inert]")).not.toBeNull();
  fireEvent.keyDown(settings(), { key: "Escape" });
  expect(onClose).not.toHaveBeenCalled();

  // Closed: the settings dialog takes keys again, focus on the chosen theme.
  const notice = screen.getByText(/no longer needs this/).closest("form")!;
  fireEvent.click(within(notice).getByRole("button", { name: "Close" }), { detail: 1 });
  await settle();
  expect(settings().closest("[inert]")).toBeNull();
  expect(document.activeElement).toBe(screen.getByRole("radio", { name: "System" }));
  fireEvent.keyDown(settings(), { key: "Escape" });
  expect(onClose).toHaveBeenCalledTimes(1);
});
