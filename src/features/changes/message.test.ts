/**
 * `splitMessage` and `joinMessage`: how a whole message becomes the commit box's summary and
 * description, and that joining them again gives what Git would record.
 */
import { expect, test } from "vitest";
import { joinMessage, splitMessage } from "./message";

test("joinMessage puts a blank line between the summary and a description that is not blank", () => {
  expect(joinMessage("Fix it", "")).toBe("Fix it");
  expect(joinMessage("Fix it", "Because.\n\nMore.")).toBe("Fix it\n\nBecause.\n\nMore.");
  expect(joinMessage("Fix it", "  \n ")).toBe("Fix it");
});

test("splitMessage splits at the first line, dropping the blank lines between", () => {
  expect(splitMessage("Fix it")).toEqual({ summary: "Fix it", description: "" });
  expect(splitMessage("Fix it\n\nBecause.\n\nMore.")).toEqual({ summary: "Fix it", description: "Because.\n\nMore." });
  expect(splitMessage("Fix it\nsecond line")).toEqual({ summary: "Fix it", description: "second line" });
  expect(splitMessage("")).toEqual({ summary: "", description: "" });
  expect(splitMessage("\n  \nFix it\n\nBecause.")).toEqual({ summary: "Fix it", description: "Because." });
});

test("splitMessage drops trailing spaces and trailing blank lines, and keeps the description's indentation", () => {
  expect(splitMessage("Fix it  \n\nBecause.  \n\n")).toEqual({ summary: "Fix it", description: "Because." });
  expect(splitMessage("Fix it\n\n  - one\n  - two\n")).toEqual({ summary: "Fix it", description: "  - one\n  - two" });
  expect(splitMessage("Fix it\n\n\n\nBecause.")).toEqual({ summary: "Fix it", description: "Because." });
});

/**
 * What `git commit` records for `message` with its default cleanup (`strip`), without
 * the final newline: trailing whitespace of each line removed, leading and trailing
 * blank lines dropped, runs of blank lines made one. (No message here has a `#` line.)
 */
function gitRecords(message: string): string {
  const lines = message.split("\n").map((l) => l.trimEnd());
  const kept: string[] = [];
  for (const line of lines) {
    if (line === "" && (kept.length === 0 || kept[kept.length - 1] === "")) continue;
    kept.push(line);
  }
  while (kept.length > 0 && kept[kept.length - 1] === "") kept.pop();
  return kept.join("\n");
}

const MESSAGES = [
  "Fix it",
  "Fix it\n\nBecause.\n\nMore.",
  "",
  "\n  \nFix it\n\nBecause.",
  "Fix it  \n\nBecause.  \n\n",
  "Fix it\n\n  - one\n  - two\n",
  "Fix it\n\n\n\nBecause.",
  "Fix the thing\n\nIt was broken.\n",
  "Fix it\n\nFirst  \nsecond\t\n",
];

test("for every message above, joinMessage(...splitMessage(m)) is what Git would record for m", () => {
  for (const m of MESSAGES) {
    const { summary, description } = splitMessage(m);
    expect(joinMessage(summary, description)).toBe(gitRecords(m));
  }
});

test("a one-paragraph, several-line message comes back as its first line, a blank line and the rest", () => {
  // The summary field holds one line, so the rest of the first paragraph becomes the
  // description: this is the one case that differs from what Git would record.
  const { summary, description } = splitMessage("Fix it\nsecond line\nthird line");
  expect(joinMessage(summary, description)).toBe("Fix it\n\nsecond line\nthird line");
});
