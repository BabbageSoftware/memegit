#!/usr/bin/env bash
# The project's full check (`npm run check`). Two halves that share no inputs run at the
# same time: the web half (tsc, vitest, vite build, then the bundle check on what vite
# just built) and the Rust half (fmt, clippy, test; one after another, since clippy and
# test share target/'s lock). A debug build does not embed dist/, so neither half reads
# what the other writes.
#
# Within a half the steps run in order and the half stops at its first failing step, as
# the old `&&` chain did; the other half runs to its end. Each step prints one line as it
# ends: its half, ok or FAILED, its wall time, its command. Each half writes its output
# to its own log. Once both halves have ended, the log of every failed half is printed in
# full, then the failed steps by name, last, so no sibling's output follows them.
# Exit status: 0 only when every step passed.
#
# Usage: scripts/check.sh              the check
#        scripts/check.sh --self-test  the runner over stub steps (no build), prints
#                                      "self-test PASS"
set -uo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"

now() { perl -MTime::HiRes=time -e 'printf "%.2f\n", time'; }
since() { awk -v a="$1" -v b="$(now)" 'BEGIN { printf "%.1f", b - a }'; }

# The directory of the current run's logs and markers; set by run_check, made under
# log_base. A passing run removes it; a failing run keeps it for a look.
logs=""
log_base="${TMPDIR:-/tmp}"
log_base="${log_base%/}"

# step HALF COMMAND...: runs one step of a half, its output appended to the half's log.
# Does nothing (but say so) once an earlier step of the half has failed.
step() {
  local half="$1"
  shift
  local name="$*" start status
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
  step web vitest run
  step web vite build
  step web scripts/check-bundle.sh
  half_status web
}

rust_half() {
  step rust cargo fmt --check
  step rust cargo clippy --workspace --all-targets -- -D warnings
  step rust cargo test --workspace
  half_status rust
}

# run_check WEB_FN RUST_FN: runs the two halves at the same time, waits for each by its
# pid, prints failed halves' logs and then the failed steps. Returns 0 only when both
# halves passed.
run_check() {
  local web_fn="$1" rust_fn="$2" start web_pid rust_pid web_status rust_status half
  logs="$(mktemp -d "$log_base/memegit-check.XXXXXX")" || return 1
  : >"$logs/web.log"
  : >"$logs/rust.log"
  start=$(now)
  echo "check: the web half and the rust half run at the same time; logs in $logs"
  "$web_fn" &
  web_pid=$!
  "$rust_fn" &
  rust_pid=$!
  trap 'pkill -TERM -P "$web_pid" 2>/dev/null; pkill -TERM -P "$rust_pid" 2>/dev/null; kill "$web_pid" "$rust_pid" 2>/dev/null; exit 130' INT TERM
  wait "$web_pid"
  web_status=$?
  wait "$rust_pid"
  rust_status=$?
  trap - INT TERM
  # A failed step fails its half, whatever the half's own exit status says.
  [ ! -e "$logs/web.failed" ] || [ "$web_status" -ne 0 ] || web_status=1
  [ ! -e "$logs/rust.failed" ] || [ "$rust_status" -ne 0 ] || rust_status=1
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

self_test() {
  local out status fails=0
  # The stub runs' logs go in a directory of the self-test's own, removed at the end.
  log_base="$(mktemp -d "$log_base/memegit-check-self.XXXXXX")" || exit 1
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

  # The web half fails at its second step while the slower rust half passes.
  bad_web() {
    step web true
    step web sh -c 'echo web-broke-here; exit 3'
    step web sh -c 'echo must-not-run'
    half_status web
  }
  slow_rust() { step rust sleep 1; step rust sh -c 'echo rust-noise'; half_status rust; }
  out="$(run_check bad_web slow_rust)"
  status=$?
  [ "$status" -ne 0 ] || fail "web fails: exit status 0"
  case "$out" in *"web   FAILED"*"sh -c echo web-broke-here; exit 3 (exit 3)"*) ;; *) fail "web fails: no FAILED line naming the step" ;; esac
  printf '%s\n' "$out" | grep -qx 'web-broke-here' || fail "web fails: the step's output was not printed"
  ! printf '%s\n' "$out" | grep -qx 'must-not-run' || fail "web fails: a later step of the half ran"
  case "$out" in *"not run"*"echo must-not-run"*) ;; *) fail "web fails: the skipped step was not listed" ;; esac
  case "$out" in *"rust  ok"*"sleep 1"*) ;; *) fail "web fails: the rust half did not run to its end" ;; esac
  [ "$(printf '%s\n' "$out" | tail -n 1)" = "check: the web half failed at: sh -c echo web-broke-here; exit 3 (exit 3)" ] ||
    fail "web fails: the last line does not name the failed step"

  # The rust half fails at its last step while the slower web half passes.
  slow_web() { step web sleep 1; step web sh -c 'echo web-noise'; half_status web; }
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

cd "$root" || exit 1
export PATH="$root/node_modules/.bin:$PATH"
run_check web_half rust_half
exit $?
