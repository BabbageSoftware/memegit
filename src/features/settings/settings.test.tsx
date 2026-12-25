// The settings dialog with the core mocked: its sections and their entries, the theme, the
// `General` rows (the commit limit, auto fetch, fast-forward, the default pull, resolving
// conflicts automatically), the repository group following the active tab, and the dialog's
// focus, Escape and layering.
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
  settingsSetAutoResolveConflicts: vi.fn(),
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
import { useProvideWorkspace, type WorkspaceContext } from "../actions/context";
import { askSettingsAt, resetAccountForTests, settingsSectionAsked } from "../github/account";
import type { Workbench } from "../refs/actions";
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
/** An entry of the settings' navigation. */
const entry = (name: string) => screen.getByRole("button", { name });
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
  resetAccountForTests();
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
  // Focus starts on the section shown; the theme is under Appearance.
  expect(document.activeElement).toBe(entry("General"));
  fireEvent.click(entry("Appearance"));
  const system = screen.getByRole("radio", { name: "System" }) as HTMLInputElement;
  const dark = screen.getByRole("radio", { name: "Dark" }) as HTMLInputElement;
  expect(system.checked).toBe(true);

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
  const close = screen.getByRole("button", { name: "Close" });
  const general = entry("General");
  const limit = screen.getByRole("textbox", { name: "Commits loaded per repository" });
  const apply = screen.getByRole("button", { name: "Apply" });
  const autoFetch = screen.getByRole("textbox", { name: "Auto fetch every seconds" });
  const fastForward = screen.getByRole("checkbox", { name: "Fast-forward merges when possible" });
  const pull = screen.getByRole("radio", { name: "Pull (fast-forward if possible)" });
  expect(document.activeElement).toBe(general);
  const order = [close, general, entry("Appearance"), entry("GitHub"), autoFetch, limit, apply, fastForward, pull];
  for (let i = 1; i <= order.length; i++) {
    fireEvent.keyDown(document.activeElement!, { key: "Tab" });
    expect(document.activeElement).toBe(order[(order.indexOf(general) + i) % order.length]);
  }
  expect(document.activeElement).toBe(general);
  fireEvent.keyDown(general, { key: "Tab", shiftKey: true });
  expect(document.activeElement).toBe(close);
  fireEvent.keyDown(close, { key: "Tab", shiftKey: true });
  expect(document.activeElement).toBe(pull);
  general.focus();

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

  expect(document.activeElement).toBe(general);
  fireEvent.keyDown(general, { key: "Escape" });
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
  fireEvent.click(entry("Appearance"));
  screen.getByRole("radio", { name: "System" }).focus();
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

  // Closed: the settings dialog takes keys again, focus back on the control that had it.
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

test("until the launch read of the setting has answered, and when it failed, a merge's preview claims no kind of merge", async () => {
  // As at launch: nothing read, nothing chosen.
  resetFastForwardForTests(null);
  const launch = await import("./fastForward");
  expect(launch.mergePreview()).toBeNull();
  commands.settingsGet.mockRejectedValueOnce({ kind: "Io", message: "Could not read settings.", detail: null });
  const report = vi.fn();
  launch.startFastForward(report);
  await settle();
  expect(report).toHaveBeenCalledOnce();
  expect(launch.mergePreview()).toBeNull();
  // Read once known (the General section's own read, say): what will run.
  commands.settingsGet.mockResolvedValueOnce({ theme: "System", graph_commit_limit: 1000, merge_fast_forward: true });
  launch.startFastForward(report);
  await settle();
  expect(launch.mergePreview()).toBe("MergeFastForward");
  resetFastForwardForTests(null);
  const again = launch;
  commands.settingsGet.mockResolvedValueOnce({ theme: "System", graph_commit_limit: 1000, merge_fast_forward: false });
  again.startFastForward(report);
  expect(again.mergePreview()).toBeNull();
  await settle();
  expect(again.mergePreview()).toBe("Merge");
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

test("the auto fetch row reads Auto fetch, every N seconds, with its help, and saves what the core keeps", async () => {
  commands.settingsGet.mockResolvedValue({ theme: "System", graph_commit_limit: 1000, merge_fast_forward: false, auto_fetch_seconds: 60 });
  const report = vi.fn();
  render(<SettingsDialog onClose={() => {}} onError={report} />);
  await settle();
  const field = screen.getByRole("textbox", { name: "Auto fetch every seconds" }) as HTMLInputElement;
  expect(field.value).toBe("60");
  expect(field.closest("form")!.textContent).toContain("every");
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

/** A stand-in workspace for repository `repoId`: what the settings learn of the active tab. */
function workspace(repoId: number, name: string): WorkspaceContext {
  const bench: Workbench = {
    repoId,
    refs: () => null,
    watch: () => ({ signal: new AbortController().signal, stop: () => {} }),
    openDialog: () => {},
  };
  return {
    bench,
    name,
    status: () => null,
    selected: () => null,
    graph: () => null,
    showFileDiff: () => {},
    focusCommitBox: () => {},
    toggleAmend: () => {},
    focusCommitSearch: () => {},
    backToWorkingChanges: () => {},
    cancelRunning: () => {},
  };
}

/** Provides `ctx` as the active workspace, as the workspace of the active tab does. */
function Active({ ctx }: { ctx: WorkspaceContext | null }) {
  useProvideWorkspace(ctx);
  return null;
}

const navigation = () => screen.getByRole("navigation", { name: "Settings" });

test("the screen fills the window: Close, then Preferences, and no repository group with no repository; it opens on General", async () => {
  render(<SettingsDialog onClose={() => {}} />);
  await settle();
  const dialog = screen.getByRole("dialog", { name: "Settings" });
  expect(dialog.className).toContain("inset-0");
  const nav = navigation();
  const buttons = within(nav).getAllByRole("button");
  expect(buttons.map((b) => b.textContent)).toEqual(["Close", "General", "Appearance", "GitHub"]);
  expect(within(within(nav).getByRole("list", { name: "Preferences" })).getAllByRole("button").map((b) => b.textContent)).toEqual([
    "General",
    "Appearance",
    "GitHub",
  ]);
  expect(within(nav).queryByRole("list", { name: "This repository" })).toBeNull();
  expect(within(nav).queryByText("This repository")).toBeNull();
  // Each entry has its icon, hidden from assistive technology.
  for (const b of buttons) expect(b.querySelector("svg[aria-hidden='true']")).not.toBeNull();

  expect(entry("General").getAttribute("aria-current")).toBe("page");
  expect(entry("Appearance").getAttribute("aria-current")).toBeNull();
  expect(screen.getByRole("heading", { level: 2, name: "General" })).toBeTruthy();
  expect(document.activeElement).toBe(entry("General"));
  // Only the chosen section is shown.
  expect(screen.queryByRole("heading", { name: "Appearance" })).toBeNull();
  expect(screen.queryByRole("radio", { name: "Dark" })).toBeNull();
});

test("General shows Auto fetch, Commits loaded per repository, Merging, Default pull and Conflicts, in that order", async () => {
  render(<SettingsDialog onClose={() => {}} />);
  await settle();
  const section = screen.getByRole("region", { name: "General" });
  const labels = [...section.querySelectorAll("[data-row-label]")].map((l) => l.textContent);
  expect(labels).toEqual(["Auto fetch", "Commits loaded per repository", "Merging", "Default pull", "Conflicts"]);
});

test("Appearance shows Theme with the note that System follows the system's appearance", async () => {
  render(<SettingsDialog onClose={() => {}} />);
  await settle();
  fireEvent.click(entry("Appearance"));
  const group = screen.getByRole("group", { name: "Theme" });
  expect(within(group).getAllByRole("radio").map((r) => (r as HTMLInputElement).value)).toEqual(["Light", "Dark", "System"]);
  expect(document.getElementById(group.getAttribute("aria-describedby")!)!.textContent).toBe("System follows the system’s appearance.");
});

test("choosing an entry shows its section and marks it; Up and Down move between entries", async () => {
  render(
    <>
      <Active ctx={workspace(1, "app")} />
      <SettingsDialog onClose={() => {}} />
    </>,
  );
  await settle();
  fireEvent.click(entry("GitHub"));
  expect(entry("GitHub").getAttribute("aria-current")).toBe("page");
  expect(entry("General").getAttribute("aria-current")).toBeNull();
  expect(screen.getByRole("heading", { level: 2, name: "GitHub" })).toBeTruthy();
  expect(screen.queryByRole("heading", { level: 2, name: "General" })).toBeNull();

  entry("General").focus();
  fireEvent.click(entry("General"));
  fireEvent.keyDown(entry("General"), { key: "ArrowDown" });
  expect(document.activeElement).toBe(entry("Appearance"));
  expect(entry("Appearance").getAttribute("aria-current")).toBe("page");
  expect(screen.getByRole("heading", { level: 2, name: "Appearance" })).toBeTruthy();
  fireEvent.keyDown(entry("Appearance"), { key: "ArrowDown" });
  fireEvent.keyDown(entry("GitHub"), { key: "ArrowDown" });
  expect(document.activeElement).toBe(entry("Git flow"));
  expect(screen.getByRole("heading", { level: 2, name: "Git flow" })).toBeTruthy();
  // The last entry stays the last.
  fireEvent.keyDown(entry("Git flow"), { key: "ArrowDown" });
  expect(document.activeElement).toBe(entry("Git flow"));
  fireEvent.keyDown(entry("Git flow"), { key: "ArrowUp" });
  expect(document.activeElement).toBe(entry("GitHub"));
  expect(entry("GitHub").getAttribute("aria-current")).toBe("page");
});

test("asked for the GitHub section, the settings open on GitHub with its entry focused, once", async () => {
  askSettingsAt("GitHub");
  const { unmount } = render(<SettingsDialog onClose={() => {}} />);
  await settle();
  expect(entry("GitHub").getAttribute("aria-current")).toBe("page");
  expect(document.activeElement).toBe(entry("GitHub"));
  expect(screen.getByRole("heading", { level: 2, name: "GitHub" })).toBeTruthy();
  expect(settingsSectionAsked()).toBeNull();
  unmount();

  // Opened the ordinary way next: General.
  render(<SettingsDialog onClose={() => {}} />);
  await settle();
  expect(entry("General").getAttribute("aria-current")).toBe("page");
});

test("what was typed and not applied stays in its field when its section is shown again, and is not saved", async () => {
  render(<SettingsDialog onClose={() => {}} />);
  await settle();
  const field = () => screen.getByRole("textbox", { name: "Commits loaded per repository" }) as HTMLInputElement;
  fireEvent.change(field(), { target: { value: "5000" } });
  fireEvent.click(entry("Appearance"));
  expect(screen.queryByRole("textbox", { name: "Commits loaded per repository" })).toBeNull();
  fireEvent.click(entry("General"));
  expect(field().value).toBe("5000");
  expect(commands.settingsSetGraphCommitLimit).not.toHaveBeenCalled();
  // A refusal shown stays with it.
  fireEvent.change(field(), { target: { value: "5" } });
  fireEvent.submit(field().form!);
  fireEvent.click(entry("GitHub"));
  fireEvent.click(entry("General"));
  expect(field().value).toBe("5");
  expect(screen.getByRole("alert").textContent).toBe(`Enter a whole number from ${(100).toLocaleString()} to ${(100_000).toLocaleString()}.`);
});

test("the repository group follows the active tab: its name, through oneLine, and Git flow; gone with the tab", async () => {
  const { rerender } = render(
    <>
      <Active ctx={workspace(1, "app")} />
      <SettingsDialog onClose={() => {}} />
    </>,
  );
  await settle();
  const group = () => within(navigation()).getByRole("list", { name: "This repository" });
  expect(within(group()).getAllByRole("button").map((b) => b.textContent)).toEqual(["Git flow"]);
  expect(within(navigation()).getByText("app")).toBeTruthy();
  fireEvent.click(entry("Git flow"));
  expect(screen.getByRole("heading", { level: 2, name: "Git flow" })).toBeTruthy();

  // Another tab: its name, Git flow still chosen.
  const other = workspace(2, "web\nsite");
  rerender(
    <>
      <Active ctx={other} />
      <SettingsDialog onClose={() => {}} />
    </>,
  );
  await settle();
  expect(within(navigation()).queryByText("app")).toBeNull();
  expect(within(navigation()).getByText("web[U+000A]site")).toBeTruthy();
  expect(entry("Git flow").getAttribute("aria-current")).toBe("page");

  // No repository tab: no group, and General is shown instead of Git flow.
  rerender(
    <>
      <Active ctx={null} />
      <SettingsDialog onClose={() => {}} />
    </>,
  );
  await settle();
  expect(within(navigation()).queryByRole("list", { name: "This repository" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Git flow" })).toBeNull();
  expect(entry("General").getAttribute("aria-current")).toBe("page");
  expect(screen.getByRole("heading", { level: 2, name: "General" })).toBeTruthy();
});

test("a tab renamed while the settings are open: the name under This repository follows", async () => {
  // As the app has it: the dialog drawn before the workspace, whose context reads the name
  // the workspace was last drawn with.
  const ctx = { ...workspace(1, "app") };
  let nameNow = "app";
  Object.defineProperty(ctx, "name", { get: () => nameNow });
  function Tab({ name }: { name: string }) {
    nameNow = name;
    return null;
  }
  const app = (name: string) => (
    <>
      <Active ctx={ctx} />
      <SettingsDialog onClose={() => {}} />
      <Tab name={name} />
    </>
  );
  const { rerender } = render(app("app"));
  await settle();
  expect(within(navigation()).getByText("app")).toBeTruthy();
  rerender(app("renamed\tapp"));
  await settle();
  expect(within(navigation()).queryByText("app")).toBeNull();
  expect(within(navigation()).getByText("renamed[U+0009]app")).toBeTruthy();
});

test("the repository group gone while its entry or its form has the focus: General is shown and its entry has the focus", async () => {
  const shownWith = (ctx: WorkspaceContext | null) => (
    <>
      <Active ctx={ctx} />
      <SettingsDialog onClose={() => {}} />
    </>
  );
  const { rerender } = render(shownWith(workspace(1, "app")));
  await settle();
  fireEvent.click(entry("Git flow"));
  entry("Git flow").focus();
  rerender(shownWith(null));
  await settle();
  expect(document.activeElement).toBe(entry("General"));
  expect(entry("General").getAttribute("aria-current")).toBe("page");
  expect(screen.getByRole("heading", { level: 2, name: "General" })).toBeTruthy();

  // The focus in the form.
  rerender(shownWith(workspace(2, "web")));
  await settle();
  fireEvent.click(entry("Git flow"));
  within(screen.getByRole("region", { name: "Git flow" })).getByRole("textbox", { name: "Development" }).focus();
  rerender(shownWith(null));
  await settle();
  expect(document.activeElement).toBe(entry("General"));
  expect(entry("General").getAttribute("aria-current")).toBe("page");

  // A workspace coming back later does not take the screen to Git flow again.
  rerender(shownWith(workspace(3, "lib")));
  await settle();
  expect(entry("General").getAttribute("aria-current")).toBe("page");
  expect(document.activeElement).toBe(entry("General"));
});

test("Resolve conflicts automatically shows the saved setting and saves a choice once the core has", async () => {
  commands.settingsGet.mockResolvedValue({ theme: "System", graph_commit_limit: 1000, merge_fast_forward: false, auto_resolve_conflicts: true });
  const report = vi.fn();
  render(<SettingsDialog onClose={() => {}} onError={report} />);
  await settle();
  const box = screen.getByRole("checkbox", { name: "Resolve conflicts automatically" }) as HTMLInputElement;
  expect(box.checked).toBe(true);
  expect(document.getElementById(box.getAttribute("aria-describedby")!)?.textContent).toBe(
    "When a merge, rebase, cherry-pick, revert or pull you start here stops with conflicts, each file whose two sides changed different functions, classes or keys is merged again and written, in the languages it knows, where that is safe. Nothing is accepted until you press Accept or Accept all.",
  );

  let saved!: () => void;
  commands.settingsSetAutoResolveConflicts.mockReturnValueOnce(new Promise<null>((r) => (saved = () => r(null))));
  fireEvent.click(box);
  expect(commands.settingsSetAutoResolveConflicts).toHaveBeenCalledExactlyOnceWith(false);
  expect(box.checked).toBe(true);
  await act(async () => saved());
  await settle();
  expect(box.checked).toBe(false);

  // A failed save changes nothing and is reported.
  commands.settingsSetAutoResolveConflicts.mockRejectedValueOnce({ kind: "Io", message: "Could not save settings.", detail: null });
  fireEvent.click(box);
  await settle();
  expect(box.checked).toBe(false);
  expect(report).toHaveBeenCalledWith(expect.objectContaining({ message: "Could not save settings." }));
});
