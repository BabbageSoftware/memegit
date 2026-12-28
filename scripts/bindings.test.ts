/**
 * Tests for `scripts/bindings.mjs`, the script behind `npm run bindings`. The script is run
 * as npm runs it, with a stand-in `cargo` first on `PATH` that records what it was given (its
 * arguments, its working folder and `UPDATE_BINDINGS`) and exits with a chosen status. The
 * stand-in is a shell script, so the runs are skipped on Windows; the `package.json` entry is
 * checked everywhere. Temporary folders live under the repository's ignored `target/`.
 */
import { spawnSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { delimiter, join } from "node:path";
import { afterAll, expect, test } from "vitest";

const root = join(import.meta.dirname, "..");
const script = join(import.meta.dirname, "bindings.mjs");
const dirs: string[] = [];

afterAll(() => {
  for (const dir of dirs) rmSync(dir, { recursive: true, force: true });
});

/** What the stand-in `cargo` recorded, and the script's exit status. */
type Run = { status: number | null; args: string[]; cwd: string; update: string };

/** Runs the script with a stand-in `cargo` that exits with `exitWith`, from `cwd`. */
function run(exitWith: number, cwd: string): Run {
  mkdirSync(join(root, "target"), { recursive: true });
  const bin = mkdtempSync(join(root, "target", "bindings-test-"));
  dirs.push(bin);
  const out = join(bin, "out");
  writeFileSync(
    join(bin, "cargo"),
    `#!/bin/sh\n{ printf '%s\\n' "$@"; printf 'cwd=%s\\n' "$PWD"; printf 'update=%s\\n' "$UPDATE_BINDINGS"; } >'${out}'\nexit ${exitWith}\n`,
  );
  chmodSync(join(bin, "cargo"), 0o755);
  const env: NodeJS.ProcessEnv = { ...process.env, PATH: `${bin}${delimiter}${process.env.PATH ?? ""}` };
  delete env.UPDATE_BINDINGS;
  const r = spawnSync(process.execPath, [script], { cwd, env, encoding: "utf8" });
  const lines = readFileSync(out, "utf8").split("\n").filter(Boolean);
  const take = (prefix: string) => (lines.find((l) => l.startsWith(prefix)) ?? "").slice(prefix.length);
  return {
    status: r.status,
    args: lines.filter((l) => !l.startsWith("cwd=") && !l.startsWith("update=")),
    cwd: take("cwd="),
    update: take("update="),
  };
}

test("npm run bindings is the node script, with no shell syntax cmd.exe lacks", () => {
  const pkg = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
  expect(pkg.scripts.bindings).toBe("node scripts/bindings.mjs");
});

test.skipIf(process.platform === "win32")(
  "it runs the bindings test with UPDATE_BINDINGS=1 from the repository root",
  () => {
    const r = run(0, join(root, "src"));
    expect(r.status).toBe(0);
    expect(r.args).toEqual(["test", "-p", "perseus", "--lib", "bindings_are_current"]);
    expect(r.update).toBe("1");
    expect(realpathSync(r.cwd)).toBe(realpathSync(root));
  },
);

test.skipIf(process.platform === "win32")("it exits with cargo's status", () => {
  expect(run(7, root).status).toBe(7);
});
