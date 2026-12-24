import { readFileSync } from "node:fs";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const commands = vi.hoisted(() => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  stepsList: vi.fn(() => Promise.resolve({ steps: [], target: { Nothing: { older: false } } })),
  undoPlan: vi.fn(() => Promise.resolve({ step: null, title: null, lines: [], commands: [], refusal: "Nothing to undo in this repository." })),
  undoRun: vi.fn(() => Promise.resolve(null)),
  undoCover: vi.fn(() => Promise.resolve({ undoable: true, reason: null })),
  settingsGet: vi.fn(),
  settingsSetTheme: vi.fn(),
  settingsSetGraphCommitLimit: vi.fn(),
  settingsSetMergeFastForward: vi.fn(),
  settingsSetPullMode: vi.fn(),
  settingsSetAutoFetchSeconds: vi.fn((seconds: number) => Promise.resolve(seconds === 0 ? 0 : Math.min(Math.max(seconds, 10), 3600))),
  promptCurrent: vi.fn(() => Promise.resolve([])),
  promptAnswer: vi.fn(() => Promise.resolve(null)),
  githubStatus: vi.fn(() => Promise.resolve({ set_up: false, connected: false, login: null, key_fingerprint: null, notice: null })),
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
  return { commands, events: { stepsChanged: { listen: () => Promise.resolve(() => {}) }, promptRequested: event("requested"), promptWithdrawn: event("withdrawn") } };
});

import { confirm } from "../confirm/confirm";
import { ConfirmDialog } from "../confirm/ConfirmDialog";
import { PromptLayer, resetPromptsForTests } from "../remotes/PromptDialog";
import { SettingsDialog } from "./SettingsDialog";
import { resetFastForwardForTests, startFastForward, useFastForward } from "./fastForward";
import { pullMode, resetPullModeForTests } from "./pullMode";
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
  commands.settingsGet.mockResolvedValue({ theme: "System", graph_commit_limit: 1000, merge_fast_forward: false });
  commands.settingsSetTheme.mockResolvedValue(null);
  commands.settingsSetGraphCommitLimit.mockResolvedValue(null);
  commands.settingsSetMergeFastForward.mockResolvedValue(null);
  resetTheme();
  resetFastForwardForTests();
  resetPullModeForTests();
  commands.settingsSetPullMode.mockResolvedValue(null);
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
  commands.settingsGet.mockResolvedValue({ theme: "Dark", graph_commit_limit: 1000, merge_fast_forward: false });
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
  const limit = screen.getByRole("textbox", { name: "Commits loaded per repository" });
  const apply = screen.getByRole("button", { name: "Apply" });
  const autoFetch = screen.getByRole("textbox", { name: "Fetch automatically every seconds" });
  const fastForward = screen.getByRole("checkbox", { name: "Fast-forward merges when possible" });
  const pull = screen.getByRole("radio", { name: "Pull (fast-forward if possible)" });
  expect(document.activeElement).toBe(system);
  fireEvent.keyDown(system, { key: "Tab" });
  expect(document.activeElement).toBe(limit);
  fireEvent.keyDown(limit, { key: "Tab" });
  expect(document.activeElement).toBe(apply);
  fireEvent.keyDown(apply, { key: "Tab" });
  expect(document.activeElement).toBe(autoFetch);
  fireEvent.keyDown(autoFetch, { key: "Tab" });
  expect(document.activeElement).toBe(fastForward);
  fireEvent.keyDown(fastForward, { key: "Tab" });
  expect(document.activeElement).toBe(pull);
  fireEvent.keyDown(pull, { key: "Tab" });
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

test("the commit limit field shows the saved limit and its range, and saves a new one", async () => {
  const report = vi.fn();
  render(<SettingsDialog onClose={() => {}} onError={report} />);
  await settle();
  const field = screen.getByRole("textbox", { name: "Commits loaded per repository" }) as HTMLInputElement;
  expect(field.value).toBe("1000");
  const hint = document.getElementById(field.getAttribute("aria-describedby")!.split(" ")[0])!;
  expect(hint.textContent).toContain(`${(100).toLocaleString()} to ${(100_000).toLocaleString()}`);

  fireEvent.change(field, { target: { value: "5000" } });
  fireEvent.submit(field.form!);
  await settle();
  expect(commands.settingsSetGraphCommitLimit).toHaveBeenCalledWith(5000);
  expect(screen.queryByRole("alert")).toBeNull();

  // The Apply button does the same.
  fireEvent.change(field, { target: { value: "100000" } });
  fireEvent.click(screen.getByRole("button", { name: "Apply" }));
  await settle();
  expect(commands.settingsSetGraphCommitLimit).toHaveBeenLastCalledWith(100_000);

  // A failed save is reported.
  commands.settingsSetGraphCommitLimit.mockRejectedValueOnce({ kind: "Io", message: "Could not save settings.", detail: null });
  fireEvent.change(field, { target: { value: "300" } });
  fireEvent.submit(field.form!);
  await settle();
  expect(report).toHaveBeenCalledWith(expect.objectContaining({ message: "Could not save settings." }));
});

test("an out-of-range commit limit is refused with a message and left as typed", async () => {
  render(<SettingsDialog onClose={() => {}} />);
  await settle();
  const field = screen.getByRole("textbox", { name: "Commits loaded per repository" }) as HTMLInputElement;
  const message = `Enter a whole number from ${(100).toLocaleString()} to ${(100_000).toLocaleString()}.`;
  for (const wrong of ["99", "100001", "lots", "250.5", "", "-200"]) {
    fireEvent.change(field, { target: { value: wrong } });
    fireEvent.submit(field.form!);
    await settle();
    expect(screen.getByRole("alert").textContent).toBe(message);
    expect(field.value).toBe(wrong);
    expect(field.getAttribute("aria-invalid")).toBe("true");
  }
  expect(commands.settingsSetGraphCommitLimit).not.toHaveBeenCalled();
  // Corrected, the message goes.
  fireEvent.change(field, { target: { value: "2000" } });
  fireEvent.submit(field.form!);
  await settle();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(commands.settingsSetGraphCommitLimit).toHaveBeenCalledWith(2000);
});

const HELP =
  "Off: a merge always makes a merge commit, so the merged branch stays visible in the history. On: when the current branch has nothing of its own, it just moves forward.";

test("the fast-forward checkbox shows the saved setting, with its label and help, and saves a change", async () => {
  const report = vi.fn();
  render(<SettingsDialog onClose={() => {}} onError={report} />);
  await settle();
  const box = screen.getByRole("checkbox", { name: "Fast-forward merges when possible" }) as HTMLInputElement;
  expect(box.type).toBe("checkbox");
  expect(box.checked).toBe(false);
  expect(box.labels?.[0]?.textContent).toBe("Fast-forward merges when possible");
  expect(document.getElementById(box.getAttribute("aria-describedby")!)!.textContent).toBe(HELP);

  // Checked once the core has saved it.
  let saved!: () => void;
  commands.settingsSetMergeFastForward.mockReturnValueOnce(new Promise<null>((r) => (saved = () => r(null))));
  fireEvent.click(box);
  expect(commands.settingsSetMergeFastForward).toHaveBeenCalledWith(true);
  expect(box.checked).toBe(false);
  await act(async () => saved());
  await settle();
  expect(box.checked).toBe(true);

  // A failed save changes nothing and is reported.
  commands.settingsSetMergeFastForward.mockRejectedValueOnce({ kind: "Io", message: "Could not save settings.", detail: null });
  fireEvent.click(box);
  await settle();
  expect(commands.settingsSetMergeFastForward).toHaveBeenLastCalledWith(false);
  expect(box.checked).toBe(true);
  expect(report).toHaveBeenCalledWith(expect.objectContaining({ message: "Could not save settings." }));
});

test("the fast-forward checkbox is checked when the saved setting is on", async () => {
  commands.settingsGet.mockResolvedValue({ theme: "System", graph_commit_limit: 1000, merge_fast_forward: true });
  render(<SettingsDialog onClose={() => {}} />);
  await settle();
  expect((screen.getByRole("checkbox", { name: "Fast-forward merges when possible" }) as HTMLInputElement).checked).toBe(true);
});

test("the fast-forward setting read at launch is held; a choice made before the read answers wins", async () => {
  let seen: boolean[] = [];
  function Probe() {
    seen.push(useFastForward());
    return null;
  }
  render(<Probe />);
  commands.settingsGet.mockResolvedValue({ theme: "System", graph_commit_limit: 1000, merge_fast_forward: true });
  startFastForward(vi.fn());
  await settle();
  expect(seen.at(-1)).toBe(true);
  // A read started before a choice never undoes it.
  seen = [];
  let answer!: (s: unknown) => void;
  commands.settingsGet.mockReturnValueOnce(new Promise((r) => (answer = r)));
  startFastForward(vi.fn());
  const { chooseFastForward } = await import("./fastForward");
  chooseFastForward(false, vi.fn());
  await settle();
  await act(async () => answer({ theme: "System", graph_commit_limit: 1000, merge_fast_forward: true }));
  await settle();
  expect(seen.at(-1)).toBe(false);
});

test("Default pull offers the three pulls, shows the saved one, and saves a choice once the core has", async () => {
  commands.settingsGet.mockResolvedValue({ theme: "System", graph_commit_limit: 1000, merge_fast_forward: false, pull_mode: "FfOnly" });
  const report = vi.fn();
  render(<SettingsDialog onClose={() => {}} onError={report} />);
  await settle();
  const group = screen.getByRole("group", { name: "Default pull" });
  const radios = within(group).getAllByRole("radio") as HTMLInputElement[];
  expect(radios.map((r) => r.labels?.[0]?.textContent)).toEqual(["Pull (fast-forward if possible)", "Pull (fast-forward only)", "Pull (rebase)"]);
  expect(radios.map((r) => r.checked)).toEqual([false, true, false]);

  let saved!: () => void;
  commands.settingsSetPullMode.mockReturnValueOnce(new Promise<null>((r) => (saved = () => r(null))));
  fireEvent.click(radios[2]);
  expect(commands.settingsSetPullMode).toHaveBeenCalledExactlyOnceWith("Rebase");
  expect(pullMode()).toBe("FfOnly");
  await act(async () => saved());
  await settle();
  expect(pullMode()).toBe("Rebase");
  expect(radios[2].checked).toBe(true);

  // A failed save changes nothing and is reported.
  commands.settingsSetPullMode.mockRejectedValueOnce({ kind: "Io", message: "Could not save settings.", detail: null });
  fireEvent.click(radios[0]);
  await settle();
  expect(pullMode()).toBe("Rebase");
  expect(report).toHaveBeenCalledWith(expect.objectContaining({ message: "Could not save settings." }));
});

test("the saved pull is read at launch in the fast-forward's one read; a choice made before the read answers wins", async () => {
  commands.settingsGet.mockResolvedValue({ theme: "System", graph_commit_limit: 1000, merge_fast_forward: false, pull_mode: "Rebase" });
  startFastForward(vi.fn());
  expect(commands.settingsGet).toHaveBeenCalledTimes(1);
  await settle();
  expect(pullMode()).toBe("Rebase");
  let answer!: (s: unknown) => void;
  commands.settingsGet.mockReturnValueOnce(new Promise((r) => (answer = r)));
  startFastForward(vi.fn());
  const { choosePullMode } = await import("./pullMode");
  choosePullMode("FfOnly", vi.fn());
  await settle();
  await act(async () => answer({ theme: "System", graph_commit_limit: 1000, merge_fast_forward: false, pull_mode: "Rebase" }));
  await settle();
  expect(pullMode()).toBe("FfOnly");
});

const AUTO_FETCH_HELP = "0 turns it off. A background fetch never asks for a password and never interrupts what you are doing.";

test("the auto fetch field reads Fetch automatically every N seconds, with its help, and saves what the core keeps", async () => {
  commands.settingsGet.mockResolvedValue({ theme: "System", graph_commit_limit: 1000, merge_fast_forward: false, auto_fetch_seconds: 60 });
  const report = vi.fn();
  render(<SettingsDialog onClose={() => {}} onError={report} />);
  await settle();
  const field = screen.getByRole("textbox", { name: "Fetch automatically every seconds" }) as HTMLInputElement;
  expect(field.value).toBe("60");
  expect(field.closest("form")!.textContent).toContain("Fetch automatically every");
  expect(field.closest("form")!.textContent).toContain("seconds");
  expect(document.getElementById(field.getAttribute("aria-describedby")!.split(" ")[0])!.textContent).toBe(AUTO_FETCH_HELP);

  fireEvent.change(field, { target: { value: "0" } });
  fireEvent.submit(field.form!);
  await settle();
  expect(commands.settingsSetAutoFetchSeconds).toHaveBeenLastCalledWith(0);
  expect(field.value).toBe("0");

  // Kept between 10 and 3600: the field shows what the core saved.
  fireEvent.change(field, { target: { value: "5" } });
  fireEvent.blur(field);
  await settle();
  expect(commands.settingsSetAutoFetchSeconds).toHaveBeenLastCalledWith(5);
  expect(field.value).toBe("10");
  fireEvent.change(field, { target: { value: "99999999999" } });
  fireEvent.submit(field.form!);
  await settle();
  expect(commands.settingsSetAutoFetchSeconds).toHaveBeenLastCalledWith(3600);
  expect(field.value).toBe("3600");

  // Not a whole number: refused in words, left as typed, nothing saved.
  const calls = commands.settingsSetAutoFetchSeconds.mock.calls.length;
  fireEvent.change(field, { target: { value: "soon" } });
  fireEvent.submit(field.form!);
  await settle();
  expect(screen.getByRole("alert").textContent).toBe("Enter a whole number of seconds: 0, or from 10 to 3600.");
  expect(field.value).toBe("soon");
  expect(commands.settingsSetAutoFetchSeconds.mock.calls.length).toBe(calls);

  commands.settingsSetAutoFetchSeconds.mockRejectedValueOnce({ kind: "Io", message: "Could not save settings.", detail: null });
  fireEvent.change(field, { target: { value: "120" } });
  fireEvent.submit(field.form!);
  await settle();
  expect(report).toHaveBeenCalledWith(expect.objectContaining({ message: "Could not save settings." }));
});
