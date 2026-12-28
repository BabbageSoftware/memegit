/**
 * Tests of the operation log panel and the notices: entries and steps as rows, links from
 * notices to entries, hidden characters shown as code points, the startup notices, and
 * which rows render again.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { OpLogEntry, OpLogEntry_Serialize } from "../../ipc/bindings";

const commands = await vi.hoisted(async () => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  ...(await import("../../test/steps")).stepsStandIns(),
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

// The state words as they are, counted: a step row says its state once per render.
vi.mock("../steps/words", async (original) => {
  const actual = await original<typeof import("../steps/words")>();
  return { ...actual, stateText: vi.fn(actual.stateText) };
});

import { BottomPanel } from "../layout/BottomPanel";
import { runWrite } from "../layout/writeGate";
import { stateText } from "../steps/words";
import { resetBottomPanel, showStep } from "../layout/panelState";
import { onUndoRequest, resetStepsForTests, type StepInfo, type StepList } from "../steps/store";
import { clearNotices, Notices, notifyError, notifyInfo } from "./Notice";
import { OpLogPanel } from "./OpLogPanel";
import { oneLine, visibleText } from "./text";
import { timelineRows } from "./timeline";

function entry(seq: number, over: Partial<OpLogEntry_Serialize> = {}): OpLogEntry {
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

function step(number: number, over: Partial<StepInfo> = {}): StepInfo {
  return {
    number,
    kind: "Stage",
    title: `Stage file-${number}`,
    started_ms: 1_700_000_000_000 + number * 1000,
    duration_ms: 31,
    ok: true,
    main_entry: null,
    main_command: null,
    main_exit_code: null,
    undo: "CanBeUndone",
    waiting: null,
    ...over,
  };
}

const NOTHING: StepList["target"] = { Nothing: { older: false } };

beforeEach(() => {
  vi.clearAllMocks();
  added.listeners = [];
  clearNotices();
  resetBottomPanel();
  resetStepsForTests();
  commands.stepsList.mockResolvedValue({ steps: [], target: NOTHING });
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
  render(<OpLogPanel repoId={null} />);
  await settle();
  expect(listed()).toEqual(["git command-3", "git command-2", "git command-1"]);

  await act(async () => added.listeners.forEach((l) => l({ payload: entry(4, { exit_code: 1 }) })));
  expect(listed()).toEqual(["git command-4", "git command-3", "git command-2", "git command-1"]);
  // An entry heard both from the list and as an event is listed once.
  await act(async () => added.listeners.forEach((l) => l({ payload: entry(3) })));
  expect(listed()).toHaveLength(4);
  expect(screen.getByText("exit 1")).toBeTruthy();
});

test("a background fetch's line is marked automatic, and a failure streak's new line replaces the last", async () => {
  commands.oplogList.mockResolvedValue([entry(1, { repo: 1 }), entry(2, { repo: 1, command: "git fetch -- origin", exit_code: 128, automatic: true })]);
  render(<OpLogPanel repoId={1} />);
  await settle();
  expect(listed()).toEqual(["git fetch -- origin", "git command-1"]);
  const row = () => screen.getAllByRole("listitem")[0];
  expect(within(row()).getByText("automatic")).toBeTruthy();
  expect(within(screen.getAllByRole("listitem")[1]).queryByText("automatic")).toBeNull();
  await act(async () =>
    added.listeners.forEach((l) =>
      l({ payload: entry(3, { repo: 1, command: "git fetch -- origin", exit_code: 128, automatic: true, replaces: 2 }) }),
    ),
  );
  expect(listed()).toEqual(["git fetch -- origin", "git command-1"]);
  expect(screen.getAllByRole("listitem")[0].textContent).toContain(new Date(entry(3).started_ms).toLocaleTimeString());
});

test("an entry added while the list is still on its way is kept, once", async () => {
  let answer: (e: OpLogEntry[]) => void = () => {};
  commands.oplogList.mockReturnValue(new Promise((r) => (answer = r)));
  render(<OpLogPanel repoId={null} />);
  await settle();
  await act(async () => added.listeners.forEach((l) => l({ payload: entry(4) })));
  await act(async () => answer([entry(3), entry(4)]));
  expect(listed()).toEqual(["git command-4", "git command-3"]);
});

test("the bottom strip marks the chosen member with fg text and an accent line under it", async () => {
  render(<BottomPanel />);
  const log = screen.getByRole("button", { name: "Operation log" });
  const strip = log.parentElement!;
  expect(strip.className).toMatch(/\bbg-surface\b/);
  expect(strip.className).toMatch(/\bborder-line\b/);
  // Not chosen: muted, with a transparent line.
  expect(log.getAttribute("aria-pressed")).toBe("false");
  expect(log.className).not.toMatch(/\bborder-accent\b/);
  expect(log.className).toMatch(/\bborder-b-2\b/);
  expect(log.className).toMatch(/\bborder-transparent\b/);
  expect(log.className).toMatch(/\btext-fg-muted\b/);
  fireEvent.click(log);
  await settle();
  expect(log.getAttribute("aria-pressed")).toBe("true");
  expect(log.className).toMatch(/\bborder-b-2\b/);
  expect(log.className).toMatch(/\bborder-accent\b/);
  expect(log.className).toMatch(/\btext-fg\b/);
  expect(log.className).not.toMatch(/\btext-fg-muted\b/);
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
  expect(within(marked).getByText(/output of 2$/)).toBeTruthy();
  // The only one marked: matched by its id, not by its text.
  expect(screen.getAllByRole("listitem", { current: true })).toHaveLength(1);
  expect(scrolled).toHaveBeenCalled();
  expect(document.activeElement).toBe(within(marked).getByRole("button"));

  // Closed by the person, it stays closed as entries arrive.
  fireEvent.click(within(marked).getByRole("button"));
  expect(within(marked).queryByText(/output of 2$/)).toBeNull();
  await act(async () => added.listeners.forEach((l) => l({ payload: entry(4) })));
  expect(within(screen.getByRole("listitem", { current: true })).queryByText(/output of 2$/)).toBeNull();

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
  // A failure is written in the danger colour, not the accent of the link under it.
  expect(message.className).toContain("text-danger");
  expect(message.className).not.toContain("text-accent");
  expect(oneLine("a\nb\tc\u2066d")).toBe("a[U+000A]b[U+0009]c[U+2066]d");
});

// The same boundary values as `one_line_escapes_exactly_the_interfaces_hidden_set` in
// `crates/core/src/error.rs`: the core's `one_line` and `oneLine` hide the same set.
test("oneLine marks exactly its hidden set, checked at each range's ends and just outside them", () => {
  const marked = [0x0, 0x9, 0xa, 0xd, 0x1f, 0x7f, 0x9f, 0x61c, 0x200b, 0x200d, 0x200f, 0x2028, 0x2029, 0x202a, 0x202e, 0x2060, 0x2064, 0x2066, 0x2069, 0xfeff];
  for (const c of marked) expect(oneLine(String.fromCodePoint(c)), c.toString(16)).toBe(`[U+${c.toString(16).toUpperCase().padStart(4, "0")}]`);
  const kept = [0x20, 0x7e, 0xa0, 0x61b, 0x61d, 0x200a, 0x2010, 0x2027, 0x202f, 0x205f, 0x2065, 0x206a, 0xfefe, 0xff00, 0x301, 0x94d];
  for (const c of kept) expect(oneLine(String.fromCodePoint(c)), c.toString(16)).toBe(String.fromCodePoint(c));
});

test("oneLine is idempotent: a name already made one line is unchanged by a second pass", () => {
  for (const name of ["a\nb\tc\u2066d", "feat\u202Eevil", "\u0000\u200b\u2028\ufeffx", "[U+202E] plain", "main"]) {
    expect(oneLine(oneLine(name))).toBe(oneLine(name));
  }
});

test("an open entry shows its command, then its output, as text that can be copied", async () => {
  commands.oplogList.mockResolvedValue([entry(1, { command: "git status", output: "clean" }), entry(2, { command: "git fetch", output: "" })]);
  render(<OpLogPanel repoId={null} />);
  await settle();
  const row = (command: string) => screen.getAllByRole("listitem").find((li) => li.querySelector("[data-command]")!.textContent === command)!;
  const [first, second] = [row("git status"), row("git fetch")];
  expect(first.querySelector("pre")).toBeNull();
  fireEvent.click(within(first).getByRole("button", { expanded: false }));
  const output = first.querySelector("pre")!;
  expect(output.textContent).toBe("$ git status\nclean");
  expect(output.classList).toContain("select-text");
  fireEvent.click(within(second).getByRole("button", { expanded: false }));
  expect(second.querySelector("pre")!.textContent).toBe("$ git fetch\n(no output)");
});

test("log output renders as text", async () => {
  const hostile = '<img src=x onerror="alert(1)"><b>bold</b>\u202Eexe.txt\u0007';
  commands.oplogList.mockResolvedValue([entry(1, { command: "git <i>push</i>", output: hostile, exit_code: 128 })]);
  render(<OpLogPanel repoId={null} />);
  await settle();
  const item = screen.getByRole("listitem");
  expect(item.querySelector("[data-command]")!.textContent).toBe("git <i>push</i>");
  fireEvent.click(within(item).getByRole("button", { expanded: false }));
  const output = item.querySelector("pre")!;
  expect(output.querySelector("img, b, i")).toBeNull();
  expect(item.querySelector("img, b, i")).toBeNull();
  // Markup stays literal; bidirectional and control characters are shown as their
  // code points, so they cannot reorder or hide what is around them.
  expect(output.textContent).toBe('$ git <i>push</i>\n<img src=x onerror="alert(1)"><b>bold</b>[U+202E]exe.txt[U+0007]');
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
  commands.promptHelperMissing.mockResolvedValue("perseus-askpass was not found beside GitPerseus.\u202E");
  render(<notice.Notices />);
  await act(async () => notice.checkStartupNotices());
  const status = screen.getByRole("status");
  expect(status.textContent).toContain("Git cannot ask you for a password or passphrase in this run");
  expect(status.textContent).toContain("perseus-askpass was not found beside GitPerseus.[U+202E]");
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
  // One stack of cards holds both; the information is in no alert.
  expect(info.closest("[role=alert]")).toBeNull();
  expect(screen.getAllByRole("alert").some((a) => a.contains(info))).toBe(false);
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

// The timeline of steps.

/** Entries of two repositories and of none: a clone, a helper read, one step's two commands, another repository's, and a step no longer listed. */
const mixed = (): OpLogEntry[] => [
  entry(1, { command: "git clone", started_ms: 1000 }),
  entry(2, { command: "git rev-parse", started_ms: 2000, repo: 1 }),
  entry(3, { command: "git add a", started_ms: 3000, repo: 1, step: 1, main: true }),
  entry(4, { command: "git add b", started_ms: 3100, repo: 1, step: 1 }),
  entry(5, { command: "git fetch", started_ms: 4000, repo: 2, step: 1 }),
  entry(6, { command: "git old", started_ms: 500, repo: 1, step: 7 }),
];

test("timelineRows groups a repository's entries under its steps and keeps the rest as plain rows", () => {
  const list: StepList = { steps: [step(1, { started_ms: 3000 })], target: NOTHING };
  const rows = timelineRows(mixed(), list, 1);
  expect(rows.map((r) => (r.kind === "step" ? `step ${r.step.number}` : r.entry.command))).toEqual([
    "step 1",
    "git rev-parse",
    "git clone",
    // Its step fell off the timeline: kept as a plain row.
    "git old",
  ]);
  const first = rows[0];
  expect(first.kind === "step" && first.entries.map((e) => e.seq)).toEqual([3, 4]);
  // Same start: the larger seq first, a step by its newest entry's.
  const tied = timelineRows([entry(8, { started_ms: 3000 }), entry(9, { started_ms: 3000, repo: 1, step: 1 })], list, 1);
  expect(tied.map((r) => (r.kind === "step" ? "step" : r.entry.seq))).toEqual(["step", 8]);
  // A step with no entry kept is still a row; nothing of another repository is.
  expect(timelineRows([entry(10, { repo: 2 })], list, 1).map((r) => r.kind)).toEqual(["step"]);
});

test("with no repository only entries of no step are listed", async () => {
  const list: StepList = { steps: [step(1)], target: NOTHING };
  expect(timelineRows(mixed(), list, null).map((r) => (r.kind === "entry" ? r.entry.command : "step"))).toEqual(["git rev-parse", "git clone"]);
  commands.oplogList.mockResolvedValue(mixed());
  render(<OpLogPanel repoId={null} />);
  await settle();
  expect(listed()).toEqual(["git rev-parse", "git clone"]);
  expect(commands.stepsList).not.toHaveBeenCalled();
});

/** The row of step `title`. */
const stepRow = (title: string) => screen.getByText(title).closest("li")!;

test("the Undo button is disabled with the reason while a write of the repository runs, and asks for nothing", async () => {
  commands.oplogList.mockResolvedValue([]);
  commands.stepsList.mockResolvedValue({
    steps: [step(3, { kind: "Discard", title: "Discard 3 files" })],
    target: { Step: { number: 3, title: "Discard 3 files", finish: false, first_command: null } },
  });
  const asked: number[] = [];
  const stop = onUndoRequest((id) => asked.push(id));
  render(<OpLogPanel repoId={1} />);
  await settle();
  let release!: () => void;
  act(() => void runWrite(1, "Pushing main", () => new Promise<null>((r) => (release = () => r(null)))));
  const undo = within(stepRow("Discard 3 files")).getByRole("button", { name: "Undo: Discard 3 files" }) as HTMLButtonElement;
  expect(undo.disabled).toBe(true);
  expect(undo.title).toBe("Wait for “Pushing main” to finish");
  fireEvent.click(undo);
  expect(asked).toEqual([]);
  await act(async () => release());
  await settle();
  expect(undo.disabled).toBe(false);
  fireEvent.click(undo);
  expect(asked).toEqual([1]);
  stop();
});

test("rows show title, time, duration and state as text; the target has an Undo button that asks for the dialog", async () => {
  commands.oplogList.mockResolvedValue([]);
  commands.stepsList.mockResolvedValue({
    steps: [
      step(3, { kind: "Discard", title: "Discard 3 files", duration_ms: 48 }),
      step(2, { waiting: "StepAbove" }),
      step(1, { undo: { Cannot: "NoCopy" } }),
    ],
    target: { Step: { number: 3, title: "Discard 3 files", finish: false, first_command: null } },
  });
  const asked: number[] = [];
  const stop = onUndoRequest((id) => asked.push(id));
  render(<OpLogPanel repoId={1} />);
  await settle();
  expect(commands.stepsList).toHaveBeenCalledWith(1);

  const newest = stepRow("Discard 3 files");
  expect(newest.textContent).toContain(new Date(step(3).started_ms).toLocaleTimeString());
  expect(newest.textContent).toContain("48 ms");
  const undo = within(newest).getByRole("button", { name: "Undo: Discard 3 files" });
  expect(undo.textContent).toBe("Undo");
  fireEvent.click(undo);
  expect(asked).toEqual([1]);

  const waiting = stepRow("Stage file-2");
  expect(waiting.textContent).toContain("undo the step above first");
  expect(within(waiting).queryByRole("button", { name: /Undo/ })).toBeNull();
  expect(within(waiting).getByText("undo the step above first").className).toContain("text-fg-muted");

  const cannot = within(stepRow("Stage file-1")).getByText("cannot be undone: GitPerseus could not keep a copy");
  expect(cannot.className).toContain("text-danger");
  // The rows are newest first.
  const titles = [...screen.getByRole("list", { name: "Operation log" }).querySelectorAll("[data-title]")].map((t) => t.textContent);
  expect(titles).toEqual(["Discard 3 files", "Stage file-2", "Stage file-1"]);
  stop();
});

test("a partly undone step's button finishes the undo", async () => {
  commands.oplogList.mockResolvedValue([]);
  commands.stepsList.mockResolvedValue({
    steps: [step(2, { title: "Discard a.txt", undo: "PartlyUndone" })],
    target: { Step: { number: 2, title: "Discard a.txt", finish: true, first_command: null } },
  });
  render(<OpLogPanel repoId={1} />);
  await settle();
  const button = within(stepRow("Discard a.txt")).getByRole("button", { name: "Finish undo: Discard a.txt" });
  expect(button.textContent).toBe("Finish undo");
  expect(stepRow("Discard a.txt").textContent).toContain("partly undone");
});

test("a failed step says Failed on its row, in words; one that ran does not", async () => {
  commands.oplogList.mockResolvedValue([]);
  commands.stepsList.mockResolvedValue({
    steps: [
      step(2, { title: "Reset main to a1b2c3d (hard)", ok: false, undo: { Cannot: "NothingToUndo" } }),
      step(1, { title: "Stage a" }),
    ],
    target: NOTHING,
  });
  render(<OpLogPanel repoId={1} />);
  await settle();
  const failed = within(stepRow("Reset main to a1b2c3d (hard)")).getByText("Failed");
  expect(failed.className).toContain("text-danger");
  expect(within(stepRow("Stage a")).queryByText("Failed")).toBeNull();
});

test("an undone step is struck through and says undone", async () => {
  commands.oplogList.mockResolvedValue([]);
  commands.stepsList.mockResolvedValue({ steps: [step(2, { title: "Undo: Stage a", kind: "Undo", undo: { Cannot: "UndoOfUndo" } }), step(1, { title: "Stage a", undo: "Undone" })], target: NOTHING });
  render(<OpLogPanel repoId={1} />);
  await settle();
  const title = within(stepRow("Stage a")).getByText("Stage a");
  expect(title.tagName).toBe("BDI");
  expect(title.className).toContain("line-through");
  expect(within(stepRow("Stage a")).getByText("undone")).toBeTruthy();
  expect(within(stepRow("Undo: Stage a")).getByText("Undo: Stage a").className).not.toContain("line-through");
  expect(screen.queryByRole("button", { name: /^Undo/ })).toBeNull();
});

test("a step row opens to show its commands as before", async () => {
  commands.oplogList.mockResolvedValue(mixed());
  commands.stepsList.mockResolvedValue({ steps: [step(1, { started_ms: 3000, title: "Stage 2 files" })], target: NOTHING });
  render(<OpLogPanel repoId={1} />);
  await settle();
  const row = stepRow("Stage 2 files");
  const toggle = within(row).getByRole("button", { expanded: false });
  expect(row.querySelector("[data-command]")).toBeNull();
  fireEvent.click(toggle);
  expect(toggle.getAttribute("aria-expanded")).toBe("true");
  const commandsOf = [...row.querySelectorAll("[data-command]")].map((c) => c.textContent);
  expect(commandsOf).toEqual(["git add a", "git add b"]);
  const inner = row.querySelector("[data-command]")!.closest("li")!;
  expect(inner.textContent).toContain("12 ms");
  fireEvent.click(within(inner).getByRole("button", { expanded: false }));
  expect(within(inner).getByText(/output of 3$/)).toBeTruthy();
  // A command added to the step appears under it.
  commands.stepsList.mockResolvedValue({ steps: [step(1, { started_ms: 3000, title: "Stage 2 files" })], target: NOTHING });
  await act(async () => added.listeners.forEach((l) => l({ payload: entry(11, { command: "git add c", started_ms: 3200, repo: 1, step: 1 }) })));
  expect([...stepRow("Stage 2 files").querySelectorAll("[data-command]")].map((c) => c.textContent)).toEqual(["git add a", "git add b", "git add c"]);
  fireEvent.click(toggle);
  expect(row.querySelector("[data-command]")).toBeNull();
});

test("a notice's link opens the step holding the entry", async () => {
  const scrolled = vi.fn();
  Element.prototype.scrollIntoView = scrolled;
  commands.oplogList.mockResolvedValue(mixed());
  commands.stepsList.mockResolvedValue({ steps: [step(1, { started_ms: 3000, title: "Stage 2 files" })], target: NOTHING });
  render(
    <>
      <Notices />
      <BottomPanel repoId={1} />
    </>,
  );
  act(() => notifyError({ kind: "GitFailed", message: "git add b failed", detail: null, log_entry: 4 }));
  fireEvent.click(screen.getByRole("button", { name: "Show in operation log" }));
  await settle();
  await settle();
  const marked = screen.getByRole("listitem", { current: true });
  expect(marked.querySelector("[data-command]")!.textContent).toBe("git add b");
  expect(within(marked).getByText(/output of 4$/)).toBeTruthy();
  expect(screen.getAllByRole("listitem", { current: true })).toHaveLength(1);
  const holder = stepRow("Stage 2 files");
  expect(holder.contains(marked)).toBe(true);
  expect(within(holder).getAllByRole("button", { expanded: true })[0].textContent).toContain("Stage 2 files");
  expect(document.activeElement).toBe(within(marked).getByRole("button"));
  expect(scrolled).toHaveBeenCalled();

  // The receipt's link marks the step row itself, opened and focused.
  fireEvent.click(within(holder).getAllByRole("button", { expanded: true })[0]);
  act(() => showStep(1, 1));
  await settle();
  await settle();
  const current = screen.getByRole("listitem", { current: true });
  expect(current).toBe(stepRow("Stage 2 files"));
  const toggle = within(current).getAllByRole("button")[0];
  expect(toggle.getAttribute("aria-expanded")).toBe("true");
  expect(document.activeElement).toBe(toggle);
  delete (Element.prototype as { scrollIntoView?: unknown }).scrollIntoView;
});

test("an entry link taken while the steps are loading opens its step once they arrive, scrolled to and focused (B111)", async () => {
  const scrolled = vi.fn();
  Element.prototype.scrollIntoView = scrolled;
  commands.oplogList.mockResolvedValue(mixed());
  let answer!: (list: StepList) => void;
  commands.stepsList.mockReturnValue(new Promise((r) => (answer = r)));
  render(
    <>
      <Notices />
      <BottomPanel repoId={1} />
    </>,
  );
  act(() => notifyError({ kind: "GitFailed", message: "git add b failed", detail: null, log_entry: 4 }));
  fireEvent.click(screen.getByRole("button", { name: "Show in operation log" }));
  await settle();
  await settle();
  await act(async () => answer({ steps: [step(1, { started_ms: 3000, title: "Stage 2 files" })], target: NOTHING }));
  await settle();
  const marked = screen.getByRole("listitem", { current: true });
  expect(marked.querySelector("[data-command]")!.textContent).toBe("git add b");
  expect(stepRow("Stage 2 files").contains(marked)).toBe(true);
  expect(document.activeElement).toBe(within(marked).getByRole("button"));
  expect(scrolled).toHaveBeenCalled();
  delete (Element.prototype as { scrollIntoView?: unknown }).scrollIntoView;
});

test("a link to another repository's entry says where it is, and marks nothing (B204)", async () => {
  commands.oplogList.mockResolvedValue(mixed());
  commands.stepsList.mockResolvedValue({ steps: [step(1, { started_ms: 3000 })], target: NOTHING });
  render(
    <>
      <Notices />
      <BottomPanel repoId={1} />
    </>,
  );
  act(() => notifyError({ kind: "GitFailed", message: "git fetch failed", detail: null, log_entry: 5 }));
  fireEvent.click(screen.getByRole("button", { name: "Show in operation log" }));
  await settle();
  await settle();
  expect(screen.queryByRole("listitem", { current: true })).toBeNull();
  const said = screen.getByText("That entry is in another repository's log. Open its tab to see it.");
  expect(said.getAttribute("role")).toBe("status");
});

test("a new log entry renders no step row again; opening a step renders that row only (B260)", async () => {
  const steps = Array.from({ length: 30 }, (_, i) => step(30 - i));
  commands.oplogList.mockResolvedValue(steps.map((st) => entry(st.number, { repo: 1, step: st.number, main: true })));
  commands.stepsList.mockResolvedValue({ steps, target: NOTHING });
  render(<OpLogPanel repoId={1} />);
  await settle();
  expect(screen.getAllByText(/^Stage file-/)).toHaveLength(30);
  vi.mocked(stateText).mockClear();
  // An automatic fetch's entry: in no step.
  await act(async () => added.listeners.forEach((l) => l({ payload: entry(100, { repo: 1, automatic: true }) })));
  expect(screen.getByText("git command-100")).toBeTruthy();
  expect(vi.mocked(stateText)).toHaveBeenCalledTimes(0);
  // Opening one step renders that row, not the 29 others.
  fireEvent.click(within(stepRow("Stage file-7")).getAllByRole("button")[0]);
  expect(vi.mocked(stateText)).toHaveBeenCalledTimes(1);
  // Opening an entry of the open step renders that step's row only.
  vi.mocked(stateText).mockClear();
  fireEvent.click(within(screen.getByRole("list", { name: "Commands of Stage file-7" })).getByRole("button"));
  expect(vi.mocked(stateText)).toHaveBeenCalledTimes(1);
});
