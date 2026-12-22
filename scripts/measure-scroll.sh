#!/usr/bin/env bash
# Graph gates (spec §2): runs the release app with
# `--measure <file> --repo target/fixtures/history --scroll --commits 100000`. The
# commit limit is raised for this run only (never saved) so the graph holds the whole
# 100,000-commit fixture, as the gates assume. The app opens the history fixture, records when the first graph rows are drawn, scrolls the whole
# graph by script and records every frame. Fails on a failed run, any blank row,
# fewer than 95% of the run's 60 fps frame slots (1000/60 ms each) on time, or
# first_graph_ms of 1000 or more. `frames` is the slots the run lasted and
# `over_budget` the slots missed, so a 300 ms stall counts as 17 missed slots.
# After the scroll run the app selects the commit tagged `fixture/diff-2000` and
# times a click on its 2,000-line file until the diff editor is painted, twice:
# `diff_ms` (first, loading the editor's code) fails at 150 or more;
# `diff_warm_ms` (the editor's code already loaded) is reported only.
# Meaningful once the graph exists (Task 8); until then the run times out and fails.
#
# Usage: scripts/measure-scroll.sh
#        scripts/measure-scroll.sh --self-test   checks the pass/fail rules on sample files
# The app binary is target/release/memegit; MEMEGIT_BIN overrides it. Every process
# started here is stopped by its process ID on exit, failure and Ctrl-C.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
bin="${MEMEGIT_BIN:-$root/target/release/memegit}"
fixture="$root/target/fixtures/history"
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

# Judges a measurement file and the app's exit status; prints the numbers and
# every reason the run fails. Exits 0 only on a pass.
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
const fg = m.first_graph_ms;
if (typeof fg !== "number") failures.push("no first_graph_ms");
else if (fg >= 1000) failures.push(`first_graph_ms ${fg.toFixed(1)} is not under 1000`);
const s = m.scroll;
let within = null;
if (!s) failures.push("no scroll result");
else {
  if (!(s.frames > 0)) failures.push("no frames were measured");
  else {
    within = (s.frames - s.over_budget) / s.frames;
    if (within < 0.95) failures.push(`${(within * 100).toFixed(1)}% of 60 fps frame slots on time; need 95%`);
  }
  if (s.blank_rows !== 0) failures.push(`${s.blank_rows} blank rows`);
}
const diff = m.diff_ms;
if (typeof diff !== "number") failures.push("no diff_ms");
else if (diff >= 150) failures.push(`diff_ms ${diff.toFixed(1)} is not under 150`);
console.log(`launch_ms: ${m.launch_ms ?? "none"}`);
console.log(`first_graph_ms: ${fg ?? "none"}`);
if (s) {
  const pct = within === null ? "n/a" : `${(within * 100).toFixed(1)}%`;
  console.log(`scroll: ${s.frames} frame slots, ${s.over_budget} missed (${pct} on time), p95 interval ${s.p95_ms} ms, ${s.blank_rows} blank rows`);
}
const ms = (v) => (typeof v === "number" ? v.toFixed(1) : "none");
console.log(`diff_ms: ${ms(diff)} (first, editor code loaded); diff_warm_ms: ${ms(m.diff_warm_ms)}`);
for (const f of failures) console.error(`measure-scroll: FAIL: ${f}`);
if (failures.length) process.exit(1);
console.log("measure-scroll: PASS");
JS
}

self_test() {
  work="$(mktemp -d "${TMPDIR:-/tmp}/memegit-scroll.XXXXXX")"
  local name json status expect got errors=0
  # name | file contents | app exit status | expected verdict
  while IFS='|' read -r name json status expect; do
    printf '%s' "$json" >"$work/$name.json"
    if judge "$work/$name.json" "$status" >/dev/null 2>&1; then got=pass; else got=fail; fi
    if [ "$got" != "$expect" ]; then
      echo "measure-scroll: self-test $name: expected $expect, got $got" >&2
      errors=$((errors + 1))
    fi
  done <<'CASES'
pass|{"launch_ms":400,"first_graph_ms":999.9,"scroll":{"frames":1200,"over_budget":60,"blank_rows":0,"p95_ms":12},"diff_ms":120,"diff_warm_ms":30}|0|pass
steady-120hz|{"launch_ms":400,"first_graph_ms":700,"scroll":{"frames":1200,"over_budget":0,"blank_rows":0,"p95_ms":8},"diff_ms":120,"diff_warm_ms":30}|0|pass
one-blank-row|{"launch_ms":400,"first_graph_ms":700,"scroll":{"frames":1200,"over_budget":0,"blank_rows":1,"p95_ms":8},"diff_ms":120,"diff_warm_ms":30}|0|fail
one-slot-too-many|{"launch_ms":400,"first_graph_ms":700,"scroll":{"frames":1200,"over_budget":61,"blank_rows":0,"p95_ms":17},"diff_ms":120,"diff_warm_ms":30}|0|fail
twenty-300ms-stalls|{"launch_ms":400,"first_graph_ms":700,"scroll":{"frames":1200,"over_budget":340,"blank_rows":0,"p95_ms":8},"diff_ms":120,"diff_warm_ms":30}|0|fail
slow-graph|{"launch_ms":400,"first_graph_ms":1000,"scroll":{"frames":1200,"over_budget":0,"blank_rows":0,"p95_ms":8},"diff_ms":120,"diff_warm_ms":30}|0|fail
no-graph|{"launch_ms":400,"first_graph_ms":null,"scroll":null,"error":"timed out after 30 s waiting for FirstGraphRows, ScrollDone"}|1|fail
no-scroll|{"launch_ms":400,"first_graph_ms":700,"scroll":null}|0|fail
no-frames|{"launch_ms":400,"first_graph_ms":700,"scroll":{"frames":0,"over_budget":0,"blank_rows":0,"p95_ms":0},"diff_ms":120,"diff_warm_ms":30}|0|fail
bad-exit|{"launch_ms":400,"first_graph_ms":700,"scroll":{"frames":1200,"over_budget":0,"blank_rows":0,"p95_ms":8},"diff_ms":120,"diff_warm_ms":30}|1|fail
diff-just-in-time|{"launch_ms":400,"first_graph_ms":700,"scroll":{"frames":1200,"over_budget":0,"blank_rows":0,"p95_ms":8},"diff_ms":149.9,"diff_warm_ms":30}|0|pass
slow-diff|{"launch_ms":400,"first_graph_ms":700,"scroll":{"frames":1200,"over_budget":0,"blank_rows":0,"p95_ms":8},"diff_ms":150,"diff_warm_ms":30}|0|fail
no-diff|{"launch_ms":400,"first_graph_ms":700,"scroll":{"frames":1200,"over_budget":0,"blank_rows":0,"p95_ms":8},"diff_ms":null,"diff_warm_ms":null}|0|fail
CASES
  if judge "$work/missing.json" 0 >/dev/null 2>&1; then
    echo "measure-scroll: self-test missing-file: expected fail, got pass" >&2
    errors=$((errors + 1))
  fi
  [ "$errors" -eq 0 ] || exit 1
  echo "measure-scroll: self-test PASS"
}

if [ "$#" -eq 1 ] && [ "$1" = "--self-test" ]; then
  self_test
  exit 0
fi
if [ "$#" -ne 0 ]; then
  echo "usage: scripts/measure-scroll.sh [--self-test]" >&2
  exit 2
fi
[ -x "$bin" ] || { echo "measure-scroll: $bin not found; run npm run tauri build first" >&2; exit 2; }
[ -d "$fixture" ] || { echo "measure-scroll: $fixture not found; run npm run fixtures first" >&2; exit 2; }

work="$(mktemp -d "${TMPDIR:-/tmp}/memegit-scroll.XXXXXX")"
out="$work/measure.json"
"$bin" --measure "$out" --repo "$fixture" --scroll --commits 100000 &
app_pid=$!
waited=0
while kill -0 "$app_pid" 2>/dev/null; do
  if [ "$waited" -ge $((WATCHDOG_S * 10)) ]; then
    echo "measure-scroll: the app did not exit within ${WATCHDOG_S} s" >&2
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
