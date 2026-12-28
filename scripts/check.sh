#!/usr/bin/env bash
# The project's full check (`npm run check`). Two halves that share no inputs run at the
# same time: the web half (tsc, the comment check, vitest, vite build, then the bundle
# check on what vite just built) and the Rust half (fmt, clippy, the third-party notices
# check, test; one after another, since clippy and test share target/'s lock). A debug
# build does not embed dist/, so neither half reads what the other writes. The notices
# check runs `cargo metadata --offline` for each target the app is built for, which reads
# the registry sources cargo fetches: it runs after clippy, which fetches what the host's
# build needs (a package only another target needs takes a `cargo fetch`), and in the half where no
# other cargo runs beside it. It also reads `node_modules` and `package-lock.json`, which
# the web half only reads.
#
# Within a half the steps run in order and the half stops at its first failing step, as
# the old `&&` chain did; the other half runs to its end. Each step prints one line as it
# ends: its half, ok or FAILED, its wall time, its command. Each half writes its output
# to its own log. Once both halves have ended, the log of every failed half is printed in
# full, then the failed steps by name, last, so no sibling's output follows them.
# Every run prints the test counts it found: vitest's summary lines, every cargo
# `test result:` line and their total. Ctrl-C or TERM stops every process the check
# started, at any depth, starts no further step, and ends with
# "check: interrupted; every process it started is stopped" (exit 130 / 143).
# Exit status: 0 only when every step passed.
#
# Usage: scripts/check.sh              the check
#        scripts/check.sh --self-test  the runner over stub steps (no build), prints
#                                      "self-test PASS"
#        scripts/check.sh --interrupt-demo <dir>   the runner over two stub steps that
#                                      wait 300 s, for scripts/check.test.ts to interrupt
set -uo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
# descendants <pid>: every process under <pid> (scripts/lib/proc.sh).
. "$root/scripts/lib/proc.sh"

now() { perl -MTime::HiRes=time -e 'printf "%.2f\n", time'; }
since() { awk -v a="$1" -v b="$(now)" 'BEGIN { printf "%.1f", b - a }'; }

# The directory of the current run's logs and markers; set by run_check, made under
# log_base. A passing run removes it; a failing run keeps it for a look.
logs=""
log_base="${TMPDIR:-/tmp}"
log_base="${log_base%/}"

# step HALF COMMAND...: runs one step of a half, its output appended to the half's log.
# Does nothing (but say so) once an earlier step of the half has failed, and nothing at
# all once the check is being interrupted.
step() {
  local half="$1"
  shift
  local name="$*" start status
  # The check is being interrupted: start nothing more.
  [ ! -e "$logs/stopping" ] || return 1
  if [ -e "$logs/$half.failed" ]; then
    printf '%-4s  not run          %s\n' "$half" "$name"
    return 0
  fi
  printf '\n==> %s\n' "$name" >>"$logs/$half.log"
  start=$(now)
  "$@" >>"$logs/$half.log" 2>&1
  status=$?
  if [ "$status" -eq 0 ]; then
    printf '%-4s  ok      %7ss  %s\n' "$half" "$(since "$start")" "$name"
  else
    printf '%-4s  FAILED  %7ss  %s (exit %d)\n' "$half" "$(since "$start")" "$name" "$status"
    printf '%s (exit %d)\n' "$name" "$status" >"$logs/$half.failed"
  fi
}

# A half's exit status: 1 when one of its steps failed.
half_status() { [ ! -e "$logs/$1.failed" ]; }

web_half() {
  step web tsc --noEmit
  step web node scripts/check-comments.mjs
  step web vitest run
  step web vite build
  step web scripts/check-bundle.sh
  half_status web
}

rust_half() {
  step rust cargo fmt --check
  step rust cargo clippy --workspace --all-targets -- -D warnings
  step rust node scripts/third-party-notices.mjs --check
  step rust cargo test --workspace
  half_status rust
}

# The halves' process IDs while they run; "" once waited for, so a reused ID is never hit.
web_pid=""
rust_pid=""

# stop_all <exit status>: the INT / TERM trap. Marks the run as stopping (no half starts
# another step), freezes the halves and then every process under them, level by level
# (`descendants`), until the set no longer grows, so nothing forks behind the walk.
# Then TERM and CONT to every process found, KILL to the halves, and KILL after 2 s to
# whatever is still alive. Signals only process IDs found under this script's halves.
stop_all() {
  local code="$1" roots="" tree="" found p n
  trap '' INT TERM
  [ -z "$logs" ] || : >"$logs/stopping"
  for p in $web_pid $rust_pid; do roots="$roots $p"; done
  roots="$(echo $roots)"
  if [ -n "$roots" ]; then
    kill -STOP $roots 2>/dev/null
    while :; do
      found=""
      for p in $roots; do found="$found $(echo $(descendants "$p"))"; done
      found="$(echo $found)"
      [ -z "$found" ] || kill -STOP $found 2>/dev/null
      [ "$found" != "$tree" ] || break
      tree="$found"
    done
    if [ -n "$tree" ]; then
      kill -TERM $tree 2>/dev/null
      kill -CONT $tree 2>/dev/null
    fi
    kill -KILL $roots 2>/dev/null
    for p in $roots; do wait "$p" 2>/dev/null; done
    web_pid=""
    rust_pid=""
    for n in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
      found=""
      for p in $tree; do ! kill -0 "$p" 2>/dev/null || found="$found $p"; done
      [ -n "$found" ] || break
      sleep 0.1
    done
    [ -z "$found" ] || kill -KILL $found 2>/dev/null
  fi
  [ -z "$logs" ] || echo "check: the logs so far are in $logs"
  echo "check: interrupted; every process it started is stopped"
  exit "$code"
}

# counts: the test counts from the logs, shown on a pass as on a failure: vitest's
# summary lines, every cargo `test result:` line, and their total.
counts() {
  local lines
  lines="$(grep -E '^[[:space:]]*(Test Files|Tests)[[:space:]]' "$logs/web.log")"
  [ -z "$lines" ] || printf 'check: vitest:\n%s\n' "$lines"
  lines="$(grep -E '^test result: ' "$logs/rust.log")"
  if [ -n "$lines" ]; then
    printf 'check: cargo:\n%s\n' "$lines"
    printf '%s\n' "$lines" | awk '
      { for (i = 1; i < NF; i++) {
          w = $(i + 1); sub(/[;,]$/, "", w)
          if (w == "passed") p += $i; else if (w == "failed") f += $i; else if (w == "ignored") g += $i
        } }
      END { printf "check: cargo total: %d passed, %d failed, %d ignored, over %d test result lines\n", p, f, g, NR }'
  fi
}

# run_check WEB_FN RUST_FN: runs the two halves at the same time, waits for each by its
# pid, prints the test counts, failed halves' logs and then the failed steps. Returns 0
# only when both halves passed.
run_check() {
  local web_fn="$1" rust_fn="$2" start web_status rust_status half
  logs="$(mktemp -d "$log_base/perseus-check.XXXXXX")" || return 1
  : >"$logs/web.log"
  : >"$logs/rust.log"
  start=$(now)
  echo "check: the web half and the rust half run at the same time; logs in $logs"
  trap 'stop_all 130' INT
  trap 'stop_all 143' TERM
  "$web_fn" &
  web_pid=$!
  "$rust_fn" &
  rust_pid=$!
  wait "$web_pid"
  web_status=$?
  web_pid=""
  wait "$rust_pid"
  rust_status=$?
  rust_pid=""
  trap - INT TERM
  # A failed step fails its half, whatever the half's own exit status says.
  [ ! -e "$logs/web.failed" ] || [ "$web_status" -ne 0 ] || web_status=1
  [ ! -e "$logs/rust.failed" ] || [ "$rust_status" -ne 0 ] || rust_status=1
  counts
  if [ "$web_status" -eq 0 ] && [ "$rust_status" -eq 0 ]; then
    echo "check: every step passed in $(since "$start")s"
    rm -rf "$logs"
    return 0
  fi
  # A half that ended badly with no failed step (it was killed) still failed.
  [ "$web_status" -eq 0 ] || [ -e "$logs/web.failed" ] ||
    echo "the web half ended with exit status $web_status" >"$logs/web.failed"
  [ "$rust_status" -eq 0 ] || [ -e "$logs/rust.failed" ] ||
    echo "the rust half ended with exit status $rust_status" >"$logs/rust.failed"
  for half in web rust; do
    if [ -e "$logs/$half.failed" ]; then
      printf '\n----- the %s half: its log in full (%s) -----\n' "$half" "$logs/$half.log"
      cat "$logs/$half.log"
      printf -- '----- the %s half: end of its log -----\n' "$half"
    fi
  done
  echo
  echo "check: FAILED after $(since "$start")s"
  for half in web rust; do
    if [ -e "$logs/$half.failed" ]; then
      printf 'check: the %s half failed at: %s\n' "$half" "$(cat "$logs/$half.failed")"
    fi
  done
  return 1
}

# Stub halves for the interrupt tests: each runs a step that starts a grandchild
# (`sleep 300` under `sh`) and writes both process IDs to <dir>/<half>.pids; the rust
# half's next step would create <dir>/next-ran.
interrupt_dir=""
tree_web() {
  step web sh -c "sleep 300 & echo \$! >'$interrupt_dir/web.pids'; echo \$\$ >>'$interrupt_dir/web.pids'; wait"
  half_status web
}
tree_rust() {
  step rust sh -c "sleep 300 & echo \$! >'$interrupt_dir/rust.pids'; echo \$\$ >>'$interrupt_dir/rust.pids'; wait"
  step rust touch "$interrupt_dir/next-ran"
  half_status rust
}

# interrupt_demo <dir>: runs the check over the tree stubs, to be interrupted.
interrupt_demo() {
  interrupt_dir="$1"
  run_check tree_web tree_rust
  exit $?
}

# interrupt_check <dir> <signal>: starts interrupt_demo in the background, waits until
# both trees are up, sends <signal> to it, and checks that it failed, said so last, left
# none of the trees' processes alive, and never started the next step. Stops what is
# left of the trees (by the process IDs they wrote) either way.
interrupt_check() {
  local dir="$1" sig="$2" runner status p tries=0 alive=""
  mkdir -p "$dir"
  (interrupt_demo "$dir") >"$dir/out" 2>&1 &
  runner=$!
  while [ "$(cat "$dir/web.pids" "$dir/rust.pids" 2>/dev/null | wc -l)" -lt 4 ] && [ "$tries" -lt 100 ]; do
    sleep 0.1
    tries=$((tries + 1))
  done
  [ "$tries" -lt 100 ] || fail "$sig: the trees did not start"
  kill -"$sig" "$runner"
  wait "$runner"
  status=$?
  [ "$status" -ne 0 ] || fail "$sig: exit status 0"
  [ "$(tail -n 1 "$dir/out")" = "check: interrupted; every process it started is stopped" ] ||
    fail "$sig: the last line does not say the check was interrupted: $(tail -n 1 "$dir/out")"
  for p in $(cat "$dir/web.pids" "$dir/rust.pids" 2>/dev/null); do
    if kill -0 "$p" 2>/dev/null; then alive="$alive $p"; fi
  done
  [ -z "$alive" ] || fail "$sig: processes of the trees still alive:$alive"
  [ ! -e "$dir/next-ran" ] || fail "$sig: the next step started after the interrupt"
  [ -z "$alive" ] || kill -KILL $alive 2>/dev/null
}

self_test() {
  local out status fails=0
  # The stub runs' logs go in a directory of the self-test's own, removed at the end.
  log_base="$(mktemp -d "$log_base/perseus-check-self.XXXXXX")" || exit 1
  fail() {
    echo "self-test FAIL: $1" >&2
    fails=$((fails + 1))
  }

  # Every step passes.
  pass_web() { step web true; step web sh -c 'echo web-fine'; half_status web; }
  pass_rust() { step rust true; half_status rust; }
  out="$(run_check pass_web pass_rust)"
  status=$?
  [ "$status" -eq 0 ] || fail "all passing: exit status $status"
  case "$out" in *"every step passed"*) ;; *) fail "all passing: no success line" ;; esac
  case "$out" in *FAILED*) fail "all passing: a FAILED line" ;; esac

  # A passing run still shows the counts: vitest's summary lines, every cargo
  # `test result:` line, and their total.
  counted_web() {
    step web printf ' Test Files  2 passed (2)\n      Tests  5 passed | 1 skipped (6)\n'
    half_status web
  }
  counted_rust() {
    step rust printf 'test result: ok. 3 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out\n'
    step rust printf 'test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n'
    half_status rust
  }
  out="$(run_check counted_web counted_rust)"
  status=$?
  [ "$status" -eq 0 ] || fail "counts: exit status $status"
  printf '%s\n' "$out" | grep -qx '      Tests  5 passed | 1 skipped (6)' || fail "counts: no vitest Tests line"
  printf '%s\n' "$out" | grep -qx ' Test Files  2 passed (2)' || fail "counts: no vitest Test Files line"
  [ "$(printf '%s\n' "$out" | grep -c '^test result: ')" -eq 2 ] || fail "counts: not every cargo test result line"
  printf '%s\n' "$out" | grep -qx 'check: cargo total: 7 passed, 0 failed, 1 ignored, over 2 test result lines' ||
    fail "counts: no cargo total"

  # The web half fails at its second step while the slower rust half passes.
  bad_web() {
    step web true
    step web sh -c 'echo web-broke-here; exit 3'
    step web sh -c 'echo must-not-run'
    half_status web
  }
  slow_rust() { step rust sleep 0.3; step rust sh -c 'echo rust-noise'; half_status rust; }
  out="$(run_check bad_web slow_rust)"
  status=$?
  [ "$status" -ne 0 ] || fail "web fails: exit status 0"
  case "$out" in *"web   FAILED"*"sh -c echo web-broke-here; exit 3 (exit 3)"*) ;; *) fail "web fails: no FAILED line naming the step" ;; esac
  printf '%s\n' "$out" | grep -qx 'web-broke-here' || fail "web fails: the step's output was not printed"
  ! printf '%s\n' "$out" | grep -qx 'must-not-run' || fail "web fails: a later step of the half ran"
  case "$out" in *"not run"*"echo must-not-run"*) ;; *) fail "web fails: the skipped step was not listed" ;; esac
  case "$out" in *"rust  ok"*"sleep 0.3"*) ;; *) fail "web fails: the rust half did not run to its end" ;; esac
  [ "$(printf '%s\n' "$out" | tail -n 1)" = "check: the web half failed at: sh -c echo web-broke-here; exit 3 (exit 3)" ] ||
    fail "web fails: the last line does not name the failed step"

  # The rust half fails at its last step while the slower web half passes.
  slow_web() { step web sleep 0.3; step web sh -c 'echo web-noise'; half_status web; }
  bad_rust() { step rust true; step rust sh -c 'echo rust-broke-here; exit 101'; half_status rust; }
  out="$(run_check slow_web bad_rust)"
  status=$?
  [ "$status" -ne 0 ] || fail "rust fails: exit status 0"
  printf '%s\n' "$out" | grep -qx 'rust-broke-here' || fail "rust fails: the step's output was not printed"
  ! printf '%s\n' "$out" | grep -qx 'web-noise' || fail "rust fails: the passing web half's log was printed"
  [ "$(printf '%s\n' "$out" | tail -n 1)" = "check: the rust half failed at: sh -c echo rust-broke-here; exit 101 (exit 101)" ] ||
    fail "rust fails: the last line does not name the failed step"

  # Both halves fail.
  out="$(run_check bad_web bad_rust)"
  status=$?
  [ "$status" -ne 0 ] || fail "both fail: exit status 0"
  case "$out" in *"the web half failed at"*"the rust half failed at"*) ;; *) fail "both fail: not both named" ;; esac

  # A half that ends badly with no failed step (killed, say) fails the check.
  killed_web() { step web true; return 9; }
  killed_rust() { step rust true; return 9; }
  out="$(run_check killed_web pass_rust)"
  status=$?
  [ "$status" -ne 0 ] || fail "web killed: exit status 0"
  [ "$(printf '%s\n' "$out" | tail -n 1)" = "check: the web half failed at: the web half ended with exit status 9" ] ||
    fail "web killed: the last line does not say so"
  out="$(run_check pass_web killed_rust)"
  status=$?
  [ "$status" -ne 0 ] || fail "rust killed: exit status 0"

  # TERM while a step with a grandchild runs in each half: every process stops, the
  # next step never starts. (INT is tested from scripts/check.test.ts: a background
  # job here starts with INT ignored, so it could not be trapped.)
  interrupt_check "$log_base/term" TERM

  rm -rf "$log_base"
  if [ "$fails" -eq 0 ]; then
    echo "self-test PASS"
    exit 0
  fi
  exit 1
}

if [ "${1:-}" = "--self-test" ]; then
  self_test
fi
if [ "${1:-}" = "--interrupt-demo" ] && [ -n "${2:-}" ]; then
  interrupt_demo "$2"
fi

cd "$root" || exit 1
export PATH="$root/node_modules/.bin:$PATH"
run_check web_half rust_half
exit $?
