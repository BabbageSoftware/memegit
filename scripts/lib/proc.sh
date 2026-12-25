# Process helpers for the measurement scripts (sourced, not run). They stop only
# processes this script started, by process ID: the app (`app_pid`, set by the script
# right after it starts the app in the background) and every process under it.
#
# The sourcing script sets `app_pid=""` and, for watch_app, `WATCHDOG_S`. It may set
# `work` to a temporary folder that app_cleanup removes.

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

# Stops the app and every process under it, by process ID.
stop_app() {
  [ -n "$app_pid" ] || return 0
  local pids
  pids="$app_pid $(echo $(descendants "$app_pid"))"
  kill -TERM $pids 2>/dev/null || true
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    kill -0 "$app_pid" 2>/dev/null || break
    sleep 0.2
  done
  kill -KILL $pids 2>/dev/null || true
  wait "$app_pid" 2>/dev/null || true
  app_pid=""
}

# Stops the app and removes the script's temporary folder, if it made one.
app_cleanup() {
  stop_app
  [ -z "${work:-}" ] || rm -rf "$work"
}

# Runs app_cleanup on exit, on failure and on Ctrl-C (exit 130) or TERM (exit 143).
trap_app_cleanup() {
  trap app_cleanup EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM
}

# watch_app <name>: waits for the app to exit by itself. After WATCHDOG_S seconds it
# says so on stderr as <name>, stops the app (app_pid becomes "") and fails. On success
# app_pid still names the exited app, for the caller's `wait "$app_pid"`.
watch_app() {
  local waited=0
  while kill -0 "$app_pid" 2>/dev/null; do
    if [ "$waited" -ge $((WATCHDOG_S * 10)) ]; then
      echo "$1: the app did not exit within ${WATCHDOG_S} s" >&2
      stop_app
      return 1
    fi
    sleep 0.1
    waited=$((waited + 1))
  done
}
