import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "vitest";

const script = join(import.meta.dirname, "check.sh");
// These tests start processes and run while `cargo test` runs beside them: a generous
// timeout, not vitest's 5 s default.
const TIMEOUT_MS = 60_000;
// Two tests run a bash script: not on Windows (docs/develop/windows.md).
const onWindows = process.platform === "win32";

test.skipIf(onWindows)(
  "check.sh reports a failing step by name, keeps its exit code and prints its log, in either half",
  () => {
    const run = spawnSync(script, ["--self-test"], { encoding: "utf8" });
    expect(run.stderr).toBe("");
    expect(run.status).toBe(0);
    expect(run.stdout).toContain("self-test PASS");
  },
  TIMEOUT_MS,
);

test("check.sh runs its steps in the expected order within each half, the comment check right after tsc", () => {
  const text = readFileSync(script, "utf8");
  const steps = (half: string) => {
    const body = new RegExp(`^${half}_half\\(\\) \\{\\n([^}]*)^\\}`, "m").exec(text)?.[1] ?? "";
    return [...body.matchAll(new RegExp(`^\\s*step ${half} (.+)$`, "gm"))].map((m) => m[1].trim());
  };
  expect(steps("web")).toEqual(["tsc --noEmit", "node scripts/check-comments.mjs", "vitest run", "vite build", "scripts/check-bundle.sh"]);
  expect(steps("rust")).toEqual([
    "cargo fmt --check",
    "cargo clippy --workspace --all-targets -- -D warnings",
    "node scripts/third-party-notices.mjs --check",
    "cargo test --workspace",
  ]);
  const pkg = JSON.parse(readFileSync(join(import.meta.dirname, "..", "package.json"), "utf8"));
  expect(pkg.scripts.check).toBe("scripts/check.sh");
});

const alive = (pid: number) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

test.skipIf(onWindows)(
  "Ctrl-C stops every process the check started, grandchildren included, and no later step starts",
  async () => {
    const dir = mkdtempSync(join(tmpdir(), "perseus-check-int-"));
    const pidsOf = () =>
      ["web.pids", "rust.pids"].flatMap((f) =>
        existsSync(join(dir, f))
          ? readFileSync(join(dir, f), "utf8")
              .split("\n")
              .filter(Boolean)
              .map(Number)
          : [],
      );
    // TMPDIR: the interrupted run keeps its logs, inside this test's own folder.
    const child = spawn(script, ["--interrupt-demo", dir], {
      stdio: ["ignore", "pipe", "pipe"],
      env: { ...process.env, TMPDIR: dir },
    });
    let out = "";
    child.stdout.on("data", (d) => (out += d));
    child.stderr.on("data", (d) => (out += d));
    const closed = new Promise<number | null>((resolve) => child.on("close", (code) => resolve(code)));
    let pids: number[] = [];
    try {
      for (let i = 0; i < 200 && pidsOf().length < 4; i++) await new Promise((r) => setTimeout(r, 50));
      pids = pidsOf();
      expect(pids).toHaveLength(4);
      child.kill("SIGINT");
      const code = await closed;
      expect(code).toBe(130);
      expect(out.trimEnd().split("\n").at(-1)).toBe("check: interrupted; every process it started is stopped");
      expect(pids.filter(alive)).toEqual([]);
      expect(existsSync(join(dir, "next-ran"))).toBe(false);
    } finally {
      // Only the processes this test started, by their IDs.
      for (const pid of pids.filter(alive)) process.kill(pid, "SIGKILL");
      if (child.exitCode === null) child.kill("SIGKILL");
      rmSync(dir, { recursive: true, force: true });
    }
  },
  TIMEOUT_MS,
);
