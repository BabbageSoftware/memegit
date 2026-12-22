import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { OpLogEntry } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  stepsList: vi.fn(() => Promise.resolve({ steps: [], target: { Nothing: { older: false } } })),
  undoPlan: vi.fn(() => Promise.resolve({ step: null, title: null, lines: [], commands: [], refusal: "Nothing to undo in this repository." })),
  undoRun: vi.fn(() => Promise.resolve(null)),
  undoCover: vi.fn(() => Promise.resolve({ undoable: true, reason: null })),
  oplogList: vi.fn(),
  shellEnvFallback: vi.fn(),
  promptHelperMissing: vi.fn(),
}));
type Listener = (e: { payload: unknown }) => void;
const added = vi.hoisted(() => ({ listeners: [] as Listener[] }));
vi.mock("../../ipc/bindings", () => ({
  commands,
  events: {
    stepsChanged: { listen: () => Promise.resolve(() => {}) },
    opLogAdded: {
      listen: (cb: Listener) => {
        added.listeners.push(cb);
        return Promise.resolve(() => (added.listeners = added.listeners.filter((l) => l !== cb)));
      },
    },
  },
}));

import { BottomPanel } from "../layout/BottomPanel";
import { resetBottomPanel } from "../layout/panelState";
import { clearNotices, Notices, notifyError, notifyInfo } from "./Notice";
import { OpLogPanel } from "./OpLogPanel";
import { oneLine, visibleText } from "./text";

function entry(seq: number, over: Partial<OpLogEntry> = {}): OpLogEntry {
  return {
    seq,
    command: `git command-${seq}`,
    started_ms: 1_700_000_000_000 + seq * 1000,
    duration_ms: 12,
    exit_code: 0,
    output: `output of ${seq}`,
    repo: null,
    step: null,
    main: false,
    ...over,
  };
}

const settle = () => act(async () => void (await new Promise((r) => setTimeout(r, 0))));

beforeEach(() => {
  vi.clearAllMocks();
  added.listeners = [];
  clearNotices();
  resetBottomPanel();
  commands.oplogList.mockResolvedValue([entry(1), entry(2), entry(3)]);
  commands.shellEnvFallback.mockResolvedValue(null);
});
afterEach(cleanup);

/** The commands the panel lists, top to bottom. */
const listed = () =>
  within(screen.getByRole("list", { name: "Operation log" }))
    .getAllByRole("listitem")
    .map((li) => li.querySelector("[data-command]")!.textContent);

test("OpLogPanel lists entries newest first and appends on OpLogAdded", async () => {
  render(<OpLogPanel />);
  await settle();
  expect(listed()).toEqual(["git command-3", "git command-2", "git command-1"]);

  await act(async () => added.listeners.forEach((l) => l({ payload: entry(4, { exit_code: 1 }) })));
  expect(listed()).toEqual(["git command-4", "git command-3", "git command-2", "git command-1"]);
  // An entry heard both from the list and as an event is listed once.
  await act(async () => added.listeners.forEach((l) => l({ payload: entry(3) })));
  expect(listed()).toHaveLength(4);
  expect(screen.getByText("exit 1")).toBeTruthy();
});

test("an entry added while the list is still on its way is kept, once", async () => {
  let answer: (e: OpLogEntry[]) => void = () => {};
  commands.oplogList.mockReturnValue(new Promise((r) => (answer = r)));
  render(<OpLogPanel />);
  await settle();
  await act(async () => added.listeners.forEach((l) => l({ payload: entry(4) })));
  await act(async () => answer([entry(3), entry(4)]));
  expect(listed()).toEqual(["git command-4", "git command-3"]);
});

test("a failed operation raises a notice whose link opens that log entry", async () => {
  const scrolled = vi.fn();
  Element.prototype.scrollIntoView = scrolled;
  render(
    <>
      <Notices />
      <BottomPanel />
    </>,
  );
  // Closed, the panel holds no entries.
  expect(screen.queryByRole("list", { name: "Operation log" })).toBeNull();
  // A hidden log requests nothing.
  expect(commands.oplogList).not.toHaveBeenCalled();
  const pressed = () => screen.getByRole("button", { name: "Operation log" }).getAttribute("aria-pressed");

  // An entry the log no longer keeps: the link says so, and the panel is left alone.
  act(() => notifyError({ kind: "GitFailed", message: "an old failure", detail: null, log_entry: 99 }));
  fireEvent.click(screen.getByRole("button", { name: "Show in operation log" }));
  await settle();
  expect(screen.getByText("This command is no longer in the operation log.")).toBeTruthy();
  expect(pressed()).toBe("false");
  expect(screen.queryByRole("list", { name: "Operation log" })).toBeNull();

  // A kept entry: the panel opens on the log, with that entry marked, opened, scrolled to
  // and focused.
  act(() =>
    notifyError({ kind: "GitFailed", message: "git command-2 failed", detail: "fatal: no", log_entry: 2 }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Show in operation log" }));
  await settle();
  await settle();
  expect(pressed()).toBe("true");
  const marked = screen.getByRole("listitem", { current: true });
  expect(marked.querySelector("[data-command]")!.textContent).toBe("git command-2");
  expect(within(marked).getByText("output of 2")).toBeTruthy();
  // The only one marked: matched by its id, not by its text.
  expect(screen.getAllByRole("listitem", { current: true })).toHaveLength(1);
  expect(scrolled).toHaveBeenCalled();
  expect(document.activeElement).toBe(within(marked).getByRole("button"));

  // Closed by the person, it stays closed as entries arrive.
  fireEvent.click(within(marked).getByRole("button"));
  expect(within(marked).queryByText("output of 2")).toBeNull();
  await act(async () => added.listeners.forEach((l) => l({ payload: entry(4) })));
  expect(within(screen.getByRole("listitem", { current: true })).queryByText("output of 2")).toBeNull();

  // A failure that ran no command has no link.
  act(() => notifyError({ kind: "Io", message: "disk full", detail: null }));
  const io = screen.getAllByRole("alert").find((n) => n.textContent!.includes("disk full"))!;
  expect(within(io).queryByRole("button", { name: "Show in operation log" })).toBeNull();
  delete (Element.prototype as { scrollIntoView?: unknown }).scrollIntoView;
});

test("notice details and the shell reason show invisible characters as code points", async () => {
  render(<Notices />);
  act(() => notifyError({ kind: "GitFailed", message: "push failed", detail: "remote: \u202Eok\u200B\uFEFF\u2028done" }));
  expect(screen.getByRole("alert").querySelector("pre")!.textContent).toBe("remote: [U+202E]ok[U+200B][U+FEFF][U+2028]done");
  expect(visibleText("a\u2060b\u200Dc\u2029")).toBe("a[U+2060]b[U+200D]c[U+2029]");
});

test("a notice's message shows invisible characters as code points, and is bounded", async () => {
  render(<Notices />);
  act(() => notifyError({ kind: "GitFailed", message: "branch \u202Eevil" + "x".repeat(5000), detail: null }));
  const message = screen.getByRole("alert").querySelector("p")!;
  expect(message.textContent).toContain("branch [U+202E]evil");
  expect(message.className).toContain("max-h-24");
  expect(message.className).toContain("overflow-y-auto");
  expect(oneLine("a\nb\tc\u2066d")).toBe("a[U+000A]b[U+0009]c[U+2066]d");
});

test("log output renders as text", async () => {
  const hostile = '<img src=x onerror="alert(1)"><b>bold</b>\u202Eexe.txt\u0007';
  commands.oplogList.mockResolvedValue([entry(1, { command: "git <i>push</i>", output: hostile, exit_code: 128 })]);
  render(<OpLogPanel />);
  await settle();
  const item = screen.getByRole("listitem");
  expect(item.querySelector("[data-command]")!.textContent).toBe("git <i>push</i>");
  fireEvent.click(within(item).getByRole("button", { expanded: false }));
  const output = item.querySelector("pre")!;
  expect(output.querySelector("img, b, i")).toBeNull();
  expect(item.querySelector("img, b, i")).toBeNull();
  // Markup stays literal; bidirectional and control characters are shown as their
  // code points, so they cannot reorder or hide what is around them.
  expect(output.textContent).toBe('<img src=x onerror="alert(1)"><b>bold</b>[U+202E]exe.txt[U+0007]');
  // Long output scrolls inside a bounded region.
  expect(output.className).toMatch(/max-h-/);
  expect(output.className).toMatch(/overflow-auto/);
});

test("the fallback-environment notice appears when the shell environment lookup failed", async () => {
  const notice = await import("./Notice");
  commands.shellEnvFallback.mockResolvedValue("The login shell /bin/zsh did not answer within 5000 ms.\u202E");
  render(<notice.Notices />);
  await act(async () => notice.checkShellEnv());
  const status = screen.getByRole("status");
  expect(status.textContent).toContain("could not read your login shell’s environment");
  expect(status.textContent).toContain("Hooks, credential helpers and signing programs may not find their tools");
  expect(status.textContent).toContain("The login shell /bin/zsh did not answer within 5000 ms.[U+202E]");

  // Once per run: asking again does not ask the core again or repeat it.
  await act(async () => notice.checkShellEnv());
  expect(commands.shellEnvFallback).toHaveBeenCalledTimes(1);
  expect(screen.getAllByRole("status")).toHaveLength(1);
  fireEvent.click(within(status).getByRole("button", { name: "Dismiss" }));
  expect(screen.queryByRole("status")).toBeNull();
  await act(async () => notice.checkShellEnv());
  expect(screen.queryByRole("status")).toBeNull();

  // A lookup that worked shows nothing.
  vi.resetModules();
  const fresh = await import("./Notice");
  commands.shellEnvFallback.mockResolvedValue(null);
  cleanup();
  render(<fresh.Notices />);
  await act(async () => fresh.checkShellEnv());
  expect(screen.queryByRole("status")).toBeNull();
});

test("the missing-helper notice appears when Git cannot ask for passwords in this run, once", async () => {
  vi.resetModules();
  const notice = await import("./Notice");
  commands.promptHelperMissing.mockResolvedValue("memegit-askpass was not found beside memegit.\u202E");
  render(<notice.Notices />);
  await act(async () => notice.checkStartupNotices());
  const status = screen.getByRole("status");
  expect(status.textContent).toContain("Git cannot ask you for a password or passphrase in this run");
  expect(status.textContent).toContain("memegit-askpass was not found beside memegit.[U+202E]");
  await act(async () => notice.checkStartupNotices());
  expect(commands.promptHelperMissing).toHaveBeenCalledTimes(1);
  expect(screen.getAllByRole("status")).toHaveLength(1);
  fireEvent.click(within(status).getByRole("button", { name: "Dismiss" }));
  expect(screen.queryByRole("status")).toBeNull();
});

test("the shell-environment and missing-helper notices show together", async () => {
  vi.resetModules();
  const notice = await import("./Notice");
  commands.shellEnvFallback.mockResolvedValue("shell timed out");
  commands.promptHelperMissing.mockResolvedValue("helper missing");
  render(<notice.Notices />);
  await act(async () => notice.checkStartupNotices());
  expect(screen.getAllByRole("status")).toHaveLength(2);
});

test("an informational notice is shown and announced politely, outside the errors", async () => {
  render(<Notices />);
  act(() => notifyError({ kind: "Io", message: "disk full", detail: null }));
  act(() => notifyInfo("That commit is older than the newest 1,000 commits loaded."));
  const info = screen.getByRole("status");
  expect(info.textContent).toContain("That commit is older than the newest 1,000 commits loaded.");
  expect(screen.getByRole("list", { name: "Errors" }).contains(info)).toBe(false);
  expect(screen.getAllByRole("alert").map((a) => a.textContent)).toEqual([expect.stringContaining("disk full")]);
  // The same information again while shown is not added twice.
  act(() => notifyInfo("That commit is older than the newest 1,000 commits loaded."));
  expect(screen.getAllByRole("status")).toHaveLength(1);
  fireEvent.click(within(info).getByRole("button", { name: "Dismiss" }));
  expect(screen.queryByRole("status")).toBeNull();
  // Cleared with the rest.
  act(() => notifyInfo("again"));
  act(() => clearNotices());
  expect(screen.queryByRole("status")).toBeNull();
});
