/**
 * Tests of the steps store and the words about steps: reads and re-reads, a failed read
 * and its one retry, a closed tab, undo requests, and the words for each state, cover,
 * target and block.
 */
import { act, cleanup, render, renderHook, screen } from "@testing-library/react";
import { createElement } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);

import type { StepInfo, StepKind, StepList } from "./store";
import { commands, emit, resetBindings } from "../../test/bindings";
import { clearNotices, Notices } from "../oplog/Notice";
import { forgetSteps, onUndoRequest, requestUndo, resetStepsForTests, stepsOf, STEPS_RETRY_MS, subscribeSteps, useSteps } from "./store";
import { blockedText, cannotText, coverText, failedText, refusalText, stateText, targetLabel, waitText } from "./words";

const settle = async () => {
  for (let i = 0; i < 4; i++) await act(async () => new Promise((r) => setTimeout(r, 0)));
};

/** A promise and the function that resolves it. */
function deferred<T>() {
  let resolve!: (v: T) => void;
  const promise = new Promise<T>((r) => (resolve = r));
  return { promise, resolve };
}

const step = (over: Partial<StepInfo>): StepInfo => ({
  number: 1,
  kind: "Stage",
  title: "Stage a.txt",
  started_ms: 0,
  duration_ms: 3,
  ok: true,
  main_entry: null,
  main_command: null,
  main_exit_code: null,
  undo: "CanBeUndone",
  waiting: null,
  ...over,
});

const listOf = (title: string): StepList => ({
  steps: [step({ title })],
  target: { Step: { number: 1, title, finish: false, first_command: null } },
});

beforeEach(() => {
  resetBindings();
  resetStepsForTests();
  clearNotices();
});
afterEach(cleanup);

test("useSteps reads once, re-reads on StepsChanged for its repository, and keeps the newest answer", async () => {
  const first = deferred<StepList>();
  const second = deferred<StepList>();
  commands.stepsList.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);

  const a = renderHook(() => useSteps(1));
  const b = renderHook(() => useSteps(1));
  await settle();
  expect(commands.stepsList).toHaveBeenCalledTimes(1);
  expect(commands.stepsList).toHaveBeenLastCalledWith(1);
  expect(a.result.current).toBeNull();

  await emit("stepsChanged", { id: 2 });
  await settle();
  expect(commands.stepsList).toHaveBeenCalledTimes(1);

  await emit("stepsChanged", { id: 1 });
  await settle();
  expect(commands.stepsList).toHaveBeenCalledTimes(2);

  // The newer answer arrives first; the older one, arriving last, is dropped.
  const A = listOf("Stage a.txt");
  const B = listOf("Stage 3 files");
  await act(async () => second.resolve(B));
  await settle();
  expect(a.result.current).toEqual(B);
  expect(b.result.current).toEqual(B);
  await act(async () => first.resolve(A));
  await settle();
  expect(a.result.current).toEqual(B);

  // Held: a new reader does not ask again.
  const c = renderHook(() => useSteps(1));
  await settle();
  expect(c.result.current).toEqual(B);
  expect(commands.stepsList).toHaveBeenCalledTimes(2);

  // No repository: nothing asked, nothing held.
  const none = renderHook(() => useSteps(null));
  await settle();
  expect(none.result.current).toBeNull();
  expect(commands.stepsList).toHaveBeenCalledTimes(2);
});

test("stepsOf answers what is held without asking the core", async () => {
  expect(stepsOf(1)).toBeNull();
  expect(commands.stepsList).not.toHaveBeenCalled();

  const A = listOf("Discard 3 files");
  commands.stepsList.mockResolvedValue(A);
  const told = vi.fn();
  const stop = subscribeSteps(told);
  renderHook(() => useSteps(1));
  await settle();
  expect(told).toHaveBeenCalled();
  expect(stepsOf(1)).toEqual(A);
  expect(stepsOf(2)).toBeNull();
  expect(commands.stepsList).toHaveBeenCalledTimes(1);
  stop();
});

test("a failed read is reported as a notice", async () => {
  commands.stepsList.mockRejectedValue({ kind: "NotARepo", message: "The tab was closed.", detail: null });
  const { result } = renderHook(() => useSteps(1));
  await settle();
  render(createElement(Notices));
  expect(result.current).toBeNull();
  expect(screen.getByText("The tab was closed.")).toBeTruthy();
});

test("a closed tab's steps are dropped, and a read that fails after it closed says nothing", async () => {
  const pending = deferred<StepList>();
  let fail!: (e: unknown) => void;
  const failing = new Promise<StepList>((_, reject) => (fail = reject));
  commands.stepsList.mockResolvedValueOnce(listOf("Stage a.txt")).mockReturnValueOnce(failing).mockReturnValueOnce(pending.promise);
  renderHook(() => useSteps(1));
  await settle();
  expect(stepsOf(1)).toEqual(listOf("Stage a.txt"));
  const told = vi.fn();
  const stop = subscribeSteps(told);

  // A StepsChanged as the tab closes starts a read; the tab closes; the read fails.
  await emit("stepsChanged", { id: 1 });
  await settle();
  forgetSteps(1);
  expect(stepsOf(1)).toBeNull();
  expect(told).toHaveBeenCalled();
  await act(async () => fail({ kind: "NotARepo", message: "The tab was closed.", detail: null }));
  await settle();
  render(createElement(Notices));
  expect(screen.queryByText("The tab was closed.")).toBeNull();

  // Nothing is read again for it.
  await emit("stepsChanged", { id: 1 });
  await settle();
  expect(commands.stepsList).toHaveBeenCalledTimes(2);
  stop();
});

test("requestUndo reaches every subscriber with the repository", () => {
  const one = vi.fn();
  const two = vi.fn();
  const stopOne = onUndoRequest(one);
  onUndoRequest(two);
  requestUndo(4);
  expect(one).toHaveBeenCalledWith(4);
  expect(two).toHaveBeenCalledWith(4);
  stopOne();
  requestUndo(5);
  expect(one).toHaveBeenCalledTimes(1);
  expect(two).toHaveBeenLastCalledWith(5);
});

test("state words for every state", () => {
  const says = (over: Partial<StepInfo>) => stateText(step(over));
  expect(says({ undo: "Undone" })).toBe("undone");
  expect(says({ undo: "PartlyUndone" })).toBe("partly undone");
  expect(says({ undo: "PartlyUndone", waiting: "StepAbove" })).toBe("partly undone");
  expect(says({ undo: { InProgress: "Rebase" } })).toBe("in progress");
  expect(says({ undo: { Cannot: "NothingToUndo" } })).toBe("nothing to undo");
  expect(says({ undo: { Cannot: { Aborted: "Merge" } } })).toBe("aborted: nothing to undo");
  expect(says({ undo: { Cannot: { EndedBy: { title: "Reset main to a1b2c3d (hard)" } } } })).toBe(
    "ended by Reset main to a1b2c3d (hard): cannot be undone",
  );
  expect(says({ undo: { Cannot: { TooLarge: { megabytes: 312 } } } })).toBe("cannot be undone: too large to keep a copy (312 MB)");
  expect(says({ undo: { Cannot: { TooManyFiles: { files: 6200 } } } })).toBe("cannot be undone: too many files to keep a copy (6200 files)");
  expect(says({ undo: { Cannot: "LeftThisMachine" } })).toBe("cannot be undone: left this machine");
  expect(says({ undo: { Cannot: "ChangedInSettings" } })).toBe("cannot be undone: change it in Git flow settings");
  expect(says({ undo: "CanBeUndone", waiting: "Push" })).toBe("everything before the push is published; undo stops here");
  expect(says({ undo: "CanBeUndone", waiting: "StepAbove" })).toBe("undo the step above first");
  expect(says({ undo: "CanBeUndone", waiting: { Operation: "CherryPick" } })).toBe("finish or abort the cherry-pick first");
  // The target.
  expect(says({ undo: "CanBeUndone", waiting: null })).toBe("");
  // A title from the repository cannot add a line.
  expect(says({ undo: { Cannot: { EndedBy: { title: "Commit: a\nb" } } } })).toBe("ended by Commit: a[U+000A]b: cannot be undone");

  expect(cannotText("LeftThisMachine")).toBe("left this machine");
  expect(cannotText("OnGithub")).toBe("it was done on GitHub");
  expect(cannotText("Dropped")).toBe("its undo stopped half-way and the step was dropped");
  expect(cannotText("FetchedPullRequest")).toBe(
    "it fetched the pull request into a branch of its own; delete that branch if you no longer want it",
  );
  expect(cannotText("NothingToUndo")).toBe("nothing to undo");
  expect(cannotText("UndoOfUndo")).toBe("an undo cannot be undone");
  // The secret may be in the address or in any other setting of the remote: neutral words, as the core's.
  expect(cannotText("AddressHeldPassword")).toBe("a setting of the remote held a password, so GitPerseus did not keep it");
  expect(cannotText("NameOutsideRule")).toBe("the remote's name is outside GitPerseus's name rule, so GitPerseus kept nothing to undo it by");
  expect(cannotText("SettingNotText")).toBe("a setting of the remote is not text, so GitPerseus could not keep it as it is");
  expect(cannotText("UpstreamNotKept")).toBe("the earlier upstream was not one GitPerseus can put back");
  expect(cannotText({ PartOfFinished: "Rebase" })).toBe("part of the finished rebase");
  expect(cannotText({ Aborted: "Merge" })).toBe("aborted: nothing to undo");
  expect(cannotText({ EndedBy: { title: "another program" } })).toBe("ended by another program");
  expect(cannotText({ MadeDuringOperation: "Revert" })).toBe("made while a revert was in progress");
  expect(cannotText({ NotStartedHere: "Rebase" })).toBe("the rebase was not started here");
  expect(cannotText({ TooLarge: { megabytes: 312 } })).toBe("too large to keep a copy (312 MB)");
  expect(cannotText({ TooManyFiles: { files: 6200 } })).toBe("too many files to keep a copy (6200 files)");
  expect(cannotText("UncommittedChanges")).toBe("there were uncommitted changes");
  expect(cannotText("DataGone")).toBe("the data is gone (Git removed it)");
  expect(cannotText("NotSupported")).toBe("not supported here");
  expect(cannotText("NoCopy")).toBe("GitPerseus could not keep a copy");
  expect(cannotText("ChangedInSettings")).toBe("change it in Git flow settings");

  expect(waitText("StepAbove")).toBe("undo the step above first");
  expect(waitText("Push")).toBe("everything before the push is published; undo stops here");
  expect(waitText({ Operation: "Merge" })).toBe("finish or abort the merge first");
});

test("a failed step's word", () => {
  expect(failedText(step({ ok: false }))).toBe("Failed");
  expect(failedText(step({ ok: true }))).toBeNull();
});

test("cover words", () => {
  expect(coverText({ MadeDuringOperation: "Rebase" })).toBe("a rebase is in progress");
  expect(coverText({ TooLarge: { megabytes: 312 } })).toBe("the changes are too large to keep a copy (312 MB)");
  expect(coverText({ TooManyFiles: { files: 6200 } })).toBe("the changes are too many files to keep a copy (6200 files)");
  expect(coverText("NotSupported")).toBe("undo is not supported in a repository with a sparse checkout or a split index");
  expect(coverText("NoCopy")).toBe("GitPerseus could not keep a copy");
});

test("target labels and blocked texts", () => {
  const target = { Step: { number: 3, title: "Discard 3 files", finish: false, first_command: null } };
  expect(targetLabel(target)).toBe("Undo: Discard 3 files");
  expect(targetLabel({ Step: { ...target.Step, finish: true } })).toBe("Finish undo: Discard 3 files");
  expect(targetLabel({ Step: { ...target.Step, title: "Commit: a\tb" } })).toBe("Undo: Commit: a[U+0009]b");
  expect(blockedText(target)).toBeNull();

  expect(targetLabel({ Nothing: { older: false } })).toBeNull();
  expect(blockedText({ Nothing: { older: false } })).toBe("Nothing to undo in this repository.");
  expect(blockedText({ Nothing: { older: true } })).toBe(
    "Nothing to undo in this repository: older steps are not kept (only the newest 30).",
  );
  expect(targetLabel({ Blocked: { number: 4, block: "Push" } })).toBeNull();
  expect(blockedText({ Blocked: { number: 4, block: "Push" } })).toBe("Everything before the push is published; undo stops here.");
  expect(blockedText({ Blocked: { number: 4, block: { Operation: "Rebase" } } })).toBe(
    "A rebase is in progress. Abort it to go back to where it started, or finish it.",
  );
  expect(blockedText({ Blocked: { number: 4, block: { Operation: "CherryPick" } } })).toBe(
    "A cherry-pick is in progress. Abort it to go back to where it started, or finish it.",
  );
});

test("a failed read is tried again once, after a moment, so the timeline does not stay stale (B98)", async () => {
  vi.useFakeTimers();
  try {
    commands.stepsList.mockRejectedValueOnce({ kind: "Io", message: "No answer.", detail: null }).mockResolvedValue(listOf("Stage a.txt"));
    const { result } = renderHook(() => useSteps(1));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(result.current).toBeNull();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(STEPS_RETRY_MS);
    });
    expect(commands.stepsList).toHaveBeenCalledTimes(2);
    expect(result.current).toEqual(listOf("Stage a.txt"));
  } finally {
    vi.useRealTimers();
  }
});

test("a StepsChanged sent before the listener is in place is not lost: the first read waits for it (B98)", async () => {
  // A store that has not listened yet; the bindings it sees.
  vi.resetModules();
  const store = await import("./store");
  const ipc = await import("../../ipc/bindings");
  let place!: () => void;
  const placed = new Promise<void>((r) => (place = r));
  const listen = ipc.events.stepsChanged.listen;
  (ipc.events.stepsChanged as { listen: unknown }).listen = (cb: Parameters<typeof listen>[0]) => placed.then(() => listen(cb));
  try {
    // What the core holds now.
    let core = listOf("Stage a.txt");
    commands.stepsList.mockImplementation(() => Promise.resolve(core));
    renderHook(() => store.useSteps(1));
    await settle();
    // A step is recorded and announced before the listener is in place.
    core = listOf("Commit");
    await emit("stepsChanged", { id: 1 });
    await act(async () => place());
    await settle();
    expect(store.stepsOf(1)).toEqual(listOf("Commit"));
  } finally {
    (ipc.events.stepsChanged as { listen: unknown }).listen = listen;
  }
});

test("under a push, a step that only changed a setting is not said to be published (B174)", () => {
  const setting = step({ number: 4, kind: "RemoteSetActive", title: "Make fork the active remote", undo: "CanBeUndone", waiting: "Push" });
  expect(stateText(setting)).toBe("a push came after this setting; undo stops at the push");
  // Any other step keeps the published words.
  expect(stateText(step({ number: 4, kind: "Commit", undo: "CanBeUndone", waiting: "Push" }))).toBe("everything before the push is published; undo stops here");
  const list = (kind: StepKind): StepList => ({ steps: [step({ number: 5, kind: "Push", title: "Push main" }), step({ number: 4, kind, undo: "CanBeUndone", waiting: "Push" })], target: { Blocked: { number: 4, block: "Push" } } });
  const target = list("RemoteSetActive").target;
  expect(blockedText(target, list("RemoteSetActive"))).toBe("A push came after this setting; undo stops at the push.");
  expect(blockedText(target, list("Commit"))).toBe("Everything before the push is published; undo stops here.");
  // The undo dialog's refusal from the core, said for a setting the same way.
  const published = "Everything before the push is published; undo stops here.";
  expect(refusalText(published, list("RemoteSetActive"))).toBe("A push came after this setting; undo stops at the push.");
  expect(refusalText(published, list("Commit"))).toBe(published);
  expect(refusalText("Nothing to undo in this repository.", list("RemoteSetActive"))).toBe("Nothing to undo in this repository.");
  expect(refusalText(published, null)).toBe(published);
});
