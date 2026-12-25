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
};
const B: AutoResolved_Serialize = { path: "b.json", kept: [{ kind: "Key", name: "x", side: "Both", removed: false, renamed_from: null }] };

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

test("the banner counts the files resolved, and Accept all marks only those resolved", async () => {
  render(<AutoBanner repoId={REPO} status={status()} op="Merge" />);
  await settle();
  expect(screen.getByText("2 of 3 files were resolved automatically. Look at them, then accept.")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Resolve automatically" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Accept all" }));
  await settle();
  expect(commands.conflictMarkResolved.mock.calls.map((c) => c[1])).toEqual(["a.ts", "b.json"]);
  // Read again after the write.
  expect(commands.conflictAutoResolved.mock.calls.length).toBeGreaterThanOrEqual(2);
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
  expect(keptLine(A.kept, conflictLabels("Merge"))).toBe("Kept both: function `a` (current branch), function `b` (incoming change).");
  expect(keptLine(A.kept, conflictLabels("Rebase"))).toBe("Kept both: function `a` (branch being rebased onto), function `b` (your commit).");
  // A name cannot add lines: it is shown through oneLine.
  const named = keptLine([{ kind: "Key", name: "x\ny", side: "Both", removed: false, renamed_from: null }], conflictLabels("Merge"));
  expect(named).not.toContain("\n");
  expect(named.startsWith("Kept both: key `x")).toBe(true);
  expect(keptLine([{ kind: "Method", name: "m", side: "Theirs", removed: true, renamed_from: null }], conflictLabels("Merge"))).toBe("Kept: removed method `m` (incoming change).");
  expect(keptLine([], conflictLabels("Merge"))).toBe("Kept the changes of both sides.");
});

test("the file's panel says what was kept; Accept marks it resolved", async () => {
  render(<AutoPanel repoId={REPO} path="a.ts" op="Merge" />);
  expect(screen.queryByRole("note")).toBeNull();
  await act(async () => {
    const { readAutoResolved } = await import("./autoResolve");
    await readAutoResolved(REPO);
  });
  const note = screen.getByRole("note", { name: "Resolved automatically" });
  expect(note.textContent).toContain("Resolved automatically, not accepted yet.");
  expect(note.textContent).toContain("Kept both: function `a` (current branch), function `b` (incoming change).");
  fireEvent.click(screen.getByRole("button", { name: "Accept" }));
  await settle();
  expect(commands.conflictMarkResolved).toHaveBeenCalledExactlyOnceWith(REPO, "a.ts", expect.any(String));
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
  expect(commands.conflictMarkResolved).not.toHaveBeenCalled();
  passArming();
  fireEvent.click(screen.getAllByRole("button", { name: "Accept" }).at(-1)!);
  await settle();
  expect(commands.conflictMarkResolved).toHaveBeenCalledExactlyOnceWith(REPO, "a.ts", expect.any(String));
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
