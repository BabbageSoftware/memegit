/**
 * The status bar: the active branch with its ahead and behind counts, and the receipt of
 * the last Git command, which opens that command in the operation log.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const commands = vi.hoisted(() => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  stepsList: vi.fn((_id: number): Promise<unknown> => Promise.resolve({ steps: [], target: { Nothing: { older: false } } })),
  undoPlan: vi.fn(() => Promise.resolve({ step: null, title: null, lines: [], commands: [], refusal: "Nothing to undo in this repository." })),
  undoRun: vi.fn(() => Promise.resolve(null)),
  undoCover: vi.fn(() => Promise.resolve({ undoable: true, reason: null })),
  clone: vi.fn(),
  fetchStatus: vi.fn((_id: number): Promise<unknown> => Promise.resolve({ failing: false, last_fetched_ms: null })),
  windowVisible: vi.fn(() => Promise.resolve(null)),
}));
type Listener = (e: { payload: unknown }) => void;
const listeners = vi.hoisted(() => ({ map: new Map<string, Listener[]>() }));
// The steps store listens once per module, so its listener is kept across tests.
const stepsChanged = vi.hoisted(() => ({ listeners: [] as Listener[] }));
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
      stepsChanged: {
        listen: (cb: Listener) => {
          stepsChanged.listeners.push(cb);
          return Promise.resolve(() => {});
        },
      },
      opLogAdded: event("opLogAdded"),
      opProgress: event("progress"),
      clonePasswordIgnored: event("passwordIgnored"),
      repoGone: event("repoGone"),
      fetchStatusChanged: event("fetchStatusChanged"),
      autoFetchFailed: event("autoFetchFailed"),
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
import { readFileSync } from "node:fs";
import { clearNotices, notifyError } from "../oplog/Notice";
import { Toasts } from "../notify/Toasts";
import { addNotification, dismissCard, markAllRead, notifications } from "../notify/store";
import { resetAutoFetchForTests, startAutoFetch } from "../remotes/autoFetch";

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
  clearNotices();
  listeners.map = new Map();
  resetStepsForTests();
  lists = new Map();
  commands.stepsList.mockImplementation((id: number) => Promise.resolve(lists.get(id) ?? { steps: [], target: NOTHING }));
});
afterEach(() => {
  cleanup();
  resetOpsForTests();
  resetAutoFetchForTests();
  vi.useRealTimers();
});

test("branch text: ahead and behind, no upstream, detached, unborn, none", () => {
  const refs = (upstream: string | null) => ({ head: { Branch: "main" }, locals: [{ name: "main", oid: "a".repeat(40), upstream, upstream_configured: upstream !== null, upstream_remote: upstream && "origin", upstream_branch: upstream && "main", ahead: 2, behind: 0, is_head: true, worktree: null }], remotes: [], tags: [], stashes: [], remote_names: upstream ? ["origin"] : [], active_remote: upstream && "origin", unborn_upstream: null, worktrees: [] });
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
  const refs = { head: { Branch: "main" }, locals: [{ name: "main", oid: "a".repeat(40), upstream: "origin/main", upstream_configured: true, upstream_remote: "origin", upstream_branch: "main", ahead: 2, behind: 0, is_head: true, worktree: null }], remotes: [], tags: [], stashes: [], remote_names: ["origin"], active_remote: "origin", unborn_upstream: null, worktrees: [] };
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

// The newest result: a step's receipt, or a newer unread error.

/** Repository 1's steps change to `list`, as the core tells it. */
async function stepsNow(list: StepList) {
  lists.set(1, list);
  await act(async () => stepsChanged.listeners.forEach((l) => l({ payload: { id: 1 } })));
  await settle();
}

const receipt = () => screen.getByRole("contentinfo", { name: "Status bar" }).querySelector("button")!;
const popover = () => screen.queryByRole("dialog", { name: "Failure" });

test("a failed step's receipt carries the cross mark and opens its failure's card, also after the toast was dismissed", async () => {
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(1_700_000_010_000);
  lists.set(1, { steps: [step(5, { title: "Push main", ok: false, main_entry: 41, main_command: "git push", main_exit_code: 1, started_ms: 1_700_000_000_000 })], target: NOTHING });
  render(
    <>
      <StatusBar repoId={1} head={{ Branch: "main" }} refs={null} />
      <Toasts />
    </>,
  );
  await settle();
  act(() => notifyError({ kind: "GitFailed", message: "The push was refused.", detail: "! [rejected]", log_entry: 41 }));
  // Read in the inbox: the receipt shows again, the step's own.
  act(() => markAllRead());
  const b = receipt();
  expect(b.querySelector("[data-mark=error]")).toBeTruthy();
  expect(b.className).toContain("text-danger");
  expect(b.textContent).toBe("git push · exit 1");
  expect(b.getAttribute("aria-label")).toBe("Last step: Push main, exit 1. Show the failure.");
  expect(b.getAttribute("aria-expanded")).toBe("false");
  act(() => dismissCard(notifications()[0].id));
  expect(screen.queryByRole("alert")).toBeNull();
  fireEvent.click(b);
  const card = popover()!;
  expect(card.textContent).toContain("The push was refused.");
  expect(within(card).getByRole("button", { name: "Show in operation log" })).toBeTruthy();
  // The popover is not live: the failure was announced once, on its toast.
  expect(card.querySelector("[role=alert],[role=status],[aria-live]")).toBeNull();
  expect(b.getAttribute("aria-expanded")).toBe("true");
  expect(showStep).not.toHaveBeenCalled();
  // Escape closes it and focus goes back to the receipt.
  expect(card.contains(document.activeElement)).toBe(true);
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  expect(popover()).toBeNull();
  expect(document.activeElement).toBe(b);
  // A press outside closes it too.
  fireEvent.click(b);
  expect(popover()).toBeTruthy();
  fireEvent.pointerDown(document.body);
  expect(popover()).toBeNull();
});

test("a failed step whose failing command is not its main one opens the failure raised as it ended, not the log (B125)", async () => {
  vi.useFakeTimers({ toFake: ["Date"] });
  const started = 1_700_000_000_000;
  lists.set(1, { steps: [step(6, { title: "Finish feature/x", ok: false, main_entry: 50, main_command: "git merge", main_exit_code: 0, started_ms: started, duration_ms: 400 })], target: NOTHING });
  render(<StatusBar repoId={1} head={{ Branch: "main" }} refs={null} />);
  await settle();
  // Raised as the step ended; it names the command that failed, a later one than the main.
  vi.setSystemTime(started + 420);
  act(() => notifyError({ kind: "GitFailed", message: "The branch could not be deleted.", detail: null, log_entry: 52 }));
  act(() => markAllRead());
  fireEvent.click(receipt());
  expect(popover()!.textContent).toContain("The branch could not be deleted.");
  expect(showStep).not.toHaveBeenCalled();
});

test("an automatic fetch's failure raised while a step fails is never taken as that step's failure (B125)", async () => {
  vi.useFakeTimers({ toFake: ["Date"] });
  const started = 1_700_000_000_000;
  lists.set(1, { steps: [step(7, { title: "Finish feature/y", ok: false, main_entry: 60, main_command: "git merge", main_exit_code: 0, started_ms: started, duration_ms: 4000 })], target: NOTHING });
  render(<StatusBar repoId={1} head={{ Branch: "main" }} refs={null} />);
  await settle();
  // The step's own failure, then another repository's background fetch failing, both in the window.
  vi.setSystemTime(started + 4010);
  act(() => notifyError({ kind: "GitFailed", message: "The branch could not be deleted.", detail: null, log_entry: 62 }));
  vi.setSystemTime(started + 4100);
  act(() => void addNotification({ kind: "error", message: "Auto fetch of other failed.", detail: null, logEntry: 70, inStatusBar: false }));
  act(() => markAllRead());
  fireEvent.click(receipt());
  expect(popover()!.textContent).toContain("The branch could not be deleted.");
  expect(popover()!.textContent).not.toContain("Auto fetch");
});

test("an Escape with focus outside the failure's card goes where it was meant and leaves the card open", () => {
  const searched = vi.fn();
  render(
    <>
      <input aria-label="Search commits" onKeyDown={(e) => e.key === "Escape" && searched()} />
      <StatusBar repoId={null} head={null} refs={null} />
    </>,
  );
  act(() => notifyError({ kind: "Internal", message: "Nothing to commit.", detail: null }));
  fireEvent.click(receipt());
  const search = screen.getByLabelText("Search commits");
  act(() => search.focus());
  fireEvent.keyDown(search, { key: "Escape" });
  expect(searched).toHaveBeenCalledTimes(1);
  expect(popover()).toBeTruthy();
});

test("a refusal that ran no step shows there when newer than the last step; a later successful step replaces it", async () => {
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(1_700_000_005_000);
  lists.set(1, { steps: [step(3, { title: "Stage a", started_ms: 1_700_000_000_000, duration_ms: 31, main_command: "git add a" })], target: NOTHING });
  render(<StatusBar repoId={1} head={{ Branch: "main" }} refs={null} />);
  await settle();
  expect(receipt().textContent).toBe("git add a · 31 ms");
  act(() => notifyError({ kind: "Internal", message: "There is no commit to amend yet.", detail: null }));
  const b = receipt();
  expect(b.querySelector("[data-mark=error]")).toBeTruthy();
  expect(b.className).toContain("text-danger");
  expect(b.textContent).toBe("There is no commit to amend yet.");
  expect(b.getAttribute("aria-label")).toBe("Error: There is no commit to amend yet. Show the failure.");
  fireEvent.click(b);
  expect(popover()!.textContent).toContain("There is no commit to amend yet.");
  fireEvent.click(within(popover()!).getByRole("button", { name: "Dismiss" }));
  expect(popover()).toBeNull();
  // Dismissed from the popover, it is read: the receipt is back.
  expect(receipt().textContent).toBe("git add a · 31 ms");

  act(() => notifyError({ kind: "Internal", message: "Nothing to commit.", detail: null }));
  expect(receipt().textContent).toBe("Nothing to commit.");
  // A step that ran after it replaces it, and opens the log as before.
  vi.setSystemTime(1_700_000_009_000);
  await stepsNow({ steps: [step(4, { title: "Commit", started_ms: 1_700_000_008_000, duration_ms: 50, main_command: "git commit" }), step(3)], target: NOTHING });
  const c = receipt();
  expect(c.textContent).toBe("git commit · 50 ms");
  expect(c.querySelector("[data-mark]")).toBeNull();
  expect(c.className).not.toContain("text-danger");
  fireEvent.click(c);
  expect(showStep).toHaveBeenCalledWith(1, 4);
  expect(popover()).toBeNull();
});

test("an error shows with no repository open too", () => {
  render(<StatusBar repoId={null} head={null} refs={null} />);
  act(() => notifyError({ kind: "Internal", message: "could not read the session", detail: null }));
  expect(receipt().textContent).toBe("could not read the session");
});

test("a failure flashes once as it arrives; none for one already there, and the flash stops under reduced motion", async () => {
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(1_700_000_010_000);
  lists.set(1, { steps: [step(5, { title: "Push main", ok: false, main_command: "git push", main_exit_code: 1, started_ms: 1_700_000_000_000 })], target: NOTHING });
  render(<StatusBar repoId={1} head={{ Branch: "main" }} refs={null} />);
  await settle();
  // Already there when shown: no flash.
  expect(receipt().className).not.toMatch(/mg-flash/);
  act(() => notifyError({ kind: "Internal", message: "Nothing to commit.", detail: null }));
  expect(receipt().className).toMatch(/\bmg-flash-a\b/);
  // The same failure again flashes again: the other of the two names restarts the animation.
  act(() => notifyError({ kind: "Internal", message: "Nothing to commit.", detail: null }));
  expect(receipt().className).toMatch(/\bmg-flash-b\b/);
  expect(receipt().className).not.toMatch(/\bmg-flash-a\b/);

  // A solid flash (danger behind surface-coloured text), with no frames in between, and none under reduced motion.
  const css = readFileSync("src/styles/theme.css", "utf8");
  for (const name of ["mg-flash-a", "mg-flash-b"]) {
    expect(css).toMatch(new RegExp(`\\.${name}\\s*\\{[^}]*animation:\\s*${name}\\s`));
    expect(css).toMatch(new RegExp(`@keyframes ${name}\\s*\\{\\s*from,\\s*to\\s*\\{[^}]*background-color:\\s*var\\(--mg-danger\\);[^}]*color:\\s*var\\(--mg-surface\\)`));
  }
  expect(css).toMatch(/@media \(prefers-reduced-motion: reduce\)\s*\{\s*\.mg-flash-a,\s*\.mg-flash-b\s*\{\s*animation:\s*none/);
});

test("a failing auto fetch says so in words and leaves the receipt of the person's last step in place", async () => {
  lists.set(1, {
    steps: [step(4, { title: "Stage src/a.ts", main_entry: 17, main_command: "git add -- src/a.ts", main_exit_code: 0, duration_ms: 31 })],
    target: NOTHING,
  });
  startAutoFetch(() => {});
  const emit = (name: string, payload: unknown) => act(() => (listeners.map.get(name) ?? []).forEach((l) => l({ payload })));
  render(<StatusBar repoId={1} head={{ Branch: "main" }} refs={null} />);
  await settle();
  expect(screen.queryByText("Auto fetch failing")).toBeNull();
  emit("autoFetchFailed", {
    id: 1,
    error: { kind: "GitFailed", message: "Auto fetch failed for memegit", detail: "fatal: no", log_entry: 30 },
  });
  emit("fetchStatusChanged", { id: 1, status: { failing: true, last_fetched_ms: null } });
  expect(screen.getByText("Auto fetch failing").className).toContain("text-danger");
  // The newest unread error is the auto fetch's, yet the receipt stays.
  expect(notifications()[0].message).toBe("Auto fetch failed for memegit");
  const receipt = screen.getByRole("button", { name: "Last step: Stage src/a.ts, 31 ms. Show in the operation log." });
  expect(receipt.textContent).toBe("git add -- src/a.ts · 31 ms");
  // Another repository's streak says nothing here.
  emit("fetchStatusChanged", { id: 1, status: { failing: false, last_fetched_ms: 1 } });
  emit("fetchStatusChanged", { id: 2, status: { failing: true, last_fetched_ms: null } });
  expect(screen.queryByText("Auto fetch failing")).toBeNull();
});
