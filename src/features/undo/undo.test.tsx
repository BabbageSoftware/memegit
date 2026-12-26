/**
 * Cmd+Z, the undo dialog, the palette's Undo action, the confirmations that say whether
 * their write can be undone, and the commit message that comes back to the commit box.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { useEffect, useRef, type ReactNode } from "react";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);

import type { RepoId, Status } from "../../ipc/bindings";
import { commands, resetBindings } from "../../test/bindings";
import { passArming } from "../../test/clock";
import { useProvideApp, useProvideWorkspace, type AppContext, type WorkspaceContext } from "../actions/context";
import { undoAction } from "../actions/undoAction";
import { ChangesPanel } from "../changes/ChangesPanel";
import { CommitBox, forgetCommitDraft } from "../changes/CommitBox";
import { resetConfirmsForTests } from "../confirm/confirm";
import { ConfirmDialog } from "../confirm/ConfirmDialog";
import { abort, attachFinish } from "../conflicts/finish";
import { Modal } from "../layout/Modal";
import { runningWrite, runWrite, writeInFlight } from "../layout/writeGate";
import { resetViews } from "../layout/viewState";
import { clearNotices, Notices } from "../oplog/Notice";
import { Palette } from "../palette/Palette";
import { closePalette, openPalette } from "../palette/store";
import { deleteBranch, reset, stashDrop, type Workbench } from "../refs/actions";
import { resetStepsForTests, useSteps, type StepList } from "../steps/store";
import { installUndoShortcut, isUndoShortcut } from "./shortcut";
import { UndoDialog } from "./UndoDialog";
import { loadDialogs } from "../layout/lazyDialog";
import { setOsForTests } from "../../platform";

const oid = (c: string) => c.repeat(40);

const PLAN = {
  step: 7,
  title: "Undo: Discard 3 files",
  lines: [
    { text: "Puts back the content of 8 files:", paths: ["a", "b", "c", "d", "e", "f", "g", "h"] },
    { text: "Puts the staging area back as it was.", paths: [] },
  ],
  commands: ["memegit writes the saved content of 8 files back", "memegit puts the saved staging area in place"],
  refusal: null,
};

const settle = async () => {
  for (let i = 0; i < 4; i++) await act(async () => new Promise((r) => setTimeout(r, 0)));
};

/** A promise settled by the test, to hold an answer back. */
function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => ((resolve = res), (reject = rej)));
  return { promise, resolve, reject };
}

/** What the app mounts for undo: the shortcut on the window and the dialog. */
function Harness({ activeId, children }: { activeId: RepoId | null; children?: ReactNode }) {
  const active = useRef(activeId);
  active.current = activeId;
  useEffect(() => installUndoShortcut(() => active.current), []);
  return (
    <>
      <Notices />
      {children}
      <UndoDialog activeId={activeId} />
      <ConfirmDialog />
    </>
  );
}

const cmdZ = (el: Element = document.body, extra: Record<string, unknown> = {}) => fireEvent.keyDown(el, { key: "z", metaKey: true, ...extra });

// The palette and the conflict editor are each their own chunk (`lazyDialog`), loaded in the
// app after the first frame: in before any test, so a first open shows them at once.
beforeAll(() => loadDialogs());

beforeEach(() => {
  resetBindings();
  resetStepsForTests();
  resetConfirmsForTests();
  clearNotices();
  forgetCommitDraft(1);
  commands.undoPlan.mockResolvedValue(PLAN);
  commands.undoRun.mockResolvedValue({ title: "Discard 3 files", commit_message: null });
});

afterEach(async () => {
  closePalette();
  cleanup();
  await settle();
  resetViews();
  vi.useRealTimers();
});

test("isUndoShortcut is Cmd+Z alone", () => {
  expect(isUndoShortcut({ key: "z", metaKey: true })).toBe(true);
  expect(isUndoShortcut({ key: "Z", metaKey: true })).toBe(true);
  expect(isUndoShortcut({ key: "z", metaKey: true, shiftKey: true })).toBe(false);
  expect(isUndoShortcut({ key: "z", metaKey: true, ctrlKey: true })).toBe(false);
  expect(isUndoShortcut({ key: "z", metaKey: true, altKey: true })).toBe(false);
  expect(isUndoShortcut({ key: "z" })).toBe(false);
  expect(isUndoShortcut({ key: "y", metaKey: true })).toBe(false);
});

test("finishing a partly undone step runs as Finishing undo of it, an undo as Undoing it (B177)", async () => {
  for (const [title, label] of [
    ["Finish undo: Discard 3 files", "Finishing undo of Discard 3 files"],
    ["Undo: Discard 3 files", "Undoing Discard 3 files"],
  ] as const) {
    const run = deferred<{ title: string; commit_message: null }>();
    commands.undoRun.mockReturnValueOnce(run.promise);
    commands.undoPlan.mockResolvedValue({ ...PLAN, title });
    const { unmount } = render(<Harness activeId={1} />);
    cmdZ();
    await settle();
    fireEvent.keyDown(document.activeElement!, { key: "Enter" });
    await settle();
    expect(runningWrite(1)?.label).toBe(label);
    run.resolve({ title: "Discard 3 files", commit_message: null });
    await settle();
    unmount();
  }
});

test("Cmd+Z opens the dialog for the active repository with focus on Undo; Enter undoes", async () => {
  render(<Harness activeId={1} />);
  expect(cmdZ()).toBe(false);
  await settle();
  expect(commands.undoPlan).toHaveBeenCalledWith(1);
  const dialog = screen.getByRole("dialog", { name: "Undo: Discard 3 files" });
  expect(document.activeElement).toBe(within(dialog).getByRole("button", { name: "Undo" }));
  expect(within(dialog).getByRole("button", { name: "Cancel" })).toBeTruthy();
  expect(dialog.textContent).toContain("Puts back the content of 8 files:");
  expect(dialog.textContent).toContain("a, b, c, d, e and 3 more");
  expect(dialog.textContent).toContain("Puts the staging area back as it was.");
  const list = within(dialog).getByRole("list", { name: "Commands" });
  const items = within(list).getAllByRole("listitem");
  expect(items.map((i) => i.textContent)).toEqual(PLAN.commands);
  expect(items.every((i) => i.className.includes("font-mono"))).toBe(true);
  expect(list.classList).toContain("select-text");
  expect(commands.undoRun).not.toHaveBeenCalled();

  fireEvent.keyDown(document.activeElement!, { key: "Enter" });
  await settle();
  expect(commands.undoRun).toHaveBeenCalledTimes(1);
  expect(commands.undoRun).toHaveBeenCalledWith(1, 7, expect.any(String));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByText("Undone: Discard 3 files")).toBeTruthy();
});

test("enter_runs_the_undo_once", async () => {
  const run = deferred<unknown>();
  commands.undoRun.mockReturnValue(run.promise);
  render(<Harness activeId={1} />);
  cmdZ();
  await settle();
  const dialog = screen.getByRole("dialog");
  const undo = within(dialog).getByRole("button", { name: "Undo" });
  // Enter is taken by the dialog, so the focused button's own click cannot run it again.
  expect(fireEvent.keyDown(undo, { key: "Enter" })).toBe(false);
  await settle();
  fireEvent.click(undo);
  fireEvent.keyDown(undo, { key: "Enter" });
  await settle();
  expect(commands.undoRun).toHaveBeenCalledTimes(1);
  await act(async () => run.resolve({ title: "Discard 3 files", commit_message: null }));
  await settle();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(commands.undoRun).toHaveBeenCalledTimes(1);
});

test("Enter on Cancel cancels; a repeated or composing Enter runs nothing", async () => {
  render(<Harness activeId={1} />);
  cmdZ();
  await settle();
  const dialog = screen.getByRole("dialog");
  const undo = within(dialog).getByRole("button", { name: "Undo" });
  fireEvent.keyDown(undo, { key: "Enter", repeat: true });
  fireEvent.keyDown(undo, { key: "Enter", keyCode: 229 });
  await settle();
  expect(commands.undoRun).not.toHaveBeenCalled();
  const cancel = within(dialog).getByRole("button", { name: "Cancel" });
  cancel.focus();
  fireEvent.keyDown(cancel, { key: "Enter" });
  await settle();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(commands.undoRun).not.toHaveBeenCalled();
});

test("a failed undo is shown as the core's error and the dialog closes", async () => {
  commands.undoRun.mockRejectedValue({
    kind: "Git",
    message: "The undo stopped half-way: memegit puts the saved staging area in place failed. Press ⌘Z to finish it.",
    detail: "index.lock exists",
  });
  render(<Harness activeId={1} />);
  cmdZ();
  await settle();
  fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Undo" }));
  await settle();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain("The undo stopped half-way: memegit puts the saved staging area in place failed. Press ⌘Z to finish it.");
  expect(screen.queryByText(/^Undone:/)).toBeNull();
});

test("a refusal shows its reason and only Close", async () => {
  const refusal = "main has moved since this step (it was a1b2c3d, it is now d4e5f6a).";
  commands.undoPlan.mockResolvedValue({ ...PLAN, refusal });
  render(<Harness activeId={1} />);
  cmdZ();
  await settle();
  const dialog = screen.getByRole("dialog", { name: "Undo: Discard 3 files" });
  expect(dialog.textContent).toContain(refusal);
  expect(within(dialog).queryByRole("button", { name: "Undo" })).toBeNull();
  expect(within(dialog).queryByRole("button", { name: "Cancel" })).toBeNull();
  const close = within(dialog).getByRole("button", { name: "Close" });
  expect(document.activeElement).toBe(close);
  fireEvent.keyDown(close, { key: "Enter" });
  await settle();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(commands.undoRun).not.toHaveBeenCalled();
});

/** The core's refusal of a stuck finish whose files cannot be looked at (engine.rs STUCK_FILES). */
const STUCK_FILES = "memegit could not look at the files where the undo stopped, so it cannot finish it yet. Press ⌘Z again once they can be read, or drop the step.";

/** Answers the Drop step confirmation with its action. */
function confirmDrop() {
  passArming();
  fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Drop step" }));
}

test("a stuck finish offers Drop step, which asks first, then drops it in the core through the write gate and closes", async () => {
  commands.undoPlan.mockResolvedValue({ ...PLAN, title: "Finish undo: Discard 3 files", refusal: STUCK_FILES, droppable: true, gives_up: [], gives_up_staging: false });
  const answer = deferred<null>();
  commands.undoDrop.mockReturnValue(answer.promise);
  render(<Harness activeId={1} />);
  cmdZ();
  await settle();
  const dialog = screen.getByRole("dialog", { name: "Finish undo: Discard 3 files" });
  expect(dialog.textContent).toContain(STUCK_FILES);
  expect(document.activeElement).toBe(within(dialog).getByRole("button", { name: "Close" }));
  fireEvent.click(within(dialog).getByRole("button", { name: "Drop step" }));
  await settle();
  // Nothing is sent before the confirmation is answered.
  expect(commands.undoDrop).not.toHaveBeenCalled();
  const ask = screen.getByRole("alertdialog");
  expect(ask.textContent).toContain("Drop the step “Discard 3 files”?");
  expect(ask.textContent).toContain("This step can then no longer be undone. Nothing in the repository changes.");
  expect(ask.textContent).not.toContain("It also gives up the staging area");
  expect(document.activeElement).toBe(within(ask).getByRole("button", { name: "Cancel" }));
  confirmDrop();
  await settle();
  // Sent with exactly what the confirmation named, and the write's operation id, so the
  // running indicator's Cancel reaches it.
  expect(commands.undoDrop).toHaveBeenCalledWith(1, 7, [], false, runningWrite(1)?.opId);
  expect(runningWrite(1)?.opId).toEqual(expect.any(String));
  // Busy while the gate holds it: the button says so, a second press sends nothing.
  expect(writeInFlight(1)).toBe("Dropping Discard 3 files");
  expect(dialog.getAttribute("aria-busy")).toBe("true");
  const busy = within(dialog).getByRole("button", { name: "Dropping…" });
  expect(busy.getAttribute("aria-disabled")).toBe("true");
  fireEvent.click(busy);
  await settle();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(commands.undoDrop).toHaveBeenCalledTimes(1);
  answer.resolve(null);
  await settle();
  expect(writeInFlight(1)).toBeNull();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByText("Dropped: Discard 3 files. It can no longer be undone.")).toBeTruthy();
  expect(commands.undoRun).not.toHaveBeenCalled();
});

/** Opens Drop step's confirmation for a stuck plan that gives up `givesUp` and, when
 * `staging`, the saved staging area; returns its text. */
async function dropConfirmation(givesUp: string[], staging: boolean): Promise<string> {
  commands.undoPlan.mockResolvedValue({ ...PLAN, refusal: STUCK_FILES, droppable: true, gives_up: givesUp, gives_up_staging: staging });
  render(<Harness activeId={1} />);
  cmdZ();
  await settle();
  fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Drop step" }));
  await settle();
  return screen.getByRole("alertdialog").textContent ?? "";
}

const FILES_LINE = "Dropping this step gives up the changes it had saved and not yet put back:";
const STAGING_LINE = "It also gives up the staging area this step had saved: what was staged then cannot be put back.";
const NOTHING_LINE = "This step can then no longer be undone. Nothing in the repository changes.";

test("Drop step names the saved files a drop gives up, cut as the dialog cuts paths; Cancel drops nothing", async () => {
  const text = await dropConfirmation(["a", "b", "c", "d", "e", "f", "g"], false);
  expect(text).toContain(`${FILES_LINE} 7 files.`);
  expect(text).toContain("a, b, c, d, e and 2 more");
  expect(text).not.toContain(STAGING_LINE);
  expect(text).not.toContain(NOTHING_LINE);
  fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Cancel" }));
  await settle();
  expect(commands.undoDrop).not.toHaveBeenCalled();
  expect(screen.getByRole("dialog")).toBeTruthy();
});

test("Drop step names the saved staging area alone when no files are given up", async () => {
  const text = await dropConfirmation([], true);
  expect(text).toContain(STAGING_LINE);
  expect(text).not.toContain(FILES_LINE);
  expect(text).not.toContain(NOTHING_LINE);
  fireEvent.keyDown(screen.getByRole("alertdialog"), { key: "Escape" });
  await settle();
  expect(commands.undoDrop).not.toHaveBeenCalled();
});

test("Drop step names both the saved files and the saved staging area", async () => {
  const text = await dropConfirmation(["a.txt"], true);
  expect(text).toContain(`${FILES_LINE} 1 file.`);
  expect(text).toContain(STAGING_LINE);
  expect(text).not.toContain(NOTHING_LINE);
  fireEvent.keyDown(screen.getByRole("alertdialog"), { key: "Escape" });
  await settle();
  expect(commands.undoDrop).not.toHaveBeenCalled();
});

test("a drop the core refuses because the step changed while asked shows the plan as it is now", async () => {
  commands.undoPlan.mockResolvedValueOnce({ ...PLAN, refusal: STUCK_FILES, droppable: true, gives_up: [], gives_up_staging: true });
  commands.undoDrop.mockRejectedValue({ kind: "GitFailed", message: "This step changed while you were asked. Look again.", detail: null });
  render(<Harness activeId={1} />);
  cmdZ();
  await settle();
  fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Drop step" }));
  await settle();
  commands.undoPlan.mockResolvedValueOnce({ ...PLAN, refusal: STUCK_FILES, droppable: true, gives_up: ["a.txt"], gives_up_staging: true });
  confirmDrop();
  await settle();
  expect(commands.undoDrop).toHaveBeenCalledWith(1, 7, [], true, expect.any(String));
  expect(screen.getByRole("alert").textContent).toContain("This step changed while you were asked. Look again.");
  // The dialog stays, with the fresh plan: Drop step now names a.txt.
  expect(commands.undoPlan).toHaveBeenCalledTimes(2);
  fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Drop step" }));
  await settle();
  expect(screen.getByRole("alertdialog").textContent).toContain(`${FILES_LINE} 1 file.`);
  fireEvent.keyDown(screen.getByRole("alertdialog"), { key: "Escape" });
  await settle();
});

test("a refusal that is not stuck offers no Drop step; a failed drop is reported", async () => {
  commands.undoPlan.mockResolvedValue({ ...PLAN, refusal: "The staging area changed after this step.", droppable: false, gives_up: [], gives_up_staging: false });
  render(<Harness activeId={1} />);
  cmdZ();
  await settle();
  expect(within(screen.getByRole("dialog")).queryByRole("button", { name: "Drop step" })).toBeNull();
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
  await settle();

  commands.undoPlan.mockResolvedValue({ ...PLAN, refusal: "Stuck.", droppable: true, gives_up: [], gives_up_staging: false });
  commands.undoDrop.mockRejectedValue({ kind: "GitFailed", message: "Nothing was dropped: this step's undo is not stuck.", detail: null });
  cmdZ();
  await settle();
  fireEvent.keyDown(within(screen.getByRole("dialog")).getByRole("button", { name: "Drop step" }), { key: "Enter" });
  await settle();
  confirmDrop();
  await settle();
  expect(commands.undoDrop).toHaveBeenCalledTimes(1);
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain("Nothing was dropped: this step's undo is not stuck.");
});

test("a write that starts while the dialog is open blocks Drop step, with the reason shown; nothing is asked or sent", async () => {
  commands.undoPlan.mockResolvedValue({ ...PLAN, refusal: STUCK_FILES, droppable: true, gives_up: [], gives_up_staging: false });
  render(<Harness activeId={1} />);
  cmdZ();
  await settle();
  const other = deferred<null>();
  act(() => void runWrite(1, "Pushing main", () => other.promise));
  try {
    const dialog = screen.getByRole("dialog");
    const drop = within(dialog).getByRole("button", { name: "Drop step" });
    expect(drop.getAttribute("aria-disabled")).toBe("true");
    expect(drop.title).toBe("Wait for “Pushing main” to finish");
    expect(dialog.textContent).toContain("Wait for “Pushing main” to finish.");
    fireEvent.click(drop);
    await settle();
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(commands.undoDrop).not.toHaveBeenCalled();
  } finally {
    // The gate is the module's: free it for the tests after this one.
    other.resolve(null);
    await settle();
  }
  expect(within(screen.getByRole("dialog")).getByRole("button", { name: "Drop step" }).getAttribute("aria-disabled")).toBeNull();
});

test("a write that starts while the dialog is open blocks Undo and Enter, with the reason shown; once it ends, Enter undoes", async () => {
  render(<Harness activeId={1} />);
  cmdZ();
  await settle();
  const other = deferred<null>();
  act(() => void runWrite(1, "Pushing main", () => other.promise));
  const dialog = screen.getByRole("dialog", { name: "Undo: Discard 3 files" });
  const undo = within(dialog).getByRole("button", { name: "Undo" });
  expect(undo.getAttribute("aria-disabled")).toBe("true");
  expect(undo.title).toBe("Wait for “Pushing main” to finish");
  expect(dialog.textContent).toContain("Wait for “Pushing main” to finish.");
  fireEvent.click(undo);
  fireEvent.keyDown(document.activeElement!, { key: "Enter" });
  await settle();
  expect(commands.undoRun).not.toHaveBeenCalled();
  expect(screen.getByRole("dialog", { name: "Undo: Discard 3 files" })).toBeTruthy();
  other.resolve(null);
  await settle();
  expect(undo.getAttribute("aria-disabled")).toBeNull();
  fireEvent.keyDown(document.activeElement!, { key: "Enter" });
  await settle();
  expect(commands.undoRun).toHaveBeenCalledTimes(1);
});

test("a write that starts while Drop step's confirmation is open blocks its action, with the reason; once it ends, the drop goes", async () => {
  commands.undoPlan.mockResolvedValue({ ...PLAN, refusal: STUCK_FILES, droppable: true, gives_up: [], gives_up_staging: false });
  commands.undoDrop.mockResolvedValue(null);
  render(<Harness activeId={1} />);
  cmdZ();
  await settle();
  fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Drop step" }));
  await settle();
  const other = deferred<null>();
  act(() => void runWrite(1, "Pushing main", () => other.promise));
  try {
    passArming();
    const ask = screen.getByRole("alertdialog");
    const action = within(ask).getByRole("button", { name: "Drop step" });
    expect(action.getAttribute("aria-disabled")).toBe("true");
    expect(action.title).toBe("Wait for “Pushing main” to finish");
    expect(ask.textContent).toContain("Wait for “Pushing main” to finish.");
    fireEvent.click(action);
    fireEvent.keyDown(action, { key: "Enter" });
    await settle();
    expect(commands.undoDrop).not.toHaveBeenCalled();
    expect(screen.getByRole("alertdialog")).toBeTruthy();
  } finally {
    other.resolve(null);
    await settle();
  }
  const action = within(screen.getByRole("alertdialog")).getByRole("button", { name: "Drop step" });
  expect(action.getAttribute("aria-disabled")).toBeNull();
  fireEvent.click(action);
  await settle();
  expect(commands.undoDrop).toHaveBeenCalledTimes(1);
});

test("a drop the gate refuses (a write got in first) leaves the undo dialog open, Drop step usable again", async () => {
  commands.undoPlan.mockResolvedValue({ ...PLAN, refusal: STUCK_FILES, droppable: true, gives_up: [], gives_up_staging: false });
  render(<Harness activeId={1} />);
  cmdZ();
  await settle();
  fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Drop step" }));
  await settle();
  passArming();
  const other = deferred<null>();
  fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Drop step" }));
  // Between the yes and the drop's send, another write takes the gate.
  void runWrite(1, "Pushing main", () => other.promise);
  try {
    await settle();
    expect(commands.undoDrop).not.toHaveBeenCalled();
    expect(screen.getByRole("dialog", { name: /undo/i })).toBeTruthy();
    expect(screen.getByRole("status").textContent).toContain("Wait for “Pushing main” to finish.");
  } finally {
    other.resolve(null);
    await settle();
  }
  const drop = within(screen.getByRole("dialog", { name: /undo/i })).getByRole("button", { name: "Drop step" });
  expect(drop.getAttribute("aria-disabled")).toBeNull();
});

test("Cmd+Z while a write runs opens nothing and says, as information, which write to wait for", async () => {
  const other = deferred<null>();
  act(() => void runWrite(1, "Pushing main", () => other.promise));
  try {
    render(<Harness activeId={1} />);
    cmdZ();
    await settle();
    expect(commands.undoPlan).not.toHaveBeenCalled();
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByRole("status").textContent).toContain("Wait for “Pushing main” to finish.");
    expect(screen.queryByRole("alert")).toBeNull();
  } finally {
    other.resolve(null);
    await settle();
  }
});

test("with no step: Nothing to undo in this repository.", async () => {
  commands.undoPlan.mockResolvedValue({ step: null, title: null, lines: [], commands: [], refusal: "Nothing to undo in this repository." });
  render(<Harness activeId={1} />);
  cmdZ();
  await settle();
  const dialog = screen.getByRole("dialog", { name: "Undo" });
  expect(dialog.textContent).toContain("Nothing to undo in this repository.");
  expect(within(dialog).queryByRole("list", { name: "Commands" })).toBeNull();
  expect(document.activeElement).toBe(within(dialog).getByRole("button", { name: "Close" }));
  fireEvent.keyDown(dialog, { key: "Escape" });
  await settle();
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("a failed plan read is reported and opens nothing", async () => {
  commands.undoPlan.mockRejectedValue({ kind: "Internal", message: "The repository is gone.", detail: null });
  render(<Harness activeId={1} />);
  cmdZ();
  await settle();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain("The repository is gone.");
  // The next Cmd+Z asks again.
  commands.undoPlan.mockResolvedValue(PLAN);
  cmdZ();
  await settle();
  expect(screen.getByRole("dialog")).toBeTruthy();
});

test("Cmd+Z is ignored in a text field, the editor, the terminal, a menu, under a layer, during composition, on repeat, and with Shift", async () => {
  const { rerender } = render(
    <Harness activeId={1}>
      <input aria-label="Search" />
      <textarea aria-label="Commit message" />
      <div className="cm-editor">
        <div tabIndex={0} data-testid="editor" />
      </div>
      <div className="xterm">
        <div tabIndex={0} data-testid="terminal" />
      </div>
      <div role="menu">
        <button role="menuitem">Delete feat</button>
      </div>
      <div tabIndex={0} aria-label="Commit graph" />
    </Harness>,
  );
  const ignoredAt = [
    screen.getByRole("textbox", { name: "Search" }),
    screen.getByRole("textbox", { name: "Commit message" }),
    screen.getByTestId("editor"),
    screen.getByTestId("terminal"),
    screen.getByRole("menuitem"),
  ];
  for (const el of ignoredAt) {
    el.focus();
    expect(document.activeElement).toBe(el);
    expect(cmdZ(el)).toBe(true);
  }
  const graph = screen.getByLabelText("Commit graph");
  graph.focus();
  expect(cmdZ(graph, { keyCode: 229 })).toBe(true);
  expect(cmdZ(graph, { repeat: true })).toBe(true);
  expect(cmdZ(graph, { shiftKey: true })).toBe(true);
  await settle();
  expect(commands.undoPlan).not.toHaveBeenCalled();

  // No repository open.
  rerender(<Harness activeId={null} />);
  expect(cmdZ()).toBe(true);
  await settle();
  expect(commands.undoPlan).not.toHaveBeenCalled();

  // Under a layer: the layer stack swallows the key before the window sees it.
  rerender(
    <Harness activeId={1}>
      <Modal rank="dialog" initialFocus={() => null}>
        {() => <div role="dialog" aria-label="Settings" />}
      </Modal>
    </Harness>,
  );
  cmdZ();
  await settle();
  expect(commands.undoPlan).not.toHaveBeenCalled();

  // With focus on the graph it acts.
  rerender(
    <Harness activeId={1}>
      <div tabIndex={0} aria-label="Commit graph" />
    </Harness>,
  );
  screen.getByLabelText("Commit graph").focus();
  expect(cmdZ(screen.getByLabelText("Commit graph"))).toBe(false);
  await settle();
  expect(commands.undoPlan).toHaveBeenCalledTimes(1);
});

test("a second Cmd+Z while the dialog is open does nothing", async () => {
  const plan = deferred<unknown>();
  commands.undoPlan.mockReturnValue(plan.promise);
  render(<Harness activeId={1} />);
  cmdZ();
  cmdZ();
  await act(async () => plan.resolve(PLAN));
  await settle();
  expect(screen.getAllByRole("dialog")).toHaveLength(1);
  cmdZ();
  cmdZ(screen.getByRole("dialog"));
  await settle();
  expect(commands.undoPlan).toHaveBeenCalledTimes(1);
  expect(screen.getAllByRole("dialog")).toHaveLength(1);
  expect(commands.undoRun).not.toHaveBeenCalled();
});

test("the undo dialog closes when the active repository changes", async () => {
  const { rerender } = render(<Harness activeId={1} />);
  cmdZ();
  await settle();
  expect(screen.getByRole("dialog")).toBeTruthy();
  rerender(<Harness activeId={2} />);
  await settle();
  expect(screen.queryByRole("dialog")).toBeNull();

  // A plan that answers after the tab changed is not shown.
  const plan = deferred<unknown>();
  commands.undoPlan.mockReturnValue(plan.promise);
  cmdZ();
  rerender(<Harness activeId={1} />);
  await act(async () => plan.resolve(PLAN));
  await settle();
  expect(commands.undoPlan).toHaveBeenLastCalledWith(2);
  expect(screen.queryByRole("dialog")).toBeNull();

  // A request for a repository that is not the active one opens nothing.
  commands.undoPlan.mockResolvedValue(PLAN);
  const { requestUndo } = await import("../steps/store");
  act(() => requestUndo(2));
  await settle();
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("an undo still running when the active repository changes ends for its own repository only", async () => {
  forgetCommitDraft(2);
  const run = deferred<unknown>();
  commands.undoRun.mockReturnValue(run.promise);
  const boxes = (
    <>
      <CommitBox repoId={1} hasStaged busy={null} write={() => Promise.resolve(true)} />
      <CommitBox repoId={2} hasStaged busy={null} write={() => Promise.resolve(true)} />
    </>
  );
  const { rerender } = render(<Harness activeId={1}>{boxes}</Harness>);
  cmdZ();
  await settle();
  fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Undo" }));
  await settle();
  expect(commands.undoRun).toHaveBeenCalledTimes(1);
  expect(commands.undoRun).toHaveBeenLastCalledWith(1, 7, expect.any(String));

  // The tab changes while the undo runs: the dialog closes, nothing is asked of 2.
  rerender(<Harness activeId={2}>{boxes}</Harness>);
  await settle();
  expect(screen.queryByRole("dialog")).toBeNull();
  await act(async () => run.resolve({ title: "Discard 3 files", commit_message: "fix typo" }));
  await settle();

  expect(commands.undoRun).toHaveBeenCalledTimes(1);
  expect(commands.undoPlan).toHaveBeenCalledTimes(1);
  expect(commands.undoPlan).toHaveBeenLastCalledWith(1);
  expect(screen.getByText("Undone: Discard 3 files")).toBeTruthy();
  const [one, two] = screen.getAllByRole("textbox", { name: "Commit summary" }) as HTMLInputElement[];
  expect(one.value).toBe("fix typo");
  expect(two.value).toBe("");
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("undoing a commit puts its message in an empty commit box and leaves a written one", async () => {
  commands.undoPlan.mockResolvedValue({
    step: 3,
    title: "Undo: Commit: fix typo",
    lines: [{ text: "Moves main back to a1b2c3d; the changes stay staged.", paths: [] }],
    commands: ["git update-ref -m 'memegit: undo Commit: fix typo' refs/heads/main aaaaaaa bbbbbbb"],
    refusal: null,
  });
  commands.undoRun.mockResolvedValue({ title: "Commit: fix typo", commit_message: "fix typo\n\nIn the README." });
  render(
    <Harness activeId={1}>
      <CommitBox repoId={1} hasStaged busy={null} write={() => Promise.resolve(true)} />
    </Harness>,
  );
  const box = screen.getByRole("textbox", { name: "Commit summary" }) as HTMLInputElement;
  const description = screen.getByRole("textbox", { name: "Commit description" }) as HTMLTextAreaElement;
  cmdZ();
  await settle();
  fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Undo" }));
  await settle();
  // The message comes back split into the summary and the description.
  expect(box.value).toBe("fix typo");
  expect(description.value).toBe("In the README.");
  expect(screen.getByText("Undone: Commit: fix typo")).toBeTruthy();

  fireEvent.change(box, { target: { value: "my own words" } });
  fireEvent.change(description, { target: { value: "" } });
  cmdZ();
  await settle();
  fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Undo" }));
  await settle();
  expect(box.value).toBe("my own words");
});

// --- The palette ---

const bench: Workbench = {
  repoId: 1,
  refs: () => ({ head: { Branch: "main" }, locals: [], remotes: [], tags: [], stashes: [], remote_names: [], active_remote: null, unborn_upstream: null, worktrees: [] }),
  watch: () => ({ signal: new AbortController().signal, stop: () => {} }),
  openDialog: vi.fn(),
};

const workspace: WorkspaceContext = {
  bench,
  name: "alpha",
  status: () => null,
  selected: () => null,
  graph: () => null,
  showFileDiff: vi.fn(),
  focusCommitBox: vi.fn(),
  toggleAmend: vi.fn(),
  focusCommitSearch: vi.fn(),
  backToWorkingChanges: vi.fn(),
  cancelRunning: vi.fn(),
};

const app: AppContext = {
  tabs: [{ id: 1, name: "alpha", path: "/r/alpha", head: { Branch: "main" } }],
  activeId: 1,
  recent: [],
  openRepo: vi.fn(),
  initRepo: vi.fn(),
  cloneRepo: vi.fn(),
  openSettings: vi.fn(),
  activateTab: vi.fn(),
  closeTab: vi.fn(),
  openRecent: vi.fn(),
};

/** Holds repository 1's steps, as the operation log panel does. */
function StepsReader() {
  useSteps(1);
  return null;
}

function PaletteHarness() {
  useProvideApp(app);
  useProvideWorkspace(workspace);
  return (
    <Harness activeId={1}>
      <StepsReader />
      <Palette />
    </Harness>
  );
}

const COMMIT_UNDO = "git update-ref -m 'memegit: undo Commit: fix' refs/heads/main aaaaaaa bbbbbbb";

test("the palette lists Undo with the plan's first command, or disabled with the reason", async () => {
  const step: StepList = {
    steps: [],
    target: { Step: { number: 4, title: "Commit: fix", finish: false, first_command: COMMIT_UNDO } },
  };
  commands.stepsList.mockResolvedValue(step);
  render(<PaletteHarness />);
  await settle();
  commands.stepsList.mockClear();
  act(() => openPalette());
  fireEvent.change(screen.getByRole("combobox"), { target: { value: "undo" } });
  // Opening the palette asks the core for nothing about steps.
  expect(commands.stepsList).not.toHaveBeenCalled();
  expect(commands.undoPlan).not.toHaveBeenCalled();
  const row = screen.getAllByRole("option").find((o) => o.firstElementChild!.textContent === "Undo: Commit: fix…")!;
  expect(row).toBeTruthy();
  expect(row.getAttribute("aria-disabled")).toBe("false");
  const command = row.querySelector(".font-mono")!;
  expect(command.getAttribute("title")).toBe(COMMIT_UNDO);
  // Enter on it closes the palette and opens the undo dialog.
  fireEvent.keyDown(screen.getByRole("combobox"), { key: "Enter" });
  await settle();
  expect(commands.undoPlan).toHaveBeenCalledWith(1);
  expect(screen.getByRole("dialog", { name: "Undo: Discard 3 files" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await settle();
});

test("the palette's Undo follows the steps while open; with nothing to undo it is disabled with the reason", async () => {
  render(<PaletteHarness />);
  await settle();
  act(() => openPalette());
  fireEvent.change(screen.getByRole("combobox"), { target: { value: "undo" } });
  const row = screen.getAllByRole("option").find((o) => o.firstElementChild!.textContent === "Undo…")!;
  expect(row.getAttribute("aria-disabled")).toBe("true");
  expect(row.getAttribute("title")).toBe("Nothing to undo in this repository.");

  expect(undoAction(1, null, null)).toMatchObject({ id: "undo.newest", label: "Undo…", disabled: null, preview: null, command: null });
  const pushed: StepList = { steps: [], target: { Blocked: { number: 2, block: "Push" } } };
  expect(undoAction(1, pushed, null).disabled).toBe("Everything before the push is published; undo stops here.");
  const finish: StepList = { steps: [], target: { Step: { number: 2, title: "Discard a", finish: true, first_command: null } } };
  expect(undoAction(1, finish, null).label).toBe("Finish undo: Discard a…");
  expect(undoAction(1, finish, "Wait for “Pushing” to finish").disabled).toBe("Wait for “Pushing” to finish");
});

// --- Confirmations ---

function confirms() {
  render(
    <>
      <Notices />
      <ConfirmDialog />
    </>,
  );
}

const dangerLine = () => {
  const dialog = screen.getByRole("alertdialog");
  const action = within(dialog).getAllByRole("button")[1];
  return { dialog, line: document.getElementById(action.getAttribute("aria-describedby") ?? "")!, action };
};

test("confirmations say they can be undone, or why not", async () => {
  confirms();
  const commit = { oid: oid("d"), summary: "Fix it", isMerge: false };

  // Undoable.
  void reset(bench, commit, "Hard");
  await settle();
  expect(commands.undoCover).toHaveBeenLastCalledWith(1, { ResetHard: { oid: oid("d") } });
  let { dialog, line, action } = dangerLine();
  expect(line.textContent).toBe("You can undo this with ⌘Z.");
  // Under that line the body does not call the changes lost.
  expect(dialog.textContent).toContain("All uncommitted changes in the working tree and the index are removed:");
  expect(dialog.textContent).not.toContain("are lost");
  expect(line.className).toContain("text-fg-muted");
  expect(dialog.textContent).not.toContain("This cannot be undone");
  expect(dialog.textContent).not.toContain("⚠");
  expect(action.className).toContain("bg-danger");
  fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  await settle();

  // Too large.
  commands.undoCover.mockResolvedValue({ undoable: false, reason: { TooLarge: { megabytes: 312 } } });
  void reset(bench, commit, "Hard");
  await settle();
  ({ dialog, line } = dangerLine());
  expect(line.textContent).toBe("⚠This cannot be undone: the changes are too large to keep a copy (312 MB).");
  expect(dialog.textContent).toContain("All uncommitted changes in the working tree and the index are lost:");
  fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  await settle();

  // The request fails: it is reported, and the confirmation says it cannot be undone.
  commands.undoCover.mockRejectedValue({ kind: "Internal", message: "Asking about undo failed.", detail: null });
  void reset(bench, commit, "Hard");
  await settle();
  ({ dialog, line } = dangerLine());
  expect(line.textContent).toBe("⚠This cannot be undone.");
  expect(screen.getByRole("alert").textContent).toContain("Asking about undo failed.");
  // Confirmed: the reset is sent with the commit the cover was asked about.
  commands.reset.mockResolvedValue(null);
  passArming();
  fireEvent.click(within(dialog).getByRole("button", { name: "Reset hard" }));
  await settle();
  expect(commands.reset).toHaveBeenCalledWith(1, oid("d"), "Hard", expect.any(String));
});

test("the same confirmation asked again while its undoCover is out asks nothing more (B99)", async () => {
  confirms();
  const commit = { oid: oid("d"), summary: "Fix it", isMerge: false };
  const cover = deferred<{ undoable: boolean; reason: null }>();
  commands.undoCover.mockReturnValueOnce(cover.promise);
  void reset(bench, commit, "Hard");
  let second: unknown = "pending";
  void reset(bench, commit, "Hard").then((r) => (second = r));
  await settle();
  expect(commands.undoCover).toHaveBeenCalledTimes(1);
  // The second ends at once, writing nothing.
  expect(second).toBeUndefined();
  cover.resolve({ undoable: true, reason: null });
  await settle();
  expect(screen.getAllByRole("alertdialog")).toHaveLength(1);
  fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Cancel" }));
  await settle();
  // Answered: asked again, it asks again.
  void reset(bench, commit, "Hard");
  await settle();
  expect(commands.undoCover).toHaveBeenCalledTimes(2);
  fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Cancel" }));
  await settle();
});

test("a confirmation whose undoCover never answers is not stuck: asked after 5 s it asks again, and the late first answer opens nothing (B99)", async () => {
  confirms();
  const commit = { oid: oid("e"), summary: "Hung", isMerge: false };
  const first = deferred<{ undoable: boolean; reason: null }>();
  const second = deferred<{ undoable: boolean; reason: null }>();
  commands.undoCover.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
  const real = Date.now.bind(Date);
  let later = 0;
  const now = vi.spyOn(Date, "now").mockImplementation(() => real() + later);
  try {
    let one: unknown = "pending";
    void reset(bench, commit, "Hard").then((r) => (one = r));
    later = 4_900;
    let early: unknown = "pending";
    void reset(bench, commit, "Hard").then((r) => (early = r));
    await settle();
    expect(commands.undoCover).toHaveBeenCalledTimes(1);
    expect(early).toBeUndefined();
    later = 5_100;
    void reset(bench, commit, "Hard");
    await settle();
    expect(commands.undoCover).toHaveBeenCalledTimes(2);
    first.resolve({ undoable: true, reason: null });
    await settle();
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(one).toBeUndefined();
    second.resolve({ undoable: true, reason: null });
    await settle();
    expect(screen.getAllByRole("alertdialog")).toHaveLength(1);
    fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Cancel" }));
    await settle();
  } finally {
    now.mockRestore();
  }
});

test("force delete and drop stash ask undoCover with References; abort's confirmation still says This cannot be undone.", async () => {
  confirms();
  void stashDrop(bench, 0, oid("c"), "WIP on main: tidy");
  await settle();
  expect(commands.undoCover).toHaveBeenLastCalledWith(1, "References");
  let { dialog, line } = dangerLine();
  expect(line.textContent).toBe("You can undo this with ⌘Z.");
  expect(dialog.textContent).toContain("The changes saved in it are removed.");
  expect(dialog.textContent).not.toContain("are lost");
  fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  await settle();

  commands.undoCover.mockClear();
  commands.branchDelete.mockRejectedValueOnce({ kind: "NotMerged", message: "The branch \"feat\" is not fully merged.", detail: null });
  void deleteBranch(bench, "feat", oid("b"));
  await settle();
  expect(commands.undoCover).toHaveBeenCalledTimes(1);
  expect(commands.undoCover).toHaveBeenLastCalledWith(1, "References");
  ({ dialog, line } = dangerLine());
  expect(line.textContent).toBe("You can undo this with ⌘Z.");
  fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  await settle();

  commands.undoCover.mockClear();
  const detach = attachFinish(1);
  abort(1, "Rebase");
  await settle();
  ({ dialog, line } = dangerLine());
  expect(line.textContent).toBe("⚠This cannot be undone.");
  expect(commands.undoCover).not.toHaveBeenCalled();
  fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  await settle();
  detach();
});

const STATUS: Status = {
  staged: [],
  unstaged: [{ path: "b.txt", old_path: null, kind: "Modified" }],
  conflicted: [],
  in_progress: null,
};

test("a discard asks undoCover with the path it then discards, just before its confirmation", async () => {
  commands.status.mockResolvedValue(STATUS);
  commands.undoCover.mockResolvedValue({ undoable: false, reason: { MadeDuringOperation: "Rebase" } });
  render(
    <>
      <Notices />
      <ChangesPanel repoId={1} />
      <ConfirmDialog />
    </>,
  );
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Discard b.txt" }));
  await settle();
  expect(commands.undoCover).toHaveBeenCalledTimes(1);
  expect(commands.undoCover).toHaveBeenCalledWith(1, { Discard: { paths: ["b.txt"] } });
  const { dialog, line } = dangerLine();
  expect(line.textContent).toBe("⚠This cannot be undone: a rebase is in progress.");
  expect(dialog.textContent).toContain("All of its changes are lost.");
  // The body no longer says it on its own.
  expect(dialog.textContent!.match(/cannot be undone/g)).toHaveLength(1);
  fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  await settle();

  // Asked again for a second confirmation, never answered from the first.
  commands.undoCover.mockResolvedValue({ undoable: true, reason: null });
  fireEvent.click(screen.getByRole("button", { name: "Discard b.txt" }));
  await settle();
  expect(commands.undoCover).toHaveBeenCalledTimes(2);
  expect(dangerLine().line.textContent).toBe("You can undo this with ⌘Z.");
  expect(dangerLine().dialog.textContent).toContain("All of its changes are removed.");
  passArming();
  fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Discard" }));
  await settle();
  expect(commands.discard).toHaveBeenCalledWith(1, ["b.txt"], expect.any(String));
});

test("while undoCover is asked, the Discard pressed shows it is busy and a second press asks nothing more (B99)", async () => {
  commands.status.mockResolvedValue(STATUS);
  const cover = deferred<{ undoable: boolean; reason: null }>();
  commands.undoCover.mockReturnValueOnce(cover.promise);
  render(
    <>
      <Notices />
      <ChangesPanel repoId={1} />
      <ConfirmDialog />
    </>,
  );
  await settle();
  const button = () => screen.getByRole("button", { name: "Discard b.txt" });
  fireEvent.click(button());
  await settle();
  // Busy, said and shown; still focusable (no native disabled).
  expect(button().getAttribute("aria-busy")).toBe("true");
  expect(button().getAttribute("aria-disabled")).toBe("true");
  expect((button() as HTMLButtonElement).disabled).toBe(false);
  expect(button().title).toBe("Checking whether this can be undone…");
  fireEvent.click(button());
  await settle();
  expect(commands.undoCover).toHaveBeenCalledTimes(1);
  expect(screen.queryByRole("alertdialog")).toBeNull();
  // The answer: one confirmation, and the button is itself again.
  cover.resolve({ undoable: true, reason: null });
  await settle();
  expect(screen.getAllByRole("alertdialog")).toHaveLength(1);
  expect(button().getAttribute("aria-busy")).toBeNull();
  expect(button().getAttribute("aria-disabled")).toBeNull();
  expect(button().title).toBe("Discard b.txt");
  fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Cancel" }));
  await settle();
});

test("a Discard whose undoCover never answers is not stuck: a press after 5 s asks again, and the late first answer opens nothing (B99)", async () => {
  commands.status.mockResolvedValue(STATUS);
  const first = deferred<{ undoable: boolean; reason: null }>();
  const second = deferred<{ undoable: boolean; reason: null }>();
  commands.undoCover.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
  const real = Date.now.bind(Date);
  let later = 0;
  const now = vi.spyOn(Date, "now").mockImplementation(() => real() + later);
  try {
    render(
      <>
        <Notices />
        <ChangesPanel repoId={1} />
        <ConfirmDialog />
      </>,
    );
    await settle();
    const button = () => screen.getByRole("button", { name: "Discard b.txt" });
    fireEvent.click(button());
    await settle();
    // Before 5 s: still ignored.
    later = 4_900;
    fireEvent.click(button());
    await settle();
    expect(commands.undoCover).toHaveBeenCalledTimes(1);
    // After 5 s: asked again, busy again.
    later = 5_100;
    fireEvent.click(button());
    await settle();
    expect(commands.undoCover).toHaveBeenCalledTimes(2);
    expect(button().getAttribute("aria-busy")).toBe("true");
    // The late first answer opens nothing and leaves the button busy.
    first.resolve({ undoable: true, reason: null });
    await settle();
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(button().getAttribute("aria-busy")).toBe("true");
    second.resolve({ undoable: true, reason: null });
    await settle();
    expect(screen.getAllByRole("alertdialog")).toHaveLength(1);
    expect(button().getAttribute("aria-busy")).toBeNull();
    fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Cancel" }));
    await settle();
    expect(commands.discard).not.toHaveBeenCalled();
  } finally {
    now.mockRestore();
  }
});

test("the core's refusal to discard without its copy is shown as a write error", async () => {
  commands.status.mockResolvedValue(STATUS);
  commands.discard.mockRejectedValue({ kind: "Internal", message: "memegit could not keep what undo needs, so nothing was changed.", detail: null });
  render(
    <>
      <Notices />
      <ChangesPanel repoId={1} />
      <ConfirmDialog />
    </>,
  );
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Discard b.txt" }));
  await settle();
  passArming();
  fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Discard" }));
  await settle();
  expect(screen.getByRole("alert").textContent).toContain("memegit could not keep what undo needs, so nothing was changed.");
});

test("undoing Add worktree closes the tab that shows that worktree, as a removal does", async () => {
  const closeTab = vi.fn();
  const app = {
    tabs: [
      { id: 1, path: "/r/app" },
      { id: 4, path: "/r/app-fix" },
    ],
    activeId: 1,
    closeTab,
  } as unknown as AppContext;
  function App() {
    useProvideApp(app);
    return <Harness activeId={1} />;
  }
  commands.undoRun.mockResolvedValue({ title: "Add worktree app-fix", commit_message: null, removed_worktree: "/r/app-fix" });
  render(<App />);
  cmdZ();
  await settle();
  fireEvent.keyDown(document.activeElement!, { key: "Enter" });
  await settle();
  expect(closeTab).toHaveBeenCalledExactlyOnceWith(4);
});

test("on Windows and Linux the undo key is Ctrl+Z alone; ⌘Z does nothing; on macOS Ctrl+Z does nothing", () => {
  expect(isUndoShortcut({ key: "z", ctrlKey: true })).toBe(false);
  for (const other of ["windows", "linux"] as const) {
    setOsForTests(other);
    expect(isUndoShortcut({ key: "z", ctrlKey: true })).toBe(true);
    expect(isUndoShortcut({ key: "Z", ctrlKey: true })).toBe(true);
    expect(isUndoShortcut({ key: "z", metaKey: true })).toBe(false);
    expect(isUndoShortcut({ key: "z", ctrlKey: true, shiftKey: true })).toBe(false);
    expect(isUndoShortcut({ key: "z", ctrlKey: true, altKey: true })).toBe(false);
    expect(isUndoShortcut({ key: "z", ctrlKey: true, metaKey: true })).toBe(false);
    expect(isUndoShortcut({ key: "y", ctrlKey: true })).toBe(false);
  }
});

test("on Windows Ctrl+Z opens the undo dialog, and is left to a text field, the editor, the terminal and a menu", async () => {
  setOsForTests("windows");
  const ctrlZ = (el: Element = document.body) => fireEvent.keyDown(el, { key: "z", ctrlKey: true });
  render(
    <Harness activeId={1}>
      <input aria-label="Search" />
      <textarea aria-label="Commit message" />
      <div className="cm-editor">
        <div tabIndex={0} data-testid="editor" />
      </div>
      <div className="xterm">
        <div tabIndex={0} data-testid="terminal" />
      </div>
      <div role="menu">
        <button role="menuitem">Delete feat</button>
      </div>
      <div tabIndex={0} aria-label="Commit graph" />
    </Harness>,
  );
  for (const el of [
    screen.getByRole("textbox", { name: "Search" }),
    screen.getByRole("textbox", { name: "Commit message" }),
    screen.getByTestId("editor"),
    screen.getByTestId("terminal"),
    screen.getByRole("menuitem"),
  ]) {
    el.focus();
    expect(ctrlZ(el)).toBe(true);
  }
  const graph = screen.getByLabelText("Commit graph");
  graph.focus();
  expect(cmdZ(graph)).toBe(true);
  await settle();
  expect(commands.undoPlan).not.toHaveBeenCalled();
  expect(ctrlZ(graph)).toBe(false);
  await settle();
  expect(commands.undoPlan).toHaveBeenCalledWith(1);
  const dialog = screen.getByRole("dialog", { name: "Undo: Discard 3 files" });
  expect(dialog.textContent).not.toContain("⌘");
});

// The tests above that inject another system set macOS back here.
afterEach(() => setOsForTests("macos"));
