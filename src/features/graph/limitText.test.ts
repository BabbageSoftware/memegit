/**
 * Tests of what the interface says about the commit limit and the graph's scope
 * (`limitText.ts`): the end line, Mine with no rows, search counts and the fixed sentences.
 */
import { expect, test } from "vitest";
import { commitsHeading, endLine, NO_EMAIL, noneMine, olderThanLoaded, SCOPES, searchWhere, SHOWING_ALL } from "./limitText";

test("the end line names the scope and the commit limit", () => {
  expect(endLine("All", 1000)).toBe("Showing the newest 1,000 commits. Change the limit in Settings.");
  expect(endLine("CurrentBranch", 1000)).toBe("Showing the newest 1,000 commits of this branch. Change the limit in Settings.");
  expect(endLine("Mine", 1000)).toBe("Showing your commits among the newest 1,000. Change the limit in Settings.");
});

test("Mine with no rows says so, with the e-mail Git knows", () => {
  expect(noneMine(1000, true, "ana@example.com")).toBe("None of the newest 1,000 commits are yours. Git knows you as ana@example.com.");
  expect(noneMine(1000, false, "ana@example.com")).toBe("No commits here are yours. Git knows you as ana@example.com.");
  // The e-mail comes from the repository: it never adds a line or turns the text around.
  expect(noneMine(1000, false, "ana\n@x\u202e.com")).toBe("No commits here are yours. Git knows you as ana[U+000A]@x[U+202E].com.");
});

test("the search count names a scope that is not All, and the limit when the history was cut", () => {
  expect(searchWhere("CurrentBranch", false, 1000)).toBe(" in this branch");
  expect(searchWhere("Mine", false, 1000)).toBe(" in your commits");
  expect(searchWhere("CurrentBranch", true, 1000)).toBe(" in the newest 1,000 commits of this branch");
  expect(searchWhere("Mine", true, 1000)).toBe(" in your commits among the newest 1,000");
});

test("the fixed sentences and the chips", () => {
  expect(NO_EMAIL).toBe("Set user.email in Git to see your commits.");
  expect(SHOWING_ALL).toBe("Showing all commits to show this one.");
  expect(olderThanLoaded(1000)).toBe("That commit is older than the newest 1,000 commits loaded. Raise the limit in Settings to show it.");
  expect(SCOPES.map(({ scope, label }) => ({ scope, label }))).toEqual([
    { scope: "All", label: "All" },
    { scope: "CurrentBranch", label: "Current branch" },
    { scope: "Mine", label: "Mine" },
  ]);
});

test("the palette's Commits heading in each scope, cut or not", () => {
  const m = { truncated: false, capped: false, limit: 1000, searched: 400 };
  expect(commitsHeading({ ...m, scope: "All" })).toBe("Commits");
  expect(commitsHeading({ ...m, scope: "All", truncated: true })).toBe("Commits in the newest 400 commits");
  expect(commitsHeading({ ...m, scope: "All", truncated: true, capped: true })).toBe("Commits");
  expect(commitsHeading({ ...m, scope: "CurrentBranch" })).toBe("Commits in this branch");
  expect(commitsHeading({ ...m, scope: "CurrentBranch", truncated: true })).toBe("Commits in the newest 1,000 commits of this branch");
  expect(commitsHeading({ ...m, scope: "Mine" })).toBe("Your commits");
  expect(commitsHeading({ ...m, scope: "Mine", truncated: true })).toBe("Your commits among the newest 1,000");
});
