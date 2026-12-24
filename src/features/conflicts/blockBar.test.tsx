// The conflict editor with its real text editor (CodeMirror): the count, the arrows,
// F7, the block actions and the side-by-side view.
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { EditorView } from "@codemirror/view";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const commands = vi.hoisted(() => ({
  stepsList: vi.fn(() => Promise.resolve({ steps: [], target: { Nothing: { older: false } } })),
  undoCover: vi.fn(() => Promise.resolve({ undoable: true, reason: null })),
  fileRead: vi.fn(),
  mergeToolName: vi.fn(() => Promise.resolve(null)),
  fileWrite: vi.fn(),
  conflictMarkResolved: vi.fn(),
  conflictTake: vi.fn(),
  conflictSides: vi.fn(),
}));
const changed = vi.hoisted(() => ({ listeners: [] as ((e: { payload: unknown }) => void)[] }));
vi.mock("../../ipc/bindings", () => ({
  commands,
  events: {
    stepsChanged: { listen: () => Promise.resolve(() => {}) },
    repoChanged: {
      listen: (cb: (e: { payload: unknown }) => void) => {
        changed.listeners.push(cb);
        return Promise.resolve(() => (changed.listeners = changed.listeners.filter((l) => l !== cb)));
      },
    },
    repoGone: { listen: () => Promise.resolve(() => {}) },
  },
}));
vi.mock("../../measure/measure", () => ({ stageIfMeasuring: vi.fn(), stagedListPainted: vi.fn(), diffPainted: vi.fn() }));

// jsdom lays nothing out: CodeMirror measures text ranges when it scrolls to a block.
Range.prototype.getClientRects = () => [] as unknown as DOMRectList;
Range.prototype.getBoundingClientRect = () => new DOMRect();

import { ConfirmDialog } from "../confirm/ConfirmDialog";
import { clearNotices, Notices } from "../oplog/Notice";
import { ConflictEditor } from "./ConflictEditor";
import { resetConflictView } from "./conflictView";
import { clearDrafts } from "./drafts";

const TEXT = "top\n<<<<<<< HEAD\nmine\n=======\ntheirs\n>>>>>>> b\nmid\n<<<<<<< HEAD\nmine 2\n=======\ntheirs 2\n>>>>>>> b\nend\n";

const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));

beforeEach(() => {
  vi.clearAllMocks();
  changed.listeners = [];
  clearNotices();
  clearDrafts();
  resetConflictView();
  commands.fileRead.mockResolvedValue(TEXT);
  commands.conflictSides.mockResolvedValue({
    ours: { Text: "top\nmine\nmid\nmine 2\nend\n" },
    theirs: { Text: "top\ntheirs\nmid\ntheirs 2\nend\n" },
  });
});
afterEach(cleanup);

async function open(path = "a.txt", op: "Merge" | "Rebase" = "Merge") {
  const r = render(
    <>
      <Notices />
      <ConflictEditor repoId={1} path={path} op={op} onClose={() => {}} />
      <ConfirmDialog />
    </>,
  );
  await settle();
  // The editor's code loads once, on first use; the first test waits for it.
  await vi.waitFor(() => document.querySelector(".cm-editor") ?? screen.getByText(/cannot be edited here/), { timeout: 5000 });
  await settle();
  return r;
}

function result(): EditorView {
  const content = screen.getByRole("textbox", { name: "Resolve a.txt" });
  return EditorView.findFromDOM(content.closest(".cm-editor") as HTMLElement)!;
}
const cursorLine = () => {
  const v = result();
  return v.state.doc.lineAt(v.state.selection.main.head).number - 1;
};

test("the bar counts the blocks left; with none left Save and mark resolved is the default button", async () => {
  await open();
  const bar = document.querySelector("header") as HTMLElement;
  expect(within(bar).getByText("2 of 2 conflicts left")).toBeTruthy();
  const saveResolved = screen.getByRole("button", { name: "Save and mark resolved" });
  expect(saveResolved.className).not.toContain("border-accent");
  fireEvent.click(screen.getAllByRole("button", { name: "Take incoming change" })[0]);
  expect(within(bar).getByText("1 of 2 conflicts left")).toBeTruthy();
  expect(within(bar).getByText("unsaved edits")).toBeTruthy();
  expect(result().state.doc.toString()).toBe("top\ntheirs\nmid\n<<<<<<< HEAD\nmine 2\n=======\ntheirs 2\n>>>>>>> b\nend\n");
  fireEvent.click(screen.getByRole("button", { name: "Take both" }));
  expect(within(bar).getByText("No conflicts left")).toBeTruthy();
  expect(saveResolved.className).toContain("border-accent");
  expect((screen.getByRole("button", { name: "Next conflict" }) as HTMLButtonElement).disabled).toBe(true);
  // Undone, the block is back and counted.
  act(() => {
    result().contentDOM.dispatchEvent(new KeyboardEvent("keydown", { key: "z", ctrlKey: true, bubbles: true, cancelable: true }));
  });
  expect(within(bar).getByText("1 of 2 conflicts left")).toBeTruthy();
});

test("the arrows and F7 / Shift+F7 move to the next and previous block", async () => {
  await open();
  fireEvent.click(screen.getByRole("button", { name: "Next conflict" }));
  expect(cursorLine()).toBe(1);
  fireEvent.keyDown(screen.getByRole("region", { name: "Resolve a.txt" }), { key: "F7" });
  expect(cursorLine()).toBe(7);
  fireEvent.keyDown(screen.getByRole("region", { name: "Resolve a.txt" }), { key: "F7", shiftKey: true });
  expect(cursorLine()).toBe(1);
  fireEvent.click(screen.getByRole("button", { name: "Previous conflict" }));
  expect(cursorLine()).toBe(7);
});

test("side by side: the two sides load when first opened and never before; Take in a pane takes that side", async () => {
  await open();
  expect(commands.conflictSides).not.toHaveBeenCalled();
  const textSwitch = screen.getByRole("button", { name: "Text" });
  expect(textSwitch.getAttribute("aria-pressed")).toBe("true");
  // An edit made in the Text view is kept across the switch, with its undo.
  act(() => result().dispatch({ changes: { from: result().state.doc.length, insert: "typed" }, userEvent: "input.type" }));
  fireEvent.click(screen.getByRole("button", { name: "Side by side" }));
  await settle();
  await settle();
  expect(commands.conflictSides).toHaveBeenCalledTimes(1);
  expect(commands.conflictSides).toHaveBeenCalledWith(1, "a.txt");
  expect(result().state.doc.toString()).toBe(TEXT + "typed");
  const ours = screen.getByRole("region", { name: "Current branch" });
  const theirs = screen.getByRole("region", { name: "Incoming change" });
  expect(screen.getByRole("region", { name: "Result" })).toBeTruthy();
  expect(within(ours).getAllByRole("button", { name: /Take current branch, conflict/ }).map((b) => b.textContent)).toEqual(["Take ▸", "Take ▸"]);
  fireEvent.click(within(theirs).getAllByRole("button", { name: /Take incoming change, conflict/ })[1]);
  expect(result().state.doc.toString()).toBe("top\n<<<<<<< HEAD\nmine\n=======\ntheirs\n>>>>>>> b\nmid\ntheirs 2\nend\ntyped");
  expect(screen.getByText("1 of 2 conflicts left")).toBeTruthy();
  // The resolved block leaves the panes.
  expect(within(theirs).getAllByRole("button", { name: /Take incoming change, conflict/ })).toHaveLength(1);
  fireEvent.click(screen.getByRole("button", { name: "Text" }));
  fireEvent.click(screen.getByRole("button", { name: "Side by side" }));
  await settle();
  expect(commands.conflictSides).toHaveBeenCalledTimes(1);
});

test("the choice of view is kept for the session", async () => {
  await open();
  fireEvent.click(screen.getByRole("button", { name: "Side by side" }));
  await settle();
  cleanup();
  await open();
  expect(screen.getByRole("button", { name: "Side by side" }).getAttribute("aria-pressed")).toBe("true");
  expect(commands.conflictSides).toHaveBeenCalledTimes(2);
  expect(screen.getByRole("region", { name: "Current branch" })).toBeTruthy();
});

test("a side that deleted the file, or cannot be shown, says so in its pane", async () => {
  commands.conflictSides.mockResolvedValue({ ours: { Text: "top\nmine\n" }, theirs: "Absent" });
  await open();
  fireEvent.click(screen.getByRole("button", { name: "Side by side" }));
  await settle();
  expect(within(screen.getByRole("region", { name: "Incoming change" })).getByText("Deleted on this side.")).toBeTruthy();
  cleanup();
  commands.conflictSides.mockResolvedValue({ ours: { CannotShow: "It is a binary file on this side, so it cannot be shown as text." }, theirs: { Text: "x\n" } });
  await open();
  expect(within(screen.getByRole("region", { name: "Current branch" })).getByText(/binary file on this side/)).toBeTruthy();
});

test("the switch is disabled with its reason when the view cannot be offered", async () => {
  commands.conflictSides.mockResolvedValue({
    ours: { CannotShow: "It is too large to show on this side." },
    theirs: { CannotShow: "It is too large to show on this side." },
  });
  await open();
  fireEvent.click(screen.getByRole("button", { name: "Side by side" }));
  await settle();
  const side = screen.getByRole("button", { name: "Side by side" }) as HTMLButtonElement;
  expect(side.disabled).toBe(true);
  expect(side.title).toMatch(/Neither side can be shown as text/);
  expect(screen.getByRole("button", { name: "Text" }).getAttribute("aria-pressed")).toBe("true");
  expect(screen.queryByRole("region", { name: "Current branch" })).toBeNull();
  cleanup();
  commands.fileRead.mockRejectedValue({ kind: "Io", message: '"a.txt" is a binary file and cannot be edited as text.', detail: null });
  await open();
  const disabled = screen.getByRole("button", { name: "Side by side" }) as HTMLButtonElement;
  expect(disabled.disabled).toBe(true);
  expect(disabled.title).toMatch(/binary file/);
});

test("during a rebase the actions and the panes read with the rebase's words", async () => {
  await open("a.txt", "Rebase");
  expect(screen.getAllByRole("button", { name: "Take your commit" })).toHaveLength(2);
  fireEvent.click(screen.getByRole("button", { name: "Side by side" }));
  await settle();
  expect(screen.getByRole("region", { name: "Branch being rebased onto" })).toBeTruthy();
  expect(screen.getByRole("region", { name: "Your commit" })).toBeTruthy();
});

test("marker lines that cannot be read as blocks: the bar says so after the count", async () => {
  commands.fileRead.mockResolvedValue("<<<<<<< HEAD\na\n=======\nb\n>>>>>>> x\n>>>>>>> quoted\nmid\n<<<<<<< HEAD\nc\n=======\nd\n>>>>>>> x\n");
  await open();
  const bar = document.querySelector("header") as HTMLElement;
  expect(within(bar).getByText("1 of 1 conflict left")).toBeTruthy();
  expect(within(bar).getByText("Some conflict markers cannot be read as blocks. Resolve them by hand.")).toBeTruthy();
  // The block that reads two ways has no actions.
  expect(screen.getAllByRole("button", { name: "Take both" })).toHaveLength(1);
});

test("when the file is read again, the two sides are read again and the marks worked out again", async () => {
  await open();
  fireEvent.click(screen.getByRole("button", { name: "Side by side" }));
  await settle();
  expect(commands.conflictSides).toHaveBeenCalledTimes(1);
  commands.fileRead.mockResolvedValue("top\n<<<<<<< HEAD\nmine\n=======\ntheirs\n>>>>>>> b\nend\n");
  commands.conflictSides.mockResolvedValue({ ours: { Text: "top\nmine\nend\n" }, theirs: { Text: "top\ntheirs\nend\n" } });
  await act(async () => {
    for (const l of changed.listeners) l({ payload: { id: 1, scopes: ["Worktree"] } });
  });
  for (let i = 0; i < 4; i++) await settle();
  expect(commands.conflictSides).toHaveBeenCalledTimes(2);
  const ours = screen.getByRole("region", { name: "Current branch" });
  expect(within(ours).getAllByRole("button", { name: /Take current branch, conflict/ })).toHaveLength(1);
});

test("a mark follows an edit inside its block", async () => {
  await open();
  fireEvent.click(screen.getByRole("button", { name: "Side by side" }));
  await settle();
  const ours = screen.getByRole("region", { name: "Current branch" });
  expect(within(ours).getAllByRole("button", { name: /Take current branch, conflict/ })).toHaveLength(2);
  // "mine" (line 3) edited by hand: that part is no longer in the side.
  const v = result();
  act(() => v.dispatch({ changes: { from: v.state.doc.line(3).to, insert: " edited" }, userEvent: "input.type" }));
  await vi.waitFor(() => expect(within(ours).getAllByRole("button", { name: /Take current branch, conflict/ })).toHaveLength(1));
  expect(within(ours).getByRole("button", { name: /Take current branch, conflict 2/ })).toBeTruthy();
});

test("Save and mark resolved asks while any marker line is left, of any length the blocks are read in", async () => {
  // A block of nine-character markers, and a ten-character marker line in no block.
  for (const text of ["top\n<<<<<<<<< HEAD\nmine\n=========\ntheirs\n>>>>>>>>> b\nend\n", "Title\n==========\nbody\n"]) {
    commands.fileRead.mockResolvedValue(text);
    await open();
    fireEvent.click(screen.getByRole("button", { name: "Save and mark resolved" }));
    await settle();
    expect(screen.getByText("Mark a.txt resolved with conflict markers in it?")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    await settle();
    expect(commands.fileWrite).not.toHaveBeenCalled();
    cleanup();
  }
});

test("with no block left but marker lines that cannot be read as blocks, Save and mark resolved is not the default button", async () => {
  commands.fileRead.mockResolvedValue("top\n>>>>>>> quoted\nend\n");
  await open();
  expect(within(document.querySelector("header") as HTMLElement).getByText(/cannot be read as blocks/)).toBeTruthy();
  expect(screen.getByRole("button", { name: "Save and mark resolved" }).className).not.toContain("border-accent");
});

test("an index change that leaves the file's text the same reads the two sides again", async () => {
  const indexChanged = () =>
    act(async () => {
      for (const l of changed.listeners) l({ payload: { id: 1, scopes: ["Index"] } });
    });
  await open();
  fireEvent.click(screen.getByRole("button", { name: "Side by side" }));
  await settle();
  expect(commands.conflictSides).toHaveBeenCalledTimes(1);
  commands.conflictSides.mockResolvedValue({ ours: { Text: "top\nmine now\nmid\nmine 2\nend\n" }, theirs: { Text: "top\ntheirs\nmid\ntheirs 2\nend\n" } });
  await indexChanged();
  for (let i = 0; i < 4; i++) await settle();
  expect(commands.conflictSides).toHaveBeenCalledTimes(2);
  expect(within(screen.getByRole("region", { name: "Current branch" })).getByText("mine now")).toBeTruthy();
  // Changed while the text view is shown: read again when the sides are next shown.
  fireEvent.click(screen.getByRole("button", { name: "Text" }));
  await indexChanged();
  for (let i = 0; i < 4; i++) await settle();
  expect(commands.conflictSides).toHaveBeenCalledTimes(2);
  fireEvent.click(screen.getByRole("button", { name: "Side by side" }));
  await settle();
  expect(commands.conflictSides).toHaveBeenCalledTimes(3);
});
