/**
 * Tests of the palette's fuzzy matcher (`match.ts`): case folding, word-start and
 * consecutive bonuses, the best alignment, ties, surrogate pairs and the query limit.
 */
import { expect, test } from "vitest";
import { fuzzyMatch, rankItems } from "./match";

const score = (q: string, t: string) => fuzzyMatch(q, t)!.score;
test("empty query matches everything with no ranges", () => expect(fuzzyMatch("", "x")).toEqual({ score: 0, ranges: [] }));
test("case-insensitive subsequence", () => {
  expect(fuzzyMatch("REB", "rebase")!.ranges).toEqual([[0, 3]]);
  expect(fuzzyMatch("rbx", "rebase")).toBeNull();
  expect(fuzzyMatch("ab", "ba")).toBeNull();
});
test("word starts rank above middles", () => expect(score("fb", "feature/bar")).toBeGreaterThan(score("fb", "fooba")));
test("consecutive characters rank above scattered ones", () => expect(score("reb", "rebase")).toBeGreaterThan(score("reb", "remote-branch")));
test("camel-case humps are word starts", () => expect(fuzzyMatch("cb", "CommitBox.tsx")!.ranges).toEqual([[0, 1], [6, 7]]));
test("the best alignment wins, not the first", () => expect(fuzzyMatch("bar", "foo/xbar/bar")!.ranges).toEqual([[9, 12]]));
test("ties keep input order; limit applies", () => {
  expect(rankItems("a", ["ba", "ca", "da"], (s) => s, 8).map((r) => r.item)).toEqual(["ba", "ca", "da"]);
  expect(rankItems("", Array.from({ length: 20 }, (_, i) => `x${i}`), (s) => s, 8)).toHaveLength(8);
});
test("ranges never split a surrogate pair and stay aligned after case folding", () => {  // Review Focus 3
  expect(fuzzyMatch("🎉l", "fix/🎉-launch")!.ranges).toEqual([[4, 6], [7, 8]]);
  expect(fuzzyMatch("ist", "İstanbul")!.ranges).toEqual([[0, 3]]);
  expect(fuzzyMatch("e", "cafe\u0301")!.ranges).toEqual([[3, 4]]);
});
test("a query over MAX_QUERY code points matches nothing", () => expect(fuzzyMatch("a".repeat(65), "a".repeat(100))).toBeNull());
