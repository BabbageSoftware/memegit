/**
 * The conflict editor in its own chunk: the working changes do not load its code; opening a
 * conflicted file before that code is in shows the editor once it arrives; a failed load is
 * told once, in the editor's own words, closes the editor and the next open loads again; once the code
 * is in (the background load after the first frame) the editor opens at once. Its chunk and
 * the automatic resolution's chunk (`autoState.ts`) do not load each other.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);
vi.mock("../../measure/measure", () => ({ stageIfMeasuring: vi.fn(), stagedListPainted: vi.fn() }));
// The editors' chunk (CodeMirror) is not this test's: it never arrives.
vi.mock("../diff/editorChunk", () => ({
  loadedEditor: () => null,
  loadEditor: () => new Promise(() => {}),
  LazyWorkbench: () => null,
  LazyDiffEditor: () => null,
}));
const shown = vi.hoisted(() => [] as { message: string }[]);
vi.mock("../oplog/Notice", async (actual) => ({
  ...(await actual<typeof import("../oplog/Notice")>()),
  notifyError: (e: { message: string }) => shown.push(e),
}));
// The conflict editor's chunk: fails while `editor.fails` is set; each load counted.
const editor = vi.hoisted(() => ({ fails: false, loads: 0 }));
vi.mock("./ConflictEditor", async (importOriginal) => {
  editor.loads++;
  if (editor.fails) throw new Error("chunk gone");
  return importOriginal();
});
// The automatic resolution's chunk, each load counted.
const auto = vi.hoisted(() => ({ loads: 0 }));
vi.mock("./autoResolve", async (importOriginal) => {
  auto.loads++;
  return importOriginal();
});

import { commands, resetBindings } from "../../test/bindings";
import { ChangesPanel } from "../changes/ChangesPanel";
import { loadDialogs } from "../layout/lazyDialog";
import { ConflictBanner } from "./ConflictBanner";

const settle = async () => {
  for (let i = 0; i < 5; i++) await act(async () => new Promise((r) => setTimeout(r, 0)));
};

/** The editor's own sentence for its code not loading (`ConflictEditor.tsx`). */
const EDITOR_NOT_LOADED = "The editor could not be loaded.";

const CONFLICTED = { staged: [], unstaged: [], conflicted: ["a.txt"], in_progress: "Merge" };

beforeEach(() => {
  resetBindings();
  shown.length = 0;
  commands.status.mockResolvedValue(CONFLICTED);
  commands.fileRead.mockResolvedValue("<<<<<<< HEAD\na\n=======\nb\n>>>>>>> x\n");
  commands.conflictAutoResolved.mockResolvedValue([]);
});
afterEach(cleanup);

function openConflicted() {
  const list = screen.getByRole("list", { name: "Conflicted files" });
  fireEvent.click(within(list).getByTitle("Resolve a.txt"));
}

// The tests run in order: the editor's code is in from the third on.

test("the working changes and the conflict banner do not load the conflict editor's code", async () => {
  expect(editor.loads).toBe(0);
  render(
    <>
      <ConflictBanner repoId={1} />
      <ChangesPanel repoId={1} />
    </>,
  );
  await settle();
  expect(screen.getByRole("list", { name: "Conflicted files" })).toBeTruthy();
  expect(editor.loads).toBe(0);
});

test("an editor whose code does not load is told once, in the editor's words, and closes; the next open loads it, and not the automatic resolution's code", async () => {
  editor.fails = true;
  render(<ChangesPanel repoId={1} />);
  await settle();
  openConflicted();
  await settle();
  expect(editor.loads).toBe(1);
  expect(shown.map((e) => e.message)).toEqual([EDITOR_NOT_LOADED]);
  expect(screen.queryByRole("region", { name: "Resolve a.txt" })).toBeNull();
  expect(commands.fileRead).not.toHaveBeenCalled();

  editor.fails = false;
  const autoLoads = auto.loads;
  openConflicted();
  // Before the code is in: nothing in its place yet, as for every dialog in its own chunk.
  expect(screen.queryByRole("region", { name: "Resolve a.txt" })).toBeNull();
  expect(await screen.findByRole("region", { name: "Resolve a.txt" })).toBeTruthy();
  expect(editor.loads).toBe(2);
  expect(commands.fileRead).toHaveBeenCalledWith(1, "a.txt");
  expect(shown.map((e) => e.message)).toEqual([EDITOR_NOT_LOADED]);
  // No file of this repository was resolved automatically: that code stays where it is.
  expect(auto.loads).toBe(autoLoads);
});

test("once the background load has brought the code in, the editor opens at once", async () => {
  await loadDialogs();
  render(<ChangesPanel repoId={1} />);
  await settle();
  openConflicted();
  expect(screen.getByRole("region", { name: "Resolve a.txt" })).toBeTruthy();
  expect(editor.loads).toBe(2);
});
