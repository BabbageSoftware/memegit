/**
 * Tests of the working row's rules (`shown.ts`): when the row is in the layout, and when the
 * selection leaves the working changes for HEAD's commit.
 */
import { describe, expect, test } from "vitest";
import { leavesForHead, rowShown, type RowFacts } from "./shown";

/** A clean, idle tree with a commit selected and nothing dragged: the row has nothing to say. */
const QUIET: RowFacts = { statusRead: true, files: 0, operation: false, dragOffers: false, nothingSelected: false };
const HEAD = "a".repeat(40);

describe("rowShown", () => {
  test("not shown while there is nothing to say", () => {
    expect(rowShown(QUIET)).toBe(false);
  });

  test("each line of the rule alone shows it", () => {
    expect(rowShown({ ...QUIET, files: 1 })).toBe(true);
    expect(rowShown({ ...QUIET, operation: true })).toBe(true);
    expect(rowShown({ ...QUIET, dragOffers: true })).toBe(true);
    expect(rowShown({ ...QUIET, nothingSelected: true })).toBe(true);
  });

  test("lines in pairs show it", () => {
    const lines: Partial<RowFacts>[] = [{ files: 3 }, { operation: true }, { dragOffers: true }, { nothingSelected: true }];
    for (const a of lines) for (const b of lines) expect(rowShown({ ...QUIET, ...a, ...b })).toBe(true);
  });

  test("nothing is shown before the first status, whatever else holds", () => {
    const before = { ...QUIET, statusRead: false };
    expect(rowShown(before)).toBe(false);
    expect(rowShown({ ...before, nothingSelected: true })).toBe(false);
    expect(rowShown({ ...before, dragOffers: true })).toBe(false);
    expect(rowShown({ ...before, files: 2, operation: true, dragOffers: true, nothingSelected: true })).toBe(false);
  });
});

describe("leavesForHead", () => {
  /** Clean, idle, nothing selected: the selection may leave the working changes. */
  const REST: RowFacts = { ...QUIET, nothingSelected: true };
  const MOMENTS = ["firstStatus", "becameClean", "committed", "dropped"] as const;

  test("true at each of the four moments with a clean, idle tree, nothing selected and a HEAD commit", () => {
    for (const m of MOMENTS) expect(leavesForHead(REST, m, HEAD)).toBe(true);
  });

  test("a drag does not keep the selection on the working changes", () => {
    for (const m of MOMENTS) expect(leavesForHead({ ...REST, dragOffers: true }, m, HEAD)).toBe(true);
  });

  test("false with files, an operation, a selection, no commits, or before the first status", () => {
    for (const m of MOMENTS) {
      expect(leavesForHead({ ...REST, files: 1 }, m, HEAD)).toBe(false);
      expect(leavesForHead({ ...REST, operation: true }, m, HEAD)).toBe(false);
      expect(leavesForHead({ ...REST, nothingSelected: false }, m, HEAD)).toBe(false);
      expect(leavesForHead(REST, m, null)).toBe(false);
      expect(leavesForHead({ ...REST, statusRead: false }, m, HEAD)).toBe(false);
    }
  });

  test("dropped: the graph dropped the selection; HEAD's commit on a clean, idle tree, else none", () => {
    // The caller passes the facts as they are once the drop has taken the selection away.
    expect(leavesForHead(REST, "dropped", HEAD)).toBe(true);
    expect(leavesForHead({ ...REST, files: 2 }, "dropped", HEAD)).toBe(false);
    expect(leavesForHead({ ...REST, operation: true }, "dropped", HEAD)).toBe(false);
    expect(leavesForHead(REST, "dropped", null)).toBe(false);
  });

  test("false at any other moment", () => {
    expect(leavesForHead(REST, "hover" as never, HEAD)).toBe(false);
  });
});
