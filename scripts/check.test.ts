import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";

const script = join(import.meta.dirname, "check.sh");

test("check.sh reports a failing step by name, keeps its exit code and prints its log, in either half", () => {
  const run = spawnSync(script, ["--self-test"], { encoding: "utf8" });
  expect(run.stderr).toBe("");
  expect(run.status).toBe(0);
  expect(run.stdout).toContain("self-test PASS");
});

test("check.sh runs every step the serial check ran, in the same order within each half", () => {
  const text = readFileSync(script, "utf8");
  const steps = (half: string) => {
    const body = new RegExp(`^${half}_half\\(\\) \\{\\n([^}]*)^\\}`, "m").exec(text)?.[1] ?? "";
    return [...body.matchAll(new RegExp(`^\\s*step ${half} (.+)$`, "gm"))].map((m) => m[1].trim());
  };
  expect(steps("web")).toEqual(["tsc --noEmit", "vitest run", "vite build", "scripts/check-bundle.sh"]);
  expect(steps("rust")).toEqual([
    "cargo fmt --check",
    "cargo clippy --workspace --all-targets -- -D warnings",
    "cargo test --workspace",
  ]);
  const pkg = JSON.parse(readFileSync(join(import.meta.dirname, "..", "package.json"), "utf8"));
  expect(pkg.scripts.check).toBe("scripts/check.sh");
});
