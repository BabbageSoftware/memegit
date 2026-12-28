import { spawnSync } from "node:child_process";
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, expect, test } from "vitest";

const script = join(import.meta.dirname, "check-bundle.sh");
const dirs: string[] = [];
// Each test runs a bash script: not on Windows (docs/develop/windows.md).
const onWindows = process.platform === "win32";

afterEach(() => {
  for (const dir of dirs.splice(0)) rmSync(dir, { recursive: true, force: true });
});

/** Builds a fake `dist/` whose index.html loads an entry, a preloaded chunk, a stylesheet; plus one lazy chunk. */
function makeDist(sizes: { entry: number; preload: number; css: number; lazy: number }): string {
  const dist = mkdtempSync(join(tmpdir(), "perseus-dist-"));
  dirs.push(dist);
  mkdirSync(join(dist, "assets"));
  writeFileSync(
    join(dist, "index.html"),
    `<!doctype html><html><head>
<script type="module" crossorigin src="/assets/index.js"></script>
<link rel="modulepreload" crossorigin href="/assets/vendor.js">
<link rel="stylesheet" crossorigin href="/assets/index.css">
</head><body><div id="root"></div></body></html>`,
  );
  writeFileSync(join(dist, "assets/index.js"), "x".repeat(sizes.entry));
  writeFileSync(join(dist, "assets/vendor.js"), "x".repeat(sizes.preload));
  writeFileSync(join(dist, "assets/index.css"), "x".repeat(sizes.css));
  writeFileSync(join(dist, "assets/lazy.js"), "x".repeat(sizes.lazy));
  return dist;
}

function runCheck(dist: string) {
  return spawnSync(script, [dist], { encoding: "utf8" });
}

test.skipIf(onWindows)("check-bundle passes when the initial bundle is under 1,500,000 bytes", () => {
  const dist = makeDist({ entry: 1_000_000, preload: 400_000, css: 99_999, lazy: 5_000_000 });
  const result = runCheck(dist);
  expect(result.stderr).toBe("");
  expect(result.status).toBe(0);
});

test.skipIf(onWindows)("check-bundle fails when entry JS+CSS and static imports total 1,500,000 bytes or more", () => {
  const dist = makeDist({ entry: 1_000_000, preload: 400_000, css: 100_000, lazy: 0 });
  const result = runCheck(dist);
  expect(result.status).not.toBe(0);
  expect(result.stderr).toContain("1500000");
});

test.skipIf(onWindows)("check-bundle fails when dist has no index.html", () => {
  const dist = mkdtempSync(join(tmpdir(), "perseus-dist-"));
  dirs.push(dist);
  expect(runCheck(dist).status).not.toBe(0);
});
