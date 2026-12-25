/**
 * Tests of a selected run's details (`RunDetails.tsx`): the heading, one line per commit, what
 * can be copied, the cap's sentence, and nothing more.
 */
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { RunCommit } from "../../ipc/bindings";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);

import type { Run } from "../graph/run";
import { RunDetails } from "./RunDetails";

afterEach(cleanup);

const commit = (c: string, summary: string, author: string, time: number): RunCommit => ({ oid: c.repeat(40), row: 0, summary, author, time, is_merge: false });
const DAY = 86_400;
/** Newest first, as the core answers. */
const run: Run = {
  anchor: "c".repeat(40),
  commits: [commit("c", "Fix typo", "Ana", 3 * DAY), commit("b", "Add export", "Bo", 2 * DAY), commit("a", "Parse dates", "Cy", DAY)],
  capped: false,
};
const formatted = (seconds: number) => new Date(seconds * 1000).toLocaleString("en", { dateStyle: "medium", timeStyle: "short" });

test("a heading says how many commits; a line for each, newest first: 7 characters of the id, the summary, the author and the date", () => {
  render(<RunDetails run={run} />);
  expect(screen.getByRole("heading", { name: "3 commits selected" })).toBeTruthy();
  const lines = within(screen.getByRole("list")).getAllByRole("listitem");
  expect(lines.map((l) => l.textContent)).toEqual([
    `cccccccFix typoAna · ${formatted(3 * DAY)}`,
    `bbbbbbbAdd exportBo · ${formatted(2 * DAY)}`,
    `aaaaaaaParse datesCy · ${formatted(DAY)}`,
  ]);
  expect(within(lines[0]).getByText("ccccccc").className).toContain("font-mono");
});

test("ids and summaries can be copied", () => {
  render(<RunDetails run={run} />);
  for (const text of ["ccccccc", "Fix typo", "aaaaaaa", "Parse dates"]) expect(screen.getByText(text).classList).toContain("select-text");
});

test("the capped sentence shows only when the run stopped at the most commits a run holds", () => {
  render(<RunDetails run={run} />);
  expect(screen.queryByText("A selection holds at most 200 commits.")).toBeNull();
  cleanup();
  render(<RunDetails run={{ ...run, capped: true }} />);
  expect(screen.getByText("A selection holds at most 200 commits.")).toBeTruthy();
});

test("it holds the heading and the list, and nothing else: no diff, no file list", () => {
  render(<RunDetails run={run} />);
  const panel = screen.getByRole("region", { name: "3 commits selected" });
  expect([...panel.children].map((c) => c.tagName)).toEqual(["HEADER", "UL"]);
  expect([...panel.children[0].children].map((c) => c.tagName)).toEqual(["H2"]);
  expect(within(panel).getAllByRole("listitem")).toHaveLength(3);
  expect(within(panel).queryByRole("button")).toBeNull();
});

test("a commit's summary and author show hidden characters and line breaks as code points, on one line", () => {
  render(<RunDetails run={{ ...run, commits: [commit("c", "Fi\u202Ex\u200B\n", "A\u202Ena\n", DAY)] }} />);
  const line = within(screen.getByRole("list")).getByRole("listitem");
  expect(line.textContent).toBe(`cccccccFi[U+202E]x[U+200B][U+000A]A[U+202E]na[U+000A] · ${formatted(DAY)}`);
});
