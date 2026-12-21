#!/usr/bin/env bash
# Idle memory gate (spec §2): launches the release app in measurement mode, waits
# 30 s, and sums resident memory over every process the app causes: the app, its
# child processes, and the web view's helper processes. On macOS those helpers
# (com.apple.WebKit.WebContent, .GPU, .Networking, ...) are not children of the app,
# so every com.apple.WebKit.* process that appeared after launch is counted. Prints
# each process and the total; exits non-zero at 250 MB or more (1 MB = 1,000,000 bytes).
#
# Usage: scripts/measure-memory.sh [<repo>]   empty window, or <repo> open as the only tab
#        scripts/measure-memory.sh --self-test
# Refuses to run while another app is starting WebKit processes, since those would
# be counted. The app binary is target/release/memegit; MEMEGIT_BIN overrides it.
# Every process started here is stopped by its process ID on exit, failure and Ctrl-C.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
bin="${MEMEGIT_BIN:-$root/target/release/memegit}"
LIMIT_MB=250
WAIT_S=30

started=""   # process IDs this script started, stopped on exit
work=""

# Prints every process under <pid>, one ID per line (children, grandchildren, ...).
descendants() {
  local next="$1" kids p
  while [ -n "$next" ]; do
    kids=""
    for p in $next; do kids="$kids $(pgrep -P "$p" || true)"; done
    next="$(echo $kids)"
    for p in $next; do echo "$p"; done
  done
}

# Succeeds when the executable path names a WebKit helper process.
is_webkit_helper() {
  case "${1##*/}" in
    com.apple.WebKit.*) return 0 ;;
    *) return 1 ;;
  esac
}

# Prints the IDs of every running WebKit helper process, sorted.
webkit_pids() {
  local pid comm
  ps -axo pid=,comm= | while read -r pid comm; do
    if is_webkit_helper "$comm"; then echo "$pid"; fi
  done | sort -n
}

# Prints the IDs in list <after> that are not in list <before> (space or newline separated).
new_pids() {
  local p
  for p in $2; do
    case " $(echo $1) " in
      *" $p "*) ;;
      *) echo "$p" ;;
    esac
  done
}

# Prints "pid rss_kib command" for each listed process that is running.
snapshot() {
  ps -o pid=,rss=,comm= -p "$(echo "$@" | tr ' ' ',')" || true
}

# Sums the rss column (KiB) of a snapshot read from stdin.
sum_kib() {
  awk '{ total += $2 } END { print total + 0 }'
}

# Succeeds when the snapshot on stdin has a row for <pid>.
has_row() {
  awk -v p="$1" '$1 == p { found = 1 } END { exit !found }'
}

# KiB to MB, one decimal.
kib_to_mb() {
  awk -v k="$1" 'BEGIN { printf "%.1f", k * 1024 / 1000000 }'
}

stop_started() {
  local pid
  [ -n "$started" ] || return 0
  kill -TERM $started 2>/dev/null || true
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    local alive=""
    for pid in $started; do kill -0 "$pid" 2>/dev/null && alive=1; done
    [ -n "$alive" ] || break
    sleep 0.2
  done
  kill -KILL $started 2>/dev/null || true
  for pid in $started; do wait "$pid" 2>/dev/null || true; done
  started=""
}
cleanup() {
  stop_started
  [ -z "$work" ] || rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

fail() {
  echo "measure-memory: $*" >&2
  exit 1
}

self_test() {
  # Summing: a fixed snapshot.
  local total
  total="$(printf '%s\n' "10 1000 /a" "11 2500 /b/c d" "12 24 com.apple.WebKit.GPU" | sum_kib)"
  [ "$total" = 3524 ] || fail "self-test: sum_kib gave $total, expected 3524"
  [ "$(kib_to_mb 244141)" = "250.0" ] || fail "self-test: kib_to_mb 244141 gave $(kib_to_mb 244141)"

  # The app's own row must be in the counted set.
  printf '%s\n' "10 1000 /a" "11 2500 /b" | has_row 10 || fail "self-test: has_row missed pid 10"
  ! printf '%s\n' "100 1000 /a" "11 2500 /b" | has_row 10 || fail "self-test: has_row matched 100 for 10"
  ! printf '' | has_row 10 || fail "self-test: has_row matched an empty snapshot"

  # Helper names and new process IDs.
  is_webkit_helper /System/Library/Frameworks/WebKit.framework/Versions/A/XPCServices/com.apple.WebKit.WebContent.xpc/Contents/MacOS/com.apple.WebKit.WebContent ||
    fail "self-test: WebContent not recognised"
  ! is_webkit_helper /Applications/Safari.app/Contents/MacOS/Safari || fail "self-test: Safari counted as a helper"
  [ "$(new_pids "1 2 3" "$(printf '2\n3\n4\n5')" | tr '\n' ' ')" = "4 5 " ] || fail "self-test: new_pids"

  # A known process tree: a parent and two children.
  bash -c 'sleep 60 & sleep 60 & wait' &
  local parent=$!
  started="$parent"
  local kids=""
  for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
    kids="$(descendants "$parent" | sort -n)"
    [ "$(echo "$kids" | grep -c .)" -lt 2 ] || break
    sleep 0.1
  done
  started="$parent $(echo $kids)"
  [ "$(echo "$kids" | grep -c .)" = 2 ] || fail "self-test: expected 2 children of $parent, found: $kids"
  local snap expected=0 pid rss
  snap="$(snapshot $parent $kids)"
  [ "$(echo "$snap" | awk '{ print $1 }' | sort -n | tr '\n' ' ')" = "$(printf '%s\n' $parent $kids | sort -n | tr '\n' ' ')" ] ||
    fail "self-test: snapshot does not list exactly the known processes: $snap"
  for pid in $parent $kids; do
    rss="$(ps -o rss= -p "$pid" | tr -d ' ')"
    expected=$((expected + rss))
  done
  total="$(echo "$snap" | sum_kib)"
  # Resident memory can move by a few pages between two reads.
  [ $((total - expected)) -le 64 ] && [ $((expected - total)) -le 64 ] ||
    fail "self-test: summed $total KiB, read $expected KiB one by one"
  stop_started
  echo "measure-memory: self-test PASS"
}

if [ "${1:-}" = "--self-test" ] && [ "$#" -eq 1 ]; then
  self_test
  exit 0
fi
if [ "$#" -gt 1 ] || [ "${1:-}" = "--help" ] || [ "${1:-}" = "-h" ]; then
  echo "usage: scripts/measure-memory.sh [<repo>] | --self-test" >&2
  exit 2
fi
[ -x "$bin" ] || { echo "measure-memory: $bin not found; run npm run tauri build first" >&2; exit 2; }
repo_args=()
if [ "$#" -eq 1 ]; then
  [ -d "$1" ] || { echo "measure-memory: $1 is not a folder" >&2; exit 2; }
  repo_args=(--repo "$(cd "$1" && pwd)")
fi

work="$(mktemp -d "${TMPDIR:-/tmp}/memegit-memory.XXXXXX")"

# Helpers another app starts during the run would be counted as ours: refuse to
# start while any are appearing.
before="$(webkit_pids)"
sleep 1
settled="$(webkit_pids)"
if [ -n "$(new_pids "$before" "$settled")" ]; then
  echo "measure-memory: another app is starting WebKit processes (Safari?); quit it and retry" >&2
  exit 2
fi

"$bin" --measure "$work/measure.json" --stay-open ${repo_args[@]+"${repo_args[@]}"} &
app_pid=$!
started="$app_pid"
echo "measure-memory: launched pid $app_pid${repo_args[1]:+ with ${repo_args[1]}}; waiting ${WAIT_S} s"
for _ in $(seq 1 "$WAIT_S"); do
  sleep 1
  kill -0 "$app_pid" 2>/dev/null || fail "the app exited during the wait"
done

app_tree="$app_pid $(echo $(descendants "$app_pid"))"
helpers="$(echo $(new_pids "$settled" "$(webkit_pids)"))"
counted="$(snapshot $app_tree $helpers)"
started="$app_tree"
# Without the app's own row the total is only helpers: never a pass.
echo "$counted" | has_row "$app_pid" || fail "the app (pid $app_pid) was not running at the snapshot"

echo "     pid        MB  process"
echo "$counted" | while read -r pid rss comm; do
  printf '%8s  %8s  %s\n' "$pid" "$(kib_to_mb "$rss")" "${comm##*/}"
done
total_kib="$(echo "$counted" | sum_kib)"
total_mb="$(kib_to_mb "$total_kib")"
echo "total: ${total_mb} MB over $(echo "$counted" | grep -c .) processes (limit under ${LIMIT_MB} MB)"

# The app must really have drawn, and the repository must have opened.
node - "$work/measure.json" "${#repo_args[@]}" <<'JS' || exit 1
const fs = require("node:fs");
const [file, repoArgs] = process.argv.slice(2);
if (!fs.existsSync(file)) {
  console.error("measure-memory: the app never presented a frame (no measurement file)");
  process.exit(1);
}
const m = JSON.parse(fs.readFileSync(file, "utf8"));
if (m.error || typeof m.launch_ms !== "number") {
  console.error(`measure-memory: the run failed: ${m.error ?? "no launch_ms"}`);
  process.exit(1);
}
if (repoArgs !== "0" && typeof m.first_graph_ms !== "number") {
  console.error("measure-memory: FAIL: no graph rows were drawn, so this total has no graph in it");
  process.exit(1);
}
JS

if awk -v m="$total_mb" -v l="$LIMIT_MB" 'BEGIN { exit !(m >= l) }'; then
  fail "FAIL: ${total_mb} MB"
fi
echo "measure-memory: PASS"
