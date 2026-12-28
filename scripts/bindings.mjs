#!/usr/bin/env node
/**
 * `npm run bindings`: rewrites `src/ipc/bindings.ts` from the Rust commands and types. It runs
 * `cargo test -p perseus --lib bindings_are_current` from the repository root with
 * `UPDATE_BINDINGS=1`, which makes that test write the file instead of comparing it.
 *
 * A Node script rather than `UPDATE_BINDINGS=1 cargo …` in `package.json`: npm runs scripts
 * through `cmd.exe` on Windows, which has no `NAME=value command` form. On macOS the command
 * and its environment are the same as before. Exit status: cargo's (1 when cargo could not be
 * started or was stopped by a signal).
 *
 * Usage: node scripts/bindings.mjs
 */
import { spawnSync } from "node:child_process";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const result = spawnSync("cargo", ["test", "-p", "perseus", "--lib", "bindings_are_current"], {
  cwd: root,
  env: { ...process.env, UPDATE_BINDINGS: "1" },
  stdio: "inherit",
});
if (result.error) console.error(`bindings: could not run cargo: ${result.error.message}`);
process.exitCode = result.status ?? 1;
