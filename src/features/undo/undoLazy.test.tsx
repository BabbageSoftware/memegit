/**
 * The app's undo layer (`undoRequests.tsx`), whose dialog is its own chunk: when that chunk
 * does not load, nothing is undone, the failure is told once, and the next request tries again.
 */
import { act, cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);
const shown = vi.hoisted(() => [] as { message: string }[]);
vi.mock("../oplog/Notice", async (actual) => ({
  ...(await actual<typeof import("../oplog/Notice")>()),
  notifyError: (e: { message: string }) => shown.push(e),
}));
// The dialog's chunk: fails while `chunk.fails` is set.
const chunk = vi.hoisted(() => ({ fails: true, loads: 0 }));
vi.mock("./UndoDialog", async (importOriginal) => {
  chunk.loads++;
  if (chunk.fails) throw new Error("chunk gone");
  return importOriginal();
});

import { commands, resetBindings } from "../../test/bindings";
import { DIALOG_NOT_LOADED } from "../layout/lazyDialog";
import { requestUndo } from "../steps/store";
import { UndoLayer } from "./undoRequests";

const PLAN = {
  step: 7,
  title: "Undo: Discard 3 files",
  lines: [{ text: "Puts the staging area back as it was.", paths: [] }],
  commands: ["GitPerseus puts the saved staging area in place"],
  refusal: null,
};

const settle = async () => {
  for (let i = 0; i < 5; i++) await act(async () => new Promise((r) => setTimeout(r, 0)));
};

beforeEach(() => {
  resetBindings();
  shown.length = 0;
  commands.undoPlan.mockResolvedValue(PLAN);
});
afterEach(cleanup);

test("an undo whose dialog does not load undoes nothing and is told once; the next Cmd-Z loads it again", async () => {
  render(<UndoLayer activeId={4} />);
  await settle();

  act(() => requestUndo(4));
  await settle();
  expect(commands.undoPlan).toHaveBeenCalledTimes(1);
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(shown.filter((e) => e.message === DIALOG_NOT_LOADED)).toHaveLength(1);
  expect(commands.undoRun).not.toHaveBeenCalled();

  chunk.fails = false;
  const loadsBefore = chunk.loads;
  act(() => requestUndo(4));
  await settle();
  expect(commands.undoPlan).toHaveBeenCalledTimes(2);
  expect(chunk.loads).toBeGreaterThan(loadsBefore);
  const dialog = await screen.findByRole("dialog");
  expect(within(dialog).getByRole("button", { name: "Undo" })).toBeTruthy();
  expect(commands.undoRun).not.toHaveBeenCalled();
  expect(shown.filter((e) => e.message === DIALOG_NOT_LOADED)).toHaveLength(1);
});
