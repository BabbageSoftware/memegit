/**
 * How long finding the conflict blocks takes on a file at the diff's size limit with
 * hundreds of blocks: once over the lines, and once per keystroke in the editor. The
 * timing runs only when asked (`MEMEGIT_PERF=1`), as a measurement, never a gate:
 *
 *   MEMEGIT_PERF=1 npx vitest run src/features/conflicts/blocks.perf.test.ts
 *
 * What always runs: the file has the blocks it was made with.
 */
import { EditorState } from "@codemirror/state";
import { expect, test } from "vitest";
import { conflictsField } from "../diff/conflictBlocks";
import { parseConflicts } from "./blocks";

function bigFile() {
  const lines: string[] = [];
  let bytes = 0;
  let blocks = 0;
  const filler = "    const value = compute(alpha, beta, gamma); // a line of ordinary code";
  while (bytes < 8 * 1024 * 1024) {
    for (let i = 0; i < 200; i++) {
      lines.push(filler);
      bytes += filler.length + 1;
    }
    lines.push("<<<<<<< HEAD", "mine", "=======", "theirs", ">>>>>>> feature/login");
    bytes += 50;
    blocks++;
  }
  return { lines, blocks };
}

const median = (times: number[]) => [...times].sort((a, b) => a - b)[Math.floor(times.length / 2)];

test("a file at the size limit has the blocks it was made with", () => {
  const { lines, blocks } = bigFile();
  expect(blocks).toBeGreaterThan(500);
  expect(parseConflicts(lines).blocks).toHaveLength(blocks);
});

test.skipIf(!process.env.MEMEGIT_PERF)("measure: the parse, and one keystroke in the editor", () => {
  const { lines, blocks } = bigFile();
  parseConflicts(lines).blocks; // warm up
  const parse: number[] = [];
  for (let i = 0; i < 7; i++) {
    const t = performance.now();
    parseConflicts(lines).blocks;
    parse.push(performance.now() - t);
  }
  let state = EditorState.create({ doc: lines.join("\n"), extensions: [conflictsField] });
  const keystroke: number[] = [];
  for (let i = 0; i < 7; i++) {
    const t = performance.now();
    state = state.update({ changes: { from: 0, insert: "x" } }).state;
    expect(state.field(conflictsField).blocks).toHaveLength(blocks);
    keystroke.push(performance.now() - t);
  }
  console.log(
    `${lines.length} lines, ${blocks} blocks: parse median ${median(parse).toFixed(2)} ms; ` + `one keystroke in the editor median ${median(keystroke).toFixed(2)} ms`,
  );
});
