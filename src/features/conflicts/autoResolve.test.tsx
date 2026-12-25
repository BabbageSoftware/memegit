// Automatic conflict resolution with the core mocked: the run after a stop and from the
// banner's button, through the write gate; the list of files resolved and its reads; the
// banner's line, `Accept all` and its question; the editor's part with `Accept` and `Put
// the conflict back`; the words of files left and not accepted; and where focus lands.
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);
vi.mock("../../measure/measure", () => ({ stageIfMeasuring: vi.fn(), stagedListPainted: vi.fn() }));

import { commands, resetBindings } from "../../test/bindings";
import { passArming } from "../../test/clock";
import type { AutoResolved_Serialize, Status } from "../../ipc/bindings";
import { subscribeStatus } from "../changes/statusStore";
import { ConfirmDialog } from "../confirm/ConfirmDialog";
import { resetConfirmsForTests } from "../confirm/confirm";
import { gatedWrite } from "../layout/gatedWrite";
import { clearNotices } from "../oplog/Notice";
import { notifications } from "../notify/store";
import { AutoBanner, AutoPanel, afterStop, clearAutoRuns, keptLine, resolveAutomatically } from "./autoResolve";
import { autoResolvedNow, clearAutoResolved } from "./autoState";
import { clearDrafts, setDraft, setSavedEdits } from "./drafts";
import { conflictLabels } from "./labels";

const REPO = 7;
const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));

function status(over: Partial<Status> = {}): Status {
  return { staged: [], unstaged: [], conflicted: ["a.ts", "b.json", "c.md"], in_progress: "Merge", ...over } as Status;
}

const A: AutoResolved_Serialize = {
  path: "a.ts",
  kept: [
    { kind: "Function", name: "a", side: "Ours", removed: false, renamed_from: null },
    { kind: "Function", name: "b", side: "Theirs", removed: false, renamed_from: null },
  ],
  check: [],
};
const B: AutoResolved_Serialize = { path: "b.json", kept: [{ kind: "Key", name: "x", side: "Both", removed: false, renamed_from: null }], check: [] };
/** A file whose sides changed members side by side: accepted only on its own. */
const C: AutoResolved_Serialize = { path: "c.md", kept: [], check: ["Counter"] };

let stopStatus: (() => void) | null = null;
async function follow(s: Status) {
  commands.status.mockResolvedValue(s);
  stopStatus = subscribeStatus(REPO, { status: () => {}, failed: () => {} } as never);
  await settle();
}

beforeEach(() => {
  resetBindings();
  clearDrafts();
  clearAutoResolved();
  clearAutoRuns();
  clearNotices();
  commands.settingsGet.mockResolvedValue({ auto_resolve_conflicts: true });
  commands.conflictAutoResolve.mockResolvedValue({ files: [], resolved: 2 });
  commands.conflictAutoResolved.mockResolvedValue([A, B]);
  commands.conflictMarkResolved.mockResolvedValue(null);
  commands.conflictAutoAccept.mockImplementation((_id: number, paths: string[]) => Promise.resolve({ accepted: paths, changed: [], not_conflicted: [], failed: [] }));
  commands.conflictAutoPutBack.mockResolvedValue("Done");
});
afterEach(() => {
  resetConfirmsForTests();
  stopStatus?.();
  stopStatus = null;
  cleanup();
  vi.useRealTimers();
});

test("a write that stops with conflicts resolves them once through the write gate when the setting is on; one that ends does not", async () => {
  await gatedWrite(REPO, "Merging", () => Promise.resolve("Done"));
  await settle();
  expect(commands.conflictAutoResolve).not.toHaveBeenCalled();

  await gatedWrite(REPO, "Merging", () => Promise.resolve("Conflicts"));
  await settle();
  expect(commands.settingsGet).toHaveBeenCalledTimes(1);
  expect(commands.conflictAutoResolve).toHaveBeenCalledExactlyOnceWith(REPO, null, expect.any(String));
  // Then the list of files resolved is read.
  expect(autoResolvedNow(REPO).map((f) => f.path)).toEqual(["a.ts", "b.json"]);
});

test("with the setting off, a stop resolves nothing", async () => {
  commands.settingsGet.mockResolvedValue({ auto_resolve_conflicts: false });
  await gatedWrite(REPO, "Merging", () => Promise.resolve("Conflicts"));
  await settle();
  expect(commands.conflictAutoResolve).not.toHaveBeenCalled();
});

test("files with unsaved or saved edits from the conflict editor are not sent", async () => {
  await follow(status());
  setDraft(REPO, "a.ts", { base: "x", text: "y" });
  setSavedEdits(REPO, "b.json", "{}");
  afterStop(REPO);
  await settle();
  expect(commands.conflictAutoResolve).toHaveBeenCalledExactlyOnceWith(REPO, ["c.md"], expect.any(String));
});

test("a run after a stop is not started while another write holds the gate, and says nothing", async () => {
  let end!: () => void;
  const holding = gatedWrite(REPO, "Pulling", () => new Promise<void>((r) => (end = r)));
  resolveAutomatically(REPO, true);
  await settle();
  expect(commands.conflictAutoResolve).not.toHaveBeenCalled();
  end();
  await holding;
});

test("the banner counts the files resolved; Accept all asks first, naming them, and accepts them through the core", async () => {
  render(
    <>
      <AutoBanner repoId={REPO} status={status()} op="Merge" />
      <ConfirmDialog />
    </>,
  );
  await settle();
  expect(screen.getByText("2 of 3 files were resolved automatically. Look at them, then accept.")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Resolve automatically" })).toBeNull();
  const all = screen.getByRole("button", { name: "Accept all" });
  expect(all.getAttribute("title")).toBe("Marks the 2 files resolved automatically as resolved; asks first");
  fireEvent.click(all);
  await settle();
  expect(screen.getByText("Accept the 2 files resolved automatically?")).toBeTruthy();
  expect(screen.getByText("These will be accepted as they are on disk: a.ts and b.json.")).toBeTruthy();
  expect(commands.conflictAutoAccept).not.toHaveBeenCalled();
  passArming();
  fireEvent.click(screen.getAllByRole("button", { name: "Accept all" }).at(-1)!);
  await settle();
  expect(commands.conflictAutoAccept).toHaveBeenCalledExactlyOnceWith(REPO, ["a.ts", "b.json"], expect.any(String));
  // Never the plain mark-resolved command for a file resolved automatically.
  expect(commands.conflictMarkResolved).not.toHaveBeenCalled();
  // Read again after the write.
  expect(commands.conflictAutoResolved.mock.calls.length).toBeGreaterThanOrEqual(2);
});

test("Accept all leaves a file whose sides changed parts side by side, and says so", async () => {
  commands.conflictAutoResolved.mockResolvedValue([A, C]);
  render(
    <>
      <AutoBanner repoId={REPO} status={status()} op="Merge" />
      <ConfirmDialog />
    </>,
  );
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Accept all" }));
  await settle();
  expect(screen.getByText("Accept the file resolved automatically?")).toBeTruthy();
  expect(
    screen.getByText("This will be accepted as it is on disk: a.ts. Left to accept on its own, since both sides changed parts that sit side by side: c.md."),
  ).toBeTruthy();
  passArming();
  fireEvent.click(screen.getAllByRole("button", { name: "Accept all" }).at(-1)!);
  await settle();
  expect(commands.conflictAutoAccept).toHaveBeenCalledExactlyOnceWith(REPO, ["a.ts"], expect.any(String));
});

test("Accept all names at most five files and counts the rest", async () => {
  const many = ["f1", "f2", "f3", "f4", "f5", "f6", "f7"].map((p) => ({ ...B, path: p }));
  commands.conflictAutoResolved.mockResolvedValue(many);
  render(
    <>
      <AutoBanner repoId={REPO} status={status({ conflicted: many.map((f) => f.path) })} op="Merge" />
      <ConfirmDialog />
    </>,
  );
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Accept all" }));
  await settle();
  expect(screen.getByText("These will be accepted as they are on disk: f1, f2, f3, f4, f5, and 2 more.")).toBeTruthy();
});

test("after Accept all with a file left, the banner does not say none could be resolved", async () => {
  await follow(status());
  render(
    <>
      <AutoBanner repoId={REPO} status={status()} op="Merge" />
      <ConfirmDialog />
    </>,
  );
  await settle();
  await act(() => resolveAutomatically(REPO));
  commands.conflictAutoResolved.mockResolvedValue([]);
  fireEvent.click(screen.getByRole("button", { name: "Accept all" }));
  await settle();
  passArming();
  fireEvent.click(screen.getAllByRole("button", { name: "Accept all" }).at(-1)!);
  await settle();
  expect(screen.queryByText("None of the conflicted files could be resolved automatically.")).toBeNull();
});

test("an accept the core refuses is told, naming the file", async () => {
  const { Notices } = await import("../oplog/Notice");
  render(
    <>
      <Notices />
      <AutoPanel repoId={REPO} path="a.ts" op="Merge" />
    </>,
  );
  const { readAutoResolved } = await import("./autoResolve");
  await act(() => readAutoResolved(REPO));
  commands.conflictAutoAccept.mockResolvedValueOnce({ accepted: [], changed: ["a.ts"], not_conflicted: [], failed: [] });
  fireEvent.click(screen.getByRole("button", { name: "Accept" }));
  await settle();
  expect(screen.getByText("a.ts was not accepted. The file changed since it was resolved automatically. Open it and check it.")).toBeTruthy();
});

test("Accept all tells each group not accepted in its own words", async () => {
  const { Notices } = await import("../oplog/Notice");
  render(
    <>
      <Notices />
      <AutoBanner repoId={REPO} status={status()} op="Merge" />
      <ConfirmDialog />
    </>,
  );
  await settle();
  commands.conflictAutoAccept.mockResolvedValueOnce({
    accepted: ["a.ts"],
    changed: [],
    not_conflicted: ["b.json"],
    failed: [],
  });
  fireEvent.click(screen.getByRole("button", { name: "Accept all" }));
  await settle();
  passArming();
  fireEvent.click(screen.getAllByRole("button", { name: "Accept all" }).at(-1)!);
  await settle();
  expect(screen.getByText("Accepted a.ts. b.json was not accepted. The file is no longer in conflict.")).toBeTruthy();
});

test("an accept that failed for a file is told as a failure, not as a change", async () => {
  const { Notices } = await import("../oplog/Notice");
  render(
    <>
      <Notices />
      <AutoPanel repoId={REPO} path="a.ts" op="Merge" />
    </>,
  );
  const { readAutoResolved } = await import("./autoResolve");
  await act(() => readAutoResolved(REPO));
  commands.conflictAutoAccept.mockResolvedValueOnce({
    accepted: [],
    changed: [],
    not_conflicted: [],
    failed: [{ path: "a.ts", message: "Could not read the index." }],
  });
  fireEvent.click(screen.getByRole("button", { name: "Accept" }));
  await settle();
  expect(screen.getByText("a.ts could not be accepted.")).toBeTruthy();
  expect(screen.queryByText(/changed since it was resolved/)).toBeNull();
});

test("a run whose operation ended outside the app is forgotten: a later stop offers Resolve automatically again", async () => {
  const { ConflictBanner } = await import("./ConflictBanner");
  const { emit } = await import("../../test/bindings");
  commands.conflictAutoResolved.mockResolvedValue([]);
  commands.conflictAutoResolve.mockResolvedValue({
    files: [{ path: "a.ts", outcome: { Left: { reason: "TooLarge" } } }],
    resolved: 0,
  });
  commands.status.mockResolvedValue(status());
  render(<ConflictBanner repoId={REPO} />);
  for (let i = 0; i < 3; i++) await settle();
  await act(() => resolveAutomatically(REPO));
  await settle();
  expect(screen.getByText("None of the conflicted files could be resolved automatically.")).toBeTruthy();
  // Ended in a terminal: the status shows no operation.
  commands.status.mockResolvedValue(status({ in_progress: null, conflicted: [] }));
  await emit("repoChanged", { id: REPO, scopes: ["Index"] });
  for (let i = 0; i < 3; i++) await settle();
  expect(screen.queryByRole("region", { name: "Automatic resolution" })).toBeNull();
  // A new operation stops at the same stop number.
  commands.status.mockResolvedValue(status());
  await emit("repoChanged", { id: REPO, scopes: ["Index"] });
  for (let i = 0; i < 3; i++) await settle();
  expect(screen.getByRole("button", { name: "Resolve automatically" })).toBeTruthy();
  expect(screen.queryByText("None of the conflicted files could be resolved automatically.")).toBeNull();
  expect(screen.queryByText(/files? (was|were) left/)).toBeNull();
});

test("a run is forgotten when a different operation starts", async () => {
  const { ConflictBanner } = await import("./ConflictBanner");
  const { emit } = await import("../../test/bindings");
  commands.conflictAutoResolved.mockResolvedValue([]);
  commands.conflictAutoResolve.mockResolvedValue({ files: [], resolved: 0 });
  commands.status.mockResolvedValue(status());
  render(<ConflictBanner repoId={REPO} />);
  for (let i = 0; i < 3; i++) await settle();
  await act(() => resolveAutomatically(REPO));
  await settle();
  expect(screen.getByText("None of the conflicted files could be resolved automatically.")).toBeTruthy();
  commands.status.mockResolvedValue(status({ in_progress: "Rebase" }));
  await emit("repoChanged", { id: REPO, scopes: ["Index"] });
  for (let i = 0; i < 3; i++) await settle();
  expect(screen.getByRole("button", { name: "Resolve automatically" })).toBeTruthy();
  expect(screen.queryByText("None of the conflicted files could be resolved automatically.")).toBeNull();
});

test("a failed load of the conflict tools is told once in the app's words, and the next need loads again", async () => {
  const { Notices } = await import("../oplog/Notice");
  const { LazyAutoBanner, setAutoImportForTests } = await import("./autoState");
  const { Suspense } = await import("react");
  const real = () => import("./autoResolve");
  let first = true;
  setAutoImportForTests(() => {
    if (first) {
      first = false;
      return Promise.reject(new TypeError("Failed to fetch dynamically imported module"));
    }
    return real();
  });
  try {
    const banner = () => (
      <Suspense fallback={null}>
        <LazyAutoBanner repoId={REPO} status={status()} op="Merge" />
      </Suspense>
    );
    render(<Notices />);
    const { unmount } = render(banner());
    for (let i = 0; i < 3; i++) await settle();
    expect(screen.getAllByText("The conflict tools could not be loaded.")).toHaveLength(1);
    expect(screen.queryByRole("region", { name: "Automatic resolution" })).toBeNull();
    unmount();
    render(banner());
    for (let i = 0; i < 3; i++) await settle();
    expect(screen.getByRole("region", { name: "Automatic resolution" })).toBeTruthy();
    expect(screen.getAllByText("The conflict tools could not be loaded.")).toHaveLength(1);
  } finally {
    setAutoImportForTests(real);
  }
});

test("when the banner has nothing left to act on it goes, and focus lands on the next control of the stop", async () => {
  render(
    <>
      <div data-conflict-banner="">
        <button type="button" data-stop-next="" disabled>
          Continue
        </button>
        <button type="button">Abort</button>
      </div>
      <button type="button" data-conflict-row="">
        c.md
      </button>
      <AutoBanner repoId={REPO} status={status()} op="Merge" />
      <ConfirmDialog />
    </>,
  );
  await settle();
  await act(() => resolveAutomatically(REPO));
  commands.conflictAutoResolved.mockResolvedValue([]);
  fireEvent.click(screen.getByRole("button", { name: "Accept all" }));
  await settle();
  passArming();
  fireEvent.click(screen.getAllByRole("button", { name: "Accept all" }).at(-1)!);
  for (let i = 0; i < 3; i++) await settle();
  // Nothing left: no empty band.
  expect(screen.queryByRole("region", { name: "Automatic resolution" })).toBeNull();
  // Continue is disabled (files are left), so the first conflicted row, never Abort.
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "c.md" }));
});

test("a file left by the library is told plainly; the attributes and Git version reasons have their own words", async () => {
  commands.conflictAutoResolve.mockResolvedValue({
    files: [
      { path: "a.ts", outcome: { Left: { reason: "NotClean" } } },
      { path: "b.json", outcome: { Left: { reason: "AttributesConflicted" } } },
      { path: "c.md", outcome: { Left: { reason: "GitTooOld" } } },
    ],
    resolved: 0,
  });
  commands.conflictAutoResolved.mockResolvedValue([]);
  render(<AutoBanner repoId={REPO} status={status()} op="Merge" />);
  await settle();
  await act(() => resolveAutomatically(REPO));
  await settle();
  expect(screen.getByText("a.ts: This file could not be resolved automatically.")).toBeTruthy();
  expect(screen.getByText("b.json: Git’s attributes file is in conflict. Resolve it first.")).toBeTruthy();
  expect(screen.getByText("c.md: Automatic resolution needs Git 2.43 or newer.")).toBeTruthy();
});

test("the list is read again on each change the watcher reports, and goes with the banner", async () => {
  const { emit } = await import("../../test/bindings");
  const { unmount } = render(<AutoBanner repoId={REPO} status={status()} op="Merge" />);
  await settle();
  const before = commands.conflictAutoResolved.mock.calls.length;
  commands.conflictAutoResolved.mockResolvedValue([B]);
  await emit("repoChanged", { id: REPO, scopes: ["Worktree"] });
  await settle();
  expect(commands.conflictAutoResolved.mock.calls.length).toBe(before + 1);
  expect(autoResolvedNow(REPO).map((f) => f.path)).toEqual(["b.json"]);
  // The operation ended: the banner goes, and the list with it.
  unmount();
  expect(autoResolvedNow(REPO)).toEqual([]);
});

test("while a file is accepted it is not counted; after its accept is undone the banner and its panel show it again with both buttons", async () => {
  const { emit } = await import("../../test/bindings");
  // a.ts accepted: no longer conflicted, and the core lists it no more.
  const accepted = status({ conflicted: ["b.json", "c.md"] });
  commands.conflictAutoResolved.mockResolvedValue([B]);
  const view = (s: Status) => (
    <>
      <AutoBanner repoId={REPO} status={s} op="Merge" />
      <AutoPanel repoId={REPO} path="a.ts" op="Merge" />
    </>
  );
  const { rerender } = render(view(accepted));
  await settle();
  expect(screen.getByText("1 of 2 files was resolved automatically. Look at it, then accept.")).toBeTruthy();
  expect(screen.queryByRole("note", { name: "Resolved automatically" })).toBeNull();
  // The undo of the accept: a.ts conflicted again, listed again by the core, and the undo
  // reports the repository changed.
  commands.conflictAutoResolved.mockResolvedValue([A, B]);
  await emit("repoChanged", { id: REPO, scopes: ["Worktree", "Index", "Refs"] });
  await settle();
  // The undo's report alone reads the list again.
  expect(autoResolvedNow(REPO).map((f) => f.path)).toEqual(["a.ts", "b.json"]);
  rerender(view(status()));
  await settle();
  expect(screen.getByText("2 of 3 files were resolved automatically. Look at them, then accept.")).toBeTruthy();
  const note = screen.getByRole("note", { name: "Resolved automatically" });
  expect(note.textContent).toContain("Resolved automatically, not accepted yet.");
  expect(screen.getByRole("button", { name: "Accept" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Put the conflict back" })).toBeTruthy();
});

test("an older read that answers last does not replace a newer one", async () => {
  const { readAutoResolved } = await import("./autoResolve");
  let first!: (v: unknown) => void;
  commands.conflictAutoResolved.mockReturnValueOnce(new Promise((r) => (first = r)));
  commands.conflictAutoResolved.mockResolvedValueOnce([B]);
  const older = readAutoResolved(REPO);
  await act(() => readAutoResolved(REPO));
  await act(async () => {
    first([A, B]);
    await older;
  });
  expect(autoResolvedNow(REPO).map((f) => f.path)).toEqual(["b.json"]);
});

test("a failed read is told, clears the list, and the banner offers to read again", async () => {
  const { Notices } = await import("../oplog/Notice");
  commands.conflictAutoResolved.mockRejectedValueOnce({ kind: "Io", message: "Could not read the record.", detail: null });
  render(
    <>
      <Notices />
      <AutoBanner repoId={REPO} status={status()} op="Merge" />
    </>,
  );
  await settle();
  expect(screen.getByText("Could not read the record.")).toBeTruthy();
  expect(screen.getByText("The list of files resolved automatically could not be read.")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Accept all" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Read again" }));
  await settle();
  expect(screen.getByText("2 of 3 files were resolved automatically. Look at them, then accept.")).toBeTruthy();
});

test("a failed settings read at a stop is told", async () => {
  const { Notices } = await import("../oplog/Notice");
  render(<Notices />);
  commands.settingsGet.mockRejectedValueOnce({ kind: "Io", message: "Could not read the settings.", detail: null });
  afterStop(REPO);
  await settle();
  expect(screen.getByText("Could not read the settings.")).toBeTruthy();
  expect(commands.conflictAutoResolve).not.toHaveBeenCalled();
});

test("the files a run left are listed with why, and files that failed are told once", async () => {
  const { Notices } = await import("../oplog/Notice");
  commands.conflictAutoResolve.mockResolvedValue({
    files: [
      { path: "a.ts", outcome: { Resolved: { kept: [], check: [] } } },
      { path: "b.json", outcome: { Left: { reason: "Converted" } } },
      { path: "c.md", outcome: { Failed: { message: "Could not keep the content." } } },
    ],
    resolved: 1,
  });
  commands.conflictAutoResolved.mockResolvedValue([A]);
  render(
    <>
      <Notices />
      <AutoBanner repoId={REPO} status={status()} op="Merge" />
    </>,
  );
  await settle();
  await act(() => resolveAutomatically(REPO));
  await settle();
  expect(screen.getByText("Automatic resolution failed for c.md; it is left as Git wrote it.")).toBeTruthy();
  expect(screen.getByText("Why 2 files were left")).toBeTruthy();
  expect(screen.getByText("b.json: Git converts this file when it writes it (line endings, encoding or a filter).")).toBeTruthy();
  expect(screen.getByText("c.md: Something failed; it is left as Git wrote it.")).toBeTruthy();
});

test("a cancelled run is told as cancelled with the count resolved before it, never as failed; its files say why", async () => {
  const { Notices } = await import("../oplog/Notice");
  commands.conflictAutoResolve.mockResolvedValue({
    files: [
      { path: "a.ts", outcome: { Resolved: { kept: [], check: [] } } },
      { path: "b.json", outcome: { NotTried: { why: "Cancelled" } } },
      { path: "c.md", outcome: { NotTried: { why: "Cancelled" } } },
    ],
    resolved: 1,
  });
  commands.conflictAutoResolved.mockResolvedValue([A]);
  render(
    <>
      <Notices />
      <AutoBanner repoId={REPO} status={status()} op="Merge" />
    </>,
  );
  await settle();
  await act(() => resolveAutomatically(REPO));
  await settle();
  expect(screen.getByText("Automatic resolution was cancelled. 1 of 3 files was resolved automatically.")).toBeTruthy();
  expect(screen.queryByText(/failed for/)).toBeNull();
  expect(screen.getByText("Why 2 files were left")).toBeTruthy();
  expect(screen.getByText("b.json: Cancelled before this file was resolved.")).toBeTruthy();
  expect(screen.getByText("c.md: Cancelled before this file was resolved.")).toBeTruthy();
});

test("after a cancelled run with a file still listed as resolved, the banner offers Resolve automatically, and pressing it runs again", async () => {
  commands.conflictAutoResolve.mockResolvedValue({
    files: [
      { path: "a.ts", outcome: { Resolved: { kept: [], check: [] } } },
      { path: "b.json", outcome: { NotTried: { why: "Cancelled" } } },
      { path: "c.md", outcome: { NotTried: { why: "Cancelled" } } },
    ],
    resolved: 1,
  });
  commands.conflictAutoResolved.mockResolvedValue([A]);
  render(<AutoBanner repoId={REPO} status={status()} op="Merge" />);
  await settle();
  await act(() => resolveAutomatically(REPO));
  await settle();
  expect(screen.getByText("1 of 3 files was resolved automatically. Look at it, then accept.")).toBeTruthy();
  const again = screen.getByRole("button", { name: "Resolve automatically" });
  commands.conflictAutoResolve.mockResolvedValue({
    files: [
      { path: "a.ts", outcome: { NotTried: { why: "AlreadyResolved" } } },
      { path: "b.json", outcome: { Resolved: { kept: [], check: [] } } },
      { path: "c.md", outcome: { Resolved: { kept: [], check: [] } } },
    ],
    resolved: 2,
  });
  fireEvent.click(again);
  await settle();
  expect(commands.conflictAutoResolve).toHaveBeenCalledTimes(2);
  // That run finished: the button is not offered again.
  expect(screen.queryByRole("button", { name: "Resolve automatically" })).toBeNull();
});

test("a run cancelled before any file was resolved says so alone, does not say none could be, and offers the run again", async () => {
  const { Notices } = await import("../oplog/Notice");
  commands.conflictAutoResolve.mockResolvedValue({
    files: [
      { path: "a.ts", outcome: { Failed: { message: "Could not keep the content." } } },
      { path: "b.json", outcome: { NotTried: { why: "Cancelled" } } },
    ],
    resolved: 0,
  });
  commands.conflictAutoResolved.mockResolvedValue([]);
  render(
    <>
      <Notices />
      <AutoBanner repoId={REPO} status={status()} op="Merge" />
    </>,
  );
  await settle();
  await act(() => resolveAutomatically(REPO));
  await settle();
  expect(screen.getByText("Automatic resolution was cancelled.")).toBeTruthy();
  expect(screen.queryByText(/failed for/)).toBeNull();
  // The failure before the cancel makes it an error notice whose details name the file.
  const notice = notifications().find((x) => x.message === "Automatic resolution was cancelled.");
  expect(notice?.kind).toBe("error");
  expect(notice?.detail).toBe("a.ts: Could not keep the content.");
  expect(screen.getByText("a.ts: Could not keep the content.")).toBeTruthy();
  expect(screen.queryByText("None of the conflicted files could be resolved automatically.")).toBeNull();
  expect(screen.getByRole("button", { name: "Resolve automatically" })).toBeTruthy();
});

test("after Accept in the panel the panel goes and focus lands on the banner's button, not the page", async () => {
  render(
    <>
      <AutoBanner repoId={REPO} status={status()} op="Merge" />
      <AutoPanel repoId={REPO} path="a.ts" op="Merge" />
    </>,
  );
  await settle();
  const accept = screen.getByRole("button", { name: "Accept" });
  accept.focus();
  commands.conflictAutoResolved.mockResolvedValue([B]);
  fireEvent.click(accept);
  await settle();
  await settle();
  expect(screen.queryByRole("note", { name: "Resolved automatically" })).toBeNull();
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Accept all" }));
});

test("a busy title shows the running label on one line", async () => {
  commands.conflictAutoResolved.mockResolvedValue([]);
  render(<AutoBanner repoId={REPO} status={status()} op="Merge" />);
  await settle();
  let end!: () => void;
  const holding = gatedWrite(REPO, "Merging a\nb", () => new Promise<void>((r) => (end = r)));
  await settle();
  const title = screen.getByRole("button", { name: "Resolve automatically" }).getAttribute("title")!;
  expect(title).not.toContain("\n");
  expect(title.startsWith("Wait for “Merging a")).toBe(true);
  end();
  await holding;
});

test("a file with parts to check says so in its panel, with its own mark", async () => {
  commands.conflictAutoResolved.mockResolvedValue([C]);
  render(<AutoPanel repoId={REPO} path="c.md" op="Merge" />);
  const { readAutoResolved } = await import("./autoResolve");
  await act(() => readAutoResolved(REPO));
  const note = screen.getByRole("note", { name: "Resolved automatically" });
  expect(note.textContent).toContain("Check: Both sides changed parts of Counter that sit side by side. Check that they still fit together.");
});

test("with nothing resolved and no run at this stop, the banner offers Resolve automatically; after a run it says none could be", async () => {
  commands.conflictAutoResolved.mockResolvedValue([]);
  commands.conflictAutoResolve.mockResolvedValue({ files: [], resolved: 0 });
  render(<AutoBanner repoId={REPO} status={status()} op="Rebase" />);
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Resolve automatically" }));
  await settle();
  expect(commands.conflictAutoResolve).toHaveBeenCalledExactlyOnceWith(REPO, null, expect.any(String));
  expect(screen.getByText("None of the conflicted files could be resolved automatically.")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Resolve automatically" })).toBeNull();
});

test("a button whose write cannot run now is disabled and says why, like the banner's", async () => {
  commands.conflictAutoResolved.mockResolvedValue([]);
  render(<AutoBanner repoId={REPO} status={status()} op="Merge" />);
  await settle();
  let end!: () => void;
  const holding = gatedWrite(REPO, "Pulling", () => new Promise<void>((r) => (end = r)));
  await settle();
  const button = screen.getByRole("button", { name: "Resolve automatically" });
  expect((button as HTMLButtonElement).disabled).toBe(true);
  expect(button.getAttribute("title")).toBe("Wait for “Pulling” to finish");
  fireEvent.click(button);
  await settle();
  expect(commands.conflictAutoResolve).not.toHaveBeenCalled();
  end();
  await holding;
});

test("the kept line names what was kept from which side, in the operation's words", () => {
  expect(keptLine(A.kept, conflictLabels("Merge"))).toBe("Kept both: function “a” (current branch), function “b” (incoming change).");
  expect(keptLine(A.kept, conflictLabels("Rebase"))).toBe("Kept both: function “a” (branch being rebased onto), function “b” (your commit).");
  // A name cannot add lines: it is shown through oneLine.
  const named = keptLine([{ kind: "Key", name: "x\ny", side: "Both", removed: false, renamed_from: null }], conflictLabels("Merge"));
  expect(named).not.toContain("\n");
  expect(named.startsWith("Kept both: key “x")).toBe(true);
  expect(keptLine([{ kind: "Method", name: "m", side: "Theirs", removed: true, renamed_from: null }], conflictLabels("Merge"))).toBe("Kept: removed method “m” (incoming change).");
  expect(keptLine([], conflictLabels("Merge"))).toBe("Kept the changes of both sides.");
});

test("the file's panel says what was kept; Accept accepts it through the core", async () => {
  render(<AutoPanel repoId={REPO} path="a.ts" op="Merge" />);
  expect(screen.queryByRole("note")).toBeNull();
  await act(async () => {
    const { readAutoResolved } = await import("./autoResolve");
    await readAutoResolved(REPO);
  });
  const note = screen.getByRole("note", { name: "Resolved automatically" });
  expect(note.textContent).toContain("Resolved automatically, not accepted yet.");
  expect(note.textContent).toContain("Kept both: function “a” (current branch), function “b” (incoming change).");
  fireEvent.click(screen.getByRole("button", { name: "Accept" }));
  await settle();
  expect(commands.conflictAutoAccept).toHaveBeenCalledExactlyOnceWith(REPO, ["a.ts"], expect.any(String));
  expect(commands.conflictMarkResolved).not.toHaveBeenCalled();
});

test("Put the conflict back asks first when the file changed since, then puts it back anyway", async () => {
  render(
    <>
      <AutoPanel repoId={REPO} path="a.ts" op="Merge" />
      <ConfirmDialog />
    </>,
  );
  const { readAutoResolved } = await import("./autoResolve");
  await act(() => readAutoResolved(REPO));
  commands.conflictAutoPutBack.mockResolvedValueOnce("Changed");
  fireEvent.click(screen.getByRole("button", { name: "Put the conflict back" }));
  await settle();
  expect(commands.conflictAutoPutBack).toHaveBeenCalledExactlyOnceWith(REPO, "a.ts", false, expect.any(String));
  expect(screen.getByText("a.ts changed since it was resolved automatically. Put the conflict back anyway?")).toBeTruthy();
  expect(
    screen.getByText(
      "a.ts gets back what it held before it was resolved automatically, with its conflict markers. Your changes to it since then will be lost.",
    ),
  ).toBeTruthy();
  passArming();
  fireEvent.click(screen.getAllByRole("button", { name: "Put the conflict back" }).at(-1)!);
  await settle();
  expect(commands.conflictAutoPutBack).toHaveBeenLastCalledWith(REPO, "a.ts", true, expect.any(String));
});

test("Put the conflict back over unsaved edits asks first; Cancel sends nothing and keeps the draft", async () => {
  render(
    <>
      <AutoPanel repoId={REPO} path="a.ts" op="Merge" />
      <ConfirmDialog />
    </>,
  );
  const { readAutoResolved } = await import("./autoResolve");
  await act(() => readAutoResolved(REPO));
  setDraft(REPO, "a.ts", { base: "x", text: "y" });
  fireEvent.click(screen.getByRole("button", { name: "Put the conflict back" }));
  await settle();
  expect(screen.getByText("Put the conflict back in a.ts?")).toBeTruthy();
  passArming();
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await settle();
  expect(commands.conflictAutoPutBack).not.toHaveBeenCalled();
  const { getDraft } = await import("./drafts");
  expect(getDraft(REPO, "a.ts")).toEqual({ base: "x", text: "y" });
});

test("Accept over unsaved edits asks first, and drops them only when the person agrees", async () => {
  render(
    <>
      <AutoPanel repoId={REPO} path="a.ts" op="Merge" />
      <ConfirmDialog />
    </>,
  );
  const { readAutoResolved } = await import("./autoResolve");
  await act(() => readAutoResolved(REPO));
  setDraft(REPO, "a.ts", { base: "x", text: "y" });
  fireEvent.click(screen.getByRole("button", { name: "Accept" }));
  await settle();
  expect(screen.getByText("Accept a.ts as it is on disk?")).toBeTruthy();
  expect(commands.conflictAutoAccept).not.toHaveBeenCalled();
  passArming();
  fireEvent.click(screen.getAllByRole("button", { name: "Accept" }).at(-1)!);
  await settle();
  expect(commands.conflictAutoAccept).toHaveBeenCalledExactlyOnceWith(REPO, ["a.ts"], expect.any(String));
  const { getDraft } = await import("./drafts");
  expect(getDraft(REPO, "a.ts")).toBeUndefined();
});

test("the conflict banner shows the line under it while an operation is stopped with conflicts, and not for a stash's", async () => {
  const { ConflictBanner } = await import("./ConflictBanner");
  commands.status.mockResolvedValue(status());
  const { unmount } = render(<ConflictBanner repoId={REPO} />);
  await settle();
  await settle();
  const line = screen.getByRole("region", { name: "Automatic resolution" });
  expect(line.textContent).toContain("2 of 3 files were resolved automatically. Look at them, then accept.");
  // The banner's own sentence stays true: the files are still conflicted until accepted.
  expect(screen.getByRole("region", { name: "Operation in progress" }).textContent).toContain("3 conflicted files left: resolve each one in the working changes, then continue.");
  unmount();

  commands.status.mockResolvedValue(status({ in_progress: null }));
  render(<ConflictBanner repoId={REPO + 1} />);
  await settle();
  expect(screen.queryByRole("region", { name: "Automatic resolution" })).toBeNull();
});

test("after a stash's conflicts the core's refusal is not shown; any other failure is", async () => {
  const { Notices } = await import("../oplog/Notice");
  render(<Notices />);
  commands.conflictAutoResolve.mockRejectedValueOnce({
    kind: "GitFailed",
    message: "Conflicts are resolved automatically only while a merge, rebase, cherry-pick or revert is stopped.",
    detail: null,
  });
  resolveAutomatically(REPO, true);
  await settle();
  expect(screen.queryByText(/only while a merge/)).toBeNull();
  commands.conflictAutoResolve.mockRejectedValueOnce({ kind: "Io", message: "Could not write a.ts.", detail: null });
  resolveAutomatically(REPO, true);
  await settle();
  expect(screen.getByText("Could not write a.ts.")).toBeTruthy();
});

test("a button whose own write runs stays focusable and busy, and a second press sends nothing", async () => {
  commands.conflictAutoResolved.mockResolvedValue([]);
  let end!: (v: unknown) => void;
  commands.conflictAutoResolve.mockReturnValueOnce(new Promise((r) => (end = r)));
  render(<AutoBanner repoId={REPO} status={status()} op="Merge" />);
  await settle();
  const button = screen.getByRole("button", { name: "Resolve automatically" }) as HTMLButtonElement;
  button.focus();
  fireEvent.click(button);
  await settle();
  expect(button.disabled).toBe(false);
  expect(button.getAttribute("aria-busy")).toBe("true");
  expect(button.getAttribute("aria-disabled")).toBe("true");
  expect(document.activeElement).toBe(button);
  fireEvent.click(button);
  await settle();
  expect(commands.conflictAutoResolve).toHaveBeenCalledTimes(1);
  await act(async () => end({ files: [], resolved: 0 }));
});
