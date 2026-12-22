#!/bin/bash
# A watched run is queued again when its jobs wait too long for a runner, and only then.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/tests/lib.sh
source scripts/release/release.sh

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
export GITHUB_ACTIONS=true GITHUB_REPOSITORY=owner/repository RUN_ID=1

# Time passes at once. A run that is still going after this many reads ends, so that a watch which does nothing also returns.
sleep() {
  turns=$((turns + 1))
  [[ "$turns" -lt 40 ]] || echo completed >"$work/status"
}

# Stand in for GitHub: one run whose status and attempt are files, with the jobs in `fake_jobs` and `waiting_runs` newer runs behind it.
gh() {
  case "$*" in
    *"/runs/1/jobs"*) printf '%s\n' "$fake_jobs" ;;
    *"/workflows/7/runs"*) echo "$waiting_runs" ;;
    *"/runs/1 "*) echo "$(cat "$work/status") $(cat "$work/attempt") 7 main" ;;
    "run cancel "*) echo cancel >>"$work/calls"; echo completed >"$work/status" ;;
    "run rerun "*)
      echo rerun >>"$work/calls"
      [[ ! -f "$work/fail-rerun" ]] || return 1
      echo $(($(cat "$work/attempt") + 1)) >"$work/attempt"
      # The attempt after `runner_at` gets its runner and ends.
      if [[ "$(cat "$work/attempt")" -lt "$runner_at" ]]; then echo queued >"$work/status"; fi
      ;;
    *) echo "unexpected gh $*" >&2; return 1 ;;
  esac
}

# watched <jobs> [newer] [runner_at]: watch a fresh run and print the cancels and reruns, on one line.
watched() {
  fake_jobs="$1" waiting_runs="${2:-0}" runner_at="${3:-2}" turns=0
  echo queued >"$work/status"
  echo 1 >"$work/attempt"
  : >"$work/calls"
  # A subshell, because `fail` exits.
  (watch) >/dev/null 2>&1 || echo failed >>"$work/calls"
  paste -sd' ' "$work/calls"
}

late=$'completed success 900\nqueued null 361'
assert_eq "cancel rerun" "$(watched "$late")" "a job that waits too long is queued again"
assert_eq "cancel rerun cancel rerun" "$(watched "$late" 0 3)" "the next attempt is watched too"
assert_eq "" "$(watched "queued null 360")" "a job may wait up to the limit"
assert_eq "" "$(watched $'queued null 900\nin_progress null 900')" "a running job is never cancelled"
assert_eq "" "$(watched $'queued null 900\ncompleted failure 900')" "a real failure is not run again"
assert_eq "" "$(watched "$late" 1)" "a newer waiting run is not pushed out of the queue"
assert_eq "" "$(watched "")" "a run without jobs yet is left alone"
watch_max_reruns=2
assert_eq "cancel rerun cancel rerun" "$(watched "$late" 0 99)" "the reruns are limited"
touch "$work/fail-rerun"
assert_eq "cancel rerun rerun rerun rerun rerun failed" "$(watched "$late" 0 99)" "a rerun that keeps failing is reported"

finish
