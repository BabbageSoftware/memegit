/**
 * The interface's reading of "a line that reads as a conflict marker" (`hasMarkerLine`)
 * and the core's (`has_marker_line` in `crates/core/src/resolve/pure.rs`, which automatic
 * resolution's rule 2 uses) are pinned to the same samples: this test and the core's
 * `marker_lines_read_as_the_conflict_editor_reads_them` read the same file.
 */
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { hasMarkerLine } from "./blocks";

const samples: { text: string; marker: boolean }[] = JSON.parse(
  readFileSync(resolve(__dirname, "../../../crates/core/tests/fixtures/auto_resolve/marker_samples.json"), "utf8"),
);

describe("marker samples shared with the core", () => {
  it("has samples", () => {
    expect(samples.length).toBeGreaterThan(10);
  });
  it.each(samples)("reads %j", ({ text, marker }) => {
    expect(hasMarkerLine(text)).toBe(marker);
  });
});
