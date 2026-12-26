import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";

// A self-test runs a bash script: not on Windows (docs/develop/windows.md).
const onWindows = process.platform === "win32";

/** Runs a measurement script's `--self-test`, which needs no app build. */
function selfTest(script: string) {
  const run = spawnSync(join(import.meta.dirname, script), ["--self-test"], { encoding: "utf8" });
  expect(run.stderr).toBe("");
  expect(run.status).toBe(0);
  return run.stdout;
}

test.skipIf(onWindows)("measure-memory.sh sums resident memory over a known set of processes", () => {
  expect(selfTest("measure-memory.sh")).toContain("self-test PASS");
});

test.skipIf(onWindows)("measure-scroll.sh fails blank rows, slow frames, slow graphs and failed runs", () => {
  expect(selfTest("measure-scroll.sh")).toContain("self-test PASS");
});

test.skipIf(onWindows)("measure-stage.sh fails a stage_ms of 100 or more and failed runs", () => {
  expect(selfTest("measure-stage.sh")).toContain("self-test PASS");
});

test("only the scroll run loads the whole 100,000-commit fixture; the others use the default limit", () => {
  const launch = (script: string) =>
    readFileSync(join(import.meta.dirname, script), "utf8")
      .split("\n")
      .filter((line) => line.includes('"$bin" --measure'));
  expect(launch("measure-scroll.sh")).toEqual([expect.stringContaining("--commits 100000")]);
  for (const script of ["measure-launch.sh", "measure-memory.sh", "measure-stage.sh"]) {
    const lines = launch(script);
    expect(lines.length, script).toBe(1);
    expect(lines[0], script).not.toContain("--commits");
  }
});
