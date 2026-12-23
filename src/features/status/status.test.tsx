/**
 * The status bar: the active branch with its ahead and behind counts, and the receipt of
 * the last Git command, which opens that command in the operation log.
 */
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const commands = vi.hoisted(() => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  stepsList: vi.fn((_id: number): Promise<unknown> => Promise.resolve({ steps: [], target: { Nothing: { older: false } } })),
  undoPlan: vi.fn(() => Promise.resolve({ step: null, title: null, lines: [], commands: [], refusal: "Nothing to undo in this repository." })),
  undoRun: vi.fn(() => Promise.resolve(null)),
  undoCover: vi.fn(() => Promise.resolve({ undoable: true, reason: null })),
  clone: vi.fn(),
}));
type Listener = (e: { payload: unknown }) => void;
const listeners = vi.hoisted(() => ({ map: new Map<string, Listener[]>() }));
vi.mock("../../ipc/bindings", () => {
  const event = (name: string) => ({
    listen: (cb: Listener) => {
      listeners.map.set(name, [...(listeners.map.get(name) ?? []), cb]);
      return Promise.resolve(() => listeners.map.set(name, (listeners.map.get(name) ?? []).filter((l) => l !== cb)));
    },
  });
  return {
    commands,
    events: {
      stepsChanged: { listen: () => Promise.resolve(() => {}) },
      opLogAdded: event("opLogAdded"),
      opProgress: event("progress"),
      clonePasswordIgnored: event("passwordIgnored"),
      repoGone: event("repoGone"),
    },
  };
});
vi.mock("../layout/panelState", async (original) => ({
  ...(await original<typeof import("../layout/panelState")>()),
  showStep: vi.fn(),
}));

import { showStep } from "../layout/panelState";
import { shortCommand } from "../oplog/text";
import { ProgressToast } from "../remotes/ProgressToast";
import { cloneRepo, resetOpsForTests } from "../remotes/ops";
import { branchText } from "./head";
import { resetStepsForTests, type StepInfo, type StepList } from "../steps/store";
import { middleCut, stepReceipt } from "./receipt";
import { StatusBar } from "./StatusBar";

const settle = () => act(async () => void (await new Promise((r) => setTimeout(r, 0))));

function step(number: number, over: Partial<StepInfo> = {}): StepInfo {
  return {
    number,
    kind: "Stage",
    title: `Stage file-${number}`,
    started_ms: 0,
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

/** Repository `id`'s timeline as the core answers it. */
let lists = new Map<number, StepList>();

beforeEach(() => {
  vi.clearAllMocks();
  listeners.map = new Map();
  resetStepsForTests();
  lists = new Map();
  commands.stepsList.mockImplementation((id: number) => Promise.resolve(lists.get(id) ?? { steps: [], target: NOTHING }));
});
afterEach(() => {
  cleanup();
  resetOpsForTests();
});

test("branch text: ahead and behind, no upstream, detached, unborn, none", () => {
  const refs = (upstream: string | null) => ({ head: { Branch: "main" }, locals: [{ name: "main", oid: "a".repeat(40), upstream, upstream_configured: upstream !== null, upstream_remote: upstream && "origin", upstream_branch: upstream && "main", ahead: 2, behind: 0, is_head: true }], remotes: [], tags: [], stashes: [], remote_names: upstream ? ["origin"] : [], active_remote: upstream && "origin", unborn_upstream: null });
  expect(branchText({ Branch: "main" }, refs("origin/main"))).toBe("main ↑2 ↓0");
  expect(branchText({ Branch: "main" }, refs(null))).toBe("main");
  expect(branchText({ Detached: "abcdef1234" + "0".repeat(30) }, null)).toBe("detached at abcdef1");
  expect(branchText({ Unborn: "main" }, null)).toBe("main (no commits yet)");
  expect(branchText(null, null)).toBe("");
});

test("shortCommand folds the leading -c options and nothing else", () => {
  expect(shortCommand("git -c protocol.ext.allow=never -c protocol.fd.allow=never fetch --all --prune --progress")).toBe("git -c … fetch --all --prune --progress");
  expect(shortCommand("git add --all")).toBe("git add --all");
  expect(shortCommand("git commit -c abc")).toBe("git commit -c abc");
  expect(shortCommand("(read login shell environment)")).toBe("(read login shell environment)");
});

test("middleCut keeps the start and the end", () => {
  expect(middleCut("abcdefghijkl", 7)).toBe("abcd…kl");
  expect(middleCut("short", 7)).toBe("short");
});

test("the bar is one line of fixed height and announces nothing", () => {
  const { container } = render(<StatusBar repoId={null} head={null} refs={null} />);
  const bar = container.firstElementChild!;
  expect(bar.className).toContain("h-6");
  expect(bar.className).toMatch(/\bbg-surface\b/);
  expect(bar.className).toMatch(/\bborder-line\b/);
  expect(bar.querySelector("[aria-live],[role=status],[role=alert]")).toBeNull();
});

test("the progress toast's corner placement sits above the status bar", async () => {
  commands.clone.mockReturnValue(new Promise(() => {}));
  render(<ProgressToast />);
  act(() => void cloneRepo("https://git.example.com/team/app.git", "/tmp/dest"));
  await settle();
  const list = screen.getByRole("list", { name: "Running operations" });
  expect(list.dataset.placement).toBe("corner");
  expect(list.className).toContain("bottom-9");
  expect(list.className).not.toContain("bottom-3");
});

test("the counts are said in words to a screen reader; the visible text is unchanged", () => {
  const refs = { head: { Branch: "main" }, locals: [{ name: "main", oid: "a".repeat(40), upstream: "origin/main", upstream_configured: true, upstream_remote: "origin", upstream_branch: "main", ahead: 2, behind: 0, is_head: true }], remotes: [], tags: [], stashes: [], remote_names: ["origin"], active_remote: "origin", unborn_upstream: null };
  const { container } = render(<StatusBar repoId={null} head={{ Branch: "main" }} refs={refs} />);
  const visible = container.querySelector("[aria-hidden=true]")!;
  expect(visible.textContent).toBe("main ↑2 ↓0");
  const spoken = container.querySelector(".sr-only")!;
  expect(spoken.textContent).toBe("main, 2 ahead, 0 behind");
  cleanup();
  // Without an upstream there are no counts and nothing hidden.
  const plain = render(<StatusBar repoId={null} head={{ Branch: "main" }} refs={null} />);
  expect(plain.container.querySelector("[aria-hidden=true]")).toBeNull();
  expect(plain.container.querySelector(".sr-only")).toBeNull();
  expect(plain.container.textContent).toBe("main");
});

test("the receipt shows the newest step's main command and the step's duration, per repository", async () => {
  lists.set(1, {
    steps: [
      step(4, { title: "Stage src/a.ts", main_entry: 17, main_command: "git add --all --pathspec-from-file=- --pathspec-file-nul --", main_exit_code: 0, duration_ms: 31 }),
      step(3, { title: "Commit: older", main_command: "git commit", duration_ms: 400 }),
    ],
    target: NOTHING,
  });
  const { rerender } = render(<StatusBar repoId={1} head={{ Branch: "main" }} refs={null} />);
  await settle();
  const b = screen.getByRole("button", { name: "Last step: Stage src/a.ts, 31 ms. Show in the operation log." });
  expect(b.textContent).toBe("git add --all --pathspec-from-file=- --pathspec-file-nul -- · 31 ms");
  expect(b.getAttribute("title")).toBe("git add --all --pathspec-from-file=- --pathspec-file-nul -- · 31 ms");
  expect(b.className).not.toContain("text-danger");
  fireEvent.click(b);
  expect(showStep).toHaveBeenCalledWith(1, 4);

  // Another repository, with no step yet: no receipt.
  rerender(<StatusBar repoId={2} head={{ Branch: "main" }} refs={null} />);
  await settle();
  expect(commands.stepsList).toHaveBeenCalledWith(2);
  expect(screen.queryByRole("button")).toBeNull();
  // No repository: no receipt either.
  rerender(<StatusBar repoId={null} head={null} refs={null} />);
  expect(screen.queryByRole("button")).toBeNull();
  expect(stepReceipt(null)).toBeNull();
  expect(stepReceipt({ steps: [], target: NOTHING })).toBeNull();
});

test("a failed step's receipt says its exit in the danger colour; one with no command shows its title", async () => {
  // Review Focus 4 of the receipts: names from the repository are shown as code points.
  const long = "git -c protocol.ext.allow=never push -- origin " + "x".repeat(300);
  lists.set(1, { steps: [step(5, { title: "Push main", ok: false, main_command: long, main_exit_code: 1, duration_ms: 812 })], target: NOTHING });
  lists.set(2, { steps: [step(9, { title: "Rename a\u202Eb to c\nd", main_command: null, duration_ms: 3 })], target: NOTHING });
  lists.set(3, { steps: [step(2, { title: "Fetch", ok: false, main_command: "git fetch --all", main_exit_code: null })], target: NOTHING });
  const { rerender } = render(<StatusBar repoId={1} head={{ Branch: "evil\u202Eabc" }} refs={null} />);
  await settle();
  expect(screen.getByText(/evil\[U\+202E\]abc/)).toBeTruthy();
  let b = screen.getByRole("button");
  expect(b.className).toContain("text-danger");
  expect(b.getAttribute("title")).toBe(`${long} · exit 1`);
  expect(b.getAttribute("aria-label")).toBe("Last step: Push main, exit 1. Show in the operation log.");
  expect(b.textContent).toMatch(/^git -c … push -- origin x+…x+ · exit 1$/);
  expect([...b.textContent!.split(" · ")[0]].length).toBe(72);
  expect(stepReceipt(lists.get(1)!)).toEqual({ step: 5, title: "Push main", command: long, status: "exit 1", failed: true });

  rerender(<StatusBar repoId={2} head={{ Branch: "main" }} refs={null} />);
  await settle();
  b = screen.getByRole("button");
  expect(b.className).not.toContain("text-danger");
  expect(b.textContent).toBe("Rename a[U+202E]b to c[U+000A]d · 3 ms");
  expect(b.getAttribute("title")).toBe("Rename a[U+202E]b to c[U+000A]d · 3 ms");
  expect(b.getAttribute("aria-label")).toBe("Last step: Rename a[U+202E]b to c[U+000A]d, 3 ms. Show in the operation log.");

  rerender(<StatusBar repoId={3} head={{ Branch: "main" }} refs={null} />);
  await settle();
  b = screen.getByRole("button");
  expect(b.textContent).toBe("git fetch --all · did not finish");
  expect(b.className).toContain("text-danger");
});

test("a failed step whose main command succeeded says failed, not exit 0", async () => {
  lists.set(1, { steps: [step(6, { title: "Pull main", ok: false, main_command: "git pull", main_exit_code: 0, duration_ms: 90 })], target: NOTHING });
  render(<StatusBar repoId={1} head={{ Branch: "main" }} refs={null} />);
  await settle();
  const b = screen.getByRole("button");
  expect(b.textContent).toBe("git pull · failed");
  expect(b.getAttribute("aria-label")).toBe("Last step: Pull main, failed. Show in the operation log.");
  expect(b.className).toContain("text-danger");
  expect(stepReceipt(lists.get(1)!)?.status).toBe("failed");
  // A non-zero exit and a command that did not finish are said as before.
  expect(stepReceipt({ steps: [step(7, { ok: false, main_command: "git pull", main_exit_code: 128 })], target: NOTHING })?.status).toBe("exit 128");
  expect(stepReceipt({ steps: [step(8, { ok: false, main_command: "git pull", main_exit_code: null })], target: NOTHING })?.status).toBe("did not finish");
});
