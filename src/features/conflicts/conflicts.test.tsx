// The conflict banner, the finish step and the conflict editor with the core mocked: the
// side names, the banner's sentences and buttons, Continue, Skip and Abort with their
// confirmations, saving and marking resolved, taking a side, drafts and saved edits across
// stops, and a file that changes on disk under the editor.
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { useEffect, useImperativeHandle, useRef, type Ref } from "react";
import { beforeAll, afterEach, beforeEach, expect, test, vi } from "vitest";
import { resetViews } from "../layout/viewState";
import type { Status_Serialize } from "../../ipc/bindings";

const commands = await vi.hoisted(async () => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  ...(await import("../../test/steps")).stepsStandIns(),
  status: vi.fn(),
  refsList: vi.fn(),
  opContinue: vi.fn(),
  opSkip: vi.fn(),
  opAbort: vi.fn(),
  fileRead: vi.fn(),
  mergeToolName: vi.fn(() => Promise.resolve(null)),
  fileWrite: vi.fn(),
  conflictMarkResolved: vi.fn(),
  conflictAutoResolved: vi.fn((): Promise<unknown[]> => Promise.resolve([])),
  conflictAutoAccept: vi.fn(),
  conflictAutoPutBack: vi.fn(),
  settingsGet: vi.fn(() => Promise.resolve({ auto_resolve_conflicts: false })),
  conflictTake: vi.fn(),
  diffWorktreeFile: vi.fn(),
  opCancel: vi.fn(() => Promise.resolve(null)),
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
  events: { stepsChanged: { listen: () => Promise.resolve(() => {}) }, repoChanged: event("changed"), repoGone: event("gone") },
}));
vi.mock("../../measure/measure", () => ({ stageIfMeasuring: vi.fn(), stagedListPainted: vi.fn() }));

// The real editor is CodeMirror; the stand-in is a text box with the same contract.
type StandInProps = {
  initial: string;
  base: string;
  label: string;
  onDirty: (dirty: boolean) => void;
  onUnmount?: (text: string) => void;
  handle: Ref<{ text(): string; saved(text: string): void }>;
};
vi.mock("../diff/DiffEditor", () => ({
  default: () => null,
  TextEditor: function StandIn({ initial, base, label, onDirty, onUnmount, handle }: StandInProps) {
    const box = useRef<HTMLTextAreaElement>(null);
    const baseNow = useRef(base);
    const textNow = useRef(initial);
    useImperativeHandle(handle, () => ({
      text: () => textNow.current,
      saved: (text: string) => {
        baseNow.current = text;
        onDirty(textNow.current !== text);
      },
    }));
    useEffect(() => () => onUnmount?.(textNow.current), []);
    return (
      <textarea
        aria-label={label}
        ref={box}
        defaultValue={initial}
        onChange={(e) => {
          textNow.current = e.target.value;
          onDirty(e.target.value !== baseNow.current);
        }}
      />
    );
  },
}));

import { passArming } from "../../test/clock";
import { ChangesPanel } from "../changes/ChangesPanel";
import { ConfirmDialog } from "../confirm/ConfirmDialog";
import { clearNotices, Notices } from "../oplog/Notice";
import { ConflictBanner } from "./ConflictBanner";
import { ConflictEditor } from "./ConflictEditor";
import { clearDrafts, setDraft } from "./drafts";
import { cancelWrite, runWrite } from "../layout/writeGate";
import { sideLabels } from "./labels";
import { loadEditor } from "../diff/editorChunk";

// The editor's code (its chunk) is loaded once, before the first editor opens.
beforeAll(() => loadEditor());

function status(over: Partial<Status_Serialize> = {}): Status_Serialize {
  return { staged: [], unstaged: [], conflicted: [], in_progress: null, ...over };
}

const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));

beforeEach(() => {
  vi.clearAllMocks();
  listeners.map.clear();
  clearNotices();
  clearDrafts();
  commands.status.mockResolvedValue(status());
  commands.refsList.mockResolvedValue({
    head: { Branch: "main" },
    locals: [{ name: "main", oid: "a".repeat(40), upstream: null, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: true }],
    remotes: [],
    tags: [],
    stashes: [],
    remote_names: [],
    active_remote: null,
    worktrees: [],
  });
  commands.fileWrite.mockResolvedValue(null);
  commands.conflictMarkResolved.mockResolvedValue(null);
  commands.conflictAutoResolved.mockResolvedValue([]);
});
afterEach(() => {
  resetViews();
  cleanup();
  vi.useRealTimers();
});

async function showBanner() {
  render(
    <>
      <Notices />
      <ConflictBanner repoId={1} />
      <ConfirmDialog />
    </>,
  );
  await settle();
}

test("sideLabels returns the rebase wording for rebase", () => {
  expect(sideLabels("Rebase")).toEqual({ ours: "Branch being rebased onto", theirs: "Your commit" });
  for (const op of ["Merge", "CherryPick", "Revert"] as const) {
    expect(sideLabels(op)).toEqual({ ours: "Current branch", theirs: "Incoming change" });
  }
});

test("ConflictBanner appears when Status.in_progress is set and shows Skip only for rebase, cherry-pick, revert", async () => {
  await showBanner();
  expect(screen.queryByRole("region", { name: "Operation in progress" })).toBeNull();
  cleanup();

  for (const [op, skip] of [
    ["Merge", false],
    ["Rebase", true],
    ["CherryPick", true],
    ["Revert", true],
  ] as const) {
    commands.status.mockResolvedValue(status({ in_progress: op }));
    await showBanner();
    const banner = screen.getByRole("region", { name: "Operation in progress" });
    expect(within(banner).getByRole("button", { name: "Continue" })).toBeTruthy();
    expect(within(banner).getByRole("button", { name: "Abort" })).toBeTruthy();
    expect(within(banner).queryByRole("button", { name: "Skip" }) !== null).toBe(skip);
    cleanup();
  }
});

test("Continue is disabled while conflicted files remain", async () => {
  commands.status.mockResolvedValue(status({ in_progress: "Merge", conflicted: ["a.txt", "b.txt"] }));
  await showBanner();
  const banner = screen.getByRole("region", { name: "Operation in progress" });
  const cont = within(banner).getByRole("button", { name: "Continue" }) as HTMLButtonElement;
  expect(cont.disabled).toBe(true);
  expect(banner.textContent).toContain("2 conflicted files");

  commands.status.mockResolvedValue(status({ in_progress: "Merge" }));
  await act(async () => {
    for (const l of listeners.map.get("changed") ?? []) l({ payload: { id: 1, scopes: ["Index"] } });
  });
  await settle();
  expect(cont.disabled).toBe(false);
  commands.opContinue.mockResolvedValue("Done");
  fireEvent.click(cont);
  await settle();
  expect(commands.opContinue).toHaveBeenCalledWith(1, false, expect.any(String));
});

test("a stop with nothing conflicted still shows the banner with what applies", async () => {
  commands.status.mockResolvedValue(status({ in_progress: "CherryPick" }));
  await showBanner();
  const banner = screen.getByRole("region", { name: "Operation in progress" });
  expect(banner.textContent).toContain("Nothing is conflicted");
  expect((within(banner).getByRole("button", { name: "Continue" }) as HTMLButtonElement).disabled).toBe(false);
});

test("Abort asks first, then reports where HEAD is", async () => {
  commands.status.mockResolvedValue(status({ in_progress: "Rebase", conflicted: ["a.txt"] }));
  commands.opAbort.mockResolvedValue(null);
  await showBanner();
  fireEvent.click(screen.getByRole("button", { name: "Abort" }));
  await settle();
  const dialog = screen.getByRole("alertdialog");
  expect(dialog.textContent).toContain("Abort the rebase?");
  expect(commands.opAbort).not.toHaveBeenCalled();
  commands.status.mockResolvedValue(status());
  passArming();
  fireEvent.click(within(dialog).getByRole("button", { name: "Abort the rebase" }));
  await settle();
  expect(commands.opAbort).toHaveBeenCalledWith(1, expect.any(String));
  await settle();
  expect(screen.getByText(/The rebase was aborted/).closest("[aria-live=polite]")!.textContent).toContain("The rebase was aborted. HEAD is on main at aaaaaaa.");
});

test("an Abort confirmation is withdrawn when the operation ends meanwhile", async () => {
  commands.status.mockResolvedValue(status({ in_progress: "Merge", conflicted: ["a.txt"] }));
  await showBanner();
  fireEvent.click(screen.getByRole("button", { name: "Abort" }));
  await settle();
  expect(screen.getByRole("alertdialog")).toBeTruthy();
  commands.status.mockResolvedValue(status());
  await act(async () => {
    for (const l of listeners.map.get("changed") ?? []) l({ payload: { id: 1, scopes: ["Refs"] } });
  });
  await settle();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(commands.opAbort).not.toHaveBeenCalled();
});

async function showEditor(text: string) {
  commands.fileRead.mockResolvedValue(text);
  const onClose = vi.fn();
  render(
    <>
      <Notices />
      <ConflictEditor repoId={1} path="a.txt" op="Merge" onClose={onClose} />
      <ConfirmDialog />
    </>,
  );
  await settle();
  await settle();
  return onClose;
}

test("ConflictEditor saves through file_write then mark_resolved", async () => {
  await showEditor("<<<<<<< HEAD\nmine\n=======\ntheirs\n>>>>>>> feat\n");
  const box = screen.getByRole("textbox", { name: "Resolve a.txt" });
  fireEvent.change(box, { target: { value: "mine and theirs\n" } });
  fireEvent.click(screen.getByRole("button", { name: "Save and mark resolved" }));
  await settle();
  expect(commands.fileWrite).toHaveBeenCalledWith(1, "a.txt", "mine and theirs\n", "<<<<<<< HEAD\nmine\n=======\ntheirs\n>>>>>>> feat\n", expect.any(String));
  expect(commands.conflictMarkResolved).toHaveBeenCalledWith(1, "a.txt", expect.any(String));
  expect(commands.fileWrite.mock.invocationCallOrder[0]).toBeLessThan(commands.conflictMarkResolved.mock.invocationCallOrder[0]);
});

test("a failed save marks nothing resolved", async () => {
  await showEditor("<<<<<<< HEAD\nmine\n=======\ntheirs\n>>>>>>> feat\n");
  fireEvent.change(screen.getByRole("textbox", { name: "Resolve a.txt" }), { target: { value: "fixed\n" } });
  commands.fileWrite.mockRejectedValueOnce({ kind: "Io", message: "Could not save \"a.txt\".", detail: "disk full" });
  fireEvent.click(screen.getByRole("button", { name: "Save and mark resolved" }));
  await settle();
  expect(commands.conflictMarkResolved).not.toHaveBeenCalled();
  expect(screen.getByRole("alert").textContent).toContain("Could not save");
});

test("marking a file that still has conflict markers asks first", async () => {
  await showEditor("<<<<<<< HEAD\nmine\n=======\ntheirs\n>>>>>>> feat\n");
  fireEvent.click(screen.getByRole("button", { name: "Save and mark resolved" }));
  await settle();
  expect(screen.getByRole("alertdialog").textContent).toContain("conflict markers");
  expect(commands.fileWrite).not.toHaveBeenCalled();
  passArming();
  fireEvent.click(screen.getByRole("button", { name: "Mark resolved anyway" }));
  await settle();
  expect(commands.fileWrite).toHaveBeenCalled();
  expect(commands.conflictMarkResolved).toHaveBeenCalled();
});

test("closing the editor with unsaved edits asks before dropping them", async () => {
  const onClose = await showEditor("x\n");
  fireEvent.change(screen.getByRole("textbox", { name: "Resolve a.txt" }), { target: { value: "y\n" } });
  fireEvent.click(screen.getByRole("button", { name: "Close editor" }));
  await settle();
  expect(onClose).not.toHaveBeenCalled();
  expect(screen.getByRole("alertdialog").textContent).toContain("unsaved edits");
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await settle();
  expect(onClose).not.toHaveBeenCalled();
  expect(commands.fileWrite).not.toHaveBeenCalled();
});

test("closing over unsaved edits writes nothing, so a write of the repository does not hold its confirmation", async () => {
  const onClose = await showEditor("x\n");
  fireEvent.change(screen.getByRole("textbox", { name: "Resolve a.txt" }), { target: { value: "y\n" } });
  let finish!: (v: null) => void;
  act(() => void runWrite(1, "Fetching app", () => new Promise<null>((r) => (finish = r))));
  try {
    fireEvent.click(screen.getByRole("button", { name: "Close editor" }));
    await settle();
    passArming();
    const discard = screen.getByRole("button", { name: "Discard edits" });
    expect(discard.getAttribute("aria-disabled")).toBeNull();
    expect(screen.getByRole("alertdialog").textContent).not.toContain("Wait for");
    fireEvent.click(discard);
    await settle();
    expect(onClose).toHaveBeenCalledOnce();
  } finally {
    await act(async () => finish(null));
    await settle();
  }
});

test("unsaved edits are kept when the editor goes away and restored when it opens again", async () => {
  await showEditor("x\n");
  fireEvent.change(screen.getByRole("textbox", { name: "Resolve a.txt" }), { target: { value: "kept\n" } });
  cleanup();
  await showEditor("x\n");
  expect((screen.getByRole("textbox", { name: "Resolve a.txt" }) as HTMLTextAreaElement).value).toBe("kept\n");
  expect(screen.getByText(/unsaved edits are restored/i)).toBeTruthy();
  expect(commands.fileWrite).not.toHaveBeenCalled();
});

test("a file the editor cannot show offers taking a side and says what it does", async () => {
  commands.fileRead.mockRejectedValue({ kind: "Io", message: "\"img.png\" is a binary file and cannot be edited as text.", detail: null });
  commands.conflictTake.mockResolvedValue(null);
  render(<ConflictEditor repoId={1} path="img.png" op="Rebase" onClose={() => {}} />);
  await settle();
  expect(screen.getByText(/binary file/)).toBeTruthy();
  expect(screen.getByText(/deleted if that side deleted it/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Take Your commit" }));
  await settle();
  expect(commands.conflictTake).toHaveBeenCalledWith(1, "img.png", "Theirs", expect.any(String));
});

test("the core's reason a file cannot be edited here is marked `select-text`, the help around it is not", async () => {
  const reason = "\"img.png\" is a binary file and cannot be edited as text.";
  commands.fileRead.mockRejectedValue({ kind: "Io", message: reason, detail: null });
  render(<ConflictEditor repoId={1} path="img.png" op="Rebase" onClose={() => {}} />);
  await settle();
  const marked = screen.getByText(reason);
  expect(marked.classList.contains("select-text")).toBe(true);
  expect(marked.closest("[role=note]")?.classList.contains("select-text")).toBe(false);
});

async function emitChanged(scopes: string[]) {
  await act(async () => {
    for (const l of listeners.map.get("changed") ?? []) l({ payload: { id: 1, scopes } });
  });
  await settle();
  await settle();
}

const box = () => screen.getByRole("textbox", { name: "Resolve a.txt" }) as HTMLTextAreaElement;

/** The working changes and the banner, as the workspace shows them, with a.txt open. */
async function showResolving(op: "Rebase" | "Merge", text: string) {
  commands.status.mockResolvedValue(status({ in_progress: op, conflicted: ["a.txt"] }));
  commands.fileRead.mockResolvedValue(text);
  render(
    <>
      <Notices />
      <ConflictBanner repoId={1} />
      <ChangesPanel repoId={1} />
      <ConfirmDialog />
    </>,
  );
  await settle();
  fireEvent.click(screen.getByTitle("Resolve a.txt"));
  await settle();
  await settle();
}

test("after Skip lands on a new conflict in the same file, the editor shows the new text and saves only that", async () => {
  await showResolving("Rebase", "OLD stop\n");
  expect(box().value).toBe("OLD stop\n");
  commands.opSkip.mockResolvedValue("Conflicts");
  commands.fileRead.mockResolvedValue("NEW stop\n");
  fireEvent.click(screen.getByRole("button", { name: "Skip" }));
  await settle();
  passArming();
  fireEvent.click(screen.getByRole("button", { name: "Skip commit" }));
  await settle();
  await settle();
  expect(commands.opSkip).toHaveBeenCalled();
  expect(box().value).toBe("NEW stop\n");
  fireEvent.click(screen.getByRole("button", { name: "Save and mark resolved" }));
  await settle();
  await settle();
  expect(commands.fileWrite).toHaveBeenCalledTimes(1);
  expect(commands.fileWrite).toHaveBeenCalledWith(1, "a.txt", "NEW stop\n", "NEW stop\n", expect.any(String));
});

test("a file that changes on disk while the editor shows it unedited is read again", async () => {
  await showEditor("first\n");
  expect(box().value).toBe("first\n");
  commands.fileRead.mockResolvedValue("second\n");
  await emitChanged(["Worktree"]);
  expect(box().value).toBe("second\n");
  expect(screen.queryByText(/changed on disk/)).toBeNull();
});

test("a file that changes on disk under unsaved edits keeps them, says so, and Save asks first", async () => {
  await showEditor("first\n");
  fireEvent.change(box(), { target: { value: "mine\n" } });
  commands.fileRead.mockResolvedValue("theirs on disk\n");
  await emitChanged(["Worktree"]);
  expect(box().value).toBe("mine\n");
  expect(screen.getByText(/The file changed on disk since it was opened here/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  await settle();
  await settle();
  const dialog = screen.getByRole("alertdialog");
  expect(dialog.textContent).toContain("newer content on disk");
  fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  await settle();
  expect(commands.fileWrite).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  await settle();
  await settle();
  passArming();
  fireEvent.click(screen.getByRole("button", { name: "Replace it" }));
  await settle();
  expect(commands.fileWrite).toHaveBeenCalledWith(1, "a.txt", "mine\n", "theirs on disk\n", expect.any(String));
});

test("Save reads the file first and asks when it changed since it was loaded", async () => {
  await showEditor("first\n");
  fireEvent.change(box(), { target: { value: "mine\n" } });
  // Changed without an event reaching the editor yet.
  commands.fileRead.mockResolvedValue("changed quietly\n");
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  await settle();
  await settle();
  expect(screen.getByRole("alertdialog").textContent).toContain("newer content on disk");
  expect(commands.fileWrite).not.toHaveBeenCalled();
});

test("Abort with the editor open and edited names the file; cancelled keeps the edits, confirmed closes it writing nothing", async () => {
  await showResolving("Merge", "conflicted\n");
  fireEvent.change(box(), { target: { value: "half done\n" } });
  fireEvent.click(screen.getByRole("button", { name: "Abort" }));
  await settle();
  expect(screen.getByRole("alertdialog").textContent).toContain("a.txt");
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await settle();
  expect(box().value).toBe("half done\n");

  commands.opAbort.mockResolvedValue(null);
  fireEvent.click(screen.getByRole("button", { name: "Abort" }));
  await settle();
  commands.status.mockResolvedValue(status());
  passArming();
  fireEvent.click(screen.getByRole("button", { name: "Abort the merge" }));
  await settle();
  await settle();
  expect(screen.queryByRole("textbox", { name: "Resolve a.txt" })).toBeNull();
  expect(commands.fileWrite).not.toHaveBeenCalled();
  // Dropped as the confirmation said: no later notice about them.
  expect(screen.queryByText(/were dropped/)).toBeNull();
});

test("after an abort and a new conflict, taking a side does not claim earlier edits are lost", async () => {
  await showResolving("Merge", "conflicted\n");
  fireEvent.change(box(), { target: { value: "saved here\n" } });
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  await settle();
  await settle();
  expect(commands.fileWrite).toHaveBeenCalled();
  commands.opAbort.mockResolvedValue(null);
  fireEvent.click(screen.getByRole("button", { name: "Abort" }));
  await settle();
  commands.status.mockResolvedValue(status());
  passArming();
  fireEvent.click(screen.getByRole("button", { name: "Abort the merge" }));
  await settle();
  await settle();
  cleanup();

  commands.conflictTake.mockResolvedValue(null);
  await showResolving("Merge", "conflicted again\n");
  fireEvent.click(screen.getByRole("button", { name: "Take Current branch" }));
  await settle();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(commands.conflictTake).toHaveBeenCalledWith(1, "a.txt", "Ours", expect.any(String));
});

test("after an abort and a restart done in a terminal, taking a side does not claim earlier edits are lost (B102)", async () => {
  await showEditor("conflicted\n");
  fireEvent.change(box(), { target: { value: "saved here\n" } });
  commands.fileRead.mockResolvedValue("conflicted\n");
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  await settle();
  await settle();
  expect(commands.fileWrite).toHaveBeenCalled();
  // In a terminal: the merge is aborted and started again; the file has a new conflict.
  const again = "<<<<<<< HEAD\nmine again\n=======\ntheirs again\n>>>>>>> feat\n";
  commands.fileRead.mockResolvedValue(again);
  await emitChanged(["Worktree", "Index"]);
  expect(box().value).toBe(again);
  commands.conflictTake.mockResolvedValue(null);
  fireEvent.click(screen.getByRole("button", { name: "Take Current branch" }));
  await settle();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(commands.conflictTake).toHaveBeenCalledWith(1, "a.txt", "Ours", expect.any(String));
});

test("a hand resolution saved here and changed further elsewhere: taking a side still asks first", async () => {
  await showEditor("conflicted\n");
  fireEvent.change(box(), { target: { value: "saved here\n" } });
  commands.fileRead.mockResolvedValue("conflicted\n");
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  await settle();
  await settle();
  // Finished in another editor: the file changes further; the editor, unedited, reads it.
  commands.fileRead.mockResolvedValue("saved here, finished elsewhere\n");
  await emitChanged(["Worktree"]);
  expect(box().value).toBe("saved here, finished elsewhere\n");
  commands.conflictTake.mockResolvedValue(null);
  fireEvent.click(screen.getByRole("button", { name: "Take Current branch" }));
  await settle();
  expect(screen.getByRole("alertdialog").textContent).toContain("The edits you made to it are lost.");
  expect(commands.conflictTake).not.toHaveBeenCalled();
});

test("an operation that ends outside the app takes its saved edits with it: a new one's Take does not ask about them", async () => {
  await showResolving("Merge", "conflicted\n");
  fireEvent.change(box(), { target: { value: "saved here\n" } });
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  await settle();
  await settle();
  expect(commands.fileWrite).toHaveBeenCalled();
  // Aborted in a terminal: the status shows no operation.
  commands.status.mockResolvedValue(status());
  await emitChanged(["Refs", "Index", "Worktree"]);
  cleanup();
  // Started again, the file conflicted with no marker lines (one side deleted it, say).
  commands.conflictTake.mockResolvedValue(null);
  await showResolving("Merge", "saved here\n");
  fireEvent.click(screen.getByRole("button", { name: "Take Current branch" }));
  await settle();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(commands.conflictTake).toHaveBeenCalledWith(1, "a.txt", "Ours", expect.any(String));
});

/** A promise settled by the test. */
function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => ((resolve = res), (reject = rej)));
  return { promise, resolve, reject };
}

const MARKED = "<<<<<<< HEAD\nold mine\n=======\nold theirs\n>>>>>>> feat\n";
const NEXT = "<<<<<<< HEAD\nnew mine\n=======\nnew theirs\n>>>>>>> feat\n";

test("a reload while the markers question is open withdraws it, and nothing is written", async () => {
  await showEditor(MARKED);
  fireEvent.click(screen.getByRole("button", { name: "Save and mark resolved" }));
  await settle();
  expect(screen.getByRole("alertdialog").textContent).toContain("conflict markers");
  commands.fileRead.mockResolvedValue(NEXT);
  await emitChanged(["Worktree", "Index"]);
  expect(box().value).toBe(NEXT);
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain("The file changed while you were saving. Nothing was written.");
  expect(commands.fileWrite).not.toHaveBeenCalled();
  expect(commands.conflictMarkResolved).not.toHaveBeenCalled();
});

test("a reload after the markers answer, before the pre-save read returns, writes nothing", async () => {
  await showEditor(MARKED);
  fireEvent.click(screen.getByRole("button", { name: "Save and mark resolved" }));
  await settle();
  const preSave = deferred<string>();
  commands.fileRead.mockReturnValueOnce(preSave.promise).mockResolvedValue(NEXT);
  passArming();
  fireEvent.click(screen.getByRole("button", { name: "Mark resolved anyway" }));
  await settle();
  await emitChanged(["Worktree"]);
  expect(box().value).toBe(NEXT);
  // The pre-save read sees the new stop's text, which is the editor's new base.
  await act(async () => preSave.resolve(NEXT));
  await settle();
  expect(commands.fileWrite).not.toHaveBeenCalled();
  expect(commands.conflictMarkResolved).not.toHaveBeenCalled();
  expect(screen.getByRole("alert").textContent).toContain("Nothing was written.");
});

test("a reload between the pre-save read and the write writes nothing", async () => {
  await showEditor("plain\n");
  const preSave = deferred<string>();
  commands.fileRead.mockReturnValueOnce(preSave.promise).mockResolvedValue("replaced\n");
  fireEvent.click(screen.getByRole("button", { name: "Save and mark resolved" }));
  await settle();
  await emitChanged(["Worktree"]);
  expect(box().value).toBe("replaced\n");
  // The pre-save read had seen the text from the click: alone, it would allow the save.
  await act(async () => preSave.resolve("plain\n"));
  await settle();
  expect(commands.fileWrite).not.toHaveBeenCalled();
  expect(screen.getByRole("alert").textContent).toContain("Nothing was written.");
});

test("a reload while “Replace it?” is open withdraws it, and nothing is written", async () => {
  await showEditor("plain\n");
  commands.fileRead.mockResolvedValue("changed quietly\n");
  fireEvent.click(screen.getByRole("button", { name: "Save and mark resolved" }));
  await settle();
  await settle();
  expect(screen.getByRole("alertdialog").textContent).toContain("Replace it?");
  await emitChanged(["Worktree"]);
  expect(box().value).toBe("changed quietly\n");
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(commands.fileWrite).not.toHaveBeenCalled();
});

test("a failed pre-save read is shown and offers no write", async () => {
  await showEditor("plain\n");
  commands.fileRead.mockRejectedValueOnce({ kind: "Io", message: "\"a.txt\" is not in the working tree.", detail: null });
  fireEvent.click(screen.getByRole("button", { name: "Save and mark resolved" }));
  await settle();
  await settle();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain("is not in the working tree");
  expect(commands.fileWrite).not.toHaveBeenCalled();
});

test("with no reload, Save writes the editor's text once, then marks it resolved", async () => {
  await showEditor("plain\n");
  fireEvent.change(box(), { target: { value: "resolved\n" } });
  fireEvent.click(screen.getByRole("button", { name: "Save and mark resolved" }));
  await settle();
  await settle();
  expect(commands.fileWrite).toHaveBeenCalledTimes(1);
  expect(commands.fileWrite).toHaveBeenCalledWith(1, "a.txt", "resolved\n", "plain\n", expect.any(String));
  expect(commands.conflictMarkResolved).toHaveBeenCalledTimes(1);
  expect(screen.queryByRole("alert")).toBeNull();
});

test("Cancel after the write and before the mark keeps the save as not resolved: taking a side later asks first", async () => {
  await showEditor("plain\n");
  fireEvent.change(box(), { target: { value: "by hand\n" } });
  const write = deferred<null>();
  commands.fileWrite.mockReturnValueOnce(write.promise);
  fireEvent.click(screen.getByRole("button", { name: "Save and mark resolved" }));
  await settle();
  await settle();
  expect(commands.fileWrite).toHaveBeenCalledTimes(1);
  cancelWrite(1);
  await act(async () => write.resolve(null));
  await settle();
  expect(commands.conflictMarkResolved).not.toHaveBeenCalled();
  // The file on disk is the hand resolution, as written.
  commands.fileRead.mockResolvedValue("by hand\n");
  commands.conflictTake.mockResolvedValue(null);
  fireEvent.click(screen.getByRole("button", { name: "Take Current branch" }));
  await settle();
  expect(screen.getByRole("alertdialog").textContent).toContain("The edits you made to it are lost.");
  expect(commands.conflictTake).not.toHaveBeenCalled();
});

test("a confirmed Abort that meets another write says which write is running", async () => {
  commands.status.mockResolvedValue(status({ in_progress: "Merge", conflicted: ["a.txt"] }));
  await showBanner();
  fireEvent.click(screen.getByRole("button", { name: "Abort" }));
  await settle();
  const dialog = screen.getByRole("alertdialog");
  let finish!: () => void;
  void runWrite(1, "Fetching app", () => new Promise<null>((r) => (finish = () => r(null))));
  passArming();
  fireEvent.click(within(dialog).getByRole("button", { name: "Abort the merge" }));
  await settle();
  expect(commands.opAbort).not.toHaveBeenCalled();
  expect(screen.getByText("Wait for “Fetching app” to finish.")).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
  await act(async () => finish());
});

test("the banner is a live region that is there before the stop, so the stop is announced", async () => {
  commands.status.mockResolvedValue(status());
  const { container } = render(<ConflictBanner repoId={1} />);
  await settle();
  const live = container.querySelector("[aria-live=polite]");
  expect(live).not.toBeNull();
  expect(live!.textContent).toBe("");
});

test("taking a side over a file that changed on disk since the editor read it asks first", async () => {
  await showEditor("<<<<<<< HEAD\nmine\n=======\ntheirs\n>>>>>>> feat\n");
  commands.conflictTake.mockResolvedValue(null);
  // Resolved in another editor meanwhile; no change event has arrived yet.
  commands.fileRead.mockResolvedValue("resolved by hand\n");
  fireEvent.click(screen.getByRole("button", { name: "Take Current branch" }));
  await settle();
  const dialog = screen.getByRole("alertdialog");
  expect(dialog.textContent).toContain("a.txt changed on disk");
  expect(commands.conflictTake).not.toHaveBeenCalled();
  fireEvent.keyDown(dialog, { key: "Escape" });
  await settle();
  expect(commands.conflictTake).not.toHaveBeenCalled();

  // Unchanged on disk and unedited: taken at once.
  cleanup();
  await showEditor("x\n");
  fireEvent.click(screen.getByRole("button", { name: "Take Current branch" }));
  await settle();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(commands.conflictTake).toHaveBeenCalledWith(1, "a.txt", "Ours", expect.any(String));
});

test("taking a side when the file cannot be read again says so and takes nothing", async () => {
  await showEditor("x\n");
  commands.fileRead.mockRejectedValue({ kind: "Io", message: "a.txt cannot be read.", detail: null });
  fireEvent.click(screen.getByRole("button", { name: "Take Current branch" }));
  await settle();
  expect(screen.getByRole("alert").textContent).toContain("a.txt cannot be read.");
  expect(commands.conflictTake).not.toHaveBeenCalled();
});

test("a save refused because the file changed meanwhile keeps the text, says so, and the next Save asks first", async () => {
  await showEditor("first\n");
  fireEvent.change(box(), { target: { value: "mine\n" } });
  // Between the check and the write, something else writes the file.
  commands.fileWrite.mockRejectedValueOnce({ kind: "FileChanged", message: "a.txt changed on disk since it was read. Your text is kept.", detail: null });
  fireEvent.click(screen.getByRole("button", { name: "Save and mark resolved" }));
  await settle();
  commands.fileRead.mockResolvedValue("someone else's\n");
  await settle();
  await settle();
  expect(commands.fileWrite).toHaveBeenCalledWith(1, "a.txt", "mine\n", "first\n", expect.any(String));
  expect(commands.conflictMarkResolved).not.toHaveBeenCalled();
  expect(screen.getByRole("alert").textContent).toContain("changed on disk since it was read");
  expect(box().value).toBe("mine\n");
  expect(screen.getByText(/The file changed on disk since it was opened here/)).toBeTruthy();
  commands.fileWrite.mockResolvedValue(null);
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  await settle();
  await settle();
  expect(screen.getByRole("alertdialog").textContent).toContain("newer content on disk");
  passArming();
  fireEvent.click(screen.getByRole("button", { name: "Replace it" }));
  await settle();
  // The replacement is conditional on what was just read.
  expect(commands.fileWrite).toHaveBeenLastCalledWith(1, "a.txt", "mine\n", "someone else's\n", expect.any(String));
});

test("marks that ask for attention without being failures are in the warn colour; choices keep the accent", async () => {
  commands.status.mockResolvedValue(status({ in_progress: "Merge", conflicted: ["a.txt"] }));
  await showBanner();
  const banner = screen.getByRole("region", { name: "Operation in progress" });
  expect(banner.querySelector('[aria-hidden="true"]')!.className).toContain("text-warn");
  expect(within(banner).getByRole("button", { name: "Continue" }).className).toContain("text-accent");
  cleanup();

  // The editor: its unsaved-edits mark, and the note that unsaved edits were restored.
  await showEditor("x\n");
  fireEvent.change(box(), { target: { value: "kept\n" } });
  expect(screen.getByText("unsaved edits").className).toContain("text-warn");
  cleanup();
  await showEditor("x\n");
  expect(screen.getByText(/unsaved edits are restored/i).className).toContain("text-warn");
  cleanup();

  // The conflicted list: a file with a draft, not open, says so.
  setDraft(1, "b.txt", { base: "x\n", text: "edited\n" });
  commands.status.mockResolvedValue(status({ in_progress: "Merge", conflicted: ["a.txt", "b.txt"] }));
  render(<ChangesPanel repoId={1} />);
  await settle();
  const mark = within(screen.getByTitle("Resolve b.txt")).getByText("unsaved edits");
  expect(mark.className).toContain("text-warn");
});

test("the conflict editor's header is a first bar: 30 px on surface over a line, its close button raised on hover", async () => {
  await showEditor("x\n");
  const close = screen.getByRole("button", { name: "Close editor" });
  const header = close.closest("header")!;
  expect(header.style.height).toBe("30px");
  expect(header.className).toMatch(/\bbg-surface\b/);
  expect(header.className).toMatch(/\bborder-b\b/);
  expect(header.className).toMatch(/\bborder-line\b/);
  expect(header.className).not.toMatch(/\bh-7\b/);
  expect(close.className).toMatch(/\bhover:bg-raised\b/);
  expect(close.className).not.toMatch(/\bhover:bg-bg\b/);
  expect(close.textContent).toBe("×");
  // Take and Save show their hover on the surface bar too.
  const actions = within(header).getAllByRole("button").filter((b) => b !== close);
  expect(actions.map((b) => b.textContent)).toEqual(expect.arrayContaining(["Save", "Save and mark resolved"]));
  expect(actions.filter((b) => b.textContent!.startsWith("Take "))).toHaveLength(2);
  for (const b of actions) {
    expect(b.className, b.textContent!).toMatch(/\bhover:bg-raised\b/);
    expect(b.className, b.textContent!).not.toMatch(/\bhover:bg-surface\b/);
  }
});

test("when the operation in progress changes, the editor is made afresh with that operation's side names", async () => {
  await showResolving("Merge", "<<<<<<< HEAD\nmine\n=======\ntheirs\n>>>>>>> b\n");
  expect(screen.getByRole("button", { name: "Take Incoming change" })).toBeTruthy();
  commands.status.mockResolvedValue(status({ in_progress: "Rebase", conflicted: ["a.txt"] }));
  await emitChanged(["Index", "Refs"]);
  expect(screen.getByRole("button", { name: "Take Your commit" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Take Incoming change" })).toBeNull();
});

test("a file resolved automatically: its row says so, the real editor shows its panel; after Accept the panel goes and focus lands on a visible control", async () => {
  commands.status.mockResolvedValue(status({ in_progress: "Merge", conflicted: ["a.txt", "b.txt"] }));
  commands.fileRead.mockResolvedValue("merged\n");
  commands.conflictAutoResolved.mockResolvedValue([
    { path: "a.txt", kept: [], check: [] },
    { path: "b.txt", kept: [], check: ["Counter"] },
  ]);
  render(
    <>
      <Notices />
      <ConflictBanner repoId={1} />
      <ChangesPanel repoId={1} />
      <ConfirmDialog />
    </>,
  );
  for (let i = 0; i < 4; i++) await settle();
  // The row marks, in words, not colour alone.
  const markA = within(screen.getByTitle("Resolve a.txt")).getByText("resolved automatically, not accepted");
  expect(markA.className).toContain("text-fg-muted");
  const markB = within(screen.getByTitle("Resolve b.txt")).getByText("resolved automatically, check it");
  expect(markB.className).toContain("text-warn");

  fireEvent.click(screen.getByTitle("Resolve a.txt"));
  for (let i = 0; i < 3; i++) await settle();
  const editor = screen.getByRole("region", { name: "Resolve a.txt" });
  const panel = within(editor).getByRole("note", { name: "Resolved automatically" });
  // After the editor's own bar in the tab order.
  const close = within(editor).getByRole("button", { name: "Close editor" });
  const accept = within(panel).getByRole("button", { name: "Accept" });
  expect(close.compareDocumentPosition(accept) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  // The editor's note says the file has no markers now.
  expect(editor.textContent).toContain("The file holds the automatic resolution, with no conflict markers.");

  commands.conflictAutoAccept.mockResolvedValue({ accepted: ["a.txt"], changed: [], not_conflicted: [], failed: [] });
  commands.conflictAutoResolved.mockResolvedValue([{ path: "b.txt", kept: [], check: ["Counter"] }]);
  accept.focus();
  fireEvent.click(accept);
  for (let i = 0; i < 3; i++) await settle();
  expect(commands.conflictAutoAccept).toHaveBeenCalledExactlyOnceWith(1, ["a.txt"], expect.any(String));
  expect(commands.conflictMarkResolved).not.toHaveBeenCalled();
  expect(screen.queryByRole("note", { name: "Resolved automatically" })).toBeNull();
  expect(screen.queryByText("resolved automatically, not accepted")).toBeNull();
  const focused = document.activeElement as HTMLElement;
  expect(focused).not.toBe(document.body);
  expect(focused.isConnected).toBe(true);
  // The banner has no enabled button (b.txt is to be checked) and Continue waits for b.txt:
  // focus lands on the first conflicted file's row, a control that shows its focus.
  expect(focused.matches("[data-conflict-row]")).toBe(true);
  expect(focused.textContent).toContain("a.txt");
});

// Names from the repository with hidden characters: a right-to-left override, a zero-width
// space and, in a path, a line feed. Shown, each is a visible code point on one line; sent to
// the core, the name is the one the core listed, byte for byte.
const HOSTILE_BRANCH = "ma\u202Ein\u200B";
const HOSTILE_PATH = "a\u202Eb\u200B\n.txt";
const SHOWN_PATH = "a[U+202E]b[U+200B][U+000A].txt";

test("the line on where HEAD is after an abort shows a branch's hidden characters as code points", async () => {
  for (const head of [{ Branch: HOSTILE_BRANCH }, { Unborn: HOSTILE_BRANCH }]) {
    commands.refsList.mockResolvedValue({
      head,
      locals: [{ name: HOSTILE_BRANCH, oid: "a".repeat(40), upstream: null, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: true }],
      remotes: [],
      tags: [],
      stashes: [],
      remote_names: [],
      active_remote: null,
      worktrees: [],
    });
    commands.status.mockResolvedValue(status({ in_progress: "Rebase", conflicted: ["a.txt"] }));
    commands.opAbort.mockResolvedValue(null);
    await showBanner();
    fireEvent.click(screen.getByRole("button", { name: "Abort" }));
    await settle();
    commands.status.mockResolvedValue(status());
    passArming();
    fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Abort the rebase" }));
    await settle();
    await settle();
    const line = screen.getByText(/The rebase was aborted/).closest("[aria-live=polite]")!.textContent!;
    expect(line).toContain(`HEAD is on ma[U+202E]in[U+200B]${"Branch" in head ? " at aaaaaaa." : ", which has no commits yet."}`);
    expect(line).not.toMatch(/[\u202E\u200B\n]/);
    cleanup();
  }
});

test("the conflict editor shows a path's hidden characters and line breaks as code points, and acts on the path as listed", async () => {
  let read!: (text: string) => void;
  commands.fileRead.mockImplementation(() => new Promise<string>((r) => (read = r)));
  render(
    <>
      <Notices />
      <ConflictEditor repoId={1} path={HOSTILE_PATH} op="Merge" onClose={() => {}} />
      <ConfirmDialog />
    </>,
  );
  await settle();
  const editor = screen.getByRole("region", { name: `Resolve ${SHOWN_PATH}` });
  // While the file is read: the line and the disabled switch's tip.
  expect(within(editor).getByText(`Reading ${SHOWN_PATH}…`)).toBeTruthy();
  expect(within(editor).getByTitle(`Reading ${SHOWN_PATH}…`)).toBeTruthy();
  // The bar: the name and its tip.
  const name = within(editor).getByTitle(SHOWN_PATH);
  expect(name.textContent).toBe(SHOWN_PATH);
  await act(async () => read("x\n"));
  await settle();
  await settle();
  const box = screen.getByRole("textbox", { name: `Resolve ${SHOWN_PATH}` });
  expect(commands.fileRead).toHaveBeenCalledWith(1, HOSTILE_PATH);
  fireEvent.change(box, { target: { value: "y\n" } });
  commands.fileRead.mockResolvedValue("x\n");
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  await settle();
  expect(commands.fileWrite).toHaveBeenCalledWith(1, HOSTILE_PATH, "y\n", "x\n", expect.any(String));
  for (const el of [editor, ...editor.querySelectorAll("[title],[aria-label]")]) {
    expect(el.getAttribute("title") ?? "").not.toMatch(/[\u202E\u200B\n]/);
    expect(el.getAttribute("aria-label") ?? "").not.toMatch(/[\u202E\u200B\n]/);
  }
  expect(editor.textContent).not.toMatch(/[\u202E\u200B]/);
});

test("the notice of edits dropped by the editor names the path on one line, with its hidden characters as code points", async () => {
  commands.fileRead.mockResolvedValue("x\n");
  const editor = <ConflictEditor repoId={1} path={HOSTILE_PATH} op="Merge" onClose={() => {}} isConflicted={() => false} />;
  const { rerender } = render(
    <>
      <Notices />
      {editor}
    </>,
  );
  await settle();
  await settle();
  fireEvent.change(screen.getByRole("textbox", { name: `Resolve ${SHOWN_PATH}` }), { target: { value: "y\n" } });
  rerender(<Notices />);
  await settle();
  expect(screen.getByRole("alert").textContent).toContain(`Your unsaved edits to ${SHOWN_PATH} were dropped`);
});

test("the notice of drafts dropped by the working changes names the path on one line, with its hidden characters as code points", async () => {
  setDraft(1, HOSTILE_PATH, { base: "x\n", text: "y\n" });
  commands.status.mockResolvedValue(status());
  render(
    <>
      <Notices />
      <ChangesPanel repoId={1} />
    </>,
  );
  await settle();
  expect(screen.getByRole("alert").textContent).toContain(`Your unsaved edits to ${SHOWN_PATH} were dropped`);
});

test("a conflicted file's row shows its path's hidden characters as code points, and opens the path as listed", async () => {
  commands.status.mockResolvedValue(status({ in_progress: "Merge", conflicted: [HOSTILE_PATH] }));
  commands.fileRead.mockResolvedValue("x\n");
  render(<ChangesPanel repoId={1} />);
  await settle();
  const row = screen.getByTitle(`Resolve ${SHOWN_PATH}`);
  expect(row.textContent).toContain(SHOWN_PATH);
  fireEvent.click(row);
  await settle();
  await settle();
  expect(commands.fileRead).toHaveBeenCalledWith(1, HOSTILE_PATH);
});
