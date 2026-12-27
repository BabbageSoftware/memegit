/**
 * Tests of blame laid over a diff document (`blameLayout.ts`): blocks per commit within a
 * hunk, deleted lines without an owner, alternating shading, and the gutter's words made
 * safe and short.
 */
import { expect, test } from "vitest";
import type { Blame, BlameCommit } from "../../ipc/bindings";
import { entryText, layoutBlame, NOT_COMMITTED, shortAuthor } from "./blameLayout";
import type { LineMeta } from "./toDocument";

/** A commit owning lines, by its letter. */
function commit(letter: string, extra: Partial<BlameCommit> = {}): BlameCommit {
  return { oid: letter.repeat(40), author: `Author ${letter}`, email: "", time: 1_700_000_000, summary: `subject ${letter}`, uncommitted: false, ...extra };
}

/** Document lines: each a new-side number (null: deleted), the second hunk starting at index `hunkAt`. */
function meta(newNos: (number | null)[], hunkAt = -1): LineMeta[] {
  return newNos.map((n, i) => ({ kind: n === null ? "Del" : "Context", oldNo: i + 1, newNo: n, hunkStart: i === hunkAt, noNewline: false, hunk: i >= hunkAt && hunkAt >= 0 ? 1 : 0, line: i }));
}

test("consecutive lines of one commit are one block; a deleted line and a new hunk end a block", () => {
  // File lines 1–2 by a, 3 by b, 4–9 by a.
  const blame: Blame = {
    lines: 9,
    commits: [commit("a"), commit("b")],
    blocks: [
      { start: 1, lines: 2, commit: 0 },
      { start: 3, lines: 1, commit: 1 },
      { start: 4, lines: 6, commit: 0 },
    ],
  };
  // Shown: 1, 2, (deleted), 3, 4 | hunk break | 8, 9.
  const layout = layoutBlame(blame, meta([1, 2, null, 3, 4, 8, 9], 5));
  expect([...layout.blockOf]).toEqual([0, 0, -1, 1, 2, 3, 3]);
  expect(layout.blocks.map((b) => [b.first, b.last, b.commit.oid[0], b.parity])).toEqual([
    [0, 1, "a", 0],
    [3, 3, "b", 1],
    [4, 4, "a", 0],
    [5, 6, "a", 1],
  ]);
});

test("a deleted line between lines of one commit splits them", () => {
  const blame: Blame = { lines: 2, commits: [commit("a")], blocks: [{ start: 1, lines: 2, commit: 0 }] };
  const layout = layoutBlame(blame, meta([1, null, 2]));
  expect(layout.blocks).toHaveLength(2);
});

test("a gutter entry is the short id, a short name and the date, through oneLine", () => {
  const c = commit("a", { author: "Avery Quill\u202eHarlan" });
  const text = entryText(c);
  expect(text.startsWith("aaaaaaa ")).toBe(true);
  expect(text).not.toContain("\u202e");
  expect(text).toMatch(/ \d{4}-\d{2}-\d{2}$/);
  expect(entryText(commit("0", { uncommitted: true }))).toBe(NOT_COMMITTED);
  expect(shortAuthor("Brook Harlan")).toBe("Brook H.");
  expect(shortAuthor("Bartholomew-Maximilian")).toBe("Bartholomew-M…");
  expect(shortAuthor("  ")).toBe("");
});

test("20,000 lines are laid out in one pass", () => {
  const n = 20_000;
  const commits = Array.from({ length: 500 }, (_, i) => commit(String.fromCharCode(97 + (i % 26)), { oid: i.toString(16).padStart(40, "0") }));
  const blocks = Array.from({ length: n / 4 }, (_, i) => ({ start: i * 4 + 1, lines: 4, commit: i % 500 }));
  const started = performance.now();
  const layout = layoutBlame({ lines: n, commits, blocks }, meta(Array.from({ length: n }, (_, i) => i + 1)));
  expect(performance.now() - started).toBeLessThan(200);
  expect(layout.blocks).toHaveLength(n / 4);
  expect(layout.blockOf[n - 1]).toBe(n / 4 - 1);
});
