/**
 * The quiet answers of the steps store's commands, written once: no steps, nothing to
 * undo, every write can be undone. `resetBindings()` (./bindings) answers with them, and
 * the tests with their own stand-in commands spread `stepsStandIns()` into theirs:
 *
 *   const commands = await vi.hoisted(async () => ({
 *     ...(await import("../../test/steps")).stepsStandIns(),
 *     status: vi.fn(),
 *   }));
 *
 * Each call gives fresh objects, so a test that changes an answer changes only its own.
 */
import { vi } from "vitest";

/** `stepsList`: no steps, nothing to undo. */
export const quietSteps = () => ({ steps: [], target: { Nothing: { older: false } } });

/** `undoPlan`: no step, refused with the sentence for an empty list. */
export const quietUndoPlan = () => ({ step: null, title: null, lines: [], commands: [], refusal: "Nothing to undo in this repository." });

/** `undoCover`: every write can be undone. */
export const quietUndoCover = () => ({ undoable: true, reason: null });

/**
 * The steps store's commands as `vi.fn` stand-ins, each answering quietly. `stepsList`
 * takes the tab's id and answers `unknown`, so a test can set any list of its own.
 */
export function stepsStandIns() {
  return {
    stepsList: vi.fn((_id: number): Promise<unknown> => Promise.resolve(quietSteps())),
    undoPlan: vi.fn(() => Promise.resolve(quietUndoPlan())),
    undoRun: vi.fn(() => Promise.resolve(null)),
    undoCover: vi.fn(() => Promise.resolve(quietUndoCover())),
  };
}
