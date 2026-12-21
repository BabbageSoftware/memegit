#!/usr/bin/env bash
# Staging gate (spec §2: stage / unstage visible under 100 ms): copies the tree fixture
# (50,000 files, 200 modified) into a fresh folder under target/, refreshes the copy's
# index so its first status does not re-read every file, and runs the release app with
# `--measure <file> --repo <copy> --stage`. The app opens the copy, clicks Stage on the
# first unstaged file and records the time until the staged list showing it has been
# painted: `stage_ms`, which fails at 100 or more. The shared fixture is never written.
# The copy is deleted afterwards.
#
# Usage: scripts/measure-stage.sh
#        scripts/measure-stage.sh --self-test   checks the pass/fail rules on sample files
# The app binary is target/release/memegit; MEMEGIT_BIN overrides it. Every process
# started here is stopped by its process ID on exit, failure and Ctrl-C.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
bin="${MEMEGIT_BIN:-$root/target/release/memegit}"
fixture="$root/target/fixtures/tree"
# The app ends a run itself 30 s after it starts; this catches an app that cannot.
WATCHDOG_S=45

work=""
app_pid=""

stop_app() {
  [ -n "$app_pid" ] || return 0
  local pids="$app_pid" next="$app_pid" kids p
  while [ -n "$next" ]; do
    kids=""
    for p in $next; do kids="$kids $(pgrep -P "$p" || true)"; done
    next="$(echo $kids)"
    pids="$pids $next"
  done
  kill -TERM $pids 2>/dev/null || true
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    kill -0 "$app_pid" 2>/dev/null || break
    sleep 0.2
  done
  kill -KILL $pids 2>/dev/null || true
  wait "$app_pid" 2>/dev/null || true
  app_pid=""
}
cleanup() {
  stop_app
  [ -z "$work" ] || rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# Judges a measurement file and the app's exit status; prints the numbers and every
# reason the run fails. Exits 0 only on a pass.
judge() {
  node - "$1" "$2" <<'JS'
const fs = require("node:fs");
const [file, status] = process.argv.slice(2);
const failures = [];
let m = {};
if (!fs.existsSync(file)) failures.push("no measurement file was written");
else m = JSON.parse(fs.readFileSync(file, "utf8"));
if (status !== "0") failures.push(`the app exited with ${status}`);
if (m.error) failures.push(`error: ${m.error}`);
const stage = m.stage_ms;
if (typeof stage !== "number") failures.push("no stage_ms");
else if (stage >= 100) failures.push(`stage_ms ${stage.toFixed(1)} is not under 100`);
const ms = (v) => (typeof v === "number" ? v.toFixed(1) : "none");
console.log(`launch_ms: ${ms(m.launch_ms)}; first_graph_ms: ${ms(m.first_graph_ms)}`);
console.log(`stage_ms: ${ms(stage)}`);
for (const f of failures) console.error(`measure-stage: FAIL: ${f}`);
if (failures.length) process.exit(1);
console.log("measure-stage: PASS");
JS
}

self_test() {
  work="$(mktemp -d "${TMPDIR:-/tmp}/memegit-stage.XXXXXX")"
  local name json status expect got errors=0
  # name | file contents | app exit status | expected verdict
  while IFS='|' read -r name json status expect; do
    printf '%s' "$json" >"$work/$name.json"
    if judge "$work/$name.json" "$status" >/dev/null 2>&1; then got=pass; else got=fail; fi
    if [ "$got" != "$expect" ]; then
      echo "measure-stage: self-test $name: expected $expect, got $got" >&2
      errors=$((errors + 1))
    fi
  done <<'CASES'
pass|{"launch_ms":400,"first_graph_ms":300,"stage_ms":40}|0|pass
just-in-time|{"launch_ms":400,"first_graph_ms":300,"stage_ms":99.9}|0|pass
at-the-limit|{"launch_ms":400,"first_graph_ms":300,"stage_ms":100}|0|fail
no-stage|{"launch_ms":400,"first_graph_ms":300,"stage_ms":null,"error":"timed out after 30 s waiting for StageShown"}|1|fail
missing-key|{"launch_ms":400,"first_graph_ms":300}|0|fail
bad-exit|{"launch_ms":400,"first_graph_ms":300,"stage_ms":40}|1|fail
CASES
  if judge "$work/missing.json" 0 >/dev/null 2>&1; then
    echo "measure-stage: self-test missing-file: expected fail, got pass" >&2
    errors=$((errors + 1))
  fi
  [ "$errors" -eq 0 ] || exit 1
  echo "measure-stage: self-test PASS"
}

if [ "$#" -eq 1 ] && [ "$1" = "--self-test" ]; then
  self_test
  exit 0
fi
if [ "$#" -ne 0 ]; then
  echo "usage: scripts/measure-stage.sh [--self-test]" >&2
  exit 2
fi
[ -x "$bin" ] || { echo "measure-stage: $bin not found; run npm run tauri build first" >&2; exit 2; }
[ -d "$fixture" ] || { echo "measure-stage: $fixture not found; run npm run fixtures first" >&2; exit 2; }

mkdir -p "$root/target"
work="$(mktemp -d "$root/target/measure-stage.XXXXXX")"
copy="$work/tree"
# A copy-on-write clone where the volume can make one, else a plain copy.
cp -cR "$fixture" "$copy" 2>/dev/null || { rm -rf "$copy"; cp -R "$fixture" "$copy"; }
# The copy's files have new inodes and times: record them, as a person's index would have.
git -C "$copy" update-index -q --refresh >/dev/null || true
out="$work/measure.json"
"$bin" --measure "$out" --repo "$copy" --stage &
app_pid=$!
waited=0
while kill -0 "$app_pid" 2>/dev/null; do
  if [ "$waited" -ge $((WATCHDOG_S * 10)) ]; then
    echo "measure-stage: the app did not exit within ${WATCHDOG_S} s" >&2
    stop_app
    break
  fi
  sleep 0.1
  waited=$((waited + 1))
done
status=0
if [ -z "$app_pid" ]; then
  status=watchdog
else
  wait "$app_pid" || status=$?
  app_pid=""
fi
judge "$out" "$status"
