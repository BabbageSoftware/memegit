// The conflict editor's `Open in TOOL`: shown only when Git's settings name a merge tool,
// the question over unsaved edits, `Waiting for TOOL…` with `Stop`, and the re-read after.
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { useEffect, useImperativeHandle, useRef, type Ref } from "react";
import { beforeAll, afterEach, beforeEach, expect, test, vi } from "vitest";

const commands = await vi.hoisted(async () => ({
  stepsList: (await import("../../test/steps")).stepsStandIns().stepsList,
  undoCover: (await import("../../test/steps")).stepsStandIns().undoCover,
  fileRead: vi.fn(),
  fileWrite: vi.fn(),
  conflictMarkResolved: vi.fn(),
  conflictTake: vi.fn(),
  conflictSides: vi.fn(),
  mergeToolName: vi.fn(),
  conflictMergeTool: vi.fn(),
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
  handle: Ref<{ text(): string; saved(text: string): void; lines(): string[] }>;
};
vi.mock("../diff/DiffEditor", () => ({
  default: () => null,
  SidePanes: () => <div role="region" aria-label="Current branch" />,
  TextEditor: function StandIn({ initial, base, label, onDirty, onUnmount, handle }: StandInProps) {
    const baseNow = useRef(base);
    const textNow = useRef(initial);
    useImperativeHandle(handle, () => ({
      text: () => textNow.current,
      lines: () => textNow.current.split("\n"),
      saved: (text: string) => {
        baseNow.current = text;
        onDirty(textNow.current !== text);
      },
    }));
    useEffect(() => () => onUnmount?.(textNow.current), []);
    return (
      <textarea
        aria-label={label}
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
import { ConfirmDialog } from "../confirm/ConfirmDialog";
import { clearNotices, Notices } from "../oplog/Notice";
import { ConflictEditor } from "./ConflictEditor";
import { resetConflictView } from "./conflictView";
import { clearDrafts } from "./drafts";
import { loadEditor } from "../diff/editorChunk";
import { runWrite } from "../layout/writeGate";

// The editor's code (its chunk) is loaded once, before the first editor opens.
beforeAll(() => loadEditor());

const TEXT = "<<<<<<< HEAD\nmine\n=======\ntheirs\n>>>>>>> feat\n";
const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));

beforeEach(() => {
  vi.clearAllMocks();
  listeners.map.clear();
  clearNotices();
  clearDrafts();
  resetConflictView();
  commands.fileRead.mockResolvedValue(TEXT);
  commands.mergeToolName.mockResolvedValue("opendiff");
  commands.conflictSides.mockResolvedValue({ ours: { Text: "mine\n" }, theirs: { Text: "theirs\n" } });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

async function open(op: "Merge" | "Rebase" = "Merge") {
  render(
    <>
      <Notices />
      <ConflictEditor repoId={1} path="a.txt" op={op} onClose={() => {}} />
      <ConfirmDialog />
    </>,
  );
  await settle();
  await settle();
}

const bar = () => document.querySelector("header") as HTMLElement;

/** A merge tool run the test ends: `finish` resolves it, `fail` rejects it. */
function pendingRun() {
  let finish: (v: "Resolved" | "Left") => void = () => {};
  let fail: (e: unknown) => void = () => {};
  commands.conflictMergeTool.mockReturnValue(
    new Promise((resolve, reject) => {
      finish = resolve;
      fail = reject;
    }),
  );
  return { finish: (v: "Resolved" | "Left") => finish(v), fail: (e: unknown) => fail(e) };
}

/** Git and the tool changed the file: the core says so, and the editor reads it again. */
function changedOnDisk(text: string) {
  commands.fileRead.mockResolvedValue(text);
  for (const l of listeners.map.get("changed") ?? []) l({ payload: { id: 1, scopes: ["Worktree", "Index"] } });
}

test("with no merge tool in Git's settings there is no Open in button", async () => {
  commands.mergeToolName.mockResolvedValue(null);
  await open();
  expect(commands.mergeToolName).toHaveBeenCalledWith(1);
  expect(within(bar()).queryByRole("button", { name: /^Open in/ })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Side by side" }));
  await settle();
  expect(within(bar()).queryByRole("button", { name: /^Open in/ })).toBeNull();
});

test("the button's title says which side the tool's LOCAL and REMOTE are, in the editor's words (B188)", async () => {
  await open("Rebase");
  expect(within(bar()).getByRole("button", { name: "Open in opendiff" }).title).toBe(
    "Runs git mergetool on a.txt only. In the tool, LOCAL is “Branch being rebased onto” and REMOTE is “Your commit”.",
  );
  cleanup();
  await open("Merge");
  expect(within(bar()).getByRole("button", { name: "Open in opendiff" }).title).toBe(
    "Runs git mergetool on a.txt only. In the tool, LOCAL is “Current branch” and REMOTE is “Incoming change”.",
  );
});

test("Open in TOOL runs the tool on the file, waits with Stop, and reads the file again after", async () => {
  await open();
  const run = pendingRun();
  fireEvent.click(within(bar()).getByRole("button", { name: "Open in opendiff" }));
  await settle();
  expect(commands.conflictMergeTool).toHaveBeenCalledWith(1, "a.txt", "opendiff", expect.any(String));
  expect(within(bar()).getByText("Waiting for opendiff…")).toBeTruthy();
  expect(within(bar()).queryByRole("button", { name: "Open in opendiff" })).toBeNull();
  // No other write while the tool is open, and the reason reads as a sentence.
  const save = screen.getByRole("button", { name: "Save and mark resolved" }) as HTMLButtonElement;
  expect(save.disabled).toBe(true);
  expect(save.title).toBe("Wait for “Editing a.txt in opendiff” to finish");
  expect((screen.getByRole("button", { name: /^Take current branch$/i }) as HTMLButtonElement).disabled).toBe(true);

  changedOnDisk("resolved\n");
  run.finish("Resolved");
  await settle();
  await settle();
  expect(within(bar()).queryByText("Waiting for opendiff…")).toBeNull();
  // The editor closes once the file is no longer conflicted: the result is the app's ordinary notice.
  const { notifications } = await import("../notify/store");
  expect(notifications().some((n) => n.kind === "info" && n.message === "opendiff closed. Git marked a.txt resolved.")).toBe(true);
  expect((screen.getByRole("textbox", { name: "Resolve a.txt" }) as HTMLTextAreaElement).value).toBe("resolved\n");
});

test("a tool closed without resolving leaves the file conflicted, and says so", async () => {
  await open();
  commands.conflictMergeTool.mockResolvedValue("Left");
  fireEvent.click(within(bar()).getByRole("button", { name: "Open in opendiff" }));
  await settle();
  expect(screen.getByText("opendiff closed without resolving a.txt; it still has conflicts.")).toBeTruthy();
});

test("Stop ends the tool the app started and nothing more", async () => {
  await open();
  const run = pendingRun();
  fireEvent.click(within(bar()).getByRole("button", { name: "Open in opendiff" }));
  await settle();
  const opId = commands.conflictMergeTool.mock.calls[0][3];
  fireEvent.click(within(bar()).getByRole("button", { name: "Stop" }));
  expect(commands.opCancel).toHaveBeenCalledWith(opId);
  await settle();
  // While it stops, the design's words: Stop, not to be pressed again.
  expect((within(bar()).getByRole("button", { name: "Stop" }) as HTMLButtonElement).disabled).toBe(true);
  expect(screen.queryByText(/Stopping/)).toBeNull();
  expect(commands.conflictMarkResolved).not.toHaveBeenCalled();
  run.fail({ kind: "Cancelled", message: "The Git command was cancelled.", detail: null });
  await settle();
  expect(screen.getByText("opendiff was stopped. a.txt is as opendiff left it, still conflicted.")).toBeTruthy();
  // A cancellation the person asked for is not shown as a failure.
  expect(screen.queryByRole("alert")).toBeNull();
  expect(within(bar()).getByRole("button", { name: "Open in opendiff" })).toBeTruthy();
});

test("a tool that cannot be started is told in the app's words", async () => {
  await open();
  commands.conflictMergeTool.mockRejectedValue({ kind: "GitFailed", message: "opendiff could not be started.", detail: null });
  fireEvent.click(within(bar()).getByRole("button", { name: "Open in opendiff" }));
  await settle();
  expect(screen.getByRole("alert").textContent).toContain("opendiff could not be started.");
});

test("with unsaved edits the app asks before opening the tool", async () => {
  await open();
  fireEvent.change(screen.getByRole("textbox", { name: "Resolve a.txt" }), { target: { value: "my edit\n" } });
  commands.conflictMergeTool.mockResolvedValue("Left");
  fireEvent.click(within(bar()).getByRole("button", { name: "Open in opendiff" }));
  await settle();
  const dialog = screen.getByRole("alertdialog");
  expect(dialog.textContent).toContain("Open a.txt in opendiff without your unsaved edits?");
  expect(dialog.textContent).toContain("The tool does not see your unsaved edits. If it resolves the file, they are lost.");
  expect(dialog.textContent).not.toContain("stay in this editor");
  fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  await settle();
  expect(commands.conflictMergeTool).not.toHaveBeenCalled();

  fireEvent.click(within(bar()).getByRole("button", { name: "Open in opendiff" }));
  await settle();
  passArming();
  fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Open in opendiff" }));
  await settle();
  expect(commands.conflictMergeTool).toHaveBeenCalledTimes(1);
});

test("the button is in the bar in the side-by-side view too", async () => {
  await open();
  fireEvent.click(screen.getByRole("button", { name: "Side by side" }));
  await settle();
  await settle();
  expect(screen.getByRole("region", { name: "Current branch" })).toBeTruthy();
  expect(within(bar()).getByRole("button", { name: "Open in opendiff" })).toBeTruthy();
});

test("the note about a tool run goes when the file is read again with other text", async () => {
  await open();
  commands.conflictMergeTool.mockResolvedValue("Left");
  fireEvent.click(within(bar()).getByRole("button", { name: "Open in opendiff" }));
  await settle();
  await settle();
  const note = "opendiff closed without resolving a.txt; it still has conflicts.";
  expect(screen.getByText(note)).toBeTruthy();
  changedOnDisk("someone else's text\n");
  await settle();
  expect(screen.queryByText(note)).toBeNull();
});

test("the button names the tool the settings name now: after a run the name is read again", async () => {
  await open();
  commands.mergeToolName.mockResolvedValue("meld");
  commands.conflictMergeTool.mockRejectedValue({
    kind: "GitFailed",
    message: "Your Git settings now name meld as the merge tool. Open the file in meld to use it.",
    detail: null,
  });
  fireEvent.click(within(bar()).getByRole("button", { name: "Open in opendiff" }));
  await settle();
  await settle();
  // The core compares the name the button showed; it ran nothing.
  expect(commands.conflictMergeTool).toHaveBeenCalledWith(1, "a.txt", "opendiff", expect.any(String));
  expect(screen.getByRole("alert").textContent).toContain("now name meld");
  expect(within(bar()).getByRole("button", { name: "Open in meld" })).toBeTruthy();
});

test("while another write runs, the button's tip names it on one line, with its hidden characters as code points", async () => {
  await open();
  let finish!: () => void;
  void runWrite(1, "Staging a\u202Eb\u200B\n.txt", () => new Promise<null>((r) => (finish = () => r(null))));
  await settle();
  const button = within(bar()).getByRole("button", { name: "Open in opendiff" }) as HTMLButtonElement;
  expect(button.disabled).toBe(true);
  expect(button.title).toBe("Wait for “Staging a[U+202E]b[U+200B][U+000A].txt” to finish");
  await act(async () => finish());
});
