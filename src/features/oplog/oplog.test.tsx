import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { OpLogEntry } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({
  oplogList: vi.fn(),
  shellEnvFallback: vi.fn(),
}));
type Listener = (e: { payload: unknown }) => void;
const added = vi.hoisted(() => ({ listeners: [] as Listener[] }));
vi.mock("../../ipc/bindings", () => ({
  commands,
  events: {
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
import { clearNotices, Notices, notifyError } from "./Notice";
import { OpLogPanel } from "./OpLogPanel";

function entry(seq: number, over: Partial<OpLogEntry> = {}): OpLogEntry {
  return {
    seq,
    command: `git command-${seq}`,
    started_ms: 1_700_000_000_000 + seq * 1000,
    duration_ms: 12,
    exit_code: 0,
    output: `output of ${seq}`,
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
  render(
    <>
      <Notices />
      <BottomPanel />
    </>,
  );
  // Closed, the panel holds no entries and asks for none.
  expect(screen.queryByRole("list", { name: "Operation log" })).toBeNull();
  expect(commands.oplogList).not.toHaveBeenCalled();

  act(() =>
    notifyError({ kind: "GitFailed", message: "git command-2 failed", detail: "fatal: no", log_entry: 2 }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Show in operation log" }));
  await settle();
  const marked = screen.getByRole("listitem", { current: true });
  expect(marked.querySelector("[data-command]")!.textContent).toBe("git command-2");
  expect(within(marked).getByText("output of 2")).toBeTruthy();
  // The only one marked: matched by its id, not by its text.
  expect(screen.getAllByRole("listitem", { current: true })).toHaveLength(1);

  // An entry the log no longer keeps: the link says so and marks nothing else.
  act(() => notifyError({ kind: "GitFailed", message: "an old failure", detail: null, log_entry: 99 }));
  const notices = screen.getAllByRole("alert");
  fireEvent.click(within(notices[1]).getByRole("button", { name: "Show in operation log" }));
  await settle();
  expect(within(notices[1]).getByText("This command is no longer in the operation log.")).toBeTruthy();
  expect(screen.queryAllByRole("listitem", { current: true })).toHaveLength(0);

  // A failure that ran no command has no link.
  act(() => notifyError({ kind: "Io", message: "disk full", detail: null }));
  expect(within(screen.getAllByRole("alert")[2]).queryByRole("button", { name: "Show in operation log" })).toBeNull();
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
  commands.shellEnvFallback.mockResolvedValue("The login shell /bin/zsh did not answer within 5000 ms.");
  render(<notice.Notices />);
  await act(async () => notice.checkShellEnv());
  const status = screen.getByRole("status");
  expect(status.textContent).toContain("could not read your login shell’s environment");
  expect(status.textContent).toContain("Hooks, credential helpers and signing programs may not find their tools");
  expect(status.textContent).toContain("The login shell /bin/zsh did not answer within 5000 ms.");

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
