#!/usr/bin/env bash
# Launch gate (spec §2): runs the release app 5 times with `--measure` and reads
# `launch_ms` (process creation to the first presented frame) from each run.
# Prints every run, the first (coldest) and the median; exits non-zero if any run
# fails or the median is 1000 ms or more.
#
# Usage: scripts/measure-launch.sh
# The app binary is target/release/memegit (`npm run tauri build`); MEMEGIT_BIN
# overrides it. Windows appear briefly. Every process started here is stopped by
# its process ID on exit, on failure and on Ctrl-C.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
bin="${MEMEGIT_BIN:-$root/target/release/memegit}"
RUNS=5
LIMIT_MS=1000
# The app ends a run itself after 30 s; this catches an app that cannot.
WATCHDOG_S=45

if [ "$#" -ne 0 ]; then
  echo "usage: scripts/measure-launch.sh" >&2
  exit 2
fi
if [ ! -x "$bin" ]; then
  echo "measure-launch: $bin not found; run npm run tauri build first" >&2
  exit 2
fi

work="$(mktemp -d "${TMPDIR:-/tmp}/memegit-launch.XXXXXX")"
app_pid=""

# stop_app, app_cleanup and the traps that run it, watch_app: scripts/lib/proc.sh.
. "$root/scripts/lib/proc.sh"
trap_app_cleanup

# Runs the app once and writes its launch_ms to <out>.ms, or explains the failure
# on stderr. Not run in a subshell, so the traps always know the app's process ID.
run_once() {
  local out="$1" status=0
  "$bin" --measure "$out" &
  app_pid=$!
  watch_app measure-launch || return 1
  wait "$app_pid" || status=$?
  app_pid=""
  node - "$out" "$status" >"$out.ms" <<'JS'
const fs = require("node:fs");
const [file, status] = process.argv.slice(2);
if (!fs.existsSync(file)) {
  console.error(`measure-launch: the app exited with ${status} and wrote no file`);
  process.exit(1);
}
const m = JSON.parse(fs.readFileSync(file, "utf8"));
if (status !== "0" || m.error || typeof m.launch_ms !== "number") {
  console.error(`measure-launch: run failed (exit ${status}): ${m.error ?? "no launch_ms"}`);
  process.exit(1);
}
console.log(m.launch_ms.toFixed(1));
JS
}

values=()
for i in $(seq 1 "$RUNS"); do
  run_once "$work/run-$i.json"
  ms="$(cat "$work/run-$i.json.ms")"
  echo "run $i: launch_ms $ms"
  values+=("$ms")
done

first="${values[0]}"
median="$(printf '%s\n' "${values[@]}" | sort -n | sed -n "$(((RUNS + 1) / 2))p")"
echo "first launch_ms: $first"
echo "median launch_ms: $median (limit under $LIMIT_MS)"
if awk -v m="$median" -v l="$LIMIT_MS" 'BEGIN { exit !(m >= l) }'; then
  echo "measure-launch: FAIL: median launch is ${median} ms" >&2
  exit 1
fi
echo "measure-launch: PASS"
