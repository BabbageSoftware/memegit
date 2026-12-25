/**
 * Tests of the run helpers (`run.ts`): a run from the core's answer, its ends, shortening,
 * comparing two runs and whether a run holds a merge.
 */
import { describe, expect, test } from "vitest";
import type { RunCommit } from "../../ipc/bindings";
import { far, holdsMerge, idsOf, oldest, runOf, sameRun, shorter, type Run } from "./run";

const oid = (c: string) => c.repeat(40);
const commit = (c: string, row: number, isMerge = false): RunCommit => ({ oid: oid(c), row, summary: `summary ${c}`, author: "ana", time: 0, is_merge: isMerge });
/** c (row 2), b (row 4), a (row 7): newest first. */
const three = [commit("c", 2), commit("b", 4), commit("a", 7)];

describe("runOf", () => {
  test("null for one commit, none, or an answer whose ends are not the anchor", () => {
    expect(runOf(oid("c"), { commits: [commit("c", 2)], capped: false })).toBeNull();
    expect(runOf(oid("c"), { commits: [], capped: false })).toBeNull();
    expect(runOf(oid("b"), { commits: three, capped: false })).toBeNull();
    expect(runOf(oid("z"), { commits: three, capped: false })).toBeNull();
  });

  test("a run with the anchor at either end, capped as answered", () => {
    expect(runOf(oid("c"), { commits: three, capped: true })).toEqual({ anchor: oid("c"), commits: three, capped: true });
    expect(runOf(oid("a"), { commits: three, capped: false })).toEqual({ anchor: oid("a"), commits: three, capped: false });
  });
});

describe("the ends", () => {
  const down: Run = { anchor: oid("c"), commits: three, capped: false };
  const up: Run = { anchor: oid("a"), commits: three, capped: false };

  test("far is the end that is not the anchor; oldest is the last", () => {
    expect(far(down).oid).toBe(oid("a"));
    expect(far(up).oid).toBe(oid("c"));
    expect(oldest(down).oid).toBe(oid("a"));
    expect(oldest(up).oid).toBe(oid("a"));
  });

  test("idsOf is newest first", () => {
    expect(idsOf(up)).toEqual([oid("c"), oid("b"), oid("a")]);
  });

  test("shorter takes the far end back by one, from 3 to 2 to null, from either side", () => {
    const d2 = shorter(down)!;
    expect(d2).toEqual({ anchor: oid("c"), commits: three.slice(0, 2), capped: false });
    expect(shorter(d2)).toBeNull();
    const u2 = shorter(up)!;
    expect(u2).toEqual({ anchor: oid("a"), commits: three.slice(1), capped: false });
    expect(shorter(u2)).toBeNull();
  });

  test("a shortened run is no longer capped", () => {
    expect(shorter({ ...down, capped: true })!.capped).toBe(false);
  });
});

describe("sameRun", () => {
  const run: Run = { anchor: oid("c"), commits: three, capped: false };

  test("the same anchor and ids, whatever the rows", () => {
    const moved = three.map((c) => ({ ...c, row: c.row + 10 }));
    expect(sameRun(run, { ...run, commits: moved })).toBe(true);
    expect(sameRun(null, null)).toBe(true);
  });

  test("another anchor, other ids, another length, or one side null: not the same", () => {
    expect(sameRun(run, { ...run, anchor: oid("a") })).toBe(false);
    expect(sameRun(run, { ...run, commits: [three[0], commit("x", 4), three[2]] })).toBe(false);
    expect(sameRun(run, { ...run, commits: three.slice(0, 2) })).toBe(false);
    expect(sameRun(run, null)).toBe(false);
    expect(sameRun(null, run)).toBe(false);
  });
});

test("holdsMerge says whether any commit of the run is a merge", () => {
  expect(holdsMerge({ anchor: oid("c"), commits: three, capped: false })).toBe(false);
  expect(holdsMerge({ anchor: oid("c"), commits: [three[0], commit("b", 4, true), three[2]], capped: false })).toBe(true);
});
