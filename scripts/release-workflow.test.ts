/**
 * Tests for the release workflow's first rule (`.github/workflows/release.yml`, job
 * `version`): a release is made only in the repository every release file names. The step's
 * own shell script is read out of the workflow and run with bash under each
 * `GITHUB_REPOSITORY`, so the test runs what GitHub runs. The workflow is read as text: it
 * finds the step by its name and takes the indented `run: |` block under it.
 */
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";
import { REPO } from "./release-files.mjs";

const workflow = readFileSync(join(import.meta.dirname, "..", ".github", "workflows", "release.yml"), "utf8");
const STEP = "      - name: The repository is BabbageSoftware/perseus";

/** The `run: |` block of the step named by `STEP`, without its indentation. */
function stepScript(): string {
  const lines = workflow.split("\n");
  const start = lines.indexOf(STEP);
  expect(start).toBeGreaterThan(-1);
  const run = lines.indexOf("        run: |", start);
  const body: string[] = [];
  for (const line of lines.slice(run + 1)) {
    if (!line.startsWith("          ")) break;
    body.push(line.slice(10));
  }
  return body.join("\n") + "\n";
}

function runAs(repository: string) {
  return spawnSync("bash", ["-c", stepScript()], {
    encoding: "utf8",
    env: { PATH: process.env.PATH, GITHUB_REPOSITORY: repository },
  });
}

test("the version job's first step is the repository check, before anything is built", () => {
  const version = workflow.indexOf("  version:\n    runs-on: ubuntu-latest\n    steps:\n");
  expect(version).toBeGreaterThan(-1);
  const firstStep = workflow.indexOf("      - ", version);
  expect(workflow.startsWith(STEP + "\n", firstStep)).toBe(true);
  // Every other job waits for `version`, directly or through `build`.
  expect(workflow).toContain("  build:\n    needs: version\n");
});

test("the check names the same repository as the release files", () => {
  expect(REPO).toBe("https://github.com/BabbageSoftware/perseus");
  expect(stepScript()).toContain(`"$GITHUB_REPOSITORY" != "${REPO.replace("https://github.com/", "")}"`);
});

test("a release from BabbageSoftware/perseus goes on", () => {
  const out = runAs("BabbageSoftware/perseus");
  expect(out.status).toBe(0);
  expect(out.stdout).toBe("");
});

test.each(["BabbageSoftware/memegit", "someone/perseus", "BabbageSoftware/Perseus", ""])(
  "a release from %j stops with the sentence that says what to do",
  (repository) => {
    const out = runAs(repository);
    expect(out.status).toBe(1);
    expect(out.stdout).toBe(
      "::error::Rename the repository to BabbageSoftware/perseus before releasing: the README, install commands and manifests name that address.\n",
    );
  },
);
