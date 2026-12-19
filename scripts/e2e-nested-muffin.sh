#!/usr/bin/env bash
# End-to-end verification of cinnarandr against a real nested Muffin 6.4.1
# running under Xvfb and a private dbus-run-session bus with two dummy monitors.
#
# Usage: scripts/e2e-nested-muffin.sh
# Optional: CINNARANDR_E2E_DISPLAY=:97 to force an X display number.
set -euo pipefail

SCRIPT_PATH="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/$(basename "${BASH_SOURCE[0]}")"
REPO_ROOT="$(cd "$(dirname "$SCRIPT_PATH")/.." && pwd)"

# Outer invocation: build the binary, then re-run this script on a private bus.
# The bus daemon and services it activates can be noisy on stderr, so keep that
# stream in a temporary log and only print its tail if the run fails.
if [[ "${CINNARANDR_E2E_INNER:-0}" != "1" ]]; then
  for required_command in cargo dbus-run-session Xvfb muffin gdbus awk grep mktemp; do
    if ! command -v "$required_command" >/dev/null 2>&1; then
      echo "error: missing required command: $required_command" >&2
      exit 1
    fi
  done
  echo "==> Building cinnarandr"
  cargo build --manifest-path "$REPO_ROOT/Cargo.toml"
  BIN="${CARGO_TARGET_DIR:-$REPO_ROOT/target}/debug/cinnarandr"
  if [[ ! -x "$BIN" ]]; then
    echo "error: built binary not found at $BIN" >&2
    exit 1
  fi
  BUS_NOISE_LOG="$(mktemp "${TMPDIR:-/tmp}/cinnarandr-e2e-bus.XXXXXX")"
  cleanup_outer() {
    rm -f "$BUS_NOISE_LOG"
  }
  trap cleanup_outer EXIT
  set +e
  env CINNARANDR_E2E_INNER=1 CINNARANDR_E2E_BIN="$BIN" \
    dbus-run-session -- bash "$SCRIPT_PATH" 2>"$BUS_NOISE_LOG"
  status=$?
  set -e
  if [[ $status -ne 0 ]]; then
    echo "---- private bus / activated-service log (last 250 lines) ----" >&2
    tail -n 250 "$BUS_NOISE_LOG" >&2 || true
  fi
  exit "$status"
fi

# ---------------------------------------------------------------------------
# Inner invocation: DBUS_SESSION_BUS_ADDRESS points at dbus-run-session's bus.
# ---------------------------------------------------------------------------
BIN="${CINNARANDR_E2E_BIN:-${CARGO_TARGET_DIR:-$REPO_ROOT/target}/debug/cinnarandr}"
if [[ ! -x "$BIN" ]]; then
  echo "error: cinnarandr binary not found at $BIN" >&2
  exit 1
fi

TMPDIR_E2E=""
XVFB_PID=""
MUFFIN_PID=""
DIAGNOSTICS_PRINTED=0
STDOUT_FILE=""
STDERR_FILE=""
QUERY_FILE=""
QUERY_ERR_FILE=""
LAST_STATUS=0
LOGICAL_COUNT=0
SNAPSHOT=""
TREE_PIDS=()

process_alive() {
  local pid="$1" stat line
  [[ -n "$pid" ]] || return 1
  [[ -r "/proc/$pid/stat" ]] || return 1
  stat="$(<"/proc/$pid/stat")" || return 1
  # /proc/<pid>/stat is "pid (comm) state ..."; comm may contain spaces.
  line="${stat##*) }"
  [[ "${line:0:1}" != "Z" && "${line:0:1}" != "X" ]]
}

collect_tree() {
  local pid="$1" children_file child children
  for children_file in /proc/"$pid"/task/*/children; do
    [[ -r "$children_file" ]] || continue
    children="$(<"$children_file")" || continue
    for child in $children; do
      collect_tree "$child"
    done
  done
  TREE_PIDS+=("$pid")
}

stop_process() {
  local pid="$1" p i
  if ! process_alive "$pid"; then
    wait "$pid" 2>/dev/null || true
    return 0
  fi
  TREE_PIDS=()
  collect_tree "$pid"
  for p in "${TREE_PIDS[@]}"; do
    kill -s TERM "$p" 2>/dev/null || true
  done
  for ((i = 0; i < 30; i++)); do
    process_alive "$pid" || break
    sleep 0.1
  done
  for p in "${TREE_PIDS[@]}"; do
    if process_alive "$p"; then
      kill -s KILL "$p" 2>/dev/null || true
    fi
  done
  wait "$pid" 2>/dev/null || true
}

print_failure_diagnostics() {
  [[ "$DIAGNOSTICS_PRINTED" == "1" ]] && return 0
  DIAGNOSTICS_PRINTED=1
  echo "---- E2E failure diagnostics ----" >&2
  local name logfile
  for name in xvfb muffin; do
    logfile="$TMPDIR_E2E/${name}.log"
    if [[ -s "$logfile" ]]; then
      echo "----- ${name}.log (last 60 lines) -----" >&2
      tail -n 60 "$logfile" >&2 || true
    fi
  done
}

cleanup() {
  local status=$?
  set +e
  stop_process "$MUFFIN_PID"
  stop_process "$XVFB_PID"
  if [[ $status -ne 0 ]]; then
    print_failure_diagnostics
  fi
  if [[ -n "$TMPDIR_E2E" && -d "$TMPDIR_E2E" ]]; then
    rm -rf "$TMPDIR_E2E"
  fi
  exit "$status"
}
trap cleanup EXIT

TMPDIR_E2E="$(mktemp -d "${TMPDIR:-/tmp}/cinnarandr-e2e.XXXXXX")"
RUNTIME_DIR="$TMPDIR_E2E/runtime"
mkdir -p "$RUNTIME_DIR"
chmod 700 "$RUNTIME_DIR"
export XDG_RUNTIME_DIR="$RUNTIME_DIR"

STDOUT_FILE="$TMPDIR_E2E/stdout.txt"
STDERR_FILE="$TMPDIR_E2E/stderr.txt"
QUERY_FILE="$TMPDIR_E2E/query.txt"
QUERY_ERR_FILE="$TMPDIR_E2E/query.err"

fail() {
  echo "FAIL: $*" >&2
  if [[ -s "$STDOUT_FILE" ]]; then
    echo "--- last stdout ---" >&2
    cat "$STDOUT_FILE" >&2 || true
  fi
  if [[ -s "$STDERR_FILE" ]]; then
    echo "--- last stderr ---" >&2
    cat "$STDERR_FILE" >&2 || true
  fi
  exit 1
}

run_cli() {
  if "$BIN" "$@" >"$STDOUT_FILE" 2>"$STDERR_FILE"; then
    LAST_STATUS=0
  else
    LAST_STATUS=$?
  fi
}

expect_status() {
  local expected="$1" context="$2"
  [[ "$LAST_STATUS" -eq "$expected" ]] || fail "$context: expected exit $expected, got $LAST_STATUS"
}

expect_stdout_empty() {
  [[ ! -s "$STDOUT_FILE" ]] || fail "$1: expected empty stdout"
}

expect_stderr_empty() {
  [[ ! -s "$STDERR_FILE" ]] || fail "$1: expected empty stderr"
}

expect_stderr_nonempty() {
  [[ -s "$STDERR_FILE" ]] || fail "$1: expected non-empty stderr"
}

require_stdout() {
  local needle="$1" context="$2"
  grep -Fq -- "$needle" "$STDOUT_FILE" || fail "$context: stdout missing: $needle"
}

forbid_stdout() {
  local needle="$1" context="$2"
  if grep -Fq -- "$needle" "$STDOUT_FILE"; then
    fail "$context: stdout unexpectedly contains: $needle"
  fi
}

require_stderr() {
  local needle="$1" context="$2"
  grep -Fq -- "$needle" "$STDERR_FILE" || fail "$context: stderr missing: $needle"
}

refresh_state() {
  local context="$1"
  if "$BIN" --query >"$QUERY_FILE" 2>"$QUERY_ERR_FILE"; then
    LAST_STATUS=0
  else
    LAST_STATUS=$?
  fi
  [[ "$LAST_STATUS" -eq 0 ]] || fail "$context: --query failed with exit $LAST_STATUS"
  [[ ! -s "$QUERY_ERR_FILE" ]] || fail "$context: --query wrote to stderr"
  LOGICAL_COUNT="$(awk '
    /^Logical monitors:/ { in_section = 1; next }
    in_section && /^  / && $0 != "  none" { count++ }
    END { print count + 0 }
  ' "$QUERY_FILE")"
}

require_query() {
  local needle="$1" context="$2"
  grep -Fq -- "$needle" "$QUERY_FILE" || fail "$context: --query output missing: $needle"
}

expect_logical_count() {
  local expected="$1" context="$2"
  [[ "$LOGICAL_COUNT" -eq "$expected" ]] ||
    fail "$context: expected $expected logical monitor(s), got $LOGICAL_COUNT"
}

monitor_block() {
  awk -v c="$1" 'index($0, c " connected ") == 1 { print; if ((getline line) > 0) print line; exit }' "$QUERY_FILE"
}

require_monitor_contains() {
  local connector="$1" needle="$2" context="$3" block
  block="$(monitor_block "$connector")"
  [[ -n "$block" ]] || fail "$context: no monitor line for $connector"
  [[ "$block" == *"$needle"* ]] ||
    fail "$context: $connector block missing '$needle' (block: $block)"
}

forbid_monitor_contains() {
  local connector="$1" needle="$2" context="$3" block
  block="$(monitor_block "$connector")"
  [[ -n "$block" ]] || fail "$context: no monitor line for $connector"
  [[ "$block" != *"$needle"* ]] ||
    fail "$context: $connector block unexpectedly contains '$needle' (block: $block)"
}

take_snapshot() {
  SNAPSHOT="$(<"$QUERY_FILE")"
}

assert_state_unchanged() {
  local context="$1" current
  current="$(<"$QUERY_FILE")"
  [[ "$current" == "$SNAPSHOT" ]] || fail "$context: display state changed unexpectedly"
}

# ---------------------------------------------------------------------------
# Start Xvfb and nested Muffin on the private bus.
# ---------------------------------------------------------------------------
echo "==> Starting Xvfb and nested Muffin"
if [[ -n "${CINNARANDR_E2E_DISPLAY:-}" ]]; then
  DISPLAY_NUM="${CINNARANDR_E2E_DISPLAY#:}"
  if [[ ! "$DISPLAY_NUM" =~ ^[0-9]+$ ]]; then
    fail "CINNARANDR_E2E_DISPLAY must be a display number like 97 or :97"
  fi
else
  DISPLAY_NUM=""
  for ((n = 90; n <= 199; n++)); do
    if [[ ! -e "/tmp/.X${n}-lock" && ! -e "/tmp/.X11-unix/X${n}" ]]; then
      DISPLAY_NUM="$n"
      break
    fi
  done
  [[ -n "$DISPLAY_NUM" ]] || fail "no free X display found in :90..:199"
fi
export DISPLAY=":${DISPLAY_NUM}"
echo "    X display: $DISPLAY, runtime dir: $RUNTIME_DIR"

Xvfb "$DISPLAY" -screen 0 1280x1024x24 -nolisten tcp >"$TMPDIR_E2E/xvfb.log" 2>&1 &
XVFB_PID=$!

for ((i = 0; i < 50; i++)); do
  if ! process_alive "$XVFB_PID"; then
    fail "Xvfb exited during startup on $DISPLAY"
  fi
  [[ -S "/tmp/.X11-unix/X${DISPLAY_NUM}" ]] && break
  sleep 0.1
done
if [[ ! -S "/tmp/.X11-unix/X${DISPLAY_NUM}" ]]; then
  fail "Xvfb did not create /tmp/.X11-unix/X${DISPLAY_NUM}"
fi

MUTTER_DEBUG_NUM_DUMMY_MONITORS=2 \
MUTTER_DEBUG_DUMMY_MODE_SPECS=1920x1080@60:1280x720@60:800x600@60 \
muffin --wayland --nested --no-x11 --sm-disable >"$TMPDIR_E2E/muffin.log" 2>&1 &
MUFFIN_PID=$!

MUFFIN_READY=0
for ((i = 0; i < 100; i++)); do
  if ! process_alive "$MUFFIN_PID"; then
    fail "Muffin exited during startup (see muffin.log above)"
  fi
  if gdbus introspect --session \
    --dest org.cinnamon.Muffin.DisplayConfig \
    --object-path /org/cinnamon/Muffin/DisplayConfig >/dev/null 2>&1; then
    MUFFIN_READY=1
    break
  fi
  sleep 0.1
done
if [[ "$MUFFIN_READY" != "1" ]]; then
  fail "Muffin DisplayConfig D-Bus service did not appear within 10 seconds"
fi
MUFFIN_VERSION="$(muffin --version 2>/dev/null | awk 'NR == 1 { print $2 }')"
echo "    Muffin $MUFFIN_VERSION ready on the private session bus"

# ---------------------------------------------------------------------------
# 1. Listing, query, version, and help.
# ---------------------------------------------------------------------------
echo "==> [1/9] List/query and CLI basics"
refresh_state "initial --query"
expect_logical_count 2 "initial query"
require_query "Screen: 3840x1080, layout physical" "initial query"
require_query "LVDS1 connected 1920x1080+0+0" "initial query"
require_query "LVDS2 connected 1920x1080+1920+0" "initial query"
require_query "serial 1" "initial query"

run_cli
expect_status 0 "no-arg list"
expect_stderr_empty "no-arg list"
require_stdout "Screen: 3840x1080, layout physical" "no-arg list"
require_stdout "LVDS1 connected 1920x1080+0+0" "no-arg list"
require_stdout "LVDS2 connected 1920x1080+1920+0" "no-arg list"
[[ "$(<"$STDOUT_FILE")" == "$(<"$QUERY_FILE")" ]] ||
  fail "no-arg list output differs from --query output"

run_cli --version
expect_status 0 "--version"
expect_stderr_empty "--version"
require_stdout "cinnarandr " "--version"

run_cli --help
expect_status 0 "--help"
expect_stderr_empty "--help"
require_stdout "--same-as" "--help"
require_stdout "--output" "--help"
echo "    ok: list/--query shows 2 logical monitors, extended on 3840x1080 physical layout"

# ---------------------------------------------------------------------------
# 2. Dry-run mirror is validated but does not change state.
# ---------------------------------------------------------------------------
echo "==> [2/9] Dry-run mirror"
take_snapshot
run_cli --dry-run --output LVDS1 --same-as LVDS2
expect_status 0 "dry-run mirror"
expect_stderr_empty "dry-run mirror"
require_stdout "Planned configuration:" "dry-run mirror"
require_stdout "Dry run: configuration is valid and was not applied." "dry-run mirror"
require_stdout "LVDS1" "dry-run mirror"
require_stdout "LVDS2" "dry-run mirror"
forbid_stdout "Configuration applied." "dry-run mirror"

refresh_state "after dry-run mirror"
expect_logical_count 2 "after dry-run mirror"
assert_state_unchanged "after dry-run mirror"
echo "    ok: dry-run planned the mirror without applying it"

# ---------------------------------------------------------------------------
# 3. Temporary mirror.
# ---------------------------------------------------------------------------
echo "==> [3/9] Temporary mirror"
run_cli --output LVDS1 --same-as LVDS2
expect_status 0 "temporary mirror"
expect_stderr_empty "temporary mirror"
require_stdout "Configuration applied." "temporary mirror"

refresh_state "after temporary mirror"
expect_logical_count 1 "after temporary mirror"
require_query "LVDS1 connected 1920x1080+0+0" "after temporary mirror"
require_query "LVDS2 connected 1920x1080+0+0" "after temporary mirror"
require_query "mirror group: LVDS2, LVDS1" "after temporary mirror"
require_monitor_contains "LVDS1" "mirrored with LVDS2" "after temporary mirror"
require_monitor_contains "LVDS2" "mirrored with LVDS1" "after temporary mirror"
echo "    ok: mirrored LVDS1/LVDS2 into one 1920x1080 logical monitor"

# ---------------------------------------------------------------------------
# 4. Mode change on one member keeps the mirror group.
# ---------------------------------------------------------------------------
echo "==> [4/9] Mode change on mirrored pair"
run_cli --output LVDS1 --mode 1280x720
expect_status 0 "mirror mode change"
expect_stderr_empty "mirror mode change"
require_stdout "Configuration applied." "mirror mode change"

refresh_state "after mirror mode change"
expect_logical_count 1 "after mirror mode change"
require_query "LVDS1 connected 1280x720+0+0" "after mirror mode change"
require_query "LVDS2 connected 1280x720+0+0" "after mirror mode change"
require_monitor_contains "LVDS1" "current: 1280x720@60" "after mirror mode change"
require_monitor_contains "LVDS2" "current: 1280x720@60" "after mirror mode change"
require_monitor_contains "LVDS1" "mirrored with LVDS2" "after mirror mode change"
require_monitor_contains "LVDS2" "mirrored with LVDS1" "after mirror mode change"
echo "    ok: both members switched to 1280x720 and stayed mirrored"

# ---------------------------------------------------------------------------
# 5. Extend by splitting LVDS1 to the right of LVDS2.
# ---------------------------------------------------------------------------
echo "==> [5/9] Extend LVDS1 right of LVDS2"
run_cli --output LVDS1 --right-of LVDS2
expect_status 0 "extend"
expect_stderr_empty "extend"
require_stdout "Configuration applied." "extend"

refresh_state "after extend"
expect_logical_count 2 "after extend"
require_query "LVDS2 connected 1280x720+0+0" "after extend"
require_query "LVDS1 connected 1280x720+1280+0" "after extend"
require_monitor_contains "LVDS2" "primary" "after extend"
forbid_monitor_contains "LVDS1" "primary" "after extend"
echo "    ok: unmirrored to LVDS2 primary at +0+0 and LVDS1 at +1280+0"

# ---------------------------------------------------------------------------
# 6. Multi-clause command: modes, primary, and relative placement.
# ---------------------------------------------------------------------------
echo "==> [6/9] Multi-clause modes, primary, and relative placement"
run_cli --output LVDS1 --mode 1920x1080 --primary \
  --output LVDS2 --mode 800x600 --right-of LVDS1
expect_status 0 "multi-clause"
expect_stderr_empty "multi-clause"
require_stdout "Configuration applied." "multi-clause"

refresh_state "after multi-clause"
expect_logical_count 2 "after multi-clause"
require_query "LVDS1 connected 1920x1080+0+0" "after multi-clause"
require_query "LVDS2 connected 800x600+1920+0" "after multi-clause"
require_monitor_contains "LVDS1" "current: 1920x1080@60, rotation normal, scale 1, primary" "after multi-clause"
require_monitor_contains "LVDS2" "current: 800x600@60, rotation normal, scale 1" "after multi-clause"
forbid_monitor_contains "LVDS2" "primary" "after multi-clause"
echo "    ok: LVDS1 1920x1080 primary at +0+0, LVDS2 800x600 at +1920+0"

# ---------------------------------------------------------------------------
# 7. Disable and re-enable LVDS2.
# ---------------------------------------------------------------------------
echo "==> [7/9] Disable and re-enable LVDS2"
run_cli --output LVDS2 --off
expect_status 0 "disable LVDS2"
expect_stderr_empty "disable LVDS2"
require_stdout "Configuration applied." "disable LVDS2"

refresh_state "after disabling LVDS2"
expect_logical_count 1 "after disabling LVDS2"
require_query "LVDS2 connected disabled" "after disabling LVDS2"
require_query "LVDS1 connected 1920x1080+0+0" "after disabling LVDS2"
require_monitor_contains "LVDS1" "primary" "after disabling LVDS2"

run_cli --output LVDS2 --right-of LVDS1
expect_status 0 "re-enable LVDS2"
expect_stderr_empty "re-enable LVDS2"
require_stdout "Configuration applied." "re-enable LVDS2"

refresh_state "after re-enabling LVDS2"
expect_logical_count 2 "after re-enabling LVDS2"
require_query "LVDS2 connected 1920x1080+1920+0" "after re-enabling LVDS2"
require_query "LVDS1 connected 1920x1080+0+0" "after re-enabling LVDS2"
require_monitor_contains "LVDS2" "current: 1920x1080@60" "after re-enabling LVDS2"
require_monitor_contains "LVDS1" "primary" "after re-enabling LVDS2"
forbid_monitor_contains "LVDS2" "primary" "after re-enabling LVDS2"
echo "    ok: LVDS2 disabled, then re-enabled at preferred 1920x1080 right of LVDS1"

# ---------------------------------------------------------------------------
# 8. Persistent mirror, then cancel the confirmation with a temporary apply.
# ---------------------------------------------------------------------------
echo "==> [8/9] Persistent mirror and immediate temporary cancel"
run_cli --persistent --output LVDS1 --same-as LVDS2
expect_status 0 "persistent mirror"
expect_stderr_empty "persistent mirror"
require_stdout "Persistent configuration applied" "persistent mirror"
require_stdout "Keep these display settings?" "persistent mirror"

# Immediately issue a temporary change so Muffin cancels its 20-second revert
# timer instead of waiting for the timeout. In a nested session without
# Cinnamon, Muffin may spawn a fallback zenity confirmation dialog as a child
# process; the temporary apply cancels the timer, while any lingering dialog
# process is reaped by the cleanup trap.
run_cli --output LVDS1 --right-of LVDS2
expect_status 0 "cancel persistent confirmation"
expect_stderr_empty "cancel persistent confirmation"
require_stdout "Configuration applied." "cancel persistent confirmation"

refresh_state "after cancelling persistent confirmation"
expect_logical_count 2 "after cancelling persistent confirmation"
require_query "LVDS2 connected 1920x1080+0+0" "after cancelling persistent confirmation"
require_query "LVDS1 connected 1920x1080+1920+0" "after cancelling persistent confirmation"
require_monitor_contains "LVDS2" "primary" "after cancelling persistent confirmation"
forbid_monitor_contains "LVDS1" "primary" "after cancelling persistent confirmation"
take_snapshot
sleep 0.3
refresh_state "shortly after cancelling persistent confirmation"
expect_logical_count 2 "shortly after cancelling persistent confirmation"
assert_state_unchanged "shortly after cancelling persistent confirmation"
echo "    ok: persistent mirror applied; temporary apply cancelled the pending revert timer"

# ---------------------------------------------------------------------------
# 9. Error paths leave the display state untouched.
# ---------------------------------------------------------------------------
echo "==> [9/9] Error paths"
refresh_state "before error cases"
take_snapshot

run_cli --output LVDS1 --mode 1366x768
expect_status 1 "invalid mode"
expect_stdout_empty "invalid mode"
require_stderr "cinnarandr: " "invalid mode"
require_stderr "no mode 1366x768" "invalid mode"
require_stderr "available" "invalid mode"
refresh_state "after invalid mode"
expect_logical_count 2 "after invalid mode"
assert_state_unchanged "after invalid mode"

run_cli --output LVDS2 --off --mode 800x600
expect_status 2 "usage error"
expect_stdout_empty "usage error"
expect_stderr_nonempty "usage error"
refresh_state "after usage error"
assert_state_unchanged "after usage error"

run_cli --output LVDS1 --off --output LVDS2 --off
expect_status 1 "disable all outputs"
expect_stdout_empty "disable all outputs"
require_stderr "cinnarandr: " "disable all outputs"
require_stderr "cannot disable all outputs" "disable all outputs"
refresh_state "after disable-all error"
expect_logical_count 2 "after disable-all error"
assert_state_unchanged "after disable-all error"
echo "    ok: plan, usage, and disable-all errors left state unchanged"

echo "E2E PASS: all 9 scenario groups passed against Muffin ${MUFFIN_VERSION} on ${DISPLAY} with 2 dummy monitors."
exit 0
