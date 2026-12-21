import { spawnSync } from "node:child_process";
import { join } from "node:path";
import { expect, test } from "vitest";

/** Runs a measurement script's `--self-test`, which needs no app build. */
function selfTest(script: string) {
  const run = spawnSync(join(import.meta.dirname, script), ["--self-test"], { encoding: "utf8" });
  expect(run.stderr).toBe("");
  expect(run.status).toBe(0);
  return run.stdout;
}

test("measure-memory.sh sums resident memory over a known set of processes", () => {
  expect(selfTest("measure-memory.sh")).toContain("self-test PASS");
});

test("measure-scroll.sh fails blank rows, slow frames, slow graphs and failed runs", () => {
  expect(selfTest("measure-scroll.sh")).toContain("self-test PASS");
});

test("measure-stage.sh fails a stage_ms of 100 or more and failed runs", () => {
  expect(selfTest("measure-stage.sh")).toContain("self-test PASS");
});
