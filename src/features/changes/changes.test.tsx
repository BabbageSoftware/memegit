/**
 * The working changes panel mounted: its lists and counts, staging and unstaging (whole files
 * and selected lines, with the early move of the rows), discarding and its confirmation, the
 * conflicted files, the chosen diff and its reads, the write gate's refusals, the commit box
 * (its fields, keys, paste, counter, Amend, an undone commit's message, the draft per tab),
 * and how many rows and renders it costs.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { resetViews } from "../layout/viewState";
import type { FileDiff_Serialize, HeadState, Status_Serialize } from "../../ipc/bindings";

const commands = await vi.hoisted(async () => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  ...(await import("../../test/steps")).stepsStandIns(),
  status: vi.fn(),
  diffWorktreeFile: vi.fn(),
  stage: vi.fn(),
  unstage: vi.fn(),
  stageLines: vi.fn(),
  unstageLines: vi.fn(),
  discard: vi.fn(),
  commit: vi.fn(),
  refsList: vi.fn(),
  commitDetails: vi.fn(),
  fileRead: vi.fn(),
  mergeToolName: vi.fn(() => Promise.resolve(null)),
  oplogList: vi.fn(() => Promise.resolve([])),
}));
type Listener = (e: { payload: unknown }) => void;
const { listeners, event } = vi.hoisted(() => {
  const listeners = { map: new Map<string, Listener[]>() };
  const event = (name: string) => ({
    listen: (cb: Listener) => {
      listeners.map.set(name, [...(listeners.map.get(name) ?? []), cb]);
      return Promise.resolve(() => listeners.map.set(name, (listeners.map.get(name) ?? []).filter((l) => l !== cb)));
    },
  });
  return { listeners, event };
});
vi.mock("../../ipc/bindings", () => ({
  commands,
  events: { stepsChanged: { listen: () => Promise.resolve(() => {}) }, repoChanged: event("changed"), repoGone: event("gone"), opLogAdded: event("oplog") },
}));
vi.mock("../../measure/measure", () => ({ stageIfMeasuring: vi.fn(), stagedListPainted: vi.fn() }));
// The real editor is CodeMirror; the stand-in shows the text and lets a test select
// document lines 1 to 2, as dragging over them would.
vi.mock("../diff/DiffEditor", () => ({
  default: ({ text, onSelectionChange }: { text: string; onSelectionChange?: (from: number, to: number) => void }) => (
    <div>
      <pre data-testid="diff-editor">{text}</pre>
      <button onClick={() => onSelectionChange?.(1, 2)}>select lines 1 to 2</button>
    </div>
  ),
  TextEditor: ({ initial }: { initial: string }) => <pre data-testid="text-editor">{initial}</pre>,
}));

import { passArming } from "../../test/clock";
import { ConfirmDialog } from "../confirm/ConfirmDialog";
import { clearNotices, Notices } from "../oplog/Notice";
import { ChangesPanel } from "./ChangesPanel";
import { FILE_ROW_HEIGHT } from "./FileList";
import { askChanges } from "./requests";
import { runWrite } from "../layout/writeGate";
import { CommitBox, forgetCommitDraft } from "./CommitBox";
import { useState } from "react";
import { BottomPanel } from "../layout/BottomPanel";
import { resetBottomPanel } from "../layout/panelState";
import { loadEditor } from "../diff/editorChunk";
import { loadDialogs } from "../layout/lazyDialog";

const HEAD = "h".repeat(40);

const summary = () => screen.getByRole("textbox", { name: "Commit summary" }) as HTMLInputElement;
const description = () => screen.getByRole("textbox", { name: "Commit description" }) as HTMLTextAreaElement;

function status(over: Partial<Status_Serialize> = {}): Status_Serialize {
  return {
    staged: [{ path: "a.txt", old_path: null, kind: "Added" }],
    unstaged: [
      { path: "b.txt", old_path: null, kind: "Modified" },
      { path: "c/", old_path: null, kind: "Untracked" },
    ],
    conflicted: [],
    in_progress: null,
    ...over,
  };
}

function diff(path: string, stamp: string, last = "new"): FileDiff_Serialize {
  return {
    path,
    old_path: null,
    kind: "Modified",
    body: {
      Text: [
        {
          old_start: 1,
          old_lines: 3,
          new_start: 1,
          new_lines: 3,
          lines: [
            { kind: "Context", old_no: 1, new_no: 1, text: "keep", no_newline: false },
            { kind: "Del", old_no: 2, new_no: null, text: "old", no_newline: false },
            { kind: "Add", old_no: null, new_no: 2, text: last, no_newline: false },
            { kind: "Context", old_no: 3, new_no: 3, text: "end", no_newline: false },
          ],
        },
      ],
    },
    truncated: false,
    crlf: false,
    stamp,
  };
}

/** A promise settled by the test, to hold an answer back. */
function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => ((resolve = res), (reject = rej)));
  return { promise, resolve, reject };
}

const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));

async function emit(name: string, payload: unknown) {
  await act(async () => {
    for (const l of listeners.map.get(name) ?? []) l({ payload });
  });
  await settle();
}

async function show(head: HeadState | null = { Branch: "main" }) {
  render(
    <>
      <Notices />
      <ChangesPanel repoId={1} head={head} />
      <ConfirmDialog />
    </>,
  );
  await settle();
}

// The diff's editor is shown only once the editors' chunk is in (`editorChunk.ts`), and
// that chunk holds more than the stand-in above: the conflict editor's workbench and
// CodeMirror. Loaded here, before any test, the stand-in is there as soon as a diff is
// shown; otherwise the first test to show one races that load, and loses it under load. The
// conflict editor's own chunk (`lazyDialog`) likewise, as the app loads it after the first frame.
beforeAll(() => Promise.all([loadEditor(), loadDialogs()]));

beforeEach(() => {
  vi.clearAllMocks();
  listeners.map.clear();
  clearNotices();
  resetBottomPanel();
  // A draft a test left in repository 1's commit box is not the next test's.
  forgetCommitDraft(1);
  // An answer a test queued and never used is not left for the next test.
  commands.status.mockReset().mockResolvedValue(status());
  commands.diffWorktreeFile.mockResolvedValue(diff("b.txt", "stamp-1"));
  for (const write of [commands.stage, commands.unstage, commands.stageLines, commands.unstageLines, commands.discard]) {
    write.mockResolvedValue(null);
  }
  commands.commit.mockResolvedValue(HEAD);
  commands.refsList.mockResolvedValue({
    head: { Branch: "main" },
    locals: [{ name: "main", oid: HEAD, upstream: null, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: true }],
    remotes: [],
    tags: [],
    stashes: [],
    remote_names: [],
    active_remote: null,
    worktrees: [],
  });
  commands.commitDetails.mockResolvedValue({
    oid: HEAD,
    message: "Fix the thing\n\nIt was broken.\n",
    author: { name: "A", email: "a@example.com" },
    committer: { name: "A", email: "a@example.com" },
    time: 0,
    parents: [],
    files: [],
  });
});

afterEach(() => {
  resetViews();
  cleanup();
  vi.useRealTimers();
});

test("ChangesPanel lists unstaged and staged separately with counts", async () => {
  await show();
  const unstaged = screen.getByRole("list", { name: "Unstaged changes" });
  const staged = screen.getByRole("list", { name: "Staged changes" });
  expect(within(unstaged).getByText("b.txt")).toBeTruthy();
  expect(within(unstaged).getByText("c/")).toBeTruthy();
  expect(within(unstaged).queryByText("a.txt")).toBeNull();
  expect(within(staged).getByText("a.txt")).toBeTruthy();
  expect(within(staged).queryByText("b.txt")).toBeNull();
  expect(screen.getByRole("heading", { name: /Unstaged/ }).textContent).toContain("2");
  expect(screen.getByRole("heading", { name: /^Staged/ }).textContent).toContain("1");
});

test("refetches status on every RepoChanged of its repository, Refs included", async () => {
  // The operation in progress follows Refs (MERGE_HEAD, rebase-merge, sequencer).
  await show();
  expect(commands.status).toHaveBeenCalledTimes(1);
  await emit("changed", { id: 2, scopes: ["Worktree", "Index"] });
  expect(commands.status).toHaveBeenCalledTimes(1);
  await emit("changed", { id: 1, scopes: ["Refs"] });
  expect(commands.status).toHaveBeenCalledTimes(2);
  await emit("changed", { id: 1, scopes: ["Worktree"] });
  expect(commands.status).toHaveBeenCalledTimes(3);
});

test("while the chosen diff is read, a status says so, for a screen reader too (B200)", async () => {
  commands.diffWorktreeFile.mockReturnValue(new Promise(() => {}));
  await show();
  // The region is there, empty, before any diff is read: a change inside it is announced.
  const region = document.querySelector<HTMLElement>("[data-diff-loading]")!;
  expect(region.getAttribute("aria-live")).toBe("polite");
  expect(region.textContent).toBe("");
  fireEvent.click(screen.getByText("b.txt"));
  await settle();
  expect(document.querySelector("[data-diff-loading]")).toBe(region);
  expect(region.textContent).toBe("Loading diff…");
});

test("a Refs-only change does not read the chosen diff again", async () => {
  commands.diffWorktreeFile.mockResolvedValue(diff("b.txt", "s1"));
  await show();
  fireEvent.click(screen.getByText("b.txt"));
  await settle();
  expect(commands.diffWorktreeFile).toHaveBeenCalledTimes(1);
  await emit("changed", { id: 1, scopes: ["Refs"] });
  expect(commands.diffWorktreeFile).toHaveBeenCalledTimes(1);
  await emit("changed", { id: 1, scopes: ["Index"] });
  expect(commands.diffWorktreeFile).toHaveBeenCalledTimes(2);
});

test("changes told while the chosen diff is being read make one more read, not one each (B253)", async () => {
  await show();
  fireEvent.click(screen.getByText("b.txt"));
  await settle();
  expect(commands.diffWorktreeFile).toHaveBeenCalledTimes(1);
  const first = deferred<FileDiff_Serialize>();
  commands.diffWorktreeFile.mockReturnValueOnce(first.promise);
  await emit("changed", { id: 1, scopes: ["Worktree"] });
  expect(commands.diffWorktreeFile).toHaveBeenCalledTimes(2);
  // Five more while that read is out: none is read yet.
  for (let i = 0; i < 5; i++) await emit("changed", { id: 1, scopes: ["Worktree", "Index"] });
  expect(commands.diffWorktreeFile).toHaveBeenCalledTimes(2);
  // Its answer is shown, then one read for all five.
  const last = deferred<FileDiff_Serialize>();
  commands.diffWorktreeFile.mockReturnValueOnce(last.promise);
  await act(async () => first.resolve(diff("b.txt", "s2", "second")));
  await settle();
  expect(screen.getByTestId("diff-editor").textContent).toContain("second");
  expect(commands.diffWorktreeFile).toHaveBeenCalledTimes(3);
  await act(async () => last.resolve(diff("b.txt", "s3", "third")));
  await settle();
  expect(screen.getByTestId("diff-editor").textContent).toContain("third");
  expect(commands.diffWorktreeFile).toHaveBeenCalledTimes(3);
  // Another file chosen while a read is out is read at once, and the old answer is not shown.
  const old = deferred<FileDiff_Serialize>();
  commands.diffWorktreeFile.mockReturnValueOnce(old.promise);
  await emit("changed", { id: 1, scopes: ["Worktree"] });
  commands.diffWorktreeFile.mockResolvedValueOnce(diff("a.txt", "a1", "staged one"));
  fireEvent.click(screen.getByText("a.txt"));
  await settle();
  expect(commands.diffWorktreeFile).toHaveBeenCalledTimes(5);
  expect(commands.diffWorktreeFile).toHaveBeenLastCalledWith(1, "a.txt", "Staged");
  await act(async () => old.resolve(diff("b.txt", "s4", "stale")));
  await settle();
  expect(screen.getByTestId("diff-editor").textContent).toContain("staged one");
});

test("clicking Stage on a file calls stage with its path", async () => {
  await show();
  fireEvent.click(screen.getByRole("button", { name: "Stage b.txt" }));
  await settle();
  expect(commands.stage).toHaveBeenCalledWith(1, ["b.txt"], expect.any(String));
  fireEvent.click(screen.getByRole("button", { name: "Unstage a.txt" }));
  await settle();
  expect(commands.unstage).toHaveBeenCalledWith(1, ["a.txt"], expect.any(String));
});

test("selecting lines in the diff and pressing Stage calls stage_lines with the matching LineSelection", async () => {
  await show();
  fireEvent.click(screen.getByText("b.txt"));
  await settle();
  expect(commands.diffWorktreeFile).toHaveBeenCalledWith(1, "b.txt", "Unstaged");
  const apply = await screen.findByRole("button", { name: "Stage selected lines" });
  expect((apply as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(screen.getByText("select lines 1 to 2"));

  const op = deferred<null>();
  commands.stageLines.mockReturnValueOnce(op.promise);
  const reread = deferred<FileDiff_Serialize>();
  fireEvent.click(apply);
  expect(commands.stageLines).toHaveBeenCalledWith(1, "b.txt", "stamp-1", [{ hunk: 0, lines: [1, 2] }], expect.any(String));
  // One line operation per file at a time: nothing more until the diff is read again.
  expect((screen.getByRole("button", { name: "Stage selected lines" }) as HTMLButtonElement).disabled).toBe(true);
  commands.diffWorktreeFile.mockReturnValueOnce(reread.promise);
  await act(async () => op.resolve(null));
  await settle();
  expect(commands.diffWorktreeFile).toHaveBeenLastCalledWith(1, "b.txt", "Unstaged");
  fireEvent.click(screen.getByText("select lines 1 to 2"));
  expect((screen.getByRole("button", { name: "Stage selected lines" }) as HTMLButtonElement).disabled).toBe(true);
  await act(async () => reread.resolve(diff("b.txt", "stamp-2", "newer")));
  await settle();
  fireEvent.click(screen.getByText("select lines 1 to 2"));
  fireEvent.click(screen.getByRole("button", { name: "Stage selected lines" }));
  expect(commands.stageLines).toHaveBeenLastCalledWith(1, "b.txt", "stamp-2", [{ hunk: 0, lines: [1, 2] }], expect.any(String));
});

test("a refused line stage shows the core's reason and reads the diff and status again", async () => {
  await show();
  fireEvent.click(screen.getByText("b.txt"));
  await settle();
  fireEvent.click(screen.getByText("select lines 1 to 2"));
  commands.stageLines.mockRejectedValueOnce({ kind: "Internal", message: "The file changed. Refresh and select again.", detail: null });
  const reads = commands.diffWorktreeFile.mock.calls.length;
  const statuses = commands.status.mock.calls.length;
  fireEvent.click(screen.getByRole("button", { name: "Stage selected lines" }));
  await settle();
  expect(screen.getByRole("alert").textContent).toContain("The file changed. Refresh and select again.");
  expect(commands.diffWorktreeFile.mock.calls.length).toBe(reads + 1);
  expect(commands.status.mock.calls.length).toBe(statuses + 1);
  expect(screen.getByTestId("diff-editor")).toBeTruthy();
});

test("a late diff answer for a file that is no longer selected is never shown", async () => {
  commands.status.mockResolvedValue(status({ unstaged: [
    { path: "b.txt", old_path: null, kind: "Modified" },
    { path: "d.txt", old_path: null, kind: "Modified" },
  ] }));
  await show();
  const slow = deferred<FileDiff_Serialize>();
  commands.diffWorktreeFile.mockReturnValueOnce(slow.promise).mockResolvedValueOnce(diff("d.txt", "d", "from d"));
  fireEvent.click(screen.getByText("b.txt"));
  fireEvent.click(screen.getByText("d.txt"));
  await settle();
  expect(screen.getByTestId("diff-editor").textContent).toContain("from d");
  await act(async () => slow.resolve(diff("b.txt", "b", "from b")));
  await settle();
  expect(screen.getByTestId("diff-editor").textContent).toContain("from d");
});

test("Discard asks for confirmation and does nothing on cancel", async () => {
  await show();
  const button = screen.getByRole("button", { name: "Discard b.txt" });
  button.focus();
  fireEvent.click(button);
  await settle();
  const dialog = screen.getByRole("alertdialog");
  expect(dialog.textContent).toMatch(/b\.txt/);
  expect(commands.undoCover).toHaveBeenCalledWith(1, { Discard: { paths: ["b.txt"] } });
  expect(dialog.textContent).toContain("You can undo this with ⌘Z.");
  expect(dialog.textContent).not.toMatch(/cannot be undone/i);
  expect(document.activeElement?.textContent).toBe("Cancel");
  fireEvent.keyDown(dialog, { key: "Escape" });
  await settle();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(commands.discard).not.toHaveBeenCalled();
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Discard b.txt" }));

  fireEvent.click(screen.getByRole("button", { name: "Discard b.txt" }));
  await settle();
  passArming();
  fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Discard" }));
  await settle();
  expect(commands.discard).toHaveBeenCalledWith(1, ["b.txt"], expect.any(String));
});

test("discarding an intent-to-add file says it empties the file", async () => {
  commands.status.mockResolvedValue(status({ staged: [], unstaged: [{ path: "later.txt", old_path: null, kind: "Added" }] }));
  await show();
  fireEvent.click(screen.getByRole("button", { name: "Discard later.txt" }));
  await settle();
  expect(screen.getByRole("alertdialog").textContent).toMatch(/empties the file/i);
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await settle();
});

test("conflicted files are listed without stage or discard actions, and open in the conflict editor", async () => {
  commands.status.mockResolvedValue(status({ conflicted: ["both.txt"], in_progress: "Merge" }));
  commands.fileRead.mockResolvedValue("<<<<<<< HEAD\na\n=======\nb\n>>>>>>> feat\n");
  await show();
  const list = screen.getByRole("list", { name: "Conflicted files" });
  expect(within(list).getByText("both.txt")).toBeTruthy();
  const buttons = within(list).queryAllByRole("button");
  expect(buttons.map((b) => b.title)).toEqual(["Resolve both.txt"]);
  fireEvent.click(buttons[0]);
  await settle();
  expect(commands.fileRead).toHaveBeenCalledWith(1, "both.txt");
  expect(screen.getByRole("region", { name: "Resolve both.txt" })).toBeTruthy();
  // Choosing a diff closes the conflict editor: one editor at a time.
  commands.diffWorktreeFile.mockResolvedValue(diff("b.txt", "s1"));
  fireEvent.click(screen.getByText("b.txt"));
  await settle();
  expect(screen.queryByRole("region", { name: "Resolve both.txt" })).toBeNull();
});

test("Commit is disabled with nothing staged or an empty message", async () => {
  commands.status.mockResolvedValue(status({ staged: [] }));
  await show();
  const commit = () => screen.getByRole("button", { name: "Commit" }) as HTMLButtonElement;
  const message = screen.getByRole("textbox", { name: "Commit summary" });
  expect(commit().disabled).toBe(true);
  fireEvent.change(message, { target: { value: "Add things" } });
  expect(commit().disabled).toBe(true);

  commands.status.mockResolvedValue(status());
  await emit("changed", { id: 1, scopes: ["Index"] });
  expect(commit().disabled).toBe(false);
  fireEvent.change(message, { target: { value: "   " } });
  expect(commit().disabled).toBe(true);
  fireEvent.change(message, { target: { value: "Add things" } });
  fireEvent.click(commit());
  await settle();
  expect(commands.commit).toHaveBeenCalledWith(1, "Add things", false, expect.any(String));
  expect((message as HTMLInputElement).value).toBe("");
});

test("Amend prefills the last message", async () => {
  commands.status.mockResolvedValue(status({ staged: [] }));
  await show();
  fireEvent.click(screen.getByRole("checkbox", { name: "Amend last commit" }));
  await settle();
  expect(summary().value).toBe("Fix the thing");
  expect(description().value).toBe("It was broken.");
  expect(commands.commitDetails).toHaveBeenCalledWith(1, HEAD);
  // Rewording needs nothing staged.
  const commit = screen.getByRole("button", { name: "Amend" }) as HTMLButtonElement;
  expect(commit.disabled).toBe(false);
  fireEvent.click(commit);
  await settle();
  // Nothing changed: the last message is sent as it was.
  expect(commands.commit).toHaveBeenCalledWith(1, "Fix the thing\n\nIt was broken.\n", true, expect.any(String));
});

test("a failed commit shows Git's output", async () => {
  commands.commit.mockRejectedValueOnce({
    kind: "GitFailed",
    message: "git commit failed.",
    detail: "pre-commit: <b>lint</b> failed\nsrc/a.ts:1 error",
  });
  await show();
  fireEvent.change(summary(), { target: { value: "Try" } });
  fireEvent.click(screen.getByRole("button", { name: "Commit" }));
  await settle();
  const alert = screen.getByRole("alert");
  expect(alert.textContent).toContain("git commit failed.");
  expect(alert.textContent).toContain("pre-commit: <b>lint</b> failed\nsrc/a.ts:1 error");
  expect(alert.querySelector("b")).toBeNull();
  // The message is kept, to try again.
  expect(summary().value).toBe("Try");
});

test("two writes are never sent at once", async () => {
  await show();
  const op = deferred<null>();
  commands.stage.mockReturnValueOnce(op.promise);
  fireEvent.click(screen.getByRole("button", { name: "Stage b.txt" }));
  fireEvent.click(screen.getByRole("button", { name: "Unstage a.txt" }));
  fireEvent.click(screen.getByRole("button", { name: "Stage all" }));
  expect(commands.stage).toHaveBeenCalledTimes(1);
  expect(commands.unstage).not.toHaveBeenCalled();
  await act(async () => op.resolve(null));
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Unstage a.txt" }));
  expect(commands.unstage).toHaveBeenCalledTimes(1);
});

test("RepoGone while the Discard dialog is open withdraws it, and no discard can be sent", async () => {
  await show();
  fireEvent.click(screen.getByRole("button", { name: "Discard b.txt" }));
  await settle();
  const action = within(screen.getByRole("alertdialog")).getByRole("button", { name: "Discard" });
  await emit("gone", { id: 1 });
  expect(screen.queryByRole("alertdialog")).toBeNull();
  passArming();
  fireEvent.click(action);
  await settle();
  expect(commands.discard).not.toHaveBeenCalled();
});

test("unmounting the panel while the Discard dialog is open withdraws it and writes nothing", async () => {
  const { rerender } = render(
    <>
      <ChangesPanel repoId={1} />
      <ConfirmDialog />
    </>,
  );
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Discard b.txt" }));
  await settle();
  const action = within(screen.getByRole("alertdialog")).getByRole("button", { name: "Discard" });
  rerender(<ConfirmDialog />);
  await settle();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  passArming();
  fireEvent.click(action);
  await settle();
  expect(commands.discard).not.toHaveBeenCalled();
});

test("a file that leaves the unstaged list while its Discard dialog is open is not discarded", async () => {
  await show();
  fireEvent.click(screen.getByRole("button", { name: "Discard b.txt" }));
  await settle();
  commands.status.mockResolvedValue(status({ unstaged: [{ path: "c/", old_path: null, kind: "Untracked" }] }));
  await emit("changed", { id: 1, scopes: ["Worktree"] });
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(screen.getByRole("alert").textContent).toMatch(/b\.txt changed .*nothing was discarded/i);
  expect(commands.discard).not.toHaveBeenCalled();
});

test("a file whose kind changes while its Discard dialog is open is not discarded", async () => {
  await show();
  fireEvent.click(screen.getByRole("button", { name: "Discard b.txt" }));
  await settle();
  commands.status.mockResolvedValue(status({ unstaged: [{ path: "b.txt", old_path: null, kind: "Deleted" }] }));
  await emit("changed", { id: 1, scopes: ["Worktree"] });
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(commands.discard).not.toHaveBeenCalled();
});

test("an unrelated status refresh keeps the Discard dialog, which then discards", async () => {
  await show();
  fireEvent.click(screen.getByRole("button", { name: "Discard b.txt" }));
  await settle();
  await emit("changed", { id: 1, scopes: ["Worktree"] });
  passArming();
  fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Discard" }));
  await settle();
  expect(commands.discard).toHaveBeenCalledWith(1, ["b.txt"], expect.any(String));
});

test("a closed tab's commit message draft is forgotten", () => {
  const write = () => Promise.resolve(true);
  const box = summary;
  const first = render(<CommitBox repoId={41} hasStaged busy={null} write={write} />);
  fireEvent.change(box(), { target: { value: "Half written" } });
  first.unmount();
  // Kept while the tab is open: switching away and back shows it again.
  const again = render(<CommitBox repoId={41} hasStaged busy={null} write={write} />);
  expect(box().value).toBe("Half written");
  again.unmount();
  forgetCommitDraft(41);
  render(<CommitBox repoId={41} hasStaged busy={null} write={write} />);
  expect(box().value).toBe("");
});

/** The working changes with a host element for their diff, as the workspace gives them, beside the bottom panel. */
async function showWithPanel() {
  function WithPanel() {
    const [host, setHost] = useState<HTMLElement | null>(null);
    return (
      <>
        <ChangesPanel repoId={1} diffHost={host} onDiffOpen={told} />
        <div ref={setHost} data-testid="host" />
        <BottomPanel repoId={1} />
      </>
    );
  }
  render(<WithPanel />);
  await settle();
}
const told = vi.fn();
const pressed = (name: string) => screen.getByRole("button", { name }).getAttribute("aria-pressed") === "true";

test("choosing a file shows its diff in the host and leaves the bottom panel as it is", async () => {
  await showWithPanel();
  expect(pressed("Terminal")).toBe(false);
  expect(pressed("Operation log")).toBe(false);
  fireEvent.click(screen.getByText("b.txt"));
  await settle();
  expect(screen.getByTestId("host").contains(screen.getByTestId("diff-editor"))).toBe(true);
  expect(pressed("Terminal")).toBe(false);
  expect(pressed("Operation log")).toBe(false);

  fireEvent.click(screen.getByRole("button", { name: "Operation log" }));
  await settle();
  fireEvent.click(within(screen.getByRole("list", { name: "Staged changes" })).getByText("a.txt"));
  await settle();
  expect(pressed("Operation log")).toBe(true);
  expect(screen.getByTestId("diff-editor")).toBeTruthy();

  // A collapsed panel stays collapsed.
  fireEvent.click(screen.getByRole("button", { name: "Collapse the bottom panel" }));
  fireEvent.click(within(screen.getByRole("list", { name: "Unstaged changes" })).getByText("b.txt"));
  await settle();
  expect(screen.getByRole("button", { name: "Expand the bottom panel" })).toBeTruthy();
  expect(screen.getByTestId("diff-editor")).toBeTruthy();
});

test("the workspace is told when a diff comes into view and goes, with how to close it", async () => {
  told.mockClear();
  await showWithPanel();
  // Mounted with nothing remembered: nothing in the centre, said once.
  expect(told.mock.calls).toEqual([[null]]);
  fireEvent.click(screen.getByText("b.txt"));
  await settle();
  expect(told).toHaveBeenCalledTimes(2);
  expect(told.mock.calls[1][0]).toEqual({ close: expect.any(Function), waiting: null, file: expect.any(Function) });
  const close = told.mock.calls[1][0].close as () => void;
  // Another file: still shown, nothing new to say.
  fireEvent.click(within(screen.getByRole("list", { name: "Staged changes" })).getByText("a.txt"));
  await settle();
  expect(told).toHaveBeenCalledTimes(2);
  act(() => close());
  expect(screen.queryByRole("region", { name: "Diff" })).toBeNull();
  expect(told).toHaveBeenLastCalledWith(null);
});

test("a refresh that reads the chosen diff again does not switch the panel away from the log", async () => {
  await showWithPanel();
  fireEvent.click(screen.getByText("b.txt"));
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Operation log" }));
  await settle();
  commands.diffWorktreeFile.mockResolvedValue(diff("b.txt", "stamp-2"));
  await emit("changed", { id: 1, scopes: ["Worktree", "Index"] });
  expect(commands.diffWorktreeFile).toHaveBeenCalledTimes(2);
  expect(pressed("Operation log")).toBe(true);
  expect(pressed("Terminal")).toBe(false);
});

const many = (n: number, prefix: string) =>
  Array.from({ length: n }, (_, i) => ({ path: `${prefix}/${String(i).padStart(5, "0")}.txt`, old_path: null, kind: "Modified" as const }));

test("10,000 changed files on each side render a bounded number of rows, and scrolling shows later ones", async () => {
  commands.status.mockResolvedValue({ staged: many(10_000, "s"), unstaged: many(10_000, "u"), conflicted: many(10_000, "c").map((f) => f.path), in_progress: "Merge" });
  await show();
  expect(screen.getByRole("heading", { name: /Unstaged/ }).textContent).toContain("10000");
  const rows = document.querySelectorAll("li").length;
  expect(rows).toBeGreaterThan(0);
  expect(rows).toBeLessThan(300);
  for (const name of ["Unstaged changes", "Staged changes", "Conflicted files"]) {
    expect(within(screen.getByRole("list", { name })).getAllByRole("listitem").length).toBeLessThan(100);
  }
  expect(screen.queryByText("u/09999.txt")).toBeNull();
  // Scrolled to the end of the unstaged list, its last rows are there.
  const list = screen.getByRole("list", { name: "Unstaged changes" });
  const scroller = list.closest("[data-file-scroller]") as HTMLElement;
  vi.spyOn(list, "getBoundingClientRect").mockReturnValue({ top: -10_000 * FILE_ROW_HEIGHT + 400 } as DOMRect);
  fireEvent.scroll(scroller);
  await settle();
  expect(screen.getByText("u/09999.txt")).toBeTruthy();
});

test("a status read that changes nothing re-renders nothing", async () => {
  const { stagedListPainted } = await import("../../measure/measure");
  // Every read answers with a new object of the same content.
  commands.status.mockImplementation(() => Promise.resolve(status()));
  await show();
  const painted = vi.mocked(stagedListPainted).mock.calls.length;
  await emit("changed", { id: 1, scopes: ["Worktree"] });
  expect(commands.status).toHaveBeenCalledTimes(2);
  expect(vi.mocked(stagedListPainted).mock.calls.length).toBe(painted);
  commands.status.mockImplementation(() => Promise.resolve(status({ staged: [] })));
  await emit("changed", { id: 1, scopes: ["Worktree"] });
  expect(vi.mocked(stagedListPainted).mock.calls.length).toBe(painted + 1);
});

test("a confirmed Discard that meets another write says which write is running", async () => {
  await show();
  fireEvent.click(screen.getByRole("button", { name: "Discard b.txt" }));
  await settle();
  let finish!: () => void;
  void runWrite(1, "Pulling into app", () => new Promise<null>((r) => (finish = () => r(null))));
  passArming();
  fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Discard" }));
  await settle();
  expect(commands.discard).not.toHaveBeenCalled();
  expect(screen.getByText("Wait for “Pulling into app” to finish.")).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
  await act(async () => finish());
});

test("a path with a line break in it cannot add lines to the Discard confirmation", async () => {
  commands.status.mockResolvedValue(status({ staged: [], unstaged: [{ path: "a\n\nAll is safe.txt", old_path: null, kind: "Modified" }] }));
  await show();
  fireEvent.click(screen.getByRole("button", { name: /^Discard a/ }));
  await settle();
  const dialog = screen.getByRole("alertdialog");
  expect(dialog.textContent).toContain("a[U+000A][U+000A]All is safe.txt");
  fireEvent.keyDown(dialog, { key: "Escape" });
  await settle();
});

/** The paths each list shows. */
function lists() {
  const names = (label: string) =>
    within(screen.getByRole("list", { name: label }))
      .queryAllByRole("button")
      // A row's own buttons are named for what they do; their tip may be the busy reason.
      .filter((b) => !/^(Stage|Unstage|Discard) /.test(b.getAttribute("aria-label") ?? b.title))
      .map((b) => b.title);
  return { unstaged: names("Unstaged changes"), staged: names("Staged changes") };
}

test("after a successful stage the staged list shows the file while the status read is still pending", async () => {
  await show();
  const read = deferred<Status_Serialize>();
  commands.status.mockReturnValue(read.promise);
  fireEvent.click(screen.getByRole("button", { name: "Stage b.txt" }));
  await settle();
  // The read is made after the write, as before, and has not answered yet.
  expect(commands.status).toHaveBeenCalledTimes(2);
  expect(lists()).toEqual({ unstaged: ["c/"], staged: ["a.txt", "b.txt"] });
  const { stagedListPainted } = await import("../../measure/measure");
  expect(vi.mocked(stagedListPainted)).toHaveBeenLastCalledWith(["a.txt", "b.txt"]);
  await act(async () => read.resolve(status({ staged: [{ path: "a.txt", old_path: null, kind: "Added" }, { path: "b.txt", old_path: null, kind: "Modified" }], unstaged: [{ path: "c/", old_path: null, kind: "Untracked" }] })));
  await settle();
  expect(lists()).toEqual({ unstaged: ["c/"], staged: ["a.txt", "b.txt"] });
});

test("a read started before the write that answers the old status does not put the lists back", async () => {
  await show();
  const op = deferred<null>();
  commands.stage.mockReturnValueOnce(op.promise);
  const old = deferred<Status_Serialize>();
  const after = deferred<Status_Serialize>();
  commands.status.mockReturnValueOnce(old.promise).mockReturnValueOnce(after.promise);
  fireEvent.click(screen.getByRole("button", { name: "Stage b.txt" }));
  // A change arrives while the write runs: its read starts before the write has finished.
  await emit("changed", { id: 1, scopes: ["Worktree"] });
  expect(commands.status).toHaveBeenCalledTimes(2);
  await act(async () => op.resolve(null));
  await settle();
  expect(lists()).toEqual({ unstaged: ["c/"], staged: ["a.txt", "b.txt"] });
  await act(async () => old.resolve(status()));
  await settle();
  expect(lists()).toEqual({ unstaged: ["c/"], staged: ["a.txt", "b.txt"] });
  // A read made after the write follows, and its answer is shown.
  expect(commands.status).toHaveBeenCalledTimes(3);
  await act(async () => after.resolve(status({ unstaged: [] })));
  await settle();
  expect(lists()).toEqual({ unstaged: [], staged: ["a.txt"] });
});

test("a confirming read that differs from the early lists replaces them", async () => {
  await show();
  const read = deferred<Status_Serialize>();
  commands.status.mockReturnValueOnce(read.promise);
  fireEvent.click(screen.getByRole("button", { name: "Stage b.txt" }));
  await settle();
  expect(lists()).toEqual({ unstaged: ["c/"], staged: ["a.txt", "b.txt"] });
  // b.txt was changed again as it was staged.
  await act(async () =>
    read.resolve(status({ staged: [{ path: "a.txt", old_path: null, kind: "Added" }, { path: "b.txt", old_path: null, kind: "Modified" }] })),
  );
  await settle();
  expect(lists()).toEqual({ unstaged: ["b.txt", "c/"], staged: ["a.txt", "b.txt"] });
});

test("a failed, refused or cancelled stage moves nothing", async () => {
  await show();
  const before = lists();
  commands.status.mockReturnValue(new Promise(() => {}));
  commands.stage.mockRejectedValueOnce({ kind: "GitFailed", message: "git add failed.", detail: null });
  fireEvent.click(screen.getByRole("button", { name: "Stage b.txt" }));
  await settle();
  expect(lists()).toEqual(before);
  commands.stage.mockRejectedValueOnce({ kind: "Cancelled", message: "Cancelled.", detail: null });
  fireEvent.click(screen.getByRole("button", { name: "Stage b.txt" }));
  await settle();
  expect(lists()).toEqual(before);
  // Refused: another write of the repository is running.
  const other = deferred<null>();
  runWrite(1, "Fetching", () => other.promise);
  fireEvent.click(screen.getByRole("button", { name: "Stage all" }));
  await settle();
  expect(lists()).toEqual(before);
  await act(async () => other.resolve(null));
});

test("an untracked folder and a rename do not move early", async () => {
  commands.status.mockResolvedValue(
    status({
      staged: [{ path: "new.txt", old_path: "old.txt", kind: "Renamed" }],
      unstaged: [{ path: "c/", old_path: null, kind: "Untracked" }],
    }),
  );
  await show();
  commands.status.mockReturnValue(new Promise(() => {}));
  fireEvent.click(screen.getByRole("button", { name: "Stage c/" }));
  await settle();
  expect(commands.stage).toHaveBeenCalledWith(1, ["c/"], expect.any(String));
  fireEvent.click(screen.getByRole("button", { name: "Unstage new.txt" }));
  await settle();
  expect(commands.unstage).toHaveBeenCalledWith(1, ["old.txt", "new.txt"], expect.any(String));
  expect(lists()).toEqual({ unstaged: ["c/"], staged: ["old.txt → new.txt"] });
});

test("unstage all moves the rows at once", async () => {
  await show();
  commands.status.mockReturnValue(new Promise(() => {}));
  commands.status.mockClear();
  // a.txt is a staged addition: it waits for the read. Stage all first gives a modification to unstage.
  fireEvent.click(screen.getByRole("button", { name: "Stage all" }));
  await settle();
  expect(lists()).toEqual({ unstaged: ["c/"], staged: ["a.txt", "b.txt"] });
  fireEvent.click(screen.getByRole("button", { name: "Unstage all" }));
  await settle();
  expect(commands.unstage).toHaveBeenCalledWith(1, ["a.txt", "b.txt"], expect.any(String));
  expect(lists()).toEqual({ unstaged: ["b.txt", "c/"], staged: ["a.txt"] });
});

test("the commit box has a summary and a description", async () => {
  await show();
  expect(summary().tagName).toBe("INPUT");
  expect(summary().placeholder).toBe("Summary");
  expect(description().tagName).toBe("TEXTAREA");
  expect(description().placeholder).toBe("Description");
  expect(screen.queryByRole("textbox", { name: "Commit message" })).toBeNull();
});

test("the counter shows what is left of 72", async () => {
  await show();
  const counter = () => summary().parentElement!.querySelector("[aria-hidden='true']") as HTMLElement;
  expect(counter().textContent).toBe("72");
  fireEvent.change(summary(), { target: { value: "x".repeat(10) } });
  expect(counter().textContent).toBe("62");
  expect(counter().className).not.toContain("text-danger");
  expect(summary().getAttribute("aria-describedby")).toBeNull();
  fireEvent.change(summary(), { target: { value: "x".repeat(80) } });
  expect(counter().textContent).toBe("-8");
  expect(counter().className).toContain("text-danger");
  // Nothing is refused: the length is said once, not on every key.
  const said = document.getElementById(summary().getAttribute("aria-describedby")!);
  expect(said?.textContent).toBe("The summary is longer than 72 characters.");
  expect((screen.getByRole("button", { name: "Commit" }) as HTMLButtonElement).disabled).toBe(false);
});

test("what is sent is the summary, a blank line and the description", async () => {
  await show();
  fireEvent.change(summary(), { target: { value: "Fix it" } });
  fireEvent.change(description(), { target: { value: "Because." } });
  fireEvent.click(screen.getByRole("button", { name: "Commit" }));
  await settle();
  expect(commands.commit).toHaveBeenLastCalledWith(1, "Fix it\n\nBecause.", false, expect.any(String));
  // Sent and still as sent: both fields are cleared.
  expect(summary().value).toBe("");
  expect(description().value).toBe("");

  fireEvent.change(summary(), { target: { value: "Fix it" } });
  fireEvent.click(screen.getByRole("button", { name: "Commit" }));
  await settle();
  expect(commands.commit).toHaveBeenLastCalledWith(1, "Fix it", false, expect.any(String));
});

test("Enter in the summary moves to the description", async () => {
  await show();
  summary().focus();
  fireEvent.change(summary(), { target: { value: "Fix it" } });
  const enter = fireEvent.keyDown(summary(), { key: "Enter" });
  expect(enter).toBe(false);
  expect(document.activeElement).toBe(description());
  expect(commands.commit).not.toHaveBeenCalled();
});

test("a blank summary disables Commit whatever the description holds", async () => {
  await show();
  const commit = screen.getByRole("button", { name: "Commit" }) as HTMLButtonElement;
  fireEvent.change(description(), { target: { value: "Because." } });
  expect(commit.disabled).toBe(true);
  expect(commit.title).toBe("Write a message first");
  fireEvent.change(summary(), { target: { value: "  " } });
  expect(commit.disabled).toBe(true);
  fireEvent.change(summary(), { target: { value: "Fix it" } });
  expect(commit.disabled).toBe(false);
});

test("a description alone survives typing", async () => {
  await show();
  fireEvent.change(description(), { target: { value: "First\n" } });
  fireEvent.change(description(), { target: { value: "First\n\nSecond" } });
  expect(summary().value).toBe("");
  expect(description().value).toBe("First\n\nSecond");
});

test("turning Amend on fills an empty box with the last message, split", async () => {
  commands.commitDetails.mockResolvedValue({
    oid: HEAD,
    message: "Old subject\n\nOld body",
    author: { name: "A", email: "a@example.com" },
    committer: { name: "A", email: "a@example.com" },
    time: 0,
    parents: [],
    files: [],
  });
  await show();
  fireEvent.click(screen.getByRole("checkbox", { name: "Amend last commit" }));
  await settle();
  expect(summary().value).toBe("Old subject");
  expect(description().value).toBe("Old body");
});

test("turning Amend on keeps a box that has only a description", async () => {
  await show();
  fireEvent.change(description(), { target: { value: "Mine" } });
  fireEvent.click(screen.getByRole("checkbox", { name: "Amend last commit" }));
  await settle();
  expect(summary().value).toBe("");
  expect(description().value).toBe("Mine");
});

test("an undone commit's message comes back split", async () => {
  await show();
  act(() => askChanges(1, { kind: "undoneMessage", message: "fix typo\n\nIn the README.\n" }));
  expect(summary().value).toBe("fix typo");
  expect(description().value).toBe("In the README.");
  // A box with something in it is left as it is.
  fireEvent.change(summary(), { target: { value: "" } });
  fireEvent.change(description(), { target: { value: "my own words" } });
  act(() => askChanges(1, { kind: "undoneMessage", message: "other" }));
  expect(summary().value).toBe("");
  expect(description().value).toBe("my own words");
});

test("a failed commit keeps both fields", async () => {
  commands.commit.mockRejectedValueOnce({ kind: "GitFailed", message: "git commit failed.", detail: null });
  await show();
  fireEvent.change(summary(), { target: { value: "Try" } });
  fireEvent.change(description(), { target: { value: "Again." } });
  fireEvent.click(screen.getByRole("button", { name: "Commit" }));
  await settle();
  expect(commands.commit).toHaveBeenCalledWith(1, "Try\n\nAgain.", false, expect.any(String));
  expect(summary().value).toBe("Try");
  expect(description().value).toBe("Again.");
});

test("the palette's Commit… focuses the summary", async () => {
  await show();
  act(() => askChanges(1, { kind: "focusMessage" }));
  expect(document.activeElement).toBe(summary());
  description().focus();
  act(() => askChanges(1, { kind: "amend" }));
  expect(document.activeElement).toBe(summary());
  await settle();
});

/** The panel's top line: its words without the branch, and the branch's pill. */
function topLine() {
  const line = screen.getByText(/^(No changes|\d+ changed files?)( on)?$/).parentElement!;
  return { words: line.firstElementChild!.textContent, branch: line.lastElementChild! };
}

test("the top line says how many files changed and where", async () => {
  commands.status.mockResolvedValue(status({ staged: [], unstaged: [{ path: "b.txt", old_path: null, kind: "Modified" }] }));
  await show();
  expect(screen.getByText("1 changed file on")).toBeTruthy();
  expect(topLine().branch.textContent).toBe("main");
  expect(topLine().branch.className).toContain("bg-accent");
  cleanup();

  // a.txt is both staged and unstaged: counted once.
  commands.status.mockResolvedValue(
    status({
      staged: [{ path: "a.txt", old_path: null, kind: "Modified" }],
      unstaged: [
        { path: "a.txt", old_path: null, kind: "Modified" },
        { path: "b.txt", old_path: null, kind: "Modified" },
      ],
      conflicted: ["c.txt"],
    }),
  );
  await show();
  expect(topLine().words).toBe("3 changed files on");
  cleanup();

  commands.status.mockResolvedValue(status({ staged: [], unstaged: [] }));
  await show();
  expect(topLine().words).toBe("No changes on");
  cleanup();

  // Detached: HEAD in words, as plain muted text.
  await show({ Detached: "abcdef1234567890" });
  expect(topLine().branch.textContent).toBe("detached at abcdef1");
  expect(topLine().branch.className).not.toContain("bg-accent");
  expect(topLine().branch.className).toContain("text-fg-muted");
});

test("the kind letter has a colour as well as a letter", async () => {
  commands.status.mockResolvedValue(
    status({
      staged: [{ path: "new.ts", old_path: null, kind: "Added" }],
      unstaged: [
        { path: "src/a.ts", old_path: null, kind: "Modified" },
        { path: "gone.ts", old_path: null, kind: "Deleted" },
      ],
      conflicted: ["both.ts"],
      in_progress: "Merge",
    }),
  );
  await show();
  const letter = (path: string) => screen.getByTitle(path).firstElementChild as HTMLElement;
  expect(letter("new.ts").className).toContain("text-ok");
  expect(letter("gone.ts").className).toContain("text-danger");
  expect(letter("src/a.ts").className).toContain("text-warn");
  expect((screen.getByTitle("Resolve both.ts").firstElementChild as HTMLElement).className).toContain("text-danger");
  expect(screen.getByTitle("src/a.ts").textContent).toBe("Msrc/a.ts");
  // The conflicted list's hint stands off the heading's divider above it too.
  const hint = screen.getByText(/^Choose a file to resolve it\./).className.split(" ");
  expect(hint).toContain("pt-1");
  expect(hint).toContain("pb-1");
});

test("Stage all is filled, Unstage all outlined", async () => {
  await show();
  const stageAll = screen.getByRole("button", { name: "Stage all" });
  const unstageAll = screen.getByRole("button", { name: "Unstage all" });
  expect(stageAll.className).toContain("bg-ok");
  expect(stageAll.className).toContain("text-bg");
  expect(unstageAll.className).not.toContain("bg-ok");
  expect(unstageAll.className).toContain("border-border");
});

test("the headings stay at the top of the scroller, and the rows in view are measured from each list's own top", async () => {
  commands.status.mockResolvedValue({ staged: many(1_000, "s"), unstaged: many(1_000, "u"), conflicted: [], in_progress: null });
  await show();
  for (const name of [/Unstaged/, /^Staged/]) {
    const bar = screen.getByRole("heading", { name }).parentElement!;
    expect(bar.className).toContain("sticky");
    expect(bar.className).toContain("top-0");
    // A sibling of the lists, not around them: a sticky element keeps its place in the
    // flow, so each list's offset in the scroller is what it would be without it.
    expect(bar.querySelector("ul")).toBeNull();
  }
  const list = screen.getByRole("list", { name: "Unstaged changes" });
  const scroller = list.closest("[data-file-scroller]") as HTMLElement;
  // The list's top is 500 rows above the scroller's: rows 488 (12 rows of margin) to
  // 542 (an 800 px view, 31 rows, and 12 of margin) are in the document.
  vi.spyOn(list, "getBoundingClientRect").mockReturnValue({ top: -500 * FILE_ROW_HEIGHT } as DOMRect);
  vi.spyOn(scroller, "getBoundingClientRect").mockReturnValue({ top: 0 } as DOMRect);
  fireEvent.scroll(scroller);
  await settle();
  const shown = within(list).getAllByRole("listitem");
  expect(FILE_ROW_HEIGHT).toBe(26);
  expect(shown.length).toBe(542 - 488 + 1);
  expect(shown[0].textContent).toContain("u/00488.txt");
  expect(shown[shown.length - 1].textContent).toContain("u/00542.txt");
  expect(shown[0].style.top).toBe(`${488 * 26}px`);
});

/** Repository 1's last commit has message `message`. */
function lastMessage(message: string) {
  commands.commitDetails.mockResolvedValue({
    oid: HEAD,
    message,
    author: { name: "A", email: "a@example.com" },
    committer: { name: "A", email: "a@example.com" },
    time: 0,
    parents: [],
    files: [],
  });
}

async function amendAndCommit() {
  fireEvent.click(screen.getByRole("button", { name: "Amend" }));
  await settle();
}

test("an amend that changes nothing sends the last message as it was", async () => {
  lastMessage("A\nB");
  await show();
  fireEvent.click(screen.getByRole("checkbox", { name: "Amend last commit" }));
  await settle();
  expect(summary().value).toBe("A");
  expect(description().value).toBe("B");
  // A character typed and deleted again changes nothing.
  fireEvent.change(summary(), { target: { value: "Ax" } });
  fireEvent.change(summary(), { target: { value: "A" } });
  await amendAndCommit();
  expect(commands.commit).toHaveBeenLastCalledWith(1, "A\nB", true, expect.any(String));
});

test("an amend whose summary changed sends the summary, a blank line and the description", async () => {
  lastMessage("A\nB");
  await show();
  fireEvent.click(screen.getByRole("checkbox", { name: "Amend last commit" }));
  await settle();
  fireEvent.change(summary(), { target: { value: "A2" } });
  await amendAndCommit();
  expect(commands.commit).toHaveBeenLastCalledWith(1, "A2\n\nB", true, expect.any(String));
});

test("an unchanged amend keeps the last message's blank lines and trailing spaces", async () => {
  lastMessage("A\n\n\nB \n");
  await show();
  fireEvent.click(screen.getByRole("checkbox", { name: "Amend last commit" }));
  await settle();
  await amendAndCommit();
  expect(commands.commit).toHaveBeenLastCalledWith(1, "A\n\n\nB \n", true, expect.any(String));
});

test("an undone commit's message committed unchanged is sent as it was", async () => {
  await show();
  act(() => askChanges(1, { kind: "undoneMessage", message: "fix typo\nIn the README.\n" }));
  fireEvent.click(screen.getByRole("button", { name: "Commit" }));
  await settle();
  expect(commands.commit).toHaveBeenLastCalledWith(1, "fix typo\nIn the README.\n", false, expect.any(String));
  // Cleared after the commit: the original is gone with the fields.
  fireEvent.change(summary(), { target: { value: "fix typo" } });
  fireEvent.change(description(), { target: { value: "In the README." } });
  fireEvent.click(screen.getByRole("button", { name: "Commit" }));
  await settle();
  expect(commands.commit).toHaveBeenLastCalledWith(1, "fix typo\n\nIn the README.", false, expect.any(String));
});

test("a focused row is not hidden under a sticky heading", async () => {
  await show();
  const scroller = screen.getByRole("list", { name: "Unstaged changes" }).closest("[data-file-scroller]") as HTMLElement;
  expect(scroller.style.scrollPaddingTop).toBe("26px");
});

test("the commit fields show focus as the filter does: the accent outline, not defeated by outline-none", async () => {
  await show();
  for (const field of [summary(), description()]) {
    const classes = field.className.split(" ");
    expect(classes, field.getAttribute("aria-label")!).toContain("focus-visible:outline-2");
    expect(classes, field.getAttribute("aria-label")!).toContain("focus-visible:outline-accent");
    expect(classes, field.getAttribute("aria-label")!).not.toContain("outline-none");
  }
  await settle();
});

test("the commit box is short: the description starts at two lines, the box's padding and gaps one step tighter", async () => {
  await show();
  expect((description() as HTMLTextAreaElement).rows).toBe(2);
  // No least height that would keep it taller than its two lines.
  expect(description().className).not.toMatch(/\bmin-h-/);
  const box = description().parentElement!;
  expect(box.className.split(" ")).toEqual(expect.arrayContaining(["p-2", "gap-1.5"]));
  await settle();
});

/** Pastes `text` into `field`; returns whether the browser's own paste was left to happen. */
const paste = (field: HTMLElement, text: string) => fireEvent.paste(field, { clipboardData: { getData: (type: string) => (type === "text/plain" ? text : "") } });

test("a pasted text of several lines in the summary, with the description empty, is split into both fields", async () => {
  await show();
  expect(paste(summary(), "fix login\r\n\r\nThe token expired\ntoo early.\n")).toBe(false);
  expect(summary().value).toBe("fix login");
  expect(description().value).toBe("The token expired\ntoo early.");
  await settle();
});

test("after a pasted text is split, the caret is where the paste ended, not at the end (B126)", async () => {
  await show();
  fireEvent.change(summary(), { target: { value: "abcdef" } });
  summary().focus();
  (summary() as HTMLInputElement).setSelectionRange(3, 3);
  expect(paste(summary(), "fix\n\nbody")).toBe(false);
  expect(summary().value).toBe("abcfix");
  expect(description().value).toBe("bodydef");
  expect(document.activeElement).toBe(description());
  expect((description() as HTMLTextAreaElement).selectionStart).toBe(4);
  expect((description() as HTMLTextAreaElement).selectionEnd).toBe(4);
  await settle();
});

test("a one-line paste into the summary is the browser's own", async () => {
  await show();
  expect(paste(summary(), "fix login")).toBe(true);
  expect(summary().value).toBe("");
  expect(description().value).toBe("");
  await settle();
});

test("a paste of several lines into the summary with the description written is the browser's own", async () => {
  await show();
  fireEvent.change(description(), { target: { value: "Already here." } });
  expect(paste(summary(), "fix login\n\nmore")).toBe(true);
  expect(summary().value).toBe("");
  expect(description().value).toBe("Already here.");
  await settle();
});

// A path with a right-to-left override, a zero-width space and a line feed: shown, each is a
// visible code point on one line; sent to the core, the path is the one the status listed.
const HOSTILE = "a\u202Eb\u200B\n.txt";
const SHOWN = "a[U+202E]b[U+200B][U+000A].txt";
const HIDDEN = /[\u202E\u200B\n]/;

/** Every `title` and `aria-label` in `root`, none of which may hold a hidden character or a line break. */
function expectNoHidden(root: Element) {
  for (const el of [root, ...root.querySelectorAll("[title],[aria-label]")]) {
    expect(el.getAttribute("title") ?? "").not.toMatch(HIDDEN);
    expect(el.getAttribute("aria-label") ?? "").not.toMatch(HIDDEN);
  }
}

test("a path's hidden characters and line breaks show as code points in its rows, tips, buttons and diff bar; the core gets the path as listed", async () => {
  commands.status.mockResolvedValue(
    status({
      staged: [{ path: HOSTILE, old_path: "old\u202E\n.txt", kind: "Renamed" }],
      unstaged: [{ path: HOSTILE, old_path: null, kind: "Modified" }],
    }),
  );
  commands.diffWorktreeFile.mockResolvedValue(diff(HOSTILE, "stamp-1"));
  await show();
  const unstaged = screen.getByRole("list", { name: "Unstaged changes" });
  const row = within(unstaged).getByTitle(SHOWN);
  expect(row.textContent).toContain(SHOWN);
  expect(within(unstaged).getByRole("button", { name: `Discard ${SHOWN}` }).title).toBe(`Discard ${SHOWN}`);
  expect(within(unstaged).getByRole("button", { name: `Stage ${SHOWN}` }).title).toBe(`Stage ${SHOWN}`);
  const staged = screen.getByRole("list", { name: "Staged changes" });
  expect(within(staged).getByTitle(`old[U+202E][U+000A].txt → ${SHOWN}`).textContent).toContain(`old[U+202E][U+000A].txt→${SHOWN}`);
  expect(within(staged).getByRole("button", { name: `Unstage ${SHOWN}` })).toBeTruthy();
  expectNoHidden(unstaged);
  expectNoHidden(staged);
  expect(unstaged.textContent! + staged.textContent!).not.toMatch(HIDDEN);

  fireEvent.click(row);
  await settle();
  expect(commands.diffWorktreeFile).toHaveBeenCalledWith(1, HOSTILE, "Unstaged");
  const diffSection = screen.getByRole("region", { name: "Diff" });
  expect(within(diffSection).getByTitle(SHOWN).textContent).toBe(SHOWN);
  expectNoHidden(diffSection);

  fireEvent.click(within(unstaged).getByRole("button", { name: `Stage ${SHOWN}` }));
  await settle();
  expect(commands.stage).toHaveBeenCalledWith(1, [HOSTILE], expect.any(String));
});

test("an untracked folder's note shows its path's hidden characters as code points", async () => {
  const folder = "d\u202E\u200B\n/";
  commands.status.mockResolvedValue(status({ unstaged: [{ path: folder, old_path: null, kind: "Untracked" }] }));
  await show();
  fireEvent.click(within(screen.getByRole("list", { name: "Unstaged changes" })).getByTitle("d[U+202E][U+200B][U+000A]/"));
  await settle();
  expect(screen.getByRole("note").textContent).toBe(
    "d[U+202E][U+200B][U+000A]/ is an untracked folder. Stage it to add the files inside it that Git does not ignore.",
  );
});

test("the notice of a file changed while its Discard was asked about names the path on one line", async () => {
  commands.status.mockResolvedValue(status({ unstaged: [{ path: HOSTILE, old_path: null, kind: "Modified" }] }));
  await show();
  fireEvent.click(screen.getByRole("button", { name: `Discard ${SHOWN}` }));
  await settle();
  commands.status.mockResolvedValue(status());
  await emit("changed", { id: 1, scopes: ["Worktree"] });
  expect(screen.getByRole("alert").textContent).toContain(`${SHOWN} changed while you were deciding, so nothing was discarded.`);
  expect(commands.discard).not.toHaveBeenCalled();
});

test("Unstage and Discard of a path with hidden characters send the core the paths as listed", async () => {
  commands.status.mockResolvedValue(
    status({
      staged: [{ path: HOSTILE, old_path: "old\u202E\n.txt", kind: "Renamed" }],
      unstaged: [{ path: HOSTILE, old_path: null, kind: "Modified" }],
    }),
  );
  await show();
  fireEvent.click(screen.getByRole("button", { name: `Unstage ${SHOWN}` }));
  await settle();
  expect(commands.unstage).toHaveBeenCalledWith(1, ["old\u202E\n.txt", HOSTILE], expect.any(String));
  fireEvent.click(screen.getByRole("button", { name: `Discard ${SHOWN}` }));
  await settle();
  expect(commands.undoCover).toHaveBeenCalledWith(1, { Discard: { paths: [HOSTILE] } });
  passArming();
  fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Discard" }));
  await settle();
  expect(commands.discard).toHaveBeenCalledWith(1, [HOSTILE], expect.any(String));
});

test("a file's context menu offers its history; a folder and a heading have no menu", async () => {
  const onFileHistory = vi.fn();
  render(<ChangesPanel repoId={1} onFileHistory={onFileHistory} />);
  await settle();
  fireEvent.contextMenu(screen.getByText("b.txt"), { clientX: 5, clientY: 5 });
  fireEvent.click(screen.getByRole("menuitem", { name: "File history" }));
  expect(onFileHistory).toHaveBeenCalledWith("b.txt", null);

  // A file in no commit yet: offered, but it cannot be chosen.
  fireEvent.contextMenu(screen.getByText("a.txt"), { clientX: 5, clientY: 5 });
  const item = screen.getByRole("menuitem", { name: "File history" }) as HTMLButtonElement;
  expect(item.disabled).toBe(true);
  fireEvent.keyDown(item, { key: "Escape" });
  expect(screen.queryByRole("menu")).toBeNull();

  fireEvent.contextMenu(screen.getByText("c/"), { clientX: 5, clientY: 5 });
  expect(screen.queryByRole("menu")).toBeNull();
  fireEvent.contextMenu(screen.getByText("Unstaged"), { clientX: 5, clientY: 5 });
  expect(screen.queryByRole("menu")).toBeNull();
});

test("a staged rename's history is its old path's, from HEAD", async () => {
  commands.status.mockResolvedValue(status({ staged: [{ path: "new.txt", old_path: "old.txt", kind: "Renamed" }], unstaged: [] }));
  const onFileHistory = vi.fn();
  render(<ChangesPanel repoId={1} onFileHistory={onFileHistory} />);
  await settle();
  fireEvent.contextMenu(screen.getByText("new.txt"), { clientX: 5, clientY: 5 });
  fireEvent.click(screen.getByRole("menuitem", { name: "File history" }));
  expect(onFileHistory).toHaveBeenCalledWith("old.txt", null);
});
