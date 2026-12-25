/**
 * Tests of which diff lines a selection or a hunk stands for (`selection.ts`).
 */
import { expect, test } from "vitest";
import { selectionForHunk, selectionFromRange } from "./selection";
import type { LineMeta } from "./toDocument";

/** Document lines from `[hunk, kind]` pairs, numbered within each hunk as `toDocument` does. */
function meta(lines: [number, LineMeta["kind"]][]): LineMeta[] {
  const seen = new Map<number, number>();
  return lines.map(([hunk, kind]) => {
    const line = seen.get(hunk) ?? 0;
    seen.set(hunk, line + 1);
    return { kind, oldNo: null, newNo: null, hunkStart: hunk > 0 && line === 0, noNewline: false, hunk, line };
  });
}

const doc = meta([
  [0, "Context"],
  [0, "Del"],
  [0, "Add"],
  [0, "Context"],
  [1, "Context"],
  [1, "Add"],
  [1, "Add"],
]);

test("selectionFromRange ignores context lines", () => {
  expect(selectionFromRange(doc, 0, 3)).toEqual([{ hunk: 0, lines: [1, 2] }]);
  expect(selectionFromRange(doc, 3, 4)).toEqual([]);
  expect(selectionFromRange(doc, 0, 0)).toEqual([]);
});

test("selectionFromRange spans hunks, in either direction, and clamps to the document", () => {
  expect(selectionFromRange(doc, 2, 6)).toEqual([
    { hunk: 0, lines: [2] },
    { hunk: 1, lines: [1, 2] },
  ]);
  expect(selectionFromRange(doc, 6, 2)).toEqual(selectionFromRange(doc, 2, 6));
  expect(selectionFromRange(doc, 5, 99)).toEqual([{ hunk: 1, lines: [1, 2] }]);
  expect(selectionFromRange(doc, -3, 1)).toEqual([{ hunk: 0, lines: [1] }]);
  expect(selectionFromRange([], 0, 5)).toEqual([]);
});

test("a hunk's selection is every changed line of that hunk, and nothing else", () => {
  expect(selectionForHunk(doc, 0)).toEqual([{ hunk: 0, lines: [1, 2] }]);
  expect(selectionForHunk(doc, 7)).toEqual([]);
});
